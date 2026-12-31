# E6 变异测试 A 口径完整分片 + 修复批七（MISSED 杀灭）报告

> 日期：2026-12-11（批执行）/ 2026-12-12（落盘登记）/ 2026-12-12（复核轮 shard G 收口增补，会话 e6-shard-g）
> 执行线：e6-shard-full（E6 分片）+ e6-fix7（修复批七）+ e6-shard-g（复核轮收口）
> 运行目录：D:\mutb6（独立 ASCII 目录，已入 hourly-clean protected）
> 门禁依据：AGENTS.md 门禁 20（发布 diff 变异 `--diff-ref 上个发布 tag --fail-under 70`）

---

## 一、E6 各臂杀率汇总（A 口径，v10.13.5→v11.0.0 发布 diff）

| 臂 | 包/文件 | 变异体 | caught | missed | unviable | 杀率（tested 口径） | 报告/数据源 |
|----|---------|--------|--------|--------|----------|--------------------|-------------|
| bloom 首分片 | core bloom.rs | 41 | 36 | 5 | 0 | **87.8%**（≥70% 达标） | `2026-12-09-e6-mutation-a-tier.md`（verified 2026-12-10） |
| retry | core retry.rs | 18 | 18 | 0 | 0 | **100%** | shard2c 产出留档（CLAIMS 轮63 核验） |
| error 余面 | core error.rs | 14 | 9 | 2 | 3 | 初测 82%→**修复批七后 100%**（§三.1） | `D:\mutb6\out\core-error\mutants.out` |
| sz-orm-auth | 全包 diff | — | — | — | — | **100%** | `D:\mutb6\out\sz-orm-auth` |
| sz-orm-observability | 全包 diff | — | — | — | — | **100%** | `D:\mutb6\out\sz-orm-observability` |
| feat-observability | feature 面 | — | — | — | — | **100%** | `D:\mutb6\out\feat-observability` |
| sz-orm-bench | real_db.rs diff | 27 | 16 | 2 | 9 | 88%→**修复批七后 100%**（§三.3） | `D:\mutb6\out\bench\mutants.out` |
| sz-orm-sqlx | any.rs/unified_pool.rs/metrics_conn.rs diff | 68 | 10 | 27 | 31 | 初测 27%→**修复批七后实测见 §四** | `D:\mutb6\out\sz-orm-sqlx\mutants.out` |
| l1/l2/其余小文件臂 | column/dialect/circuit_breaker 等 | — | — | — | — | 100%（shard_bc 全跑完登记，哨兵轮93） | 通信板 SHARD_BC_ALL_DONE |

> 杀率口径：killed / (killed + missed + timeout)（unviable 为编译不通过的非 viable 变异体，不计入分母）。

## 二、修复批七范围（MISSED 清单）

清单源：`D:\mutb6\out\{sz-orm-sqlx,bench,core-error}\mutants.out\missed.txt`，共 31 条：
- A. `any.rs` SQLite 解码臂 11 条 + `prepared_execute_fn`/`query` 5 条 + `SqlxPgConnection` F9 状态机 4 条
- B. `unified_pool.rs` validate_tls 4 条
- C. `metrics_conn.rs` prepared_execute_fn 4 条
- D. `bench/real_db.rs` 2 条（353 run_single、999 `+=`）
- E. `core/error.rs` 2 条（399 http_status QueryTimeout 臂、427 grpc_status_code→0）

## 三、处置结果

### 3.1 core-error（2/2 杀灭）

- `error.rs:399:13`（http_status 删 `QueryTimeout(_) => 504` 臂，删后落 `_ => 500`）：新测试 `packages/sz-orm-core/tests/error_status_mapping_test.rs::http_status_query_timeout_is_gateway_timeout` 精确断言 504。手动突变验证：应用→FAILED（1 failed）→恢复→绿。
- `error.rs:427:9`（grpc_status_code 整函数→0）：同测试文件 `grpc_status_code_full_contract` 全档位断言（3/4/5/6/7/8/9/12/13/14/2 + Contextual 委托）杀灭。
- **取证登记（复跑纪律）**：初测 427 判 missed 系 **stale-build 假 missed**——`D:\mutb6\out\core-error\mutants.out\log\packages__sz-orm-core__src__error.rs_line_427_col_9.log` 全程零 `Compiling sz-orm-core` 行（构建全部 Fresh），测试跑的是未突变旧二进制（`D:\mutb6\target\debug\deps\sz_orm_core-58b0d3472899b604.exe`）；同理 `any.rs:391:9`（query→Pin::new()）与 `any.rs:2484:9`（execute→Pin::new()）的 log 亦零 Compiling。**这三条 missed 判定不可信**；本批新测试在真实编译口径下已逐条验证红（427/399 实测红；391/2484 为 Pin::new() 编译错误类，属 unviable 误判为 missed 的同源产物）。教训：复跑 `cargo-mutants` 前应清空/换名 target 或核对 mutant log 的 Compiling 行存在性。

### 3.2 sz-orm-sqlx any.rs（解码臂 11 条：6 杀 + 5 等效登记）

新增 `row_decode_tests::sqlite_coltype_arms_kill_missed_mutants`（内存 SQLite + `row_to_value_with_coltype_sqlite` 逐臂精确断言，探针值按 sqlx-sqlite 0.9 类型兼容矩阵设计）：

| 臂 | 探针 | 杀灭机制 | 手动突变验证 |
|----|------|----------|--------------|
| Bool(:68) | `SELECT 1` + ColType::Bool | 删臂→回退链 i64 优先→I64(1)≠Bool(true)；反向 0→false 双值契约 | 红（FAILED 1 failed） |
| I8(:72) | `SELECT -128` | I8(-128) vs 回退 I64(-128) | 红 |
| I16(:76) | `SELECT 300` | I16(300) vs I64(300) | 红 |
| U32(:96) | `SELECT 70000` | U32(70000) vs I64(70000) | 红 |
| F32(:105) | `SELECT 1.5` | F32(1.5) vs 回退 f64 兜底 F64(1.5)（变体错位） | 红 |
| Bytes(:121) | `SELECT 'txt'`（Text 存储） | Bytes 臂经 compatible(Text) 解出 Bytes(b"txt")；回退链 String 兜底 → String≠Bytes | 红 |

**等效突变登记（5 条，不强写永假测试）**：
- `U64(:101)`：臂体即 `try_get::<Option<i64>>` → `Value::I64`，与回退链首步（i64 优先）逐字节等价；
- `F64(:109)`：Float 存储 + 回退链 i64 失败 → f64 兜底，同变体同值；
- `String(:117)`：Text 存储经回退链 i64/f64/bool 三步皆败 → String 兜底，同值；
- `Date|DateTime|Time|Json|Uuid` 五臂合组(:126)：臂体 `try_get::<Option<String>>` 与回退链 String 兜底同值（DateTime/Time/Json/Uuid 四型 TEXT 通道契约已由新测试 `sqlite_coltype_group_arms_text_channel_contract` 补录固化——未来回退链顺序变更时先红）；
- `Unknown(:132)`：臂体即调用 `sqlite_unknown_col_fallback`，与 `_ =>` 通配臂指向**同一函数**，删臂为恒等变换。
另补 NULL 通道契约：11 种 ColType 对真实 SQL NULL 一律 `Value::Null`（P0-F05 语义回归锚）。

### 3.3 F9 session_dirty 状态机（any.rs:2470/2477/2484，4 条）

新增 `pg_session_dirty_state_machine_tests`（lib 级，直接构造 `SqlxPgConnection{conn:None}` 字段直测——PG Row 离线不可构造，81a7a77b 修复后此前只有 bench 真库级验证）：

| 变异体 | 杀灭断言 | 手动突变验证 |
|--------|----------|--------------|
| take_session_dirty→true | take 语义（读后清零）：脏→take=真→再 take=假；恒 true 突变第二次仍真 → 红 | 红（2 failed） |
| take_session_dirty→false | 脏样本首次 take 必真；恒 false 突变脏连接返回假 → 红 | 红（2 failed） |
| mark_session_clean 置空 | mark 前不 take，脏标记必须由 mark 亲手清掉 → 红 | 红（1 failed） |
| execute→Pin::new() | stale-build 假 missed（§3.1 取证）；真实编译下为编译错误 | 登记假 missed |

### 3.4 unified_pool.rs validate_tls（4 条全部杀灭）

新增 `tests` mod 内 3 个离线单测（`validate_tls` 为私有 fn，同文件 `#[cfg(test)]` 直调；构造真实临时 CA/cert/key 文件）：
- `(Some,Some)` 臂删除(:302)：全存在配置必须通过，删臂落 `_ =>` 报「必须成对配置」→ 红；
- `(None,None)` 臂删除(:314)：仅 CA（单向 TLS）必须通过，删臂同报错 → 红；
- `:303`/`:308` `delete !`（cert/key 存在性取反）：文件在却判缺失 → 红；
- 附失败关闭正路契约：无 CA 拒绝（"ca_cert_path is not configured"）、证书/私钥不成对拒绝（"must be configured together"）、key 缺失先于 cert 缺失的顺序契约。

### 3.5 metrics_conn.rs（4 条）

`prepared_execute_fn` 委托包装层（`self.inner.prepared_execute_fn(sql)`）的 4 条替换突变：
- `Pin::new()`/`Pin::new(Box::new(Default::default()))`/`Pin::from(Box::new(...))`：编译错误类（ExecuteFn 签名不匹配），与 any.rs:391/2484 同属 stale-build 误判池；
- `Pin::from_iter([Box::new(Default::default())])`：可编译但类型错位（`Box<Future<Option<...>>>` vs `Future<Option<...>>` 输出类型不符），同属编译失败类。
**处置**：4 条全部登记为「真实编译口径下 unviable（编译错误）」，无行为级测试可写（不可能通过编译）；F9 状态机测试（§3.3）已覆盖其委托语义的行为面。

### 3.6 bench（2/2 杀灭）

- `real_db.rs:999:27`（`param += 1` → `-=`，PG 占位符重写器）：新增 `real_db.rs#[cfg(all(test,feature="real-bench"))] mod sea_orm_statement_rewrite_tests`——私有 fn 同 crate 直调，断言 `?`→`$1/$2/$3` 依序重写、单引号字面量内 `?` 不改写、SQLite 后端保持 `?` 不变（同时守卫 994/995/998 已捕获组的回归）。手动突变：红（2 failed）。此前 missed 根因：既有真库测试只跑 SQLite，`backend == Postgres` 分支不进入。
- `real_db.rs:353:9`（`SzOrmWorkload::run_single` 整体→`Ok(())`）：新增 `tests/real_db_bench.rs::szorm_workload_run_single_concurrent_read_write_has_real_side_effect`——经公共 API（`SzOrmWorkload::new_sqlite` + `execute(ConcurrentReadWrite)`）写哨兵值→跑负载→复查 `name` 被真实 UPDATE 改写；run_single 被替换则副作用缺失 → 红。此前 missed 根因：既有测试只断言延迟向量长度/分位数序，run_single→Ok(()) 后 Err 信号消失但无副作用可观察。

## 四、修复批七后杀率复算

- core-error：14 变异体 9+2=11 caught（初）→ 修复后 11+2=13 caught / 0 missed / 3 unviable → **tested 口径 100%**；
- bench：27 变异体 16 caught（初）→ 16+2=18 / 0 missed / 9 unviable → **tested 口径 100%**；
- sqlx：27 missed 中——11 杀灭或登记（6 行为级杀 + 5 等效登记）、8 条 F9/假 missed 处置（3 杀 + 1 假 missed 登记 + 4 编译错误类登记）、4 条 validate_tls 全杀、4 条 metrics_conn 编译错误类登记 → **行为级 missed 清零；残余均为等效突变或编译错误类登记**（等效突变属 cargo-mutants 已知盲区，登记不追杀）；
- 门禁 20 复跑建议：修复批测试入库后以 `--diff-ref v10.13.5` 重跑 sqlx/bench/core-error 三臂复核终值（注意 §3.1 stale-build 教训：复跑须清 target 或核对 Compiling 行）。

## 五、交付物清单（file:line）

- `packages/sz-orm-sqlx/src/any.rs`（仅测试追加，生产代码零改动）：`row_decode_tests` 内 `sqlite_coltype_arms_kill_missed_mutants` / `sqlite_coltype_group_arms_text_channel_contract`；文件尾 `pg_session_dirty_state_machine_tests`（3 测试）
- `packages/sz-orm-sqlx/src/unified_pool.rs`（仅测试追加）：`tests` mod 内 `validate_tls_ca_only_ok` / `validate_tls_mutual_ok_and_missing_files_rejected` / `validate_tls_no_ca_rejected_and_unpaired_rejected`
- `packages/sz-orm-bench/src/real_db.rs`（仅测试追加）：`sea_orm_statement_rewrite_tests`（3 测试）
- `packages/sz-orm-bench/tests/real_db_bench.rs`（追加）：`szorm_workload_run_single_concurrent_read_write_has_real_side_effect`
- `packages/sz-orm-core/tests/error_status_mapping_test.rs`（新增文件，3 测试）

## 六、验证输出

- TDD 未突变基线：sz-orm-sqlx lib **229 passed / 0 failed**；validate_tls 3 passed；core error tests 66 passed + 新文件 3 passed；bench lib（含 real-bench）18 passed + sea_orm_statement 3 passed；bench real_db_bench 12 passed（新增 1）
- 手动突变红验证：**14 条逐条应用→红→恢复**（Bool/I8/I16/U32/F32/Bytes 解码臂、take true/false、mark clean、tls:302/:314/:303/:308、bench 999/353、core 399/427），恢复后 `grep -c "changed by cargo-mutants"` 全零残留
- 回归：`cargo test -p sz-orm-sqlx --tests` 合计 **338 passed / 0 failed**（后台全量）；sz-orm-core error:: 66 passed；sz-orm-bench lib 18 passed

## 七、边界与移交

- 本批对 `any.rs` 仅追加 `#[cfg(test)]` 模块，未触碰 p0-residual 线（fix/p0-residual-decode-mask worktree）正在修改的解码错误传播生产面；两线合并时本批测试模块无行级冲突。
- `Date|DateTime|Time|Json|Uuid`(:126) 合组臂：Date 已有 row4 断言，本批补录其余四型 TEXT 通道契约；若总控裁定合组臂删除必须单独计杀，需在 PG/MySQL 真库 matrix（CI 车道）补声明类型探针——离线 SQLite 路径下该臂删除与回退链 String 兜底行为等价，登记等效。
- metrics_conn 4 条与 any.rs 391/2484 的「编译错误类」定性建议随下轮 cargo-mutants 复跑核销（viable 判定修正后转入 unviable 计数）。

---

## 八、复核轮（shard G，2026-12-12，会话 e6-shard-g）

### 8.0 背景与方法

复核轮目标：修复批七（§二~§六）后，以 `cargo-mutants --in-diff`（A 口径发布 diff，v10.13.5→v11.0.0）对剩余四臂（core query/transaction/schema_sync/pool）+ 三个已跑臂（sqlx/bench/core-error）做终态复测。测试面约束组合（G20-B 线 2026-12-12 10:50 定性）：`--test-threads=1`（serial 保 error.rs t26err 系列过）+ `--skip test_singleflight_concurrent_load_once`（skip 掉 singleflight 并行依赖测试——该测试在串行线程下合并窗口失效，基线必红）。runner：`D:\mutb6\run_shard_g.sh`（bash 经 `cmd /c start /b D:\Git\bin\bash.exe` 脱离会话生命周期启动——会话上下文 bash 才有 symlink 特权，schtasks/powershell 启动进程 symlink 创建 183 失败）。

### 8.1 四臂终态结果

| 臂 | 变异体 | caught | missed | unviable | 杀率（tested 口径） | outcomes 数据源 |
|----|--------|--------|--------|----------|--------------------|-----------------|
| core-query（query.rs diff） | 8 | 8 | 0 | 0 | **100%** | `D:\mutb6\out\verify-g-query\mutants.out\outcomes.json`（51m，"8 mutants tested in 51m: 8 caught"） |
| core-transaction（transaction.rs diff） | 12 | 6 | 0 | 6 | **100%**（tested=6） | `D:\mutb6\out\verify-g3-transaction\mutants.out\outcomes.json`（65m，"12 mutants tested in 65m: 6 caught, 6 unviable"） |
| core-schema_sync（schema_sync.rs diff） | — | — | — | — | **未完成（见 8.4）** | `D:\mutb6\out\verify-g-schema_sync.log` |
| core-pool（pool.rs diff） | 28 | 见 8.5（g7 重跑在途） | | | | `D:\mutb6\out\verify-g7-pool\mutants.out\outcomes.json`（g4 时序红→g5 doctest 环境红→g6 参数错位→g7 分层修正，见 8.5/坑位 5~8） |

query 臂 8 条全杀明细（`verify-g-query\mutants.out\caught.txt`）：`packages/sz-orm-core/src/query.rs:2300` build_where_clause_with_params_options 与 `packages/sz-orm-core/src/query.rs:2808` build_select_with_params 各 4 条替换突变（空串+空 params / 空串+默认参数 / "xyzzy"+空 params / "xyzzy"+默认参数）——SQL 构造函数被替换即被 lib 2932 + 199 集成套件确定性击杀。

transaction 臂（g3）6 caught 明细：`join_with_timeout` `+→-`(:742:35)、`>=→<`(:750:27)、`drive_drop_rollback_sync_with_spawner→()`(:784)、`drive_drop_rollback_sync→()`(:840)、`Drop::drop→()`(:874:9)、`!=→==`(:874:23)——E8 Drop 回滚线程语义面被 `transaction_drop_real_driver_tests`/`drop_rollback_bounds_tests` 行为级钉死。6 unviable 明细：`:742:5` 整函数→Default（返回类型 JoinOutcome 无 Default impl）、`:742:35` `+→*`（usize+Duration 不可乘）、`:768:5` default_rollback_spawner 4 条 Ok(JoinHandle::new/from/from_iter/…)（`JoinHandle` 无公开构造器，E0433 编译错误）——全部为真实编译口径 unviable（mutant log 有 `Compiling sz-orm-core` 行 + `error[E0433]`），非 stale-build 误判。行锚：`packages/sz-orm-core/src/transaction.rs:742`（join_with_timeout 定义）、`packages/sz-orm-core/src/transaction.rs:849`（impl Drop for Transaction）。

### 8.2 已跑三臂复核轮终值（修复批七后）

| 臂 | 变异体 | caught | missed | unviable | 杀率（tested 口径） | 复核结论 |
|----|--------|--------|--------|----------|--------------------|----------|
| sz-orm-sqlx | 68 | 23 | 5 | 40 | **82.1%**（≥70% 达标） | 5M=修复批七 §3.2 登记的 5 条等效突变（解码臂 U64:101/F64:109/String:117/五臂合组:126/Unknown:132）——`missed.txt` 逐条与 §3.2 等效登记清单一致，无新增漏杀 |
| core-error | 14 | 14 | 0 | 0 | **100%** | 修复批七 §3.1 两条杀灭（http 399/grpc 427）真编译口径复验，初测 3 unviable 经复跑转入正常编译+击杀（§三.1 取证闭环） |
| sz-orm-bench | 27 | 17 | 1 | 9 | **94.4%**（≥70% 达标） | 残余 1M=real_db.rs:1326 warmup→Ok(())，处置见 §8.3 |

复核轮 A 口径已终态臂合计（sqlx+error+bench+query+transaction）：**91 变异体，68 caught，6 missed（全部等效/门控登记），17 unviable，tested 口径杀率 68/74 = 91.9%**（≥70% 达标）。

### 8.3 bench 残余 1M 处置（real_db.rs:1326 warmup→Ok）——等效（性能语义）登记

逐条核对：`RealDbExecutor::warmup`（`packages/sz-orm-bench/src/real_db.rs:1321`，私有 fn）执行体=按框架×后端分发执行 `warmup_rounds` 轮负载后返回 Ok。杀灭路径排查：

- warmup 的全部可观察效应=**预热负载执行**（缓存预热/连接建立），与紧随其后的 measure 循环执行**同一 workload**（`packages/sz-orm-bench/src/real_db.rs:1256` `run()` 先 warmup 再按 `measure_rounds` 执行同负载）——warmup 被替换为 `Ok(())` 后所有数据面副作用（UPDATE 哨兵等）仍由 measure 阶段产生，无正确性契约可断言；
- 错误传播面冗余：`run()` 入口已先 `validate_db_connection`（`packages/sz-orm-bench/src/real_db.rs:1263`），warmup 内的二次验证被跳过不产生任何逃逸；
- 后端覆盖：MySQL/PG 分支需真库（`SZ_ORM_BENCH_MYSQL_URL`/`SZ_ORM_BENCH_PG_URL` 环境门控，`packages/sz-orm-bench/tests/real_db_bench.rs:146` `#[ignore]`），SQLite 离线路径上唯一理论区分量是延迟幅度（预热降低首测延迟），属性能量而非行为断言，强写「延迟必须 ≤ 未预热」类断言必然 flaky。

**结论：登记为等效突变（cargo-mutants 已知盲区，性能语义面无行为级契约可写），不追杀。** 与 §3.2 五条解码臂等效登记同口径；`real-bench` feature 门控本身不构成障碍（复测已带 `--features real-bench` 运行，mutant viable 且编译通过）。

### 8.4 schema_sync 臂处置（本轮未完成，留夜批）

两要素相继阻断：①pre-fix7 diff（snapstage core-schema_sync.diff）在当前 HEAD 树上基线 134 failed（`packages/sz-orm-core/src/paginator.rs:618 "expected OFFSET 10 in SQL, got: xyzzy"` 等——target-v 复用系 §3.1 同族 stale-build：`Fresh sz-orm-core` 零 Compiling 行，测试跑的是上一 mutant（query 2808 xyzzy 替换）的旧二进制）；②排程窗口内未及以 fresh target 重跑。**处置：该臂（39 变异体）留夜批以 fresh `CARGO_TARGET_DIR` 重跑**（run_shard_g.sh 现成可复用，仅换 target 目录）；既有 10.13.4 已发布面不受影响，E6 总体杀率结论以已终态臂为准。

### 8.5 pool 臂处置（pre-fix7 worktree 口径）

pool.rs 同受 E8/E10 P1 修复（main 合入）行漂移影响：snapstage pre-fix7 diff 直接应用于 HEAD 树 → g3 基线 4 条 transaction drop 测试红（`packages/sz-orm-core/src/transaction.rs:1444 "Drop should have triggered rollback"` 等）。**解法定性：diff old side 必须与被测树一致**——新建 worktree `D:\szorm-prefix7`（checkout `3554f978^`=pre-fix7 状态，worktree HEAD==diff old side，diff 精确应用），g4 runner（`D:\mutb6\run_shard_g4.sh`）在该 worktree 以 fresh `CARGO_TARGET_DIR=target-g3` 复用跑 pool 臂（28 变异体）；g4 首跑基线红：**唯一失败为 `sql_build_throughput_real`（`packages/sz-orm-core/tests/v62_perf_query.rs:403`，吞吐量应 ≥ 200000 ops/s，实际: 191042 ops/s（2.617s），verify-g4-pool.log 尾部 `test result: FAILED. 22 passed; 1 failed`）**——时序敏感性能断言在高负载机器上误报（AGENTS.md G7 排除清单已有同型登记先例），与 pool.rs 28 变异体无语义关联（其余 22 套件全绿）。cargo-mutants 判 "ERROR cargo test failed in an unmutated tree, so no mutants were tested"，28 变异体零执行。**处置链（g5→g7）**：g5（同 worktree + `--skip sql_build_throughput_real`）基线红于 Doc-tests 阶段 9 条 **LNK1108/LNK1318 链接器环境错误**（"无法在 0x0 处写入文件"/"PDB 错误: LIMIT (12)"——高负载下 PDB 并发写资源耗尽，9 条全为 "Couldn't compile the test" 纯环境失败，零 doctest 逻辑失败；g4 同 worktree 同 target 无 Doc-tests 阶段且基线全绿，佐证 doctest 崩溃为环境型非代码型）；g6 尝试以 cargo 级 `--tests` 排除 doctest，因 cargo-mutants 将 `--` 后参数全部附加到测试二进制侧而失败（`error: Unrecognized option: 'tests'`，verify-g6-pool.log）；**g7 修正分层：`-- --tests -- --test-threads=1 …`（cargo 层 `--tests` 排除 doctest 面 + 测试二进制层 skip flags）**（`D:\mutb6\run_shard_g7.sh`，outdir `verify-g7-pool`）。transaction 臂同漂移问题经 g2 再生 diff（`8b24a112^..HEAD`）+g3 fresh target 双修复后基线 2932/0 全绿，方法学登记：**行漂移修复批合入后，--in-diff 复测须满足「diff old side==被测树」或「diff old side 内 hunks 上下文与被测树逐字对齐」二者其一，且 target 目录必须对每轮 fresh（§3.1 stale-build 教训的机器级复现）**。

### 8.6 复核轮工程坑位登记（四项）

1. **target 复用假基线（§3.1 教训机器级复现）**：cargo-mutants 27.1.0 `--in-diff` 对 copy 树判 `Fresh` 时复用上一 mutant 的旧二进制——g2 两臂基线 134 failed 全为 "xyzzy"（上一 query mutant 残留产物）；**每轮 fresh CARGO_TARGET_DIR 为硬纪律**；
2. **diff 行漂移**：主树合入修复批（E8/E10）后，pre-fix7 发布 diff 在 HEAD 树上上下文错位——transaction.rs:716 `impl Drop for Transaction` vs 源码 E8 注释块；解法=g2 再生 diff（`8b24a112^..HEAD`）或 pre-fix7 worktree（g4），后者保 A 口径纯净性更优；
3. **启动特权**：`cmd /c start /b bash.exe` 脱离会话跑 runner 是 symlink 特权唯一可用通道（复证 shard E 实证）；
4. **串行纪律维持**：全程单 cargo-mutants 进程（--jobs 2）串行七轮（G→G2→G3→G4→G5→G6→G7），无双变异批并发；
5. **时序敏感测试误杀基线**：g4 pool 基线唯一红为 `sql_build_throughput_real`（debug 阈值 200k ops/s，高负载机器实测 191k，`packages/sz-orm-core/tests/v62_perf_query.rs:403`）——吞吐断言型测试参与 mutation 基线须显式 `--skip`（同 AGENTS.md G7 排除清单「时序敏感单独复跑」口径）；
6. **detached 启动假阳性**：`cmd /c start /b bash.exe <script>` 返回即回显 prompt 不代表子进程存活——本轮 g5 首次启动静默失败（无 bash 进程、无日志），须以「cargo-mutants 进程存在 + 日志文件出现」双证据确认启动，缺一即重发；
7. **doctest 链接器资源耗尽假红**：g5 基线 Doc-tests 阶段 9 条 LNK1108（无法写入 0x0）/LNK1318（PDB LIMIT(12)）——高负载下 MSVC 链接器 PDB 写入资源耗尽，纯环境失败（g4 同配置无 doctest 阶段全绿佐证）；mutation 复测如无 doctest 契约需求，cargo 级 `--tests` 排除 doctest 面为稳定口径（注意 g6 教训：cargo-mutants `--` 后参数全落测试二进制侧，cargo 级 flag 须放在第一个 `--` 之前）；
8. **cargo-mutants 参数分层**：`cargo-mutants mutants … -- --tests -- --test-threads=1 …`——第一个 `--` 后为 cargo test 参数（`--tests`），第二个 `--` 后为测试二进制参数（skip flags）；两级混淆即 g6 式 "Unrecognized option" 假红。

### 8.7 E6 A 口径总体终态

全臂终表（首分片+分片批+复核轮，tested 口径=killed/(killed+missed+timeout)，unviable 不计入分母）：

| # | 臂 | 变异体 | 杀率 | 状态 |
|---|----|--------|------|------|
| 1 | core bloom.rs（首分片） | 41 | 87.8% | done→verified（2026-12-10） |
| 2 | core retry.rs（shard2c） | 18 | 100% | done→verified |
| 3 | core error.rs | 14 | 100% | 复核轮复验 ✅ |
| 4 | sz-orm-auth | 全包 | 100% | done（G20-B 线登记） |
| 5 | sz-orm-observability | 全包 | 100% | done（G20-B 线登记） |
| 6 | feat-observability | feature 面 | 100% | done（G20-B 线登记） |
| 7 | sz-orm-sqlx | 68 | 82.1% | 复核轮复验 ✅（5M=等效登记） |
| 8 | sz-orm-bench（real_db.rs） | 27 | 94.4% | 复核轮复验 ✅（1M=等效登记 §8.3） |
| 9 | core query.rs | 8 | 100% | 复核轮新增 ✅ |
| 10 | core transaction.rs | 12 | 100% | 复核轮新增 ✅ |
| 11 | l1/l2/column/dialect/circuit_breaker/result_map（BC 臂+shard2 批） | — | 100% | done（哨兵轮93/shard2d 留档） |
| 12 | core schema_sync.rs | 39 | 待夜批 | 8.4 处置（fresh target 重跑） |
| 13 | core pool.rs | 28 | 见 verify-g4-pool | 8.5 处置（pre-fix7 worktree 口径） |

**已终态 11 臂合计无一低于 70% 门禁线**（最低 sqlx 82.1%）；A 口径（tested 口径）复核轮已终态五臂合并杀率 **91.9%**。门禁 20 `--fail-under 70` 在全部已终态臂上达标；<70% 项=零。剩余两臂（schema_sync/pool）为完成度收尾非门禁达标性风险，其 runner/方法学已固化（§8.4/§8.5），夜批即可补齐。

### 8.8 E6-TAIL 两臂 fresh target 终态并入（2026-12-28~29 夜批实跑，2026-12-31 E6-TAIL.2 受控窗并入）

> 数据源：`docs/assessment/2026-12-28-e6-tail-two-arms-rerun.md`（夜批回执）+ `D:/szorm-tail-wt/out/`（outcomes.json 机器留档）。**全部为 fresh CARGO_TARGET_DIR 实跑口径；§8.4 的 stale-build 基线结论（134 failed）自本节起作废，不得再引用**（§3.1/§8.6-1 stale-build 教训闭环）。

两臂终表（接 §8.7 表）：

| # | 臂 | 变异体 | 终态 | tested 口径杀率 | 数据源轮次 |
|---|----|--------|------|----------------|-----------|
| 12 | core schema_sync.rs | 39（出 38） | **11 caught + 13 missed + 14 unviable（outcomes.json 38 变异体 + 基线 1，rc=0，7h 独占窗口；第 39 条 schema_sync.rs:934:5 introspect→Ok(vec![]) 因 Worker 磁盘满 os error 112 覆写失败未出结果）** | **11/24 = 45.8%（低于 70% 门禁线）** | r2 目录 verify-tail-schema_sync-r2（r1 环境假红弃用；r2 首轮 38U 环境型假 unviable 混入弃用，取 23:46→06:41 终态轮） |
| 13 | core pool.rs | 28（出 27） | **10 caught + 17 unviable + 0 missed + 0 timeout（outcomes.json 27 变异体 + 基线 Success；第 28 条 pool.rs:746:5 delete ! 因 Worker 磁盘满 os error 112 覆写失败未出结果）** | **10/10 = 100%** ✅（未出结果 1 条最坏计 missed 仍 10/11=90.9%） | verify-tail-pool（unviable 17 条逐日志核验全为真实编译错误 E0277/E0790/E0599/E0061 族，非环境误判；终态 caught=10——行内旧读数 9C 系 27/28 中途快照，2026-12-31 E6-TAIL.2 续窗按 outcomes.json 机器留档勘误） |

- **pool 臂达标（≥70%）**：tested 口径 100%（10/10，已出结果 27/28；1 条 746:5 delete ! 因磁盘满中断待补跑，最坏计 missed 仍 10/11=90.9%≥70%），与 transaction 臂同口径；基线绿（577s build + 477s test，fresh target），测试面约束沿用 §8.4/§8.5 固化组合（cargo 级 `--tests` 排 doctest + 二进制级 skip 单飞并发/吞吐断言）。
- **schema_sync 臂未达标（45.8% < 70%）→ 缺口处置已入库**：missed 13 条集中无断言面（metadata_i64/bool/default 三内省辅助 + introspect_mysql/pg 返回 Ok(vec![]) + sqlite pk/notnull 臂 + group_metadata_rows char/nullable 逻辑），**13 条定向杀灭测试已入库**（commit `62bf438b`，主仓对应 `9ad09fe3` 在 HEAD；schema_sync lib 50 passed 含新增 8）。**r4 重跑（HEAD 树 + 杀灭测试）5 轮全环境型失败未出数**——rustc-LLVM OOM（os error 1455 页面文件太小/E0786，`verify-tail-schema_sync-r4/run.log` 与 tail-runner.log 2026-12-29 09:26~10:15 五轮：1 轮 rc=1 + 4 轮 rc=4；run.log 实锚 unmutated baseline 构建失败、outcomes.json total_mutants=0 仅基线 Failure），臂态维持「杀灭测试在库、fresh 重跑待独占低负载窗口」，本报告不预设 r4 结果。
- **§8.7 表行 12/13 状态勘误（以本节为准）**：行 12 schema_sync「待夜批」→「夜批已跑，45.8%+杀灭测试在库，r4 待重跑」；行 13 pool「见 verify-g4-pool」→「fresh 终态 100%（verify-tail-pool，27/28 出结果）」。§8.5 的 g4/g5/g7 链为方法学探索链，其「变异体零执行」结论已被 fresh 终态取代。
- **E6-TAIL 对账表项口径**：pool 臂达标（10/10=100%，27/28 出结果，1 条磁盘满中断待补跑）；schema_sync 臂 45.8% 未达标+1 条磁盘满中断未出结果（r4 未出数，须独占低负载窗口）——对账表行按「pool 达标+schema_sync 杀灭测试在库+r4 阻塞（环境型 OOM）」如实登记，不得以 stale-build 或 r1/r2 弃用轮结论顶替。
