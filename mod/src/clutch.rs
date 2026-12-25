//! 离合器 `create:clutch`（ROADMAP P1 传动件）。
//!
//! 行为（简化版，对照 Create `ClutchBlockEntity`）：
//! - 方块模板 `minecraft:oak_log`（`axis` 属性），同传动杆；
//! - 状态附件 `create_horizon:clutch_engaged` 存 `{engaged: bool}`，默认断开；
//! - 空手右键切换「接合 / 断开」：接合时 `kinetic.rs` 的能力回调返回
//!   `KineticNode::shaft(axis)`（传动杆，不耗应力），断开时返回 `None`（不在任何网络里，
//!   两端网络被切断）；
//! - 红石信号（`level.best_neighbor_signal` > 0）时强制断开（同 Create 原版：通电断开），
//!   同时保留空手右键手动切换（原版没有手动开关，这里方便测试）。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityRef, BlockPart, Compound, Host, InteractionResult, Registrar, ServerHost, Tag,
    UseWithoutItemEvent,
};

/// 离合器的方块 id（与 `kinetic.rs` 的声明一致）。
pub const CLUTCH: &str = "create:clutch";

/// 离合器的接合状态（随区块存档）。
#[derive(Clone, Copy, Debug, Default, mod_api::Wire)]
pub struct ClutchState {
    /// `true` = 接合（传递旋转）；`false` = 断开。
    pub engaged: bool,
}

static CLUTCH_STATE: AttachmentType<ClutchState> = AttachmentType {
    namespace: "create_horizon",
    name: "clutch_engaged",
    // 原版离合器默认接合，通电才断开
    default: || ClutchState { engaged: true },
    codec: Some(AttachmentCodec {
        encode: |state| {
            Ok([("engaged".into(), Tag::Int(if state.engaged { 1 } else { 0 }))].into())
        },
        decode: |data: &Compound| match data.get(&"engaged".into()) {
            Some(Tag::Int(v)) => Ok(ClutchState { engaged: *v != 0 }),
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// 离合器的方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct ClutchPart;

#[mod_api::horizon_part]
impl BlockPart for ClutchPart {
    /// 空手右键切换接合 / 断开。
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let level = host.level(host.dimension())?;
        let entity = host.block_entity_identity(level, click.pos)?;
        ClutchPart::edit_state(host, entity, |_, state| {
            state.engaged = !state.engaged;
        })
        .ok()?;
        Some(InteractionResult::Success)
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for ClutchPart {}

impl BlockEntityPartState for ClutchPart {
    type Data = ClutchState;
    const DATA: &'static AttachmentType<ClutchState> = &CLUTCH_STATE;
}

/// 给 `kinetic.rs` 的能力回调读：当前是否接合（读不到按断开处理）。
pub fn is_engaged(host: &dyn Host, entity: BlockEntityRef) -> bool {
    ClutchPart::state(host, entity).map(|s| s.engaged).unwrap_or(false)
}

/// 注册离合器：方块实体类型 + 带状态的 Part。
pub fn register(r: &mut dyn Registrar) {
    let clutch_type = r
        .block_entity_type("clutch")
        .blocks(&[CLUTCH])
        .build();
    let _ = r.block_entity_part_with_state(&clutch_type, ClutchPart);
}