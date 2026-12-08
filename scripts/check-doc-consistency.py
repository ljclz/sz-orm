#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# 2026-10-27：`from __future__ import annotations` 使 `tuple[int, list[str]]`
# 等 3.9+ 注解在本机 Python 3.8 上延迟求值，门禁 12 可在本机执行（行为不变，
# CI 的 3.11+ 亦兼容）。
from __future__ import annotations

"""
SZ-ORM 文档与代码一致性校验脚本（门禁 12）

验证工程规范文档中的关键数据与实际代码是否一致：
- workspace 包数量
- 项目版本号
- Rust edition
- rust-version

用法：
    python scripts/check-doc-consistency.py          # 校验全部
    python scripts/check-doc-consistency.py --fix    # 自动修复文档
"""

import os
import re
import sys
from pathlib import Path
from typing import Optional

try:
    import tomllib
except ImportError:
    import tomli as tomllib

# 颜色输出
RED = "\033[31m" if sys.stdout.isatty() else ""
GREEN = "\033[32m" if sys.stdout.isatty() else ""
YELLOW = "\033[33m" if sys.stdout.isatty() else ""
RESET = "\033[0m" if sys.stdout.isatty() else ""

ROOT = Path(__file__).resolve().parent.parent
CARGO_TOML = ROOT / "Cargo.toml"
AGENTS_MD = ROOT / "AGENTS.md"
PRACTICES_MD = ROOT / "docs" / "sz-orm-engineering-practices.md"


def load_workspace_packages(cargo_toml: Path) -> tuple[int, list[str]]:
    """从 workspace Cargo.toml 解析包数量和包名列表。"""
    with open(cargo_toml, "rb") as f:
        data = tomllib.load(f)
    members = data.get("workspace", {}).get("members", [])
    # 统计实际存在的包（排除 target/）
    packages = []
    for member in members:
        full_path = ROOT / member
        if full_path.exists():
            packages.append(member)
    return len(packages), packages


def load_workspace_version(cargo_toml: Path) -> str:
    """从 workspace Cargo.toml 解析版本。"""
    with open(cargo_toml, "rb") as f:
        data = tomllib.load(f)
    return data.get("workspace", {}).get("package", {}).get("version", "unknown")


def load_workspace_edition(cargo_toml: Path) -> str:
    """从 workspace Cargo.toml 解析 edition。"""
    with open(cargo_toml, "rb") as f:
        data = tomllib.load(f)
    return data.get("workspace", {}).get("package", {}).get("edition", "unknown")


def load_workspace_rust_version(cargo_toml: Path) -> str:
    """从 workspace Cargo.toml 解析 rust-version。"""
    with open(cargo_toml, "rb") as f:
        data = tomllib.load(f)
    return data.get("workspace", {}).get("package", {}).get("rust-version", "unknown")


def extract_doc_value(filepath: Path, pattern: re.Pattern) -> Optional[str]:
    """从文档中提取匹配值。

    统一约定：pattern 为「(前缀)(值)」两捕获组，值取第 2 组；
    单捕获组的旧 pattern 取第 1 组（向后兼容）。
    """
    if not filepath.exists():
        return None
    text = filepath.read_text(encoding="utf-8")
    m = pattern.search(text)
    if not m:
        return None
    return m.group(2) if (m.lastindex and m.lastindex >= 2) else m.group(1)


def check_field(name: str, actual: str, doc_value: Optional[str], filepath: Path, fix: bool) -> bool:
    """检查单个字段的一致性。"""
    if doc_value is None:
        print(f"  {YELLOW}[WARN]{RESET} {name}: 文档中未找到（{filepath.name}）")
        return True  # 不阻断，但警告
    if actual == doc_value:
        print(f"  {GREEN}[OK]{RESET} {name}: {actual}")
        return True
    print(f"  {RED}[MISMATCH]{RESET} {name}: 实际={actual}, 文档={doc_value}")
    if fix:
        print(f"    → 自动修复为 {actual}")
    return False


def update_doc_value(filepath: Path, pattern: re.Pattern, new_value: str, label: str) -> bool:
    """更新文档中的值。

    仅替换第 2 个捕获组（旧值）的 span，保留匹配中的其余文本（前缀与尾随字符，
    如 `工作空间：71（` 的全角括号——2026-09-13 修复：旧实现用 `\\g<1>新值` 整段
    替换，会把未捕获的尾随字符一并吞掉，产生「7269 lib 包」这类损坏文本）。
    """
    if not filepath.exists():
        return False
    text = filepath.read_text(encoding="utf-8")

    def _sub(m: re.Match) -> str:
        if not (m.lastindex and m.lastindex >= 2):
            return m.group(0)
        g0 = m.group(0)
        start, end = m.span(2)
        off = start - m.start(0)
        return g0[:off] + new_value + g0[off + (end - start):]

    new_text, count = pattern.subn(_sub, text)
    if count > 0:
        filepath.write_text(new_text, encoding="utf-8")
        print(f"  {GREEN}[FIXED]{RESET} {label} in {filepath.name}")
        return True
    return False


def main():
    fix_mode = "--fix" in sys.argv

    print("=" * 50)
    print("  门禁 12：文档与代码一致性校验")
    print("=" * 50)

    # 从 Cargo.toml 读取实际值
    pkg_count, pkg_list = load_workspace_packages(CARGO_TOML)
    version = load_workspace_version(CARGO_TOML)
    edition = load_workspace_edition(CARGO_TOML)
    rust_version = load_workspace_rust_version(CARGO_TOML)

    print(f"\n  实际值（来自 Cargo.toml）：")
    print(f"    包数量: {pkg_count}")
    print(f"    版本: {version}")
    print(f"    Edition: {edition}")
    print(f"    Rust Version: {rust_version}")

    # 定义所有需要检查的字段
    checks = [
        # (字段名, 实际值, 文件, 匹配 pattern, 修复 pattern)
        # 统一约定：pattern 为「(前缀)(值)」两捕获组，修复时仅替换第 2 组
        ("版本号", version, AGENTS_MD,
         re.compile(r'(版本：)(\d+\.\d+\.\d+)'),
         re.compile(r'(版本：)(\d+\.\d+\.\d+)')),
        ("包数量", str(pkg_count), AGENTS_MD,
         re.compile(r'(工作空间：)(\d+)（'),
         re.compile(r'(工作空间：)(\d+)（')),
        ("项目版本", version, PRACTICES_MD,
         re.compile(r'(\*\*项目版本\*\*：v)(\d+\.\d+\.\d+)'),
         re.compile(r'(\*\*项目版本\*\*：v)(\d+\.\d+\.\d+)')),
        ("workspace 包数量", str(pkg_count), PRACTICES_MD,
         re.compile(r'(\D*?)(\d+) workspace 包'),
         re.compile(r'(\D*?)(\d+) workspace 包')),
        # R9（2026-10-27 TW 评测）：README 双语版本号纳入门禁——此前 G12 只查
        # AGENTS.md/engineering-practices，README 顶部版本漂移（10.12.0 vs 10.13.0）无门禁拦截
        ("README.md 顶部版本号", version, ROOT / "README.md",
         re.compile(r'(> v)(\d+\.\d+\.\d+)'),
         re.compile(r'(> v)(\d+\.\d+\.\d+)')),
        ("README.md 版本徽章", version, ROOT / "README.md",
         re.compile(r'(version-)(\d+\.\d+\.\d+)'),
         re.compile(r'(version-)(\d+\.\d+\.\d+)')),
        ("README.zh.md 顶部版本号", version, ROOT / "README.zh.md",
         re.compile(r'(> v)(\d+\.\d+\.\d+)'),
         re.compile(r'(> v)(\d+\.\d+\.\d+)')),
        ("README.zh.md 版本徽章", version, ROOT / "README.zh.md",
         re.compile(r'(version-)(\d+\.\d+\.\d+)'),
         re.compile(r'(version-)(\d+\.\d+\.\d+)')),
        # MSRV 声明一致性（2026-12-03 复测补漏）：原评估 P1「MSRV 声明失真」的同型回归——
        # Cargo.toml 因 sqlx 0.9 升到 1.94，README 已同步，但 AGENTS.md/CONTRIBUTING.md/
        # rust-toolchain.toml 注释仍写 1.81。此前本门禁只读取 rust-version 打印、不比对，
        # 导致文档失真仍全绿。
        ("AGENTS.md MSRV", rust_version, AGENTS_MD,
         re.compile(r'(rust-version = ")(\d+\.\d+)"'),
         re.compile(r'(rust-version = ")(\d+\.\d+)"')),
        ("CONTRIBUTING.md MSRV", rust_version, ROOT / "CONTRIBUTING.md",
         re.compile(r'(workspace `rust-version = ")(\d+\.\d+)"'),
         re.compile(r'(workspace `rust-version = ")(\d+\.\d+)"')),
        ("CONTRIBUTING.md 英文 MSRV", rust_version, ROOT / "CONTRIBUTING.md",
         re.compile(r'(Rust )(\d+\.\d+)(?=\+ \(edition 2021)'),
         re.compile(r'(Rust )(\d+\.\d+)(?=\+ \(edition 2021)')),
        ("rust-toolchain.toml 注释 MSRV", rust_version, ROOT / "rust-toolchain.toml",
         re.compile(r'(Cargo\.toml 的 rust-version = ")(\d+\.\d+)"'),
         re.compile(r'(Cargo\.toml 的 rust-version = ")(\d+\.\d+)"')),
    ]

    # 先做一轮检查
    all_ok = True
    fixed_any = False

    for name, actual, filepath, check_pattern, fix_pattern in checks:
        doc_value = extract_doc_value(filepath, check_pattern)
        if not check_field(name, actual, doc_value, filepath, fix_mode):
            all_ok = False
            if fix_mode and fix_pattern:
                if update_doc_value(filepath, fix_pattern, actual, name):
                    fixed_any = True
        elif doc_value is None:
            all_ok = False

    # 如果修复过，重新检查一轮
    if fixed_any:
        print(f"\n  重新校验修复结果...")
        all_ok = True
        for name, actual, filepath, check_pattern, _ in checks:
            doc_value = extract_doc_value(filepath, check_pattern)
            if not check_field(name, actual, doc_value, filepath, False):
                all_ok = False

    # 知识图谱新鲜度检查（2026-11-25 文档治理）：
    # docs/knowledge-map.json 是生成物（数据源：Cargo members/内部依赖、DbType 方言、
    # AGENTS 门禁表、docs/adr）。任一数据源变化而未重新生成即红牌，防止知识图谱腐烂。
    km_path = ROOT / "docs" / "knowledge-map.json"
    gen_path = ROOT / "scripts" / "generate-knowledge-map-json.py"
    if km_path.exists() and gen_path.exists():
        import subprocess
        proc = subprocess.run(
            [sys.executable, str(gen_path), "--check"],
            capture_output=True, text=True, encoding="utf-8", errors="replace",
            cwd=str(ROOT),
        )
        if proc.returncode != 0:
            all_ok = False
            print(f"\n  {RED}[FAIL]{RESET} 知识图谱过期：docs/knowledge-map.json 与仓库实况不一致")
            for line in proc.stdout.splitlines():
                print(f"    {line}")
            print(f"    修复: 运行 'python scripts/generate-knowledge-map-json.py' 重新生成")
        else:
            print(f"  {GREEN}[OK]{RESET} 知识图谱新鲜度：docs/knowledge-map.json 与仓库实况一致")

    # ---- 汇总 ----
    print(f"\n{'=' * 50}")
    if all_ok:
        print(f"  {GREEN}[PASS]{RESET} 文档与代码一致性校验通过")
        print(f"{'=' * 50}")
        return 0
    else:
        print(f"  {RED}[FAIL]{RESET} 文档与代码存在不一致，请同步更新文档")
        if not fix_mode:
            print(f"  提示: 运行 'python scripts/check-doc-consistency.py --fix' 自动修复")
        print(f"{'=' * 50}")
        return 12


if __name__ == "__main__":
    sys.exit(main())
