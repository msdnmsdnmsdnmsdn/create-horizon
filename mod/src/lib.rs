//! create-horizon：把 Create（机械动力）逐步移植到 Horizon 的原生模组。
//!
//! 推进顺序见仓库根目录 `ROADMAP.md`：
//! P0 内容搬运 → P1 动力核心 → P2 加工机 → P3 物流 → P4 动态结构 → P5 列车/红石/装备 → P6 Ponder。
//!
//! 当前已接入：
//! - `Hooks::blocks`：用代码声明 11 个方块（传动杆、小/大齿轮、创造马达、手摇曲柄、压印机、研磨机、搅拌器 + 置物台、工作盆、滑槽）；
//! - `Hooks::items`：声明物品 `create:iron_sheet`、`create:golden_sheet`、`create:copper_sheet`、`create:wheat_flour`、`create:andesite_alloy`、`create:andesite_casing`，以及粉碎/洗矿/黄铜链的 `crushed_raw_*`、`experience_nugget`、`zinc_ingot`/`zinc_nugget`/`raw_zinc`、`brass_ingot`/`brass_nugget`/`brass_sheet`；
//! - `Hooks::register`：给动力方块挂 `horizon:kinetic` 能力（复用 Horizon 内置转速网络），
//!   注册自定义配方类型 `create:pressing`（`data/create/recipe/pressing/*.json`），
//!   给手摇曲柄挂 `HandCrankPart`（空手右键摇动 → 60 tick 输出 32 RPM，`crank.rs`）；
//!   给机械压印机挂容器（2 槽）+ `MechanicalPressPart`（进度状态 + tick 按配方压印）；
//!   注册自定义配方类型 `create:milling`（`data/create/recipe/milling/*.json`），
//!   给研磨机挂容器（2 槽）+ `MillstonePart`（进度/周期状态 + tick 按配方研磨、处理概率产物）；
//!   给置物台 `create:depot` 挂单槽容器（`logistics.rs`，P3 第一件）；滑槽 `create:chute` 单槽容器 +
//!   下方是空气时弹出物品（`chute.rs`）；
//!   注册 `create:mixing` 配方类型，给工作盆 `create:basin` 挂 18 槽容器（9 输入 + 9 输出）+
//!   `BasinPart`（上方有转动的机械搅拌器时按配方混合、处理概率结果，`mixing.rs`）。
//!
//! 写更多代码前先读 Horizon 文档 `docs/modding/src/start/writing-hooks.md` 与
//! `concepts/parts/block-entity-types.md`，并用 `cargo horizon-mod hooks <关键字>`
//! 查当前 build 实际存在的钩子（API 迭代很快）。

use mod_api::{self, BlocksEvent, Hooks, Item, ItemsEvent, RegistrationContext, Registrar};

mod chute;
mod clutch;
mod contraptions;
mod drill;
mod ejector;
mod fan;
mod funnel;
mod crank;
mod kinetic;
mod logistics;
mod milling;
mod mixing;
mod ponder;
mod saw;
mod crushing;
mod plough;
mod processing;
mod stress;
mod tunnel;

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    /// 用代码声明模组方块（模板 + 状态属性）。
    fn blocks(&self, _: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        kinetic::declare_blocks(event);
    }

    /// 用代码声明模组物品（模板 + 覆盖项）。
    fn items(&self, _: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        // 压印机产物（贴图/行为先复制原版金属锭）：铁板、金板
        for (id, template) in [
            (processing::PRESS_ITEMS[0], "minecraft:iron_ingot"),
            (processing::PRESS_ITEMS[1], "minecraft:gold_ingot"),
            (milling::MILL_ITEMS[0], "minecraft:sugar"),
            ("create:andesite_alloy", "minecraft:iron_ingot"),
            ("create:copper_sheet", "minecraft:copper_ingot"),
            ("create:andesite_casing", "minecraft:oak_planks"),
            ("create:propeller", "minecraft:iron_ingot"),
            ("create:copper_casing", "minecraft:copper_ingot"),
            // 粉碎机产物 / 洗矿产物 / 锌与黄铜链物品（模板沿用原版近似物品的贴图与属性）
            ("create:crushed_raw_iron", "minecraft:raw_iron"),
            ("create:crushed_raw_gold", "minecraft:raw_gold"),
            ("create:crushed_raw_copper", "minecraft:raw_copper"),
            ("create:crushed_raw_zinc", "minecraft:raw_iron"),
            ("create:experience_nugget", "minecraft:gold_nugget"),
            ("create:raw_zinc", "minecraft:raw_iron"),
            ("create:zinc_ingot", "minecraft:iron_ingot"),
            ("create:zinc_nugget", "minecraft:iron_nugget"),
            ("create:brass_ingot", "minecraft:copper_ingot"),
            ("create:brass_nugget", "minecraft:gold_nugget"),
            ("create:brass_sheet", "minecraft:copper_ingot"),
        ] {
            event.items.push(Item::new(id, template));
        }
    }

    /// 注册能力：给动力方块挂速度/应力网络节点。
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        kinetic::register(r);
        crank::register(r);
        processing::register(r);
        milling::register(r);
        mixing::register(r);
        logistics::register(r);
        chute::register(r);
        drill::register(r);
        saw::register(r);
        clutch::register(r);
        funnel::register(r);
        fan::register(r);
        ejector::register(r);
        tunnel::register(r);
        crushing::register(r);
        plough::register(r);
    }
}
