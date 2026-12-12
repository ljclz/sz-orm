#!/usr/bin/env bash
# E12-python-debt CI 接线脚本：自动供给 Python 环境后跑 sz-orm-python lib 测试。
#
# 背景：pyo3 嵌入式解释器在 Windows/非标准安装位置需要 PYTHONHOME 指向安装根，
# 否则 init_fs_encoding 找不到 encodings 模块直接 Fatal（历史 gate.ps1 硬编码
# "C:\Program Files\python" 即为此坑）。v11.x 起 sz-orm-python 测试已内置
# 自动探测（build.rs 编译期 hint + src/test_support.rs 运行时兜底），本脚本
# 作为 CI 显式入口：环境缺失（PATH 无 python）时输出 SKIP 而非 FAIL。
#
# 用法：bash scripts/run-sz-orm-python-tests.sh [--release]
# 退出码：0 = 全绿或 SKIP；非 0 = 测试失败。
set -u

cd "$(dirname "$0")/.." || exit 1

# 1) 探测 python：PATH 直取，其次 setup-python 常见安装位置
PYTHON_BIN=""
for candidate in python python3 "${pythonLocation:-/nonexistent}/bin/python" "${pythonLocation:-/nonexistent}/python.exe"; do
    if command -v "$candidate" >/dev/null 2>&1; then
        PYTHON_BIN="$candidate"
        break
    fi
done

if [ -z "$PYTHON_BIN" ]; then
    echo "SKIP: no python interpreter on PATH — sz-orm-python tests require Python (pyo3 0.20, <=3.12)"
    exit 0
fi

echo "Using interpreter: $PYTHON_BIN ($("$PYTHON_BIN" --version 2>&1))"

# 2) 显式供给 PYTHONHOME（与运行时探测同值，双保险；用户已设则尊重）
if [ -z "${PYTHONHOME:-}" ]; then
    PYTHONHOME="$("$PYTHON_BIN" -c 'import sys; print(sys.prefix)' 2>/dev/null)"
    if [ -n "$PYTHONHOME" ]; then
        export PYTHONHOME
        echo "PYTHONHOME auto-set to: $PYTHONHOME"
    fi
fi

# 3) 跑 lib 测试（39 既有 + 1 test_support 自测）
PROFILE_FLAG=""
if [ "${1:-}" = "--release" ]; then
    PROFILE_FLAG="--release"
fi

cargo test -p sz-orm-python --lib $PROFILE_FLAG
