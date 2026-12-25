//! 注册表暂存区：模组在 `on_register` 里声明方块/物品/配方，冻结后再交给宿主（Horizon 的 `Registrar`）。

use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockDecl {
    pub id: String,
    /// 原版模板方块，如 `minecraft:oak_log`。
    pub template: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemDecl {
    pub id: String,
    pub template: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeDecl {
    /// 数据包内相对路径，如 `recipe/pressing/iron_sheet.json`。
    pub path: String,
    pub json: String,
    /// 由哪个模组声明（防冲突、报错用）。
    pub owner: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    InvalidId(String),
    InvalidPath(String),
    DuplicateBlock(String),
    DuplicateItem(String),
    DuplicateRecipe(String),
    /// 模板（`minecraft:oak_log` 这类原版模板 id）不是合法标识符。
    InvalidTemplate(String),
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::InvalidId(id) => write!(f, "invalid identifier: {id}"),
            RegistryError::InvalidPath(p) => write!(f, "invalid recipe path: {p}"),
            RegistryError::DuplicateBlock(id) => write!(f, "duplicate block id: {id}"),
            RegistryError::DuplicateItem(id) => write!(f, "duplicate item id: {id}"),
            RegistryError::DuplicateRecipe(p) => write!(f, "duplicate recipe path: {p}"),
            RegistryError::InvalidTemplate(t) => write!(f, "invalid template identifier: {t}"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// `namespace:path` 校验：与非空、只含 `a-z0-9_./-`，必须有一个冒号且两侧非空。
pub fn validate_identifier(id: &str) -> bool {
    let Some((ns, path)) = id.split_once(':') else {
        return false;
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | '/'))
    };
    ok(ns) && ok(path)
}

#[derive(Clone, Debug, Default)]
pub struct RegistryPlan {
    blocks: Vec<BlockDecl>,
    items: Vec<ItemDecl>,
    recipes: Vec<RecipeDecl>,
    block_ids: BTreeSet<String>,
    item_ids: BTreeSet<String>,
    recipe_paths: BTreeSet<String>,
}

impl RegistryPlan {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_block(&mut self, id: &str, template: &str) -> Result<(), RegistryError> {
        if !validate_identifier(id) {
            return Err(RegistryError::InvalidId(id.to_string()));
        }
        if !validate_identifier(template) {
            return Err(RegistryError::InvalidTemplate(template.to_string()));
        }
        if !self.block_ids.insert(id.to_string()) {
            return Err(RegistryError::DuplicateBlock(id.to_string()));
        }
        self.blocks.push(BlockDecl {
            id: id.to_string(),
            template: template.to_string(),
        });
        Ok(())
    }

    pub fn add_item(&mut self, id: &str, template: &str) -> Result<(), RegistryError> {
        if !validate_identifier(id) {
            return Err(RegistryError::InvalidId(id.to_string()));
        }
        if !validate_identifier(template) {
            return Err(RegistryError::InvalidTemplate(template.to_string()));
        }
        if !self.item_ids.insert(id.to_string()) {
            return Err(RegistryError::DuplicateItem(id.to_string()));
        }
        self.items.push(ItemDecl {
            id: id.to_string(),
            template: template.to_string(),
        });
        Ok(())
    }

    pub fn add_recipe(
        &mut self,
        owner: &str,
        path: &str,
        json: &str,
    ) -> Result<(), RegistryError> {
        if path.is_empty() || path.starts_with('/') || path.contains("..") {
            return Err(RegistryError::InvalidPath(path.to_string()));
        }
        // 配方按「所属模组 + 路径」去重：不同模组可以各自有同名的 recipe/... 文件（落在各自命名空间）
        if !self.recipe_paths.insert(format!("{owner}:{path}")) {
            return Err(RegistryError::DuplicateRecipe(format!("{owner}:{path}")));
        }
        self.recipes.push(RecipeDecl {
            path: path.to_string(),
            json: json.to_string(),
            owner: owner.to_string(),
        });
        Ok(())
    }

    pub fn blocks(&self) -> &[BlockDecl] {
        &self.blocks
    }
    pub fn items(&self) -> &[ItemDecl] {
        &self.items
    }
    pub fn recipes(&self) -> &[RecipeDecl] {
        &self.recipes
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.items.is_empty() && self.recipes.is_empty()
    }
}
