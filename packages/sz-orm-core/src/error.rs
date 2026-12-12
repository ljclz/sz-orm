//! 错误类型与处理
//!
//! 全操作的集中错误类型定义

use parking_lot::RwLock;
use std::error::Error;
use std::fmt;
use std::io;
use std::sync::{Arc, OnceLock};

/// 错误上报 hook 类型
type ErrorHook = Arc<dyn Fn(&DbError) + Send + Sync>;

/// 全局错误上报 hook 存储（使用 OnceLock 实现 lazy 初始化，无需 once_cell 依赖）
///
/// P3-4 修复：使用 parking_lot::RwLock 替换 std::sync::RwLock，消除锁毒化风险
/// （parking_lot 的 RwLock 不会返回 PoisonError，无需 unwrap()）
static GLOBAL_ERROR_HOOK: OnceLock<RwLock<Option<ErrorHook>>> = OnceLock::new();

/// 获取全局错误 hook 存储的引用
fn error_hook_storage() -> &'static RwLock<Option<ErrorHook>> {
    GLOBAL_ERROR_HOOK.get_or_init(|| RwLock::new(None))
}

/// 设置全局错误上报 hook
///
/// 调用后，所有通过 `trigger_error_hook` 触发的错误都会被传入此 hook。
pub fn set_error_hook(hook: ErrorHook) {
    *error_hook_storage().write() = Some(hook);
}

/// 触发错误 hook（在 DbError 创建/返回时调用）
///
/// 如果未设置 hook，则静默跳过。
pub fn trigger_error_hook(err: &DbError) {
    let storage = error_hook_storage().read();
    if let Some(ref hook) = *storage {
        hook(err);
    }
}

/// 数据库错误类型
#[derive(Debug)]
pub enum DbError {
    /// 查询执行失败
    QueryError(String),

    /// 连接失败
    ConnectionError(String),

    /// 连接被拒绝
    ConnectionRefused(String),

    /// 连接超时
    ConnectionTimeout(String),

    /// Task 9（2026-11-30 生产就绪整改）：查询执行超时（PooledConnection
    /// inherent 执行入口统一受 `PoolConfig.query_timeout` 约束）
    ///
    /// # E9（2026-12-12）：可重试语义收紧
    ///
    /// 本变体**默认不可重试**（`is_retryable() == false`）：超时触发时语句
    /// 可能已在服务端执行完毕，只是响应未及时返回——非幂等写入重试会重复
    /// 执行。幂等操作（SELECT / UPSERT / 唯一键防重写入）的调用方应显式
    /// 使用 `is_retryable_if_idempotent()` 放行重试。连接类超时
    /// （`ConnectionTimeout` / `PoolError::Timeout`）不受影响，仍可重试。
    QueryTimeout(std::time::Duration),

    /// 连接池错误
    PoolError(PoolError),

    /// 缓存错误
    CacheError(CacheError),

    /// 事务错误
    TxError(TxError),

    /// 迁移错误
    MigrationError(String),

    /// 方言不支持
    Unsupported(String),

    /// 配置错误
    ConfigError(String),

    /// 序列化/反序列化错误
    SerdeError(String),

    /// 未找到
    NotFound(String),

    /// 已存在
    AlreadyExists(String),

    /// 约束冲突（通用回退，无法确定具体类型时使用）
    ConstraintViolation(String),

    /// 唯一约束冲突（UNIQUE constraint）
    UniqueViolation(String),

    /// 外键约束冲突（FOREIGN KEY constraint）
    ForeignKeyViolation(String),

    /// 非空字段出现 null 值
    NullValue(String),

    /// 输入非法
    InvalidInput(String),

    /// 内部错误
    Internal(String),

    /// IO 错误
    IoError(String),

    /// 钩子执行失败
    Hook(String),

    /// 多租户错误（如租户 ID 缺失、跨租户访问）
    TenantError(String),

    /// 数据验证失败（业务规则校验未通过，由 before_validate 钩子触发）
    Validation(String),

    /// #6 修复：带上下文链的错误
    ///
    /// 包装原始错误 + 上下文链，用于在错误传播路径上附加调用方上下文。
    /// 通过 `DbError::with_context("operation")` 创建。
    Contextual {
        /// 原始错误（Box 避免递归类型大小爆炸）
        source: Box<DbError>,
        /// 上下文链头节点
        context: ErrorContext,
    },
}

/// #6 修复：错误上下文链节点
///
/// 构成 `Context → Context → ...` 的单向链表，每一层记录
/// `context`（操作描述）与 `span`（可选 tracing span 名称）。
#[derive(Debug, Clone)]
pub struct ErrorContext {
    /// 当前层上下文描述（如 "fetching user by id"）
    pub context: String,
    /// 可选 tracing span 名（如 "user_service"）
    pub span: Option<String>,
    /// 上一层上下文（None 表示链尾）
    pub previous: Option<Box<ErrorContext>>,
}

impl ErrorContext {
    /// 创建新的上下文节点
    pub fn new(context: impl Into<String>) -> Self {
        Self {
            context: context.into(),
            span: None,
            previous: None,
        }
    }

    /// 附加上一层上下文（消费 self，返回新的链头）
    pub fn with_previous(mut self, prev: ErrorContext) -> Self {
        self.previous = Some(Box::new(prev));
        self
    }

    /// 设置 tracing span 名
    pub fn with_span(mut self, span: impl Into<String>) -> Self {
        self.span = Some(span.into());
        self
    }

    /// 遍历上下文链，从最外层到最内层
    pub fn iter(&self) -> impl Iterator<Item = &ErrorContext> {
        let mut current = Some(self);
        std::iter::from_fn(move || {
            let node = current?;
            let result = node;
            current = node.previous.as_deref();
            Some(result)
        })
    }

    /// 格式化为多行字符串（每行一个上下文层）
    pub fn format_chain(&self) -> String {
        self.iter()
            .enumerate()
            .map(|(i, ctx)| {
                if let Some(ref span) = ctx.span {
                    format!("  [{}] {} (span: {})", i, ctx.context, span)
                } else {
                    format!("  [{}] {}", i, ctx.context)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl DbError {
    /// 新建查询错误
    pub fn query(s: impl Into<String>) -> Self {
        DbError::QueryError(s.into())
    }

    /// 新建连接错误
    pub fn connection(s: impl Into<String>) -> Self {
        DbError::ConnectionError(s.into())
    }

    /// 新建未找到错误
    pub fn not_found(s: impl Into<String>) -> Self {
        DbError::NotFound(s.into())
    }

    /// #6 修复：附加错误上下文（消费 self，返回带上下文的新错误）
    ///
    /// 用于在错误传播路径上附加调用方上下文，形成 `error.with_context("operation")`
    /// 链式调用。多次调用会形成上下文链表。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// fn fetch_user(id: i64) -> Result<User, DbError> {
    ///     db.query("SELECT * FROM users WHERE id = ?", &[id.into()])
    ///         .await
    ///         .map_err(|e| e.with_context(format!("fetching user id={}", id)))?;
    ///     // ...
    /// }
    /// ```
    pub fn with_context(self, context: impl Into<String>) -> Self {
        let new_ctx = ErrorContext::new(context);
        // 若已是 Contextual，将原 context 链作为 previous
        match self {
            DbError::Contextual {
                source,
                context: existing_ctx,
            } => {
                let new_ctx = new_ctx.with_previous(existing_ctx);
                DbError::Contextual {
                    source,
                    context: new_ctx,
                }
            }
            other => DbError::Contextual {
                source: Box::new(other),
                context: new_ctx,
            },
        }
    }

    /// #6 修复：附加错误上下文（含 tracing span 名）
    pub fn with_context_in_span(self, context: impl Into<String>, span: impl Into<String>) -> Self {
        let new_ctx = ErrorContext::new(context).with_span(span);
        match self {
            DbError::Contextual {
                source,
                context: existing_ctx,
            } => {
                let new_ctx = new_ctx.with_previous(existing_ctx);
                DbError::Contextual {
                    source,
                    context: new_ctx,
                }
            }
            other => DbError::Contextual {
                source: Box::new(other),
                context: new_ctx,
            },
        }
    }

    /// #6 修复：获取错误上下文链（None 表示无附加上下文）
    pub fn context(&self) -> Option<&ErrorContext> {
        match self {
            DbError::Contextual { context, .. } => Some(context),
            _ => None,
        }
    }

    /// #6 修复：格式化错误上下文链为多行字符串
    pub fn format_context_chain(&self) -> String {
        match self {
            DbError::Contextual { context, .. } => context.format_chain(),
            _ => String::new(),
        }
    }

    /// #6 修复：剥离上下文链，返回原始错误引用
    pub fn root_cause(&self) -> &DbError {
        match self {
            DbError::Contextual { source, .. } => source.root_cause(),
            other => other,
        }
    }

    /// 该错误是否可重试
    ///
    /// # E9 分类语义（2026-12-12 P1 组行为修复）
    ///
    /// - **可重试**：连接类失败（`ConnectionError` / `ConnectionTimeout` /
    ///   `PoolError::Timeout`）——语句尚未到达服务端或未开始执行，重试无重复执行风险；
    /// - **默认不可重试**：`QueryTimeout`——查询超时时语句**可能已在服务端执行**
    ///   （响应未在时限内返回而已），非幂等写入（INSERT/UPDATE）重试会重复执行；
    /// - 逻辑错误（约束冲突/语法错误/未找到等）一律不可重试。
    ///
    /// 执行幂等操作（SELECT、UPSERT、带唯一键约束的写入）的调用方如需对
    /// 查询超时重试，应显式使用 [`DbError::is_retryable_if_idempotent`]。
    pub fn is_retryable(&self) -> bool {
        match self.root_cause() {
            // 查询超时从 retryable 集合移除：重试安全性由调用方按幂等性裁决
            DbError::QueryTimeout(_) => false,
            other => other.root_cause_is_retryable(),
        }
    }

    /// 幂等操作专用：在 [`is_retryable`](Self::is_retryable) 基础上，
    /// 对查询超时（`QueryTimeout`）放行重试
    ///
    /// 仅当调用方确认操作幂等（重复执行结果不变）时才应使用本方法，
    /// 例如 SELECT、`INSERT ... ON CONFLICT DO NOTHING`、以业务唯一键
    /// 防重的 UPSERT。非幂等写入继续使用 [`is_retryable`](Self::is_retryable)。
    ///
    /// # 示例
    ///
    /// ```
    /// use sz_orm_core::DbError;
    ///
    /// let err = DbError::QueryTimeout(std::time::Duration::from_secs(1));
    /// assert!(!err.is_retryable());                     // 默认不可重试
    /// assert!(err.is_retryable_if_idempotent());        // 幂等调用方显式开启
    /// ```
    pub fn is_retryable_if_idempotent(&self) -> bool {
        match self.root_cause() {
            DbError::QueryTimeout(_) => true,
            other => other.is_retryable(),
        }
    }

    /// 生产环境安全摘要（v10.13.0 / M-7 修复 Security.md R-M03）
    ///
    /// [`Display`](std::fmt::Display) 保留完整细节（含数据库原始错误串）供日志/调试；
    /// 将错误返回给最终用户时应改用本方法，避免泄露数据库类型/版本、表名/列名、
    /// SQL 语句片段等内部信息。
    pub fn redacted_summary(&self) -> String {
        match self {
            DbError::QueryError(_) => "query failed".to_string(),
            DbError::QueryTimeout(_) => "query timeout".to_string(),
            DbError::ConnectionError(_)
            | DbError::ConnectionRefused(_)
            | DbError::ConnectionTimeout(_) => "database connection failed".to_string(),
            DbError::PoolError(_) => "connection pool error".to_string(),
            DbError::CacheError(_) => "cache error".to_string(),
            DbError::TxError(_) => "transaction error".to_string(),
            DbError::MigrationError(_) => "migration failed".to_string(),
            DbError::Unsupported(_) => "unsupported operation".to_string(),
            DbError::ConfigError(_) => "invalid configuration".to_string(),
            DbError::SerdeError(_) => "serialization error".to_string(),
            DbError::NotFound(_) => "resource not found".to_string(),
            DbError::AlreadyExists(_) => "resource already exists".to_string(),
            DbError::ConstraintViolation(_)
            | DbError::UniqueViolation(_)
            | DbError::ForeignKeyViolation(_) => "constraint violation".to_string(),
            DbError::NullValue(_) => "null value in non-null column".to_string(),
            DbError::InvalidInput(_) => "invalid input".to_string(),
            DbError::Internal(_) => "internal error".to_string(),
            DbError::IoError(_) => "io error".to_string(),
            DbError::Hook(_) => "hook execution failed".to_string(),
            DbError::TenantError(_) => "tenant access denied".to_string(),
            DbError::Validation(_) => "validation failed".to_string(),
            DbError::Contextual { source, .. } => source.redacted_summary(),
        }
    }

    /// 内部方法：检查根错误是否可重试
    fn root_cause_is_retryable(&self) -> bool {
        match self {
            DbError::Contextual { source, .. } => source.root_cause_is_retryable(),
            DbError::ConnectionError(_)
            | DbError::ConnectionTimeout(_)
            | DbError::QueryTimeout(_)
            | DbError::PoolError(PoolError::Timeout) => true,
            _ => false,
        }
    }

    /// 获取错误码（用于日志/监控）
    pub fn error_code(&self) -> &'static str {
        match self {
            DbError::Contextual { source, .. } => source.error_code(),
            DbError::QueryError(_) => "DB001",
            DbError::ConnectionError(_) => "DB002",
            DbError::ConnectionRefused(_) => "DB003",
            DbError::ConnectionTimeout(_) => "DB004",
            DbError::QueryTimeout(_) => "DB005",
            DbError::PoolError(e) => e.error_code(),
            DbError::CacheError(e) => e.error_code(),
            DbError::TxError(_) => "DB007",
            DbError::MigrationError(_) => "DB008",
            DbError::Unsupported(_) => "DB009",
            DbError::ConfigError(_) => "DB010",
            DbError::SerdeError(_) => "DB011",
            DbError::NotFound(_) => "DB012",
            DbError::AlreadyExists(_) => "DB013",
            DbError::ConstraintViolation(_) => "DB014",
            DbError::UniqueViolation(_) => "DB022",
            DbError::ForeignKeyViolation(_) => "DB023",
            DbError::NullValue(_) => "DB015",
            DbError::InvalidInput(_) => "DB016",
            DbError::Internal(_) => "DB017",
            DbError::IoError(_) => "DB018",
            DbError::Hook(_) => "DB019",
            DbError::TenantError(_) => "DB020",
            DbError::Validation(_) => "DB021",
        }
    }

    /// 映射到 HTTP 状态码（RFC 7231）
    ///
    /// 用于在 HTTP 服务（如 axum/actix）中根据数据库错误返回合适的 HTTP 状态码。
    /// - 400 Bad Request：非法输入、参数校验失败、配置错误
    /// - 404 Not Found：资源未找到
    /// - 409 Conflict：资源已存在、约束冲突（唯一/外键/非空/通用）
    /// - 422 Unprocessable Entity：序列化/反序列化错误
    /// - 500 Internal Server Error：查询失败、内部错误、钩子失败、迁移失败、IO 错误、事务错误、租户错误
    /// - 501 Not Implemented：方言/功能不支持
    /// - 502 Bad Gateway：连接错误、连接被拒绝
    /// - 503 Service Unavailable：连接池耗尽/关闭、缓存错误
    /// - 504 Gateway Timeout：连接超时、连接池获取超时
    pub fn http_status(&self) -> u16 {
        match self {
            DbError::Contextual { source, .. } => source.http_status(),
            DbError::InvalidInput(_) | DbError::Validation(_) | DbError::ConfigError(_) => 400,
            DbError::NotFound(_) => 404,
            DbError::AlreadyExists(_)
            | DbError::ConstraintViolation(_)
            | DbError::UniqueViolation(_)
            | DbError::ForeignKeyViolation(_)
            | DbError::NullValue(_) => 409,
            DbError::SerdeError(_) => 422,
            DbError::Unsupported(_) => 501,
            DbError::ConnectionError(_) | DbError::ConnectionRefused(_) => 502,
            DbError::ConnectionTimeout(_) => 504,
            DbError::QueryTimeout(_) => 504,
            DbError::PoolError(e) => match e {
                PoolError::Timeout => 504,
                PoolError::Exhausted | PoolError::Closed | PoolError::ConnectionFailed(_) => 503,
                _ => 500,
            },
            DbError::CacheError(_) => 503,
            // QueryError/Internal/Hook/MigrationError/IoError/TxError/TenantError 均为服务端内部错误
            _ => 500,
        }
    }

    /// 映射到 gRPC 状态码
    ///
    /// 用于在 gRPC 服务（tonic）中根据数据库错误返回合适的 gRPC 状态码。
    /// 参考：<https://grpc.io/docs/guides/status-codes/>
    /// - 2 UNKNOWN：查询失败、内部错误、钩子失败、迁移失败、IO 错误
    /// - 3 INVALID_ARGUMENT：非法输入、参数校验失败、配置错误
    /// - 4 DEADLINE_EXCEEDED：连接超时、连接池获取超时
    /// - 5 NOT_FOUND：资源未找到
    /// - 6 ALREADY_EXISTS：资源已存在、唯一约束冲突
    /// - 7 PERMISSION_DENIED：租户错误（跨租户访问）
    /// - 8 RESOURCE_EXHAUSTED：连接池耗尽/关闭、缓存错误
    /// - 9 FAILED_PRECONDITION：约束冲突（通用/外键/非空）、事务错误
    /// - 12 UNIMPLEMENTED：方言/功能不支持
    /// - 13 INTERNAL：序列化/反序列化错误
    /// - 14 UNAVAILABLE：连接错误、连接被拒绝、连接创建失败
    pub fn grpc_status_code(&self) -> u32 {
        match self {
            DbError::Contextual { source, .. } => source.grpc_status_code(),
            DbError::InvalidInput(_) | DbError::Validation(_) | DbError::ConfigError(_) => 3,
            DbError::ConnectionTimeout(_) => 4,
            DbError::QueryTimeout(_) => 4,
            DbError::PoolError(PoolError::Timeout) => 4,
            DbError::NotFound(_) => 5,
            DbError::AlreadyExists(_) | DbError::UniqueViolation(_) => 6,
            DbError::TenantError(_) => 7,
            DbError::PoolError(PoolError::Exhausted) | DbError::PoolError(PoolError::Closed) => 8,
            DbError::CacheError(_) => 8,
            DbError::ConstraintViolation(_)
            | DbError::ForeignKeyViolation(_)
            | DbError::NullValue(_)
            | DbError::TxError(_) => 9,
            DbError::Unsupported(_) => 12,
            DbError::SerdeError(_) => 13,
            DbError::ConnectionError(_)
            | DbError::ConnectionRefused(_)
            | DbError::PoolError(PoolError::ConnectionFailed(_)) => 14,
            // QueryError/Internal/Hook/MigrationError/IoError/PoolError(其他) → UNKNOWN
            _ => 2,
        }
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::QueryError(s) => write!(f, "Query error: {}", s),
            DbError::ConnectionError(s) => write!(f, "Connection error: {}", s),
            DbError::ConnectionRefused(s) => write!(f, "Connection refused: {}", s),
            DbError::ConnectionTimeout(s) => write!(f, "Connection timeout: {}", s),
            DbError::QueryTimeout(t) => write!(f, "Query timeout after {:?}", t),
            DbError::PoolError(e) => write!(f, "Pool error: {}", e),
            DbError::CacheError(e) => write!(f, "Cache error: {}", e),
            DbError::TxError(e) => write!(f, "Transaction error: {}", e),
            DbError::MigrationError(s) => write!(f, "Migration error: {}", s),
            DbError::Unsupported(s) => write!(f, "Unsupported: {}", s),
            DbError::ConfigError(s) => write!(f, "Configuration error: {}", s),
            DbError::SerdeError(s) => write!(f, "Serialization error: {}", s),
            DbError::NotFound(s) => write!(f, "Not found: {}", s),
            DbError::AlreadyExists(s) => write!(f, "Already exists: {}", s),
            DbError::ConstraintViolation(s) => write!(f, "Constraint violation: {}", s),
            DbError::UniqueViolation(s) => write!(f, "Unique constraint violation: {}", s),
            DbError::ForeignKeyViolation(s) => write!(f, "Foreign key constraint violation: {}", s),
            DbError::NullValue(s) => write!(f, "Null value: {}", s),
            DbError::InvalidInput(s) => write!(f, "Invalid input: {}", s),
            DbError::Internal(s) => write!(f, "Internal error: {}", s),
            DbError::IoError(s) => write!(f, "IO error: {}", s),
            DbError::Hook(s) => write!(f, "Hook error: {}", s),
            DbError::TenantError(s) => write!(f, "Tenant error: {}", s),
            DbError::Validation(s) => write!(f, "Validation error: {}", s),
            DbError::Contextual {
                context, source, ..
            } => write!(f, "{}: {}", context.context, source),
        }
    }
}

impl Error for DbError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            DbError::PoolError(e) => Some(e),
            DbError::CacheError(e) => Some(e),
            DbError::TxError(e) => Some(e),
            // #6 修复：暴露 Contextual 包装的原始错误，使 std::error::Error::source()
            // 链式遍历可透过 Contextual 层到达根因
            DbError::Contextual { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}

impl From<io::Error> for DbError {
    fn from(err: io::Error) -> Self {
        DbError::IoError(err.to_string())
    }
}

impl From<serde_json::Error> for DbError {
    fn from(err: serde_json::Error) -> Self {
        DbError::SerdeError(err.to_string())
    }
}

impl From<std::num::TryFromIntError> for DbError {
    fn from(err: std::num::TryFromIntError) -> Self {
        DbError::Internal(err.to_string())
    }
}

impl From<std::string::FromUtf8Error> for DbError {
    fn from(err: std::string::FromUtf8Error) -> Self {
        DbError::Internal(err.to_string())
    }
}

impl<T> From<std::sync::PoisonError<T>> for DbError {
    fn from(err: std::sync::PoisonError<T>) -> Self {
        DbError::Internal(format!("RwLock/Mutex poisoned: {}", err))
    }
}

/// 连接池特有错误
#[derive(Debug)]
pub enum PoolError {
    /// 连接池耗尽
    Exhausted,

    /// 获取连接超时
    Timeout,

    /// 连接已被获取
    AlreadyAcquired,

    /// 连接未被获取
    NotAcquired,

    /// 配置非法
    InvalidConfig(String),

    /// 内部错误
    Internal(String),

    /// 连接池已关闭（close_all 后拒绝新 acquire）
    Closed,

    /// 连接创建失败（保留原始错误信息）
    ConnectionFailed(String),

    /// #88 修复：断路器已跳闸，拒绝请求以防级联失败
    ///
    /// 当 `circuit-breaker` feature 启用且 `CircuitBreaker` 处于 `Open` 状态时，
    /// `acquire`/`query_with_timeout` 等方法会返回此错误，避免对下游数据库
    /// 造成更大压力。
    CircuitOpen,

    /// #93 修复：限流器拒绝请求
    ///
    /// 当 `rate-limit` feature 启用且 `RateLimiter` 拒绝当前 key 时返回。
    /// `remaining` 为本次窗口剩余配额（已为 0），`reset_at` 为窗口重置时间戳（毫秒）。
    RateLimited {
        /// 本次窗口剩余配额（已为 0）
        remaining: u64,
        /// 窗口重置时间戳（毫秒）
        reset_at: i64,
    },
}

impl PoolError {
    /// 返回错误对应的业务错误码
    pub fn error_code(&self) -> &'static str {
        match self {
            PoolError::Exhausted => "PL001",
            PoolError::Timeout => "PL002",
            PoolError::AlreadyAcquired => "PL003",
            PoolError::NotAcquired => "PL004",
            PoolError::InvalidConfig(_) => "PL005",
            PoolError::Internal(_) => "PL006",
            PoolError::Closed => "PL007",
            PoolError::ConnectionFailed(_) => "PL008",
            PoolError::CircuitOpen => "PL009",
            PoolError::RateLimited { .. } => "PL010",
        }
    }
}

impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PoolError::Exhausted => write!(f, "Connection pool exhausted"),
            PoolError::Timeout => write!(f, "Connection acquire timeout"),
            PoolError::AlreadyAcquired => write!(f, "Connection already acquired"),
            PoolError::NotAcquired => write!(f, "Connection not acquired"),
            PoolError::InvalidConfig(s) => write!(f, "Invalid pool config: {}", s),
            PoolError::Internal(s) => write!(f, "Internal pool error: {}", s),
            PoolError::Closed => write!(f, "Connection pool closed"),
            PoolError::ConnectionFailed(s) => write!(f, "Connection failed: {}", s),
            PoolError::CircuitOpen => write!(f, "Circuit breaker open"),
            PoolError::RateLimited {
                remaining,
                reset_at,
            } => write!(
                f,
                "Rate limited (remaining: {}, reset_at: {})",
                remaining, reset_at
            ),
        }
    }
}

impl Error for PoolError {}

/// 缓存特有错误
#[derive(Debug, Clone)]
pub enum CacheError {
    /// 键不存在
    NotFound(String),

    /// 序列化错误
    SerializationError(String),

    /// 反序列化错误
    DeserializationError(String),

    /// 连接错误
    ConnectionError(String),

    /// 超时
    Timeout(String),

    /// 内部错误
    Internal(String),
}

impl CacheError {
    /// 返回错误对应的业务错误码
    pub fn error_code(&self) -> &'static str {
        match self {
            CacheError::NotFound(_) => "CH001",
            CacheError::SerializationError(_) => "CH002",
            CacheError::DeserializationError(_) => "CH003",
            CacheError::ConnectionError(_) => "CH004",
            CacheError::Timeout(_) => "CH005",
            CacheError::Internal(_) => "CH006",
        }
    }
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CacheError::NotFound(s) => write!(f, "Cache key not found: {}", s),
            CacheError::SerializationError(s) => write!(f, "Cache serialization error: {}", s),
            CacheError::DeserializationError(s) => write!(f, "Cache deserialization error: {}", s),
            CacheError::ConnectionError(s) => write!(f, "Cache connection error: {}", s),
            CacheError::Timeout(s) => write!(f, "Cache timeout: {}", s),
            CacheError::Internal(s) => write!(f, "Cache internal error: {}", s),
        }
    }
}

impl Error for CacheError {}

impl<T> From<std::sync::PoisonError<T>> for CacheError {
    fn from(err: std::sync::PoisonError<T>) -> Self {
        CacheError::Internal(format!("RwLock poisoned: {}", err))
    }
}

/// 事务状态
///
/// 定义在 `error` 模块以避免 `transaction` ↔ `error` 循环依赖，
/// `transaction` 模块通过 `pub use` 重导出本类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransactionState {
    /// 事务活跃中（已开始但未提交或回滚）
    #[default]
    Active,
    /// 事务已提交
    Committed,
    /// 事务已回滚
    RolledBack,
}

impl fmt::Display for TransactionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransactionState::Active => write!(f, "Active"),
            TransactionState::Committed => write!(f, "Committed"),
            TransactionState::RolledBack => write!(f, "RolledBack"),
        }
    }
}

/// 事务特有错误
#[derive(Debug)]
pub enum TxError {
    /// 事务未开始
    NotStarted,

    /// 事务已开始
    AlreadyStarted,

    /// 事务提交失败
    CommitFailed(String),

    /// 事务回滚失败
    RollbackFailed(String),

    /// 保存点错误
    SavepointError(String),

    /// 不支持嵌套事务
    NestedNotSupported,

    /// 事务不在 Active 状态（用于 execute/query 等操作前置校验）
    NotActive(TransactionState),

    /// 保存点名称非法（包含不支持的字符或以数字开头）
    InvalidSavepointName(String),

    /// 连接已被取走（take_connection 重复调用，或操作时连接已释放）
    ConnectionTaken,

    /// H-8 修复：嵌套事务深度超过限制
    ///
    /// `current_depth` 为当前已嵌套深度（含本次），`max_depth` 为配置的最大深度。
    MaxNestingDepthExceeded {
        /// 当前已嵌套深度（含本次）
        current_depth: u32,
        /// 配置的最大深度
        max_depth: u32,
    },

    /// M-8 修复：死锁检测
    ///
    /// 当事务执行过程中检测到死锁（数据库返回死锁错误码）时返回。
    /// 调用方可使用 `retry_on_deadlock` 包装器自动重试。
    DeadlockDetected {
        /// 当前重试次数
        attempt: u32,
        /// 最大重试次数
        max_attempts: u32,
    },

    /// 当前方言不支持请求的事务特性（如 SQLite 的 `SET TRANSACTION ISOLATION LEVEL`、
    /// PostgreSQL 的 SNAPSHOT 隔离级别）
    UnsupportedFeature(String),
}

impl fmt::Display for TxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TxError::NotStarted => write!(f, "Transaction not started"),
            TxError::AlreadyStarted => write!(f, "Transaction already started"),
            TxError::CommitFailed(s) => write!(f, "Transaction commit failed: {}", s),
            TxError::RollbackFailed(s) => write!(f, "Transaction rollback failed: {}", s),
            TxError::SavepointError(s) => write!(f, "Savepoint error: {}", s),
            TxError::NestedNotSupported => write!(f, "Nested transactions not supported"),
            TxError::NotActive(state) => {
                write!(f, "Transaction not active (current state: {})", state)
            }
            TxError::InvalidSavepointName(name) => {
                write!(
                    f,
                    "Invalid savepoint name '{}': must be non-empty, start with a letter or underscore, and contain only ASCII alphanumeric or underscore",
                    name
                )
            }
            TxError::ConnectionTaken => write!(f, "Transaction connection already taken"),
            TxError::MaxNestingDepthExceeded {
                current_depth,
                max_depth,
            } => write!(
                f,
                "Transaction nesting depth {} exceeds maximum allowed {}",
                current_depth, max_depth
            ),
            TxError::DeadlockDetected {
                attempt,
                max_attempts,
            } => write!(
                f,
                "Deadlock detected on attempt {} of {}",
                attempt, max_attempts
            ),
            TxError::UnsupportedFeature(msg) => {
                write!(f, "Unsupported transaction feature: {}", msg)
            }
        }
    }
}

impl Error for TxError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        // TxError 各变体仅承载 String 描述或状态枚举（无嵌套 Error 对象），故无 source 可委托
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_db_error_display() {
        let err = DbError::query("test");
        assert_eq!(format!("{}", err), "Query error: test");

        let err = DbError::not_found("user");
        assert_eq!(format!("{}", err), "Not found: user");
    }

    #[test]
    fn test_db_error_redacted_summary_hides_internal_details() {
        // v10.13.0 (M-7)：Display 保留细节，redacted_summary 不含内部信息
        let err = DbError::query("SELECT secret_sql_fragment FROM t");
        assert_eq!(err.redacted_summary(), "query failed");
        assert!(!err.redacted_summary().contains("secret_sql_fragment"));

        let ctx_err = DbError::query("raw db error").with_context("fetching user by id");
        assert_eq!(ctx_err.redacted_summary(), "query failed");
        assert!(!ctx_err.redacted_summary().contains("raw db error"));

        let err = DbError::TenantError("tenant 42 cross-access".to_string());
        assert_eq!(err.redacted_summary(), "tenant access denied");
        assert!(!err.redacted_summary().contains("42"));
    }

    /// sz-rust 铁律 8a 锚定测试（2026-12-02，借鉴 Laravel for rust bindings 规范）：
    /// 锚定两点——
    /// 1. DbError 自身的构造路径（query/adapter 消息）不包含绑定参数结构；
    ///    绑定值由调用方（sz-rust 服务层）负责不写入 context/日志（铁律 8a 调用方义务）。
    /// 2. redacted_summary() 在任何 context 叠加下都不携带细节（含调用方误塞的绑定值），
    ///    作为日志兜底出口。
    #[test]
    fn db_error_display_never_contains_bindings() {
        // 1. 适配器构造路径：错误消息是服务端返回文本，不含驱动侧绑定参数
        let err = DbError::QueryError(
            "error Performing connection: at position 1: unknown column 'merchant_name'"
                .to_string(),
        );
        let display = format!("{err}");
        assert!(
            !display.contains("binding"),
            "DbError 自身 Display 不携带绑定参数结构: {display}"
        );

        // 2. 兜底出口：即便调用方违规把绑定值塞进 context，
        //    redacted_summary 也必须挡住（日志最终防线）
        let polluted = DbError::query("fetching user")
            .with_context("binding '13800138000' /* caller bug: must never appear */");
        assert!(
            !polluted.redacted_summary().contains("13800138000"),
            "redacted_summary 必须挡住调用方误塞的绑定值"
        );
        assert_eq!(polluted.redacted_summary(), "query failed");
    }

    #[test]
    fn test_db_error_code() {
        let err = DbError::query("test");
        assert_eq!(err.error_code(), "DB001");

        let err = DbError::PoolError(PoolError::Timeout);
        assert_eq!(err.error_code(), "PL002");
    }

    #[test]
    fn test_db_error_source() {
        let err = DbError::PoolError(PoolError::Timeout);
        assert!(err.source().is_some());
    }

    #[test]
    fn test_db_error_contextual_source_chain() {
        // #6 修复验证：Contextual 错误的 source() 应直接指向根错误，
        // 上下文链通过 ErrorContext.previous 维护（不通过 source() 链）
        let root = DbError::QueryError("table not found".to_string());
        let wrapped = root.with_context("fetching user");
        let outer = wrapped.with_context("user_service.fetch");

        // 1. std::error::Error::source() 应直接返回根 QueryError（跳过 Contextual 层）
        let source1 = outer.source().expect("outer should have source");
        // source1 应为根 QueryError，不再有 source
        assert!(source1.source().is_none());

        // 2. 上下文链应有两层：外层 "user_service.fetch"，内层 "fetching user"
        let ctx_chain = outer.context().expect("outer should have context");
        assert_eq!(ctx_chain.context, "user_service.fetch");
        let inner_ctx = ctx_chain
            .previous
            .as_ref()
            .expect("should have previous context");
        assert_eq!(inner_ctx.context, "fetching user");
        assert!(inner_ctx.previous.is_none());

        // 3. root_cause() 应返回根 QueryError
        let root_cause = outer.root_cause();
        assert!(matches!(root_cause, DbError::QueryError(_)));
    }

    #[test]
    fn test_pool_error() {
        let err = PoolError::Timeout;
        assert_eq!(format!("{}", err), "Connection acquire timeout");
        assert_eq!(err.error_code(), "PL002");
    }

    #[test]
    fn test_cache_error() {
        let err = CacheError::NotFound("key".to_string());
        assert_eq!(format!("{}", err), "Cache key not found: key");
        assert_eq!(err.error_code(), "CH001");
    }

    #[test]
    fn test_error_hook_set_and_trigger() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        set_error_hook(Arc::new(move |_err: &DbError| {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        let err = DbError::query("hook test");
        trigger_error_hook(&err);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_error_hook_no_hook_silent() {
        // 不设置 hook 时 trigger 应静默跳过（不 panic）
        let err = DbError::query("no hook");
        trigger_error_hook(&err);
    }

    // ===== HTTP 状态码映射测试 =====

    #[test]
    fn test_http_status_bad_request() {
        assert_eq!(DbError::InvalidInput("bad".into()).http_status(), 400);
        assert_eq!(DbError::Validation("fail".into()).http_status(), 400);
        assert_eq!(DbError::ConfigError("cfg".into()).http_status(), 400);
    }

    #[test]
    fn test_http_status_not_found() {
        assert_eq!(DbError::NotFound("user".into()).http_status(), 404);
    }

    #[test]
    fn test_http_status_conflict() {
        assert_eq!(DbError::AlreadyExists("x".into()).http_status(), 409);
        assert_eq!(DbError::ConstraintViolation("c".into()).http_status(), 409);
        assert_eq!(DbError::UniqueViolation("u".into()).http_status(), 409);
        assert_eq!(DbError::ForeignKeyViolation("f".into()).http_status(), 409);
        assert_eq!(DbError::NullValue("n".into()).http_status(), 409);
    }

    #[test]
    fn test_http_status_unprocessable() {
        assert_eq!(DbError::SerdeError("s".into()).http_status(), 422);
    }

    #[test]
    fn test_http_status_internal_server_error() {
        assert_eq!(DbError::QueryError("q".into()).http_status(), 500);
        assert_eq!(DbError::Internal("i".into()).http_status(), 500);
        assert_eq!(DbError::Hook("h".into()).http_status(), 500);
        assert_eq!(DbError::MigrationError("m".into()).http_status(), 500);
        assert_eq!(DbError::IoError("io".into()).http_status(), 500);
        assert_eq!(DbError::TxError(TxError::NotStarted).http_status(), 500);
        assert_eq!(DbError::TenantError("t".into()).http_status(), 500);
    }

    #[test]
    fn test_http_status_not_implemented() {
        assert_eq!(DbError::Unsupported("feat".into()).http_status(), 501);
    }

    #[test]
    fn test_http_status_bad_gateway() {
        assert_eq!(DbError::ConnectionError("c".into()).http_status(), 502);
        assert_eq!(DbError::ConnectionRefused("r".into()).http_status(), 502);
    }

    #[test]
    fn test_http_status_service_unavailable() {
        assert_eq!(DbError::PoolError(PoolError::Exhausted).http_status(), 503);
        assert_eq!(DbError::PoolError(PoolError::Closed).http_status(), 503);
        assert_eq!(
            DbError::PoolError(PoolError::ConnectionFailed("f".into())).http_status(),
            503
        );
        assert_eq!(
            DbError::CacheError(CacheError::Internal("e".into())).http_status(),
            503
        );
    }

    #[test]
    fn test_http_status_gateway_timeout() {
        assert_eq!(DbError::ConnectionTimeout("t".into()).http_status(), 504);
        assert_eq!(DbError::PoolError(PoolError::Timeout).http_status(), 504);
    }

    // ===== gRPC 状态码映射测试 =====

    #[test]
    fn test_grpc_status_invalid_argument() {
        assert_eq!(DbError::InvalidInput("bad".into()).grpc_status_code(), 3);
        assert_eq!(DbError::Validation("fail".into()).grpc_status_code(), 3);
        assert_eq!(DbError::ConfigError("cfg".into()).grpc_status_code(), 3);
    }

    #[test]
    fn test_grpc_status_deadline_exceeded() {
        assert_eq!(DbError::ConnectionTimeout("t".into()).grpc_status_code(), 4);
        assert_eq!(DbError::PoolError(PoolError::Timeout).grpc_status_code(), 4);
    }

    #[test]
    fn test_grpc_status_not_found() {
        assert_eq!(DbError::NotFound("user".into()).grpc_status_code(), 5);
    }

    #[test]
    fn test_grpc_status_already_exists() {
        assert_eq!(DbError::AlreadyExists("x".into()).grpc_status_code(), 6);
        assert_eq!(DbError::UniqueViolation("u".into()).grpc_status_code(), 6);
    }

    #[test]
    fn test_grpc_status_permission_denied() {
        assert_eq!(DbError::TenantError("t".into()).grpc_status_code(), 7);
    }

    #[test]
    fn test_grpc_status_resource_exhausted() {
        assert_eq!(
            DbError::PoolError(PoolError::Exhausted).grpc_status_code(),
            8
        );
        assert_eq!(DbError::PoolError(PoolError::Closed).grpc_status_code(), 8);
        assert_eq!(
            DbError::CacheError(CacheError::Internal("e".into())).grpc_status_code(),
            8
        );
    }

    #[test]
    fn test_grpc_status_failed_precondition() {
        assert_eq!(
            DbError::ConstraintViolation("c".into()).grpc_status_code(),
            9
        );
        assert_eq!(
            DbError::ForeignKeyViolation("f".into()).grpc_status_code(),
            9
        );
        assert_eq!(DbError::NullValue("n".into()).grpc_status_code(), 9);
        assert_eq!(DbError::TxError(TxError::NotStarted).grpc_status_code(), 9);
    }

    #[test]
    fn test_grpc_status_unimplemented() {
        assert_eq!(DbError::Unsupported("feat".into()).grpc_status_code(), 12);
    }

    #[test]
    fn test_grpc_status_internal() {
        assert_eq!(DbError::SerdeError("s".into()).grpc_status_code(), 13);
    }

    #[test]
    fn test_grpc_status_unavailable() {
        assert_eq!(DbError::ConnectionError("c".into()).grpc_status_code(), 14);
        assert_eq!(
            DbError::ConnectionRefused("r".into()).grpc_status_code(),
            14
        );
        assert_eq!(
            DbError::PoolError(PoolError::ConnectionFailed("f".into())).grpc_status_code(),
            14
        );
    }

    #[test]
    fn test_grpc_status_unknown() {
        assert_eq!(DbError::QueryError("q".into()).grpc_status_code(), 2);
        assert_eq!(DbError::Internal("i".into()).grpc_status_code(), 2);
        assert_eq!(DbError::Hook("h".into()).grpc_status_code(), 2);
        assert_eq!(DbError::MigrationError("m".into()).grpc_status_code(), 2);
        assert_eq!(DbError::IoError("io".into()).grpc_status_code(), 2);
        // PoolError 的其他变体（AlreadyAcquired/NotAcquired/InvalidConfig/Internal）→ UNKNOWN
        assert_eq!(
            DbError::PoolError(PoolError::AlreadyAcquired).grpc_status_code(),
            2
        );
        assert_eq!(
            DbError::PoolError(PoolError::NotAcquired).grpc_status_code(),
            2
        );
        assert_eq!(
            DbError::PoolError(PoolError::InvalidConfig("x".into())).grpc_status_code(),
            2
        );
        assert_eq!(
            DbError::PoolError(PoolError::Internal("y".into())).grpc_status_code(),
            2
        );
    }

    #[test]
    fn test_from_io_error_conversion() {
        let io_err = std::io::Error::other("disk full");
        let db_err: DbError = io_err.into();
        assert!(matches!(db_err, DbError::IoError(_)));
        assert!(db_err.to_string().contains("disk full"));
    }

    #[test]
    fn test_from_serde_json_error_conversion() {
        let serde_err = serde_json::from_str::<serde_json::Value>("{bad}").unwrap_err();
        let db_err: DbError = serde_err.into();
        assert!(matches!(db_err, DbError::SerdeError(_)));
    }

    #[test]
    fn test_from_tryfrom_int_error_conversion() {
        let int_err = u8::try_from(256u32).unwrap_err();
        let db_err: DbError = int_err.into();
        assert!(matches!(db_err, DbError::Internal(_)));
    }

    #[test]
    fn test_from_from_utf8_error_conversion() {
        let utf8_err = String::from_utf8(vec![0xFF, 0xFE]).unwrap_err();
        let db_err: DbError = utf8_err.into();
        assert!(matches!(db_err, DbError::Internal(_)));
    }

    #[test]
    fn t26err_display_all_variants() {
        assert_eq!(
            format!("{}", DbError::ConnectionError("e".into())),
            "Connection error: e"
        );
        assert_eq!(
            format!("{}", DbError::ConnectionRefused("r".into())),
            "Connection refused: r"
        );
        assert_eq!(
            format!("{}", DbError::ConnectionTimeout("t".into())),
            "Connection timeout: t"
        );
        assert_eq!(
            format!("{}", DbError::MigrationError("m".into())),
            "Migration error: m"
        );
        assert_eq!(
            format!("{}", DbError::Unsupported("u".into())),
            "Unsupported: u"
        );
        assert_eq!(
            format!("{}", DbError::ConfigError("c".into())),
            "Configuration error: c"
        );
        assert_eq!(
            format!("{}", DbError::SerdeError("s".into())),
            "Serialization error: s"
        );
        assert_eq!(
            format!("{}", DbError::AlreadyExists("a".into())),
            "Already exists: a"
        );
        assert_eq!(
            format!("{}", DbError::ConstraintViolation("cv".into())),
            "Constraint violation: cv"
        );
        assert_eq!(
            format!("{}", DbError::UniqueViolation("uq".into())),
            "Unique constraint violation: uq"
        );
        assert_eq!(
            format!("{}", DbError::ForeignKeyViolation("fk".into())),
            "Foreign key constraint violation: fk"
        );
        assert_eq!(
            format!("{}", DbError::NullValue("n".into())),
            "Null value: n"
        );
        assert_eq!(
            format!("{}", DbError::InvalidInput("i".into())),
            "Invalid input: i"
        );
        assert_eq!(
            format!("{}", DbError::Internal("in".into())),
            "Internal error: in"
        );
        assert_eq!(format!("{}", DbError::IoError("io".into())), "IO error: io");
        assert_eq!(format!("{}", DbError::Hook("h".into())), "Hook error: h");
        assert_eq!(
            format!("{}", DbError::TenantError("t".into())),
            "Tenant error: t"
        );
        assert_eq!(
            format!("{}", DbError::Validation("v".into())),
            "Validation error: v"
        );
    }

    #[test]
    fn t26err_error_code_all_variants() {
        assert_eq!(DbError::ConnectionError("".into()).error_code(), "DB002");
        assert_eq!(DbError::ConnectionRefused("".into()).error_code(), "DB003");
        assert_eq!(DbError::ConnectionTimeout("".into()).error_code(), "DB004");
        assert_eq!(DbError::MigrationError("".into()).error_code(), "DB008");
        assert_eq!(DbError::Unsupported("".into()).error_code(), "DB009");
        assert_eq!(DbError::ConfigError("".into()).error_code(), "DB010");
        assert_eq!(DbError::SerdeError("".into()).error_code(), "DB011");
        assert_eq!(DbError::AlreadyExists("".into()).error_code(), "DB013");
        assert_eq!(
            DbError::ConstraintViolation("".into()).error_code(),
            "DB014"
        );
        assert_eq!(DbError::UniqueViolation("".into()).error_code(), "DB022");
        assert_eq!(
            DbError::ForeignKeyViolation("".into()).error_code(),
            "DB023"
        );
        assert_eq!(DbError::NullValue("".into()).error_code(), "DB015");
        assert_eq!(DbError::InvalidInput("".into()).error_code(), "DB016");
        assert_eq!(DbError::Internal("".into()).error_code(), "DB017");
        assert_eq!(DbError::IoError("".into()).error_code(), "DB018");
        assert_eq!(DbError::Hook("".into()).error_code(), "DB019");
        assert_eq!(DbError::TenantError("".into()).error_code(), "DB020");
        assert_eq!(DbError::Validation("".into()).error_code(), "DB021");
        assert_eq!(DbError::TxError(TxError::NotStarted).error_code(), "DB007");
    }

    #[test]
    fn t26err_is_retryable_connection_error() {
        assert!(DbError::ConnectionError("e".into()).is_retryable());
        assert!(DbError::ConnectionTimeout("t".into()).is_retryable());
        assert!(DbError::PoolError(PoolError::Timeout).is_retryable());
    }

    #[test]
    fn t26err_is_retryable_non_retryable() {
        assert!(!DbError::QueryError("q".into()).is_retryable());
        assert!(!DbError::NotFound("n".into()).is_retryable());
        assert!(!DbError::InvalidInput("i".into()).is_retryable());
        assert!(!DbError::PoolError(PoolError::Exhausted).is_retryable());
    }

    #[test]
    fn t26err_is_retryable_contextual() {
        let err = DbError::ConnectionError("e".into()).with_context("op");
        assert!(err.is_retryable());
        let err2 = DbError::QueryError("q".into()).with_context("op");
        assert!(!err2.is_retryable());
    }

    // === E9（2026-12-12 P1 组行为修复）：QueryTimeout 可重试标记收紧 ===
    //
    // 红队 §6.5 P2：QueryTimeout 一律标记 retryable 时，非幂等写入
    // （INSERT/UPDATE）超时重试可能重复执行（语句可能已在服务端生效，
    // 只是响应未在超时窗内返回）。
    // 收紧后分类语义：
    // - 连接类超时（ConnectionTimeout / PoolError::Timeout）：可重试——
    //   语句根本未到达服务端，重试无重复执行风险；
    // - 查询类超时（QueryTimeout）：默认不可重试——语句可能已送达并执行，
    //   是否重试由调用方针对幂等操作显式开启（`is_retryable_if_idempotent`）。

    #[test]
    fn e9_query_timeout_is_not_retryable_by_default() {
        assert!(
            !DbError::QueryTimeout(std::time::Duration::from_secs(1)).is_retryable(),
            "查询超时默认不可重试：非幂等写入重试有重复执行风险"
        );
        // 上下文包装不改变分类
        let wrapped = DbError::QueryTimeout(std::time::Duration::from_secs(1))
            .with_context("update users set ...");
        assert!(!wrapped.is_retryable());
    }

    #[test]
    fn e9_connection_class_timeouts_remain_retryable() {
        // 连接类超时：语句未到达服务端，重试安全
        assert!(DbError::ConnectionTimeout("t".into()).is_retryable());
        assert!(DbError::PoolError(PoolError::Timeout).is_retryable());
    }

    #[test]
    fn e9_query_timeout_opt_in_retry_for_idempotent_operations() {
        let err = DbError::QueryTimeout(std::time::Duration::from_secs(1));
        // 非幂等调用方：保持默认不可重试
        assert!(!err.is_retryable());
        // 幂等调用方（SELECT/UPSERT/带唯一键的写入）：显式开启
        assert!(err.is_retryable_if_idempotent());
    }

    #[test]
    fn e9_idempotent_opt_in_does_not_widen_other_errors() {
        // 显式开启只对超时类生效，不能把逻辑错误也放进来
        assert!(!DbError::QueryError("syntax".into()).is_retryable_if_idempotent());
        assert!(!DbError::UniqueViolation("dup".into()).is_retryable_if_idempotent());
        assert!(DbError::ConnectionError("e".into()).is_retryable_if_idempotent());
    }

    #[test]
    fn t26err_error_context_new() {
        let ctx = ErrorContext::new("test_op");
        assert_eq!(ctx.context, "test_op");
        assert!(ctx.span.is_none());
        assert!(ctx.previous.is_none());
    }

    #[test]
    fn t26err_error_context_with_span() {
        let ctx = ErrorContext::new("op").with_span("my_span");
        assert_eq!(ctx.span.as_deref(), Some("my_span"));
    }

    #[test]
    fn t26err_error_context_with_previous() {
        let inner = ErrorContext::new("inner");
        let outer = ErrorContext::new("outer").with_previous(inner);
        assert_eq!(outer.context, "outer");
        assert!(outer.previous.is_some());
        assert_eq!(outer.previous.as_ref().unwrap().context, "inner");
    }

    #[test]
    fn t26err_error_context_iter() {
        let inner = ErrorContext::new("inner");
        let outer = ErrorContext::new("outer").with_previous(inner);
        let chain: Vec<_> = outer.iter().collect();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].context, "outer");
        assert_eq!(chain[1].context, "inner");
    }

    #[test]
    fn t26err_error_context_format_chain() {
        let ctx = ErrorContext::new("op1").with_span("span1");
        let formatted = ctx.format_chain();
        assert!(formatted.contains("[0]"));
        assert!(formatted.contains("op1"));
        assert!(formatted.contains("span: span1"));
    }

    #[test]
    fn t26err_error_context_format_chain_multi_level() {
        let inner = ErrorContext::new("inner_op");
        let outer = ErrorContext::new("outer_op").with_previous(inner);
        let formatted = outer.format_chain();
        assert!(formatted.contains("[0] outer_op"));
        assert!(formatted.contains("[1] inner_op"));
    }

    #[test]
    fn t26err_with_context_in_span() {
        let err = DbError::QueryError("q".into()).with_context_in_span("op", "span");
        let ctx = err.context().unwrap();
        assert_eq!(ctx.context, "op");
        assert_eq!(ctx.span.as_deref(), Some("span"));
    }

    #[test]
    fn t26err_with_context_in_span_nested() {
        let err = DbError::QueryError("q".into())
            .with_context("inner")
            .with_context_in_span("outer", "span");
        let ctx = err.context().unwrap();
        assert_eq!(ctx.context, "outer");
        assert_eq!(ctx.previous.as_ref().unwrap().context, "inner");
    }

    #[test]
    fn t26err_format_context_chain_empty() {
        let err = DbError::QueryError("q".into());
        assert_eq!(err.format_context_chain(), "");
    }

    #[test]
    fn t26err_format_context_chain_with_context() {
        let err = DbError::QueryError("q".into()).with_context("op");
        let chain = err.format_context_chain();
        assert!(chain.contains("op"));
    }

    #[test]
    fn t26err_root_cause_non_contextual() {
        let err = DbError::QueryError("q".into());
        assert!(matches!(err.root_cause(), DbError::QueryError(_)));
    }

    #[test]
    fn t26err_root_cause_deeply_nested() {
        let err = DbError::ConnectionError("e".into())
            .with_context("op1")
            .with_context("op2")
            .with_context("op3");
        assert!(matches!(err.root_cause(), DbError::ConnectionError(_)));
    }

    #[test]
    fn t26err_context_none_for_non_contextual() {
        let err = DbError::QueryError("q".into());
        assert!(err.context().is_none());
    }

    #[test]
    fn t26err_display_contextual() {
        let err = DbError::QueryError("q".into()).with_context("fetching user");
        let s = format!("{}", err);
        assert!(s.contains("fetching user"));
        assert!(s.contains("Query error"));
    }

    #[test]
    fn t26err_pool_error_display_all_variants() {
        assert_eq!(
            format!("{}", PoolError::Exhausted),
            "Connection pool exhausted"
        );
        assert_eq!(
            format!("{}", PoolError::AlreadyAcquired),
            "Connection already acquired"
        );
        assert_eq!(
            format!("{}", PoolError::NotAcquired),
            "Connection not acquired"
        );
        assert!(
            format!("{}", PoolError::ConnectionFailed("e".into())).contains("Connection failed")
        );
        assert!(format!("{}", PoolError::InvalidConfig("c".into())).contains("Invalid pool config"));
        assert!(format!("{}", PoolError::Internal("i".into())).contains("Internal pool error"));
        assert_eq!(format!("{}", PoolError::Closed), "Connection pool closed");
        assert_eq!(
            format!("{}", PoolError::CircuitOpen),
            "Circuit breaker open"
        );
        assert!(format!(
            "{}",
            PoolError::RateLimited {
                remaining: 0,
                reset_at: 100
            }
        )
        .contains("Rate limited"));
    }

    #[test]
    fn t26err_pool_error_code_all_variants() {
        assert_eq!(PoolError::Exhausted.error_code(), "PL001");
        assert_eq!(PoolError::Timeout.error_code(), "PL002");
        assert_eq!(PoolError::AlreadyAcquired.error_code(), "PL003");
        assert_eq!(PoolError::NotAcquired.error_code(), "PL004");
        assert_eq!(PoolError::InvalidConfig("".into()).error_code(), "PL005");
        assert_eq!(PoolError::Internal("".into()).error_code(), "PL006");
        assert_eq!(PoolError::Closed.error_code(), "PL007");
        assert_eq!(PoolError::ConnectionFailed("".into()).error_code(), "PL008");
        assert_eq!(PoolError::CircuitOpen.error_code(), "PL009");
        assert_eq!(
            PoolError::RateLimited {
                remaining: 0,
                reset_at: 0
            }
            .error_code(),
            "PL010"
        );
    }

    #[test]
    fn t26err_pool_error_source() {
        let err = DbError::PoolError(PoolError::Exhausted);
        assert!(err.source().is_some());
    }

    #[test]
    fn t26err_tx_error_display() {
        assert_eq!(
            format!("{}", TxError::NotStarted),
            "Transaction not started"
        );
        assert_eq!(
            format!("{}", TxError::AlreadyStarted),
            "Transaction already started"
        );
        assert!(format!("{}", TxError::CommitFailed("e".into())).contains("commit failed"));
        assert!(format!("{}", TxError::RollbackFailed("e".into())).contains("rollback failed"));
        assert!(format!("{}", TxError::SavepointError("e".into())).contains("Savepoint error"));
        assert_eq!(
            format!("{}", TxError::NestedNotSupported),
            "Nested transactions not supported"
        );
        assert!(
            format!("{}", TxError::NotActive(TransactionState::Committed)).contains("not active")
        );
        assert!(
            format!("{}", TxError::InvalidSavepointName("bad".to_string()))
                .contains("Invalid savepoint")
        );
        assert_eq!(
            format!("{}", TxError::ConnectionTaken),
            "Transaction connection already taken"
        );
        assert!(format!(
            "{}",
            TxError::MaxNestingDepthExceeded {
                current_depth: 5,
                max_depth: 3
            }
        )
        .contains("exceeds"));
        assert!(format!(
            "{}",
            TxError::DeadlockDetected {
                attempt: 1,
                max_attempts: 3
            }
        )
        .contains("Deadlock"));
    }

    #[test]
    fn t26err_transaction_state_display() {
        assert_eq!(format!("{}", TransactionState::Active), "Active");
        assert_eq!(format!("{}", TransactionState::Committed), "Committed");
        assert_eq!(format!("{}", TransactionState::RolledBack), "RolledBack");
    }

    #[test]
    fn t26err_cache_error_code_all() {
        assert_eq!(CacheError::NotFound("".into()).error_code(), "CH001");
        assert_eq!(
            CacheError::SerializationError("".into()).error_code(),
            "CH002"
        );
        assert_eq!(
            CacheError::DeserializationError("".into()).error_code(),
            "CH003"
        );
        assert_eq!(CacheError::ConnectionError("".into()).error_code(), "CH004");
        assert_eq!(CacheError::Timeout("".into()).error_code(), "CH005");
        assert_eq!(CacheError::Internal("".into()).error_code(), "CH006");
    }

    #[test]
    fn t26err_tx_error_source() {
        let err = DbError::TxError(TxError::NotStarted);
        assert!(err.source().is_some());
    }

    #[test]
    fn t26err_cache_error_display_all() {
        assert!(format!("{}", CacheError::NotFound("k".into())).contains("not found"));
        assert!(format!("{}", CacheError::Internal("e".into())).contains("Cache internal error"));
        assert!(format!("{}", CacheError::SerializationError("s".into())).contains("serialization"));
        assert!(
            format!("{}", CacheError::DeserializationError("d".into())).contains("deserialization")
        );
        assert!(format!("{}", CacheError::ConnectionError("c".into())).contains("connection"));
        assert!(format!("{}", CacheError::Timeout("t".into())).contains("timeout"));
    }

    #[test]
    fn t26err_cache_error_source() {
        let err = DbError::CacheError(CacheError::NotFound("k".into()));
        assert!(err.source().is_some());
    }

    #[test]
    fn t26err_from_poison_error() {
        use std::sync::{Arc, Mutex};
        let m = Arc::new(Mutex::new(0));
        let m2 = m.clone();
        let _ = std::panic::catch_unwind(|| {
            let _g = m2.lock().unwrap();
            panic!("poison");
        });
        let result = m.lock();
        if let Err(poison_err) = result {
            let db_err: DbError = poison_err.into();
            assert!(matches!(db_err, DbError::Internal(_)));
        }
    }

    #[test]
    fn t26err_error_code_contextual_delegates() {
        let err = DbError::QueryError("q".into()).with_context("op");
        assert_eq!(err.error_code(), "DB001");
    }

    #[test]
    fn t26err_http_status_contextual_delegates() {
        let err = DbError::NotFound("n".into()).with_context("op");
        assert_eq!(err.http_status(), 404);
    }

    #[test]
    fn t26err_grpc_status_contextual_delegates() {
        let err = DbError::NotFound("n".into()).with_context("op");
        assert_eq!(err.grpc_status_code(), 5);
    }
}
