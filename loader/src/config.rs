//! 每模组配置：`<mods-dir>/config/<mod-id>.json`（对应 NeoForge 的 `config/` 目录 + TOML 配置）。
//!
//! 用法：
//! - 模组在 `HorizonMod::on_register` 或初始化时可以调 `ConfigStore::load_or_init(id, defaults)`：
//!   文件不存在就按 `defaults` 生成；已存在就保留玩家改过的键、把 `defaults` 里新增的键补进去并回写；
//! - `ConfigStore::set` / `save` 改写并落盘；
//! - 配置文件名就是模组 id，所以同样受 `validate_mod_id` 约束。

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 配置目录名（放在 mods 目录下）。
pub const CONFIG_DIR: &str = "config";

#[derive(Debug)]
pub enum ConfigError {
    Io(PathBuf, String),
    Json(PathBuf, String),
    NotObject(PathBuf),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ConfigError::Json(p, e) => write!(f, "{}: invalid json: {e}", p.display()),
            ConfigError::NotObject(p) => {
                write!(f, "{}: config root must be a JSON object", p.display())
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// 递归补齐：`defaults` 里有、`existing` 里没有（或类型不同）的键用默认值；已有的值优先保留。
fn fill_missing(defaults: &mut Value, existing: Value) {
    match (defaults, existing) {
        (Value::Object(def_map), Value::Object(mut ex_map)) => {
            for (key, def_value) in def_map.iter_mut() {
                match ex_map.remove(key) {
                    Some(ex_value) => fill_missing(def_value, ex_value),
                    None => {}
                }
            }
            for (key, ex_value) in ex_map {
                def_map.insert(key, ex_value);
            }
        }
        (slot, ex_value) => {
            // 类型不同或标量：保留现有值
            *slot = ex_value;
        }
    }
}

/// 配置存储：缓存已加载的模组配置，负责读写 `<mods-dir>/config/<mod-id>.json`。
#[derive(Debug, Clone)]
pub struct ConfigStore {
    dir: PathBuf,
    values: BTreeMap<String, Value>,
}

impl ConfigStore {
    pub fn new(mods_dir: &Path) -> Self {
        Self {
            dir: mods_dir.join(CONFIG_DIR),
            values: BTreeMap::new(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_for(&self, mod_id: &str) -> PathBuf {
        self.dir.join(format!("{mod_id}.json"))
    }

    fn write_value(&self, mod_id: &str, value: &Value) -> Result<(), ConfigError> {
        let path = self.path_for(mod_id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| ConfigError::Io(parent.to_path_buf(), e.to_string()))?;
        }
        let text = serde_json::to_string_pretty(value)
            .map_err(|e| ConfigError::Json(path.clone(), e.to_string()))?;
        fs::write(&path, format!("{text}\n")).map_err(|e| ConfigError::Io(path, e.to_string()))
    }

    /// 读配置；文件不存在就按 `defaults` 生成，已存在就补齐缺少的默认键并回写。
    /// 返回合并后的配置。
    pub fn load_or_init(&mut self, mod_id: &str, defaults: Value) -> Result<&Value, ConfigError> {
        let path = self.path_for(mod_id);
        let mut merged = defaults;
        if !merged.is_object() {
            return Err(ConfigError::NotObject(path));
        }
        match fs::read_to_string(&path) {
            Ok(text) => {
                let existing: Value = serde_json::from_str(&text)
                    .map_err(|e| ConfigError::Json(path.clone(), e.to_string()))?;
                if !existing.is_object() {
                    return Err(ConfigError::NotObject(path));
                }
                fill_missing(&mut merged, existing);
                self.write_value(mod_id, &merged)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.write_value(mod_id, &merged)?;
            }
            Err(e) => return Err(ConfigError::Io(path, e.to_string())),
        }
        self.values.insert(mod_id.to_string(), merged);
        Ok(self.values.get(mod_id).expect("just inserted"))
    }

    /// 只读已存在的配置文件（不创建、不补默认键）。
    pub fn load(&mut self, mod_id: &str) -> Result<Option<&Value>, ConfigError> {
        let path = self.path_for(mod_id);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|e| ConfigError::Json(path.clone(), e.to_string()))?;
                self.values.insert(mod_id.to_string(), value);
                Ok(self.values.get(mod_id))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ConfigError::Io(path, e.to_string())),
        }
    }

    pub fn get(&self, mod_id: &str) -> Option<&Value> {
        self.values.get(mod_id)
    }

    /// 整份替换某模组的配置并落盘。
    pub fn set(&mut self, mod_id: &str, value: Value) -> Result<(), ConfigError> {
        if !value.is_object() {
            return Err(ConfigError::NotObject(self.path_for(mod_id)));
        }
        self.write_value(mod_id, &value)?;
        self.values.insert(mod_id.to_string(), value);
        Ok(())
    }

    pub fn save(&self, mod_id: &str) -> Result<(), ConfigError> {
        match self.values.get(mod_id) {
            Some(value) => self.write_value(mod_id, value),
            None => Ok(()),
        }
    }

    /// 已加载配置的模组 id 列表（升序）。
    pub fn loaded_ids(&self) -> Vec<&str> {
        self.values.keys().map(String::as_str).collect()
    }
}

/// 按点分路径设嵌套键：`pointer = "a.b.c"`；中间层不存在就建对象。
pub fn set_path(root: &mut Value, pointer: &str, value: Value) -> Result<(), String> {
    let mut parts: Vec<&str> = pointer.split('.').filter(|p| !p.is_empty()).collect();
    let Some(last) = parts.pop() else {
        return Err("empty key path".into());
    };
    let mut cursor = root;
    for part in parts {
        if !cursor.is_object() {
            *cursor = Value::Object(serde_json::Map::new());
        }
        let map = cursor.as_object_mut().expect("object");
        cursor = map
            .entry(part.to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
    }
    if !cursor.is_object() {
        *cursor = Value::Object(serde_json::Map::new());
    }
    cursor
        .as_object_mut()
        .expect("object")
        .insert(last.to_string(), value);
    Ok(())
}
