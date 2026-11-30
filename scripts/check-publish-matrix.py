#!/usr/bin/env python3
"""发布矩阵门禁（Task 17 / F-19，2026-11-30 生产就绪整改）。

问题背景：.github/workflows/publish.yml 的发布矩阵为手写 37 包清单——
73 个 workspace 成员只覆盖一部分（缺 sz-orm-oracle/sz-orm-mssql 等），
矩阵并行执行无依赖拓扑编排，包间依赖（如 macros → core）发布顺序不可控，
可选依赖包可能无法发布。

本脚本职责：
1. --check（默认）：校验 publish.yml 使用本脚本动态生成发布批次（禁止手写
   清单），且批次覆盖全部 publishable crate（publish 字段非 false）、按内部
   依赖拓扑分批合法。
2. --batches：输出拓扑批次 JSON（单行紧凑数组套数组），供 workflow 消费。
3. --self-test：内置夹具自测（拓扑排序/环检测/批次合法性），随门禁执行。

用法：
  python scripts/check-publish-matrix.py            # 门禁检查（退出码 0/1）
  python scripts/check-publish-matrix.py --batches  # 输出批次 JSON
  python scripts/check-publish-matrix.py --self-test

退出码：0 = 通过；1 = 失败（清单漂移/拓扑非法/环/缺包）。
"""

import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "publish.yml"
GENERATOR_MARKER = "check-publish-matrix.py"


def load_metadata():
    """cargo metadata --no-deps：workspace 包清单与内部依赖边。"""
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if out.returncode != 0:
        raise SystemExit("cargo metadata 失败: {}".format(out.stderr[:2000]))
    return json.loads(out.stdout)


def publishable_packages(meta):
    """publish 字段非 false 的包（cargo metadata: publish=[] 表示 publish=false，
    None/缺省表示允许 crates.io）。"""
    result = {}
    for pkg in meta["packages"]:
        pub = pkg.get("publish")
        if pub is None or (isinstance(pub, list) and len(pub) > 0):
            result[pkg["name"]] = pkg
    return result


def internal_edges(pkgs):
    """包名 → 内部（workspace 成员）普通依赖集合。"""
    names = set(pkgs)
    edges = {}
    for name, pkg in pkgs.items():
        deps = set()
        for dep in pkg.get("dependencies", []):
            if dep.get("name") in names and dep.get("kind") in (None, "normal"):
                deps.add(dep["name"])
        edges[name] = deps
    return edges


def topo_batches(pkgs, edges):
    """按拓扑层级分批：level(n) = 0（无内部依赖）或 1 + max(level(dep))。

    返回 (批次列表, 错误列表)。环检测：DFS 中遇到在栈内节点即环。
    """
    level = {}
    in_stack = set()
    errors = []

    def visit(node, stack):
        if node in level:
            return level[node]
        if node in in_stack:
            errors.append("依赖环: {}".format(" -> ".join(stack + [node])))
            return 0
        in_stack.add(node)
        deps = edges.get(node, set())
        if deps:
            dep_level = 0
            for dep in sorted(deps):
                dep_level = max(dep_level, visit(dep, stack + [node]) + 1)
            level[node] = dep_level
        else:
            level[node] = 0
        in_stack.discard(node)
        return level[node]

    for name in sorted(pkgs):
        visit(name, [])

    if errors:
        return [], errors
    batches = {}
    for name, lv in level.items():
        batches.setdefault(lv, []).append(name)
    return [sorted(batches[lv]) for lv in sorted(batches)], errors


def validate_batches(pkgs, edges, batches):
    """批次合法性：覆盖全部 publishable 包、不重复、依赖只在同批或更早批次。"""
    errors = []
    batch_of = {}
    for i, batch in enumerate(batches):
        for crate in batch:
            if crate in batch_of:
                errors.append("包 {} 出现在多个批次".format(crate))
            batch_of[crate] = i
    missing = sorted(set(pkgs) - set(batch_of))
    if missing:
        errors.append("发布矩阵缺少 publishable 包: {}".format(", ".join(missing)))
    extra = sorted(set(batch_of) - set(pkgs))
    if extra:
        errors.append("发布批次含非 publishable 包: {}".format(", ".join(extra)))
    for name, deps in edges.items():
        if name in batch_of:
            for dep in deps:
                if dep in batch_of and batch_of[dep] > batch_of[name]:
                    errors.append(
                        "拓扑非法: {}(batch {}) 依赖 {}(batch {}) 在更晚批次".format(
                            name, batch_of[name], dep, batch_of[dep]
                        )
                    )
    return errors


def run_self_test():
    """内置夹具自测：链式/菱形拓扑与环检测。"""
    ok = True

    # 夹具 1：链式 macros -> core -> sqlx + 独立 masking
    pkgs = {"macros": {}, "core": {}, "sqlx": {}, "masking": {}}
    edges = {"macros": set(), "core": {"macros"}, "sqlx": {"core"}, "masking": set()}
    batches, errs = topo_batches(pkgs, edges)
    errs += validate_batches(pkgs, edges, batches)
    order = [c for b in batches for c in b]
    good = (
        not errs
        and order.index("macros") < order.index("core") < order.index("sqlx")
        and len(batches) == 3
    )
    print("  [{}] 夹具 1（链式+独立包拓扑）: {}".format("OK" if good else "FAIL", batches))
    ok = ok and good

    # 夹具 2：环检测必须报错（节点集与边集必须一致，否则环不可达）
    pkgs_cycle = {"a": {}, "b": {}}
    edges_cycle = {"a": {"b"}, "b": {"a"}}
    _, errs2 = topo_batches(pkgs_cycle, edges_cycle)
    good2 = len(errs2) == 1 and "依赖环" in errs2[0]
    print("  [{}] 夹具 2（环检测）: {}".format("OK" if good2 else "FAIL", errs2))
    ok = ok and good2

    # 夹具 3：缺失包必须报错
    pkgs3 = {"macros": {}, "core": {}}
    edges3 = {"macros": set(), "core": {"macros"}}
    batches3, errs3 = topo_batches(pkgs3, edges3)
    errs3 += validate_batches(pkgs3, edges3, batches3[:-1] if batches3 else [])
    good3 = any("缺少 publishable 包" in e for e in errs3)
    print("  [{}] 夹具 3（缺包检测）: {}".format("OK" if good3 else "FAIL", errs3))
    ok = ok and good3

    return 0 if ok else 1


def cmd_check():
    print("=" * 60)
    print("  发布矩阵门禁（Task 17 / F-19）")
    print("=" * 60)
    errors = []

    if not WORKFLOW.is_file():
        print("  [FAIL] workflow 不存在: {}".format(WORKFLOW))
        return 1

    wf_text = WORKFLOW.read_text(encoding="utf-8", errors="replace")
    if GENERATOR_MARKER not in wf_text:
        errors.append(
            "publish.yml 未接入动态矩阵生成器（{}）——手写包清单会与 "
            "workspace 漂移（历史缺口：oracle/mssql 等未覆盖、无拓扑编排）".format(GENERATOR_MARKER)
        )
    else:
        meta = load_metadata()
        pkgs = publishable_packages(meta)
        edges = internal_edges(pkgs)
        batches, topo_errs = topo_batches(pkgs, edges)
        errors.extend(topo_errs)
        if not topo_errs:
            errors.extend(validate_batches(pkgs, edges, batches))
            total = sum(len(b) for b in batches)
            print(
                "  publishable 包: {} 个 / 拓扑批次: {} 批".format(total, len(batches))
            )
            for i, batch in enumerate(batches, 1):
                print("    batch {}: {}".format(i, ", ".join(batch)))

    print()
    if errors:
        for e in errors:
            print("  [FAIL] {}".format(e))
        print("=" * 60)
        print("  结果: FAIL（{} 项）".format(len(errors)))
        print("=" * 60)
        return 1
    print("  [OK] publish.yml 动态矩阵已接入，批次覆盖全部 publishable 包")
    print("=" * 60)
    print("  结果: PASS")
    print("=" * 60)
    return 0


def cmd_batches():
    meta = load_metadata()
    pkgs = publishable_packages(meta)
    edges = internal_edges(pkgs)
    batches, topo_errs = topo_batches(pkgs, edges)
    if topo_errs:
        for e in topo_errs:
            print(e, file=sys.stderr)
        return 1
    # 单行紧凑 JSON，供 GITHUB_OUTPUT 单值传递
    print(json.dumps(batches, separators=(",", ":")))
    return 0


def main():
    parser = argparse.ArgumentParser(description="发布矩阵门禁（F-19）")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--check", action="store_true", help="门禁检查（默认）")
    group.add_argument("--batches", action="store_true", help="输出拓扑批次 JSON")
    group.add_argument("--self-test", action="store_true", help="内置夹具自测")
    args = parser.parse_args()

    if args.self_test:
        return run_self_test()
    if args.batches:
        return cmd_batches()
    return cmd_check()


if __name__ == "__main__":
    sys.exit(main())
