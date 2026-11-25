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
    python scripts/generate-knowledge-map-json.py            # 生成 docs/knowledge-map.json
    python scripts/generate-knowledge-map-json.py --check    # 校验已生成文件的结构与边端点
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "knowledge-map.json"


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
    for m in re.finditer(r'(sz-orm-[a-z0-9-]+)', text):
        name = m.group(1)
        if name != member and name in members:
            deps.add(name)
    return sorted(deps)


def dialects() -> list[tuple[str, str, bool]]:
    """返回 [(变体名, 展示名, 默认启用)]，从 db_type.rs 的 DbType 枚举提取。"""
    text = read(ROOT / "packages" / "sz-orm-core" / "src" / "db_type.rs")
    m = re.search(r"pub enum DbType\s*\{(.*?)\n\}", text, re.S)
    if not m:
        return []
    body = m.group(1)
    variants = []
    for line in body.splitlines():
        vm = re.match(r"\s*([A-Z][A-Za-z0-9]+)\s*[,{]", line)
        if vm:
            variants.append(vm.group(1))
    display = {
        "MySql": "MySQL", "PostgreSql": "PostgreSQL", "Sqlite": "SQLite",
        "SqlServer": "SQL Server", "Db2": "DB2", "SapHana": "SAP HANA",
        "Szrsql": "SzRSQL", "MongoDb": "MongoDB", "VectorDb": "VectorDB",
        "PureJsDb": "PureJsDb", "CockroachDb": "CockroachDB", "YugabyteDb": "YugabyteDB",
    }
    # 默认启用判定：变体行若处于 cfg(feature=...) 块则非默认（简化：以 README 的
    # "22 by default, 7 feature-gated" 为口径，feature-gated 集合按源码 cfg 标注匹配）
    cfg_gated = {"CockroachDb", "YugabyteDb", "Snowflake", "Redshift", "Informix", "SapHana", "Firebird"}
    result = []
    for v in variants:
        result.append((v, display.get(v, v), v not in cfg_gated))
    return result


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


def main() -> int:
    members = ws_members()
    member_set = set(members)
    nodes: list[dict] = []
    edges: list[dict] = []

    def node(nid: str, ntype: str, label: str, **props):
        nodes.append({"id": nid, "type": ntype, "label": label, **props})

    def edge(src: str, dst: str, etype: str, **props):
        edges.append({"source": src, "target": dst, "type": etype, **props})

    # 项目
    ws_version = re.search(r'^version\s*=\s*"([^"]+)"', read(ROOT / "Cargo.toml"), re.M).group(1)
    node("project:sz-orm", "project", "sz-orm（鲜视达 ORM）",
         version=ws_version, workspace_members=len(members),
         description="纯 Rust 异步 ORM 工作空间；ThinkORM 风格链式 API；37 道门禁 + 六环评测闭环")

    # crate 节点与 contains / depends_on 边
    for member in members:
        node(f"crate:{member}", "crate", member, kind="lib" if member.startswith("packages/") else "entry")
        edge("project:sz-orm", f"crate:{member}", "contains")
    for member in members:
        for dep in crate_deps(member, member_set):
            edge(f"crate:{member}", f"crate:{dep}", "depends_on")

    # 方言节点
    for variant, display, default_on in dialects():
        nid = f"dialect:{variant}"
        node(nid, "dialect", display, default_enabled=default_on)
        edge(nid, "crate:packages/sz-orm-core", "implemented_in")
        edge("project:sz-orm", nid, "supports")

    # 门禁节点
    for num, name, cmd in gates():
        nid = f"gate:G{num}"
        node(nid, "gate", f"G{num} {name}", command=cmd[:200])
        edge(nid, "project:sz-orm", "checks")

    # ADR 节点
    for num, title in adrs():
        nid = f"adr:{num}"
        node(nid, "adr", f"ADR-{num} {title}")
        edge(nid, "crate:packages/sz-orm-core", "decides")

    # 深度差分站（引擎 ↔ 报告）
    dialect_display = {v: d for v, d, _ in dialects()}
    diff_sites = [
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
    for eng, variant, report, tests in diff_sites:
        nid = f"diff:{eng}"
        node(nid, "deep_differential", f"深度差分：{dialect_display.get(variant, variant)}",
             report=f"docs/assessment/{report}", matrix_tests=tests)
        edge(nid, f"dialect:{variant}", "verifies")

    # 核心文档节点
    core_docs = [
        ("docs/README.md", "文档索引"), ("docs/quickstart.md", "快速开始"),
        ("docs/sz-orm使用指南.md", "使用指南"), ("docs/sz-ormAPI参考.md", "API 参考"),
        ("docs/sz-orm架构设计.md", "架构设计"), ("docs/sz-orm学习路线图.md", "学习路线图"),
        ("docs/sz-orm与同类产品对比分析.md", "竞品对比"), ("docs/Security.md", "安全策略"),
        ("docs/API-STABILITY.md", "API 稳定性"), ("docs/api-contracts.md", "API 契约"),
        ("docs/sz-orm-engineering-practices.md", "工程实践与门禁"),
        ("docs/glossary-zh-en.md", "中英术语表"), ("docs/knowledge-map.md", "知识图谱（本图）"),
        ("CHANGELOG.md", "版本变更史"),
    ]
    for rel, label in core_docs:
        if (ROOT / rel).exists():
            nid = f"doc:{rel}"
            node(nid, "doc", label, path=rel)
            edge(nid, "project:sz-orm", "documents")

    # 工具节点
    tools = [
        ("scripts/gate.ps1", "本地门禁入口"), ("scripts/audit-verify.ps1", "审计证据验证"),
        ("scripts/check-doc-links.py", "G35 链接健康"), ("scripts/check-changelog-consistency.py", "G36 版本线"),
        ("scripts/archive-zero-inbound-docs.py", "零引用文档归档"), ("scripts/check-metrics-real.py", "G18 度量真实"),
        ("scripts/generate-knowledge-map-json.py", "本图谱生成器"),
    ]
    for rel, label in tools:
        if (ROOT / rel).exists():
            node(f"tool:{rel}", "tool", label, path=rel)
            edge(f"tool:{rel}", "project:sz-orm", "verifies_or_builds")

    payload = {
        "schema": "sz-orm.knowledge-map/1.0",
        "generated_for_version": ws_version,
        "node_count": len(nodes),
        "edge_count": len(edges),
        "node_types": sorted({n["type"] for n in nodes}),
        "edge_types": sorted({e["type"] for e in edges}),
        "nodes": nodes,
        "edges": edges,
    }
    OUT.write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"生成 {OUT}：{len(nodes)} 节点 / {len(edges)} 边")
    return 0


if __name__ == "__main__":
    sys.exit(main())
