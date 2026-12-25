//! 动态结构 Contraption（ROADMAP P4，对应 Create `content/contraptions`）。
//!
//! ⚠️ 这是整条路线里唯一**缺 Horizon 上游 API** 的部分，先别急着写：
//! - Horizon 的方块/方块实体都是世界固定坐标，没有「把一片方块变成实体并移动」的接口；
//! - 活塞推实体/生物也还在 Horizon 路线图里没做；
//! - 需要先按 `docs/HORIZON-GAPS.md` 的 G1/G2 提 `mod API:` issue，或者用 native route 做小切片实验。
//!
//! 思路备忘（等 API 出来再落地）：
//! 1. 捕获：给定锚点 + 朝向，BFS 收集要移动的方块、方块实体数据与实体（坐垫上的玩家/生物）；
//! 2. 表达：`Contraption { blocks: Vec<BlockStateId>, block_entities: Vec<SavedBe>, actors: Vec<EntityId> }`；
//! 3. 推进：每 tick 按活塞/轴承/滑轮的运动方式更新结构整体位移与旋转；
//! 4. 放回：到达终点或返回时把方块写回世界，方块实体数据原样恢复（箱子不丢物品）；
//! 5. 渲染：结构内每个方块用其模型绘制（`block_entity_submit` 或未来的移动结构渲染 API）；
//! 6. 碰撞与交互：推动/承载实体，允许玩家点箱子、放方块。

/// 被移动结构里保存的一格。
#[derive(Debug, Clone, PartialEq)]
pub struct ContraptionCell {
    /// 相对锚点的局部坐标（整数格）
    pub local_pos: [i32; 3],
    /// 方块状态 id（`BlockState` 的稳定表示，按当前 SDK 选择）
    pub state: u32,
    /// 方块实体存档数据（无方块实体为 `None`）
    pub block_entity: Option<Vec<u8>>,
}

/// TODO(P4)：等 G1/G2 解决后实现 `ContraptionPart` 与 `ContraptionEntity`。
pub mod capture {
    //! 参照 Create `content/contraptions/Contraption.java` 的 assemble/disassemble。
}