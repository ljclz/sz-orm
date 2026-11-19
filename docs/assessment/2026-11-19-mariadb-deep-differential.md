# 容器六实例深度差分——MariaDB 第二站（MDB11~MDB16，2026-11-19）

> 深度差分推进队列容器站第二站（MSSQL 首站 [2026-11-19-mssql-deep-differential.md](2026-11-19-mssql-deep-differential.md)）。
> 前序：MZ-MariaDB（[2026-11-13-container-dialect-matrix.md](2026-11-13-container-dialect-matrix.md)，4 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_mariadb.rs](../../packages/sz-orm-core/tests/integration_mariadb.rs) 追加 MDB11~MDB16（+约 420 行）。
> 实例：MariaDB 11.8.9 容器 mariadb11@3326（**原容器已被清理，本批重建**：`docker run -d --name mariadb11 -p 3326:3306 -e MARIADB_ROOT_PASSWORD=test123 -e MARIADB_DATABASE=sz_orm_test docker.m.daocloud.io/mariadb:11`）。

## 一、新增载荷块（与 MY11~MY16 同载荷——MariaDB 委托 MySQL 方言族，行为级对照）

- MDB11：JOIN 全族（INNER=3 + DECIMAL 锚定 / LEFT COUNT=0 / RIGHT=4 孤儿 NULL）
- MDB12：子查询家族（标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6）
- MDB13：RR 快照稳定（MariaDB 默认 REPEATABLE READ 同 MySQL——同事务双读，外部 300 不可见）
- MDB14：FOR UPDATE 行锁（XtraDB 排他行锁——持锁读快照值 + 提交后并发读 1）
- MDB15：批量 500 行（事务内参数化循环 + 首尾往返）
- MDB16：savepoint 栈（嵌套局部回滚 + 1062 后同事务恢复）

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| MDB11~MDB16 | **全部通过** | `cargo test -p sz-orm-core --test integration_mariadb -- --ignored` **13/13 全绿**（0.58s；7→13） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；与 MY11~MY16 同载荷同期望——MariaDB 委托族行为级一致性在深度块层面再证）。

### 套件终态与门禁

- `integration_mariadb`：**13/13 passed**（fmt 后复验 0.58s）。
- 门禁：fmt ✅ / clippy -D warnings ✅ / G9 --strict 46/46 ✅ / G37 0 命中 ✅。

## 三、坑位登记（本批实测）

1. **原容器已被清理**（Docker Desktop 侧六容器仅存 mssql22——此前记忆「Up 32h+ 六容器」已失效）：重建命令登记于本文档头部；MARIADB_ROOT_PASSWORD=test123 + MARIADB_DATABASE=sz_orm_test 与 MZ 批环境对齐。
2. **sqlx 0.9 AssertSqlSafe 接受所有权**：`AssertSqlSafe(&format!(...))` 报 E0277（&'static str bound）——须 `AssertSqlSafe(format!(...))`（String 实现清单：String/Box<str>/Arc<str>/Cow 等）。
3. **query_scalar 传 &str**：`AssertSqlSafe(x.as_str())` 同报错——须 `.as_str().to_owned()` 或直接传 String。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: MDB11~MDB16，+约 420 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_mariadb.rs:426](../../packages/sz-orm-core/tests/integration_mariadb.rs#L426)（MDB11）起至文件尾（MDB16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 13/13 → fmt → clippy → G9 → G37）；与前四站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、容器站队列状态

- ✅ MSSQL（18/18，d592522c）✅ MariaDB（13/13，本批）
- 队列续：TiDB@4400 → ClickHouse@9004 → DB2@55000 → openGauss@15433 → Oracle@1521 → Kingbase/Dameng/GBase。
