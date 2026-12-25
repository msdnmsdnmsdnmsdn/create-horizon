//! 发现模组目录 → 解析依赖图 → 按序跑生命周期（PreInit / Init / PostInit），
//! 每个阶段在事件总线上广播 `loader.<phase>`，并让模组通过 `HorizonMod` 入口注册内容。

use crate::bridge::{LogLevel, ModHostBridge};
use crate::events::EventBus;
use crate::graph::{resolve, GraphError, LoadPlan};
use crate::manifest::{Manifest, ManifestError, MANIFEST_FILE};
use crate::registry::RegistryPlan;
use crate::version::Version;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    PreInit,
    Init,
    PostInit,
}

impl Phase {
    pub fn event_name(self) -> &'static str {
        match self {
            Phase::PreInit => "loader.pre_init",
            Phase::Init => "loader.init",
            Phase::PostInit => "loader.post_init",
        }
    }
}

/// 阶段事件负载：`bus.on("loader.init", ...)` 能拿到它。
#[derive(Clone, Debug)]
pub struct PhaseEvent {
    pub mod_id: String,
    pub phase: Phase,
}

#[derive(Clone, Debug)]
pub struct DiscoveredMod {
    pub manifest: Manifest,
    /// 模组所在目录（单个 json 清单时为其父目录）
    pub dir: PathBuf,
    /// 清单文件路径
    pub manifest_path: PathBuf,
}

#[derive(Debug)]
pub enum DiscoverError {
    Io(PathBuf, String),
    BadManifest(PathBuf, ManifestError),
}

impl std::fmt::Display for DiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoverError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            DiscoverError::BadManifest(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

impl std::error::Error for DiscoverError {}

/// 扫描 `dir`：支持 `<dir>/<mod>/horizon.mod.json` 与 `<dir>/<mod>.json` 两种布局。
pub fn discover(dir: &Path) -> Result<Vec<DiscoveredMod>, DiscoverError> {
    let mut out = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| DiscoverError::Io(dir.to_path_buf(), e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| DiscoverError::Io(dir.to_path_buf(), e.to_string()))?;
        let path = entry.path();
        if path.is_dir() {
            let manifest_path = path.join(MANIFEST_FILE);
            if manifest_path.is_file() {
                let manifest = Manifest::from_path(&manifest_path)
                    .map_err(|e| DiscoverError::BadManifest(manifest_path.clone(), e))?;
                out.push(DiscoveredMod {
                    manifest,
                    dir: path,
                    manifest_path,
                });
            }
        } else if path.extension().is_some_and(|e| e == "json") {
            let manifest = Manifest::from_path(&path)
                .map_err(|e| DiscoverError::BadManifest(path.clone(), e))?;
            let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            out.push(DiscoveredMod {
                manifest,
                dir,
                manifest_path: path,
            });
        }
    }
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(out)
}

/// 模组入口：对应 Fabric 的 `ModInitializer` / NeoForge 的 `@Mod` 类。
pub trait HorizonMod: Send + Sync {
    /// 注册方块/物品/配方（写进暂存表，或直接调上下文里的帮助方法）。
    fn on_register(&self, ctx: &mut ModContext<'_>) -> Result<(), String> {
        let _ = ctx;
        Ok(())
    }
    /// 生命周期回调：PreInit / Init / PostInit。
    fn on_phase(&self, phase: Phase, ctx: &mut ModContext<'_>) -> Result<(), String> {
        let _ = (phase, ctx);
        Ok(())
    }
}

pub struct ModContext<'a> {
    pub mod_id: &'a str,
    pub registry: &'a mut RegistryPlan,
}

impl ModContext<'_> {
    pub fn block(&mut self, id: &str, template: &str) -> Result<(), String> {
        self.registry.add_block(id, template).map_err(|e| e.to_string())
    }
    pub fn item(&mut self, id: &str, template: &str) -> Result<(), String> {
        self.registry.add_item(id, template).map_err(|e| e.to_string())
    }
    pub fn recipe(&mut self, path: &str, json: &str) -> Result<(), String> {
        self.registry
            .add_recipe(self.mod_id, path, json)
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug, Default)]
pub struct LoadReport {
    pub order: Vec<String>,
    pub loaded: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub phases_run: usize,
    pub events_dispatched: usize,
}

/// 跑完整加载流程。单模组失败会被记录并跳过它后面的阶段，其余模组继续。
pub fn run(
    engine_version: Option<&Version>,
    mods: &[DiscoveredMod],
    catalog: &HashMap<String, Box<dyn HorizonMod>>,
    host: &mut dyn ModHostBridge,
    bus: &EventBus,
) -> Result<LoadReport, Vec<GraphError>> {
    let sources: BTreeMap<String, String> = mods
        .iter()
        .map(|m| (m.manifest.id.clone(), m.manifest_path.display().to_string()))
        .collect();
    let manifests: Vec<Manifest> = mods.iter().map(|m| m.manifest.clone()).collect();
    let plan: LoadPlan = resolve(&manifests, engine_version, &sources)?;
    let by_id: BTreeMap<&str, &DiscoveredMod> =
        mods.iter().map(|m| (m.manifest.id.as_str(), m)).collect();

    let mut report = LoadReport {
        order: plan.order.clone(),
        warnings: plan.warnings.clone(),
        ..Default::default()
    };
    let mut registry = RegistryPlan::new();

    for id in &plan.order {
        let Some(found) = by_id.get(id.as_str()) else {
            continue;
        };
        let entry = found
            .manifest
            .entrypoints
            .main
            .first()
            .or_else(|| found.manifest.entrypoints.server.first())
            .or_else(|| found.manifest.entrypoints.client.first());
        let Some(entry_name) = entry else {
            let msg = "no entrypoint declared (entrypoints.main/server/client all empty)".to_string();
            host.log(LogLevel::Error, &format!("loader: '{id}' failed: {msg}"));
            report.failed.push((id.clone(), msg));
            continue;
        };
        let Some(module) = catalog.get(entry_name) else {
            let msg = format!("entrypoint '{entry_name}' not found in catalog");
            host.log(LogLevel::Error, &format!("loader: '{id}' failed: {msg}"));
            report.failed.push((id.clone(), msg));
            continue;
        };

        let mut failure: Option<String> = None;
        {
            let mut ctx = ModContext {
                mod_id: id,
                registry: &mut registry,
            };
            if let Err(e) = module.on_register(&mut ctx) {
                failure = Some(format!("on_register: {e}"));
            }
            for phase in [Phase::PreInit, Phase::Init, Phase::PostInit] {
                if failure.is_some() {
                    break;
                }
                let mut payload = PhaseEvent {
                    mod_id: id.clone(),
                    phase,
                };
                report.events_dispatched += bus.emit(phase.event_name(), &mut payload);
                report.phases_run += 1;
                if let Err(e) = module.on_phase(phase, &mut ctx) {
                    failure = Some(format!("on_phase {phase:?}: {e}"));
                }
            }
        }
        match failure {
            None => {
                host.log(LogLevel::Info, &format!("loader: '{id}' initialized"));
                report.loaded.push(id.clone());
            }
            Some(reason) => {
                host.log(LogLevel::Error, &format!("loader: '{id}' failed: {reason}"));
                report.failed.push((id.clone(), reason));
            }
        }
    }

    // 把暂存注册表交给宿主
    if let Err(e) = host.apply_registry(&registry) {
        host.log(LogLevel::Error, &format!("loader: host rejected registry: {e}"));
        report.warnings.push(format!("host rejected registry: {e}"));
    }
    Ok(report)
}
