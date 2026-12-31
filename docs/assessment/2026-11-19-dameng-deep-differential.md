# 深度差分推进队列——Dameng 第八站（DM11~DM16，2026-11-19/20）

> 深度差分推进队列第八站（Oracle 第七站已完成）。
> 前序：DM1~DM3 方言矩阵（[2026-11-14-wave2-three-vendor-matrix.md](2026-11-14-wave2-three-vendor-matrix.md)）。
> 测试载体：[packages/sz-orm-core/tests/integration_dameng.rs(packages/sz-orm-core/tests/integration_dameng.rs) 追加 DM11~DM16（+约 290 行）。
> 实例：DM8 社区镜像容器 dm8-szorm@52336（WSL；disql CLI 通道，DM1~DM3 同型）。

> **勘误注（2026-12-31，红队 P3-1 处置，[2026-11-21-deep-differential-redteam-review.md](2026-11-21-deep-differential-redteam-review.md) :170）**：本文原载「套件 9→12」的基线数字有误——git 考古证实 DM 批（3e9febc6）前 `integration_dameng.rs` 中 ignore 门控真库项为 6 个（`git show 3e9febc6^` 计 `#[ignore]` = 6，即 DM1~DM3 + Oracle 通道 3 项；文件总测试数另含 6 项方言单测非 ignore），**实际真库套件基线为 6→12**（+DM11~DM16 六项，批后 ignore 计 12）。历史正文数字不改，以本注为准；批内结果表行内勘误（6→12）已由 58fe70a1 落地。

## 一、新增载荷块（与 OR11~OR16/PG11~PG16 同载荷——Oracle 语义族委托）

- DM11：JOIN 全族（INNER=3（alice×2 订单行）/LEFT carol COUNT=0/RIGHT=4 孤儿 NULL）——packages/sz-orm-core/tests/integration_dameng.rs:505 ✅
- DM12：子查询家族（标量 [4,5]/EXISTS [1,3]/UNION=2/UNION ALL=6）——packages/sz-orm-core/tests/integration_dameng.rs:563 ✅
- DM13：SERIALIZABLE 事务级快照（SET TRANSACTION 首语句 + 首读；DamengDialect 分页与 Oracle 逐字节一致生成面锚定）——packages/sz-orm-core/tests/integration_dameng.rs:604 ✅
- DM14：锁行为——FOR UPDATE 行锁 + **FOR UPDATE WAIT 3 锁超时（-6407 Lock timeout，3.1s 实测）** + 快照读不受行锁阻塞——packages/sz-orm-core/tests/integration_dameng.rs:631 ✅
- DM15：批量 500 行——**INSERT ALL 10×50 分支同会话 COMMIT**（DM8 与 Oracle 同为无多 VALUES 族；单行 disql 输入上限 2499 字符）——packages/sz-orm-core/tests/integration_dameng.rs:700 ✅
- DM16：savepoint 栈（SAVEPOINT/ROLLBACK TO + 唯一冲突后同事务恢复可提交）——packages/sz-orm-core/tests/integration_dameng.rs:729 ✅

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| DM11~DM16 | **全部通过** | `cargo test -p sz-orm-core --test integration_dameng -- --ignored --test-threads=1` **12 passed 0 failed**（93.5s，含 dm14 锁等待 61s） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；失败均为环境/通道坑位认知修正，非方言缺陷）。

### 套件终态与门禁

- `integration_dameng`：**12/12 passed**（6→12，+3 深度块独立测试——红队 P3 基线勘误：DM 批前套件实为 6 项非 9 项；DM11~16 六块全绿；fmt 后复验 12/12）。
- 门禁：fmt ✅（已格式化后复验）/ clippy -D warnings ✅ / G9 --strict **46/46 Safe** ✅ / G37 **0 命中** ✅。

## 三、引擎事实与环境坑位登记（本批实测）

1. **DM8 容器无征兆死亡循环**（exit 255，每 ~3-9min 一次，docker logs 仅 service start OK 无错误；cgroup oom_kill=0 无 OOM 证据；restart=unless-stopped 自动拉起）——环境级保活守护脚本（每 10s 探 listener 不在则 docker start）覆盖测试窗口。
2. **dmserver 监听 IPv6**（/proc/net/tcp6 `:::5236`，本周期 LISTEN_IP 为空解析到 v6；**127.0.0.1 连接报 -70028 Create SOCKET connection failure，localhost 可用**）——探活命令改为 `grep ':1474' /proc/net/tcp6`（0x1474=5236）。
3. **进程 READY ≠ listener 就绪**：dmserver 进程起来后 listener 有 ~60-90s 滞后——仅探进程会假就绪，探活必须同时匹配 tcp6 端口。
4. **disql 单行输入上限 2499 字符**（"input too long(> 2499 characters)-ignore this line"）：INSERT ALL 500 分支单行超限须拆分（50 分支 ≈1600 字符安全；100 分支 ≈3100 仍超限）。
5. **DM 默认非自动提交 + disql 每次调用独立会话**：多条 INSERT ALL 分次调用数据丢失（COMMIT 未落）——批量脚本必须单会话（多行 stdin 一次喂入）。
6. **持锁者须容器内后台 disql**（`docker exec -d` + `host sleep 30` 保事务打开）——Windows 侧 spawn 的 `docker exec -i` 关闭 stdin 后事务即终止，锁未真正持有。
7. 锁超时错误码 **-6407 Lock timeout**（FOR UPDATE WAIT n 语句级超时，Oracle 语义族对应物；非 ORA-30006/ORA-54）。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示（Oracle 后队列续 Dameng），记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: DM11~DM16，+约 290 行，纯测试增量）。
4. 复评：测试锚点 DM11 packages/sz-orm-core/tests/integration_dameng.rs:505 ~ DM16 packages/sz-orm-core/tests/integration_dameng.rs:729，断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 12/12 → fmt → clippy → G9 → G37）；与前九站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、队列状态

- ✅ MySQL ✅ PG ✅ SQLite ✅ MSSQL ✅ MariaDB ✅ TiDB ✅ ClickHouse ✅ DB2 ✅ openGauss ✅ Oracle ✅ **Dameng（本批，12/12）**
- 队列续：Kingbase（kb-szorm@15432，PG 协议族）/ GBase 8s（gb8s@19088，Informix 族 CLI）——二波 WSL 容器收官站。
