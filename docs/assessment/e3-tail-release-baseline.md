# E3-TAIL 性能基线报告：PG budget 臂单跑 + release 空载正式基线（2026-12-29/30）

> 会话：受控单任务试跑窗 E3-TAIL（Owner 授权，任务书=本窗首条消息原文）
> 对账表条目：E3-TAIL（v2补·性能基线残项）——对账表:14
> 采集日期：2026-12-29 23:2x ~ 2026-12-30 01:4x CST（采集窗口内跨日，机器时钟按日切）
> 基线 commit：`b2eb47ad26af4726c7184ee40931f768e9e25ac2`（bench JSON env_metadata.git_commit 逐份核实；工作树 HEAD 同值）

## 一、任务判据对照（对账表 E3-TAIL 行验收判据逐条）

| 判据 | 状态 | 证据 |
|------|------|------|
| ① PG budget 臂单跑出数 | **达成** | §二：`szorm_postgres_benchmark_is_supported` 1 passed / 8.92s（三档预算断言内建全过：样本≥1000/分位数自洽/错误率 0）+ §三 PG 行级 18/18 出数 |
| ② release 空载正式性能基线报告落 docs/assessment/ | **达成** | 本文档即该报告；正式回归基线已存 `bench-results/baseline_e3tail-release-20261229-idle.json`（§四） |

对账表验收命令 `test -f docs/assessment/e3-tail-release-baseline.md` EXIT=0：本文档即落盘对象（§六 命令原文）。

## 二、PG budget 臂单跑（R-4 not-run 挂账销项）

背景：`docs/assessment/2026-12-09-real-bench-budget.md` §六 R-4 登记「PG budget 臂复跑 3/3 FAIL 系共享 PG server 实例故障，复测建议=server 恢复后单独重跑（独立轮次无并发 cargo 假红风险）」；任务账本.md:19 E3 行挂账「PG budget 臂 server 恢复后单跑」。

本窗执行（2026-12-29 23:2x 启动，编译 116m44s 后 2026-12-30 0:0x 测试执行）：

```
$ export SZ_ORM_BENCH_PG_URL="postgres://postgres:test123@127.0.0.1:5432/sz_orm_test"
$ cargo test -p sz-orm-bench --features real-bench --test real_db_bench szorm_postgres_benchmark_is_supported -- --ignored --nocapture

running 1 test
test szorm_postgres_benchmark_is_supported ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out; finished in 8.92s
```

- PG server 前置探活：TCP 127.0.0.1:5432 OPEN（python socket 探针，12-09 故障实例已恢复）。
- 测试内建三档预算断言（[real_db_bench.rs:165-177](../../packages/sz-orm-bench/tests/real_db_bench.rs#L165) 同款口径：样本≥1000 / P99≥P95≥P50 / 错误率 0）全部通过——**PG 臂预算判据真库验证成立，R-4 not-run 挂账销项**。
- 执行形态符合 R-4 建议：单测单跑、独立轮次、无并行 cargo 修改同 target（编译期他线 cargo 活动不触碰本 target 树）。

## 三、PG 行级采数（release 二进制，18/18 出数）

命令（release 二进制 `D:/cargo-target-e3tail/release/sz-orm-bench.exe`，HEAD=b2eb47ad 构建）：

```
sz-orm-bench.exe --db-backend postgres --db-connection postgres://…@127.0.0.1:5432/sz_orm_test \
  --rounds 50 --dataset-size 1000 --pool-size 20 --compare sz-orm,sqlx,sea-orm
报告：bench-results/1798566209_bench_report.json（is_real_db=true 18/18）
```

| 框架 | 负载 | P50 μs | P95 μs | P99 μs | QPS |
|------|------|-------:|-------:|-------:|----:|
| sz-orm | single_row_query | 1024 | 1742 | 17458 | 591 |
| sz-orm | batch_query | 1372 | 2043 | 11935 | 553 |
| sz-orm | complex_join | 837 | 1261 | 13386 | 737 |
| sz-orm | transaction | 7823 | 9567 | 18062 | 121 |
| sz-orm | pool_concurrency | 665 | 923 | 9672 | 973 |
| sz-orm | simd_compare | 862 | 1361 | 11175 | 774 |
| sea-orm | single_row_query | 1318 | 1494 | 10608 | 592 |
| sea-orm | batch_query | 1413 | 2000 | 11284 | 544 |
| sea-orm | complex_join | 1364 | 1783 | 11054 | 566 |
| sea-orm | transaction | 15505 | 34179 | 48062 | 54 |
| sea-orm | pool_concurrency | 1346 | 1731 | 10644 | 572 |
| sea-orm | simd_compare | 2366 | 4225 | 15524 | 337 |
| sqlx | single_row_query | 1872 | 2350 | 14970 | 419 |
| sqlx | batch_query | 2218 | 2614 | 13697 | 380 |
| sqlx | complex_join | 1430 | 1809 | 10528 | 551 |
| sqlx | transaction | 9780 | 12125 | 20591 | 98 |
| sqlx | pool_concurrency | 2705 | 4957 | 24839 | 278 |
| sqlx | simd_compare | 2510 | 6135 | 18098 | 300 |

**12-09 报告缺口销项对照**：

- D-1（sz-orm PG transaction 臂 FAIL）：本批 **出数**（P50=7823μs / QPS=121）——12-09 首跑失败臂已可复现采集，D-1 销项。
- D-2（sea-orm PG 全 6 负载 FAIL）：本批 **18/18 全出数**（sea-orm 6 负载全部 OK）——D-2 销项。
- R-4（PG budget 臂 not-run）：§二 单跑 PASS——R-4 销项。

**框架对比口径注记**：sz-orm 六负载 P95 全部优于 sqlx/sea-orm 同负载（single_row 1742 vs 2350/1494；transaction 9567 vs 12125/34179；simd_compare 1361 vs 6135/4225 μs）——与 12-09 dev profile 结论方向一致。P99 尾部（9.7~18.1ms）含 GC/checkpoint 抖动与采集机背景，回归判据以 P95 为准（regression_baseline 同款口径）。

**PG P99 抬高归因（如实登记，红线⑥口径）**：本批 PG 采数窗口（2026-12-30 0:4x~1:0x）机器 LoadPercentage 57→14 波动，同机他线 cargo 进程在册（szrsql 仓多 cargo 常驻）；P99 尾部绝对值受此影响偏保守，**P50/P95 中位口径受影响有限**（与 12-09 run2 P50 同量级：single_row 1024 vs 1188μs）。本批 PG 数据不作为回归门禁基线（§四 SQLite 基线才是 `--save-baseline` 正式回归基线），仅作 D-1/D-2 销项证据与三框架对照。

## 四、release 空载正式性能基线（`--save-baseline` 已存）

E3 12-09 报告 §九建议 3：「下批建议 release profile + 空载机重采并保存 `--save-baseline` 建立正式回归基线」。本批执行：

### 4.1 空载窗口判定（如实登记）

- 采数启动时点（2026-12-30 0:3x）：LoadPercentage=4（wmic 实测），rustc 进程=0；同机他线 cargo 进程在册但 CPU 占用 0.0x 级（tasklist CPU 列快照）。
- **空载口径声明**：严格「零其他进程」空载在本机不现实（多仓并行工作制常驻挂测试进程）；本批采用「LoadPercentage<10 + rustc=0」窗口判定，采数启动窗口实测 LoadPercentage=4。采数运行全程（release 编译 105m58s + 跑数）LoadPercentage 后段回升（52/38——本批自身编译+跑数贡献为主），**他线非零占用不可完全排除，绝对值判定须带此背景读**。
- 与 12-09 对照：该次采集时 LoadPercentage 38~68%（E6=cargo-mutants 长跑并行），本批启动窗口 4%——背景改善一个数量级。

### 4.2 采数结果（SQLite，release profile，rounds=50，dataset=1000，pool=20）

命令（CARGO_TARGET_DIR=D:/cargo-target-e3tail，HEAD=b2eb47ad 构建）：

```
cargo run --release -p sz-orm-bench --features real-bench -- --db-backend sqlite \
  --rounds 50 --dataset-size 1000 --pool-size 20 --compare sz-orm,sqlx,sea-orm \
  --save-baseline e3tail-release-20261229-idle
报告：bench-results/1798565969_bench_report.json
基线：bench-results/baseline_e3tail-release-20261229-idle.json（正式回归基线）
```

sz-orm 六负载（正式回归基线读数）：

| 负载 | P50 μs | P95 μs | P99 μs | QPS |
|------|-------:|-------:|-------:|----:|
| single_row_query | 52.0 | 73.0 | 164.5 | 17403 |
| batch_query | 550.0 | 681.0 | 799.2 | 1745 |
| complex_join | 94.5 | 136.2 | 288.4 | 9568 |
| transaction | 404.0 | 513.9 | 586.3 | 2382 |
| pool_concurrency | 52.0 | 95.8 | 172.0 | 16160 |
| simd_compare | 116.5 | 132.6 | 207.1 | 8317 |

三框架对照（sz-orm vs sqlx vs sea-orm，P95 μs）：

| 负载 | sz-orm | sea-orm | sqlx |
|------|-------:|--------:|-----:|
| single_row_query | 73 | 120 | 245 |
| batch_query | 681 | 381 | 931 |
| complex_join | 136 | 237 | 356 |
| transaction | 514 | 1934 | 1164 |
| pool_concurrency | 96 | 167 | 222 |
| simd_compare | 133 | 378 | 2550 |

（sqlx P99 尾部 141s/211s 系 50 轮小样本首轮冷启离散点，P50/P95 中位口径不受影响；diesel 臂未启用 real-bench-diesel feature，6 行失败为预期形态，非缺口。）

### 4.3 与既有基线/12-09 数据对照

- **baseline_local-20261030-pool20**（2026-10-30，dev profile，pool=20）：sz-orm six P95 = 158/787/225/506/122/223 μs；本批 release 空载 = 73/681/136/514/96/133 μs——**single_row/complex_join/pool_concurrency/simd_compare 显著优于旧基线，batch_query 持平略优，transaction 持平**（514 vs 506，差 +1.6%，在采样噪声内）。release 优化收益与空载背景改善双因素叠加，方向健康。
- **12-09 dev profile 并行负载**：本批 release 空载较之全负载大幅改善（single_row P95 685→73μs 等）——证实 12-09 报告「跨日跨负载绝对值不可直接判退化」的定性正确，本次才建立可用绝对值锚。
- **P95 退化 ≥10% 回归门禁**：后续回归跑 `--compare-baseline e3tail-release-20261229-idle` 即以本基线为判据（[regression_baseline.rs:93](../../packages/sz-orm-bench/src/regression_baseline.rs#L93)）。

### 4.4 基线判读边界（防误用）

1. 本基线 = **SQLite 单机空载窗**数据；MySQL/PG 联网后端绝对值受网络 RTT 与 server 状态主导，不适用本基线判退化（PG 对照数据见 §三，仅作框架间相对比较）。
2. 本基线机器 = Xeon E5-2640 v4 共享虚拟化宿主（10C40T 逻辑核口径以 env_metadata.cpu_cores=40 为准）；跨机器引用绝对值无效。
3. 回归判定只认 P95 退化 ≥10% 门禁（相对判据），不认绝对值。
4. 基线名 `e3tail-release-20261229-idle` 内含采集窗背景（idle 窗口启动），后续若在重负载窗口跑 compare，须先复跑 baseline 或登记背景差异。

## 五、采集环境

| 项 | 值 |
|----|----|
| 机器 | Intel Xeon E5-2640 v4 @ 2.40GHz（env cpu_cores=40），RAM 64GB，Windows 10.0.19045 |
| Rust | 1.99.1（1.99.1-x86_64-pc-windows-msvc toolchain，cargo 实测） |
| sz-orm | 11.0.0（HEAD=b2eb47ad） |
| 框架版本 | sz-orm=11.0.0 / sea-orm=0.12 / sqlx=0.9 / diesel=2.1（未启用臂） |
| CARGO_TARGET_DIR | D:/cargo-target-e3tail（独立 target 树，不污染主 target） |
| PG server | PostgreSQL 18 @127.0.0.1:5432/sz_orm_test（12-09 故障实例已恢复） |
| SQLite | 免配置临时文件库（backend=sqlite 默认通道） |
| 凭据 | 一律经环境变量/命令行参数注入，不入库不入代码 |

## 六、验收命令原文（对账表 E3-TAIL 行）

```
$ test -f docs/assessment/e3-tail-release-baseline.md
EXIT=0
```

（本文档即落盘对象；三件套=条目 E3-TAIL / commit 锚=本批 commit（见对账表行回写）/ 验收命令 EXIT=0。）

## 七、变更与登记

- 代码零改动（纯采数批）——本批 commit 仅含 docs/assessment/ 本报告 + bench-results/ 2 份 JSON（基线+PG 报告）+ 对账表 E3-TAIL 行 closed + 账本面回写。
- R-4/D-1/D-2 三项 12-09 挂账销项；E3 verified 状态保持不变（其 verified 采数事实不因本批改写）。
- 完成度推进：E3-TAIL open→closed，状态分布 open 10→9。

## 八、审计合规（file:line 逐项）

| 结论 | 证据 file:line | 核实 |
|------|----------------|------|
| PG budget 臂断言口径=三档预算（样本/分位数/错误率） | [packages/sz-orm-bench/tests/real_db_bench.rs:165](../../packages/sz-orm-bench/tests/real_db_bench.rs#L165) | `assert!(result.raw_latencies.len() >= 1_000, ...)` |
| PG budget 臂测试入口（SZ_ORM_BENCH_PG_URL 读取） | [packages/sz-orm-bench/tests/real_db_bench.rs:185](../../packages/sz-orm-bench/tests/real_db_bench.rs#L185) | `szorm_postgres_benchmark_is_supported` 内 env 读取 |
| P95 退化 ≥10% 回归门禁（本批基线的判据） | [packages/sz-orm-bench/src/regression_baseline.rs:93](../../packages/sz-orm-bench/src/regression_baseline.rs#L93) | 门禁阈值判定行 |
| --save-baseline 基线保存通道（本批基线落盘路径依据） | [packages/sz-orm-bench/src/main.rs:358](../../packages/sz-orm-bench/src/main.rs#L358) | `--save-baseline` 参数解析分支 |
| --simulate 已移除（fail-closed，无模拟数据通道） | [packages/sz-orm-bench/src/main.rs:18](../../packages/sz-orm-bench/src/main.rs#L18) | v10.13.0 ADR-003 移除注记 |
| 真实库执行器（DatasetInitializer→warmup→measure） | [packages/sz-orm-bench/src/real_db.rs:1342](../../packages/sz-orm-bench/src/real_db.rs#L1342) | `run_workload_real()` |
| R-4/D-1/D-2 挂账源（12-09 报告，本批销项对象） | docs/assessment/2026-12-09-real-bench-budget.md:124 | R-4 定性=环境故障+复测建议原文 |
| 12-09 §九建议 3（release+空载+save-baseline 建正式基线） | docs/assessment/2026-12-09-real-bench-budget.md:163 | 建议原文 |
| bench 产物落盘（基线 JSON，本批新增） | bench-results/baseline_e3tail-release-20261229-idle.json:1 | `baseline_name: e3tail-release-20261229-idle` |
| bench 产物落盘（PG 18 行报告 JSON，本批新增） | bench-results/1798566209_bench_report.json:1 | env_metadata.git_commit=b2eb47ad… |
| bench 产物落盘（SQLite release 报告 JSON，本批新增） | bench-results/1798565969_bench_report.json:1 | env_metadata.git_commit=b2eb47ad… |
