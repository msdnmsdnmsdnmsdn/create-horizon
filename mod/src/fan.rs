//! 鼓风机 `create:encased_fan`（P1/P2 传动件，把旋转变成推力）。
//!
//! 行为（简化版，对照 Create `EncasedFanBlockEntity` + `AirCurrent`）：
//! - 方块模板 `minecraft:carved_pumpkin`（`facing` 水平四向），`kinetic.rs` 按朝向挂
//!   `shaft(axis).consuming(8)` 节点（转轴沿 `facing` 方向，与 Create 一致）；
//! - `FanPart` 每 tick：`kinetic_speed_at` 有转速时，取 `facing` 正前方 3 格（1 格宽）的
//!   包围盒，用 `LevelRef::entities_in(host, min, max)` 找出框内实体（含掉落物实体），
//!   再对每个实体 `EntityRef::push(host, delta)` 沿 `facing` 加一个速度脉冲；
//! - 推力随转速略增：`0.10 + |rpm| / 64 * 0.08`（64 RPM 创造马达约 0.18 格/tick）；
//! - 简化点：不做空气流（AirCurrent）跨多方块传播、不处理「吹炼 / 批量洗涤」配方、无音效。

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockPart, Registrar, ServerHost, kinetic_speed_at,
};

/// 鼓风机的方块 id（与 `kinetic.rs` 的声明一致）。
pub const ENCASED_FAN: &str = "create:encased_fan";

/// 气流够得着的距离（格）。Create 满转速约 8 格，这里先取 3 格。
pub const FAN_RANGE: i32 = 3;

/// 基础推力（格 / tick）。
pub const FAN_PUSH: f64 = 0.10;

/// 满 64 RPM 时额外加的推力。
pub const FAN_SPEED_BONUS: f64 = 0.08;

/// 鼓风机方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct FanPart;

#[mod_api::horizon_part]
impl BlockPart for FanPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for FanPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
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

        // 正前方 1..=FAN_RANGE 格的包围盒（单格宽，沿着 facing 方向拉长）
        let near = [
            pos[0] + dir[0],
            pos[1] + dir[1],
            pos[2] + dir[2],
        ];
        let far = [
            pos[0] + dir[0] * FAN_RANGE,
            pos[1] + dir[1] * FAN_RANGE,
            pos[2] + dir[2] * FAN_RANGE,
        ];
        let mut min = [0.0f64; 3];
        let mut max = [0.0f64; 3];
        for i in 0..3 {
            let a = near[i] as f64;
            let b = far[i] as f64 + 1.0;
            min[i] = a.min(b);
            max[i] = a.max(b);
        }
        let Some(entities) = level.entities_in(host, min, max) else {
            return;
        };

        let strength = FAN_PUSH + (rpm.abs() as f64 / 64.0) * FAN_SPEED_BONUS;
        let delta = [
            dir[0] as f64 * strength,
            dir[1] as f64 * strength,
            dir[2] as f64 * strength,
        ];
        for entity in entities {
            let _ = entity.push(host, delta);
        }
    }
}

/// 注册鼓风机：方块实体类型 + Part。
pub fn register(r: &mut dyn Registrar) {
    let fan_type = r
        .block_entity_type("encased_fan")
        .blocks(&[ENCASED_FAN])
        .build();
    let _ = r.block_entity_part(&fan_type, FanPart);
}