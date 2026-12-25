//! 模组启用/禁用清单（类似 Horizon 的 `mods.list`、NeoForge 的模组列表），落盘为 JSON。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const MODLIST_FILE: &str = "mods.list.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModList {
    /// 显式启用的模组 id（一般不需要，默认全启用）。
    #[serde(default)]
    pub enabled: BTreeSet<String>,
    /// 显式禁用的模组 id。
    #[serde(default)]
    pub disabled: BTreeSet<String>,
}

#[derive(Debug)]
pub enum ModListError {
    Io(PathBuf, String),
    Json(PathBuf, String),
}

impl std::fmt::Display for ModListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModListError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ModListError::Json(p, e) => write!(f, "{}: invalid json: {e}", p.display()),
        }
    }
}

impl std::error::Error for ModListError {}

impl ModList {
    pub fn load(dir: &Path) -> Result<Self, ModListError> {
        let path = dir.join(MODLIST_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| ModListError::Json(path.clone(), e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ModListError::Io(path, e.to_string())),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), ModListError> {
        let path = dir.join(MODLIST_FILE);
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| ModListError::Json(path.clone(), e.to_string()))?;
        fs::write(&path, format!("{text}\n")).map_err(|e| ModListError::Io(path, e.to_string()))
    }

    /// 默认启用；被 `disabled` 列出的才算禁用（`enabled` 的显式启用优先）。
    pub fn is_enabled(&self, id: &str) -> bool {
        if self.enabled.contains(id) {
            return true;
        }
        !self.disabled.contains(id)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if enabled {
            self.disabled.remove(id);
            self.enabled.insert(id.to_string());
        } else {
            self.enabled.remove(id);
            self.disabled.insert(id.to_string());
        }
    }
}
