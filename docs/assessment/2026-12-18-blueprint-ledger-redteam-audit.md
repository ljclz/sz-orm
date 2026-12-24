# sz-orm 蓝图对账表独立审计回执（2026-12-18）

> 审计性质：红队独立复核（复核换人：审计子代理与制表会话/本回执落盘线非同一 session）。
> 审计边界：全程只读——零改文件、零 cargo/test/clippy/CI/真库/网络；锚验证仅 test -f/grep/sed/git cat-file 只读命令。
> 审计对象：`docs/工程/蓝图对账表.md`（含 Scope v1 目标层）。审计时点 HEAD=aace2924（2026-12-17 16:13）。
> 事实提示：审计者实证 **Scope v1 段（scope-v1-goal-layer 标记间）在审计时点为工作区未提交 diff**（commit 5a43feb9 内无此段）——本回执落盘前请总控线确认该段已随后续批次提交。

## 一、总裁定：条件 PASS（P0=0 / P1=3+1 弱 / P2=5）

## 二、属实面（机器级核验）

- **状态正确性**：23 项五态逐一对照源账（任务账本.md:17-24/43-47、蓝图目标认领.md、Legion `sz-orm-蓝图目标-v2.md` §五、蓝图对账表-草案.md:8-26）全部一致，无状态错记。关键实锚：
  - E5：`ci/state/e5-verify-h7-final.json` 机器解析 = 71 条中 69 条 11.0.0 + 2 条 0.1.0，与「69/71」精确吻合；
  - E6-TAIL：报告 :163-167/:167 §8.4/8.5 残臂 39+28=67 吻合；
  - ENT-REREVIEW：`docs/assessment/enterprise-rereview-回执.md` 实测 MISSING，与 open 自洽；
  - E1 复位 open 有据（通信板.md:147 冻结令 + 表头第 6 行注记）。
- **统计口径**：逐行重数 open=8/done=11/verified=4、4/23=17.39%→17.4%、完成度公式与 `D:/www/test/Legion/docs/legion/蓝图对账表规范-v1.0.md` §三逐字一致；8 条 open 行三字段非空、done 行「—（已交付）」无空。
- **锚抽验 17 处全部命中，无编造**：E1 账本:17｜E2 42fc03cb｜E3 aa1a46d8｜E5 json｜E6 :163-167/:199-202｜R1 check-downstream-compat.py:27-29｜R2 :1-21｜R3 ci.yml:1010-1036｜R4 schema_sync.rs:1797｜ENT :369-378｜E14 unwrap-baseline.json（CRITICAL 406/HIGH 15046）｜E9 error.rs:309-312｜F8 发现清单.md:16｜认领.md:17/22/23/24/30｜release-notes:7-20/:86｜复测:179/:270-272｜发布核实 §十六:230/§十七:237/§十七-3:241。
- **映射完整性**：15 目标↔raw 23 项无悬空；R2/R4/R5 草案独有三项经认领.md:30 显式登记在册；G1/G2/G4/G5/G8 均有承载；`ci/receipts/e1-real-db-ci-green.md` MISSING 与 E1=open 自洽。

## 三、P1 缺失承载项（应入表而未入）

| # | 缺失项 | 来源锚 | 建议归属 |
|---|---|---|---|
| M1 | E3 PG budget 臂补跑 + release 空载正式性能基线——E3 已 verified 无法承载开放残项；对账表:13 括注「归 E6-TAIL 同型」越出 E6-TAIL 范围（schema_sync/pool 67 变异体，:31），文义冲突同触发 P2-1 | v2 §三 G3（v2:43）+ 任务账本.md:19「PG budget 臂 server 恢复后单跑（挂账）」 | raw 层新行（如 E3-TAIL），open，验收=PG budget 臂单跑出数 + release 基线报告落 assessment |
| M2 | G7 TLS 边界扩展：SQLite/Oracle/MSSQL TLS fail-closed 未接线 + `min_version` 不被 sqlx 0.9 消费——23 项与 15 目标均无承载行 | v2 §三 G7（v2:47）；v2 修订记录（v2:104）自认覆盖缺口 | Scope v1 层新增目标行（draft_status=open，product_inclusion=IN_PRODUCT，TLS 属产品质量面）；排期则下沉 raw |
| M3 | G9 发布后全量实跑：v11.0.0 发布后 `cargo test --workspace`/全量 clippy/全量覆盖率零实跑记录——无承载行（与 R3 仅覆盖率单面部分重叠） | v2 §三 G9（v2:49）+ 修订记录（v2:104） | Scope v1 层目标行（验收=发布后 HEAD 树全量门禁出数） |
| M4 | G6 残项：unwrap 存量 HIGH 15046 分批治理——E14 done 判据仅「防线+首批 Top10」，存量分批无池内行（弱缺口：E14 验收判据本身不含存量清零，属设计口径，但按规范「open 项为补池源」逻辑应留行防漏派） | v2 §三 G6（v2:46）+ 认领.md:20 | Scope v1 层（或 raw 层 E14-TAIL） |

其余扫描：D1~D8 为处置动作非蓝图目标，修文实锚齐备不需要入表行；发现清单仅 F8（已由 E1 行+发现清单.md:16 承载）与 F11（L2 flaky 观察窗，与蓝图无关）。

## 四、P2 瑕疵（5 条，均非硬伤）

1. **E3 行括注越权委托**（对账表:13）：「PG budget 臂补批归 E6-TAIL 同型」与 E6-TAIL 条目范围（:31）文义冲突——随 M1 补行一并修复；
2. **所有者面标记列位不一**（:40 vs :14/:33、R5 :29）：§状态分布归「所有者面」而条目域列无标记，三处口径字面不一；
3. **Scope v1 目标 4 锚行漂移**（:59 `CHANGELOG.md-35`）：HEAD 上该行为空，晨批授权实际在 CHANGELOG.md:43（内容仍可寻获，非编造）；
4. **目标 13 status_basis 过保守**（:68「unverified:no-id-crosswalk」）：认领.md:22 已显式 #13→R3 映射，「anchor-only」与认领文件矛盾（保守方向，无害）；
5. **任务账本 E1 行未同步冻结复位**（任务账本.md:17 仍写 claimed）：账本头 :9 已声明机器五态事实面迁对账表，仅漂移提示非账实冲突。

## 五、处置建议

- **M1 下批即补**（同时修 P2-1 越权括注）；M2/M3/M4 随下批对账回写并入 Scope v1 层。
- 修补动作属总控线/建表批（蓝图对账表在 Legion 规范 write-set 内），本回执不代改表。
- 本回执按 #128「文件≠派发」承诺三选一之②：M1~M4 均已在审计回执中带锚登记，未新增派发义务；总控线下批对账回写时按此收口。

## 六、未核对项（审计者声明）

1. `blueprint-ledger-check.py` 未实际执行（Legion 仓脚本，避免非只读副作用，仅确认存在）；
2. crates.io 远程实况（禁网络；E5 仅核仓内快照 69×11.0.0）；
3. 23 锚未逐条全量复跑（抽验 17 处）；
4. D7 处置未读 role-memory-总控.md 全文核验；
5. Scope v1 目标 5「crates.io 抽样 4/4」子锚（网络面，采信 v2 自述）;
6. c97a12a9 `--all-features` 编译绿实证（AI-FEAT done 待补实跑，表内已自declare）。

---

轮末状态：收官（待派发=0）——审计回执转述+落盘完成；修补项（M1~M4/P2）归总控线下批对账回写，本线零在途。
