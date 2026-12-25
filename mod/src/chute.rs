//! 滑槽 `create:chute`（ROADMAP P3 物流第二件）。
//!
//! 行为（简化版，对照 Create `ChuteBlockEntity`）：
//! - 单槽容器（`block_container`，六个面都可放入/取出）；
//! - 每 tick 检查槽里有没有物品、下方一格是不是空气：是空气就把物品以掉落物形式
//!   从下方弹出（`LevelRef::pop_resource`），清空槽位；
//! - 更完整的 Create 行为（红石信号锁住滑槽、向下自动接入容器）需要红石/容器互操作 API，
//!   见 `docs/HORIZON-GAPS.md`。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, HostBlockStates, Registrar, ServerHost,
};

/// 滑槽的方块 id（与 `kinetic.rs` 的声明一致）。
pub const CHUTE: &str = "create:chute";

/// 滑槽 Part：只做「下方是空气 → 弹出物品」这一段。
pub struct ChutePart;

#[mod_api::horizon_part]
impl BlockPart for ChutePart {}

#[mod_api::horizon_part]
impl BlockEntityPart for ChutePart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(stack) = event.entity.items.first().cloned().flatten() else {
            return;
        };
        let pos = event.pos;
        let below = [pos[0], pos[1] - 1, pos[2]];
        let Some(level) = host.level(host.dimension()) else {
            return;
        };

        // 下方是空气才弹出；其他方块（容器/实体方块）暂时不动
        let below_is_air = level
            .block_state(host, below)
            .map(|state| host.block_states().is_air(state).unwrap_or(false))
            .unwrap_or(false);
        if !below_is_air {
            return;
        }

        if let Ok(Some(_)) = level.pop_resource(host, below, stack) {
            if let Some(slot) = event.entity.items.first_mut() {
                *slot = None;
            }
        }
    }
}

/// 注册滑槽：单槽容器 + 方块实体 Part。
pub fn register(r: &mut dyn Registrar) {
    let chute: mod_api::BlockKey = r.block_key(CHUTE);
    r.block_container(
        &chute,
        mod_api::ModContainer {
            slots: 1,
            faces: [vec![0], vec![0], vec![0], vec![0], vec![0], vec![0]],
            inputs: vec![0],
            outputs: vec![0],
            menu: None,
        },
    );
    let chute_type = r.block_entity_type("chute").blocks(&[CHUTE]).build();
    let _ = r.block_entity_part(&chute_type, ChutePart);
}