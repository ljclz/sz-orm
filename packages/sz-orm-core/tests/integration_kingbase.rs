//! Kingbase 兼容方言集成测试
//!
//! KingbaseDialect 通过 delegate_dialect_to! 委派 PostgreSqlDialect，
//! 生成的 SQL 与 PostgreSqlDialect 一致。用 PostgreSQL 18 验证兼容性。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_kingbase -- --ignored --nocapture

use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

const PG_URL_DEFAULT: &str = "postgres://postgres:test123@127.0.0.1:5432/sz_orm_test";

fn pg_url() -> String {
    std::env::var("SZ_ORM_PG_URL").unwrap_or_else(|_| PG_URL_DEFAULT.to_string())
}

static TABLE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = TABLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}_{}_{}_{}", prefix, pid, nanos % 1_000_000, counter)
}

async fn setup_pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(30))
        .connect(&pg_url())
        .await
        .expect("pg connect failed - is PostgreSQL running?")
}

fn test_columns() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGSERIAL".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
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
fn test_kingbase_dialect_quote() {
    let kingbase = get_dialect(DbType::Kingbase).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    assert_eq!(kingbase.quote("user"), pg.quote("user"));
    assert_eq!(kingbase.quote("user"), "\"user\"");
}

#[test]
fn test_kingbase_dialect_escape() {
    let kingbase = get_dialect(DbType::Kingbase).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    assert_eq!(kingbase.escape_string("it's"), pg.escape_string("it's"));
}

#[test]
fn test_kingbase_dialect_pagination() {
    let kingbase = get_dialect(DbType::Kingbase).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    assert_eq!(
        kingbase.build_pagination("SELECT 1", 10, 20),
        pg.build_pagination("SELECT 1", 10, 20)
    );
}

#[test]
fn test_kingbase_dialect_db_type() {
    let dialect = get_dialect(DbType::Kingbase).unwrap();
    assert_eq!(dialect.db_type(), DbType::Kingbase);
}

#[test]
fn test_kingbase_dialect_create_table() {
    let kingbase = get_dialect(DbType::Kingbase).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    let sql_kingbase = kingbase.build_create_table("test_table", &test_columns());
    let sql_pg = pg.build_create_table("test_table", &test_columns());
    assert_eq!(sql_kingbase, sql_pg);
}

// ==================== 真实 DB 集成测试 ====================

#[tokio::test]
#[ignore]
async fn test_kingbase_crud_on_pg() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::Kingbase).unwrap();
    let table = unique_table("kingbase");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "INSERT INTO \"{}\" (\"name\", \"value\") VALUES ($1, $2)",
            table
        )
        .as_str(),
    ))
    .bind("alice")
    .bind(100i64)
    .execute(&pool)
    .await
    .expect("insert");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "SELECT \"name\", \"value\" FROM \"{}\" WHERE \"name\" = $1",
            table
        )
        .as_str(),
    ))
    .bind("alice")
    .fetch_one(&pool)
    .await
    .expect("select");

    assert_eq!(row.get::<String, _>("name"), "alice");
    assert_eq!(row.get::<i64, _>("value"), 100);

    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "UPDATE \"{}\" SET \"value\" = $1 WHERE \"name\" = $2",
            table
        )
        .as_str(),
    ))
    .bind(200i64)
    .bind("alice")
    .execute(&pool)
    .await
    .expect("update");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DELETE FROM \"{}\" WHERE \"name\" = $1", table).as_str(),
    ))
    .bind("alice")
    .execute(&pool)
    .await
    .expect("delete");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_kingbase_pagination_on_pg() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::Kingbase).unwrap();
    let table = unique_table("kingbase_pg");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    for i in 0..5i64 {
        sqlx::query(sqlx::AssertSqlSafe(
            format!(
                "INSERT INTO \"{}\" (\"name\", \"value\") VALUES ($1, $2)",
                table
            )
            .as_str(),
        ))
        .bind(format!("user_{}", i))
        .bind(i)
        .execute(&pool)
        .await
        .expect("insert");
    }

    let pagination_sql =
        dialect.build_pagination(&format!("SELECT \"name\" FROM \"{}\"", table), 2, 2);
    let rows = sqlx::query(sqlx::AssertSqlSafe(pagination_sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("select pagination");
    assert_eq!(rows.len(), 2);

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_kingbase_sql_injection_protection() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::Kingbase).unwrap();
    let table = unique_table("kingbase_inj");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "INSERT INTO \"{}\" (\"name\", \"value\") VALUES ($1, $2)",
            table
        )
        .as_str(),
    ))
    .bind("alice")
    .bind(1i64)
    .execute(&pool)
    .await
    .expect("insert");

    let malicious = "' OR '1'='1";
    let rows = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT * FROM \"{}\" WHERE \"name\" = $1", table).as_str(),
    ))
    .bind(malicious)
    .fetch_all(&pool)
    .await
    .expect("select");
    assert_eq!(rows.len(), 0, "SQL injection should return 0 rows");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

// ============================================================================
// Kingbase 方言矩阵（2026-11-14，KB1~KB4 × 社区镜像 KingbaseES，本批载荷容器 kb4@15435
// ——15434 为 license 已过期的 kb2 容器；经 SZ_ORM_KB_URL 注入连接，勿依赖固定端口）
// 与既有 8 项不重复：KB2/KB3 覆盖 OC 批 delegate 宏转发修复（dialect.rs:2147-2172）
// 在 Kingbase 通道的行为——既有 8 项用 PostgreSQL 18 直测，未覆盖委托方言链。
// 环境变量：SZ_ORM_KB_URL（独立变量，避免与宿主 PG 18 的 SZ_ORM_PG_URL 混淆）
// ============================================================================

use sz_orm_core::dialect::ForeignKeyDef;

/// Kingbase 专用 URL（SZ_ORM_KB_URL；未配置自动跳过）
async fn try_kb_pool() -> Option<PgPool> {
    let url = std::env::var("SZ_ORM_KB_URL").unwrap_or_default();
    if url.is_empty() {
        return None;
    }
    let res = PgPoolOptions::new()
        .max_connections(3)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&url)
        .await;
    res.ok()
}

/// KB1：引擎身份——version() 含 Kingbase + 方言委托链身份（quote 双引号）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行（SZ_ORM_KB_URL 注入）"]
async fn matrix_kb1_engine_identity() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: SZ_ORM_KB_URL 未配置或不可达");
        return;
    };
    let ver: String = sqlx::query_scalar("SELECT version()")
        .fetch_one(&pool)
        .await
        .expect("version()");
    assert!(ver.contains("Kingbase"), "真库应为 KingbaseES: {ver}");
    let d = get_dialect(DbType::Kingbase).unwrap();
    assert_eq!(d.db_type(), DbType::Kingbase);
    // 委托链：KingbaseDialect→PostgreSqlDialect（quote 双引号）
    assert_eq!(d.quote("user"), "\"user\"");
}

/// KB2：upsert 委托链（OC 批修复的 KB 通道）——ON CONFLICT..EXCLUDED 行为级
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb2_delegate_upsert_forwarded() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let d = get_dialect(DbType::Kingbase).unwrap();
    let table = unique_table("kb2");
    let clause = d
        .build_upsert_on_conflict(&["id"], &["v"], &["id".to_string(), "v".to_string()])
        .expect("委托修复后 Kingbase 支持 upsert 渲染");
    assert!(
        clause.contains("ON CONFLICT") && clause.contains("EXCLUDED"),
        "PG 形态渲染: {clause}"
    );
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{table}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{table}\" (id INT PRIMARY KEY, v INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{table}\" (id, v) VALUES (1, 10) {clause}").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("upsert insert");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{table}\" (id, v) VALUES (1, 99) {clause}").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("upsert update");
    let v: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{table}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("read back");
    assert_eq!(v, 99, "EXCLUDED 冲突更新生效");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{table}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
}

/// KB3：FK 动作委托链（OC 批修复的 KB 通道）——ON DELETE CASCADE 行为级
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb3_delegate_fk_forwarded() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let d = get_dialect(DbType::Kingbase).unwrap();
    let parent = unique_table("kb3_p");
    let child = unique_table("kb3_c");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{child}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{parent}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{parent}\" (id INT PRIMARY KEY)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("parent");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{child}\" (id INT PRIMARY KEY, pid INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("child");
    let fk = ForeignKeyDef {
        columns: vec!["pid".to_string()],
        reference_table: parent.clone(),
        reference_columns: vec!["id".to_string()],
        on_delete: Some("CASCADE".to_string()),
        on_update: None,
    };
    let ddl = d.build_add_foreign_key(&child, &fk).expect("FK DDL");
    assert!(
        ddl.contains("\"pid\"") && ddl.contains("CASCADE"),
        "形态: {ddl}"
    );
    sqlx::query(sqlx::AssertSqlSafe(ddl.as_str()))
        .execute(&pool)
        .await
        .expect("ADD CONSTRAINT FK 接受");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{parent}\" (id) VALUES (1)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("parent row");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{child}\" (id, pid) VALUES (10, 1)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("child row");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DELETE FROM \"{parent}\" WHERE id = 1").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("delete parent");
    let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*)::BIGINT FROM \"{child}\" WHERE pid = 1").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(n, 0, "CASCADE 级联生效");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{child}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{parent}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
}

/// KB4：类型面——NUMERIC 38 位大数往返（PG 族 NUMERIC 通道，对照 PG 批 R2 结论）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb4_numeric_and_types() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let table = unique_table("kb4");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{table}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{table}\" (id INT PRIMARY KEY, dec_col NUMERIC(38,6))").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{table}\" VALUES (1, 99999999999999999999.123456)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert big numeric");
    let s: String = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT CAST(dec_col AS TEXT) FROM \"{table}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("read");
    assert!(
        s.starts_with("99999999999999999999.123456"),
        "NUMERIC(38,6) 大数无损: {s}"
    );
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{table}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
}

// ============================================================================
// Kingbase 深度差分补深批 KB11~KB16（2026-11-20，队列第九站）
// 与 PG11~PG16 同载荷同期望（KingbaseDialect→PG 委托族，PG wire sqlx 直连）。
// 底层语义探针（ksql 2026-11-20 实测）先验证引擎行为，再落数据库断言：
// lock_timeout GUC 存在（默认 0）、默认 RC——PG 语义族完整。
// ============================================================================

/// KB11：JOIN 全族（INNER=3 / LEFT COUNT C=0 / RIGHT=4 孤儿 NULL）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行（SZ_ORM_KB_URL 注入）"]
async fn matrix_kb11_join_family() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let u = unique_table("kb11u");
    let o = unique_table("kb11o");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{u}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{o}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{u}\" (id INT PRIMARY KEY, name TEXT NOT NULL)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create users");
    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "CREATE TABLE \"{o}\" (id INT PRIMARY KEY, owner_id INT, amt NUMERIC(10,2) NOT NULL)"
        )
        .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create orders");
    for (i, name) in [(1, "alice"), (2, "bob"), (3, "carol")] {
        sqlx::query(sqlx::AssertSqlSafe(
            format!("INSERT INTO \"{u}\" VALUES ($1, $2)").as_str(),
        ))
        .bind(i)
        .bind(name)
        .execute(&pool)
        .await
        .expect("seed user");
    }
    for (i, uid, amt) in [
        (1, 1, "10.50"),
        (2, 1, "20.00"),
        (3, 2, "5.25"),
        (4, 99, "1.00"),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(
            format!("INSERT INTO \"{o}\" VALUES ($1, $2, $3)").as_str(),
        ))
        .bind(i)
        .bind(uid)
        .bind(amt)
        .execute(&pool)
        .await
        .expect("seed order");
    }
    // INNER JOIN：3 行（孤儿订单不出现）
    let inner: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(
        format!(
            "SELECT u.name, o.amt::TEXT FROM \"{u}\" u INNER JOIN \"{o}\" o ON u.id = o.owner_id ORDER BY o.id"
        )
        .as_str(),
    ))
    .fetch_all(&pool)
    .await
    .expect("inner join");
    assert_eq!(inner.len(), 3, "INNER JOIN 行数（孤儿订单不出现）");
    assert_eq!(inner[0].0, "alice", "INNER 首行 name");
    // LEFT JOIN：carol COUNT=0
    let left: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(
        format!(
            "SELECT u.name, COUNT(o.id)::BIGINT FROM \"{u}\" u LEFT JOIN \"{o}\" o ON u.id = o.owner_id GROUP BY u.name ORDER BY u.name"
        )
        .as_str(),
    ))
    .fetch_all(&pool)
    .await
    .expect("left join");
    assert_eq!(left.len(), 3, "LEFT 保左表全行");
    let carol = left.iter().find(|(n, _)| n == "carol").expect("carol row");
    assert_eq!(carol.1, 0, "无订单用户计数 0");
    // RIGHT JOIN：4 行；孤儿订单 name NULL
    let right: Vec<(Option<String>, i32)> = sqlx::query_as(sqlx::AssertSqlSafe(
        format!(
            "SELECT u.name, o.id FROM \"{u}\" u RIGHT JOIN \"{o}\" o ON u.id = o.owner_id ORDER BY o.id"
        )
        .as_str(),
    ))
    .fetch_all(&pool)
    .await
    .expect("right join");
    assert_eq!(right.len(), 4, "RIGHT 4 行（含孤儿）");
    assert!(right[3].0.is_none(), "孤儿订单 name NULL");
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{o}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{u}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
}

/// KB12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb12_subquery_and_union() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let t = unique_table("kb12");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{t}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{t}\" (id INT PRIMARY KEY, grp INT, v INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create t");
    for (i, grp, v) in [(1, 1, 10), (2, 1, 20), (3, 2, 30), (4, 2, 40), (5, 3, 50)] {
        sqlx::query(sqlx::AssertSqlSafe(
            format!("INSERT INTO \"{t}\" VALUES ($1, $2, $3)").as_str(),
        ))
        .bind(i)
        .bind(grp)
        .bind(v)
        .execute(&pool)
        .await
        .expect("seed t");
    }
    // 标量子查询：v > 均值 30 → [4,5]
    let scalar: Vec<i32> = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT id FROM \"{t}\" WHERE v > (SELECT AVG(v) FROM \"{t}\") ORDER BY id")
            .as_str(),
    ))
    .fetch_all(&pool)
    .await
    .expect("scalar subquery");
    assert_eq!(scalar, vec![4, 5], "标量子查询均值过滤");
    // EXISTS 关联：grp 内存在更大 v → [1,3]
    let exists: Vec<i32> = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!(
            "SELECT a.id FROM \"{t}\" a WHERE EXISTS (SELECT 1 FROM \"{t}\" b WHERE b.grp = a.grp AND b.v > a.v) ORDER BY a.id"
        )
        .as_str(),
    ))
    .fetch_all(&pool)
    .await
    .expect("exists");
    assert_eq!(exists, vec![1, 3], "EXISTS 关联子查询");
    // UNION 去重=2 vs UNION ALL=6
    let union: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!(
            "SELECT COUNT(*)::BIGINT FROM (SELECT grp FROM \"{t}\" WHERE id <= 2 UNION SELECT grp FROM \"{t}\" WHERE id <= 4) x"
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("union count");
    assert_eq!(union, 2, "UNION 去重后 2 组");
    let union_all: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!(
            "SELECT COUNT(*)::BIGINT FROM (SELECT grp FROM \"{t}\" WHERE id <= 2 UNION ALL SELECT grp FROM \"{t}\" WHERE id <= 4) x"
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("union all count");
    assert_eq!(union_all, 6, "UNION ALL 保重 6 行");
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{t}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
}

/// KB13：隔离——RC 非重复读可见 vs 显式 REPEATABLE READ 快照稳定（双臂）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb13_isolation_rc_rr_snapshot() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let t = unique_table("kb13");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{t}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{t}\" (id INT PRIMARY KEY, v INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create t");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" VALUES (1, 100)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("seed");
    // 臂 1：RC——事务内二读可见并发已提交（非重复读）
    let mut rc_tx = pool.begin().await.expect("rc tx");
    let v1: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *rc_tx)
    .await
    .expect("rc read 1");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE \"{t}\" SET v = v + 1 WHERE id = 1").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("concurrent update");
    let v2: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *rc_tx)
    .await
    .expect("rc read 2");
    assert_eq!(v1, 100);
    assert_eq!(v2, 101, "RC 二读应见并发已提交（非重复读）");
    rc_tx.rollback().await.expect("rc rollback");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE \"{t}\" SET v = 100 WHERE id = 1").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("reset");
    // 臂 2：显式 RR——快照稳定（并发已提交不可见）
    let mut rr_tx = pool.begin().await.expect("rr tx begin");
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *rr_tx)
        .await
        .expect("set RR");
    let r1: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *rr_tx)
    .await
    .expect("rr read 1");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE \"{t}\" SET v = v + 1 WHERE id = 1").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("concurrent update 2");
    let r2: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *rr_tx)
    .await
    .expect("rr read 2");
    assert_eq!(r1, 100);
    assert_eq!(r2, 100, "RR 二读应与首读一致（快照稳定）");
    rr_tx.rollback().await.expect("rr rollback");
    let final_v: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("final read");
    assert_eq!(final_v, 101, "并发提交生效（事务外可见）");
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{t}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
}

/// KB14：锁行为——FOR UPDATE + lock_timeout 探针（Kingbase GUC 存在，探针实测）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb14_for_update_and_lock_timeout() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let t = unique_table("kb14");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{t}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{t}\" (id INT PRIMARY KEY, v INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create t");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" VALUES (1, 42)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("seed");
    // 事务 A：FOR UPDATE 锁行
    let mut tx_a = pool.begin().await.expect("tx a");
    let locked: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1 FOR UPDATE").as_str(),
    ))
    .fetch_one(&mut *tx_a)
    .await
    .expect("lock row");
    assert_eq!(locked, 42);
    // 事务 B：SET LOCAL lock_timeout='300ms' + FOR UPDATE → 55P03 超时
    let mut tx_b = pool.begin().await.expect("tx b");
    sqlx::query("SET LOCAL lock_timeout = '300ms'")
        .execute(&mut *tx_b)
        .await
        .expect("set lock_timeout");
    let res = sqlx::query_scalar::<_, i32>(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1 FOR UPDATE").as_str(),
    ))
    .fetch_one(&mut *tx_b)
    .await;
    let err = res.expect_err("lock_timeout 应报错");
    let db_err = err.as_database_error().expect("db error");
    assert_eq!(
        db_err.code().as_ref().map(|c| c.to_string()),
        Some("55P03".to_string()),
        "lock_timeout 超时应为 55P03（锁不可用）: {}",
        db_err.message()
    );
    tx_b.rollback().await.ok();
    // A 提交释放锁后立即可得
    tx_a.commit().await.expect("tx a commit");
    let got: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1 FOR UPDATE NOWAIT").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("acquire after release");
    assert_eq!(got, 42, "锁释放后 NOWAIT 立即取得行");
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{t}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
}

/// KB15：批量 500 行单语句 $1..$1000（PG 协议原生多参）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb15_batch_insert_500() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let t = unique_table("kb15");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{t}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{t}\" (id INT, v INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create t");
    // 单语句 500 行 ×2 列 = $1..$1000（PG 协议 65535 参数上限内）
    // Kingbase 走 PG 协议：占位符必须是 $n（MySQL 的 ? 会被当语法错误）
    let rows: Vec<String> = (0..500)
        .map(|i| format!("(${}, ${})", i * 2 + 1, i * 2 + 2))
        .collect();
    let mut sql = format!("INSERT INTO \"{t}\" VALUES ");
    sql.push_str(&rows.join(", "));
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.clone().as_str()));
    for i in 0..500i64 {
        q = q.bind(i).bind(i);
    }
    let res = q.execute(&pool).await.expect("batch insert");
    assert_eq!(res.rows_affected(), 500, "批量 500 行");
    let (mn, mx): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(
        format!("SELECT MIN(id)::BIGINT, MAX(id)::BIGINT FROM \"{t}\"").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("min max");
    assert_eq!((mn, mx), (0, 499), "载荷值域 [0,499]");
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{t}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
}

/// KB16：savepoint 栈（嵌套局部回滚 + 23505 后同事务恢复，PG 同形）
#[tokio::test]
#[ignore = "需要 KingbaseES 运行"]
async fn matrix_kb16_savepoint_stack_and_recovery() {
    let Some(pool) = try_kb_pool().await else {
        eprintln!("skip: 不可达");
        return;
    };
    let t = unique_table("kb16");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{t}\"").as_str(),
    ))
    .execute(&pool)
    .await
    .ok();
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{t}\" (id INT PRIMARY KEY, v INT)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create t");
    let mut tx = pool.begin().await.expect("tx");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" VALUES (1, 10)").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("v1");
    sqlx::query("SAVEPOINT sp_a")
        .execute(&mut *tx)
        .await
        .expect("savepoint a");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" VALUES (2, 20)").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("v2");
    // 载荷：重复主键 → 23505；ROLLBACK TO sp_a 后同事务继续可用
    let dup = sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" VALUES (1, 99)").as_str(),
    ))
    .execute(&mut *tx)
    .await;
    let dup_err = dup.expect_err("重复主键应报错");
    assert_eq!(
        dup_err
            .as_database_error()
            .expect("db error")
            .code()
            .as_ref()
            .map(|c| c.to_string()),
        Some("23505".to_string()),
        "唯一冲突码"
    );
    sqlx::query("ROLLBACK TO sp_a")
        .execute(&mut *tx)
        .await
        .expect("rollback to a");
    let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*)::BIGINT FROM \"{t}\"").as_str(),
    ))
    .fetch_one(&mut *tx)
    .await
    .expect("count in tx");
    assert_eq!(n, 1, "回滚到 sp_a 后仅剩 v=1");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" VALUES (3, 30)").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("v3 after recovery");
    tx.commit().await.expect("commit after recovery");
    let final_n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*)::BIGINT FROM \"{t}\"").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("final count");
    assert_eq!(final_n, 2, "提交后 2 行（id 1,3）");
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE \"{t}\"").as_str()))
        .execute(&pool)
        .await
        .ok();
}
