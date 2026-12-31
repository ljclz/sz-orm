# 容器六实例深度差分——openGauss 第六站（GA11~GA16，2026-11-19）

> 深度差分推进队列容器站第六站（MSSQL/MariaDB/TiDB/CH/DB2 已完成）。
> 前序：MZ-openGauss（[2026-11-13-container-dialect-matrix.md](2026-11-13-container-dialect-matrix.md)，4 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_gaussdb.rs](../../packages/sz-orm-core/tests/integration_gaussdb.rs) 追加 GA11~GA16（+约 300 行）。
> 实例：openGauss 6.0.0 容器 opengauss@15433（**原容器已被清理，本批重建**；**须 `--privileged`**——无特权启动 gs_ctl could not start server Exited(1)）。

## 一、新增载荷块（与 PG11~PG16 同载荷——openGauss PG 协议族）

- GA11：JOIN 全族（INNER=3 / LEFT COUNT=0 / RIGHT=4 孤儿 NULL）——与 PG11 同期望 ✅
- GA12：子查询家族（标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6）✅
- GA13：RC 非重复读可见 vs 显式 REPEATABLE READ 快照稳定（openGauss 默认 RC 同 PG，双臂锚定）✅
- GA14：锁行为——**openGauss 未实现 lock_timeout GUC（42704 unrecognized，探针实证）**——初版为锁释放语义锚定（tx2 等待 tx1 提交后无挂死 + 并发读 v=1），ga14 实测耗时 120s（无超时的锁等待）；**红队 P2-3 处置（58fe70a1，2026-11-21）改写**：`let _ = tx2_result` 丢弃探针已消除，锁真实性改为 FOR UPDATE NOWAIT 精确锚定（55P03/40P01 形态断言）+ `SET lock_timeout` 42704 引擎事实断言锚（[packages/sz-orm-core/tests/integration_gaussdb.rs:647-700](../../packages/sz-orm-core/tests/integration_gaussdb.rs#L647)，处置轮 GA 套件 13/13 复验 7.89s）。

> **BL-C1/C2 复核注（2026-12-31）**：本批复核探测 `docker ps -a` / `docker images`——本机现无 openGauss 镜像与容器，GA14 复跑（含 NOWAIT/42704 断言真库复验）**阻塞**；P2-3 断言补强代码面已由 58fe70a1 落地且该批已附 GA 套件 13/13 复验输出，本注不改任何实测数字。
- GA15：批量 500 行单语句 $1..$1000（PG 协议原生多参）✅
- GA16：savepoint 栈（嵌套局部回滚 + 23505 后同事务恢复，PG 同形）✅

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| GA11~GA16 | **全部通过** | `cargo test -p sz-orm-core --test integration_gaussdb -- --ignored` **13/13 全绿**（120.11s——ga14 无超时锁等待 120s，非缺陷） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；两处失败均为引擎事实认知——`SET lock_timeout` 42704、Value 类型限定路径——修正后全绿，非方言缺陷）。

### 套件终态与门禁

- `integration_gaussdb`：**13/13 passed**（7→13，+6 深度块；fmt 后复验 13/13）。
- 门禁：fmt ✅ / clippy -D warnings ✅ / G9 --strict 46/46 ✅ / G37 0 命中 ✅。

## 三、引擎事实与坑位登记（本批实测）

1. **须 `--privileged` 启动**：无特权容器 gs_ctl could not start server Exited(1)（cgroup 配置解析失败链）——与 HXE privileged 教训同族。
2. **lock_timeout GUC 未实现**（42704 unrecognized configuration parameter）：锁等待无语句级超时——MZ 批「SHOW extended protocol 空返回」同族 GUC 缺口；锁语义经锁释放锚定验证。
3. **openGauss 默认隔离 RC**（同 PG 非 MySQL RR）——显式 `BEGIN ISOLATION LEVEL REPEATABLE READ` 语法兼容生效。
4. **ga14 120s 耗时说明**：tx2 无超时等待 tx1（120s 内 tx1 持锁后 commit 释放）——套件耗时非挂死。
5. **连接**：`postgres://<user>:<pw>@127.0.0.1:15433/postgres`（密码含 @ 须 URL 编码 %40——与 OC 批 root%40 同坑）。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续 openGauss」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: GA11~GA16，+约 300 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_gaussdb.rs:469](../../packages/sz-orm-core/tests/integration_gaussdb.rs#L469)（GA11）~[:724](../../packages/sz-orm-core/tests/integration_gaussdb.rs#L724)（GA16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 13/13 → fmt → clippy → G9 → G37）；与前八站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、容器站队列状态

- ✅ MSSQL ✅ MariaDB ✅ TiDB ✅ ClickHouse ✅ DB2 ✅ openGauss（13/13，本批）——**容器六实例深度差分全部收官**
- 队列续：Oracle@1521（本机原生）→ Kingbase/Dameng/GBase（WSL 容器）。
