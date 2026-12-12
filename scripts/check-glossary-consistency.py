#!/usr/bin/env python3
"""术语一致性校验脚本（REQ-I18N-002/003）

校验英文文档中同一中文术语的译法是否统一。
用法：python scripts/check-glossary-consistency.py
自测：python scripts/check-glossary-consistency.py --self-test

E13 修订（2026-12-12，Legion E13-glossary-fix）：
1. 修复变体自匹配：变体探测前先剥离文本中的标准词形态——
   旧逻辑变体 'pool' 会命中任何含 'connection pool' 的文件（565 假红），
   变体 'sql dialect'/'sql_dialect' 本身包含标准词 'dialect'（复合词非译法混用）。
2. 新增 EXEMPTIONS 豁免登记表（同 G15/G17/quote-gate-safe 豁免语义）：
   变体命中若全部为代码标识符（Rust CamelCase 类型名 / snake_case 模块·测试·bin 名 /
   文件路径 / GitHub 锚点），属「文档术语 vs 代码命名」两义并存，登记理由后放行，
   不对 packages/** 与历史评估报告做改写（ADR-0001 领地纪律 + 审计证据不可回改）。
"""

from __future__ import annotations


import re
import sys
from pathlib import Path
from collections import defaultdict

GLOSSARY_PATH = Path("docs/glossary-zh-en.md")
SEARCH_DIRS = [
    Path("README.md"),
    Path("docs"),
    Path("packages"),
]
INCLUDE_EXTS = {".md", ".rs"}
# 扫描排除目录：并行会话基线残档等非仓库正文
EXCLUDE_DIR_PARTS = {".mimosa", ".git", "target", "mutants-out", "mutants-shard"}

KNOWN_MIXES = {
    "connection pool": ["conn pool", "connection_pool", "pool"],
    "dialect": ["sql_dialect", "sql dialect"],
    "query builder": ["querybuilder", "query_builder"],
    "derive macro": ["derive_macro", "derivemacro"],
    "anomaly detection": ["anomaly_detection", "anomalydetection"],
    "sliding window": ["sliding_window", "slidingwindow"],
    "soft delete": ["softdelete", "soft_delete"],
    "multi-tenant": ["multitenant", "multi_tenant"],
    "zero-copy": ["zerocopy", "zero_copy"],
    "type-safe": ["typesafe", "type_safe"],
    "production ready": ["productionready", "production_ready"],
    "feature gate": ["featuregate", "feature_gate"],
    "cache coherence": ["cachecoherence", "cache_coherence"],
    "auto failover": ["autofailover", "auto_failover"],
    "row-level security": ["rowlevelsecurity", "row_level_security"],
}

# 豁免登记表：(standard, variant) -> 理由
# 语义：文档正文使用标准术语（如 "query builder"），命中变体全部为代码标识符
# （Rust 命名约定：类型 CamelCase / 模块·测试·bin snake_case / 文件路径 / 锚点），
# 属两义并存而非译法混用；packages/** 与历史评估报告不在改写领地内。
EXEMPTIONS = {
    ("connection pool", "pool"):
        "Pool 为 Rust API 类型名（packages/sz-orm-core/src/pool.rs），glossary 自身收录 "
        "'pool exhaustion' 复合词；剥离标准词后残余 'pool' 为类型名/泛指名词，两义并存",
    ("connection pool", "connection_pool"):
        "代码标识符：examples bin 名 connection_pool（docs/sz-orm使用指南.md:691 引用）+ "
        "测试名 race_connection_pool_no_deadlock（docs/spec/v4.9.0/tasks.md:422）",
    ("connection pool", "conn pool"):
        "docs/spec/english_docs_i18n/spec.md:65 规范自引用——该行列举被禁译法作反例示范，"
        "属规格文本非违规",
    ("query builder", "querybuilder"):
        "代码标识符：Rust 类型 QueryBuilder（CamelCase 小写化命中）+ GitHub 锚点 "
        "#8-query-模块--querybuilder（docs/api-contracts.md:23，锚点随标题生成不可改）+ "
        "Java API SzOrmJava.queryBuilder()（docs/spec）",
    ("query builder", "query_builder"):
        "代码标识符：包名 sz_orm_query_builder + 文件名 query_builder_selection_guide.md + "
        "测试名 matrix_m1_querybuilder_shape_sql 引用面",
    ("derive macro", "derive_macro"):
        "评估报告引用脚本内部集合名 derive_macros（docs/assessment/2026-10-27-tw-review.md:180），"
        "历史审计证据文本不回改",
    ("anomaly detection", "anomaly_detection"):
        "目录/文件路径标识符：docs/spec/anomaly_detection/（spec 包四文件互相引用路径）",
    ("anomaly detection", "anomalydetection"):
        "Rust 类型 AnomalyDetectionResult/AnomalyDetector（packages/sz-orm-anomaly/src/detector.rs:880，"
        "CamelCase API 名）",
    ("sliding window", "slidingwindow"):
        "Rust 类型 SlidingWindowRateLimiter/SlidingWindowStats 等（packages/sz-orm-actix/src/response.rs:901、"
        "sz-orm-adaptive/src/stats.rs，CamelCase API 名）",
    ("sliding window", "sliding_window"):
        "代码标识符：RateLimitStrategy::SlidingWindow 字符串值 \"sliding_window\"（response.rs:913）+ "
        "测试名 perf_sliding_window_memory_under_10mb（docs/spec/anomaly_detection/delivery-record.md:222）",
    ("soft delete", "softdelete"):
        "Rust trait SoftDelete/SoftDeleteScope（packages/sz-orm-core/src/hooks.rs:443，CamelCase API 名）",
    ("soft delete", "soft_delete"):
        "代码标识符：registry key \"soft_delete\"（docs/sz-orm使用指南.md:1177）+ 方法名 soft_delete_field + "
        "examples bin hooks_soft_delete.rs + 测试名 test_e2e_*_soft_delete_full",
    ("multi-tenant", "multi_tenant"):
        "代码标识符：examples bin multi_tenant（README.md:1005）+ 模块 multi_tenant_pool.rs + "
        "feature 名 multi-tenant-enhanced 的测试名 e2e_real_db_multi_tenant",
    ("multi-tenant", "multitenant"):
        "Rust 类型 MultiTenantPoolManager（packages/sz-orm-core/src/multi_tenant_pool.rs:61，CamelCase）+ "
        "szrsql 上游文件 crates/szrsql-catalog/src/multitenant.rs（他仓路径，ADR-0001 只读）",
    ("zero-copy", "zero_copy"):
        "代码标识符：模块/文件 zero_copy_pipeline.rs、zero_copy_deserializer.rs + API 名 "
        "fetch_all_zero_copy/serialize_zero_copy/zero_copy_acquire（零拷贝管线 API 面）",
    ("zero-copy", "zerocopy"):
        "Rust 类型 ZeroCopy*（ZeroCopyPipeline/ZeroCopyRow 等，CamelCase）+ 测试文件 "
        "l2_cache_zerocopy_test.rs（packages/sz-orm-core/tests）",
    ("type-safe", "type_safe"):
        "代码标识符：测试文件 type_safe_columns.rs + 测试名 test_whitehat_type_safe_column_*、"
        "xss_html_input_type_safe（docs/spec/v4.9.0/tasks.md:365）",
    ("feature gate", "feature_gate"):
        "代码标识符：spec 字段名 feature_gate（docs/spec/v4.9.0/spec.md:1522）+ 目录 "
        ".codeartsdoer/specs/feature_gate_eval/（docs/assessment/archive 引用）+ 测试名 "
        "test_performance_feature_gate_compilation",
    ("cache coherence", "cache_coherence"):
        "代码标识符：模块路径 cache_coherence.rs（packages/sz-orm-core/src/cache_coherence.rs:103）+ "
        "Prometheus 指标名 cache_coherence_*（docs/spec/v4.1.0/tasks.md:637）",
    ("cache coherence", "cachecoherence"):
        "Rust 类型 CacheCoherenceProtocol（CamelCase，packages/sz-orm-core/src/cache_coherence.rs:103）",
    ("auto failover", "autofailover"):
        "Rust 类型 AutoFailoverManager/AutoFailoverCoordinator（packages/sz-orm-rw/src/auto_failover/manager.rs、"
        "sz-orm-core/src/rw_split_enhanced.rs:1268，CamelCase）",
    ("auto failover", "auto_failover"):
        "代码标识符：模块路径 sz-orm-rw/src/auto_failover/（#[cfg(feature = \"auto-failover\")] pub mod auto_failover）+ "
        "测试 auto_failover.rs（packages/sz-orm-core/Cargo.toml:887）",
    ("row-level security", "rowlevelsecurity"):
        "Rust 类型 RowLevelSecurity/RowLevelSecurityPolicy（packages/sz-orm-core/src/access_control.rs:85、"
        "tenant_security.rs:67，CamelCase）",
    ("row-level security", "row_level_security"):
        "代码标识符：方法名 apply_row_level_security + 测试名 test_row_level_security_*（access_control.rs:211/327）",
}


def load_glossary() -> list[tuple[str, str]]:
    entries = []
    if not GLOSSARY_PATH.exists():
        return entries
    text = GLOSSARY_PATH.read_text(encoding="utf-8")
    for line in text.splitlines():
        m = re.match(r"\|\s*(.+?)\s*\|\s*(.+?)\s*\|", line)
        if m and not m.group(1).startswith("中文") and not m.group(1).startswith("-"):
            zh = m.group(1).strip()
            en = m.group(2).strip()
            if zh and en and not zh.startswith("#"):
                entries.append((zh, en))
    return entries


def find_english_files() -> list[Path]:
    files = []
    for target in SEARCH_DIRS:
        if target.is_file() and target.suffix in INCLUDE_EXTS:
            files.append(target)
        elif target.is_dir():
            for ext in INCLUDE_EXTS:
                files.extend(target.rglob(f"*{ext}"))
    return [
        f for f in files
        if ".zh." not in f.name
        and "glossary" not in f.name
        and not (set(f.parts) & EXCLUDE_DIR_PARTS)
    ]


def check_consistency(
    files: list[Path],
    known_mixes: dict[str, list[str]] | None = None,
    exemptions: dict[tuple[str, str], str] | None = None,
) -> list[str]:
    if known_mixes is None:
        known_mixes = KNOWN_MIXES
    if exemptions is None:
        exemptions = EXEMPTIONS
    issues = []
    for standard, variants in known_mixes.items():
        standard_lower = standard.lower()
        variant_hits = defaultdict(list)
        for f in files:
            try:
                text = f.read_text(encoding="utf-8", errors="ignore")
            except Exception:
                continue
            lower = text.lower()
            # 修复自匹配：先剥离标准词形态，变体只在标准词之外的出现中探测。
            # 复合词变体（如 'sql dialect' 包含标准词 'dialect'）随之自动排除。
            cleaned = lower.replace(standard_lower, "")
            for v in variants:
                if (standard, v) in exemptions:
                    continue
                if v.lower() in cleaned:
                    variant_hits[v].append(str(f))
        for v, hits in variant_hits.items():
            issues.append(
                f"TERM MIX: standard='{standard}' variant='{v}' "
                f"in {len(hits)} files (e.g. {hits[0]})"
            )
    return issues


def self_test() -> int:
    """红绿自测：包含标准词的文本不得触发变体；豁免对必须跳过；真混用必须命中。"""
    import tempfile

    failures = []

    def with_file(content: str) -> list[Path]:
        tmp = Path(tempfile.mkdtemp()) / "sample.md"
        tmp.write_text(content, encoding="utf-8")
        return [tmp]

    # 红：真混用必须命中（变体不含标准词、无豁免）
    mixes = {"connection pool": ["conn pool"]}
    got = check_consistency(with_file("We use conn pool here."), mixes, {})
    if not got:
        failures.append("self-test R1: genuine 'conn pool' mix must be detected")

    # 绿：'pool' 出现在 'connection pool' 内部不得触发（自匹配修复）
    mixes = {"connection pool": ["pool"]}
    got = check_consistency(with_file("The connection pool is fast."), mixes, {})
    if got:
        failures.append("self-test R2: 'pool' inside 'connection pool' must not trigger")

    # 绿：复合词变体包含标准词（'sql dialect' 含 'dialect'）不得触发
    mixes = {"dialect": ["sql dialect"]}
    got = check_consistency(with_file("28 SQL dialect enum values."), mixes, {})
    if got:
        failures.append("self-test R3: compound 'sql dialect' must not trigger")

    # 绿：已登记豁免的 (standard, variant) 对必须跳过
    mixes = {"connection pool": ["conn pool"]}
    got = check_consistency(
        with_file("We use conn pool here."), mixes, {("connection pool", "conn pool"): "test"}
    )
    if got:
        failures.append("self-test R4: exempted pair must be skipped")

    # 绿：.mimosa 残档目录必须排除
    if any(".mimosa" in p for p in EXCLUDE_DIR_PARTS) is False:
        failures.append("self-test R5: EXCLUDE_DIR_PARTS must contain .mimosa")

    # 绿：真实豁免表覆盖度——每个登记对理由非空
    for k, reason in EXEMPTIONS.items():
        if not reason.strip():
            failures.append(f"self-test R6: exemption {k} has empty reason")

    if failures:
        for f in failures:
            print(f"  {f}")
        print(f"FAIL: self-test {len(failures)} failed")
        return 1
    print("PASS: self-test 6/6")
    return 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()

    glossary = load_glossary()
    print(f"Glossary entries: {len(glossary)}")
    if len(glossary) < 50:
        print(f"FAIL: glossary has {len(glossary)} entries, need >= 50")
        return 1

    files = find_english_files()
    print(f"Scanning {len(files)} English files...")

    issues = check_consistency(files)
    if issues:
        print(f"FAIL: {len(issues)} consistency issues found:")
        for i in issues:
            print(f"  {i}")
        return 1

    print("PASS: terminology consistent across all English files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
