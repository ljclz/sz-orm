# Task 18（F-20，2026-11-30 生产就绪整改）：文档版本线漂移检测。
#
# 修复前（红证据）：
# - STABILITY.md 适用范围仍写 v10.13.5（workspace 已是 11.0.0）；
# - packages/sz-orm-core/README.md 安装示例写 sz-orm-core = "1.0"
#   （crates.io 实际 10.13.5，workspace 11.0.0——用户照抄安装到远古版本）；
# - README.md 声称 Redis L2 "enabled by default"，但 sz-orm-core default
#   features 不含 redis（有配置承诺无行为）；
# - packages/sz-orm-python/README.md 写 pip install sz-orm、
#   packages/sz-orm-js/README.md 写 npm install @sz-orm/core——PyPI/npm
#   从未发布（独立 0.1.0 版本线仅 crates 侧），安装承诺不可兑现。
#
# 运行：pytest tests/test_doc_version_drift.py -v

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def workspace_version() -> str:
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    for line in cargo.splitlines():
        line = line.strip()
        if line.startswith("version ="):
            return line.split("=", 1)[1].strip().strip('"')
    raise AssertionError("workspace version not found in Cargo.toml")


def test_stability_scope_matches_workspace_version():
    version = workspace_version()
    text = (ROOT / "STABILITY.md").read_text(encoding="utf-8")
    assert f"适用范围：v{version}" in text, (
        f"STABILITY.md scope line must match workspace v{version}"
    )


def test_core_readme_install_version_is_not_v1():
    text = (ROOT / "packages" / "sz-orm-core" / "README.md").read_text(
        encoding="utf-8"
    )
    assert 'sz-orm-core = "1.0"' not in text, (
        "core README must not claim the pre-1.x-era install line"
    )
    # 安装承诺必须指向 crates.io 实际已发布的 minor（当前 10.13.x）——
    # workspace 11.0.0 尚未发布，声称 11.0 会让用户安装失败
    #（check-publish-consistency --check-crates-io 同口径）。
    assert 'sz-orm-core = "10.13"' in text, (
        'core README install example must target the published minor (10.13)'
    )


def test_readme_redis_l2_not_claimed_enabled_by_default():
    text = (ROOT / "README.md").read_text(encoding="utf-8")
    zh = (ROOT / "README.zh.md").read_text(encoding="utf-8")
    for label, body in (("README.md", text), ("README.zh.md", zh)):
        assert "Enabled by default" not in body, (
            f"{label}: Redis L2 must not be claimed enabled by default "
            "(sz-orm-core default features do not include redis)"
        )
        assert "默认启用" not in body, (
            f"{label}: Redis L2 默认启用声称必须移除（default features 不含 redis）"
        )


def test_python_readme_does_not_promise_unpublished_pypi_package():
    text = (ROOT / "packages" / "sz-orm-python" / "README.md").read_text(
        encoding="utf-8"
    )
    assert "pip install sz-orm" not in text, (
        "PyPI package has never been published; install promise must be "
        "replaced by a build-from-source instruction"
    )


def test_js_readme_does_not_promise_unpublished_npm_package():
    text = (ROOT / "packages" / "sz-orm-js" / "README.md").read_text(encoding="utf-8")
    assert "npm install @sz-orm/core" not in text, (
        "npm package has never been published; install promise must be "
        "replaced by a build-from-source instruction"
    )
