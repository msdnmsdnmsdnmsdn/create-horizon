#!/usr/bin/env python3
"""扫描 Create (Creators-of-Create/Create) 仓库，生成移植规模清单。

用法:
    python3 tools/create_inventory.py <Create 仓库路径> [-o docs/INVENTORY.md]
"""
from __future__ import annotations

import argparse
import re
import subprocess
from collections import Counter
from pathlib import Path

TOP_GROUPS = [
    "content/kinetics",
    "content/processing",
    "content/logistics",
    "content/contraptions",
    "content/trains",
    "content/redstone",
    "content/decoration",
    "content/equipment",
    "content/fluids",
    "content/schematics",
    "foundation",
    "api",
    "compat",
]


def sh(cmd: list[str], cwd: Path) -> str:
    try:
        return subprocess.check_output(cmd, cwd=cwd, text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        return ""


def count_regex(path: Path, pattern: str) -> int:
    if not path.is_file():
        return 0
    return len(re.findall(pattern, path.read_text(encoding="utf-8", errors="ignore")))


def lines_of(java_files: list[Path]) -> int:
    total = 0
    for f in java_files:
        try:
            total += sum(1 for _ in f.open("rb"))
        except OSError:
            pass
    return total


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("create_repo", type=Path)
    ap.add_argument("-o", "--output", type=Path, default=Path("docs/INVENTORY.md"))
    args = ap.parse_args()

    repo: Path = args.create_repo.resolve()
    java_root = repo / "src/main/java"
    res_root = repo / "src/main/resources"
    gen_root = repo / "src/generated/resources"
    pkg = java_root / "com/simibubi/create"

    commit = sh(["git", "log", "-1", "--format=%h %ad %s", "--date=short"], repo)
    branch = sh(["git", "rev-parse", "--abbrev-ref", "HEAD"], repo)

    all_java = list(java_root.rglob("*.java"))
    total_files = len(all_java)
    total_loc = lines_of(all_java)

    # 注册表规模：从注册类里按模式计数
    blocks = count_regex(pkg / "AllBlocks.java", r"BlockEntry<")
    items = count_regex(pkg / "AllItems.java", r"ItemEntry<")
    bes = count_regex(pkg / "AllBlockEntityTypes.java", r"BlockEntityEntry<")
    menus = count_regex(pkg / "AllMenuTypes.java", r"MenuEntry<")
    entities = count_regex(pkg / "AllEntityTypes.java", r"EntityEntry<")
    fluids = count_regex(pkg / "AllFluids.java", r"Fluid\b")

    # 各模块文件数 / 行数
    rows = []
    rest_files = total_files
    rest_loc = total_loc
    for group in TOP_GROUPS:
        d = pkg / group
        files = list(d.rglob("*.java")) if d.exists() else []
        loc = lines_of(files)
        rows.append((group, len(files), loc))
        rest_files -= len(files)
        rest_loc -= loc
    rows.append(("其他 (根目录/杂项)", rest_files, rest_loc))

    # 资源
    res_ext = Counter(f.suffix.lower().lstrip(".") for f in res_root.rglob("*") if f.is_file())
    textures = len(list((res_root / "assets/create/textures").rglob("*"))) if (res_root / "assets/create/textures").exists() else 0
    textures = sum(1 for f in (res_root / "assets/create/textures").rglob("*") if f.is_file())
    models = sum(1 for f in (res_root / "assets/create/models").rglob("*.json"))
    blockstates = sum(1 for f in (res_root / "assets/create/blockstates").rglob("*.json"))
    ponder_scenes = sum(1 for f in (res_root / "assets/create/ponder").rglob("*") if f.is_file())
    lang_files = sum(1 for f in (res_root / "assets/create/lang").rglob("*.json"))
    sounds = sum(1 for f in (res_root / "assets/create/sounds").rglob("*") if f.is_file())
    structures = sum(1 for f in (res_root / "data/create/structure").rglob("*") if f.is_file())

    # 生成数据
    gen_counts = Counter()
    gen_total = 0
    if gen_root.exists():
        for f in gen_root.rglob("*"):
            if f.is_file():
                gen_total += 1
                rel = f.relative_to(gen_root / "data/create") if str(f).startswith(str(gen_root / "data/create")) else None
                if rel and len(rel.parts) > 1:
                    gen_counts[rel.parts[0]] += 1
                else:
                    gen_counts["(data 根)"] += 1

    # 代码侧形态
    renderers = len(list(java_root.rglob("*Renderer*.java")))
    screens = len(list(java_root.rglob("*Screen*.java")))
    packets = len(list(java_root.rglob("*Packet*.java")))
    ponder_java = len([f for f in all_java if "ponder" in str(f).lower()])
    mixins = len([f for f in all_java if "mixin" in str(f).lower()])

    out = []
    out.append("# Create 移植规模清单（自动生成）\n")
    out.append(f"由 `tools/create_inventory.py` 扫描 `{repo.name}` 仓库生成。\n")
    out.append("| 项目 | 值 |\n|---|---|")
    out.append(f"| 分支 / 提交 | `{branch}` @ `{commit}` |")
    out.append(f"| Java 文件 | {total_files} |")
    out.append(f"| Java 代码行 | {total_loc:,} |")
    out.append(f"| 注册方块 (`AllBlocks`) | {blocks} |")
    out.append(f"| 注册物品 (`AllItems`) | {items} |")
    out.append(f"| 方块实体类型 (`AllBlockEntityTypes`) | {bes} |")
    out.append(f"| 菜单类型 (`AllMenuTypes`) | {menus} |")
    out.append(f"| 实体类型 (`AllEntityTypes`) | {entities} |")
    out.append(f"| 流体 (`AllFluids`) | {fluids} |")
    out.append(f"| 方块实体渲染器 ( `*Renderer*`) | {renderers} |")
    out.append(f"| 界面类 ( `*Screen*`) | {screens} |")
    out.append(f"| 网络包类 ( `*Packet*`) | {packets} |")
    out.append(f"| Ponder 相关 Java 类 | {ponder_java} |")
    out.append(f"| Mixin 相关 Java 类 | {mixins} |")
    out.append("")
    out.append("## 按模块统计\n")
    out.append("| 模块 | Java 文件 | 代码行 | 说明 |\n|---|---:|---:|---|")
    notes = {
        "content/kinetics": "动力网络、齿轮、传动杆、传送带、轴承、活塞、滑轮等",
        "content/processing": "压印、搅拌、研磨、锯切、辊压、脱水等加工机",
        "content/logistics": "漏斗、滑槽、包裹、物品运输、红石请求",
        "content/contraptions": "动态结构（contraption）、装配台、升降机、矿车装配、坐垫",
        "content/trains": "列车、轨道、信号、站台",
        "content/redstone": "红石链接、可调中继、观察者、无线红石",
        "content/decoration": "装饰方块、窗户、门、梯子、Toolbox",
        "content/equipment": "工具、护甲、扳手、工程师护目镜、蓝图与物品",
        "content/fluids": "流体、管道、水泵、储罐、热蒸汽",
        "content/schematics": "蓝图/投影、放置与预览",
        "foundation": "基础框架：方块/方块实体基类、GUI、网络、渲染、数据生成",
        "api": "对外 API：behaviour、contraption、stress、packager 等",
        "compat": "第三方模组兼容（JEI、Sodium、ComputerCraft 等）",
    }
    for group, files, loc in rows:
        out.append(f"| `{group}` | {files} | {loc:,} | {notes.get(group, '')} |")
    out.append("")
    out.append("## 资源与数据\n")
    out.append("| 类别 | 数量 |\n|---|---:|")
    out.append(f"| 贴图 (textures) | {textures} |")
    out.append(f"| 方块/物品模型 (models) | {models} |")
    out.append(f"| 方块状态 (blockstates) | {blockstates} |")
    out.append(f"| Ponder 场景文件 | {ponder_scenes} |")
    out.append(f"| 语言文件 | {lang_files} |")
    out.append(f"| 音效文件 | {sounds} |")
    out.append(f"| 结构 NBT | {structures} |")
    out.append(f"| `src/generated/resources` 文件总数 | {gen_total} |")
    out.append("")
    if gen_counts:
        out.append("生成数据按目录（`data/create/` 下）：\n")
        out.append("| 目录 | 文件数 |\n|---|---:|")
        for k, v in gen_counts.most_common():
            out.append(f"| `{k}` | {v} |")
        out.append("")
    out.append("## 对移植的含义\n")
    out.append(f"- 主体是代码：{total_files} 个 Java 文件、{total_loc:,} 行，Horizon 的 Rust 原生模组没有 Java 直译路径，必须按机制重写。")
    out.append(f"- 内容面：{blocks} 个方块、{items} 个物品、{textures} 张贴图、{gen_total} 个生成数据文件，可以先走 content mod（数据+贴图），但需要 1.21.1 → 26.4 的数据格式升级。")
    out.append(f"- 重头戏：{bes} 种方块实体、{renderers} 个渲染器、{ponder_java} 个 Ponder 类、{mixins} 个 Mixin 类——分别对应动力网络、动态结构、渲染与交互文档。\n")

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(out), encoding="utf-8")
    print(f"written {args.output}")


if __name__ == "__main__":
    main()