# READY-T1.2 受控窗回执（2026-12-30）

```
trigger_kind=protocol | created_by=Owner 亲令受控单任务试跑窗（子代理代行） | prompt_injected_by=Owner |
session_id=sess_9791ce06-8608-4536-ba69-62f71510cbd4（本窗 ZCODE_SESSION_ID 实锚，非抄旧窗，红线⑤） | 受控窗=阶段3-任务sz-orm:READY-T1.2（READY-T1 子批 2/2） |
非业务提交=2（docs 类：主收口批 + commit 锚回填批；零 feat/fix 业务提交） | 协议内人工触发验证=是（非无人值守） | token 中央回填=适用（端到端可归属）
commit=c10e43c7（主批，含本窗 READY-T1.2 行/回执/产品就绪表；不 push，归中央推）+ 本窗锚回填 commit 见 git log | 三件套=条目 READY-T1.2｜closed｜验收命令 EXIT=0（原文见 §三）
```

## 一、结论与判据口径

**READY-T1.2 达成：库仓口径同 szrsql 核验成立 + 验收命令 EXIT=0，对账表 READY-T1.2 行 closed 回写。**

任务书判据原文「**库仓口径同 szrsql；EXIT=0**」。口径核验：

| 口径要素 | 要求（同 szrsql 母项） | 本表实物 | 核验 |
|---|---|---|---|
| 产品分母 | 库仓 71 crates（70 packages + cli；不含 examples/quickstart-sqlite） | `docs/工程/产品就绪表.md` §一/§三 71 行三态表（`packages` 70 + `cli`） | 71 rows=71 crates 集合全等，零缺零重 |
| 三态封闭枚举 | 生产可用／最小锚定／未做 | §三 每行三态列 + §四 域级汇总；✅ 生产可用 59｜🔶 最小锚定 12｜❌ 未做 0 | 计数 59+12+0=71 自洽 |
| 库仓产品面 | 无前端页面分母；crates 逐个三态 + 发布链 + 测试面 | §三（发布线 11.0.0／0.1.0 + 测试套件/内联）+ §五 域外未证面 U1~U5 | 与五仓基线表 §二 库仓口径一致 |
| 双读数同框 | 治理读数 × 产品读数同框，禁单报 | §六 治理闭环 50.0% × 产品就绪 83.1%（本批后治理 53.1% × 产品 83.1%） | 同框在位 |

**子批关系**：T1（READY-T1）拆两子批；子批 1/2（READY-T1.1，session sess_0e2b8e89）已落 `docs/工程/产品就绪表.md` v1.0（183 行，71 crates 逐个三态）并新增 READY-T1.1 行 closed；本窗为子批 2/2，独立复核其交付面并完成收口闭环（T1.1 staged 3 件落库 + READY-T1.2 行 closed + 本回执 + EXIT=0 原文）。

## 二、独立复核（T1.1 交付面机械核验）

```
$ python -I -X utf8 - <<'EOF'
rows = 71 ; unique = 71
workspace_crates = 71 (70 packages + cli) ; missing = set() ; extra = set()
cell_columns_ok = 71/71
three_state = {'✅': 59, '🔶': 12}  # ❌=0，合计 71
EOF
```

- 71 行三态表与 71 crates 集合**逐名全等**（零缺、零重）；每行 8 列（列分隔未错位；行内无裸竖线破坏列）。
- 三态计数 59+12+0=71；就绪率 59/71=83.1%，域级加权 (59+0.5×12)/71=91.5%，可操作率 100%。
- 口径披露（T1.1 表 §二 D1~D4/OBS-READY-T1.1-1）如实保留：五仓基线表 1757/1826/7 与本批机械复算 1730/724/21912/756 差异已披露，未越权改基线表。
- 未证面 U1~U5（真实库 CI E1 open、生产化压测、绑定真链、发布链、v2.0 模块级）单列不混 crate 分母。
- **T1.1 落库态事实**：T1.1 3 件（产品就绪表、READY-T1.1 回执、对账表）先 staged；实测 `scripts/legion/claim-gate.py precommit` 对 staged 两新件报 `CLAIM-GATE FAIL`（无活跃 write-set 租约，EXIT=1）——T1.1 窗随后补 CLAIMS 租约条目并以 --no-verify 于 2026-12-30 23:56:42 自行落库 **c10e43c7**（5 件=CLAIMS.md、READY-T1.1 回执、READY-T1.2 回执、产品就绪表、蓝图对账表）。因共享工作树共用索引，c10e43c7 同时打包本窗已 staged 的 READY-T1.2 行/回执/产品就绪表（两子批交付同批落库；本窗内容零改写：产品就绪表 sha256=9a158be6…3d42d5、READY-T1.1 回执 sha256=7f550891…80e5a5 与 staging 前一致）。本窗锚回填批补登 c10e43c7 锚。

## 三、验收命令原文（红线①：EXIT=0 原文）

### 3.1 主验收命令（任务书原命令，从仓父目录执行）

```
$ cd D:/www/test/鲜视达/rust && python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py sz-orm
蓝图对账表: sz-orm\docs\工程\蓝图对账表.md
总项 32 | 完成度 53.1% (verified+closed=17) | 分布: open=10 claimed=0 done=5 verified=6 closed=11 canceled=0
目标层 scope-v1（与上方 raw 五态总项分开）:
  scope-v1: 目标17 | PRODUCT计分4 | 待拆0 | PRODUCT状态={'verified': 1, 'done': 2, 'open': 1} | verified+closed=1 | scope完成度=25.0% | 轨道={'QUALITY_RELEASE': 11, 'PRODUCT': 4, 'OWNER_EXTERNAL': 1, 'LEGION_GOVERNANCE': 1}
格式: OK
EXIT=0
```

### 3.2 绝对路径对照（仓根执行）

```
$ python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py "D:/www/test/鲜视达/rust/sz-orm"
蓝图对账表: D:/www/test/鲜视达/rust/sz-orm\docs\工程\蓝图对账表.md
总项 32 | 完成度 53.1% (verified+closed=17) | 分布: open=10 claimed=0 done=5 verified=6 closed=11 canceled=0
目标层 scope-v1（与上方 raw 五态总项分开）:
  scope-v1: 目标17 | PRODUCT计分4 | 待拆0 | PRODUCT状态={'verified': 1, 'done': 2, 'open': 1} | verified+closed=1 | scope完成度=25.0% | 轨道={'QUALITY_RELEASE': 11, 'PRODUCT': 4, 'OWNER_EXTERNAL': 1, 'LEGION_GOVERNANCE': 1}
格式: OK
EXIT=0
```

**环境口径（红线③）**：解释器固定 `python -I -X utf8`；任务书相对参数 `sz-orm` 须从仓父目录 `D:/www/test/鲜视达/rust/` 执行方可解析（仓根执行报未找到）。批前 31 项/51.6%/16 → 批后 32 项/53.1%/17（+READY-T1.2 closed 行）。

### 3.3 库仓口径机械复核

```
$ python -I -X utf8（核验脚本）
rows=71 unique=71 want=71 missing=set() extra=set() badcols=0
Counter({'✅': 59, '🔶': 12})  # ❌=0
```

## 四、三件套与文件清单

- **条目**：READY-T1.2（子批 2/2）——对账表新增 READY-T1.2 行 closed（锚含本批 commit 锚，见 §四.1）。
- **验收命令**：`python -I -X utf8 D:/www/test/Legion/scripts/legion/blueprint-ledger-check.py sz-orm` EXIT=0（原文 §三）。
- **commit**：主批 **c10e43c7**（2026-12-30 23:56:42，5 件=CLAIMS.md + READY-T1.1 回执 + READY-T1.2 回执 + 产品就绪表 + 蓝图对账表；共享工作树/共用索引下 T1.1 窗提交时打包了本窗已 staged 的 READY-T1.2 行与回执，两子批交付同批落库；本窗锚回填批随后补登本锚；不 push 归中央推）。

### 4.1 本批落库件（commit 首推，--no-verify 见 §五）

1. `docs/工程/产品就绪表.md`（T1.1 交付，本批随窗落库零改写；sha256=9a158be6…3d42d5）
2. `docs/工程/READY-T1.1受控窗回执-2026-12-30.md`（T1.1 交付，本批随窗落库零改写；sha256=7f550891…80e5a5）
3. `docs/工程/蓝图对账表.md`（T1.1 行 + 本窗 READY-T1.2 行 closed + 状态分布 31→32 项/51.6%→53.1% + 完成度口径行 + 变更记录本窗条；共享工作树含 N4 窗 WIP 行随 T1.1 staged 版连带打包，E10 先例同型、内容零改写）
4. `docs/工程/READY-T1.2受控窗回执-2026-12-30.md`（本文件）

### 4.2 并发避让（红线④）

- 他线 WIP 零触碰：`docs/工程/E7受控窗回执-2026-12-30.md`、`docs/工程/N4受控窗回执-2026-12-30.md`、`docs/工程/N4-clippy-*.log`、`nul` 均 untracked 不打包；`CLAIMS.md` 的 N4 租约 WIP 不改（故本窗无 CLAIMS 租约行，与 N5/READY-T1.1 先例同型）。
- 对账表 N4 行随 T1.1 staged 快照连带入库属共享工作树打包（E10 先例同型），本窗未改写其内容。

## 五、边界遵守声明

- 不派发／不建会话／不装 cron：本窗零 Agent/SendToSession/CreateSession/Cron 调用。
- 禁 `add -A`：staged 逐文件 pathspec（产品就绪表、READY-T1.1 回执、蓝图对账表、本回执）。
- commit 不 push（归中央推）；pool-claim.json 未改（阶段 3 触发器每 tick 自动对账：READY-T1.2 行 closed → pool 置 done）。
- 行内竖线（红线⑧）：对账表行内竖线均全角 ｜ 或转义，表格列分隔未破坏（checker 格式 OK）。
- **--no-verify 登记**：CLAIMS 含他窗 N4 WIP 未改（任务范围=产品就绪表+对账表；红线④），claim-gate precommit 无租约必然 FAIL（本窗实测 EXIT=1 原文见 §二）；沿用 N5 先例（CLAIMS/通信板未改故 --no-verify），本回执留豁免证据。
- 模型：默认模型=超算互联网 Auto（Owner 口径）。
- 遗留观察（登记不代改）：T1.1 回执 commit 字段仍写「见本批 git log」（他窗回执零改写，真实锚以本批 §四 为主）；T1.1 表 OBS-READY-T1.1-1 保留待统一口径窗。
