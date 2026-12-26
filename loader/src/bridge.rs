//! 宿主桥：加载器不直接依赖 Horizon 引擎，把注册/日志转给实现方。
//! 真宿主接 `mod_api::Registrar` / `Block::new` / `Item::new`；测试用 `RecordingHost`。

use crate::registry::{BlockDecl, ItemDecl, RecipeDecl, RegistryPlan};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

pub trait ModHostBridge {
    fn declare_block(&mut self, block: &BlockDecl) -> Result<(), String>;
    fn declare_item(&mut self, item: &ItemDecl) -> Result<(), String>;
    fn declare_recipe(&mut self, recipe: &RecipeDecl) -> Result<(), String>;
    fn log(&mut self, level: LogLevel, message: &str);

    /// 把一份冻结的注册计划整体交给宿主；缺省逐条调用上面三个方法。
    fn apply_registry(&mut self, plan: &RegistryPlan) -> Result<(), String> {
        for b in plan.blocks() {
            self.declare_block(b)?;
        }
        for i in plan.items() {
            self.declare_item(i)?;
        }
        for r in plan.recipes() {
            self.declare_recipe(r)?;
        }
        Ok(())
    }
}

/// 测试/CLI 用：把注册内容记在内存里。
#[derive(Debug, Default, Clone)]
pub struct RecordingHost {
    pub blocks: BTreeMap<String, String>,
    pub items: BTreeMap<String, String>,
    pub recipes: BTreeMap<String, (String, String)>,
    pub logs: Vec<(LogLevel, String)>,
}

impl ModHostBridge for RecordingHost {
    fn declare_block(&mut self, block: &BlockDecl) -> Result<(), String> {
        if self.blocks.contains_key(&block.id) {
            return Err(format!("duplicate block on host: {}", block.id));
        }
        self.blocks.insert(block.id.clone(), block.template.clone());
        Ok(())
    }

    fn declare_item(&mut self, item: &ItemDecl) -> Result<(), String> {
        if self.items.contains_key(&item.id) {
            return Err(format!("duplicate item on host: {}", item.id));
        }
        self.items.insert(item.id.clone(), item.template.clone());
        Ok(())
    }

    fn declare_recipe(&mut self, recipe: &RecipeDecl) -> Result<(), String> {
        // 宿主侧配方键 = 所属模组 + 路径（对应 data/<命名空间>/recipe/...）
        let key = format!("{}:{}", recipe.owner, recipe.path);
        if self.recipes.contains_key(&key) {
            return Err(format!("duplicate recipe on host: {key}"));
        }
        self.recipes
            .insert(key, (recipe.owner.clone(), recipe.json.clone()));
        Ok(())
    }

    fn log(&mut self, level: LogLevel, message: &str) {
        self.logs.push((level, message.to_string()));
    }
}
