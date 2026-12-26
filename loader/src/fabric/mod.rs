//! Fabric 兼容层：
//! - `metadata`：`fabric.mod.json` 解析 → 加载器内部 `Manifest`
//! - `predicate`：Fabric 版本谓词（`~ ^ >= <= > < =`、通配符 `1.19.x`、`||`、数组 OR）→ `VersionReq`
//! - `runtime`：发现目录 / `.jar` / 嵌套 jar（Jar-in-Jar），收集配方与资源，给出「是否可以原生运行」的判定
//! - `checks`：入口点类存在性、mixin 配置解析、accessWidener 解析（静态校验）
//! - `datapack`：`data/` 与 `assets/` 分类/JSON 校验/语言键统计/标签合并
//! - `conditions`：资源条件 `fabric:load_conditions` 求值（内置 9 类条件 + 布尔运算）
//! - `run`：把 Fabric 模组接进加载器生命周期（事件总线 + 宿主桥 + 原生数据注册）

pub mod checks;
pub mod conditions;
pub mod datapack;
pub mod metadata;
pub mod predicate;
pub mod run;
pub mod runtime;

pub use checks::{
    entrypoint_class_path, missing_entrypoint_classes, parse_access_widener, parse_mixin_config,
    AccessWidenerInfo, MixinConfigInfo,
};
pub use conditions::{evaluate_resource_conditions, ConditionContext, ConditionOutcome};
pub use datapack::{
    classify_asset_path, classify_data_path, parse_tag_location, scan_payload, PayloadSummary,
    TagDef, TagIndex, TagResolved,
};
pub use metadata::{
    FabricBuiltins, FabricMetaError, FabricModJson, DEFAULT_FABRICLOADER_VERSION,
    DEFAULT_FABRIC_API_MODULE_VERSION, DEFAULT_FABRIC_API_VERSION, DEFAULT_JAVA_VERSION,
    DEFAULT_MINECRAFT_VERSION, FABRIC_MOD_JSON,
};
pub use predicate::{VersionPredicate, VersionTerm};
pub use run::{run_fabric, FabricRunReport};
pub use runtime::{
    DataRegisterReport, FabricDiscoverError, FabricEnvironment, FabricMod, ModSource, NativeSupport,
};

/// 扫描目录 / jar，得到 Fabric 模组环境。
pub fn discover(
    root: &std::path::Path,
    builtins: &FabricBuiltins,
) -> Result<FabricEnvironment, FabricDiscoverError> {
    FabricEnvironment::discover(root, builtins)
}
