//! Create（机械动力）核心逻辑的纯 Rust 移植。
//!
//! 这个 crate 不依赖 Horizon 的 `mod_api`，只放「算法与数值」：
//! - [`kinetic`]：转速网络传播（对应 Create 的 `RotationPropagator` / `KineticNetwork`）
//! - [`stress`]：应力容量与消耗（对应 `StressCapacity` / `StressImpact`）
//!
//! 好处是可以在任何环境 `cargo test`；之后 `mod/` 里的原生模组只负责把世界里的方块
//! 映射成这里的图（`Edge` / `Node`），再把算出的转速写回方块实体状态。

pub mod kinetic;
pub mod stress;

pub use kinetic::{
    Axis, Dir, Edge, KinematicGraph, Propagation, Rpm, RotationNode, SourceKind,
};
pub use stress::{StressBalance, StressCapacity, StressImpact};