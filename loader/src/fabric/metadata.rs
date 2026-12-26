//! `fabric.mod.json`（schemaVersion 1，按官方规范）解析与转换：
//! 把 Fabric 清单转成加载器内部 `Manifest`，使 Fabric 模组能走同一套依赖图 / 生命周期 / 注册表。

use super::predicate::VersionPredicate;
use crate::manifest::{validate_mod_id, Entrypoints, Manifest, ENGINE_ID};
use crate::version::{Version, VersionError};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub const FABRIC_MOD_JSON: &str = "fabric.mod.json";
/// Fabric API 兼容层对外声明的虚版本（仅用于依赖解析；不是真正的 Fabric API 实现）。
pub const DEFAULT_FABRIC_API_VERSION: &str = "0.116.0";
pub const DEFAULT_MINECRAFT_VERSION: &str = "1.21.1";
/// Fabric API 兼容层声明提供的模块（真实 Fabric 模组经常直接依赖某个模块而不是整个 `fabric-api`）。
pub const DEFAULT_FABRIC_API_MODULES: &[&str] = &[
    "fabric-api-base",
    "fabric-api-lookup-api-v1",
    "fabric-biome-api-v1",
    "fabric-block-api-v1",
    "fabric-block-view-api-v2",
    "fabric-blockrenderlayer-v1",
    "fabric-client-tags-api-v1",
    "fabric-command-api-v1",
    "fabric-command-api-v2",
    "fabric-commands-v2",
    "fabric-content-registries-v0",
    "fabric-convention-tags-v1",
    "fabric-convention-tags-v2",
    "fabric-crash-report-info-v1",
    "fabric-data-attachment-api-v1",
    "fabric-data-generation-api-v1",
    "fabric-dimensions-v1",
    "fabric-entity-events-v1",
    "fabric-events-interaction-v0",
    "fabric-game-rule-api-v1",
    "fabric-item-api-v1",
    "fabric-item-group-api-v1",
    "fabric-key-binding-api-v1",
    "fabric-keybindings-v0",
    "fabric-lifecycle-events-v1",
    "fabric-loot-api-v2",
    "fabric-loot-api-v3",
    "fabric-loot-tables-v1",
    "fabric-message-api-v1",
    "fabric-mining-level-api-v1",
    "fabric-model-loading-api-v1",
    "fabric-models-v0",
    "fabric-networking-api-v1",
    "fabric-networking-v0",
    "fabric-object-builder-api-v1",
    "fabric-particles-v1",
    "fabric-recipe-api-v1",
    "fabric-registry-sync-v0",
    "fabric-renderer-api-v1",
    "fabric-renderer-indigo",
    "fabric-rendering-data-attachment-v1",
    "fabric-rendering-fluids-v1",
    "fabric-rendering-v0",
    "fabric-rendering-v1",
    "fabric-resource-conditions-api-v1",
    "fabric-resource-loader-v0",
    "fabric-screen-api-v1",
    "fabric-screen-handler-api-v1",
    "fabric-sound-api-v1",
    "fabric-tag-attachments-v1",
    "fabric-transfer-api-v1",
    "fabric-transitive-access-wideners-v1",
];
pub const DEFAULT_FABRICLOADER_VERSION: &str = "0.16.10";
pub const DEFAULT_JAVA_VERSION: &str = "21";

#[derive(Clone, Debug)]
pub enum FabricMetaError {
    Json(String),
    UnsupportedSchema(u32),
    InvalidId(String),
    InvalidVersion(String),
    InvalidEnv(String),
    InvalidPredicate {
        dep: String,
        requirement: String,
        error: String,
    },
    BuiltinMismatch {
        dep: String,
        requirement: String,
        found: String,
    },
    BuiltinBroken {
        dep: String,
        requirement: String,
        found: String,
    },
    Manifest(String),
}

impl std::fmt::Display for FabricMetaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FabricMetaError::Json(e) => write!(f, "invalid fabric.mod.json: {e}"),
            FabricMetaError::UnsupportedSchema(v) => {
                write!(f, "unsupported fabric schemaVersion {v} (expected 1)")
            }
            FabricMetaError::InvalidId(id) => write!(f, "invalid mod id: {id}"),
            FabricMetaError::InvalidVersion(v) => write!(f, "invalid version: {v}"),
            FabricMetaError::InvalidEnv(e) => write!(f, "invalid environment: {e}"),
            FabricMetaError::InvalidPredicate {
                dep,
                requirement,
                error,
            } => write!(
                f,
                "invalid version predicate for dependency '{dep}' ({requirement}): {error}"
            ),
            FabricMetaError::BuiltinMismatch {
                dep,
                requirement,
                found,
            } => write!(
                f,
                "requires '{dep}' {requirement}, but the host provides {found}"
            ),
            FabricMetaError::BuiltinBroken {
                dep,
                requirement,
                found,
            } => write!(
                f,
                "breaks '{dep}' {requirement}, but the host provides {found}"
            ),
            FabricMetaError::Manifest(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FabricMetaError {}

/// `depends` 等字段的值：字符串（一个谓词）或字符串数组（OR）。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum VersionSpec {
    One(String),
    Many(Vec<String>),
}

impl VersionSpec {
    pub fn values(&self) -> Vec<String> {
        match self {
            VersionSpec::One(s) => vec![s.clone()],
            VersionSpec::Many(v) => v.clone(),
        }
    }

    pub fn predicate(&self) -> Result<VersionPredicate, VersionError> {
        VersionPredicate::parse_all(&self.values())
    }
}

/// 入口点值：`"com.example.Mod"`、`"com.example.Mod::method"` 或 `{ "adapter": "...", "value": "..." }`。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum EntrypointValue {
    Plain(String),
    Detailed {
        #[serde(default)]
        adapter: Option<String>,
        value: String,
    },
}

impl EntrypointValue {
    pub fn value(&self) -> &str {
        match self {
            EntrypointValue::Plain(v) => v,
            EntrypointValue::Detailed { value, .. } => value,
        }
    }

    pub fn adapter(&self) -> Option<&str> {
        match self {
            EntrypointValue::Plain(_) => None,
            EntrypointValue::Detailed { adapter, .. } => adapter.as_deref(),
        }
    }

    /// 用于加载器清单的字符串表示：非 java 适配器写成 `adapter:value`。
    pub fn display_value(&self) -> String {
        match self.adapter() {
            None => self.value().to_string(),
            Some(a) if a == "default" => self.value().to_string(),
            Some(a) => format!("{a}:{}", self.value()),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum EntrypointList {
    One(EntrypointValue),
    Many(Vec<EntrypointValue>),
}

impl EntrypointList {
    pub fn to_vec(&self) -> Vec<EntrypointValue> {
        match self {
            EntrypointList::One(v) => vec![v.clone()],
            EntrypointList::Many(v) => v.clone(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum MixinEntry {
    Config(String),
    Detailed {
        config: String,
        #[serde(default)]
        environment: Option<String>,
    },
}

impl MixinEntry {
    pub fn config(&self) -> &str {
        match self {
            MixinEntry::Config(c) => c,
            MixinEntry::Detailed { config, .. } => config,
        }
    }

    pub fn environment(&self) -> Option<&str> {
        match self {
            MixinEntry::Config(_) => None,
            MixinEntry::Detailed { environment, .. } => environment.as_deref(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum MixinList {
    One(MixinEntry),
    Many(Vec<MixinEntry>),
}

impl MixinList {
    pub fn to_vec(&self) -> Vec<MixinEntry> {
        match self {
            MixinList::One(e) => vec![e.clone()],
            MixinList::Many(v) => v.clone(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Author {
    Name(String),
    Detailed { name: String },
}

impl Author {
    pub fn name(&self) -> &str {
        match self {
            Author::Name(n) => n,
            Author::Detailed { name } => name,
        }
    }
}

/// 宿主（Horizon + 本加载器）为 Fabric 模组提供的“内置模组”版本。
#[derive(Clone, Debug)]
pub struct FabricBuiltins {
    pub minecraft: String,
    pub fabricloader: String,
    pub java: String,
    /// Fabric API 兼容层声明的版本；`None` 表示不提供（依赖 `fabric-api` 的模组会报缺失）。
    pub fabric_api: Option<String>,
    /// 兼容层同时声明的 Fabric API 模块 id；为空时只提供 `fabric-api` 本体。
    pub fabric_api_modules: Vec<String>,
    /// 这些模块对外声明的版本。真实 Fabric API 各模块版本号彼此独立且往往远高于
    /// `fabric-api` 聚合版本（如 `fabric-item-api-v1` 需要 `>=1.x`），因此默认给一个足够高的
    /// 兼容版本，满足真实模组常见的 `>=x` 依赖；需要精确匹配时可用 `--fabric-api-module-version` 覆盖。
    pub fabric_api_module_version: String,
}

/// 默认的 Fabric API 模块兼容版本。
pub const DEFAULT_FABRIC_API_MODULE_VERSION: &str = "99.99.99";

impl Default for FabricBuiltins {
    fn default() -> Self {
        Self {
            minecraft: DEFAULT_MINECRAFT_VERSION.to_string(),
            fabricloader: DEFAULT_FABRICLOADER_VERSION.to_string(),
            java: DEFAULT_JAVA_VERSION.to_string(),
            fabric_api: Some(DEFAULT_FABRIC_API_VERSION.to_string()),
            fabric_api_modules: DEFAULT_FABRIC_API_MODULES
                .iter()
                .map(|s| s.to_string())
                .collect(),
            fabric_api_module_version: DEFAULT_FABRIC_API_MODULE_VERSION.to_string(),
        }
    }
}

impl FabricBuiltins {
    /// 内置虚拟模组版本（`minecraft` / `fabricloader` / `java` / `fabric-api` 及其模块）。
    pub fn version_of(&self, id: &str) -> Option<&str> {
        match id {
            "minecraft" => Some(&self.minecraft),
            "fabricloader" => Some(&self.fabricloader),
            "java" => Some(&self.java),
            "fabric-api" => self.fabric_api.as_deref(),
            other
                if self.fabric_api.is_some()
                    && self.fabric_api_modules.iter().any(|m| m == other) =>
            {
                Some(self.fabric_api_module_version.as_str())
            }
            _ => None,
        }
    }

    /// 提供一个不含任何 Fabric API（含模块）的配置。
    pub fn without_fabric_api(&self) -> Self {
        let mut out = self.clone();
        out.fabric_api = None;
        out
    }
}

/// 完整 `fabric.mod.json`（未知字段忽略，保持向前兼容）。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FabricModJson {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub environment: Option<String>,
    #[serde(default)]
    pub entrypoints: BTreeMap<String, EntrypointList>,
    #[serde(default)]
    pub depends: BTreeMap<String, VersionSpec>,
    #[serde(default)]
    pub recommends: BTreeMap<String, VersionSpec>,
    #[serde(default)]
    pub suggests: BTreeMap<String, VersionSpec>,
    #[serde(default)]
    pub breaks: BTreeMap<String, VersionSpec>,
    #[serde(default)]
    pub conflicts: BTreeMap<String, VersionSpec>,
    #[serde(default)]
    pub provides: Vec<String>,
    /// `jars`：规范里是对象数组 `[{"file": "..."}]`，早期模组也写过字符串数组，两种都接受。
    #[serde(default, deserialize_with = "deserialize_jars")]
    pub jars: Vec<String>,
    #[serde(default)]
    pub mixins: Option<MixinList>,
    #[serde(default)]
    pub access_widener: Option<String>,
    #[serde(default)]
    pub license: Option<Value>,
    #[serde(default)]
    pub authors: Vec<Author>,
    #[serde(default)]
    pub contributors: Vec<Author>,
    #[serde(default)]
    pub contact: BTreeMap<String, Value>,
    #[serde(default)]
    pub icon: Option<Value>,
    /// `languageAdapters`：自定义语言适配器名 → 实现类。
    #[serde(default)]
    pub language_adapters: BTreeMap<String, String>,
    #[serde(default)]
    pub custom: Option<Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JarEntry {
    File(String),
    Object { file: String },
}

fn deserialize_jars<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let entries = Vec::<JarEntry>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .map(|e| match e {
            JarEntry::File(f) => f,
            JarEntry::Object { file } => file,
        })
        .collect())
}

/// 官方规范：`schemaVersion` 必须是 JSON 对象的第一个字段（值必须为 1）。
/// 解析器本身按规范接受任意字段顺序，这里用来在扫描时对“不是第一个字段”给出 warning。
pub fn schema_version_is_first(text: &str) -> bool {
    let rest = text.trim_start();
    let Some(rest) = rest.strip_prefix('{') else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix('"') else {
        return false;
    };
    rest.starts_with("schemaVersion\"")
}

fn default_schema_version() -> u32 {
    1
}

/// Fabric 版本号比较宽松（`v1.2.3`、`1.2.3.4`、`1.20.1-1.2.3`、带 `+build` 等）。
/// 尽量映射成加载器可解析的 semver；实在解析不了的降级为 `0.0.0+<原始串>`（可加载、可显示，但精确比较不保证）。
/// Fabric 版本号规则（官方文档）：先去掉可选的 `v` 前缀；能按扩展 SemVer 解析（任意数量数字段，
/// 如 `1.2.3.4`、带 `-pre` / `+build`）就保留原文；否则按**纯字符串版本**原样保留（绝不改写，
/// 以便按字典序比较与 `=` 匹配）。
pub fn coerce_version(raw: &str) -> String {
    let trimmed = raw.trim();
    if Version::parse(trimmed).is_ok() {
        return trimmed.to_string();
    }
    if let Some(stripped) = trimmed.strip_prefix(['v', 'V']) {
        if Version::parse(stripped).is_ok() {
            return stripped.to_string();
        }
    }
    trimmed.to_string()
}

impl FabricModJson {
    pub fn parse(text: &str) -> Result<Self, FabricMetaError> {
        let meta: FabricModJson =
            serde_json::from_str(text).map_err(|e| FabricMetaError::Json(e.to_string()))?;
        meta.validate()?;
        Ok(meta)
    }

    pub fn validate(&self) -> Result<(), FabricMetaError> {
        // 官方规范：schemaVersion 的值必须始终为 1
        if self.schema_version != 1 {
            return Err(FabricMetaError::UnsupportedSchema(self.schema_version));
        }
        validate_mod_id(&self.id).map_err(FabricMetaError::InvalidId)?;
        if self.version.trim().is_empty() {
            return Err(FabricMetaError::InvalidVersion("empty".into()));
        }
        if let Some(env) = &self.environment {
            if !matches!(env.as_str(), "*" | "client" | "server") {
                return Err(FabricMetaError::InvalidEnv(env.clone()));
            }
        }
        for p in &self.provides {
            validate_mod_id(p).map_err(FabricMetaError::InvalidId)?;
        }
        Ok(())
    }

    /// 规范化后的环境（缺省 `"*"`）。
    pub fn environment(&self) -> &str {
        self.environment.as_deref().unwrap_or("*")
    }

    pub fn supports_side(&self, side: crate::manifest::Side) -> bool {
        match self.environment() {
            "*" => true,
            "client" => side == crate::manifest::Side::Client,
            "server" => side == crate::manifest::Side::Server,
            _ => false,
        }
    }

    pub fn entrypoints_named(&self, name: &str) -> Vec<EntrypointValue> {
        self.entrypoints
            .get(name)
            .map(EntrypointList::to_vec)
            .unwrap_or_default()
    }

    /// 所有入口点（含自定义键，如 `fabric-datagen`、`jei_mod_plugin`）。
    pub fn all_entrypoints(&self) -> Vec<(String, EntrypointValue)> {
        let mut out = Vec::new();
        for (key, list) in &self.entrypoints {
            for v in list.to_vec() {
                out.push((key.clone(), v));
            }
        }
        out
    }

    /// 是否需要 JVM 字节码执行（任何 Java 入口点 / 非 default 语言适配器 / mixin / accessWidener）。
    pub fn requires_jvm(&self) -> bool {
        let has_java_entrypoint = self
            .all_entrypoints()
            .iter()
            .any(|(_, e)| e.adapter().map_or(true, |a| a == "default" || a == "java"));
        let has_mixins = !self.mixin_entries().is_empty();
        let has_aw = self.access_widener.is_some();
        has_java_entrypoint || has_mixins || has_aw
    }

    pub fn mixin_entries(&self) -> Vec<MixinEntry> {
        self.mixins
            .as_ref()
            .map(MixinList::to_vec)
            .unwrap_or_default()
    }

    pub fn mixin_configs(&self) -> Vec<String> {
        self.mixin_entries()
            .iter()
            .map(|m| m.config().to_string())
            .collect()
    }

    /// 贡献者名字列表（`contributors`）。
    pub fn contributor_names(&self) -> Vec<String> {
        self.contributors
            .iter()
            .map(|a| a.name().to_string())
            .collect()
    }

    /// 语言适配器类映射（`kotlin` → 实现类），不含默认适配器。
    pub fn language_adapters(&self) -> &BTreeMap<String, String> {
        &self.language_adapters
    }

    pub fn author_names(&self) -> Vec<String> {
        self.authors.iter().map(|a| a.name().to_string()).collect()
    }

    /// 转成加载器内部清单。
    ///
    /// - 内置依赖（`minecraft` / `fabricloader` / `java` / `fabric-api`）在这里按 `builtins` 校验并消解；
    /// - 其余依赖的 Fabric 谓词被展开为 `VersionReq` 形式（带通配符/`~`/`^` 也支持）；
    /// - `breaks` 进 `Manifest.breaks`（装了报错），`conflicts` 进 `Manifest.conflicts`（装了仅 warning）。
    pub fn to_manifest(&self, builtins: &FabricBuiltins) -> Result<Manifest, FabricMetaError> {
        let mut depends = BTreeMap::new();
        for (dep, spec) in &self.depends {
            let pred = spec
                .predicate()
                .map_err(|e| FabricMetaError::InvalidPredicate {
                    dep: dep.clone(),
                    requirement: spec.values().join(" || "),
                    error: e.0,
                })?;
            if let Some(found) = builtins.version_of(dep) {
                let found_norm = if dep == "minecraft" {
                    normalize_minecraft_version(found)
                } else {
                    found.to_string()
                };
                let fv = Version::parse_fabric(&found_norm)
                    .map_err(|e| FabricMetaError::InvalidVersion(e.0))?;
                if !pred.matches(&fv) {
                    return Err(FabricMetaError::BuiltinMismatch {
                        dep: dep.clone(),
                        requirement: pred.raw.clone(),
                        found: found.to_string(),
                    });
                }
                continue;
            }
            validate_mod_id(dep).map_err(|_| FabricMetaError::InvalidId(dep.clone()))?;
            depends.insert(dep.clone(), pred.normalize());
        }

        let mut recommends = BTreeMap::new();
        for (dep, spec) in &self.recommends {
            let pred = spec
                .predicate()
                .map_err(|e| FabricMetaError::InvalidPredicate {
                    dep: dep.clone(),
                    requirement: spec.values().join(" || "),
                    error: e.0,
                })?;
            if builtins.version_of(dep).is_some() {
                continue;
            }
            validate_mod_id(dep).map_err(|_| FabricMetaError::InvalidId(dep.clone()))?;
            recommends.insert(dep.clone(), pred.normalize());
        }

        let mut breaks = BTreeMap::new();
        for (dep, spec) in &self.breaks {
            let pred = spec
                .predicate()
                .map_err(|e| FabricMetaError::InvalidPredicate {
                    dep: dep.clone(),
                    requirement: spec.values().join(" || "),
                    error: e.0,
                })?;
            if let Some(found) = builtins.version_of(dep) {
                let found_norm = if dep == "minecraft" {
                    normalize_minecraft_version(found)
                } else {
                    found.to_string()
                };
                let fv = Version::parse_fabric(&found_norm)
                    .map_err(|e| FabricMetaError::InvalidVersion(e.0))?;
                if pred.matches(&fv) {
                    return Err(FabricMetaError::BuiltinBroken {
                        dep: dep.clone(),
                        requirement: pred.raw.clone(),
                        found: found.to_string(),
                    });
                }
                continue;
            }
            validate_mod_id(dep).map_err(|_| FabricMetaError::InvalidId(dep.clone()))?;
            breaks.insert(dep.clone(), pred.normalize());
        }

        // `conflicts`：装了只给 warning，不阻止加载（官方文档：logs a warning）
        let mut conflicts = BTreeMap::new();
        for (dep, spec) in &self.conflicts {
            let pred = spec
                .predicate()
                .map_err(|e| FabricMetaError::InvalidPredicate {
                    dep: dep.clone(),
                    requirement: spec.values().join(" || "),
                    error: e.0,
                })?;
            if builtins.version_of(dep).is_some() {
                continue;
            }
            validate_mod_id(dep).map_err(|_| FabricMetaError::InvalidId(dep.clone()))?;
            conflicts.insert(dep.clone(), pred.normalize());
        }

        let entrypoints = Entrypoints {
            main: self
                .entrypoints_named("main")
                .iter()
                .map(EntrypointValue::display_value)
                .collect(),
            client: self
                .entrypoints_named("client")
                .iter()
                .map(EntrypointValue::display_value)
                .collect(),
            server: self
                .entrypoints_named("server")
                .iter()
                .map(EntrypointValue::display_value)
                .collect(),
        };

        let manifest = Manifest {
            schema_version: crate::manifest::SCHEMA_VERSION,
            id: self.id.clone(),
            version: coerce_version(&self.version),
            name: self.name.clone(),
            description: self.description.clone(),
            authors: self.author_names(),
            license: self
                .license
                .as_ref()
                .and_then(|v| v.as_str())
                .map(str::to_string),
            environment: Some(self.environment().to_string()),
            entrypoints,
            depends,
            recommends,
            provides: self.provides.clone(),
            breaks,
            conflicts,
            mixins: self.mixin_configs(),
            load_after: Vec::new(),
            load_before: Vec::new(),
        };
        manifest
            .validate_fabric()
            .map_err(|e| FabricMetaError::Manifest(e.to_string()))?;
        Ok(manifest)
    }
}

/// 按 Fabric 的 Minecraft 版本归一化规则（官方文档 Semantic Versioning 备注）把游戏版本号
/// 转成可比较的扩展 SemVer：
/// - `26.1` 本身就是 SemVer 扩展（右补 0 后等于 `26.1.0`）；
/// - `26.1-snapshot-1` → `26.1-alpha.1`；
/// - 未来预发布（Loader ≥0.8.8 起）`26.1-pre1` → `26.1-beta.1`；
/// - `26.1-rc1` → `26.1-rc.1`。
///
/// 周快照（如 `26w14a`）需要 Fabric Loader 内置的版本映射表才能确定对应的正式版本号
/// （文档例子 `26w14a` → `26.1.1-alpha.26.14.a`），这里无法凭空推断，原样返回（按纯字符串处理）。
pub fn normalize_minecraft_version(raw: &str) -> String {
    let raw = raw.trim();
    let Some((base, suffix)) = raw.split_once('-') else {
        return raw.to_string();
    };
    let base_ok = !base.is_empty()
        && base
            .split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if !base_ok {
        return raw.to_string();
    }
    let digits_only = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let take_num = |rest: &str| -> Option<String> {
        let n = rest.trim_start_matches(['-', '.']);
        if digits_only(n) {
            Some(n.to_string())
        } else {
            None
        }
    };
    let mapped = if let Some(rest) = suffix.strip_prefix("snapshot") {
        take_num(rest).map(|n| format!("alpha.{n}"))
    } else if let Some(rest) = suffix.strip_prefix("pre") {
        take_num(rest).map(|n| format!("beta.{n}"))
    } else if let Some(rest) = suffix.strip_prefix("rc") {
        take_num(rest).map(|n| format!("rc.{n}"))
    } else {
        None
    };
    match mapped {
        Some(sfx) => format!("{base}-{sfx}"),
        None => raw.to_string(),
    }
}

/// `horizon` 内置引擎 id 也可以出现在 Fabric 依赖里（扩展用法）。
pub fn is_engine_builtin(id: &str) -> bool {
    id == ENGINE_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "schemaVersion": 1,
        "id": "examplemod",
        "version": "1.4.2+mc1.21.1",
        "name": "Example Mod",
        "description": "demo",
        "authors": ["Alice", {"name": "Bob"}],
        "license": "MIT",
        "environment": "*",
        "entrypoints": {
            "main": ["com.example.ExampleMod", {"adapter": "kotlin", "value": "com.example.KtMod::init"}],
            "client": [{"value": "com.example.client.ClientMod"}],
            "server": []
        },
        "mixins": ["examplemod.mixins.json", {"config": "examplemod.client.mixins.json", "environment": "client"}],
        "accessWidener": "examplemod.accesswidener",
        "depends": {
            "fabricloader": ">=0.14.9",
            "fabric-api": "*",
            "minecraft": "~1.21",
            "java": ">=17",
            "otherlib": ["1.2.x", ">=2.0.0 <2.1.0"]
        },
        "recommends": {
            "modmenu": "*"
        },
        "breaks": {
            "badmod": "<=1.0.0"
        },
        "provides": ["example-api"],
        "jars": ["META-INF/jars/lib.jar"]
    }"#;

    #[test]
    fn parses_and_converts_fabric_metadata() {
        let meta = FabricModJson::parse(SAMPLE).unwrap();
        assert_eq!(meta.id, "examplemod");
        assert_eq!(
            meta.author_names(),
            vec!["Alice".to_string(), "Bob".to_string()]
        );
        assert_eq!(meta.mixin_configs().len(), 2);
        assert!(meta.requires_jvm());
        let builtins = FabricBuiltins::default();
        let manifest = meta.to_manifest(&builtins).unwrap();
        assert_eq!(manifest.id, "examplemod");
        assert_eq!(manifest.environment.as_deref(), Some("*"));
        // 内置依赖被消解，不进入 manifest.depends
        assert!(!manifest.depends.contains_key("minecraft"));
        assert!(!manifest.depends.contains_key("fabric-api"));
        assert!(!manifest.depends.contains_key("java"));
        // 普通依赖的谓词被展开成 VersionReq 语法
        assert_eq!(
            manifest.depends.get("otherlib").unwrap(),
            ">=1.2.0-, <1.3.0- || >=2.0.0, <2.1.0"
        );
        assert_eq!(manifest.recommends.get("modmenu").unwrap(), "*");
        assert_eq!(manifest.breaks.get("badmod").unwrap(), "<=1.0.0");
        assert_eq!(manifest.provides, vec!["example-api".to_string()]);
        assert_eq!(manifest.entrypoints.main.len(), 2);
        assert_eq!(
            manifest.entrypoints.main[1],
            "kotlin:com.example.KtMod::init"
        );
        assert_eq!(manifest.version, "1.4.2+mc1.21.1");
        // 转换后的依赖图能直接解析
        let _ =
            crate::version::VersionReq::parse(manifest.depends.get("otherlib").unwrap()).unwrap();
    }

    #[test]
    fn reports_builtin_mismatch_and_invalid_predicates() {
        let json =
            r#"{"schemaVersion":1,"id":"demo","version":"1.0.0","depends":{"minecraft":">=1.22"}}"#;
        let meta = FabricModJson::parse(json).unwrap();
        let err = meta.to_manifest(&FabricBuiltins::default()).unwrap_err();
        assert!(
            matches!(err, FabricMetaError::BuiltinMismatch { .. }),
            "{err}"
        );

        let bad = r#"{"schemaVersion":1,"id":"demo","version":"1.0.0","depends":{"x":">>1.0"}}"#;
        let meta = FabricModJson::parse(bad).unwrap();
        assert!(matches!(
            meta.to_manifest(&FabricBuiltins::default()).unwrap_err(),
            FabricMetaError::InvalidPredicate { .. }
        ));
    }

    #[test]
    fn coerce_lenient_versions() {
        assert_eq!(coerce_version("v1.2.3"), "1.2.3");
        assert_eq!(coerce_version("1.2.3"), "1.2.3");
        // 扩展 SemVer：任意数量组件原样保留
        assert_eq!(coerce_version("1.2.3.4"), "1.2.3.4");
        assert!(Version::parse(&coerce_version("1.2.3.4")).is_ok());
        // 非 SemVer：纯字符串版本原样保留，不塞进 build 元数据
        assert_eq!(coerce_version("mc1.21-build42"), "mc1.21-build42");
        assert!(Version::parse_fabric("mc1.21-build42").unwrap().is_plain());
    }

    #[test]
    fn minecraft_version_normalization() {
        assert_eq!(normalize_minecraft_version("26.1"), "26.1");
        assert_eq!(
            normalize_minecraft_version("26.1-snapshot-1"),
            "26.1-alpha.1"
        );
        assert_eq!(
            normalize_minecraft_version("26.1-snapshot5"),
            "26.1-alpha.5"
        );
        assert_eq!(normalize_minecraft_version("26.1-pre1"), "26.1-beta.1");
        assert_eq!(normalize_minecraft_version("26.1-pre-2"), "26.1-beta.2");
        assert_eq!(normalize_minecraft_version("26.1-rc1"), "26.1-rc.1");
        assert_eq!(normalize_minecraft_version("26.1-rc-2"), "26.1-rc.2");
        // 无法映射的保持原样
        assert_eq!(normalize_minecraft_version("26w14a"), "26w14a");
        assert_eq!(normalize_minecraft_version("26.1-custom"), "26.1-custom");

        // 快照按 alpha 与依赖谓词比较：>=26.1-alpha.1 <26.2 能匹配 26.1-snapshot-1
        let builtins = FabricBuiltins {
            minecraft: "26.1-snapshot-1".to_string(),
            ..FabricBuiltins::default()
        };
        let json = r#"{"schemaVersion":1,"id":"snapmod","version":"1.0.0","depends":{"minecraft":">=26.1-alpha.1 <26.2"}}"#;
        let manifest = FabricModJson::parse(json)
            .unwrap()
            .to_manifest(&builtins)
            .unwrap();
        assert!(!manifest.depends.contains_key("minecraft"));
        let bad = r#"{"schemaVersion":1,"id":"snapmod","version":"1.0.0","depends":{"minecraft":">=26.1"}}"#;
        assert!(matches!(
            FabricModJson::parse(bad)
                .unwrap()
                .to_manifest(&builtins)
                .unwrap_err(),
            FabricMetaError::BuiltinMismatch { .. }
        ));
    }

    #[test]
    fn plain_and_four_component_versions_in_dependencies() {
        let builtins = FabricBuiltins::default();
        let json = r#"{
            "schemaVersion": 1,
            "id": "plainmod",
            "version": "alpha4",
            "depends": {"otherlib": ">=1.2.3.4 <1.2.3.10"}
        }"#;
        let meta = FabricModJson::parse(json).unwrap();
        let manifest = meta.to_manifest(&builtins).unwrap();
        // 纯字符串版本原样保留，四段版本不降级
        assert_eq!(manifest.version, "alpha4");
        assert!(manifest.semver().is_plain());
        assert_eq!(
            manifest.depends.get("otherlib").unwrap(),
            ">=1.2.3.4, <1.2.3.10"
        );
        let _ =
            crate::version::VersionReq::parse(manifest.depends.get("otherlib").unwrap()).unwrap();

        // 纯字符串版本的依赖谓词：~alpha 等价 =alpha；<alpha 不合法
        let plain_dep =
            r#"{"schemaVersion":1,"id":"pmod","version":"1.0.0","depends":{"lib":"~alpha"}}"#;
        let m = FabricModJson::parse(plain_dep)
            .unwrap()
            .to_manifest(&builtins)
            .unwrap();
        assert_eq!(m.depends.get("lib").unwrap(), "=alpha");
        let bad = r#"{"schemaVersion":1,"id":"pmod","version":"1.0.0","depends":{"lib":"<alpha"}}"#;
        assert!(matches!(
            FabricModJson::parse(bad)
                .unwrap()
                .to_manifest(&builtins)
                .unwrap_err(),
            FabricMetaError::InvalidPredicate { .. }
        ));
    }

    #[test]
    fn data_only_mod_does_not_require_jvm() {
        let json = r#"{"schemaVersion":1,"id":"recipes","version":"1.0.0"}"#;
        let meta = FabricModJson::parse(json).unwrap();
        assert!(!meta.requires_jvm());
    }
}
