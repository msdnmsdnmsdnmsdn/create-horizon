//! Fabric API 资源条件（Resource Conditions）：数据文件根部的 `fabric:load_conditions` 数组。
//!
//! 官方文档列出的内置条件全部支持：
//! `fabric:true` / `fabric:false` / `fabric:not{value}` / `fabric:and{values}` / `fabric:or{values}` /
//! `fabric:all_mods_loaded{values}` / `fabric:any_mods_loaded{values}` /
//! `fabric:tags_populated{registry,values}` / `fabric:features_enabled{features}` /
//! `fabric:registry_contains{registry,values}`。
//!
//! 未知条件（例如模组自定义条件）无法在无 JVM 的情况下求值：按 Fabric 的行为该资源**不会加载**，
//! 同时给一条 warning 说明是哪个条件。

use super::datapack::TagIndex;
use super::runtime::FabricEnvironment;
use crate::manifest::Side;
use crate::registry::RegistryPlan;
use serde_json::Value;
use std::collections::BTreeSet;

/// 求值资源条件所需的环境快照。
#[derive(Clone, Debug, Default)]
pub struct ConditionContext {
    /// 已加载的模组 id（含 `provides` 别名与内置虚拟模组 `minecraft` / `fabricloader` / `java` / `fabric-api` 及模块）。
    pub loaded_mods: BTreeSet<String>,
    /// 合并后的标签表（`tags_populated` 用）。
    pub tags: TagIndex,
    /// 已启用的特性开关（默认只有 `minecraft:vanilla`）。
    pub features: BTreeSet<String>,
    /// 已注册的注册表 id（`registry_contains` 用；可用 `include_registry_plan` 填充）。
    pub registry_ids: BTreeSet<String>,
}

impl ConditionContext {
    /// 纯空上下文：没有已加载模组、没有标签、没有特性开关。
    pub fn empty() -> Self {
        Self::default()
    }

    /// 按一个 Fabric 环境（指定侧）构造上下文：
    /// - `loaded_mods`：该侧可见模组的 id + `provides` 别名 + 内置虚拟模组；
    /// - `tags`：按加载顺序合并的标签表；
    /// - `features`：`minecraft:vanilla`；
    /// - `registry_ids`：空，调用方用 `include_registry_plan` / `add_registry_ids` 补。
    pub fn for_env(env: &FabricEnvironment, side: Side) -> Self {
        let mut loaded_mods = BTreeSet::new();
        for m in env.mods_for_side(side) {
            loaded_mods.insert(m.manifest.id.clone());
            for p in &m.manifest.provides {
                loaded_mods.insert(p.clone());
            }
        }
        for (id, _) in super::run::virtual_modules(&env.builtins) {
            loaded_mods.insert(id);
        }
        let tags = TagIndex::merge(env, side).unwrap_or_default();
        let mut features = BTreeSet::new();
        features.insert("minecraft:vanilla".to_string());
        ConditionContext {
            loaded_mods,
            tags,
            features,
            registry_ids: BTreeSet::new(),
        }
    }

    pub fn add_loaded_mod(&mut self, id: impl Into<String>) -> &mut Self {
        self.loaded_mods.insert(id.into());
        self
    }

    pub fn add_feature(&mut self, feature: impl Into<String>) -> &mut Self {
        self.features.insert(feature.into());
        self
    }

    pub fn add_registry_ids<I, S>(&mut self, ids: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for id in ids {
            self.registry_ids.insert(id.into());
        }
        self
    }

    /// 把注册计划里已声明的方块/物品 id 加进 `registry_ids`。
    pub fn include_registry_plan(&mut self, plan: &RegistryPlan) -> &mut Self {
        for b in plan.blocks() {
            self.registry_ids.insert(b.id.clone());
        }
        for i in plan.items() {
            self.registry_ids.insert(i.id.clone());
        }
        self
    }
}

/// 一个 JSON 资源的条件求值结果。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ConditionOutcome {
    /// 是否应当加载该资源。
    pub passes: bool,
    /// 不加载的原因（`passes == false` 时给出）。
    pub reason: Option<String>,
    /// 求值过程中的 warning（未知/格式错误的条件等）。
    pub warnings: Vec<String>,
}

fn list_of_strings(obj: &Value, field: &str, ctx_name: &str) -> Result<Vec<String>, String> {
    let arr = obj
        .get(field)
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("{ctx_name}: missing \"{field}\" array"))?;
    let mut out = Vec::new();
    for (i, item) in arr.iter().enumerate() {
        match item.as_str() {
            Some(s) => out.push(s.to_string()),
            None => return Err(format!("{ctx_name}: \"{field}\"[{i}] must be a string")),
        }
    }
    Ok(out)
}

fn eval_condition(cond: &Value, ctx: &ConditionContext) -> Result<bool, String> {
    let obj = cond
        .as_object()
        .ok_or_else(|| "condition must be a JSON object".to_string())?;
    let id = obj
        .get("condition")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "condition object needs a string \"condition\" field".to_string())?;
    match id {
        "fabric:true" => Ok(true),
        "fabric:false" => Ok(false),
        "fabric:not" => {
            let inner = obj
                .get("value")
                .ok_or_else(|| "fabric:not needs \"value\"".to_string())?;
            Ok(!eval_condition(inner, ctx)?)
        }
        "fabric:and" | "fabric:or" => {
            let arr = obj
                .get("values")
                .and_then(|v| v.as_array())
                .ok_or_else(|| format!("{id} needs a \"values\" array"))?;
            let is_and = id == "fabric:and";
            let mut result = is_and; // and: true until a false; or: false until a true
            for item in arr {
                let v = eval_condition(item, ctx)?;
                if is_and && !v {
                    result = false;
                    break;
                }
                if !is_and && v {
                    result = true;
                    break;
                }
            }
            Ok(result)
        }
        "fabric:all_mods_loaded" => {
            let mods = list_of_strings(cond, "values", id)?;
            Ok(mods.iter().all(|m| ctx.loaded_mods.contains(m)))
        }
        "fabric:any_mods_loaded" => {
            let mods = list_of_strings(cond, "values", id)?;
            Ok(mods.iter().any(|m| ctx.loaded_mods.contains(m)))
        }
        "fabric:features_enabled" => {
            let features = list_of_strings(cond, "features", id)?;
            Ok(features.iter().all(|f| ctx.features.contains(f)))
        }
        "fabric:registry_contains" => {
            let _registry = obj
                .get("registry")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    "fabric:registry_contains needs a string \"registry\"".to_string()
                })?;
            let values = list_of_strings(cond, "values", id)?;
            Ok(values.iter().all(|v| ctx.registry_ids.contains(v)))
        }
        "fabric:tags_populated" => {
            let registry = obj
                .get("registry")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "fabric:tags_populated needs a string \"registry\"".to_string())?;
            let registry_local = registry.rsplit(':').next().unwrap_or(registry);
            let values = list_of_strings(cond, "values", id)?;
            Ok(values.iter().all(|raw| {
                let tag_id = raw.strip_prefix('#').unwrap_or(raw);
                match ctx.tags.tags.get(tag_id) {
                    Some(tag) => {
                        let reg_ok = tag.registry == registry_local
                            || tag.registry.ends_with(&format!("/{registry_local}"));
                        reg_ok && !tag.entries.is_empty()
                    }
                    None => false,
                }
            }))
        }
        other => Err(format!("unknown resource condition '{other}'")),
    }
}

/// 求值「第一个不满足的条件」：返回 `Ok(Some((条件 id, 原因)))`。
fn first_failure(root: &Value, ctx: &ConditionContext) -> Result<Option<String>, String> {
    let obj = root
        .as_object()
        .ok_or_else(|| "resource JSON root must be an object".to_string())?;
    let Some(conds) = obj.get("fabric:load_conditions") else {
        return Ok(None);
    };
    let arr = conds
        .as_array()
        .ok_or_else(|| "\"fabric:load_conditions\" must be an array".to_string())?;
    for item in arr {
        let id = item
            .get("condition")
            .and_then(|v| v.as_str())
            .unwrap_or("<invalid>")
            .to_string();
        match eval_condition(item, ctx) {
            Ok(true) => continue,
            Ok(false) => return Ok(Some(format!("condition '{id}' returned false"))),
            Err(e) => return Ok(Some(format!("condition '{id}' failed: {e}"))),
        }
    }
    Ok(None)
}

/// 对一份 JSON 资源求值其根部的 `fabric:load_conditions`。
/// 没有该字段 → 直接通过；有且全部为真 → 通过；否则给 `reason`（未知条件同时进 `warnings`）。
pub fn evaluate_resource_conditions(json: &str, ctx: &ConditionContext) -> ConditionOutcome {
    let value: Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => {
            let msg = format!("invalid JSON while evaluating resource conditions: {e}");
            return ConditionOutcome {
                passes: false,
                reason: Some(msg.clone()),
                warnings: vec![msg],
            };
        }
    };
    match first_failure(&value, ctx) {
        Ok(None) => ConditionOutcome {
            passes: true,
            reason: None,
            warnings: Vec::new(),
        },
        Ok(Some(reason)) => {
            let mut warnings = Vec::new();
            if reason.contains("unknown resource condition") || reason.contains("failed:") {
                warnings.push(format!("resource condition skipped the resource: {reason}"));
            }
            ConditionOutcome {
                passes: false,
                reason: Some(reason),
                warnings,
            }
        }
        Err(e) => ConditionOutcome {
            passes: false,
            reason: Some(format!("malformed fabric:load_conditions: {e}")),
            warnings: vec![format!("malformed fabric:load_conditions: {e}")],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fabric::datapack::TagResolved;

    fn ctx() -> ConditionContext {
        let mut ctx = ConditionContext::empty();
        ctx.add_loaded_mod("example-mod")
            .add_loaded_mod("fabric-api")
            .add_feature("minecraft:vanilla")
            .add_feature("minecraft:minecart_improvements")
            .add_registry_ids(["minecraft:cobblestone", "example-mod:gem"]);
        ctx.tags.tags.insert(
            "example-mod:smelly_items".to_string(),
            TagResolved {
                registry: "item".to_string(),
                entries: vec!["example-mod:something".to_string()],
                contributors: vec!["example-mod".to_string()],
                replaced_by: vec![],
            },
        );
        ctx.tags.tags.insert(
            "example-mod:empty_tag".to_string(),
            TagResolved {
                registry: "item".to_string(),
                ..Default::default()
            },
        );
        ctx
    }

    fn passes(json: &str, ctx: &ConditionContext) -> bool {
        evaluate_resource_conditions(json, ctx).passes
    }

    #[test]
    fn no_conditions_always_passes() {
        assert!(passes(r#"{"type":"minecraft:crafting_shapeless"}"#, &ctx()));
        // 空数组也通过
        assert!(passes(
            r#"{"fabric:load_conditions":[],"type":"x"}"#,
            &ctx()
        ));
    }

    #[test]
    fn boolean_operators_follow_docs_examples() {
        let c = ctx();
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:true"}]}"#,
            &c
        ));
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:false"}]}"#,
            &c
        ));
        // docs: not(true) fails
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:not","value":{"condition":"fabric:true"}}]}"#,
            &c
        ));
        // docs: or(true, not(true)) succeeds
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:or","values":[{"condition":"fabric:true"},{"condition":"fabric:not","value":{"condition":"fabric:true"}}]}]}"#,
            &c
        ));
        // docs: and(true, not(true)) fails
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:and","values":[{"condition":"fabric:true"},{"condition":"fabric:not","value":{"condition":"fabric:true"}}]}]}"#,
            &c
        ));
    }

    #[test]
    fn mods_features_registry_and_tags_conditions() {
        let c = ctx();
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:all_mods_loaded","values":["example-mod","another-mod"]}]}"#,
            &c
        ));
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:all_mods_loaded","values":["example-mod","fabric-api"]}]}"#,
            &c
        ));
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:any_mods_loaded","values":["another-mod","example-mod"]}]}"#,
            &c
        ));
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:features_enabled","features":["minecraft:vanilla","minecraft:minecart_improvements"]}]}"#,
            &c
        ));
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:features_enabled","features":["minecraft:bundles"]}]}"#,
            &c
        ));
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:registry_contains","registry":"minecraft:block","values":["minecraft:cobblestone"]}]}"#,
            &c
        ));
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:registry_contains","registry":"minecraft:block","values":["minecraft:bedrock"]}]}"#,
            &c
        ));
        // docs example: tags_populated with example-mod:smelly_items
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:item","values":["example-mod:smelly_items"]}]}"#,
            &c
        ));
        // 空标签不算 populated
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:item","values":["example-mod:empty_tag"]}]}"#,
            &c
        ));
        // 注册表不匹配也不算
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:block","values":["example-mod:smelly_items"]}]}"#,
            &c
        ));
    }

    #[test]
    fn unknown_or_malformed_conditions_skip_with_warning() {
        let c = ctx();
        let out = evaluate_resource_conditions(
            r#"{"fabric:load_conditions":[{"condition":"example-mod:date_matches","day":1,"month":4}]}"#,
            &c,
        );
        assert!(!out.passes);
        assert!(out
            .reason
            .as_deref()
            .unwrap()
            .contains("unknown resource condition"));
        assert_eq!(out.warnings.len(), 1);

        let bad = evaluate_resource_conditions(r#"{"fabric:load_conditions":"nope"}"#, &c);
        assert!(!bad.passes);
        assert!(bad.reason.as_deref().unwrap().contains("must be an array"));

        let broken = evaluate_resource_conditions(
            r#"{"fabric:load_conditions":[{"condition":"fabric:not"}]}"#,
            &c,
        );
        assert!(!broken.passes);
        assert!(broken
            .reason
            .as_deref()
            .unwrap()
            .contains("needs \"value\""));
    }

    #[test]
    fn tag_def_and_merge_are_used_by_tags_populated() {
        use super::super::datapack::TagResolved;

        let mut tags = TagIndex::default();
        tags.tags.insert(
            "x:gems".into(),
            TagResolved {
                registry: "item".into(),
                entries: vec!["x:ruby".into()],
                contributors: vec!["x".into()],
                replaced_by: vec![],
            },
        );
        tags.tags.insert(
            "x:empty".into(),
            TagResolved {
                registry: "item".into(),
                entries: vec![],
                contributors: vec!["x".into()],
                replaced_by: vec![],
            },
        );
        let mut c = ConditionContext::empty();
        c.tags = tags;

        // registry 写全名（minecraft:item）或短名（item）都可以；values 允许带 # 前缀
        let full = r##"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:item","values":["x:gems","#x:gems"]}]}"##;
        assert!(passes(full, &c));
        let short = r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"item","values":["x:gems"]}]}"#;
        assert!(passes(short, &c));
        // 注册表不匹配 / 标签不存在 / 标签为空 → 不满足
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:block","values":["x:gems"]}]}"#,
            &c
        ));
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:item","values":["x:missing"]}]}"#,
            &c
        ));
        assert!(!passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:tags_populated","registry":"minecraft:item","values":["x:empty"]}]}"#,
            &c
        ));
    }

    #[test]
    fn include_registry_plan_populates_registry_ids() {
        let mut plan = RegistryPlan::new();
        plan.add_item("example-mod:gem", "minecraft:iron_ingot")
            .unwrap();
        let mut c = ConditionContext::empty();
        c.include_registry_plan(&plan);
        assert!(passes(
            r#"{"fabric:load_conditions":[{"condition":"fabric:registry_contains","registry":"minecraft:item","values":["example-mod:gem"]}]}"#,
            &c
        ));
    }
}
