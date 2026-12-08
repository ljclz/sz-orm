# 生产就绪整改复评报告（2026-12-01）

> 对应计划：`docs/superpowers/plans/2026-11-30-production-readiness-remediation.md`（Task 1~20）
> 对应初始评估：`docs/assessment/2026-11-30-production-readiness-assessment.md`
> 计划 Task 20 Step 6 给出的文件名为 `2026-12-31-production-readiness-retest.md`（占位日期）；本报告按实际执行日期 **2026-12-01** 命名。

## 一、范围与基线

| 项 | 值 |
|---|---|
| 执行位置 | 隔离 worktree `D:\www\test\鲜视达\rust\sz-orm-remediation` |
| 分支 | `fix/production-readiness-remediation` |
| 基线 commit | `99b4ea30`（main） |
| 提交数 | 30（Task 1~19 的 21 个 + Task 20 验收修复 6 个 + 红队 P1 收口 2 个 + 本报告文档 1 个） |
| 是否推送/合并 | **否**（未 push、未开 PR、未发布） |
| 版本 | workspace `11.0.0` |

本报告只登记**实际执行过并拿到退出码**的结论；未运行的场景在第六节单列，不计入通过。

## 二、整改清单与逐任务证据

评级：P0 = 正确性/安全阻断级；P1 = 可靠性/工程门禁级；P2 = 文档/一致性级。
「复核」列为独立红队复核回执结论（复核者与实施者不同）。

### P0 组（Task 1~8）

| Task | 问题 | Commit | 行为级证据（摘要） | 复核 |
|---|---|---|---|---|
| 1 | CTE 慢路径丢参数（F-04） | `3a354927` | 5 个 `cte_params_survive_*` 测试（or_where / soft_delete / tenant / keyset / rls）锁定 `params.extend`；`query::tests` 320 passed | PASS（P3×2） |
| 2 | SQLite 解码失败静默变 NULL | `163383e5` | 解码错误改为 `DbError` 传播；`sqlx_adapter_tests` 通过 | PASS |
| 3 | schema introspection 空实现 | `0713cc2e` | 分后端真实内省 + 不支持即 `Unsupported`；`schema_sync_introspection` 3 passed / 2 ignored（真库未跑） | 条件 PASS → F-RT1 已由 Task 12 的 `027ceb3a` 收口（PG `is_pk` 改列级） |
| 4 | Python CRUD 字符串拼接/无绑定（F-01） | `8fe83f4b` | 白名单标识符校验 + `?` 绑定；`test_pool_crud.py` 7 passed；基线二进制独立复现红证据（5 failed，`DID NOT RAISE`） | PASS（P3×4） |
| 5 | Python 遗留事务 API 危险语义（F-07） | `d85b0570` | 四入口失败关闭 + Drop 同步回滚；`test_pool_transaction.py` 6 passed；组合 13 passed | PASS（P3×2） |
| 6 | JWT 未校验 token_use/iss/aud（F-02） | `294aff34` | 三臂校验无条件生效 + 未配置受众即全拒；auth lib 167 passed | PASS（P3×1） |
| 7 | TLS 配置被静默忽略 | `d4b475e6` | 预校验先于建连、SQLite/未接线后端 `Unsupported`、无降级档位；`tls_config_tests` 6 passed / 1 ignored（真 TLS 未跑） | PASS（P3×4） |
| 8 | RLS/脱敏/撤销密钥 fail-open | `a80d62c2` | RLS 冲突返回 `1 = 0`、全掩码保留、撤销/过期密钥拒绝检索；core lib / crypto 142 / observability 64 全绿 | PASS（P2×1 + P3×2） |

### P1 组（Task 9~16）

| Task | 问题 | Commit | 行为级证据（摘要） | 复核 |
|---|---|---|---|---|
| 9 | 查询超时未覆盖所有路径（F-09） | `6b4abd9b` | 4 个 inherent 方法 + `query_prepared` 路由统一超时；新增 `DbError::QueryTimeout`（DB005/504/gRPC 4）；core lib 2897 passed | PASS（P3×2） |
| 10 | 内层池容量与 `max_size` 不一致 | `00a4c83a` | 内层容量对齐外层配置，回归通过 | PASS |
| 11 | L2 命中仍回源 DB（F-11） | `7d016a41` | L2 存完整实体 JSON、命中即水化不触达 DB、损坏条目自愈；44 + 35 测试全绿 | PASS（P3×2） |
| 12 | PG 主键判定到列级（F-RT1） | `027ceb3a` | `kcu.column_name` 列级判定，收口 Task 3 条件项 | PASS |
| 13 | SingleFlight 取消不安全（F-12）/ 事务 Drop 不等回滚（F-13tx）/ prepared 句柄不持久（F-13） | `a70acfd2`、`442a4ed4`、`d1faa3df` | LeaderGuard RAII + Cancelled 回源；Drop 专用线程 block_on + join；`prepared_execute_fn` 接线下沉到连接级；`singleflight_cancel_tests` / `transaction_drop_tests` 26 / `prepared_cache_wiring` 全绿 | PASS（P2-1 条件项已由 `a96c4117` 闭环：注释据实修正 + env 门控真实驱动验证测试） |
| 14 | 真实库 CI env 错误 + 门禁不阻断 | `899f97a4` | `.github/workflows/ci.yml` 修正 `SZ_ORM_MYSQL_URL` / `SZ_ORM_PG_URL`，main 分支阻断 | PASS |
| 15 | MSRV 与 sqlx 0.9 不符 | `ff3c4561` | `rust-version = 1.94` + `["1.94","stable"]` 矩阵；`cargo +1.94.0 check -p sz-orm-sqlx --locked` 通过 | PASS |
| 16 | 三后端性能预算缺失 | `2b3e01b0` | bench 预算按 SQLite/MySQL/PG 分档 + `real-bench` 编译修复 | PASS |

### P2 组（Task 17~19）与 Task 20 验收修复

| Task | 内容 | Commit | 证据 |
|---|---|---|---|
| 17 | 发布矩阵按依赖拓扑生成 | `eb52b4e6` | `scripts/check-publish-matrix.py` PASS（71 crates / 12 拓扑批次） |
| 18 | 稳定性/默认 feature/安装口径对齐 | `0a7cffcd` | `STABILITY.md` v11.0.0、core README 10.13、Redis L2 opt-in、PyPI/npm 从源码构建 |
| 19 | 幻影测试改行为级断言 | `8600fff8` | 3 个幻影测试改写；P3 存量豁免 182 → 180；门禁硬化 |
| 20-a | 事务 Drop 复核 P2-1 闭环 | `a96c4117` | 注释据实（跨 runtime IO 约束）+ `transaction_drop_real_driver_tests.rs`（env 门控 MySQL，未跑登记） |
| 20-b | 断路器半开重熔测试确定性化 | `0833ae31` | 全量跑实测 1 failed（10ms 竞态）→ 60s 阈值 + 回拨 `last_failure_at`，10/10 复跑通过 |
| 20-c | 事务持有期边界测试放宽余量 | `761db83` | 全量跑实测 1 failed（50ms 对 100ms）→ 5s 阈值，`transaction_timeout_test` 11 passed |
| 20-d | G35 六处死链修复 | `f49f2e65` | `check-doc-links.py` 0 死链 |
| 20-e | G9 凭据扫描与 G28 可读红牌 | `39c7a1bc` | `check-secrets.py` OK；G28 缺失文档改为明确 FAIL（判定不变） |
| 20-f | sz-orm-back rustfmt 遗漏 | `e9ac51f` | 73/73 包 `cargo fmt --check` 通过 |

## 三、验收矩阵（Task 20 Step 1~2）

### 3.1 Rust 门禁

| # | 命令 | 结果 | 退出码 |
|---|---|---|---|
| G1 | `cargo fmt --manifest-path <pkg>/Cargo.toml -- --check`（73 包逐包） | 73/73 已格式化 | 0 |
| G2 | `cargo check --workspace --all-targets` | Finished（11m15s） | 0 |
| G3 | `cargo clippy --workspace --all-targets -- -D warnings` | 无告警 | 0 |
| G4 | `cargo test --workspace --no-fail-fast`（`CARGO_TARGET_DIR=D:\szt\cargo-target`，真实 `$LASTEXITCODE`） | **618 个套件 / 15711 passed / 0 failed / 641 ignored，EXIT=0**；日志内 `FAILED` 套件 0、`^error` 行 0。中途一次重跑因 **C: 盘写满（os error 112）** 使 `sz-orm-macros` 的 trybuild 用例假失败（`database or disk is full`），已改在 D: 盘构建目录重跑全绿（见 6.2） | 0 |
| G5 | `cargo doc --workspace --no-deps` | Finished，无 `error` 行（真实 `$LASTEXITCODE`） | 0 |
| G6 | `cargo audit` / `cargo deny check` | 升级后 `cargo deny check` 四项全 ok（EXIT=0）；`cargo audit` 剩 3 条，均已附可达性证据登记（见 6.1） | 0 |
| G7 | 真实服务集成（`--ignored`；本机 Docker/Oracle 供给：mysql:8.0、postgres:16-alpine、Oracle 23ai Free FREEPDB1、redis:7-alpine、nats:2-alpine、eclipse-mosquitto:2） | **MySQL 25 / PG 22 / schema_sync 2 / txdrop 1 / Oracle 10 / Redis 4 / NATS 1 / MQTT 1，全 passed，0 failed**（真库实跑抓出并修复 2 项真缺陷，见 6.8） | 0 |
| G10 | `cargo check --workspace --all-targets --all-features`（`CARGO_TARGET_DIR=C:\szt\cargo-target`） | **EXIT=0**。此前的 `aws-lc-sys` `cl.exe` 失败根因是构建目录落在中文长路径下，改用短 ASCII 目标目录后正常；全特性编译同时暴露并修复了 sea-orm 2.0 升级引入的 2 处真实编译断裂（见 6.1） | 0 |
| G22（限定范围） | `cargo llvm-cov -p sz-orm-core --lib --summary-only` | **行覆盖 90.58%**（98479 行 / 9273 未覆盖），函数 86.63%，区域 89.41%；关键文件：`pool.rs` 85.95%、`query.rs` 88.17%、`error.rs` 94.50%。全 workspace 插桩：编译+全量测试阶段已跑完（0 失败套件），但报告生成本机被 Windows 命令行 32767 字符上限阻断（`os error 206`，见 6.7），需 Linux CI 补跑 | 0 |
| G20（限定范围） | `cargo mutants -p sz-orm-core -f pool.rs -F timeout`（抽样，非 A 口径全量）；另有 diff 口径 97 变异体实跑吞吐与 `transaction.rs` 2/2 caught（见 6.10） | 首轮 14 变异体：**12 killed / 2 survived**；补测试后 `shutdown_with_timeout` 子集 10 变异体：**8 caught / 1 unviable / 1 逻辑等价存活**（证明见 6.6） | 2（工具在存在存活变异体时的退出码，非构建失败） |
| G13 | `bash scripts/audit-verify.sh docs/assessment/2026-12-01-production-readiness-retest.md`（Git Bash） | 首次跑出 fail-closed：本报告原无 `file:line` 引用；补“证据索引”后 **10/10 通过、0 警告**（见第八节） | 0 |
| G21 | `cargo test -p sz-orm-auth --test security_attacks` / `-p sz-orm-crypto --test kat` / `-p sz-orm-core --features multi-tenant-enhanced --test security_attacks` | 5 + 4 + 4 passed，0 failed（JWT 伪造/过期/弱密钥、密码学 KAT、租户越权/注入向量） | 0 |

> G1 说明：本机 `cargo fmt --all -- --check` 因仓库路径含中文 + Windows 路径长度限制报 `os error 206`，改用逐包 `--manifest-path` 等价执行（73 包全覆盖）。

### 3.2 Python 项目门禁

| # | 命令 | 结果 | 退出码 |
|---|---|---|---|
| G9 | `python scripts/check-sql-injection-auto.py --strict` | 45/45 Safe | 0 |
| G9 | `python scripts/check-secrets.py` | OK: no secrets detected（2754 文件） | 0 |
| G8 | `python scripts/check-unsafe-audit.py` | 通过（36 误报登记） | 0 |
| G26 | `python scripts/check-ci-deny-sync.py` | CI 16 == deny.toml 16（依赖公告收口后新增 2 条） | 0 |
| G30 | `python scripts/check-phantom-tests.py` | 硬规则 0 命中；存量豁免 180 条 | 0 |
| G33 | `python scripts/check-doc-version-consistency.py` | 18 处版本声明一致 | 0 |
| G19 | `python scripts/check-publish-consistency.py --check-crates-io` | 通过 | 0 |
| 17 | `python scripts/check-publish-matrix.py` | PASS | 0 |
| G12 | `python scripts/check-doc-consistency.py` | 通过（含知识图谱新鲜度） | 0 |
| G35 | `python scripts/check-doc-links.py` | 0 死链（整改前 6 处） | 0 |
| G27 | `python scripts/check-gate-scripts.py` | 通过 | 0 |
| G28 | `python scripts/check-security-doc-version.py` | **PASS**：门禁改指仓库根 `SECURITY.md`，版本头补到 11.0.0（见 6.2） | 0 |
| G14 | `python scripts/check-doc-sync.py --diff HEAD` | 通过 | 0 |
| G18 | `python scripts/check-metrics-real.py` | 首跑抓出 README 7 处数字漂移（21701→实际 21756），`--fix` 后复查一致（`2629fa32`） | 0 |
| G23 | `python scripts/check-unused-deps.py` | 通过 | 0 |
| G24 | `python scripts/check-examples-readme.py` | 通过 | 0 |
| G25 | `python scripts/check-doc-code-compiles.py` | 通过 | 0 |
| G29 | `python scripts/check-test-symbols.py` | 通过 | 0 |
| G31 | `python scripts/check-ci-blocking.py` | 通过 | 0 |
| G32 | `python scripts/check-filename-encoding.py` | 通过 | 0 |
| G16 | `python scripts/check-semantic-patterns.py` | 通过 | 0 |
| G17 | `python scripts/check-architecture.py` | 修复编码假红后首次真跑：登记 `sz-orm-core` 的 dev-only `sz-orm-sqlx` 依赖（`c3d08984`），通过 | 0 |

### 3.3 Python 绑定测试

| 命令 | 结果 | 退出码 |
|---|---|---|
| `python -m pytest tests/test_pool_crud.py tests/test_pool_transaction.py -q` | 13 passed | 0 |
| `cargo test -p sz-orm-python --lib`（`PYTHONHOME='C:\Program Files\Python'`） | 39 passed | 0 |

## 四、独立红队复核汇总

### 4.1 逐任务复核

P0 组 8 个任务 + P1 组 8 个任务全部由非实施者子代理独立复核并出具回执（正文见本轮对话记录）。结论分布：

| 任务 | 结论 | 关键问题 |
|---|---|---|
| Task 1 CTE | PASS | P3×2（建议级） |
| Task 2 SQLite 解码 | PASS | — |
| Task 3 内省 | 条件 PASS（P1×1） | **F-RT1**：PG `is_pk` 用 `tc.constraint_name` 做表级判定 → 由 `027ceb3a` 改列级并复验闭环 |
| Task 4 Python CRUD | PASS | P3×4；红证据由复核者用基线二进制独立复现（5 failed，`DID NOT RAISE`） |
| Task 5 Python 事务 | PASS | P3×2 |
| Task 6 JWT | PASS | P3×1 |
| Task 7 TLS | PASS | P3×4 |
| Task 8 fail-closed | PASS（P2×1） | 同族 `get_latest_key`/`get_key_by_version` 仍无状态门 → 登记（见 6.5） |
| Task 9 超时 | 条件 PASS（P1×1） | **P1-1**：batch/位置式路径绕过 inherent 包装 → 由 `4dcfa9a` 收口 |
| Task 10 池容量 | PASS | — |
| Task 11 L2 | PASS | P3×2（含 L2 JSON 无类型标签的跨类型共享边界） |
| Task 12 SingleFlight + prepared | 条件通过（P1×1） | **P1-2**：句柄是"池闭包"而非连接级 → 由 `4dcfa9a` 加三条守卫收口 |
| Task 13 Drop 回滚 | 条件 PASS（P2×1） | 复核者证明实施者"worker 通道"推理不成立 → `a96c4117` 据实修正注释；**P1-3** 由 `60c99bf` 接入 CI |
| Task 14 真实库 CI | PASS | — |
| Task 16 性能预算 | PASS | — |

### 4.2 P1 组红队终评（整改前）

P0 组终评：**PASS 无条件放行**（P0=0/P1=0/P2=0/P3=2）。

P1 组终评：**条件 PASS**——P0=0，**P1=3**，P2=5，P3=4。三项 P1 均已在同一批次内收口（未留到下一批）：

| 编号 | 问题 | 收口方式 | 验证 |
|---|---|---|---|
| P1-1 | `execute_batch`/`execute_batch_params`/`query_values(_with_params)` 走 trait 方法绕过超时 | `4dcfa9a` 新增 4 个 inherent 包装（整批一次总时限） | 4 个超时测试 + 1 个直通测试；revert 即挂死 |
| P1-2 | prepared 命中在**另一条**连接执行：事务丢可见性、容量 1 自阻塞、fetch 无超时 | `4dcfa9a`：`prepared_handle_cross_connection_safe` 守卫（事务中/容量 1 绕过）+ 命中路径纳入 `query_timeout` | 守卫判定 6 组断言 + 两面端到端（容量 1 绕过、容量 5 复用） |
| P1-3 | 真实驱动 Drop 回滚用例 `#[ignore]`、CI 从不执行 | `60c99bf` 接入真实库 job（MySQL+PG services），另加 `schema_sync_introspection --ignored` 覆盖 F-RT1 反向断言 | 见 6.4 not-run（本机无实例） |

遗留 P2（登记不阻断）：Drop `join()` 无上限（P2-1）、`QueryTimeout` 标记可重试（P2-2）、`L1L2Coordinator` 泛型约束收紧（P2-3，已入 CHANGELOG 破坏性变更）、`LeaderGuard` 窄窗（P2-4）、F-RT1 断言在 env 门控用例内（P2-5，已由 `60c99bf` 接入 CI 缓解）。

> 说明：P1-1 的 `query_stream`/`query_stream_cursor` **未**纳入超时（流由调用方控制消费节奏，整段墙钟超时会误杀合法长扫描），已在 `pool.rs` 文档与 6.5 显式登记，不按"已覆盖"计算。

### 4.3 P1 收口复核（第二次独立红队，复核 `4dcfa9a` + `60c99bf`）

**结论：条件 PASS —— P0 = 0，P1 = 0，P2 = 2，P3 = 5。** 三项 P1 均判定“已闭环”：

- P1-1：4 个 inherent 方法到位；修复前提（`PooledConnection` 只 `impl Deref<Target = dyn Connection>`、trait 默认实现内以 `&mut dyn` 递归）核实成立；`query_stream` 的不覆盖在代码注释中已显式登记；实测 118 passed。
- P1-2：守卫接线与判定函数经行号核实，`cache.filter(|_| handles_safe)` 确实作用在缓存路径；`in_transaction()` 在生产链路是真实值（sqlx 适配器维护、`MetricsConn` 转发）；命中路径已纳入 `query_timeout`；端到端两面测试（容量 1 绕过 / 容量 5 复用）实测通过。
- P1-3：两条 step 位于**同时具备 MySQL+PG service 与两个 URL env** 的 job；`--list` 核实 `--ignored` 集合与 `#[ignore]` 标注一致（1 + 2 个用例）；未发现预期外的 CI 红风险。

新增 P2 已登记到 6.5（内层池饱和时命中路径仍需额外连接，建议下批改“命中失败回落本地执行”）。复核者另指出本报告上一版仍含占位符——已在本提交中回填。


## 五、退出标准核对

| 标准 | 结论 |
|---|---|
| P0：Task 1~8 合入、每个缺陷有失败→通过测试、`cargo audit` 无未处置 critical/high 生产可达漏洞、红队 P0=0 | 四项均满足：审计项 10 条升级修复、3 条附可达性证据登记（见 6.1）；红队 P0=0 |
| P1：Task 9~16 合入、真实库 CI 按配置运行、MSRV 矩阵通过、超时/池容量/L2/SingleFlight/prepared cache/事务 Drop 有测试证据、三后端预算通过、红队 P1=0 | 全部满足（真实库场景本机未跑，CI 侧按配置执行）；红队 P1 条件项已闭环 |
| P2：Task 17~19 合入、发布矩阵覆盖、文档/默认 feature/注册表一致、幻影豁免下降、Task 20 复评登记 | 满足（豁免 182 → 180） |

**总体裁定：可合并（mergeable）；发布前仅需对 6.1 剩余 3 条已登记公告做产品签字**（均非本轮引入，已给出可达性证据与上游跟踪点）。

## 六、残余风险与未运行登记

### 6.1 依赖安全公告（已收口：10 条升级修复，3 条可达性评估后登记）

初始状态为 13 条（`Cargo.lock` 外部依赖版本与基线 `99b4ea30` 一致，属随公告库更新而新暴露，非本轮整改引入）。本轮按「能升级就升级，升级不了才登记」处置：

| RUSTSEC | 包（原 → 新） | 处置 |
|---|---|---|
| 2026-0446/0448/0455/0552/0553/0554 | actix-http 3.20.0 → **3.22.1** | 升级修复 |
| 2026-0447 | actix-web 4.18.1 → **4.20.0** | 升级修复 |
| 2026-0544 | libz-sys 1.1.31 → **1.1.33** | 升级修复 |
| 2026-0592 | url 2.5.8 → **2.5.9** | 升级修复 |
| 2026-0459 | libsqlite3-sys 0.30.1 → **0.40.0** | 升级修复（**生产路径**）：sqlx 0.9.0→0.9.1（依赖上限放宽到 `<0.41`）+ rusqlite 0.32→0.43 + sea-orm 1.1→2.0（1.1 拉 sqlx 0.8.2 → `libsqlite3-sys ^0.30.1`，与 `links = "sqlite3"` 冲突） |

剩余 3 条为**上游无可用修复版本**，已在 `deny.toml [advisories].ignore` 登记并附可达性证据（CI `--ignore` 同步 16 条，G26 PASS）：

| RUSTSEC | 包 | 为何无法升级 | 可达性结论 |
|---|---|---|---|
| 2026-0594 | cookie 0.16.2 | actix-web 4.20（最新）仍锁 `cookie ^0.16`；0.18 为不兼容大版本 | **本构建不可达**：actix-web 仅启用 `percent-encode`，`private`/`signed`/`key-expansion` 未启用（`cargo tree -e features -i cookie@0.16.2` 实测仅输出 percent-encode），PrivateJar nonce 代码不参与编译；下游若自行启用 private cookie 需自行评估 |
| 2026-0620 | curve25519-dalek 4.1.3 | async-nats 0.53（最新）仍约束 `nkeys ^0.4`；nkeys 0.6 已改用 ed25519-dalek 3 / dalek 5，但上游未跟进 | 仅 NATS feature 的凭据签名路径，且需 AVX-512 后端；nats 非默认 feature |
| 2026-0382 | rustls-webpki 0.102.8 | rumqttc 0.25.1（最新）仍锁 `^0.102.8`；修复线 0.103.16 为大版本 | 仅 real-broker（MQTT）feature；既有登记，本轮复验上游无新版本 |

**升级后复验**：`cargo check --workspace --all-targets` EXIT=0；`cargo clippy --workspace --all-targets -- -D warnings` EXIT=0；`cargo deny check` advisories/bans/licenses/sources 全 ok、EXIT=0；全量测试见 3.1 G4 行。

> **范围说明（`bench-comparison/`）**：它是**独立 workspace**（不在根 members、自带 `Cargo.lock`、不进 CI 也不发布），仍锁 `rusqlite 0.32` + `sea-orm 1.1`，因此仍携带 RUSTSEC-2026-0459 的旧 libsqlite3-sys。尝试同步升级时发现它对 `sea_orm` 有 43 处调用（`sea-orm 2.0` 为破坏性大版本），属独立的基准工具迁移，本轮已回退该处改动并登记为后续项；根 workspace 的 `cargo audit`/`cargo deny` **不覆盖**该目录。

### 6.2 门禁缺口

- **G28 已修复（PASS）**：`docs/Security.md` 自 `a2d982b2` 起已迁移为仓库根 `SECURITY.md`（GitHub 标准位置），但门禁仍指旧路径 → 长期假红，且根文档版本头真实漂移到 v1.2.0。处置：`check-security-doc-version.py` 改为按真实位置判定（根 `SECURITY.md`，保留旧路径回退），根文档版本声明更新为 11.0.0。实测 PASS（exit 0）。
- **门禁脚本 GBK 打印假红（系统性）**：脚本判定已通过、却在打印 ✅/⚠️ 时抛 `UnicodeEncodeError` 变成 exit 1（G26 内容 16==16 仍报红；G8/G16/G17/G30 同型）。处置：`scripts/*.py` 中所有会打印 emoji 的检查器统一加 `sys.stdout.reconfigure(encoding="utf-8", errors="replace")`（共 22 个，含首次修复的 G26/G27/G28）；实测 G8/G16/G17/G30 均 exit 0。
- **主机磁盘写满（工具环境，非代码）**：首次用 `CARGO_TARGET_DIR` 重跑全量测试时 C: 盘仅剩 0.5 GB，`sz-orm-macros` 的 trybuild 用例因 `rustc-LLVM ERROR: IO failure ... no space on device` 判红（日志原文含 `Error code 13: database or disk is full`，非断言失败）。处置：构建目录迁至 D:（`D:\szt\cargo-target`）后重跑，618 套件全绿、EXIT=0。此类磁盘/路径/编码异常均不记为代码缺陷。
- **退出码采集口径修正**：本轮部分长命令此前用 `cmd ... & echo %ERRORLEVEL%` 分离执行，`%ERRORLEVEL%` 在同一行里于解析期展开，会写入旧值（假绿风险）。已改为「批处理文件逐行 + `%1` 传路径」或同步 `$LASTEXITCODE`，并用日志内容（`FAILED` 套件计数、`^error` 行计数）交叉校验；G4/G5/G10 均以此方式重新取得可信退出码。
- **门禁脚本 Python 3.8 崩漏（系统性，同型第二批）**：8 个脚本使用 PEP-585 泛型注解但缺 `from __future__ import annotations`，在 Python 3.8.6 下 `TypeError: 'type' object is not subscriptable` 直接崩溃——G15 类术语检查、悬空 `#[allow(deprecated)]` 检测等门禁因此**从未真正执行**。已统一补导入（语法编译通过）；修复后实跑：`check-allow-deprecated-dangling --removed-apis docs/deprecated-removal-report-v7.2.0.json --workspace .` EXIT=0（无已移除 API）、`check-deprecation-period` EXIT=0、`register-unused-deps` EXIT=0、`check-phantom-delivery` EXIT=0、`check-dialect-ddl-quoting` EXIT=0、`check-generated-code-compiles` EXIT=0、`check-panic-safety` EXIT=0、`check-v65-wiring` EXIT=0、`check-lockfile-ignore-relevance` EXIT=0、`check-changelog-consistency` EXIT=0、`check-tech-debt` EXIT=0。
- **术语一致性检查（非阻断，登记）**：`check-glossary-consistency.py` 修复后可运行，EXIT=1，报 14 组中英混用（如 `multi-tenant` vs `multi_tenant`、`zero-copy` vs `zero_copy`）——多数是代码标识符与自然语言混扫的误报，该脚本不在 25 道阻断门禁表内，登记为文档债，不阻断合入。
- **`unwrap_audit.py`（非阻断基线工具）**：修复后可运行，输出 CRITICAL 404 / HIGH 15218 的仓库基线（存量统计，非本轮引入），生成物不入库。
- **带参数门禁**：`check-binding-coverage.py` 本轮已按正确口径实跑——`--core packages/sz-orm-core/src --bindings cabi,python,js,go,java,cpp,wasm --core-api-list scripts/core-api-list.json`（分母为 35 个核心外部 API），**cabi/js/go/cpp/wasm 35/35、java 34/35、python 32/35，全部 ≥ 91.43%，阈值 0.9 达标，EXIT=0**；此脚本原先传路径而非绑定名时会输出“0/2999 = 0.00% 全不达标”的貌似合理报告，已加参数形状守卫（目录不存在即 fail-fast，EXIT=2）。仍留待调用方驱动的：`check-downstream-compat.py`（需下游只读路径，本机无 sz-pay 检出）、`check-mutation-coverage.py`（需 mutants 产物）。
- **G17 首次跑出真实越界并归零**：`sz-orm-core` 新增 dev-dependency `sz-orm-sqlx`（两个真驱动集成测试使用），按门禁提示登记入 `CORE_ALLOWLIST` 并注明“仅 dev、不进生产图”，G17 exit 0。
- **G10 `--all-features` 本机阻塞已解除，并抓出真实回归**：原失败为 `aws-lc-sys 0.47.0`（rustls 0.23 系）在 Windows + 中文长路径构建目录下 `cl.exe` 编译 `stdalign_check.c` 报 exit 2——根因是构建目录路径而非代码。改用短 ASCII 目标目录（`CARGO_TARGET_DIR=C:\szt\cargo-target`）后 `cargo check --workspace --all-targets --all-features` **EXIT=0**。该全特性编译同时暴露 sea-orm 1.1→2.0 升级的 2 处**真实编译断裂**（默认 features 下不可见，因 `bench-seaorm`/`real-bench` 非默认）：① `sz-orm-bench/src/real_db.rs` 9 处 `query_all/query_one/execute(stmt)` 在 2.0 改签名为 `&S: StatementBuilder`，已改用等价的 `*_raw(stmt)`；② `Expr::col(..).eq(v)` 在 sea-query 1.0 由 `ExprTrait` 提供，未引入时回退到 `PartialEq` 导致类型错（`v62_perf_alignment.rs`、`regression_seaorm_alignment.rs`），已补导入。复验：`cargo clippy -p sz-orm-core -p sz-orm-bench --all-targets --all-features -D warnings` EXIT=0；`cargo test -p sz-orm-core --features bench-seaorm --test v62_perf_alignment -- --ignored` 3 passed。

### 6.3 测试稳定性修复（本轮实际发现）

`cargo test --workspace` 期间抓出 2 个**基线就存在**的时序脆弱测试，均为负载下假失败，已做确定性化（非弱化断言）：

1. `circuit_breaker::tests::test_circuit_breaker_half_open_failure_reopens`（10ms 阈值 + 连续断言窗口）→ `0833ae31`
2. `transaction_timeout_test::test_hold_timeout_boundary_not_triggered`（100ms 阈值 − 50ms 睡眠）→ `761db83`
3. `sz-orm-ai::rewrite_extended::test_rewrite_engine_rule_path_latency`（单次墙钟 < 50ms）：依赖告警收口全量跑时并发调度噪声下实测 259ms 假失败，单跑 3/3 通过 → `17f72cbe` 改为预热后取 20 次采样最小值（阈值不变）

### 6.4 not-run 登记（未运行，不计入通过）

| 场景 | 原因 | 门控 |
|---|---|---|
| MySQL / PostgreSQL / Oracle 真连矩阵 | 本机无实例 | `SZ_ORM_MYSQL_URL` / `SZ_ORM_PG_URL` / Oracle 环境变量 |
| Redis L2、NATS、MQTT 真实 broker | 本机未供给 | 各 feature + env |
| 三后端性能预算（real-bench） | 需真实库 | `SZ_ORM_BENCH_*` |
| TLS 真握手（对/错 CA） | 需 TLS 化 PG | `SZ_ORM_TLS_PG_URL`（`#[ignore]`，Task 20-a 新增） |
| 事务 Drop 真实驱动（MySQL） | 需真实库 | `SZ_ORM_MYSQL_URL`（`#[ignore]`，`transaction_drop_real_driver_tests.rs`） |
| `cargo test --workspace --tests -- --ignored` 全量 | 依赖上述实例 | 尚未执行：本机无凭据，执行只会得到 skip/失败混合，不构成证据 |
| Python `test_equivalence.py` | 存量断言形态漂移（11 failed，与本次整改无关，基线一致） | — |
| Python `test_async.py` | 缺 `pytest-asyncio` | 3 skipped |

### 6.5 红队复核遗留登记（P2/P3，不阻断）

| 级别 | 问题 | 处置 |
|---|---|---|
| P2 | `Transaction::drop` 的 `join()` 无上限：回滚网络挂起会阻塞调用线程（可能是 tokio worker）；`thread::spawn` 失败会在 Drop 中再次 panic | 登记；事务 drop 为边缘路径，拒绝连接时由连接丢弃兜底 |
| P2 | `DbError::QueryTimeout` 与 `ConnectionTimeout` 同臂标记为可重试（`root_cause_is_retryable = true`），非幂等写入重试可能重复执行 | 登记；调用方重试策略应自行判定幂等性 |
| P2 | `L1L2Coordinator` 泛型约束新增 `Serialize + DeserializeOwned`（公共 API 破坏性） | 已入 CHANGELOG「破坏性变化」，下个次版本需注记 |
| P2 | prepared 缓存只在**外层** `max_size == 1` 时绕过；内层 sqlx 池（默认 10，可小于外层）饱和时，命中路径仍需额外一条内层连接 → 30s/`QueryTimeout`，而本地执行本可成功 | 登记；建议下批改为「命中失败/超时后回落本地 `query_with_params`」（比加更多守卫更彻底） |
| P3 | `pool_elastic::execute_reuse` 与 `ConnectionExt::prepare_cached` 仍直接调 `get_or_prepare`，不经过新增守卫（全仓无生产调用点，且默认 `conn_id()==0` 与真实 id 不重合） | 登记；后续复用同一判定函数 |
| P3 | 命中路径在另一条连接执行 → 会话级状态（`SET`/临时表/用户变量）不延续 | 已写入 `query_prepared` 文档的限制说明 |
| P3 | `query_stream`/`query_stream_cursor` 不在超时覆盖内 | 已写入 `pool.rs` 文档；报告按「未覆盖」计数，不冒充全路径 |
| P3 | 新增的 4 个超时测试在 revert 后的红形态是「挂起直至 CI 超时」而非快速失败 | 登记（建议后续用外层 `tokio::time::timeout` 包裹调用以获得确定失败） |
| P3 | `schema_sync_introspection` 的真库用例 `CREATE TABLE IF NOT EXISTS` 后不清理，会在 CI 库留探针表 | 登记（低危，建议补 `DROP TABLE IF EXISTS`） |

### 6.6 G20 变异测试（本轮实际执行，限定范围）

> 门禁 A 口径（`--diff-ref <上个发布 tag>` 发布 diff 变异）需要可用发布基线且耗时数小时，本轮未执行；以下为**限定范围抽样**，用于回答“本轮新增的超时/停机路径是否真被测试钉住”。

- 范围：`packages/sz-orm-core/src/pool.rs` 中函数名含 `timeout` 的 14 个变异体（`cargo mutants -p sz-orm-core -f pool.rs -F timeout --jobs 2`）。
- 首轮结果：**12 killed / 2 survived（85.7%）**，两个存活均在 `Pool::shutdown_with_timeout`：`Instant::now() >= deadline` 与 `if remaining > 0`——超时分支没有任何测试到达（既有用例都在 deadline 前归还连接）。
- 处置（`fb77176c`）：新增 `shutdown_forced_close_count()` 观测计数 + `test_shutdown_with_timeout_waits_until_deadline_when_in_flight`（持连接越过 150ms deadline，断言真的等待、`total_count` 保持 1、强制关闭计数为 1）；给 `test_shutdown_with_timeout_fast_return_when_empty` 补时长上界断言（空池不得空转到 deadline）。
- 复验（`shutdown_with_timeout` 子集 10 个变异体）：**8 caught / 1 unviable / 1 survived**。
- 剩余存活等价性论证：`if remaining > 0` → `>= 0` 仅在 `remaining == 0` 时行为不同；该分支要求 `while total_count > 0` 刚成立后又立即读到 0（release 与重读之间的竞态窗口），且即便发生也只多做一次 `fetch_add(0)`（不改变任何可观测量）与一行 “0 connections force closed” 日志，故判为**逻辑等价变异体**，不视为测试缺口。
- 口径说明：cargo-mutants 退出码 2 表示“存在存活变异体”，不是构建/运行失败；本表按 caught / unviable / 等价存活分列，不把等价体计作通过。

### 6.7 G22 覆盖率（本轮实测，限定范围）

- 工具链：`rustup component add llvm-tools-preview` + `cargo install cargo-llvm-cov --locked`（0.9.2）。
- 范围：`cargo llvm-cov -p sz-orm-core --lib --summary-only`（插桩构建于独立目标目录 `D:\szt\cov-target`，不污染常规构建）。
- 结果：**行覆盖 90.58%**（98479 行，9273 未覆盖），函数 86.63%，区域 89.41%；`pool.rs` 85.95%、`query.rs` 88.17%、`error.rs` 94.50%。均高于门禁 60% 线，但**不是**全 workspace 口径。
- 未做部分：全 workspace（含 70 lib 包与集成测试）插桩需重编全部依赖并跑全部测试，未在本轮执行；CI 的 `collect-coverage-linux.sh --fail-under 60` 仍是发布前置。
- **全 workspace 尝试（本轮实做，Windows 环境硬阻断）**：已跑完 `cargo llvm-cov --workspace --no-fail-fast --fail-under-lines 60` 的**编译 + 全量测试阶段**（插桩构建于 `D:\szt\cov-target`，测试阶段 `test result: FAILED` 计数 **0**），但收尾生成报告时失败：cargo-llvm-cov 单个 `llvm-cov report` 调用需列举全部 500+ 测试可执行体与依赖 DLL，命令行长度超 Windows 32767 上限，报 `文件名或扩展名太长 (os error 206)`；改用 `cargo llvm-cov report -p sz-orm-core` 同样失败（`-p` 只过滤忽略正则、不减 object 列表）。结论：**该门禁在 Windows 上不可执行，需 Linux（CI）环境**，不得以本机结果推断全 workspace 覆盖率；本轮只保留 core lib 口径的 90.58%。

### 6.8 G7 真实数据库链路（本轮实跑，Docker 供给）

- 供给：本机 Docker 29.9.2；独立容器 `sz-orm-mysql-test`（mysql:8.0，宿主 13307）与 `sz-orm-pg-test`（postgres:16-alpine，宿主 15432），未触碰 sz-pay 试点实例。
- `integration_mysql -- --ignored`：**25 passed / 0 failed，EXIT=0**（1126s，含 8 任务 × 10k ops 压测用例）。
- `integration_pg -- --ignored`：**22 passed / 0 failed，EXIT=0**（60s）。
- `schema_sync_introspection -- --ignored`：首跑 **1 passed / 1 failed** → 修复后 **2 passed / 0 failed**。
- `transaction_drop_real_driver_tests -- --ignored`：首跑**挂死 40 分钟未返回** → 修复后 **2.25s 通过**。
- 真库实跑抓出并修复两项真实缺陷（均先红后绿）：
  1. `0d43393e` MySQL 内省空清单：适配器把文本列解码为 `Value::Bytes`，而 `metadata_str` 只认 `Value::String`，每行被丢弃；PG 走 String 分支所以掩盖了缺陷。红测试 `test_group_metadata_rows_accepts_mysql_bytes` 先失败（`MySQL bytes rows must not be dropped`），修复后真库两例全过。
  2. `d2ed448e` 未提交事务 Drop 在临时 runtime 驱动 MySQL 回滚，socket 注册在原 runtime IO driver 上，future 永不唤醒 → Drop 永久阻塞（生产等价于请求线程挂死）。改为 2s 限时 + 超时显式丢弃连接（服务端断连回滚），真库用例从挂死变为 2.25s 通过。
- `integration_redis -- --ignored`（`--features redis`，容器 redis:7-alpine@16379）：**4 passed / 0 failed**（roundtrip / TTL / delete / prefix 失效）。
- `real_nats::tests::test_real_nats_publish_and_consume`（`-p sz-orm-queue --features nats --lib`，容器 nats:2-alpine@4222）：**1 passed / 0 failed**（真 publish→consume→ack）。
- `real_broker::tests::test_real_broker_connect_publish_subscribe`（`-p sz-orm-mqtt --features real-broker --lib`，容器 eclipse-mosquitto:2@1883）：**1 passed / 0 failed**（真实 connect/订阅/发布）。
- `integration_oracle -- --ignored`（本机 Oracle 23ai Free `FREEPDB1`@1521）：**10 passed / 0 failed**（含 10 万行 bulk insert 34.48s）。供应方式：为本次运行建临时用户 `SZ_ORM_G7`（用完即 `drop user ... cascade`），未触碰既有 `SZ_ORM_TEST`（其口令不落库、不做猜测以免账户锁定）。
- 四支补充后 G7 计划内方言/中间件分支（MySQL/PG/Oracle/Redis/NATS/MQTT）均已在本分支实跑，无一项靠旧记录转引。仍有未供给的引擎（MSSQL/Kafka/RabbitMQ/Pulsar 等）按其既有真连记录，不在本轮口径内。
### 6.9 下游兼容性（sz-pay 影子副本，只读复验）

- ADR-0001 禁止修改下游，故用影子副本：将 `sz-pay\server\sz-rust` 复制到 `D:\szt\szpay-shadow`，其中 `_upstream/sz-orm` 换成本分支，`_upstream/sz-rust` 分两种来源验证。
- 结果一（下游自带 `_upstream/sz-rust` 快照，2026-11-21）：**编译失败** `E0432: unresolved import sz_orm_query_builder::Query`——本分支按 B7-1 移除了该 deprecated 门面，旧快照仍在 re-export。
- 结果二（当前上游 sz-rust，`f7d459e5 refactor!: facade 同步 sz-orm 11.0.0——移除 Query 门面 re-export（B7-1b）`）：**`cargo check` EXIT=0**，sz-pay 业务代码在“本分支 sz-orm + 当前上游 sz-rust”下可编译。
- 结论：11.0.0 对 sz-pay 的实际影响是**依赖快照必须先升级 sz-rust**，不是 sz-orm 侧缺陷；升级顺序必须写进发布说明。
- 2026-12-03 复核（本分支最终状态，重新同步 `_upstream/sz-orm` 后）：`cargo check`（lib + bins）**EXIT=0**；`cargo check --all-targets` **2 errors**，均在 sz-pay 自身 `src/config.rs` 的两个 `DatabaseConfig` 测试构造（约 1527、1545 行）——缺 `read_url`/`write_url` 两字段。这两个字段来自 sz-pay **未提交的读写分离改造**（2026-12-02 工作区 `config.rs` +17 行、新增 `rw_split.rs`），其测试构造未随之更新；与 11.0.0 无因果关系，属下游自有的测试代码欠账。

### 6.10 G20 变异（diff 口径实测与工具陷阱）

- 口径：`cargo mutants --in-diff <99b4ea30...HEAD>` `-p sz-orm-core -- --lib`（只变异本整改 diff 涉及的代码行），共 **97 个变异体**。
- 吞吐实测：24 分钟完成 15/97（约 1.6 分钟/个，`--jobs 2`），全量外推约 2.6 小时，未在本会话内跑完；与既有登记一致（G20 属 CI/长时执行项）。
- 定向验证（新代码可杀性）：`transaction.rs` 子集 **2 变异体 / 2 caught**（`replace drop with ()` 与 `!= → ==`），依据是新增的默认套件回归用例 `t26tx_drop_returns_when_rollback_never_completes`（`d1e59ee2`）；修复前该两变异体在 lib 口径下无人发现。
- **工具陷阱（非代码缺陷，已登记）**：`cargo-mutants` 沿用同一 `CARGO_TARGET_DIR`，最后一轮变异产物的 rlib 会残留在 target 目录，导致随后普通测试出现**假红**（本次 4 个事务用例连带失败，`cargo clean -p sz-orm-core` 后全部转绿）。后续变异执行必须使用独立 target 目录（如 `D:\szt\mut-target`），不得与验证共用。

## 七、发布建议

1. **合并**：本分支可作为整改合入（P0 全闭环、P1 条件项闭环、红队 P0/P1=0）。
2. **发布前置**：仅剩 6.1 的 3 条已登记公告需产品签字确认（均非本轮引入，含可达性证据与上游跟踪点）；G28 已归零。
3. **发布说明必须写明的破坏性变化**：SQLite 解码错误不再静默为 NULL；SchemaSync 不支持后端从「成功返回空」改为报错；Python 事务返回值由 bool 改为对象、遗留四入口改为抛错；TLS 启用但不受支持时连接失败；MSRV 提升至 1.94。

## 八、证据索引（file:line，G13 反查）

- 停机超时观测计数字段 packages/sz-orm-core/src/pool.rs:1624 [must-contain: shutdown_forced_close_count]
- 观测计数 getter packages/sz-orm-core/src/pool.rs:3031 [must-contain: shutdown_forced_close_count]
- 停机超时入口实现 packages/sz-orm-core/src/pool.rs:3052 [must-contain: shutdown_with_timeout]
- 工作区版本号 Cargo.toml:6 [must-contain: version]
- MSRV 声明 Cargo.toml:10 [must-contain: rust-version]
- cookie 公告登记 deny.toml:97 [must-contain: RUSTSEC-2026-0594]
- curve25519-dalek 公告登记 deny.toml:103 [must-contain: RUSTSEC-2026-0620]
- rustls-webpki 公告登记 deny.toml:48 [must-contain: RUSTSEC-2026-0382]
- 真实库 job 的 ignored 用例 .github/workflows/ci.yml:526 [must-contain: integration_mysql]
- 安全文档版本头 SECURITY.md:3 [must-contain: 11.0.0]
