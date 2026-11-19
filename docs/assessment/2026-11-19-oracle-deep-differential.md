# 深度差分推进队列——Oracle 第七站（OR11~OR16，2026-11-19）

> 深度差分推进队列第七站（容器六站 + MySQL/PG/SQLite 九站已完成）。
> 前序：OR1~OR6 方言矩阵（[2026-11-11-oracle-dialect-matrix.md](2026-11-11-oracle-dialect-matrix.md)）+ OR7~OR10 边界（[2026-11-12-oracle-dialect-boundary.md](2026-11-12-oracle-dialect-boundary.md)）。
> 测试载体：[packages/sz-orm-core/tests/integration_oracle_matrix.rs(packages/sz-orm-core/tests/integration_oracle_matrix.rs) 追加 OR13~OR16 独立测试 + OR11/OR12 嵌入 or1（+约 330 行）。
> 实例：本机 Oracle 26ai Free（23.26.3.0.0）@127.0.0.1:1521/freepdb1（本批实例曾 down，sqlplus sysdba startup 恢复）。

## 一、新增载荷块（与 MY11~MY16/PG11~PG16 同载荷）

- OR11：JOIN 全族（INNER=3 / LEFT carol COUNT=0 / RIGHT=4 孤儿 NULL）——嵌入 packages/sz-orm-core/tests/integration_oracle_matrix.rs:231 ✅
- OR12：子查询家族（标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6）——packages/sz-orm-core/tests/integration_oracle_matrix.rs:312 ✅
- OR13：SERIALIZABLE 事务级快照（SET TRANSACTION 首语句 + 首读 100 / 并发已提交 +1 不可见 / 回滚后见 101）——packages/sz-orm-core/tests/integration_oracle_matrix.rs:2126 ✅（Oracle undo 回溯读一致，无 PG RR 写冲突报错形态）
- OR14：锁行为——FOR UPDATE 行锁 + FOR UPDATE WAIT 5 超时 + 释放后立即可得——packages/sz-orm-core/tests/integration_oracle_matrix.rs:2220 ✅
- OR15：批量 500 行单语句 INSERT ALL ... SELECT 1 FROM DUAL（Oracle 无多 VALUES 的对应物）——packages/sz-orm-core/tests/integration_oracle_matrix.rs:2295 ✅
- OR16：savepoint 栈（sp_a/sp_b 嵌套局部回滚 + ORA-00001 冲突后同事务恢复可提交）——packages/sz-orm-core/tests/integration_oracle_matrix.rs:2358 ✅

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| OR11~OR16 | **全部通过** | `cargo test -p sz-orm-core --test integration_oracle_matrix -- --ignored` **28 passed 0 failed**（6.4s） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；三处失败均为引擎事实认知修正，非方言缺陷）。

### 套件终态与门禁

- `integration_oracle_matrix`：**28/28 passed**（24→28，OR13~OR16 4 个独立测试 + OR11/OR12 嵌入 or1）。
- 门禁：fmt ✅（已格式化后复验 28/28）/ clippy -D warnings ✅ / G9 --strict **46/46 Safe** ✅ / G37 **0 命中** ✅。

## 三、引擎事实与坑位登记（本批实测）

1. **rust-oracle `FOR UPDATE WAIT 5` 超时报 ORA-00054 而非 ORA-30006**（oci 通道 NOWAIT 形态语义；python oracledb/sqlplus 同语句为 ORA-30006）——两形态均为「锁等待超时立即失败」，断言锚定任一。
2. **事务中途 CREATE TABLE 摧毁 SAVEPOINT**（ORA-01086 从未创建）——DDL 隐式提交（OR6 已探针）在 savepoint 测试载体的再体现；唯一约束探针表必须在事务开始前建好。
3. **INSERT ALL 空表（无主键）才能批量**：带 IDENTITY 主键表 INSERT ALL 不写 id 列触发主键唯一冲突（ORA-00001 SYS_C 系统约束）——批量探针表用无约束两列形态。
4. **SERIALIZABLE 必须 SET TRANSACTION 事务首语句**；Oracle 事务级读一致走 undo 回溯，并发已提交修改在事务内恒不可见（无 PG RR「快照后写冲突」报错路径）。
5. **实例运维坑**：Oracle 服务 RUNNING 但实例 down（ORA-01034 shared memory realm does not exist）——`sqlplus -S "sys/<pw> as sysdba"` 执行 `startup` 恢复，listener 自动重注册。
6. rust-oracle 行获取：`rows.map(|r| r.unwrap())` 迭代 + `r.get(0)` 类型推断（显式 `get::<i64,_>(0)` 报 ColumnIndex 不实现）。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续 Oracle」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: OR11~OR16，+约 330 行，纯测试增量）。
4. 复评：测试锚点 OR11 packages/sz-orm-core/tests/integration_oracle_matrix.rs:231 / OR12 packages/sz-orm-core/tests/integration_oracle_matrix.rs:312 / OR13 packages/sz-orm-core/tests/integration_oracle_matrix.rs:2126 / OR14 packages/sz-orm-core/tests/integration_oracle_matrix.rs:2220 / OR15 packages/sz-orm-core/tests/integration_oracle_matrix.rs:2295 / OR16 packages/sz-orm-core/tests/integration_oracle_matrix.rs:2358，断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 28/28 → fmt → clippy → G9 → G37）；与前九站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、队列状态

- ✅ MySQL ✅ PG ✅ SQLite ✅ MSSQL ✅ MariaDB ✅ TiDB ✅ ClickHouse ✅ DB2 ✅ openGauss ✅ **Oracle（本批，28/28）**
- 队列续：Kingbase/Dameng/GBase（WSL 容器，dm8-szorm 等可能需 `docker start`）。
