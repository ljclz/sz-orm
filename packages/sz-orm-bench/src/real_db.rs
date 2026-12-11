//! 真实 DB 查询执行器模块（v7.2.0）
//!
//! 提供 sz-orm / sqlx / sea-orm 三框架的真实 DB 基准查询执行器，
//! 替代 `run_workload()` 的延迟模型模拟。Diesel 因依赖不在本地缓存，
//! 暂以 `real-bench-diesel` feature 门控（未启用）。

#![cfg(feature = "real-bench")]

use std::sync::Arc;
use std::time::Instant;

use sea_orm::TransactionTrait;
use sqlx::Row;
use tokio::time::sleep;

use crate::{BenchConfig, BenchError, BenchResult, DbBackend, FrameworkType, WorkloadType};

// ── DatasetInitializer ──────────────────────────────────────────────

/// 数据集初始化器：建表 + 批量插入测试数据
pub struct DatasetInitializer;

impl DatasetInitializer {
    /// 初始化数据集：建 `bench_users` 表并插入 `dataset_size` 行
    pub async fn init(
        backend: DbBackend,
        connection: &str,
        dataset_size: usize,
    ) -> Result<(), BenchError> {
        match backend {
            DbBackend::Sqlite => Self::init_sqlite(connection, dataset_size).await,
            DbBackend::Mysql => Self::init_mysql(connection, dataset_size).await,
            DbBackend::Postgres => Self::init_postgres(connection, dataset_size).await,
            DbBackend::Oracle => Self::init_oracle(connection, dataset_size).await,
        }
    }

    async fn init_sqlite(connection: &str, dataset_size: usize) -> Result<(), BenchError> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(5)
            .connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS bench_users (\
             id INTEGER PRIMARY KEY AUTOINCREMENT,\
             name TEXT NOT NULL,\
             email TEXT NOT NULL,\
             created_at INTEGER NOT NULL)",
        )
        .execute(&pool)
        .await
        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;

        sqlx::query("DELETE FROM bench_users")
            .execute(&pool)
            .await
            .map_err(|e| BenchError::QueryFailed(e.to_string()))?;

        for i in 1..=dataset_size {
            let name = format!("user_{i}");
            let email = format!("user_{i}@bench.test");
            sqlx::query(
                "INSERT INTO bench_users (id, name, email, created_at) VALUES (?, ?, ?, ?)",
            )
            .bind(i as i64)
            .bind(&name)
            .bind(&email)
            .bind(i as i64)
            .execute(&pool)
            .await
            .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
        }

        pool.close().await;
        Ok(())
    }

    async fn init_mysql(connection: &str, dataset_size: usize) -> Result<(), BenchError> {
        let pool = sqlx::mysql::MySqlPoolOptions::new()
            .max_connections(5)
            .connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS bench_users (\
             id INTEGER PRIMARY KEY AUTO_INCREMENT,\
             name VARCHAR(255) NOT NULL,\
             email VARCHAR(255) NOT NULL,\
             created_at BIGINT NOT NULL)",
        )
        .execute(&pool)
        .await
        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;

        sqlx::query("TRUNCATE TABLE bench_users")
            .execute(&pool)
            .await
            .map_err(|e| BenchError::QueryFailed(e.to_string()))?;

        for i in 1..=dataset_size {
            let name = format!("user_{i}");
            let email = format!("user_{i}@bench.test");
            sqlx::query(
                "INSERT INTO bench_users (id, name, email, created_at) VALUES (?, ?, ?, ?)",
            )
            .bind(i as i64)
            .bind(&name)
            .bind(&email)
            .bind(i as i64)
            .execute(&pool)
            .await
            .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
        }

        pool.close().await;
        Ok(())
    }

    async fn init_postgres(connection: &str, dataset_size: usize) -> Result<(), BenchError> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS bench_users (\
             id BIGSERIAL PRIMARY KEY,\
             name TEXT NOT NULL,\
             email TEXT NOT NULL,\
             created_at BIGINT NOT NULL)",
        )
        .execute(&pool)
        .await
        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;

        sqlx::query("TRUNCATE TABLE bench_users RESTART IDENTITY")
            .execute(&pool)
            .await
            .map_err(|e| BenchError::QueryFailed(e.to_string()))?;

        for i in 1..=dataset_size {
            let name = format!("user_{i}");
            let email = format!("user_{i}@bench.test");
            sqlx::query(
                "INSERT INTO bench_users (id, name, email, created_at) VALUES ($1, $2, $3, $4)",
            )
            .bind(i as i64)
            .bind(&name)
            .bind(&email)
            .bind(i as i64)
            .execute(&pool)
            .await
            .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
        }

        pool.close().await;
        Ok(())
    }

    /// 初始化 Oracle 数据集（v8.6.0 新增）
    ///
    /// 连接 Oracle → CREATE TABLE IF NOT EXISTS → DELETE 清空 → 批量 INSERT
    /// 表结构：id (NUMBER PRIMARY KEY) / name (VARCHAR2) / email (VARCHAR2) / created_at (NUMBER)
    /// 占位符 :N（sz-orm-oracle 自动转换 ? 为 :N）
    /// 一次性数据集初始化（init-once，ADR-008），所有 benchmark 共享
    async fn init_oracle(connection: &str, dataset_size: usize) -> Result<(), BenchError> {
        use sz_orm_core::ConnectionFactory;
        use sz_orm_oracle::{OracleConnectionFactory, OraclePoolHandle};

        // 解析连接串 oracle://user:password@host:port/service
        let conn_str = connection.strip_prefix("oracle://").ok_or_else(|| {
            BenchError::InvalidConnectionString(format!("无效 Oracle 连接串: {connection}"))
        })?;

        // 分离 user:password 和 host:port/service
        let (auth, host_part) = conn_str.split_once('@').ok_or_else(|| {
            BenchError::InvalidConnectionString("Oracle 连接串缺少 @ 分隔符".into())
        })?;

        let (username, password) = auth.split_once(':').ok_or_else(|| {
            BenchError::InvalidConnectionString("Oracle 连接串缺少 user:password".into())
        })?;

        // 创建 Oracle 连接池
        let handle = OraclePoolHandle::connect(username, password, host_part)
            .map_err(|e| BenchError::DbConnectFailed(format!("Oracle 连接失败: {e}")))?;
        let handle = Arc::new(handle);
        let factory = OracleConnectionFactory::new(handle);
        let mut conn = factory
            .create()
            .await
            .map_err(|e| BenchError::DbConnectFailed(format!("Oracle 创建连接失败: {e}")))?;

        // 建表
        conn.execute(
            "CREATE TABLE IF NOT EXISTS bench_users (\
             id NUMBER PRIMARY KEY,\
             name VARCHAR2(255) NOT NULL,\
             email VARCHAR2(255) NOT NULL,\
             created_at NUMBER NOT NULL)",
        )
        .await
        .map_err(|e| BenchError::QueryFailed(format!("Oracle CREATE TABLE 失败: {e}")))?;

        // 清空表
        conn.execute("DELETE FROM bench_users")
            .await
            .map_err(|e| BenchError::QueryFailed(format!("Oracle DELETE 失败: {e}")))?;

        // 批量插入
        use sz_orm_core::Value;
        for i in 1..=dataset_size {
            let name = format!("user_{i}");
            let email = format!("user_{i}@bench.test");
            let params = [
                Value::I64(i as i64),
                Value::String(name),
                Value::String(email),
                Value::I64(i as i64),
            ];
            conn.execute_with_params(
                "INSERT INTO bench_users (id, name, email, created_at) VALUES (?, ?, ?, ?)",
                &params,
            )
            .await
            .map_err(|e| BenchError::QueryFailed(format!("Oracle INSERT 失败: {e}")))?;
        }

        conn.commit()
            .await
            .map_err(|e| BenchError::QueryFailed(format!("Oracle COMMIT 失败: {e}")))?;
        conn.close().await.ok();
        Ok(())
    }
}

/// sz-orm 真实查询执行器（通过 sz-orm-sqlx 适配器 → sz-orm-core Pool）
pub struct SzOrmWorkload {
    sqlite_pool: Option<sz_orm_core::Pool>,
    /// Task 16（F-21，2026-11-30 生产就绪整改）：MySQL/PG 后端接入——
    /// 修复前 SzOrm 框架对 MySQL/PostgreSQL/Oracle 返回“暂不支持”，
    /// 无法建立跨数据库同口径性能预算；MySQL/PG 走 sz-orm Pool +
    /// Sqlx 工厂（与 SQLite 同一条 Connection trait 通道）。
    mysql_pool: Option<sz_orm_core::Pool>,
    postgres_pool: Option<sz_orm_core::Pool>,
}

impl SzOrmWorkload {
    /// 创建 sz-orm 工作负载执行器（SQLite 后端）
    pub async fn new_sqlite(connection: &str, pool_size: usize) -> Result<Self, BenchError> {
        let handle = sz_orm_sqlx::SqlitePoolHandle::connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        let arc_handle = Arc::new(handle);
        let factory = sz_orm_sqlx::SqlxSqliteConnectionFactory::new(arc_handle);
        let config = sz_orm_core::PoolConfigBuilder::new()
            .max_size(pool_size as u32)
            .build()
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        let pool = sz_orm_core::Pool::new(config, Arc::new(factory))
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self {
            sqlite_pool: Some(pool),
            mysql_pool: None,
            postgres_pool: None,
        })
    }

    /// Task 16（F-21）：创建 sz-orm 工作负载执行器（MySQL 后端）——
    /// 与 SQLite 同一条 Pool + Connection trait 通道，参数化绑定同口径。
    pub async fn new_mysql(connection: &str, pool_size: usize) -> Result<Self, BenchError> {
        let handle = sz_orm_sqlx::MySqlPoolHandle::connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        let factory = sz_orm_sqlx::SqlxMySqlConnectionFactory::new(Arc::new(handle));
        let config = sz_orm_core::PoolConfigBuilder::new()
            .max_size(pool_size as u32)
            .build()
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        let pool = sz_orm_core::Pool::new(config, Arc::new(factory))
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self {
            sqlite_pool: None,
            mysql_pool: Some(pool),
            postgres_pool: None,
        })
    }

    /// Task 16（F-21）：创建 sz-orm 工作负载执行器（PostgreSQL 后端）
    pub async fn new_postgres(connection: &str, pool_size: usize) -> Result<Self, BenchError> {
        let handle = sz_orm_sqlx::PgPoolHandle::connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        let factory = sz_orm_sqlx::SqlxPgConnectionFactory::new(Arc::new(handle));
        let config = sz_orm_core::PoolConfigBuilder::new()
            .max_size(pool_size as u32)
            .build()
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        let pool = sz_orm_core::Pool::new(config, Arc::new(factory))
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self {
            sqlite_pool: None,
            mysql_pool: None,
            postgres_pool: Some(pool),
        })
    }

    /// 执行指定工作负载 `rounds` 轮，返回每轮延迟（微秒）
    pub async fn execute(
        &self,
        workload: WorkloadType,
        rounds: u32,
    ) -> Result<Vec<u64>, BenchError> {
        // Task 16（F-21）：三后端统一入口——按池类型分发执行（同一负载/同口径）
        if let Some(pool) = &self.sqlite_pool {
            self.run_rounds(pool, workload, rounds).await
        } else if let Some(pool) = &self.mysql_pool {
            self.run_rounds(pool, workload, rounds).await
        } else if let Some(pool) = &self.postgres_pool {
            self.run_rounds(pool, workload, rounds).await
        } else {
            Err(BenchError::DbConnectFailed(
                "no sz-orm pool initialized".into(),
            ))
        }
    }

    /// 共用执行循环：rounds 轮延迟采样（微秒）
    async fn run_rounds(
        &self,
        pool: &sz_orm_core::Pool,
        workload: WorkloadType,
        rounds: u32,
    ) -> Result<Vec<u64>, BenchError> {
        let mut latencies = Vec::with_capacity(rounds as usize);
        for _ in 0..rounds {
            let start = Instant::now();
            self.run_single(pool, workload).await?;
            latencies.push(start.elapsed().as_micros() as u64);
        }
        Ok(latencies)
    }

    async fn run_single(
        &self,
        pool: &sz_orm_core::Pool,
        workload: WorkloadType,
    ) -> Result<(), BenchError> {
        let mut conn = pool.acquire().await.map_err(|e| {
            BenchError::DbConnectFailed(format!("sz-orm pool acquire failed: {e:?}"))
        })?;

        use sz_orm_core::Value;

        match workload {
            WorkloadType::SingleRowQuery => {
                let sql = "SELECT * FROM bench_users WHERE id = ?";
                let params = [Value::I32(1)];
                let rows = conn
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("sz-orm query failed: {e:?}")))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "SingleRowQuery: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::BatchQuery => {
                let sql = "SELECT * FROM bench_users WHERE id >= ? AND id < ?";
                let params = [Value::I32(1), Value::I32(101)];
                let rows = conn
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("sz-orm query failed: {e:?}")))?;
                if rows.len() < 100 {
                    return Err(BenchError::QueryFailed(format!(
                        "BatchQuery: expected >= 100 rows, got {}",
                        rows.len()
                    )));
                }
            }
            WorkloadType::ComplexJoin => {
                let sql = "SELECT a.id, b.name FROM bench_users a \
                           JOIN bench_users b ON a.id = b.id WHERE a.id = ?";
                let params = [Value::I32(1)];
                let rows = conn
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("sz-orm query failed: {e:?}")))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "ComplexJoin: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::Transaction => {
                conn.begin_transaction()
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("begin failed: {e:?}")))?;
                for i in 1..=10 {
                    let sql = "SELECT * FROM bench_users WHERE id = ?";
                    let params = [Value::I32(i)];
                    let _ = conn.query_with_params(sql, &params).await.map_err(|e| {
                        BenchError::QueryFailed(format!("sz-orm query failed: {e:?}"))
                    })?;
                }
                conn.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("commit failed: {e:?}")))?;
            }
            WorkloadType::PoolConcurrency => {
                let sql = "SELECT * FROM bench_users WHERE id = ?";
                let params = [Value::I32(1)];
                let _ = conn
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("sz-orm query failed: {e:?}")))?;
            }
            WorkloadType::SimdCompare => {
                let sql = "SELECT id FROM bench_users WHERE id >= ? AND id < ? ORDER BY id";
                let params = [Value::I32(1), Value::I32(51)];
                let rows = conn
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("sz-orm query failed: {e:?}")))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "SimdCompare: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::ConcurrentReadWrite => {
                let read_sql = "SELECT * FROM bench_users WHERE id = ?";
                let write_sql = "UPDATE bench_users SET name = ? WHERE id = ?";
                let r_params = [Value::I32(1)];
                let _ = conn
                    .query_with_params(read_sql, &r_params)
                    .await
                    .map_err(|e| {
                        BenchError::QueryFailed(format!("concurrent read failed: {e:?}"))
                    })?;
                let w_params = [Value::String("bench_user_1".into()), Value::I32(1)];
                let _ = conn
                    .execute_with_params(write_sql, &w_params)
                    .await
                    .map_err(|e| {
                        BenchError::QueryFailed(format!("concurrent write failed: {e:?}"))
                    })?;
            }
            WorkloadType::PoolStress => {
                let sql = "SELECT COUNT(*) FROM bench_users";
                let _ = conn.query_with_params(sql, &[]).await.map_err(|e| {
                    BenchError::QueryFailed(format!("pool stress query failed: {e:?}"))
                })?;
            }
            WorkloadType::LongTransaction => {
                conn.begin_transaction()
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("begin tx failed: {e:?}")))?;
                let sql = "SELECT * FROM bench_users WHERE id = ?";
                let params = [Value::I32(1)];
                let _ = conn
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("tx query failed: {e:?}")))?;
                conn.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(format!("commit failed: {e:?}")))?;
            }
            WorkloadType::LargeResultSet => {
                let sql = "SELECT * FROM bench_users ORDER BY id";
                let rows = conn.query_with_params(sql, &[]).await.map_err(|e| {
                    BenchError::QueryFailed(format!("large result set query failed: {e:?}"))
                })?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "LargeResultSet: expected >= 1 row".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

// ── SqlxWorkload ────────────────────────────────────────────────────

/// sqlx 真实查询执行器
pub struct SqlxWorkload {
    sqlite_pool: Option<sqlx::SqlitePool>,
    mysql_pool: Option<sqlx::MySqlPool>,
    postgres_pool: Option<sqlx::PgPool>,
}

impl SqlxWorkload {
    /// 创建 sqlx SQLite 工作负载执行器
    pub async fn new_sqlite(connection: &str, pool_size: usize) -> Result<Self, BenchError> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(pool_size as u32)
            .connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self {
            sqlite_pool: Some(pool),
            mysql_pool: None,
            postgres_pool: None,
        })
    }

    /// 创建 sqlx MySQL 工作负载执行器
    pub async fn new_mysql(connection: &str, pool_size: usize) -> Result<Self, BenchError> {
        let pool = sqlx::mysql::MySqlPoolOptions::new()
            .max_connections(pool_size as u32)
            .connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self {
            sqlite_pool: None,
            mysql_pool: Some(pool),
            postgres_pool: None,
        })
    }

    /// 创建 sqlx PostgreSQL 工作负载执行器（v7.4.0 新增）
    pub async fn new_postgres(connection: &str, pool_size: usize) -> Result<Self, BenchError> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(pool_size as u32)
            .connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self {
            sqlite_pool: None,
            mysql_pool: None,
            postgres_pool: Some(pool),
        })
    }

    /// 执行指定工作负载 `rounds` 轮
    pub async fn execute(
        &self,
        workload: WorkloadType,
        rounds: u32,
    ) -> Result<Vec<u64>, BenchError> {
        let mut latencies = Vec::with_capacity(rounds as usize);
        for _ in 0..rounds {
            let start = Instant::now();
            self.run_single(workload).await?;
            latencies.push(start.elapsed().as_micros() as u64);
        }
        Ok(latencies)
    }

    async fn run_single(&self, workload: WorkloadType) -> Result<(), BenchError> {
        if let Some(pool) = &self.sqlite_pool {
            self.run_sqlite(pool, workload).await
        } else if let Some(pool) = &self.mysql_pool {
            self.run_mysql(pool, workload).await
        } else if let Some(pool) = &self.postgres_pool {
            self.run_postgres(pool, workload).await
        } else {
            Err(BenchError::DbConnectFailed("no pool initialized".into()))
        }
    }

    async fn run_sqlite(
        &self,
        pool: &sqlx::SqlitePool,
        workload: WorkloadType,
    ) -> Result<(), BenchError> {
        match workload {
            WorkloadType::SingleRowQuery => {
                let row =
                    sqlx::query("SELECT id, name, email, created_at FROM bench_users WHERE id = ?")
                        .bind(1_i64)
                        .fetch_one(pool)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _id: i64 = row
                    .try_get("id")
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::BatchQuery => {
                let rows = sqlx::query(
                    "SELECT id, name, email, created_at FROM bench_users WHERE id >= ? AND id < ?",
                )
                .bind(1_i64)
                .bind(101_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.len() < 100 {
                    return Err(BenchError::QueryFailed(format!(
                        "BatchQuery: expected >= 100 rows, got {}",
                        rows.len()
                    )));
                }
            }
            WorkloadType::ComplexJoin => {
                let rows = sqlx::query(
                    "SELECT a.id, b.name FROM bench_users a \
                     JOIN bench_users b ON a.id = b.id WHERE a.id = ?",
                )
                .bind(1_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "ComplexJoin: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::Transaction => {
                let mut tx = pool
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                for i in 1..=10_i64 {
                    let _ = sqlx::query(
                        "SELECT id, name, email, created_at FROM bench_users WHERE id = ?",
                    )
                    .bind(i)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                }
                tx.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolConcurrency => {
                let _ =
                    sqlx::query("SELECT id, name, email, created_at FROM bench_users WHERE id = ?")
                        .bind(1_i64)
                        .fetch_one(pool)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::SimdCompare => {
                let _ =
                    sqlx::query("SELECT id FROM bench_users WHERE id >= ? AND id < ? ORDER BY id")
                        .bind(1_i64)
                        .bind(51_i64)
                        .fetch_all(pool)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::ConcurrentReadWrite => {
                let _ = sqlx::query("SELECT id FROM bench_users WHERE id = ?")
                    .bind(1_i64)
                    .fetch_one(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _ = sqlx::query("UPDATE bench_users SET name = ? WHERE id = ?")
                    .bind("bench_user_1")
                    .bind(1_i64)
                    .execute(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolStress => {
                let _ = sqlx::query("SELECT COUNT(*) FROM bench_users")
                    .fetch_one(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LongTransaction => {
                let mut tx = pool
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _ = sqlx::query("SELECT id FROM bench_users WHERE id = ?")
                    .bind(1_i64)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                tx.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LargeResultSet => {
                let rows = sqlx::query("SELECT id FROM bench_users ORDER BY id")
                    .fetch_all(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "LargeResultSet: expected >= 1 row".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    async fn run_mysql(
        &self,
        pool: &sqlx::MySqlPool,
        workload: WorkloadType,
    ) -> Result<(), BenchError> {
        match workload {
            WorkloadType::SingleRowQuery => {
                let row =
                    sqlx::query("SELECT id, name, email, created_at FROM bench_users WHERE id = ?")
                        .bind(1_i64)
                        .fetch_one(pool)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _id: i64 = row
                    .try_get("id")
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::BatchQuery => {
                let rows = sqlx::query(
                    "SELECT id, name, email, created_at FROM bench_users WHERE id >= ? AND id < ?",
                )
                .bind(1_i64)
                .bind(101_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.len() < 100 {
                    return Err(BenchError::QueryFailed(format!(
                        "BatchQuery: expected >= 100 rows, got {}",
                        rows.len()
                    )));
                }
            }
            WorkloadType::ComplexJoin => {
                let rows = sqlx::query(
                    "SELECT a.id, b.name FROM bench_users a \
                     JOIN bench_users b ON a.id = b.id WHERE a.id = ?",
                )
                .bind(1_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "ComplexJoin: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::Transaction => {
                let mut tx = pool
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                for i in 1..=10_i64 {
                    let _ = sqlx::query(
                        "SELECT id, name, email, created_at FROM bench_users WHERE id = ?",
                    )
                    .bind(i)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                }
                tx.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolConcurrency => {
                let _ =
                    sqlx::query("SELECT id, name, email, created_at FROM bench_users WHERE id = ?")
                        .bind(1_i64)
                        .fetch_one(pool)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::SimdCompare => {
                let _ =
                    sqlx::query("SELECT id FROM bench_users WHERE id >= ? AND id < ? ORDER BY id")
                        .bind(1_i64)
                        .bind(51_i64)
                        .fetch_all(pool)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::ConcurrentReadWrite => {
                let _ = sqlx::query("SELECT id FROM bench_users WHERE id = ?")
                    .bind(1_i64)
                    .fetch_one(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _ = sqlx::query("UPDATE bench_users SET name = ? WHERE id = ?")
                    .bind("bench_user_1")
                    .bind(1_i64)
                    .execute(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolStress => {
                let _ = sqlx::query("SELECT COUNT(*) FROM bench_users")
                    .fetch_one(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LongTransaction => {
                let mut tx = pool
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _ = sqlx::query("SELECT id FROM bench_users WHERE id = ?")
                    .bind(1_i64)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                tx.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LargeResultSet => {
                let rows = sqlx::query("SELECT id FROM bench_users ORDER BY id")
                    .fetch_all(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "LargeResultSet: expected >= 1 row".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// PostgreSQL 查询执行（v7.4.0 新增，参数占位符用 $1/$2 而非 ?）
    async fn run_postgres(
        &self,
        pool: &sqlx::PgPool,
        workload: WorkloadType,
    ) -> Result<(), BenchError> {
        match workload {
            WorkloadType::SingleRowQuery => {
                let row = sqlx::query(
                    "SELECT id, name, email, created_at FROM bench_users WHERE id = $1",
                )
                .bind(1_i64)
                .fetch_one(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _id: i64 = row
                    .try_get("id")
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::BatchQuery => {
                let rows = sqlx::query(
                    "SELECT id, name, email, created_at FROM bench_users WHERE id >= $1 AND id < $2",
                )
                .bind(1_i64)
                .bind(101_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.len() < 100 {
                    return Err(BenchError::QueryFailed(format!(
                        "BatchQuery: expected >= 100 rows, got {}",
                        rows.len()
                    )));
                }
            }
            WorkloadType::ComplexJoin => {
                let rows = sqlx::query(
                    "SELECT a.id, b.name FROM bench_users a \
                     JOIN bench_users b ON a.id = b.id WHERE a.id = $1",
                )
                .bind(1_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "ComplexJoin: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::Transaction => {
                let mut tx = pool
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                for i in 1..=10_i64 {
                    let _ = sqlx::query(
                        "SELECT id, name, email, created_at FROM bench_users WHERE id = $1",
                    )
                    .bind(i)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                }
                tx.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolConcurrency => {
                let _ = sqlx::query(
                    "SELECT id, name, email, created_at FROM bench_users WHERE id = $1",
                )
                .bind(1_i64)
                .fetch_one(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::SimdCompare => {
                let _ = sqlx::query(
                    "SELECT id FROM bench_users WHERE id >= $1 AND id < $2 ORDER BY id",
                )
                .bind(1_i64)
                .bind(51_i64)
                .fetch_all(pool)
                .await
                .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::ConcurrentReadWrite => {
                let _ = sqlx::query("SELECT id FROM bench_users WHERE id = $1")
                    .bind(1_i64)
                    .fetch_one(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _ = sqlx::query("UPDATE bench_users SET name = $1 WHERE id = $2")
                    .bind("bench_user_1")
                    .bind(1_i64)
                    .execute(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolStress => {
                let _ = sqlx::query("SELECT COUNT(*) FROM bench_users")
                    .fetch_one(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LongTransaction => {
                let mut tx = pool
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let _ = sqlx::query("SELECT id FROM bench_users WHERE id = $1")
                    .bind(1_i64)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                tx.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LargeResultSet => {
                let rows = sqlx::query("SELECT id FROM bench_users ORDER BY id")
                    .fetch_all(pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "LargeResultSet: expected >= 1 row".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

/// sea-orm 真实查询执行器
pub struct SeaOrmWorkload {
    conn: sea_orm::DatabaseConnection,
}

/// 按方言构造 sea-orm `Statement`（F10 修复，2026-12-09）。
///
/// sea-orm 的 `Statement::from_sql_and_values` 不做占位符转译——SQL 原样下发
/// 给底层 sqlx 驱动，因此 PostgreSQL（`$1/$2` 序列）无法接受 `?` 占位符。
/// 本辅助对 Postgres 后端将 `?` 依序重写为 `$N`（单引号字符串字面量内的
/// `?` 不改写），SQLite/MySQL 保持 `?` 不变。参数值仍经 `Value` 绑定，
/// 全程参数化，不引入 SQL 拼接。
fn sea_orm_statement<I>(
    backend: sea_orm::DatabaseBackend,
    sql: &str,
    values: I,
) -> sea_orm::Statement
where
    I: IntoIterator<Item = sea_orm::Value>,
{
    let sql: std::borrow::Cow<'_, str> = if backend == sea_orm::DatabaseBackend::Postgres {
        let mut out = String::with_capacity(sql.len());
        let mut in_string = false;
        let mut param = 0usize;
        for ch in sql.chars() {
            match ch {
                '\'' => {
                    in_string = !in_string;
                    out.push(ch);
                }
                '?' if !in_string => {
                    param += 1;
                    out.push('$');
                    out.push_str(&param.to_string());
                }
                _ => out.push(ch),
            }
        }
        std::borrow::Cow::Owned(out)
    } else {
        std::borrow::Cow::Borrowed(sql)
    };
    sea_orm::Statement::from_sql_and_values(backend, sql.as_ref(), values)
}

impl SeaOrmWorkload {
    /// 创建 sea-orm 工作负载执行器
    pub async fn new(connection: &str) -> Result<Self, BenchError> {
        let conn = sea_orm::Database::connect(connection)
            .await
            .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
        Ok(Self { conn })
    }

    /// 执行指定工作负载 `rounds` 轮
    pub async fn execute(
        &self,
        workload: WorkloadType,
        rounds: u32,
    ) -> Result<Vec<u64>, BenchError> {
        let mut latencies = Vec::with_capacity(rounds as usize);
        for _ in 0..rounds {
            let start = Instant::now();
            self.run_single(workload).await?;
            latencies.push(start.elapsed().as_micros() as u64);
        }
        Ok(latencies)
    }

    async fn run_single(&self, workload: WorkloadType) -> Result<(), BenchError> {
        use sea_orm::ConnectionTrait;

        match workload {
            WorkloadType::SingleRowQuery => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT id, name, email, created_at FROM bench_users WHERE id = ?",
                    [1_i32.into()],
                );
                let rows = self
                    .conn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "SingleRowQuery: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::BatchQuery => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT id, name, email, created_at FROM bench_users WHERE id >= ? AND id < ?",
                    [1_i32.into(), 101_i32.into()],
                );
                let rows = self
                    .conn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.len() < 100 {
                    return Err(BenchError::QueryFailed(format!(
                        "BatchQuery: expected >= 100 rows, got {}",
                        rows.len()
                    )));
                }
            }
            WorkloadType::ComplexJoin => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT a.id, b.name FROM bench_users a \
                     JOIN bench_users b ON a.id = b.id WHERE a.id = ?",
                    [1_i32.into()],
                );
                let rows = self
                    .conn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "ComplexJoin: expected >= 1 row".into(),
                    ));
                }
            }
            WorkloadType::Transaction => {
                let txn = self
                    .conn
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                for i in 1..=10_i32 {
                    let stmt = sea_orm_statement(
                        txn.get_database_backend(),
                        "SELECT id, name, email, created_at FROM bench_users WHERE id = ?",
                        [i.into()],
                    );
                    let _ = txn
                        .query_all_raw(stmt)
                        .await
                        .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                }
                txn.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolConcurrency => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT id, name, email, created_at FROM bench_users WHERE id = ?",
                    [1_i32.into()],
                );
                let _ = self
                    .conn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::SimdCompare => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT id FROM bench_users WHERE id >= ? AND id < ? ORDER BY id",
                    [1_i32.into(), 51_i32.into()],
                );
                let _ = self
                    .conn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::ConcurrentReadWrite => {
                let r_stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT id FROM bench_users WHERE id = ?",
                    [1_i32.into()],
                );
                let _ = self
                    .conn
                    .query_all_raw(r_stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let w_stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "UPDATE bench_users SET name = ? WHERE id = ?",
                    ["bench_user_1".into(), 1_i32.into()],
                );
                let _ = self
                    .conn
                    .execute_raw(w_stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::PoolStress => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT COUNT(*) FROM bench_users",
                    [],
                );
                let _ = self
                    .conn
                    .query_one_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LongTransaction => {
                let txn = self
                    .conn
                    .begin()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                let stmt = sea_orm_statement(
                    txn.get_database_backend(),
                    "SELECT id FROM bench_users WHERE id = ?",
                    [1_i32.into()],
                );
                let _ = txn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                txn.commit()
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
            }
            WorkloadType::LargeResultSet => {
                let stmt = sea_orm_statement(
                    self.conn.get_database_backend(),
                    "SELECT id FROM bench_users ORDER BY id",
                    [],
                );
                let rows = self
                    .conn
                    .query_all_raw(stmt)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                if rows.is_empty() {
                    return Err(BenchError::QueryFailed(
                        "LargeResultSet: expected >= 1 row".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

// ── DieselWorkload（real-bench-diesel feature gate，diesel 暂不可用）─

/// diesel 真实查询执行器（需要 `real-bench-diesel` feature + diesel 依赖）
#[cfg(feature = "real-bench-diesel")]
pub struct DieselWorkload;

#[cfg(feature = "real-bench-diesel")]
impl DieselWorkload {
    /// 创建 diesel 工作负载执行器
    ///
    /// 注意：diesel 依赖不在本地缓存中，此方法在 `real-bench-diesel` feature 下编译。
    /// 启用方式：在 Cargo.toml 添加 `diesel = { version = "2", optional = true }`，
    /// 并在 `real-bench-diesel` feature 中引入 `dep:diesel`。
    pub async fn new(_connection: &str) -> Result<Self, BenchError> {
        Err(BenchError::DbConnectFailed(
            "diesel 依赖未配置：请在 Cargo.toml 添加 diesel 依赖后启用 real-bench-diesel feature"
                .into(),
        ))
    }

    pub async fn execute(
        &self,
        _workload: WorkloadType,
        _rounds: u32,
    ) -> Result<Vec<u64>, BenchError> {
        Err(BenchError::QueryFailed("diesel 依赖未配置".into()))
    }
}

// ── RealDbExecutor ──────────────────────────────────────────────────

/// 真实 DB 执行器：聚合 sz-orm / sqlx / sea-orm / diesel 工作负载
pub struct RealDbExecutor {
    pub config: BenchConfig,
}

impl RealDbExecutor {
    pub fn new(config: BenchConfig) -> Self {
        Self { config }
    }

    /// 执行指定框架和负载，返回延迟数组
    pub async fn run(
        &self,
        framework: FrameworkType,
        workload: WorkloadType,
    ) -> Result<Vec<u64>, BenchError> {
        let backend = crate::validate_db_connection(&self.config.db_connection)?;
        let conn = &self.config.db_connection;
        let pool_size = self.config.pool_size;
        let rounds = self.config.measure_rounds;

        // 预热
        self.warmup(framework, workload).await?;

        match framework {
            FrameworkType::SzOrm => match backend {
                DbBackend::Sqlite => {
                    let wl = SzOrmWorkload::new_sqlite(conn, pool_size).await?;
                    wl.execute(workload, rounds).await
                }
                // Task 16（F-21）：MySQL/PG 真实接入（Oracle 仍不支持，返回明确错误）
                DbBackend::Mysql => {
                    let wl = SzOrmWorkload::new_mysql(conn, pool_size).await?;
                    wl.execute(workload, rounds).await
                }
                DbBackend::Postgres => {
                    let wl = SzOrmWorkload::new_postgres(conn, pool_size).await?;
                    wl.execute(workload, rounds).await
                }
                DbBackend::Oracle => Err(BenchError::QueryFailed(
                    "sz-orm 后端暂不支持 Oracle 基准，请用 Sqlite/Mysql/Postgres".into(),
                )),
            },
            FrameworkType::Sqlx => {
                let wl = match backend {
                    DbBackend::Sqlite => SqlxWorkload::new_sqlite(conn, pool_size).await?,
                    DbBackend::Mysql => SqlxWorkload::new_mysql(conn, pool_size).await?,
                    DbBackend::Postgres => SqlxWorkload::new_postgres(conn, pool_size).await?,
                    DbBackend::Oracle => {
                        return Err(BenchError::QueryFailed(
                            "Sqlx 后端暂不支持 Oracle 基准，请用 Sqlite/Mysql/Postgres".into(),
                        ))
                    }
                };
                wl.execute(workload, rounds).await
            }
            FrameworkType::SeaOrm => {
                let wl = SeaOrmWorkload::new(conn).await?;
                wl.execute(workload, rounds).await
            }
            FrameworkType::Diesel => {
                #[cfg(feature = "real-bench-diesel")]
                {
                    let wl = DieselWorkload::new(conn).await?;
                    wl.execute(workload, rounds).await
                }
                #[cfg(not(feature = "real-bench-diesel"))]
                {
                    Err(BenchError::QueryFailed(
                        "diesel 基准未启用：请使用 --features real-bench-diesel".into(),
                    ))
                }
            }
        }
    }

    async fn warmup(
        &self,
        framework: FrameworkType,
        workload: WorkloadType,
    ) -> Result<(), BenchError> {
        let conn = &self.config.db_connection;
        let pool_size = self.config.pool_size;
        let warmup_rounds = self.config.warmup_rounds;

        match framework {
            FrameworkType::SzOrm => {
                let backend = crate::validate_db_connection(conn)?;
                match backend {
                    DbBackend::Sqlite => {
                        let wl = SzOrmWorkload::new_sqlite(conn, pool_size).await?;
                        let _ = wl.execute(workload, warmup_rounds).await?;
                    }
                    // Task 16（F-21）：MySQL/PG 预热同口径接入（Oracle 仍跳过）
                    DbBackend::Mysql => {
                        let wl = SzOrmWorkload::new_mysql(conn, pool_size).await?;
                        let _ = wl.execute(workload, warmup_rounds).await?;
                    }
                    DbBackend::Postgres => {
                        let wl = SzOrmWorkload::new_postgres(conn, pool_size).await?;
                        let _ = wl.execute(workload, warmup_rounds).await?;
                    }
                    DbBackend::Oracle => {}
                }
            }
            FrameworkType::Sqlx => {
                let backend = crate::validate_db_connection(conn)?;
                let wl = match backend {
                    DbBackend::Sqlite => SqlxWorkload::new_sqlite(conn, pool_size).await?,
                    DbBackend::Mysql => SqlxWorkload::new_mysql(conn, pool_size).await?,
                    DbBackend::Postgres => SqlxWorkload::new_postgres(conn, pool_size).await?,
                    DbBackend::Oracle => return Ok(()),
                };
                let _ = wl.execute(workload, warmup_rounds).await?;
            }
            FrameworkType::SeaOrm => {
                let wl = SeaOrmWorkload::new(conn).await?;
                let _ = wl.execute(workload, warmup_rounds).await?;
            }
            FrameworkType::Diesel => {
                // diesel 预热跳过（feature 未启用时）
                #[cfg(feature = "real-bench-diesel")]
                {
                    let wl = DieselWorkload::new(conn).await?;
                    let _ = wl.execute(workload, warmup_rounds).await?;
                }
            }
        }
        // 短暂让出调度器
        sleep(std::time::Duration::from_micros(100)).await;
        Ok(())
    }
}

// ── run_workload_real ───────────────────────────────────────────────

/// 使用真实 DB 执行基准测试，替代 `run_workload()` 的延迟模型模拟
pub async fn run_workload_real(
    framework: FrameworkType,
    workload: WorkloadType,
    config: &BenchConfig,
) -> Result<BenchResult, BenchError> {
    config.validate()?;

    let backend = crate::validate_db_connection(&config.db_connection)?;
    DatasetInitializer::init(backend, &config.db_connection, config.dataset_size).await?;

    let executor = RealDbExecutor::new(config.clone());
    let latencies = executor.run(framework, workload).await?;

    let mem = crate::MemoryMetrics::capture();
    Ok(BenchResult::from_latencies_ext(
        framework,
        workload,
        latencies,
        mem.peak_rss_kb,
        mem.alloc_count,
        mem.alloc_bytes,
        true,
        backend,
        None,
        config.dataset_size,
    ))
}
/// SIMD 真实 DB 加速比实测（v7.4.0 新增）
///
/// 在真实 DB 数据集上执行 `batch_compare_eq`/`batch_compare_in`，
/// 对比 SIMD 与标量路径吞吐，返回真实实测加速比。
impl crate::SimdComparisonResult {
    /// 在真实 DB 数据集上实测 SIMD 加速比
    ///
    /// 目标：compare_eq ≥1.5x，compare_in ≥1.8x
    pub async fn run_real(connection: &str, dataset_size: usize) -> Result<Self, BenchError> {
        let backend = crate::validate_db_connection(connection)?;
        let ids = Self::fetch_ids(backend, connection, dataset_size).await?;

        let target = ids.first().copied().unwrap_or(1);
        let set: Vec<i64> = ids.iter().take(100).copied().collect();

        let simd_avail = sz_orm_core::simd::detect();

        let simd_start = Instant::now();
        let _simd_eq = sz_orm_core::simd::batch_compare_eq(&ids, target, simd_avail);
        let _simd_in = sz_orm_core::simd::batch_compare_in(&ids, &set, simd_avail);
        let simd_elapsed = simd_start.elapsed().as_micros() as f64;

        let scalar_start = Instant::now();
        let _scalar_eq: Vec<bool> = ids.iter().map(|&v| v == target).collect();
        let _scalar_in: Vec<bool> = ids.iter().map(|&v| set.contains(&v)).collect();
        let scalar_elapsed = scalar_start.elapsed().as_micros() as f64;

        let simd_throughput = if simd_elapsed > 0.0 {
            (ids.len() as f64) * 2.0 * 1_000_000.0 / simd_elapsed
        } else {
            0.0
        };
        let scalar_throughput = if scalar_elapsed > 0.0 {
            (ids.len() as f64) * 2.0 * 1_000_000.0 / scalar_elapsed
        } else {
            0.0
        };
        let speedup = if scalar_throughput > 0.0 {
            simd_throughput / scalar_throughput
        } else {
            1.0
        };

        Ok(Self {
            simd_throughput_ops: simd_throughput,
            scalar_throughput_ops: scalar_throughput,
            speedup,
            simd_available: simd_avail != sz_orm_core::simd::SimdAvailability::None,
        })
    }

    async fn fetch_ids(
        backend: DbBackend,
        connection: &str,
        dataset_size: usize,
    ) -> Result<Vec<i64>, BenchError> {
        match backend {
            DbBackend::Sqlite => {
                let pool = sqlx::sqlite::SqlitePoolOptions::new()
                    .max_connections(2)
                    .connect(connection)
                    .await
                    .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
                let rows = sqlx::query("SELECT id FROM bench_users ORDER BY id LIMIT ?")
                    .bind(dataset_size as i64)
                    .fetch_all(&pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                pool.close().await;
                Ok(rows.iter().map(|r| r.get::<i64, _>("id")).collect())
            }
            DbBackend::Mysql => {
                let pool = sqlx::mysql::MySqlPoolOptions::new()
                    .max_connections(2)
                    .connect(connection)
                    .await
                    .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
                let rows = sqlx::query("SELECT id FROM bench_users ORDER BY id LIMIT ?")
                    .bind(dataset_size as i64)
                    .fetch_all(&pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                pool.close().await;
                Ok(rows.iter().map(|r| r.get::<i64, _>("id")).collect())
            }
            DbBackend::Postgres => {
                let pool = sqlx::postgres::PgPoolOptions::new()
                    .max_connections(2)
                    .connect(connection)
                    .await
                    .map_err(|e| BenchError::DbConnectFailed(e.to_string()))?;
                let rows = sqlx::query("SELECT id FROM bench_users ORDER BY id LIMIT $1")
                    .bind(dataset_size as i64)
                    .fetch_all(&pool)
                    .await
                    .map_err(|e| BenchError::QueryFailed(e.to_string()))?;
                pool.close().await;
                Ok(rows.iter().map(|r| r.get::<i64, _>("id")).collect())
            }
            DbBackend::Oracle => Err(BenchError::QueryFailed(
                "Oracle fetch_ids 将在 M3-T2 中实现".into(),
            )),
        }
    }
}

/// 多框架对标编排（v7.4.0 新增）
///
/// 对 `config.compare_frameworks` 中所有框架在相同工作负载下执行基准。
/// 对标框架不可用时跳过并在报告中标注"对标框架不可用"及原因，继续 sz-orm 自身基准。
pub async fn run_workload_real_multi_framework(
    workload: WorkloadType,
    config: &BenchConfig,
) -> Result<Vec<BenchResult>, BenchError> {
    let mut results = Vec::new();
    for framework in &config.compare_frameworks {
        match run_workload_real(*framework, workload, config).await {
            Ok(result) => results.push(result),
            Err(e) => {
                results.push(BenchResult::from_latencies_ext(
                    *framework,
                    workload,
                    vec![],
                    0,
                    0,
                    0,
                    false,
                    crate::validate_db_connection(&config.db_connection)
                        .unwrap_or(DbBackend::Sqlite),
                    None,
                    config.dataset_size,
                ));
                eprintln!("[warn] 框架 {framework:?} 不可用: {e}");
            }
        }
    }
    Ok(results)
}

// ===================== E6 修复批七（2026-12-11）：sea_orm_statement 重写器精确契约 =====================
//
// 变异体（D:\mutb6\out\bench missed）：real_db.rs:999:27 replace += with -=。
// `param += 1` 生成 PG 顺序占位符 `$1, $2, ...`；`-= 1` 首参得 `$-1`、后续错位，
// 下发给 PG 即语法错。既有真库测试只跑 SQLite（backend == Postgres 分支不进入），
// 故 missed。本模块离线断言重写器逐字节契约（私有 fn 同 crate 直调）。
#[cfg(all(test, feature = "real-bench"))]
mod sea_orm_statement_rewrite_tests {
    use super::sea_orm_statement;

    #[test]
    fn postgres_placeholders_rewritten_in_order() {
        // += 精确契约：? 依序 → $1, $2, $3（-= 突变得 $-1/$0/$-1 → 红）
        let stmt = sea_orm_statement(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT * FROM t WHERE a = ? AND b = ? AND c = ?",
            [],
        );
        assert_eq!(
            stmt.sql, "SELECT * FROM t WHERE a = $1 AND b = $2 AND c = $3",
            "PG 占位符必须依序重写为 $N，实际: {}",
            stmt.sql
        );
    }

    #[test]
    fn postgres_placeholder_in_string_literal_not_rewritten() {
        // 单引号字面量内的 ? 不改写（994/998 系列突变守卫回归锚）
        let stmt = sea_orm_statement(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT 'a?b' AS q, ? FROM t",
            [],
        );
        assert_eq!(
            stmt.sql, "SELECT 'a?b' AS q, $1 FROM t",
            "字面量内 ? 必须原样保留，实际: {}",
            stmt.sql
        );
    }

    #[test]
    fn non_postgres_backend_keeps_question_marks() {
        // SQLite/MySQL 保持 ? 不变（995:33 delete ! 突变守卫：取反后 SQLite 也被改写）
        let stmt = sea_orm_statement(
            sea_orm::DatabaseBackend::Sqlite,
            "SELECT * FROM t WHERE a = ? AND b = ?",
            [],
        );
        assert_eq!(
            stmt.sql, "SELECT * FROM t WHERE a = ? AND b = ?",
            "SQLite 后端占位符必须原样保留，实际: {}",
            stmt.sql
        );
    }
}
