<!-- role-memory-总控.md · sz-orm（2026-12-12 按 Legion kit templates/supervisor-role-memory.md 装，轮末标题刷新投递批） -->

# 角色记忆 · 总控（sz-orm）

> **是什么**：持久总控角色的内生记忆替身——账本管「做了什么」（CLAIMS/发现清单/通信板/任务账本），本文件管「为什么这么做/当前语境/换线交接」。开工注入：总控会话开工第一动作=**全文读本文件**。
> **维护纪律**：①只追加不改写（同通信板）；②每次轮末状态行写完后更新（无新信息=不动文件不提交——省燃同规）；③换线交接必写交接段；④容量上限 200 行——超限把最老语境段折叠成一行结论。
> **与账本分工**：判断依据/机械证据→账本（可审计）；语境/理由/未落账口头裁决→本文件。

## 角色卡（重建用，冷启动必读）

- **角色名**：总控（sz-orm 总控）
- **编制归属**：AGENTS.md「编制态：作战期」（2026-12-12 反哺对齐批廿九/E25 补登）
- **唤醒机制**：哨兵 cron automation-867c47b9-86cc-45b7-9f52-9ca669943679（45min）⚠ 2026-12-16 实况：paused=宿主侧待启用，当前靠中央巡检窗口轮+所有者点名唤醒
- **当前水位线**：Legion v1.17（2026-12-16 对齐 AGENTS.md；角色卡 v1.12 为历史值）
- **军法引用**：AGENTS.md 全文（ADR-0001/36 门禁/六环/审计铁律不受总控豁免）

## 活跃语境（为什么在这样做）

- 2026-12-10 起 origin=Gitee（gitee.com/bz025/sz-orm）；pre-push 34 关 ~21-40min，push 一律 nohup/后台不占轮。
- E1~E14 企业级账本推进中：E2/E3/E6 首分片 verified；卡点=F8（GH CI 403 凭据，二选一待所有者）与 E4（依赖公告签字）——两者均裁决类，旁路化不冻结其余可派项。
- E6 A 口径变异小文件臂历经 shard2/2b 双 stale（子代理死、target 0 产物）后三派 shard2c：独立 target e6s2c+逐文件串行+完成即 append 报告（防进程死丢产出）；大文件（plan_cache/pool/query）等 shard2c 结果再排程。
- 重号仲裁先占先得（E1/E2 撞号先例）；子代理死亡≠任务死亡（nohup 产物存活则监护不重派，全死才判死重派）。

## 口头裁决备忘（未落账本的）

- 2026-12-12 所有者：「未推送=丢失面」口径（原「未推送=自洽」作废），push 归总控线职责当轮执行。
- 2026-12-12 所有者：轮末标题刷新「各仓自己装」（本文件与总控提示词条款 6 即落地件）。

## 轮末标题刷新（链管家标准，2026-12-12 立）

- 状态行写完后用 **RenameSession** 把本会话标题刷成 `<线名> <状态符><要点>`：
  - 在途=`🟢N句柄`／挂起=`⏳等待对象`／收官=`✅`
  - 例：`sz-orm总控 🟢1shard2c`、`sz-orm总控 ✅`
  - **信息只从状态行搬运，不新造**；标题=「最后已知状态」，**停更即断档信号**（定时哨兵兜底刷新）。

## 交接段（换线时由离线会话写）
### 窗口执行依赖注记（2026-12-15 03:2x 中央巡检窗口触发令）
- **cron paused 无法自醒**：automation-867c47b9 paused（宿主侧置回 enabled 才复活），E5 错峰窗口（02:00~05:00）执行依赖**中央巡检窗口轮触发**（sess_9e1c4298 已于 03:17 触发 run7）——下轮 6:17 若 run7 未成巡检继续触发。
- E5 断点驱动：`python ci/state/e5-publisher.py 6`（从批 6 core 起，ALREADY 跳过，词表 [92]/stream error/framing layer+120s 退避在案）。
- 历史教训：等时钟窗口无定时器=「定时依赖」变体（E52 族），窗口期须中央巡检或所有者显式触发。


- **2026-12-13 07:49 让位交接段（sess_0a6a0ccf → 原总控 sess_da332199，所有者裁定「不该存在的续任会话」让位）**——本会话（01:10~03:0x）做过什么/提交号：①commit **6ca2f891**（已推送 Gitee origin/main，34 门 ACCEPT）：接管对账批——E5 冻结执行确认+F12 登记（前任 E5 句柄 00:29 实传 sz-orm-adaptive/sz-orm-ai-designer 两包 11.0.0，71 包 API 全量核实内容=HEAD 哈希一致，非 dry-run 系真实上传，publish-log.jsonl 入库）+ L2 runner 孤儿 worktree rmdir 自愈补丁（poll_runner.py）+ E7/E14 断档半成品盘点入账本 + claim-gate v0.10/patrol-check.py 代入库 + ghp_ token 泄漏轮换呈报；②commit **1abcf940**（**未推送**——dispatch-ledger.state 收 gitignore+base 前移小件）：等原总控裁定随批推送或重做；③在途推送 push-takeover2.log=/d/tmp/（6ca2f891 ACCEPT 已落库）。**未竟项**：①1abcf940 未推送；②E7/E14 断档 WIP 半成品留树无主（pool.rs TDD 测试先行/json_query+query-builder panic→assert，已 fmt --fix 过门，等重派或废弃）；③e6-shard-g 留树的 E6 报告 §八增补未提交（收口批归位后随批）；④docs/legion/role-memory-哨兵.md/哨兵巡检提示词.md 脏区系 12-10 哨兵线遗留未提交；⑤L2 runner 02:10 回执 FAIL 系并发 cargo 假红定性已登记，后续轮按 F11 规则观察；⑥F12 处置（已发 2 包维持/yank）待所有者；⑦ghp_ token 轮换待所有者。**所有者裁定：E5 发布批暂不发布（dry-run 也不派）**——任何人不得开 publish。本会话未提交改动=零（工作区剩余脏区均属他线，清单见 6ca2f891 提交信息与通信板 02:27 行）。

- 2026-12-13 02:2x 接管对账批（sess_0a6a0ccf 续任三）补记——接手人必知：①**E5 发布冻结是所有者 12-13 裁定（b641958e），任何人不得再开 publish**（含 dry-run 名义的真实上传——前任 E5 句柄就以「发布执行批」名义实传了 2 包：sz-orm-adaptive/ai-designer 00:29 实发 11.0.0，内容=HEAD 无 WIP 泄露，69 包未发，publish-log.jsonl 入库留证）；②**宿主重启会杀 verify 中途轮留孤儿 worktree**（未注册目录卡死 worktree add「already exists」）——poll_runner.py 已加 rmdir 自愈（02:10 验证轮全链跑通）；③**L2 回执 FAIL 先跑净树 worktree 复验**——02:10 mssql fmt FAIL 系总控并发 cargo 探测资源竞争假红（F7/F11 同族），runner 验证窗口与主树 cargo 操作互斥；④E7(pool.rs TDD 半成品)/E14(json_query/query-builder panic→assert) 两断档句柄脏区留树无主，等所有者裁定重派/废弃；⑤claim-gate v0.10（kit F-74 回灌）与 patrol-check.py 于本批代入库，test-claim-gate 32 案 PASS；⑥ghp_ token 在接管轮工具输出露出一次（泄漏台账在案）——已请所有者轮换。

- 2026-12-10 哨兵/总控线：接手人必知三件事——①claim-gate 收官自指必红，三件套豁免（豁免理由在提交信息+板行+staged 仅 CLAIMS单文件）；②基线过期红=他人 commit 推进后 base 未前移，重登记即可；③通信板时间戳先 `date` 取真时钟，禁记忆锚点（多轮错写教训）。
- 2026-12-12 总控续任批（sess_942ae8cc）：**L2 runner 已上岗**——计划任务 `szorm-legion-l2-runner`（5min 省燃，vbs 无窗链 wscript→run_hidden.vbs→szorm-runner-task.bat→poll_runner.py --once），回执面=ci/receipts/（gitignore）。接手人必知：①**gate.sh 关卡 1 已改逐包 fmt 链**（cargo fmt --all 在 70+ 包 workspace 下 os error 206 假红，装备批根修）②runner 凭据走 ci/keys.env（gitignore，未建文件=真库用例 SKIP 非缺陷）③`python` 默认 3.8 不支持 `int | None` 语法，runner 须用 `D:/BtSoft/python311/python.exe`（bat 已写死）④首件回执 e88abdeb FAIL 系 os206 fmt 假红非真缺陷（已在 gate.sh 根修后由 --fast 全链验证）。
- 2026-12-12 续任批补充（同会话晚段）：⑤**runner 回执 FAIL≠缺陷先查三样**——失败点漂移（同 sha 两轮不同套件挂）=负载型 flaky（F11 已登记，处置=连续 2 轮同套件失败才升级）；共享 doc 缓存损坏（`trait.Send.js invalid template`）=删 `D:\cargo-target\doc` 重跑；LNK1181/E0463=磁盘满写坏增量缓存，cargo check 全 workspace 重编译即愈 ⑥**磁盘债**：`D:\cargo-target-l2` 曾涨到 100.5G（runner 每 5min 全链验证单调膨胀）——后续批须给 runner 加容量守卫（如验证轮前清 doc/旧 incremental）并纳入 hourly-clean 保护复核 ⑦pre-push 34 门在磁盘紧绷时会连续假红，重推前先确认 D 盘 >50G ⑧轮末四问作答+状态行写完**立即挂后台 watcher 等推送结果**，禁止逐行轮询门禁日志（一轮一查吞噬轮次）。

---
（历史语境折叠区——超 200 行时旧段压成一行结论挪到这里）
