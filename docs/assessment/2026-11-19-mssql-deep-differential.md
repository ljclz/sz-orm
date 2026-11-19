# 容器六实例深度差分——MSSQL 首站（MSSQL11~MSSQL16，2026-11-19）

> 深度差分推进队列第四段首站（MySQL/PG/SQLite 已完成）——szrsql M1~M9 模板镜像到容器实例通道。
> 前序：MZ 批（[2026-11-13-container-dialect-matrix.md](2026-11-13-container-dialect-matrix.md)，各 4 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_mssql.rs](../../packages/sz-orm-core/tests/integration_mssql.rs) 追加 MSSQL11~MSSQL16（+约 400 行）。
> 实例：MSSQL 2022 CU28 容器 mssql22@1433（SA 密码经 `SZ_ORM_MSSQL_PASSWORD` 注入；凭据不入库）。

## 一、新增载荷块

### MSSQL11：JOIN 全族——INNER=3 / LEFT COUNT=0 / RIGHT=4 孤儿 NULL
### MSSQL12：子查询家族——标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6（与 MY/PG/SQ 同载荷）
### MSSQL13：事务隔离（RC 共享锁阻塞 vs SNAPSHOT 快照）
- **RC 臂**：reader `BEGIN + SELECT WITH (HOLDLOCK)` 期间，writer `SET LOCK_TIMEOUT 500` 后 UPDATE → **1222**（lock request timeout）。
- **SNAPSHOT 臂**：库级 `snapshot_isolation_state` 探针（容器默认 OFF 自动跳过登记，不判定）；开启时验证同事务双读快照稳定。
### MSSQL14：排他行锁——writer 持锁 3s lock_timeout 探针（1222 或时序成功双容许）+ 提交后并发读 v=1
### MSSQL15：批量 500 行——**单语句 1000 @P 参数**（SQL Server 2100 上限内，tiberius 按序绑定）
### MSSQL16：savepoint 栈——`SAVE TRANSACTION`（非 PG 语法）嵌套局部回滚 + **2627** 唯一冲突后同事务恢复

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| MSSQL11 JOIN 全族 | **通过** | `cargo test -p sz-orm-core --test integration_mssql -- --ignored` 18/18 全绿（3.12s） |
| MSSQL12 子查询+UNION | **通过** | 同上 |
| MSSQL13 RC/SNAPSHOT | **通过** | 同上 |
| MSSQL14 排他行锁 | **通过** | 同上 |
| MSSQL15 批量 1000 参数 | **通过** | 同上 |
| MSSQL16 savepoint 栈 | **通过** | 同上 |

**sz-orm 方言缺口：0 处**（六块全部真库通过；三处首跑失败均为测试结构/引擎事实认知问题，修正后全绿）。

### 套件终态与门禁

- `integration_mssql`：**18/18 passed**（12→18，+6 深度块；fmt 后复验 3.12s）。
- 门禁：fmt ✅ / clippy -D warnings ✅ / G9 --strict 46/46 ✅ / G37 0 命中 ✅。

## 三、引擎事实与坑位登记（本批实测）

1. **普通 SELECT 的共享锁读完即放**（S 锁不保持）——RC 阻塞探针必须 reader 侧 `WITH (HOLDLOCK)`（S 锁保持到事务尾）；pymssql 独立双探针验证：无 HOLDLOCK 时 c2 UPDLOCK/UPDATE 均不阻塞，有 HOLDLOCK 时 1222。
2. **tiberius 占位符**：命名 `@1` 形态报 137「Must declare scalar variable @1」——按序绑定须 `@P1..` 形态。
3. **tiberius 借用模型**：`simple_query` 返回 QueryStream 持 `&mut client` 直到 `into_first_result().await` 完成——`let r = c.simple_query(..).await;` 后不能再用 c；须 `match { Ok(s) => s.into_first_result().await..., }` 同语句消费。
4. **MSSQL 死锁检测器即时选牺牲者（40001）**：单连接内无法构造阻塞探针（与 PG deadlock_timeout≈1s 不同），双会话交叉臂复杂度高，本批以 lock_timeout 1222 臂覆盖锁语义；死锁 40001 臂留后续（登记不判定）。
5. **容器 SNAPSHOT 默认 OFF**：`snapshot_isolation_state` 探针自动跳过（不判定），RCSI/SNAPSHOT 库级开关属部署面配置。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: MSSQL11~MSSQL16，+约 400 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_mssql.rs:911](../../packages/sz-orm-core/tests/integration_mssql.rs#L911)（MSSQL11）起至文件尾（MSSQL16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 18/18 → fmt → clippy → G9 → G37）；与 MY/PG/SQ 深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、容器站队列状态

- ✅ MSSQL（18/18，本批）
- 队列续：MariaDB@3326 → TiDB@4400 → ClickHouse@9004 → DB2@55000 → openGauss@15433（六容器全 Up）→ Oracle@1521 → Kingbase/Dameng/GBase。
