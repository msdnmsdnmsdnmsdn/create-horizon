# 移植路线：Create → Horizon（完整机械动力）

> 基准：Create `mc1.21.1/dev` @ `c09e7a3`（2026-12-18）；Horizon 26.4.1 / `mod_api` 0.2（2026-12-25 文档快照）。
> 原则：**先让一个垂直切片在游戏里转起来**，再按依赖顺序铺开；每阶段都必须有「在 Horizon 里能验收」的标准。

## 总览

| 阶段 | 目标 | Create 主要参照 | 规模（文件/行） | 难度 | 依赖 |
|---|---|---|---:|---|---|
| **P0** | 内容搬运：方块/物品/贴图/配方以 content mod 进游戏 | `AllBlocks` `AllItems` `src/generated/resources` `assets/create` | 188 方块 / 60 物品 / 7,189 数据文件 | 中（格式升级是苦力活） | 无 |
| **P1** | 动力核心：转速/应力/网络传播 | `content/kinetics` 根部（KineticBlockEntity、RotationPropagator） | ~254 文件 / 3.6 万行 | 高 | P0 的方块声明 |
| **P2** | 旋转传动与加工机 | `content/kinetics` 传动件 + `content/processing` | ~290 文件 | 高 | P1 |
| **P3** | 物流：传送带、漏斗、滑槽、仓储 | `content/logistics` | 219 文件 / 3.0 万行 | 高 | P1/P2、物品/流体能力 |
| **P4** | **动态结构（Contraption）**：活塞、轴承、滑轮、升降机 | `content/contraptions` | 185 文件 / 2.7 万行 | 极高，且缺上游 API | P1/P2，见 `docs/HORIZON-GAPS.md` |
| **P5** | 列车、红石、装备与蓝图 | `content/trains` `content/redstone` `content/equipment` `content/schematics` | ~480 文件 / 6.6 万行 | 极高 | P1–P4 |
| **P6** | Ponder 图解、工具提示、配方查看接入 | 63 个 ponder 类 + 178 个场景 + `foundation/gui` | — | 高 | 各机制基本稳定后 |
| **P7** | 联机同步、性能、发布到 Horizon registry | `foundation/networking`、122 个渲染器 | — | 中 | P1–P6 |

> 估算仅作量级参考：Create 是 27.5 万行 Java、114 种方块实体、70 个 Mixin 的体量。单人业余时间做「完整机械动力」是年级工程；多人协作或分叉成「Create-like」子集更现实。

---

## P0 · 内容搬运（content mod）

**做什么**
1. 用 `tools/stage_content.py` 把 `assets/create`（1,307 贴图、841 模型、方块状态、语言、音效）和 `src/generated/resources/data/create`（7,189 文件：`recipe` `loot_table` `tags` `advancement` `worldgen` 等）搬进 `content-draft/`。
2. **数据格式升级 1.21.1 → 26.4**：配方/战利品表/标签/进度等逐个过 Horizon 的加载校验（看游戏日志逐条修）。参考 `horizon-port-pack` 处理 26.2→26.3 的思路。
3. **方块/物品声明**：content mod 的方块不是 Java 注册，而是 `data/create/horizon/block/<id>.json`，每个方块选一个原版模板（`template`）+ 覆盖属性。用 `stage_content.py` 生成的 `BLOCK-TEMPLATE-TODO.csv` 逐行填（如 `andesite_casing` → 模板 `minecraft:iron_block`，`gearbox` → 需 `state_properties` + `shapes`）。
4. 物品走 `data/create/horizon/item/<id>.json`；模型/贴图沿用资源包格式。

**验收**
- `cargo horizon-mod check target/horizon-mod/create_horizon.hmod` 通过；Horizon 里 188 个方块都能 `/give`/放置、不掉红字日志；
- 原版工作台能合成的 Create 配方可合成（机械加工配方留到 P2）。

**风险**
- Create 的模型大量使用非原版模型类型/`partial_models`、Flywheel 专用模型；这些在 content mod 里只会退化成普通方块，P6 再补。
- 装饰类/多状态方块（窗、门、梯、梯子类）需要手写 `state_properties`；建议先做「方块能放下」的最小集。

---

## P1 · 动力核心（第一个能转的垂直切片）

**进度（2026-12-25）**
- ✅ 核心算法单测在 `core/`：`KinematicGraph::propagate`（BFS 转速传播、环/多源冲突停转、应力容量/过载停转）与 `StressBalance`，13 个单测通过；**仅作参考实现**。
- ✅ **接入 Horizon 内置 `horizon:kinetic` 网络**（`mod/src/kinetic.rs`）：代码声明 7 个方块（`create:shaft`、`create:cogwheel`、`create:large_cogwheel`、`create:creative_motor`、`create:hand_crank`、`create:mechanical_press`、`create:millstone`，模板 `minecraft:oak_log` 带 `axis`），用 `r.block_capability(&KINETIC, ...)` + `FixedKineticHandler` 回答 `KineticNode::{shaft,cog}`；创造马达 64 RPM/无限应力，大齿轮 factor 2，压印机/研磨机各消耗 8 SU/RPM。配套 blockstate/model/物品模型/掉落表/语言文件已放 `mod/assets`、`mod/data`，CI 的 `check`/`build` 一并验证。
- ✅ **手摇曲柄右键驱动**（`mod/src/crank.rs`）：`HandCrankPart`（`BlockPart::use_without_item` 空手右键 → 附件 `create_horizon:crank_spin` 置 60 tick，`block_entity_tick` 每 tick 递减）；`kinetic.rs` 的节点回调读该状态：`spin_ticks > 0` 时 `generating(32, 8)`，否则退化成普通传动杆。
- ⬜ 待做：大齿轮 2×2 形状；转速同步到客户端 + 旋转模型渲染；护目镜 HUD 读数；变速箱/离合/变速齿轮（自定义 `KineticHandler`）。

> 备注：上游 `kinetic` 模块文档明确不含变速箱/离合（自行用自定义 `KineticHandler` 建模）、不含 contraption、不替模组把速度同步到客户端。

**做什么**（建议只做：传动杆 `shaft`、小齿轮 `cogwheel`、大齿轮 `large_cogwheel`、手摇曲柄 `hand_crank`、创造马达）
1. ~~用 `BlockEntityPart` + `BlockEntityPartState` 建 `KineticBlockEntity` 等价物~~ → 改用内置 `horizon:kinetic` 能力（节点只随 `axis` 变，`FixedKineticHandler` 足够）。
2. ~~`block_entity_tick` 里做 RotationPropagator~~ → 引擎负责传播/冲突/应力；模组只声明节点。
3. `BlockPart` 监听 `block_changed` / 放置移除：内置网络每次查询都会重新走连通分量，无需手动失效；但「手摇曲柄短时驱动」「渲染角度」需要 Part 状态（`BlockEntityPartState`）。
4. 视觉先不做旋转动画（P1 验收只看数值，可用命令/日志/工具提示读转速与应力）。
5. 客户端 HUD/工程师护目镜读数留到 P1.5。

**验收**
- 手摇曲柄 → 齿轮 → 传动杆链能按 1:2/2:1 比例算出正确 RPM；加应力负载后总应力超限会停转；拆掉中间方块后网络正确重算，无残留状态。

**Horizon 落点**：`horizon:kinetic`（`KINETIC`、`KineticNode`、`KineticHandler`、`kinetic_info_at`、`advance_angle`）、`BlockEntityPart`、`block_entity_tick`、`BlockPart::block_changed`、`BlockEntityPartState`。

---

## P2 · 旋转传动与加工机

**进度（2026-12-25）**
- ✅ 第一台加工机 **机械压印机**（`mod/src/processing.rs`）：`block_container` 2 槽容器（槽 0 输入铁锭、槽 1 输出铁板，漏斗可进出）；`MechanicalPressPart`（`BlockPart` + `BlockEntityPart` + `BlockEntityPartState<u32>` 进度存档）；`block_entity_tick` 用 `kinetic_speed_at` 判断是否有转速，有动力且槽位满足时 100 tick 消耗 1 铁锭产出 1 铁板（`create:iron_sheet` 在 `Hooks::items` 声明，模型/语言文件已加）。
- ✅ 配方数据驱动：注册自定义配方类型 `create:pressing` + 原始 JSON 序列化器，配方在 `mod/data/create/recipe/pressing/*.json`（铁锭→铁板、金锭→金板，产物 `create:iron_sheet` / `create:golden_sheet`）；tick 里用 `host.recipes_of_type("create:pressing")` 读当前生效配方（支持数据包覆盖/`/reload`），再用 `host.recipe_ingredient` / `host.recipe_result` 解析，输入支持 `{"item": ...}` 与 `{"tag": ...}`（tag 展开匹配），输出支持 `{"id": ..., "count": n}`。
- ✅ 第二台加工机 **研磨机**（`mod/src/milling.rs` + `kinetic.rs` 里 `create:millstone` 消耗 8 SU/RPM）：同样的 2 槽容器 + `MillstonePart`（附件 `create_horizon:mill_progress` 存 `{progress, cycles}`，随区块存档）；注册 `create:milling` 配方类型 + 原始序列化器，`data/create/recipe/milling/{wheat,bone,coal,andesite,gravel}.json` 照抄 Create 原版（含 `processing_time` 与 `chance` 额外产物）；tick 按 `processing_time` 计时，`chance < 1` 的结果用 `坐标 ^ cycles` 做 xorshift32 确定性掷骰；产物 `create:wheat_flour` 已在 `Hooks::items` 声明。
- ✅ 配方扩容：整包照抄 Create 生成的 **全部 47 条 `create:milling` 配方**（`data/create/recipe/milling/`，全部单输入，含 `#minecraft:wool` 这类 tag 输入与 `chance` 额外产物）；压印机补 `create:copper_sheet`（铜锭→铜板，物品已声明）。
- ✅ 第三台加工机 **机械搅拌器 + 工作盆**（`mod/src/mixing.rs` + `kinetic.rs` 的 `create:mechanical_mixer` / `create:basin`）：工作盆 18 槽容器（0..9 输入、9..18 输出），`BasinPart` 附件 `create_horizon:basin_progress` 存 `{progress, cycles}`；tick 读上方方块状态：是机械搅拌器且在转（`kinetic_speed_at > 0`）时，用 `host.recipes_of_type("create:mixing")` 匹配多成分配方（支持 `#tag` 与 `count`，流体成分的配方跳过），`processing_time` 缺省 100，`chance` 结果掷骰；`data/create/recipe/mixing/andesite_alloy.json`（安山岩 + 铁粒 → 安山合金）。搅拌器是消耗 8 SU/RPM 的节点，产能不能单独存在（必须放工作盆正上方）。
- ✅ 物流第二件 **滑槽 `create:chute`**（`mod/src/chute.rs`）：单槽容器（`block_container`），`ChutePart` 每 tick 检查槽内物品与下方一格方块状态（`level.block_state` + `block_states().is_air`），下方是空气就 `level.pop_resource` 掉出物品并清槽；合成配方（铁板-铁锭-铁板 → 4 个，`c:plates/iron` 换成 `create:iron_sheet`）。
- ✅ 第四台加工机 **机械钻头 `create:mechanical_drill`**（`mod/src/drill.rs` + `kinetic.rs`）：模板 `minecraft:carved_pumpkin`（只有 `facing` 属性），按朝向折算轴向挂 `shaft(axis).consuming(8)`；`DrillPart` 附件 `create_horizon:drill_progress` 存进度，有转速时每 20 tick `level.destroy_block(正前方, drop=true)` 掉落；新增物品 `create:andesite_casing` 与配方（原版物品应用改成无序合成：去树皮橡木原木 + 安山合金）。
- ✅ 第五台加工机 **机械锯 `create:mechanical_saw`**（`mod/src/saw.rs` + `kinetic.rs`）：模板 `carved_pumpkin` + `facing`，挂 `shaft(axis).consuming(8)`；有转速时用 `level.entities_in` 取正前方一格 AABB 内实体，逐个 `entity.hurt("minecraft:generic", 2.0)`；原版配方（铁板 + 安山机壳 + 铁锭，`c:plates/iron` 换成 `create:iron_sheet`）。
- ✅ 机械锯切割物品（`create:cutting`）：`saw.rs` 升级为带进度状态（`BlockEntityPartState`，附件 `create_horizon:saw_progress` 存 `{progress}`）；有转速时看 `facing` 正前方一格的 `ITEMS` 能力（置物台/工作盆等容器），找到第一条 `create:cutting` 配方能匹配的槽位，按 `processing_time` 计进度，到点在同一个 `host.transaction` 里 `extract` 1 个输入 + 把结果 `insert_any` 塞回同一容器；注册 `create:cutting` 配方类型 + 原始序列化器，导入原版 2 条配方（安山合金 → 6 传动杆、竹木板 → 竹马赛克）；另外原版 `minecraft:stonecutting`（切石机）配方也能在锯上切（Create 的 `allowStonecuttingOnSaw` 默认开启，固定 50 tick）。简化点：不做原木去树皮（配方量很大）、不处理概率产物、容器放不下时产物丢失。
- ✅ P1 传动件 **离合器 `create:clutch`**（`mod/src/clutch.rs` + `kinetic.rs`）：模板 `oak_log`（`axis`），附件 `create_horizon:clutch_engaged` 存接合状态，空手右键切换；`horizon:kinetic` 回调按状态返回 `shaft(axis)` 或 `None`（断开即不加入网络，把两端网络切断）；原版红石控制改成手点，配方照抄原版（安山机壳 + 传动杆 + 红石粉，`c:dusts/redstone` 换成 `minecraft:redstone`）。
- ✅ 物流第三件 **安山漏斗 `create:andesite_funnel`**（`mod/src/funnel.rs`，id 已对齐原版 1.21 的 `andesite_funnel`）：单槽容器 + 红石停用；`level.capability(&ITEMS)` + `host.transaction` 实现「从上方容器 `extract` 抽进槽、往下方容器 `insert_any` 送出、下方是空气则 `pop_resource`」；配方改为原版（2 安山合金 + 2 干海带 → 2 个）。
- ✅ 物流 **黄铜漏斗 `create:brass_funnel`**（`funnel.rs` 共用 `FunnelPart`）：2 槽容器 —— 槽 0 缓存、槽 1 **过滤样板**；过滤槽非空时只抽/只送同一物品 id 的东西；配方为简化版（安山漏斗 + 金板 → 1 个，原版需要黄铜锭 + 电子管，黄铜/锌/电子管链还没搬）。
- ✅ 滑槽升级：下方是容器时用 `ITEMS` 能力 `insert_any` 送进去；红石信号锁住。
- ✅ 离合器升级：红石信号（`best_neighbor_signal`）通电即断开，默认接合（贴原版语义），保留空手右键手动切换。
- ✅ 产能方块 **水车 `create:water_wheel`**（`kinetic.rs` 动态能力回调）：模板 `oak_log`（`axis`），水平四向任一格贴着水/岩浆 → `generating(8 RPM, 32 SU)`，否则退化为不产能的传动杆；配方照抄原版（8 木板 + 传动杆，`minecraft:planks` 保留原版 tag）。
- ✅ 传动件 **鼓风机 `create:encased_fan`**（`mod/src/fan.rs` + `kinetic.rs`）：模板 `carved_pumpkin`（`facing` 水平四向），按朝向挂 `shaft(axis).consuming(8)`；`FanPart` 有转速时取正前方 3 格包围盒 `level.entities_in`，对框内每个实体 `entity.push` 沿 `facing` 加推力（`0.10 + |rpm|/64 × 0.08` 格/tick）；新增物品 `create:propeller`（模板铁锭）及原版配方（4 铁板 + 安山合金；鼓风机 = 传动杆 + 安山机壳 + 螺旋桨，`c:plates/iron` 换成 `create:iron_sheet`）。简化点：不做空气流传播、吹炼/烟熏/幽匿配方。
- ✅ 鼓风机 **批量洗涤**（`create:splashing`）：`fan.rs` 若发现 facing 正前方 1..=3 格中心线里任意一格是水（`minecraft:water`/`flowing_water`），就对气流框内每个掉落物实体（`host.item_entity` 拿到 `ItemEntityRef`）结算一条 `create:splashing` 配方：消耗 1 个输入，逐条结果用 `LevelRef::with_random` 的 `RandomSource::next_double` 掷 `chance`（缺省 1.0），命中的产物 `LevelRef::spawn_item` 掉在原地；注册 `create:splashing` 配方类型 + 原始序列化器，导入原版 6 条（`gravel`/`sand`/`red_sand`/`soul_sand`/`ice`/`magma_block`）。简化点：不处理岩浆/火/灵魂火对应的吹炼/烟熏/幽匿配方，不要求物料穿过水而是气流线路上有水即生效。
- ✅ 鼓风机 **批量处理扩展**：`fan.rs` 的催化剂扫描扩成四种——水 → `create:splashing`（已有）、灵魂火/灵魂营火 → `create:haunting`（注册 `create:haunting` 配方类型 + 原始序列化器，导入 Create 原版 19 条，跳过需要 `create:peculiar_bell` 的 `haunted_bell`，`blackstone`/`lapis_recycling` 的 `c:` tag 简化为具体原版物品）、岩浆 → 原版 `minecraft:blasting`、火/营火 → 原版 `minecraft:smoking`（后两者直接用 `Host::recipes_of_type` 返回的 `Recipe` 类型化 `ingredients`/`results` 字段，无需导入数据）。简化点：不检查物料是否真的穿过催化剂，只要求气流路径（正前方 1..=3 格中心线）上有催化剂。
- ✅ 第六台加工机 **粉碎轮 `create:crushing_wheel`**（`mod/src/crushing.rs` + `kinetic.rs`）：模板 `oak_log`（`axis`），挂 `shaft(axis).consuming(8)`；`CrushingWheelPart` 有转速时取 `axis` 两侧邻格各 1 格 AABB，`level.entities_in` 找掉落物实体，用 `fan::find_create_results_recipe`（已提升为 `pub(crate)`）匹配 `create:crushing` 配方（ingredients + results + chance 同 splashing schema），消耗 1 个输入并按 `chance` 用 `level.with_random` 掷产物 `level.spawn_item`；注册 `create:crushing` 配方类型 + 原始序列化器；导入原版 40 条配方（矿石/深层矿/粗矿/粗矿块/砾石/羊毛/紫水晶/下界石英矿/金锭马铠等，依赖新增物品 `crushed_raw_iron/gold/copper/zinc` 与 `experience_nugget`）。简化点：不要求两只轮对转、忽略 `processing_time`（每 tick 即时处理 1 个）。简化合成配方（4 安山合金 + 2 传动杆 + 安山机壳 → 2 个）。
- ✅ 农机两件 **机械犁 `create:mechanical_plough` / 机械收割机 `create:mechanical_harvester`**（`mod/src/plough.rs` + `kinetic.rs`）：模板 `carved_pumpkin`（facing），各挂 `shaft(axis).consuming(8)`；各自带进度附件（`create_horizon:plough_progress` / `create_horizon:harvester_progress` 存 `{progress}`），有转速时每 20 tick 对 `facing` 正前方「左/中/右」三列执行一次：犁破坏全部非空气方块（`destroy_block(drop=true)`），收割机只破坏在作物表（小麦/胡萝卜/马铃薯/甜菜根/下界疣/瓜茎/甜浆果/火把花/瓶子草/可可豆）里的方块。简化点：不做犁地、不判断成熟、不处理「三格都站满」的原版扩散规则。合成配方照原版（`c:plates/iron` 换成 `create:iron_sheet`）。
- ✅ **大水车 `create:large_water_wheel`**（`kinetic.rs`）：单格简化版，模板 `oak_log`（axis），贴水/岩浆生成 4 RPM / 512 SU，否则退化为传动杆；配方照原版（7 木板 + 水车）。
- ✅ 物品扩容（`mod/src/lib.rs` 的 `Hooks::items`，原版模板占位）：`create:crushed_raw_iron/gold/copper/zinc`、`create:experience_nugget`、`create:raw_zinc`、`create:zinc_ingot`、`create:zinc_nugget`、`create:brass_ingot`、`create:brass_nugget`、`create:brass_sheet`（共 11 个，累计 19 个物品）；配套 `items/` + `models/item/` + 中英文 lang。
- ✅ 配方扩容：`create:crushing` 40 条；`create:splashing` 增加 4 条（`crushed_raw_iron/gold/zinc` 洗成粒、羊毛洗白）；`create:pressing` 增加黄铜锭→黄铜板；`create:mixing` 增加 铜锭+锌锭→2 黄铜锭、安山岩+锌粒→安山合金（`c:` tag 简化成具体物品）。
- ✅ 物品 **铜机壳 `create:copper_casing`**（模板铜锭）：无序合成 去树皮橡木原木 + 铜板 → 1 个（原版是 item_application 右键覆层，这里沿用安山机壳的简化做法）；贴图/模型/语言已配。
- ✅ 传动件 **动力弹射器 `create:weighted_ejector`**（`mod/src/ejector.rs` + `kinetic.rs`）：模板 `carved_pumpkin`（`facing`），挂 `shaft(axis).consuming(8)`；单槽容器（`block_container`，六面可存取），`EjectorPart` 有转速且槽非空时用 `level.spawn_item_with_motion` 把整叠物品沿 `facing` 前方半格抛出（水平 `0.55 + |rpm|/64 × 0.25`、向上 `0.45`，拾取延迟 10 tick），抛出后清槽；配方照抄原版（金板 + 置物台 + 小齿轮，`c:plates/gold` 换成 `create:golden_sheet`）。简化点：不按重量/目标容器调整力度。
- ✅ 物流第四件 **安山隧道 `create:andesite_tunnel`**（`mod/src/tunnel.rs`，模板 `carved_pumpkin` + `facing`）：不接动力、不带槽；每 tick `facing` 前方是输出端、背后是输入端，用 `level.capability(&ITEMS)` 取两端容器后在 `host.transaction` 里 `mod_api::move_resources(..., 8, tx)` 最多搬 8 个物品；红石通电反向（前 → 后）；配方照抄原版（2 安山合金 + 2 干海带 → 2 个，原版就是原版物品，无替换）。简化点：无过滤槽（黄铜隧道）。
- ✅ 生存合成链：照抄 Create 原版 `minecraft:crafting_shaped` / `shapeless` 配方（`data/create/recipe/crafting/`）：安山合金（安山岩 + 铁粒，tag 用原版 `minecraft:iron_nuggets`）、传动杆（2 安山合金 → 8）、小齿轮 / 大齿轮（传动杆 + 木板）、手摇曲柄；`create:andesite_alloy` 物品已声明（模板铁锭）。
- ⚠️ 简化：只匹配单输入配方；研磨机多结果按顺序塞唯一输出槽（不同物品的额外产物会被丢弃）；无 GUI（`menu: None`）；无动画/音效。
- ⬜ 待做：机器 GUI 菜单、更多加工机（粉碎轮、动力锯等）、流体成分的搅拌/加热需求、把手写模板换回 Create 的方块形状与贴图。

**做什么**
- 传动件：gearbox / vertical gearbox、clutch、gearshift、encased chain drive、adjustable chain drive、belt（传送带与滑轮，含物品运输见 P3）、sequenced gearshift、speed controller、rotation speed controller。
- 加工机（`content/processing`）：mechanical press、basin、mixer、millstone、crushing wheel、saw、deployer、spout、item drain、encased fan（bulk washing/smoking/haunting 可后置）、press/basin 等。
- 配方：注册自定义 recipe type + serializer（`r.register_recipe_type` / `register_crafting_recipe_serializer`，Horizon 文档 `crafting-recipe-kinds.md`），把 `data/create/recipe/` 里对应加工配方升级格式后接上。
- 物品栏与能力：`ResourceHandler<ItemResource>`（或 `r.block_container`）、`ModFluidTanks`、`ModEnergyBuffer`。

**验收**：压印机消耗动力压出锭/板；搅拌器按配方出料；50 台机器同时运行时 tick 时间不崩（对比基线）。

---

## P3 · 物流

**进度（2026-12-25）**
- ✅ 第一件 **置物台**（`create:depot`，`mod/src/logistics.rs`）：`Block::new` 声明（模板 `minecraft:stone`，不需要轴向），`r.block_container` 单槽容器（`slots: 1`，六面都可放入/取出，漏斗/发射器经 `ITEMS` 能力互通）；blockstate/模型/物品模型/掉落表/语言文件齐全。
- ✅ 压印机追加两条原版物品配方：甘蔗→纸、草方块→土径（`data/create/recipe/pressing/{sugar_cane,path_from_grass}.json`）。
- ⬜ 待做：传送带（`BeltPart` + 物品推进）、漏斗/滑槽、带筛选的漏斗；传送带上的物品渲染。

**做什么**
- 传送带（belt）成链运输与上下料、chute、funnel（含智能漏斗过滤）、depot、weighted ejector、package（打包机/包裹/蛙港）→ 建议把包网 packaging 放到 P3.5。
- 物品运输统一走 Horizon 的 `ITEMS` capability（`ResourceHandler<ItemResource>` + `Transaction`），保证与漏斗/发射器兼容。
- 流体：管道、机械泵、流体储罐、流体包（package 的流体变体）。
- 红石请求器（stock keeper/logistics）放 P5 或独立子阶段。

**验收**：一条传送带把物品从 A 运到 B 并正确入箱；漏斗链与漏斗兼容；存档读档后物品不丢不复制（transactions 语义）。

---

## P4 · 动态结构（Contraption）——最大风险

**做什么**：mechanical piston、mechanical bearing、windmill bearing、clockwork bearing、gantry carriage、elevator pulley、rope pulley、chassis/sticker、contraption entity（方块+方块实体整体移动）、seat、cart assembler。

**现状与阻塞**
- Horizon **没有**「把一片方块变成实体并移动」的现成 API；官方路线图明确：活塞推实体/生物还没做，「Create 式物理/contraption」被列为 *future native mod* 条目（见 `docs/HORIZON-GAPS.md`）。
- 可走的线：① 先向 `horizon-rust/horizon` 提 `mod API:` issue（移动结构、碰撞、渲染、交互、存档）；② native mod 用 `native route`（`docs/modding/src/concepts/native-route.md`）直接接游戏内部，但跟 build 强绑定、每次更新都要修，且只适合你信任的发布形态。

**验收（最小切片）**：机械活塞推出 1×1 方块并带回，方块实体（箱子）内容不丢；玩家站在上面能被带着走。

---

## P5 · 列车 / 红石 / 装备 / 蓝图

- **列车**：轨道（曲线/坡道/道岔）、bogey、列车实体与物理、时刻表、信号、车站——依赖 P4 的移动结构能力，建议最后做。
- **红石**：redstone link、wireless redstone、adjustable repeater、pulse repeater、powered latch、analog lever、nixie tube（显示源/目标用 attachment 存）。
- **装备**：wrench（旋转/拆除方块）、engineer's goggles、toolbox、extendo grip、blueprint & quill（蓝图＝结构 NBT，`content/schematics` 可参照 Horizon 的结构/模板池能力）。
- **兼容**：Horizon 自带配方查看器，无需复刻 JEI 接口；第三方兼容（ComputerCraft 等）直接砍掉。

---

## P6 · Ponder 与游戏内文档

- 178 个 `assets/create/ponder` 场景 + 63 个 ponder Java 类。Horizon 有 `screens`、`model-drawing`、`hud-drawing`、`living-scenes` 等客户端绘制能力，但 Ponder 的「自带小世界模拟 + 分镜时间轴 + 3D 渲染 + 文本」是一套完整的 UI 子系统，建议作为独立 crate/模块最后做。
- 先做低成本的：物品 tooltip 显示应力/转速、工程师护目镜 HUD、配方类型在自带配方查看器里的分类（`recipe-book-categories`）。

---

## P7 · 联机、性能与发布

- 联机：Horizon 服务器与客户端要求模组一致；方块实体数据同步用模组的 data/attachment + `block_entity_data_received`（参考 `docs/modding/src/how-to/client/living-scenes.md`）。
- 性能：Create 的单格传送带/齿轮是海量方块实体，Horizon 的 `block_entity_submit` 与原生渲染管线是否撑得住要压测；必要时用 native route 做实例化渲染。
- 发布：`cargo horizon-mod build` → `check` → 提交 Horizon registry；native 模组过安全审查。

---

## 横切工作（每阶段都做）

1. **测试**：`horizon-ctl` + Horizon MCP（`agent-control`）可脚本化进游戏验证；关键纯逻辑（转速传播、应力计算、配方匹配）写 Rust 单测。
2. **数据升级工具**：把 1.21.1 配方/战利品表批量改成 26.4 格式的脚本（P0 产出，长期复用）。
3. **上游反馈**：每碰到一个缺口，就按 Horizon 要求提 issue（标题 `mod API: ...`），并在 `docs/HORIZON-GAPS.md` 记录编号与状态。

## 建议的第一个里程碑（给单人开发者）

> **M1「一轴转起来」**：P0 只搬 5 个方块（shaft、cogwheel、large_cogwheel、hand_crank、andesite_casing）+ P1 动力网络。能在 Horizon 里手摇曲柄带动两个齿轮、看到 RPM 数值、超应力停转，就算跑通全链路（声明 → 方块实体 → tick → 网络 → 状态回写 → 存档）。之后每一台机器都是这个模式的复制。
