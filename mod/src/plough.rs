//! 机械犁 `create:mechanical_plough` 与机械收割机 `create:mechanical_harvester`。
//!
//! 行为（简化版，对照 Create `MechanicalPloughBlockEntity` / `MechanicalHarvesterBlockEntity`）：
//! - 两个方块都用 `minecraft:carved_pumpkin` 模板（`facing` 水平四向），`kinetic.rs` 按朝向挂
//!   `shaft(axis).consuming(8)` 节点；
//! - 共用的进度状态：附件各存 `{progress}`（`create_horizon:plough_progress` /
//!   `create_horizon:harvester_progress`），有转速时每 tick +1，到 20 tick 触发一次动作；
//! - 动作范围：`facing` 正前方那一格的「左 / 中 / 右」三列（沿朝向横向偏移 `-1 / 0 / +1`）；
//!   - 机械犁：把三列里**不是空气**的方块全部 `LevelRef::destroy_block(drop=true)` 破坏并掉落；
//!   - 机械收割机：只破坏三列里名字在作物表（小麦、胡萝卜、马铃薯、甜菜根、下界疣、
//!     西瓜/南瓜茎、甜浆果丛、火把花、瓶子草、可可豆）里的方块；
//! - 简化点：不做犁地（泥土→耕地）、不区分作物是否成熟（成熟/未成熟都会收）、
//!   不做「中间一格是方块时两侧也生效」的 Create 原版规则、无音效粒子。

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockEntityPart, BlockEntityPartState,
    BlockEntityTickEvent, BlockMetadata, BlockPart, Compound, Direction, HostBlockStates,
    Registrar, ServerHost, Tag, kinetic_speed_at,
};

/// 机械犁的方块 id（与 `kinetic.rs` 的声明一致）。
pub const MECHANICAL_PLOUGH: &str = "create:mechanical_plough";

/// 机械收割机的方块 id（与 `kinetic.rs` 的声明一致）。
pub const MECHANICAL_HARVESTER: &str = "create:mechanical_harvester";

/// 犁 / 收割机两次动作之间的 tick 数。
pub const FARM_TICKS: u32 = 20;

/// 收割机能收的作物方块 id 表。
const CROPS: [&str; 11] = [
    "minecraft:wheat",
    "minecraft:carrots",
    "minecraft:potatoes",
    "minecraft:beetroots",
    "minecraft:nether_wart",
    "minecraft:melon_stem",
    "minecraft:pumpkin_stem",
    "minecraft:sweet_berry_bush",
    "minecraft:torchflower_crop",
    "minecraft:pitcher_crop",
    "minecraft:cocoa",
];

/// 犁 / 收割机共用的进度结构（随区块存档）。
#[derive(Clone, Copy, Debug, Default, mod_api::Wire)]
pub struct FarmState {
    /// 本轮已转 tick 数。
    pub progress: u32,
}

fn encode_progress(state: &FarmState) -> Result<Compound, AttachmentError> {
    Ok([("progress".into(), Tag::Int(state.progress as i32))].into())
}

fn decode_progress(data: &Compound) -> Result<FarmState, AttachmentError> {
    match data.get(&"progress".into()) {
        Some(Tag::Int(progress)) if *progress >= 0 => Ok(FarmState {
            progress: *progress as u32,
        }),
        _ => Err(AttachmentError::Decode),
    }
}

static PLOUGH_STATE: AttachmentType<FarmState> = AttachmentType {
    namespace: "create_horizon",
    name: "plough_progress",
    default: || FarmState::default(),
    codec: Some(AttachmentCodec {
        encode: encode_progress,
        decode: decode_progress,
    }),
    copy_on_death: false,
    sync: false,
};

static HARVESTER_STATE: AttachmentType<FarmState> = AttachmentType {
    namespace: "create_horizon",
    name: "harvester_progress",
    default: || FarmState::default(),
    codec: Some(AttachmentCodec {
        encode: encode_progress,
        decode: decode_progress,
    }),
    copy_on_death: false,
    sync: false,
};

/// 机械犁方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct PloughPart;

#[mod_api::horizon_part]
impl BlockPart for PloughPart {}

impl BlockEntityPartState for PloughPart {
    type Data = FarmState;
    const DATA: &'static AttachmentType<FarmState> = &PLOUGH_STATE;
}

/// 机械收割机方块实体 Part。
#[derive(Debug, Default, Clone, Copy)]
pub struct HarvesterPart;

#[mod_api::horizon_part]
impl BlockPart for HarvesterPart {}

impl BlockEntityPartState for HarvesterPart {
    type Data = FarmState;
    const DATA: &'static AttachmentType<FarmState> = &HARVESTER_STATE;
}

/// 沿朝向的横向（左右）方向：facing 是水平朝向，横向 = 它的左右手边。
fn sides(facing: Direction) -> [Direction; 2] {
    match facing {
        Direction::North | Direction::South => [Direction::East, Direction::West],
        Direction::East | Direction::West => [Direction::North, Direction::South],
        // 上下朝向不会出现（carved_pumpkin 只有水平 facing），兜底给东西
        _ => [Direction::East, Direction::West],
    }
}

/// 取出 `facing` 正前方三列（左 / 中 / 右）的方块坐标。
fn front_columns(pos: [i32; 3], dir: [i32; 3], side: [i32; 3]) -> [[i32; 3]; 3] {
    let center = [
        pos[0] + dir[0],
        pos[1] + dir[1],
        pos[2] + dir[2],
    ];
    [
        [center[0] - side[0], center[1] - side[1], center[2] - side[2]],
        center,
        [center[0] + side[0], center[1] + side[1], center[2] + side[2]],
    ]
}

/// 每 tick 累计进度，到 `FARM_TICKS` 返回 true（由 `edit_state` 调用）。
fn tick_progress(powered: bool, state: &mut FarmState) -> bool {
    if !powered {
        state.progress = 0;
        return false;
    }
    state.progress += 1;
    if state.progress >= FARM_TICKS {
        state.progress = 0;
        true
    } else {
        false
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for PloughPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;
        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        let done = PloughPart::edit_state(host, entity, |_, state| tick_progress(powered, state))
            .unwrap_or(false);
        if !done {
            return;
        }
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let facing = crate::kinetic::facing_of(host, state);
        let dir = facing.normal();
        let side_dirs = sides(facing);
        let side = side_dirs[0].normal();
        for cell in front_columns(pos, dir, side) {
            let Some(block_state) = level.block_state(host, cell) else {
                continue;
            };
            let is_air = host
                .block_states()
                .is_air(block_state)
                .unwrap_or(false);
            if is_air {
                continue;
            }
            let _ = level.destroy_block(host, cell, true, None, false);
        }
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for HarvesterPart {
    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let powered = kinetic_speed_at(host, level, pos).abs() > 1e-3;
        let Some(entity) = host.block_entity_identity(level, pos) else {
            return;
        };
        let done = HarvesterPart::edit_state(host, entity, |_, state| tick_progress(powered, state))
            .unwrap_or(false);
        if !done {
            return;
        }
        let Some(state) = level.block_state(host, pos) else {
            return;
        };
        let facing = crate::kinetic::facing_of(host, state);
        let dir = facing.normal();
        let side_dirs = sides(facing);
        let side = side_dirs[0].normal();
        for cell in front_columns(pos, dir, side) {
            let Some(block_state) = level.block_state(host, cell) else {
                continue;
            };
            let name = host
                .block_states()
                .name(block_state.block())
                .ok()
                .map(|name| name.to_owned());
            let Some(name) = name else {
                continue;
            };
            if !CROPS.contains(&name.as_str()) {
                continue;
            }
            let _ = level.destroy_block(host, cell, true, None, false);
        }
    }
}

/// 注册机械犁与机械收割机：各自的方块实体类型 + 带状态的 Part。
pub fn register(r: &mut dyn Registrar) {
    let plough_type = r
        .block_entity_type("mechanical_plough")
        .blocks(&[MECHANICAL_PLOUGH])
        .build();
    let _ = r.block_entity_part_with_state(&plough_type, PloughPart);
    let harvester_type = r
        .block_entity_type("mechanical_harvester")
        .blocks(&[MECHANICAL_HARVESTER])
        .build();
    let _ = r.block_entity_part_with_state(&harvester_type, HarvesterPart);
}
