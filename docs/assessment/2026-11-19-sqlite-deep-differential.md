# SQLite 深度差分补深批（SQ11~SQ16，2026-11-19）

> 深度差分推进队列第三站（MySQL [2026-11-18](2026-11-18-mysql-deep-differential.md)、PG [2026-11-19](2026-11-19-pg-deep-differential.md) 已完成）——szrsql M1~M9 模板镜像到 SQLite 通道。
> 前序：SQ1~SQ7（[2026-11-13-sqlite-dialect-matrix.md](2026-11-13-sqlite-dialect-matrix.md)，10 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_sqlite_matrix.rs](../../packages/sz-orm-core/tests/integration_sqlite_matrix.rs) 追加 SQ11~SQ16（+约 290 行）。
> 实例：rusqlite bundled（libsqlite3-sys 0.30.1 = SQLite 3.46）内存库/临时文件库，免 env 无条件必跑。

## 一、新增载荷块（SQLite 引擎特有语义映射）

### SQ11：JOIN 全族

- users×orders + 孤儿订单；INNER=3 行 / LEFT COUNT carol=0 / **RIGHT JOIN（3.39+ 新语法）=4 行** 孤儿 name NULL。
- RIGHT/FULL JOIN 是 SQLite 3.39 新增能力——bundled 3.46 行为级证明（引擎版本事实再次钉死）。

### SQ12：子查询家族 + UNION

- 标量 [4,5] / EXISTS [1,3] / UNION=2 组 / UNION ALL=6 行——与 MY12/PG12 同载荷同期望（三方言行为级一致锚点）。

### SQ13：快照隔离 + WAL 读写不互斥（SQLite 特有隔离模型）

- deferred tx 首读建快照：外部提交 200 不可见（快照稳定）；tx 外读 200。
- **WAL 模式读 tx 进行中 writer 写不阻塞**——PG/MySQL 行锁模型之外的引擎特有面（快照隔离 vs MVCC 行锁差分点）。

### SQ14：写锁 + BUSY（SQLite 单写者模型）

- `BEGIN IMMEDIATE` 写锁期间第二连接写 → **SQLITE_BUSY**（DatabaseBusy 精确映射）。
- `busy_timeout(2s)` 设置后锁释放写成功——MZ 批 SQLITE_BUSY 映射的锁边界补全。

### SQ15：批量 500 行

- 显式事务包裹参数化循环（SQLite 单语句自动事务性能陷阱——事务化批量惯用法）；COUNT=500 + 首尾往返。

### SQ16：savepoint 栈

- 嵌套局部回滚（剩 1→剩 0）+ 约束冲突 ROLLBACK TO 后同事务继续（SQLite 无 PG aborted 态但恢复路径同形）——对照 PG16 语义映射登记。

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| SQ11 JOIN 全族（含 RIGHT 3.39+） | **通过** | `cargo test -p sz-orm-core --test integration_sqlite_matrix` 16/16 全绿（5.55s） |
| SQ12 子查询+UNION | **通过** | 同上 |
| SQ13 快照+WAL | **通过** | 同上 |
| SQ14 写锁+BUSY | **通过** | 同上 |
| SQ15 批量 500 行 | **通过** | 同上 |
| SQ16 savepoint 栈 | **通过** | 同上 |

**sz-orm 方言缺口：0 处**（六块全部通过；两处编译错误均为 rusqlite API 契约——数组参数须 `rusqlite::params![]`、闭包 `row.get(0)` 须类型注解——修正后全绿，非方言缺陷）。

### 套件终态与门禁

- `integration_sqlite_matrix`：**16/16 passed**（10→16，+6 深度块；fmt 后复验 `test result: ok. 16 passed; 0 failed`，5.55s）。
- 门禁：fmt ✅ / clippy --tests -D warnings ✅（0 输出）/ G9 --strict 46/46 Safe ✅ / G37 0 命中 ✅。
- 未跑全量 `cargo test --workspace`（纯测试增量 +约 290 行，无 src 改动）。

## 三、坑位登记（本批实测）

1. **rusqlite 0.32 参数数组异构类型**：`stmt.execute([i, format!(...)])` 报 E0308（`[i64; 2]`/`[String; 2]` 推断冲突）——须 `rusqlite::params![i, format!("row{i}")]`。
2. **rusqlite 闭包 get(0) 类型推断**：`let _ = query_row(..., |row| row.get(0))` 报 E0283（泛型无法推断）——须 `let _: i64 = ...` 显式注解。
3. **SQLite 隔离模型映射**：M4「事务隔离」在 SQLite 的对应物是 deferred tx 首读快照 + WAL 读写不互斥（非 RR/RC 级别——引擎特有语义，报告登记）；M14 行锁对应物是 `BEGIN IMMEDIATE` 单写者锁 + BUSY 映射。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: SQ11~SQ16，+约 290 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_sqlite_matrix.rs:666](../../packages/sz-orm-core/tests/integration_sqlite_matrix.rs#L666)（SQ11）起至文件尾（SQ16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 16/16 → fmt → clippy → G9 → G37）；与 MY/PG 深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、深度差分队列状态

- ✅ MySQL（MY11~MY16，17/17，e7bc339）
- ✅ PostgreSQL（PG11~PG16，26/26，9c0eb76）
- ✅ SQLite（SQ11~SQ16，16/16，本批）
- 队列续：容器六实例（MSSQL/MariaDB/TiDB/CH/DB2/openGauss）→ Oracle（1521）→ Kingbase/Dameng/GBase。
