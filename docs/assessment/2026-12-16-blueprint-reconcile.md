# E-1616-A/B/C 蓝图对账闭环 — sz-orm（2026-12-16）

> 来源：Legion 深研线派发 E-1616-A/B/C（sess_bd154bc9 转派）。规范=docs/legion/蓝图对账表规范-v1.0.md。
> 口径：只采信源码/账本/报告/提交锚，禁虚构。

## 一、E-1616-A 蓝图对账表迁入（硬门禁）

- 交付：`docs/工程/蓝图对账表.md`（规范 v1.0 五态表：项ID|域|条目|状态|验收判据|锚）。
- 来源：草案 19 项（E1~E14 + R1~R5）规划批确认五态 + 4 项 v2 补（E5-DOC/E6-TAIL/AI-FEAT/ENT-REREVIEW）= 23 项。
- 机器校验实跑：`python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py D:/www/test/鲜视达/rust/sz-orm` →
  ```
  蓝图对账表: ...\docs\工程\蓝图对账表.md
  总项 23 | 完成度 17.4% (verified+closed=4) | 分布: open=7 claimed=1 done=11 verified=4 closed=0 canceled=0
  格式: OK
  EXIT=0
  ```
- ⑧ 读数自动切完成度%：17.4%（open=7/claimed=1/done=11/verified=4）。done（已交付待独立复核）不计完成，符合规范 §三口径。

## 二、E-1616-B v2 目标认领

- 交付：`docs/工程/蓝图目标认领.md`——认领深研线 `sz-orm-蓝图目标-v2.md` §五 15 项，回填规范五态（pending→open、fixed→done），逐项映射对账表项ID。
- 板行认领 + SendToSession 回执落提炼线（含 checker 实跑输出）。

## 三、E-1616-C 语义腐化处置（D1~D8 逐条三选一）

| # | 腐化点 | 处置 | 落点证据 |
|---|---|---|---|
| D1 | 任务账本状态机未迁移（E1~E14 仍列 §一、§四 closed 零行、E5 优先级列重复） | 修文 | `docs/legion/任务账本.md` 维护纪律下新增「状态机迁移注记」：机器五态事实面已迁至 docs/工程/蓝图对账表.md，§一 保留沿革、§四 不再单独维护 |
| D2 | 发布真相面 stale（AGENTS core 10.13.5 / README×2「10.13.5；v11.0.0 pending」/ release-notes「未发布·待签字稿」三签字栏未勾） | 修文 | README.md:4 + README.zh.md:4 + docs/release-notes-v11.0.0.md:1,3（状态改「已发布 11.0.0，2026-12-15，69 库包+cli」）+ AGENTS.md:13「最新为 11.0.0」 |
| D3 | maturity roadmap 自相矛盾（M5 ✅「C 类全量」但 C1~C10 未勾；58 包 vs 现 73） | 归档 | docs/sz-orm-maturity-roadmap.md:3 加「历史文档（归档标识 2026-12-16）」横幅，声明 v4.9.0 时代快照不再维护 |
| D4 | dialect roadmap 停 v3.6.0/21；计数 8 独立+11 委派+3 新增 ≠ 实际 9 独立+12 委派=21 | 归档 | docs/dialect-extension-roadmap.md:3 加「历史文档（归档标识）」横幅 + K3 计数勘误（9 独立+12 委派=21） |
| D5 | qb roadmap 内部矛盾（头 v10.9.0/§2「5 处 deprecated 全保留」vs §5「11.0.0 已全部移除」） | 登记豁免 | docs/qb-migration-roadmap.md:4 加「内部矛盾登记」：保留历史，以 §5 为最新态（11.0.0 已移除旧 QueryBuilder deprecated） |
| D6 | 发现清单五态未走完（F8 7 天/F11 4 天超 3 天 SLA，pending 无出窗去向） | 修文 | `docs/legion/发现清单.md` F8/F11 处置列补「D6 老化处置」：F8 挂所有者领地维持挂账+每巡报；F11 观察窗维持（漂移族不升人工） |
| D7 | 总控角色记忆漂移（水位线 v1.12 vs AGENTS v1.17；L20「E2/E3/E6 首分片 verified」过时；L13 45min 唤醒未同步 paused） | 修文 | docs/legion/role-memory-总控.md:13-14：水位线改 v1.17、唤醒机制加 paused 实况注记 |
| D8 | 数字口径不一（CONTRIBUTING 72 成员 vs 73；测试数三口径；70/70 vs 69/71 算术） | 修文 | CONTRIBUTING.md:5 成员 72→73（勘误）；发布数口径统一 69/71（68 库包+cli，js/python 0.1.0 独立线）见对账表 E5 行 |

## 四、结论

- E-1616-A 机器门禁 EXIT=0（硬判据满足）。
- E-1616-B v2 15 项认领回填 + 映射对账表 23 项。
- E-1616-C D1~D8 逐条三选一全部处置（修文×6/归档×2/豁免×1，部分条目叠加）。
- 池空判据：当前 open=7+claimed=1 为真实待办（E1 CI 凭据、R1~R4/R5 触发条件、E6-TAIL 残臂、ENT-REREVIEW 企业级复评、E5-DOC/AI-FEAT done 待独立复核转 verified）——非真池空，补池源=蓝图中未完成域。

状态行：2026-12-16 | E-1616-A/B/C | A EXIT=0（23 项 17.4%）/ B 认领 15 项 / C 腐化 D1~D8 全处置 | 规划批交付。
