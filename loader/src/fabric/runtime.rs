//! Fabric 模组发现：扫描模组目录 / `.jar` / 解包目录，读取 `fabric.mod.json`、嵌套 jar（Jar-in-Jar）、
//! 数据包配方、资源、mixin 配置与 accessWidener，并转成加载器统一模型。
//!
//! 「原生运行 Fabric 模组」的边界：
//! - **纯数据/资源模组**（没有 Java 入口点、没有 mixin、没有 accessWidener）：加载器可以原生加载，
//!   配方会直接进入 `RegistryPlan`（对应 Fabric 数据包模组）。
//! - **含 Java 字节码的模组**：元数据、依赖、资源、配方都能原生加载；但真正执行 Java 入口点
//!   需要 JVM + `net.minecraft.*` / Fabric API 的 Java 兼容层，当前标记为 `RequiresJvm`，不会假装能跑。

use super::checks::{
    missing_entrypoint_classes, parse_access_widener, parse_mixin_config, AccessWidenerInfo,
    MixinConfigInfo,
};
use super::conditions::ConditionContext;
use super::datapack::{scan_payload, PayloadSummary};
use super::metadata::{
    schema_version_is_first, FabricBuiltins, FabricMetaError, FabricModJson, FABRIC_MOD_JSON,
};
use crate::graph::{resolve, GraphError, LoadPlan};
use crate::jar::{ZipArchive, ZipError};
use crate::manifest::{Manifest, Side};
use crate::registry::{RecipeDecl, RegistryError, RegistryPlan};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// 嵌套 jar 的最大递归深度（防嵌套 jar 炸弹）。
const MAX_NESTED_DEPTH: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeSupport {
    /// 纯数据/资源模组：加载器可以直接加载并注册其配方。
    DataOnly,
    /// 含 Java 入口点 / mixin / accessWidener：需要 JVM 桥接才能执行代码。
    RequiresJvm,
}

#[derive(Clone, Debug)]
pub enum ModSource {
    /// 解包后的模组目录（含 `fabric.mod.json`）。
    Directory(PathBuf),
    /// 模组 jar。
    Jar(PathBuf),
    /// jar 内的嵌套 jar（Jar-in-Jar）。
    NestedJar { jar: PathBuf, entry: String },
}

impl ModSource {
    pub fn describe(&self) -> String {
        match self {
            ModSource::Directory(p) => p.display().to_string(),
            ModSource::Jar(p) => p.display().to_string(),
            ModSource::NestedJar { jar, entry } => format!("{}!/{entry}", jar.display()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FabricMod {
    pub metadata: FabricModJson,
    /// 转成加载器内部格式后的清单（可直接喂给 `graph::resolve` / `loader::run`）。
    pub manifest: Manifest,
    pub source: ModSource,
    /// 顶层目录或顶层 jar 路径。
    pub path: PathBuf,
    /// 数据包配方（`data/<ns>/recipe/**.json`）。
    pub recipes: Vec<RecipeDecl>,
    /// `assets/` 下的文件路径（用于统计/资源加载）。
    pub asset_files: Vec<String>,
    /// `data/` 下的文件路径（配方外的数据文件，如 loot_table/tags）。
    pub data_files: Vec<String>,
    /// 声明的 mixin 配置文件。
    pub mixin_configs: Vec<String>,
    /// 声明了但没在模组里找到的 mixin 配置（非致命，记 warning）。
    pub missing_mixin_configs: Vec<String>,
    pub access_widener: Option<String>,
    /// 解析后的 mixin 配置（声明了且文件存在且 JSON 合法）。
    pub mixin_config_infos: Vec<MixinConfigInfo>,
    /// 解析后的 accessWidener（声明了且文件存在且格式合法）。
    pub access_widener_info: Option<AccessWidenerInfo>,
    /// 声明了但模组里找不到 `.class` 的入口点类（Fabric 启动时会报 Entrypoint not found）。
    pub missing_entrypoints: Vec<String>,
    /// `data/` / `assets/` 扫描结果（分类计数、语言键、标签、JSON 校验）。
    pub payload: PayloadSummary,
    /// 模组内嵌套 jar 的条目路径。
    pub nested_jars: Vec<String>,
}

impl FabricMod {
    /// 没有 Java 入口点、没有 mixin、没有 accessWidener → 纯数据模组，可以原生运行。
    pub fn native_support(&self) -> NativeSupport {
        let has_entrypoints = !self.metadata.all_entrypoints().is_empty();
        let has_mixins = !self.mixin_configs.is_empty();
        let has_aw = self.metadata.access_widener.is_some();
        if has_entrypoints || has_mixins || has_aw {
            NativeSupport::RequiresJvm
        } else {
            NativeSupport::DataOnly
        }
    }

    pub fn is_data_only(&self) -> bool {
        self.native_support() == NativeSupport::DataOnly
    }

    /// Fabric 入口点（main/client/server）列表，保留语言适配器信息。
    pub fn entrypoints(&self, name: &str) -> Vec<super::metadata::EntrypointValue> {
        self.metadata.entrypoints_named(name)
    }

    /// 指定侧生效的 mixin 配置（尊重每条 mixin 声明上的 `environment` 字段）。
    pub fn mixin_configs_for_side(&self, side: Side) -> Vec<String> {
        let side_name = match side {
            Side::Client => "client",
            Side::Server => "server",
        };
        self.metadata
            .mixin_entries()
            .into_iter()
            .filter(|e| match e.environment() {
                None | Some("*") => true,
                Some(env) => env == side_name,
            })
            .map(|e| e.config().to_string())
            .collect()
    }
}

#[derive(Clone, Debug)]
pub enum FabricDiscoverError {
    Io(PathBuf, String),
    InvalidMetadata {
        path: PathBuf,
        error: FabricMetaError,
    },
    Zip {
        path: PathBuf,
        error: ZipError,
    },
    MissingNestedJar {
        jar: PathBuf,
        entry: String,
    },
    /// 嵌套 jar 路径不是相对于所在 jar 根目录的相对路径（官方规范要求相对路径）。
    InvalidNestedJarPath {
        jar: PathBuf,
        entry: String,
    },
}

impl std::fmt::Display for FabricDiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FabricDiscoverError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            FabricDiscoverError::InvalidMetadata { path, error } => {
                write!(f, "{}: {error}", path.display())
            }
            FabricDiscoverError::Zip { path, error } => write!(f, "{}: {error}", path.display()),
            FabricDiscoverError::MissingNestedJar { jar, entry } => {
                write!(f, "{}: nested jar not found: {entry}", jar.display())
            }
            FabricDiscoverError::InvalidNestedJarPath { jar, entry } => write!(
                f,
                "{}: nested jar path must be relative to the jar root: {entry}",
                jar.display()
            ),
        }
    }
}

impl std::error::Error for FabricDiscoverError {}

/// 发现结果：成功加载的模组 + 单个模组的错误/警告（不因一个坏 jar 中断整个目录扫描）。
struct StaticChecks {
    missing_entrypoints: Vec<String>,
    mixin_config_infos: Vec<MixinConfigInfo>,
    access_widener_info: Option<AccessWidenerInfo>,
    warnings: Vec<String>,
}

/// 对单个模组（目录或 jar）做静态校验：入口点类是否存在、mixin 配置/accessWidener 能否解析。
/// `has` 判断模组内相对路径是否存在，`read` 读取文本内容。
fn run_static_checks<F, R>(metadata: &FabricModJson, has: &F, mut read: R) -> StaticChecks
where
    F: Fn(&str) -> bool,
    R: FnMut(&str) -> Option<String>,
{
    let mut warnings = Vec::new();
    // `icon`：字符串路径或 {宽度: 路径} 映射，规范要求是包内 PNG；声明了但包内不存在给 warning
    let mut check_icon = |p: &str| {
        if p.starts_with("http://") || p.starts_with("https://") || p.starts_with("data:") {
            return;
        }
        if !has(p) {
            warnings.push(format!("icon file not found in mod: {p}"));
        }
    };
    if let Some(icon) = &metadata.icon {
        match icon {
            serde_json::Value::String(p) => check_icon(p),
            serde_json::Value::Object(map) => {
                for v in map.values() {
                    if let Some(p) = v.as_str() {
                        check_icon(p);
                    }
                }
            }
            _ => {
                warnings.push("icon must be a string path or an object of size -> path".to_string())
            }
        }
    }
    let missing_entrypoints = missing_entrypoint_classes(metadata, &|p| has(p));
    for desc in &missing_entrypoints {
        warnings.push(format!("entrypoint class not found in mod: {desc}"));
    }
    let mut mixin_config_infos = Vec::new();
    for cfg in metadata.mixin_configs() {
        let rel = if has(&cfg) {
            Some(cfg.clone())
        } else if let Some((ns, p)) = cfg.split_once(':') {
            let candidate = format!("assets/{ns}/{p}");
            if has(&candidate) {
                Some(candidate)
            } else {
                None
            }
        } else {
            None
        };
        let Some(rel) = rel else {
            continue; // 缺失由调用方统一报 warning
        };
        match read(&rel) {
            Some(text) => match parse_mixin_config(&cfg, &text) {
                Ok(info) => {
                    // mixin 配置里声明的 mixin 类本身必须在模组包内存在（`package` + 类名 → .class）
                    for class in info.full_class_names() {
                        let path = format!("{}.class", class.replace('.', "/"));
                        if !has(&path) {
                            warnings.push(format!(
                                "mixin class not found in mod: {class} (expected {path})"
                            ));
                        }
                    }
                    mixin_config_infos.push(info);
                }
                Err(e) => warnings.push(format!("mixin config invalid: {e}")),
            },
            None => warnings.push(format!("mixin config unreadable: {rel}")),
        }
    }
    let mut access_widener_info = None;
    if let Some(aw) = metadata.access_widener.as_deref() {
        if has(aw) {
            match read(aw) {
                Some(text) => match parse_access_widener(&text) {
                    Ok(info) => access_widener_info = Some(info),
                    Err(e) => warnings.push(format!("{aw}: invalid accessWidener: {e}")),
                },
                None => warnings.push(format!("accessWidener unreadable: {aw}")),
            }
        }
    }
    StaticChecks {
        missing_entrypoints,
        mixin_config_infos,
        access_widener_info,
        warnings,
    }
}

#[derive(Clone, Debug)]
pub struct FabricEnvironment {
    pub mods: Vec<FabricMod>,
    pub errors: Vec<FabricDiscoverError>,
    pub warnings: Vec<String>,
    pub builtins: FabricBuiltins,
}

fn data_only_recipe_path(rel: &str) -> Option<String> {
    // rel 形如 `<namespace>/recipe/<...>.json`
    let (ns, rest) = rel.split_once('/')?;
    if !rest.starts_with("recipe/") || !rel.ends_with(".json") {
        return None;
    }
    Some(format!("{ns}:{rest}"))
}

fn collect_dir_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_dir_files(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// 在 jar 内按 Fabric 习惯找文件：先找根目录，再找 `assets/<ns>/...`。
fn jar_has_config(archive: &ZipArchive, config: &str) -> bool {
    if archive.contains(config) {
        return true;
    }
    let (ns, path) = match config.split_once(':') {
        Some((ns, p)) => (ns, p),
        None => (config.split('.').next().unwrap_or(config), config),
    };
    archive.contains(&format!("assets/{ns}/{path}"))
}

/// Fabric 版本比较：能解析成扩展 SemVer 就按 SemVer（忽略 build metadata），否则按字符串字典序。
fn version_order(a: &str, b: &str) -> std::cmp::Ordering {
    let norm = |v: &str| v.trim().trim_start_matches(['v', 'V']).to_string();
    let (na, nb) = (norm(a), norm(b));
    match (
        crate::version::Version::parse_fabric(&na),
        crate::version::Version::parse_fabric(&nb),
    ) {
        (Ok(va), Ok(vb)) => va.cmp(&vb),
        _ => na.cmp(&nb),
    }
}

/// 官方文档：嵌套 jar 必须声明为相对于所在 jar/目录根目录的路径（拒绝绝对路径、盘符与 `..`）。
fn is_safe_relative_jar_path(p: &str) -> bool {
    if p.is_empty() || p.starts_with('/') || p.starts_with('\\') {
        return false;
    }
    if p.len() >= 2 && p.as_bytes()[1] == b':' {
        return false;
    }
    !p.split(['/', '\\']).any(|c| c == "..")
}

impl FabricEnvironment {
    /// 扫描 `root`：
    /// - `root` 是 jar 文件 → 加载这一个 jar；
    /// - `root` 是解包模组目录（含 `fabric.mod.json`）→ 加载这一个目录；
    /// - `root` 是 mods 目录 → 逐个加载 `<dir>/<mod>/fabric.mod.json` 与 `<dir>/*.jar`（按文件名排序）。
    pub fn discover(root: &Path, builtins: &FabricBuiltins) -> Result<Self, FabricDiscoverError> {
        let mut env = FabricEnvironment {
            mods: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
            builtins: builtins.clone(),
        };
        if !root.exists() {
            return Err(FabricDiscoverError::Io(
                root.to_path_buf(),
                "not found".into(),
            ));
        }
        if root.is_file() {
            let data = fs::read(root)
                .map_err(|e| FabricDiscoverError::Io(root.to_path_buf(), e.to_string()))?;
            env.load_jar(root, data, ModSource::Jar(root.to_path_buf()), builtins, 0);
        } else if root.join(FABRIC_MOD_JSON).is_file() {
            env.load_dir(root, builtins);
        } else {
            let mut entries: Vec<PathBuf> = fs::read_dir(root)
                .map_err(|e| FabricDiscoverError::Io(root.to_path_buf(), e.to_string()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() && path.join(FABRIC_MOD_JSON).is_file() {
                    env.load_dir(&path, builtins);
                } else if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
                {
                    match fs::read(&path) {
                        Ok(data) => {
                            env.load_jar(&path, data, ModSource::Jar(path.clone()), builtins, 0)
                        }
                        Err(e) => env
                            .errors
                            .push(FabricDiscoverError::Io(path.clone(), e.to_string())),
                    }
                }
            }
        }
        env.mods.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        env.dedupe_duplicate_ids();
        Ok(env)
    }

    fn load_dir(&mut self, dir: &Path, builtins: &FabricBuiltins) {
        let manifest_path = dir.join(FABRIC_MOD_JSON);
        let text = match fs::read_to_string(&manifest_path) {
            Ok(t) => t,
            Err(e) => {
                self.errors.push(FabricDiscoverError::Io(
                    manifest_path.clone(),
                    e.to_string(),
                ));
                return;
            }
        };
        let (metadata, manifest) = match Self::parse_manifest(&text, &manifest_path, builtins) {
            Ok(v) => v,
            Err(e) => {
                self.errors.push(e);
                return;
            }
        };
        if !schema_version_is_first(&text) {
            self.warnings.push(format!(
                "{}: schemaVersion should be the first entry of {FABRIC_MOD_JSON} (official spec)",
                manifest.id
            ));
        }
        let mut all = Vec::new();
        if let Err(e) = collect_dir_files(dir, dir, &mut all) {
            self.errors
                .push(FabricDiscoverError::Io(dir.to_path_buf(), e.to_string()));
            return;
        }
        let mut recipes = Vec::new();
        let mut asset_files = Vec::new();
        let mut data_files = Vec::new();
        for rel in &all {
            if let Some(rest) = rel.strip_prefix("assets/") {
                let _ = rest;
                asset_files.push(rel.clone());
                continue;
            }
            if let Some(rest) = rel.strip_prefix("data/") {
                if let Some(path) = data_only_recipe_path(rest) {
                    if let Ok(json) = fs::read_to_string(dir.join(rel)) {
                        recipes.push(RecipeDecl {
                            path,
                            json,
                            owner: manifest.id.clone(),
                        });
                        continue;
                    }
                }
                data_files.push(rel.clone());
            }
        }
        let mut missing = Vec::new();
        for cfg in metadata.mixin_configs() {
            let exists = all.iter().any(|rel| {
                rel == &cfg
                    || cfg
                        .split_once(':')
                        .map(|(ns, p)| rel == &format!("assets/{ns}/{p}"))
                        .unwrap_or(false)
            });
            if !exists {
                missing.push(cfg.clone());
            }
        }
        if metadata.access_widener.is_some() {
            if let Some(aw) = &metadata.access_widener {
                if !all.iter().any(|rel| rel == aw) {
                    self.warnings.push(format!(
                        "{}: accessWidener file not found: {aw}",
                        manifest.id
                    ));
                }
            }
        }
        for cfg in &missing {
            self.warnings.push(format!(
                "{}: mixin config declared but not found: {cfg}",
                manifest.id
            ));
        }
        let mut nested = Vec::new();
        for entry in Self::nested_jar_entries_dir(dir, &metadata) {
            if is_safe_relative_jar_path(&entry) {
                nested.push(entry);
            } else {
                self.errors.push(FabricDiscoverError::InvalidNestedJarPath {
                    jar: dir.to_path_buf(),
                    entry,
                });
            }
        }
        for entry in &nested {
            let nested_path = dir.join(entry);
            match fs::read(&nested_path) {
                Ok(data) => {
                    if entry_count_ok(entry) {
                        self.load_jar(
                            &nested_path,
                            data,
                            ModSource::NestedJar {
                                jar: dir.to_path_buf(),
                                entry: entry.clone(),
                            },
                            builtins,
                            1,
                        );
                    }
                }
                Err(_) => self.errors.push(FabricDiscoverError::MissingNestedJar {
                    jar: dir.to_path_buf(),
                    entry: entry.clone(),
                }),
            }
        }
        let checks = run_static_checks(&metadata, &|p| all.iter().any(|rel| rel == p), |rel| {
            fs::read_to_string(dir.join(rel)).ok()
        });
        for w in &checks.warnings {
            self.warnings.push(format!("{}: {w}", manifest.id));
        }
        let (payload, payload_warnings) =
            scan_payload(&all, |rel| fs::read_to_string(dir.join(rel)).ok());
        for w in &payload_warnings {
            self.warnings.push(format!("{}: {w}", manifest.id));
        }
        let mixin_configs = metadata.mixin_configs();
        let access_widener = metadata.access_widener.clone();
        self.mods.push(FabricMod {
            metadata,
            manifest,
            source: ModSource::Directory(dir.to_path_buf()),
            path: dir.to_path_buf(),
            recipes,
            asset_files,
            data_files,
            mixin_configs,
            missing_mixin_configs: missing,
            access_widener,
            mixin_config_infos: checks.mixin_config_infos,
            access_widener_info: checks.access_widener_info,
            missing_entrypoints: checks.missing_entrypoints,
            payload,
            nested_jars: nested,
        });
    }

    fn load_jar(
        &mut self,
        jar_display: &Path,
        data: Vec<u8>,
        source: ModSource,
        builtins: &FabricBuiltins,
        depth: usize,
    ) {
        let archive = match ZipArchive::new(data) {
            Ok(a) => a,
            Err(e) => {
                self.errors.push(FabricDiscoverError::Zip {
                    path: jar_display.to_path_buf(),
                    error: e,
                });
                return;
            }
        };
        let text = match archive.read_str(FABRIC_MOD_JSON) {
            Ok(Some(t)) => t,
            Ok(None) => {
                if depth == 0 {
                    self.warnings.push(format!(
                        "{}: no {FABRIC_MOD_JSON} (not a Fabric mod, skipped)",
                        jar_display.display()
                    ));
                }
                return;
            }
            Err(e) => {
                self.errors.push(FabricDiscoverError::Zip {
                    path: jar_display.to_path_buf(),
                    error: e,
                });
                return;
            }
        };
        let manifest_path = PathBuf::from(format!("{}!/{FABRIC_MOD_JSON}", jar_display.display()));
        let (metadata, manifest) = match Self::parse_manifest(&text, &manifest_path, builtins) {
            Ok(v) => v,
            Err(e) => {
                self.errors.push(e);
                return;
            }
        };
        if !schema_version_is_first(&text) {
            self.warnings.push(format!(
                "{}: schemaVersion should be the first entry of {FABRIC_MOD_JSON} (official spec)",
                manifest.id
            ));
        }

        let mut recipes = Vec::new();
        let mut asset_files = Vec::new();
        let mut data_files = Vec::new();
        for name in archive.names() {
            if name.starts_with("assets/") {
                asset_files.push(name.to_string());
            } else if let Some(rest) = name.strip_prefix("data/") {
                if let Some(path) = data_only_recipe_path(rest) {
                    match archive.read_str(name) {
                        Ok(Some(json)) => {
                            recipes.push(RecipeDecl {
                                path,
                                json,
                                owner: manifest.id.clone(),
                            });
                            continue;
                        }
                        _ => continue,
                    }
                }
                data_files.push(name.to_string());
            }
        }

        let mut missing = Vec::new();
        for cfg in metadata.mixin_configs() {
            if !jar_has_config(&archive, &cfg) {
                missing.push(cfg.clone());
            }
        }
        for cfg in &missing {
            self.warnings.push(format!(
                "{}: mixin config declared but not found: {cfg}",
                manifest.id
            ));
        }
        if let Some(aw) = &metadata.access_widener {
            if !archive.contains(aw) {
                self.warnings.push(format!(
                    "{}: accessWidener file not found: {aw}",
                    manifest.id
                ));
            }
        }

        // 嵌套 jar：优先按 `jars` 字段；老模组没写 `jars` 时扫描 `META-INF/jars/*.jar`
        // 官方规范：`jars` 里的路径必须相对于所在 jar 的根目录
        let mut nested: Vec<String> = Vec::new();
        for entry in &metadata.jars {
            if is_safe_relative_jar_path(entry) {
                nested.push(entry.clone());
            } else {
                self.errors.push(FabricDiscoverError::InvalidNestedJarPath {
                    jar: jar_display.to_path_buf(),
                    entry: entry.clone(),
                });
            }
        }
        if metadata.jars.is_empty() {
            nested = archive
                .names()
                .filter(|n| {
                    n.starts_with("META-INF/jars/") && n.ends_with(".jar") && !n[13..].contains('/')
                })
                .map(str::to_string)
                .collect();
        }
        if depth < MAX_NESTED_DEPTH {
            for entry in &nested {
                match archive.read(entry) {
                    Ok(Some(bytes)) => {
                        let nested_display =
                            PathBuf::from(format!("{}!/{entry}", jar_display.display()));
                        // 存一份到临时目录不必要：错误/来源信息用路径字符串呈现
                        self.load_nested(
                            jar_display,
                            entry,
                            bytes,
                            builtins,
                            depth + 1,
                            &nested_display,
                        );
                    }
                    Ok(None) => {
                        if metadata.jars.iter().any(|j| j == entry) {
                            self.errors.push(FabricDiscoverError::MissingNestedJar {
                                jar: jar_display.to_path_buf(),
                                entry: entry.clone(),
                            });
                        }
                    }
                    Err(e) => self.errors.push(FabricDiscoverError::Zip {
                        path: jar_display.to_path_buf(),
                        error: e,
                    }),
                }
            }
        }

        let checks = run_static_checks(&metadata, &|p| archive.contains(p), |rel| {
            archive.read_str(rel).ok().flatten()
        });
        for w in &checks.warnings {
            self.warnings.push(format!("{}: {w}", manifest.id));
        }
        let all_names: Vec<String> = archive.names().map(str::to_string).collect();
        let (payload, payload_warnings) =
            scan_payload(&all_names, |rel| archive.read_str(rel).ok().flatten());
        for w in &payload_warnings {
            self.warnings.push(format!("{}: {w}", manifest.id));
        }
        let mixin_configs = metadata.mixin_configs();
        let access_widener = metadata.access_widener.clone();
        self.mods.push(FabricMod {
            metadata,
            manifest,
            source,
            path: jar_display.to_path_buf(),
            recipes,
            asset_files,
            data_files,
            mixin_configs,
            missing_mixin_configs: missing,
            access_widener,
            mixin_config_infos: checks.mixin_config_infos,
            access_widener_info: checks.access_widener_info,
            missing_entrypoints: checks.missing_entrypoints,
            payload,
            nested_jars: nested,
        });
    }

    fn load_nested(
        &mut self,
        parent_jar: &Path,
        entry: &str,
        bytes: Vec<u8>,
        builtins: &FabricBuiltins,
        depth: usize,
        display: &Path,
    ) {
        // 复用 load_jar，但来源记为 NestedJar 且保留父 jar 路径
        let source = ModSource::NestedJar {
            jar: parent_jar.to_path_buf(),
            entry: entry.to_string(),
        };
        self.load_jar(display, bytes, source, builtins, depth);
    }

    fn nested_jar_entries_dir(dir: &Path, metadata: &FabricModJson) -> Vec<String> {
        let mut entries = metadata.jars.clone();
        if entries.is_empty() {
            let jars_dir = dir.join("META-INF").join("jars");
            if let Ok(rd) = fs::read_dir(&jars_dir) {
                let mut names: Vec<String> = rd
                    .filter_map(|e| e.ok())
                    .filter(|e| {
                        e.path()
                            .extension()
                            .is_some_and(|x| x.eq_ignore_ascii_case("jar"))
                    })
                    .filter_map(|e| e.file_name().to_str().map(|s| format!("META-INF/jars/{s}")))
                    .collect();
                names.sort();
                entries = names;
            }
        }
        entries
    }

    fn parse_manifest(
        text: &str,
        path: &Path,
        builtins: &FabricBuiltins,
    ) -> Result<(FabricModJson, Manifest), FabricDiscoverError> {
        let metadata =
            FabricModJson::parse(text).map_err(|error| FabricDiscoverError::InvalidMetadata {
                path: path.to_path_buf(),
                error,
            })?;
        let manifest = metadata.to_manifest(builtins).map_err(|error| {
            FabricDiscoverError::InvalidMetadata {
                path: path.to_path_buf(),
                error,
            }
        })?;
        Ok((metadata, manifest))
    }

    /// 同一个模组 id 出现多个版本时（典型场景：mods 目录里的旧版 + 其它模组嵌套 jar 里的新版），
    /// 按 Fabric 规则「同一 id 只加载一个版本」挑最好的一个：可解析 SemVer 时按 SemVer 比大小，
    /// 解析不了按官方规则做字符串字典序比较；同版本时优先独立 jar/目录（非嵌套 jar）。
    fn dedupe_duplicate_ids(&mut self) {
        // 官方 loader/index.md：Fabric Loader 会「尝试满足依赖并加载合适的版本」。
        // 同一个 id 有多个候选版本时，先挑能满足其它模组 depends 约束、且不会被其它模组 breaks
        // 的版本；有多个满足的按版本号挑最高（同版本优先非嵌套 jar）。没有任何版本满足约束时
        // 退回最高版本并给 warning，后续依赖解析会如实报 VersionMismatch。
        let mut by_id: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, m) in self.mods.iter().enumerate() {
            by_id.entry(m.manifest.id.clone()).or_default().push(i);
        }
        let pick_best = |candidates: &[usize]| -> Option<usize> {
            let mut best: Option<usize> = None;
            for &i in candidates {
                let Some(cur) = best else {
                    best = Some(i);
                    continue;
                };
                let ord = version_order(
                    &self.mods[i].metadata.version,
                    &self.mods[cur].metadata.version,
                );
                let i_nested = matches!(self.mods[i].source, ModSource::NestedJar { .. });
                let cur_nested = matches!(self.mods[cur].source, ModSource::NestedJar { .. });
                let better = match ord {
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Equal => !i_nested && cur_nested,
                    std::cmp::Ordering::Less => false,
                };
                if better {
                    best = Some(i);
                }
            }
            best
        };
        let mut drop_idx: BTreeSet<usize> = BTreeSet::new();
        let mut new_warnings: Vec<String> = Vec::new();
        for (id, idxs) in by_id {
            if idxs.len() < 2 {
                continue;
            }
            // 候选版本是否满足所有「外部模组」对它（或它 provides 的别名）的 depends / breaks 约束
            let satisfies_all = |cand: usize| -> bool {
                let cm = &self.mods[cand].manifest;
                let cver = cm.semver();
                let candidates: BTreeSet<usize> = idxs.iter().copied().collect();
                let targets =
                    |dep: &str| -> bool { dep == id || cm.provides.iter().any(|p| p == dep) };
                for (j, other) in self.mods.iter().enumerate() {
                    if candidates.contains(&j) {
                        continue;
                    }
                    let om = &other.manifest;
                    for (dep, req_text) in &om.depends {
                        if !targets(dep) {
                            continue;
                        }
                        if let Ok(req) = crate::version::VersionReq::parse(req_text) {
                            if !req.matches(&cver) {
                                return false;
                            }
                        }
                    }
                    for (broken, req_text) in &om.breaks {
                        if !targets(broken) {
                            continue;
                        }
                        if let Ok(req) = crate::version::VersionReq::parse(req_text) {
                            if req.matches(&cver) {
                                return false;
                            }
                        }
                    }
                }
                true
            };
            let satisfying: Vec<usize> =
                idxs.iter().copied().filter(|&i| satisfies_all(i)).collect();
            let constrained = !satisfying.is_empty();
            let pool = if constrained {
                satisfying
            } else {
                idxs.clone()
            };
            let best = pick_best(&pool).unwrap_or(idxs[0]);
            let listed: Vec<String> = idxs
                .iter()
                .map(|&i| {
                    format!(
                        "{} @ {}",
                        self.mods[i].metadata.version,
                        self.mods[i].source.describe()
                    )
                })
                .collect();
            new_warnings.push(format!(
                "mod '{id}': multiple versions found [{}]; selected {} @ {}",
                listed.join(", "),
                self.mods[best].metadata.version,
                self.mods[best].source.describe()
            ));
            if !constrained {
                new_warnings.push(format!(
                    "mod '{id}': no candidate version satisfies all dependency constraints; selected {} anyway",
                    self.mods[best].metadata.version
                ));
            }
            for &i in &idxs {
                if i != best {
                    drop_idx.insert(i);
                }
            }
        }
        self.warnings.extend(new_warnings);
        if !drop_idx.is_empty() {
            let mut i = 0usize;
            self.mods.retain(|_| {
                let keep = !drop_idx.contains(&i);
                i += 1;
                keep
            });
        }
    }

    /// 某一侧可见的模组（对应 Fabric `environment`）。
    pub fn mods_for_side(&self, side: Side) -> Vec<&FabricMod> {
        self.mods
            .iter()
            .filter(|m| m.manifest.supports_side(side))
            .collect()
    }

    /// 解析某一侧的依赖图（内置依赖 `minecraft/fabricloader/java/fabric-api` 已在转换时消解）。
    pub fn resolve_for_side(&self, side: Side) -> Result<LoadPlan, Vec<GraphError>> {
        let mods = self.mods_for_side(side);
        let manifests: Vec<Manifest> = mods.iter().map(|m| m.manifest.clone()).collect();
        let sources: BTreeMap<String, String> = mods
            .iter()
            .map(|m| (m.manifest.id.clone(), m.source.describe()))
            .collect();
        resolve(&manifests, None, &sources)
    }

    /// 把纯数据 Fabric 模组（`NativeSupport::DataOnly`）的配方注册进 `plan`。
    /// 返回 (已注册模组 id, 配方条数)；含 Java 代码的模组会被跳过并记入 `skipped_jvm`。
    pub fn register_data_only(
        &self,
        side: Side,
        plan: &mut RegistryPlan,
    ) -> Result<DataRegisterReport, RegistryError> {
        let ctx = ConditionContext::for_env(self, side);
        self.register_data_only_with_context(side, plan, &ctx)
    }

    /// 同 `register_data_only`，但用调用方给的资源条件上下文（可自定义功能开关 / 已注册 id）。
    pub fn register_data_only_with_context(
        &self,
        side: Side,
        plan: &mut RegistryPlan,
        ctx: &ConditionContext,
    ) -> Result<DataRegisterReport, RegistryError> {
        let mut report = DataRegisterReport::default();
        for m in self.mods_for_side(side) {
            if !m.is_data_only() {
                report.skipped_jvm.push(m.manifest.id.clone());
                continue;
            }
            for r in &m.recipes {
                // Fabric API 资源条件（fabric:load_conditions）：不满足的配方不加载
                let outcome = super::conditions::evaluate_resource_conditions(&r.json, ctx);
                if !outcome.passes {
                    report.skipped_conditions.push((
                        r.path.clone(),
                        outcome
                            .reason
                            .unwrap_or_else(|| "load conditions failed".to_string()),
                    ));
                    continue;
                }
                plan.add_recipe(&r.owner, &r.path, &r.json)?;
                report.recipes += 1;
            }
            report.registered_mods.push(m.manifest.id.clone());
        }
        Ok(report)
    }

    /// 全部数据模组配方（不区分侧，供宿主按需组包）。
    pub fn data_only_recipes(&self) -> Vec<RecipeDecl> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for m in &self.mods {
            if !m.is_data_only() {
                continue;
            }
            for r in &m.recipes {
                if seen.insert((r.owner.clone(), r.path.clone())) {
                    out.push(r.clone());
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataRegisterReport {
    pub registered_mods: Vec<String>,
    pub skipped_jvm: Vec<String>,
    pub recipes: usize,
    /// 因 `fabric:load_conditions` 不满足而跳过的配方：`(配方路径, 原因)`。
    pub skipped_conditions: Vec<(String, String)>,
}

fn entry_count_ok(entry: &str) -> bool {
    // 路径穿越防护：拒绝绝对路径或 `..`
    !entry.starts_with('/') && !entry.split('/').any(|s| s == "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version::VersionReq;

    #[test]
    fn recipe_paths_follow_data_pack_layout() {
        assert_eq!(
            data_only_recipe_path("demo/recipe/crafting/foo.json").as_deref(),
            Some("demo:recipe/crafting/foo.json")
        );
        assert_eq!(data_only_recipe_path("demo/loot_table/x.json"), None);
        assert_eq!(data_only_recipe_path("demo/recipe/x.json.bak"), None);
    }

    #[test]
    fn version_req_wildcards_from_fabric_deps_parse() {
        let req = VersionReq::parse(">=1.2.0, <1.3.0 || >=2.0.0, <2.1.0").unwrap();
        assert!(req.matches(&crate::version::Version::parse("1.2.5").unwrap()));
        assert!(!req.matches(&crate::version::Version::parse("1.3.0").unwrap()));
    }
}
