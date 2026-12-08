# G20 变异覆盖 B 层滚动排期（2026-11-25）

> 依据 AGENTS.md 门禁 20 三口径（2026-11-16 重定义）：A=发布 diff 变异（主门禁，分钟级）；
> B=模块滚动全量（数小时/批）；C=全包全量（仅 sqlx 可行，43.9% 基线）。
> 本文档是 B 层滚动排期与执行记录，属排期文档而非评测报告；杀率数据均来自实测输出。

## 一、已完成基线（历史实测）

| 对象 | 杀率 | 日期 | 备注 |
|------|------|------|------|
| sqlx 全包全量（C 层） | 43.9%（887 变异体，94min） | 2026-11-16 | runner 实测；core 11725 变异体禁用单次全量 |
| plan_cache.rs（B 层首批） | 78.8%（160/372 viable） | 2026-11-16~18 | 达标（≥70%）；初期 91.7% 系局部值，随 MultiStrategyEvictor missed 回落 |
| slow_query_guard | 94.4%（59C+8T/71） | 2026-11-16 | 盲区修复批针对性单测后 |
| 2026-11-25 本会话前 | dialect / query / pool | — | 门禁 20 `--modules dialect,query,pool` 滚动队列在册，本轮未重跑 |

## 二、待滚动大模块排期（dialect/query/pool 之外，按行数与风险排序）

| 批次 | 模块 | 行数 | 优先理由 | 状态 |
|------|------|------|----------|------|
| B2 | l2_cache.rs | 4058 | 缓存核心，击穿/穿透/失效路径多 | **完成（2026-11-27 收官）：225 变异体，147C/22M/55U/1T，viable 杀率 147/170 = 86.5%**（≥70% 达标）；missed 形态分析见 §三 B2 执行记录 |
| B3 | typed_ast.rs | 3709 | SQL 生成正确性核心（Concat 等历史缺陷区） | **收官（2026-12-08 终态）：8 分片（436 变异体）`--features typed-dsl` 全量重跑全部收官——430C/2M/26U，viable 杀率 430/432 = 99.5%（≥70% 大幅达标）**。分片明细：s0 55C/s1 55C/s2 40C+2M+13U/s3 53C+2U/s4 53C+2U/s5 50C+5U/s6 55C（seq7 重建交叉验证 11:54 EXIT=0）/s7 51C。唯一 2M：`TypedSelectQuery<T>::build` 容量边界（:763 `limit > 0` guard 恒真 + `>`→`>=`），留修复批五。补测全链生效实证：补测批二/三（`2d009fa`/`822cc91`/`673b5e75`）后，早期污染期全部存疑 MISSED（extract_field_name/subquery_sql/PartitionBy/JsonPathGet 共 5 条）经干净重跑全部证伪转 CAUGHT。过程坑位登记：①SzHourlyClean 30min idle 阈值连杀五轮 D:\mutb3（cargo-mutants 慢臂静默期被误判闲置，已入 protected 列表）；②cmd 脚本 copy 目标含中文路径被 GBK 解析撕碎（ASCII-only 纪律再证）；③schtasks ONCE 定时点与手动 Run 撞车双实例（靠 out 目录 lock.json 互斥保数据）；④不名 CTRL_C（0xC000013A）击杀三次，keepalive 自动重启环（--iterate 幂等拉起）护航 12.5h 零事故收官。** |
| B4 | result_map.rs | 2759 | 结果集映射，数据正确性面 | **首轮收官（2026-12-08）：6 分片（79 变异体）`--features zero-copy` 全部收官——77C/2M/20U，viable 杀率 77/79 = 97.5%**（s4 撞车期 2 条存疑经 --iterate 复验 2 条转 CAUGHT：9C→11C）。唯一 2M：borrowed 零拷贝路径——:794 association `not_null_column` 跳行臂（`delete !`）+ :885 `pk_key_borrowed` 整函数替换（多行分组 key）。**修复批六 `1d221e0` 已杀灭**（2 测试：NULL 关联行跳过断言 + 双用户 pk_key 分组区分断言；手动突变 2/2 实证），批六后 B4 viable 预期 **100%**。此前 11-29 暂停原因（并行任务挤占构建锁）已由 B3 战役建立的 keepalive 环 + protected 白名单 + 审计日志三件套根治。 |
| B5 | migration.rs | 2646 | DDL/迁移，schema 破坏风险 | 待跑 |
| B6 | tenant_quota_rls.rs | 2398 | 租户隔离/配额，安全面 | 待跑 |
| B7 | model.rs | 2395 | 模型层公共路径 | 待跑 |
| B8 | repository.rs | 2361 | 仓储层公共路径 | 待跑 |
| B9 | transaction.rs | 2154 | 事务语义（隔离/回滚/savepoint） | 待跑 |
| B10 | hooks.rs + entity_graph.rs | 2075+2072 | 钩子链与实体图 | 待跑 |
| B11 | value.rs + pool_elastic.rs | 1846+1802 | 值通道与弹性池 | 待跑 |
| B12 | hydration_plugin.rs + accessors.rs | 1950+2089 | 水合插件与访问器 | 待跑 |

执行节奏：每批一个模块；`--jobs 2`（Windows tmp 竞态教训，-j8 必死）；独立
`CARGO_TARGET_DIR`（如 `D:/cargo-target-mut-b2`，与并行会话隔离，link.exe 1104 互杀教训）；
 Pass 线沿用 A 层主门禁 **≥70%**（低于即补针对性测试后复跑）。

## 三、本轮实际执行记录（试点：retry.rs，214 行）

- 命令：`cargo mutants --file packages/sz-orm-core/src/retry.rs --jobs 2 --no-shuffle -v`，
  `CARGO_TARGET_DIR=D:/cargo-target-mut-bt0`，cargo-mutants 27.1.0，隔离 detached worktree。
- 首次尝试直接在主工作区运行失败：cargo-mutants 拷贝工作区到 tmp 时撞上
  `.mimosa/hook-state` 扫描器会话状态文件的并发删除（os error 2）——**教训：变异跑须在
  干净 worktree 进行，避开并行扫描器/压测进程的动态文件**。
- 结果（18 变异体，总耗时 2h）：**10 caught / 5 missed / 3 unviable，
  viable 杀率 10/15 = 66.7%**，未达 70% Pass 线。
- 单变异体成本实测：build 131~426s + test 34~761s（每变异体跑全量 3333 项 lib 套件，
  慢臂均为含 sleep/时序的池/重试用例）——**印证 B 层大模块（千行级、百余变异体）
  单批需数小时专窗，且须避开宿主高负载时段**。
- missed 5 项定位（均在 `RetryPolicy::delay` 抖动臂与 `rand_simple`）：
  `0.5+rand→0.5*rand`、`乘→加`、`rand_simple→0.0`、`rand_simple→-1.0`、`/→%`。
  已按变异形态定向补测 `test_retry_policy_delay_jitter_bounds_and_spread`
  （[packages/sz-orm-core/src/retry.rs:131](../../packages/sz-orm-core/src/retry.rs#L131)：
  200 样本逐条断言 [500,1500) 界 + min<1000 + 散布>0，逐条对应杀灭上述 5 形态），
  retry 模块 21/21 通过；**变异复跑验证留待 B2 批窗口**（单轮 2h，本会话不重跑）。
- 试点结论：流程跑通（含失败重启），小模块全文件轮约 2h；B2 起按 §二 排期执行，
  每批一个模块、`--jobs 2`、独立 target、干净 worktree、Pass 线 70%。
- **复跑收口（2026-11-26，HEAD 012b61d7，同 worktree 同 target 续跑）**：
  18 变异体 → **14 caught / 0 missed / 3 unviable / 0 timeout，viable 杀率 100%（14/14）**
  ——首轮 5 项 missed 复跑逐一核实：4 项转 CAUGHT、1 项（`+`→`*`）经 cargo-mutants
  语义分析转 UNVIABLE（替换后必编译失败），missed.txt 清空，试点达标（>70% 线）并闭环。
- **B2 首启失败登记（调度教训）**：B2 与 retry 复跑共享同一 worktree，
  cargo-mutants 启动时争用 `mutants.out` 目录锁（os error 33 → rename 时 error 5），
  B2 启动即死（0 变异体执行）。**纪律修正：同一 worktree 同一时间只允许一个
  cargo-mutants 实例；并行批必须各自独立 worktree + 独立 target + 独立输出目录。**
  B2 重启留待下一窗口（独占 worktree）。

### B2 执行记录（l2_cache.rs，2026-11-26~27 收官）

- 命令：`cargo mutants --file packages/sz-orm-core/src/l2_cache.rs --jobs 2 --no-shuffle -v`，
  `CARGO_TARGET_DIR=D:/cargo-target-mut-b2`，独占 detached worktree `D:/tmp/szorm-mut-wt-b2`，
  HEAD 012b61d7 基线。
- 中途事件：①磁盘满（D: 1.7MB free）致 libduckdb-sys cl.exe 失败——清理
  `D:/cargo-target-mut-b2` 及闲置 tmp 目录释放 75G 后重启；②cargo-mutants 拷贝工作区时
  撞并行会话动态文件（os error 2）——再次印证"变异跑必须干净 worktree"纪律。
- **终版（官方 outcomes.json）：225 变异体，147 caught / 22 missed / 55 unviable /
  1 timeout（2256s 超时系 evict_expired += 变异触发长跑臂），viable 杀率
  147/170 = 86.5%，达标（≥70% Pass 线 +16.5pp）。总耗时约 35h（跨 2 夜，含磁盘满
  中断与重启），实际纯跑约 20h。**
- 调度事实修正：启动摸底估 288 变异体系含语义分析前粗筛；实际 225（55 个
  unviable 在语义分析阶段淘汰）。小时吞吐 0~27 个/时波动大——慢臂（含 sleep/时序
  的池/失效路径测试 400~700s）与快臂（编译期失败 34s）混杂，排期估算应以
  viable 占比 × 慢臂占比双因子估计，不能按恒定 6.5min/个 线性外推。
- **missed 22 项形态归因**（杀率 86.5% 下不阻断，登记为 B3 后补测参考）：
  1. **LRU 迭代/统计类 4 项**（398 iter_keys once("")、416 len→0、483 next 两臂）——
     LruIter 语义测试只断言存在性未断言全序；
  2. **边界比较类 6 项**（783/832/1087/1334 的 `>`↔`>=`、635/1645 的 `!=`↔`==`）——
     测试用例恰好落在边界外一拍，未钉死"等值瞬间"行为；
  3. **Redis TLS validate 拒绝路径 4 项**（1506~1517 `delete !`）——validate 的
     非法配置负向用例缺失（Redis 环境门控下无真连消费）；
  4. **invalidate 静默路径 3 项**（1006/1614 no-op 存活）——失效操作无副作用断言；
  5. 其余 5 项散点（1360 set 内 +、835 clear 计数 += 等）。
- 收尾状态：主 worktree `mutants.out` 完整保留（caught/missed/unviable/timeout 四清单 +
  逐变异体日志），补测后可用 `--in-diff` 或续跑缓存复核。

## 四、坑位纪律（历史教训固化）

1. cargo-mutants Windows tmp 竞态：必须 `--jobs 2`。
2. 独立 `CARGO_TARGET_DIR`：并行变异跑共享 target 会 link.exe 1104 互杀。
3. **feature 门控模块须顶层级 `--features <feat>` 透传（控制编译 cfg），仅 `-- --features` 不够**——B3 教训（2026-11-30）：typed_dsl_ext 门控代码在 cfg 缺 typed-dsl 时不编译，cfg(test) 补测同步失效，产生成片假 MISSED。
4. 增量缓存假 MISSED：touch 重编译 + 手动应用突变实证可杀后再计杀率。
5. 中断后必须 `grep -rln "changed by cargo-mutants"` 检查残留并 `git checkout` 恢复。
6. 跨包核心逻辑需 `--test-package` 消除变异盲区（如 pool 回归测试在 sz-orm-sqlx）。
7. **分片跑必须各自 `-o` 输出目录**——共享 mutants.out 会被后启轮 iterate 归档覆盖（B3 shard1 数据丢失教训）。
8. **长跑实例托管：schtasks 计划任务 > wmic process call create > PowerShell Start-Process**（后者拉起的实例几小时后随机早夭）；判活用 wmic ProcessId 计数，tasklist 管道中文表头乱码致 grep 误判。
9. **D:\tmp 会被外部磁盘清理整体清空**——变异 worktree/log/cmd 放 /d/tmp 有被删风险，跑前确认关键产物仍在；丢失后 `git worktree prune` + 重建（注意 main 被主仓占用时用 `--detach`）。
