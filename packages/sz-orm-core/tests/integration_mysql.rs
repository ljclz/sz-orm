//! MySQL 真实数据库集成测试
//!
//! 使用 sqlx (MySQL 9.6.0) 验证 sz-orm-core 的 MySQL 方言、值转换、SQL 转义、
//! 事务、连接池语义、分页、JSON 操作、SQL 注入防护等核心功能。
//!
//! 超大数据量场景：10 万条记录 CRUD、8 任务并发读写、批量插入性能基线。
//!
//! 测试数据库：mysql://root:test123@127.0.0.1:3306/sz_orm_test
//!
//! 运行方式：cargo test --package sz-orm-core --test integration_mysql -- --ignored --nocapture

use sqlx::mysql::{MySqlPool, MySqlPoolOptions};
use sqlx::Row;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::{DbType, Model, ModelExt, QueryBuilder, Value};

/// 默认 MySQL 连接 URL（本机）；可通过环境变量 `SZ_ORM_MYSQL_URL` 覆盖以指向真实云数据库。
const MYSQL_URL_DEFAULT: &str = "mysql://root:test123@127.0.0.1:3306/sz_orm_test";

fn mysql_url() -> String {
    std::env::var("SZ_ORM_MYSQL_URL").unwrap_or_else(|_| MYSQL_URL_DEFAULT.to_string())
}

/// 全局唯一表名计数器（避免并行测试冲突）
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

/// 建立 MySQL 连接池（5 连接，acquire_timeout=30s）
async fn setup_pool() -> MySqlPool {
    // 先尝试连接，确认 MySQL 可用
    let pool = MySqlPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(30))
        .connect(&mysql_url())
        .await
        .expect("mysql connect failed - is MySQL 9.6.0 running on 127.0.0.1:3306?");
    pool
}

/// 用方言生成 CREATE TABLE 并执行
async fn create_test_table(pool: &MySqlPool, table: &str) {
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let columns = vec![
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
        ColumnDef {
            name: "data".to_string(),
            sql_type: "TEXT".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
        ColumnDef {
            name: "meta".to_string(),
            sql_type: "JSON".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ];
    let sql = dialect.build_create_table(table, &columns);
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .execute(pool)
        .await
        .expect("create table");
}

async fn drop_table(pool: &MySqlPool, table: &str) {
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let sql = dialect.build_drop_table(table, true);
    let _ = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .execute(pool)
        .await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_dialect_basics() {
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    assert_eq!(dialect.quote("user"), "`user`");
    assert_eq!(dialect.quote("with`quote"), "`with``quote`");
    // sz-orm-core MySQL 方言使用反斜杠转义（MySQL 默认 NO_BACKSLASH_ESCAPES 关闭）
    // 输入 it's -> it\'s (Rust 字符串字面量: "it\\'s")
    assert_eq!(dialect.escape_string("it's"), "it\\'s");
    // 输入 back\slash (Rust "back\\slash") -> back\\slash (Rust "back\\\\slash")
    assert_eq!(dialect.escape_string("back\\slash"), "back\\\\slash");
    assert!(!dialect.supports_returning());
    assert_eq!(dialect.auto_increment_keyword(), "AUTO_INCREMENT");
    assert_eq!(dialect.last_insert_id_sql(), Some("LAST_INSERT_ID()"));
    assert_eq!(dialect.json_type(), "JSON");
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_create_insert_select() {
    let pool = setup_pool().await;
    let table = unique_table("t1");
    create_test_table(&pool, &table).await;

    // 插入 3 条
    let sql = format!(
        "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("alice")
        .bind(100i64)
        .bind("data1")
        .execute(&pool)
        .await
        .expect("insert 1");
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("bob")
        .bind(200i64)
        .bind("data2")
        .execute(&pool)
        .await
        .expect("insert 2");
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("carol")
        .bind(300i64)
        .bind("data3")
        .execute(&pool)
        .await
        .expect("insert 3");

    // SELECT 全部
    let select_sql = format!("SELECT name, value FROM `{}` ORDER BY id", table);
    let rows: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(select_sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("select");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, "alice");
    assert_eq!(rows[2].0, "carol");

    // Value 类型转换验证
    let v = Value::String("alice".to_string());
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let escaped = dialect.escape_string(v.as_str().unwrap());
    let sql = format!("SELECT value FROM `{}` WHERE name = '{}'", table, escaped);
    let row: (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_one(&pool)
        .await
        .expect("query row");
    assert_eq!(row.0, 100);

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_bulk_insert_100k() {
    let pool = setup_pool().await;
    let table = unique_table("t_bulk");
    create_test_table(&pool, &table).await;

    let total: usize = 100_000;
    let start = Instant::now();

    // 批量插入：每批 1000 条
    let mut tx = pool.begin().await.expect("begin");
    let batch_size = 1000;
    let mut total_inserted = 0usize;
    for batch_start in (0..total).step_by(batch_size) {
        let batch_end = (batch_start + batch_size).min(total);
        let placeholders: Vec<String> = (batch_start..batch_end)
            .map(|_| "(?, ?, ?)".to_string())
            .collect();
        let sql = format!(
            "INSERT INTO `{}` (name, value, data) VALUES {}",
            table,
            placeholders.join(", ")
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
        for i in batch_start..batch_end {
            q = q
                .bind(format!("user_{}", i))
                .bind(i as i64)
                .bind(format!("data_{}", i % 1000));
        }
        q.execute(&mut *tx).await.expect("batch insert");
        total_inserted += batch_end - batch_start;
    }
    tx.commit().await.expect("commit");
    let elapsed = start.elapsed();
    println!(
        "mysql bulk insert {} rows in {:?} ({:.0} rows/s)",
        total,
        elapsed,
        total as f64 / elapsed.as_secs_f64()
    );
    assert_eq!(total_inserted, total);

    // 验证总数
    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(count as usize, total);

    // 验证末尾数据
    let last_sql = format!("SELECT name FROM `{}` WHERE value = ?", table);
    let (last_name,): (String,) = sqlx::query_as(sqlx::AssertSqlSafe(last_sql.as_str()))
        .bind((total - 1) as i64)
        .fetch_one(&pool)
        .await
        .expect("query last");
    assert_eq!(last_name, format!("user_{}", total - 1));

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_update_delete() {
    let pool = setup_pool().await;
    let table = unique_table("t_ud");
    create_test_table(&pool, &table).await;

    // 准备 1000 条数据
    let mut tx = pool.begin().await.expect("begin");
    for i in 0..1000i64 {
        let sql = format!(
            "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
            table
        );
        sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(format!("n_{}", i))
            .bind(i)
            .bind("x")
            .execute(&mut *tx)
            .await
            .expect("insert");
    }
    tx.commit().await.expect("commit");

    // UPDATE
    let upd = format!(
        "UPDATE `{}` SET value = value + 1000 WHERE value < 100",
        table
    );
    let result = sqlx::query(sqlx::AssertSqlSafe(upd.as_str()))
        .execute(&pool)
        .await
        .expect("update");
    assert_eq!(result.rows_affected(), 100);

    // DELETE
    let del = format!("DELETE FROM `{}` WHERE value >= 1000", table);
    let result = sqlx::query(sqlx::AssertSqlSafe(del.as_str()))
        .execute(&pool)
        .await
        .expect("delete");
    assert_eq!(result.rows_affected(), 100);

    // 验证总数
    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 900);

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_transaction_commit() {
    let pool = setup_pool().await;
    let table = unique_table("t_tc");
    create_test_table(&pool, &table).await;

    let mut tx = pool.begin().await.expect("begin");
    let sql = format!(
        "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("commit_row")
        .bind(1i64)
        .bind("c")
        .execute(&mut *tx)
        .await
        .expect("insert");
    tx.commit().await.expect("commit");

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_transaction_rollback() {
    let pool = setup_pool().await;
    let table = unique_table("t_tr");
    create_test_table(&pool, &table).await;

    let mut tx = pool.begin().await.expect("begin");
    let sql = format!(
        "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("rollback_row")
        .bind(1i64)
        .bind("r")
        .execute(&mut *tx)
        .await
        .expect("insert");
    tx.rollback().await.expect("rollback");

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "rollback should leave table empty");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_pagination() {
    let pool = setup_pool().await;
    let table = unique_table("t_page");
    create_test_table(&pool, &table).await;

    // 准备 1000 条数据
    let mut tx = pool.begin().await.expect("begin");
    for i in 0..1000i64 {
        let sql = format!(
            "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
            table
        );
        sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(format!("p_{}", i))
            .bind(i)
            .bind("p")
            .execute(&mut *tx)
            .await
            .expect("insert");
    }
    tx.commit().await.expect("commit");

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let page_size = 50u64;
    let mut total_fetched = 0u64;
    let mut last_value = -1i64;
    for page in 1..=20 {
        let sql = dialect.build_pagination(
            &format!("SELECT value FROM `{}` ORDER BY value", table),
            page,
            page_size,
        );
        let rows: Vec<(i64,)> = sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
            .fetch_all(&pool)
            .await
            .expect("page query");
        assert_eq!(rows.len() as u64, page_size, "page {} size mismatch", page);
        for (v,) in rows {
            assert!(
                v > last_value,
                "pagination order violated: {} <= {}",
                v,
                last_value
            );
            last_value = v;
            total_fetched += 1;
        }
    }
    assert_eq!(total_fetched, 1000);

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_sql_injection_protection() {
    let pool = setup_pool().await;
    let table = unique_table("t_inj");
    create_test_table(&pool, &table).await;

    let sql = format!(
        "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("alice")
        .bind(1i64)
        .bind("x")
        .execute(&pool)
        .await
        .expect("insert");

    // 恶意输入
    let malicious = "alice' OR '1'='1";
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let escaped = dialect.escape_string(malicious);

    let sql = format!(
        "SELECT COUNT(*) FROM `{}` WHERE name = '{}'",
        table, escaped
    );
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "escaped malicious input should match nothing");

    // 对比：不转义会注入
    let unescaped_sql = format!(
        "SELECT COUNT(*) FROM `{}` WHERE name = '{}'",
        table, malicious
    );
    let (count_unescaped,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(unescaped_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count_unescaped, 1, "unescaped input should be injectable");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_json_operations() {
    let pool = setup_pool().await;
    let table = unique_table("t_json");
    create_test_table(&pool, &table).await;

    // 插入 JSON 数据
    let sql = format!(
        "INSERT INTO `{}` (name, value, data, meta) VALUES (?, ?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("alice")
        .bind(1i64)
        .bind("d1")
        .bind(r#"{"age":30,"city":"shanghai"}"#)
        .execute(&pool)
        .await
        .expect("insert 1");
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("bob")
        .bind(2i64)
        .bind("d2")
        .bind(r#"{"age":25,"city":"beijing"}"#)
        .execute(&pool)
        .await
        .expect("insert 2");

    // 使用方言的 json_extract 构造查询
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let extract_expr = dialect.json_extract("meta", "$.age");
    let sql = format!(
        "SELECT name FROM `{}` WHERE {} > 26 ORDER BY name",
        table, extract_expr
    );
    let rows: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_all(&pool)
        .await
        .expect("json query");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "alice");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_concurrent_8tasks_10k_ops() {
    let pool = setup_pool().await;
    let table = unique_table("t_conc");
    create_test_table(&pool, &table).await;

    // 预填充 10000 条
    let mut tx = pool.begin().await.expect("begin");
    let batch_size = 1000;
    for batch_start in (0..10_000).step_by(batch_size) {
        let batch_end = (batch_start + batch_size).min(10_000);
        let placeholders: Vec<String> = (batch_start..batch_end)
            .map(|_| "(?, ?, ?)".to_string())
            .collect();
        let sql = format!(
            "INSERT INTO `{}` (name, value, data) VALUES {}",
            table,
            placeholders.join(", ")
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
        for i in batch_start..batch_end {
            q = q.bind(format!("u_{}", i)).bind(i as i64).bind("init");
        }
        q.execute(&mut *tx).await.expect("batch insert");
    }
    tx.commit().await.expect("commit");

    // 8 个并发任务，每个 10000 次 UPDATE
    let pool_arc = std::sync::Arc::new(pool);
    let table_arc = std::sync::Arc::new(table);
    let ops_per_task: u64 = 10_000;
    let mut handles = vec![];

    for task_id in 0..8u64 {
        let pool_clone = pool_arc.clone();
        let table_clone = table_arc.clone();
        handles.push(tokio::spawn(async move {
            let mut success = 0u64;
            let mut errors = 0u64;
            for op in 0..ops_per_task {
                let key = (task_id * ops_per_task + op) as i64;
                let sql = format!("UPDATE `{}` SET data = ? WHERE value = ?", table_clone);
                let res = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                    .bind(format!("task_{}_op_{}", task_id, op))
                    .bind(key)
                    .execute(&*pool_clone)
                    .await;
                match res {
                    Ok(_) => success += 1,
                    Err(e) => {
                        errors += 1;
                        eprintln!("task {} op {} error: {}", task_id, op, e);
                    }
                }
            }
            (task_id, success, errors)
        }));
    }

    let mut total_success = 0u64;
    let mut total_errors = 0u64;
    for h in handles {
        let (task_id, success, errors) = h.await.expect("task join");
        println!("task {} success={} errors={}", task_id, success, errors);
        total_success += success;
        total_errors += errors;
    }
    assert_eq!(
        total_success,
        8 * ops_per_task,
        "all 8 tasks * 10k ops should succeed"
    );
    assert_eq!(total_errors, 0);

    drop_table(&pool_arc, &table_arc).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_savepoint_nested() {
    let pool = setup_pool().await;
    let table = unique_table("t_sp");
    create_test_table(&pool, &table).await;

    let mut tx = pool.begin().await.expect("begin");
    let sql = format!(
        "INSERT INTO `{}` (name, value, data) VALUES (?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("outer")
        .bind(1i64)
        .bind("o")
        .execute(&mut *tx)
        .await
        .expect("outer insert");

    // SAVEPOINT 命令在 MySQL prepared statement 协议下不被支持（错误 1295），
    // 必须使用 sqlx::raw_sql() 走非 prepared 路径执行。
    sqlx::raw_sql(sqlx::AssertSqlSafe("SAVEPOINT sp1"))
        .execute(&mut *tx)
        .await
        .expect("sp1");
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("inner1")
        .bind(2i64)
        .bind("i1")
        .execute(&mut *tx)
        .await
        .expect("inner1 insert");
    sqlx::raw_sql(sqlx::AssertSqlSafe("ROLLBACK TO SAVEPOINT sp1"))
        .execute(&mut *tx)
        .await
        .expect("rollback sp1");
    sqlx::raw_sql(sqlx::AssertSqlSafe("RELEASE SAVEPOINT sp1"))
        .execute(&mut *tx)
        .await
        .expect("release sp1");

    sqlx::raw_sql(sqlx::AssertSqlSafe("SAVEPOINT sp2"))
        .execute(&mut *tx)
        .await
        .expect("sp2");
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .bind("inner2")
        .bind(3i64)
        .bind("i2")
        .execute(&mut *tx)
        .await
        .expect("inner2 insert");
    sqlx::raw_sql(sqlx::AssertSqlSafe("RELEASE SAVEPOINT sp2"))
        .execute(&mut *tx)
        .await
        .expect("release sp2");

    tx.commit().await.expect("commit");

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2, "should have outer + inner2 (inner1 rolled back)");

    let names_sql = format!("SELECT name FROM `{}` ORDER BY id", table);
    let names: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(names_sql.as_str()))
        .fetch_all(&pool)
        .await
        .unwrap();
    let names: Vec<String> = names.into_iter().map(|(n,)| n).collect();
    assert_eq!(names, vec!["outer".to_string(), "inner2".to_string()]);

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_value_to_param_roundtrip() {
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let pool = setup_pool().await;
    let table = unique_table("t_vp");
    create_test_table(&pool, &table).await;

    // 使用 Value::to_param 生成 SQL 字面量插入
    let values: Vec<Value> = vec![
        Value::I64(42),
        Value::String("hello world".to_string()),
        Value::String("with'quote".to_string()),
        Value::String("with`backtick".to_string()),
        Value::Bool(true),
        Value::F64(2.5),
    ];

    for (i, v) in values.iter().enumerate() {
        let name_value = Value::String(format!("row_{}", i));
        let name_param = name_value.to_param();
        let data_str = match v {
            Value::Bool(b) => {
                if *b {
                    "1".to_string()
                } else {
                    "0".to_string()
                }
            }
            Value::I64(n) => n.to_string(),
            Value::F64(f) => format!("{:.6}", f),
            Value::String(s) => format!("'{}'", dialect.escape_string(s)),
            _ => v.to_param().into_owned(),
        };
        let sql = format!(
            "INSERT INTO `{}` (name, value, data) VALUES ({}, {}, {})",
            table, name_param, i as i64, data_str
        );
        sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .execute(&pool)
            .await
            .expect("insert value");
    }

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count as usize, values.len());

    drop_table(&pool, &table).await;
}

// =============================================================================
// Upsert 集成测试（MySQL ON DUPLICATE KEY UPDATE）
// =============================================================================

struct DummyModel;

impl Model for DummyModel {
    type PrimaryKey = i64;
    fn table_name() -> &'static str {
        "dummy"
    }
    fn pk(&self) -> Self::PrimaryKey {
        0
    }
    fn set_pk(&mut self, _pk: Self::PrimaryKey) {}
}

impl ModelExt for DummyModel {
    fn columns() -> Vec<&'static str> {
        vec!["id", "name", "age", "email"]
    }
    fn fillable() -> Vec<&'static str> {
        vec!["name", "age", "email"]
    }
    fn guarded() -> Vec<&'static str> {
        vec!["id"]
    }
    fn hidden() -> Vec<&'static str> {
        vec![]
    }
    fn relations() -> HashMap<&'static str, sz_orm_core::Relation> {
        HashMap::new()
    }
    fn fill(&mut self, _data: HashMap<String, Value>) {}
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({})
    }
}

/// 构造一行 upsert 测试数据
fn row_for_upsert(id: i64, name: &str, age: i32, email: &str) -> HashMap<String, Value> {
    let mut row = HashMap::new();
    row.insert("id".to_string(), Value::I64(id));
    row.insert("name".to_string(), Value::String(name.to_string()));
    row.insert("age".to_string(), Value::I32(age));
    row.insert("email".to_string(), Value::String(email.to_string()));
    row
}

/// 创建 upsert 测试表（含主键 id + 唯一约束 name）
async fn create_upsert_table(pool: &MySqlPool, table: &str) {
    let sql = format!(
        "CREATE TABLE `{}` (
            id    BIGINT NOT NULL PRIMARY KEY,
            name  VARCHAR(255) NOT NULL UNIQUE,
            age   INT NOT NULL,
            email VARCHAR(255)
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .execute(pool)
        .await
        .expect("create upsert table");
}

/// 将 Value 绑定到 sqlx MySQL 查询
fn bind_value_mysql<'q>(
    q: sqlx::query::Query<'q, sqlx::MySql, sqlx::mysql::MySqlArguments>,
    v: &'q Value,
) -> sqlx::query::Query<'q, sqlx::MySql, sqlx::mysql::MySqlArguments> {
    match v {
        Value::I32(n) => q.bind(n),
        Value::I64(n) => q.bind(n),
        Value::U32(n) => q.bind(*n as i64),
        Value::U64(n) => q.bind(i64::try_from(*n).expect("u64 exceeds i64")),
        Value::F64(f) => q.bind(f),
        Value::Bool(b) => q.bind(b),
        Value::String(s) => q.bind(s.as_str()),
        Value::Null => q.bind(None::<String>),
        _ => q.bind(v.to_param().to_string()),
    }
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_upsert_basic_insert_path() {
    let pool = setup_pool().await;
    let table = unique_table("t_ups_bi");
    create_upsert_table(&pool, &table).await;

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect).table(&table);

    let rows = vec![row_for_upsert(1, "Alice", 30, "alice@t.com")];
    let (sql, params) = builder
        .build_batch_upsert_with_params(&rows, &["id"], &[])
        .expect("build upsert sql");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    q.execute(&pool).await.expect("execute upsert insert");

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1, "首次 upsert 应插入 1 行");

    let sel = format!("SELECT name, age, email FROM `{}` WHERE id = 1", table);
    let (name, age, email): (String, i64, String) =
        sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(name, "Alice");
    assert_eq!(age, 30);
    assert_eq!(email, "alice@t.com");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_upsert_conflict_update_path() {
    let pool = setup_pool().await;
    let table = unique_table("t_ups_cu");
    create_upsert_table(&pool, &table).await;

    let ins = format!(
        "INSERT INTO `{}` (id, name, age, email) VALUES (?, ?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(ins.as_str()))
        .bind(1i64)
        .bind("Alice")
        .bind(30i32)
        .bind("alice@old.com")
        .execute(&pool)
        .await
        .expect("seed insert");

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect).table(&table);

    let rows = vec![row_for_upsert(1, "Alice", 31, "alice@new.com")];
    let (sql, params) = builder
        .build_batch_upsert_with_params(&rows, &["id"], &[])
        .expect("build upsert sql");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    q.execute(&pool).await.expect("execute upsert update");

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1, "冲突时应更新而非插入新行");

    let sel = format!("SELECT age, email FROM `{}` WHERE id = 1", table);
    let (age, email): (i64, String) = sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(age, 31, "age 应被更新");
    assert_eq!(email, "alice@new.com", "email 应被更新");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_upsert_batch_mixed_insert_update() {
    let pool = setup_pool().await;
    let table = unique_table("t_ups_mx");
    create_upsert_table(&pool, &table).await;

    let ins = format!(
        "INSERT INTO `{}` (id, name, age, email) VALUES (?, ?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(ins.as_str()))
        .bind(1i64)
        .bind("Alice")
        .bind(30i32)
        .bind("alice@old.com")
        .execute(&pool)
        .await
        .expect("seed");

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect).table(&table);

    let rows = vec![
        row_for_upsert(1, "Alice", 31, "alice@new.com"),
        row_for_upsert(2, "Bob", 25, "bob@t.com"),
        row_for_upsert(3, "Carol", 28, "carol@t.com"),
    ];
    let (sql, params) = builder
        .build_batch_upsert_with_params(&rows, &["id"], &[])
        .expect("build upsert sql");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    q.execute(&pool).await.expect("execute batch upsert");

    let count_sql = format!("SELECT COUNT(*) FROM `{}`", table);
    let (count,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 3, "应有 3 行（1 更新 + 2 新增）");

    let sel = format!("SELECT age FROM `{}` WHERE id = 1", table);
    let (age,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(age, 31, "id=1 的 age 应被更新为 31");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_upsert_specific_update_columns_only() {
    let pool = setup_pool().await;
    let table = unique_table("t_ups_sc");
    create_upsert_table(&pool, &table).await;

    let ins = format!(
        "INSERT INTO `{}` (id, name, age, email) VALUES (?, ?, ?, ?)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(ins.as_str()))
        .bind(1i64)
        .bind("Alice")
        .bind(30i32)
        .bind("alice@old.com")
        .execute(&pool)
        .await
        .expect("seed");

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect).table(&table);

    let rows = vec![row_for_upsert(1, "Alice-Changed", 99, "alice@ignored.com")];
    let (sql, params) = builder
        .build_batch_upsert_with_params(&rows, &["id"], &["age"])
        .expect("build upsert sql");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    q.execute(&pool)
        .await
        .expect("execute upsert specific cols");

    let sel = format!("SELECT name, age, email FROM `{}` WHERE id = 1", table);
    let (name, age, email): (String, i64, String) =
        sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(name, "Alice", "name 不应被更新（不在 update_columns 中）");
    assert_eq!(age, 99, "age 应被更新");
    assert_eq!(
        email, "alice@old.com",
        "email 不应被更新（不在 update_columns 中）"
    );

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_upsert_null_value_handling() {
    let pool = setup_pool().await;
    let table = unique_table("t_ups_nl");
    create_upsert_table(&pool, &table).await;

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect).table(&table);

    let mut row = row_for_upsert(1, "Alice", 30, "");
    row.insert("email".to_string(), Value::Null);
    let (sql, params) = builder
        .build_batch_upsert_with_params(&[row], &["id"], &[])
        .expect("build upsert sql");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    q.execute(&pool).await.expect("execute upsert with null");

    let sel = format!("SELECT email FROM `{}` WHERE id = 1", table);
    let (email,): (Option<String>,) = sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(email.is_none(), "email 应为 NULL");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_upsert_unicode_and_special_chars() {
    let pool = setup_pool().await;
    let table = unique_table("t_ups_un");
    create_upsert_table(&pool, &table).await;

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect).table(&table);

    let rows = vec![row_for_upsert(
        1,
        "张三-汉字",
        30,
        "test'with`special\"chars",
    )];
    let (sql, params) = builder
        .build_batch_upsert_with_params(&rows, &["id"], &[])
        .expect("build upsert sql");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    q.execute(&pool)
        .await
        .expect("execute upsert unicode/special");

    let sel = format!("SELECT name, email FROM `{}` WHERE id = 1", table);
    let (name, email): (String, String) = sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "张三-汉字", "Unicode 名字应正确存储");
    assert_eq!(
        email, "test'with`special\"chars",
        "特殊字符应通过参数化查询正确存储"
    );

    drop_table(&pool, &table).await;
}

// ============================================================================
// P2-3：锁查询集成测试（TASK-031）
// ============================================================================

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_lock_for_update_basic() {
    let pool = setup_pool().await;
    let table = unique_table("t_lock_fu");
    create_test_table(&pool, &table).await;

    // 插入一条测试数据
    let insert_sql = format!("INSERT INTO `{}` (name, value) VALUES (?, ?)", table);
    sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
        .bind("Alice")
        .bind(100i64)
        .execute(&pool)
        .await
        .expect("insert test data");

    // 使用 FOR UPDATE 锁查询
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .where_eq("name", Value::String("Alice".to_string()))
        .lock_for_update()
        .expect("lock_for_update should succeed on MySQL");

    let (sql, params) = builder.build_select_with_params();
    assert!(
        sql.contains("FOR UPDATE"),
        "SQL 应包含 FOR UPDATE 子句: {}",
        sql
    );

    // 执行查询（在事务中）
    let mut tx = pool.begin().await.expect("begin transaction");
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    let rows: Vec<sqlx::mysql::MySqlRow> =
        q.fetch_all(&mut *tx).await.expect("execute locked select");

    assert_eq!(rows.len(), 1, "应返回 1 行");
    let name: String = rows[0].get(1);
    assert_eq!(name, "Alice", "名字应匹配");

    tx.commit().await.expect("commit transaction");
    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_lock_shared_basic() {
    let pool = setup_pool().await;
    let table = unique_table("t_lock_sh");
    create_test_table(&pool, &table).await;

    let insert_sql = format!("INSERT INTO `{}` (name, value) VALUES (?, ?)", table);
    sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
        .bind("Bob")
        .bind(200i64)
        .execute(&pool)
        .await
        .expect("insert test data");

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .where_eq("name", Value::String("Bob".to_string()))
        .lock_shared()
        .expect("lock_shared should succeed on MySQL");

    let (sql, params) = builder.build_select_with_params();
    assert!(
        sql.contains("LOCK IN SHARE MODE"),
        "SQL 应包含 LOCK IN SHARE MODE 子句: {}",
        sql
    );

    let mut tx = pool.begin().await.expect("begin transaction");
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    let rows: Vec<sqlx::mysql::MySqlRow> = q
        .fetch_all(&mut *tx)
        .await
        .expect("execute shared lock select");

    assert_eq!(rows.len(), 1, "应返回 1 行");
    tx.commit().await.expect("commit transaction");
    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_lock_with_limit() {
    let pool = setup_pool().await;
    let table = unique_table("t_lock_lim");
    create_test_table(&pool, &table).await;

    // 插入多条数据
    for i in 0..5 {
        let insert_sql = format!("INSERT INTO `{}` (name, value) VALUES (?, ?)", table);
        sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
            .bind(format!("User{}", i))
            .bind((i * 10) as i64)
            .execute(&pool)
            .await
            .expect("insert test data");
    }

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .order_by("id")
        .limit(2)
        .lock_for_update()
        .expect("lock_for_update should succeed");

    let (sql, params) = builder.build_select_with_params();
    assert!(sql.contains("LIMIT 2"), "应包含 LIMIT 子句");
    assert!(sql.contains("FOR UPDATE"), "应包含 FOR UPDATE 子句");

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    let rows: Vec<sqlx::mysql::MySqlRow> = q
        .fetch_all(&pool)
        .await
        .expect("execute locked select with limit");

    assert_eq!(rows.len(), 2, "应返回 2 行");
    drop_table(&pool, &table).await;
}

// ============================================================================
// P2-4：INSERT OR IGNORE 集成测试（TASK-031）
// ============================================================================

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_insert_or_ignore_duplicate() {
    let pool = setup_pool().await;
    let table = unique_table("t_ins_ign");
    // M1-T3 修复：name 列添加 UNIQUE 约束，使 INSERT IGNORE 能正确忽略重复
    let create_sql = format!(
        "CREATE TABLE `{}` (id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL UNIQUE, value BIGINT NULL, data TEXT NULL, meta JSON NULL)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(create_sql.as_str()))
        .execute(&pool)
        .await
        .expect("create table with UNIQUE name");

    // 插入第一条数据
    let insert_sql = format!("INSERT INTO `{}` (name, value) VALUES (?, ?)", table);
    sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
        .bind("Alice")
        .bind(100i64)
        .execute(&pool)
        .await
        .expect("insert first row");

    // 再次插入相同数据（会触发主键冲突）
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .insert_or_ignore();

    let mut data2 = HashMap::new();
    data2.insert("name".to_string(), Value::String("Alice".to_string()));
    data2.insert("value".to_string(), Value::I64(200)); // 不同的 value

    let (sql, params) = builder.build_insert_with_params(&data2);
    assert!(
        sql.contains("INSERT IGNORE INTO"),
        "SQL 应包含 INSERT IGNORE INTO: {}",
        sql
    );

    // 执行 INSERT IGNORE（不应报错）
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    let result = q.execute(&pool).await.expect("INSERT IGNORE 不应报错");

    assert_eq!(
        result.rows_affected(),
        0,
        "重复插入应被忽略，affected_rows 应为 0"
    );

    // 验证原始数据未被修改
    let sel = format!("SELECT value FROM `{}` WHERE name = 'Alice'", table);
    let (value,): (Option<i64>,) = sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(value, Some(100), "原始 value 不应被修改");

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306"]
async fn test_mysql_insert_or_ignore_new_row() {
    let pool = setup_pool().await;
    let table = unique_table("t_ins_new");
    create_test_table(&pool, &table).await;

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let builder = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .insert_or_ignore();

    let mut data = HashMap::new();
    data.insert("name".to_string(), Value::String("NewUser".to_string()));
    data.insert("value".to_string(), Value::I64(999));

    let (sql, params) = builder.build_insert_with_params(&data);

    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
    for v in &params {
        q = bind_value_mysql(q, v);
    }
    let result = q.execute(&pool).await.expect("INSERT IGNORE 新行应成功");

    assert_eq!(
        result.rows_affected(),
        1,
        "新行插入应成功，affected_rows 应为 1"
    );

    // 验证数据已插入
    let sel = format!("SELECT value FROM `{}` WHERE name = 'NewUser'", table);
    let (value,): (Option<i64>,) = sqlx::query_as(sqlx::AssertSqlSafe(sel.as_str()))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(value, Some(999), "新插入的 value 应正确");

    drop_table(&pool, &table).await;
}

// ============================================================================
// OWASP A01/A03 真实 DB 行为断言（2026-10-28 架构评测 P1-5，SDET ROI-6 闭环）
// 历史缺口：OWASP 测试只断言 SQL 文本形态，无"真实 DB 执行后"的行为断言。
// ============================================================================

/// 建带租户列的表（A01 越权用例）
async fn create_tenant_table_mysql(pool: &MySqlPool, table: &str) {
    let sql = format!(
        "CREATE TABLE `{}` (id BIGINT AUTO_INCREMENT PRIMARY KEY, \
         tenant_id BIGINT NOT NULL, name VARCHAR(255) NOT NULL)",
        table
    );
    sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
        .execute(pool)
        .await
        .expect("create tenant table");
}

/// 执行参数化 SELECT（复用 bind_value_mysql），返回全部行
async fn fetch_scoped_rows_mysql(
    pool: &MySqlPool,
    sql: &str,
    params: &[Value],
) -> Vec<sqlx::mysql::MySqlRow> {
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for v in params {
        q = bind_value_mysql(q, v);
    }
    q.fetch_all(pool).await.expect("scoped select")
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306（OWASP A01 行为断言）"]
async fn owasp_a01_tenant_scoping_returns_empty_set_on_cross_tenant() {
    // A01 验收：越权查询（以租户 1 的作用域触碰租户 2 的行）必须返回**空集**，
    // 而非"不报错但返回他人数据"。过滤只允许参数化 where（AGENTS 铁律 2）。
    let pool = setup_pool().await;
    let table = unique_table("t_owasp_a01");
    create_tenant_table_mysql(&pool, &table).await;

    for (tenant, name) in [(1i64, "t1_row"), (2i64, "t2_row")] {
        let insert_sql = format!("INSERT INTO `{}` (tenant_id, name) VALUES (?, ?)", table);
        sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
            .bind(tenant)
            .bind(name)
            .execute(&pool)
            .await
            .expect("insert tenant rows");
    }

    // 租户 1 作用域：只能看到自己的行
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let (sql, params) = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .where_eq("tenant_id", Value::I64(1))
        .build_select_with_params();
    let rows = fetch_scoped_rows_mysql(&pool, &sql, &params).await;
    assert_eq!(rows.len(), 1, "租户 1 作用域应只返回自己的 1 行");
    let own_name: String = rows[0].get("name");
    assert_eq!(own_name, "t1_row");

    // 越权模拟：租户 1 作用域下按名取租户 2 的行 → 必须空集
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let (sql, params) = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .where_eq("tenant_id", Value::I64(1))
        .where_eq("name", Value::String("t2_row".to_string()))
        .build_select_with_params();
    let rows = fetch_scoped_rows_mysql(&pool, &sql, &params).await;
    assert_eq!(
        rows.len(),
        0,
        "越权访问租户 2 的行必须返回空集（OWASP A01 真实 DB 行为）"
    );

    drop_table(&pool, &table).await;
}

#[tokio::test]
#[ignore = "需要 MySQL 9.6.0 运行于 127.0.0.1:3306（OWASP A03 行为断言）"]
async fn owasp_a03_injection_payload_via_parameter_is_inert() {
    // A03 验收：注入 payload 经绑定参数时是**惰性字面量**——
    // ① 恒真 payload 不放大结果集；② 堆叠 DROP payload 不执行；③ payload 可按字面量往返。
    let pool = setup_pool().await;
    let table = unique_table("t_owasp_a03");
    create_test_table(&pool, &table).await;

    let insert_sql = format!("INSERT INTO `{}` (name, value) VALUES (?, ?)", table);
    for name in ["Alice", "Bob"] {
        sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
            .bind(name)
            .bind(1i64)
            .execute(&pool)
            .await
            .expect("insert seed rows");
    }

    // ① 恒真 payload 作为参数 → 0 行（不是全表 2 行）
    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let (sql, params) = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .where_eq("name", Value::String("' OR '1'='1".to_string()))
        .build_select_with_params();
    let rows = fetch_scoped_rows_mysql(&pool, &sql, &params).await;
    assert_eq!(
        rows.len(),
        0,
        "恒真 payload 作为绑定参数必须按字面量匹配（0 行），不得全表返回"
    );

    // ②③ 堆叠 DROP payload：入库为字面量 → 精确参数匹配往返 → 表未被删
    let payload = format!("x'; DROP TABLE `{}`; --", table);
    sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
        .bind(&payload)
        .bind(2i64)
        .execute(&pool)
        .await
        .expect("insert payload row");

    let dialect = get_dialect(DbType::MySQL).expect("mysql dialect");
    let (sql, params) = QueryBuilder::<DummyModel>::new(dialect)
        .table(&table)
        .where_eq("name", Value::String(payload.clone()))
        .build_select_with_params();
    let rows = fetch_scoped_rows_mysql(&pool, &sql, &params).await;
    assert_eq!(rows.len(), 1, "payload 应作为普通字面量精确匹配到 1 行");

    let count_sql = format!("SELECT COUNT(*) AS c FROM `{}`", table);
    let row = sqlx::query(sqlx::AssertSqlSafe(count_sql.as_str()))
        .fetch_one(&pool)
        .await
        .expect("count after payload");
    let count: i64 = row.get("c");
    assert_eq!(
        count, 3,
        "堆叠 DROP payload 不得执行（表仍应有 3 行），实际 {} 行",
        count
    );

    drop_table(&pool, &table).await;
}
