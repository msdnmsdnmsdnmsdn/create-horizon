//! Fabric Installer 风格的游戏版本安装：
//! 「选择一个版本文件夹 → 复制一份到新版本文件夹 → 注入加载器」。
//!
//! 流程与 Fabric 官方安装器对齐：
//! 1. 解析位置：传版本文件夹、`versions/` 目录或 Minecraft 根目录（含 `versions/`）都可以；
//! 2. 把选中的版本文件夹（`<version>.json`、`<version>.jar` 及其他文件）复制到
//!    `versions/<new-id>/`，jar 重命名为 `<new-id>.jar`；
//! 3. 注入 `<new-id>.json`：`id`、`inheritsFrom`、`mainClass`、`libraries`（加载器库）、`arguments.jvm`；
//! 4. 可选把 loader 的 jar 放进 `libraries/org/horizon/horizon-loader/<ver>/`；
//! 5. 可选向 Minecraft 根目录的 `launcher_profiles.json` 里新增一个启动配置（同 Fabric installer 的 profile）。
//!
//! 原版本文件夹不会被改动。

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 注入到版本 json 的加载器主类（与 Fabric 的 `KnotClient` 对应）。
pub const LOADER_MAIN_CLASS: &str = "org.horizon.loader.launch.Main";
pub const LOADER_GROUP_ID: &str = "org.horizon";
pub const LOADER_ARTIFACT: &str = "horizon-loader";
/// 传给 JVM 的参数：让宿主知道这是注入过的版本（并保留 Fabric 的 `FabricMcEmu` 兼容标记）。
pub const EMULATE_MAIN_ARG: &str = "-DFabricMcEmu=net.minecraft.client.main.Main";

#[derive(Clone, Debug)]
pub struct InstallRequest {
    /// 版本文件夹 / `versions/` 目录 / Minecraft 根目录（含 `versions/`）。
    pub path: PathBuf,
    /// 要安装的版本 id（当 `path` 是 `versions/` 或根目录时使用；`None` 且无法推断时返回可选列表错误）。
    pub version: Option<String>,
    /// 新版本 id；默认 `horizon-loader-<loader_version>-<version>`（同 Fabric `fabric-loader-<ver>-<mcver>`）。
    pub new_id: Option<String>,
    pub loader_version: String,
    /// 可选：加载器 jar，复制到 `libraries/org/horizon/horizon-loader/<ver>/horizon-loader-<ver>.jar`。
    pub loader_jar: Option<PathBuf>,
    /// 是否注入 `launcher_profiles.json`（文件存在且该字段为 true 时才写）。
    pub profile: bool,
    /// 目标版本文件夹已存在时是否覆盖。
    pub force: bool,
    /// 只打印/返回计划，不写盘。
    pub dry_run: bool,
}

impl InstallRequest {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            version: None,
            new_id: None,
            loader_version: env!("CARGO_PKG_VERSION").to_string(),
            loader_jar: None,
            profile: true,
            force: false,
            dry_run: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct InstallReport {
    pub minecraft_root: Option<PathBuf>,
    pub versions_dir: PathBuf,
    pub original_version: String,
    pub original_dir: PathBuf,
    pub new_version_id: String,
    pub new_dir: PathBuf,
    /// 复制到新文件夹里的相对路径。
    pub copied_files: Vec<String>,
    /// 如果重命名了游戏 jar：`(旧文件名, 新文件名)`。
    pub renamed_jar: Option<(String, String)>,
    /// 注入写进新版本 json 的字段名。
    pub injected: Vec<String>,
    pub library_jar: Option<PathBuf>,
    pub profile_updated: Option<PathBuf>,
    pub warnings: Vec<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub enum InstallError {
    NotFound(PathBuf),
    NoVersionJson(PathBuf),
    VersionNotSelected {
        versions_dir: PathBuf,
        available: Vec<String>,
    },
    VersionNotFound {
        versions_dir: PathBuf,
        version: String,
        available: Vec<String>,
    },
    TargetExists(PathBuf),
    InvalidId(String),
    Io(PathBuf, String),
    Json(PathBuf, String),
    LoaderJarMissing(PathBuf),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::NotFound(p) => write!(f, "path not found: {}", p.display()),
            InstallError::NoVersionJson(p) => write!(f, "no version json found in {}", p.display()),
            InstallError::VersionNotSelected {
                versions_dir,
                available,
            } => write!(
                f,
                "no version selected in {} (use --version <id>; available: {})",
                versions_dir.display(),
                if available.is_empty() {
                    "<none>".to_string()
                } else {
                    available.join(", ")
                }
            ),
            InstallError::VersionNotFound {
                versions_dir,
                version,
                available,
            } => write!(
                f,
                "version '{version}' not found in {} (available: {})",
                versions_dir.display(),
                if available.is_empty() {
                    "<none>".to_string()
                } else {
                    available.join(", ")
                }
            ),
            InstallError::TargetExists(p) => write!(
                f,
                "target version folder already exists: {} (use --force to overwrite)",
                p.display()
            ),
            InstallError::InvalidId(id) => write!(f, "invalid version id: {id}"),
            InstallError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            InstallError::Json(p, e) => write!(f, "{}: invalid json: {e}", p.display()),
            InstallError::LoaderJarMissing(p) => {
                write!(f, "loader jar not found: {}", p.display())
            }
        }
    }
}

impl std::error::Error for InstallError {}

fn io_err(p: &Path) -> impl FnOnce(std::io::Error) -> InstallError + '_ {
    move |e| InstallError::Io(p.to_path_buf(), e.to_string())
}

/// 校验版本 id：非空，只允许 `A-Z a-z 0-9 _ . - +`（同 Minecraft 版本文件夹命名习惯，避免路径穿越）。
pub fn validate_version_id(id: &str) -> Result<(), InstallError> {
    if id.is_empty() || id.len() > 128 {
        return Err(InstallError::InvalidId(id.to_string()));
    }
    if id.starts_with('.') {
        return Err(InstallError::InvalidId(id.to_string()));
    }
    let ok = id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
    if !ok {
        return Err(InstallError::InvalidId(id.to_string()));
    }
    Ok(())
}

/// 列出 `versions/` 目录下带 json 的版本（按名字排序）。
pub fn list_versions(versions_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(versions_dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() && version_json_in_dir(&p).is_some() {
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                out.push(name.to_string());
            }
        }
    }
    out.sort();
    out
}

/// 版本目录里的版本 json：优先 `<目录名>.json`，否则找第一个带 `id` 字段的 `*.json`。
pub fn version_json_in_dir(dir: &Path) -> Option<PathBuf> {
    let name = dir.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    let direct = dir.join(format!("{name}.json"));
    if direct.is_file() {
        return Some(direct);
    }
    let mut candidates: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| !p.file_name().is_some_and(|n| n == "launcher_profiles.json"))
        .filter(|p| {
            fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .map(|v| v.get("id").is_some())
                .unwrap_or(false)
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

struct Layout {
    versions_dir: PathBuf,
    minecraft_root: Option<PathBuf>,
    /// 当 `path` 直接就是一个版本文件夹时记录。
    direct_version_dir: Option<PathBuf>,
}

fn looks_like_versions_dir(dir: &Path) -> bool {
    dir.is_dir()
        && fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.path().is_dir() && version_json_in_dir(&e.path()).is_some())
            })
            .unwrap_or(false)
}

fn resolve_layout(path: &Path) -> Result<Layout, InstallError> {
    if !path.exists() {
        return Err(InstallError::NotFound(path.to_path_buf()));
    }
    // Minecraft 根目录：含 versions/ 子目录
    let versions_sub = path.join("versions");
    if versions_sub.is_dir() {
        return Ok(Layout {
            versions_dir: versions_sub,
            minecraft_root: Some(path.to_path_buf()),
            direct_version_dir: None,
        });
    }
    // `path` 自身就是一个版本文件夹（含版本 json，或目录名不是 versions 但里面有 json）
    if version_json_in_dir(path).is_some() {
        let versions_dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf());
        let root = versions_dir.parent().map(Path::to_path_buf);
        return Ok(Layout {
            versions_dir,
            minecraft_root: root,
            direct_version_dir: Some(path.to_path_buf()),
        });
    }
    // `versions/` 目录
    if path.file_name().and_then(|s| s.to_str()) == Some("versions")
        || looks_like_versions_dir(path)
    {
        return Ok(Layout {
            versions_dir: path.to_path_buf(),
            minecraft_root: path.parent().map(Path::to_path_buf),
            direct_version_dir: None,
        });
    }
    Err(InstallError::NoVersionJson(path.to_path_buf()))
}

/// 把 Unix 时间格式化成 `YYYY-MM-DDTHH:MM:SSZ`（UTC），用于版本 json 的 `time` 与启动配置的时间戳。
pub fn iso8601_utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant 的 civil_from_days 算法
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        y += 1;
    }
    format!("{y:04}-{month:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn read_json(path: &Path) -> Result<Value, InstallError> {
    let text = fs::read_to_string(path).map_err(io_err(path))?;
    serde_json::from_str(&text).map_err(|e| InstallError::Json(path.to_path_buf(), e.to_string()))
}

fn write_json(path: &Path, value: &Value) -> Result<(), InstallError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| InstallError::Json(path.to_path_buf(), e.to_string()))?;
    fs::write(path, format!("{text}\n")).map_err(io_err(path))
}

/// Fabric installer 风格的注入内容：返回注入后的版本 json 与写入的字段名列表。
pub fn build_injected_version_json(
    original: &Value,
    original_version: &str,
    new_version_id: &str,
    loader_version: &str,
    now_iso: &str,
) -> Value {
    let mut out: Map<String, Value> = original.as_object().cloned().unwrap_or_default();
    let mut injected = Vec::new();

    out.insert("id".into(), json!(new_version_id));
    out.insert("inheritsFrom".into(), json!(original_version));
    injected.push("id".to_string());
    injected.push("inheritsFrom".to_string());

    out.insert("mainClass".into(), json!(LOADER_MAIN_CLASS));
    injected.push("mainClass".to_string());

    // Fabric 的版本 json：子版本只带自己的库，父版本的库通过 inheritsFrom 合并进来
    let loader_lib =
        json!({ "name": format!("{LOADER_GROUP_ID}:{LOADER_ARTIFACT}:{loader_version}") });
    out.insert("libraries".into(), json!([loader_lib]));
    injected.push("libraries".to_string());

    // `arguments`：保留原有（若有）的额外参数，再追加加载器 JVM 参数；game 保证是数组
    let mut args = out
        .get("arguments")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let game = args
        .get("game")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    args.insert("game".into(), Value::Array(game));
    let mut jvm = args
        .get("jvm")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let loader_args = [
        format!("-Dhorizon.loader.version={loader_version}"),
        EMULATE_MAIN_ARG.to_string(),
    ];
    for a in &loader_args {
        if !jvm.iter().any(|v| v.as_str() == Some(a.as_str())) {
            jvm.push(json!(a));
        }
    }
    args.insert("jvm".into(), Value::Array(jvm));
    out.insert("arguments".into(), Value::Object(args));
    injected.push("arguments.jvm".to_string());

    out.insert("time".into(), json!(now_iso));
    injected.push("time".to_string());

    // 记录来源版本，便于排查（类似 Fabric installer 的 custom 字段）
    let mut meta = out
        .get("horizonLoader")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    meta.insert("loaderVersion".into(), json!(loader_version));
    meta.insert("inheritsFrom".into(), json!(original_version));
    meta.insert(
        "originalMainClass".into(),
        original.get("mainClass").cloned().unwrap_or(Value::Null),
    );
    out.insert("horizonLoader".into(), Value::Object(meta));
    injected.push("horizonLoader".to_string());

    Value::Object(out)
}

fn profile_key(new_version_id: &str) -> String {
    new_version_id.to_string()
}

fn inject_launcher_profile(
    minecraft_root: &Path,
    new_version_id: &str,
    loader_version: &str,
    now_iso: &str,
    dry_run: bool,
) -> Result<Option<PathBuf>, InstallError> {
    let profiles_path = minecraft_root.join("launcher_profiles.json");
    if !profiles_path.is_file() {
        return Ok(None);
    }
    let mut doc = read_json(&profiles_path)?;
    let key = profile_key(new_version_id);
    {
        let Some(root) = doc.as_object_mut() else {
            return Err(InstallError::Json(
                profiles_path.clone(),
                "root is not an object".into(),
            ));
        };
        let profiles = root
            .entry("profiles".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        let Some(map) = profiles.as_object_mut() else {
            return Err(InstallError::Json(
                profiles_path.clone(),
                "profiles is not an object".into(),
            ));
        };
        let mut entry = map
            .get(&key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        entry.insert("name".into(), json!(new_version_id));
        entry.insert("type".into(), json!("custom"));
        entry.insert("lastVersionId".into(), json!(new_version_id));
        entry
            .entry("created".to_string())
            .or_insert_with(|| json!(now_iso));
        entry.insert("lastUsed".into(), json!(now_iso));
        entry
            .entry("icon".to_string())
            .or_insert_with(|| json!("grass"));
        entry.insert("horizonLoaderVersion".into(), json!(loader_version));
        map.insert(key, Value::Object(entry));
    }
    if !dry_run {
        write_json(&profiles_path, &doc)?;
    }
    Ok(Some(profiles_path))
}

/// 安装：复制选中的版本文件夹 → 注入版本 json →（可选）复制 loader jar →（可选）写启动配置。
pub fn install(req: &InstallRequest) -> Result<InstallReport, InstallError> {
    validate_version_id(&req.loader_version)?;
    let layout = resolve_layout(&req.path)?;
    let versions = list_versions(&layout.versions_dir);

    // 1) 选版本
    let (original_version, original_dir) = match (&req.version, &layout.direct_version_dir) {
        (Some(v), _) => {
            let dir = layout.versions_dir.join(v);
            if !dir.is_dir() || version_json_in_dir(&dir).is_none() {
                return Err(InstallError::VersionNotFound {
                    versions_dir: layout.versions_dir.clone(),
                    version: v.clone(),
                    available: versions,
                });
            }
            let json_path = version_json_in_dir(&dir).unwrap();
            let id = read_json(&json_path)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| v.clone());
            (id, dir)
        }
        (None, Some(dir)) => {
            let json_path =
                version_json_in_dir(dir).ok_or_else(|| InstallError::NoVersionJson(dir.clone()))?;
            let id = read_json(&json_path)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| {
                    dir.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .to_string()
                });
            (id, dir.clone())
        }
        (None, None) => {
            return Err(InstallError::VersionNotSelected {
                versions_dir: layout.versions_dir.clone(),
                available: versions,
            });
        }
    };
    validate_version_id(&original_version)?;

    let new_id = req
        .new_id
        .clone()
        .unwrap_or_else(|| format!("horizon-loader-{}-{}", req.loader_version, original_version));
    validate_version_id(&new_id)?;
    if new_id == original_version {
        return Err(InstallError::InvalidId(format!(
            "new version id must differ from original version: {new_id}"
        )));
    }
    let new_dir = layout.versions_dir.join(&new_id);
    if new_dir.exists() && !req.force {
        return Err(InstallError::TargetExists(new_dir));
    }
    let original_json_path = version_json_in_dir(&original_dir)
        .ok_or_else(|| InstallError::NoVersionJson(original_dir.clone()))?;
    let original_json = read_json(&original_json_path)?;
    let original_json_name = original_json_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();

    if let Some(jar) = &req.loader_jar {
        if !jar.is_file() {
            return Err(InstallError::LoaderJarMissing(jar.clone()));
        }
    }

    let now = iso8601_utc(SystemTime::now());
    let mut warnings = Vec::new();
    let mut copied_files = Vec::new();
    let mut renamed_jar = None;
    let mut library_jar = None;
    let mut profile_updated = None;

    // 2) 复制版本文件夹（跳过原版本 json，写盘时换成注入后的 json）
    if !req.dry_run {
        if new_dir.exists() {
            fs::remove_dir_all(&new_dir).map_err(io_err(&new_dir))?;
        }
        fs::create_dir_all(&new_dir).map_err(io_err(&new_dir))?;
    }

    // 计划阶段要列出将被复制的文件（dry-run 也给出完整报告）
    let mut entries: Vec<PathBuf> = fs::read_dir(&original_dir)
        .map_err(io_err(&original_dir))?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    let old_jar_name = format!("{original_version}.jar");
    let new_jar_name = format!("{new_id}.jar");
    let mut plan_copy: Vec<(PathBuf, String, String)> = Vec::new(); // (src, rel, dst_rel)
    for entry in &entries {
        let name = entry
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if entry.is_dir() {
            let mut inner = Vec::new();
            collect_plan(entry, &name, &mut inner)?;
            for (src, rel) in inner {
                plan_copy.push((src, rel.clone(), rel));
            }
        } else if entry.is_file() {
            if name == original_json_name {
                continue; // 原 json 不再复制，替换为注入后的 <new-id>.json
            }
            let dst_rel = if name == old_jar_name {
                new_jar_name.clone()
            } else {
                name.clone()
            };
            plan_copy.push((entry.clone(), name, dst_rel));
        }
    }
    // 兼容：原版本 jar 命名不是 `<version>.jar`（比如定义在 json 的 jar 字段）时也尝试重命名
    if !plan_copy.iter().any(|(_, _, dst)| dst == &new_jar_name) {
        if let Some(jar_field) = original_json.get("jar").and_then(Value::as_str) {
            if let Some(hit) = plan_copy
                .iter_mut()
                .find(|(_, src_rel, _)| src_rel == jar_field)
            {
                hit.2 = new_jar_name.clone();
            }
        }
    }

    for (src, src_rel, dst_rel) in &plan_copy {
        if src_rel == &old_jar_name && dst_rel == &new_jar_name {
            renamed_jar = Some((src_rel.clone(), dst_rel.clone()));
        }
        if !req.dry_run {
            let dst = new_dir.join(dst_rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(io_err(parent))?;
            }
            fs::copy(src, &dst).map_err(io_err(src))?;
        }
        copied_files.push(dst_rel.clone());
    }
    if renamed_jar.is_none() {
        warnings.push(format!(
            "no game jar named {old_jar_name} in {}; version inherits parent jar",
            original_dir.display()
        ));
    }

    // 3) 注入版本 json
    let injected_json = build_injected_version_json(
        &original_json,
        &original_version,
        &new_id,
        &req.loader_version,
        &now,
    );
    let injected: Vec<String> = injected_json
        .as_object()
        .map(|m| m.keys().cloned().collect::<Vec<String>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|k| original_json.get(k.as_str()) != injected_json.get(k.as_str()))
        .collect();
    let new_json_path = new_dir.join(format!("{new_id}.json"));
    if !req.dry_run {
        write_json(&new_json_path, &injected_json)?;
    }
    copied_files.push(format!("{new_id}.json"));

    // 4) 可选：把 loader jar 放进 libraries/org/horizon/horizon-loader/<ver>/
    if let Some(jar) = &req.loader_jar {
        let libs_root = layout
            .minecraft_root
            .clone()
            .unwrap_or_else(|| layout.versions_dir.clone());
        let dest_dir = libs_root
            .join("libraries")
            .join("org")
            .join("horizon")
            .join("horizon-loader")
            .join(&req.loader_version);
        let dest = dest_dir.join(format!("horizon-loader-{}.jar", req.loader_version));
        if !req.dry_run {
            fs::create_dir_all(&dest_dir).map_err(io_err(&dest_dir))?;
            fs::copy(jar, &dest).map_err(io_err(jar))?;
        }
        library_jar = Some(dest);
    }

    // 5) 可选：注入 launcher_profiles.json
    if req.profile {
        if let Some(root) = &layout.minecraft_root {
            profile_updated =
                inject_launcher_profile(root, &new_id, &req.loader_version, &now, req.dry_run)?;
            if profile_updated.is_none() && !req.dry_run {
                warnings.push(format!(
                    "{} not found; skipped launcher profile injection",
                    root.join("launcher_profiles.json").display()
                ));
            }
        }
    }

    Ok(InstallReport {
        minecraft_root: layout.minecraft_root,
        versions_dir: layout.versions_dir,
        original_version,
        original_dir,
        new_version_id: new_id,
        new_dir,
        copied_files,
        renamed_jar,
        injected,
        library_jar,
        profile_updated,
        warnings,
        dry_run: req.dry_run,
    })
}

fn collect_plan(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(PathBuf, String)>,
) -> Result<(), InstallError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(io_err(dir))?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for entry in entries {
        let name = entry
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let rel = format!("{prefix}/{name}");
        if entry.is_dir() {
            collect_plan(&entry, &rel, out)?;
        } else if entry.is_file() {
            out.push((entry, rel));
        }
    }
    Ok(())
}

/// 读取一个版本文件夹的摘要（`versions` 列表用）。
#[derive(Clone, Debug)]
pub struct VersionSummary {
    pub id: String,
    pub dir: PathBuf,
    pub json_path: PathBuf,
    pub main_class: Option<String>,
    pub has_jar: bool,
    pub inherits_from: Option<String>,
}

impl VersionSummary {
    /// 该版本是否已经注入过本加载器（`mainClass == LOADER_MAIN_CLASS`）。
    pub fn is_loader_injected(&self) -> bool {
        self.main_class.as_deref() == Some(LOADER_MAIN_CLASS)
    }
}

/// `inspect_path` 的结果：一个路径（版本文件夹 / versions/ / .minecraft 根目录）里能看到的版本与布局。
#[derive(Clone, Debug)]
pub struct InspectedPath {
    pub path: PathBuf,
    pub versions_dir: PathBuf,
    pub minecraft_root: Option<PathBuf>,
    /// 当 `path` 直接就是一个版本文件夹时，这是那个版本。
    pub direct_version: Option<VersionSummary>,
    /// 可选的版本列表（`versions_dir` 下所有带 json 的版本文件夹）。
    pub versions: Vec<VersionSummary>,
}

/// 查看一个路径里有哪些可选版本（GUI / CLI 共用）。
pub fn inspect_path(path: &Path) -> Result<InspectedPath, InstallError> {
    let layout = resolve_layout(path)?;
    let mut versions = Vec::new();
    for id in list_versions(&layout.versions_dir) {
        if let Some(sum) = summarize_version(&layout.versions_dir.join(&id)) {
            versions.push(sum);
        }
    }
    let direct_version = layout
        .direct_version_dir
        .as_ref()
        .and_then(|d| summarize_version(d));
    Ok(InspectedPath {
        path: path.to_path_buf(),
        versions_dir: layout.versions_dir,
        minecraft_root: layout.minecraft_root,
        direct_version,
        versions,
    })
}

pub fn summarize_version(dir: &Path) -> Option<VersionSummary> {
    let json_path = version_json_in_dir(dir)?;
    let doc = read_json(&json_path).ok()?;
    let id = doc
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            dir.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string()
        });
    Some(VersionSummary {
        has_jar: dir.join(format!("{id}.jar")).is_file(),
        main_class: doc
            .get("mainClass")
            .and_then(Value::as_str)
            .map(str::to_string),
        inherits_from: doc
            .get("inheritsFrom")
            .and_then(Value::as_str)
            .map(str::to_string),
        id,
        dir: dir.to_path_buf(),
        json_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_formatting() {
        assert_eq!(iso8601_utc(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        // 2026-12-26T00:00:00Z
        assert_eq!(
            iso8601_utc(UNIX_EPOCH + std::time::Duration::from_secs(1_798_243_200)),
            "2026-12-26T00:00:00Z"
        );
    }

    #[test]
    fn version_id_validation() {
        assert!(validate_version_id("horizon-loader-0.1.0-1.21.1").is_ok());
        assert!(validate_version_id("").is_err());
        assert!(validate_version_id("../evil").is_err());
        assert!(validate_version_id(".hidden").is_err());
        assert!(validate_version_id("a/b").is_err());
    }

    #[test]
    fn injected_json_mirrors_fabric_shape() {
        let original = json!({
            "id": "1.21.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "libraries": [{"name": "com.mojang:brigadier:1.0.18"}],
            "arguments": {"game": ["--username", "${auth_player_name}"], "jvm": ["-Xmx2G"]}
        });
        let injected = build_injected_version_json(
            &original,
            "1.21.1",
            "horizon-loader-0.1.0-1.21.1",
            "0.1.0",
            "2026-12-26T00:00:00Z",
        );
        assert_eq!(injected["id"], "horizon-loader-0.1.0-1.21.1");
        assert_eq!(injected["inheritsFrom"], "1.21.1");
        assert_eq!(injected["mainClass"], LOADER_MAIN_CLASS);
        assert_eq!(
            injected["libraries"],
            json!([{ "name": "org.horizon:horizon-loader:0.1.0" }])
        );
        let jvm = injected["arguments"]["jvm"].as_array().unwrap();
        assert!(jvm.iter().any(|v| v == "-Xmx2G"));
        assert!(jvm.iter().any(|v| v == "-Dhorizon.loader.version=0.1.0"));
        assert!(jvm.iter().any(|v| v == EMULATE_MAIN_ARG));
        assert_eq!(injected["arguments"]["game"].as_array().unwrap().len(), 2);
        assert_eq!(
            injected["horizonLoader"]["originalMainClass"],
            "net.minecraft.client.main.Main"
        );
        assert_eq!(injected["time"], "2026-12-26T00:00:00Z");
        // 原对象不被修改
        assert_eq!(original["id"], "1.21.1");
    }
}
