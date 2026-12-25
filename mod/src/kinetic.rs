//! 动力与转速（ROADMAP P1）。
//!
//! 重要发现：Horizon 上游（main，`crates/horizon-mod-vocab/src/kinetic.rs`）已经内置了
//! **Create 风格的转速网络**（`horizon:kinetic` 能力，`KineticNode` / `KineticHandler` /
//! `kinetic_info_at` / `advance_angle`）：
//! - 节点分 `Shaft`（传动杆）与 `Cog`（齿轮）：杆沿轴传，齿轮啮合反向并按 speed_factor 缩放；
//! - 应力容量 / 消耗按网络汇总，过载或来源冲突整张网络转速为 0；
//! - 方块通过 `r.block_capability(&KINETIC, &block_key, |host, side, state, be| ...)` 回答节点；
//! - 所以这里**不再自己实现传播算法**：轴从方块状态的 `axis=x|y|z` 读出来，直接交给
//!   `FixedKineticHandler`。自定义 crate `core/` 保留为算法参考与单测，以 Horizon 内置网络为准。
//!
//! 已接入的方块（模板用 `minecraft:oak_log`，自带 `axis` 属性）：
//! | 方块 id | 节点 | 说明 |
//! |---|---|---|
//! | `create:shaft` | `KineticNode::shaft(axis)` | 传动杆，1:1 沿轴传 |
//! | `create:cogwheel` | `KineticNode::cog(axis)`，factor 1 | 小齿轮，啮合反向 |
//! | `create:large_cogwheel` | `KineticNode::cog(axis)`，factor 2 | 大齿轮（简化成单格），小↔大 1:2 |
//! | `create:creative_motor` | `shaft(axis).generating(64, 1e9)` | 创造马达：64 RPM，无限应力容量 |
//! | `create:hand_crank` | `shaft(axis).generating(32, 8)` / 空闲时 `shaft(axis)` | 手摇曲柄：右键摇动后 60 tick 内输出 32 RPM / 8 应力（`crank.rs`） |
//! | `create:mechanical_press` | `shaft(axis).consuming(8)` | 机械压印机占位：只消耗应力，用来验证过载停转（手摇曲柄 8 应力容量带动 32 RPM 的压印机 256 消耗 → 停转） |
//! | `create:millstone` | `shaft(axis).consuming(8)` | 研磨机：消耗 8 SU/RPM，配合 `milling.rs` 的 `create:milling` 配方 |
//! | `create:mechanical_mixer` | `shaft(axis).consuming(8)` | 机械搅拌器：消耗 8 SU/RPM，放在工作盆上方时驱动 `mixing.rs` 的 `create:mixing` 配方 |
//! | `create:mechanical_drill` | `shaft(axis).consuming(8)` | 机械钻头：消耗 8 SU/RPM，按 `facing` 破坏并掉落正前方方块（`drill.rs`，模板 `carved_pumpkin`） |
//! | `create:mechanical_saw` | `shaft(axis).consuming(8)` | 机械锯：消耗 8 SU/RPM，按 `facing` 对正前方一格内的实体造成伤害（`saw.rs`，模板 `carved_pumpkin`） |
//! | `create:water_wheel` | 贴水 `shaft(axis).generating(8, 32)` / 无水 `shaft(axis)` | 水车：水平四向贴水/岩浆时输出 8 RPM / 32 SU |
//! | `create:crushing_wheel` | `shaft(axis).consuming(8)` | 粉碎轮：消耗 8 SU/RPM，粉碎轴两侧邻格的掉落物（`crushing.rs`） |
//! | `create:large_water_wheel` | 贴水 `shaft(axis).generating(4, 512)` / 无水 `shaft(axis)` | 大水车：水平四向贴水/岩浆时输出 4 RPM / 512 SU |
//! | `create:mechanical_plough` | `shaft(axis).consuming(8)` | 机械犁：有转速时每 20 tick 破坏 `facing` 正前方三列方块（`plough.rs`） |
//! | `create:mechanical_harvester` | `shaft(axis).consuming(8)` | 机械收割机：有转速时每 20 tick 收 `facing` 正前方三列作物（`plough.rs`） |
//! | `create:encased_fan` | `shaft(axis).consuming(8)` | 鼓风机：有转速时把正前方 3 格内实体沿 `facing` 推走（`fan.rs`，模板 `carved_pumpkin`） |
//! | `create:weighted_ejector` | `shaft(axis).consuming(8)` | 动力弹射器：单槽容器，有转速时把槽里物品沿 `facing` 抛出（`ejector.rs`，模板 `carved_pumpkin`） |
//! | `create:clutch` | 接合 `shaft(axis)` / 断开 `None` | 离合器：红石通电或空手右键断开（`clutch.rs`），断开时切断两端网络 |
//!
//! 待做（下一步）：
//! - 大齿轮占 2×2 格（需要多方块/形状与碰撞）；
//! - 同步转速到客户端 + 旋转模型渲染（`block_entity_submit` 里用 `advance_angle`）；
//! - 护目镜 HUD 读数（`kinetic_info_at` 给出 rpm / 应力占用百分比）。

use mod_api::{
    Block, BlockKey, BlockMetadata, BlocksEvent, Direction, FixedKineticHandler, HostBlockStates,
    KineticHandler, KineticNode, Registrar, ServerHost, KINETIC,
};

/// 方块 id（Horizon 注册后完整 id）。
pub const SHAFT: &str = "create:shaft";
pub const COGWHEEL: &str = "create:cogwheel";
pub const LARGE_COGWHEEL: &str = "create:large_cogwheel";
pub const CREATIVE_MOTOR: &str = "create:creative_motor";
pub const HAND_CRANK: &str = "create:hand_crank";
/// 机械压印机（P2 第一台加工机；现在先只有应力消耗，用来验证过载停转）。
pub const MECHANICAL_PRESS: &str = "create:mechanical_press";
/// 研磨机（P2 第二台加工机，配方见 `milling.rs`）。
pub const MILLSTONE: &str = "create:millstone";
/// 置物台（P3 物流第一件：单槽容器，不接动力网络）。
pub const DEPOT: &str = "create:depot";
/// 工作盆（P2 搅拌配方容器，逻辑见 `mixing.rs`）。
pub const BASIN: &str = "create:basin";
/// 机械搅拌器（P2：给下方工作盆提供动力）。
pub const MECHANICAL_MIXER: &str = "create:mechanical_mixer";
/// 滑槽（P3：单槽容器，逻辑见 `chute.rs`）。
pub const CHUTE: &str = "create:chute";
/// 机械钻头（P2 第四台加工机，逻辑见 `drill.rs`）。
pub const MECHANICAL_DRILL: &str = "create:mechanical_drill";
/// 机械锯（P2 第五台加工机，逻辑见 `saw.rs`）。
pub const MECHANICAL_SAW: &str = "create:mechanical_saw";
/// 离合器（P1 传动件，红石/手点切换接合断开，逻辑见 `clutch.rs`）。
pub const CLUTCH: &str = "create:clutch";
/// 漏斗（P3 物流第三件，上吸下送，逻辑见 `funnel.rs`）。
pub const FUNNEL: &str = "create:andesite_funnel";
/// 黄铜漏斗（带过滤槽，逻辑同 `funnel.rs`）。
pub const BRASS_FUNNEL: &str = "create:brass_funnel";
/// 水车（P1 产能方块：侧面贴着水/岩浆时输出动力）。
pub const WATER_WHEEL: &str = "create:water_wheel";
/// 粉碎轮（ROADMAP P2 第六台加工机，逻辑在 `crushing.rs`）。
pub const CRUSHING_WHEEL: &str = "create:crushing_wheel";
/// 大水车（水车的 2×2 版本，这里简化成单格）。
pub const LARGE_WATER_WHEEL: &str = "create:large_water_wheel";
/// 机械犁 / 机械收割机（逻辑在 `plough.rs`）。
pub const MECHANICAL_PLOUGH: &str = "create:mechanical_plough";
pub const MECHANICAL_HARVESTER: &str = "create:mechanical_harvester";
/// 鼓风机（P1/P2 传动件：转速变成沿朝向的推力，逻辑见 `fan.rs`）。
pub const ENCASED_FAN: &str = "create:encased_fan";
/// 动力弹射器（P2 传动件：把槽里的物品沿朝向抛出去，逻辑见 `ejector.rs`）。
pub const WEIGHTED_EJECTOR: &str = "create:weighted_ejector";

/// 创造马达输出转速（RPM）。
pub const CREATIVE_MOTOR_RPM: f32 = 64.0;
/// 创造马达的应力容量：足够大，等价于“无限应力”。
pub const CREATIVE_MOTOR_CAPACITY: f32 = 1.0e9;
/// 手摇曲柄输出转速（RPM）。
pub const HAND_CRANK_RPM: f32 = 32.0;
/// 手摇曲柄应力容量。
pub const HAND_CRANK_CAPACITY: f32 = 8.0;
/// 大齿轮的啮合倍率（Create：小齿轮 16 RPM → 大齿轮 32 RPM，方向相反）。
pub const LARGE_COG_FACTOR: f32 = 2.0;
/// 机械压印机的应力消耗（Create 里压印机是 8 SU / RPM）。
pub const PRESS_IMPACT: f32 = 8.0;
/// 研磨机的应力消耗（Create 里研磨机是 8 SU / RPM）。
pub const MILL_IMPACT: f32 = 8.0;
/// 机械搅拌器的应力消耗（Create 里搅拌器是 8 SU / RPM）。
pub const MIXER_IMPACT: f32 = 8.0;
/// 机械钻头的应力消耗（Create 里钻头是 8 SU / RPM）。
pub const DRILL_IMPACT: f32 = 8.0;
/// 机械锯的应力消耗（Create 里锯子是 8 SU / RPM）。
pub const SAW_IMPACT: f32 = 8.0;
/// 水车转速（Create 水车满水流 8 RPM，这里只要贴水就算满）。
pub const WATER_WHEEL_RPM: f32 = 8.0;
/// 水车应力容量（Create 水车 32 SU，取近似值）。
pub const WATER_WHEEL_CAPACITY: f32 = 32.0;
/// 鼓风机的应力消耗（Create 里鼓风机是 8 SU / RPM）。
pub const FAN_IMPACT: f32 = 8.0;
/// 动力弹射器的应力消耗（Create 里弹射器是 8 SU / RPM）。
pub const EJECTOR_IMPACT: f32 = 8.0;
/// 粉碎轮的应力消耗（Create 里粉碎轮是 8 SU / RPM）。
pub const CRUSHING_IMPACT: f32 = 8.0;
/// 机械犁 / 机械收割机的应力消耗（Create 里都是 8 SU / RPM）。
pub const PLOUGH_IMPACT: f32 = 8.0;
pub const HARVESTER_IMPACT: f32 = 8.0;
/// 大水车的转速与应力容量（Create 里 4 RPM / 512 SU）。
pub const LARGE_WATER_WHEEL_RPM: f32 = 4.0;
pub const LARGE_WATER_WHEEL_CAPACITY: f32 = 512.0;

/// 声明到世界的方块（`Hooks::blocks` 里逐条 `Block::new(id, template)`）。
///
/// 模板统一先用 `minecraft:oak_log`：它带 `axis=x|y|z` 状态属性，创建后自动有朝向；
/// 真正的形状/碰撞/旋转渲染后续再替换（大齿轮需要自定义 2×2 形状）。
pub const DECLARED_BLOCKS: [(&str, &str); 24] = [
    (SHAFT, "minecraft:oak_log"),
    (COGWHEEL, "minecraft:oak_log"),
    (LARGE_COGWHEEL, "minecraft:oak_log"),
    (CREATIVE_MOTOR, "minecraft:oak_log"),
    (HAND_CRANK, "minecraft:oak_log"),
    (MECHANICAL_PRESS, "minecraft:oak_log"),
    (MILLSTONE, "minecraft:oak_log"),
    (MECHANICAL_MIXER, "minecraft:oak_log"),
    // 置物台 / 工作盆不需要轴向状态，直接用普通方块模板
    (DEPOT, "minecraft:stone"),
    (BASIN, "minecraft:stone"),
    (CHUTE, "minecraft:stone"),
    (FUNNEL, "minecraft:stone"),
    (BRASS_FUNNEL, "minecraft:stone"),
    // 钻头需要水平朝向 facing 属性，用只有 facing 的原版模板
    (MECHANICAL_DRILL, "minecraft:carved_pumpkin"),
    (MECHANICAL_SAW, "minecraft:carved_pumpkin"),
    (CLUTCH, "minecraft:oak_log"),
    (WATER_WHEEL, "minecraft:oak_log"),
    // 鼓风机只要水平朝向 facing，跟钻头/锯一样用 carved_pumpkin 模板
    (ENCASED_FAN, "minecraft:carved_pumpkin"),
    (WEIGHTED_EJECTOR, "minecraft:carved_pumpkin"),
    // 安山隧道：不接动力，只要水平 facing 属性（逻辑见 tunnel.rs）
    ("create:andesite_tunnel", "minecraft:carved_pumpkin"),
    // 粉碎轮：带 axis 的 oak_log 模板，逻辑见 crushing.rs
    (CRUSHING_WHEEL, "minecraft:oak_log"),
    // 大水车：oak_log 模板，同水车逻辑；犁/收割机同钻头用 carved_pumpkin 模板
    (LARGE_WATER_WHEEL, "minecraft:oak_log"),
    (MECHANICAL_PLOUGH, "minecraft:carved_pumpkin"),
    (MECHANICAL_HARVESTER, "minecraft:carved_pumpkin"),
];

/// 把方块声明推给负载内容准入器。放在 `Hooks::blocks` 里调用。
pub fn declare_blocks(event: &mut BlocksEvent<'_>) {
    for (id, template) in DECLARED_BLOCKS {
        event.blocks.push(Block::new(id, template));
    }
}

/// 从方块状态读 `axis` 属性并映射成 Horizon 的方向（速度正方向）。
/// `axis=x` → `East`，`axis=y` → `Up`，`axis=z` → `South`；没有该属性时退回 `Up`。
fn axis_of(host: &dyn ServerHost, state: mod_api::BlockState) -> Direction {
    let metadata = host.block_states();
    match state.property(&metadata, "axis") {
        Ok(Some("x")) => Direction::East,
        Ok(Some("y")) => Direction::Up,
        Ok(Some("z")) => Direction::South,
        _ => Direction::Up,
    }
}

/// 检查 `pos` 四周（水平四向）是否贴着水或岩浆。
fn water_adjacent(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> bool {
    for d in [Direction::North, Direction::South, Direction::East, Direction::West] {
        let n = d.normal();
        let p = [pos[0] + n[0], pos[1] + n[1], pos[2] + n[2]];
        let Some(state) = level.block_state(host, p) else {
            continue;
        };
        let states = host.block_states();
        let ok = matches!(
            states.name(state.block()),
            Ok("minecraft:water") | Ok("minecraft:flowing_water") | Ok("minecraft:lava") | Ok("minecraft:flowing_lava")
        );
        if ok {
            return true;
        }
    }
    false
}

/// 能力回调里拿当前维度关卡（`host.dimension()` 是 `&'static str`）。
fn host_level(host: &mut dyn ServerHost) -> Option<mod_api::LevelRef> {
    host.level(host.dimension())
}

/// 把方块状态的 `facing` 属性（north/south/east/west/up/down）解析成方向，缺省 North。
pub fn facing_of(host: &dyn ServerHost, state: mod_api::BlockState) -> Direction {
    let metadata = host.block_states();
    match state.property(&metadata, "facing") {
        Ok(Some("north")) => Direction::North,
        Ok(Some("south")) => Direction::South,
        Ok(Some("west")) => Direction::West,
        Ok(Some("east")) => Direction::East,
        Ok(Some("up")) => Direction::Up,
        Ok(Some("down")) => Direction::Down,
        _ => Direction::North,
    }
}

/// `facing` 折算成传动轴轴向量（水平朝向 → x 或 z 轴）。
fn facing_axis(host: &dyn ServerHost, state: mod_api::BlockState) -> Direction {
    match facing_of(host, state) {
        Direction::East | Direction::West => Direction::East,
        _ => Direction::South,
    }
}

/// 在 `Hooks::register` 里为 5 个方块挂 `horizon:kinetic` 能力。
///
/// 节点是固定的（只随 `axis` 变），所以每个方块用 `FixedKineticHandler` 即可；
/// 以后做离合/变速箱这类“运行时会变”的方块再换自定义 `KineticHandler`。
pub fn register(r: &mut dyn Registrar) {
    let shaft: BlockKey = r.block_key(SHAFT);
    let cog: BlockKey = r.block_key(COGWHEEL);
    let large_cog: BlockKey = r.block_key(LARGE_COGWHEEL);
    let motor: BlockKey = r.block_key(CREATIVE_MOTOR);
    let crank: BlockKey = r.block_key(HAND_CRANK);
    let press: BlockKey = r.block_key(MECHANICAL_PRESS);
    let mill: BlockKey = r.block_key(MILLSTONE);
    let mixer: BlockKey = r.block_key(MECHANICAL_MIXER);
    let drill: BlockKey = r.block_key(MECHANICAL_DRILL);
    let saw: BlockKey = r.block_key(MECHANICAL_SAW);
    let clutch: BlockKey = r.block_key(CLUTCH);
    let water_wheel: BlockKey = r.block_key(WATER_WHEEL);
    let fan: BlockKey = r.block_key(ENCASED_FAN);
    let ejector: BlockKey = r.block_key(WEIGHTED_EJECTOR);
    let crushing_wheel: BlockKey = r.block_key(CRUSHING_WHEEL);
    let large_water_wheel: BlockKey = r.block_key(LARGE_WATER_WHEEL);
    let plough: BlockKey = r.block_key(MECHANICAL_PLOUGH);
    let harvester: BlockKey = r.block_key(MECHANICAL_HARVESTER);

    r.block_capability(&KINETIC, &press, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(PRESS_IMPACT)))
    });
    r.block_capability(&KINETIC, &mill, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(MILL_IMPACT)))
    });
    r.block_capability(&KINETIC, &mixer, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(MIXER_IMPACT)))
    });
    r.block_capability(&KINETIC, &drill, |host, _side, state, _be| {
        let axis = facing_axis(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(DRILL_IMPACT)))
    });
    r.block_capability(&KINETIC, &saw, |host, _side, state, _be| {
        let axis = facing_axis(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(SAW_IMPACT)))
    });
    r.block_capability(&KINETIC, &fan, |host, _side, state, _be| {
        let axis = facing_axis(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(FAN_IMPACT)))
    });
    r.block_capability(&KINETIC, &ejector, |host, _side, state, _be| {
        let axis = facing_axis(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(EJECTOR_IMPACT)))
    });
    r.block_capability(&KINETIC, &crushing_wheel, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(CRUSHING_IMPACT)))
    });
    r.block_capability(&KINETIC, &plough, |host, _side, state, _be| {
        let axis = facing_axis(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(PLOUGH_IMPACT)))
    });
    r.block_capability(&KINETIC, &harvester, |host, _side, state, _be| {
        let axis = facing_axis(host, state);
        Some(fixed(KineticNode::shaft(axis).consuming(HARVESTER_IMPACT)))
    });
    // 大水车：与普通水车同样贴水判定，但输出 4 RPM / 512 SU（Create 里 2×2 占位，这里简化单格）
    r.block_capability(&KINETIC, &large_water_wheel, |host, _side, state, be| {
        let axis = axis_of(host, state);
        let wet = match (be.and_then(|entity| entity.position(host)), host_level(host)) {
            (Some(pos), Some(level)) => water_adjacent(host, level, pos),
            _ => false,
        };
        if wet {
            Some(fixed(
                KineticNode::shaft(axis)
                    .generating(LARGE_WATER_WHEEL_RPM, LARGE_WATER_WHEEL_CAPACITY),
            ))
        } else {
            Some(fixed(KineticNode::shaft(axis)))
        }
    });
    // 水车：侧面贴着水/岩浆时输出 8 RPM / 32 应力，否则退化成普通传动杆（不产能）
    r.block_capability(&KINETIC, &water_wheel, |host, _side, state, be| {
        let axis = axis_of(host, state);
        let wet = match (be.and_then(|entity| entity.position(host)), host_level(host)) {
            (Some(pos), Some(level)) => water_adjacent(host, level, pos),
            _ => false,
        };
        if wet {
            Some(fixed(
                KineticNode::shaft(axis).generating(WATER_WHEEL_RPM, WATER_WHEEL_CAPACITY),
            ))
        } else {
            Some(fixed(KineticNode::shaft(axis)))
        }
    });

    // 离合器：接合时等价于一根传动杆，断开（红石通电或手动断开）时回答 None
    r.block_capability(&KINETIC, &clutch, |host, _side, state, be| {
        let Some(entity) = be else { return None };
        // 红石信号优先：通电即断开（GetBestNeighborSignal，活塞/发射器同款读法）
        if let (Some(pos), Some(level)) = (entity.position(host), host_level(host)) {
            if level.best_neighbor_signal(host, pos).unwrap_or(0) > 0 {
                return None;
            }
        }
        if !crate::clutch::is_engaged(host, entity) {
            return None;
        }
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::shaft(axis)))
    });

    r.block_capability(&KINETIC, &shaft, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::shaft(axis)))
    });
    r.block_capability(&KINETIC, &cog, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(KineticNode::cog(axis)))
    });
    r.block_capability(&KINETIC, &large_cog, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(
            KineticNode::cog(axis).with_speed_factor(LARGE_COG_FACTOR),
        ))
    });
    r.block_capability(&KINETIC, &motor, |host, _side, state, _be| {
        let axis = axis_of(host, state);
        Some(fixed(
            KineticNode::shaft(axis).generating(CREATIVE_MOTOR_RPM, CREATIVE_MOTOR_CAPACITY),
        ))
    });
    r.block_capability(&KINETIC, &crank, |host, _side, state, be| {
        let axis = axis_of(host, state);
        // 右键摇动后（crank.rs 里的 spin_ticks > 0）才当转速源，否则只当普通传动杆
        let spinning = be.is_some_and(|entity| crate::crank::spin_ticks(host, entity) > 0);
        Some(fixed(if spinning {
            KineticNode::shaft(axis).generating(HAND_CRANK_RPM, HAND_CRANK_CAPACITY)
        } else {
            KineticNode::shaft(axis)
        }))
    });
}

fn fixed(node: KineticNode) -> Box<dyn KineticHandler> {
    Box::new(FixedKineticHandler::new(node))
}
