# 测试指南（自测用）

> 诚实说明：Create 完整版约 27.5 万行 Java、188 个方块，本仓库目前是**可编译的增量移植切片**（24 个方块 / 19 个物品 / 149 条配方），不是完整移植。下面列的是现在就能进游戏验证的内容，以及已知缺口。

## 一、拿构建产物（.hmod）

1. 打开 Actions：https://github.com/msdnmsdnmsdnmsdn/create-horizon/actions/workflows/ci.yml
2. 点最新一次成功的运行（当前为 `#27` / 提交 `c9638a5`）。
3. 页面底部 **Artifacts** 里下载 `create-horizon-hmod`（zip，里面是一个 `.hmod` 文件）。
4. 把 `.hmod` 放进 Horizon 的模组目录（和 Horizon 其它 mod 一样加载），开一个世界。

## 二、方块清单与测试点（24 个）

> 所有方块/物品目前都用原版模板材质占位（`README.md` 有说明），外形不对是预期现象。

### P1 动力（`mod/src/kinetic.rs`，挂 Horizon 内置 `horizon:kinetic` 网络）
| 方块 | 模板 | 行为 / 怎么测 |
|---|---|---|
| `create:shaft` | oak_log（axis） | 沿轴向传旋转 |
| `create:cogwheel` | oak_log | 齿轮啮合反向、1:1 |
| `create:large_cogwheel` | oak_log | 简化成单格齿轮，factor 2（大↔小 1:2） |
| `create:creative_motor` | oak_log | 产 64 RPM、应力容量 1e9（等价无限） |
| `create:hand_crank` | oak_log | 空手右键输出 32 RPM / 8 应力，持续 60 tick（3 秒） |
| `create:water_wheel` | oak_log | 水平四面任一格贴着水（或岩浆）就输出 8 RPM / 32 SU，否则不产能 |
| `create:large_water_wheel` | oak_log | 简化成单格；贴水/岩浆时输出 4 RPM / 512 SU，否则不产能 |
| `create:clutch` | oak_log | 默认接合；红石信号（拉杆/红石块贴着）通电即断开，也可空手右键手动切换 |

### P2 加工机（加工逻辑在各自的 `mod/src/*.rs`）
| 方块 | 模板 | 行为 / 怎么测 |
|---|---|---|
| `create:mechanical_press` | oak_log | 2 槽（0 输入 / 1 输出），转速非 0 时按 `create:pressing` 配方压 100 tick |
| `create:millstone` | oak_log | 2 槽，按 `create:milling` 配方研磨，支持 `processing_time` 与 `chance` 概率产物 |
| `create:mechanical_mixer` | oak_log | 消耗 8 SU/RPM；必须放在**工作盆正上方**且转速非 0 才驱动工作盆 |
| `create:basin` | stone | 18 槽（9 输入 / 9 输出）；上方是转动的搅拌器时按 `create:mixing` 多成分配方产出 |
| `create:mechanical_drill` | carved_pumpkin（facing） | 有转速时每 20 tick 破坏并掉落 `facing` 正前方那一格 |
| `create:mechanical_saw` | carved_pumpkin（facing） | 有转速时对 `facing` 正前方一格内实体造成 2 点伤害（`minecraft:generic`）；正前方是容器（置物台/工作盆等）时，槽里有匹配 `create:cutting` 或原版 `minecraft:stonecutting` 配方的物品就计进度锯（安山合金 → 6 传动杆，200 tick；竹木板 → 竹马赛克，20 tick；切石机配方 50 tick，例如圆石 → 石砖） |
| `create:encased_fan` | carved_pumpkin（facing） | 消耗 8 SU/RPM；有转速时把 `facing` 正前方 3 格内的实体（含掉落物）沿朝向推走，转速越高推得越快 |
| `create:weighted_ejector` | carved_pumpkin（facing） | 消耗 8 SU/RPM；单槽容器（漏斗/滑槽可喂），有转速时把槽里的整叠物品沿 `facing` 前方抛出（水平 0.55–0.80、向上 0.45 格/tick） |
| `create:crushing_wheel` | oak_log（axis） | 消耗 8 SU/RPM；有转速时粉碎 `axis` 两侧邻格（1×1×1）里的掉落物实体，按 `create:crushing` 配方消耗 1 个输入并按 `chance` 掷产物（原版矿石、粗矿、砾石、羊毛等） |
| `create:mechanical_plough` | carved_pumpkin（facing） | 消耗 8 SU/RPM；有转速时每 20 tick 破坏 `facing` 正前方「左/中/右」三列里所有非空气方块并掉落 |
| `create:mechanical_harvester` | carved_pumpkin（facing） | 消耗 8 SU/RPM；有转速时每 20 tick 收割 `facing` 正前方三列里的作物（小麦/胡萝卜/马铃薯/甜菜根/下界疣/瓜茎/甜浆果/火把花/瓶子草/可可豆），不判断是否成熟 |

### P3 物流
| 方块 | 模板 | 行为 / 怎么测 |
|---|---|---|
| `create:depot` | stone | 单槽容器（`ITEMS` 能力，六个面都可存取） |
| `create:chute` | stone | 单槽容器；下方是容器（箱子/熔炉/置物台/工作盆等）就把物品送进去，下方是空气则弹出；红石信号锁住 |
| `create:andesite_funnel` | stone | 单槽容器；槽空时从上方容器抽一组，槽有物品时送进下方容器或向下掉出；红石信号停用 |
| `create:brass_funnel` | stone | 2 槽（槽 0 缓存、槽 1 过滤样板）；过滤槽放了物品后只抽/只送同物品；其余行为同安山漏斗 |
| `create:andesite_tunnel` | carved_pumpkin（facing） | 不带槽：每 tick 把**背后**容器里的物品搬进 `facing` **前方**的容器（最多 8 个/tick）；红石通电反向 |

## 三、物品（19 个，均在 `Hooks::items` 用原版物品做模板）

原有 8 个：`create:iron_sheet`、`create:golden_sheet`、`create:copper_sheet`、`create:wheat_flour`、`create:andesite_alloy`、`create:andesite_casing`、`create:propeller`、`create:copper_casing`

粉碎/洗矿/黄铜链新增 11 个：`create:crushed_raw_iron`、`create:crushed_raw_gold`、`create:crushed_raw_copper`、`create:crushed_raw_zinc`、`create:experience_nugget`、`create:raw_zinc`、`create:zinc_ingot`、`create:zinc_nugget`、`create:brass_ingot`、`create:brass_nugget`、`create:brass_sheet`

## 四、配方（149 条，全在 `mod/data/create/recipe/`）
- `crafting/`：传动杆、小/大齿轮、手摇曲柄、滑槽、漏斗、离合器、机械钻头、机械锯、安山合金、安山机壳、螺旋桨、鼓风机、动力弹射器、安山隧道、安山漏斗、铜机壳（17 条照抄原版或仅做材料替换，`c:` tag 换成具体原版物品；黄铜漏斗配方为简化版：安山漏斗 + 金板 → 黄铜漏斗）；新增粉碎轮简化配方（4 安山合金 + 2 传动杆 + 安山机壳 → 2 个，原版是机械合成）；另加机械犁/机械收割机（`c:plates/iron` 换成 `create:iron_sheet`）与大水车（7 木板 + 水车）
- `pressing/`：铁板、金板、铜板/铜锭、甘蔗→纸、草方块→土径、黄铜锭→黄铜板（6 条）
- `milling/`：原版 47 条
- `mixing/`：安山岩 + 铁粒 → 安山合金；铜锭 + 锌锭 → 2 黄铜锭；安山岩 + 锌粒 → 安山合金（3 条；含流体的搅拌配方未导入）
- `crushing/`：原版 40 条（矿石/深层矿石/粗矿/原矿块/砾石/羊毛/紫水晶/下界石英矿等，含 `create:crushed_raw_*` 与 `create:experience_nugget` 产物）
- `cutting/`：原版 2 条（安山合金 → 6 传动杆、竹木板 → 竹马赛克）
- `splashing/`：原版 10 条（砂砾/沙子/红沙/灵魂沙/冰/岩浆块 + 羊毛洗白 + 粉碎粗矿洗成粒：铁/金/锌；鼓风机 + 水批量洗涤，掉落物实体被气流吹过水时触发，概率产物调用关卡随机流）
- `haunting/`：Create 原版 19 条（灵魂火幽匿，如 石头→蠹虫石、沙子→灵魂沙、马铃薯→毒马铃薯、砖头→下界砖 等；`haunted_bell` 需要 `create:peculiar_bell` 未导入；`blackstone` 与 `lapis_recycling` 的 `c:` tag 分别简化为 `minecraft:cobblestone` 和 `minecraft:lapis_lazuli`）
- 鼓风机另支持原版烹饪配方（不额外导入数据）：气流路径上是岩浆 → 按 `minecraft:blasting` 批量吹炼；是火/营火 → 按 `minecraft:smoking` 批量烟熏

## 五、已知缺口（测试时视为预期现象）
- 全部 `menu: None`：机器没有 GUI，只能靠漏斗/置物台/手动交互；
- 无客户端同步/旋转动画、无护目镜 HUD、无音效粒子；
- 方块形状与贴图都是原版占位（axis/facing 的 blockstate 已配好旋转）；
- 无传送带、机械臂（但跨容器搬运已可用：漏斗/滑槽都走 `ITEMS` 能力）；
- 无 contraption（轴承/活塞/矿车结构）、无列车、无流体（含流体配方跳过）、无装备/工具、无 Ponder；
- 完整 Create 还差约 174 个方块与配套方块实体/渲染器，见 `ROADMAP.md` 与 `docs/INVENTORY.md`。
