//! create-horizon：把 Create（机械动力）逐步移植到 Horizon 的原生模组骨架。
//!
//! 现在只有结构占位：注册与钩子都还没接。推进顺序见仓库根目录 `ROADMAP.md`：
//! P0 内容搬运 → P1 动力核心 → P2 加工机 → P3 物流 → P4 动态结构 → P5 列车/红石/装备 → P6 Ponder。
//!
//! 写代码前先读 Horizon 文档 `docs/modding/src/start/writing-hooks.md` 与
//! `concepts/parts/block-entity-types.md`，并用 `cargo horizon-mod hooks <关键字>`
//! 查当前 build 实际存在的钩子（API 迭代很快，本文件里的注释只是导航）。

use mod_api::{self, Hooks};

mod contraptions;
mod kinetic;
mod logistics;
mod ponder;
mod processing;
mod stress;

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    // P1 起点：在 register 里声明方块实体类型、挂上 kinetic::ShaftPart 之类的 BlockEntityPart。
    // 参考文档写法（API 名称以当前 SDK 为准）：
    //
    // fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
    //     let shaft = r.block_entity_type("shaft").blocks(&["shaft"]).build();
    //     r.block_entity_part(&shaft, kinetic::ShaftPart::default())
    //         .expect("native block entity type");
    // }
}