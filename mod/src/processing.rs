//! 加工机（ROADMAP P2，对应 Create `content/processing`）。
//!
//! 每台加工机在 Horizon 里的最小结构：
//! 1. content 声明方块（模板 + 朝向）；Rust 侧声明 `BlockEntityPart`；
//! 2. `BlockEntityPartState` 存加工进度/配方/流体；物品与流体用能力暴露：
//!    `r.block_entity_capability(&ITEMS, ...)` + `ResourceHandler<ItemResource>`（新 API 也可用 `r.block_container`），
//!    流体用 `ModFluidTanks`，全部在 `Transaction` 里改；
//! 3. 自定义配方：`r.register_recipe_type("create:pressing")` + `register_crafting_recipe_serializer`，
//!    或自己按 `level.recipe_for(host, &recipe_type, &inputs)` 查表；
//! 4. `block_entity_tick` 里推进进度，完成后产出，触发状态/数据同步。
//!
//! 先做：mechanical press（压印）——最小闭环：动力输入 → 进度 → 产物 → 能力输出。

/// 加工机需要的最少输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MachineState {
    /// 当前加工进度（tick）
    pub progress: u32,
    /// 当前配方需要的总时长
    pub duration: u32,
    /// 是否正在转动（由 kinetic 模块写）
    pub active: bool,
}

impl MachineState {
    pub fn is_done(&self) -> bool {
        self.duration > 0 && self.progress >= self.duration
    }

    pub fn advance(&mut self) {
        if self.active && self.duration > 0 && self.progress < self.duration {
            self.progress += 1;
        }
    }
}

/// TODO(P2)：压印机。
/// - `BlockEntityPart` + `BlockEntityPartState<MachineState>`
/// - `register` 里：`r.block_entity_type("mechanical_press").blocks(&["mechanical_press"]).build()`
/// - 输入端：上方方块能力（`ITEMS`）；输出端：下方（`create:depot` 或箱子）
pub mod mechanical_press {
    //! 参照 Create `content/processing/pressing/MechanicalPressBlockEntity` 与 `PressingRecipe`。
}