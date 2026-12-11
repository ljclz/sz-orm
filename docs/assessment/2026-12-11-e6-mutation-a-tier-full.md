# E6 变异测试 A 口径完整分片 + 修复批七（MISSED 杀灭）报告

> 日期：2026-12-11（批执行）/ 2026-12-12（落盘登记）
> 执行线：e6-shard-full（E6 分片）+ e6-fix7（修复批七）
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
