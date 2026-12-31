# MySQL 深度差分补深批（MY11~MY16，2026-11-18）

> 依据：用户裁定「每一个的对拍深度都不够，都没有全面对拍」——szrsql 拿到了 M1~M9 全九块深度差分（每块数十载荷 + 逐行 diff + 上游行级定位），其余引擎只有 6~10 块方言边界面矩阵。本批按用户既有偏好**本线执行**，从 MySQL 起步把 szrsql M 块模板镜像到独立方言族。
> 前序：MY1~MY6（[2026-11-11-mysql-dialect-matrix.md](2026-11-11-mysql-dialect-matrix.md)）+ MY7~MY10 边界批（[2026-11-12-mysql-dialect-boundary.md](2026-11-12-mysql-dialect-boundary.md)）。
> 测试载体：[packages/sz-orm-core/tests/integration_mysql_matrix.rs](../../packages/sz-orm-core/tests/integration_mysql_matrix.rs) 追加 MY11~MY16（+566 行）。
> 实例：宝塔 MySQL 8.0.29@127.0.0.1:8802（`SZ_ORM_MYSQL_URL` 注入，凭据不入库）。

## 一、深度差距审计（引言依据）

| 引擎 | 矩阵测试数 | 覆盖深度 |
|------|-----------|---------|
| SzRSQL | 20 matrix + 8 基础 + kill-recover | M1~M9 全九块 + SZ1~SZ5（5 份专项报告） |
| Oracle | 34 | OR1~OR10 方言面 |
| PostgreSQL | 20 | PG1~PG7 方言面 |
| MySQL | 11（本批前） | MY1~MY10 方言面 |
| 其余容器/二波实例 | 各 3~6 | 方言面抽样 |

**缺失的 M 块**（本批补齐映射）：M2 深度（JOIN 全族/子查询家族/UNION）→ MY11/MY12；M4 事务隔离 → MY13；M4b 行锁行为 → MY14；M6 批量 → MY15；M7 会话与错误恢复 → MY16。

## 二、新增载荷块

### MY11：JOIN 全族（INNER/LEFT/RIGHT 行为级）

- 双表（users×orders，含孤儿订单 user_id=99）真连执行。
- INNER JOIN 行数=3（孤儿订单不出现）+ 首行 name/DECIMAL 值锚定。
- LEFT JOIN 保左表全行=3，GROUP BY + COUNT 验证无订单用户 cnt=0（NULL 补齐）。
- RIGHT JOIN 以订单为基准=4，孤儿订单（user_id=99）name 为 NULL。

### MY12：子查询家族 + UNION

- 标量子查询：`v > (SELECT AVG(v))` 均值过滤 → [4,5]。
- EXISTS 关联子查询：grp 内存在更大 v 的行 → [1,3]（grp1: 10<20；grp2: 30<40）。
- UNION 去重=2 组 vs UNION ALL 保重=6 行（2+4）。

### MY13：事务隔离（REPEATABLE READ 快照稳定性）

- 会话 A 事务内读 v=100，会话 B 更新 200 提交，A 新单语句读=200（autocommit 语义锚定）。
- 同一 RR 事务内双读：外部 UPDATE 300 提交后第二次读仍=首读值（快照稳定——对照 szrsql M4 修复后的 PG 正序语义）。
- 坑位登记：**sqlx 0.9 `PoolConnection` 无 begin/commit**——事务须经 `pool.begin()`；快照稳定性断言依赖同 tx 双读，勿用跨 tx 单语句读。

### MY14：行锁行为（SELECT ... FOR UPDATE）

- 持锁事务内 `FOR UPDATE` 读到快照值 0，事务内自增可写，提交后并发连接读到 1（InnoDB 排他行锁释放）。

### MY15：批量写入

- 单连接循环参数化 INSERT 500 行，COUNT=500 + 首尾行内容往返（row1/row500）。
- 注：multi-statement 协议须连接串支持，故按参数化循环承载批量语义。

### MY16：错误恢复

- 重复主键（MySQL 1062）后同连接继续可用（池故障剔除不误杀——对照 szrsql M7）。
- 事务内插入 + 回滚：部分写入不残留（回滚后 COUNT=2）。

## 三、结果

| 块 | 结果 | 证据 |
|----|------|------|
| MY11 JOIN 全族 | **通过** | `cargo test -p sz-orm-core --test integration_mysql_matrix -- --ignored` 17/17 全绿 |
| MY12 子查询+UNION | **通过** | 同上 |
| MY13 RR 快照 | **通过** | 同上（同 tx 双读稳定断言） |
| MY14 FOR UPDATE | **通过** | 同上 |
| MY15 批量 500 行 | **通过** | 同上 |
| MY16 错误恢复 | **通过** | 同上 |

**sz-orm 方言缺口：0 处**（六块全部真库通过，无修复项；首跑两处断言错误均为测试算术错误——MY11 孤儿订单种子缺失/MY12 EXISTS 期望 [1,2,3] 应为 [1,3]——修正后全绿，非方言缺陷）。

### 套件终态

- `integration_mysql_matrix`：**17/17 passed**（11→17，+6 深度块；实测输出 `test result: ok. 17 passed; 0 failed`，/d/tmp/my_final17.log，1184.92s 含 my13 锁等待窗口）。
- **复现环境注（红队 P2-2，2026-12-31 归拢）**：本套件为 skip-as-pass 模式（try_pool env 未配置/不可达即跳过，[packages/sz-orm-core/tests/integration_mysql_matrix.rs:86](../../packages/sz-orm-core/tests/integration_mysql_matrix.rs#L86)）——「17/17」仅在 env `SZ_ORM_MYSQL_URL` 指向宝塔 MySQL 8.0.29@127.0.0.1:8802 且服务可达时可复现；复现环境与耗时（1184.92s）本报告头部与本节已原始记录，此处归拢以便引用。
- 门禁：fmt -p sz-orm-core ✅ / clippy --tests -D warnings ✅（0 输出）/ **G9 --strict 46/46 Safe** ✅ / **G37 0 命中** ✅。
- 未跑全量 `cargo test --workspace`（纯测试增量 +566 行，无 src 改动；本套件 fmt 后复验 17/17）。

## 四、环境坑位登记（本批实测）

1. **stale 测试进程锁 exe → LNK1104**：被取消的 cargo test 会遗留 test exe 进程持有 `integration_mysql_matrix-*.exe`，后续编译链接必失败。处置：`tasklist //FI "IMAGENAME eq integration_mysql_matrix-*.exe"` 找 PID → `taskkill //PID <pid> //F`。
2. **cargo mtime 指纹漏检**：python 重写测试文件后 cargo 认为源码未变（并行会话 build-dir 锁竞争期间指纹错位），产物仍为旧 11 测试版本。处置：`touch <file>` 强制重建 + `--list` 核对测试数后再跑。
3. **并行会话僵尸事务锁 MySQL**：两个被中断的 my13 运行残留事务互相持表 MDL，`SHOW FULL PROCESSLIST` + `information_schema.INNODB_TRX` 定位 → `KILL <thread_id>` 解锁。
4. **多哈希 exe 共存**：`D:\cargo-target\debug\deps\integration_mysql_matrix-<hash>.exe` 有 3 个（不同特性组合/不同源状态）。跑前必须 `--list` 确认目标 exe 的测试数（11=旧，17=本批），勿凭文件名猜。

## 五、六环闭环状态（增量小批）

1. 实施提示词：用户裁定「就在本线完成，不要新会话提示词」，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: MY11~MY16 深度差分，+566 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_mysql_matrix.rs:1503](../../packages/sz-orm-core/tests/integration_mysql_matrix.rs#L1503)（MY11）~[:1980](../../packages/sz-orm-core/tests/integration_mysql_matrix.rs#L1980)（MY16），断言全为行为副作用（行数/值/快照/锁语义/回滚残留）。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 17/17 → fmt → clippy → G9 → G37）；与 MY7~MY10 增量批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 六、后续（深度差分推进队列）

按同一 M 块模板逐引擎推进（实例可用性序）：PG（5432）→ SQLite（免实例）→ MSSQL/MariaDB/TiDB/CH/DB2/openGauss（容器 Up）→ Oracle（1521）→ Kingbase/Dameng/GBase。每引擎一套 `matrix_xx11~xx16` 级深度块 + 独立小报告。
