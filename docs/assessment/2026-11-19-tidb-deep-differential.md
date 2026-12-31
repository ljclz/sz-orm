# 容器六实例深度差分——TiDB 第三站（TDB11~TDB16，2026-11-19）

> 深度差分推进队列容器站第三站（MSSQL [首站](2026-11-19-mssql-deep-differential.md)、MariaDB [第二站](2026-11-19-mariadb-deep-differential.md)）。
> 前序：MZ-TiDB（[2026-11-13-container-dialect-matrix.md](2026-11-13-container-dialect-matrix.md)，4 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_tidb.rs](../../packages/sz-orm-core/tests/integration_tidb.rs) 追加 TDB11~TDB16（+约 400 行）。
> 实例：TiDB v8.5.1 容器 tidb85@4400（**原容器已被清理，本批重建**：`docker run -d --name tidb85 -p 4400:4000 docker.m.daocloud.io/pingcap/tidb:v8.5.1`；容器内无 mysql 客户端——探活经 pymysql 独立探测）。

> **勘误注（2026-12-31，红队 P3-1 处置，[2026-11-21-deep-differential-redteam-review.md](2026-11-21-deep-differential-redteam-review.md) :170）**：本文头部与正文原载「套件 9→13」的基线数字有误——git 考古证实 TDB 批（be631c3f/ffec3ea1）前 `integration_tidb.rs` 仅有 7 个测试（`git show be631c3f^` 计 `#[tokio::test]` = 7），**实际基线为 7→13**。历史正文数字不改，以本注为准；批内结果表行内勘误（7→13）已由 58fe70a1 落地。

## 一、新增载荷块（与 MY11~MY16 同载荷——TiDB MySQL 协议族）

- TDB11：JOIN 全族（INNER=3 + DECIMAL 锚定 / LEFT COUNT=0 / RIGHT=4 孤儿 NULL）
- TDB12：子查询家族（标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6）
- TDB13：快照隔离（TiDB 乐观事务模型默认 SI——同事务双读，外部 300 不可见）
- TDB14：FOR UPDATE 行锁（TiDB 悲观事务模式支持——持锁读 + 提交后并发读 1）
- TDB15：批量 500 行（事务内参数化循环 + 首尾往返）
- TDB16：savepoint 栈（嵌套局部回滚 + 1062 后同事务恢复）

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| TDB11~TDB16 | **全部通过** | `cargo test -p sz-orm-core --test integration_tidb -- --ignored` **13/13 全绿**（0.55s；7→13——红队 P3 基线勘误：TDB 批前套件实为 7 项非 9 项） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；与 MY11~MY16 同载荷同期望——TiDB MySQL 协议族行为级一致性在深度块层面再证；TiDB 引擎特有面——SI 快照从首次读建立、悲观事务 FOR UPDATE——均正确落地）。

### 套件终态与门禁

- `integration_tidb`：**13/13 passed**（fmt 后复验 0.55s）。
- 门禁：fmt ✅ / clippy -D warnings ✅ / G9 --strict 46/46 ✅ / G37 0 命中 ✅。

## 三、坑位登记（本批实测）

1. **原容器已被清理**：重建命令登记于本文档头部；TiDB 单容器裸起即含 KV/TiDB 进程（区别于 PolarDB-X 裸镜像）。
2. **容器内无 mysql 客户端**（tidb 镜像精简）：探活经 pymysql（127.0.0.1:4400 root 无密码）。
3. **TiDB 引擎事实**：默认乐观事务 + SI 快照隔离；`SELECT ... FOR UPDATE` 悲观锁模式默认开启（tidb_txn_mode=optimistic 下 FOR UPDATE 仍可用——悲观锁按语句级降级）；CHECK 约束静默（MZ 批已登记，本批未重复）。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: TDB11~TDB16，+约 400 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_tidb.rs:459](../../packages/sz-orm-core/tests/integration_tidb.rs#L459)（TDB11）~[:742](../../packages/sz-orm-core/tests/integration_tidb.rs#L742)（TDB16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 13/13 → fmt → clippy → G9 → G37）；与前五站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、容器站队列状态

- ✅ MSSQL（18/18，d592522c）✅ MariaDB（13/13，a6a29bdc）✅ TiDB（13/13，本批）
- 队列续：ClickHouse@9004 → DB2@55000 → openGauss@15433 → Oracle@1521 → Kingbase/Dameng/GBase。
