#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""门禁：Security.md 版本与 workspace 版本一致性检查。

背景：2026-10-27 安全评测 M-5 发现 `docs/Security.md` 停在 v3.4.0，
而工作空间已是 v10.12.0——安全策略/VDP/功能矩阵与代码严重漂移。

判定：
- Security.md 头部声明的版本号 == Cargo.toml workspace.package.version  -> PASS
- 否则 FAIL（exit 1）
"""
import re
import sys
from pathlib import Path

# Windows GBK 控制台无法编码 ✅/❌ 等符号，会在判定已通过后抛
# UnicodeEncodeError 变成假红（G37 同类问题，2026-12-01 G28 处置时复现）。
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent.parent
CARGO = ROOT / "Cargo.toml"
# Task 20 P0 处置（2026-12-01）：安全策略文档自 a2d982b2 起已从
# `docs/Security.md` 移到仓库根 `SECURITY.md`（GitHub 标准位置，安全策略
# 才能在仓库首页被自动识别）。门禁此前仍指旧路径，导致长期假红。
# 现按「真实文档位置」判定，并保留旧路径作为兼容回退。
SECURITY_CANDIDATES = [ROOT / "SECURITY.md", ROOT / "docs" / "Security.md"]
SECURITY = next((p for p in SECURITY_CANDIDATES if p.is_file()), SECURITY_CANDIDATES[0])


def workspace_version():
    text = CARGO.read_text(encoding="utf-8", errors="replace")
    m = re.search(r'\[workspace\.package\]', text)
    if not m:
        return None
    # 在 workspace.package 段内找 version
    seg = text[m.end():]
    seg = seg.split("\n\n", 1)[0]
    v = re.search(r'version\s*=\s*"([^"]+)"', seg)
    return v.group(1) if v else None


def security_doc_version():
    if not SECURITY.is_file():
        # Task 20（2026-12-01 验收）：两份候选文档都不存在时才判红。
        # 判定不变（仍为红牌/fail-closed），仅把缺失文件转成明确的失败原因。
        return None
    text = SECURITY.read_text(encoding="utf-8", errors="replace")
    # 匹配 "版本：vX.Y.Z" 或 "版本: vX.Y.Z"
    m = re.search(r"版本\s*[:：]\s*v?(\d+\.\d+\.\d+)", text)
    return m.group(1) if m else None


def main():
    print("=== 门禁：Security.md 版本与 workspace 版本一致性 ===")
    ws_ver = workspace_version()
    doc_ver = security_doc_version()
    print(f"  workspace.package.version = {ws_ver}")
    print(f"  {SECURITY.relative_to(ROOT).as_posix()} 版本头   = {doc_ver}")

    if not ws_ver:
        print("  ❌ 无法从 Cargo.toml 读取 workspace.package.version")
        return 1
    if not doc_ver:
        if not SECURITY.is_file():
            print(
                f"  ❌ FAIL：{SECURITY.relative_to(ROOT).as_posix()} 不存在"
                "（安全设计文档缺失；恢复该文档或重定向本门禁后重新验收）"
            )
            return 1
        print("  ❌ 安全策略文档未找到 `版本：vX.Y.Z` 头（文档漂移高风险）")
        return 1
    if ws_ver == doc_ver:
        print("  ✅ PASS：安全文档版本与工作空间版本一致")
        return 0
    print(f"  ❌ FAIL：安全文档版本 {doc_ver} 与工作空间版本 {ws_ver} 不一致（请更新 {SECURITY.relative_to(ROOT).as_posix()}）")
    return 1


if __name__ == "__main__":
    sys.exit(main())