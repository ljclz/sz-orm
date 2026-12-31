# BL-H4 / F11：L2 runner flaky 根因定位与稳定化 — 2026-12-31

> 对应账本：`docs/工程/蓝图对账表.md` §二 BL-H4（观察）/ `docs/legion/发现清单.md:19`（F11）。
> 结论：F11 不是单一 bug，而是**两类负载敏感测试 + 一层观测失明**叠加造成的「失败点漂移」；两部分测试根因已修，
> runner 回执已能自证失败位置，BL-H4 进入「稳定化后观察窗」。

## 一、现象复盘（为什么当时只能判"flaky"）

- F11 记录：2026-12-12 对 ce2ac5cb 两轮验证 FAIL 且**失败点漂移**——
  13:29 轮 `sz-orm-sharding --lib`、14:16 轮 `sz-orm-batch --test phantom1_wiring`、对拍轮 `sz-orm-core --test v62_perf_query`；
  三个点在本地复跑全绿（sharding 20 连跑、phantom1_wiring 6 连跑、v62_perf_query 2 连跑零失败）。
- 同期 runner 回执（`ci/receipts/` 20 份）**全部 FAIL**，其中 5 份是 runner 超时（EXIT=124），
  且**只有 1 份**（`ce2ac5cb4018…md`）在截断后的尾部留下了失败测试名
  （`error: test failed, to rerun pass -p sz-orm-batch --test phantom1_wiring`）——
  其余 19 份只看得到最后 3000 字符的编译/运行流水，看不到断言或 panic。
- 即：**失败点漂移一部分是真的（不同负载敏感点先后触发），一部分是观测面丢证据**（截断），
  只能按「负载/并发型 flaky」整体归档、本地复跑全绿佐证。

## 二、根因（三类，均落到具体代码）

### 根因 1：用墙钟时间做断言（load-sensitive）
- `packages/sz-orm-sharding/src/scatter.rs`（原 `test_broadcast_parallel_execution`）：
  3 个 shard 闭包各 `sleep(60ms)`，断言总耗时 `< 300ms`（串行 180ms）。并行正确时理论 ~60ms，
  但机器上同时跑变异测试 / 另一路 cargo 构建时，线程唤醒 + 调度延迟可把 60ms 拉到 >300ms → **假红**。
- `packages/sz-orm-core/tests/v62_perf_query.rs`（`sql_build_throughput_real`）：
  循环 50 万次 `build_select_with_params` 并断言吞吐 ≥ 200,000 ops/s（debug 阈值）。
  吞吐是 CPU 竞争的直接函数，并行构建/测试一压就掉到阈值下 → **假红**。
- 同类风险面不止这两处（全仓测试/内联测试里 `elapsed/latency/qps` 阈值断言 190+ 行命中），
  这两处是 F11 三次失败点里的两个。

### 根因 2：测试里再 spawn `cargo`（嵌套构建，争锁 + 争资源）
- `packages/sz-orm-{batch,core,observability,queue,storage}/tests/phantom1_wiring.rs` 各 1 份
  + `cli/tests/phantom1_wiring_test.rs` 1 份：共 **6 份**测试都 `Command::new("cargo").args(["run","-p","sz-orm-cli","--","phantom1-wiring"])`。
- 后果：`cargo test --workspace` 期间，测试进程又起一个 cargo 去构建/链接 CLI，和主构建及其它并发 cargo
  （主树 push 门禁、变异跑）抢 target 目录锁与 CPU；负载下表现为超时/失败，且每次跑都重复链接 CLI。
  这解释了 `sz-orm-batch --test phantom1_wiring` 的失败（同一逻辑无代码缺陷，本地复跑必绿）。

### 根因 3：runner 观测面缺陷（让 flaky 无法被快速定性）
- 回执只留 `gate.sh` 输出尾部 3000 字符（`scripts/ci/poll_runner.py` `out_gate[-3000:]`）→ 失败断言/用例名通常被截掉；
- 超时异常只留 500 字符（`(e.stdout or '')[-500:]`）→ 卡在哪一关无从判断；
- `RUN_TIMEOUT = 5400s` 偏小：历史回执 `49ea152a` 显示仅 `check --workspace --all-features` 一步就跑了 **3320s**，
  clippy 305s，加上测试关在负载下必然超时 → 超时被记成 FAIL（EXIT=124，20 份回执里 5 份）；
- 回执按 sha 单文件覆盖，同一 sha 多轮失败不保留历史。

## 三、已实施稳定化（代码 4 处，2026-12-31）

| # | 文件 | 改动 | 消除的根因 |
|---|---|---|---|
| 1 | `packages/sz-orm-sharding/src/scatter.rs:179` | `test_broadcast_parallel_execution` 改为**同步屏障证并行**：3 个闭包报到后等彼此同时在线（`Condvar` 5s 兜底），断言"3 个 shard 曾在同一时刻重叠执行"；删除 60ms×3 sleep 与 300ms 墙钟阈值 | 根因 1（sharding） |
| 2 | `packages/sz-orm-core/tests/v62_perf_query.rs:385` | `sql_build_throughput_real` 加 `#[ignore = "wall-clock throughput assertion; load-sensitive (BL-H4/F11) — run with --ignored"]`：默认测试面不再跑墙钟吞吐断言，性能复跑仍可 `-- --ignored` 单独执行 | 根因 1（v62_perf_query） |
| 3 | `cli/src/lib.rs:6` + `cli/src/main.rs:40` + `cli/tests/phantom1_wiring_test.rs:9` + 删除 5 个包内副本 | `phantom1_wiring` 模块从 bin 私有模块变为 lib 公开模块（`pub mod phantom1_wiring;`），main.rs 改为 `use sz_orm_cli::phantom1_wiring;`；6 份嵌套 `cargo run` 测试**收敛为 1 份进程内测试**（直接 `run_all()`，断言 33 个符号 + 行为不变，耗时 0.03s）；5 个包内的重复文件删除 | 根因 2（phantom1_wiring） |
| 4 | `scripts/ci/poll_runner.py:50,215-242,267+` | ①回执新增「失败摘要」段：从**完整** gate 输出抽取 `FAILED/failures:/panicked at/test result: FAILED/error[E]/[FAIL]/TIMEOUT(` 等行（≤80 行）；②`TimeoutExpired` 保留 4000 字符（原 500）；③`RUN_TIMEOUT` 5400→9000s（保留 2.5h 兜底，防慢构建误判） | 根因 3 |

### 验证（本机实跑，2026-12-31 18:41）
- `cargo test -p sz-orm-sharding --lib test_broadcast` → **5 passed / 0 failed**（耗时 0.00s，不再 sleep）；
- `cargo test -p sz-orm-core --test v62_perf_query` → **22 passed / 0 failed / 1 ignored**（ignored 即吞吐测试）；
- `cargo test -p sz-orm-core --test v62_perf_query -- --ignored` → **1 passed**（显式性能复跑仍可用）；
- `cargo test -p sz-orm-cli --test phantom1_wiring_test` → **1 passed / 0 failed（0.03s，进程内）**；
- `python -m py_compile scripts/ci/poll_runner.py` 通过；
- `cargo clippy -p sz-orm-sharding --lib --tests -- -D warnings` EXIT=0；
  `cargo clippy -p sz-orm-cli --test phantom1_wiring_test -- -D warnings` EXIT=0。

## 四、残余风险与观察口径
- 同类墙钟断言在其它测试仍有存量（命中 190+ 行），后续若再出现失败点漂移，先查回执「失败摘要」段定位，
  再按「同步/相对判据替换绝对时间阈值」或「perf 断言移入 `#[ignore]`/bench」处理；不再按整体 flaky 吞掉。
- 运行窗口纪律仍要守：L2 runner 的 gate.sh 全链（编译+测试）宜与主树重活（push 门禁、变异跑）错开，
  否则仍可能因资源耗尽超时（本轮已把超时阈值放宽并保留失败摘要以自证）。
- BL-H4 状态维持「观察」：按原口径连续 2 轮同套件失败才升级人工；本轮修复后进入稳定化观察窗，
  回执中若再 FAIL，`失败摘要`段可直接区分真缺陷 vs 负载问题。
