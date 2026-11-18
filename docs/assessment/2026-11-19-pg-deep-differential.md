# PostgreSQL 深度差分补深批（PG11~PG16，2026-11-19）

> 依据：深度差分推进队列第二站（首站 MySQL 见 [2026-11-18-mysql-deep-differential.md](2026-11-18-mysql-deep-differential.md)）——把 szrsql M1~M9 能力块模板镜像到 PG 通道。PG 是 szrsql 的语义基准与委托源，深度对齐后即完成「仲裁侧沉淀缺口」补齐。
> 前序：PG1~PG7（[2026-11-13-pg-dialect-matrix.md](2026-11-13-pg-dialect-matrix.md)，20 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_pg_matrix.rs](../../packages/sz-orm-core/tests/integration_pg_matrix.rs) 追加 PG11~PG16（+459 行）。
> 实例：PostgreSQL 18@127.0.0.1:5432/sz_orm_test（`SZ_ORM_PG_URL` 或默认 DSN）。

## 一、新增载荷块（对照 MY11~MY16 语义映射）

### PG11：JOIN 全族（INNER/LEFT/RIGHT 行为级）

- users×orders + 孤儿订单（user_id=99）真连执行。
- INNER JOIN=3 行 + 首行 name/alice + NUMERIC 值语义（**scale 归一断言**：PG 保留 insert 字面量 scale，`10.5000` 与 `10.50` 等值——与 MySQL BigDecimal 显示差异登记）。
- LEFT JOIN GROUP BY COUNT carol=0（NULL 补齐）；RIGHT JOIN=4 行孤儿 name NULL。
- 对照 MY11：全族行数语义一致（同模板跨方言基准锚定）。

### PG12：子查询家族 + UNION

- 标量子查询均值过滤 [4,5]；EXISTS 关联 [1,3]；UNION 去重=2 组 vs UNION ALL=6 行（2+4）。
- 与 MY12 同载荷同期望——独立方言族间行为级一致证明。

### PG13：事务隔离（RC 非重复读可见 vs 显式 RR 快照稳定）

- **PG 默认 READ COMMITTED**（与 MySQL 默认 RR 不同——方言语义差分点，测试双臂分别锚定两级别）。
- RC 臂：tx 内读 100 → 外部提交 200 → tx 内再读**见 200**（非重复读可见，RC 正确语义）。
- RR 臂：`BEGIN ISOLATION LEVEL REPEATABLE READ` 同事务双读，外部提交 300 不可见（快照稳定）。
- 坑位：sqlx 0.9 `PoolConnection` 无 begin——RR 臂经原始 `BEGIN ISOLATION LEVEL...` 于 acquire 连接上执行（`&mut *conn` Executor 解引用）。

### PG14：锁行为——lock_timeout + 死锁检测（对照 MY14 FOR UPDATE；PG 已有 pg7 FOR UPDATE/SKIP LOCKED，补锁边界）

- lock_timeout 臂：tx1 持行 1，tx2 `SET lock_timeout='500ms'` 后更新同行 → **55P03**（lock timeout）。
- 死锁臂：会话 A 持行 1 请求行 2，会话 B 持行 2 请求行 1（双 300ms 错峰）→ 交叉成环，**恰一方 40P01**（deadlock_detected），另一方成功。
- **首版缺陷教训（测试结构，非方言缺陷）**：初版让 tx1 持锁后不再请求（无环）→ 双会话永久阻塞（PG 默认无 lock wait timeout）→ 测试进程挂死被 taskkill。死锁探针必须双方交叉二次请求；PG 与 MySQL 死锁检测差异登记（PG deadlock_timeout≈1s 自动检、MySQL innodb 即时回滚检测）。

### PG15：批量 500 行（单语句多参数）

- **单条 INSERT 带 500×2=1000 个 $n 绑定参数**（PG 65535 上限内）——对照 MY15 循环参数化（MySQL multi-statement 协议限制），体现 PG 原生多参能力。
- COUNT=500 + 首尾行 row1/row500 往返。

### PG16：savepoint 栈（M3b 对齐——MY 批未含此块，PG/后续引擎补齐）

- 嵌套 SAVEPOINT：a 插 1 → b 插 2 → ROLLBACK TO b（剩 1）→ ROLLBACK TO a（剩 0）→ COMMIT。
- **aborted 态恢复经典路径**：插入 1 → SAVEPOINT s → 重复主键 **23505** → ROLLBACK TO s → 同事务继续插入 2 → COMMIT → [1,2] 都在。
- 首版 savepoint 点选在插入前导致 (1) 一并被回滚（断言 [2] vs [1,2]）——修正为插入后打点，非方言缺陷。

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| PG11 JOIN 全族 | **通过** | `cargo test -p sz-orm-core --features type-safe-columns --test integration_pg_matrix -- --ignored` 26/26 全绿（2.60s） |
| PG12 子查询+UNION | **通过** | 同上 |
| PG13 RC/RR 隔离 | **通过** | 同上 |
| PG14 lock_timeout+死锁 | **通过** | 同上（死锁 40P01 恰一方） |
| PG15 批量 1000 参数 | **通过** | 同上 |
| PG16 savepoint 栈 | **通过** | 同上 |

**sz-orm 方言缺口：0 处**（六块全部真库通过；三处失败均为测试结构/算术问题——死锁无环结构、NUMERIC scale、savepoint 打点位——修正后全绿，非方言缺陷）。

### 套件终态与门禁

- `integration_pg_matrix`：**26/26 passed**（20→26，+6 深度块；fmt 后复验 `test result: ok. 26 passed; 0 failed`，/d/tmp/pg1116_fmt.log）。
- 门禁：fmt ✅ / clippy --features type-safe-columns --tests -D warnings ✅（0 输出）/ G9 --strict 46/46 Safe ✅ / G37 0 命中 ✅。
- 未跑全量 `cargo test --workspace`（纯测试增量 +459 行，无 src 改动；本套件 fmt 后复验 26/26）。

## 三、坑位登记（本批实测）

1. **PG 死锁探针必须交叉请求成环**：单侧持锁后不请求 → 无环 → 永久阻塞（PG 无默认锁等待超时）→ 测试进程挂死。taskkill 后 PG 连接断开自动回滚（**PG 无 MySQL 式僵尸会话**——进程死连接死，无需 KILL 会话）。
2. **NUMERIC scale 保留**：PG 保留 insert 字面量 scale（10.50 → to_string() "10.5000"），跨方言断言须归一（trim_end '0'）。
3. **RR 显式级别经原始 BEGIN**：sqlx 0.9 PoolConnection 无 begin/commit，`BEGIN ISOLATION LEVEL REPEATABLE READ` 于 acquire 连接上执行，Executor 须 `&mut *conn` 解引用。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续推进」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: PG11~PG16，+459 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_pg_matrix.rs:1288](../../packages/sz-orm-core/tests/integration_pg_matrix.rs#L1288)（PG11）~[:1724](../../packages/sz-orm-core/tests/integration_pg_matrix.rs#L1724)（PG16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 26/26 → fmt → clippy → G9 → G37）；与 MY11~MY16 增量批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、深度差分队列状态

- ✅ MySQL（MY11~MY16，17/17，e7bc339）
- ✅ PostgreSQL（PG11~PG16，26/26，本批）
- 队列续：SQLite（免实例）→ 容器六实例（MSSQL/MariaDB/TiDB/CH/DB2/openGauss）→ Oracle（1521）→ Kingbase/Dameng/GBase。
