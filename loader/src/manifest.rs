//! `horizon.mod.json` 清单：格式借 Fabric 的 `fabric.mod.json`（id/version/entrypoints/depends）。

use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "horizon.mod.json";
pub const SCHEMA_VERSION: u32 = 1;
/// 引擎自身的伪模组 id，`depends` 里可写 `"horizon": ">=26.3.0"` 校验引擎版本。
pub const ENGINE_ID: &str = "horizon";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entrypoints {
    /// 服务端/通用入口（'a::b::c' 形式的 Rust 类型路径或注册键，由宿主 catalog 决定怎么解析）。
    #[serde(default)]
    pub main: Vec<String>,
    #[serde(default)]
    pub client: Vec<String>,
    #[serde(default)]
    pub server: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    /// `"*"` / `"client"` / `"server"`
    #[serde(default)]
    pub environment: Option<String>,
    #[serde(default)]
    pub entrypoints: Entrypoints,
    /// 依赖 -> 版本范围，如 `{"create": "^0.1.0", "horizon": ">=26.3.0"}`
    #[serde(default)]
    pub depends: BTreeMap<String, String>,
    /// 可选依赖：在就会按范围要求，不在也不报错
    #[serde(default)]
    pub recommends: BTreeMap<String, String>,
    /// 虚拟模组 id（对应 Fabric 的 `provides`）：别的模组可以 `depends` 这些 id，
    /// 版本按本模组的 `version` 算。例如 `create-addon` 可以声明 `"provides": ["create-api"]`。
    #[serde(default)]
    pub provides: Vec<String>,
    /// 不兼容方：`{"other-mod": "*"}` 或范围（装了就报错）
    #[serde(default)]
    pub breaks: BTreeMap<String, String>,
    /// 冲突方（对应 Fabric `conflicts` / Forge 的加载警告）：装了只给 warning，不阻止加载
    #[serde(default)]
    pub conflicts: BTreeMap<String, String>,
    /// Mixin/补丁声明（对应 Horizon 的 `native.mixin`）
    #[serde(default)]
    pub mixins: Vec<String>,
    /// 加载顺序约束（对应 Forge `mods.toml` 的 `ordering.after` / NeoForge `[[mods]]` 的 `after`）：
    /// 本模组必须排在列出的模组之后；列出的模组没装就忽略（仅给提示）。
    #[serde(default)]
    pub load_after: Vec<String>,
    /// 本模组必须排在列出的模组之前；列出的模组没装就忽略。
    #[serde(default)]
    pub load_before: Vec<String>,
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone)]
pub enum ManifestError {
    Io(PathBuf, String),
    Json(PathBuf, String),
    UnsupportedSchema(PathBuf, u32),
    InvalidId(String),
    InvalidVersion(String),
    InvalidEnv(String),
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ManifestError::Json(p, e) => write!(f, "{}: invalid json: {e}", p.display()),
            ManifestError::UnsupportedSchema(p, v) => {
                write!(f, "{}: unsupported schemaVersion {v}", p.display())
            }
            ManifestError::InvalidId(id) => write!(f, "invalid mod id: {id}"),
            ManifestError::InvalidVersion(v) => write!(f, "invalid version: {v}"),
            ManifestError::InvalidEnv(e) => write!(f, "invalid environment: {e}"),
        }
    }
}

impl std::error::Error for ManifestError {}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let manifest: Manifest = serde_json::from_str(text)
            .map_err(|e| ManifestError::Json(PathBuf::from("<inline>"), e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn from_path(path: &Path) -> Result<Self, ManifestError> {
        if !path.exists() {
            return Err(ManifestError::Io(
                path.to_path_buf(),
                "file not found".into(),
            ));
        }
        let text = fs::read_to_string(path)
            .map_err(|e| ManifestError::Io(path.to_path_buf(), e.to_string()))?;
        let manifest: Manifest = serde_json::from_str(&text)
            .map_err(|e| ManifestError::Json(path.to_path_buf(), e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// 校验清单（Horizon 原生清单要求版本号是严格 SemVer）。
    pub fn validate(&self) -> Result<(), ManifestError> {
        self.validate_inner(false)
    }

    /// 校验由 Fabric 清单（`fabric.mod.json`）转换来的清单：版本号允许是纯字符串版本（Fabric 规则）。
    pub(crate) fn validate_fabric(&self) -> Result<(), ManifestError> {
        self.validate_inner(true)
    }

    fn validate_inner(&self, allow_plain_version: bool) -> Result<(), ManifestError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema(
                PathBuf::new(),
                self.schema_version,
            ));
        }
        validate_mod_id(&self.id).map_err(ManifestError::InvalidId)?;
        let version_ok = if allow_plain_version {
            Version::parse_fabric(&self.version).is_ok()
        } else {
            Version::parse(&self.version).is_ok()
        };
        if !version_ok {
            return Err(ManifestError::InvalidVersion(
                Version::parse(&self.version)
                    .err()
                    .map(|e| e.0)
                    .unwrap_or_default(),
            ));
        }
        if let Some(env) = &self.environment {
            if !matches!(env.as_str(), "*" | "client" | "server") {
                return Err(ManifestError::InvalidEnv(env.clone()));
            }
        }
        for provided in &self.provides {
            validate_mod_id(provided).map_err(ManifestError::InvalidId)?;
            if provided == &self.id {
                return Err(ManifestError::InvalidId(format!(
                    "{}: provides its own id",
                    self.id
                )));
            }
        }
        Ok(())
    }

    /// 解析后的版本号。
    pub fn semver(&self) -> Version {
        Version::parse_fabric(&self.version).expect("validated in validate()")
    }
}

/// 运行侧（对应 Fabric 按 `environment` 只在客户端/服务端加载）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

impl Side {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "client" => Some(Side::Client),
            "server" => Some(Side::Server),
            _ => None,
        }
    }
}

impl Manifest {
    /// 清单的 `environment`（`"*"` / `"client"` / `"server"`，缺省 `"*"`）是否允许在 `side` 上加载。
    pub fn supports_side(&self, side: Side) -> bool {
        match self.environment.as_deref() {
            None | Some("*") => true,
            Some("client") => side == Side::Client,
            Some("server") => side == Side::Server,
            _ => false,
        }
    }
}

/// 模组 id 规则（对齐 Fabric Loader）：2..=64 个字符，必须以小写字母开头，
/// 其余只能是小写字母/数字/`_`/`-`。
pub fn validate_mod_id(id: &str) -> Result<(), String> {
    if id.len() < 2 || id.len() > 64 {
        return Err(format!("must be 2..=64 chars, got {}: {id}", id.len()));
    }
    let first_ok = id.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    if !first_ok {
        return Err(format!("must start with a lowercase letter: {id}"));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(format!("only a-z 0-9 _ - allowed: {id}"));
    }
    Ok(())
}
