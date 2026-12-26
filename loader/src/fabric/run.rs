//! 把 Fabric 模组环境接进加载器生命周期：
//! 依赖解析（按 client/server 过滤）→ 拓扑序逐个模组 → 纯数据模组原生注册配方并广播
//! PreInit/Init/PostInit（与 `loader::run` 相同的事件总线语义）→ 注册计划整体交给宿主。
//!
//! 含 Java 入口点的模组（`RequiresJvm`）只完成元数据/依赖/资源加载，代码执行记录到
//! `skipped_jvm` 并输出警告，不会假装已经运行。

use super::conditions::{evaluate_resource_conditions, ConditionContext};
use super::metadata::FabricBuiltins;
use super::runtime::{FabricEnvironment, FabricMod};
use crate::bridge::{LogLevel, ModHostBridge};
use crate::events::EventBus;
use crate::graph::GraphError;
use crate::loader::{Phase, PhaseEvent};
use crate::manifest::Side;
use crate::registry::RegistryPlan;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct FabricRunReport {
    /// 拓扑序（仅当前 side 可见的模组）。
    pub order: Vec<String>,
    /// 已原生初始化（配方已注册、生命周期事件已广播）的数据模组。
    pub loaded_data_only: Vec<String>,
    /// 已加载元数据但需要 JVM 才能执行代码的模组。
    pub skipped_jvm: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub phases_run: usize,
    pub events_dispatched: usize,
    pub recipes_registered: usize,
    /// 因 `fabric:load_conditions` 不满足而跳过的配方（`模组:配方路径 (原因)`）。
    pub skipped_conditions: Vec<String>,
}

impl FabricRunReport {
    /// CLI 展示用的多行摘要。
    pub fn summary_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(format!(
            "order: {}",
            if self.order.is_empty() {
                "(empty)".into()
            } else {
                self.order.join(", ")
            }
        ));
        lines.push(format!(
            "native/data-only initialized: {}{}",
            self.loaded_data_only.len(),
            if self.loaded_data_only.is_empty() {
                String::new()
            } else {
                format!(" ({})", self.loaded_data_only.join(", "))
            }
        ));
        lines.push(format!(
            "skipped (requires JVM): {}{}",
            self.skipped_jvm.len(),
            if self.skipped_jvm.is_empty() {
                String::new()
            } else {
                format!(" ({})", self.skipped_jvm.join(", "))
            }
        ));
        lines.push(format!(
            "failed: {}{}",
            self.failed.len(),
            if self.failed.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    self.failed
                        .iter()
                        .map(|(id, r)| format!("{id}: {r}"))
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            }
        ));
        lines.push(format!(
            "phases run: {}, events dispatched: {}, recipes registered: {}",
            self.phases_run, self.events_dispatched, self.recipes_registered
        ));
        if !self.skipped_conditions.is_empty() {
            lines.push(format!(
                "skipped by resource conditions: {} ({})",
                self.skipped_conditions.len(),
                self.skipped_conditions.join("; ")
            ));
        }
        for w in &self.warnings {
            lines.push(format!("warning: {w}"));
        }
        lines
    }
}

/// 在 Fabric 环境下跑一遍加载器生命周期。依赖解析失败时返回图错误（与 `loader::run` 一致）。
pub fn run_fabric(
    env: &FabricEnvironment,
    side: Side,
    host: &mut dyn ModHostBridge,
    bus: &EventBus,
) -> Result<FabricRunReport, Vec<GraphError>> {
    let plan = env.resolve_for_side(side)?;
    let by_id: BTreeMap<&str, &FabricMod> = env
        .mods
        .iter()
        .filter(|m| m.manifest.supports_side(side))
        .map(|m| (m.manifest.id.as_str(), m))
        .collect();

    let mut report = FabricRunReport {
        order: plan.order.clone(),
        warnings: plan.warnings.clone(),
        ..Default::default()
    };
    let mut registry = RegistryPlan::new();
    let mut cond_ctx = ConditionContext::for_env(env, side);

    for id in &plan.order {
        let Some(m) = by_id.get(id.as_str()) else {
            continue;
        };
        if !m.is_data_only() {
            let reason = match m.native_support() {
                super::runtime::NativeSupport::RequiresJvm => {
                    "contains Java entrypoints / mixins / accessWidener; requires JVM bridge to execute code"
                }
                super::runtime::NativeSupport::DataOnly => unreachable!(),
            };
            host.log(
                LogLevel::Warn,
                &format!("loader/fabric: '{id}' skipped: {reason}"),
            );
            report.skipped_jvm.push(id.clone());
            continue;
        }

        let mut failure: Option<String> = None;
        let mut added = 0usize;
        // registry_contains 能看到到目前为止已注册的方块/物品 id
        cond_ctx.include_registry_plan(&registry);
        for r in &m.recipes {
            let outcome = evaluate_resource_conditions(&r.json, &cond_ctx);
            if !outcome.passes {
                let reason = outcome
                    .reason
                    .unwrap_or_else(|| "load conditions failed".to_string());
                for w in &outcome.warnings {
                    host.log(
                        LogLevel::Warn,
                        &format!("loader/fabric: '{id}' {}: {w}", r.path),
                    );
                    report.warnings.push(format!("{id}: {}: {w}", r.path));
                }
                host.log(
                    LogLevel::Info,
                    &format!("loader/fabric: '{id}' recipe {} skipped: {reason}", r.path),
                );
                report
                    .skipped_conditions
                    .push(format!("{id}:{} ({reason})", r.path));
                continue;
            }
            match registry.add_recipe(&r.owner, &r.path, &r.json) {
                Ok(()) => added += 1,
                Err(e) => {
                    failure = Some(format!("recipe {}: {e}", r.path));
                    break;
                }
            }
        }
        if let Some(reason) = failure {
            host.log(
                LogLevel::Error,
                &format!("loader/fabric: '{id}' failed: {reason}"),
            );
            report.failed.push((id.clone(), reason));
            continue;
        }
        for phase in [Phase::PreInit, Phase::Init, Phase::PostInit] {
            let mut payload = PhaseEvent {
                mod_id: id.clone(),
                phase,
            };
            report.events_dispatched += bus.emit(phase.event_name(), &mut payload);
            report.phases_run += 1;
        }
        report.recipes_registered += added;
        host.log(
            LogLevel::Info,
            &format!("loader/fabric: '{id}' initialized (data-only, native)"),
        );
        report.loaded_data_only.push(id.clone());
    }

    // 失败传播：依赖了失败模组的已加载模组也撤下（与 loader::run 一致）
    if !report.failed.is_empty() {
        let mut failed_ids: BTreeSet<String> =
            report.failed.iter().map(|(id, _)| id.clone()).collect();
        loop {
            let mut newly = Vec::new();
            for m in env.mods_for_side(side) {
                let id = &m.manifest.id;
                if failed_ids.contains(id) {
                    continue;
                }
                if let Some(dep) = m.manifest.depends.keys().find(|d| failed_ids.contains(*d)) {
                    newly.push((id.clone(), dep.clone()));
                }
            }
            if newly.is_empty() {
                break;
            }
            for (id, dep) in newly {
                failed_ids.insert(id.clone());
                let reason = format!("depends on failed mod '{dep}'");
                host.log(
                    LogLevel::Error,
                    &format!("loader/fabric: '{id}' skipped: {reason}"),
                );
                report.loaded_data_only.retain(|x| x != &id);
                report.skipped_jvm.retain(|x| x != &id);
                report.failed.push((id, reason));
            }
        }
    }

    if let Err(e) = host.apply_registry(&registry) {
        host.log(
            LogLevel::Error,
            &format!("loader/fabric: host rejected registry: {e}"),
        );
        report.warnings.push(format!("host rejected registry: {e}"));
    }
    Ok(report)
}

/// 从 `FabricBuiltins` 取一份给 CLI/调用方参考的虚拟模组列表（名称, 版本）。
pub fn virtual_modules(builtins: &FabricBuiltins) -> Vec<(String, String)> {
    let mut out = vec![
        ("minecraft".to_string(), builtins.minecraft.clone()),
        ("fabricloader".to_string(), builtins.fabricloader.clone()),
        ("java".to_string(), builtins.java.clone()),
    ];
    if let Some(ver) = &builtins.fabric_api {
        out.push(("fabric-api".to_string(), ver.clone()));
        for m in &builtins.fabric_api_modules {
            out.push((m.clone(), builtins.fabric_api_module_version.clone()));
        }
    }
    out
}
