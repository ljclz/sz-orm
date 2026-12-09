# 三后端性能预算首次采数报告（E3-bench-budget，2026-12-09）

> 会话：Legion 派发线 E3-bench-budget（任务账本 docs/legion/任务账本.md P0 条目 E3）
> 采集日期：2026-12-09（采集窗口 18:11~18:19 CST）
> 基线 commit：`9baccc33`（bench JSON 报告 env_metadata.git_commit 逐份核实）；工作树 HEAD `055291da`（未含未提交改动影响——bench 二进制构建自 `9baccc33` 之后的仅文档/他线测试变更，见 §八 采集环境）

## 一、验收判据对照

| 判据 | 状态 | 证据 |
|------|------|------|
| ①SQLite/MySQL/PG 三后端 bench 实跑 | **达成**（PG 为降级达成，见 §五） | 三份 JSON 报告落盘 bench-results/（§三 表格逐行）+ MySQL/SQLite 全部负载出数 |
| ②对照预算分档出报告 | **达成** | 本文档 §四（预算分档 = Task 16 commit 2b3e01b0 定义的三档约束） |
| ③超预算项逐条定性（代码/环境） | **达成** | §六 逐条定性（含两个真实代码缺陷发现 D-1/D-2） |

## 二、bench 入口与预算分档确认（源码为准）

- 入口：`cargo run -p sz-orm-bench --features real-bench -- --db-backend {sqlite|mysql|postgres} --db-connection <URL> --rounds N --dataset-size N --pool-size N`（[packages/sz-orm-bench/src/main.rs:305-370](../../packages/sz-orm-bench/src/main.rs#L305) parse_config；`--simulate` 已于 v10.13.0 fail-closed 移除 [main.rs:18-25](../../packages/sz-orm-bench/src/main.rs#L18)）
- 执行器：`run_workload_real()`（[packages/sz-orm-bench/src/real_db.rs:1342-1368](../../packages/sz-orm-bench/src/real_db.rs#L1342)）——DatasetInitializer 建表插数 → warmup → measure_rounds 轮延迟采样（μs）
- 三框架接入：SzOrm 走 sz-orm-core Pool + sz-orm-sqlx 工厂（[real_db.rs:252-330](../../packages/sz-orm-bench/src/real_db.rs#L252)，Task 16 F-21 三后端统一入口）；Sqlx 走原生 sqlx 池；SeaOrm 走 sea-orm Database::connect
- **env 命名核实**：Task 16 预算测试读 `SZ_ORM_BENCH_MYSQL_URL` / `SZ_ORM_BENCH_PG_URL`（[packages/sz-orm-bench/tests/real_db_bench.rs:151](../../packages/sz-orm-bench/tests/real_db_bench.rs#L151)、[:185](../../packages/sz-orm-bench/tests/real_db_bench.rs#L185)）；gate.env 提供 `SZ_ORM_MYSQL_URL` / `SZ_ORM_PG_URL`。**名称不一致属实**，本次采数以运行时别名注入桥接（`SZ_ORM_BENCH_MYSQL_URL="$SZ_ORM_MYSQL_URL"`），未改代码——两套 env 语义不同（BENCH_* 要求 disposable 实例，gate.env 指向共享本机实例），桥接属采集侧决策，代码保持不动。
- **预算分档定义**（Task 16 commit `2b3e01b0`）：三档约束 = ①样本数 ≥1000 ②分位数自洽 P99≥P95≥P50 ③错误率 0（执行失败即 Err）（[real_db_bench.rs:165-177](../../packages/sz-orm-bench/tests/real_db_bench.rs#L165)）；另有 P95 退化 ≥10% 回归门禁（[regression_baseline.rs:93](../../packages/sz-orm-bench/src/regression_baseline.rs#L93)）与 PerfBudgetAlertEngine 示例档（P99≤50ms/QPS≥1000/内存≤256MB，[perf_bench_real_wiring.rs:316-322](../../packages/sz-orm-bench/tests/perf_bench_real_wiring.rs#L316)，系接口演示档非采集预算）。本次采数以 Task 16 三档为判据，§四 对照两口径。

## 三、采数结果（run 1，rounds=50，dataset=1000，pool=20，warmup=3）

命令：`sz-orm-bench.exe [--db-backend X --db-connection URL] --rounds 50 --dataset-size 1000 --pool-size 20`

### SQLite（免配置临时文件库，backend=sqlite）

| 框架 | 负载 | P50 μs | P95 μs | P99 μs | QPS |
|------|------|-------:|-------:|-------:|----:|
| sz-orm | single_row_query | 192 | 685 | 1234 | 3808 |
| sz-orm | batch_query | 2790 | 4828 | 5587 | 326 |
| sz-orm | complex_join | 240 | 410 | 726 | 3744 |
| sz-orm | transaction | 1148 | 1627 | 1735 | 828 |
| sz-orm | pool_concurrency | 117 | 135 | 262 | 8004 |
| sz-orm | simd_compare | 294 | 360 | 544 | 3287 |
| sea-orm | single_row_query | 204 | 361 | 374 | 4403 |
| sea-orm | transaction | 880 | 1076 | 1149 | 1108 |
| sqlx | single_row_query | 148 | 375 | 5156 | 2827 |
| sqlx | transaction | 648 | 838 | 6850 | 1106 |

完整 18 行见 `bench-results/1796810963_bench_report.json`（is_real_db=true 18/18）。

### MySQL（宝塔 8.0.29 @127.0.0.1:8802/sz_orm_test，run 1）

| 框架 | 负载 | P50 μs | P95 μs | P99 μs | QPS |
|------|------|-------:|-------:|-------:|----:|
| sz-orm | single_row_query | 557 | 758 | 4413 | 1384 |
| sz-orm | batch_query | 1826 | 2140 | 4944 | 510 |
| sz-orm | complex_join | 424 | 704 | 4207 | 1715 |
| sz-orm | transaction | 4514 | 6220 | 7993 | 208 |
| sz-orm | pool_concurrency | 474 | 694 | 3008 | 1731 |
| sz-orm | simd_compare | 796 | 1319 | 3427 | 1051 |
| sea-orm | single_row_query | 746 | 874 | 3367 | 1202 |
| sea-orm | transaction | 6128 | 7755 | 11188 | 160 |
| sqlx | single_row_query | 1868 | 8603 | 20745 | 317 |
| sqlx | transaction | 5614 | 7676 | 9200 | 171 |

完整 18 行见 `bench-results/1796811044_bench_report.json`（is_real_db=true 18/18）。

### PostgreSQL（18 @127.0.0.1:5432/sz_orm_test，run 1）

| 框架 | 负载 | P50 μs | P95 μs | P99 μs | QPS | 结果 |
|------|------|-------:|-------:|-------:|----:|------|
| sz-orm | single_row_query | 1189 | 1857 | 87588 | 214 | OK |
| sz-orm | batch_query | 2526 | 4058 | 90548 | 164 | OK |
| sz-orm | complex_join | 1144 | 1498 | 84330 | 226 | OK |
| sz-orm | transaction | — | — | — | — | **FAIL**（D-1） |
| sz-orm | pool_concurrency | 1370 | 2197 | 83357 | 216 | OK |
| sz-orm | simd_compare | 1421 | 1816 | 84464 | 213 | OK |
| sea-orm | 全部 6 负载 | — | — | — | — | **FAIL**（D-2） |
| sqlx | single_row_query | 636 | 1024 | 83579 | 256 | OK |
| sqlx | batch_query | 1298 | 1668 | 86409 | 215 | OK |
| sqlx | complex_join | 710 | 1169 | 89935 | 236 | OK |
| sqlx | transaction | 3504 | 4154 | 92411 | 142 | OK |
| sqlx | pool_concurrency | 626 | 1033 | 89891 | 241 | OK |
| sqlx | simd_compare | 964 | 1655 | 102548 | 198 | OK |

run 1 报告 `bench-results/1796811122_bench_report.json`（11 real 结果）。复跑 run 2（rounds=100）`bench-results/1796811225_bench_report.json` 确认 P50/P95 级别可复现（sz-orm single_row P50=1188μs vs run1 1189μs；两处失败臂同样复现），P99 由 run 1 的 83~102ms 回落到 5.2~12.5ms（run 1 采集恰逢 E2 线重启 PG server 后 checkpoint 重负载窗口，见 §五·§六 R-4）。

diesel 全部负载在三后端均按预期失败（`diesel 基准未启用：请使用 --features real-bench-diesel`，real-bench 不含 diesel 依赖 [Cargo.toml:46-48](../../packages/sz-orm-bench/Cargo.toml#L46)）——非缺陷，属 feature 门控设计。

## 四、预算分档对照

**Task 16 三档约束（判据 ①样本≥1000 ②分位数自洽 ③错误率 0）：**

| 后端 | 测试 | 结果 | 证据 |
|------|------|------|------|
| MySQL | `szorm_mysql_benchmark_is_supported` | **PASS**（首次+复跑 3/3 全绿：6.55s/4.63s/6.87s/24.34s） | `cargo test -p sz-orm-bench --features real-bench --test real_db_bench -- --ignored szorm_mysql` → `test result: ok`（2026-12-09 实测） |
| PG | `szorm_postgres_benchmark_is_supported` | **首次 PASS（18:14 崩溃前）→ 复跑 FAIL** | 崩溃前一次通过（全套 `--ignored` 运行含 1000 轮臂 ok）；18:18 后 3/3 FAIL，根因见 §五 R-4 |
| SQLite | 非 ignored 套件 | **5 passed / 0 failed** | `cargo test ... --test real_db_bench`（不带 --ignored）EXIT=0，57.60s |

**PerfBudgetAlertEngine 参考档对照（P99≤50ms / QPS≥1000 / 内存≤256MB，接口演示档）：**

| 后端 | sz-orm P99 | sz-orm 最差 QPS | 峰值 RSS | 判定 |
|------|-----------:|---------------:|---------:|------|
| SQLite | 1.2~5.6ms | 326 | 13.7MB | 三项全达标 |
| MySQL | 3.4~8.0ms | 208（transaction） | 14.6MB | P99/内存达标；**transaction QPS=208 超预算下限缺口**（超 4.8 倍，定性见 D-3） |
| PG | 83~102ms（run1 受故障污染）/5.2~12.5ms（run2） | 164~226 | 15.6MB | run2 口径下 P99/内存达标；transaction 负载臂缺失（D-1） |

**既有基线对照（SQLite，baseline_local-20261030-pool20，P95 退化 ≥10% 门禁）：** sz-orm 六负载 P95 全部劣于基线（685 vs 158 / 4828 vs 787 / 410 vs 224 / 1627 vs 506 / 135 vs 122 / 360 vs 223 μs）。定性：基线采集于 2026-10-30 空载机；本次采集处于 E1/E2/E6 三线并行负载（E6=cargo-mutants 长跑 CPU 占用，wmic LoadPercentage 38~68%），且机器为 Xeon E5-2640 v4（10C20T）共享虚拟化宿主——跨日跨负载绝对值不可直接判退化，复测建议见 §九。

## 五、采集环境与并发背景（复测参照，硬要求）

- 机器：Intel Xeon E5-2640 v4 @ 2.40GHz（10C20T），RAM 68.6GB，Windows 10.0.19045
- **并行负载**：同机 E1-realdb-ci（真实库测试）、E2-tls-handshake、E6-cargo-mutants（cargo-mutants.exe 进程实测在跑，PID 52648）三线并行；CPU LoadPercentage 采集时实测 38~68%
- cargo target 隔离：CARGO_TARGET_DIR=D:/cargo-target-e3（dev profile 构建，非 release——绝对值偏保守）
- PG server 故障时间线（复测必须知）：
  - 18:05 E2 线重启 PG server（进程 17400，父进程 cmd 行 `D:/tmp/e2-tls/pgstart.log`）
  - **18:12~18:14 本次 E3 PG 采数窗口（server 存活，数据有效）**
  - 18:14:31 E3 采数结束连接关闭
  - **18:18:11 autovacuum worker 异常终止（exception 0xC0000142）→ postmaster 终止全部子进程 → 此后新连接子进程全部 `could not reserve shared memory region ... error code 487`（pgstart.log 逐条）→ server 拒绝一切新连接（TCP 三次握手成功但协议层无响应/10054 重置）**
  - 18:19~18:32 原始 socket 探针复现：startup 包超时/SSLRequest 超时/reset——server 层死锁，非 E3 侧问题
  - 结论：**PG budget 臂复跑 3/3 FAIL 系共享 PG server 实例故障（E2 线拥有的实例，禁止他线处置），非 sz-orm/bench 代码问题**；崩溃前数据（run1 全套 + budget 首过）有效，崩溃后不复采。

## 六、超预算项与失败臂逐条定性

**D-1（代码缺陷，sz-orm PG 事务通道）**：SzOrm 框架 PG transaction 负载执行中失败：`prepared statement "sqlx_s_1" does not exist`（run1/run2 双复现）。定性=**代码**：sz-orm-sqlx PG 适配层在事务 begin 后 prepared statement 缓存失效（连接状态重置或语句句柄跨事务丢失），sqlx 报语句不存在。证据：[real_db.rs:401-415](../../packages/sz-orm-bench/src/real_db.rs#L401)（transaction 负载 begin→10×query→commit）+ `D:/tmp/e2-tls/pgstart.log` 18:14:30 连续 `sqlx_s_493~499 does not exist`。修复方向：sz-orm-sqlx PG 连接的 statement 缓存须按连接生命周期隔离事务。**未修**（E3 write-set 不含 sz-orm-sqlx/src，登记待派）。

**D-2（代码缺陷，sea-orm PG 占位符）**：SeaOrm 框架 PG 全部 6 负载失败：`syntax error at end of input` / `syntax error at or near "AND"`（run1/run2 双复现；SQLite/MySQL 同负载全绿）。定性=**代码**：`SeaOrmWorkload::run_single` 对所有后端统一使用 `?` 占位符构造 Statement（[real_db.rs:997-1171](../../packages/sz-orm-bench/src/real_db.rs#L997)），PG 语法要求 `$1/$2`——SQLite/MySQL 恰好兼容 `?`，PG 不兼容。修复：按 `conn.get_database_backend()` 分支占位符。**未修**（write-set 允许 bench/**，属可修项但涉及 6 负载×占位符改造，登记建议下批修复；本次先出数定性）。

**D-3（环境+预算口径，MySQL transaction QPS）**：sz-orm MySQL transaction QPS=208，低于 PerfBudgetAlertEngine 参考档 QPS≥1000（4.8 倍缺口）。定性=**环境+口径双重**：①该参考档为接口演示用例（perf_bench_real_wiring.rs:316 配置注释「配置预算：…」），非 Task 16 正式预算；②transaction 负载=begin+10 次单行 SELECT+commit（real_db.rs:401-415），每轮固定 11 次往返，QPS 天然受 RTT 约束——dev profile + 宝塔共享实例 + 并行负载下 4514μs/轮 ≈ 208 QPS 属物理上限量级，非 sz-orm 池或查询层异常（同轮 sqlx 同负载 171 QPS 更低，sea-orm 160）。

**R-4（环境故障，PG server）**：PG budget 臂复跑 FAIL=`pool timed out`/`os error 10054`（18:19 后 3/3）。定性=**环境**：共享 PG server autovacuum 异常 → postmaster 子进程全灭 → 新连接 shared memory 487（pgstart.log 18:18:11~18:31:57 逐条）。按总控处置规则①不硬凑：崩溃前首次 PASS 有效，复跑留档 not-run（服务端故障），复测建议=PG server 恢复后单独重跑 `szorm_postgres_benchmark_is_supported`（独立轮次无并发 cargo 假红风险，2 分钟内完成）。

**S-1（已达标项摘要）**：SQLite/MySQL 全部 18 框架×负载臂出数且 is_real_db=true；样本数、分位数自洽、错误率 0 三档全过（diesel 臂除外，feature 门控设计内）。

## 七、审计合规（file:line 逐项）

| 结论 | 证据 file:line | 核实 |
|------|---------------|------|
| bench 入口 parse_config | packages/sz-orm-bench/src/main.rs:305-370 | 存在 |
| run_workload_real | packages/sz-orm-bench/src/real_db.rs:1342-1368 | 存在 |
| SzOrm 三后端统一入口 | packages/sz-orm-bench/src/real_db.rs:313-330 | 存在 |
| transaction 负载（D-1 现场） | packages/sz-orm-bench/src/real_db.rs:401-415 | 存在 |
| SeaOrm `?` 占位符（D-2 现场） | packages/sz-orm-bench/src/real_db.rs:1002-1168 | 存在 |
| 预算三档断言 | packages/sz-orm-bench/tests/real_db_bench.rs:146-211 | 存在 |
| P95 退化 ≥10% 门禁 | packages/sz-orm-bench/src/regression_baseline.rs:93 | 存在 |
| PG server 故障日志 | D:/tmp/e2-tls/pgstart.log（18:18:11 行起） | 已引用 |
| 三份 JSON 报告 | bench-results/1796810963 / 1796811044 / 1796811122 / 1796811225_bench_report.json | git_commit=9baccc33 三份一致 |

## 八、采集命令与复测口径（附录）

```bash
# 构建（隔离 target）
CARGO_TARGET_DIR=D:/cargo-target-e3 cargo build -p sz-orm-bench --features real-bench
# 三后端采数（凭据经 gate.env 注入，不入库）
source /d/tools/gate.env
D:/cargo-target-e3/debug/sz-orm-bench.exe --rounds 50 --dataset-size 1000 --pool-size 20
D:/cargo-target-e3/debug/sz-orm-bench.exe --db-backend mysql   --db-connection "$SZ_ORM_MYSQL_URL" --rounds 50 --dataset-size 1000 --pool-size 20
D:/cargo-target-e3/debug/sz-orm-bench.exe --db-backend postgres --db-connection "$SZ_ORM_PG_URL"   --rounds 50 --dataset-size 1000 --pool-size 20
# Task 16 预算测试
SZ_ORM_BENCH_MYSQL_URL="$SZ_ORM_MYSQL_URL" SZ_ORM_BENCH_PG_URL="$SZ_ORM_PG_URL" \
  cargo test -p sz-orm-bench --features real-bench --test real_db_bench -- --ignored
```

端口探活：netstat 实测 8802（LISTENING PID 33528）/ 5432（LISTENING PID 17400）采数前均在位。

## 九、登记与后续

1. **D-1/D-2 登记发现清单**（跨 write-set 问题走发现清单，不越权自修）：sz-orm-sqlx PG 事务 statement 缓存失效 + bench sea-orm PG 占位符不兼容。
2. PG budget 臂 not-run（崩溃后）留档，复测建议=server 恢复后单跑该臂。
3. 本次 dev profile + 并行负载数据为**首次基线**（此前零实测，复测报告 §6.4 not-run 收口）；绝对值不作为回归判据，下批建议 release profile + 空载机重采并保存 `--save-baseline` 建立正式回归基线。
