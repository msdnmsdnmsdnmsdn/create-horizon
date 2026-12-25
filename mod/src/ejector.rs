//! 动力弹射器 `create:weighted_ejector`（P2 传动件：把槽里的物品弹射出去）。
//!
//! 行为（简化版，对照 Create `WeightedEjectorBlockEntity`）：
//! - 方块模板 `minecraft:carved_pumpkin`（`facing` 水平四向），`kinetic.rs` 按朝向挂
//!   `shaft(axis).consuming(8)` 节点；
//! - 单槽容器（`block_container`，六个面都能放/取，漏斗、滑槽、置物台都能喂它）；
//! - `EjectorPart` 每 tick：有转速且槽里有物品时，用
//!   `LevelRef::spawn_item_with_motion` 从 `facing` 前方半格、方块中心高度抛出整叠物品，
//!   水平速度 `0.55 + |rpm|/64 × 0.25` 格/tick、向上 `0.45` 格/tick，拾取延迟 10 tick；
//! - 简化点：不按物品重量/堆叠数调节力度、不要求目标位置（原版会瞄准正前方的容器/置物台）、
//!   无音效粒子。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, ModContainer, Registrar, ServerHost,
    kinetic_speed_at,
};

/// 动力弹射器的方块 id（与 `kinetic.rs` 的声明一致）。
pub const WEIGHTED_EJECTOR: &str = "create:weighted_ejector";

/// 水平基础抛射速度（格 / tick）。
pub const EJECT_SPEED: f64 = 0.55;

/// 满 64 RPM 时额外加的水平速度。
pub const EJECT_SPEED_BONUS: f64 = 0.25;

/// 向上抛射速度（格 / tick）。
pub const EJECT_LIFT: f64 = 0.45;

/// 抛出物品的拾取延迟（tick）。
pub const EJECT_PICKUP_DELAY: u32 = 10;

/// 动力弹射器方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct EjectorPart;

#[mod_api::horizon_part]
impl BlockPart for EjectorPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for EjectorPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        if event.entity.items.first().and_then(|s| s.as_ref()).is_none() {
            return;
        }
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let rpm = kinetic_speed_at(host, level, pos);
        if rpm.abs() <= 1e-3 {
            return;
        }
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let dir = crate::kinetic::facing_of(host, state).normal();
        let Some(stack) = event.entity.items[0].clone() else {
            return;
        };

        let x = pos[0] as f64 + 0.5 + dir[0] as f64 * 0.55;
        let y = pos[1] as f64 + 0.75;
        let z = pos[2] as f64 + 0.5 + dir[2] as f64 * 0.55;
        let speed = EJECT_SPEED + (rpm.abs() as f64 / 64.0) * EJECT_SPEED_BONUS;
        let motion = [
            dir[0] as f64 * speed,
            EJECT_LIFT,
            dir[2] as f64 * speed,
        ];
        if let Ok(Some(_)) =
            level.spawn_item_with_motion(host, x, y, z, stack, motion, EJECT_PICKUP_DELAY)
        {
            event.entity.items[0] = None;
        }
    }
}

/// 注册动力弹射器：单槽容器 + 方块实体类型 + Part。
pub fn register(r: &mut dyn Registrar) {
    let ejector: mod_api::BlockKey = r.block_key(WEIGHTED_EJECTOR);
    r.block_container(
        &ejector,
        ModContainer {
            slots: 1,
            faces: [vec![0], vec![0], vec![0], vec![0], vec![0], vec![0]],
            inputs: vec![0],
            outputs: vec![0],
            menu: None,
        },
    );
    let ejector_type = r
        .block_entity_type("weighted_ejector")
        .blocks(&[WEIGHTED_EJECTOR])
        .build();
    let _ = r.block_entity_part(&ejector_type, EjectorPart);
}