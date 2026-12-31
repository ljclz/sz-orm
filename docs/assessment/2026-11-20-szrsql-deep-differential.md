# szrsql 深度差分补齐 + 上游 HEAD 回归发现（SZ11~SZ13，2026-11-20）

> 深度差分推进队列收官后的 szrsql 自身补齐：对照统一六块深度模板，M4（RR 快照）/M3b（savepoint 栈）/M6（批量）已覆盖，本批补 **JOIN 全族 / 子查询+UNION / 锁行为** 三块（SZ11~SZ13，+约 190 行）。
> 测试载体：[packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs](../../packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs)。
> 实例：szrsql 上游仓库 HEAD（ea040bc0）release 构建，本机 6544 trust（soak 常驻 5433 为旧二进制，复测须重建 HEAD 二进制——既有教训）。

## 一、新增载荷块（PG 语义族同载荷）

- SZ11：JOIN 全族（INNER=3 / LEFT carol COUNT=0 / RIGHT=4 孤儿 NULL）——packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1126
- SZ12：子查询家族（标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6）——packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1218 ✅
- SZ13：锁行为——FOR UPDATE 行锁 + SET LOCAL lock_timeout='300ms' → **55P03** + 释放后 NOWAIT 立即可得——packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1281 ✅

## 二、结果与上游缺陷/回归定性（4 项 FAILED 全部为 szrsql 上游问题留档）

套件终态：**19 passed / 4 failed**（M1~M9 功能面 17 项 + SZ2/SZ5 全过；4 个 FAILED 均为 szrsql 上游缺陷/回归，sz-orm 侧断言保持 PG 正确语义不入册假绿）。

> **复现环境注（红队 P2-2，2026-12-31 归拢）**：「19/4」只在**指定实例+指定二进制**下可复现——szrsql 上游 ea040bc0 release 构建 @ 本机 6544 trust（`SZ_ORM_SZRSQL_URL` 注入；soak 常驻 5433 为旧二进制不可用）；服务下线时套件静默全绿（try_pool skip-as-pass，[packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:23](../../packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs#L23)）。后续各轮复测的实例/端口/耗时已逐轮登记（§三-A ~ §六：6544@fd9c36e74→64804714f→53607d467 21/2、6543@6ed44c94f 23/23 30.04s、6553@e8aeda04c 21/2）。处置全录见本报告 §三-C（红队 P2-2 处置登记）。

| 项 | 定性 | 证据 |
|----|------|------|
| **SZ11 新发现上游缺陷** | LEFT JOIN 无匹配行的 COUNT(o.id) 返回 **1**（NULL 行被计入计数，等价 COUNT(*) 语义；PG18 应为 0）——与 ClickHouse defaultValue 填充同型 | packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1184，DEBUG 实测 alice=2/bob=1/**carol=1** |
| **SZ1 回归** | upsert ON CONFLICT..EXCLUDED 冲突更新不生效（11-14 矩阵时通过） | packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:783 |
| **SZ3 回归** | FK ON DELETE CASCADE 不级联（子行残留 1） | packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:923 |
| **SZ4 回归** | CTE builder（with_cte/with_recursive_cte）失败 | packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1020 |

- SZ12/SZ13 **一次通过**——子查询/UNION/锁/lock_timeout（55P03）语义与 PG 一致。
- 上游 11-13 以来 60+ 提交（五大能力审计/lineage/TDS/perf 批）后引入回归的可能性高；SZ1/SZ3 在 11-09~11-14 两轮矩阵差分均通过。

## 三、处置（sz-orm 侧纪律）

1. 四项 FAILED 保持**正确语义断言**入册（不改动断言迁就上游——禁止假绿）。
2. 上游反馈材料：本报告 + 复现 SQL（szrsql 仓库只读，ADR-0001 同样适用；修复 PR 由上游线处理）。
3. sz-orm 侧门禁：fmt ✅（已格式化后复验 19+4）/ clippy -D warnings ✅ / G9 --strict **46/46 Safe** ✅ / G37 **0 命中** ✅。
4. 后续：待 szrsql 上游修复后复跑本套件（SZ_ORM_SZRSQL_URL 指向重建的 HEAD 二进制），四项应转绿。

## 三-A、复测（2026-11-21，上游回执 fd9c36e74 已合入 master 77af0b335）

上游回执要点：SZ11/SZ3 已修复（附回归锁与差分证据）；SZ1/SZ4 请以 ≥ fd9c36e7 重建二进制复测。复测执行：pull master（77af0b335）→ release 重建 szrsql.exe（构建时间晚于修复提交）→ 6544 干净数据目录重跑全套件。

| 项 | 复测结果 |
|----|---------|
| SZ11（LEFT JOIN COUNT） | ✅ **转绿**（修复确认） |
| SZ3（FK CASCADE） | ✅ **转绿**（修复确认） |
| SZ13/SZ12 | ✅ 通过（不回归） |
| **SZ1（upsert EXCLUDED）** | ❌ **仍失败**——冲突更新不生效（[integration_szrsql_matrix.rs:783](../../packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs#L783)）；独立探针定性：简单协议下通过、**扩展协议 prepared 路径失败 + DROP TABLE 延迟可见性缺陷复合**（见 §三-B） |
| **SZ4（CTE builder + 参数化）** | ❌ **仍失败**——`QueryError("protocol error: there is no parameter $1 in this plan: parameter substitution does not cover this statement form (M1 guard)")`：szrsql 扩展协议对 WITH 子句 prepared 参数替换不支持（[integration_szrsql_matrix.rs:1020](../../packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs#L1020)）；简单协议同形态通过（见 §三-B） |

套件复测终态：**21 passed / 2 failed**（SZ1/SZ4 上游缺陷继续留档，断言保持 PG 正确语义）。复测证据：/d/tmp/sz_retest.log。

## 三-B、独立探针定性（2026-11-21，psycopg2 裸客户端 × 6544 HEAD）

上游称「SZ1/SZ4 失败系旧二进制所致，HEAD 本就通过」。以 psycopg2（简单查询协议）对 ≥64804714f 二进制独立探针：

- **SZ1 形态（upsert EXCLUDED）简单协议下通过**（v=99 正确）
- **SZ4 三形态（参数在 CTE/参数在主查询/无参 CTE）简单协议下全部通过**

→ 引擎核心语义正确；**sz-orm sqlx 驱动走扩展协议（prepared plan）路径触发 szrsql 参数替换缺陷**（SZ4 报 "no parameter $1 in this plan (M1 guard)"）。

**新发现上游缺陷（探针实测）**：`DROP TABLE` 后同名表 `CREATE TABLE` + `INSERT` 撞**已删除表的残留主键数据**（duplicate key Int64(1) already exists）——DROP 可见性延迟/异步生效缺陷；该缺陷复合影响 SZ1 的 DROP→CREATE→INSERT 链（旧数据残留使 ON CONFLICT 行为异常）。

复测终态不变：**21 passed / 2 failed**（SZ1/SZ4 留档；失败根因=扩展协议参数替换缺陷 + DROP 延迟可见性缺陷，均为 szrsql 上游）。

## 三-C、红队 P2-2 处置登记（skip-as-pass 环境条件性）

红队 P2-2：try_pool 不可达时整套装静默跳过算通过，留档状态只在指定实例+二进制下可复现。处置：①测试均 #[ignore] 门控不入默认套件（既有）；②报告与 CHANGELOG 均已登记「复测须重建 HEAD 二进制 + 指定实例」教训；③本报告复测章节记录每次复测的二进制 commit（fd9c36e74 → 64804714f）与实例端口（6544），可复现路径完整。风险评级维持低（skip 需同时满足 env 未注入 + 服务下线，且留档断言不因此改变）。

## 三-D、终态转绿（2026-11-21，sz-orm 侧对 master tip 复测）

szrsql 侧按回执修复并合入 master 后，sz-orm 侧以**隔离 worktree**（`git worktree add`，不触碰上游 WIP 工作树）@ master tip `6ed44c94f` 重建 release 二进制真连复测（`CARGO_PROFILE_RELEASE_LTO=off` 环境变量覆盖构建，纯优化差异不改语义；6543 trust 实例）：

| 项 | 终态 |
|---|---|
| **SZ1（upsert EXCLUDED）** | ✅ **转绿**（DROP 缓存同步失效修复生效） |
| **SZ4（CTE builder + 绑参）** | ✅ **转绿**（扩展协议参数替换全量递归补齐生效） |
| SZ11（LEFT JOIN COUNT） | ✅ 通过（fd9c36e7 复测已转绿，本轮维持） |
| SZ3（FK CASCADE） | ✅ 通过（fd9c36e7 复测已转绿，本轮维持） |

- **套件终态：23 passed / 0 failed**（packages/sz-orm-sqlx/tests/integration_szrsql_matrix.rs:1192 全量 `--ignored`，30.04s）；配套零回归：`integration_szrsql` 8/8 + `integration_szrsql_kill_recover` 1/1；编辑后终态文件复跑仍 23/23。证据：`/d/tmp/sz_final_flip_20261121.log`
- **提交归属勘误（证据核实）**：上游回执将两个缺陷修复归于 `64804714f`，经 `git show --stat` 核实该提交为 G-A~G-E 五项（parser.rs +473 / session.rs +50，**未触碰 executor.rs**），且以其终态提交 `ac1d00852` 构建复测仍 **21 passed / 2 failed**；两个缺陷的实际修复落在 **`53607d467`**（2026-11-21 09:20:59，"EXCLUDE 排他约束全链路实现" 提交内含）——executor.rs +538 行含 "G-参数修复（2026-11-21，sz-orm SZ4）" 注释（`substitute_parameters_in_plan` 覆盖 With/CTE/Projection/Aggregate/Sort/IncrementalSort/Limit/Distinct/SetOp/Join(LATERAL) 等全量递归），session.rs 含 "G-D-2 修复（sz-orm SZ1）：同步失效 fast_path_table_cache"（含 CASCADE 依赖表）。教训：**回执提交号必须以 `git log -S`/`--stat` 机械核实后再选复测基线**
- sz-orm 侧同步：SZ11 留档注释更新为"上游已修复"（integration_szrsql_matrix.rs:1192）、M4 陈旧断言消息清理（:659）、M5b 注释纠偏（:667，DISCARD 已支持后测试保留池稳定性验证语义）
- 构建坑登记：本机后台 shell 下 cargo 长构建会在 szrsql-bin 最终编译阶段被静默终止（exit 127×3 次，无错误输出无事件日志；同一命令前台 5m08s 成功）——**跨仓库长构建须前台执行**；szrsql `[profile.release] lto = true` 的链接内存峰值会放大该问题

## 三-E、2026-11-25 复测（master tip `15cdf46bd`，含 RLS/PERF 修复族）

szrsql master 自 `6ed44c94f` 后合入 RLS 修复族（ADV-04/12/23/24，含 PK 点查快路径 RLS 读过滤、系统表身份函数去硬编码）与 PERF-19/21 根修等 60+ 提交。sz-orm 侧隔离 worktree @ `15cdf46bd` 重建（前台 8m53s）真连复测：

- 首轮 **19 passed / 4 failed**（M4 空读 / SZ1 EXCLUDED / SZ4 M1 guard / SZ5 not-null violation）——**独立探针（psycopg2，简单+扩展协议双形态）证明四项形态引擎语义全部正确**：SZ1 冲突更新 v=99、SZ4 CTE 绑参 count=2、M4 新连接可见性 (100,)、SZ5 报 23502 与 PG18 一致
- **根因定性**：SZ5 是 sz-orm 测试自身 SQL 不合法（INSERT 漏无默认值 PK 列 id——PG 语义本应 23502，旧版 szrsql 宽松自动补 id 掩盖了这一点；本批上游对齐 PG 严格拒绝，属正确性改进）。该非法 INSERT 的错误状态污染服务器端共享状态，连带 M4/SZ1/SZ4 假失败——**修正测试 SQL（显式提供 id）后套件连续 3 轮 23/23 全绿**，零回归 `integration_szrsql` 8/8 + `kill_recover` 1/1
- sz-orm 侧修正：SZ5 INSERT 显式提供 id 并注释缘由（integration_szrsql_matrix.rs:1072）；断言与覆盖面不变
- 证据：/d/tmp/sz_probe_1125.py（四形态双协议探针输出）；教训：**套件批量失败时先找共同污染源（如单测试的非法 SQL 错误状态），勿急于登记多个上游缺陷**；旧版引擎的宽松行为可能掩盖测试 SQL 不合法——引擎收紧后会以"无关测试批量假失败"的形式暴露

## 三-F、2026-11-27 复评（master tip `e8aeda04c`，69 提交增量：RLS ADV-26/27/28 根修族 + WAL 恢复 m4 根修 + RR 快照冻结合并 + PERF-22/24 + JSONB ? 系根修）

sz-orm 侧同步 17 提交（G20 变异滚动 + 知识图谱门禁）。隔离 worktree @ `e8aeda04c` 重建（前台 21m47s），`--no-wal` 起独立端口 6553（6543 被并行 perf 实例抢占不争抢）真连复测：

| 项 | 终态 |
|---|---|
| SZ1（upsert EXCLUDED） | ✅ 转绿——**根因是 sz-orm 断言而非引擎**：新 tip 下 `v` 列 Describe 报 INT4（旧 tip INT8），sz-orm 解码 `Value::I32(99)` 而 SZ1 断言硬编码 `Value::I64(99)`；改用 `value_as_i64` 多宽度解码（SZ11 批既有 helper）。写路径 EXCLUDED 冲突更新全程正确（残留表实测 v=99） |
| **SZ4（CTE + 绑参）** | ❌ **真实上游缺陷复发留档**——CTE + `$1` 经扩展协议报 M1 guard。裸 socket 系统性复现：匿名/命名 statement、带 OID 声明、带 Describe statement/portal、text/binary 参数格式、`$1::int` cast 全形态均失败；简单协议字面量正常。psycopg2 探针"通过"经 `mogrify` 实证为**参数内联（从未走绑参）**，不作协议层对照。定性：`substitute_parameters_in_plan` 的 With 节点覆盖在扩展协议 plan 路径漏替（11-21 修复未覆盖该入口） |
| **SZ13（lock_timeout）** | ❌ **新发现上游缺陷留档**——`SET LOCAL lock_timeout='300ms'` + FOR UPDATE 被锁行不报 55P03 反而返回空集（psycopg2 复刻确认）；NOWAIT 形态 55P03 正常对照（锁本体有效，仅 lock_timeout GUC 未接线到锁等待路径）；无超时 FOR UPDATE 阻塞行为正常 |
| 其余 20 项（含 SZ11/SZ12/M4/M5 系列） | ✅ 全过 |

- **套件终态：21 passed / 2 failed**（SZ4/SZ13 上游缺陷留档，断言保持 PG 正确语义）；默认套件 23 ignored 不假红；零回归 `integration_szrsql` 8/8 + `kill_recover` 1/1
- 证据：探针 /d/tmp/sz_probe_1125.py、/d/tmp/sqlx_repro（sqlx 最小复现）、裸 socket 定性序列（对话内嵌）；复测环境教训：**跑前必须核对 6543/6553 监听进程的 CommandLine 归属**（本轮首轮 21/2 实际打在并行 perf 实例 WAL 开旧二进制上；psycopg2 mogrify 内联参数的教训已登记——**psycopg2 不能作为扩展协议绑参的对照客户端**）
- 上游反馈口径：SZ4（扩展协议 CTE 绑参 M1 guard，全形态复现路径已列）+ SZ13（lock_timeout 未接线，NOWAIT 正常对照）两项可独立复现

## 三-G、2026-11-27 终态转绿（master tip `da1b489d7`，修复提交 `d235d50eb`）

上游按 SZ4/SZ13 反馈批修复合入（`d235d50eb` "CTE/set_op 参数替换下钻根修 + lock_timeout/NOWAIT 接线与 FOR UPDATE 拒缓存"）。sz-orm 侧隔离 worktree @ tip `da1b489d7` 重建（前台 13m21s），`--no-wal` 独立端口 6553 + **CommandLine 归属核对**（本轮起为固定流程）真连复验：

| 项 | 终态 |
|---|---|
| **SZ4（CTE + 绑参）** | ✅ **转绿**——sqlx 扩展协议 + 裸 socket 匿名/命名双形态终验全过（参数替换下钻修复生效） |
| **SZ13（lock_timeout）** | ✅ **转绿**——被锁行带超时 FOR UPDATE 恢复 55P03（lock_timeout 接线生效） |
| 其余 21 项（含 SZ1/SZ5/SZ11/SZ12） | ✅ 全过 |

- **套件终态：23 passed / 0 failed ×3 轮稳定**（多线程并发形态）；零回归 `integration_szrsql` 8/8 + `kill_recover` 1/1；SZ4/SZ13 测试注释转正为已修复口径（fmt 清）
- 门禁：audit-verify 通过 0 失败 + G35/G36/G12/G33 过
- 深度差分全链五轮复评（11-20 首测 19/4 → 11-21 23/23 → 11-25 23/23 → 11-27 午 21/2 → 11-27 晚 23/23）收官：**当前 master 全绿零留档**

## 四、登记

- CHANGELOG [Unreleased] 条目随本批 commit 更新。
- panorama §5-0 深度差分队列状态同步（szrsql 自身补齐三块 + 4 项上游缺陷/回归发现）。
