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

# 2) 显式供给 PYTHONHOME（与运行时探测同值，双保险；用户已设则尊重）。
#    BL-H7：venv 宿主布局下 sys.prefix=venv 根（无 Lib/encodings），PYTHONHOME
#    必须取安装根 sys.base_prefix，否则 init_fs_encoding 致命（EXIT=101 实锚）。
if [ -z "${PYTHONHOME:-}" ]; then
    PYTHONHOME="$("$PYTHON_BIN" -c 'import sys; print(sys.base_prefix)' 2>/dev/null)"
    if [ -n "$PYTHONHOME" ]; then
        export PYTHONHOME
        echo "PYTHONHOME auto-set to: $PYTHONHOME (sys.base_prefix)"
    fi
fi

# 3) Windows DLL 供给（BL-H7 第二臂）：pyo3 嵌入式测试二进制静态导入
#    pythonXY.dll，DLL 解析先于 main 执行——运行时注入救不了 STATUS_DLL_NOT_FOUND
#    （0xc0000135 实锚）。把 base_prefix（pythonXY.dll 所在目录）前置到 PATH，
#    加载器即可按 PATH 搜索命中；仅前置一次，幂等。
PYTHON_BASE_DIR="$("$PYTHON_BIN" -c 'import sys; print(sys.base_prefix)' 2>/dev/null)"
if [ -n "$PYTHON_BASE_DIR" ] && [ -d "$PYTHON_BASE_DIR" ]; then
    case ":$PATH:" in
        *":$PYTHON_BASE_DIR:"*) ;;
        *) export PATH="$PYTHON_BASE_DIR:$PATH"
           echo "PATH prepended for pythonXY.dll resolution: $PYTHON_BASE_DIR" ;;
    esac
fi

# 4) 跑 lib 测试（39 既有 + 1 test_support 自测）
PROFILE_FLAG=""
if [ "${1:-}" = "--release" ]; then
    PROFILE_FLAG="--release"
fi

cargo test -p sz-orm-python --lib $PROFILE_FLAG
