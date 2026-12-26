# horizon-loader —— Fabric / NeoForge 风格的 Horizon 模组加载器

分支 `horizon-loader`。`third_party/horizon` 是指向 [horizon-rust/horizon](https://github.com/horizon-rust/horizon) 的 git 子模块（固定在 `91a7618`，即本仓库 SDK 使用的版本）；
本 crate 是叠在它上面的加载器原型，**不依赖引擎即可 `cargo test`**，通过 `ModHostBridge` 对接 Horizon。

## 与 Fabric / Forge / NeoForge 的对照

| 概念 | Fabric | NeoForge / Forge | 本加载器 |
|---|---|---|---|
| 清单 | `fabric.mod.json` | `neoforge.mods.toml` / `mods.toml` | `horizon.mod.json`（schemaVersion / id / version / entrypoints / depends / recommends / breaks / mixins） |
| 入口 | `ModInitializer` | `@Mod` 类 + `IModBusEvent` | `HorizonMod` trait（`on_register` / `on_phase`）+ `entrypoints.main` |
| 依赖与顺序 | 版本范围 + 加载器排序 | `ModSorter` | `version::VersionReq`（`* = > >= < <= ^ ~`、逗号 AND）+ `graph::resolve` 拓扑排序（缺失/版本不符/循环/`breaks` 报错） |
| 事件总线 | `Event` 接口 | `IModBusEvent` / `EventBus` | `EventBus`（`priority` 大的先、同优先级按注册序、`off` 取消） |
| 注册表 | `Registry.register` | `DeferredRegister` | `RegistryPlan` 暂存 → `ModHostBridge::apply_registry` 交给宿主 |
| Mixin | `*.mixins.json` | `@Mixin` | 清单 `mixins` 字段（对应 Horizon 的 `native.mixin` 补丁） |

## 生命周期
`discover(dir)` 扫描模组目录 → `graph::resolve` 算顺序 → `loader::run` 按顺序对每个模组：
1. `on_register`（声明方块/物品/配方到暂存表）
2. 广播 `loader.pre_init` / `loader.init` / `loader.post_init` 事件并回调 `on_phase`
3. 最后 `host.apply_registry(&plan)` 一次性交给宿主

单个模组失败（入口缺失、注册重名、回调返回 `Err`）会记录到 `LoadReport::failed`，其余模组继续。

## 接入真实 Horizon 的位置（`third_party/horizon`）
| 本加载器 | Horizon 现有类型 |
|---|---|
| `manifest::Manifest` | `horizon_mod_package::Manifest`（`mods/horizon.mod` 清单已有 id/version/native/depends 字段） |
| `graph::resolve` | `horizon-mod-package/src/dependencies.rs` / `enabled.rs` 的依赖与启用检查 |
| `HorizonMod` 入口 | `horizon-mod-host/src/loading.rs` 的 `BuiltinMod { entry: fn() -> mod_api::ModEntry }` / `register_builtin` |
| `RegistryPlan` | `mod_api::Hooks::blocks/items`、`Registrar::block_capability/block_container/register_recipe_type`（见 `mod/src/*.rs`） |
| `EventBus` | `mod_api` 的 hooks（`block_entity_tick`、`use_without_item` 等就是事件分发入口） |
| `mixins` | `horizon-mod-host::patches_game` 读的 `native.mixin / bridge / state / loop` |
| 模组目录 | `horizon_mod_package::mod_list`（`mods.list` 的 enabled/disabled） |

## 已支持的能力（本轮新增）
- 版本范围支持 `||`（OR）与简写版本（`1` / `1.2` 缺位补 0）
- `discover()` 自动扫描模组目录 `data/<ns>/recipe/**.json` 作为数据包配方（`recipe/<...>` 暂存路径），加载时自动进注册表
- 失败传播：依赖了失败模组的模组会被标记为失败并跳过（`depends on failed mod '...'`）
- `ModList`（`mods.list.json`）：模组启用/禁用清单，`discover_enabled` 按清单过滤；CLI `modlist list|enable|disable` 可读写它，`check` 会跳过被禁用的模组（缺了依赖会如实报错）
- 平铺 `*.json` 清单解析失败时静默跳过（避免把 `mods.list.json` 之类当模组）
- 按侧加载：清单 `environment`（`"*"` / `"client"` / `"server"`）真正生效 —— `discover_enabled_for_side(dir, list, Side::Client|Server)`，CLI `check ... --side client|server` 会跳过不属于该侧的模组
- 注册表模板校验：`RegistryPlan::add_block/add_item` 要求 `template` 也是合法 `namespace:path` 标识符（防止写成 `oak_log` 这种没命名空间的模板）
- 命名空间归属校验：`ModContext::block` / `item` 要求 id 必须形如 `<本模组 id>:...`，越界注册直接让该模组 `on_register` 失败（同 Fabric/Forge 只能注册自己命名空间的规则）
- 虚拟模组 id `provides`（对应 Fabric `provides`）：别的模组可 `depends` 这些 id，版本按提供方模组的 `version` 算；`depends` / `recommends` / `breaks` / `loadAfter` / `loadBefore` 都认虚拟 id；两个模组提供同一个 id（或占了别人的真实 id）报 `DuplicateProvides`
- 加载顺序约束 `loadAfter` / `loadBefore`（对应 Forge `ordering.after/before`）：在依赖拓扑序之上追加排序边，未安装的目标只给 warning，互相矛盾报 `OrderConflict`（依赖本身的环仍报 `Cycle`）

- 每模组配置 `config::ConfigStore`：`<mods-dir>/config/<mod-id>.json`，`load_or_init(id, defaults)` 生成/补齐默认键（保留玩家改动、类型不符时保留玩家值）、`set`/`save` 落盘；CLI `config <mods-dir> list|show <id>|set <id> <key[.subkey]> <json>`

## Fabric 兼容层（原生加载 Fabric 模组）

细节见 [`docs/FABRIC-COMPAT.md`](../docs/FABRIC-COMPAT.md)。要点：

- 直接读取 `fabric.mod.json`（按官方规范：`schemaVersion` 只接受 `1` 且要求是第一个字段；`jars` 支持 `[{"file":...}]` 对象写法与字符串写法；`breaks` 装了报错、`conflicts` 只 warning；`contributors` / `languageAdapters` / `icon` 校验；同 id 多版本按 SemVer/字典序挑一个）、`*.jar`、解包目录与嵌套 jar（Jar-in-Jar）；ZIP 读取内置（存储 + deflate），不需要 `unzip`。
- Fabric 版本与谓词：扩展 SemVer（任意数量组件 `1.2.3.4`，右补 0 比较）+ 纯字符串版本（`alpha` 原样保留、字典序比较，谓词里按 `=`/`*` 匹配）；`~ ^ >= <= > < =`、通配符 `1.19.x`、`||`、数组 OR，以及文档里的预发布边界（`~26.1-rc.2` == `>=26.1-rc.2 <26.2-`、`^26.2` == `>=26.2 <27-`、`>26.2- <26.2`）；展开为 `VersionReq` 走统一依赖图。
- 内置虚拟模组：`minecraft` / `fabricloader` / `java` / `fabric-api`，并默认提供 `fabric-api` 的 52 个模块 id（`fabric-item-api-v1`、`fabric-lifecycle-events-v1` 等；模块版本 `99.99.99` 可用 `--fabric-api-module-version` 覆盖、`--fabric-api-modules none` 关闭）；`minecraft` 版本按 Fabric 规则归一化（`26.1-snapshot-1` → `26.1-alpha.1`、`26.1-pre1` → `26.1-beta.1`、`26.1-rc1` → `26.1-rc.1`）。
- 同一 mod id 多版本：优先挑满足其它模组 `depends` 约束且不被 `breaks` 的版本，再按版本号取最高；无满足者退回最高并 warning。
- **纯数据/资源模组**（无 entrypoints / mixins / accessWidener）→ `data-only (native)`，配方直接进 `RegistryPlan`，可以原生运行；
  **含 Java 入口点的模组** → `requires-jvm`：元数据、依赖、资源与配方都能原生加载，但 Java 字节码执行需要 JVM + `net.minecraft.*`/Fabric API 的 Java 兼容层（尚未实现）。
- 静态校验：入口点类是否存在（`missing_entrypoints`）、mixin 配置 JSON 解析（类列表/injectors/required/声明的 mixin 类 .class 是否存在）、class tweaker 完整解析（`classTweaker v1|v2`、`transitive-*`、`inject-interface`、`extend-enum`、字段/方法描述符与指令组合校验）。
- 资源条件（`fabric:load_conditions`）：9 类内置条件求值（true/false/not/and/or/all_mods_loaded/any_mods_loaded/tags_populated/features_enabled/registry_contains），不满足的配方不加载并计入 `skipped_conditions`，未知条件给 warning；扫描阶段把带条件的 5 类资源（recipe/advancement/loot_table/predicate/item_modifier）记入 `conditional_resources`，其它分类里出现条件给 warning。
- 嵌套 jar 路径必须是相对包根的相对路径，绝对路径 / 盘符 / `..` 直接报错。
- 接入加载器生命周期：`fabric::run_fabric(env, side, host, bus)`（CLI `fabric ... --run`）按拓扑序初始化纯数据模组（按资源条件筛选配方进 `RegistryPlan`、广播 `loader.pre_init/init/post_init`）、跳过并警告 `requires-jvm` 模组、最后把注册计划交给 `ModHostBridge`；报告里的 `skipped_conditions` 在汇总行与窗口里都会显示。
- CLI：`horizon-loader fabric <mods-dir-or-jar> [--side client|server] [--minecraft <ver>] [--fabric-loader <ver>] [--java <ver>] [--fabric-api <ver|none>] [--fabric-api-modules none] [--fabric-api-module-version <ver>] [--run]`。

## 版本安装（选版本 → 复制 → 注入）与图形化界面

对齐原版 Fabric Installer 的客户端安装流程，细节见 [`docs/INSTALL.md`](../docs/INSTALL.md)：

```bash
horizon-loader versions <version-dir|versions-dir|minecraft-dir>
horizon-loader install <path> --version 1.21.1 [--name <new-id>] [--loader-jar <path>] [--no-profile] [--force] [--dry-run]

# 原生窗口安装器（egui/eframe 桌面窗口，不是网页、不走浏览器）
horizon-loader gui [<path>]
```

`gui` 打开真正的桌面窗口：输入路径或点「浏览…」用内置文件夹选择窗逐级点选 → 列出可选版本（标记 `已注入加载器` /
`有 jar` / `inheritsFrom`）→ 设置新版本名、loader 版本、loader jar、是否写入启动配置/覆盖 →
「仅预览（不写入）」或「开始安装」→ 结果显示复制的文件、重命名的 jar、注入字段与警告。

- 选中的版本文件夹被复制到 `versions/<new-id>/`（jar 重命名为 `<new-id>.jar`，其余文件原样复制，原版本不动）；
- 注入 `<new-id>.json`：`id` / `inheritsFrom` / `mainClass`（`org.horizon.loader.launch.Main`）/ `libraries`（`org.horizon:horizon-loader:<ver>`）/ `arguments.jvm`（`-Dhorizon.loader.version=...`、`-DFabricMcEmu=net.minecraft.client.main.Main`）/ `horizonLoader` 元信息；
- 可选把 loader jar 放进 `libraries/org/horizon/horizon-loader/<ver>/`，并往 `launcher_profiles.json` 新增启动配置。
- 窗口顶部第二个标签页「Fabric 模组检查」：选模组目录/单个 jar → 列出每个模组的 `data-only (native)` / `requires-jvm` 判定、配方/标签/mixin/语言统计、缺入口点类与坏 JSON 等警告、加载顺序、跨模组标签合并结果；勾选「同时用内存宿主跑一遍加载器生命周期」后还会显示 `fabric::run_fabric` 的结果（初始化了哪些数据模组、跳过了哪些 JVM 模组、宿主暂存了几条配方），全程不写盘。

## 用法
```bash
# 单元测试（本机离线可跑）
cargo test --manifest-path loader/Cargo.toml --offline

# CLI 检查一个 mods 目录（打印发现结果、依赖问题与加载顺序；会读取目录里的 mods.list.json）
cargo run --manifest-path loader/Cargo.toml -- check loader/examples/mods --engine 26.3.0

# 模组清单：列出 / 禁用 / 启用（改写 <mods-dir>/mods.list.json，禁用的模组不参与 check 解析）
cargo run --manifest-path loader/Cargo.toml -- modlist loader/examples/mods list
cargo run --manifest-path loader/Cargo.toml -- modlist loader/examples/mods disable create-addon
cargo run --manifest-path loader/Cargo.toml -- modlist loader/examples/mods enable create-addon

# 每模组配置：查看/修改 <mods-dir>/config/<id>.json
cargo run --manifest-path loader/Cargo.toml -- config loader/examples/mods show create
cargo run --manifest-path loader/Cargo.toml -- config loader/examples/mods set create speed.max 32

# Fabric 兼容层：检查 Fabric 模组目录 / 单个 jar（加 --run 走一遍加载器生命周期并打印宿主注册结果）
cargo run --manifest-path loader/Cargo.toml -- fabric loader/examples/fabric-mods --side server --run

# 版本安装：列出可选版本 / 安装到新版本（Fabric Installer 风格）
cargo run --manifest-path loader/Cargo.toml -- versions <minecraft-dir>
cargo run --manifest-path loader/Cargo.toml -- install <minecraft-dir> --version 1.21.1

# 原生窗口安装器（桌面窗口）
cargo run --manifest-path loader/Cargo.toml -- gui <minecraft-dir>
```

## 现状 / 没做的
- 入口目前按 `HashMap<String, Box<dyn HorizonMod>>` 的 catalog 查找，还没有把 `.hmod` 的静态/动态库真正 dlopen 起来（这一步要写进 `horizon-mod-host`，需要完整引擎构建环境）。
- 还没有 Mixin 字节码/函数替换实现，只解析了清单里的 `mixins` 字段。
- Fabric 模组的 Java 字节码还不执行：纯数据模组可原生运行；含 Java 入口点的模组只做元数据/依赖/资源/配方加载并标记 `requires-jvm`（见 `docs/FABRIC-COMPAT.md` 的路线）。
- 版本范围支持 `||` 与简写版本，但还不支持预发布通配等完整 npm semver 语法。
