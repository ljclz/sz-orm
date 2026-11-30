//! Task 12 第二部分（F-13，2026-11-30 生产就绪整改）：prepared cache 生产接线行为级验证。
//!
//! 修复前：`PooledConnection::query_prepared` 的 Miss 分支只执行查询、不存句柄，
//! `prepared-stmt-cache` 启用形同虚设（`store_handle` 无生产调用点）。
//! 修复后：SQLite 适配器实现 `Connection::prepared_execute_fn` 能力，
//! Miss 分支由 `query_prepared` 统一 `store_handle(conn_id, sql, tables, closure)`，
//! 第二次同 SQL 同连接命中 prepared cache（hits + 1），且命中路径返回的数据
//! 与 miss 路径一致。
//!
//! 已知边界（登记）：sqlx 0.9 的 `SqliteConnection` 不可 Clone，句柄闭包捕获
//! 来源池克隆（廉价 Arc 克隆）经池执行；因此测试使用 `cache=shared` 的内存库
//!（私有 cache 内存库每连接是独立数据库——这是池本身的既有语义，非本接线引入）。
//! 连接归还时句柄随 conn_id 经 `invalidate_conn` 淘汰（pool release 路径既有逻辑）。

#![cfg(feature = "prepared-stmt-cache")]

use std::sync::Arc;

use sz_orm_core::{Pool, PoolConfigBuilder, Value};
use sz_orm_sqlx::{SqlitePoolHandle, SqlxSqliteConnectionFactory};

#[tokio::test]
async fn query_prepared_second_call_hits_prepared_cache() {
    // 共享 cache 内存库：池内所有连接可见同一数据。
    let dsn = "sqlite:file:szorm_prep_cache_wiring?mode=memory&cache=shared";
    let handle = Arc::new(SqlitePoolHandle::connect(dsn).await.expect("connect"));
    let factory = Arc::new(SqlxSqliteConnectionFactory::new(Arc::clone(&handle)));
    let pool = Pool::new(
        PoolConfigBuilder::new().max_size(8).build().unwrap(),
        factory,
    )
    .expect("pool");

    assert!(
        pool.prepared_cache().is_some(),
        "prepared cache must be enabled by default for this wiring test \
         (SZ_ORM_PREPARED_CACHE=0 deliberately disables it)"
    );

    // 钉住一条物理连接保活：共享 cache 内存库随最后一个连接关闭而消失。
    let mut setup = pool.acquire().await.expect("acquire setup conn");
    setup
        .execute("CREATE TABLE t_prep (id INTEGER PRIMARY KEY, v TEXT NOT NULL)")
        .await
        .expect("create table");
    setup
        .execute("INSERT INTO t_prep (id, v) VALUES (1, 'alpha')")
        .await
        .expect("insert");

    let mut probe = pool.acquire().await.expect("acquire probe conn");
    let sql = "SELECT id, v FROM t_prep WHERE id = ?";
    let params = [Value::I64(1)];

    let stats0 = pool.prepared_cache_stats().unwrap();
    let rows1 = probe
        .query_prepared(sql, &params)
        .await
        .expect("first call");
    assert_eq!(rows1.len(), 1, "miss path must execute and return rows");
    assert_eq!(rows1[0].get("v"), Some(&Value::String("alpha".into())));
    let stats1 = pool.prepared_cache_stats().unwrap();
    assert_eq!(
        stats1.misses,
        stats0.misses + 1,
        "first call must be a prepared-cache miss"
    );

    let rows2 = probe
        .query_prepared(sql, &params)
        .await
        .expect("second call");
    assert_eq!(rows2.len(), 1, "hit path must return rows");
    assert_eq!(
        rows2[0].get("v"),
        Some(&Value::String("alpha".into())),
        "hit path data must match miss path data"
    );
    let stats2 = pool.prepared_cache_stats().unwrap();
    assert_eq!(
        stats2.hits,
        stats1.hits + 1,
        "second call on the same connection must hit the prepared cache \
         (handle must be stored on first call)"
    );
}
