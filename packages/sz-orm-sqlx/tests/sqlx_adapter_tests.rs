//! sqlx 适配器单元测试（使用 SQLite 内存数据库，无需外部 DB）

use std::collections::HashMap;
use std::sync::Arc;
use sz_orm_core::Value;
use sz_orm_core::{ConnectionFactory, Pool, PoolConfigBuilder};
use sz_orm_sqlx::{SqlitePoolHandle, SqlxSqliteConnectionFactory};

async fn setup_sqlite_pool() -> Arc<SqlitePoolHandle> {
    let pool = SqlitePoolHandle::connect("sqlite::memory:")
        .await
        .expect("sqlite memory connect failed");
    Arc::new(pool)
}

async fn setup_sqlite_factory() -> Arc<SqlxSqliteConnectionFactory> {
    let pool = setup_sqlite_pool().await;
    Arc::new(SqlxSqliteConnectionFactory::new(pool))
}

// P0-F05（2026-11-30 生产就绪整改）：SQLite 解码错误不得静默转 NULL。
// INTEGER 列存入不可解析文本时，query/query_values/query_stream 各路径
// 必须返回 Err（sqlx ColumnDecodeError），而不是 Ok(Value::Null)。
#[tokio::test]
async fn sqlite_type_decode_error_is_not_null() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_bad_decode (v INTEGER NOT NULL)")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_bad_decode (v) VALUES ('not-an-integer')")
        .await
        .unwrap();

    let decoded = conn.query("SELECT v FROM t_bad_decode").await;
    assert!(
        decoded.is_err(),
        "decode error must propagate, not become NULL"
    );
}

#[tokio::test]
async fn sqlite_query_values_decode_error_is_not_null() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_bad_decode_v (v INTEGER NOT NULL)")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_bad_decode_v (v) VALUES ('not-an-integer')")
        .await
        .unwrap();

    let decoded = conn.query_values("SELECT v FROM t_bad_decode_v").await;
    assert!(
        decoded.is_err(),
        "query_values decode error must propagate, not become NULL"
    );
}

#[tokio::test]
async fn sqlite_decode_error_surfaces_through_pool() {
    let pool = Pool::new(
        PoolConfigBuilder::new().build().unwrap(),
        setup_sqlite_factory().await,
    )
    .expect("pool");
    {
        let mut conn = pool.acquire().await.expect("acquire");
        conn.execute("CREATE TABLE t_bad_decode_p (v INTEGER NOT NULL)")
            .await
            .unwrap();
        conn.execute("INSERT INTO t_bad_decode_p (v) VALUES ('nope')")
            .await
            .unwrap();
    }

    let rows = pool
        .query_with_timeout("SELECT v FROM t_bad_decode_p")
        .await;
    assert!(
        rows.is_err(),
        "pool query path must surface decode errors, got {:?}",
        rows
    );
}

#[tokio::test]
async fn test_sqlx_adapter_basic_connect() {
    let pool = SqlitePoolHandle::connect("sqlite::memory:").await;
    assert!(pool.is_ok(), "sqlite memory should connect");
}

#[tokio::test]
async fn test_sqlx_adapter_factory_create() {
    let factory = setup_sqlite_factory().await;
    let conn = factory.create().await;
    assert!(conn.is_ok(), "factory.create should succeed");
    let conn = conn.unwrap();
    assert!(conn.is_connected(), "new connection should be connected");
}

#[tokio::test]
async fn test_sqlx_adapter_execute_create_table() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    let result = conn
        .execute("CREATE TABLE test_adapt (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .await;
    assert!(result.is_ok(), "create table should succeed");
    assert_eq!(result.unwrap(), 0, "DDL rows_affected should be 0");
}

#[tokio::test]
async fn test_sqlx_adapter_insert_and_query() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE test_iq (id INTEGER PRIMARY KEY, name TEXT, value INTEGER)")
        .await
        .unwrap();
    conn.execute("INSERT INTO test_iq (id, name, value) VALUES (1, 'alice', 100)")
        .await
        .unwrap();
    conn.execute("INSERT INTO test_iq (id, name, value) VALUES (2, 'bob', 200)")
        .await
        .unwrap();

    let rows = conn
        .query("SELECT id, name, value FROM test_iq ORDER BY id")
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].get("name"),
        Some(&Value::String("alice".to_string()))
    );
    assert_eq!(rows[1].get("name"), Some(&Value::String("bob".to_string())));
}

#[tokio::test]
async fn test_sqlx_adapter_transaction_commit() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE test_tc (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();

    conn.begin_transaction().await.unwrap();
    conn.execute("INSERT INTO test_tc (id, name) VALUES (1, 'tx_commit')")
        .await
        .unwrap();
    conn.commit().await.unwrap();

    let rows = conn.query("SELECT * FROM test_tc").await.unwrap();
    assert_eq!(rows.len(), 1, "row should persist after commit");
}

#[tokio::test]
async fn test_sqlx_adapter_transaction_rollback() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE test_tr (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();

    conn.begin_transaction().await.unwrap();
    conn.execute("INSERT INTO test_tr (id, name) VALUES (1, 'tx_rollback')")
        .await
        .unwrap();
    conn.rollback().await.unwrap();

    let rows = conn.query("SELECT * FROM test_tr").await.unwrap();
    assert_eq!(rows.len(), 0, "row should be rolled back");
}

#[tokio::test]
async fn test_sqlx_adapter_double_begin_fails() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.begin_transaction().await.unwrap();
    let result = conn.begin_transaction().await;
    assert!(result.is_err(), "double begin should fail");
    conn.rollback().await.unwrap();
}

#[tokio::test]
async fn test_sqlx_adapter_commit_without_begin() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    // commit without begin should be no-op (success)
    let result = conn.commit().await;
    assert!(
        result.is_ok(),
        "commit without begin should succeed (no-op)"
    );
}

#[tokio::test]
async fn test_sqlx_adapter_rollback_without_begin() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    let result = conn.rollback().await;
    assert!(
        result.is_ok(),
        "rollback without begin should succeed (no-op)"
    );
}

#[tokio::test]
async fn test_sqlx_adapter_ping() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    assert!(
        conn.ping().await,
        "ping should return true on healthy connection"
    );
}

#[tokio::test]
async fn test_sqlx_adapter_close() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.close().await.unwrap();
    assert!(
        !conn.is_connected(),
        "connection should be marked disconnected after close"
    );
    // operations after close should fail
    let result = conn.execute("SELECT 1").await;
    assert!(result.is_err(), "execute after close should fail");
}

#[tokio::test]
async fn test_sqlx_adapter_savepoint() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE test_sp (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();

    conn.begin_transaction().await.unwrap();
    conn.execute("INSERT INTO test_sp (id, name) VALUES (1, 'before_sp')")
        .await
        .unwrap();
    conn.execute("SAVEPOINT sp1").await.unwrap();
    conn.execute("INSERT INTO test_sp (id, name) VALUES (2, 'after_sp')")
        .await
        .unwrap();
    conn.execute("ROLLBACK TO sp1").await.unwrap();
    conn.execute("RELEASE sp1").await.unwrap();
    conn.commit().await.unwrap();

    let rows = conn
        .query("SELECT * FROM test_sp ORDER BY id")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "only row before savepoint should remain");
    assert_eq!(
        rows[0].get("name"),
        Some(&Value::String("before_sp".to_string()))
    );
}

#[tokio::test]
async fn test_sqlx_adapter_with_sz_orm_pool() {
    // 端到端测试：sz-orm-core 的 Pool 使用 sqlx 适配器
    let pool_handle = SqlitePoolHandle::connect("sqlite::memory:").await.unwrap();
    let factory = Arc::new(SqlxSqliteConnectionFactory::new(Arc::new(pool_handle)));
    let config = PoolConfigBuilder::new()
        .max_size(5)
        .min_idle(0)
        .acquire_timeout(5)
        .build()
        .unwrap();
    let pool = sz_orm_core::Pool::new(config, factory).unwrap();

    let mut conn = pool.acquire().await.unwrap();
    conn.execute("CREATE TABLE test_pool (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();
    conn.execute("INSERT INTO test_pool (id, name) VALUES (1, 'via_pool')")
        .await
        .unwrap();
    pool.release(conn).await;

    let mut conn2 = pool.acquire().await.unwrap();
    let rows = conn2.query("SELECT * FROM test_pool").await.unwrap();
    assert_eq!(rows.len(), 1);
    pool.release(conn2).await;
}

#[tokio::test]
async fn test_sqlx_adapter_concurrent_pool() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let pool_handle = Arc::new(SqlitePoolHandle::connect("sqlite::memory:").await.unwrap());

    // 先建表
    {
        let factory = SqlxSqliteConnectionFactory::new(pool_handle.clone());
        let mut conn = factory.create().await.unwrap();
        conn.execute("CREATE TABLE test_conc (id INTEGER PRIMARY KEY, value INTEGER)")
            .await
            .unwrap();
    }

    let factory = Arc::new(SqlxSqliteConnectionFactory::new(pool_handle));
    let config = PoolConfigBuilder::new()
        .max_size(5)
        .min_idle(0)
        .acquire_timeout(5)
        .build()
        .unwrap();
    let pool: &'static sz_orm_core::Pool =
        Box::leak(Box::new(sz_orm_core::Pool::new(config, factory).unwrap()));

    let success_count = Arc::new(AtomicU32::new(0));
    let mut handles = Vec::new();
    for i in 0..10u32 {
        let sc = success_count.clone();
        handles.push(tokio::spawn(async move {
            if let Ok(mut conn) = pool.acquire().await {
                let sql = format!(
                    "INSERT INTO test_conc (id, value) VALUES ({}, {})",
                    i,
                    i * 10
                );
                if conn.execute(&sql).await.is_ok() {
                    sc.fetch_add(1, Ordering::SeqCst);
                }
                pool.release(conn).await;
            }
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    assert_eq!(
        success_count.load(Ordering::SeqCst),
        10,
        "all 10 concurrent inserts should succeed"
    );
}

#[tokio::test]
async fn test_sqlx_adapter_null_values() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE test_null (id INTEGER PRIMARY KEY, name TEXT, opt INTEGER)")
        .await
        .unwrap();
    conn.execute("INSERT INTO test_null (id, name, opt) VALUES (1, 'with_null', NULL)")
        .await
        .unwrap();
    conn.execute("INSERT INTO test_null (id, name, opt) VALUES (2, 'with_val', 42)")
        .await
        .unwrap();

    let rows = conn
        .query("SELECT id, name, opt FROM test_null ORDER BY id")
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get("opt"), Some(&Value::Null));
    assert_eq!(rows[1].get("opt"), Some(&Value::I64(42)));
}

#[tokio::test]
async fn test_sqlx_adapter_error_handling() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    // syntax error
    let result = conn.execute("INVALID SQL STATEMENT").await;
    assert!(result.is_err(), "invalid SQL should return error");
    // query non-existent table
    let result = conn.query("SELECT * FROM nonexistent_table").await;
    assert!(result.is_err(), "query on non-existent table should fail");
}

// ===================== 参数绑定（execute_with_params / query_with_params）测试 =====================

#[tokio::test]
async fn test_sqlx_sqlite_execute_with_params_insert() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_param (id INTEGER PRIMARY KEY, name TEXT, age INTEGER)")
        .await
        .unwrap();

    // 使用参数绑定 INSERT
    let affected = conn
        .execute_with_params(
            "INSERT INTO t_param (id, name, age) VALUES (?, ?, ?)",
            &[
                Value::I64(1),
                Value::String("alice".to_string()),
                Value::I32(30),
            ],
        )
        .await
        .expect("execute_with_params INSERT should succeed");
    assert_eq!(affected, 1, "should insert 1 row");

    let rows = conn
        .query("SELECT id, name, age FROM t_param")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("name"),
        Some(&Value::String("alice".to_string()))
    );
    // SQLite 将所有 INTEGER 存为 i64
    assert_eq!(rows[0].get("age"), Some(&Value::I64(30)));
}

#[tokio::test]
async fn test_sqlx_sqlite_query_with_params_select_where_in() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_qin (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_qin (id, name) VALUES (1, 'a')")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_qin (id, name) VALUES (2, 'b')")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_qin (id, name) VALUES (3, 'c')")
        .await
        .unwrap();

    // 使用参数绑定 SELECT ... WHERE id IN (?, ?)
    let rows = conn
        .query_with_params(
            "SELECT id, name FROM t_qin WHERE id IN (?, ?) ORDER BY id",
            &[Value::I64(1), Value::I64(3)],
        )
        .await
        .expect("query_with_params SELECT should succeed");
    assert_eq!(rows.len(), 2, "should match 2 rows (ids 1 and 3)");
    assert_eq!(rows[0].get("name"), Some(&Value::String("a".to_string())));
    assert_eq!(rows[1].get("name"), Some(&Value::String("c".to_string())));
}

#[tokio::test]
async fn test_sqlx_sqlite_query_with_params_prevents_sql_injection() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_inj (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_inj (id, name) VALUES (1, 'safe')")
        .await
        .unwrap();

    // 尝试通过参数值注入 SQL（应被 prepared statement 安全处理）
    let malicious = "x' OR '1'='1";
    let rows = conn
        .query_with_params(
            "SELECT id, name FROM t_inj WHERE name = ?",
            &[Value::String(malicious.to_string())],
        )
        .await
        .expect("query_with_params with malicious input should not error");
    // 无匹配行（恶意字符串未匹配到任何记录，且未触发 SQL 注入）
    assert_eq!(rows.len(), 0, "malicious input should match 0 rows");
}

#[tokio::test]
async fn test_sqlx_sqlite_execute_with_params_update_and_delete() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_ud (id INTEGER PRIMARY KEY, name TEXT)")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_ud (id, name) VALUES (1, 'old')")
        .await
        .unwrap();
    conn.execute("INSERT INTO t_ud (id, name) VALUES (2, 'old')")
        .await
        .unwrap();

    // 参数绑定 UPDATE
    let affected = conn
        .execute_with_params(
            "UPDATE t_ud SET name = ? WHERE id = ?",
            &[Value::String("new".to_string()), Value::I64(1)],
        )
        .await
        .unwrap();
    assert_eq!(affected, 1, "UPDATE should affect 1 row");

    // 参数绑定 DELETE
    let affected = conn
        .execute_with_params("DELETE FROM t_ud WHERE id = ?", &[Value::I64(2)])
        .await
        .unwrap();
    assert_eq!(affected, 1, "DELETE should affect 1 row");

    let rows = conn.query("SELECT id, name FROM t_ud").await.unwrap();
    assert_eq!(rows.len(), 1, "only 1 row should remain");
    assert_eq!(rows[0].get("name"), Some(&Value::String("new".to_string())));
}

#[tokio::test]
async fn test_sqlx_sqlite_execute_with_params_empty_params_fallback() {
    // 空 params 应回退到无参数版本（不报错）
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE t_fb (id INTEGER PRIMARY KEY)")
        .await
        .unwrap();
    let affected = conn
        .execute_with_params("INSERT INTO t_fb (id) VALUES (1)", &[])
        .await
        .expect("empty params should fall back to execute()");
    assert_eq!(affected, 1);
}

#[tokio::test]
async fn test_sqlx_sqlite_query_with_params_value_types() {
    // 覆盖各种 Value 类型的参数绑定
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute(
        "CREATE TABLE t_types (\
         id INTEGER PRIMARY KEY,\
         b BOOLEAN,\
         i INTEGER,\
         r REAL,\
         t TEXT,\
         bl BLOB)",
    )
    .await
    .unwrap();

    conn.execute_with_params(
        "INSERT INTO t_types (id, b, i, r, t, bl) VALUES (?, ?, ?, ?, ?, ?)",
        &[
            Value::I64(1),
            Value::Bool(true),
            Value::I32(42),
            // 使用 1.5 避免触发 clippy::approx_constant (3.14 ≈ PI)
            Value::F64(1.5),
            Value::String("hello".to_string()),
            Value::Bytes(vec![0x41, 0x42, 0x43]),
        ],
    )
    .await
    .expect("insert with various types should succeed");

    let rows = conn
        .query_with_params(
            "SELECT id, b, i, r, t, bl FROM t_types WHERE id = ?",
            &[Value::I64(1)],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("i"), Some(&Value::I64(42)));
    assert_eq!(rows[0].get("t"), Some(&Value::String("hello".to_string())));
}

// 抑制未使用 import 警告（HashMap 在某些 assert 中可用）
#[allow(dead_code)]
fn _suppress_hashmap_warning() -> HashMap<String, Value> {
    HashMap::new()
}

/// 回归测试（2026-09-25 深度检查发现）：流式查询提前弃读 → 毒化连接不得回池
///
/// 缺陷：query_stream 将 PoolConnection 从包装器 take() 出去（self.conn = None），
/// 提前 drop 流后包装器毒化但 connected 仍为 true，回池后下次 acquire 借出即报
/// "connection already closed"。修复后 is_connected 纳入 conn.is_some()，
/// acquire 路径过滤并关闭毒化连接（自愈）。
/// 使用 SQLite 文件库（非 ignored，跨池连接可见；同时作为 is_connected
/// 逻辑的变异测试杀手）。
#[tokio::test]
async fn test_sqlite_stream_abandon_self_heals_on_reacquire() {
    use futures::StreamExt;
    let db_url = format!(
        "sqlite://{}/szorm_stream_leak_{}.db?mode=rwc",
        std::env::temp_dir()
            .display()
            .to_string()
            .replace('\\', "/"),
        std::process::id()
    );
    let db_path = std::env::temp_dir().join(format!("szorm_stream_leak_{}.db", std::process::id()));
    let pool_handle = SqlitePoolHandle::connect(&db_url)
        .await
        .expect("sqlite 文件库连接失败");
    let factory = Arc::new(SqlxSqliteConnectionFactory::new(Arc::new(pool_handle)));
    let config = PoolConfigBuilder::new().max_size(1).build().unwrap();
    let pool = Pool::new(config, factory).unwrap();

    let mut conn = pool.acquire().await.unwrap();
    conn.execute("CREATE TABLE stream_leak (id INTEGER PRIMARY KEY)")
        .await
        .unwrap();
    for i in 0..50i64 {
        conn.execute(&format!("INSERT INTO stream_leak (id) VALUES ({})", i))
            .await
            .unwrap();
    }

    // 读 1 行后提前弃读：PoolConnection 已被 take 出包装器
    {
        let select_sql = "SELECT id FROM stream_leak".to_string();
        let mut stream = conn.query_stream(&select_sql);
        let first = stream.next().await.unwrap().unwrap();
        assert_eq!(first.get("id").and_then(|v| v.as_i64()), Some(0));
        // drop(stream) —— 弃读
    }
    drop(conn); // 毒化包装器经 release 回池

    // 重新 acquire：毒化连接应被过滤关闭，借出的是新建连接
    let mut conn2 = pool.acquire().await.unwrap();
    let rows = conn2
        .query("SELECT COUNT(*) AS cnt FROM stream_leak")
        .await
        .unwrap();
    let cnt = rows[0].get("cnt").and_then(|v| v.as_i64()).unwrap_or(-1);
    assert_eq!(cnt, 50, "重借连接应可正常查询（毒化连接已被过滤关闭）");
    conn2.execute("DROP TABLE stream_leak").await.ok();
    pool.release(conn2).await;
    let _ = std::fs::remove_file(&db_path);
}

/// 回归测试（2026-09-25 深度检查发现）：聚合表达式列不得被 bool 优先回退损坏
///
/// 缺陷：SQLite 表达式列（聚合等）type_info 返回空串 → ColType::Unknown →
/// 回退链 bool 优先 → COUNT(*)=50 解码为 Bool(true) → as_i64() 读出 1
/// （静默读损坏：所有非零整数聚合恒读为 1，0 读为 0，历史测试全是"期望 1"
/// 故从未暴露）。修复后 i64 优先，与 MySQL/PG 臂一致。
#[tokio::test]
async fn test_sqlite_aggregate_expressions_not_corrupted() {
    let factory = setup_sqlite_factory().await;
    let mut conn = factory.create().await.unwrap();
    conn.execute("CREATE TABLE agg_t (id INTEGER PRIMARY KEY, score INTEGER NOT NULL)")
        .await
        .unwrap();
    for i in 0..8i64 {
        conn.execute(&format!(
            "INSERT INTO agg_t (id, score) VALUES ({}, {})",
            i,
            i * 10
        ))
        .await
        .unwrap();
    }

    let rows = conn
        .query("SELECT COUNT(*) AS cnt FROM agg_t")
        .await
        .unwrap();
    assert_eq!(
        rows[0].get("cnt").and_then(|v| v.as_i64()),
        Some(8),
        "COUNT(*) 不得被 bool 回退损坏为 1"
    );

    let rows = conn
        .query("SELECT SUM(score) AS total FROM agg_t")
        .await
        .unwrap();
    assert_eq!(
        rows[0].get("total").and_then(|v| v.as_i64()),
        Some(280),
        "SUM 不得被损坏"
    );

    let rows = conn.query("SELECT MAX(id) AS m FROM agg_t").await.unwrap();
    assert_eq!(
        rows[0].get("m").and_then(|v| v.as_i64()),
        Some(7),
        "MAX 不得被损坏"
    );

    let rows = conn
        .query("SELECT AVG(score) AS a FROM agg_t")
        .await
        .unwrap();
    assert_eq!(
        rows[0].get("a").and_then(|v| v.as_f64()),
        Some(35.0),
        "AVG 不得被损坏（280/8=35.0）"
    );

    conn.execute("DROP TABLE agg_t").await.ok();
}
