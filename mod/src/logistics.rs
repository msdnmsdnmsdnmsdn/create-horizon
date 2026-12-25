//! 物流（ROADMAP P3，对应 Create `content/logistics`）。
//!
//! - 传送带（belt）：一格一个方块实体，按 `facing` 串联；物品在带上用「位置 + 速度」推进，
//!   到末端/侧面输出时通过 `ITEMS` 能力交给下一个容器（漏斗/箱子/滑槽）。
//! - 漏斗（funnel）、滑槽（chute）、仓储（depot）：本质都是 `ITEMS` 能力的源/汇；
//!   尽量直接用 `ResourceHandler<ItemResource>` + `Transaction` 与漏斗/发射器互通。
//! - 包裹/请求器（packages / stock keeper）：网络调度，放 P3.5 之后。
//!
//! 注意：Create 传送带上「物品实体」的渲染与拾取需要客户端绘制，
//! Horizon 的方块实体渲染可用 `block_entity_submit`，物品画法参考 `how-to/client/model-drawing.md`。

/// 传送带上一个物品的位置（0.0 = 本格起点，1.0 = 本格终点）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeltItem {
    pub slot: usize,
    pub progress: f32,
    /// 0 = 沿带方向前进；-1 = 被侧向输出（未接）
    pub lane: u8,
}

impl BeltItem {
    pub fn step(&mut self, speed: f32, delta_ticks: f32) {
        self.progress += speed * delta_ticks;
    }
}

/// TODO(P3)：`BeltPart`（`BlockEntityPart`）：
/// - tick 里推进所有 `BeltItem`，progress ≥ 1.0 时尝试交给前方/侧面的 `ITEMS` 能力；
/// - `block_changed` 时重新计算相邻传送带的连接与方向；
/// - 存档用 `BlockEntityPartState` 保存 `Vec<BeltItem>`（`Wire`/codec）。
pub mod belt {
    //! 参照 Create `content/kinetics/belt/BeltBlockEntity`、`BeltInventory`。
}

use mod_api::{BlockKey, ModContainer, Registrar};

/// 置物台（`create:depot`）的注册：单槽容器，六个面都可放入/取出（漏斗、发射器等走 `ITEMS` 能力）。
pub fn register(r: &mut dyn Registrar) {
    let depot: BlockKey = r.block_key(crate::kinetic::DEPOT);
    r.block_container(
        &depot,
        ModContainer {
            slots: 1,
            faces: [vec![0], vec![0], vec![0], vec![0], vec![0], vec![0]],
            inputs: vec![0],
            outputs: vec![0],
            menu: None,
        },
    );
}
