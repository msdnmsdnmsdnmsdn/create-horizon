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
    if path
        .split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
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
        let prefix = self
            .package
            .as_deref()
            .map(|p| format!("{p}."))
            .unwrap_or_default();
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
                    None => return Err(format!("{config}: \"{field}\"[{i}] is not a string")),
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
        Some(Value::Object(map)) => map.values().filter(|x| x.is_number()).count(),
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
// Access Widener / Class Tweaker
// ---------------------------------------------------------------------------

/// 解析后的 access widener / class tweaker 文件（Fabric Loader 0.18 起统一叫 class tweaker，
/// 字段名仍沿用 `accessWidener`，旧文件的 `accessWidener` 头继续支持）。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AccessWidenerInfo {
    /// 头部关键字：`classTweaker` 或旧版 `accessWidener`。
    pub header: String,
    /// `v1` / `v2`（`extend-enum` 需要 v2）。
    pub version: String,
    /// `named` / `official` / `intermediary`。
    pub namespace: String,
    pub classes: usize,
    pub methods: usize,
    pub fields: usize,
    /// `inject-interface` 条目数。
    pub interfaces: usize,
    /// `extend-enum` 条目数。
    pub enum_constants: usize,
    /// 带 `transitive-` 前缀的条目数。
    pub transitive: usize,
}

impl AccessWidenerInfo {
    pub fn total(&self) -> usize {
        self.classes + self.methods + self.fields + self.interfaces + self.enum_constants
    }
}

fn valid_internal_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('.')
        && !name.contains(' ')
        && !name.contains('<')
        && !name.contains('>')
}

fn valid_descriptor(desc: &str) -> bool {
    match desc.as_bytes().first() {
        Some(b'(') => desc.ends_with(')') || desc.contains(')'),
        Some(b'L') | Some(b'[') => desc.len() > 2 || desc == "L;" || desc.starts_with("["),
        Some(c) => matches!(c, b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D'),
        None => false,
    }
}

/// 解析 access widener / class tweaker 文件：
/// - 头部：`classTweaker v1|v2 <named|official|intermediary>` 或旧版 `accessWidener v1|v2 ...`；
/// - 支持 `#` 注释（整行或行尾）与任意空白分隔；
/// - 指令：`[transitive-]accessible|extendable|mutable`（`class` / `method` / `field` 目标，
///   字段与方法的最后一段是字节码描述符）、`[transitive-]inject-interface <class> <interface>`、
///   `[transitive-]extend-enum <class> <CONSTANT>`（仅 v2 头）；
/// - 指令与目标组合按官方文档校验：`extendable` 只能用于 class/method，`mutable` 只能用于 field。
pub fn parse_access_widener(text: &str) -> Result<AccessWidenerInfo, String> {
    let mut header: Option<(String, String, String)> = None;
    let mut info = AccessWidenerInfo::default();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        // 行尾注释允许（例如 `extend-enum Foo BAR # why`）
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if header.is_none() {
            if parts.len() != 3 || !matches!(parts[0], "accessWidener" | "classTweaker") {
                return Err(format!(
                    "line {line_no}: expected header 'classTweaker <v1|v2> <named|official|intermediary>' (or legacy 'accessWidener ...'), got '{line}'"
                ));
            }
            if !matches!(parts[1], "v1" | "v2") {
                return Err(format!(
                    "line {line_no}: unsupported class tweaker version '{}' (expected v1 or v2)",
                    parts[1]
                ));
            }
            if !matches!(parts[2], "named" | "official" | "intermediary") {
                return Err(format!("line {line_no}: unknown namespace '{}'", parts[2]));
            }
            info.header = parts[0].to_string();
            info.version = parts[1].to_string();
            info.namespace = parts[2].to_string();
            header = Some((
                parts[0].to_string(),
                parts[1].to_string(),
                parts[2].to_string(),
            ));
            continue;
        }
        let (_, version, _) = header.as_ref().unwrap();
        let (transitive, directive) = match parts[0].strip_prefix("transitive-") {
            Some(rest) => (true, rest),
            None => (false, parts[0]),
        };
        if transitive {
            if !matches!(
                directive,
                "accessible" | "extendable" | "mutable" | "inject-interface" | "extend-enum"
            ) {
                return Err(format!(
                    "line {line_no}: unknown transitive directive '{}'",
                    parts[0]
                ));
            }
            info.transitive += 1;
        }
        match directive {
            "accessible" | "extendable" | "mutable" => {
                let kind = parts.get(1).copied().unwrap_or("");
                let count_class = 3usize;
                let count_member = 5usize;
                match kind {
                    "class" => {
                        if directive == "mutable" {
                            return Err(format!(
                                "line {line_no}: 'mutable' only targets fields (class '{}' is not a field)",
                                parts.get(2).copied().unwrap_or("?")
                            ));
                        }
                        if parts.len() != count_class {
                            return Err(format!(
                                "line {line_no}: class target needs '<access> class <className>'"
                            ));
                        }
                        if !valid_internal_name(parts[2]) {
                            return Err(format!(
                                "line {line_no}: invalid class internal name '{}' (use a/b/Class, not dots)",
                                parts[2]
                            ));
                        }
                        info.classes += 1;
                    }
                    "method" => {
                        if directive == "mutable" {
                            return Err(format!(
                                "line {line_no}: 'mutable' only targets fields, not methods"
                            ));
                        }
                        if parts.len() != count_member {
                            return Err(format!(
                                "line {line_no}: method target needs '<access> method <class> <name> <desc>'"
                            ));
                        }
                        if !valid_internal_name(parts[2]) {
                            return Err(format!("line {line_no}: invalid class internal name '{}'", parts[2]));
                        }
                        if !parts[4].starts_with('(') {
                            return Err(format!(
                                "line {line_no}: method descriptor '{}' must start with '('",
                                parts[4]
                            ));
                        }
                        info.methods += 1;
                    }
                    "field" => {
                        if directive == "extendable" {
                            return Err(format!(
                                "line {line_no}: 'extendable' only targets classes and methods, not fields"
                            ));
                        }
                        if parts.len() != count_member {
                            return Err(format!(
                                "line {line_no}: field target needs '<access> field <class> <name> <desc>'"
                            ));
                        }
                        if !valid_internal_name(parts[2]) {
                            return Err(format!("line {line_no}: invalid class internal name '{}'", parts[2]));
                        }
                        if !valid_descriptor(parts[4]) {
                            return Err(format!(
                                "line {line_no}: invalid field descriptor '{}'",
                                parts[4]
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
            "inject-interface" => {
                if parts.len() != 3 {
                    return Err(format!(
                        "line {line_no}: inject-interface needs 'inject-interface <targetClass> <interface>'"
                    ));
                }
                if !valid_internal_name(parts[1]) {
                    return Err(format!(
                        "line {line_no}: invalid class internal name '{}'",
                        parts[1]
                    ));
                }
                let iface = parts[2].split('<').next().unwrap_or("");
                if !valid_internal_name(iface) {
                    return Err(format!(
                        "line {line_no}: invalid interface name '{}'",
                        parts[2]
                    ));
                }
                info.interfaces += 1;
            }
            "extend-enum" => {
                if version != "v2" {
                    return Err(format!(
                        "line {line_no}: 'extend-enum' requires class tweaker header v2 (got {version})"
                    ));
                }
                if parts.len() != 3 {
                    return Err(format!(
                        "line {line_no}: extend-enum needs 'extend-enum <targetEnumClass> <ENUM_CONSTANT>'"
                    ));
                }
                if !valid_internal_name(parts[1]) {
                    return Err(format!(
                        "line {line_no}: invalid class internal name '{}'",
                        parts[1]
                    ));
                }
                if !parts[2]
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                {
                    return Err(format!(
                        "line {line_no}: enum constant '{}' must be UPPER_SNAKE_CASE",
                        parts[2]
                    ));
                }
                info.enum_constants += 1;
            }
            other => {
                return Err(format!(
                    "line {line_no}: unknown class tweaker directive '{other}'"
                ))
            }
        }
    }
    if header.is_none() {
        return Err("empty class tweaker / accessWidener file (missing header)".to_string());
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
                    extendable field net/minecraft/foo/Bar qux I\n\
                    # comment\n\n\
                    mutable method net/minecraft/foo/Bar qux ()V\n";
        // extendable field / mutable method are invalid per docs
        assert!(parse_access_widener(text).is_err());

        let ok = "accessWidener v2 named\n\
                  accessible class net/minecraft/foo/Bar\n\
                  accessible method net/minecraft/foo/Bar baz (I)V # inline comment\n\
                  mutable field net/minecraft/foo/Bar qux I\n";
        let info = parse_access_widener(ok).unwrap();
        assert_eq!(info.header, "accessWidener");
        assert_eq!(info.version, "v2");
        assert_eq!(info.namespace, "named");
        assert_eq!((info.classes, info.methods, info.fields), (1, 1, 1));
        assert_eq!(info.total(), 3);
    }

    #[test]
    fn class_tweaker_v2_parses_transitive_interface_and_enum_entries() {
        let text = "classTweaker  v2  official\n\
                    transitive-accessible class net/minecraft/World\n\
                    extendable method net/minecraft/World tick ()V\n\
                    transitive-inject-interface net/minecraft/World com/example/MyIface\n\
                    inject-interface net/minecraft/Block java/util/function/Supplier<Ljava/lang/String;>\n\
                    transitive-extend-enum net/minecraft/RecipeBookType EXAMPLE_MOD_TEST # why not\n";
        let info = parse_access_widener(text).unwrap();
        assert_eq!(info.header, "classTweaker");
        assert_eq!(info.version, "v2");
        assert_eq!(info.namespace, "official");
        assert_eq!(info.classes, 1);
        assert_eq!(info.methods, 1);
        assert_eq!(info.interfaces, 2);
        assert_eq!(info.enum_constants, 1);
        assert_eq!(info.transitive, 3);
        assert_eq!(info.total(), 5);

        // extend-enum 需要 v2 头
        let v1_enum = "classTweaker v1 official\nextend-enum net/minecraft/Foo BAR\n";
        assert!(parse_access_widener(v1_enum).unwrap_err().contains("v2"));
    }

    #[test]
    fn access_widener_rejects_bad_header_and_lines() {
        assert!(parse_access_widener("").is_err());
        assert!(parse_access_widener("accessWidener v9 named").is_err());
        assert!(parse_access_widener("accessWidener v2 weird").is_err());
        assert!(parse_access_widener("accessWidener v2 named\nweird class a/B").is_err());
        assert!(parse_access_widener("accessWidener v2 named\naccessible method a/B c").is_err());
        assert!(parse_access_widener("accessWidener v2 named\naccessible field a/B").is_err());
        assert!(parse_access_widener("accessWidener v2 named\naccessible field a/B x").is_err());
        assert!(parse_access_widener("accessWidener v2 named\naccessible class a.B").is_err());
        assert!(parse_access_widener("classTweaker v2 named\ninject-interface a/B").is_err());
    }
}
