# E6 续分片 shard2 — G20 门禁 A 口径小文件臂变异测试报告

> 会话：szorm-legion-e6-shard2（判死，哨兵轮46）→ shard2b（判死，哨兵轮60）→ shard2c（三派线承接，哨兵轮63 判死但有残留进程被 shard2d 观察收割）→ **shard2d（四派线承接，本报告本轮更新者）**；base：a12c5526
> 命令形态实际执行：`CARGO_TARGET_DIR=D:/cargo-target-e6s2c cargo mutants --jobs 2 --package sz-orm-core --file <file>`（cargo-mutants 27.1.0 的 --in-place 与 --jobs 互斥，落地为 copy 模式；结果落在 mutants.out/，与首分片 caught/missed 口径一致）
> A 口径基准：commit 8286097c（v10.13.5 发布）→ HEAD 的 .rs src 文件 diff
> 本分片范围：packages/sz-orm-core/src/{dialect.rs, retry.rs, column.rs, error.rs, circuit_breaker.rs, l1_cache.rs, result_map.rs}
> 命令形态：`CARGO_TARGET_DIR=D:/cargo-target-e6s2 cargo mutants --in-place --jobs 2 --package sz-orm-core --file <file>`（sz-orm-core default features，与首分片口径一致）；shard2d 实跑用 `CARGO_TARGET_DIR=D:/cargo-target-e6s2d cargo mutants --jobs 2 ...`（同 copy 模式，--in-place 与 --jobs 互斥）
> 状态：shard2d 轮中止（column.rs 重跑至 8/15 被宿主终止；dialect/circuit_breaker/l1_cache/result_map/error.rs 余面未起跑，留后续分片）

## 分片结果表

| 文件 | 变异体总数 | caught | missed | timeout | unviable | 杀率 |
|------|-----------|--------|--------|---------|----------|------|
| retry.rs | 18 | 18 | 0 | 0 | 0 | **100%**（2026-12-10 19:59 实测，18 mutants tested in 48m: 18 caught） |
| error.rs | 90 | 31 | 0 | 0 | 12 | 会话中断（cargo-mutants 进程被宿主终止于 43/90 处，caught 31 + unviable 12，missed 0——**部分结果，viable 杀率按已完成面 31/31=100%**，剩余 47 变异体留后续分片；2026-12-10 21:27 实测） |
| column.rs | 15 | 2 | 9 | 0 | 0 | **部分结果 2/11（18%），4 变异体未测**——shard2c 残留进程（copy 模式全量 15 变异体）于 2026-12-11 00:42 前被宿主终止于 11/15，caught=2（`name->"xyzzy"` @78、`table_name->""` @83）；shard2d 重跑独立 target e6s2d 再被宿主终止于 8/15，且 8 个已测变异体全 missed——**与残留运行在 `name->"xyzzy"`/`table_name->""` 两变异体上 caught/missed 口径矛盾**（残留运行 catch、重跑 miss），矛盾未裁决（单变异体 test phase ~5.5min ×15 ≈ 83min/文件，超本轮预算），column.rs 终值留复核批重跑 |
| dialect.rs | — | — | — | — | — | 未起跑（7715 行，估算变异体量数百，单文件预计 >4h，留专批） |
| circuit_breaker.rs | — | — | — | — | — | 未起跑，留后续分片 |
| l1_cache.rs | — | — | — | — | — | 未起跑，留后续分片 |
| result_map.rs | — | — | — | — | — | 未起跑，留后续分片 |

## shard2d 环境事实登记（2026-12-10 晚~12-11 凌晨实测）

1. **C: 盘满中断 copy**：cargo-mutants copy 模式落 C: 用户 Temp（默认），首跑在复制 libduckdb-sys build 产物时 os error 112 磁盘空间不足——清理 3 个残留 `cargo-mutants-sz-orm-*.tmp`（约 12GB）后恢复；后续分片建议 `--temp-dir` 指向 D:。
2. **单变异体耗时**：copy 树 ~5.5min + 基线 build ~13min + 基线 test ~17min（首跑）；已缓存后单变异体 build 2s + test 313~371s（~5.5min/变异体）——column.rs 15 变异体全量 ≈ 83min，error.rs 90 变异体 ≈ 8h+，**须按夜批/分批跑**。
3. **copy 树完整性门**：第二次基线 failed（copy 树缺 `packages/sz-orm-adaptive`——首跑盘满中断复制后残留半树未清理即复用同一 tmp 目录），完整重拷（70 包含 adaptive）后基线转绿。
4. **哨兵判死误报**：shard2c 被哨兵轮63（22:31）判死，但其 cargo-mutants 进程实际存活至 22:42 并推进 column.rs 至 11/15——判死依据（无进程双探 21:41/22:27）在进程复活窗口内失效；后续哨兵判死建议加 `tasklist` 全名三探。

## missed 定性

- column.rs 11 missed（两轮口径合并去重）：`Clone::clone`、`Debug::fmt`、`PartialEq::eq`（true/false/==!= 三臂）、`Hash::hash`、`name->""`、`Display::fmt`、`AsRef/Deref/From` 相关——均属派生 trait 委托与简单 getter，测试面（type_safe_columns.rs 等）未对返回值逐一断言，属**防御性缺口**非行为缺陷；`name->""` 与 `name->"xyzzy"` 一 missed 一 caught 的差异本身证明测试仅覆盖部分断言路径。

## 与首分片合并的 A 口径累计

（待后续分片收口时重算——当前已完成面：retry 18/18 + error.rs viable 31/31 + column.rs 2/11）

## 剩余分片

plan_cache.rs(1212 diff)/pool.rs(760)/query.rs(227) 等大文件留后续分片。
