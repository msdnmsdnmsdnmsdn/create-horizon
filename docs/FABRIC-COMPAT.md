# Fabric 兼容层（horizon-loader）

目标：让 `horizon-loader` 能**原生识别并加载 Fabric 模组**（`fabric.mod.json` / `.jar` / 嵌套 jar / 数据包配方），
把 Fabric 的清单、版本谓词、加载顺序、按侧（client/server）过滤、数据资源接入加载器统一模型。

## 能做到什么，做不到什么

| 模组类型 | 现状 | 说明 |
|---|---|---|
| 纯数据 / 资源模组（无 `entrypoints`、无 `mixins`、无 `accessWidener`） | **原生运行**（`data-only (native)`） | `data/<ns>/recipe/**.json` 直接注册进 `RegistryPlan`，`assets/` / `data/` 文件清单可供宿主资源系统使用 |
| 含 Java 入口点 / mixin / accessWidener 的模组 | **元数据原生加载，代码不执行**（`requires-jvm`） | 依赖解析、加入加载顺序、资源与配方提取都正常；真正执行 Java 字节码需要 JVM + `net.minecraft.*` / Fabric API 的 Java 侧实现，Horizon 是 Rust 重写引擎，目前没有 |

也就是说：**“加载”这一层对 Fabric 格式是原生的**；**“执行 Java 代码”这一层**不是纯 Rust 加载器能凭空补齐的，
需要 JVM 桥（`jni` / 嵌入 `libjvm`）+ 一份面向 Horizon 的 `net.minecraft.*` / Fabric API Java 兼容层，
这是后续独立里程碑，不会被伪装成已完成。

## 用法

```bash
# 安装（同之前）
cargo install --path loader --locked

# 检查一个 Fabric mods 目录（.jar、解包目录、嵌套 jar 都支持）
horizon-loader fabric <mods-dir-or-jar> [--side client|server] \
  [--minecraft 1.21.1] [--fabric-loader 0.16.10] [--java 21] [--fabric-api 0.116.0|none] \
  [--fabric-api-modules none|all] [--fabric-api-module-version 99.99.99] [--run]

# 仓库自带示例
cargo run --manifest-path loader/Cargo.toml -- fabric loader/examples/fabric-mods --side server
```

输出：每个模组的 `data-only (native)` / `requires-jvm` 判定、入口点 / mixin / 配方 / 资源 / 嵌套 jar 统计、
警告与错误、最终加载顺序。

## 已实现的 Fabric 语义

- **清单**（按 [FabricMC 官方文档](https://docs.fabricmc.net/develop/loader/fabric-mod-json)对齐）：`fabric.mod.json` 的 `schemaVersion`（**只接受 `1`**，`0`/`2` 直接报错；不是第一个字段时给 warning）、`id`（**必须以小写字母开头**，长度 2–64，允许 `a-z0-9-_`）、`version`（宽松版本号归一化，如 `v1.2.3` / `1.2.3.4` / 带 `+build`）、`name`、`description`、`environment`、`entrypoints`（字符串 / 数组 / `{adapter, value}`）、`depends` / `recommends` / `suggests`、`breaks`（装了**报错**，阻止解析）/ `conflicts`（装了**只给 warning**，不阻止加载）、`provides`、`jars`（官方对象写法 `[{"file": "..."}]` 和早期字符串写法都接受）、`mixins`（字符串 / 数组 / `{config, environment}`，`mixin_configs_for_side(side)` 只取对应侧生效的配置）、`accessWidener`（可指向 `*.classtweaker`）、`authors` / `contributors`（字符串或 `{name}`）、`languageAdapters`、`license`、`contact`、`icon`（字符串或 `{尺寸: 路径}`，声明了但包内不存在给 warning）、`custom`。
- **版本号与版本谓词**（`version` + `fabric::predicate`，按官方 Semantic Versioning 章节对齐）：
  - **扩展 SemVer**：支持任意数量数字段（`1.2.3.4`、`1.2.3.4.5`），比较时右侧补 0（`26.1` == `26.1.0`、`1.2` == `1.2.0.0`），build 元数据（`+build`）不参与比较。
  - **纯字符串版本**：不符合扩展 SemVer 的版本号（如 `alpha`、`mc1.21-build42`）不再被改写成 `0.0.0+...`，而是原样保留为纯字符串版本，按字典序（Java `String#compareTo` 语义）比较；它的依赖谓词里 `<` / `>` 不合法，`<=` / `>=` / `~` / `^` 按 `=` 处理，`*` 匹配任意值（如 `~alpha` 等价 `=alpha`）；`.x` 带预发布后缀（`26.1.x-rc.1`）按规范当作纯字符串版本。
  - **谓词语法**：`*`、精确、`> >= < <= =`、`~`、`^`、通配符 `1.19.x` / `1.x` / `x`（`x`/`X`/`*` 可互换）、空格或逗号 AND、`||` OR、字符串数组 OR、操作符与版本间可留空格（`>= 0.14.9`）。
  - **预发布边界**（文档表逐项对齐）：`~26.1-rc.2` == `>=26.1-rc.2 <26.2-`、`^26.2` == `>=26.2 <27-`、`26.1.x` == `~26.1-`（匹配 `26.1-rc-3` 等快照，不匹配 `26.2` 含其预发布）、`1.x` == `^1-`、`>26.2- <26.2` 匹配 `26.2` 的所有预发布但不含 `26.2` 正式版；通配符/`~`/`^` 的上界统一带 `-` 后缀（下界也带 `-`，所以通配符会包含该版本自己的预发布）。
  - 展开成加载器 `VersionReq` 后走统一依赖图（`VersionReq` 也支持四段版本和 `=纯字符串`）。
- **内置模组**：`minecraft`、`fabricloader`、`java`、`fabric-api` 由 `FabricBuiltins` 提供版本并在转换清单时校验消解；`fabric-api` 可以设为 `none`，此时依赖它的模组会报缺失。`minecraft` 版本按 Fabric 的归一化规则转成扩展 SemVer 再比较（`26.1-snapshot-1` → `26.1-alpha.1`、`26.1-pre1` → `26.1-beta.1`、`26.1-rc1` → `26.1-rc.1`；周快照 `26w14a` 需要 Fabric 的版本映射表，暂按纯字符串处理）。
- **Fabric API 模块虚拟模组**：真实 Fabric 模组常直接依赖 `fabric-item-api-v1` / `fabric-lifecycle-events-v1` 等模块 id。兼容层默认声明 `DEFAULT_FABRIC_API_MODULES` 里的 50 余个模块 id 为已提供，模块版本默认为 `99.99.99`（`fabric_api_module_version`，覆盖真实模组常见的 `>=x` 依赖；可命令行覆盖或用 `--fabric-api-modules none` 关掉）。
- **静态校验**（`fabric::checks`，不需要 JVM）：
  - 入口点类存在性：默认/`java` 适配器的入口点（支持 `com.example.Mod`、`com.example.Mod::method`、内部类 `Outer$Inner`）在 jar/目录里必须有对应 `.class`，缺失记入 `missing_entrypoints` 并给 warning（非默认适配器如 `kotlin` 不按类路径检查）；
  - mixin 配置解析：`required`（默认 true）、`package`、`compatibilityLevel`、`refmap`、`mixins`/`client`/`server` 类列表、`injectors` 数量，JSON 非法给 warning；配置里声明的 mixin 类本身必须在包内有对应 `.class`（缺失给 warning）；
  - class tweaker 解析（对应官方 Class Tweakers 文档）：`classTweaker v1|v2 <namespace>`（兼容旧 `accessWidener v1|v2 <ns>`）头；指令 `[transitive-]accessible` / `[transitive-]extendable` / `[transitive-]mutable`、`[transitive-]inject-interface`、`[transitive-]extend-enum`（仅 v2）；class 只能 `accessible`/`extendable`，field 只能 `accessible`/`mutable` 且必须带描述符，method 只能 `accessible`/`extendable`/`mutable` 且必须带 `(...)` 描述符；`#` 行尾注释；非法给 warning；统计 class/method/field/interface/enum 条目数。
- **发现**（`fabric::runtime`）：
  - 单个 `.jar`、解包的模组目录（含 `fabric.mod.json`）、mods 目录（扫描子目录与 `*.jar`）；
  - ZIP 读取器 `jar.rs`（存储 + deflate，无需外部 `unzip`）；
  - 嵌套 jar：`jars` 字段（缺失报错），老模组未写 `jars` 时扫描 `META-INF/jars/*.jar`，最大深度 3，无 `fabric.mod.json` 的嵌套库静默跳过；`jars` 里的路径必须相对于所在 jar/目录的根目录——绝对路径、盘符（`C:/...`）和 `..` 越界路径直接报 `InvalidNestedJarPath` 错误；
  - 同一 id 多个版本（例如 mods 目录旧版 + 别的模组嵌套 jar 里的新版）：按 Fabric「同一 id 只加载一个版本」规则挑一个——**先筛出满足其它模组 `depends` 约束且不被其它模组 `breaks` 的候选**（含 `provides` 别名），在满足的候选里挑版本最高的（能解析成版本号的按 SemVer，否则字典序；同版本优先独立 jar/目录）；没有任何候选满足约束时退回最高版本并给 warning，由依赖解析如实报 `VersionMismatch`；并给 warning 说明候选列表与选中的版本；
  - 单个坏模组只进 `errors`，不影响目录里其他模组。
- **数据与资源**：`data/<ns>/recipe/**.json` 提取为 `RecipeDecl`；`assets/`、`data/` 其余文件列清单；校验声明的 mixin 配置、accessWidener 文件与 `icon` 是否真的在包内（缺失记 warning）；`data/<ns>/tags/<registry>/<name>.json` 解析并按加载顺序跨模组合并成 `TagIndex`（默认追加，`"replace": true` 清空覆盖）。
- **资源条件可用的资源类型**：按官方文档，`fabric:load_conditions` 默认只对 recipe、advancement、loot_table、predicate、item_modifier 这 5 类资源的 JSON 根对象生效——扫描时把带条件的这 5 类记入 `PayloadSummary.conditional_resources`（CLI 打印 `conditionalResources=N`），出现在其它分类（如 `structure`）时记 warning 并写入 `unsupported_conditions`。
- **资源条件**（`fabric::conditions`，按官方 [Resource Conditions](https://docs.fabricmc.net/develop/resource-conditions) 文档）：对 JSON 根里的 `fabric:load_conditions` 数组逐条求值，9 类内置条件 `fabric:true` / `fabric:false` / `fabric:not` / `fabric:and` / `fabric:or` / `fabric:all_mods_loaded` / `fabric:any_mods_loaded` / `fabric:tags_populated` / `fabric:features_enabled` / `fabric:registry_contains`（`registry_contains` 看当前已注册的方块/物品 id，`tags_populated` 看合并后的 `TagIndex`，`*_mods_loaded` 认 `provides` 别名与 Fabric API 虚拟模块）；**未知条件（例如模组自定义条件）不加载该资源并给 warning**（与 Fabric 行为一致）；不满足条件的配方由 `register_data_only` / `run_fabric` 跳过并计入 `skipped_conditions`。
- **按侧**：`environment` 为 `client` / `server` 的模组在对应侧被过滤（`resolve_for_side`、`register_data_only`）。
- **原生注册**：`FabricEnvironment::register_data_only(side, &mut RegistryPlan)` 只注册 `DataOnly` 模组的配方，`RequiresJvm` 模组写入 `skipped_jvm`。
- **接入加载器生命周期**（`fabric::run_fabric` / CLI `--run`）：按当前 side 解析依赖图 → 拓扑序逐个模组：`DataOnly` 模组先对 `fabric:load_conditions` 求值（每个模组处理前用已注册内容刷新 `registry_contains`），通过的配方加入 `RegistryPlan`，并通过 `EventBus` 广播 `loader.pre_init` / `loader.init` / `loader.post_init`（`PhaseEvent`），最后 `ModHostBridge::apply_registry` 整体交给宿主；`RequiresJvm` 模组只加载元数据并记入 `skipped_jvm` + warning；失败模组的依赖方同样撤下。返回 `FabricRunReport`（order / loaded_data_only / skipped_jvm / failed / phases_run / events_dispatched / recipes_registered / skipped_conditions / warnings）。CLI `--run` 用内存宿主 `RecordingHost` 跑一遍并打印汇总（含 `skipped by resource conditions: N (...)` 行）。

## 后续路线（按优先级）

0. ~~Fabric API 模块虚拟模组 / 入口点类存在性 / mixin 配置与 accessWidener 解析 / Fabric 环境接入 loader 生命周期（事件总线 + 宿主桥）~~ —— 已完成。
1. **资源/数据真正进引擎**：把 `assets/`（模型、贴图、语言）与 `data/`（loot table、tags、advancement）接入 Horizon 资源与数据包加载器；目前只提取配方并列出其余文件。
2. **Fabric API 的 Rust 侧适配层**：注册表（`Registry.register`）、事件（`ServerLifecycleEvents` / `PlayerEvents`）、物品组、命令等映射到 `mod_api`。
3. **JVM 桥（执行 Java 模组代码）**：嵌入 JVM 调用 `ModInitializer.onInitialize`，提供 `net.fabricmc.loader.api.*` 桩；需要为 `net.minecraft.*` 提供 Java 兼容层（工作量最大的部分）。
4. **Mixin 字节码变换**：解析 mixin 配置并应用到目标类（依赖第 3 步的 JVM 或纯 Rust 类变换）。
5. **语言适配器**：`kotlin` / `scala` 等非 `default` 适配器的入口点识别与启动。