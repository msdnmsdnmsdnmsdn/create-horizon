//! 动力与转速（ROADMAP P1）。
//!
//! 对应 Create：
//! - `content/kinetics/KineticBlockEntity`：每格保存转速（RPM，带方向）与来源
//! - `content/kinetics/KineticNetwork`、`RotationPropagator`：沿轴/齿轮啮合传播、失效重算
//! - `foundation/blockEntity/SmartBlockEntity` 的 tick 调度
//!
//! Horizon 落点：
//! - 方块实体类型用 `r.block_entity_type("...").blocks(&[...]).build()` 声明
//! - 状态用 `BlockEntityPartState`（`AttachmentType`）保存，随区块存档、参与事务
//! - 每 tick 逻辑写在 `BlockEntityPart::block_entity_tick`
//! - 邻接变化用 `BlockPart::block_changed` 触发网络重算
//!
//! 这里先放纯数据定义，不依赖 `mod_api`，可以直接 `cargo test`。

/// 转速，单位 RPM；带符号表示方向（Create 约定：正负代表绕朝向轴的顺/逆时针）。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Rpm(pub f32);

/// 一格转动源/负载在网络里的身份。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KineticSource {
    /// 创造马达等无限转速源
    Creative,
    /// 手摇曲柄等需要外力输入的源
    Input,
    /// 被其他方块带动的消费者
    Neighbor,
}

/// 一格方块的动力状态，对应 Create 的 `KineticBlockEntity.speed` 等字段的最小集。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RotationState {
    pub rpm: Rpm,
    pub source: Option<KineticSource>,
    /// 网络失效标记：下次 tick 重新传播（Create 的 `networkDirty`）
    pub dirty: bool,
}

impl RotationState {
    /// 齿轮啮合：每啮合一级反向（Create 里齿轮的 `getRotationSpeedModifier` 返回 -1）。
    pub fn meshed(self) -> Self {
        Self {
            rpm: Rpm(-self.rpm.0),
            source: self.source,
            dirty: false,
        }
    }

    /// 传动比：大齿轮对小齿轮按半径比缩放转速。
    pub fn scaled(self, ratio: f32) -> Self {
        Self {
            rpm: Rpm(self.rpm.0 * ratio),
            source: self.source,
            dirty: false,
        }
    }
}

/// TODO(P1)：网络传播算法。
/// 输入：世界查询句柄（`&dyn ServerHost` / `LevelRef`）+ 起始坐标 + 轴/朝向；
/// 输出：写回各格 `RotationState`。
pub fn propagate(_start: [i32; 3], _states: &mut [RotationState]) {
    // 1) 找到网络里的转速源（马达/手摇曲柄）；
    // 2) 按连接关系 BFS，边走边乘 `getRotationSpeedModifier`；
    // 3) 有环且传动比乘积 ≠ 1 时冲突，按 Create 规则停转；
    // 4) 标记所有写入的方块实体为需要同步。
    todo!("P1: RotationPropagator")
}