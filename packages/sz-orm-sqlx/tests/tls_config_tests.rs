//! P0-F03（2026-11-30 生产就绪整改）：TLS 配置必须真实进入建连路径并失败关闭。
//!
//! 修复前：`UnifiedPool::connect_with_config` 只根据 DSN 创建 handle，
//! `PoolConfig.tls` 的 `TlsConfig.enabled/ca_cert_path/...` 完全未被消费——
//! 用户设置 TLS 后得到「配置成功但实际未启用」的假象。
//! 修复后：
//! - SQLite（嵌入式，无网络传输层）启用 TLS → `DbError::Unsupported`（失败关闭）
//! - MySQL/PostgreSQL 启用 TLS：必须显式配置 `ca_cert_path` 且文件存在；
//!   客户端证书/私钥必须成对配置且文件存在；TLS 选项注入 sqlx connect options
//! - Oracle/MSSQL 后端启用 TLS → `DbError::Unsupported`（未接线即拒绝）
//! - `enabled = false` 维持既有非 TLS 路径
//!
//! 真 TLS 握手验证（PG + 测试 CA）需要真实 TLS 实例，由 env 门控的
//! `--ignored` 测试承担；本文件全部为离线可复现的失败关闭语义验证。

use sz_orm_core::{DbError, PoolConfigBuilder, TlsConfig};
use sz_orm_sqlx::UnifiedPool;

fn tls_config(enabled: bool) -> TlsConfig {
    TlsConfig {
        enabled,
        ..Default::default()
    }
}

#[tokio::test]
async fn enabled_tls_without_backend_support_fails_closed() {
    let mut config = PoolConfigBuilder::new().build().unwrap();
    config.tls = Some(tls_config(true));
    let result = UnifiedPool::connect_with_config("sqlite::memory:", config).await;
    let err = result.unwrap_err();
    assert!(
        matches!(err, DbError::Unsupported(_)),
        "expected DbError::Unsupported, got {err:?}"
    );
}

#[tokio::test]
async fn enabled_tls_without_ca_fails_closed_before_connect() {
    // MySQL + TLS 启用但未配置 CA：必须在任何网络连接尝试之前失败关闭
    //（端口 33061 无实例，若实现正确根本不会发起连接）。
    let mut config = PoolConfigBuilder::new().build().unwrap();
    config.tls = Some(tls_config(true));
    let result = UnifiedPool::connect_with_config(
        "mysql://root:pass@127.0.0.1:33061/sz_orm_tls_probe",
        config,
    )
    .await;
    let err = result.unwrap_err();
    assert!(
        matches!(err, DbError::Unsupported(_) | DbError::ConfigError(_)),
        "expected fail-closed TLS validation error, got {err:?}"
    );
}

#[tokio::test]
async fn enabled_tls_with_missing_ca_file_fails_closed() {
    let mut config = PoolConfigBuilder::new().build().unwrap();
    config.tls = Some(TlsConfig {
        enabled: true,
        ca_cert_path: Some("Z:/nonexistent/tls/ca.pem".to_string()),
        ..Default::default()
    });
    let result = UnifiedPool::connect_with_config(
        "postgres://postgres:pass@127.0.0.1:54329/sz_orm_tls_probe",
        config,
    )
    .await;
    let err = result.unwrap_err();
    assert!(
        matches!(err, DbError::ConfigError(_)),
        "expected DbError::ConfigError for missing CA file, got {err:?}"
    );
}

#[tokio::test]
async fn enabled_tls_with_unpaired_client_cert_fails_closed() {
    let mut config = PoolConfigBuilder::new().build().unwrap();
    config.tls = Some(TlsConfig {
        enabled: true,
        ca_cert_path: Some("Z:/nonexistent/tls/ca.pem".to_string()),
        client_cert_path: Some("Z:/nonexistent/tls/client.pem".to_string()),
        client_key_path: None,
        ..Default::default()
    });
    let result = UnifiedPool::connect_with_config(
        "mysql://root:pass@127.0.0.1:33061/sz_orm_tls_probe",
        config,
    )
    .await;
    let err = result.unwrap_err();
    assert!(
        matches!(err, DbError::ConfigError(_)),
        "expected DbError::ConfigError for unpaired client cert, got {err:?}"
    );
}

#[tokio::test]
async fn disabled_tls_keeps_existing_connect_path() {
    // TLS 配置存在但 enabled=false：行为与未配置完全一致（SQLite 可连）。
    let mut config = PoolConfigBuilder::new().build().unwrap();
    config.tls = Some(tls_config(false));
    let pool = UnifiedPool::connect_with_config("sqlite::memory:", config)
        .await
        .expect("disabled TLS must not affect connect");
    let mut conn = pool.acquire().await.expect("acquire");
    let rows = conn.query("SELECT 1 AS one").await.expect("query");
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn no_tls_config_keeps_existing_connect_path() {
    let config = PoolConfigBuilder::new().build().unwrap();
    let pool = UnifiedPool::connect_with_config("sqlite::memory:", config)
        .await
        .expect("plain connect must keep working");
    let mut conn = pool.acquire().await.expect("acquire");
    let rows = conn.query("SELECT 1 AS one").await.expect("query");
    assert_eq!(rows.len(), 1);
}

// —— 真实 TLS 握手验证（需要 TLS 化的数据库实例，env 门控 not-run 不冒充通过）——
//
// CI 供给 TLS PostgreSQL 后可移除 ignore：
//   环境变量名 SZ_ORM_TLS_PG_URL，值为带 sslmode=verify-full 的 PostgreSQL 连接 URL
//   （凭据不入库，由 CI secret 注入——G9 凭据扫描门禁要求此处不得出现连接串字面量）
// 预期：ca_cert_path 指向正确 CA → 连接成功；指向错误 CA → 连接失败。
// 错误 CA 臂优先取 SZ_ORM_TLS_PG_WRONG_CA_PATH（真实存在但签发者不同的 CA——
// 走真 TLS 握手拒绝路径，E2 2026-12-09 实测 invalid peer certificate: UnknownIssuer）；
// 未设置时退回不存在的路径（走 pre-connect ConfigError 失败关闭路径）。
#[tokio::test]
#[ignore = "requires a TLS-enabled PostgreSQL instance: set SZ_ORM_TLS_PG_URL"]
async fn pg_tls_wrong_ca_must_fail_and_valid_ca_must_connect() {
    let url = std::env::var("SZ_ORM_TLS_PG_URL").expect("set SZ_ORM_TLS_PG_URL");
    let wrong_ca = std::env::var("SZ_ORM_TLS_PG_WRONG_CA_PATH")
        .unwrap_or_else(|_| "Z:/nonexistent/wrong-ca.pem".to_string());
    let mut bad = PoolConfigBuilder::new().build().unwrap();
    bad.tls = Some(TlsConfig {
        enabled: true,
        ca_cert_path: Some(wrong_ca),
        ..Default::default()
    });
    assert!(
        UnifiedPool::connect_with_config(&url, bad).await.is_err(),
        "wrong CA must not connect"
    );

    let ca = std::env::var("SZ_ORM_TLS_PG_CA_PATH").expect("set SZ_ORM_TLS_PG_CA_PATH");
    let mut good = PoolConfigBuilder::new().build().unwrap();
    good.tls = Some(TlsConfig {
        enabled: true,
        ca_cert_path: Some(ca),
        ..Default::default()
    });
    UnifiedPool::connect_with_config(&url, good)
        .await
        .expect("valid CA must connect");
}
