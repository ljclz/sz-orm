# E14-TAIL 批 2 回执 — unwrap 存量治理（2026-12-31 总控接手收编）

> 承接：蓝图对账表 E14-TAIL（unwrap 存量分批治理）；批1 = `e14-tail-unwrap-存量治理批1.md`（生产面 249→192）。
> 执行会话：unwrap-batch2 子代理（Owner「多派子代理」授权，句柄在案）**因 API 限流死亡于替换完成后、报告/提交前**——替换面完整留在工作树，总控（sess_6740ad73）接手验证收编。限流死亡事实与 4 句柄留账见 CLAIMS 2026-12-31 总控派发批条目。

## 一、批 2 范围与替换面

- **文件 22 个**（19 src + 3 既有脏区文件沿用）：adaptive/param_tuner、agent/plan_execute、audit/lineage×2、core/degradation、core/dependency_graph、core/tenant_quota_rls、core/warmup_trigger、crypto/pqc/degradation_manager、crypto/pqc/exec×4、macros/derive（格式化沿改）、masking/dynamic_masking、query-builder/lib（格式化沿改）、queue/cdc×3、rw/auto_failover×2、core/access_control（格式化沿改）、core/tests×2（clippy 格式化沿改）。
- **替换形态**（与批1 同配方，机械语义等价）：`lock()/write()/read().expect("…poisoned")` → `.unwrap_or_else(std::sync::PoisonError::into_inner)` 为主；伴生 clippy 格式化（`format!` 内联参数、`replace(" ",' ')`、assert 消息内联）。
- **生产面 unwrap/expect 净变化：−145 处**（逐文件明细见 §三；19 个净减文件合计，3 个格式化沿改文件 0 净变）。

## 二、验证证据（全部本机实测，CARGO_TARGET_DIR=D:/cargo-target-ctrl）

| 验证 | 命令 | 结果 |
|---|---|---|
| 编译 | `cargo check -p sz-orm-core --lib` | EXIT=0（1m11s） |
| clippy | `cargo clippy -p sz-orm-macros -p sz-orm-core -p sz-orm-query-builder --all-targets -- -D warnings` | EXIT=0（6m55s） |
| 测试 | core lib 2943 / crypto 142 / queue 82 / rw 116 / masking 239 / audit 77 / adaptive 194 / query-builder 127 / macros 135 / access_control 22 / blackhat+partial 12 | 全部 **0 failed** |
| 防线门禁 | `python -I -X utf8 scripts/check-unwrap-new.py` | **PASS**（基线刷新后五级全过） |

## 三、逐文件净变化（unwrap/expect 计数，HEAD→批2）

| 文件 | 前→后 | 净 |
|---|---|---|
| crypto/pqc/exec/key_rotation.rs | 26→8 | −18 |
| crypto/pqc/exec/executor.rs | 25→8 | −17 |
| rw/auto_failover/manager.rs | 28→12 | −16 |
| queue/cdc/checkpoint.rs | 22→13 | −9 |
| rw/auto_failover/split_brain.rs | 9→0 | −9 |
| queue/cdc/downstream.rs | 13→5 | −8 |
| audit/lineage/end_to_end.rs | 8→1 | −7 |
| audit/lineage/tracker.rs | 22→16 | −6 |
| core/degradation.rs | 36→30 | −6 |
| crypto/pqc/degradation_manager.rs | 11→5 | −6 |
| crypto/pqc/exec/baseline_tracker.rs | 18→12 | −6 |
| crypto/pqc/exec/agility_switcher.rs | 9→4 | −5 |
| agent/planner/plan_execute.rs | 12→6 | −6 |
| adaptive/param_tuner.rs | 8→3 | −5 |
| queue/cdc/dedup.rs | 5→0 | −5 |
| core/dependency_graph.rs | 4→0 | −4 |
| core/tenant_quota_rls.rs | 44→40 | −4 |
| core/warmup_trigger.rs | 5→1 | −4 |
| masking/dynamic_masking.rs | 6→2 | −4 |
| （3 个格式化沿改文件） | — | 0 |
| **合计** | | **−145** |

## 四、基线刷新（--allow-growth 带理由登记）

防线门禁刷新被增长拦截一次（LOW 291→292 增长性），按 `--allow-growth` 重设。**增长性来源逐项核真（非 unwrap 批2 引入）**：

- **CRITICAL +1（406→407）/ MEDIUM +53**：两个 untracked 测试文件 `sz-orm-postgis/tests/wrapper_dispatch_test.rs`（panic! ×1、unwrap/expect ×16）与 `sz-orm-timeseries/tests/wrapper_dispatch_test.rs`（unwrap/expect ×37）——N2 补测批（受控窗产物）尚未入库的工作树文件。
- **MEDIUM +16 / LOW +1（基线时点既有漂移）**：c02ec88c（N2 search 批，2026-12-31 入库）新增 tests/extensions_gap_test.rs 含 16 处 unwrap/expect——入库时未随批刷新基线（该批流程缺口，登记防复发：**新增测试文件的批须同批刷新基线或明示增长理由**）。
- 净效果：HIGH **15046→14895（−151，治理成效）**；CRITICAL 406→407、MEDIUM 1924→1993、LOW 291→292（全部为新测试面 MEDIUM 级与 1 处测试 panic!，生产面 CRITICAL 维持 0）。

## 五、遗留与衔接

- E14-TAIL 整行维持 **open**（存量分批未完：生产面 249→192→约 47 的口径换算见批1 §一；剩余 Top 文件=pool.rs 218/integration_* 测试面为主，生产面大头已清）。
- N2 两个 untracked 测试文件归属其窗（总控不代打包）；其入库时须携带本报告 §四 的基线已刷新事实。
- B5 变异/红队收口两线因限流死亡零产物，维持 BL-D1/C1/C2 排队，候重派。

## 六、证据锚（file:line）

- 替换形态实锚：`packages/sz-orm-core/src/degradation.rs:281`（`unwrap_or_else(std::sync::PoisonError::into_inner)` 替换 `expect("cache lock poisoned")`）；`packages/sz-orm-rw/src/auto_failover/manager.rs:141`（write 臂同型）。
- 计数核真锚：`scripts/unwrap-baseline.json:7-12`（counts 段 HIGH 14895/CRITICAL 407/MEDIUM 1993/LOW 292，git_head=5a9fda2a）；`scripts/check-unwrap-new.py:200`（五级扫描主循环）；`scripts/unwrap_audit.py:110-119`（MEDIUM=测试文件 unwrap/expect 分级规则）。
- 增长来源锚：`packages/sz-orm-postgis/tests/wrapper_dispatch_test.rs:117`（untracked panic! 唯一 CRITICAL 增量）；c02ec88c（N2 search 批 commit，tests/extensions_gap_test.rs 新增 16 处 unwrap/expect——M+16/L+1 既有漂移源）。
- 门禁自检锚：`docs/audit/unwrap_baseline_2026-12-31.md:1`（unwrap_audit.py 本轮生成报告，C407/H15031→批2 后 H14895）。
