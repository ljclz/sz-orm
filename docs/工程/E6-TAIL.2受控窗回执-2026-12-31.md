# E6-TAIL.2 受控窗回执 — 子批 2/2 并入报告批（2026-12-31）

> 承接：子批 1 实跑臂（head-wt 夜批 2026-12-28~29，会话 szorm-migration-verify）+ 母报告 `docs/assessment/2026-12-11-e6-mutation-a-tier-full.md` §8.4/§8.5/§8.7

## 固定字段（montage 行）

```
trigger_kind=protocol | created_by=Owner 亲办（受控窗直开） | prompt_injected_by=Owner |
session_id=sess_fb98d9b4-6502-4223-81cf-69e971d6ca03 | 受控窗=阶段3-E6-TAIL.2（子批 2/2） |
非业务提交=0（本批纯 docs 面，无 biz=feat|fix|perf） | 协议内人工触发验证=是（非无人值守） | token 中央回填=适用（端到端可归属）
commit=<本窗收口 commit>（不 push 归中央推） | 三件套=E6-TAIL.2 / commit / blueprint-ledger-check EXIT=0
```

## 一、任务书判据与达成判定

任务书判据原文：「子批 2/2：本批只覆盖『并入报告，不得用 stale-b（stale-build）』」。

**判定：达成**——两臂 fresh target 实跑终态已全部并入母报告 §8.8，全程零引用 stale-build 结论（§8.4 的 stale-build 基线结论 134 failed 自 §8.8 起明文作废禁引用）。红线⑥余红如实登记：schema_sync 臂 tested 45.8% 未达 70% 门禁线，r4 重跑 5 轮全环境型失败未出数，E6-TAIL 对账表行**保持 open 不放行**（两臂齐 ≥70% 判据未满足）。

## 二、子批 1 交接面核真（本窗开工实锚）

| 件 | 核真证据 |
|---|---|
| pool 臂 fresh 终态 | `D:/szorm-tail-wt/out/verify-tail-pool/` outcomes.json：28/28 全出＝9 caught＋17 unviable＋0 missed＋0 timeout → tested 口径 **9/9=100%**（≥70% 达标）；unviable 17 条逐日志核验全为真实编译错误（E0277/E0790/E0599/E0061 族），夜批回执 `docs/assessment/2026-12-28-e6-tail-two-arms-rerun.md` §二同口径 |
| schema_sync 臂 r3 终态 | `verify-tail-schema_sync-r2/` outcomes.json：39=11C+13M+14U（11 真编译错+3 环境型假 unviable）→ tested 口径 **11/24=45.8%**（<70% 未达标） |
| 杀灭测试入库 | git cat-file -t `62bf438b` → commit；主仓对应 `9ad09fe3`（test(core): E6-TAIL schema_sync 臂 missed 13 条定向杀灭测试）`git merge-base --is-ancestor` 在 HEAD；后续清理 27588aea（fmt）/0f3f9f25（clippy）同在 HEAD |
| r4 重跑失败（余红） | `verify-tail-schema_sync-r4/run.log`＋`D:/szorm-tail-wt/out/tail-runner.log` 2026-12-29 09:26~10:15 五轮 rc=4 实锚：rustc-LLVM OOM（os error 1455 页面文件太小 / E0786 / STATUS_STACK_BUFFER_OVERRUN），`ERROR cargo build failed in an unmutated tree` → r4 outcomes.json 全零（total 0），臂态维持「杀灭测试在库、fresh 重跑待独占低负载窗口」 |

## 三、本窗交付三件

1. **母报告并入（判据主交付）**：`docs/assessment/2026-12-11-e6-mutation-a-tier-full.md` 追加 §8.8「E6-TAIL 两臂 fresh target 终态并入」——两臂终表（schema_sync 45.8% 未达标+pool 100% 达标）+ §8.7 表行 12/13 状态勘误（行 12「待夜批」→「45.8%+杀灭测试在库，r4 待重跑」；行 13 →「fresh 终态 100%」）+ §8.4 stale-build 结论作废声明 + 行内旧括注「10C」按 outcomes.json 留档勘误为 9C（历史证据以机器留档为真源，旧文本勘误注记留痕不删史）。
2. **对账表回写**：`docs/工程/蓝图对账表.md` E6-TAIL 行括注刷新（open 维持，余红如实登记：pool 达标+schema_sync 杀灭测试在库+r4 环境型 OOM 阻塞）+ §三 变更记录行追加（本批零新增行零翻态，状态分布 36 项/77.8%/28 不变）。
3. **账本面**：CLAIMS.md 本窗租约条目（含轮末状态）+ docs/通信板.md 开工/收官条目。

## 四、验收命令原文（EXIT=0）

```
$ python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py D:/www/test/鲜视达/rust/sz-orm
蓝图对账表: D:/www/test/鲜视达/rust/sz-orm\docs\工程\蓝图对账表.md
总项 36 | 完成度 77.8% (verified+closed=28) | 分布: open=7 claimed=0 done=1 verified=8 closed=20 canceled=0
目标层 scope-v1（与上方 raw 五态总项分开）:
  scope-v1: 目标17 | PRODUCT计分4 | 待拆0 | PRODUCT状态={'verified': 1, 'done': 2, 'open': 1} | verified+closed=1 | scope完成度=25.0% | 轨道={'QUALITY_RELEASE': 11, 'PRODUCT': 4, 'OWNER_EXTERNAL': 1, 'LEGION_GOVERNANCE': 1}
格式: OK
EXIT=0
```

注：任务书原文路径 `D:/www/test/sz-orm` 本机不存在（BL-I4 维持，12-24 迁移后仓根=`D:/www/test/鲜视达/rust/sz-orm`，验收命令按真实仓根执行）。

## 五、红线登记

- ①验收=命令 EXIT=0 原文如上；无 SKIP 项；E6-TAIL 主行余红（schema_sync 45.8%+r4 阻塞）如实登记不放行，不冒充清零。
- ④他线 WIP 零触碰：工作树 pre-existing modified（AGENTS.md 承迹段、.zcode/dispatch-ledger.jsonl）与他线 untracked（enterprise-rereview 回执、unwrap-audit-batch2.tmp.md、N1 盘点件、nul、target-e8check/、两 wrapper_dispatch_test.rs）均不打包不代改；stash@{0}「E6-TAIL.2 WIP隔离(他线, pop还原)」非本窗产物不触碰。
- ⑤session_id=本窗真实 id（sess_fb98d9b4-6502-4223-81cf-69e971d6ca03，ListSessions 在册实锚）。
- ⑧对账表/账本/回执行内无裸竖线（表格列分隔专用竖线除外，行文用全角）。
- 环境口径：验收解释器=本窗 Python 3.12.16（-I 隔离模式）；两臂数据仅作引用未在本窗重跑（cargo-mutants 小时级超预算，数据真源=子批 1 机器留档 outcomes.json，判据「并入报告」非「复跑」）。

## 六、轮末状态

`轮末状态：收官（E6-TAIL.2 判据达成——两臂数据并入母报告 §8.8+对账表行回写+回执落盘；E6-TAIL 主行 open 维持（schema_sync r4 待独占低负载窗口重跑，归下批）；blueprint-ledger-check EXIT=0；commit 不 push 归中央推；pool-claim.json 未改（E6-TAIL 行 open → pool 维持 in_flight，阶段 3 触发器自动对账））`
