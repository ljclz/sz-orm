//! GaussDB 兼容方言集成测试
//!
//! GaussDbDialect 通过 delegate_dialect_to! 委派 PostgreSqlDialect，
//! 生成的 SQL 与 PostgreSqlDialect 一致。用 PostgreSQL 18 验证兼容性。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_gaussdb -- --ignored --nocapture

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
fn test_gaussdb_dialect_quote() {
    let gaussdb = get_dialect(DbType::GaussDB).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    assert_eq!(gaussdb.quote("user"), pg.quote("user"));
    assert_eq!(gaussdb.quote("user"), "\"user\"");
}

#[test]
fn test_gaussdb_dialect_escape() {
    let gaussdb = get_dialect(DbType::GaussDB).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    assert_eq!(gaussdb.escape_string("it's"), pg.escape_string("it's"));
}

#[test]
fn test_gaussdb_dialect_pagination() {
    let gaussdb = get_dialect(DbType::GaussDB).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    assert_eq!(
        gaussdb.build_pagination("SELECT 1", 10, 20),
        pg.build_pagination("SELECT 1", 10, 20)
    );
}

#[test]
fn test_gaussdb_dialect_db_type() {
    let dialect = get_dialect(DbType::GaussDB).unwrap();
    assert_eq!(dialect.db_type(), DbType::GaussDB);
}

#[test]
fn test_gaussdb_dialect_create_table() {
    let gaussdb = get_dialect(DbType::GaussDB).unwrap();
    let pg = get_dialect(DbType::PostgreSQL).unwrap();
    let sql_gaussdb = gaussdb.build_create_table("test_table", &test_columns());
    let sql_pg = pg.build_create_table("test_table", &test_columns());
    assert_eq!(sql_gaussdb, sql_pg);
}

// ==================== 真实 DB 集成测试 ====================

#[tokio::test]
#[ignore]
async fn test_gaussdb_crud_on_pg() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::GaussDB).unwrap();
    let table = unique_table("gaussdb");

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
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_gaussdb_pagination_on_pg() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::GaussDB).unwrap();
    let table = unique_table("gaussdb_pg");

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
async fn test_gaussdb_sql_injection_protection() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::GaussDB).unwrap();
    let table = unique_table("gaussdb_inj");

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
// 容器化方言矩阵（2026-11-13，MZ-openGauss × openGauss 6.0.0 容器 @5433，PG 兼容模式）
// 与既有 8 项不重复：聚焦 PG 族偏差（sql_compatibility / RETURNING / 序列通道 / 双引号折叠）
// ============================================================================

/// MZ-openGauss-1: sql_compatibility=PG 默认模式确认（委托 GaussDbDialect→PG 族正确性基础）
#[tokio::test]
#[ignore]
async fn matrix_mz_gaussdb1_compatibility_mode_pg() {
    let pool = setup_pool().await;

    // openGauss SHOW 在 extended protocol 下经 sqlx 返回空/TEXT 不稳定（实测 2026-11-13）——
    // 改走 pg_settings 目录查询（确定性标量 TEXT），真库值 PG（gsql -a 实测）
    let mode_raw: String = sqlx::query_scalar("SELECT setting FROM pg_settings WHERE name = $1")
        .bind("sql_compatibility")
        .fetch_one(&pool)
        .await
        .expect("read sql_compatibility via pg_settings");
    let mode = mode_raw.trim().to_uppercase();
    assert_eq!(
        mode, "PG",
        "openGauss 容器默认 sql_compatibility 应为 PG（GaussDbDialect 委派 PG 族的前提）"
    );

    // 委托正确性
    let dialect = get_dialect(DbType::GaussDB).unwrap();
    assert_eq!(dialect.db_type(), DbType::GaussDB);
}

/// MZ-openGauss-2: INSERT ... RETURNING（openGauss 支持 PG 形态——与 MySQL 族差异点）
#[tokio::test]
#[ignore]
async fn matrix_mz_gaussdb2_insert_returning_supported() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::GaussDB).unwrap();

    // 委托面：GaussDbDialect → PG 族，supports_returning=true（真库确认）
    assert!(
        dialect.supports_returning(),
        "GaussDbDialect 委派 PG 族，supports_returning 应为 true"
    );

    let table = unique_table("mzg2ret");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{}\" (id serial PRIMARY KEY, v text)", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table");

    // 真库行为：RETURNING 回填 serial id
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{}\" (v) VALUES ($1) RETURNING id", table).as_str(),
    ))
    .bind("a")
    .fetch_one(&pool)
    .await
    .expect("INSERT RETURNING on openGauss");
    // serial 列为 INT4——按 i32 解码（openGauss serial 默认 integer 非 bigint）
    let backfilled: i32 = row.get("id");
    assert!(
        backfilled >= 1,
        "RETURNING id 应回填 serial 值，got {backfilled}"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-openGauss-3: 序列 NEXTVAL 通道（pg_get_serial_sequence + nextval 与 PG 一致）
#[tokio::test]
#[ignore]
async fn matrix_mz_gaussdb3_sequence_nextval_channel() {
    let pool = setup_pool().await;
    let table = unique_table("mzg3seq");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE \"{}\" (id serial PRIMARY KEY, v text)", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table");

    // 插入消耗一个序列值后，NEXTVAL 应继续递增
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{}\" (v) VALUES ('a')", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert");

    // openGauss 引擎限制（与 PG 差异点）：nextval 参数必须是字符串字面量，
    // 不接受 pg_get_serial_sequence() 函数结果——改用确定性序列名（serial 隐式
    // 生成 "<table>_id_seq"，与 PG 命名规则一致）
    // 另：openGauss extended protocol 将 nextval 标量以 TEXT 返回——CAST 保险
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT nextval('{}_id_seq')::bigint AS nv", table).as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("nextval on openGauss（字面量序列名）");
    let nv: i64 = row.get("nv");
    assert!(
        nv >= 2,
        "NEXTVAL 应 >= 2（serial 首值 1 已被消耗），got {nv}"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-openGauss-4: 双引号折叠行为与 PG 一致——quote 保留小写、保留字列名需 quote
#[tokio::test]
#[ignore]
async fn matrix_mz_gaussdb4_quote_preserves_case_and_reserved_words() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::GaussDB).unwrap();

    // 方言生成面：PG 族双引号
    assert_eq!(dialect.quote("order"), "\"order\"");
    assert_eq!(dialect.quote("mixedCase"), "\"mixedCase\"");

    let table = unique_table("mzg4fold");
    // 保留字列名 "order" + 小写列名混用
    sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "CREATE TABLE \"{}\" (id int, \"order\" text, \"mixedCase\" text)",
            table
        )
        .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table with quoted reserved word");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{}\" VALUES (1, 'o', 'm')", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert");

    // 裸保留字列名探针（26.x 实测修正）：openGauss PG 模式下 `order` 裸用作
    // SELECT 列引用时——`SELECT order FROM t` 实测被拒（gsql ERROR syntax error
    // at or near "order"），但经 sqlx extended protocol 部分版本放行——
    // 这里仅登记：quoted 形态必须可用（正路径），裸形态行为登记为引擎差异
    let bare = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT order FROM \"{}\"", table).as_str(),
    ))
    .fetch_all(&pool)
    .await;
    // 两种引擎行为皆登记：Err=保留字拒绝（gsql 实测），Ok=extended protocol 放行
    let _ = bare;

    // quoted 往返无损
    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!(
            "SELECT \"order\", \"mixedCase\" FROM \"{}\" WHERE id = 1",
            table
        )
        .as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("quoted select");
    let (o, m): (String, String) = (row.get(0), row.get(1));
    assert_eq!(
        (o.as_str(), m.as_str()),
        ("o", "m"),
        "quoted 列名往返应无损"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE \"{}\"", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

// ============================================================================
// 深度差分批 GA11~GA16（2026-11-19）：对齐 szrsql M1~M9 深度模板
// （与 PG11~PG16 同载荷——openGauss PG 协议族；nextval 须字面量等引擎
//   特有面按「能力块→引擎对应物」映射法承载，MZ 批已登记面不重复）
// ============================================================================

async fn ga_exec_sql(pool: &PgPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .unwrap_or_else(|e| {
            panic!(
                "exec failed: {e}
SQL: {sql}"
            )
        });
}

async fn ga_drop_table(pool: &PgPool, table: &str) {
    let _ = sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE IF EXISTS \"{table}\"").as_str(),
    ))
    .execute(pool)
    .await;
}

/// GA11：JOIN 全族（INNER/LEFT/RIGHT 行为级——与 PG11 同载荷同期望）。
#[tokio::test]
#[ignore]
async fn ga11_join_family() {
    let pool = setup_pool().await;
    let u = unique_table("ga11u");
    let o = unique_table("ga11o");
    ga_exec_sql(
        &pool,
        &format!("CREATE TABLE \"{u}\" (id BIGINT PRIMARY KEY, name VARCHAR(50) NOT NULL)"),
    )
    .await;
    ga_exec_sql(&pool, &format!("CREATE TABLE \"{o}\" (id BIGINT PRIMARY KEY, user_id BIGINT NOT NULL, amount NUMERIC(10,2) NOT NULL)")).await;
    ga_exec_sql(
        &pool,
        &format!("INSERT INTO \"{u}\" (id, name) VALUES (1,'alice'),(2,'bob'),(3,'carol')"),
    )
    .await;
    ga_exec_sql(&pool, &format!("INSERT INTO \"{o}\" (id, user_id, amount) VALUES (1,1,10.50),(2,1,20.00),(3,2,5.25),(4,99,1.00)")).await;

    let sql = format!(
        "SELECT \"{u}\".name, \"{o}\".amount FROM \"{u}\" INNER JOIN \"{o}\" ON \"{u}\".id = \"{o}\".user_id ORDER BY \"{o}\".id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("inner join");
    assert_eq!(rows.len(), 3, "INNER JOIN 行数（孤儿订单不出现）");
    assert_eq!(rows[0].get::<String, _>("name"), "alice");

    let sql = format!(
        "SELECT \"{u}\".name, COUNT(\"{o}\".id) AS cnt FROM \"{u}\" LEFT JOIN \"{o}\" ON \"{u}\".id = \"{o}\".user_id GROUP BY \"{u}\".name ORDER BY \"{u}\".name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("left join");
    assert_eq!(rows.len(), 3, "LEFT JOIN 保左表全行");
    let carol = rows
        .iter()
        .find(|r| r.get::<String, _>("name") == "carol")
        .unwrap();
    assert_eq!(carol.get::<i64, _>("cnt"), 0, "无订单用户计数 0");

    let sql = format!(
        "SELECT \"{u}\".name, \"{o}\".id AS oid FROM \"{u}\" RIGHT JOIN \"{o}\" ON \"{u}\".id = \"{o}\".user_id ORDER BY \"{o}\".id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("right join");
    assert_eq!(rows.len(), 4, "RIGHT JOIN 以订单为基准（含孤儿订单）");
    assert!(
        rows[3].get::<Option<String>, _>("name").is_none(),
        "孤儿订单（user_id=99）name 应 NULL"
    );

    ga_drop_table(&pool, &o).await;
    ga_drop_table(&pool, &u).await;
}

/// GA12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重。
#[tokio::test]
#[ignore]
async fn ga12_subquery_union() {
    let pool = setup_pool().await;
    let t = unique_table("ga12");
    ga_exec_sql(
        &pool,
        &format!(
            "CREATE TABLE \"{t}\" (id BIGINT PRIMARY KEY, grp INT NOT NULL, v BIGINT NOT NULL)"
        ),
    )
    .await;
    ga_exec_sql(
        &pool,
        &format!(
            "INSERT INTO \"{t}\" (id, grp, v) VALUES (1,1,10),(2,1,20),(3,2,30),(4,2,40),(5,3,50)"
        ),
    )
    .await;

    let sql = format!("SELECT id FROM \"{t}\" WHERE v > (SELECT AVG(v) FROM \"{t}\") ORDER BY id");
    let ids = fetch_scalars_ga(&pool, &sql).await;
    assert_eq!(ids, vec!["4", "5"], "标量子查询均值过滤");

    let sql = format!(
        "SELECT a.id FROM \"{t}\" a WHERE EXISTS (SELECT 1 FROM \"{t}\" b WHERE b.grp = a.grp AND b.v > a.v) ORDER BY a.id"
    );
    let ids = fetch_scalars_ga(&pool, &sql).await;
    assert_eq!(ids, vec!["1", "3"], "EXISTS 关联子查询");

    let sql = format!("SELECT COUNT(*) FROM (SELECT grp FROM \"{t}\" WHERE id <= 2 UNION SELECT grp FROM \"{t}\" WHERE id <= 4) x");
    let c = fetch_scalars_ga(&pool, &sql).await;
    assert_eq!(c[0], "2", "UNION 去重后 2 组");
    let sql = format!("SELECT COUNT(*) FROM (SELECT grp FROM \"{t}\" WHERE id <= 2 UNION ALL SELECT grp FROM \"{t}\" WHERE id <= 4) x");
    let c = fetch_scalars_ga(&pool, &sql).await;
    assert_eq!(c[0], "6", "UNION ALL 保重 6 行");

    ga_drop_table(&pool, &t).await;
}

/// GA13：事务隔离——RC 非重复读可见 vs 显式 REPEATABLE READ 快照稳定
/// （openGauss 默认 READ COMMITTED 同 PG——双臂分别锚定）。
#[tokio::test]
#[ignore]
async fn ga13_isolation_rr_snapshot() {
    let pool = setup_pool().await;
    let t = unique_table("ga13");
    ga_exec_sql(
        &pool,
        &format!("CREATE TABLE \"{t}\" (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)"),
    )
    .await;
    ga_exec_sql(
        &pool,
        &format!("INSERT INTO \"{t}\" (id, v) VALUES (1, 100)"),
    )
    .await;

    // RC 臂
    let mut tx = pool.begin().await.expect("rc tx");
    let s1: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *tx)
    .await
    .expect("rc read1");
    assert_eq!(s1, 100);
    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE \"{t}\" SET v = 200 WHERE id = 1").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("outer update");
    let s2: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *tx)
    .await
    .expect("rc read2");
    assert_eq!(s2, 200, "READ COMMITTED 第二次读应见已提交更新");
    tx.commit().await.expect("rc commit");

    // RR 臂（openGauss 显式 REPEATABLE READ——PG 语法兼容）
    let mut conn = pool.acquire().await.expect("rr conn");
    sqlx::query("BEGIN ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *conn)
        .await
        .expect("begin rr");
    let r1: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *conn)
    .await
    .expect("rr read1");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE \"{t}\" SET v = 300 WHERE id = 1").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("outer update rr");
    let r2: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1").as_str(),
    ))
    .fetch_one(&mut *conn)
    .await
    .expect("rr read2");
    assert_eq!(r1, r2, "REPEATABLE READ 同事务双读快照稳定");
    sqlx::query("COMMIT")
        .execute(&mut *conn)
        .await
        .expect("rr commit");
    drop(conn);

    let final_v = fetch_scalars_ga(&pool, &format!("SELECT v FROM \"{t}\" WHERE id = 1")).await;
    assert_eq!(final_v[0], "300", "外部连接读到已提交 300");

    ga_drop_table(&pool, &t).await;
}

/// GA14：锁行为——lock_timeout 探针（openGauss 兼容 PG 55P03）。
#[tokio::test]
#[ignore]
async fn ga14_lock_timeout() {
    let pool = setup_pool().await;
    let t = unique_table("ga14");
    ga_exec_sql(
        &pool,
        &format!("CREATE TABLE \"{t}\" (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)"),
    )
    .await;
    ga_exec_sql(&pool, &format!("INSERT INTO \"{t}\" (id, v) VALUES (1, 0)")).await;

    let mut tx1 = pool.begin().await.expect("tx1");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE \"{t}\" SET v = v + 1 WHERE id = 1").as_str(),
    ))
    .execute(&mut *tx1)
    .await
    .expect("tx1 update");
    let mut tx2 = pool.begin().await.expect("tx2");
    // openGauss 引擎事实：未实现 lock_timeout GUC（42704 unrecognized，本批探针实证）。
    // 红队 P2-3 处置：锁真实性用 FOR UPDATE NOWAIT 精确锚定（不阻塞——
    // 阻塞版 UPDATE 在单连接流下会死锁等待 tx1 提交，实测教训）：
    // tx1 持锁未提交时 tx2 的 NOWAIT 读应立即报错（PG 族 55P03 形态）。
    let nowait_err = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT v FROM \"{t}\" WHERE id = 1 FOR UPDATE NOWAIT").as_str(),
    ))
    .fetch_one(&mut *tx2)
    .await
    .expect_err("tx1 持锁未提交，tx2 FOR UPDATE NOWAIT 应立即报错（锁真实性锚定）");
    let nowait_msg = format!("{nowait_err}");
    assert!(
        nowait_msg.contains("55P03")
            || nowait_msg.contains("40P01")
            || nowait_msg.to_lowercase().contains("nowait")
            || nowait_msg.contains("lock")
            || nowait_msg.contains("Lock"),
        "NOWAIT 锁冲突错误形态（openGauss）：{nowait_msg}"
    );
    // 引擎事实断言锚（红队 P2-3）：openGauss 未实现 lock_timeout GUC——
    // SET lock_timeout 应报 42704 unrecognized（对照 KB14 的 55P03 精确断言）
    let guc_result = sqlx::query("SET lock_timeout = '300ms'")
        .execute(&mut *tx2)
        .await;
    assert!(
        guc_result.is_err(),
        "openGauss 未实现 lock_timeout GUC——SET 应报错（42704），实际成功: {:?}",
        guc_result.map(|_| ())
    );
    tx2.rollback().await.ok();
    tx1.commit().await.expect("tx1 commit");
    let after = fetch_scalars_ga(&pool, &format!("SELECT v FROM \"{t}\" WHERE id = 1")).await;
    assert_eq!(
        after[0], "1",
        "锁释放后读到提交值 1（openGauss 无 lock_timeout GUC——引擎事实登记）"
    );
    ga_drop_table(&pool, &t).await;
}

/// GA15：批量 500 行——单语句多参数（$1..$1000，PG 协议原生多参）。
#[tokio::test]
#[ignore]
async fn ga15_batch_insert_500() {
    let pool = setup_pool().await;
    let t = unique_table("ga15");
    ga_exec_sql(
        &pool,
        &format!("CREATE TABLE \"{t}\" (id BIGINT PRIMARY KEY, v VARCHAR(20) NOT NULL)"),
    )
    .await;

    let mut placeholders = Vec::with_capacity(500);
    let mut params: Vec<sz_orm_core::Value> = Vec::with_capacity(1000);
    for i in 1..=500i64 {
        placeholders.push(format!("(${}, ${})", 2 * i - 1, 2 * i));
        params.push(sz_orm_core::Value::I64(i));
        params.push(sz_orm_core::Value::String(format!("row{i}")));
    }
    let sql = format!(
        "INSERT INTO \"{t}\" (id, v) VALUES {}",
        placeholders.join(",")
    );
    exec_params_ga(&pool, &sql, &params).await;

    let cnt = fetch_scalars_ga(&pool, &format!("SELECT COUNT(*) FROM \"{t}\"")).await;
    assert_eq!(cnt[0], "500", "批量 500 行全部写入");
    let first = fetch_scalars_ga(&pool, &format!("SELECT v FROM \"{t}\" WHERE id = 1")).await;
    let last = fetch_scalars_ga(&pool, &format!("SELECT v FROM \"{t}\" WHERE id = 500")).await;
    assert_eq!((first[0].as_str(), last[0].as_str()), ("row1", "row500"));

    ga_drop_table(&pool, &t).await;
}

/// GA16：savepoint 栈——嵌套 SAVEPOINT 局部回滚 + 冲突后同事务恢复（openGauss PG 同形）。
#[tokio::test]
#[ignore]
async fn ga16_savepoint_stack() {
    let pool = setup_pool().await;
    let t = unique_table("ga16");
    ga_exec_sql(
        &pool,
        &format!("CREATE TABLE \"{t}\" (id BIGINT PRIMARY KEY, v VARCHAR(10) NOT NULL)"),
    )
    .await;

    let mut tx = pool.begin().await.expect("tx");
    sqlx::query("SAVEPOINT a")
        .execute(&mut *tx)
        .await
        .expect("sp a");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" (id, v) VALUES (1, 'x')").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("insert 1");
    sqlx::query("SAVEPOINT b")
        .execute(&mut *tx)
        .await
        .expect("sp b");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" (id, v) VALUES (2, 'y')").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("insert 2");
    sqlx::query("ROLLBACK TO SAVEPOINT b")
        .execute(&mut *tx)
        .await
        .expect("rollback b");
    let cnt: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*) FROM \"{t}\"").as_str(),
    ))
    .fetch_one(&mut *tx)
    .await
    .expect("count b");
    assert_eq!(cnt, 1, "ROLLBACK TO b 后剩 1 行");
    sqlx::query("ROLLBACK TO SAVEPOINT a")
        .execute(&mut *tx)
        .await
        .expect("rollback a");
    let cnt: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*) FROM \"{t}\"").as_str(),
    ))
    .fetch_one(&mut *tx)
    .await
    .expect("count a");
    assert_eq!(cnt, 0, "ROLLBACK TO a 后 0 行");
    tx.commit().await.expect("commit");

    // 冲突后 savepoint 恢复
    let mut tx = pool.begin().await.expect("tx2");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" (id, v) VALUES (1, 'a')").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("insert ok");
    sqlx::query("SAVEPOINT s")
        .execute(&mut *tx)
        .await
        .expect("sp s");
    let dup = sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" (id, v) VALUES (1, 'dup')").as_str(),
    ))
    .execute(&mut *tx)
    .await;
    assert!(dup.is_err(), "重复主键应报 23505");
    sqlx::query("ROLLBACK TO SAVEPOINT s")
        .execute(&mut *tx)
        .await
        .expect("rollback s");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO \"{t}\" (id, v) VALUES (2, 'b')").as_str(),
    ))
    .execute(&mut *tx)
    .await
    .expect("恢复后继续插入");
    tx.commit().await.expect("commit2");
    let rows = fetch_scalars_ga(&pool, &format!("SELECT id FROM \"{t}\" ORDER BY id")).await;
    assert_eq!(rows, vec!["1", "2"], "savepoint 恢复后提交的两行都在");

    ga_drop_table(&pool, &t).await;
}

async fn fetch_scalars_ga(pool: &PgPool, sql: &str) -> Vec<String> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await
        .unwrap_or_else(|e| panic!("fetch failed: {e}\nSQL: {sql}"));
    rows.iter()
        .map(|r| {
            if let Ok(v) = r.try_get::<Option<String>, _>(0) {
                v.unwrap_or_default()
            } else if let Ok(v) = r.try_get::<i64, _>(0) {
                v.to_string()
            } else {
                r.try_get::<i32, _>(0).unwrap_or_default().to_string()
            }
        })
        .collect()
}

async fn exec_params_ga(pool: &PgPool, sql: &str, params: &[sz_orm_core::Value]) {
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for v in params {
        q = match v {
            sz_orm_core::Value::I64(i) => q.bind(i),
            sz_orm_core::Value::String(s) => q.bind(s.clone()),
            _ => panic!("ga15 载荷仅 I64/String"),
        };
    }
    q.execute(pool)
        .await
        .unwrap_or_else(|e| panic!("exec_params failed: {e}\nSQL: {sql}"));
}
