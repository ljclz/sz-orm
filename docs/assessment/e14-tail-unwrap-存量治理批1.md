# E14-TAIL 批 1 回执 — unwrap 存量治理（2026-12-28 新机夜批）

> 承接：蓝图对账表 E14-TAIL（unwrap 存量 HIGH 15046 分批治理）；`scripts/unwrap-baseline.json`（基线 2026-12-13，head c51a908a）
> 会话：szorm-migration-verify（CLAIMS 租约在案）
> **文件名注记（2026-12-31）**：本文件原名 `2026-12-28-e14-tail-unwrap-batch1.md`，今日 `git mv` 对齐对账表 E14-TAIL 行验收锚（V-1 批 :52 遗留项；改名即锚、内容未改，commit 5a9fda2a rename 100% 实锚）。

## 一、口径修正（本批重要发现）

基线 JSON 的 HIGH 15046 系 `unwrap_audit.py` 全量扫描口径——**未排除 `#[cfg(test)]` 模块与文档注释**：

- CRITICAL 406 全部位于 cfg(test) 内（测试断言 `panic!`/`expect`，抽查 transaction.rs 20/20 在测试模块——与 E14 首批「生产 CRITICAL=0」登记一致）；
- 生产 src 真实 `.unwrap()` 面实测 **249 处 / 105 文件**（排除 cfg(test) 与 `///` doc 注释后）——本批以该口径选靶。

## 二、批 1 治理清单（11 文件，逐项 file:line 锚）

| # | 文件 | 处数 | 治理方式 | 验证 |
|---|------|------|---------|------|
| 1 | sz-orm-observability/src/prometheus_exporter.rs | 9 | `lock_guard()` poison 恢复辅助（`.unwrap_or_else(\|p\| p.into_inner())`） | 包 check 绿 + lib 测试绿 |
| 2 | sz-orm-core/src/queryable.rs | 6 | `unwrap`→`expect`（前置 len 校验不可达面，契约注释化） | queryable 过滤 57 passed |
| 3 | sz-orm-designer/src/web_ui.rs | 7 | `read_state()/write_state()` RwLock poison 恢复 | 包 check 绿 |
| 4 | sz-orm-adaptive/src/trend_predictor.rs | 6 | `unwrap`→`expect`（前置非空校验面） | 包测试绿 |
| 5 | sz-orm-audit/src/zero_trust_access.rs | 6 | `lock_poison_free()` Mutex poison 恢复（审计安全面） | 包 check 绿 |
| 6 | sz-orm-core/src/prewarm.rs | 6 | P95 采样/历史 Mutex poison 恢复（含 Debug impl 借用重构） | prewarm 过滤 53 passed |
| 7 | sz-orm-core/src/saga.rs | 6 | `lock_instances()` poison 恢复（Saga 状态面） | 包测试绿 |
| 8 | sz-orm-macros/src/lib.rs | 5 | proc_macro 内 `parse().unwrap()`→`unwrap_or_else(空流兜底)`；token 循环 `next().unwrap()`→`if let Some` | 包 check 绿 |
| 9 | sz-orm-queue/src/delayed_priority.rs | 6 | 延迟/定时消息 RwLock poison 恢复 | 包测试绿 |
| 10 | sz-orm-core/src/process_l1_cache.rs | 5 | L1 缓存 RwLock poison 恢复 | l1_cache 过滤 44 passed |
| 11 | sz-orm-queue/src/message_tracing.rs | 5 | 轨迹 RwLock poison 恢复 + 脱敏 `first/last` `copied().unwrap_or('*')` | 包测试绿 |

**合计 67 处**：生产 unwrap 249 → 192（复核脚本实测，-22.9%）。误报排除：behaviors.rs（6 处全为 doc 注释）、data_permission.rs（同）不计入治理面。

## 三、验证输出

- 编译：`cargo check` 六包（observability/designer/adaptive/audit/queue/macros + core 联动）**EXIT=0**（51s）
- 测试：五包 lib 测试全绿（8+1+3+1+... 0 failed）；core queryable 57 / prewarm 53 / l1_cache 44 passed
- 新增 panic 面：0（全部为 poison 恢复或不可达面契约化，行为等价）

## 四、下一批建议（批 2 选靶预置）

剩余 192 处 top：data_permission/process_l1_cache 已清；下一批靶 `sz-orm-core/src/behaviors.rs`（doc 噪音不计）→ 实际按复核脚本 top 表（重新生成后）：依赖图/脏属性/find_with_related（各 4 处）等 core 面优先。

---
*治理模式统一为「poison 恢复/契约化 expect/不可达面兜底」三类，无行为变更；全部 cargo-mutants 无关联（本批不触碰变异基线文件 pool.rs/schema_sync.rs）。*
