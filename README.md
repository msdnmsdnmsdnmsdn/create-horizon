# create-horizon

把 [Creators-of-Create/Create](https://github.com/Creators-of-Create/Create)（Minecraft Java 1.21.1 / NeoForge）的「机械动力」逐步移植为 [Horizon](https://playhorizon.dev)（Rust 重写的 Minecraft，26.4.1）的原生模组。

> 状态：**长期工程骨架（2026-12-25 起）**。当前仓库只有：移植路线、代码/内容盘点、上游 API 缺口清单、一个可被 `cargo horizon-mod` 接管的 Rust 模组骨架、以及内容搬运脚本。它还不能在游戏里跑出齿轮——请按 `ROADMAP.md` 的阶段推进。

## 为什么不能直接搬

| | Create (Java) | Horizon |
|---|---|---|
| 运行环境 | JVM + NeoForge 1.21.1 | 原生 Rust，26.4.1 |
| 模组形态 | jar | `.hmod`：content mod（只有 data/assets）或 native mod（Rust，`mod_api`） |
| 代码 | 2,016 个 Java 文件、27.5 万行 | 必须用 Rust 按 `mod_api` 重写（无 Java 兼容层） |
| 内容 | 188 方块 / 60 物品 / 1,307 贴图 | content mod 能承载「静态内容」，但数据格式要从 1.21.1 升到 26.4 |
| 机制 | 动力网络、方块实体、渲染器、动态结构、Ponder | 方块实体/Part、能力、菜单、渲染、配方序列化器已可用；**动态结构（contraption）仍需上游 API 或 native route** |

规模数据见 [`docs/INVENTORY.md`](docs/INVENTORY.md)（由 `tools/create_inventory.py` 扫描 Create 仓库生成）。

## 仓库结构

```
create-horizon/
├── README.md                 ← 你在这里
├── ROADMAP.md                ← 分阶段移植路线（P0–P7）与验收标准
├── core/                     ← 纯 Rust 核心逻辑（不依赖 Horizon API，可直接 cargo test）
│   └── src/{kinetic.rs, stress.rs}  ← 转速传播 / 应力（M1 已移植，13 个单测）
├── docs/
│   ├── INVENTORY.md          ← Create 规模自动盘点
│   ├── PORTING-MAP.md        ← Create 模块 → Horizon API 对照表
│   └── HORIZON-GAPS.md       ← Horizon 目前缺的 API / 要提的 `mod API:` issue
├── mod/                      ← Horizon native 模组（Rust + 资源）
│   ├── horizon-mod.toml
│   ├── Cargo.toml
│   ├── src/
│   │   ├── lib.rs            ← Hooks：blocks 声明 + register 能力
│   │   ├── kinetic.rs        ← 已接入内置 horizon:kinetic 网络的方块（传动件 + 水车 + 压印机 + 研磨机 + 搅拌器；另声明置物台/工作盆/滑槽/漏斗；钻头/锯按 facing 挂轴向；离合器按红石/状态动态接断；水车按四周是否贴水动态产能；鼓风机按 facing 挂轴向并推走前方实体；动力弹射器单槽容器 + 沿 facing 抛出物品）
│   │   ├── crank.rs          ← 手摇曲柄右键驱动（短时 32 RPM）
│   │   ├── stress.rs         ← 应力（占位，内置网络已含应力汇总）
│   │   ├── processing.rs     ← 加工机（机械压印机：2 槽容器 + 进度 + `create:pressing` 数据驱动配方）
│   │   ├── milling.rs        ← 研磨机（2 槽容器 + 进度 + `create:milling` 配方 + 概率产物）
│   │   ├── mixing.rs         ← 工作盆 + 机械搅拌器（18 槽容器 + `create:mixing` 多成分配方）
│   │   ├── logistics.rs      ← 物流（已接入：置物台 `create:depot` 单槽容器）
│   │   ├── chute.rs          ← 滑槽 `create:chute`（单槽容器 + 下方空气时弹出物品）
│   │   ├── funnel.rs         ← 安山漏斗 `create:andesite_funnel` + 黄铜漏斗 `create:brass_funnel`（ITEMS 能力跨容器上吸下送 + 红石停用 + 过滤槽）
│   │   ├── drill.rs          ← 机械钻头 `create:mechanical_drill`（按 facing 采掘正前方方块）
│   │   ├── saw.rs            ← 机械锯 `create:mechanical_saw`（按 facing 伤害正前方一格实体）
│   │   ├── clutch.rs         ← 离合器 `create:clutch`（空手右键切换接合/断开，断开时不加入动能网络）
│   │   ├── contraptions.rs   ← 动态结构（需上游 API）
│   │   └── ponder.rs         ← 游戏内图解
│   ├── assets/create/        ← blockstates / models / items / lang（当前用原版贴图占位）
│   └── data/create/          ← loot_table 等
└── tools/
    ├── create_inventory.py   ← 扫描 Create 仓库生成规模清单
    └── stage_content.py      ← 把 Create 的 assets/data 搬进 content mod 暂存目录
```

## 快速开始

需要：Rust ≥ 1.95、Horizon 启动器、`cargo-horizon-mod`（`cargo install --locked --git https://github.com/horizon-rust/horizon cargo-horizon-mod`）。

```sh
# 1) 生成带当前 Nightly 版本 pin 的原生模组工程（[native] 的 game/horizon/mixins 由工具写入）
cargo horizon-mod new create-horizon --template native

# 2) 把本仓库 mod/ 下的 Cargo.toml、src/ 覆盖进去（horizon-mod.toml 保留工具生成的 [native] 段）
cp -r mod/src mod/Cargo.toml create-horizon/
cd create-horizon

# 3) 拉取 SDK 并检查（把 pin 升到最新 Nightly：cargo horizon-mod update）
cargo horizon-mod check

# 4) 让启动器针对实例编译并装载（首次需信任 native 代码）
horizon-launcher native-build . --instance "你的实例" --trust-native-code
```

> `mod/horizon-mod.toml` 里的 `[native]` 三行 pin 故意留空：它必须等于你本机 Horizon 实例的 build，由 `cargo horizon-mod new/update` 写入，手抄会装不上。

内容侧（P0，可选先跑）：

```sh
# 把 Create 仓库的 assets 和 generated data 搬进暂存 content mod，并输出待映射的方块表
python3 tools/stage_content.py /path/to/Create ./content-draft
```

## 相关链接

- Horizon 模组文档：<https://playhorizon.dev/docs/make-a-mod>
- Horizon 模组开发手册（源码内）：`docs/modding/src/`
- Horizon 路线图：<https://playhorizon.dev/hub>（其中已有 *Create-style physics as a native mod* 条目）
- Create 仓库：<https://github.com/Creators-of-Create/Create>（本仓库基于 `mc1.21.1/dev` @ `c09e7a3`）