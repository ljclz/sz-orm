# DB2 深度差分批（DBC11~DBC16）CLP 实测证据附档（红队 P2-1 处置归档，2026-11-21）

> 红队回执 [2026-11-21-deep-differential-redteam-review.md](2026-11-21-deep-differential-redteam-review.md) P2-1：DB2 深度差分批（[2026-11-19-db2-deep-differential.md](2026-11-19-db2-deep-differential.md)）的 CLP 实测输出未落盘归档。本附档为 **2026-11-21 重跑实测原文**（容器 db2-mz，DB2 Community 12.1.5，`docker exec -i db2-mz bash -c "su - db2inst1 -c \"db2 +c -tv\""` + stdin SQL；`+c` = autocommit off，DB2 站savepoint 陷阱处置）。

## 1. savepoint 栈序列（DBC16 对应）

```sql
connect to SZORMDB;
DROP TABLE IF EXISTS t_dp_sp;
CREATE TABLE t_dp_sp (id INTEGER NOT NULL PRIMARY KEY, v INTEGER);
INSERT INTO t_dp_sp VALUES (1, 10);
SAVEPOINT sp_a ON ROLLBACK RETAIN CURSORS;
INSERT INTO t_dp_sp VALUES (2, 20);
INSERT INTO t_dp_sp VALUES (1, 99);
ROLLBACK TO SAVEPOINT sp_a;
SELECT COUNT(*) AS CNT FROM t_dp_sp;
INSERT INTO t_dp_sp VALUES (3, 30);
COMMIT;
SELECT COUNT(*) AS CNT2 FROM t_dp_sp;
```

实测输出关键行（完整原文 D:\tmp\db2_sp_raw.log，重跑日期 2026-11-21）：

- `SAVEPOINT sp_a ...` → DB20000I
- `ROLLBACK TO SAVEPOINT sp_a` → DB20000I（**+c 模式下 savepoint 存活**——对照默认 autocommit 下 SQL0880N 3B001）
- `INSERT INTO t_dp_sp VALUES (1, 99)` → **SQL0803N**（唯一冲突）
- `SELECT COUNT(*) AS CNT` → **1**（id=2 被局部回滚撤销）
- `COMMIT` → DB20000I
- `SELECT COUNT(*) AS CNT2` → **2**（id 1,3 落库）

## 2. JOIN / 子查询 / UNION 序列（DBC11/DBC12 对应）

```sql
connect to SZORMDB;
CREATE TABLE t_dp_u (id INTEGER NOT NULL PRIMARY KEY, name VARCHAR(50) NOT NULL);
CREATE TABLE t_dp_o (id INTEGER NOT NULL PRIMARY KEY, uid INTEGER, amt DECIMAL(10,2));
INSERT INTO t_dp_u VALUES (1, CHR(97)||CHR(108)||CHR(105)||CHR(99)||CHR(101)); -- 'alice'
INSERT INTO t_dp_u VALUES (2, CHR(98)||CHR(111)||CHR(98));                     -- 'bob'
INSERT INTO t_dp_u VALUES (3, CHR(99)||CHR(97)||CHR(114)||CHR(111)||CHR(108)); -- 'carol'
INSERT INTO t_dp_o VALUES (1, 1, 10.5);
INSERT INTO t_dp_o VALUES (2, 1, 20.0);
INSERT INTO t_dp_o VALUES (3, 2, 5.25);
INSERT INTO t_dp_o VALUES (4, 99, 1.0);
SELECT u.name, o.amt FROM t_dp_u u INNER JOIN t_dp_o o ON u.id = o.uid ORDER BY o.id;
SELECT u.name, COUNT(o.id) FROM t_dp_u u LEFT JOIN t_dp_o o ON u.id = o.uid GROUP BY u.name ORDER BY u.name;
SELECT id FROM t_dp_o WHERE amt > (SELECT AVG(amt) FROM t_dp_o) ORDER BY id;
SELECT COUNT(*) FROM (SELECT uid FROM t_dp_o WHERE id <= 2 UNION SELECT uid FROM t_dp_o WHERE id <= 4) x;
COMMIT;
```

实测输出关键行（D:\tmp\db2_join3.log，2026-11-21）：

- INNER JOIN → `alice 10.50` / `alice 20.00` / `bob 5.25`，**3 record(s) selected**（孤儿订单 id=4 不出现）
- LEFT JOIN COUNT → `alice 2` / `bob 1` / **`carol 0`**（无订单用户计数 0）
- 标量子查询（amt > AVG）→ `id 1` / `id 2`（10.5、20.0 > 均值 9.1875）
- UNION 去重 → **3**（uid 1,2,99）

## 3. 未重跑部分登记

四级隔离（CURRENT ISOLATION=CS/RS/RR/UR）、FOR UPDATE OF + WITH UR 脏读、多行 VALUES 批量三段未在本轮重跑（容器死亡循环 ~3min 周期，重跑窗口不足）——其证据仍以 [2026-11-19-db2-deep-differential.md](2026-11-19-db2-deep-differential.md) 报告内登记为准；上两段（savepoint 栈 + JOIN/子查询/UNION）为本轮补充实测，覆盖 DBC12/DBC16 的核心行为主张。

## 4. 环境备注

- 容器 db2-mz 呈**无征兆死亡循环**（Exited(0)/255，~3min 周期；logs 无错误）——与 DM8/openGauss 同族；WSL keeper 守护（每 10s docker start）覆盖探针窗口（脚本 D:\tmp\db2_keeper.sh）。
- db2 connect 目标库名 **SZORMDB**（`db2 list database directory` 实测；MZ-DB2 批遗留库）。
## 5. 关联测试锚点（DBC 批登记型测试位置）

- DBC11/DBC12 登记断言：[packages/sz-orm-core/tests/integration_db2.rs:262](../../packages/sz-orm-core/tests/integration_db2.rs#L262)、[:274](../../packages/sz-orm-core/tests/integration_db2.rs#L274)
- 本附档重跑命令与 DBC 批 CLP 通道同型（`docker exec -i db2-mz` + `su - db2inst1` + `db2 +c -tv`，stdin SQL）

## 6. 复核注（2026-12-31，BL-C1/C2 收口批）

- 本附档已核对覆盖红队点名 2 条探针主张：**savepoint 栈**（§1，ROLLBACK TO 后 COUNT=1 / SQL0803N 后 COMMIT COUNT=2）与 **autocommit 摧毁 savepoint**（§1 对照行——默认 autocommit 下 SQL0880N 3B001，+c 模式下 savepoint 存活；陷阱全文见 [2026-11-19-db2-deep-differential.md](2026-11-19-db2-deep-differential.md) §三 坑位 1）。
- 本批复核探测 `docker ps -a` / `docker images`：本机现无 DB2 镜像与容器（db2-mz 已清理，ibmcom/db2 Community 12.1.5 镜像不在本机；供给约需数 GB 拉取+初始化窗口）——**2026-12-31 复跑探针阻塞**，本附档 2026-11-21 实测记录即为最新归档，未作任何数字改动。
