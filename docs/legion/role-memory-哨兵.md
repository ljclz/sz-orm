<!-- 哨兵角色记忆 · v1（2026-12-09 哨兵巡检轮 19 自建，依据 cf692f4e 开工注入条款） -->
<!-- 规则：轮末按需更新（只追加；无新信息不动文件不提交——省燃同规） -->

# 哨兵角色记忆（szorm-legion-sentinel 线）

## 活跃语境（2026-12-09 16:3x 轮 19 接任快照）

- 主树全净、未推送=0、origin 已切 **gitee.com/bz025/sz-orm**（2026-12-09 07:54 外部变更，github 通道仍经 hosts 轮换维护——memory: server-info）。
- CLAIMS 活跃区 23 条目全收官；发现清单 F1~F5/F7 全 verified；收编清单三棵 worktree 已回收（仅剩主树）。
- push 主链已全量落库（5ecd2923 之后账本 commit 均随各轮推送）。
- **cron 空窗**：通信板哨兵轮 18（08:10）至本轮（16:33）约 8 小时无哨兵行——45min durable cron（automation-867c47b9）疑似停摆或由宿主手动触发本轮；本轮属手动巡检，不据此重注册（非哨兵 write-set）。

## 口头裁决备忘（从通信板提炼）

- push 归哨兵/总控线职责（所有者 2026-12-08 21:1x）；**多 push 并存不干预**，git 竞态自然收敛；gate 假红（如 push9 doctest 竞争）按 Mimosa 手册 §七 走四重复现证据链，不轻易放行重跑。
- 破坏性动作（worktree 回收/stray 日志删除）= 所有者逐次确认；worktree 回收已于 06:18 授权批完成，日志删除（D:/tmp/mut-*.log）仍挂账待所有者。
- F 系列编号纪律：**发现登记当轮即写入发现清单，禁止「随下轮巡检」拖延**（F6 欠账 5 轮教训，2026-12-09 轮 19 补记入册）。

## 坑位集

- gate.ps1 push 须 nohup 后台跑（~21-40min），Windows 睡眠杀进程风险见 memory: perf-review。
- 多 push 并发共享 D:\cargo-target 会出 doctest 管道竞争假红（F7 定性）——哨兵复现用独立 target（D:/cargo-target-sentinel）。
- 通信板抽验取板尾行内短号即可，`git cat-file -t` 核型。

## 交接段

- 待所有者：D:/tmp/mut-*.log stray 日志删除；cron 存活性核验（若连续两轮手动触发无 cron，呈报所有者重注册）。
- 无在途子代理、无挂起等待对象（截至轮 19 开工）。
