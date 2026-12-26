//! Fabric 模组元数据校验：入口点类是否存在、mixin 配置解析、accessWidener 解析。
//!
//! 这里只做**静态检查**（不依赖 JVM）：
//! - 入口点类是否在 jar/目录里（Fabric 加载器启动时找不到入口点类会直接报错）。
//! - mixin 配置 JSON 是否合法、声明了哪些 target 的 mixin 类和注入器数量。
//! - accessWidener 头部（版本、命名空间）与每条 class/method/field 条目是否合法。

use super::metadata::FabricModJson;
use serde_json::Value;

/// 把 Fabric 入口点字符串转成 class 文件路径。
/// 支持 `com.example.Mod`、`com.example.Mod::method`（方法引用入口点）和内部类 `Outer$Inner`。
pub fn entrypoint_class_path(value: &str) -> Option<String> {
    let class = value.split("::").next().unwrap_or("").trim();
    if class.is_empty() {
        return None;
    }
    if !class
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$'))
    {
        return None;
    }
    let path = class.replace('.', "/");
    if path.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..") {
        return None;
    }
    Some(format!("{path}.class"))
}

/// 返回声明了但不在模组里（没有 `.class` 文件）的入口点（原始 value）。
pub fn missing_entrypoint_classes(
    metadata: &FabricModJson,
    has_class: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut missing = Vec::new();
    for (key, entry) in metadata.all_entrypoints() {
        // 非 Java 语言适配器的入口点不是 JVM 类（如 Kotlin/Scala 适配器仍编译成 class，
        // 但自定义适配器可能指向非类资源），只检查默认/Java 适配器。
        if let Some(adapter) = entry.adapter() {
            if adapter != "default" && adapter != "java" {
                continue;
            }
        }
        let value = entry.value();
        let Some(path) = entrypoint_class_path(value) else {
            missing.push(format!("{key}: {value} (invalid class name)"));
            continue;
        };
        if !has_class(&path) {
            missing.push(format!("{key}: {} ({path} not found)", value));
        }
    }
    missing
}

// ---------------------------------------------------------------------------
// Mixin 配置
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixinConfigInfo {
    /// 配置文件名（如 `mymod.mixins.json`）。
    pub config: String,
    pub required: bool,
    pub package: Option<String>,
    pub compatibility_level: Option<String>,
    pub refmap: Option<String>,
    pub mixins: Vec<String>,
    pub client: Vec<String>,
    pub server: Vec<String>,
    /// 声明的注入器数量（`injectors.defaultRequire` 及各类计数对象的总和；没有则 0）。
    pub injectors: usize,
}

impl MixinConfigInfo {
    pub fn class_count(&self) -> usize {
        self.mixins.len() + self.client.len() + self.server.len()
    }
    /// 全部 mixin 类名（带 package 前缀）。
    pub fn full_class_names(&self) -> Vec<String> {
        let prefix = self.package.as_deref().map(|p| format!("{p}.")).unwrap_or_default();
        let mut out = Vec::new();
        for rel in self.mixins.iter().chain(&self.client).chain(&self.server) {
            out.push(format!("{prefix}{rel}"));
        }
        out
    }
}

fn string_list(v: &Value, field: &str, config: &str) -> Result<Vec<String>, String> {
    match v.get(field) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for (i, item) in items.iter().enumerate() {
                match item.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => {
                        return Err(format!(
                            "{config}: \"{field}\"[{i}] is not a string"
                        ))
                    }
                }
            }
            Ok(out)
        }
        Some(_) => Err(format!("{config}: \"{field}\" must be an array of strings")),
    }
}

/// 解析一个 mixin 配置文件（Mixin `*.mixins.json`）。
pub fn parse_mixin_config(config_name: &str, text: &str) -> Result<MixinConfigInfo, String> {
    let v: Value = serde_json::from_str(text)
        .map_err(|e| format!("{config_name}: invalid mixin config JSON: {e}"))?;
    if !v.is_object() {
        return Err(format!("{config_name}: mixin config must be a JSON object"));
    }
    let str_field = |field: &str| -> Result<Option<String>, String> {
        match v.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("{config_name}: \"{field}\" must be a string")),
        }
    };
    let required = match v.get("required") {
        None | Some(Value::Null) => true, // Mixin 默认 required=true
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(format!("{config_name}: \"required\" must be a boolean")),
    };
    let package = str_field("package")?;
    let compatibility_level = str_field("compatibilityLevel")?;
    let refmap = str_field("refmap")?;
    let mixins = string_list(&v, "mixins", config_name)?;
    let client = string_list(&v, "client", config_name)?;
    let server = string_list(&v, "server", config_name)?;
    let injectors = match v.get("injectors") {
        Some(Value::Object(map)) => map
            .values()
            .filter(|x| x.is_number())
            .count(),
        Some(Value::Null) | None => 0,
        Some(_) => return Err(format!("{config_name}: \"injectors\" must be an object")),
    };
    if package.as_deref() == Some("") {
        return Err(format!("{config_name}: \"package\" is empty"));
    }
    Ok(MixinConfigInfo {
        config: config_name.to_string(),
        required,
        package,
        compatibility_level,
        refmap,
        mixins,
        client,
        server,
        injectors,
    })
}

// ---------------------------------------------------------------------------
// Access Widener
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AccessWidenerInfo {
    /// `v1` / `v2`。
    pub version: String,
    /// `named` / `official` / `intermediary`。
    pub namespace: String,
    pub classes: usize,
    pub methods: usize,
    pub fields: usize,
}

impl AccessWidenerInfo {
    pub fn total(&self) -> usize {
        self.classes + self.methods + self.fields
    }
}

/// 解析 accessWidener 文件（`accessWidener v2 named` 头 + 若干 `accessible class ...` 行）。
pub fn parse_access_widener(text: &str) -> Result<AccessWidenerInfo, String> {
    let mut header: Option<(String, String)> = None;
    let mut info = AccessWidenerInfo::default();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = idx + 1;
        let parts: Vec<&str> = line.split_whitespace().collect();
        if header.is_none() {
            if parts.len() != 3 || parts[0] != "accessWidener" {
                return Err(format!(
                    "line {line_no}: expected header 'accessWidener <v1|v2> <named|official|intermediary>', got '{line}'"
                ));
            }
            match parts[1] {
                "v1" | "v2" => {}
                other => return Err(format!("line {line_no}: unsupported accessWidener version '{other}'")),
            }
            match parts[2] {
                "named" | "official" | "intermediary" => {}
                other => return Err(format!("line {line_no}: unknown namespace '{other}'")),
            }
            header = Some((parts[1].to_string(), parts[2].to_string()));
            info.version = parts[1].to_string();
            info.namespace = parts[2].to_string();
            continue;
        }
        let access = parts[0];
        if !matches!(access, "accessible" | "extendable" | "mutable") {
            return Err(format!(
                "line {line_no}: unknown access type '{access}' (expected accessible/extendable/mutable)"
            ));
        }
        let kind = parts.get(1).copied().unwrap_or("");
        match kind {
            "class" => {
                if parts.len() != 3 {
                    return Err(format!("line {line_no}: class target needs '<access> class <class>'"));
                }
                info.classes += 1;
            }
            "method" => {
                if parts.len() != 5 {
                    return Err(format!(
                        "line {line_no}: method target needs '<access> method <class> <name> <desc>'"
                    ));
                }
                info.methods += 1;
            }
            "field" => {
                if parts.len() != 4 {
                    return Err(format!(
                        "line {line_no}: field target needs '<access> field <class> <name>'"
                    ));
                }
                info.fields += 1;
            }
            other => {
                return Err(format!(
                    "line {line_no}: unknown target kind '{other}' (expected class/method/field)"
                ))
            }
        }
    }
    if header.is_none() {
        return Err("empty accessWidener file (missing header)".to_string());
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrypoint_paths() {
        assert_eq!(
            entrypoint_class_path("com.example.Mod"),
            Some("com/example/Mod.class".to_string())
        );
        assert_eq!(
            entrypoint_class_path("com.example.Mod::init"),
            Some("com/example/Mod.class".to_string())
        );
        assert_eq!(
            entrypoint_class_path("com.example.Outer$Inner"),
            Some("com/example/Outer$Inner.class".to_string())
        );
        assert_eq!(entrypoint_class_path("../evil"), None);
        assert_eq!(entrypoint_class_path(""), None);
    }

    #[test]
    fn mixin_config_parses_lists_and_defaults() {
        let text = r#"{
            "required": true,
            "package": "com.example.mixin",
            "compatibilityLevel": "JAVA_21",
            "refmap": "example.refmap.json",
            "mixins": ["CommonMixin"],
            "client": ["ClientMixin1", "ClientMixin2"],
            "server": ["ServerMixin"],
            "injectors": { "defaultRequire": 1, "maxShiftBy": 5 }
        }"#;
        let info = parse_mixin_config("example.mixins.json", text).unwrap();
        assert!(info.required);
        assert_eq!(info.package.as_deref(), Some("com.example.mixin"));
        assert_eq!(info.compatibility_level.as_deref(), Some("JAVA_21"));
        assert_eq!(info.class_count(), 4);
        assert_eq!(info.injectors, 2);
        assert_eq!(
            info.full_class_names()[0],
            "com.example.mixin.CommonMixin".to_string()
        );
    }

    #[test]
    fn mixin_required_defaults_true_and_bad_input_fails() {
        let info = parse_mixin_config("a.json", r#"{"mixins": []}"#).unwrap();
        assert!(info.required);
        assert!(parse_mixin_config("a.json", "{ not json").is_err());
        assert!(parse_mixin_config("a.json", r#"{"mixins": "nope"}"#).is_err());
    }

    #[test]
    fn access_widener_parses_and_counts() {
        let text = "accessWidener v2 named\n\
                    accessible class net/minecraft/foo/Bar\n\
                    accessible method net/minecraft/foo/Bar baz (I)V\n\
                    extendable field net/minecraft/foo/Bar qux\n\
                    # comment\n\n\
                    mutable method net/minecraft/foo/Bar qux ()V\n";
        let info = parse_access_widener(text).unwrap();
        assert_eq!(info.version, "v2");
        assert_eq!(info.namespace, "named");
        assert_eq!((info.classes, info.methods, info.fields), (1, 2, 1));
        assert_eq!(info.total(), 4);
    }

    #[test]
    fn access_widener_rejects_bad_header_and_lines() {
        assert!(parse_access_widener("").is_err());
        assert!(parse_access_widener("accessWidener v9 named").is_err());
        assert!(parse_access_widener("accessWidener v2 weird").is_err());
        assert!(parse_access_widener("accessWidener v2 named\nweird class a/B").is_err());
        assert!(parse_access_widener("accessWidener v2 named\naccessible method a/B c").is_err());
        assert!(parse_access_widener("accessWidener v2 named\naccessible field a/B").is_err());
    }
}
