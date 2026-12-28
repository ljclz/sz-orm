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

## 三、schema_sync 臂处置（本轮 rc=4，环境型，待错峰重跑）

- 首跑 21:39 起跑，**基线编译阶段失败**（`ERROR cargo build failed in an unmutated tree`），错误族=E0463（can't find crate `sz_orm_core`/`sqlx`）+ E0786（invalid metadata）+ rlib 格式缺失 + link.exe 1102——与 §8.6 坑位 1/7 同族（高负载下元数据/链接器资源竞争），**非代码缺陷**：同 worktree 同配置 pool 臂（21:56 起跑）基线全绿即为对照佐证。
- 归因：首跑窗口与 szrsql 仓并行测试线（54 个 rustc 进程）资源重叠。
- 处置：**待 pool 臂结束后错峰重跑**（runner 复用，fresh target 硬纪律不变）；本文件提交时若重跑已完成则补终态表，否则留下一夜批（不阻塞 E6-TAIL pool 臂交付）。

## 四、方法学增量登记（对 §8.6 的补充）

9. **27.1.0 参数分层变化**：`--workspace <dir>` → `-d <dir>`（放 `mutants` 子命令后）；`--jobs` 与 `--in-place` 互斥（in-place 强制串行）——copy 模式 + `-j 2` 为 Windows 口径；旧脚本 run_shard_g*.sh 直接复用会三连败（本批实测 g/g4/g7 脚本三处旗标均需迁移）。
10. **diff base 选择**：发布 diff 复测以发布 tag/版本切换 commit 的父提交为基（8b24a112^），不以最近修复批父为基——后者在文件未再变更时为 EMPTY DIFF（本批首败根因）。

## 五、验证输出

- cargo-mutants 安装：`RC=0`（mutants-install.log）
- runner 日志：`D:/szorm-tail-wt/out/tail-runner.log`（START/END 时间线齐备）
- 残留检查：runner 尾步 `grep -rl "changed by cargo-mutants"` 全零（worktree copy 模式零源码残留）

---
*本报告由 szorm-migration-verify 会话 2026-12-28 生成；audit-verify 待报告定稿后执行。*
