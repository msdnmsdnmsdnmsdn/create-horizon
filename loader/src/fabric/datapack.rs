//! Fabric 模组的数据/资源扫描：`data/` 与 `assets/` 分类统计、JSON 合法性校验、语言键统计、
//! 标签（`data/<ns>/tags/<registry>/...`）解析与跨模组合并（Fabric 标签是合并语义：默认追加条目，
//! `"replace": true` 才会清空前值）。

use super::runtime::FabricEnvironment;
use crate::graph::GraphError;
use crate::manifest::Side;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagDef {
    /// 形如 `mymod:mineable/pickaxe`（对应 `#mymod:mineable/pickaxe`）。
    pub id: String,
    /// 注册表名（`block` / `item` / `entity_type` / `fluid` / ...）。
    pub registry: String,
    pub replace: bool,
    /// 条目 id（字符串条目或 `{ "id": "...", "required": ... }` 对象条目里的 id）。
    pub entries: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PayloadSummary {
    /// `data/` 分类计数（`recipe` / `loot_table` / `tags` / `advancement` / `function` / ...）。
    pub data_categories: BTreeMap<String, usize>,
    /// `assets/` 分类计数（`lang` / `model` / `blockstate` / `texture` / `sound` / ...）。
    pub asset_categories: BTreeMap<String, usize>,
    /// 语言代码 → 翻译键数量（`en_us` → 12）。
    pub languages: BTreeMap<String, usize>,
    /// 该模组声明的标签。
    pub tags: Vec<TagDef>,
    /// 校验失败的 JSON（`路径: 错误`）。
    pub invalid_json: Vec<String>,
    /// 实际做过 JSON 解析的文件数。
    pub json_checked: usize,
    /// 带 `fabric:load_conditions` 的资源（官方默认支持的 5 类：recipe / advancement / loot_table /
    /// predicate / item_modifier），元素为 `(分类, "ns:路径")`。
    pub conditional_resources: Vec<(String, String)>,
    /// 在不支持资源条件的分类里出现 `fabric:load_conditions`（Fabric API 默认只在这些 5 类里生效，
    /// 其余位置的字段会被当作未知字段忽略）。
    pub unsupported_conditions: Vec<String>,
}

impl PayloadSummary {
    pub fn total_data(&self) -> usize {
        self.data_categories.values().sum()
    }
    pub fn total_assets(&self) -> usize {
        self.asset_categories.values().sum()
    }
}

/// `data/<ns>/` 之后的相对路径 → 分类键（不区分单复数旧目录名）。
pub fn classify_data_path(rest: &str) -> &'static str {
    let kind = rest.split('/').next().unwrap_or("");
    match kind {
        "recipe" | "recipes" => "recipe",
        "loot_table" | "loot_tables" => "loot_table",
        "tags" | "tag" => "tags",
        "advancement" | "advancements" => "advancement",
        "function" | "functions" => "function",
        "predicate" | "predicates" => "predicate",
        "item_modifier" | "item_modifiers" => "item_modifier",
        "loot_modifier" | "loot_modifiers" => "loot_modifier",
        "structure" | "structures" => "structure",
        "worldgen" => "worldgen",
        "dimension" | "dimension_type" => "dimension",
        "enchantment" | "enchantments" => "enchantment",
        "damage_type" => "damage_type",
        "banner_pattern" => "banner_pattern",
        "instrument" => "instrument",
        "jukebox_song" => "jukebox_song",
        "painting_variant" => "painting_variant",
        "trim_pattern" => "trim_pattern",
        "trim_material" => "trim_material",
        _ => "other",
    }
}

/// `assets/<ns>/` 之后的相对路径 → 分类键。
pub fn classify_asset_path(rest: &str) -> &'static str {
    if rest == "sounds.json" || rest.starts_with("sounds/") {
        return "sound";
    }
    let kind = rest.split('/').next().unwrap_or("");
    match kind {
        "lang" => "lang",
        "models" => "model",
        "blockstates" => "blockstate",
        "textures" => "texture",
        "shaders" => "shader",
        "font" => "font",
        "particles" => "particle",
        "atlases" => "atlas",
        _ => "other",
    }
}

/// `data/<ns>/tags/<registry>/<path>.json` → `(registry, id)`。
pub fn parse_tag_location(ns: &str, rest_after_tags: &str) -> Option<(String, String)> {
    let path = rest_after_tags.strip_suffix(".json")?;
    let (registry, name) = path.split_once('/')?;
    if registry.is_empty() || name.is_empty() {
        return None;
    }
    Some((registry.to_string(), format!("{ns}:{name}")))
}

fn parse_tag_json(id: &str, registry: &str, text: &str) -> Result<TagDef, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    let obj = v
        .as_object()
        .ok_or_else(|| "tag file must be a JSON object".to_string())?;
    let replace = match obj.get("replace") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("\"replace\" must be a boolean".to_string()),
    };
    let values = obj
        .get("values")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "tag file needs a \"values\" array".to_string())?;
    let mut entries = Vec::new();
    for (i, item) in values.iter().enumerate() {
        match item {
            Value::String(s) => entries.push(s.clone()),
            Value::Object(map) => match map.get("id").and_then(|x| x.as_str()) {
                Some(s) => entries.push(s.to_string()),
                None => return Err(format!("\"values\"[{i}] object needs string \"id\"")),
            },
            _ => return Err(format!("\"values\"[{i}] must be a string or {{id}} object")),
        }
    }
    Ok(TagDef {
        id: id.to_string(),
        registry: registry.to_string(),
        replace,
        entries,
    })
}

/// 该路径是否需要读取文本来做校验/解析。
fn needs_read(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("data/") {
        let _ = rest;
        if path.ends_with(".json") {
            return true;
        }
        // 标签/配方等都在 json；.mcfunction 不需要读取
        return false;
    }
    if let Some(rest) = path.strip_prefix("assets/") {
        // assets/<ns>/...
        let after_ns = rest.split_once('/').map(|(_, r)| r).unwrap_or("");
        let cat = classify_asset_path(after_ns);
        return matches!(cat, "lang" | "model" | "blockstate") && path.ends_with(".json")
            || path.ends_with("/sounds.json")
            || path == "sounds.json";
    }
    false
}

/// 扫描一个模组的全部相对路径（`data/...`、`assets/...`），`read` 读取文本内容（失败返回 None）。
pub fn scan_payload<R>(paths: &[String], mut read: R) -> (PayloadSummary, Vec<String>)
where
    R: FnMut(&str) -> Option<String>,
{
    let mut summary = PayloadSummary::default();
    let mut warnings: Vec<String> = Vec::new();

    for path in paths {
        if let Some(rest) = path.strip_prefix("data/") {
            let Some((ns, after_ns)) = rest.split_once('/') else {
                continue;
            };
            let cat = classify_data_path(after_ns);
            *summary.data_categories.entry(cat.to_string()).or_default() += 1;
            if !needs_read(path) {
                continue;
            }
            let Some(text) = read(path) else {
                warnings.push(format!("{path}: unreadable"));
                continue;
            };
            summary.json_checked += 1;
            if cat == "tags" {
                let after_tags = after_ns.split_once('/').map(|(_, r)| r).unwrap_or(after_ns);
                if let Some((registry, id)) = parse_tag_location(ns, after_tags) {
                    match parse_tag_json(&id, &registry, &text) {
                        Ok(tag) => summary.tags.push(tag),
                        Err(e) => {
                            let msg = format!("{path}: {e}");
                            summary.invalid_json.push(msg.clone());
                            warnings.push(msg);
                        }
                    }
                } else {
                    let msg = format!("{path}: malformed tag path (expected data/<ns>/tags/<registry>/<name>.json)");
                    summary.invalid_json.push(msg.clone());
                    warnings.push(msg);
                }
            } else {
                match serde_json::from_str::<Value>(&text) {
                    Ok(v) => {
                        // 资源条件（fabric:load_conditions）只允许出现在 5 类资源的 JSON 根对象
                        let has_conditions = v
                            .as_object()
                            .is_some_and(|o| o.contains_key("fabric:load_conditions"));
                        if has_conditions {
                            if matches!(
                                cat,
                                "recipe"
                                    | "advancement"
                                    | "loot_table"
                                    | "predicate"
                                    | "item_modifier"
                            ) {
                                summary
                                    .conditional_resources
                                    .push((cat.to_string(), format!("{ns}:{after_ns}")));
                            } else {
                                let msg = format!(
                                    "{path}: fabric:load_conditions is not supported in '{cat}' resources (only recipes, advancements, loot tables, predicates and item modifiers)"
                                );
                                summary.unsupported_conditions.push(msg.clone());
                                warnings.push(msg);
                            }
                        }
                    }
                    Err(e) => {
                        let msg = format!("{path}: invalid JSON: {e}");
                        summary.invalid_json.push(msg.clone());
                        warnings.push(msg);
                    }
                }
            }
        } else if let Some(rest) = path.strip_prefix("assets/") {
            let Some((ns, after_ns)) = rest.split_once('/') else {
                continue;
            };
            let cat = classify_asset_path(after_ns);
            *summary.asset_categories.entry(cat.to_string()).or_default() += 1;
            if cat == "lang" && after_ns.starts_with("lang/") && after_ns.ends_with(".json") {
                let code = after_ns
                    .trim_start_matches("lang/")
                    .trim_end_matches(".json");
                match read(path) {
                    Some(text) => {
                        summary.json_checked += 1;
                        match serde_json::from_str::<Value>(&text) {
                            Ok(Value::Object(map)) => {
                                let mut keys = 0usize;
                                let mut bad = false;
                                for (k, v) in &map {
                                    if v.is_string() {
                                        keys += 1;
                                    } else {
                                        bad = true;
                                        warnings.push(format!(
                                            "{path}: lang key '{k}' is not a string"
                                        ));
                                    }
                                }
                                *summary.languages.entry(code.to_string()).or_default() += keys;
                                let _ = bad;
                            }
                            Ok(_) => {
                                let msg = format!("{path}: lang file must be a JSON object");
                                summary.invalid_json.push(msg.clone());
                                warnings.push(msg);
                            }
                            Err(e) => {
                                let msg = format!("{path}: invalid JSON: {e}");
                                summary.invalid_json.push(msg.clone());
                                warnings.push(msg);
                            }
                        }
                    }
                    None => warnings.push(format!("{path}: unreadable")),
                }
            } else if needs_read(path) && path.ends_with(".json") {
                if let Some(text) = read(path) {
                    summary.json_checked += 1;
                    if let Err(e) = serde_json::from_str::<Value>(&text) {
                        let msg = format!("{path}: invalid JSON: {e}");
                        summary.invalid_json.push(msg.clone());
                        warnings.push(msg);
                    }
                } else {
                    warnings.push(format!("{path}: unreadable"));
                }
            }
            let _ = ns;
        }
    }
    (summary, warnings)
}

/// 跨模组合并后的标签表。
#[derive(Clone, Debug, Default)]
pub struct TagResolved {
    pub registry: String,
    pub entries: Vec<String>,
    /// 贡献过该标签的模组（按加载顺序）。
    pub contributors: Vec<String>,
    /// 用 `"replace": true` 覆盖过该标签的模组。
    pub replaced_by: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TagIndex {
    pub tags: BTreeMap<String, TagResolved>,
}

impl TagIndex {
    /// 按当前 side 的依赖加载顺序合并全部模组的标签。
    pub fn merge(env: &FabricEnvironment, side: Side) -> Result<Self, Vec<GraphError>> {
        let plan = env.resolve_for_side(side)?;
        let by_id: BTreeMap<&str, &super::runtime::FabricMod> = env
            .mods
            .iter()
            .filter(|m| m.manifest.supports_side(side))
            .map(|m| (m.manifest.id.as_str(), m))
            .collect();
        let mut index = TagIndex::default();
        for id in &plan.order {
            let Some(m) = by_id.get(id.as_str()) else {
                continue;
            };
            for tag in &m.payload.tags {
                let entry = index
                    .tags
                    .entry(tag.id.clone())
                    .or_insert_with(|| TagResolved {
                        registry: tag.registry.clone(),
                        ..Default::default()
                    });
                if tag.replace {
                    entry.entries.clear();
                    entry.replaced_by.push(m.manifest.id.clone());
                }
                for e in &tag.entries {
                    if !entry.entries.contains(e) {
                        entry.entries.push(e.clone());
                    }
                }
                if entry.contributors.last().map(String::as_str) != Some(m.manifest.id.as_str()) {
                    entry.contributors.push(m.manifest.id.clone());
                }
            }
        }
        Ok(index)
    }

    pub fn total_entries(&self) -> usize {
        self.tags.values().map(|t| t.entries.len()).sum()
    }

    pub fn summary_lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "tags: {} tag(s), {} total entr{}",
            self.tags.len(),
            self.total_entries(),
            if self.total_entries() == 1 {
                "y"
            } else {
                "ies"
            }
        )];
        for (id, t) in &self.tags {
            let replaced = if t.replaced_by.is_empty() {
                String::new()
            } else {
                format!(" [replaced by {}]", t.replaced_by.join(", "))
            };
            lines.push(format!(
                "  #{} ({}, {} entries, from {}){replaced}",
                id,
                t.registry,
                t.entries.len(),
                t.contributors.join(" + ")
            ));
        }
        lines
    }
}

/// 给 CLI/文档展示的虚拟模组版本信息（聚合环境级统计）。
pub fn env_payload_totals(env: &FabricEnvironment) -> (usize, usize, usize) {
    let mut data = 0;
    let mut assets = 0;
    let mut invalid = 0;
    for m in &env.mods {
        data += m.payload.total_data();
        assets += m.payload.total_assets();
        invalid += m.payload.invalid_json.len();
    }
    (data, assets, invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn classifies_data_and_asset_paths() {
        assert_eq!(classify_data_path("recipe/foo.json"), "recipe");
        assert_eq!(classify_data_path("recipes/foo.json"), "recipe");
        assert_eq!(
            classify_data_path("loot_tables/blocks/x.json"),
            "loot_table"
        );
        assert_eq!(
            classify_data_path("tags/block/mineable/pickaxe.json"),
            "tags"
        );
        assert_eq!(classify_data_path("advancements/a.json"), "advancement");
        assert_eq!(classify_data_path("weird/thing.json"), "other");
        assert_eq!(classify_asset_path("lang/en_us.json"), "lang");
        assert_eq!(classify_asset_path("models/block/a.json"), "model");
        assert_eq!(classify_asset_path("textures/block/a.png"), "texture");
        assert_eq!(classify_asset_path("sounds.json"), "sound");
    }

    #[test]
    fn parses_tag_location() {
        assert_eq!(
            parse_tag_location("mymod", "block/mineable/pickaxe.json"),
            Some(("block".into(), "mymod:mineable/pickaxe".into()))
        );
        assert_eq!(parse_tag_location("mymod", "block.json"), None);
        assert_eq!(parse_tag_location("mymod", "block/x.txt"), None);
    }

    #[test]
    fn scans_payload_and_reports_invalid_json() {
        let list = paths(&[
            "data/mymod/recipe/a.json",
            "data/mymod/loot_table/chests/b.json",
            "data/mymod/tags/item/my_tag.json",
            "data/mymod/advancement/story/x.json",
            "assets/mymod/lang/en_us.json",
            "assets/mymod/lang/zh_cn.json",
            "assets/mymod/models/item/a.json",
            "assets/mymod/textures/item/a.png",
            "assets/mymod/sounds.json",
        ]);
        let mut scan = scan_payload(&list, |p| {
            match p {
            "data/mymod/recipe/a.json" => Some("{}".into()),
            "data/mymod/loot_table/chests/b.json" => Some("{ bad".into()),
            "data/mymod/tags/item/my_tag.json" => {
                Some(r#"{"replace":false,"values":["minecraft:stone",{"id":"mymod:foo","required":false}]}"#.into())
            }
            "data/mymod/advancement/story/x.json" => Some("{}".into()),
            "assets/mymod/lang/en_us.json" => Some(r#"{"item.mymod.a":"A","item.mymod.b":"B"}"#.into()),
            "assets/mymod/lang/zh_cn.json" => Some(r#"{"item.mymod.a":"甲"}"#.into()),
            "assets/mymod/models/item/a.json" => Some("{}".into()),
            "assets/mymod/sounds.json" => Some("{}".into()),
            _ => None,
        }
        });
        let summary = std::mem::take(&mut scan.0);
        let warnings = scan.1;
        assert_eq!(summary.data_categories.get("recipe"), Some(&1));
        assert_eq!(summary.data_categories.get("loot_table"), Some(&1));
        assert_eq!(summary.data_categories.get("tags"), Some(&1));
        assert_eq!(summary.data_categories.get("advancement"), Some(&1));
        assert_eq!(summary.asset_categories.get("lang"), Some(&2));
        assert_eq!(summary.asset_categories.get("model"), Some(&1));
        assert_eq!(summary.asset_categories.get("texture"), Some(&1));
        assert_eq!(summary.asset_categories.get("sound"), Some(&1));
        assert_eq!(summary.languages.get("en_us"), Some(&2));
        assert_eq!(summary.languages.get("zh_cn"), Some(&1));
        assert_eq!(summary.tags.len(), 1);
        assert_eq!(summary.tags[0].id, "mymod:my_tag");
        assert_eq!(summary.tags[0].registry, "item");
        assert_eq!(summary.tags[0].entries.len(), 2);
        assert_eq!(summary.invalid_json.len(), 1);
        assert!(summary.invalid_json[0].contains("loot_table"));
        assert_eq!(warnings.len(), 1);
    }
}
