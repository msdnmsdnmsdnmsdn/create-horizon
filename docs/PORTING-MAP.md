# Create 模块 → Horizon API 对照表

> Horizon 侧依据 2026-12-25 的 `horizon-rust/horizon` 主分支文档（`docs/modding/src/`）与 `crates/horizon-mod-api` 源码。Horizon 迭代很快，动手前先 `cargo horizon-mod hooks <关键字>` 查当前 build 的真实钩子。

## 1. 基础映射

| Create（Java / NeoForge） | Horizon（Rust / `mod_api`） | 说明 |
|---|---|---|
| `Registrate` 注册方块/物品 | content mod 的 `data/<ns>/horizon/block/<id>.json`、`item/<id>.json` + `Registrar` | 代码模组里也可以用 `r.block_key(...)` / 声明构建器；方块定义走模板 + `properties`/`state_properties`/`shapes` |
| `BlockEntity` / `SmartBlockEntity` | `BlockEntityPart` + `BlockEntityPartState` | `r.block_entity_type("press").blocks(&[...]).build()` → `r.block_entity_part(&kind, Part)`；带状态用 `block_entity_part_with_state` |
| `BlockEntity.tick()` | `BlockEntityPart::block_entity_tick` | 另有 `block_entity_ticks`（客户端可见）、`block_entity_update_tag`、`on_chunk_unloaded`、`pre_remove_side_effects` |
| `Block` 行为（`use`、`neighborChanged`、`getShape`、`redstone` 等） | `BlockPart` 的钩子（`block_changed`、连接/旋转/镜像、挖掘、流体面、比较器输出…） | 形状/碰撞在方块声明里用 `shapes` / `collision_shapes` 覆盖（支持状态相关） |
| `BlockState` 朝向等状态 | 方块声明的 `state_properties` + `HorizontalDirection` 等 | 参考 `docs/modding/src/how-to/content-mods.md` |
| `IItemHandler` / `IFluidHandler` / `IEnergyStorage` | `ResourceHandler<ItemResource>` / `ITEMS`、`FLUIDS`、`ENERGY` 能力 + `Transaction` | 用 `r.block_entity_capability(&ITEMS, &kind, ...)` 或 `r.block_container*` / `block_fluids` / `block_energy` 声明 |
| `BlockEntity` 的 NBT | `BlockEntityPartState`（`AttachmentType`，随区块保存、参与事务）或 `AttachmentType` | 见 `concepts/attachments.md` |
| 自定义配方 `RecipeSerializer` / `RecipeType` | `CraftingRecipeKind` + `r.register_crafting_recipe_serializer` / `r.register_recipe_type` | 支持只读 recipe type；`crafting-recipe-kinds.md` |
| 多方块结构检查 | `mod_api::Pattern` / `CuboidPattern`（只读校验，不改世界） | 大型齿轮、锅炉、储罐这类可先用它做形状校验 |
| `BlockEntityRenderer` / `Flywheel` 实例化渲染 | `block_entity_submit`（`BlockEntitySubmitEvent`）+ 客户端 `model-drawing` / `render-pipelines` | 方块实体渲染器事件已在 API 中出现（`BlockEntityPart::block_entity_submit`） |
| `Screen` / `MenuType` / `AbstractContainerMenu` | `MenuPart` + `screens` / `menu_button` / `menu_quick_move`、`block_container`（`ModContainer`） | 15 个 Create 菜单需要逐个用 `ModContainer` 重建槽位 |
| 网络包（111 个 `*Packet*`） | 用 attachment/`BlockEntityPartState` 同步或 `mod_api` 的 payload/`sync` 标记 | 先看 API 是否已有对应 payload 钩子；不要照搬包结构 |
| Mixin（70 个） | 优先用 Part/hook；确实要改游戏内部再用 **native route** | native route 只允许 native 模组、需声明 `[native.*]` 内部项、跟 build 强绑定 |
| `assets/create/ponder` + Ponder 类 | `screens` + `model-drawing` + `living-scenes` 自行实现 Ponder 播放器 | 成本高，放最后 |
| 数据生成（`src/generated/resources`，7,189 文件） | 无需 datagen：直接产出 content mod 的 data/assets，但要做 1.21.1 → 26.4 格式升级 | `tools/stage_content.py` 负责搬运 |

## 2. Create 各内容包对照

| Create 包 | 文件 / 行 | 主要机制 | Horizon 承接方式 | 风险 |
|---|---:|---|---|---|
| `content/kinetics` | 254 / 36,359 | `KineticBlockEntity` 转速、`RotationPropagator`/`KineticNetwork` 传播、应力、齿轮/传动杆/传送带/轴承/活塞/滑轮 | **用 Horizon 内置的 `horizon:kinetic` 网络**（`r.block_capability(&KINETIC, &block, ...)` + `KineticNode::shaft/cog`，已接入传动杆/齿轮/创造马达/手摇曲柄）；内置网络不含变速箱/离合/传送带/轴承/活塞，这些用 `BlockEntityPart` + `BlockEntityPartState` + `block_entity_tick` 自建（传送带可声明 `KineticLink` 跨距离连接） | 内置网络是单格节点，大齿轮 2×2、传送带/轴承/活塞需自写；速度同步到客户端和旋转渲染要自己做；单格方块实体数量大，性能要早测 |
| `content/processing` | 33 / 5,368 | 压印、搅拌、研磨、锯切、辊压、清洗/烟熏/缠魂 | 方块实体 + `ITEMS`/`FLUIDS` 能力 + 自定义 recipe type/serializer | 配方格式升级；多方块判定用 `Pattern` |
| `content/logistics` | 219 / 30,028 | 漏斗、滑槽、传送带运输、包裹、请求器 | `ITEMS` 能力 + `Transaction`（Horizon 对漏斗/发射器的传输有事务语义）+ 自写调度 | 包裹/请求器是大工程，可后置 |
| `content/contraptions` | 185 / 26,597 | 活塞/轴承/滑轮/升降机/装配台把方块+方块实体整体移动成实体 | **无现成 API**：需上游 `mod API:`（移动结构）或 native route；渲染、碰撞、骑乘、交互、存档都要支持 | 最高，见 `HORIZON-GAPS.md` |
| `content/trains` | 164 / 30,123 | 轨道几何、转向架、列车实体、时刻表、信号 | 建立在 contraption 之上；轨道/信号可先用 `BlockPart` + 实体钩子 | 与 P4 强绑定 |
| `content/redstone` | 113 / 11,510 | 红石链接、可调中继、观察者、无线红石 | `BlockPart` 红石钩子 + `BlockEntityPart` + attachments 存频率 | 低-中 |
| `content/decoration` | 66 / 7,280 | 装饰方块、窗、门、梯 | content mod 模板 + `state_properties`/`shapes` | 多为数据活 |
| `content/equipment` | 141 / 17,361 | 扳手、护目镜、工具箱、蓝图、物品行为 | `ItemPart`；客户端 `ClientHost` 输入/渲染；蓝图=结构数据 | 中 |
| `content/fluids` | 76 / 11,551 | 流体、管道、泵、储罐、蒸汽 | `FLUIDS` 能力 + `block_fluids` / `ModFluidTanks` + 流体 Part | 中 |
| `content/schematics` | 45 / 6,966 | 蓝图投影、放置、预览 | 结构文件 + 客户端叠加渲染 | 中-高 |
| `foundation` | 323 / 31,504 | 基类、GUI、网络、渲染、数据生成 | 大部分由 `mod_api` 替代，不必逐个复刻；只重写真正用到的模式 | — |
| `api` | 88 / 5,778 | 对外扩展接口（behaviour、contraption、stress、packager） | 本项目不需要对外 API；内部模块按需抽象 | 可砍 |
| `compat` | 114 / 10,222 | JEI、Sodium、ComputerCraft 等 | 基本直接砍掉（Horizon 自带配方查看器） | 直接砍 |

## 3. 按阶段推荐先读的 Horizon 文档

| 要做的事 | 先读 |
|---|---|
| 摸清钩子/Part/Host | `docs/modding/src/start/writing-hooks.md`、`concepts/hooks-and-the-host.md`、`concepts/parts.md`、`concepts/parts/block-entity-types.md` |
| 机器存物品/流体/能量 | `concepts/capabilities.md`、`concepts/capabilities/`、`concepts/transactions.md` |
| 多方块（锅炉、储罐、大齿轮） | `how-to/multiblocks.md`（`Pattern` / `CuboidPattern`） |
| 自定义配方 | `crafting-recipe-kinds.md`、`how-to/items/recipe-book-categories.md` |
| 渲染、界面、按键 | `how-to/client/`（`model-drawing.md`、`screens.md`、`hud-drawing.md`、`living-scenes.md`、`render-pipelines.md`、`input.md`、`networking.md`） |
| 存档与同步 | `concepts/attachments.md`、`concepts/parts/block-entity-types.md` |
| 实在没有的钩子 | `concepts/native-route.md`（native 专属，慎用） |

## 4. 移植时的命名/结构建议

- Rust 侧 crate 保持单一（`mod/`），内部按 `kinetic` / `stress` / `processing` / `logistics` / `contraptions` / `ponder` 分模块；注册全部集中在 `Hooks::register`。
- 方块/物品的 id 保持 `create:<name>`：content 声明里列出 `namespaces = ["create"]`，这样配方、标签、贴图路径不用改名。
- 先在 content mod 把方块放出来，再在 Rust 侧给同名方块挂 `BlockPart`/`BlockEntityPart`；不要在 Rust 侧重复造方块声明。
- 配方数据不手写：写一次性转换脚本把 1.21.1 的 `recipe/*.json` 转成 26.4 格式（物品组件、结果格式变了）。