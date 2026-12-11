//! E6 修复批七（2026-12-11）：DbError 状态码映射行为级契约。
//!
//! 杀发布 diff 变异 missed（D:\mutb6\out\core-error\mutants.out\missed.txt）：
//! - error.rs:399:13 delete match arm `QueryTimeout(_) => 504`（http_status）——
//!   删臂后落入 `_ => 500`，既有 test_http_status_gateway_timeout 只断言
//!   ConnectionTimeout/PoolError::Timeout，未覆盖 QueryTimeout → 补精确断言；
//! - error.rs:427:9 replace grpc_status_code -> u32 with 0——既有 grpc 断言
//!   群在本 crate src 内、且 2026-12-11 复跑取证系 stale-build 假 missed
//!   （mutant log 零 Compiling 行），此处经外部 crate 公共 API 全量复核兜底。
//!
//! 契约源：error.rs http_status/grpc_status_code doc 注释与实现。

use sz_orm_core::DbError;
use sz_orm_core::PoolError;

#[test]
fn http_status_query_timeout_is_gateway_timeout() {
    // QueryTimeout(_) => 504（删臂突变落 _ => 500 → 红）
    assert_eq!(
        DbError::QueryTimeout(std::time::Duration::from_secs(5)).http_status(),
        504
    );
}

#[test]
fn grpc_status_code_full_contract() {
    // 3 INVALID_ARGUMENT
    assert_eq!(DbError::InvalidInput("bad".into()).grpc_status_code(), 3);
    assert_eq!(DbError::Validation("fail".into()).grpc_status_code(), 3);
    assert_eq!(DbError::ConfigError("cfg".into()).grpc_status_code(), 3);
    // 4 DEADLINE_EXCEEDED（含 QueryTimeout 臂）
    assert_eq!(
        DbError::ConnectionTimeout("t".into()).grpc_status_code(),
        4
    );
    assert_eq!(
        DbError::QueryTimeout(std::time::Duration::from_secs(5)).grpc_status_code(),
        4
    );
    assert_eq!(
        DbError::PoolError(PoolError::Timeout).grpc_status_code(),
        4
    );
    // 5 NOT_FOUND
    assert_eq!(DbError::NotFound("user".into()).grpc_status_code(), 5);
    // 6 ALREADY_EXISTS / UNIQUE
    assert_eq!(DbError::AlreadyExists("x".into()).grpc_status_code(), 6);
    assert_eq!(
        DbError::UniqueViolation("u".into()).grpc_status_code(),
        6
    );
    // 7 PERMISSION_DENIED
    assert_eq!(DbError::TenantError("t".into()).grpc_status_code(), 7);
    // 8 RESOURCE_EXHAUSTED
    assert_eq!(
        DbError::PoolError(PoolError::Exhausted).grpc_status_code(),
        8
    );
    assert_eq!(DbError::PoolError(PoolError::Closed).grpc_status_code(), 8);
    assert_eq!(
        DbError::CacheError(sz_orm_core::CacheError::Internal("e".into())).grpc_status_code(),
        8
    );
    // 9 FAILED_PRECONDITION
    assert_eq!(
        DbError::ConstraintViolation("c".into()).grpc_status_code(),
        9
    );
    assert_eq!(
        DbError::ForeignKeyViolation("f".into()).grpc_status_code(),
        9
    );
    assert_eq!(DbError::NullValue("n".into()).grpc_status_code(), 9);
    // 12 UNIMPLEMENTED
    assert_eq!(DbError::Unsupported("feat".into()).grpc_status_code(), 12);
    // 13 INTERNAL
    assert_eq!(DbError::SerdeError("s".into()).grpc_status_code(), 13);
    // 14 UNAVAILABLE
    assert_eq!(DbError::ConnectionError("c".into()).grpc_status_code(), 14);
    assert_eq!(
        DbError::ConnectionRefused("r".into()).grpc_status_code(),
        14
    );
    // 2 UNKNOWN（通配臂）
    assert_eq!(DbError::QueryError("q".into()).grpc_status_code(), 2);
    assert_eq!(DbError::Internal("i".into()).grpc_status_code(), 2);
    // Contextual 委托
    let ctx = DbError::NotFound("n".into()).with_context("op");
    assert_eq!(ctx.grpc_status_code(), 5);
    let ctx504 = DbError::QueryTimeout(std::time::Duration::from_secs(1)).with_context("op");
    assert_eq!(ctx504.grpc_status_code(), 4);
}

#[test]
fn http_status_full_contract_spot_checks() {
    // 全合同抽查（http_status 面既有断言在 src 内，此处外部视角复核核心档位）
    assert_eq!(DbError::InvalidInput("b".into()).http_status(), 400);
    assert_eq!(DbError::NotFound("n".into()).http_status(), 404);
    assert_eq!(DbError::AlreadyExists("a".into()).http_status(), 409);
    assert_eq!(DbError::Unsupported("u".into()).http_status(), 501);
    assert_eq!(
        DbError::ConnectionError("c".into()).http_status(),
        502
    );
    assert_eq!(
        DbError::PoolError(PoolError::Exhausted).http_status(),
        503
    );
    assert_eq!(
        DbError::ConnectionTimeout("t".into()).http_status(),
        504
    );
    assert_eq!(DbError::QueryError("q".into()).http_status(), 500);
}
