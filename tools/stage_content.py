#!/usr/bin/env python3
"""把 Create 仓库的 assets / generated data 搬进一个 Horizon content mod 暂存目录（ROADMAP P0）。

做的事：
1. 复制 src/main/resources/assets/create  -> <out>/assets/create
2. 复制 src/main/resources/data/create   -> <out>/data/create（结构 NBT 等）
3. 复制 src/generated/resources/data/create -> <out>/data/create（配方/战利品表/标签/进度/世界生成）
4. 写一个 content 形态的 horizon-mod.toml（namespaces = ["create"]）
5. 从 AllBlocks.java / AllItems.java 提取注册 id，生成待办表 BLOCK-TEMPLATE-TODO.csv

正则从 AllBlocks/AllItems 提取 id（AllBlocks 实际注册 188 个，少数的 3 个差异需手动补）。

**不会**做的事（留给人工/后续阶段）：
- 把 1.21.1 的数据格式升级到 26.4（配方、战利品表等会被 Horizon 记录并跳过，需逐个修）
- 为方块生成 data/create/horizon/block/<id>.json（要选原版 template 与 shapes，见 TODO 表）
- 贴图/模型引用的 partial model、Flywheel 模型降级处理

用法：
    python3 tools/stage_content.py <Create 仓库路径> <输出目录>
"""
from __future__ import annotations

import argparse
import csv
import re
import shutil
from pathlib import Path


def copy_tree(src: Path, dst: Path) -> int:
    if not src.is_dir():
        return 0
    count = 0
    for f in src.rglob("*"):
        if f.is_file():
            rel = f.relative_to(src)
            target = dst / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(f, target)
            count += 1
    return count


def extract_ids(java_file: Path, call: str) -> list[str]:
    """提取 Registrate 的 .block("id" / .item("id" 里的 id。"""
    if not java_file.is_file():
        return []
    text = java_file.read_text(encoding="utf-8", errors="ignore")
    return sorted(set(re.findall(r"\." + call + r'\(\s*"([a-z0-9_]+)"', text)))


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("create_repo", type=Path)
    ap.add_argument("out", type=Path)
    args = ap.parse_args()

    repo: Path = args.create_repo.resolve()
    out: Path = args.out.resolve()
    res = repo / "src/main/resources"
    gen = repo / "src/generated/resources"
    pkg = repo / "src/main/java/com/simibubi/create"

    out.mkdir(parents=True, exist_ok=True)

    n_assets = copy_tree(res / "assets/create", out / "assets/create")
    n_data = copy_tree(res / "data/create", out / "data/create")
    n_gen = copy_tree(gen / "data/create", out / "data/create")

    (out / "horizon-mod.toml").write_text(
        "\n".join(
            [
                'id = "create_horizon"',
                'name = "Create for Horizon (content draft)"',
                'version = "0.1.0"',
                'description = "Create 内容搬运暂存；方块/物品声明尚未生成，见 BLOCK-TEMPLATE-TODO.csv"',
                'authors = ["create-horizon"]',
                'api = "0.2"',
                'side = "both"',
                'capabilities = ["registries"]',
                'namespaces = ["create"]',
                "",
            ]
        ),
        encoding="utf-8",
    )

    blocks = extract_ids(pkg / "AllBlocks.java", "block")
    items = extract_ids(pkg / "AllItems.java", "item")
    todo = out / "BLOCK-TEMPLATE-TODO.csv"
    with todo.open("w", newline="", encoding="utf-8") as fh:
        w = csv.writer(fh)
        w.writerow(["kind", "id", "vanilla_template", "notes"])
        for b in blocks:
            w.writerow(["block", f"create:{b}", "", "选原版模板；需要时补 state_properties / shapes"])
        for i in items:
            w.writerow(["item", f"create:{i}", "", "选原版模板；可补 max_stack_size / rarity"])

    print(f"assets/create  : {n_assets} 文件")
    print(f"data/create    : {n_data} 文件（主资源）+ {n_gen} 文件（生成数据）")
    print(f"方块 {len(blocks)} 个 / 物品 {len(items)} 个 → {todo}")
    print("下一步：先跑 cargo horizon-mod check 看日志里哪些数据文件被跳过，再从 TODO 表挑 5-10 个方块填模板。")


if __name__ == "__main__":
    main()