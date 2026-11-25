#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""2026-11-25 文档治理：零引用过时文档批量归档工具（TW 评测收尾落地）。

规则：
  - 候选 = docs/assessment 零入度（未归档、非 prompt/spec）+ docs/评估/* + docs 根零入度且
    mtime <= 2026-09-30 的非核心文档。
  - 候选的 basename 若被仓库任何其他文本文件（md/rs/py/sh/yml/toml/json/js/ps1/sql/txt）
    引用，则**保留原位**（它们是证据链/规格链的一部分）。
  - 零引用候选才归档：移动到 docs/assessment/archive/ 或 docs/archive/，并插入存档声明。
  - 不改写任何正文、不生成新证据（遵守 legacy-citation-ledger 铁律）。

用法：
    python scripts/archive-zero-inbound-docs.py            # dry-run
    APPLY=1 python scripts/archive-zero-inbound-docs.py    # 执行
"""
from __future__ import annotations

import datetime
import io
import os
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSESS = ROOT / 'docs' / 'assessment'
ARCHIVE = ASSESS / 'archive'
EVAL_DIR = ROOT / 'docs' / '评估'
DOCS_ARCHIVE = ROOT / 'docs' / 'archive'

BANNER_ASSESS = (
    "> **📦 历史存档（2026-11-25 文档治理批量归档）**：本报告为历史评测/交付记录，"
    "当前无任何文档或代码引用（零引用），且内容已被后续版本报告取代。"
    "**不作为当前审计证据来源**；完整清单见 `2026-10-29-legacy-citation-ledger.md`。引用本报告时请使用归档路径。\n"
)
BANNER_DOCS = (
    "> **📦 历史存档（2026-11-25 文档治理批量归档）**：本文档当前无任何引用（零引用）且内容已过时，"
    "由新版文档取代。保留仅作历史参考，**不作为当前文档入口**；入口见 `docs/README.md`。\n"
)

LINK_RE = re.compile(r'\[([^\]]*)\]\(([^)]+)\)')


def collect() -> list[Path]:
    files = []
    for base in [ROOT, ROOT / 'docs']:
        if base.is_dir():
            files.extend(sorted(base.rglob('*.md')))
    return [p for p in files if not any(s in p.parts for s in ('.git', 'target', 'node_modules'))]


def main() -> int:
    apply = os.environ.get('APPLY') == '1'
    all_md = collect()
    rel_of = {p: p.relative_to(ROOT).as_posix() for p in all_md}
    inbound = {rel_of[p]: 0 for p in all_md}
    for p in all_md:
        try:
            lines = p.read_text(encoding='utf-8', errors='replace').splitlines()
        except OSError:
            continue
        in_fence = False
        for ln in lines:
            if re.match(r'^```', ln):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            for m in LINK_RE.finditer(ln):
                url = m.group(2).strip()
                if re.match(r'^[a-zA-Z][a-zA-Z0-9+.\-]*:', url) or url.startswith('#'):
                    continue
                t = url.split('#', 1)[0].replace('\\', '/')
                if not t:
                    continue
                try:
                    rr = (p.parent / t).resolve().relative_to(ROOT).as_posix()
                except (ValueError, OSError):
                    continue
                if rr in inbound:
                    inbound[rr] += 1

    candidates: list[tuple[Path, Path, str]] = []
    for rel in sorted(rel_of.values()):
        if inbound[rel] > 0:
            continue
        name = os.path.basename(rel)
        if rel.startswith('docs/assessment/') and not rel.startswith('docs/assessment/archive/'):
            if re.search(r'(-prompt\.md$|-verification-spec\.md$)', name):
                continue
            candidates.append((ROOT / rel, ARCHIVE / name, BANNER_ASSESS))
        elif rel.startswith('docs/评估/'):
            candidates.append((ROOT / rel, DOCS_ARCHIVE / '评估' / name, BANNER_DOCS))
        elif rel.startswith('docs/') and '/' not in rel[len('docs/'):]:
            mt = datetime.date.fromtimestamp((ROOT / rel).stat().st_mtime)
            if mt <= datetime.date(2026, 9, 30) and name not in {
                'README.md', 'Security.md', 'api-contracts.md', 'API-STABILITY.md',
                'quickstart.md', 'sz-orm使用指南.md', 'sz-ormAPI参考.md', 'sz-orm学习路线图.md',
                'sz-orm架构设计.md', 'sz-orm与同类产品对比分析.md', 'sz-orm-engineering-practices.md',
                'glossary-zh-en.md', 'orphan-packages-registry.md', 'handoff-prompt-2026-11-02.md',
                'sz-orm-wsl2-docker-ci.md', 'wsl-docker-ci-guide.md', 'README.md',
                'migration-guide-sqlx.md', 'migration-guide-diesel.md', 'migration-guide-seaorm.md',
                'e2e-env-config.md', 'e2e-execution-guide.md', 'CHANGELOG.md',
            }:
                candidates.append((ROOT / rel, DOCS_ARCHIVE / name, BANNER_DOCS))

    # 全仓引用核查
    search: dict[str, str] = {}
    for p in ROOT.rglob('*'):
        if not p.is_file() or any(s in p.parts for s in ('.git', 'target', 'node_modules')):
            continue
        if p.suffix.lower() not in ('.md', '.rs', '.py', '.sh', '.yml', '.yaml', '.toml', '.json', '.js', '.ts', '.ps1', '.sql', '.txt'):
            continue
        try:
            search[str(p)] = p.read_text(encoding='utf-8', errors='replace')
        except OSError:
            continue

    to_archive, kept = [], []
    for src, dst, banner in candidates:
        base = src.name
        refs = [sp for sp, text in search.items() if sp != str(src) and base in text]
        if refs:
            kept.append((src, refs[:2]))
        else:
            to_archive.append((src, dst, banner))

    print(f'候选 {len(candidates)}；可归档 {len(to_archive)}；被引用保留 {len(kept)}')
    for src, refs in kept[:25]:
        print(f'  保留：{src.relative_to(ROOT).as_posix()}')

    if apply:
        ARCHIVE.mkdir(exist_ok=True)
        DOCS_ARCHIVE.mkdir(exist_ok=True)
        for src, dst, banner in to_archive:
            dst.parent.mkdir(parents=True, exist_ok=True)
            text = src.read_text(encoding='utf-8', errors='replace')
            if '2026-11-25 文档治理批量归档' not in text:
                text = banner + '\n' + text
            with io.open(dst, 'w', encoding='utf-8', newline='\n') as f:
                f.write(text)
            src.unlink()
        print(f'已归档 {len(to_archive)} 份')
    else:
        print('（dry-run：设 APPLY=1 执行）')
    return 0


if __name__ == '__main__':
    sys.exit(main())