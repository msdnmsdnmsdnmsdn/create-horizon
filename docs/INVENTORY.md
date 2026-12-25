# Create 移植规模清单（自动生成）

由 `tools/create_inventory.py` 扫描 `create` 仓库生成。

| 项目 | 值 |
|---|---|
| 分支 / 提交 | `mc1.21.1/dev` @ `c09e7a3 2026-12-18 Linked Parity` |
| Java 文件 | 2016 |
| Java 代码行 | 275,237 |
| 注册方块 (`AllBlocks`) | 188 |
| 注册物品 (`AllItems`) | 60 |
| 方块实体类型 (`AllBlockEntityTypes`) | 114 |
| 菜单类型 (`AllMenuTypes`) | 15 |
| 实体类型 (`AllEntityTypes`) | 9 |
| 流体 (`AllFluids`) | 18 |
| 方块实体渲染器 ( `*Renderer*`) | 122 |
| 界面类 ( `*Screen*`) | 40 |
| 网络包类 ( `*Packet*`) | 111 |
| Ponder 相关 Java 类 | 63 |
| Mixin 相关 Java 类 | 70 |

## 按模块统计

| 模块 | Java 文件 | 代码行 | 说明 |
|---|---:|---:|---|
| `content/kinetics` | 254 | 36,359 | 动力网络、齿轮、传动杆、传送带、轴承、活塞、滑轮等 |
| `content/processing` | 33 | 5,368 | 压印、搅拌、研磨、锯切、辊压、脱水等加工机 |
| `content/logistics` | 219 | 30,029 | 漏斗、滑槽、包裹、物品运输、红石请求 |
| `content/contraptions` | 185 | 26,597 | 动态结构（contraption）、装配台、升降机、矿车装配、坐垫 |
| `content/trains` | 164 | 30,123 | 列车、轨道、信号、站台 |
| `content/redstone` | 113 | 11,510 | 红石链接、可调中继、观察者、无线红石 |
| `content/decoration` | 66 | 7,280 | 装饰方块、窗户、门、梯子、Toolbox |
| `content/equipment` | 141 | 17,361 | 工具、护甲、扳手、工程师护目镜、蓝图与物品 |
| `content/fluids` | 76 | 11,551 | 流体、管道、水泵、储罐、热蒸汽 |
| `content/schematics` | 45 | 6,966 | 蓝图/投影、放置与预览 |
| `foundation` | 323 | 31,504 | 基础框架：方块/方块实体基类、GUI、网络、渲染、数据生成 |
| `api` | 88 | 5,778 | 对外 API：behaviour、contraption、stress、packager 等 |
| `compat` | 114 | 10,222 | 第三方模组兼容（JEI、Sodium、ComputerCraft 等） |
| `其他 (根目录/杂项)` | 195 | 44,589 |  |

## 资源与数据

| 类别 | 数量 |
|---|---:|
| 贴图 (textures) | 1307 |
| 方块/物品模型 (models) | 763 |
| 方块状态 (blockstates) | 0 |
| Ponder 场景文件 | 178 |
| 语言文件 | 59 |
| 音效文件 | 38 |
| 结构 NBT | 70 |
| `src/generated/resources` 文件总数 | 7189 |

生成数据按目录（`data/create/` 下）：

| 目录 | 文件数 |
|---|---:|
| `(data 根)` | 2749 |
| `recipe` | 1881 |
| `advancement` | 1148 |
| `.wiki` | 643 |
| `loot_table` | 640 |
| `tags` | 81 |
| `create` | 25 |
| `damage_type` | 9 |
| `worldgen` | 6 |
| `neoforge` | 3 |
| `enchantment` | 2 |
| `data_maps` | 1 |
| `curios` | 1 |

## 对移植的含义

- 主体是代码：2016 个 Java 文件、275,237 行，Horizon 的 Rust 原生模组没有 Java 直译路径，必须按机制重写。
- 内容面：188 个方块、60 个物品、1307 张贴图、7189 个生成数据文件，可以先走 content mod（数据+贴图），但需要 1.21.1 → 26.4 的数据格式升级。
- 重头戏：114 种方块实体、122 个渲染器、63 个 Ponder 类、70 个 Mixin 类——分别对应动力网络、动态结构、渲染与交互文档。
