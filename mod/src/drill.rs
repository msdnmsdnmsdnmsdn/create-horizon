//! 机械钻头 `create:mechanical_drill`（ROADMAP P2 第四台加工机）。
//!
//! 行为（简化版，对照 Create `MechanicalDrillBlockEntity`）：
//! - 方块模板用 `minecraft:carved_pumpkin`（只有 `facing` 一个属性），水平四向；
//! - `kinetic.rs` 按 `facing` 折算成轴向挂 `shaft(axis).consuming(8)` 节点；
//! - `DrillPart` 附件 `create_horizon:drill_progress` 存 `{progress}`：有转速时每 20 tick
//!   把 `facing` 正前方那一格用 `LevelRef::destroy_block(level, pos, true, None, false)`
//!   破坏并掉出掉落物；
//! - 简化点：不区分方块硬度（转速固定 20 tick 一格）、不旋转、无音效、不检测基岩类不可破坏
//!   方块（`destroy_block` 拒绝时返回 None，进度照常清零）。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockPart, Compound, HostBlockStates, Registrar, ServerHost, Tag,
    kinetic_speed_at,
};

/// 钻头的方块 id（与 `kinetic.rs` 的声明一致）。
pub const MECHANICAL_DRILL: &str = "create:mechanical_drill";

/// 钻头采掘一格需要的 tick 数。
pub const DRILL_TICKS: u32 = 20;

/// 钻头进度（随区块存档）。
#[derive(Clone, Copy, Debug, Default, mod_api::Wire)]
pub struct DrillState {
    /// 本轮已转 tick 数。
    pub progress: u32,
}

static DRILL_STATE: AttachmentType<DrillState> = AttachmentType {
    namespace: "create_horizon",
    name: "drill_progress",
    default: || DrillState::default(),
    codec: Some(AttachmentCodec {
        encode: |state| Ok([("progress".into(), Tag::Int(state.progress as i32))].into()),
        decode: |data: &Compound| match data.get(&"progress".into()) {
            Some(Tag::Int(progress)) if *progress >= 0 => Ok(DrillState {
                progress: *progress as u32,
            }),
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// 钻头的方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct DrillPart;

#[mod_api::horizon_part]
impl BlockPart for DrillPart {}

impl BlockEntityPartState for DrillPart {
    type Data = DrillState;
    const DATA: &'static AttachmentType<DrillState> = &DRILL_STATE;
}

#[mod_api::horizon_part]
impl BlockEntityPart for DrillPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;
        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };

        // 没转速就清零进度；有转速累计到 DRILL_TICKS 后返回 true
        let done = DrillPart::edit_state(host, entity, |_, state| -> bool {
            if !powered {
                state.progress = 0;
                return false;
            }
            state.progress += 1;
            if state.progress >= DRILL_TICKS {
                state.progress = 0;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
        if !done {
            return;
        }

        // 取方块朝向，破坏正前方那一格（掉落物由 destroy_block 自己生成）
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let dir = crate::kinetic::facing_of(host, state).normal();
        let front = [pos[0] + dir[0], pos[1] + dir[1], pos[2] + dir[2]];
        let _ = level.destroy_block(host, front, true, None, false);
    }
}

/// 注册钻头：方块实体类型 + 带状态的 Part。
pub fn register(r: &mut dyn Registrar) {
    let drill_type = r
        .block_entity_type("mechanical_drill")
        .blocks(&[MECHANICAL_DRILL])
        .build();
    let _ = r.block_entity_part_with_state(&drill_type, DrillPart);
}