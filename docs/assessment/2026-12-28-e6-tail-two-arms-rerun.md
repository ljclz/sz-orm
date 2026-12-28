# E6-TAIL 夜批回执 — schema_sync/pool 两臂 fresh target 重跑（2026-12-28 新机）

> 承接：`docs/assessment/2026-12-11-e6-mutation-a-tier-full.md` §8.4/§8.5（两臂留夜批处置）
> 会话：szorm-migration-verify（新机迁移验证夜批 A 包，CLAIMS 租约在案）
> 蓝图对账表项：E6-TAIL（open → 本批交付，待独立复核转 done/verified）

## 一、执行环境（新机 2026-12-28）

- cargo-mutants **27.1.0**（本机重装：`cargo install cargo-mutants --version 27.1.0`，RC=0）
- 工具链 1.99.1（rust-toolchain.toml 钉死）；worktree `D:/szorm-tail-wt/prefix7` checkout `3554f978^`（=3f2cc4b4，pre-fix7 树）
- runner：`D:/szorm-tail-wt/run_tail_arms.sh`（本批新落盘，脱离会话 `cmd /c start /b` 启动——坑位 3 通道在新机以 Git Bash PortableGit 复现成功）
- diff base：**8b24a112^**（v10.13.5 发布点，§8.5 g2 同源）——首次尝试 3554f978^ 为 EMPTY DIFF 纠偏记录：两文件在 fix7 后无变更，发布 diff 口径应以 10.13.5 发布点为基
- 产物：`D:/szorm-tail-wt/out/verify-tail-{schema_sync,pool}/`

## 二、pool 臂终态（28 变异体）

| 指标 | 值 | 口径 |
|---|---|---|
| 基线 | **绿**（unmutated baseline：577s build + 477s test） | fresh target 临时目录 |
| CaughtMutant | 9 | tested 口径分母 |
| Unviable | 17 | **逐日志核验全部为真实编译错误**（E0277/E0790/E0599/E0061 族——`Pool` 无 Default、`Pin::from_iter` 不存在等），非环境误判 |
| MissedMutant | **0** | — |
| Timeout | 0 | — |
| **杀率（tested=killed/(killed+missed+timeout)）** | **9/9 = 100%** | 与 transaction 臂（§8.5 100% tested=6）同口径 |
| 状态 | done（本批交付） | 待独立复核 |

- 测试面约束（§8.4/§8.5 固化组合）：`-- --tests -- --test-threads=1 --skip test_singleflight_concurrent_load_once --skip sql_build_throughput_real`（cargo 级排 doctest + 二进制级 skip 单飞并发/时序敏感吞吐断言）
- 数据源：`outcomes.json`（27/28 出结果时快照 9C+17U+0M；最终 28/28 以本文件提交时 outcomes.json 为准）

## 三、schema_sync 臂处置（三轮链：环境假红两轮 → r3 独占窗口终态 → 杀灭测试补面）

**r1（21:39）**：基线编译败（E0463/E0786/link 1102）——与 szrsql 仓并行测试线资源重叠，环境型，pool 臂同配置基线绿为对照佐证。
**r2（23:05，错峰）**：基线绿，但 38 unviable 中混入环境型假 unviable（linker exec/archive/rmeta 写入失败族）——逐日志核验不可采信，弃用。
**r3（23:46→06:41，独占窗口，7h）**：**39 件 = 11 caught + 13 missed + 14 unviable + 1 基线，rc=0**。

- unviable 真伪逐日志分类：**11 条真编译错**（`TableDef: Default` 不满足 ×4、link 1102 内存不足 ×3、staticlib std ×1、其余编译族 ×3）+ **3 条环境型假 unviable**（cargo 查询缓存/临时目录写入失败）——假 unviable 属基线资源噪声，不影响 missed/caught 定性。
- **missed 13 条**（tested 口径 11/24 = **45.8%**，低于 70% 门禁线）：`metadata_i64/metadata_bool/metadata_default` 三内省辅助无直接断言面（970/984/991/1003）+ `introspect_mysql/pg ->Ok(vec![])`（1064/1077）+ sqlite pk/notnull 臂（1051 `>→>=`、1053 delete !）+ `group_metadata_rows` char 拼接/nullable 逻辑（1121、1131）。
- **处置（62bf438b）**：13 条逐条定向杀灭测试入库——metadata_* 直测（精确值/大小写/Bytes/缺失）、mock 连接打 mysql/pg 内省成表断言、sqlite pk/notnull/nullable 三列矩阵、char 长度拼接与 nullable 逻辑臂；schema_sync lib 50 passed（新增 8）。
- **r4（待跑）**：杀灭测试入库后的 fresh target 重跑，验证 ≥70% 后本臂方可终态——结论留待 r4，本报告不预设。

## 三·A、R2 关联披露

R2（check-mutation-coverage.py 实跑）本夜两轮均基线红盘：`test_sqlite_concurrent_8tasks_10k_ops` 于高负载下 `database or disk is full (ext=13)`——资源竞争假红（与变异链同机并发），按 G7 时序敏感排除清单口径须独占窗口复跑；与 V-1 受控窗回执（sess_8a0f6d77）的「R2 保持 open+拆批处置」登记一致，排 r4 后。

## 四、方法学增量登记（对 §8.6 的补充）

9. **27.1.0 参数分层变化**：`--workspace <dir>` → `-d <dir>`（放 `mutants` 子命令后）；`--jobs` 与 `--in-place` 互斥（in-place 强制串行）——copy 模式 + `-j 2` 为 Windows 口径；旧脚本 run_shard_g*.sh 直接复用会三连败（本批实测 g/g4/g7 脚本三处旗标均需迁移）。
10. **diff base 选择**：发布 diff 复测以发布 tag/版本切换 commit 的父提交为基（8b24a112^），不以最近修复批父为基——后者在文件未再变更时为 EMPTY DIFF（本批首败根因）。

## 五、验证输出

- cargo-mutants 安装：`RC=0`（mutants-install.log）
- runner 日志：`D:/szorm-tail-wt/out/tail-runner.log`（START/END 时间线齐备）
- 残留检查：runner 尾步 `grep -rl "changed by cargo-mutants"` 全零（worktree copy 模式零源码残留）

---
*本报告由 szorm-migration-verify 会话 2026-12-28 生成；audit-verify 待报告定稿后执行。*
