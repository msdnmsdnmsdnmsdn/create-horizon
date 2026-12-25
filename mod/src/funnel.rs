//! 漏斗 `create:andesite_funnel` / 黄铜漏斗 `create:brass_funnel`（ROADMAP P3 物流，
//! 用 Horizon 的 `ITEMS` 能力做跨容器搬运）。
//!
//! 行为（简化版，对照 Create `FunnelBlockEntity`）：
//! - 安山漏斗：单槽容器（`block_container`，六个面都可放入/取出）；
//! - 黄铜漏斗：2 槽容器 —— 槽 0 是缓存、槽 1 是**过滤槽**（放一个物品当样板）；
//!   过滤槽非空时，只抽/只送与样板**同一物品**的东西（真正的黄铜漏斗可设多个/按组件过滤，这里只比物品 id）；
//! - 红石信号（`level.best_neighbor_signal` > 0）时停用；
//! - 缓存槽里有物品：先尝试用 `level.capability(host, &ITEMS, 下方, Some(Up))` 找到下方容器，
//!   在 `host.transaction` 里 `insert_any` 塞进去；下方不是容器且是空气就 `pop_resource` 掉出；
//! - 缓存槽是空的：用 `level.capability(host, &ITEMS, 上方, Some(Down))` 找到上方容器，找第一个
//!   非空且通过过滤的槽，在事务里 `extract` 一个叠位到自己的缓存槽里；
//! - 简化点：不分朝向（固定「上吸下送」）、无红石强度分级、无音效。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, Direction, HostBlockStates,
    HostTransaction, ItemKey, ItemResource, ModContainer, Registrar, ServerHost, ITEMS,
};

/// 安山漏斗的方块 id（原版 1.21 的正式 id，与 `kinetic.rs` 的声明一致）。
pub const FUNNEL: &str = "create:andesite_funnel";
/// 黄铜漏斗（带过滤槽）。
pub const BRASS_FUNNEL: &str = "create:brass_funnel";

/// 漏斗方块实体 Part（安山漏斗与黄铜漏斗共用：有第二个槽就当过滤槽）。
#[derive(Debug, Default, Clone, Copy)]
pub struct FunnelPart;

#[mod_api::horizon_part]
impl BlockPart for FunnelPart {}

/// 过滤判断：没有样板就全放行；有样板只放行同一物品。
fn allowed(filter: &Option<ItemKey>, item: ItemKey) -> bool {
    filter.as_ref().map_or(true, |f| f == &item)
}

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

/// 从上方容器抽一个叠位进空缓存槽，返回要放进槽里的堆（只看通过过滤的物品）。
fn pull_from_above(
    host: &mut dyn ServerHost,
    pos: [i32; 3],
    filter: &Option<ItemKey>,
) -> Option<mod_api::ItemStack> {
    let level = host.level(host.dimension())?;
    let above = [pos[0], pos[1] + 1, pos[2]];
    let source = level.capability(host, &ITEMS, above, Some(Direction::Down))?;
    let size = source.size(host);
    for index in 0..size {
        let Some(resource) = source.resource(host, index) else {
            continue;
        };
        if !allowed(filter, resource.item()) {
            continue;
        }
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
        // 黄铜漏斗：槽 1 是过滤槽
        let filter: Option<ItemKey> = event
            .entity
            .items
            .get(1)
            .and_then(|slot| slot.as_ref())
            .map(|stack| stack.item());

        if let Some(stack) = event.entity.items[0].clone() {
            if !allowed(&filter, stack.item()) {
                return;
            }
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

        // 缓存槽是空的：从上方容器抽一个叠位
        if let Some(stack) = pull_from_above(host, pos, &filter) {
            event.entity.items[0] = Some(stack);
        }
    }
}

/// 注册安山漏斗（1 槽）与黄铜漏斗（2 槽：缓存 + 过滤）。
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
    let funnel_type = r.block_entity_type("andesite_funnel").blocks(&[FUNNEL]).build();
    let _ = r.block_entity_part(&funnel_type, FunnelPart);

    let brass: mod_api::BlockKey = r.block_key(BRASS_FUNNEL);
    r.block_container(
        &brass,
        ModContainer {
            slots: 2,
            faces: [vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1]],
            inputs: vec![0, 1],
            outputs: vec![0],
            menu: None,
        },
    );
    let brass_type = r.block_entity_type("brass_funnel").blocks(&[BRASS_FUNNEL]).build();
    let _ = r.block_entity_part(&brass_type, FunnelPart);
}
