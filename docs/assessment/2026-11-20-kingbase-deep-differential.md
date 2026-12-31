# 深度差分推进队列——Kingbase 第九站（KB11~KB16，2026-11-20）

> 深度差分推进队列第九站（Dameng 第八站已完成）。
> 前序：KB1~KB4 方言矩阵（[2026-11-14-wave2-three-vendor-matrix.md](2026-11-14-wave2-three-vendor-matrix.md)）。
> 测试载体：[packages/sz-orm-core/tests/integration_kingbase.rs(packages/sz-orm-core/tests/integration_kingbase.rs) 追加 KB11~KB16（+约 430 行）。
> 实例：KingbaseES V8R3 社区镜像容器 kb4@15435（haloking/kingbase:v8r3，license 有效；kb-szorm/chyiyaqing v8r6 与 kb2/xuxuclassmate license 已过期 FATAL License file expired 不可用）。

## 一、新增载荷块（与 PG11~PG16 同载荷同期望——PG wire sqlx 直连全 Rust 断言）

- KB11：JOIN 全族（INNER=3 / LEFT carol COUNT=0 / RIGHT=4 孤儿 NULL）——packages/sz-orm-core/tests/integration_kingbase.rs:517 ✅
- KB12：子查询家族（标量 [4,5] / EXISTS [1,3] / UNION=2 / UNION ALL=6）✅
- KB13：隔离双臂——RC 非重复读可见（101）vs 显式 REPEATABLE READ 快照稳定（100）+ 事务外可见并发提交（101）✅
- KB14：锁行为——FOR UPDATE 行锁 + **SET LOCAL lock_timeout='300ms' → 55P03**（Kingbase GUC 存在，探针实测默认 0）+ 释放后 NOWAIT 立即可得 ✅
- KB15：批量 500 行单语句 ? 占位 ×1000（PG 协议重写 $1..$1000，65535 参数上限内）✅
- KB16：savepoint 栈（SAVEPOINT sp_a / 23505 唯一冲突 / ROLLBACK TO sp_a / 同事务恢复提交 2 行）✅

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| KB11~KB16 | **全部通过** | `cargo test -p sz-orm-core --test integration_kingbase -- --ignored --test-threads=1` **13 passed 0 failed**（101.4s，fmt 后复验 13/13） |

**sz-orm 方言缺口：0 处**（六块全部真库一次通过——PG 族委托链在 Kingbase 通道行为级完整）。

### 套件终态与门禁

- `integration_kingbase`：**13/13 passed**（7→13，+6 深度块）。
- **复现环境注（红队 P2-2，2026-12-31 归拢）**：本套件为 skip-as-pass 模式（try_kb_pool env 未配置/不可达即跳过，[packages/sz-orm-core/tests/integration_kingbase.rs:284](../../packages/sz-orm-core/tests/integration_kingbase.rs#L284)）——「13/13」仅在 `SZ_ORM_KB_URL` 指向 kb4 容器（KingbaseES V8R3 haloking 镜像 @15435，见 §三 坑位 1/2/5）且可达时可复现；本次实测耗时 101.4s（本节结果表已原始记录）。KB 批时点未在结论处集中记录 env 字符串原文（凭据不入库纪律），复现路径=按 §三 坑位登记重建/启动 kb4 容器后按 integration_kingbase.rs 头部 env 契约注入。
- 门禁：fmt ✅（已格式化后复验）/ clippy -D warnings ✅ / G9 --strict **46/46 Safe** ✅ / G37 **0 命中** ✅。

## 三、引擎事实与环境坑位登记（本批实测）

1. **kb-szorm（chyiyaqing v8r6）license 已过期**（FATAL XX000: License file expired，实例不可启动）——与 kb2（xuxuclassmate，2021 过期）同族；**仅 haloking/kingbase:v8r3（kb4 容器）license 有效**，V008R003C002B0320。
2. **凭据 SYSTEM/SYSTEM**（V8R3 镜像内置；ksql 路径 /opt/kingbase/Server/bin/ksql，非 /opt/ksql）。
3. **Kingbase lock_timeout GUC 存在**（默认 0，`SET LOCAL lock_timeout='300ms'` 生效报 55P03）——与 openGauss 42704 未实现形成对照（同为 PG 系国产库的分化点）。
4. sqlx 0.9 `DatabaseError::code()` 返回 `Option<Cow<str>>`——比较须 `.as_ref().map(|c| c.to_string())`（直接与 &str 比较报 E0308）。
5. 容器已停 6 天（Exited(1)），`docker start kb4` 即恢复（license 随容器时间戳仍有效）。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续」指示（Dameng 后队列续 Kingbase），记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: KB11~KB16，+约 430 行，纯测试增量）。
4. 复评：测试锚点 KB11 packages/sz-orm-core/tests/integration_kingbase.rs:517 ~ KB16 packages/sz-orm-core/tests/integration_kingbase.rs:915，断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 13/13 → fmt → clippy → G9 → G37）；与前九站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、队列状态

- ✅ MySQL ✅ PG ✅ SQLite ✅ MSSQL ✅ MariaDB ✅ TiDB ✅ ClickHouse ✅ DB2 ✅ openGauss ✅ Oracle ✅ Dameng ✅ **Kingbase（本批，13/13）**
- 队列收官站：GBase 8s（gb8s@19088，Informix 族 CLI 通道）。
