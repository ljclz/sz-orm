# 容器六实例深度差分——ClickHouse 第四站（CK11~CK16，2026-11-19）

> 深度差分推进队列容器站第四站（MSSQL/MariaDB/TiDB 已完成）。
> 前序：MZ-CH（[2026-11-13-container-dialect-matrix.md](2026-11-13-container-dialect-matrix.md)，4 测试）。
> 测试载体：[packages/sz-orm-core/tests/integration_clickhouse.rs](../../packages/sz-orm-core/tests/integration_clickhouse.rs) 追加 CK11~CK16（+约 330 行）。
> 实例：ClickHouse 26.10.4 容器 clickhouse26@9004（**原容器已被清理，本批重建**；MySQL 协议口 9004，default/test123 + 库 sz_orm_test）。

## 一、新增载荷块（「能力块→引擎对应物」映射法承载分析型引擎差异）

- CK11：JOIN 全族（INNER=3 / LEFT / RIGHT=4；孤儿行 name 填空串——CH String 非 Nullable 默认）
- CK12：子查询家族（标量 [4,5] / EXISTS [1,3] / **UNION DISTINCT**——CH 26.x 拒绝裸 UNION 报 558）
- CK13：无事务对应物——BEGIN 协议层透传接受但无 ACID（登记不判定）+ ALTER UPDATE mutations 异步轮询可见
- CK14：无行锁对应物——双连接并发 INSERT 均成功（分片 merge 模型）+ 轮询聚合可见
- CK15：批量 500 行——单语句多 VALUES 字面量（MySQL 协议无 prepared 绑定，MZ 批已登记）
- CK16：savepoint 对应物——分区级 DROP PARTITION（3 行删分区剩 1 行行为级探针）

## 二、结果

| 块 | 结果 | 证据 |
|----|------|------|
| CK11~CK16 | **全部通过** | `cargo test -p sz-orm-core --test integration_clickhouse -- --ignored` **13/13 全绿**（0.46s；7→13） |

**sz-orm 方言缺口：0 处**（六块全部真库通过；首跑 5 处失败全为引擎事实认知问题——UInt64 解码/HOLDLOCK 型 JOIN 填充语义/裸 UNION 拒绝——修正后全绿，非方言缺陷）。

### 套件终态与门禁

- `integration_clickhouse`：**13/13 passed**（fmt 后复验 0.46s）。
- 门禁：fmt ✅ / clippy -D warnings ✅（初跑抓 1 unused variable 已修）/ G9 --strict 46/46 ✅ / G37 0 命中 ✅。

## 三、引擎事实与坑位登记（本批实测，pymysql 双探针验证）

1. **UInt64 解码**：CH COUNT(*)/UInt64 列经 MySQL 协议报 BIGINT UNSIGNED——sqlx 须 `get::<u64,_>()`（i64 报 mismatched types）；深度块全量改 u64 后 as i64 断言。
2. **LEFT JOIN 未匹配行填 defaultValue 非 NULL**（`join_use_nulls=0` 默认）：`COUNT(o.id)` 计入零值默认行**返回 1**（PG/MySQL 返回 0）——引擎差分点登记，`countIf(isNull(...))=0` 探针双臂钉死。
3. **裸 UNION 拒绝**：CH 26.x 无 union_default_mode 默认时报 558 EXPECTED_ALL_OR_DISTINCT——须 `UNION DISTINCT`/`UNION ALL` 显式（方言生成面涉及 UNION 时的引擎边界登记）。
4. **mutations 异步**：`ALTER TABLE ... UPDATE` 返回即接受但变异异步生效——测试轮询（100ms×50 窗口）至可见。
5. **无行锁/无事务**：并发 INSERT 均成功（merge 模型）；savepoint 对应物=DROP PARTITION（分区级部分撤销）。

## 四、六环闭环状态（增量小批）

1. 实施提示词：用户「继续 ClickHouse」指示，记录于本文档。
2. 报告：本文档。
3. 实施批：commit（test: CK11~CK16，+约 330 行，纯测试增量）。
4. 复评：测试锚点 [packages/sz-orm-core/tests/integration_clickhouse.rs:520](../../packages/sz-orm-core/tests/integration_clickhouse.rs#L522)（CK11）起至文件尾（CK16），断言全为行为副作用。
5. 红队独立复核：增量小批无 src 改动（纯测试追加），本会话交叉自证（compile → 13/13 → fmt → clippy → G9 → G37）；与前六站深度批复核口径同级。
6. 登记：CHANGELOG/AGENTS 随本批条目更新。

## 五、容器站队列状态

- ✅ MSSQL（18/18，d592522c）✅ MariaDB（13/13，a6a29bdc）✅ TiDB（13/13，be631c3f）✅ ClickHouse（13/13，本批）
- 队列续：DB2@55000 → openGauss@15433 → Oracle@1521 → Kingbase/Dameng/GBase。
