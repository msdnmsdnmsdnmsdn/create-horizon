//! Fabric 兼容层：
//! - `metadata`：`fabric.mod.json` 解析 → 加载器内部 `Manifest`
//! - `predicate`：Fabric 版本谓词（`~ ^ >= <= > < =`、通配符 `1.19.x`、`||`、数组 OR）→ `VersionReq`
//! - `runtime`：发现目录 / `.jar` / 嵌套 jar（Jar-in-Jar），收集配方与资源，给出「是否可以原生运行」的判定

pub mod metadata;
pub mod predicate;
pub mod runtime;

pub use metadata::{
    FabricBuiltins, FabricMetaError, FabricModJson, DEFAULT_FABRICLOADER_VERSION,
    DEFAULT_FABRIC_API_VERSION, DEFAULT_JAVA_VERSION, DEFAULT_MINECRAFT_VERSION, FABRIC_MOD_JSON,
};
pub use predicate::{VersionPredicate, VersionTerm};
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
