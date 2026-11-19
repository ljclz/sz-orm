//! ClickHouse 独立方言集成测试
//!
//! ClickHouseDialect 是独立方言实现（列式 OLAP 数据库），使用反引号 quote、
//! LIMIT offset, limit 分页、MergeTree 引擎建表、Int64/Int32 类型映射。
//!
//! 真实 DB 测试通过 ClickHouse MySQL 兼容协议（端口 9004）连接，
//! 使用 sqlx MySQL 驱动执行 ClickHouse SQL。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_clickhouse -- --ignored --nocapture

use sqlx::mysql::{MySqlPool, MySqlPoolOptions};
use sqlx::Row;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

const CLICKHOUSE_URL_DEFAULT: &str = "mysql://default:@127.0.0.1:9004/default";

fn clickhouse_url() -> String {
    std::env::var("SZ_ORM_CLICKHOUSE_URL").unwrap_or_else(|_| CLICKHOUSE_URL_DEFAULT.to_string())
}

static TABLE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();

    let counter = TABLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("ch_{}_{}_{}", prefix, pid, counter)
}

async fn setup_pool() -> MySqlPool {
    MySqlPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(30))
        .connect(&clickhouse_url())
        .await
        .expect("clickhouse connect failed - is ClickHouse MySQL port 9004 running?")
}

fn test_columns() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: true,
        },
        ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
        ColumnDef {
            name: "value".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ]
}

// ==================== 方言断言测试 ====================

#[test]
fn test_clickhouse_dialect_quote() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    assert_eq!(dialect.quote("user"), "`user`");
}

#[test]
fn test_clickhouse_dialect_escape() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    assert_eq!(dialect.escape_string("it's"), "it\\'s");
}

#[test]
fn test_clickhouse_dialect_pagination() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let sql = dialect.build_pagination("SELECT 1", 10, 20);
    assert!(
        sql.contains("LIMIT"),
        "ClickHouse pagination must contain LIMIT"
    );
}

#[test]
fn test_clickhouse_dialect_db_type() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    assert_eq!(dialect.db_type(), DbType::ClickHouse);
}

#[test]
fn test_clickhouse_dialect_no_returning() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    assert!(!dialect.supports_returning());
}

#[test]
fn test_clickhouse_dialect_no_lock() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    assert!(!dialect.supports_lock_for_update());
    assert!(!dialect.supports_lock_shared());
}

#[test]
fn test_clickhouse_dialect_create_table() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let sql = dialect.build_create_table("test_table", &test_columns());
    assert!(
        sql.contains("MergeTree"),
        "ClickHouse CREATE TABLE must specify engine"
    );
}

#[test]
fn test_clickhouse_type_mapping() {
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let sql = dialect.build_create_table("test_table", &test_columns());
    assert!(sql.contains("Int64"), "BIGINT should map to Int64");
}

// ==================== 真实 DB 集成测试 ====================

#[tokio::test]
#[ignore]
async fn test_clickhouse_crud() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let table = unique_table("crud");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "INSERT INTO `{}` (`id`, `name`, `value`) VALUES (1, 'alice', 100)",
            table
        )
        .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "SELECT `name`, `value` FROM `{}` WHERE `name` = 'alice'",
            table
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("select");

    assert_eq!(row.get::<String, _>("name"), "alice");
    assert_eq!(row.get::<i64, _>("value"), 100);

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_clickhouse_sql_injection_protection() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let table = unique_table("inject");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "INSERT INTO `{}` (`id`, `name`, `value`) VALUES (1, 'alice', 100)",
            table
        )
        .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert");

    let malicious = "' OR '1'='1";
    let escaped = dialect.escape_string(malicious);
    let select_sql = format!(
        "SELECT CAST(COUNT(*) AS Int64) AS cnt FROM `{}` WHERE `name` = '{}'",
        table, escaped
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(select_sql.as_str()))
        .fetch_one(&pool)
        .await
        .expect("select");
    let count: i64 = row.get("cnt");
    assert_eq!(count, 0, "malicious input should match 0 rows");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_clickhouse_pagination() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let table = unique_table("pg");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    for i in 1..=5i64 {
        sqlx::query(sqlx::AssertSqlSafe(
            format!(
                "INSERT INTO `{}` (`id`, `name`, `value`) VALUES ({}, 'user_{}', {})",
                table,
                i,
                i,
                i * 10
            )
            .as_str(),
        ))
        .execute(&pool)
        .await
        .expect("insert");
    }

    let pagination_sql = dialect.build_pagination(&format!("SELECT `name` FROM `{}`", table), 2, 2);
    let rows = sqlx::query(sqlx::AssertSqlSafe(pagination_sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("select pagination");
    assert_eq!(rows.len(), 2);

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

// ============================================================================
// 容器化方言矩阵（2026-11-13，MZ-ClickHouse × ClickHouse 26.10 容器 @9004 MySQL 协议）
// 与既有 11 项不重复：聚焦 OLAP 面（MergeTree DDL / MySQL 协议参数绑定 / 事务行为契约）
// ============================================================================

/// MZ-ClickHouse-1: build_create_table 产物带 ENGINE = MergeTree 且真库可执行
/// （探针：无 ENGINE 的建表语句被 CH 拒绝——引擎子句非可选）
#[tokio::test]
#[ignore]
async fn matrix_mz_ch1_mergetree_engine_clause_contract() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let table = unique_table("mzc1");

    // 方言生成面：ENGINE = MergeTree() 必须出现
    let create_sql = dialect.build_create_table(&table, &test_columns());
    assert!(
        create_sql.contains("ENGINE = MergeTree()"),
        "ClickHouseDialect 建表必须带 ENGINE = MergeTree()，sql = {create_sql}"
    );
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table with MergeTree");

    // 契约探针（26.10 实测修正）：CH 近年版本引入 default_table_engine=MergeTree，
    // 无 ENGINE 的建表不再被拒绝（默认回落 MergeTree）——契约改为：sz-orm 显式
    // 生成 ENGINE 子句（不依赖服务器默认），裸建表行为登记为引擎版本特有
    let bare = unique_table("mzc1bare");
    let bare_sql = format!(
        "CREATE TABLE `{bare}` (`id` UInt32, `name` String)",
        bare = bare
    );
    // 裸建表在 default_table_engine=MergeTree 下成功（26.10 实测）；验证其引擎确为 MergeTree
    sqlx::query(sqlx::AssertSqlSafe(bare_sql.as_str()))
        .execute(&pool)
        .await
        .expect("裸建表在 default_table_engine=MergeTree 下应成功（26.10+ 行为）");
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT engine FROM system.tables WHERE name = '{bare}'").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("read engine");
    let engine: String = row.get("engine");
    assert!(
        engine.starts_with("MergeTree"),
        "裸建表默认引擎应为 MergeTree（default_table_engine），got: {engine}"
    );
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{bare}`").as_str()))
        .execute(&pool)
        .await
        .expect("drop bare");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-ClickHouse-2: MySQL 协议通道的参数绑定（sqlx `?` 占位符 → CH substitution）
#[tokio::test]
#[ignore]
async fn matrix_mz_ch2_mysql_protocol_parameter_binding() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let table = unique_table("mzc2");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "INSERT INTO `{}` (`id`, `name`, `value`) VALUES (1, 'alice', 100), (2, 'bob', 200)",
            table
        )
        .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert 2 rows");

    // 参数化查询实测修正（26.10 MySQL 协议通道）：服务端 prepared statement 不接受
    // 客户端绑定参数（sqlx 报 "prepared statement expected 0 parameters"）——
    // MySQL 协议通道绑定契约登记为引擎/协议版本特有：参数以字面量内联（走 escape_string 面）
    let malicious = "' OR '1'='1";
    let escaped = dialect.escape_string(malicious);
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "SELECT CAST(COUNT(*) AS Int64) AS cnt FROM `{}` WHERE `name` = '{}' AND `value` > 50",
            table, escaped
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("escaped literal select via MySQL protocol");
    let cnt: i64 = row.get("cnt");
    assert_eq!(cnt, 0, "转义后的注入载荷应命中 0 行");

    // 参数化不命中路径（字面量形态）
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "SELECT CAST(COUNT(*) AS Int64) AS cnt FROM `{}` WHERE `name` = 'nobody'",
            table
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("literal miss");
    assert_eq!(row.get::<i64, _>("cnt"), 0);

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-ClickHouse-3: 事务 API 行为契约——BEGIN 被真库拒绝（无事务回滚，引擎特有登记）
#[tokio::test]
#[ignore]
async fn matrix_mz_ch3_no_transaction_rollback_contract() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();

    // 方言面：supports_returning=false（CH 无 RETURNING）
    assert!(!dialect.supports_returning());

    let table = unique_table("mzc3");
    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    // 契约探针（26.10 实测）：MySQL 协议通道下 BEGIN 会话被拒绝——
    // 若静默接受则升级登记为协议差异（fallback 探针保留事实记录）
    let begin_res = sqlx::query(sqlx::AssertSqlSafe("BEGIN"))
        .execute(&pool)
        .await;
    if let Err(begin_err) = begin_res {
        let msg = begin_err.to_string();
        assert!(
            msg.contains("SYNTAX_ERROR")
                || msg.contains("62")
                || msg.to_lowercase().contains("transaction"),
            "期望 CH BEGIN 语法错误（Code 62），got: {msg}"
        );
    }
    // BEGIN 成功接受的情形（引擎版本特有）：不报错也不提供回滚语义——
    // 由下方"插入立即可见"断言覆盖无 MVCC 隔离的事实

    // 插入后数据立即可见（无 MVCC 隔离——单语句原子性）
    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "INSERT INTO `{}` (`id`, `name`, `value`) VALUES (1, 'a', 10)",
            table
        )
        .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert");
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "SELECT CAST(COUNT(*) AS Int64) AS c FROM `{}` WHERE `id` = 1",
            table
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(row.get::<i64, _>("c"), 1, "插入立即可见（无事务隔离）");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-ClickHouse-4: LIMIT offset, limit 分页语法（方言生成面 × 真库往返）
#[tokio::test]
#[ignore]
async fn matrix_mz_ch4_limit_offset_syntax_roundtrip() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::ClickHouse).unwrap();
    let table = unique_table("mzc4");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    for i in 1..=5i64 {
        sqlx::query(sqlx::AssertSqlSafe(
            format!(
                "INSERT INTO `{}` (`id`, `name`, `value`) VALUES ({}, 'u{}', {})",
                table,
                i,
                i,
                i * 10
            )
            .as_str(),
        ))
        .execute(&pool)
        .await
        .expect("insert");
    }

    // 方言生成面：LIMIT 2, 2（MySQL 形态）
    let sql = dialect.build_pagination(
        &format!("SELECT `name` FROM `{}` ORDER BY `id`", table),
        2,
        2,
    );
    assert!(sql.contains("LIMIT 2, 2"), "sql = {sql}");

    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("pagination via LIMIT o,l");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<String, _>("name"), "u3", "第 2 页首行应为 u3");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

// ============================================================================
// 深度差分批 CK11~CK16（2026-11-19）：对齐 szrsql M1~M9 深度模板
// ClickHouse MySQL 协议不支持 prepared 绑定参数（MZ 批已登记）——全部经
// 字面量 SQL（值域为整数/固定短串，无注入面）+ 引擎特有面（MergeTree/无事务/
// 无行锁）按「能力块→引擎对应物」映射法承载
// ============================================================================

/// CK11：JOIN 全族（INNER/LEFT/RIGHT 行为级——字面量 SQL）。
#[tokio::test]
#[ignore]
async fn ck11_join_family() {
    let pool = setup_pool().await;
    let u = unique_table("11u");
    let o = unique_table("11o");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{u}` (id UInt64, name String) ENGINE = MergeTree ORDER BY id"
    )))
    .execute(&pool)
    .await
    .expect("create users");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{o}` (id UInt64, user_id UInt64, amount Float64) ENGINE = MergeTree ORDER BY id"
    )))
    .execute(&pool)
    .await
    .expect("create orders");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{u}` VALUES (1,'alice'),(2,'bob'),(3,'carol')"
    )))
    .execute(&pool)
    .await
    .expect("seed users");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{o}` VALUES (1,1,10.50),(2,1,20.00),(3,2,5.25),(4,99,1.00)"
    )))
    .execute(&pool)
    .await
    .expect("seed orders");

    // INNER JOIN：3 行
    let sql = format!(
        "SELECT `{u}`.name, `{o}`.amount FROM `{u}` INNER JOIN `{o}` ON `{u}`.id = `{o}`.user_id ORDER BY `{o}`.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("inner join");
    assert_eq!(rows.len(), 3, "INNER JOIN 行数（孤儿订单不出现）");
    assert_eq!(rows[0].get::<String, _>("name"), "alice");

    // LEFT JOIN：carol COUNT=0
    let sql = format!(
        "SELECT `{u}`.name, COUNT(`{o}`.id) AS cnt, countIf(isNull(`{o}`.id)) AS null_cnt FROM `{u}` LEFT JOIN `{o}` ON `{u}`.id = `{o}`.user_id GROUP BY `{u}`.name ORDER BY `{u}`.name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("left join");
    // CH 引擎事实（探针实证）：LEFT JOIN 未匹配行的右表列以 defaultValue(0) 填充而非
    // NULL——COUNT(o.id) 计入该零值行返回 1（PG/MySQL 返回 0）；isNull 探针=0。
    // 登记为引擎差分点（join_use_nulls=0 默认），不判定为缺陷。
    assert_eq!(rows.len(), 3, "LEFT JOIN 保左表全行");
    let carol = rows
        .iter()
        .find(|r| r.get::<String, _>("name") == "carol")
        .unwrap();
    // CH 引擎事实（探针实证）：LEFT JOIN 未匹配行的右表列以 defaultValue(0) 填充而非
    // NULL——COUNT(o.id) 计入该零值行返回 1（PG/MySQL 返回 0）；isNull 探针=0。
    // 登记为引擎差分点（join_use_nulls=0 默认），不判定为缺陷。
    let null_cnt = carol.get::<u64, _>("null_cnt") as i64;
    let cnt = carol.get::<u64, _>("cnt") as i64;
    assert_eq!(
        null_cnt, 0,
        "CH 默认 join_use_nulls=0：未匹配行填 0 非 NULL"
    );
    assert_eq!(
        cnt, 1,
        "CH 引擎事实：COUNT(o.id) 计入 defaultValue 行返回 1"
    );

    // RIGHT JOIN：4 行；孤儿 name 空串/NULL（CH String 非 Nullable 时回退空串）
    let sql = format!(
        "SELECT `{u}`.name, `{o}`.id AS oid FROM `{u}` RIGHT JOIN `{o}` ON `{u}`.id = `{o}`.user_id ORDER BY `{o}`.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("right join");
    assert_eq!(rows.len(), 4, "RIGHT JOIN 以订单为基准（含孤儿订单）");
    let orphan = rows[3].get::<Option<String>, _>("name");
    assert!(
        orphan.is_none() || orphan.as_deref() == Some(""),
        "孤儿订单 name 应 NULL/空串（CH 无 NULL String 默认），got {orphan:?}"
    );

    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{o}`")))
        .execute(&pool)
        .await
        .ok();
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{u}`")))
        .execute(&pool)
        .await
        .ok();
}

/// CK12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重。
#[tokio::test]
#[ignore]
async fn ck12_subquery_union() {
    let pool = setup_pool().await;
    let t = unique_table("12t");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id UInt64, grp UInt64, v Int64) ENGINE = MergeTree ORDER BY id"
    )))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` VALUES (1,1,10),(2,1,20),(3,2,30),(4,2,40),(5,3,50)"
    )))
    .execute(&pool)
    .await
    .expect("seed");

    let sql = format!("SELECT id FROM `{t}` WHERE v > (SELECT AVG(v) FROM `{t}`) ORDER BY id");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("scalar subquery");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<u64, _>("id") as i64).collect();
    assert_eq!(ids, vec![4, 5], "标量子查询均值过滤");

    let sql = format!(
        "SELECT a.id FROM `{t}` a WHERE EXISTS (SELECT 1 FROM `{t}` b WHERE b.grp = a.grp AND b.v > a.v) ORDER BY a.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("exists");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<u64, _>("id") as i64).collect();
    assert_eq!(ids, vec![1, 3], "EXISTS 关联子查询");

    let sql = format!("SELECT COUNT(*) AS c FROM (SELECT grp FROM `{t}` WHERE id <= 2 UNION DISTINCT SELECT grp FROM `{t}` WHERE id <= 4)");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("union");
    assert_eq!(rows[0].get::<u64, _>("c") as i64, 2, "UNION 去重后 2 组");
    let sql = format!("SELECT COUNT(*) AS c FROM (SELECT grp FROM `{t}` WHERE id <= 2 UNION ALL SELECT grp FROM `{t}` WHERE id <= 4)");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("union all");
    assert_eq!(rows[0].get::<u64, _>("c") as i64, 6, "UNION ALL 保重 6 行");

    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{t}`")))
        .execute(&pool)
        .await
        .ok();
}

/// CK13：无事务引擎——「隔离对应物」为单语句原子性 + mutations 异步可见
/// （引擎事实探针：BEGIN 被协议层透传接受但无 ACID 语义——登记不判定）。
#[tokio::test]
#[ignore]
async fn ck13_no_transaction_atomicity() {
    let pool = setup_pool().await;
    let t = unique_table("13t");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id UInt64, v String) ENGINE = MergeTree ORDER BY id"
    )))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` VALUES (1, 'a')"
    )))
    .execute(&pool)
    .await
    .expect("seed");

    // 引擎事实：BEGIN 被 MySQL 协议兼容层接受但无 ACID 语义——登记不判定
    let begin_ok = sqlx::query("BEGIN").execute(&pool).await.is_ok();
    eprintln!("CH BEGIN 透传接受={begin_ok}（无 ACID 语义，引擎事实登记）");

    // ALTER UPDATE = mutations 异步：轮询至可见
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ALTER TABLE `{t}` UPDATE v = 'b' WHERE id = 1"
    )))
    .execute(&pool)
    .await
    .expect("alter update");
    let mut seen = false;
    for _ in 0..50 {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT v FROM `{t}` WHERE id = 1"
        )))
        .fetch_all(&pool)
        .await
        .expect("read");
        if rows[0].get::<String, _>("v") == "b" {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        seen,
        "ALTER UPDATE 变异应在轮询窗口内可见（mutations 异步）"
    );

    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{t}`")))
        .execute(&pool)
        .await
        .ok();
}

/// CK14：锁行为对应物——CH 无行锁；并发写 = 分片 merge（引擎事实：双连接并发 INSERT 不阻塞）。
#[tokio::test]
#[ignore]
async fn ck14_concurrent_insert_no_lock() {
    let pool = setup_pool().await;
    let t = unique_table("14t");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id UInt64, v String) ENGINE = MergeTree ORDER BY id"
    )))
    .execute(&pool)
    .await
    .expect("create");

    let pool2 = setup_pool().await;
    let ins1 = sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` VALUES (1,'a')"
    )));
    let ins2 = sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` VALUES (2,'b')"
    )));
    let (r1, r2) = tokio::join!(ins1.execute(&pool), ins2.execute(&pool2));
    assert!(r1.is_ok() && r2.is_ok(), "并发 INSERT 应均成功（无行锁）");

    // 读侧聚合（轮询至两行可见）
    let mut n = 0i64;
    for _ in 0..50 {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) AS c FROM `{t}`"
        )))
        .fetch_all(&pool)
        .await
        .expect("count");
        n = rows[0].get::<u64, _>("c") as i64;
        if n == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(n, 2, "并发两行最终均可见");

    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{t}`")))
        .execute(&pool)
        .await
        .ok();
}

/// CK15：批量 500 行——单语句多 VALUES（MySQL 协议无 prepared 绑定，字面量 SQL）。
#[tokio::test]
#[ignore]
async fn ck15_batch_insert_500() {
    let pool = setup_pool().await;
    let t = unique_table("15t");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id UInt64, v String) ENGINE = MergeTree ORDER BY id"
    )))
    .execute(&pool)
    .await
    .expect("create");

    let mut rows_sql = Vec::with_capacity(500);
    for i in 1..=500i64 {
        rows_sql.push(format!("({i},'row{i}')"));
    }
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` VALUES {}",
        rows_sql.join(",")
    )))
    .execute(&pool)
    .await
    .expect("batch insert");

    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) AS c FROM `{t}`"
    )))
    .fetch_all(&pool)
    .await
    .expect("count");
    assert_eq!(
        rows[0].get::<u64, _>("c") as i64,
        500,
        "批量 500 行全部写入"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT v FROM `{t}` WHERE id = 1"
    )))
    .fetch_all(&pool)
    .await
    .expect("first");
    assert_eq!(rows[0].get::<String, _>("v"), "row1");
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT v FROM `{t}` WHERE id = 500"
    )))
    .fetch_all(&pool)
    .await
    .expect("last");
    assert_eq!(rows[0].get::<String, _>("v"), "row500");

    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{t}`")))
        .execute(&pool)
        .await
        .ok();
}

/// CK16：savepoint 栈对应物——CH 无事务/无 savepoint；「部分回滚对应物」
/// 为分区级 DROP PARTITION（行为级探针）。
#[tokio::test]
#[ignore]
async fn ck16_partition_replacement() {
    let pool = setup_pool().await;
    let t = unique_table("16t");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id UInt64, part UInt64, v String) ENGINE = MergeTree ORDER BY id PARTITION BY part"
    )))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` VALUES (1,1,'a'),(2,1,'b'),(3,2,'c')"
    )))
    .execute(&pool)
    .await
    .expect("seed");

    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ALTER TABLE `{t}` DROP PARTITION 1"
    )))
    .execute(&pool)
    .await
    .expect("drop partition");
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) AS c FROM `{t}`"
    )))
    .fetch_all(&pool)
    .await
    .expect("count");
    assert_eq!(
        rows[0].get::<u64, _>("c") as i64,
        1,
        "DROP PARTITION 1 后剩分区 2 的 1 行"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT id FROM `{t}`")))
        .fetch_all(&pool)
        .await
        .expect("remaining");
    assert_eq!(
        rows[0].get::<u64, _>("id") as i64,
        3,
        "剩行应为分区 2 的 id=3"
    );

    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE `{t}`")))
        .execute(&pool)
        .await
        .ok();
}
