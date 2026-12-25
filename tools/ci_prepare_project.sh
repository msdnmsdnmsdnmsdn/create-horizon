#!/usr/bin/env bash
# CI 用：用官方模板生成一个带当前 Nightly [native] pin 的工程，再把本仓库 mod/ 的源码合进去。
# 用法: bash tools/ci_prepare_project.sh [目标目录，默认 .ci/project]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PROJ="${1:-$ROOT/.ci/project}"

rm -rf "$PROJ"
mkdir -p "$(dirname "$PROJ")"

# 目录名决定临时 id（只影响模板生成的 Cargo.toml 包名，随后会被 mod/Cargo.toml 覆盖）
cargo horizon-mod new "$PROJ" --template native --name "Create for Horizon"

# 把生成的 [native] 三段 pin（game / horizon / mixins）并入我们的 horizon-mod.toml
python3 - "$ROOT/mod/horizon-mod.toml" "$PROJ/horizon-mod.toml" <<'PY'
import re, sys
ours = open(sys.argv[1], encoding="utf-8").read()
gen = open(sys.argv[2], encoding="utf-8").read()
m = re.search(r"(?m)^\[native\][\s\S]*$", gen)
if not m:
    raise SystemExit("generated manifest has no [native] section")
# 去掉我们文件末尾说明注释块，再接上 [native]
ours = ours.split("# 注意：[native] 段")[0].rstrip()
open(sys.argv[2], "w", encoding="utf-8").write(ours + "\n\n" + m.group(0))
PY

rm -rf "$PROJ/src" "$PROJ/Cargo.toml"
cp -r "$ROOT/mod/src" "$ROOT/mod/Cargo.toml" "$PROJ/"

# 资源与数据（方块状态/模型/掉落表）也带进 CI 工程，让 check/build 一起验证
for dir in assets data; do
  if [ -d "$ROOT/mod/$dir" ]; then
    rm -rf "$PROJ/$dir"
    cp -r "$ROOT/mod/$dir" "$PROJ/"
  fi
done

echo "prepared $PROJ:"
cat "$PROJ/horizon-mod.toml"