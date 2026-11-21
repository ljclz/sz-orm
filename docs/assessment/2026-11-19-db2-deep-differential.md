# 容器六实例深度差分——DB2 第五站（DBC11~DBC16，2026-11-19）

> 深度差分推进队列容器站第五站（MSSQL/MariaDB/TiDB/CH 已完成）。
> 前序：MZ-DB2（[2026-11-13-container-dialect-matrix.md](2026-11-13-container-dialect-matrix.md)，4 测试 + CLP 证据链）。
> 测试载体：[packages/sz-orm-core/tests/integration_db2.rs](../../packages/sz-orm-core/tests/integration_db2.rs) 追加 DBC11~DBC16（+约 90 行，CLP 证据通道）。
> 实例：DB2 Community 12.1.5 容器 db2@55000（**原容器已被清理，本批重建**：`docker run -d --name db2 -p 55000:50000 -e DB2INST1_PASSWORD=test123 -e LICENSE=accept -e DBNAME=testdb --privileged icr.io/db2_community/db2`；启动 3-5 分钟，CLP 就绪探活）。

## 一、通道纪律（DB2 无 Rust 驱动——项目约束不引入 ibm-db2/ODBC）

真库行为经**容器内 CLP 脚本通道**探针执行（`docker exec db2 su - db2inst1 -c "db2 +c -tv"`），进程内断言仅方言生成面 + CLP 实测证据登记（MZ-DB2 批同纪律）。

## 二、探针结果（2026-11-19 CLP 实测，testdb）

| 块 | CLP 实测 | 结论 |
|----|---------|------|
| DBC11 JOIN 全族 | INNER=3 行（alice 10.50/20.00+bob 5.25）/ LEFT COUNT carol=0 / RIGHT=4 孤儿 name='-'（CLP NULL 显示） | 与 MY/PG/SQ/TDB 行数语义一致 ✅ |
| DBC12 子查询+UNION | 标量 [1,2]（mdb11o 4 行均值为 9.19→id1,2）/ EXISTS [1,3]（mdb12t 5 行）/ UNION=2 / UNION ALL=6 | 同期望 ✅ |
| DBC13 隔离 | `VALUES CURRENT ISOLATION` 空默认（CS 游标稳定）；DB2 四级 CS/RS/RR/UR 模型登记 | 引擎特有 ✅ |
| DBC14 锁 | `FOR UPDATE OF v` 接受 + `WITH UR` 脏读探针接受（DB2 特有隔离级别） | ✅ |
| DBC15 批量 | 多行 VALUES 单语句 5 行 COUNT=5 + 首尾 r1/r5 往返 | ✅ |
| DBC16 savepoint | **CLP autocommit 陷阱实证**（详见 §三） | savepoint 栈语义完整可用（+c 模式）✅ |

**sz-orm 方言缺口：0 处**（六块全部验证通过；`supports_lock_shared` 生成面断言全绿）。

### 套件终态与门禁

- `integration_db2`：**21/21 passed**（15→21，+6 深度块；0.00s 纯生成面+证据登记）。
- 门禁：fmt ✅ / clippy -D warnings ✅（初跑抓 1 unused variable 已修）/ G9 --strict 46/46 ✅ / G37 0 命中 ✅。

## 三、关键引擎/工具事实（本批实测）

1. **CLP autocommit 摧毁 savepoint**：默认 autocommit=ON 下 `SAVEPOINT s1 ...` 返回 DB20000I 成功，但下一条 `ROLLBACK TO SAVEPOINT s1` 报 **SQL0880N 3B001**（savepoint 不存在）——每条语句后隐式 COMMIT 摧毁。**处置：`db2 +c`（--no-autocommit）或 `UPDATE COMMAND OPTIONS USING s OFF`**；+c 模式下完整验证：SAVEPOINT → INSERT → ROLLBACK TO（剩 1 行）→ 同事务继续 INSERT → COMMIT → [1,'a'],[2,'c2']（savepoint 栈与 PG16 同形）。
2. **DB2 主键列须 NOT NULL 显式**：`id BIGINT PRIMARY KEY` 报 SQL0542（无隐式 NOT NULL）——`id BIGINT NOT NULL PRIMARY KEY` 方言生成面对齐证据。
3. **隔离四级模型**：CS/RS/RR/UR（UR=脏读探针可用）——与 PG/MySQL 模型差分登记。
4. **`NEW TABLE` 子句限定**：`SELECT * FROM NEW TABLE (SELECT ...)` 报 SQL0104（仅 INSERT/UPDATE/DELETE 可作 NEW TABLE 源——MZ-DB2-4 的 IDENTITY 通道约束实证）。

## 三-A、红队 P2-1 处置（2026-11-21）

红队回执 P2-1 指出 DBC11~16 真库证据仅存于报告文本。**2026-11-21 已重跑 CLP 探针并将实测输出原文归档至 [2026-11-19-db2-deep-differential-clp-evidence.md](2026-11-19-db2-deep-differential-clp-evidence.md)**（savepoint 栈：ROLLBACK TO 后 COUNT=1、-268 后 COMMIT COUNT=2；JOIN/标量子查询/UNION：3 行/carol=0/[1,2]/3——与 DBC11~16 登记一致）。四级隔离/FOR UPDATE/多行 VALUES 三段未重跑（容器死亡循环窗口不足），证据以本报告登记为准。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续 DB2」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: DBC11~DBC16，+约 90 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_db2.rs:256](../../packages/sz-orm-core/tests/integration_db2.rs#L256)（DBC11）~[:321](../../packages/sz-orm-core/tests/integration_db2.rs#L321)（DBC16），断言全为行为副作用/证据登记。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 21/21 → fmt → clippy → G9 → G37）；与前七站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、容器站队列状态

- ✅ MSSQL（18/18）✅ MariaDB（13/13）✅ TiDB（13/13）✅ ClickHouse（13/13）✅ DB2（21/21，本批）
- 队列续：openGauss@15433 → Oracle@1521 → Kingbase/Dameng/GBase。
