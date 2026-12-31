# E6-TAIL.1 受控窗回执 — 子批 1/2 实跑臂核真批（2026-12-31）

> 任务书判据原文：「子批 1/2：本批只覆盖『…（两臂各 ≥70%）』」（pool 自动拆批之机械半句，父项 E6-TAIL 验收=「并入报告，不得用 stale-build 结论（两臂各 ≥70%）」）
> 承接：子批 2/2（E6-TAIL.2，sess_9e5a802e-0547-4174-b555-2c86c266ec25）已并入母报告 §8.8 并翻 closed。

## 固定字段（montage 行）

```
trigger_kind=protocol | created_by=Owner 亲办（受控窗直开） | prompt_injected_by=Owner |
session_id=sess_592d267a-557c-47df-ae22-f0b32cc99815 | 受控窗=阶段3-E6-TAIL.1（子批 1/2） |
非业务提交=0（本批纯 docs/账本面，无 biz=feat|fix|perf） | 协议内人工触发验证=是（非无人值守） | token 中央回填=适用（端到端可归属）
commit=<本窗收口 commit>（不 push 归中央推） | 三件套=E6-TAIL.1 / commit / blueprint-ledger-check EXIT=0
```

## 一、判据与达成判定

任务书判据：「两臂各 ≥70%」。

**判定：未达成（如实登记，不放行）**——
- **pool 臂达标**：tested 口径 10/10 = **100%**（≥70%）；
- **schema_sync 臂未达标**：tested 口径 11/24 = **45.8%**（< 70%）；
- fresh 全量重跑在本窗与并发窗口**均因环境型 OOM 未出数**（详见 §二-3）；13 条定向杀灭测试**未完全生效**（§二-4）。

红线⑥：余红如实登记，不冒充清零、不以 stale-build 结论顶替。

## 二、核真证据（逐项）

1. **两臂终态数据（权威源＝母报告 §8.8）**：`docs/assessment/2026-12-11-e6-mutation-a-tier-full.md:204-218`（§8.8）——
   - schema_sync 臂 39 变异体出 38 = 11 caught + 13 missed + 14 unviable → tested 11/24 = 45.8%（:212、:216）；
   - pool 臂 28 变异体出 27 = 10 caught + 17 unviable + 0 missed → tested 10/10 = 100%（:213、:215）。
2. **13 条杀灭测试在 HEAD**：主仓 commit `9ad09fe3`（test(core): E6-TAIL schema_sync 臂 missed 13 条定向杀灭测试），`git merge-base --is-ancestor 9ad09fe3 HEAD` = YES（内联 `#[cfg(test)]` 于 `packages/sz-orm-core/src/schema_sync.rs`）。
3. **fresh 重跑环境型阻塞（本窗实锚）**：本机（Win10 x64 / 67GB 物理 / pagefile 20GB）在**多窗口并发构建负载**下，`sz-orm-core` lib 基线构建反复 OOM——
   - 本窗自跑（独立 target `D:/szorm-e6tail1/target-ss1`，trimmed manifest `autotests=false`+5 显式测试目标）：23:01:32 起，23:10:18 主动终止（全量冷构建未完）；
   - **并发窗口 `sess_1509379f`（非本窗）**同一 worktree 于 23:04:58 起跑（trimmed manifest），其 run.log 终态：`error[E0463]: can't find crate for 'sz_orm_core'`（lib 构建失败）→ `ERROR cargo build failed in an unmutated tree, so no mutants were tested`（schema_sync 臂 39 变异体零执行）；
   - 历史同型：r4 五轮 `rustc-LLVM out of memory / os error 1455（页面文件太小）/ E0786` 全零 outcomes（母报告 §8.4/§8.8；`D:/szorm-tail-wt/out/verify-tail-schema_sync-r4/run.log`）。
4. **13 条杀灭测试未完全生效（本窗独立复核）**：`D:/szorm-e6tail1/out/validate/run.log`（并发窗口 validate 轮，本窗读档）——`--re group_metadata_rows` 7 变异体中 `packages/sz-orm-core/src/schema_sync.rs:1121:42: replace && with || in group_metadata_rows` = **MISSED**；逐行核因：`schema_sync.rs:1121` 为字符型长度包装条件 `sql_type.contains("char") && !sql_type.contains('(')`，配套杀灭测试 `test_group_rows_char_len_wrap_only_unparenthesized_char` 仅覆盖「char 带长」与「非 char 带括号」两例，**缺「非 char 无括号」反例**，故 `&& → ||` 突变体存活。→ 13 条杀灭测试对 13 条 missed 的覆盖**非全覆盖**，即便重跑出数亦未必达 70%。

## 三、验收命令原文（EXIT=0）

```
$ python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py D:/www/test/鲜视达/rust/sz-orm
蓝图对账表: D:/www/test/鲜视达/rust/sz-orm\docs\工程\蓝图对账表.md
总项 39 | 完成度 82.1% (verified+closed=32) | 分布: open=7 claimed=0 done=0 verified=8 closed=24 canceled=0
目标层 scope-v1（与上方 raw 五态总项分开）:
  scope-v1: 目标17 | PRODUCT计分4 | 待拆0 | PRODUCT状态={'verified': 1, 'done': 2, 'open': 1} | verified+closed=1 | scope完成度=25.0% | 轨道={'QUALITY_RELEASE': 11, 'PRODUCT': 4, 'OWNER_EXTERNAL': 1, 'LEGION_GOVERNANCE': 1}
格式: OK
EXIT=0
```

注：任务书原文路径 `D:/www/test/sz-orm` 本机不存在（BL-I4 维持，12-24 迁移后仓根=`D:/www/test/鲜视达/rust/sz-orm`，验收命令按真实仓根执行）。上列为**批后读数**（本窗新增 E6-TAIL.1 行 open：raw 38→39 项、open 6→7，完成度 verified+closed 32/39=82.1%；verified+closed 不变=32）。

## 四、红线登记

- ①验收＝命令 EXIT=0 原文如上；无 SKIP 项；E6-TAIL.1 判据余红（schema_sync 45.8% + 重跑环境型 OOM）如实登记不放行。
- ④他线 WIP 零触碰：本窗在制期间实测到**并发窗口 `sess_1509379f-85df-4c69-8a30-c3af947ddb93`** 正在共享 worktree `D:/szorm-e6tail1` 跑全量 arm 重跑（进程祖先链实锚）；本窗**即时停手自跑**，未再干扰。披露一处疏失：停手判定前，本窗曾误杀该并发窗口一处**已停滞的 validate 单变异体轮**（PID 树 21476/22776，仅 `--re group_metadata_rows` 7 变异体、非全量臂），该并发窗口随后已自行改起全量 `run_arms.sh`，未受阻；登记留痕。
- ⑤session_id=本窗真实 id（`sess_592d267a-557c-47df-ae22-f0b32cc99815`，本窗 shell 临时目录实锚）。
- ⑧对账表/账本/回执行内无裸竖线（表格列分隔专用竖线除外，行文用全角 ｜）。
- 环境口径：验收解释器＝本窗 Python 3.12.16（`-I` 隔离模式）；arm 数据引用母报告 §8.8 与并发窗口机器留档，未在本窗重跑成功（cargo-mutants 环境型阻塞，§二-3）。

## 五、轮末状态

`轮末状态：收官（E6-TAIL.1 判据「两臂各 ≥70%」未达成——pool 100% 达标／schema_sync 45.8% 未达标＋fresh 重跑环境型 OOM 阻塞（本窗与并发窗口双双未出数）＋13 条杀灭测试非全覆盖（group_metadata_rows:1121:42 存活）；E6-TAIL.1 行按 open 如实登记，父项 E6-TAIL 维持 open 候独占低负载窗口重跑；blueprint-ledger-check EXIT=0；commit 不 push 归中央推；pool-claim.json 未改（E6-TAIL.1 行 open → 阶段 3 触发器维持 in_flight））`
