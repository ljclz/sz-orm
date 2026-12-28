//! P0-F06（2026-11-30 生产就绪整改）：SchemaSync 真实内省行为级验证。
//!
//! 修复前：`introspect` 永远返回空列表（简化实现），非空数据库被当作空库，
//! schema diff 与破坏性同步分析不可信。
//! 修复后：SQLite/MySQL/PostgreSQL 返回真实表结构；未支持后端失败关闭
//!（`DbError::Unsupported`），禁止返回空列表冒充成功。
//!
//! MySQL/PostgreSQL 路径由 env 门控的真实实例测试覆盖（`--ignored`，
//! 凭据经 `SZ_ORM_MYSQL_URL` / `SZ_ORM_PG_URL` 环境变量注入，不落盘）。

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use sz_orm_core::schema_sync::introspect;
use sz_orm_core::{Connection, ConnectionFactory, DbError, DbType, QueryRows};
use sz_orm_sqlx::{SqlitePoolHandle, SqlxSqliteConnectionFactory};

async fn sqlite_conn() -> Box<dyn Connection> {
    let handle = SqlitePoolHandle::connect("sqlite::memory:")
        .await
        .expect("sqlite memory connect failed");
    let factory = SqlxSqliteConnectionFactory::new(Arc::new(handle));
    factory.create().await.expect("factory create failed")
}

#[tokio::test]
async fn introspect_sqlite_existing_table_is_not_empty() {
    let mut conn = sqlite_conn().await;
    conn.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER)")
        .await
        .expect("create table");

    let tables = introspect(conn.as_mut()).await.expect("introspect");
    let users = tables
        .iter()
        .find(|t| t.name == "users")
        .expect("introspect must see the existing users table");
    let id = users.get_column("id").expect("id column");
    assert!(id.primary_key, "id must be reported as primary key");
    let name = users.get_column("name").expect("name column");
    assert!(!name.nullable, "name TEXT NOT NULL must be non-nullable");
    assert!(
        users.get_column("age").is_some(),
        "all columns must be reported"
    );
}

#[tokio::test]
async fn introspect_sqlite_empty_database_returns_empty_ok() {
    let mut conn = sqlite_conn().await;
    let tables = introspect(conn.as_mut()).await.expect("introspect");
    assert!(
        tables.is_empty(),
        "a truly empty database is legitimately empty, got {tables:?}"
    );
}

#[tokio::test]
async fn introspect_unsupported_backend_fails_closed() {
    // 方言未声明（None）与明确不支持的后端都必须失败关闭，
    // 而不是返回空列表让 diff 把非空库当空库。
    for backend in [None, Some(DbType::Redis)] {
        let mut conn = NoDialectMockConn { backend };
        let result = introspect(&mut conn).await;
        assert!(
            matches!(result, Err(DbError::Unsupported(_))),
            "backend {backend:?} must fail closed, got {result:?}"
        );
    }
}

// —— MySQL / PostgreSQL 真实实例路径（env 门控，凭据仅经环境变量注入）——

#[tokio::test]
#[ignore = "requires real MySQL: set SZ_ORM_MYSQL_URL"]
async fn introspect_mysql_existing_table_is_not_empty() {
    let url = std::env::var("SZ_ORM_MYSQL_URL").expect("set SZ_ORM_MYSQL_URL to a disposable DB");
    let pool = sqlx::mysql::MySqlPool::connect(&url)
        .await
        .expect("connect");
    sqlx::query("CREATE TABLE IF NOT EXISTS sz_orm_introspect_probe (id BIGINT PRIMARY KEY, note VARCHAR(64) NOT NULL)")
        .execute(&pool)
        .await
        .expect("create probe table");

    // 复用 sqlx 适配器连接（与生产同一条 Connection trait 通道）
    let factory = sz_orm_sqlx::SqlxMySqlConnectionFactory::new(Arc::new(
        sz_orm_sqlx::MySqlPoolHandle::from_pool(pool.clone()),
    ));
    let mut conn = factory.create().await.expect("factory create");

    let tables = introspect(conn.as_mut()).await.expect("introspect mysql");
    let probe = tables
        .iter()
        .find(|t| t.name == "sz_orm_introspect_probe")
        .expect("introspect must see the probe table");
    assert!(probe.get_column("id").is_some());
    assert!(probe.get_column("note").is_some());

    // R4 探针表清理：可丢弃 DB 上不留残表
    sqlx::query("DROP TABLE IF EXISTS sz_orm_introspect_probe")
        .execute(&pool)
        .await
        .expect("drop probe table");
}

#[tokio::test]
#[ignore = "requires real PostgreSQL: set SZ_ORM_PG_URL"]
async fn introspect_pg_existing_table_is_not_empty() {
    let url = std::env::var("SZ_ORM_PG_URL").expect("set SZ_ORM_PG_URL to a disposable DB");
    let pool = sqlx::postgres::PgPool::connect(&url)
        .await
        .expect("connect");
    sqlx::query("CREATE TABLE IF NOT EXISTS sz_orm_introspect_probe (id BIGINT PRIMARY KEY, note VARCHAR(64) NOT NULL)")
        .execute(&pool)
        .await
        .expect("create probe table");

    let factory = sz_orm_sqlx::SqlxPgConnectionFactory::new(Arc::new(
        sz_orm_sqlx::PgPoolHandle::from_pool(pool.clone()),
    ));
    let mut conn = factory.create().await.expect("factory create");

    let tables = introspect(conn.as_mut()).await.expect("introspect pg");
    let probe = tables
        .iter()
        .find(|t| t.name == "sz_orm_introspect_probe")
        .expect("introspect must see the probe table");
    assert!(probe.get_column("id").is_some());
    assert!(probe.get_column("note").is_some());
    // F-RT1（Task 3 复核条件）：非主键列不得被误报为主键（is_pk 列级判定）
    let note = probe.get_column("note").expect("note column");
    assert!(
        !note.primary_key,
        "non-PK column must not be reported as primary key"
    );
    let id = probe.get_column("id").expect("id column");
    assert!(id.primary_key, "PK column must be reported as primary key");

    // R4 探针表清理：可丢弃 DB 上不留残表
    sqlx::query("DROP TABLE IF EXISTS sz_orm_introspect_probe")
        .execute(&pool)
        .await
        .expect("drop probe table");
}

// —— 最小 mock：仅用于验证失败关闭语义 ——

struct NoDialectMockConn {
    backend: Option<DbType>,
}

impl Connection for NoDialectMockConn {
    fn execute<'a>(
        &'a mut self,
        _sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, DbError>> + Send + 'a>> {
        Box::pin(async { Ok(0) })
    }

    fn query<'a>(
        &'a mut self,
        _sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<QueryRows, DbError>> + Send + 'a>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn begin_transaction<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn commit<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn rollback<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async { true })
    }

    fn close<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn db_type(&self) -> Option<DbType> {
        self.backend
    }
}

// HashMap 仅为 QueryRows 别名展开所需的引用（query 返回 Vec<HashMap<String, Value>>）
#[allow(dead_code)]
type _QueryRowsAlias = Vec<HashMap<String, sz_orm_core::Value>>;
