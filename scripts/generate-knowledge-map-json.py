#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成机器可读知识图谱 docs/knowledge-map.json（节点/边数组）。

数据源（全部来自仓库实况，禁止手写数字）：
  - Cargo.toml workspace members + 各包 Cargo.toml 内部依赖 → crate 节点与 depends_on 边
  - packages/sz-orm-core/src/db_type.rs 的 DbType 枚举 → 方言节点
  - AGENTS.md 门禁清单表 → 门禁节点
  - docs/adr/*.md → ADR 节点
  - docs/assessment/*dialect-matrix* / *deep-differential* → 深度差分站节点
  - 核心用户文档 → 文档节点；CHANGELOG → 版本线摘要

用法：
    python scripts/generate-knowledge-map-json.py            # 生成/刷新 docs/knowledge-map.json
    python scripts/generate-knowledge-map-json.py --check    # 校验落盘文件是否与仓库实况一致
                                                             # （G12 新鲜度检查用；不一致退出 1）

防腐机制（2026-11-25）：本图谱是**生成物**而非手写文档——
  Cargo members / 内部依赖 / DbType 方言 / AGENTS 门禁表 / docs/adr 任一变化后，
  重新生成的结果会与落盘文件不一致，G12 即红牌，重跑本脚本（不带 --check）即可刷新。
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "knowledge-map.json"

# Windows GBK 控制台下 print emoji 会抛 UnicodeEncodeError，导致 G12 假红；统一为 UTF-8 输出。
if sys.stdout.encoding and sys.stdout.encoding.lower() not in ("utf-8", "utf8"):
    try:
        sys.stdout.reconfigure(encoding="utf-8")
    except AttributeError:
        pass


def read(p: Path) -> str:
    return p.read_text(encoding="utf-8", errors="replace")


def ws_members() -> list[str]:
    cargo = read(ROOT / "Cargo.toml")
    block = cargo.split("members", 1)[1].split("]", 1)[0]
    return re.findall(r'"([^"]+)"', block)


def crate_deps(member: str, members: set) -> list[str]:
    p = ROOT / member / "Cargo.toml"
    if not p.exists():
        return []
    text = read(p)
    deps = set()
    for m in re.finditer(r"(sz-orm-[a-z0-9-]+)", text):
        name = m.group(1)
        if name != member and name in members:
            deps.add(name)
    return sorted(deps)


DIALECT_DISPLAY = {
    "MySql": "MySQL", "PostgreSql": "PostgreSQL", "Sqlite": "SQLite",
    "SqlServer": "SQL Server", "Db2": "DB2", "SapHana": "SAP HANA",
    "Szrsql": "SzRSQL", "MongoDb": "MongoDB", "VectorDb": "VectorDB",
    "PureJsDb": "PureJsDb", "CockroachDb": "CockroachDB", "YugabyteDb": "YugabyteDB",
    "GaussDB": "openGauss",
}
# feature 门控方言（README 口径：22 默认 + 7 门控）
CFG_GATED = {"CockroachDb", "YugabyteDb", "Snowflake", "Redshift", "Informix", "SapHana", "Firebird"}


def dialects() -> list[tuple[str, str, bool]]:
    """返回 [(变体名, 展示名, 默认启用)]，从 db_type.rs 的 DbType 枚举提取。"""
    text = read(ROOT / "packages" / "sz-orm-core" / "src" / "db_type.rs")
    m = re.search(r"pub enum DbType\s*\{(.*?)\n\}", text, re.S)
    if not m:
        return []
    variants = []
    for line in m.group(1).splitlines():
        vm = re.match(r"\s*([A-Z][A-Za-z0-9]+)\s*[,{]", line)
        if vm:
            variants.append(vm.group(1))
    return [(v, DIALECT_DISPLAY.get(v, v), v not in CFG_GATED) for v in variants]


def gates() -> list[tuple[str, str, str]]:
    """从 AGENTS.md 门禁清单解析 (编号, 名称, 命令摘要)。"""
    text = read(ROOT / "AGENTS.md")
    gates = []
    for line in text.splitlines():
        m = re.match(r"\|\s*(\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|", line)
        if m and m.group(1).isdigit():
            gates.append((m.group(1), m.group(2).strip(), m.group(3).strip()))
    return gates


def adrs() -> list[tuple[str, str]]:
    adr_dir = ROOT / "docs" / "adr"
    result = []
    for p in sorted(adr_dir.glob("*.md")):
        m = re.match(r"(\d{4})-(.+)\.md", p.name)
        if m:
            result.append((m.group(1), m.group(2).replace("-", " ")))
    return result


DIFF_SITES = [
    ("mysql", "MySQL", "2026-11-11-mysql-dialect-matrix.md", 17),
    ("postgres", "PostgreSQL", "2026-11-13-pg-dialect-matrix.md", 26),
    ("sqlite", "Sqlite", "2026-11-13-sqlite-dialect-matrix.md", 16),
    ("mssql", "SqlServer", "2026-11-19-mssql-deep-differential.md", 18),
    ("mariadb", "MariaDB", "2026-11-19-mariadb-deep-differential.md", 13),
    ("tidb", "TiDB", "2026-11-19-tidb-deep-differential.md", 13),
    ("clickhouse", "ClickHouse", "2026-11-19-clickhouse-deep-differential.md", 13),
    ("db2", "Db2", "2026-11-19-db2-deep-differential.md", 21),
    ("opengauss", "GaussDB", "2026-11-19-opengauss-deep-differential.md", 13),
    ("oracle", "Oracle", "2026-11-19-oracle-deep-differential.md", 28),
    ("dameng", "Dameng", "2026-11-20-dameng-deep-differential.md", 12),
    ("kingbase", "Kingbase", "2026-11-20-kingbase-deep-differential.md", 13),
    ("gbase", "GBase", "2026-11-20-gbase-deep-differential.md", 11),
]

CORE_DOCS = [
    ("docs/README.md", "文档索引"), ("docs/quickstart.md", "快速开始"),
    ("docs/sz-orm使用指南.md", "使用指南"), ("docs/sz-ormAPI参考.md", "API 参考"),
    ("docs/sz-orm架构设计.md", "架构设计"), ("docs/sz-orm学习路线图.md", "学习路线图"),
    ("docs/sz-orm与同类产品对比分析.md", "竞品对比"), ("docs/Security.md", "安全策略"),
    ("docs/API-STABILITY.md", "API 稳定性"), ("docs/api-contracts.md", "API 契约"),
    ("docs/sz-orm-engineering-practices.md", "工程实践与门禁"),
    ("docs/glossary-zh-en.md", "中英术语表"), ("docs/knowledge-map.md", "知识图谱（本图）"),
    ("docs/knowledge-map.json", "知识图谱（机器可读）"),
    ("CHANGELOG.md", "版本变更史"),
]

TOOLS = [
    ("scripts/gate.ps1", "本地门禁入口"), ("scripts/audit-verify.ps1", "审计证据验证"),
    ("scripts/check-doc-links.py", "G35 链接健康"), ("scripts/check-changelog-consistency.py", "G36 版本线"),
    ("scripts/archive-zero-inbound-docs.py", "零引用文档归档"), ("scripts/check-metrics-real.py", "G18 度量真实"),
    ("scripts/generate-knowledge-map-json.py", "本图谱生成器"),
]


def build_payload() -> dict:
    members = ws_members()
    member_set = set(members)
    ws_version = re.search(r'^version\s*=\s*"([^"]+)"', read(ROOT / "Cargo.toml"), re.M).group(1)
    nodes: list[dict] = []
    edges: list[dict] = []

    def node(nid: str, ntype: str, label: str, **props):
        nodes.append({"id": nid, "type": ntype, "label": label, **props})

    def edge(src: str, dst: str, etype: str, **props):
        edges.append({"source": src, "target": dst, "type": etype, **props})

    node("project:sz-orm", "project", "sz-orm（鲜视达 ORM）",
         version=ws_version, workspace_members=len(members),
         description="纯 Rust 异步 ORM 工作空间；ThinkORM 风格链式 API；37 道门禁 + 六环评测闭环")

    for member in members:
        node(f"crate:{member}", "crate", member,
             kind="lib" if member.startswith("packages/") else "entry")
        edge("project:sz-orm", f"crate:{member}", "contains")
    for member in members:
        for dep in crate_deps(member, member_set):
            edge(f"crate:{member}", f"crate:{dep}", "depends_on")

    for variant, display, default_on in dialects():
        nid = f"dialect:{variant}"
        node(nid, "dialect", display, default_enabled=default_on)
        edge(nid, "crate:packages/sz-orm-core", "implemented_in")
        edge("project:sz-orm", nid, "supports")

    for num, name, cmd in gates():
        nid = f"gate:G{num}"
        node(nid, "gate", f"G{num} {name}", command=cmd[:200])
        edge(nid, "project:sz-orm", "checks")

    for num, title in adrs():
        nid = f"adr:{num}"
        node(nid, "adr", f"ADR-{num} {title}")
        edge(nid, "crate:packages/sz-orm-core", "decides")

    display = {v: d for v, d, _ in dialects()}
    for eng, variant, report, tests in DIFF_SITES:
        nid = f"diff:{eng}"
        node(nid, "deep_differential", f"深度差分：{display.get(variant, variant)}",
             report=f"docs/assessment/{report}", matrix_tests=tests)
        edge(nid, f"dialect:{variant}", "verifies")

    for rel, label in CORE_DOCS:
        if (ROOT / rel).exists():
            nid = f"doc:{rel}"
            node(nid, "doc", label, path=rel)
            edge(nid, "project:sz-orm", "documents")

    for rel, label in TOOLS:
        if (ROOT / rel).exists():
            node(f"tool:{rel}", "tool", label, path=rel)
            edge(f"tool:{rel}", "project:sz-orm", "verifies_or_builds")

    return {
        "schema": "sz-orm.knowledge-map/1.0",
        "generated_for_version": ws_version,
        "node_count": len(nodes),
        "edge_count": len(edges),
        "node_types": sorted({n["type"] for n in nodes}),
        "edge_types": sorted({e["type"] for e in edges}),
        "nodes": nodes,
        "edges": edges,
    }


def diff_summary(existing: dict, fresh: dict) -> list[str]:
    """输出两份图谱的差异摘要（节点/边 id 级）。"""
    diffs = []
    old_nodes = {n["id"] for n in existing.get("nodes", [])}
    new_nodes = {n["id"] for n in fresh.get("nodes", [])}
    added_nodes = sorted(new_nodes - old_nodes)
    removed_nodes = sorted(old_nodes - new_nodes)
    if added_nodes:
        diffs.append(f"  新增节点 {len(added_nodes)}: {', '.join(added_nodes[:10])}")
    if removed_nodes:
        diffs.append(f"  缺失节点 {len(removed_nodes)}: {', '.join(removed_nodes[:10])}")
    old_edges = {(e["source"], e["target"], e["type"]) for e in existing.get("edges", [])}
    new_edges = {(e["source"], e["target"], e["type"]) for e in fresh.get("edges", [])}
    added_edges = sorted(new_edges - old_edges)
    removed_edges = sorted(old_edges - new_edges)
    if added_edges:
        diffs.append(f"  新增边 {len(added_edges)}: " + "; ".join(f"{a}->{b} ({t})" for a, b, t in added_edges[:5]))
    if removed_edges:
        diffs.append(f"  缺失边 {len(removed_edges)}: " + "; ".join(f"{a}->{b} ({t})" for a, b, t in removed_edges[:5]))
    for key in ("generated_for_version", "node_count", "edge_count"):
        if existing.get(key) != fresh.get(key):
            diffs.append(f"  {key}: 落盘={existing.get(key)} 实际={fresh.get(key)}")
    return diffs


def main() -> int:
    parser = argparse.ArgumentParser(description="生成/校验机器可读知识图谱")
    parser.add_argument("--check", action="store_true",
                        help="不写文件：比较 docs/knowledge-map.json 与当前仓库实况，不一致退出 1（G12 用）")
    args = parser.parse_args()

    payload = build_payload()

    if args.check:
        if not OUT.exists():
            print(f"❌ knowledge-map.json 不存在：{OUT}")
            return 1
        existing = json.loads(OUT.read_text(encoding="utf-8"))
        diffs = diff_summary(existing, payload)
        if diffs:
            print("❌ knowledge-map.json 已过时（与仓库实况不一致）：")
            for d in diffs:
                print(d)
            print("修复：python scripts/generate-knowledge-map-json.py")
            return 1
        print("✅ knowledge-map.json 与仓库实况一致")
        return 0

    OUT.write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"生成 {OUT}：{payload['node_count']} 节点 / {payload['edge_count']} 边")
    return 0


if __name__ == "__main__":
    sys.exit(main())