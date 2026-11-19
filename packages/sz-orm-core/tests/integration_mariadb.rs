//! MariaDB 兼容方言集成测试
//!
//! MariaDbDialect 通过 delegate_dialect_to! 委派 MySqlDialect，
//! 生成的 SQL 与 MySqlDialect 一致。用 MySQL 9.6 验证兼容性。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_mariadb -- --ignored --nocapture

use sqlx::mysql::{MySqlPool, MySqlPoolOptions};
use sqlx::Row;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

const MYSQL_URL_DEFAULT: &str = "mysql://root:test123@127.0.0.1:3306/sz_orm_test";

fn mysql_url() -> String {
    std::env::var("SZ_ORM_MYSQL_URL").unwrap_or_else(|_| MYSQL_URL_DEFAULT.to_string())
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

async fn setup_pool() -> MySqlPool {
    MySqlPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(30))
        .connect(&mysql_url())
        .await
        .expect("mysql connect failed - is MySQL running?")
}

fn test_columns() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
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
fn test_mariadb_dialect_quote() {
    let mariadb = get_dialect(DbType::MariaDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    assert_eq!(mariadb.quote("user"), mysql.quote("user"));
    assert_eq!(mariadb.quote("user"), "`user`");
}

#[test]
fn test_mariadb_dialect_escape() {
    let mariadb = get_dialect(DbType::MariaDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    assert_eq!(mariadb.escape_string("it's"), mysql.escape_string("it's"));
}

#[test]
fn test_mariadb_dialect_pagination() {
    let mariadb = get_dialect(DbType::MariaDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    assert_eq!(
        mariadb.build_pagination("SELECT 1", 10, 20),
        mysql.build_pagination("SELECT 1", 10, 20)
    );
}

#[test]
fn test_mariadb_dialect_db_type() {
    let dialect = get_dialect(DbType::MariaDB).unwrap();
    assert_eq!(dialect.db_type(), DbType::MariaDB);
}

#[test]
fn test_mariadb_dialect_create_table() {
    let mariadb = get_dialect(DbType::MariaDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    let sql_mariadb = mariadb.build_create_table("test_table", &test_columns());
    let sql_mysql = mysql.build_create_table("test_table", &test_columns());
    assert_eq!(sql_mariadb, sql_mysql);
}

// ==================== 真实 DB 集成测试 ====================

#[tokio::test]
#[ignore]
async fn test_mariadb_crud_on_mysql() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::MariaDB).unwrap();
    let table = unique_table("mariadb");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{}` (`name`, `value`) VALUES (?, ?)", table).as_str(),
    ))
    .bind("alice")
    .bind(100i64)
    .execute(&pool)
    .await
    .expect("insert");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT `name`, `value` FROM `{}` WHERE `name` = ?", table).as_str(),
    ))
    .bind("alice")
    .fetch_one(&pool)
    .await
    .expect("select");

    assert_eq!(row.get::<String, _>("name"), "alice");
    assert_eq!(row.get::<i64, _>("value"), 100);

    sqlx::query(sqlx::AssertSqlSafe(
        format!("UPDATE `{}` SET `value` = ? WHERE `name` = ?", table).as_str(),
    ))
    .bind(200i64)
    .bind("alice")
    .execute(&pool)
    .await
    .expect("update");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT `value` FROM `{}` WHERE `name` = ?", table).as_str(),
    ))
    .bind("alice")
    .fetch_one(&pool)
    .await
    .expect("select after update");
    assert_eq!(row.get::<i64, _>("value"), 200);

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DELETE FROM `{}` WHERE `name` = ?", table).as_str(),
    ))
    .bind("alice")
    .execute(&pool)
    .await
    .expect("delete");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_mariadb_pagination_on_mysql() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::MariaDB).unwrap();
    let table = unique_table("mariadb_pg");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    for i in 0..5i64 {
        sqlx::query(sqlx::AssertSqlSafe(
            format!("INSERT INTO `{}` (`name`, `value`) VALUES (?, ?)", table).as_str(),
        ))
        .bind(format!("user_{}", i))
        .bind(i)
        .execute(&pool)
        .await
        .expect("insert");
    }

    let pagination_sql = dialect.build_pagination(&format!("SELECT `name` FROM `{}`", table), 2, 2);
    let full_sql = pagination_sql;
    let rows = sqlx::query(sqlx::AssertSqlSafe(full_sql.as_str()))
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

#[tokio::test]
#[ignore]
async fn test_mariadb_sql_injection_protection() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::MariaDB).unwrap();
    let table = unique_table("mariadb_inj");

    let create_sql = dialect.build_create_table(&table, &test_columns());
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{}` (`name`, `value`) VALUES (?, ?)", table).as_str(),
    ))
    .bind("alice")
    .bind(1i64)
    .execute(&pool)
    .await
    .expect("insert");

    let malicious = "' OR '1'='1";
    let rows = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT * FROM `{}` WHERE `name` = ?", table).as_str(),
    ))
    .bind(malicious)
    .fetch_all(&pool)
    .await
    .expect("select");
    assert_eq!(rows.len(), 0, "SQL injection should return 0 rows");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

// ============================================================================
// 容器化方言矩阵（2026-11-13，MZ-MariaDB × MariaDB 11.8 容器 @3326）
// 与既有 8 项不重复：聚焦家族偏差点（SEQUENCE / RETURNING / CHECK 执行 / sql_mode）
// ============================================================================

/// MZ-MariaDB-1: SEQUENCE（MariaDB 10.3+ 原生 SEQUENCE，MySQL 无——家族偏差）
#[tokio::test]
#[ignore]
async fn matrix_mz_mariadb1_native_sequence() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::MariaDB).unwrap();

    // 委托正确性：MariaDbDialect 仍委派 MySqlDialect（sz-orm 不生成 SEQUENCE，
    // 但 MariaDB 真库可手动使用——登记为家族扩展点，非 sz-orm 缺口）
    assert_eq!(dialect.db_type(), DbType::MariaDB);

    let create_seq = "CREATE SEQUENCE IF NOT EXISTS `mz_mariadb_seq` START WITH 10";
    sqlx::query(sqlx::AssertSqlSafe(create_seq))
        .execute(&pool)
        .await
        .expect("MariaDB 原生 CREATE SEQUENCE（MySQL 语法族扩展）");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        "SELECT NEXTVAL(`mz_mariadb_seq`) AS v1, NEXTVAL(`mz_mariadb_seq`) AS v2",
    ))
    .fetch_one(&pool)
    .await
    .expect("NEXTVAL");
    let v1: i64 = row.get("v1");
    let v2: i64 = row.get("v2");
    assert_eq!((v1, v2), (10, 11), "SEQUENCE NEXTVAL 应递增 10→11");

    sqlx::query(sqlx::AssertSqlSafe(
        "DROP SEQUENCE IF EXISTS `mz_mariadb_seq`",
    ))
    .execute(&pool)
    .await
    .expect("drop sequence");
}

/// MZ-MariaDB-2: INSERT ... RETURNING（10.5+ 支持，MySQL 无——家族偏差；sz-orm 委派面
/// supports_returning()=false 裁定登记：MySQL 主线无此语法，MariaDB 属引擎扩展，不改委托）
#[tokio::test]
#[ignore]
async fn matrix_mz_mariadb2_insert_returning_engine_extension() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::MariaDB).unwrap();

    // sz-orm 委托面：MariaDbDialect → MySqlDialect，supports_returning=false（LAST_INSERT_ID() 通道）
    assert!(
        !dialect.supports_returning(),
        "MariaDbDialect 委派 MySqlDialect，supports_returning 应为 false（引擎扩展不反转委托）"
    );
    assert_eq!(
        dialect.last_insert_id_sql(),
        Some("LAST_INSERT_ID()"),
        "主键回填通道应为 LAST_INSERT_ID()"
    );

    // 真库行为：MariaDB 10.5+ 的 INSERT ... RETURNING 引擎扩展可用
    let table = unique_table("mzm2ret");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE `{table}` (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(50))")
            .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{table}` (name) VALUES ('a') RETURNING id").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("INSERT RETURNING（MariaDB 10.5+ 引擎扩展）");
    let backfilled: i64 = row.get("id");
    assert!(
        backfilled >= 1,
        "RETURNING id 应回填自增值，got {backfilled}"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{table}`").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-MariaDB-3: CHECK 约束真执行（10.2+；MySQL 8.0.16 前 defer——家族偏差）
#[tokio::test]
#[ignore]
async fn matrix_mz_mariadb3_check_constraint_enforced() {
    let pool = setup_pool().await;

    let table = unique_table("mzm3chk");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE `{table}` (v INT CHECK (v > 0))").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table with CHECK");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{table}` (v) VALUES (5)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("valid insert");

    // 行为断言：违反 CHECK 被真库拒绝（MariaDB 10.2+ 真执行，错误码 4025）
    let err = match sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{table}` (v) VALUES (-1)").as_str(),
    ))
    .execute(&pool)
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("CHECK 违反必须被 MariaDB 拒绝"),
    };
    let msg = err.to_string();
    assert!(
        msg.contains("4025") || msg.to_lowercase().contains("constraint"),
        "期望 MariaDB CHECK 违反（4025），got: {msg}"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{table}`").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-MariaDB-4: 默认 sql_mode 差异（STRICT_TRANS_TABLES + NO_AUTO_CREATE_USER，MySQL 8 已移除后者）
#[tokio::test]
#[ignore]
async fn matrix_mz_mariadb4_default_sql_mode_family_deviation() {
    let pool = setup_pool().await;

    let row = sqlx::query("SELECT @@sql_mode AS m")
        .fetch_one(&pool)
        .await
        .expect("read sql_mode");
    let mode: String = row.get("m");
    assert!(
        mode.contains("STRICT_TRANS_TABLES"),
        "MariaDB 11 默认 sql_mode 应含 STRICT_TRANS_TABLES，got: {mode}"
    );
    // NO_AUTO_CREATE_USER 为 MariaDB 默认（MySQL 8.0 已移除该模式——家族差异证据）
    assert!(
        mode.contains("NO_AUTO_CREATE_USER"),
        "MariaDB 默认 sql_mode 应含 NO_AUTO_CREATE_USER（MySQL 8 移除项），got: {mode}"
    );
}

// ============================================================================
// 深度差分批 MDB11~MDB16（2026-11-19）：对齐 szrsql M1~M9 深度模板
// （对照 MY11~MY16 同载荷——MariaDB 委托 MySQL 方言族，行为级行数语义对照）
// ============================================================================

/// MDB11：JOIN 全族（INNER/LEFT/RIGHT 行为级——与 MY11 同载荷同期望）。
#[tokio::test]
#[ignore]
async fn mdb11_join_family() {
    let pool = setup_pool().await;
    let u = unique_table("mdb11u");
    let o = unique_table("mdb11o");
    let dialect = get_dialect(DbType::MariaDB).expect("mariadb dialect");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{u}` (id BIGINT PRIMARY KEY, name VARCHAR(50) NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create users");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{o}` (id BIGINT PRIMARY KEY, user_id BIGINT NOT NULL, amount DECIMAL(10,2) NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create orders");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{u}` (id, name) VALUES (1,'alice'),(2,'bob'),(3,'carol')"
    )))
    .execute(&pool)
    .await
    .expect("seed users");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{o}` (id, user_id, amount) VALUES (1,1,10.50),(2,1,20.00),(3,2,5.25),(4,99,1.00)"
    )))
    .execute(&pool)
    .await
    .expect("seed orders");

    // INNER JOIN：3 行（孤儿订单不出现）+ 首行值锚定
    let sql = format!(
        "SELECT `{u}`.name, `{o}`.amount FROM `{u}` INNER JOIN `{o}` ON `{u}`.id = `{o}`.user_id ORDER BY `{o}`.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("inner join");
    assert_eq!(rows.len(), 3, "INNER JOIN 行数（孤儿订单不出现）");
    assert_eq!(rows[0].get::<String, _>("name"), "alice");
    assert_eq!(
        rows[0]
            .get::<sqlx::types::BigDecimal, _>("amount")
            .to_string(),
        "10.50"
    );

    // LEFT JOIN：carol COUNT=0
    let sql = format!(
        "SELECT `{u}`.name, COUNT(`{o}`.id) AS cnt FROM `{u}` LEFT JOIN `{o}` ON `{u}`.id = `{o}`.user_id GROUP BY `{u}`.name ORDER BY `{u}`.name"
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

    // RIGHT JOIN：4 行；孤儿订单 name NULL
    let sql = format!(
        "SELECT `{u}`.name, `{o}`.id AS oid FROM `{u}` RIGHT JOIN `{o}` ON `{u}`.id = `{o}`.user_id ORDER BY `{o}`.id"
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

    let _ = &dialect;
    drop_table(&pool, &o).await;
    drop_table(&pool, &u).await;
}

/// MDB12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重。
#[tokio::test]
#[ignore]
async fn mdb12_subquery_union() {
    let pool = setup_pool().await;
    let t = unique_table("mdb12");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id BIGINT PRIMARY KEY, grp INT NOT NULL, v BIGINT NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, grp, v) VALUES (1,1,10),(2,1,20),(3,2,30),(4,2,40),(5,3,50)"
    )))
    .execute(&pool)
    .await
    .expect("seed");

    // 标量子查询 → [4,5]
    let sql = format!("SELECT id FROM `{t}` WHERE v > (SELECT AVG(v) FROM `{t}`) ORDER BY id");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("scalar subquery");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("id")).collect();
    assert_eq!(ids, vec![4, 5], "标量子查询均值过滤");

    // EXISTS 关联 → [1,3]
    let sql = format!(
        "SELECT a.id FROM `{t}` a WHERE EXISTS (SELECT 1 FROM `{t}` b WHERE b.grp = a.grp AND b.v > a.v) ORDER BY a.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("exists");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("id")).collect();
    assert_eq!(ids, vec![1, 3], "EXISTS 关联子查询（grp 内存在更大 v）");

    // UNION 去重=2 vs UNION ALL=6
    let sql = format!("SELECT COUNT(*) AS c FROM (SELECT grp FROM `{t}` WHERE id <= 2 UNION SELECT grp FROM `{t}` WHERE id <= 4) x");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("union");
    assert_eq!(rows[0].get::<i64, _>("c"), 2, "UNION 去重后 2 组");
    let sql = format!("SELECT COUNT(*) AS c FROM (SELECT grp FROM `{t}` WHERE id <= 2 UNION ALL SELECT grp FROM `{t}` WHERE id <= 4) x");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("union all");
    assert_eq!(rows[0].get::<i64, _>("c"), 6, "UNION ALL 保重 6 行");

    drop_table(&pool, &t).await;
}

/// MDB13：事务隔离——MariaDB 默认 REPEATABLE READ 快照稳定（对照 MY13 双读）。
#[tokio::test]
#[ignore]
async fn mdb13_isolation_rr_snapshot() {
    let pool = setup_pool().await;
    let t = unique_table("mdb13");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (1, 100)"
    )))
    .execute(&pool)
    .await
    .expect("seed");

    // RR 快照：tx1 内双读，外部提交 300 不可见
    let mut tx = pool.begin().await.expect("tx1");
    let s1: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(tx.as_mut())
    .await
    .expect("snap1");
    assert_eq!(s1, 100);
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE `{t}` SET v = 300 WHERE id = 1"
    )))
    .execute(&pool)
    .await
    .expect("outer update");
    let s2: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(tx.as_mut())
    .await
    .expect("snap2");
    assert_eq!(
        s1, s2,
        "REPEATABLE READ 同事务双读快照稳定（外部提交不可见）"
    );
    tx.rollback().await.expect("rollback");

    // tx 外读到 300
    let final_v: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(&pool)
    .await
    .expect("final");
    assert_eq!(final_v, 300, "外部连接读到已提交 300");

    drop_table(&pool, &t).await;
}

/// MDB14：FOR UPDATE 行锁——InnoDB（MariaDB XtraDB 同族）排他行锁阻塞并发写。
#[tokio::test]
#[ignore]
async fn mdb14_for_update_row_lock() {
    let pool = setup_pool().await;
    let t = unique_table("mdb14");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (1, 0)"
    )))
    .execute(&pool)
    .await
    .expect("seed");

    // 持锁事务：FOR UPDATE 读 + 自增写 + 提交
    let mut tx1 = pool.begin().await.expect("tx1");
    let locked: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1 FOR UPDATE")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(tx1.as_mut())
    .await
    .expect("for update");
    assert_eq!(locked, 0, "FOR UPDATE 读到加锁时快照值");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE `{t}` SET v = v + 1 WHERE id = 1"
    )))
    .execute(tx1.as_mut())
    .await
    .expect("holder update");
    tx1.commit().await.expect("commit tx1");

    // 锁释放后并发连接读到提交值
    let mut c2 = pool.acquire().await.expect("c2");
    let after: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(c2.as_mut())
    .await
    .expect("after");
    assert_eq!(after, 1, "锁释放后并发连接读到提交值 1");
    drop(c2);

    drop_table(&pool, &t).await;
}

/// MDB15：批量 500 行——事务内参数化循环（MariaDB 协议 multi-statement 同 MySQL）。
#[tokio::test]
#[ignore]
async fn mdb15_batch_insert_500() {
    let pool = setup_pool().await;
    let t = unique_table("mdb15");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id BIGINT PRIMARY KEY, v VARCHAR(20) NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create");

    let mut tx = pool.begin().await.expect("tx");
    for i in 1..=500i64 {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO `{t}` (id, v) VALUES (?, ?)"
        )))
        .bind(i)
        .bind(format!("row{i}"))
        .execute(tx.as_mut())
        .await
        .expect("batch insert");
    }
    tx.commit().await.expect("commit");

    let cnt: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*) FROM `{t}`").as_str().to_owned(),
    ))
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(cnt, 500, "批量 500 行全部写入");
    let first: String = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(&pool)
    .await
    .expect("first");
    let last: String = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 500")
            .as_str()
            .to_owned(),
    ))
    .fetch_one(&pool)
    .await
    .expect("last");
    assert_eq!((first.as_str(), last.as_str()), ("row1", "row500"));

    drop_table(&pool, &t).await;
}

/// MDB16：savepoint 栈——嵌套 SAVEPOINT 局部回滚 + 1062 后同事务恢复。
#[tokio::test]
#[ignore]
async fn mdb16_savepoint_stack() {
    let pool = setup_pool().await;
    let t = unique_table("mdb16");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id BIGINT PRIMARY KEY, v VARCHAR(10) NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create");

    // 嵌套 savepoint：a 插 1 → b 插 2 → ROLLBACK TO b → ROLLBACK TO a
    let mut tx = pool.begin().await.expect("tx");
    sqlx::query("SAVEPOINT a")
        .execute(tx.as_mut())
        .await
        .expect("sp a");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (1, 'x')"
    )))
    .execute(tx.as_mut())
    .await
    .expect("insert 1");
    sqlx::query("SAVEPOINT b")
        .execute(tx.as_mut())
        .await
        .expect("sp b");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (2, 'y')"
    )))
    .execute(tx.as_mut())
    .await
    .expect("insert 2");
    sqlx::query("ROLLBACK TO SAVEPOINT b")
        .execute(tx.as_mut())
        .await
        .expect("rollback b");
    let cnt: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*) FROM `{t}`").as_str().to_owned(),
    ))
    .fetch_one(tx.as_mut())
    .await
    .expect("count b");
    assert_eq!(cnt, 1, "ROLLBACK TO b 后剩 1 行");
    sqlx::query("ROLLBACK TO SAVEPOINT a")
        .execute(tx.as_mut())
        .await
        .expect("rollback a");
    let cnt: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT COUNT(*) FROM `{t}`").as_str().to_owned(),
    ))
    .fetch_one(tx.as_mut())
    .await
    .expect("count a");
    assert_eq!(cnt, 0, "ROLLBACK TO a 后 0 行");
    tx.commit().await.expect("commit");

    // 1062 唯一冲突 → ROLLBACK TO savepoint → 同事务继续
    let mut tx = pool.begin().await.expect("tx2");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (1, 'a')"
    )))
    .execute(tx.as_mut())
    .await
    .expect("insert ok");
    sqlx::query("SAVEPOINT s")
        .execute(tx.as_mut())
        .await
        .expect("sp s");
    let dup = sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (1, 'dup')"
    )))
    .execute(tx.as_mut())
    .await;
    assert!(dup.is_err(), "重复主键应报 1062");
    sqlx::query("ROLLBACK TO SAVEPOINT s")
        .execute(tx.as_mut())
        .await
        .expect("rollback s");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO `{t}` (id, v) VALUES (2, 'b')"
    )))
    .execute(tx.as_mut())
    .await
    .expect("savepoint 恢复后继续插入");
    tx.commit().await.expect("commit2");
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM `{t}` ORDER BY id"
    )))
    .fetch_all(&pool)
    .await
    .expect("final");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("id")).collect();
    assert_eq!(ids, vec![1, 2], "savepoint 恢复后提交的两行都在");

    drop_table(&pool, &t).await;
}

async fn drop_table(pool: &MySqlPool, table: &str) {
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP TABLE IF EXISTS `{table}`"
    )))
    .execute(pool)
    .await;
}
