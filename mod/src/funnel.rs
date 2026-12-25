//! 漏斗 `create:funnel`（ROADMAP P3 物流第三件，用 Horizon 的 `ITEMS` 能力做跨容器搬运）。
//!
//! 行为（简化版，对照 Create `FunnelBlockEntity`）：
//! - 单槽容器（`block_container`，六个面都可放入/取出）；
//! - 红石信号（`level.best_neighbor_signal` > 0）时停用；
//! - 槽里有物品：先尝试用 `level.capability(host, &ITEMS, 下方, Some(Up))` 找到下方容器，
//!   在 `host.transaction` 里 `insert_any` 塞进去；下方不是容器且是空气就 `pop_resource` 掉出；
//! - 槽是空的：用 `level.capability(host, &ITEMS, 上方, Some(Down))` 找到上方容器，找第一个
//!   非空槽，在事务里 `extract` 一个叠位到自己的槽里；
//! - 简化点：不分朝向（固定「上吸下送」）、无过滤/红石强度分级、无音效。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, Direction, HostBlockStates,
    HostTransaction, ItemResource, ModContainer, Registrar, ServerHost, ITEMS,
};

/// 漏斗的方块 id（与 `kinetic.rs` 的声明一致）。
pub const FUNNEL: &str = "create:funnel";

/// 漏斗方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct FunnelPart;

#[mod_api::horizon_part]
impl BlockPart for FunnelPart {}

/// 把槽里的 `stack` 尽量塞进下方容器，返回实际移走的数量（没有容器返回 None）。
fn push_down(host: &mut dyn ServerHost, pos: [i32; 3], stack: &mod_api::ItemStack) -> Option<u32> {
    let level = host.level(host.dimension())?;
    let below = [pos[0], pos[1] - 1, pos[2]];
    let target = level.capability(host, &ITEMS, below, Some(Direction::Up))?;
    let resource = ItemResource::of(stack);
    let want = stack.count();
    let moved = host
        .transaction(|host, tx| Ok::<u32, ()>(target.insert_any(host, tx, &resource, want)))
        .unwrap_or(0);
    Some(moved)
}

/// 从上方容器抽一个叠位进空槽，返回要放进槽里的堆。
fn pull_from_above(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<mod_api::ItemStack> {
    let level = host.level(host.dimension())?;
    let above = [pos[0], pos[1] + 1, pos[2]];
    let source = level.capability(host, &ITEMS, above, Some(Direction::Down))?;
    let size = source.size(host);
    for index in 0..size {
        let Some(resource) = source.resource(host, index) else {
            continue;
        };
        let have = source.amount(host, index);
        if have == 0 {
            continue;
        }
        let cap = host.max_stack_size(resource.item()).unwrap_or(64).max(1);
        let want = have.min(cap);
        let moved = host
            .transaction(|host, tx| Ok::<u32, ()>(source.extract(host, tx, index, &resource, want)))
            .unwrap_or(0);
        if moved > 0 {
            if let Some(stack) = resource.to_stack(moved) {
                return Some(stack);
            }
        }
    }
    None
}

#[mod_api::horizon_part]
impl BlockEntityPart for FunnelPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        if event.entity.items.is_empty() {
            return;
        }
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        // 红石信号停用
        if level.best_neighbor_signal(host, pos).unwrap_or(0) > 0 {
            return;
        }

        if let Some(stack) = event.entity.items[0].clone() {
            // 先尝试送进下方容器
            match push_down(host, pos, &stack) {
                Some(moved) if moved > 0 => {
                    if moved >= stack.count() {
                        event.entity.items[0] = None;
                    } else if let Some(slot) = event.entity.items[0].as_mut() {
                        let _ = slot.set_count(stack.count() - moved);
                    }
                    return;
                }
                Some(_) => return, // 下方有容器但塞不进，留在槽里
                None => {}
            }
            // 下方不是容器：是空气就掉出来
            let below = [pos[0], pos[1] - 1, pos[2]];
            let below_is_air = level
                .block_state(host, below)
                .map(|state| host.block_states().is_air(state).unwrap_or(false))
                .unwrap_or(false);
            if below_is_air {
                if let Ok(Some(_)) = level.pop_resource(host, below, stack) {
                    event.entity.items[0] = None;
                }
            }
            return;
        }

        // 槽是空的：从上方容器抽一个叠位
        if let Some(stack) = pull_from_above(host, pos) {
            event.entity.items[0] = Some(stack);
        }
    }
}

/// 注册漏斗：单槽容器 + 方块实体 Part。
pub fn register(r: &mut dyn Registrar) {
    let funnel: mod_api::BlockKey = r.block_key(FUNNEL);
    r.block_container(
        &funnel,
        ModContainer {
            slots: 1,
            faces: [vec![0], vec![0], vec![0], vec![0], vec![0], vec![0]],
            inputs: vec![0],
            outputs: vec![0],
            menu: None,
        },
    );
    let funnel_type = r.block_entity_type("funnel").blocks(&[FUNNEL]).build();
    let _ = r.block_entity_part(&funnel_type, FunnelPart);
}