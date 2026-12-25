# Horizon 侧缺口与要提的上游请求

> 核对时间：2026-12-25，基于 `horizon-rust/horizon` 主分支文档与 ROADMAP。
> 提 issue 的格式（Horizon 要求）：在 <https://github.com/horizon-rust/horizon/issues/new> 开新 issue，标题以 `mod API:` 开头，说清楚「模组需要做什么」。提完把编号补回本文件。

## 一、会卡住阶段的缺口

### G1. 移动结构 / Contraption（卡 P4、P5 列车）
- **需要什么**：把一片方块连同方块实体从世界取出、作为一个可移动结构（实体或子世界）存在，带：
  - 结构内方块与方块实体的渲染（含方块实体渲染器、光照）；
  - 结构内方块与外部世界的碰撞、推动实体/生物（玩家站在上面被带着走）；
  - 玩家在结构内的交互（开箱子、放方块、使用工具）；
  - 结构的保存/读档与联机同步；
  - 结构内方块实体的数据（箱子物品、转速等）随结构移动不丢。
- **Horizon 现状**：`mod_api` 面向世界内固定坐标的方块/方块实体；路线图把「Pistons push players and mobs」列为待办，「Create-style physics as a native mod」是 roadmap 条目（issue #805 的答复提到会以 native mod 形式出现，关联 #6302、#5313、#5556），但**没有给模组的移动结构 API**；官方「带代码的模组」章节也说机器/代码模组路径尚未开始（跟踪 #1854）。
- **可提 issue 标题**：`mod API: moving structures (blocks + block entities as a movable entity/sub-level) for contraptions`
- **临时绕法**：native route 直接接活塞/移动方块内部实现（只做 1×1 活塞推出与带回），但每次 Horizon 更新都要跟，且发布需过安全审查。

### G2. 活塞推动实体（P4 前置）
- 路线图已列：活塞/史莱姆方块推动玩家、生物、物品。需要等它落地，否则机械活塞推不动站在上面的玩家。

### G3. 方块实体的自定义动画渲染性能（P1.5/P6）
- `BlockEntityPart::block_entity_submit` 可以画方块实体；`model-drawing`、`render-pipelines` 可做自定义绘制。
- 但 Create 的传送带/齿轮是**成百上千个**同时动的方块实体，Flywheel 式实例化批处理是否能做到，文档里没看到面向模组的批处理/实例化接口。建议先实测，再决定是否提 `mod API: batched/instanced block entity rendering`。

### G4. 方块状态相关的自定义碰撞/轮廓在代码模组侧
- content 声明已支持 `shapes` / `collision_shapes`（含按状态表），静态异形方块（齿轮、大齿轮、管道）够用。
- 但旋转中的传动件/动态改变形状的方块（如活塞伸缩、伸缩杆、可变长度连杆）仍需运行时改形状的能力——需确认 `BlockPart` 是否提供或提 issue。

### G5. 数据格式：1.21.1 → 26.4 升级
- Create 的 `src/generated/resources` 有 7,189 个文件，配方/战利品表都是 1.21.1 格式。Horizon 支持 26.2→26.3 升级（#3369），但更老版本要自己转。
- 这是**工作项不是 API 缺口**；需要写转换脚本（P0 产出），并拿一个小样本先在 Horizon 里跑通日志。

### G6. Ponder 3D 分镜播放器
- Horizon 有 `screens`、`model-drawing`、`living-scenes`，可做「界面里画模型 + 状态变化 + 文本」；Ponder 的分镜时间轴、局部世界模拟、物品/方块交互演示都要自己实现，没有现成播放器。
- 可以不提 issue（自己写），或提 `mod API: embedded scene renderer for in-game documentation (Ponder-style)` 看上游有无计划。

## 二、已经具备、不用担心的能力（别重复造轮子）

| 需求 | Horizon 已有 |
|---|---|
| 方块/物品声明与模板 | content mod（`horizon/block`、`horizon/item`、`shapes`、`state_properties`、tags、recipes、loot_table、structures） |
| 转速/应力网络（Create 动力核心） | **已内置**：`horizon:kinetic` 能力（`KINETIC`、`KineticNode`/`KineticKind::{Shaft,Cog}`、`KineticHandler`、`FixedKineticHandler`、`kinetic_graph_at`/`kinetic_info_at`、`advance_angle`）。齿轮啮合反向 + speed_factor 缩放、应力容量/消耗汇总、过载/冲突停转都在引擎里；`block_capability(&KINETIC, &block, ...)` 即可接入。文档写明不含变速箱/离合（自行建模）、不含 contraption、不替模组同步速度到客户端 |
| 方块与方块实体行为 | `BlockPart`、`BlockEntityPart`、`BlockEntityPartState`、`block_entity_tick`、`block_changed` |
| 物品/流体/能量存储与传输 | `ITEMS`/`FLUIDS`/`ENERGY` 能力、`ResourceHandler<ItemResource>`、`block_container`、`block_fluids`、`block_energy`、`Transaction` |
| 自定义配方类型 | `register_recipe_type`、`register_crafting_recipe_serializer`、`CraftingRecipeKind` |
| 多方块检测 | `Pattern`、`CuboidPattern` |
| 菜单/界面/输入 | `MenuPart`、`ModContainer`、`screens`、`input`、`hud-drawing` |
| 渲染 | `block_entity_submit`、`model-drawing`、`render-pipelines`、`connected-textures`、`particles` |
| 存档/同步 | `AttachmentType`、`BlockEntityPartState`、`living-scenes`（数据同步到客户端） |
| 服务端/联机 | 服务端钩子、服务器构建、联机模组一致性检查 |
| 测试/自动化 | `horizon-ctl`、Horizon MCP（可脚本化进游戏） |

## 三、给上游 issue 的模板（可直接粘贴）

```markdown
### mod API: <一句话需求>

**模组**：Create（机械动力）移植 / create-horizon
**要做什么**：<例如：把 3×3×2 的方块与方块实体整体提起、平移 1 格并放下，结构内箱子保留物品，玩家站上去被带着走>
**现在卡在哪**：`mod_api` 的 Part/hook 都是世界固定坐标；`block_entity_tick` 不能把方块移出区块；渲染/碰撞/交互/存档都没有对应事件。
**我希望的 API 形状**：<列出需要的 hook / 能力 / 数据结构，越具体越好>
**可接受的替代方案**：native route / 只支持 N×N 小结构 / 先不给渲染也行
```
## 四、写代码时实测到的 API 细节（2026-12-25，基于当前 Nightly SDK）

- `Host::recipe_ingredient(json: &str)`：只认物品 id 字符串、字符串数组、`#tag` 文本；**不认** Create 配方里的 `{"item": "..."}` / `{"tag": "..."}` 对象，要先转成文本再传。返回 `Ingredient { items: HashSet<String>, ... }`，tag 已展开成物品 id 集合。
- `Host::recipe_result(json: &str)`：认单个结果的 `{"id": "...", "count": n}` 或纯字符串；**会忽略 `chance` 字段**（Create 研磨配方的概率产物要自己读原 JSON 的 `chance` 并掷骰）。
- `KeysHost::item_key_id` 带 `#[access(Metadata)]`，不在 `&dyn Host` 上暴露（调用会报 no method）；需要物品 id 时用 `Identifier::parse` + `Host::item_key` 反查。
- `BlockEntityPartState::Data` 必须实现 `mod_api::Wire`：自定义结构体要 `#[derive(mod_api::Wire)]`。
- 方块右键：`BlockPart::use_without_item(host, &mut UseWithoutItemEvent)` / `use_item_on(host, &mut UseItemOnEvent)`，返回 `Option<InteractionResult>`；`event.click: &BlockClick` 里有 `pos: [i32; 3]`、`dimension`、`hand`、`stack`、`player` 等。
- `r.block_capability(&KINETIC, &block, |host, side, state, be: Option<BlockEntityRef>| ...)` 的回调每次查询都会执行，可以在这里读 `BlockEntityPartState` 做动态节点（手摇曲柄就这样实现）。

## 五、P3 滑槽踩到的 API 细节（2026-12-26）

- `BlockPart` 没有默认实现（只有 `block_subscribed` 等必需项），空实现必须写 `#[mod_api::horizon_part] impl BlockPart for X {}`，否则报 `E0046 missing block_subscribed`。
- 读世界方块状态：`LevelRef::block_state(&dyn Host, pos) -> Option<BlockState>`（不是 `host.level_block_state`，那是 `#[access(WorldOnly)]` 内部方法）。
- 判断空气：`host.block_states().is_air(state) -> Option<bool>`（`HostBlockStates` trait 必须在作用域内）。
- 弹出掉落物：`LevelRef::pop_resource(&mut dyn ServerHost, pos, ItemStack) -> Result<Option<EntityRef>, StackWriteError>`。

## 六、2026-12-26 复查：之前以为缺的 API 其实有（已用上）

- **红石信号**：`LevelRef::best_neighbor_signal(host, pos) -> Option<i32>` / `has_neighbor_signal(host, pos) -> bool` / `signal(host, pos, dir)`（`host/levels.rs`，都是 `#[access(WorldOnly)]`，经生成的方法调用）。已用于离合器通电断开、滑槽/漏斗红石锁。
- **跨容器物品搬运**：`level.capability(host, &ITEMS, pos, side)` 取方块实体的物品处理器（`Capability<dyn ResourceHandler<ItemResource>>`，按漏斗规则看各面）；`host.transaction(|host, tx| ...)` + `ResourceHandler::extract/insert/insert_any/size/resource/amount` + `move_resources(host, &from, &to, filter, max, tx)` 事务式搬运。注意：**方块实体在自己 tick 期间没有 capability**，要操作自己的槽只能在 tick 事件给的 `event.entity.items` 上改，另一端才走 capability。已用于滑槽送下方容器、漏斗上吸下送。
- **流体**：`FLUIDS` 能力 + `fluid_util`（`interact_with_handler` 等）存在，流体配方/储罐理论上可做，只是还没排期。
- 依然缺/难：contraption（移动多方块结构）、列车实体、菜单 GUI（`menu`）、客户端同步的转速/角度渲染（要自己 sync 附件 + `block_entity_submit`）、自定义方块形状/多格碰撞、Ponder。
