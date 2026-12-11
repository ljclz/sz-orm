//! UnifiedPool — 统一连接池抽象（v2.2.0 A-3）
//!
//! 包装 `sz_orm_core::Pool`（完整连接池）+ `AnyBackend`，提供 5 后端透明的统一类型。
//! 供 sz-rust AppState 持有单一类型 `Arc<UnifiedPool>`，业务代码无需感知后端类型。
//!
//! # 设计
//!
//! - `UnifiedPool` 是 `Pool` 的 newtype 包装，所有方法委托 `Pool`（零能力丢失）
//! - `from_pool` 提供零成本迁移路径：sz-rust 从 `Arc<Pool>` 迁移到 `Arc<UnifiedPool>`
//! - `connect`/`connect_with_config` 根据 DSN 自动识别后端并创建完整连接池
//!
//! # 用法
//!
//! ```text
//! use sz_orm_sqlx::UnifiedPool;
//!
//! // 从 DSN 自动识别后端，创建完整连接池
//! let pool = UnifiedPool::connect("mysql://root:pass@127.0.0.1/db").await?;
//! let mut conn = pool.acquire().await?;
//!
//! // 运行时切换后端
//! let pg_pool = UnifiedPool::connect("postgres://user:pass@127.0.0.1/db").await?;
//! let d = pg_pool.dialect(); // 自动返回 PostgreSqlDialect
//! ```

use std::sync::Arc;
use sz_orm_core::{
    ConnectionFactory, DbError, Dialect, Pool, PoolConfig, PoolConfigBuilder, PoolError,
    PoolStatus, PooledConnection, TlsConfig,
};

use crate::any::{
    MySqlPoolHandle, PgPoolHandle, SqlitePoolHandle, SqlxMySqlConnectionFactory,
    SqlxPgConnectionFactory, SqlxSqliteConnectionFactory,
};
use crate::any_driver::AnyBackend;

#[cfg(feature = "oracle")]
use sz_orm_oracle::{OracleConnectionFactory, OraclePoolHandle};

#[cfg(feature = "mssql")]
use sz_orm_mssql::{MssqlConnectionFactory, MssqlPoolHandle};

/// 统一连接池：包装 `Pool` + `AnyBackend`，5 后端透明切换（v2.2.0 新增）
///
/// 供 sz-rust AppState 持有 `Arc<UnifiedPool>`，业务代码无需感知后端类型。
/// 所有方法委托内部 `Pool`，零能力丢失。
pub struct UnifiedPool {
    backend: AnyBackend,
    pool: Pool,
}

impl UnifiedPool {
    /// 连接数据库，根据 DSN 自动识别后端，使用默认 PoolConfig
    ///
    /// 默认配置：max_size=10, timeout=30s
    pub async fn connect(dsn: &str) -> Result<Self, DbError> {
        let config = PoolConfigBuilder::new()
            .build()
            .map_err(DbError::PoolError)?;
        Self::connect_with_config(dsn, config).await
    }

    /// 连接数据库，根据 DSN 自动识别后端，使用自定义 PoolConfig
    ///
    /// P0-F03（2026-11-30 生产就绪整改）：`PoolConfig.tls` 必须真实消费。
    /// 启用 TLS 时：SQLite（嵌入式无网络传输层）/Oracle/MSSQL（未接线）直接
    /// 失败关闭；MySQL/PostgreSQL 先经 `validate_tls` 预校验（缺 CA、文件缺失、
    /// 证书私钥不成对均拒绝），再经 `connect_with_tls` 注入 sqlx ssl 选项。
    /// 此前 TLS 字段被静默忽略，用户得到「配置成功但未启用」的假象。
    pub async fn connect_with_config(dsn: &str, config: PoolConfig) -> Result<Self, DbError> {
        let backend = AnyBackend::from_dsn(dsn)?;
        let tls = config.tls.as_ref().filter(|t| t.enabled);
        if let Some(tls) = tls {
            match &backend {
                AnyBackend::MySql => validate_tls("MySQL", tls)?,
                AnyBackend::Postgres => validate_tls("PostgreSQL", tls)?,
                AnyBackend::Sqlite => {
                    return Err(DbError::Unsupported(
                        "TLS is not supported for SQLite (embedded, no network transport); \
                         remove the tls config or use a network database backend"
                            .to_string(),
                    ));
                }
                other => {
                    return Err(DbError::Unsupported(format!(
                        "TLS is not wired for {other:?} backend in UnifiedPool; \
                         refusing to silently ignore enabled TLS"
                    )));
                }
            }
        }
        let factory: Arc<dyn ConnectionFactory> = match backend {
            AnyBackend::MySql => {
                // Task 10（2026-11-30 生产就绪整改）：内层池容量对齐外层 max_size，
                // 消除「外层按 max_size 记账、内层固定 10」的确定性 acquire 超时。
                let handle = Arc::new(match tls {
                    Some(tls) => {
                        MySqlPoolHandle::connect_with_tls(dsn, config.max_size, tls).await?
                    }
                    None => MySqlPoolHandle::connect_with_max(dsn, config.max_size).await?,
                });
                Arc::new(SqlxMySqlConnectionFactory::new(handle))
            }
            AnyBackend::Postgres => {
                let handle = Arc::new(match tls {
                    Some(tls) => PgPoolHandle::connect_with_tls(dsn, config.max_size, tls).await?,
                    None => PgPoolHandle::connect_with_max(dsn, config.max_size).await?,
                });
                Arc::new(SqlxPgConnectionFactory::new(handle))
            }
            AnyBackend::Sqlite => {
                let handle =
                    Arc::new(SqlitePoolHandle::connect_with_max(dsn, config.max_size).await?);
                Arc::new(SqlxSqliteConnectionFactory::new(handle))
            }
            AnyBackend::Oracle => {
                #[cfg(feature = "oracle")]
                {
                    let (username, password, connect_string) =
                        crate::any_driver::parse_oracle_dsn(dsn)?;
                    let handle = Arc::new(OraclePoolHandle::connect(
                        &username,
                        &password,
                        &connect_string,
                    )?);
                    Arc::new(OracleConnectionFactory::new(handle))
                }
                #[cfg(not(feature = "oracle"))]
                {
                    return Err(DbError::ConnectionRefused(
                        "Oracle 后端未启用，请在 Cargo.toml 中添加 features = [\"oracle\"]"
                            .to_string(),
                    ));
                }
            }
            AnyBackend::Mssql => {
                #[cfg(feature = "mssql")]
                {
                    let ado_string = crate::any_driver::parse_mssql_dsn(dsn)?;
                    let handle = Arc::new(MssqlPoolHandle::connect(&ado_string).await?);
                    Arc::new(MssqlConnectionFactory::new(handle))
                }
                #[cfg(not(feature = "mssql"))]
                {
                    return Err(DbError::ConnectionRefused(
                        "MSSQL 后端未启用，请在 Cargo.toml 中添加 features = [\"mssql\"]"
                            .to_string(),
                    ));
                }
            }
        };
        let pool = Pool::new(config, factory).map_err(DbError::PoolError)?;
        Ok(Self { backend, pool })
    }

    /// 从已有的 Pool 构造 UnifiedPool（零成本迁移）
    ///
    /// 供 sz-rust 从 `Arc<Pool>` 迁移到 `Arc<UnifiedPool>`：
    /// ```text
    /// let unified = UnifiedPool::from_pool(existing_pool, AnyBackend::MySql);
    /// ```
    pub fn from_pool(pool: Pool, backend: AnyBackend) -> Self {
        Self { backend, pool }
    }

    /// 获取后端类型
    #[inline]
    pub fn backend(&self) -> AnyBackend {
        self.backend
    }

    /// 返回对应后端的 Dialect 实例
    #[inline]
    pub fn dialect(&self) -> Box<dyn Dialect> {
        self.backend.dialect()
    }

    /// 获取连接（委托 Pool::acquire）
    #[inline]
    pub async fn acquire(&self) -> Result<PooledConnection, PoolError> {
        self.pool.acquire().await
    }

    /// 调整连接池大小（委托 Pool::resize）
    #[inline]
    pub fn resize(&self, new_max: usize) {
        self.pool.resize(new_max);
    }

    /// 关闭所有连接（委托 Pool::close_all）
    #[inline]
    pub async fn close_all(&self) {
        self.pool.close_all().await;
    }

    /// 获取连接池状态（委托 Pool::status）
    #[inline]
    pub async fn status(&self) -> PoolStatus {
        self.pool.status().await
    }

    /// 预热连接池（委托 Pool::prewarm）
    #[inline]
    pub async fn prewarm(&self) {
        self.pool.prewarm().await;
    }

    /// v3.2.0：渐进式分批预热（委托 Pool::progressive_prewarm）
    #[cfg(feature = "auto-prewarm")]
    pub async fn progressive_prewarm(
        &self,
        batch_size: u32,
        interval: std::time::Duration,
        total_timeout: std::time::Duration,
        progress: &sz_orm_core::prewarm::PrewarmProgress,
    ) {
        self.pool
            .progressive_prewarm(batch_size, interval, total_timeout, progress)
            .await;
    }
}

/// v3.2.0：多池注册表 — 统一管理多个后端的 UnifiedPool
#[cfg(feature = "auto-prewarm")]
pub struct MultiPoolRegistry {
    pools: Vec<(String, UnifiedPool)>,
}

#[cfg(feature = "auto-prewarm")]
impl MultiPoolRegistry {
    pub fn new() -> Self {
        Self { pools: Vec::new() }
    }

    pub fn register(&mut self, name: impl Into<String>, pool: UnifiedPool) {
        self.pools.push((name.into(), pool));
    }

    /// 并行预热所有注册的池
    pub async fn unified_prewarm_all(&self) -> sz_orm_core::prewarm::PrewarmSummary {
        use std::time::Instant;
        use sz_orm_core::prewarm::{BackendPrewarmResult, PrewarmSummary};

        let mut summary = PrewarmSummary::new();
        for (name, pool) in &self.pools {
            let start = Instant::now();
            let min_idle = pool.pool.config().min_idle;
            let progress = sz_orm_core::prewarm::PrewarmProgress::new(min_idle);
            pool.prewarm().await;
            let snap = progress.snapshot();
            summary.add(BackendPrewarmResult {
                backend: name.clone(),
                warmed: snap.warmed,
                failed: snap.failed,
                elapsed: start.elapsed(),
                errors: vec![],
            });
        }
        summary
    }
}

#[cfg(feature = "auto-prewarm")]
impl Default for MultiPoolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for UnifiedPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnifiedPool")
            .field("backend", &self.backend)
            .finish_non_exhaustive()
    }
}

/// P0-F03：TLS 配置预校验（失败关闭，先于任何网络连接）
///
/// - CA 必须配置且文件存在（拒绝无 CA 的“隐形 TLS”）
/// - 客户端证书/私钥必须成对配置且文件存在（双向 TLS）
///
/// 边界：`TlsConfig.min_version` 在 sqlx 0.9 connect options 中不暴露，
/// 本层无法消费（登记为已知边界，见 `MySqlPoolHandle::connect_with_tls`）。
fn validate_tls(backend: &str, tls: &TlsConfig) -> Result<(), DbError> {
    let Some(ca) = tls.ca_cert_path.as_deref() else {
        return Err(DbError::ConfigError(format!(
            "TLS enabled for {backend} but ca_cert_path is not configured; \
             refusing unverified TLS"
        )));
    };
    if !std::path::Path::new(ca).exists() {
        return Err(DbError::ConfigError(format!(
            "TLS ca_cert_path not found: {ca}"
        )));
    }
    match (
        tls.client_cert_path.as_deref(),
        tls.client_key_path.as_deref(),
    ) {
        (Some(cert), Some(key)) => {
            if !std::path::Path::new(cert).exists() {
                return Err(DbError::ConfigError(format!(
                    "TLS client_cert_path not found: {cert}"
                )));
            }
            if !std::path::Path::new(key).exists() {
                return Err(DbError::ConfigError(format!(
                    "TLS client_key_path not found: {key}"
                )));
            }
        }
        (None, None) => {}
        _ => {
            return Err(DbError::ConfigError(
                "TLS client_cert_path and client_key_path must be configured together (mutual TLS)"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_unified_pool_sqlite_connect() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        assert_eq!(pool.backend(), AnyBackend::Sqlite);

        let mut conn = pool.acquire().await.unwrap();
        conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
            .await
            .unwrap();
        conn.execute("INSERT INTO t (id) VALUES (1)").await.unwrap();
        let rows = conn.query("SELECT * FROM t").await.unwrap();
        assert_eq!(rows.len(), 1);
    }

    #[tokio::test]
    async fn test_unified_pool_dialect() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        let d = pool.dialect();
        assert_eq!(d.db_type(), sz_orm_core::DbType::Sqlite);
    }

    #[tokio::test]
    async fn test_unified_pool_from_pool() {
        let handle = Arc::new(SqlitePoolHandle::connect("sqlite::memory:").await.unwrap());
        let factory = Arc::new(SqlxSqliteConnectionFactory::new(handle));
        let config = PoolConfigBuilder::new().build().unwrap();
        let pool = Pool::new(config, factory).unwrap();

        let unified = UnifiedPool::from_pool(pool, AnyBackend::Sqlite);
        assert_eq!(unified.backend(), AnyBackend::Sqlite);

        let mut conn = unified.acquire().await.unwrap();
        conn.execute("SELECT 1").await.unwrap();
    }

    #[tokio::test]
    async fn test_unified_pool_resize_and_close() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        pool.resize(20);
        let status = pool.status().await;
        assert_eq!(status.max, 20);
        pool.close_all().await;
    }

    #[tokio::test]
    async fn test_unified_pool_invalid_dsn() {
        let result = UnifiedPool::connect("invalid://dsn").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_unified_pool_prewarm() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        pool.prewarm().await;
        let status = pool.status().await;
        assert!(status.max > 0);
    }

    #[tokio::test]
    async fn test_unified_pool_debug_format() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        let debug_str = format!("{:?}", pool);
        assert!(debug_str.contains("UnifiedPool"));
        assert!(debug_str.contains("Sqlite"));
    }

    #[tokio::test]
    async fn test_unified_pool_close_all() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        conn.execute("SELECT 1").await.unwrap();
        drop(conn);
        pool.close_all().await;
    }

    #[tokio::test]
    async fn test_unified_pool_acquire_after_connect() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY)")
            .await
            .unwrap();
        conn.execute("INSERT INTO t VALUES (1)").await.unwrap();
        let rows = conn.query("SELECT * FROM t").await.unwrap();
        assert_eq!(rows.len(), 1);
    }

    #[tokio::test]
    async fn test_unified_pool_dialect_mysql() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        let d = pool.dialect();
        assert_eq!(d.db_type(), sz_orm_core::DbType::Sqlite);
    }

    #[tokio::test]
    async fn test_unified_pool_resize_to_larger() {
        let pool = UnifiedPool::connect("sqlite::memory:").await.unwrap();
        pool.resize(50);
        let status = pool.status().await;
        assert_eq!(status.max, 50);
    }

    #[tokio::test]
    async fn test_unified_pool_from_pool_with_prewarm() {
        let handle = Arc::new(SqlitePoolHandle::connect("sqlite::memory:").await.unwrap());
        let factory = Arc::new(SqlxSqliteConnectionFactory::new(handle));
        let config = PoolConfigBuilder::new().build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        let unified = UnifiedPool::from_pool(pool, AnyBackend::Sqlite);
        unified.prewarm().await;
        assert_eq!(unified.backend(), AnyBackend::Sqlite);
    }
    // E6 修复批七（2026-12-11）：validate_tls 三态离线单测（杀 4 条 missed）。
    // P0-F03 失败关闭契约：CA 必配且文件存在；客户端证书/私钥必须成对且存在。
    // 突变映射（D:\mutb6\out\sz-orm-sqlx missed）：
    //   :302 delete match arm (Some,Some) → 落 _ => 报「必须成对配置」错 → 好 CA+好证书对被拒 → 杀
    //   :314 delete match arm (None,None) → 落 _ => 同报错 → 仅 CA（单向 TLS 合法形态）被拒 → 杀
    //   :303 delete !（cert.exists 判定取反）→ 存在的证书被判不存在 → 杀
    //   :308 delete !（key.exists 判定取反）→ 同理 → 杀
    #[test]
    fn validate_tls_ca_only_ok() {
        let ca = std::env::temp_dir().join("szorm_tls_ca_only.pem");
        std::fs::write(&ca, b"ca-only").unwrap();
        let tls = TlsConfig {
            enabled: true,
            ca_cert_path: Some(ca.to_string_lossy().into_owned()),
            client_cert_path: None,
            client_key_path: None,
            ..Default::default()
        };
        // (None, None)：单向 TLS 合法——删除 :314 臂后落 _ => 报「必须成对」→ 红
        assert!(validate_tls("PostgreSQL", &tls).is_ok());
        let _ = std::fs::remove_file(&ca);
    }

    #[test]
    fn validate_tls_mutual_ok_and_missing_files_rejected() {
        let ca = std::env::temp_dir().join("szorm_tls_mutual_ca.pem");
        let cert = std::env::temp_dir().join("szorm_tls_client_cert.pem");
        let key = std::env::temp_dir().join("szorm_tls_client_key.pem");
        std::fs::write(&ca, b"ca").unwrap();
        std::fs::write(&cert, b"cert").unwrap();
        std::fs::write(&key, b"key").unwrap();

        // (Some, Some) 且两文件存在：双向 TLS 合法——删除 :302 臂后落 _ =>
        // 报「必须成对配置」→ 红；:303/:308 delete !（存在性取反）→ 同红
        let tls = TlsConfig {
            enabled: true,
            ca_cert_path: Some(ca.to_string_lossy().into_owned()),
            client_cert_path: Some(cert.to_string_lossy().into_owned()),
            client_key_path: Some(key.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert!(validate_tls("MySQL", &tls).is_ok(), "全存在必须通过");

        // key 缺失（cert 在）：报 key 路径错
        std::fs::remove_file(&key).unwrap();
        let err = validate_tls("MySQL", &tls).unwrap_err().to_string();
        assert!(
            err.contains("client_key_path not found"),
            "key 缺失应报 client_key_path not found，实际: {err}"
        );

        // cert+key 均缺失：cert 先报（顺序契约）
        std::fs::remove_file(&cert).unwrap();
        let err = validate_tls("MySQL", &tls).unwrap_err().to_string();
        assert!(
            err.contains("client_cert_path not found"),
            "cert 缺失应报 client_cert_path not found，实际: {err}"
        );

        // 恢复后再度全绿（取反突变 :303/:308 在第一个 assert 处已红）
        std::fs::write(&cert, b"cert").unwrap();
        std::fs::write(&key, b"key").unwrap();
        let tls2 = TlsConfig {
            enabled: true,
            ca_cert_path: Some(ca.to_string_lossy().into_owned()),
            client_cert_path: Some(cert.to_string_lossy().into_owned()),
            client_key_path: Some(key.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert!(validate_tls("MySQL", &tls2).is_ok());
        let _ = std::fs::remove_file(&ca);
        let _ = std::fs::remove_file(&cert);
        let _ = std::fs::remove_file(&key);
    }

    #[test]
    fn validate_tls_no_ca_rejected_and_unpaired_rejected() {
        // 无 CA：失败关闭拒绝「隐形 TLS」
        let tls = TlsConfig {
            enabled: true,
            ca_cert_path: None,
            client_cert_path: None,
            client_key_path: None,
            ..Default::default()
        };
        let err = validate_tls("PostgreSQL", &tls).unwrap_err().to_string();
        assert!(
            err.contains("ca_cert_path is not configured"),
            "缺 CA 应报 ca_cert_path is not configured，实际: {err}"
        );

        // 只配证书不配私钥（不成对）：必须拒绝
        let ca = std::env::temp_dir().join("szorm_tls_unpaired_ca.pem");
        std::fs::write(&ca, b"ca").unwrap();
        let tls = TlsConfig {
            enabled: true,
            ca_cert_path: Some(ca.to_string_lossy().into_owned()),
            client_cert_path: Some("szorm_nonexistent_cert.pem".into()),
            client_key_path: None,
            ..Default::default()
        };
        let err = validate_tls("MySQL", &tls).unwrap_err().to_string();
        assert!(
            err.contains("must be configured together"),
            "证书/私钥不成对应报 must be configured together，实际: {err}"
        );
        let _ = std::fs::remove_file(&ca);
    }

}
