//! `horizon-loader`：给 Horizon 用的 Fabric/NeoForge 风格模组加载器（独立于引擎，可在普通 `cargo test` 里验证）。
//!
//! 与 Fabric / Forge / NeoForge 的对应关系：
//! - `manifest::Manifest`（`horizon.mod.json`）↔ Fabric `fabric.mod.json` / NeoForge `neoforge.mods.toml`
//! - `version::VersionReq` 依赖版本范围 ↔ Fabric `depends` 里的 semver 范围
//! - `graph::resolve` 依赖解析 + 拓扑加载序 = 加载器的核心（同 Forge 的 ModSorter）
//! - `events::EventBus` 优先级事件总线 ↔ Fabric `Event` / NeoForge `IModBusEvent`
//! - `loader::HorizonMod` 入口 trait ↔ Fabric `ModInitializer` / NeoForge `@Mod`
//! - `registry::RegistryPlan` 暂存再冻结 ↔ Fabric `Registry.register` / NeoForge `DeferredRegister`
//! - `bridge::ModHostBridge` 宿主适配层：真正接 Horizon 时转给 `mod_api::Registrar` 与 `Block`/`Item`
//! - `manifest.mixins` ↔ Horizon `horizon-mod-package` 的 `native.mixin` 补丁声明
//!
//! 真引擎接入点见 `loader/README.md` 的对照表（`horizon_mod_package::Manifest`、`horizon-mod-host` 的
//! `register_builtin`/`mod_api::ModEntry`、`mod_api::Hooks`）。

pub mod bridge;
pub mod config;
pub mod events;
pub mod fabric;
pub mod graph;
pub mod install;
pub mod jar;
pub mod loader;
pub mod manifest;
pub mod modlist;
pub mod registry;
pub mod version;
pub mod window;

pub use bridge::{LogLevel, ModHostBridge, RecordingHost};
pub use config::ConfigStore;
pub use events::EventBus;
pub use fabric::{
    evaluate_resource_conditions, run_fabric, AccessWidenerInfo, ConditionContext,
    ConditionOutcome, FabricBuiltins, FabricEnvironment, FabricMod, FabricModJson, FabricRunReport,
    MixinConfigInfo, NativeSupport, PayloadSummary, TagDef, TagIndex,
};
pub use graph::{resolve, GraphError, LoadPlan};
pub use loader::{
    discover, discover_enabled, discover_enabled_for_side, run, DiscoveredMod, HorizonMod,
    LoadReport, ModContext, Phase, PhaseEvent,
};
pub use manifest::Side;
pub use manifest::{Entrypoints, Manifest, MANIFEST_FILE};
pub use modlist::ModList;
pub use registry::RegistryPlan;
pub use version::{Version, VersionReq};
