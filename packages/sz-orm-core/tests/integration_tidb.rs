//! TiDB 兼容方言集成测试
//!
//! TiDbDialect 通过 delegate_dialect_to! 委派 MySqlDialect，
//! 生成的 SQL 与 MySqlDialect 一致。用 MySQL 9.6 验证兼容性。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_tidb -- --ignored --nocapture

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
fn test_tidb_dialect_quote() {
    let tidb = get_dialect(DbType::TiDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    assert_eq!(tidb.quote("user"), mysql.quote("user"));
    assert_eq!(tidb.quote("user"), "`user`");
}

#[test]
fn test_tidb_dialect_escape() {
    let tidb = get_dialect(DbType::TiDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    assert_eq!(tidb.escape_string("it's"), mysql.escape_string("it's"));
}

#[test]
fn test_tidb_dialect_pagination() {
    let tidb = get_dialect(DbType::TiDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    assert_eq!(
        tidb.build_pagination("SELECT 1", 10, 20),
        mysql.build_pagination("SELECT 1", 10, 20)
    );
}

#[test]
fn test_tidb_dialect_db_type() {
    let dialect = get_dialect(DbType::TiDB).unwrap();
    assert_eq!(dialect.db_type(), DbType::TiDB);
}

#[test]
fn test_tidb_dialect_create_table() {
    let tidb = get_dialect(DbType::TiDB).unwrap();
    let mysql = get_dialect(DbType::MySQL).unwrap();
    let sql_tidb = tidb.build_create_table("test_table", &test_columns());
    let sql_mysql = mysql.build_create_table("test_table", &test_columns());
    assert_eq!(sql_tidb, sql_mysql);
}

// ==================== 真实 DB 集成测试 ====================

#[tokio::test]
#[ignore]
async fn test_tidb_crud_on_mysql() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::TiDB).unwrap();
    let table = unique_table("tidb");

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
        format!("DROP TABLE `{}`", table).as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

#[tokio::test]
#[ignore]
async fn test_tidb_pagination_on_mysql() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::TiDB).unwrap();
    let table = unique_table("tidb_pg");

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

#[tokio::test]
#[ignore]
async fn test_tidb_sql_injection_protection() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::TiDB).unwrap();
    let table = unique_table("tidb_inj");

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
// 容器化方言矩阵（2026-11-13，MZ-TiDB × TiDB v8.5.1 容器 @4400，MySQL 协议）
// 与既有 8 项不重复：聚焦家族偏差点（FK 真执行 / AUTO_RANDOM / RETURNING 缺失 / CHECK）
// ============================================================================

/// MZ-TiDB-1: 外键 v6.6+ 真执行——sz-orm FK 生成面（build_add_foreign_key）在 TiDB 行为契约
#[tokio::test]
#[ignore]
async fn matrix_mz_tidb1_foreign_key_enforced() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::TiDB).unwrap();

    // 委托正确性：TiDbDialect 委派 MySqlDialect
    assert_eq!(dialect.db_type(), DbType::TiDB);

    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE IF NOT EXISTS `mz_tidb_parent` (id INT PRIMARY KEY)",
    ))
    .execute(&pool)
    .await
    .expect("create parent");

    let child = unique_table("mzt1child");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE `{child}` (id INT PRIMARY KEY, pid INT, FOREIGN KEY (pid) REFERENCES `mz_tidb_parent`(id))").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create child with FK");

    // 幂等 seed：重复运行时 1062 忽略
    let _ = sqlx::query(sqlx::AssertSqlSafe(
        "INSERT INTO `mz_tidb_parent` VALUES (1)",
    ))
    .execute(&pool)
    .await;

    // 合法引用插入成功
    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{child}` VALUES (1, 1)").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("valid FK insert");

    // 行为断言：孤儿引用被 TiDB 拒绝（v6.6+ FK 真执行，错误码 1452——旧版静默忽略）
    let err = match sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{child}` VALUES (2, 99)").as_str(),
    ))
    .execute(&pool)
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("TiDB v8.5 FK 必须拒绝孤儿引用"),
    };
    let msg = err.to_string();
    assert!(
        msg.contains("1452") || msg.to_lowercase().contains("foreign key"),
        "期望 TiDB FK 违反（1452），got: {msg}"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{child}`").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop child");
}

/// MZ-TiDB-2: AUTO_RANDOM 分布式主键（替代 AUTO_INCREMENT——家族扩展；sz-orm 默认生成
/// AUTO_INCREMENT 仍可用，AUTO_RANDOM 属引擎特有登记）
#[tokio::test]
#[ignore]
async fn matrix_mz_tidb2_auto_random_extension() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::TiDB).unwrap();

    // sz-orm 生成面：默认 AUTO_INCREMENT 关键字（TiDB 兼容）
    assert_eq!(
        dialect.auto_increment_keyword(),
        "AUTO_INCREMENT",
        "TiDbDialect 委派 MySqlDialect，自增关键字应为 AUTO_INCREMENT"
    );

    // 引擎特有：AUTO_RANDOM 建表 + 插入回填非确定性分布式 id
    let table = unique_table("mzt2ar");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE `{table}` (id BIGINT AUTO_RANDOM PRIMARY KEY, v VARCHAR(20))")
            .as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create AUTO_RANDOM table（TiDB 特有）");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{table}` (v) VALUES ('a')").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("insert into AUTO_RANDOM");

    let row = sqlx::query(sqlx::AssertSqlSafe(
        format!("SELECT id FROM `{table}`").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("select auto random id");
    let id: i64 = row.get("id");
    assert!(id != 0, "AUTO_RANDOM 应生成非零分布式 id，got {id}");

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{table}`").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
    // 注意：mz_tidb_parent 由 mz_tidb1 创建并在该测试末尾随 child 一同清理；
    // 此处不在 mz_tidb2 中删 parent（FK 依赖，3730）
}

/// MZ-TiDB-3: INSERT ... RETURNING 不支持（MySQL 家族缺失项——LAST_INSERT_ID() 通道契约）
#[tokio::test]
#[ignore]
async fn matrix_mz_tidb3_no_insert_returning() {
    let pool = setup_pool().await;
    let dialect = get_dialect(DbType::TiDB).unwrap();

    // sz-orm 委托面：supports_returning=false → 走 LAST_INSERT_ID() 通道（正确委托）
    assert!(!dialect.supports_returning());
    assert_eq!(dialect.last_insert_id_sql(), Some("LAST_INSERT_ID()"));

    // 真库行为：RETURNING 语法被 TiDB v8.5 拒绝（1064）
    let table = unique_table("mzt3ret");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE `{table}` (id INT PRIMARY KEY, v VARCHAR(5))").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table");

    let err = match sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{table}` VALUES (1,'a') RETURNING id").as_str(),
    ))
    .execute(&pool)
    .await
    {
        Err(e) => e,
        Ok(_) => panic!("TiDB 不支持 INSERT RETURNING，必须报错"),
    };
    let msg = err.to_string();
    assert!(
        msg.contains("1064") || msg.to_lowercase().contains("syntax"),
        "期望 TiDB 1064 语法错误，got: {msg}"
    );

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{table}`").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

/// MZ-TiDB-4: CHECK 约束执行面（v8.5 解析但不执行违规拦截探针——登记引擎行为）
#[tokio::test]
#[ignore]
async fn matrix_mz_tidb4_check_constraint_behavior() {
    let pool = setup_pool().await;

    let table = unique_table("mzt4ck");
    sqlx::query(sqlx::AssertSqlSafe(
        format!("CREATE TABLE `{table}` (v INT CHECK (v > 0))").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("create table with CHECK（TiDB 可建）");

    // 行为探针：v8.5 CHECK 违反是否被拒绝（真库实测登记，不预设）
    let violation = sqlx::query(sqlx::AssertSqlSafe(
        format!("INSERT INTO `{table}` (v) VALUES (-1)").as_str(),
    ))
    .execute(&pool)
    .await;

    match violation {
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("3819") || msg.to_lowercase().contains("check"),
                "若拒绝应为 CHECK 违反（3819），got: {msg}"
            );
        }
        Ok(_) => {
            // TiDB 部分版本解析 CHECK 但不执行——登记为引擎特有（合法结果，测试记录事实）
            let count = sqlx::query(sqlx::AssertSqlSafe(
                format!("SELECT COUNT(*) AS c FROM `{table}` WHERE v = -1").as_str(),
            ))
            .fetch_one(&pool)
            .await
            .expect("count");
            let c: i64 = count.get("c");
            assert_eq!(
                c, 1,
                "静默路径下 -1 应已入库（TiDB CHECK 未执行的引擎行为登记）"
            );
        }
    }

    sqlx::query(sqlx::AssertSqlSafe(
        format!("DROP TABLE `{table}`").as_str(),
    ))
    .execute(&pool)
    .await
    .expect("drop table");
}

// ============================================================================
// 深度差分批 TDB11~TDB16（2026-11-19）：对齐 szrsql M1~M9 深度模板
// （与 MY11~MY16 同载荷——TiDB MySQL 协议族；TiDB 引擎特有面登记）
// ============================================================================

/// TDB11：JOIN 全族（INNER/LEFT/RIGHT 行为级——与 MY11 同载荷同期望）。
#[tokio::test]
#[ignore]
async fn tdb11_join_family() {
    let pool = setup_pool().await;
    let u = unique_table("tdb11u");
    let o = unique_table("tdb11o");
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

    let sql = format!(
        "SELECT `{u}`.name, `{o}`.amount FROM `{u}` INNER JOIN `{o}` ON `{u}`.id = `{o}`.user_id ORDER BY `{o}`.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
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

    let sql = format!(
        "SELECT `{u}`.name, COUNT(`{o}`.id) AS cnt FROM `{u}` LEFT JOIN `{o}` ON `{u}`.id = `{o}`.user_id GROUP BY `{u}`.name ORDER BY `{u}`.name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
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
        "SELECT `{u}`.name, `{o}`.id AS oid FROM `{u}` RIGHT JOIN `{o}` ON `{u}`.id = `{o}`.user_id ORDER BY `{o}`.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("right join");
    assert_eq!(rows.len(), 4, "RIGHT JOIN 以订单为基准（含孤儿订单）");
    assert!(
        rows[3].get::<Option<String>, _>("name").is_none(),
        "孤儿订单（user_id=99）name 应 NULL"
    );

    drop_table_td(&pool, &o).await;
    drop_table_td(&pool, &u).await;
}

/// TDB12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重。
#[tokio::test]
#[ignore]
async fn tdb12_subquery_union() {
    let pool = setup_pool().await;
    let t = unique_table("tdb12");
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

    let sql = format!("SELECT id FROM `{t}` WHERE v > (SELECT AVG(v) FROM `{t}`) ORDER BY id");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("scalar subquery");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("id")).collect();
    assert_eq!(ids, vec![4, 5], "标量子查询均值过滤");

    let sql = format!(
        "SELECT a.id FROM `{t}` a WHERE EXISTS (SELECT 1 FROM `{t}` b WHERE b.grp = a.grp AND b.v > a.v) ORDER BY a.id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("exists");
    let ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("id")).collect();
    assert_eq!(ids, vec![1, 3], "EXISTS 关联子查询");

    let sql = format!("SELECT COUNT(*) AS c FROM (SELECT grp FROM `{t}` WHERE id <= 2 UNION SELECT grp FROM `{t}` WHERE id <= 4) x");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("union");
    assert_eq!(rows[0].get::<i64, _>("c"), 2, "UNION 去重后 2 组");
    let sql = format!("SELECT COUNT(*) AS c FROM (SELECT grp FROM `{t}` WHERE id <= 2 UNION ALL SELECT grp FROM `{t}` WHERE id <= 4) x");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&pool)
        .await
        .expect("union all");
    assert_eq!(rows[0].get::<i64, _>("c"), 6, "UNION ALL 保重 6 行");

    drop_table_td(&pool, &t).await;
}

/// TDB13：事务隔离——TiDB 快照隔离（乐观事务模型，默认 SI）。
#[tokio::test]
#[ignore]
async fn tdb13_isolation_snapshot() {
    let pool = setup_pool().await;
    let t = unique_table("tdb13");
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

    let mut tx = pool.begin().await.expect("tx1");
    let s1: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1").as_str(),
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
        format!("SELECT v FROM `{t}` WHERE id = 1").as_str(),
    ))
    .fetch_one(tx.as_mut())
    .await
    .expect("snap2");
    assert_eq!(s1, s2, "TiDB 事务同双读快照稳定（外部提交不可见）");
    tx.rollback().await.expect("rollback");

    let final_v: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("final");
    assert_eq!(final_v, 300, "外部连接读到已提交 300");

    drop_table_td(&pool, &t).await;
}

/// TDB14：FOR UPDATE 行锁（悲观事务模式 TiDB 支持 SELECT ... FOR UPDATE）。
#[tokio::test]
#[ignore]
async fn tdb14_for_update_row_lock() {
    let pool = setup_pool().await;
    let t = unique_table("tdb14");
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

    let mut tx1 = pool.begin().await.expect("tx1");
    let locked: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1 FOR UPDATE").as_str(),
    ))
    .fetch_one(tx1.as_mut())
    .await
    .expect("for update");
    assert_eq!(locked, 0, "FOR UPDATE 读到加锁时值");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE `{t}` SET v = v + 1 WHERE id = 1"
    )))
    .execute(tx1.as_mut())
    .await
    .expect("holder update");
    tx1.commit().await.expect("commit tx1");

    let mut c2 = pool.acquire().await.expect("c2");
    let after: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1").as_str(),
    ))
    .fetch_one(c2.as_mut())
    .await
    .expect("after");
    assert_eq!(after, 1, "锁释放后并发连接读到提交值 1");
    drop(c2);

    drop_table_td(&pool, &t).await;
}

/// TDB15：批量 500 行——事务内参数化循环 + COUNT/首尾往返。
#[tokio::test]
#[ignore]
async fn tdb15_batch_insert_500() {
    let pool = setup_pool().await;
    let t = unique_table("tdb15");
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
        format!("SELECT COUNT(*) FROM `{t}`").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(cnt, 500, "批量 500 行全部写入");
    let first: String = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 1").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("first");
    let last: String = sqlx::query_scalar(sqlx::AssertSqlSafe(
        format!("SELECT v FROM `{t}` WHERE id = 500").as_str(),
    ))
    .fetch_one(&pool)
    .await
    .expect("last");
    assert_eq!((first.as_str(), last.as_str()), ("row1", "row500"));

    drop_table_td(&pool, &t).await;
}

/// TDB16：savepoint 栈——嵌套 SAVEPOINT 局部回滚 + 1062 后同事务恢复。
#[tokio::test]
#[ignore]
async fn tdb16_savepoint_stack() {
    let pool = setup_pool().await;
    let t = unique_table("tdb16");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE `{t}` (id BIGINT PRIMARY KEY, v VARCHAR(10) NOT NULL)"
    )))
    .execute(&pool)
    .await
    .expect("create");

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
        format!("SELECT COUNT(*) FROM `{t}`").as_str(),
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
        format!("SELECT COUNT(*) FROM `{t}`").as_str(),
    ))
    .fetch_one(tx.as_mut())
    .await
    .expect("count a");
    assert_eq!(cnt, 0, "ROLLBACK TO a 后 0 行");
    tx.commit().await.expect("commit");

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

    drop_table_td(&pool, &t).await;
}

async fn drop_table_td(pool: &MySqlPool, table: &str) {
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP TABLE IF EXISTS `{table}`"
    )))
    .execute(pool)
    .await;
}
