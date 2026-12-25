//! 粉碎轮 `create:crushing_wheel`（ROADMAP P2 第六台加工机：粉碎）。
//!
//! 行为（简化版，对照 Create `CrushingWheelBlockEntity` + `CrushingWheelControllerBlock`）：
//! - 方块模板 `minecraft:oak_log`（带 `axis`），`kinetic.rs` 按 `axis` 挂
//!   `shaft(axis).consuming(8)` 节点（Create 里粉碎轮 8 SU / RPM）；
//! - `CrushingWheelPart` 每 tick（有转速时）：取 `axis` 两个方向的正邻格（`axis.normal()`
//!   与 `axis.opposite()`）各 1×1×1 的包围盒，用 `LevelRef::entities_in` 取框内掉落实体，
//!   命中 `create:crushing` 配方的每个掉落实体消耗 1 个输入，对每条结果用
//!   `LevelRef::with_random` 掷 `chance`（缺省 1.0），命中的产物用 `LevelRef::spawn_item`
//!   掉在原地；
//! - 配方类型 `create:crushing` + 原始 JSON 序列化器（结果 schema 与 `create:splashing` 相同，
//!   复用 `fan::find_create_results_recipe`）；数据文件在 `data/create/recipe/crushing/*.json`，
//!   已导入 40 条（原版矿石/粗矿/原矿块/砾石/羊毛/紫水晶等，用到 `create:crushed_raw_*` 与
//!   `create:experience_nugget` 这些新增物品）；
//! - 简化点：不检查「两只轮子对转」（单轮旋转即可粉碎邻格掉落物；两只轮子夹一格时那一格被
//!   两侧各处理一次）、忽略 `processing_time`（每 tick 即时处理 1 个）、不处理带流体输入的
//!   粉碎配方、无音效粒子。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockMetadata, BlockPart, BlockState, Direction,
    EntityRef, Host, HostBlockStates, ItemKey, ItemStack, RandomSource, Registrar, ServerHost,
    kinetic_speed_at,
};

/// 粉碎轮的方块 id（与 `kinetic.rs` 的声明一致）。
pub const CRUSHING_WHEEL: &str = "create:crushing_wheel";

/// 粉碎配方类型 id（也是原始 JSON 序列化器 id）。
pub const CRUSHING_RECIPE_TYPE: &str = "create:crushing";

/// 粉碎轮方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct CrushingWheelPart;

#[mod_api::horizon_part]
impl BlockPart for CrushingWheelPart {}

/// 读方块状态的 `axis` 并映射成轴方向（与 `kinetic.rs` 的映射一致）。
fn axis_of(host: &dyn ServerHost, state: BlockState) -> Direction {
    let metadata = host.block_states();
    match state.property(&metadata, "axis") {
        Ok(Some("x")) => Direction::East,
        Ok(Some("y")) => Direction::Up,
        Ok(Some("z")) => Direction::South,
        _ => Direction::Up,
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for CrushingWheelPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        if kinetic_speed_at(host, level, pos).abs() <= 1e-3 {
            return;
        }
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let axis = axis_of(host, state);
        for dir in [axis, axis.opposite()] {
            let n = dir.normal();
            let gap = [
                pos[0] + n[0],
                pos[1] + n[1],
                pos[2] + n[2],
            ];
            let min = [gap[0] as f64, gap[1] as f64, gap[2] as f64];
            let max = [
                gap[0] as f64 + 1.0,
                gap[1] as f64 + 1.0,
                gap[2] as f64 + 1.0,
            ];
            let Some(entities) = level.entities_in(host, min, max) else {
                continue;
            };
            for entity in entities.iter() {
                crush_item_entity(host, &level, *entity);
            }
        }
    }
}

/// 粉碎一个掉落物实体：命中配方就消耗 1 个输入，按概率掉出产物。
fn crush_item_entity(host: &mut dyn ServerHost, level: &mod_api::LevelRef, entity: EntityRef) {
    let Some(item_entity) = host.item_entity(entity) else {
        return;
    };
    let Some(stack) = item_entity.stack(host) else {
        return;
    };
    let count = stack.count();
    if count == 0 {
        return;
    }
    let input: ItemKey = stack.item();
    let Some(results) =
        crate::fan::find_create_results_recipe(host, CRUSHING_RECIPE_TYPE, input)
    else {
        return;
    };
    let Some(position) = entity.position(host) else {
        return;
    };
    for result in &results {
        let roll = level
            .with_random(host, |random| random.next_double())
            .unwrap_or(0.0);
        if roll >= result.chance {
            continue;
        }
        let Some(output) = ItemStack::new(result.item, result.count) else {
            continue;
        };
        let _ = level.spawn_item(host, position[0], position[1], position[2], output, 10);
    }
    if count > 1 {
        if let Some(rest) = ItemStack::new(input, count - 1) {
            let _ = item_entity.set_stack(host, rest);
        }
    } else {
        let _ = entity.discard(host);
    }
}

/// 注册粉碎轮：方块实体类型 + Part + `create:crushing` 配方类型与原始序列化器。
pub fn register(r: &mut dyn Registrar) {
    let wheel_type = r
        .block_entity_type("crushing_wheel")
        .blocks(&[CRUSHING_WHEEL])
        .build();
    let _ = r.block_entity_part(&wheel_type, CrushingWheelPart);
    r.register_recipe_type(CRUSHING_RECIPE_TYPE);
    r.register_raw_recipe_serializer(CRUSHING_RECIPE_TYPE, CRUSHING_RECIPE_TYPE);
}
