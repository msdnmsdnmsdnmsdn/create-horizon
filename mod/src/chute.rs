//! 滑槽 `create:chute`（ROADMAP P3 物流第二件）。
//!
//! 行为（简化版，对照 Create `ChuteBlockEntity`）：
//! - 单槽容器（`block_container`，六个面都可放入/取出）；
//! - 红石信号（`level.best_neighbor_signal` > 0）时锁住不吐；
//! - 每 tick 检查槽里有没有物品：先尝试用 `level.capability(host, &ITEMS, 下方, Some(Up))`
//!   找下方容器，在 `host.transaction` 里 `insert_any` 送进去；下方不是容器且是空气时
//!   用 `LevelRef::pop_resource` 把物品从下方弹出并清槽。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, Direction, HostBlockStates,
    HostTransaction, ItemResource, Registrar, ServerHost, ITEMS,
};

/// 滑槽的方块 id（与 `kinetic.rs` 的声明一致）。
pub const CHUTE: &str = "create:chute";

/// 滑槽 Part：下方是容器就送进去，是空气就弹出。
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

        // 红石信号锁住滑槽
        if level.best_neighbor_signal(host, pos).unwrap_or(0) > 0 {
            return;
        }

        // 1) 下方是容器：尝试塞进去（下方容器的上面这一侧）
        if let Some(target) = level.capability(host, &ITEMS, below, Some(Direction::Up)) {
            let resource = ItemResource::of(&stack);
            let want = stack.count();
            let moved = host
                .transaction(|host, tx| Ok::<u32, ()>(target.insert_any(host, tx, &resource, want)))
                .unwrap_or(0);
            if moved > 0 {
                if moved >= stack.count() {
                    if let Some(slot) = event.entity.items.first_mut() {
                        *slot = None;
                    }
                } else if let Some(slot) = event.entity.items.first_mut().and_then(|s| s.as_mut()) {
                    let _ = slot.set_count(stack.count() - moved);
                }
            }
            return;
        }

        // 2) 下方是空气才弹出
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
