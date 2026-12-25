//! 机械锯 `create:mechanical_saw`（ROADMAP P2 第五台加工机）。
//!
//! 行为（简化版，对照 Create `MechanicalSawBlockEntity`）：
//! - 方块模板 `minecraft:carved_pumpkin`（`facing` 属性），`kinetic.rs` 按朝向挂
//!   `shaft(axis).consuming(8)` 节点；
//! - `SawPart` 每 tick：有转速时取 `facing` 正前方那一格的 AABB，用
//!   `LevelRef::entities_in(host, min, max)` 找出框内实体，再用
//!   `EntityRef::hurt(host, "minecraft:generic", 2.0, None, None)` 逐个造成伤害
//!   （原版受伤冷却会自然做间隔）；
//! - 简化点：不处理「锯断物品实体」（`create:cutting` 配方）、不掉落经验、无音效。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, Registrar, ServerHost, kinetic_speed_at,
};

/// 机械锯的方块 id（与 `kinetic.rs` 的声明一致）。
pub const MECHANICAL_SAW: &str = "create:mechanical_saw";

/// 每次伤害点数（Create 里机械锯基础伤害 2）。
pub const SAW_DAMAGE: f32 = 2.0;

/// 机械锯使用的伤害类型 id（原版通用伤害）。
pub const SAW_DAMAGE_TYPE: &str = "minecraft:generic";

/// 机械锯方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct SawPart;

#[mod_api::horizon_part]
impl BlockPart for SawPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for SawPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;
        if !powered {
            return;
        }

        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let dir = crate::kinetic::facing_of(host, state).normal();
        let front = [pos[0] + dir[0], pos[1] + dir[1], pos[2] + dir[2]];

        let Some(entities) = level.entities_in(
            host,
            [front[0] as f64, front[1] as f64, front[2] as f64],
            [front[0] as f64 + 1.0, front[1] as f64 + 1.0, front[2] as f64 + 1.0],
        ) else {
            return;
        };

        for entity in entities {
            let _ = entity.hurt(host, SAW_DAMAGE_TYPE, SAW_DAMAGE, None, None);
        }
    }
}

/// 注册机械锯：方块实体类型 + Part。
pub fn register(r: &mut dyn Registrar) {
    let saw_type = r
        .block_entity_type("mechanical_saw")
        .blocks(&[MECHANICAL_SAW])
        .build();
    let _ = r.block_entity_part(&saw_type, SawPart);
}