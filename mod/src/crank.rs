//! 手摇曲柄（ROADMAP P1）：右键摇动后短时间输出 32 RPM / 8 应力。
//!
//! - 方块 `create:hand_crank` 的 `horizon:kinetic` 节点在 `kinetic.rs` 里按这里的状态动态决定：
//!   `spin_ticks > 0` → `generating(32, 8)`，否则退化成普通传动杆（不产能、只传）。
//! - `use_without_item`（空手右键，服务端）：把 `spin_ticks` 设为 [`CRANK_TICKS`]；
//! - `block_entity_tick`：每 tick 减 1，直到 0。
//! - 状态存附件 `create_horizon:crank_spin`（单个非负整数，随区块存档）。
//!
//! 简化点：Create 原版是按住右键持续摇；这里一次点击输出 [`CRANK_TICKS`] tick（3 秒）。
//! 手持物品右键不触发（留给物品自身的放置/使用行为）。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityRef, BlockEntityTickEvent, BlockPart, Compound, Host, InteractionResult, Registrar,
    ServerHost, Tag, UseWithoutItemEvent,
};

/// 摇一次保持输出的 tick 数（3 秒）。
pub const CRANK_TICKS: u32 = 60;

/// 方块实体状态：剩余输出 tick。
static CRANK_SPIN: AttachmentType<u32> = AttachmentType {
    namespace: "create_horizon",
    name: "crank_spin",
    default: || 0,
    codec: Some(AttachmentCodec {
        encode: |ticks| Ok([("ticks".into(), Tag::Int(*ticks as i32))].into()),
        decode: |data: &Compound| match data.get(&"ticks".into()) {
            Some(Tag::Int(n)) if *n >= 0 => Ok(*n as u32),
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// 手摇曲柄的方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct HandCrankPart;

// BlockEntityPart 要求先实现 BlockPart。
#[mod_api::horizon_part]
impl BlockPart for HandCrankPart {
    /// 空手右键摇动曲柄。
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let level = host.level(click.dimension)?;
        let entity = host.block_entity_identity(level, click.pos)?;
        HandCrankPart::edit_state(host, entity, |_, ticks| {
            *ticks = CRANK_TICKS;
        })
        .ok()?;
        Some(InteractionResult::Success)
    }
}

impl BlockEntityPartState for HandCrankPart {
    type Data = u32;
    const DATA: &'static AttachmentType<u32> = &CRANK_SPIN;
}

/// 当前剩余输出 tick（给 `kinetic.rs` 的节点回调读）。
pub fn spin_ticks(host: &dyn Host, entity: BlockEntityRef) -> u32 {
    HandCrankPart::state(host, entity).unwrap_or(0)
}

#[mod_api::horizon_part]
impl BlockEntityPart for HandCrankPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        if HandCrankPart::state(host, entity).unwrap_or(0) == 0 {
            return;
        }
        let _ = HandCrankPart::edit_state(host, entity, |_, ticks| {
            if *ticks > 0 {
                *ticks -= 1;
            }
        });
    }
}

/// 在 `Hooks::register` 里给手摇曲柄挂方块实体 Part。
pub fn register(r: &mut dyn Registrar) {
    let crank_type = r
        .block_entity_type("hand_crank")
        .blocks(&["create:hand_crank"])
        .build();
    let _ = r.block_entity_part_with_state(&crank_type, HandCrankPart);
}

/// 让编译器确认 `LevelDimension` 类型被使用（回调里由 `BlockClick::dimension` 推断）。
#[allow(dead_code)]
fn _dimension_ty(_: LevelDimension, _: BlockKey) {}