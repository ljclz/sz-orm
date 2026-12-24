# sz-orm 蓝图与实际状态只读复核回执（2026-12-17）

> 会话性质：蓝图与实际状态**只读**复核线。全程零改码/零 cargo/零 CI/零网络；仅读已有目标表、发布记录与评估锚 + 锚文件存在性实测。
> 输入：仓内 `AGENTS.md`、`docs/工程/蓝图对账表.md`（含 Scope v1 层）、Legion `sz-orm-蓝图目标-v2.md`、投影视图·活动面、`docs/legion/任务账本.md`（E1~E4/R1~R5 行）、`docs/legion/发现清单.md`（F8~F10 行）、`docs/工程/蓝图目标认领.md`、六份评估锚报告定点段落、`scripts/unwrap-baseline.json`、`scripts/check-downstream-compat.py` 头部。
> 本文件落盘即 §#128「文件≠派发」承诺三选一之②：全部 open 项均已在 `docs/工程/蓝图对账表.md`/`docs/legion/发现清单.md` 既有登记，本回执**未新增任何建议项**，不产生新派发义务。

## 〇、锚文件存在性实测（只读，`test -f` 同款）

- OK（13）：`2026-12-09-e2-tls-handshake.md`、`2026-12-09-real-bench-budget.md`、`2026-12-13-v11-publish-verification.md`、`2026-12-11-e6-mutation-a-tier-full.md`、`2026-11-30-production-readiness-assessment.md`、`2026-12-01-production-readiness-retest.md`、`任务账本.md`、`发现清单.md`、`蓝图目标认领.md`、`check-downstream-compat.py`、`check-mutation-coverage.py`、`unwrap-baseline.json`、`ci/state/e5-verify-h7-final.json`
- **MISSING（1）**：`ci/receipts/e1-real-db-ci-green.md`（E1 验收锚）
- `docs/assessment/` grep `rereview|enterprise` 零命中 → 企业级复评**无既有回执**

## 一、四个面的定性结论

### 1. 已发布 ORM 产品（事实面，证据最强）

**v11.0.0 已发布成立**：69/71 crate=11.0.0（68 库包+cli；sz-orm-js/python 独立 0.1.0 线）。证据=仓内快照 `ci/state/e5-verify-h7-final.json` + crates.io 实查抽样 4/4 + `2026-12-13-v11-publish-verification.md` §十六/十七（对账表目标 5 verified，`current_ledger`）。产品形态：73 members 异步 ORM 工作空间、29 方言（22 默认+7 feature-gated）、自研连接池、外部试点 sz-pay 6 包。口径勘误已固化：旧「70/70」算术不符，权威口径 **69/71**（v2 §七 K1）。

### 2. 产品能力 vs 验证门槛（按证据分类，不外推成熟度）

| 项 | 分类 | 依据与边界 |
|---|---|---|
| TLS（E2） | **产品能力 + 首次行为级验证门槛**（均在） | TLS 配置为 sz-orm-sqlx 随版本发布的实际能力（Scope v1 判 IN_PRODUCT_BASELINE_V1 正确）；E2 verified=双链（本机 PG 18.4 + Docker postgres:18）好 CA 通过+错 CA 真握手拒绝。边界：覆盖仅 PG VerifyFull 双臂；SQLite/Oracle/MSSQL 未接 TLS 走 fail-closed、`min_version` 不被 sqlx 0.9 消费（v2 G7），属发布后产品边界债 |
| 性能预算（E3） | **验证门槛，非产品能力** | Scope v1 判 OUTSIDE_PRODUCT_BASELINE 正确。E3 verified=首次采数+D-1/D-2/D-3 逐条定性；但 D-3 明示 QPS≥1000 为接口演示配置非正式预算；PG budget 臂 not-run；dev profile+并行负载，无 release 空载正式基线。**不得引用 E3 说产品「性能达标」** |
| E7~E11 可靠性组 | **产品代码改动（已合入），done 待独立复核** | d905bfc1/c7267f07 + error.rs:309-312；done 不计完成度 |
| AI-FEAT 跨包 feature | 产品面编译级修复 done（c97a12a9） | 待一次 `--all-features` 实跑证据转 verified |
| 变异杀率（E6 A 口径） | 纯验证门槛 | 11 臂 ≥70%（最低 sqlx 82.1%，报告 §8.7:199-202）；schema_sync 39+pool 28=67 变异体残臂未跑，报告原话「完成度收尾非门禁达标性风险」 |

### 3. 发布后质量债（逐项+既有回执有无）

| 债项 | 状态 | 既有回执 | 锚 |
|---|---|---|---|
| E1 真实库 CI 全绿日志 | open | **无**（验收锚文件 MISSING）；本地交付面已齐（两套件真库全绿+修复 4d262e3b），卡点纯凭据 F8 | 任务账本.md:17；发现清单.md:16 |
| E6-TAIL 变异残臂 | open | **无**——报告 §8.4/8.5 明写「本轮未完成，留夜批」，方法学已固化、67 变异体零执行 | 报告:163-167、:199-202 |
| G22 全 workspace 覆盖率 | open/unverified（无自有账本行，anchor-only:R3） | **无**——仅 core lib 90.58%；全 workspace Windows os error 206 硬阻断，需 Linux CI，「不得以本机结果推断」 | 复测 §6.7:270-272；ci.yml:1010-1036 |
| R1 下游兼容实跑 | open | **无**——sz-pay 默认路径 `E:\vue\test\sz-pay\server\sz-rust` 已实测 MISSING（v2 G8） | check-downstream-compat.py:27-29 |
| E4 公告签字 | done 待所有者 | 无勾签——release-notes 三签字栏 `☐`（E5-DOC 已修「未发布」头行，勾签留所有者） | release-notes-v11.0.0.md:7-20、:86 |
| E14 unwrap 存量 | done（防线已立） | 有——基线 CRITICAL 406/HIGH 15046/MEDIUM 1924/LOW 291，防线=不得增长，生产 CRITICAL=0；存量非零是登记债非回归 | scripts/unwrap-baseline.json |
| 企业级复评 | open | **无任何既有回执**——11-30 评估（2.5/5「尚未达到企业级生产就绪」）与 12-01 复测（仅「可合并」）均为发布前文书；§7.3 六条中第 1/2 条已闭环、第 3 条即 E1、第 6 条红队清零未重做 | 评估:369-378；复测:179 |
| 发布后全量实跑记录（G9） | 无 | v11.0.0 发布后树无全量 test/clippy/coverage 实跑记录 | v2 §一摸底 |

### 4. Owner/下游依赖（不自动领取项）

- **F8（E1 唯一卡点）**：GH 写权二选一——A 验证 ljclz 邮箱 / B 提供有写权账号+token；挂所有者领地 8 天。
- **E4**：三条依赖公告签字栏，所有者勾签。
- **R1**：所有者提供 sz-pay 只读检出路径（路径缺失为硬阻塞）。
- **R5**：Legion v1.1 P4~P6，Legion 面非仓内项。
- 在册下游消费者：sz-pay（6 包）、new-wxapp——均未经 R1 实跑核验兼容性。

## 二、Scope v1 目标逐条状态来源表

15 目标 → 19 账本行映射成立；PRODUCT 分母=3（目标 2/9/12），1 verified + 2 done 待验，与已知快照一致。

| 目标 | 状态来源 | 可运行验证命令（未运行） | 外部依赖 |
|---|---|---|---|
| 1 E1 CI | current_ledger（open；draft mismatch claimed→open 系冻结期复位，合法） | `test -f ci/receipts/e1-real-db-ci-green.md` | 所有者（F8）+ GH CI |
| 2 E2 TLS | current_ledger（verified） | `test -f docs/assessment/2026-12-09-e2-tls-handshake.md` | 无 |
| 3 E3 性能 | current_ledger（verified） | `test -f docs/assessment/2026-12-09-real-bench-budget.md` | PG budget 臂需恢复的共享 PG |
| 4 E4 签字 | current_ledger（done，owner 面） | 读 release-notes 三签字栏 | 所有者 |
| 5 E5 发布 | current_ledger（verified，双证据） | 读 `ci/state/e5-verify-h7-final.json` + crates.io API | 无 |
| 6 E5-DOC | current_ledger（done） | grep AGENTS/README「11.0.0 已发」 | 无 |
| 7 E6 A 口径 | current_ledger（verified） | `test -f .../2026-12-11-e6-mutation-a-tier-full.md` | 无 |
| 8 E6-TAIL | current_ledger（open） | `bash scripts/collect-mutation-linux.sh --packages sz-orm-core --modules schema_sync,pool --fail-under 70` | Linux/空载窗口数小时 |
| 9 E7~E11 | multiple_ledger_rows（done） | 读 commit d905bfc1/c7267f07 + 定向测试 | 独立复核者 |
| 10 E12~E13 | multiple_ledger_rows（done） | `python -I -X utf8` 门禁脚本 exit 0 | 无 |
| 11 E14 | current_ledger（done） | `python scripts/check-unwrap-new.py` | 无 |
| 12 AI-FEAT | current_ledger（done） | `cargo check -p sz-orm-ai --all-features` | 无（差一次实跑转 verified） |
| 13 G22 | anchor-only:R3，无 id-crosswalk（unverified 不计完成度，口径正确） | `bash scripts/collect-coverage-linux.sh --fail-under 60` | Linux CI |
| 14 R1 | current_ledger（open） | `python -I -X utf8 scripts/check-downstream-compat.py --project sz-pay` | 所有者（检出路径） |
| 15 ENT-REREVIEW | current_ledger（open） | `test -f docs/assessment/enterprise-rereview-回执.md` | 独立复评组织 |

## 三、静态/运行证据界限

- **运行证据在案**：E2 双链真握手、E3 三后端采数、E6 11 臂变异、E5 发布 API 核验、E12 Python 套件、E14 门禁。
- **运行证据缺失（not-run 面）**：E1 GH CI 全绿、E6-TAIL 67 变异体、G22 全 workspace、R1 实跑、E3 PG budget 臂、AI-FEAT `--all-features` 实跑、发布后全量 test/clippy。以上任一「已闭环」说法均为幻影。
- **静态证据**：本回执对锚文件存在性与关键行号做了实测核对；代码行为未验证（只读边界禁 cargo）。

## 四、未核对项（如实登记）

1. crates.io 全量 71 包实查未完成（v2 标注限流；本会话禁网络）——抽样 4/4 为唯一远程证据。
2. 目标 9 的 commit d905bfc1/c7267f07 diff 内容未下钻，仅采信账本行+锚。
3. 任务账本 E5~E14 收官注记逐行全文未读（经对账表与 v2 双源一致采信）。
4. 问题面/决策面视图未读（静态对账无需调度信息）。
5. R2 的 mutants 产物在位与否未实测。
6. R4 探针表清理、R5 Legion 项未下钻（R5 超出本仓只读面）。

## 五、总裁定

蓝图对账表 23 项/17.4% 完成度与 Scope v1 15 目标映射**与实际状态一致，无夸大**。已发布产品面（E5/E5-DOC）证据最硬；发布后质量债集中 5 open + 2 done 待验组，其中 **E1（凭据）/R1（路径）/E4（签字）三项纯卡所有者单侧**，E6-TAIL/G22 卡算力与环境面，ENT-REREVIEW 无既有回执、是唯一需从头组织的独立复核项。性能预算与变异杀率应继续按验证门槛引用，不得外推为整个 ORM 的成熟度百分比。

---

轮末状态：收官（待派发=0）——本线只读复核+回执落盘，无 write-set 租约、无派发授权；遗留项处置路径见 §五（owner 领地三项 + 总控线派发面三项均已既有登记）。
