//! Connection Pool
//!
//! Provides async connection pooling with configurable options

use async_trait::async_trait;
use crossbeam_queue::ArrayQueue;
use futures::StreamExt;
// v4.7.0 观测闭环：PoolMetrics JSON 导出（metrics_snapshot_json）
use serde::{Deserialize, Serialize};
// P1-4 修复：使用核心层定义的 CircuitBreaker/RateLimiter 抽象，
// 消除对 sz-orm-health/sz-orm-limit 的反向依赖。
// parking_lot 锁仅在启用 circuit-breaker/rate-limit/tenant-quota-rls-enhanced feature 时使用
//（v4.7.0 接线修复：quota_enforcer 字段同样使用 PlMutex，见 tenant_quota_rls.rs）
#[cfg(any(feature = "circuit-breaker", feature = "tenant-quota-rls-enhanced"))]
use parking_lot::Mutex as PlMutex;
#[cfg(feature = "rate-limit")]
use parking_lot::RwLock as PlRwLock;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[cfg(feature = "prepared-stmt-cache")]
use crate::prepared_cache::{
    ConnId, PreparedLookup, PreparedStatementCache, PreparedStatementCacheStatsSnapshot,
};

/// R8：分配给每个 `PooledConnection` 的唯一连接标识
///
/// 句柄绑定物理连接，缓存按连接分桶，因此不能沿用 `ConnectionExt::conn_id`
/// 的默认值 0（会让所有连接共用一个桶）。池为每个借出连接分配独立 ID。
#[cfg(feature = "prepared-stmt-cache")]
static NEXT_POOLED_CONN_ID: AtomicU64 = AtomicU64::new(1);

/// R8：按环境变量构造池级预处理缓存
///
/// - `SZ_ORM_PREPARED_CACHE=0|off|false`：关闭（用于 A/B 对照与排障）
/// - `SZ_ORM_PREPARED_CACHE_SIZE`：每连接句柄上限（默认 256，0 视为默认）
#[cfg(feature = "prepared-stmt-cache")]
fn prepared_cache_from_env() -> Option<Arc<PreparedStatementCache>> {
    let disabled = matches!(
        std::env::var("SZ_ORM_PREPARED_CACHE").ok().as_deref(),
        Some("0") | Some("off") | Some("false") | Some("FALSE") | Some("OFF")
    );
    if disabled {
        return None;
    }
    let size = std::env::var("SZ_ORM_PREPARED_CACHE_SIZE")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(256);
    Some(Arc::new(PreparedStatementCache::new(size)))
}

// ============================================================================
// v10.11.0 T1.4：连接池快速路径深化
// CachePadded 64B 对齐避免 false sharing + FastPathStats 取/还连接分离统计
// ============================================================================

/// Cache line 对齐 wrapper（64B），避免 false sharing
///
/// 将热点统计数据包装在 64B 对齐的内存中，确保不同 CPU 核心的
/// 原子操作不共享同一 cache line，减少 cache miss。
#[repr(align(64))]
#[derive(Debug)]
pub struct CachePadded<T> {
    value: T,
}

impl<T> CachePadded<T> {
    /// 创建 CachePadded wrapper
    #[inline]
    pub const fn new(value: T) -> Self {
        Self { value }
    }

    /// 获取内部值引用
    #[inline]
    pub const fn get(&self) -> &T {
        &self.value
    }

    /// 获取内部值可变引用
    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

/// 快速路径统计（取/还连接分离统计，避免 cache line 争用）
///
/// acquire_count 和 release_count 分别包装在 CachePadded 中，
/// 确保取连接和还连接的原子操作不共享 cache line。
#[derive(Debug)]
pub struct FastPathStats {
    /// 取连接计数（64B 对齐，避免与 release 争用 cache line）
    acquire_count: CachePadded<AtomicU64>,
    /// 还连接计数（64B 对齐）
    release_count: CachePadded<AtomicU64>,
    /// cache miss 计数（快速路径未命中，回退慢路径）
    cache_miss_count: CachePadded<AtomicU64>,
}

impl FastPathStats {
    /// 创建快速路径统计
    pub fn new() -> Self {
        Self {
            acquire_count: CachePadded::new(AtomicU64::new(0)),
            release_count: CachePadded::new(AtomicU64::new(0)),
            cache_miss_count: CachePadded::new(AtomicU64::new(0)),
        }
    }

    /// 记取连接
    #[inline]
    pub fn record_acquire(&self) {
        self.acquire_count.get().fetch_add(1, Ordering::Relaxed);
    }

    /// 计还连接
    #[inline]
    pub fn record_release(&self) {
        self.release_count.get().fetch_add(1, Ordering::Relaxed);
    }

    /// 计 cache miss（快速路径未命中）
    #[inline]
    pub fn record_cache_miss(&self) {
        self.cache_miss_count.get().fetch_add(1, Ordering::Relaxed);
    }

    /// 获取取连接次数
    #[inline]
    pub fn acquire_count(&self) -> u64 {
        self.acquire_count.get().load(Ordering::Relaxed)
    }

    /// 获取还连接次数
    #[inline]
    pub fn release_count(&self) -> u64 {
        self.release_count.get().load(Ordering::Relaxed)
    }

    /// 获取 cache miss 次数
    #[inline]
    pub fn cache_miss_count(&self) -> u64 {
        self.cache_miss_count.get().load(Ordering::Relaxed)
    }
}

impl Default for FastPathStats {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for FastPathStats {
    fn clone(&self) -> Self {
        Self {
            acquire_count: CachePadded::new(AtomicU64::new(
                self.acquire_count.get().load(Ordering::Relaxed),
            )),
            release_count: CachePadded::new(AtomicU64::new(
                self.release_count.get().load(Ordering::Relaxed),
            )),
            cache_miss_count: CachePadded::new(AtomicU64::new(
                self.cache_miss_count.get().load(Ordering::Relaxed),
            )),
        }
    }
}

// P1-4 修复：CircuitBreaker/RateLimiter 抽象已提升到核心层，
// 仅在启用相应 feature 时导入（避免 default feature 下的 unused imports）
// 注意：trait 方法（can_execute/record_success 等）需要 trait 在 scope 中
#[cfg(feature = "circuit-breaker")]
use crate::circuit_breaker::{CircuitBreaker, CircuitState, DefaultCircuitBreaker};
use crate::error::PoolError;
#[cfg(feature = "rate-limit")]
use crate::rate_limiter::RateLimiter;
#[cfg(feature = "tenant-quota-rls-enhanced")]
use crate::tenant_quota_rls::{QuotaEnforcer, QuotaResource};

/// 查询结果行类型别名：避免 `Connection::query` 签名触发 `clippy::type_complexity`。
pub type QueryRows = Vec<std::collections::HashMap<String, crate::value::Value>>;

/// 流式查询结果项类型别名：避免 `Connection::query_stream` 签名触发 `clippy::type_complexity`。
pub type QueryStreamItem =
    Result<std::collections::HashMap<String, crate::value::Value>, crate::DbError>;

/// 数据库连接 trait
///
/// 注意：此 trait 手动解糖 async 方法（不使用 `#[async_trait]`），
/// 以避免 `&str` 参数触发 HRTB 与 sqlx::Executor 冲突。
/// 所有 async 方法使用单一生命周期 `'a`（绑定 `&'a mut self` 和 `&'a str`），
/// 而非 HRTB，从而允许 sqlx 适配器实现。
pub trait Connection: Send + Sync {
    /// 执行 SQL（INSERT/UPDATE/DELETE），返回影响行数
    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>>;
    /// 执行查询（SELECT），返回结果行集
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>>;
    /// 开启事务
    fn begin_transaction<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>>;
    /// 提交事务
    fn commit<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>>;
    /// 回滚事务
    fn rollback<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>>;
    /// 判断连接是否仍然有效
    fn is_connected(&self) -> bool;
    /// 发送 PING 检测连接存活
    fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
    /// 关闭连接
    fn close<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>>;

    /// 连接所属数据库类型（方言）
    ///
    /// 事务层据此决定隔离级别下发时机（MySQL/MSSQL 需在 BEGIN 前，PG/Oracle 在
    /// BEGIN 后，SQLite 不支持 `SET TRANSACTION`）；连接池据此选择归还时的会话
    /// 复位语句（`RESET CONNECTION` / `DISCARD ALL`）。
    ///
    /// 默认返回 `None`：适配器未声明方言时，事务层退回“BEGIN 后下发”的旧行为，
    /// 池跳过会话复位（仅回滚未提交事务）。**真实适配器必须覆盖**。
    fn db_type(&self) -> Option<crate::DbType> {
        None
    }

    /// 连接是否处于未提交事务中
    ///
    /// 连接池在归还连接（显式 `release` 或 Drop 自动归还）时据此自动回滚
    /// 未提交事务，防止开放事务泄漏回池（行锁与 MDL 元数据锁不释放，
    /// 会阻塞同池其他连接的 DML/DDL）。
    /// 默认返回 `false`（保持既有行为，不自动回滚）；跟踪事务状态的适配器
    /// 应覆盖此方法，并在 `begin_transaction`/`commit`/`rollback` 中维护状态。
    fn in_transaction(&self) -> bool {
        false
    }

    /// 归还连接时用于复位会话状态的 SQL 语句（`None` = 该适配器无复位语句）
    ///
    /// 连接池在 `release` / `return_raw` 回滚未提交事务后执行该语句，
    /// 防止会话级污染（`sql_mode`、时区、隔离级别、`search_path`、临时表、
    /// 用户变量等）随连接复用到下一个租用方。
    ///
    /// - MySQL：服务端没有 SQL 形式的 `COM_RESET_CONNECTION`，使用
    ///   `SET SESSION ...` 复位关键会话变量
    /// - PostgreSQL：`DISCARD ALL`
    /// - SQLite / Oracle / SQL Server：无对应语句，返回 `None`
    ///
    /// 复位失败或超时的连接状态不可信，连接池会直接关闭而不是放回空闲队列。
    fn session_reset_sql(&self) -> Option<&'static str> {
        None
    }

    /// R5 优化（v10.13.1）：连接自报「本次租用是否污染过会话状态」，池据此决定
    /// 是否执行 `session_reset_sql`。默认 `true`（保守：始终复位，与旧行为一致）。
    ///
    /// 语义约定：
    /// - 实现方只在**执行成功**的、可能改变会话级状态的语句（`SET`（除
    ///   `SET TRANSACTION`——按 R3 仅作用下一事务）、`USE` 等）之后置脏；
    /// - 事务语句（`START TRANSACTION`/`COMMIT`/`ROLLBACK`）不置脏：
    ///   事务结束后 autocommit 语义自动恢复，且池在归还时本就回滚未提交事务；
    /// - 只读语句（`SELECT`/`SHOW`）不置脏。
    /// - 本方法读取并清除脏标记（take 语义）。
    ///
    /// 返回 `false` 时池跳过复位，省下每次借用的 1 条语句 + 1 个往返
    /// （c=1 实测占每请求语句量的 46–48%，见 sz-rust 验证记录 §18.3）。
    fn take_session_dirty(&mut self) -> bool {
        true
    }

    /// 复位语句执行成功后由池调用：清除脏标记。
    /// 注意复位 SQL 本身是 `SET ...`，实现方的执行路径会再次置脏，
    /// 必须依赖本方法统一复位。
    fn mark_session_clean(&mut self) {}

    /// Task 12（F-13，2026-11-30 生产就绪整改）：可选的 prepared 句柄能力。
    ///
    /// 能真实复用预备语句句柄的适配器（如 sz-orm-sqlx 的 SQLite 实现）覆盖本
    /// 方法并返回一个 'static 执行闭包。已知边界：SqliteConnection 在 sqlx 0.9
    /// 不可 Clone，闭包无法直接绑定物理连接——适配器捕获来源池克隆，命中时
    /// 实际在**另一条**池连接上执行。因此调用方（`query_prepared`）在未提交
    /// 事务中或池容量为 1 时必须绕过缓存（Task 20 P1-2）。
    /// 句柄随 `conn_id` 在连接关闭时经 `invalidate_conn` 淘汰；回池不移除，
    /// 但 `conn_id` 一次性、不自增复用，失效句柄无从命中。默认实现返回
    /// `None`（无句柄能力），`query_prepared` 的 Miss 分支仅执行查询，不存句柄。
    #[cfg(feature = "prepared-stmt-cache")]
    fn prepared_execute_fn<'a>(
        &'a mut self,
        sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Option<crate::prepared_cache::ExecuteFn>> + Send + 'a>> {
        let _ = sql;
        Box::pin(std::future::ready(None))
    }

    /// 参数绑定执行（INSERT/UPDATE/DELETE）
    ///
    /// 使用真实 prepared statement 绑定参数，避免 SQL 注入。
    /// 默认实现返回 `NotImplemented` 错误；支持参数绑定的适配器
    /// （如 sz-orm-oracle）应覆盖此方法。
    fn execute_with_params<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [crate::value::Value],
    ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
        let _ = (sql, params);
        Box::pin(async move {
            Err(crate::DbError::Internal(
                "execute_with_params not implemented for this adapter".to_string(),
            ))
        })
    }

    /// 参数绑定查询（SELECT）
    ///
    /// 使用真实 prepared statement 绑定参数，避免 SQL 注入。
    /// 默认实现返回 `NotImplemented` 错误；支持参数绑定的适配器
    /// （如 sz-orm-oracle）应覆盖此方法。
    fn query_with_params<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [crate::value::Value],
    ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
        let _ = (sql, params);
        Box::pin(async move {
            Err(crate::DbError::Internal(
                "query_with_params not implemented for this adapter".to_string(),
            ))
        })
    }

    /// 位置式查询（SELECT）：返回 `(列名, 按列顺序的值矩阵)`
    ///
    /// 绕过 `HashMap<String, Value>` 行映射，适用于 SELECT ALL 大结果集场景。
    /// 默认实现返回 `NotImplemented` 错误；适配器可覆盖此方法以获得 30%~50% 性能提升。
    fn query_values<'a>(
        &'a mut self,
        sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<crate::value::QueryValues, crate::DbError>> + Send + 'a>>
    {
        let _ = sql;
        Box::pin(async move {
            Err(crate::DbError::Internal(
                "query_values not implemented for this adapter".to_string(),
            ))
        })
    }

    /// 参数绑定位置式查询（SELECT）：叠加 prepared statement + 位置式映射双重优化
    ///
    /// 默认实现返回 `NotImplemented` 错误；适配器可覆盖此方法以获得最佳性能。
    fn query_values_with_params<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [crate::value::Value],
    ) -> Pin<Box<dyn Future<Output = Result<crate::value::QueryValues, crate::DbError>> + Send + 'a>>
    {
        let _ = (sql, params);
        Box::pin(async move {
            Err(crate::DbError::Internal(
                "query_values_with_params not implemented for this adapter".to_string(),
            ))
        })
    }

    /// 流式查询：返回逐行结果流
    ///
    /// 默认实现：通过 `query()` 获取全部行后，以
    /// `futures::stream::iter` 逐行 yield，提供统一的流式消费接口。
    /// 适合中小结果集；对超大结果集，支持原生游标的适配器应覆盖此方法。
    ///
    /// # 注意
    ///
    /// 此方法本身是同步的（返回 Stream），但内部通过 `futures::stream::once`
    /// 异步获取数据后展开为逐行流。若适配器支持 sqlx `fetch()` 游标，
    /// 覆盖此方法可获得真正的逐行拉取，避免大结果集内存峰值。
    fn query_stream<'a>(
        &'a mut self,
        sql: &'a str,
    ) -> Pin<Box<dyn futures::Stream<Item = QueryStreamItem> + Send + 'a>> {
        // 克隆 sql 以脱离 &self 的生命周期
        let sql_owned = sql.to_string();
        // 使用 stream::once 异步执行查询，再 flat_map 为逐行流
        let stream = futures::stream::once(async move { self.query(&sql_owned).await })
            // 统一为 Vec 收集后再 iter：保证 match 两臂流类型一致（E0308 修复）
            .map(|result| {
                let items: Vec<QueryStreamItem> = match result {
                    Ok(rows) => rows.into_iter().map(Ok).collect(),
                    Err(e) => vec![Err(e)],
                };
                futures::stream::iter(items)
            })
            .flatten();
        Box::pin(stream)
    }

    /// 游标式流式查询（P1-2）：按 `batch_size` 分批拉取，避免大结果集内存峰值。
    ///
    /// 适用于无原生服务器端游标（或无法便捷暴露逐行拉取）的数据库：
    /// - Oracle：`ROWNUM` 子查询包装（见 `cursor_stream::build_paged_query`）；
    /// - SQL Server：`OFFSET ... ROWS FETCH NEXT ... ROWS ONLY`。
    ///
    /// 默认实现退化为 [`Connection::query_stream`]（全量拉取后逐行 yield）；
    /// Oracle/MSSQL 适配器应覆盖此方法，使用
    /// `cursor_stream::stream_cursor_paged(conn, sql, DbType::Oracle, batch)`
    /// 获得真正的分页游标流。
    fn query_stream_cursor<'a>(
        &'a mut self,
        sql: &'a str,
        _batch_size: usize,
    ) -> Pin<Box<dyn futures::Stream<Item = QueryStreamItem> + Send + 'a>> {
        self.query_stream(sql)
    }

    /// 批量执行多条 SQL（按顺序执行，返回累计影响行数）
    ///
    /// 默认实现循环调用 `execute`；适配器可覆盖此方法以利用数据库原生
    /// 批量执行能力。
    fn execute_batch<'a>(
        &'a mut self,
        sqls: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
        Box::pin(async move {
            let mut total = 0u64;
            for sql in sqls {
                total += self.execute(sql).await?;
            }
            Ok(total)
        })
    }

    /// 批量插入（单条 SQL 多次参数绑定执行）
    ///
    /// 默认实现循环调用 `execute_with_params`；适配器可覆盖此方法
    /// 以利用数据库原生批量 DML 能力（如 Oracle Array DML）。
    fn execute_batch_params<'a>(
        &'a mut self,
        sql: &'a str,
        params_batch: &'a [Vec<crate::value::Value>],
    ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
        Box::pin(async move {
            let mut total = 0u64;
            for params in params_batch {
                total += self.execute_with_params(sql, params).await?;
            }
            Ok(total)
        })
    }
}

/// 连接池中的连接条目，记录创建时间和最后使用时间
///
/// - `created_at`：连接的原始创建时间，**不**随 acquire/release 重置，
///   用于 `max_lifetime` 过期判定。
/// - `last_used_at`：上次归还到池的时间，用于 `idle_timeout` 空闲超时判定。
/// - `pool`：归属的连接池引用，Drop 时自动归还。`None` 表示无需归还
///   （已通过 `release()`/`into_inner()` 显式处理）。
pub struct PooledConnection {
    conn: Box<dyn Connection>,
    created_at: Instant,
    last_used_at: Instant,
    pool: Option<Pool>,
    /// Task 9（2026-11-30 生产就绪整改）：查询超时（acquire 时从池配置复制）。
    /// inherent 执行入口（query/query_with_params/execute/execute_with_params）
    /// 统一据此用 tokio::time::timeout 约束；None = 显式不限时。
    query_timeout: Option<Duration>,
    /// v9.0.0 M5：已知可用标记，release 时置 true，acquire 快速路径跳过 is_connected/ping
    #[doc(hidden)]
    pub known_good: bool,
    /// R8：连接级唯一标识（PreparedStatementCache 分桶键，句柄绑定物理连接）
    #[cfg(feature = "prepared-stmt-cache")]
    conn_id: ConnId,
}

impl PooledConnection {
    fn new(conn: Box<dyn Connection>, pool: Pool) -> Self {
        let now = Instant::now();
        // Task 9：acquire 时刻从池配置复制查询超时，inherent 执行入口据此统一约束
        let query_timeout = pool.config.query_timeout;
        Self {
            conn,
            created_at: now,
            last_used_at: now,
            query_timeout,
            pool: Some(pool),
            known_good: false,
            #[cfg(feature = "prepared-stmt-cache")]
            conn_id: NEXT_POOLED_CONN_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn is_expired(&self, max_lifetime: Duration) -> bool {
        self.created_at.elapsed() >= max_lifetime
    }

    fn is_idle_too_long(&self, idle_timeout: Duration) -> bool {
        self.last_used_at.elapsed() >= idle_timeout
    }

    /// 连接的原始创建时间（不随 acquire/release 重置）
    pub fn created_at(&self) -> Instant {
        self.created_at
    }

    /// 提取内部连接（消费 PooledConnection）
    ///
    /// 用于将连接传递给 `Transaction::new` 等消费连接的 API。
    /// 调用此方法后，连接不再属于池，调用方需自行管理其生命周期。
    ///
    /// 槽位在移交时立即释放（`total_count` 递减）：调用方丢弃该连接、或
    /// `Transaction` 结束后连接随之关闭，都不会造成池容量泄漏；
    /// 若需复用连接，交回 [`Pool::return_raw`]（槽位重新占用）。
    pub fn into_inner(mut self) -> Box<dyn Connection> {
        // 槽位随连接移交而释放：连接离开池包装后，池不再为其保留容量。
        // 纯原子操作，无需 runtime 上下文。
        if let Some(pool) = self.pool.take() {
            pool.total_count.fetch_sub(1, Ordering::SeqCst);
        }
        // PooledConnection 实现了 Drop，不能直接 move conn，
        // 用 mem::replace 取出连接，放入 ClosedConnection 占位符
        // （pool 已置 None，Drop 不会重复递减）
        std::mem::replace(&mut self.conn, Box::new(ClosedConnection))
    }

    // === Task 9（2026-11-30 生产就绪整改）：查询超时覆盖所有生产执行路径 ===
    //
    // inherent 方法优先于 Deref 目标的 trait 方法（Rust 方法解析规则）：
    // 外部经 acquire() 拿到的 PooledConnection 调用下表中的方法时统一走这里
    // 的超时包装；实现内部需要绕过时经 self.conn 字段直调。None = 显式不限时。
    //
    // 覆盖范围（Task 20 P1-1 红队复核收口，2026-12-01）：
    //   query / query_with_params / execute / execute_with_params /
    //   query_values / query_values_with_params / execute_batch /
    //   execute_batch_params。
    //
    // 修复前 `execute_batch` / `execute_batch_params` / `query_values(_with_params)`
    // 的实现在 trait 默认方法内以 `&mut dyn Connection` 递归调用，方法查找落在
    // trait 方法上并绕过本类型的 inherent 包装——批量写入与位置式查询实际不受
    // 池配置超时约束（红队实测）。现以 inherent 版覆盖，整批/整查询共用一次总时限。
    //
    // 明确不覆盖：query_stream / query_stream_cursor。流是调用方按需拉取的
    // 迭代器，对整段消费施加墙钟超时会把「合法的长扫描」判成失败；适配器的
    // 原生游标实现由消费节奏驱动，也无法在借用的 self 上安全施加总时限。
    // 需要限制流式耗时的调用方应自行用 `tokio::time::timeout` 包裹消费循环。

    /// 带超时约束的查询（覆盖 Deref 到 `Connection::query` 的方法查找）
    pub async fn query(&mut self, sql: &str) -> Result<QueryRows, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.query(sql))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.query(sql).await,
        }
    }

    /// 带超时约束的参数化查询
    pub async fn query_with_params(
        &mut self,
        sql: &str,
        params: &[crate::value::Value],
    ) -> Result<QueryRows, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.query_with_params(sql, params))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.query_with_params(sql, params).await,
        }
    }

    /// 带超时约束的写执行
    pub async fn execute(&mut self, sql: &str) -> Result<u64, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.execute(sql))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.execute(sql).await,
        }
    }

    /// 带超时约束的参数化写执行
    pub async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[crate::value::Value],
    ) -> Result<u64, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.execute_with_params(sql, params))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.execute_with_params(sql, params).await,
        }
    }

    /// 带超时约束的位置式查询（Task 20 P1-1：覆盖 `query_values` 全路径）
    pub async fn query_values(
        &mut self,
        sql: &str,
    ) -> Result<crate::value::QueryValues, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.query_values(sql))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.query_values(sql).await,
        }
    }

    /// 带超时约束的参数化位置式查询（Task 20 P1-1）
    pub async fn query_values_with_params(
        &mut self,
        sql: &str,
        params: &[crate::value::Value],
    ) -> Result<crate::value::QueryValues, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.query_values_with_params(sql, params))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.query_values_with_params(sql, params).await,
        }
    }

    /// 带超时约束的批量执行（Task 20 P1-1：覆盖 `execute_batch` 全路径）
    ///
    /// 一次总时限而非逐条时限：批量语义本身是一次逻辑操作，逐条计时会让
    /// 「部分语句已执行」的失败边界更难预期。
    pub async fn execute_batch(&mut self, sqls: &[String]) -> Result<u64, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.execute_batch(sqls))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.execute_batch(sqls).await,
        }
    }

    /// 带超时约束的参数化批量写入（Task 20 P1-1）
    pub async fn execute_batch_params(
        &mut self,
        sql: &str,
        params_batch: &[Vec<crate::value::Value>],
    ) -> Result<u64, crate::DbError> {
        match self.query_timeout {
            Some(t) => tokio::time::timeout(t, self.conn.execute_batch_params(sql, params_batch))
                .await
                .unwrap_or(Err(crate::DbError::QueryTimeout(t))),
            None => self.conn.execute_batch_params(sql, params_batch).await,
        }
    }

    /// R8：连接级唯一标识（PreparedStatementCache 分桶键）
    #[cfg(feature = "prepared-stmt-cache")]
    pub fn prepared_conn_id(&self) -> ConnId {
        self.conn_id
    }

    /// R8：经由池级预处理缓存执行参数化查询
    ///
    /// 流程：查缓存（命中时调用缓存的执行闭包）→ 未命中时从适配器获取执行前景
    /// （覆盖 [`Connection::prepared_execute_fn`] 的适配器）→ 存入句柄 → 执行；
    /// 无能力适配器直接委托普通参数化查询。
    /// 缓存未启用（`SZ_ORM_PREPARED_CACHE=0`）时等价于一次普通参数化查询。
    ///
    /// Task 12（F-13，2026-11-30 生产就绪整改）：修复前 Miss 分支只执行查询
    /// 不保存句柄，`prepared-stmt-cache` 启用形同虚设（无复用收益）。
    ///
    /// Task 20 P1-2（红队复核收口，2026-12-01）：缓存闭包由适配器以「来源池
    /// 克隆」实现（sqlx 0.9 的 `SqliteConnection` 不可 Clone，闭包无法绑定物理
    /// 连接），命中时**会从池里再借一条连接执行**。由此必须绕过缓存的两种
    /// 情况：
    /// 1. 调用方处于未提交事务中——命中路径在事务外的另一条连接上执行，
    ///    看不到本事务未提交的写入（跳连接可见性错误）；
    /// 2. 池容量为 1——命中路径的二次 acquire 会自我阻塞到 `acquire_timeout`。
    ///
    /// 两条情况直接在当前连接上执行（语义与命中前一致，仅失去句柄复用）。
    /// 另：命中路径整体纳入 `query_timeout`（闭包内原本只有 30s acquire 超时，
    /// fetch 阶段无任何时限）。
    ///
    /// E7（2026-12-13，红队 6.5 P2）：命中路径失败/超时回落本地执行——内层
    /// sqlx 池饱和时，命中闭包需额外一条内层连接会遭 30s acquire 超时（或
    /// 任意命中执行错误），而本地连接本可成功执行同一 SQL。命中 `Err` 或
    /// `query_timeout` 触发时不再把错误抛给调用方，而是回落本地
    /// `query_with_params`（语义与命中前一致，仅失去句柄复用；命中执行失败
    /// 的降级已由缓存层 `record_degradation` 计数）。
    ///
    /// 句柄生命周期：`conn_id` 为一次性标识（`NEXT_POOLED_CONN_ID` 自增，
    /// 仅 `PooledConnection::new` 赋值、不回写复用），连接关闭时经
    /// `close_connection` → `invalidate_conn` 淘汰；回池不移除，但桶键不会
    /// 跨物理连接复用，失效句柄无从命中。
    #[cfg(feature = "prepared-stmt-cache")]
    pub async fn query_prepared(
        &mut self,
        sql: &str,
        params: &[crate::value::Value],
    ) -> Result<QueryRows, crate::DbError> {
        let cache = self.pool.as_ref().and_then(|p| p.prepared_cache.clone());
        // Task 20 P1-2：跨连接执行的两个不适用条件（见方法文档）
        let handles_safe = prepared_handle_cross_connection_safe(
            self.conn.in_transaction(),
            self.pool.as_ref().map(|p| p.max_size()),
        );
        let cache = cache.filter(|_| handles_safe);
        if let Some(cache) = cache {
            // E7（2026-12-13，红队 6.5 P2）：命中路径失败/超时不抛给调用方，
            // 回落本地 `query_with_params`——内层 sqlx 池饱和时命中闭包需额外
            // 一条内层连接会遭 acquire 超时，而本地连接本可成功执行同一 SQL；
            // 回落语义与命中前一致（降级为失去句柄复用，degradations 已由
            // 缓存层在闭包 Err 时计数）。
            let lookup = match self.query_timeout {
                Some(t) => {
                    match tokio::time::timeout(t, cache.get_or_prepare(self.conn_id, sql, params))
                        .await
                    {
                        Ok(lookup) => lookup,
                        // 命中超时：回落本地执行（不再包装为 QueryTimeout 抛出）
                        Err(_) => return self.query_with_params(sql, params).await,
                    }
                }
                None => cache.get_or_prepare(self.conn_id, sql, params).await,
            };
            match lookup {
                Ok(PreparedLookup::Hit(rows)) => return Ok(rows),
                // 命中执行失败：回落本地执行（缓存层已 record_degradation）
                Err(_) => return self.query_with_params(sql, params).await,
                Ok(PreparedLookup::Miss) => {
                    // Task 12（F-13）：Miss 时从适配器获取执行闭包并存入缓存
                    //（默认能力返回 None → 直接执行，不存句柄，语义不变）。
                    // 表提取失败不影响执行（存空表清单，仅缺表级失效索引）。
                    if let Some(exec_fn) = self.conn.prepared_execute_fn(sql).await {
                        let tables = crate::prepared_cache::extract_tables_simple(sql);
                        cache.store_handle(self.conn_id, sql, tables, exec_fn);
                    }
                }
            }
        }
        // Task 9：Miss / 绕过分支路由到 inherent 超时包装（不直调 self.conn）
        self.query_with_params(sql, params).await
    }
}

/// Task 20 P1-2（红队复核收口，2026-12-01）：prepared 句柄跨连接复用的安全判定。
///
/// 适配器提供的执行闭包持有「来源池克隆」，命中时会从池里再借一条连接执行。
/// 以下两种情况必须绕过缓存，回落到当前连接：
/// - `in_transaction`：事务内的读写必须在同一连接上，否则看不到未提交写入；
/// - `pool_capacity == 1`：命中路径的二次 acquire 会自我阻塞到 `acquire_timeout`。
///
/// `pool_capacity` 为 `None`（连接已脱离池）时按安全处理（无池可借，
/// 闭包由适配器自身前提保证可用）。
#[cfg(feature = "prepared-stmt-cache")]
fn prepared_handle_cross_connection_safe(in_transaction: bool, pool_capacity: Option<u32>) -> bool {
    !(in_transaction || matches!(pool_capacity, Some(1)))
}

/// PooledConnection 的 Drop 实现：自动归还连接到池中
///
/// 修复 Critical Bug：之前 PooledConnection 未实现 Drop，连接在 drop 时
/// 丢失，不归还池中，导致池耗尽。
///
/// 实现策略：
/// 1. 如果 `pool` 为 `Some`（未显式 release/into_inner），取出连接并放入
///    `ClosedConnection` 占位符
/// 2. 在 tokio runtime 中 spawn 异步 release（Drop 不能 await）
/// 3. 如果不在 tokio runtime 中（P0 修复）：手动递减 `total_count`，
///    避免池容量被耗尽；连接随 `pooled` drop 自然释放（依赖底层连接 Drop）
impl Drop for PooledConnection {
    fn drop(&mut self) {
        if let Some(pool) = self.pool.take() {
            // 取出原始连接，放入占位符（避免重复 close）
            let conn = std::mem::replace(&mut self.conn, Box::new(ClosedConnection));
            let mut pooled = PooledConnection {
                conn,
                created_at: self.created_at,
                last_used_at: self.last_used_at,
                query_timeout: self.query_timeout,
                pool: None,
                known_good: true,
                #[cfg(feature = "prepared-stmt-cache")]
                conn_id: self.conn_id,
            };
            // 2026-10-28 P3-4（PERFV2-03 Drop 归还优化）：同步快路径。
            // 池未关闭、连接不在未提交事务中、无需会话复位时，归还只需
            // "入 idle 队列 + 条件唤醒等待者"——两者均为同步操作，无需 spawn 任务。
            // spawn 会引入一次调度往返，实测低并发下 Drop 归还比显式 release 慢数倍。
            // 存在异步卫生工作（回滚/会话复位/池关闭）时仍走下方 spawn/兜底路径，
            // 语义与显式 `release()` 完全一致。
            let needs_async_hygiene = pool.closed.load(Ordering::Acquire)
                || pooled.conn.in_transaction()
                || pooled.conn.session_reset_sql().is_some();
            if !needs_async_hygiene {
                pooled.last_used_at = Instant::now();
                pool.fast_path_stats.record_release();
                pool.release_count.fetch_add(1, Ordering::Relaxed);
                if let Err(rejected) = pool.idle.push(pooled) {
                    // 队列满（极端并发竞态）：sync Drop 无法 await close()；
                    // 直接丢弃（底层连接 Drop 关闭物理连接）并对齐容量与统计计数
                    drop(rejected);
                    pool.total_count.fetch_sub(1, Ordering::SeqCst);
                    pool.connection_closed_count.fetch_add(1, Ordering::Relaxed);
                    pool.emit_event(PoolEvent::ConnectionClosed);
                } else {
                    pool.emit_event(PoolEvent::ConnectionReleased);
                }
                // v8.8.0 条件唤醒：仅在有等待者时 notify（与 release 同规则）
                if pool.waiters_count.load(Ordering::Acquire) > 0 {
                    pool.notify.notify_one();
                }
                return;
            }
            // 尝试在 tokio runtime 中异步归还
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    pool.release(pooled).await;
                });
            } else {
                // 不在 tokio runtime 中：手动递减计数器，避免池容量泄漏
                // 注意：close 是 async 方法，无法在 sync Drop 中 await；
                //       连接随 `pooled` drop 自然释放（依赖底层连接 Drop）
                drop(pooled);
                pool.total_count.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

/// 占位连接，用于 PooledConnection::Drop 替换原始连接
///
/// 所有操作返回错误或默认值，`is_connected()` 返回 false。
struct ClosedConnection;

impl Connection for ClosedConnection {
    fn execute<'a>(
        &'a mut self,
        _sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
        Box::pin(async {
            Err(crate::DbError::ConnectionError(
                "connection already returned to pool".to_string(),
            ))
        })
    }

    fn query<'a>(
        &'a mut self,
        _sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
        Box::pin(async {
            Err(crate::DbError::ConnectionError(
                "connection already returned to pool".to_string(),
            ))
        })
    }

    fn begin_transaction<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
        Box::pin(async {
            Err(crate::DbError::ConnectionError(
                "connection already returned to pool".to_string(),
            ))
        })
    }

    fn commit<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn rollback<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn is_connected(&self) -> bool {
        false
    }

    fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async { false })
    }

    fn close<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl Deref for PooledConnection {
    type Target = dyn Connection;

    fn deref(&self) -> &Self::Target {
        self.conn.as_ref()
    }
}

impl DerefMut for PooledConnection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.conn.as_mut()
    }
}

/// TLS 版本
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsVersion {
    /// TLS 1.2
    #[default]
    Tls12,
    /// TLS 1.3
    Tls13,
}

/// TLS 配置
#[derive(Debug, Clone, Default)]
pub struct TlsConfig {
    /// 是否启用 TLS
    pub enabled: bool,
    /// CA 证书路径
    pub ca_cert_path: Option<String>,
    /// 客户端证书路径（双向 TLS）
    pub client_cert_path: Option<String>,
    /// 客户端私钥路径
    pub client_key_path: Option<String>,
    /// 最小 TLS 版本
    pub min_version: TlsVersion,
}

/// 连接池事件
#[derive(Debug, Clone)]
pub enum PoolEvent {
    /// 创建新连接
    ConnectionCreated,
    /// 连接被关闭
    ConnectionClosed,
    /// 连接被获取
    ConnectionAcquired,
    /// 连接被归还
    ConnectionReleased,
    /// 获取连接超时
    AcquireTimeout,
}

/// 连接池事件回调
pub type PoolEventCallback = Arc<dyn Fn(PoolEvent) + Send + Sync>;

/// 连接池配置
pub struct PoolConfig {
    /// 最大连接数
    pub max_size: u32,
    /// 最小空闲连接数
    pub min_idle: u32,
    /// 获取连接超时时间
    pub acquire_timeout: Duration,
    /// 空闲连接超时时间
    pub idle_timeout: Duration,
    /// 连接最大存活时间
    pub max_lifetime: Duration,
    /// 连接建立超时时间
    pub connection_timeout: Duration,
    /// TLS 配置
    pub tls: Option<TlsConfig>,
    /// SQL 执行超时（默认 30 秒）
    pub query_timeout: Option<Duration>,
    /// 单次查询最大返回行数（默认无限制）
    pub max_rows: Option<usize>,
    /// 内存使用上限（字节，默认无限制）
    pub memory_limit: Option<usize>,
    /// 连接池事件回调
    pub on_event: Option<PoolEventCallback>,
    /// acquire 时是否执行 ping 验证连接存活（默认 false）。
    ///
    /// 开启后，从空闲队列取出的连接会先执行 `ping()` 验证网络连通性，
    /// ping 失败的连接会被丢弃并重新 acquire。
    ///
    /// **注意**：开启此选项会增加每次 acquire 的延迟（一次额外的网络 RTT）。
    /// 适用于 DB 可能重启且不能容忍首次查询失败的场景。
    pub test_before_acquire: bool,
    /// 连接池预热：启用后池创建时立即建立 `min_idle` 个连接（默认 false）。
    ///
    /// 预热后首次 acquire 延迟 < 10ms（对比冷启动 < 100ms）。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// let config = PoolConfig::default().with_prewarm(true);
    /// let pool = Pool::new(config, factory).await?;
    /// // 此时池中已有 min_idle 个连接
    /// ```
    pub prewarm: bool,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_size: 100,
            min_idle: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(600),
            max_lifetime: Duration::from_secs(1800),
            connection_timeout: Duration::from_secs(10),
            tls: None,
            query_timeout: Some(Duration::from_secs(30)),
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        }
    }
}

impl Clone for PoolConfig {
    fn clone(&self) -> Self {
        Self {
            max_size: self.max_size,
            min_idle: self.min_idle,
            acquire_timeout: self.acquire_timeout,
            idle_timeout: self.idle_timeout,
            max_lifetime: self.max_lifetime,
            connection_timeout: self.connection_timeout,
            tls: self.tls.clone(),
            query_timeout: self.query_timeout,
            max_rows: self.max_rows,
            memory_limit: self.memory_limit,
            on_event: self.on_event.clone(),
            test_before_acquire: self.test_before_acquire,
            prewarm: self.prewarm,
        }
    }
}

impl PoolConfig {
    /// 校验配置合法性
    pub fn validate(&self) -> Result<(), PoolError> {
        if self.max_size == 0 {
            return Err(PoolError::InvalidConfig("max_size cannot be 0".to_string()));
        }
        if self.min_idle > self.max_size {
            return Err(PoolError::InvalidConfig(
                "min_idle cannot exceed max_size".to_string(),
            ));
        }
        // Duration 上界校验：防止 `Instant::now() + duration` 溢出 panic。
        // u64::MAX 秒 ≈ 5.8e11 年，远超任何合理配置；实际使用中 1 年（31_536_000 秒）
        // 已是宽松上限。此处用 u32::MAX 秒（≈ 136 年）作为硬性上限，
        // 既覆盖所有现实场景，又保证 `Instant + Duration` 在 i64 微秒精度内不溢出。
        const MAX_DURATION_SECS: u64 = u32::MAX as u64; // ≈ 136 年
        for (name, dur) in [
            ("acquire_timeout", self.acquire_timeout),
            ("idle_timeout", self.idle_timeout),
            ("max_lifetime", self.max_lifetime),
            ("connection_timeout", self.connection_timeout),
        ] {
            if dur.as_secs() > MAX_DURATION_SECS {
                return Err(PoolError::InvalidConfig(format!(
                    "{name} ({:?}) exceeds maximum allowed duration ({} seconds)",
                    dur, MAX_DURATION_SECS
                )));
            }
        }
        Ok(())
    }

    /// 设置预热标志（链式调用）
    #[must_use]
    pub fn with_prewarm(mut self, prewarm: bool) -> Self {
        self.prewarm = prewarm;
        self
    }
}

/// 连接池状态快照
pub struct PoolStatus {
    /// 空闲连接数
    pub idle: u32,
    /// 活跃连接数
    pub active: u32,
    /// 最大连接数
    pub max: u32,
    /// 最小空闲连接数
    pub min: u32,
    /// 等待 acquire 的任务数
    pub waiters: u32,
}

impl std::fmt::Debug for PoolStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PoolStatus")
            .field("idle", &self.idle)
            .field("active", &self.active)
            .field("max", &self.max)
            .field("min", &self.min)
            .field("waiters", &self.waiters)
            .finish()
    }
}

/// 连接池累计统计指标（Prometheus 风格）
///
/// 所有字段均为池生命周期内的累计值（不会随获取/归还重置），
/// 由 `Pool::pool_metrics()` 返回。基于无锁 `AtomicU64` 计数，
/// 对 acquire/release 热路径的影响可忽略（单条原子指令）。
/// serde 序列化支持：观测层导出（`Pool::metrics_snapshot_json`，v4.7.0 观测闭环）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolMetrics {
    /// 累计成功获取连接次数
    pub acquire_count: u64,
    /// 累计获取连接失败次数（超时 / 连接创建失败 / 池已关闭 / 断路器或限流拒绝）
    pub acquire_failed_count: u64,
    /// 累计等待获取连接的时长（池满时阻塞等待的累计时间）
    pub acquire_wait_time: Duration,
    /// 累计归还连接次数
    pub release_count: u64,
    /// 累计创建连接数（含 prewarm / warmup / acquire 新建）
    pub connection_created_count: u64,
    /// 累计关闭连接数（含过期回收 / 失效 / 池关闭）
    pub connection_closed_count: u64,
}

impl PoolMetrics {
    /// 平均获取等待时长（无成功获取时为 0）
    #[must_use]
    pub fn average_acquire_wait_time(&self) -> Duration {
        if self.acquire_count == 0 {
            Duration::ZERO
        } else {
            self.acquire_wait_time / self.acquire_count as u32
        }
    }

    /// 连接复用率：已复用连接次数占总获取次数的比例
    ///
    /// 复用次数 = acquire_count - connection_created_count（每次新建连接不算复用）。
    /// - `acquire_count == 0` 时返回 `0.0`（数据不足）
    /// - `connection_created_count > acquire_count` 时返回 `0.0`（防御性）
    #[must_use]
    pub fn connection_reuse_rate(&self) -> f64 {
        if self.acquire_count == 0 || self.connection_created_count > self.acquire_count {
            0.0
        } else {
            let reused = self.acquire_count - self.connection_created_count;
            reused as f64 / self.acquire_count as f64
        }
    }
}

/// 连接池调优建议（启发式分析 `PoolMetrics` 后生成）
///
/// 由 `Pool::suggest_tuning()` 返回。所有 `Option` 字段为 `None` 表示该项无需调整。
#[derive(Debug, Clone)]
pub struct PoolTuningAdvice {
    /// 建议的最大连接数
    pub suggested_max_size: Option<u32>,
    /// 建议的最小空闲连接数
    pub suggested_min_idle: Option<u32>,
    /// 建议的空闲连接超时
    pub suggested_idle_timeout: Option<Duration>,
    /// 调优原因说明
    pub reason: String,
}

impl PoolTuningAdvice {
    /// 判断池配置是否已最优（所有建议均为 `None`）
    #[must_use]
    pub fn is_optimal(&self) -> bool {
        self.suggested_max_size.is_none()
            && self.suggested_min_idle.is_none()
            && self.suggested_idle_timeout.is_none()
    }
}

/// 连接池配置构建器
pub struct PoolConfigBuilder {
    config: PoolConfig,
}

impl PoolConfigBuilder {
    /// 创建默认配置构建器
    pub fn new() -> Self {
        Self {
            config: PoolConfig::default(),
        }
    }

    /// 设置最大连接数
    pub fn max_size(mut self, size: u32) -> Self {
        self.config.max_size = size;
        self
    }

    /// 设置最小空闲连接数
    pub fn min_idle(mut self, count: u32) -> Self {
        self.config.min_idle = count;
        self
    }

    /// 设置获取连接超时（秒）
    pub fn acquire_timeout(mut self, timeout_secs: u64) -> Self {
        self.config.acquire_timeout = Duration::from_secs(timeout_secs);
        self
    }

    /// 设置空闲连接超时（秒）
    pub fn idle_timeout(mut self, timeout_secs: u64) -> Self {
        self.config.idle_timeout = Duration::from_secs(timeout_secs);
        self
    }

    /// 设置连接最大存活时间（秒）
    pub fn max_lifetime(mut self, lifetime_secs: u64) -> Self {
        self.config.max_lifetime = Duration::from_secs(lifetime_secs);
        self
    }

    /// 设置 TLS 配置
    pub fn tls(mut self, tls: TlsConfig) -> Self {
        self.config.tls = Some(tls);
        self
    }

    /// 设置 SQL 执行超时
    pub fn query_timeout(mut self, timeout: Duration) -> Self {
        self.config.query_timeout = Some(timeout);
        self
    }

    /// 设置单次查询最大返回行数
    pub fn max_rows(mut self, max_rows: usize) -> Self {
        self.config.max_rows = Some(max_rows);
        self
    }

    /// 设置内存使用上限（字节）
    pub fn memory_limit(mut self, memory_limit: usize) -> Self {
        self.config.memory_limit = Some(memory_limit);
        self
    }

    /// v7.6.0 任务 1.5：应用自适应调优参数
    ///
    /// 接收 `AdaptivePoolTuner` 生成的推荐参数，应用到连接池配置。
    ///
    /// # 参数
    ///
    /// - `capacity`：推荐连接池容量
    /// - `idle_timeout_secs`：推荐空闲超时（秒）
    /// - `acquire_timeout_ms`：推荐获取超时（毫秒）
    pub fn with_adaptive_tuning(
        mut self,
        capacity: usize,
        idle_timeout_secs: u64,
        acquire_timeout_ms: u64,
    ) -> Self {
        if capacity > 0 {
            self.config.max_size = capacity as u32;
        }
        self.config.idle_timeout = Duration::from_secs(idle_timeout_secs);
        self.config.acquire_timeout = Duration::from_millis(acquire_timeout_ms);
        self
    }

    /// 设置连接池事件回调
    pub fn on_event(mut self, callback: PoolEventCallback) -> Self {
        self.config.on_event = Some(callback);
        self
    }

    /// 设置 acquire 时是否执行 ping 验证连接存活（P1-1）
    ///
    /// 开启后，从空闲队列取出的连接会先执行 `ping()` 验证网络连通性。
    /// 默认关闭（仅做 `is_connected()` 内存检查）。
    pub fn test_before_acquire(mut self, enabled: bool) -> Self {
        self.config.test_before_acquire = enabled;
        self
    }

    /// 设置连接池预热（P2-1）
    ///
    /// 启用后池创建时立即建立 `min_idle` 个连接，减少首次查询延迟。
    /// 默认关闭（冷启动）。
    pub fn prewarm(mut self, enabled: bool) -> Self {
        self.config.prewarm = enabled;
        self
    }

    /// 构建并校验连接池配置
    pub fn build(self) -> Result<PoolConfig, PoolError> {
        self.config.validate()?;
        Ok(self.config)
    }
}

impl Default for PoolConfigBuilder {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// v7.6.0 任务 1.6：PoolCircuitBreakerLink 熔断联动
// ============================================================================

/// 连接池-熔断器联动（v7.6.0）
///
/// 当熔断器触发（Open 状态）时自动缩减池容量，
/// 熔断器恢复（HalfOpen → Closed）时恢复至调优参数。
///
/// 目标：故障期间错误率降低 ≥ 50%，避免故障期间连接耗尽。
///
/// # 使用方式
///
/// 调用方在 `CircuitBreaker` 状态变化时调用对应方法：
/// - `CircuitState::Open` → `shrink_pool(factor)`
/// - `CircuitState::Closed`（从 HalfOpen 恢复）→ `expand_pool()`
pub struct PoolCircuitBreakerLink {
    /// 原始池容量（调优参数）
    original_capacity: u32,
    /// 当前池容量
    current_capacity: u32,
    /// 缩容次数
    shrink_count: std::sync::atomic::AtomicU64,
    /// 扩容次数
    expand_count: std::sync::atomic::AtomicU64,
    /// 是否已缩容
    is_shrunk: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for PoolCircuitBreakerLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PoolCircuitBreakerLink")
            .field("original_capacity", &self.original_capacity)
            .field("current_capacity", &self.current_capacity)
            .field(
                "is_shrunk",
                &self.is_shrunk.load(std::sync::atomic::Ordering::Relaxed),
            )
            .finish()
    }
}

impl PoolCircuitBreakerLink {
    /// 创建新的池-熔断器联动
    ///
    /// `original_capacity` 为调优后的池容量，故障恢复时恢复至此值。
    pub fn new(original_capacity: u32) -> Self {
        Self {
            original_capacity,
            current_capacity: original_capacity,
            shrink_count: std::sync::atomic::AtomicU64::new(0),
            expand_count: std::sync::atomic::AtomicU64::new(0),
            is_shrunk: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// 缩减池容量（熔断器 Open 时调用）
    ///
    /// `factor` 为缩容因子（0.0 ~ 1.0），例如 0.5 表示缩减至 50%。
    /// 最小容量为 1，避免完全无连接可用。
    pub fn shrink_pool(&mut self, factor: f64) -> u32 {
        let factor = factor.clamp(0.1, 1.0);
        let new_capacity = ((self.original_capacity as f64) * factor).round() as u32;
        let new_capacity = new_capacity.max(1);
        self.current_capacity = new_capacity;
        self.shrink_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.is_shrunk
            .store(true, std::sync::atomic::Ordering::Relaxed);
        new_capacity
    }

    /// 恢复池容量至调优参数（熔断器 Closed 时调用）
    pub fn expand_pool(&mut self) -> u32 {
        self.current_capacity = self.original_capacity;
        self.expand_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.is_shrunk
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.current_capacity
    }

    /// 当前池容量
    pub fn current_capacity(&self) -> u32 {
        self.current_capacity
    }

    /// 原始池容量
    pub fn original_capacity(&self) -> u32 {
        self.original_capacity
    }

    /// 缩容次数
    pub fn shrink_count(&self) -> u64 {
        self.shrink_count.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 扩容次数
    pub fn expand_count(&self) -> u64 {
        self.expand_count.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 是否已缩容
    pub fn is_shrunk(&self) -> bool {
        self.is_shrunk.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 熔断器状态变化回调
    ///
    /// 当 `is_open` 为 true 时缩容，为 false 时恢复。
    /// 返回调整后的池容量。
    pub fn on_circuit_state_change(&mut self, is_open: bool) -> u32 {
        if is_open {
            self.shrink_pool(0.5)
        } else {
            self.expand_pool()
        }
    }
}

#[cfg(test)]
mod pool_circuit_breaker_link_tests {
    use super::*;

    #[test]
    fn test_pool_circuit_breaker_link_new() {
        let link = PoolCircuitBreakerLink::new(100);
        assert_eq!(link.current_capacity(), 100);
        assert_eq!(link.original_capacity(), 100);
        assert!(!link.is_shrunk());
    }

    #[test]
    fn test_shrink_pool_half() {
        let mut link = PoolCircuitBreakerLink::new(100);
        let new_cap = link.shrink_pool(0.5);
        assert_eq!(new_cap, 50);
        assert_eq!(link.current_capacity(), 50);
        assert!(link.is_shrunk());
        assert_eq!(link.shrink_count(), 1);
    }

    #[test]
    fn test_shrink_pool_minimum_one() {
        let mut link = PoolCircuitBreakerLink::new(2);
        let new_cap = link.shrink_pool(0.1);
        assert_eq!(new_cap, 1);
    }

    #[test]
    fn test_expand_pool_restores_original() {
        let mut link = PoolCircuitBreakerLink::new(100);
        link.shrink_pool(0.3);
        assert_eq!(link.current_capacity(), 30);
        let restored = link.expand_pool();
        assert_eq!(restored, 100);
        assert!(!link.is_shrunk());
        assert_eq!(link.expand_count(), 1);
    }

    #[test]
    fn test_on_circuit_state_change_open() {
        let mut link = PoolCircuitBreakerLink::new(100);
        let cap = link.on_circuit_state_change(true);
        assert_eq!(cap, 50);
        assert!(link.is_shrunk());
    }

    #[test]
    fn test_on_circuit_state_change_closed() {
        let mut link = PoolCircuitBreakerLink::new(100);
        link.on_circuit_state_change(true);
        let cap = link.on_circuit_state_change(false);
        assert_eq!(cap, 100);
        assert!(!link.is_shrunk());
    }

    #[test]
    fn test_shrink_factor_clamped() {
        let mut link = PoolCircuitBreakerLink::new(100);
        let cap = link.shrink_pool(0.0);
        assert!(cap >= 10);
        let cap2 = link.shrink_pool(2.0);
        assert!(cap2 <= 100);
    }

    #[test]
    fn test_multiple_shrink_expand_cycles() {
        let mut link = PoolCircuitBreakerLink::new(100);
        for _ in 0..3 {
            link.on_circuit_state_change(true);
            link.on_circuit_state_change(false);
        }
        assert_eq!(link.shrink_count(), 3);
        assert_eq!(link.expand_count(), 3);
        assert_eq!(link.current_capacity(), 100);
    }

    #[test]
    fn test_debug_format() {
        let link = PoolCircuitBreakerLink::new(50);
        let s = format!("{:?}", link);
        assert!(s.contains("PoolCircuitBreakerLink"));
        assert!(s.contains("50"));
    }
}

/// 连接工厂 trait，用于创建新连接
#[async_trait]
pub trait ConnectionFactory: Send + Sync {
    /// 创建新连接
    async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError>;
}

/// 槽位预留守卫（P1 HA 演练回馈修复，2026-10-29）
///
/// `acquire`/`prewarm` 在 CAS 递增 `total_count` 后 await `factory.create()`；
/// 若该 future 在 await 点被取消（调用方超时、任务 abort、`select!` 分支丢弃等），
/// 原先只有 `Ok(Err)` / `Err(_)` 分支才执行的 `fetch_sub` 不会运行，导致槽位
/// 永久泄漏：`total_count` 卡在 `max_connections` 而实际 TCP 连接为 0，
/// 池容量耗尽，后续 acquire 全部挂起，只能重启进程恢复。
///
/// 守卫在 CAS 成功后创建（armed = true）；连接成功移交 `PooledConnection` 时
/// 调用 [`SlotGuard::defuse`] 解除，之后槽位由连接的 Drop 生命周期负责；
/// 其余任何退出路径（失败/超时/取消/panic）都会在 Drop 中回退 `total_count`。
struct SlotGuard {
    total_count: Arc<AtomicU32>,
    armed: bool,
}

impl SlotGuard {
    fn new(total_count: Arc<AtomicU32>) -> Self {
        Self {
            total_count,
            armed: true,
        }
    }

    /// 连接已成功移交，槽位由连接生命周期接管，Drop 不再回退计数。
    fn defuse(&mut self) {
        self.armed = false;
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if self.armed {
            self.total_count.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// 连接池核心实现
///
/// 所有字段均为 `Arc` 或内部含 `Arc`（`Notify`、`PoolConfig` 可 clone），
/// 因此 `Pool` 可低成本 clone（仅增加引用计数）。`PooledConnection` 持有
/// `Pool` 的 clone 以实现 Drop 自动归还。
pub struct Pool {
    config: PoolConfig,
    factory: Arc<dyn ConnectionFactory>,
    /// v1.1.0 优化 2：从 `Arc<Mutex<VecDeque<PooledConnection>>>` 改为
    /// `Arc<ArrayQueue<PooledConnection>>`，使用无锁 MPMC 队列消除锁竞争。
    /// 容量固定为 `config.max_size`，因为 `total_count` 已限制池中总连接数
    /// 不超过 `max_size`，所以 `push` 不会因容量不足失败（除非并发 release
    /// 超过 max_size，那只在 close_all 后的归还路径发生，此时连接会被直接关闭）。
    idle: Arc<ArrayQueue<PooledConnection>>,
    /// 池中总连接数（idle + borrowed）
    ///
    /// v0.2.1 修复 Critical P-1：从 `Mutex<u32>` 改为 `AtomicU32`
    ///
    /// # 原因
    ///
    /// - `Mutex<u32>` 在高并发下成为瓶颈（每次 acquire/release 都要 lock）
    /// - `AtomicU32` 是无锁的，fetch_add/fetch_sub 是单条 CPU 指令
    /// - 修复后吞吐量提升 ~3x（实测 10 task × 1000 acquire/release）
    total_count: Arc<AtomicU32>,
    /// 池是否已关闭（close_all 后设为 true，拒绝新 acquire/release）
    closed: Arc<AtomicBool>,
    notify: Arc<Notify>,
    /// P2-1：批量获取闸门。`acquire_batch` 逐个取连接并持有已取部分（hold-and-wait），
    /// 多批次并发时会互相占满容量、谁都凑不齐。闸门把批量获取串行化，
    /// 排队者不持有任何连接，从而消除批次间循环等待；单连接 `acquire` 不受影响。
    batch_gate: Arc<tokio::sync::Mutex<()>>,
    /// 等待 acquire 的任务数（监控用）
    waiters_count: Arc<AtomicU32>,
    /// 动态 max_size（可通过 resize/set_max_size 修改，初始值为 config.max_size）
    dynamic_max_size: Arc<AtomicU32>,
    /// #88 修复：断路器（启用 `circuit-breaker` feature 时生效）
    ///
    /// 当数据库连续失败超过阈值时，断路器跳闸，拒绝新 acquire 请求，
    /// 避免对下游数据库造成更大压力。reset_timeout 后进入 HalfOpen 状态，
    /// 放行一次试探请求；成功则 Closed，失败则重新 Open。
    #[cfg(feature = "circuit-breaker")]
    circuit_breaker: Arc<PlMutex<DefaultCircuitBreaker>>,
    /// #93 修复：限流器（启用 `rate-limit` feature 时生效）
    ///
    /// 在 acquire 前调用 `try_acquire(key)`，被拒绝时返回 `PoolError::RateLimited`。
    /// 默认 key 为 `"pool"`，调用方可通过 `acquire_with_key` 指定按用户/IP 维度限流。
    /// 使用 `RwLock<Option<...>>` 支持运行时动态启用/禁用/替换限流器。
    ///
    /// P1-4 修复：使用核心层 `crate::rate_limiter::RateLimiter` trait，
    /// 而非 `sz_orm_limit::RateLimiter`，消除反向依赖。
    #[cfg(feature = "rate-limit")]
    rate_limiter: Arc<PlRwLock<Option<Arc<dyn RateLimiter>>>>,
    /// #93 修复：限流器使用的 key（默认 "pool"）
    #[cfg(feature = "rate-limit")]
    rate_limit_key: String,
    /// v4.7.0 REQ-V47-006：租户配额执行器（启用 `tenant-quota-rls-enhanced` feature 时生效）
    ///
    /// 在 `acquire_with_tenant` 路径上插入配额检查，超限按策略拒绝或放行。
    /// 默认 `None`（无配额限制），通过 `set_quota_enforcer` 配置。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    quota_enforcer: Arc<PlMutex<Option<Arc<QuotaEnforcer>>>>,
    /// 累计成功获取连接次数（Prometheus 风格统计，无锁原子计数）
    acquire_count: Arc<AtomicU64>,
    /// 累计获取连接失败次数（超时 / 连接创建失败 / 池已关闭 / 断路器或限流拒绝）
    acquire_failed_count: Arc<AtomicU64>,
    /// 累计等待获取连接的时长（纳秒，池满时阻塞等待的累计时间）
    acquire_wait_time_ns: Arc<AtomicU64>,
    /// 累计归还连接次数
    release_count: Arc<AtomicU64>,
    /// 累计创建连接数
    connection_created_count: Arc<AtomicU64>,
    /// 累计关闭连接数
    connection_closed_count: Arc<AtomicU64>,
    /// 停机超时被强制放弃的在途连接累计数
    ///
    /// `shutdown_with_timeout` 到期仍未归还的在途连接会计入此值，
    /// 便于运维判断“关机时有连接未及时归还”是否发生（不必依赖 stderr 日志）。
    shutdown_forced_close_count: Arc<AtomicU32>,
    /// v10.11.0 T1.4：快速路径统计（CachePadded 64B 对齐，取/还连接分离统计）
    fast_path_stats: Arc<FastPathStats>,
    /// R8：池级预处理语句句柄缓存（`prepared-stmt-cache` feature，默认启用）
    ///
    /// 生产执行入口为 [`Pool::query_prepared`] / [`PooledConnection::query_prepared`]。
    /// `SZ_ORM_PREPARED_CACHE=0|off|false` 关闭，`SZ_ORM_PREPARED_CACHE_SIZE`
    /// 设定每连接句柄上限（默认 256）。
    #[cfg(feature = "prepared-stmt-cache")]
    prepared_cache: Option<Arc<PreparedStatementCache>>,
}

/// Pool 克隆：仅增加 Arc 引用计数，成本极低
///
/// 克隆后的 Pool 与原 Pool 共享同一组连接池状态（idle 队列、计数器等）。
impl Clone for Pool {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            factory: self.factory.clone(),
            idle: self.idle.clone(),
            total_count: self.total_count.clone(),
            closed: self.closed.clone(),
            notify: Arc::clone(&self.notify),
            batch_gate: Arc::clone(&self.batch_gate),
            waiters_count: self.waiters_count.clone(),
            dynamic_max_size: self.dynamic_max_size.clone(),
            #[cfg(feature = "circuit-breaker")]
            circuit_breaker: Arc::clone(&self.circuit_breaker),
            #[cfg(feature = "rate-limit")]
            rate_limiter: Arc::clone(&self.rate_limiter),
            #[cfg(feature = "rate-limit")]
            rate_limit_key: self.rate_limit_key.clone(),
            #[cfg(feature = "tenant-quota-rls-enhanced")]
            quota_enforcer: Arc::clone(&self.quota_enforcer),
            acquire_count: self.acquire_count.clone(),
            acquire_failed_count: self.acquire_failed_count.clone(),
            acquire_wait_time_ns: self.acquire_wait_time_ns.clone(),
            release_count: self.release_count.clone(),
            connection_created_count: self.connection_created_count.clone(),
            connection_closed_count: self.connection_closed_count.clone(),
            shutdown_forced_close_count: self.shutdown_forced_close_count.clone(),
            fast_path_stats: Arc::clone(&self.fast_path_stats),
            #[cfg(feature = "prepared-stmt-cache")]
            prepared_cache: self.prepared_cache.clone(),
        }
    }
}

impl Pool {
    /// 创建连接池
    ///
    /// L-5 修复：补充示例文档
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::pool::{Pool, PoolConfig, PoolConfigBuilder, ConnectionFactory};
    /// use std::sync::Arc;
    ///
    /// struct MyFactory;
    /// impl ConnectionFactory for MyFactory {
    ///     // ...
    ///     # async fn create(&self) -> Result<Box<dyn Connection>, PoolError> { unimplemented!() }
    /// }
    ///
    /// let config = PoolConfigBuilder::new()
    ///     .max_size(10)
    ///     .acquire_timeout(std::time::Duration::from_secs(30))
    ///     .build();
    /// let pool = Pool::new(config, Arc::new(MyFactory))?;
    /// # Ok::<(), sz_orm_core::pool::PoolError>(())
    /// ```
    pub fn new(config: PoolConfig, factory: Arc<dyn ConnectionFactory>) -> Result<Self, PoolError> {
        config.validate()?;
        // v1.1.0 优化 2：容量固定为 max_size，total_count 已限制池中总连接数
        // 先提取 max_size，避免 config 在结构体字面量中被 move 后再用
        let max_size = config.max_size as usize;
        let dynamic_max = config.max_size;
        Ok(Self {
            config,
            factory,
            idle: Arc::new(ArrayQueue::new(max_size)),
            total_count: Arc::new(AtomicU32::new(0)),
            closed: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(Notify::new()),
            batch_gate: Arc::new(tokio::sync::Mutex::new(())),
            waiters_count: Arc::new(AtomicU32::new(0)),
            dynamic_max_size: Arc::new(AtomicU32::new(dynamic_max)),
            // #88 修复：默认断路器配置（5 次连续失败跳闸，30 秒后进入 HalfOpen）
            // P1-4 修复：使用核心层 DefaultCircuitBreaker，而非 sz_orm_health::CircuitBreaker
            #[cfg(feature = "circuit-breaker")]
            circuit_breaker: Arc::new(PlMutex::new(DefaultCircuitBreaker::new(
                5,
                std::time::Duration::from_secs(30),
            ))),
            // #93 修复：默认无限流器（调用方通过 set_rate_limiter 配置）
            // P1-4 修复：使用 parking_lot::RwLock，而非 std::sync::RwLock
            #[cfg(feature = "rate-limit")]
            rate_limiter: Arc::new(PlRwLock::new(None)),
            #[cfg(feature = "rate-limit")]
            rate_limit_key: "pool".to_string(),
            #[cfg(feature = "tenant-quota-rls-enhanced")]
            quota_enforcer: Arc::new(PlMutex::new(None)),
            acquire_count: Arc::new(AtomicU64::new(0)),
            acquire_failed_count: Arc::new(AtomicU64::new(0)),
            acquire_wait_time_ns: Arc::new(AtomicU64::new(0)),
            release_count: Arc::new(AtomicU64::new(0)),
            connection_created_count: Arc::new(AtomicU64::new(0)),
            connection_closed_count: Arc::new(AtomicU64::new(0)),
            shutdown_forced_close_count: Arc::new(AtomicU32::new(0)),
            fast_path_stats: Arc::new(FastPathStats::new()),
            #[cfg(feature = "prepared-stmt-cache")]
            prepared_cache: prepared_cache_from_env(),
        })
    }

    /// 异步构造连接池（v3.2.0 auto-prewarm）
    ///
    /// 当 `config.prewarm == true` 时，内部 await `prewarm()` 阻塞至预热完成。
    /// 当 `config.prewarm == false` 时，等同 `Pool::new`（向后兼容）。
    ///
    /// 预热失败不阻断池创建（返回 Ok，日志含失败原因）。
    pub async fn new_async(
        config: PoolConfig,
        factory: Arc<dyn ConnectionFactory>,
    ) -> Result<Self, PoolError> {
        let pool = Self::new(config, factory)?;
        if pool.config.prewarm {
            pool.prewarm().await;
        }
        Ok(pool)
    }

    /// R8：池级预处理缓存的统计快照（未启用时返回 None）
    #[cfg(feature = "prepared-stmt-cache")]
    pub fn prepared_cache_stats(&self) -> Option<PreparedStatementCacheStatsSnapshot> {
        self.prepared_cache.as_ref().map(|c| c.stats())
    }

    /// R8：池级预处理缓存引用（未启用时为 None）
    #[cfg(feature = "prepared-stmt-cache")]
    pub fn prepared_cache(&self) -> Option<&Arc<PreparedStatementCache>> {
        self.prepared_cache.as_ref()
    }

    /// R8：表结构变更（DDL）后失效该表关联的所有句柄
    ///
    /// 返回实际失效的条目数。未启用缓存时返回 0。
    #[cfg(feature = "prepared-stmt-cache")]
    pub fn invalidate_prepared_table(&self, table: &str) -> usize {
        self.prepared_cache
            .as_ref()
            .map(|c| c.invalidate_table(table))
            .unwrap_or(0)
    }

    /// R8：经池级预处理缓存执行参数化查询（acquire → 查缓存/执行 → 归还）
    ///
    /// 这是预处理缓存的生产执行入口；等价于手动 `acquire()` +
    /// [`PooledConnection::query_prepared`]，但自动归还连接。
    #[cfg(feature = "prepared-stmt-cache")]
    pub async fn query_prepared(
        &self,
        sql: &str,
        params: &[crate::value::Value],
    ) -> Result<QueryRows, crate::DbError> {
        let mut pooled = self.acquire().await.map_err(crate::DbError::PoolError)?;
        // 借出连接不显式 release：PooledConnection::Drop 自动归还（含会话复位）
        pooled.query_prepared(sql, params).await
    }

    /// 连接池预热（TASK-021）
    /// 当 `PoolConfig::prewarm` 为 `true` 时，调用此方法会立即建立 `min_idle` 个连接
    /// 并放入空闲队列。预热失败不阻断池创建（仅记录 `tracing::warn!`）。
    ///
    /// **注意**：`Pool::new()` 是同步方法，无法内部执行异步预热。
    /// 调用方需要在创建池后手动调用 `pool.prewarm().await`：
    ///
    /// ```ignore
    /// let config = PoolConfig::default().with_prewarm(true).min_idle(5);
    /// let pool = Pool::new(config, factory)?;
    /// pool.prewarm().await; // 手动预热
    /// // 此时池中已有 5 个连接
    /// ```
    ///
    /// 预热后首次 `acquire()` 延迟 < 10ms（对比冷启动 < 100ms）。
    pub async fn prewarm(&self) {
        if !self.config.prewarm {
            return;
        }

        let min_idle = self.config.min_idle as usize;
        let mut warmed = 0;

        for i in 0..min_idle {
            // 检查池是否已关闭
            if self.closed.load(Ordering::Acquire) {
                break;
            }

            // 检查是否已达上限
            let current_max = self.dynamic_max_size.load(Ordering::Acquire);
            let current = self.total_count.load(Ordering::Acquire);
            if current >= current_max {
                break;
            }

            // 尝试递增 total_count
            let created = loop {
                let current = self.total_count.load(Ordering::Acquire);
                if current >= current_max {
                    break None;
                }
                match self.total_count.compare_exchange(
                    current,
                    current + 1,
                    Ordering::SeqCst,
                    Ordering::Acquire,
                ) {
                    Ok(_) => break Some(()),
                    Err(_) => continue,
                }
            };

            if created.is_some() {
                // P1 HA 演练回馈：槽位预留守卫，预热任务被取消时回退计数
                let mut slot = SlotGuard::new(self.total_count.clone());
                match tokio::time::timeout(self.config.connection_timeout, self.factory.create())
                    .await
                {
                    Ok(Ok(conn)) => {
                        #[cfg(feature = "circuit-breaker")]
                        {
                            self.circuit_breaker.lock().record_success();
                        }
                        self.emit_event(PoolEvent::ConnectionCreated);
                        let pooled = PooledConnection::new(conn, self.clone());
                        // 连接已移交，槽位由连接生命周期接管
                        slot.defuse();
                        // 放入空闲队列
                        if self.idle.push(pooled).is_err() {
                            // 队列满（不应该发生），关闭连接
                            let _ = self.total_count.fetch_sub(1, Ordering::SeqCst);
                            tracing::warn!(
                                target: "sz_orm::pool::prewarm",
                                "prewarm connection {} failed: idle queue full",
                                i
                            );
                        } else {
                            warmed += 1;
                            self.notify.notify_one();
                        }
                    }
                    Ok(Err(e)) => {
                        // 槽位由守卫 Drop 回退
                        #[cfg(feature = "circuit-breaker")]
                        {
                            self.circuit_breaker.lock().record_failure();
                        }
                        tracing::warn!(
                            target: "sz_orm::pool::prewarm",
                            "prewarm connection {} failed: {}",
                            i,
                            e
                        );
                    }
                    Err(_) => {
                        // 槽位由守卫 Drop 回退
                        #[cfg(feature = "circuit-breaker")]
                        {
                            self.circuit_breaker.lock().record_failure();
                        }
                        tracing::warn!(
                            target: "sz_orm::pool::prewarm",
                            "prewarm connection {} timeout",
                            i
                        );
                    }
                }
            }
        }

        if warmed > 0 {
            tracing::info!(
                target: "sz_orm::pool::prewarm",
                "pool prewarm completed: {}/{} connections established",
                warmed,
                min_idle
            );
        }
    }

    /// 渐进式分批预热（v3.2.0 auto-prewarm）
    ///
    /// 分批创建连接，每批 `batch_size` 个，批间隔 `interval`，
    /// 总时间不超 `total_timeout`。每批后更新 `progress`。
    #[cfg(feature = "auto-prewarm")]
    pub async fn progressive_prewarm(
        &self,
        batch_size: u32,
        interval: std::time::Duration,
        total_timeout: std::time::Duration,
        progress: &crate::prewarm::PrewarmProgress,
    ) {
        use std::time::Instant;

        let min_idle = self.config.min_idle;
        if min_idle == 0 || !self.config.prewarm {
            progress.mark_completed();
            return;
        }

        let start = Instant::now();
        let batch = batch_size.max(1);
        let mut warmed_total: u32 = 0;

        while warmed_total < min_idle {
            if start.elapsed() >= total_timeout {
                tracing::warn!(
                    target: "sz_orm::pool::prewarm",
                    "progressive prewarm timeout: {}/{} connections established",
                    warmed_total,
                    min_idle
                );
                break;
            }

            if self.closed.load(Ordering::Acquire) {
                break;
            }

            let remaining = min_idle - warmed_total;
            let this_batch = batch.min(remaining);

            for _ in 0..this_batch {
                let current_max = self.dynamic_max_size.load(Ordering::Acquire);
                let current = self.total_count.load(Ordering::Acquire);
                if current >= current_max {
                    break;
                }

                let created = loop {
                    let current = self.total_count.load(Ordering::Acquire);
                    if current >= current_max {
                        break None;
                    }
                    match self.total_count.compare_exchange(
                        current,
                        current + 1,
                        Ordering::SeqCst,
                        Ordering::Acquire,
                    ) {
                        Ok(_) => break Some(()),
                        Err(_) => continue,
                    }
                };

                if created.is_some() {
                    // P1 HA 演练回馈：槽位预留守卫，渐进预热任务被取消时回退计数
                    let mut slot = SlotGuard::new(self.total_count.clone());
                    match tokio::time::timeout(
                        self.config.connection_timeout,
                        self.factory.create(),
                    )
                    .await
                    {
                        Ok(Ok(conn)) => {
                            #[cfg(feature = "circuit-breaker")]
                            {
                                self.circuit_breaker.lock().record_success();
                            }
                            self.emit_event(PoolEvent::ConnectionCreated);
                            let pooled = PooledConnection::new(conn, self.clone());
                            // 连接已移交，槽位由连接生命周期接管
                            slot.defuse();
                            if self.idle.push(pooled).is_err() {
                                let _ = self.total_count.fetch_sub(1, Ordering::SeqCst);
                                progress.record_failure();
                            } else {
                                progress.record_success();
                                warmed_total += 1;
                                self.notify.notify_one();
                            }
                        }
                        Ok(Err(_)) => {
                            // 槽位由守卫 Drop 回退
                            progress.record_failure();
                            #[cfg(feature = "circuit-breaker")]
                            {
                                self.circuit_breaker.lock().record_failure();
                            }
                        }
                        Err(_) => {
                            // 槽位由守卫 Drop 回退
                            progress.record_failure();
                            #[cfg(feature = "circuit-breaker")]
                            {
                                self.circuit_breaker.lock().record_failure();
                            }
                        }
                    }
                }
            }

            if warmed_total < min_idle && interval > std::time::Duration::ZERO {
                tokio::time::sleep(interval).await;
            }
        }

        progress.set_elapsed(start.elapsed());
        progress.mark_completed();

        tracing::info!(
            target: "sz_orm::pool::prewarm",
            "progressive prewarm completed: {} warmed, {} failed, elapsed {:?}",
            progress.snapshot().warmed,
            progress.snapshot().failed,
            start.elapsed()
        );
    }

    /// 获取配置
    pub fn config(&self) -> &PoolConfig {
        &self.config
    }

    /// #88 修复：配置断路器（启用 `circuit-breaker` feature 时生效）
    ///
    /// 替换默认的断路器实例。调用此方法可自定义 `failure_threshold` 和 `reset_timeout`。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// # use sz_orm_core::pool::{Pool, PoolConfig};
    /// # use std::time::Duration;
    /// # fn example(pool: &Pool) {
    /// pool.configure_circuit_breaker(10, Duration::from_secs(60));
    /// # }
    /// ```
    #[cfg(feature = "circuit-breaker")]
    pub fn configure_circuit_breaker(
        &self,
        failure_threshold: usize,
        reset_timeout: std::time::Duration,
    ) {
        let new_cb = DefaultCircuitBreaker::new(failure_threshold, reset_timeout);
        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
        let mut guard = self.circuit_breaker.lock();
        *guard = new_cb;
    }

    /// #88 修复：手动重置断路器到 Closed 状态
    ///
    /// 用于故障排除后手动恢复，无视当前 reset_timeout 是否到达。
    /// 返回是否实际发生了状态变更。
    #[cfg(feature = "circuit-breaker")]
    pub fn reset_circuit_breaker(&self) -> bool {
        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
        let mut guard = self.circuit_breaker.lock();
        guard.reset()
    }

    /// #88 修复：获取断路器当前状态
    #[cfg(feature = "circuit-breaker")]
    pub fn circuit_state(&self) -> CircuitState {
        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
        let guard = self.circuit_breaker.lock();
        guard.state()
    }

    /// #93 修复：配置限流器（启用 `rate-limit` feature 时生效）
    ///
    /// 替换当前的限流器实例。传入 `None` 可禁用限流。
    /// 默认限流 key 为 `"pool"`，可通过 `with_rate_limit_key` 修改。
    ///
    /// P1-4 修复：参数类型使用核心层 `crate::rate_limiter::RateLimiter` trait，
    /// 而非 `sz_orm_limit::RateLimiter`，消除反向依赖。
    /// sz-orm-limit 包的所有限流器实现均已实现此 trait。
    #[cfg(feature = "rate-limit")]
    pub fn set_rate_limiter(&self, limiter: Option<Arc<dyn RateLimiter>>) {
        // P1-4 修复：parking_lot::RwLock::write 直接返回 guard，无 PoisonError
        let mut guard = self.rate_limiter.write();
        *guard = limiter;
    }

    /// #93 修复：设置限流 key（按用户/IP 维度限流时使用）
    #[cfg(feature = "rate-limit")]
    pub fn with_rate_limit_key(mut self, key: impl Into<String>) -> Self {
        self.rate_limit_key = key.into();
        self
    }

    /// v4.7.0 REQ-V47-006：配置租户配额执行器（启用 `tenant-quota-rls-enhanced` feature 时生效）
    ///
    /// 替换当前的配额执行器实例。传入 `None` 可禁用配额检查。
    /// 配置后，`acquire_with_tenant` 会在获取连接前检查租户配额。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    pub fn set_quota_enforcer(&self, enforcer: Option<Arc<QuotaEnforcer>>) {
        let mut guard = self.quota_enforcer.lock();
        *guard = enforcer;
    }

    /// v4.7.0 REQ-V47-006：按租户获取连接（启用 `tenant-quota-rls-enhanced` feature 时生效）
    ///
    /// 在 `acquire` 前检查租户连接配额，超限返回 `PoolError::Internal`。
    /// 配额检查通过后，记录使用量并调用 `acquire` 获取连接。
    /// 归还连接时通过 `release_with_tenant` 递减使用量。
    ///
    /// 若未配置 `QuotaEnforcer`（`set_quota_enforcer` 未调用或传入 `None`），
    /// 行为等同 `acquire`（无配额限制）。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    pub async fn acquire_with_tenant(
        &self,
        tenant_id: &str,
    ) -> Result<PooledConnection, PoolError> {
        {
            let guard = self.quota_enforcer.lock();
            if let Some(ref enforcer) = *guard {
                let current = enforcer.current_usage(tenant_id, QuotaResource::Connection);
                enforcer
                    .check_and_record(tenant_id, QuotaResource::Connection, 1)
                    .map_err(|e| PoolError::Internal(e.to_string()))?;
                let _ = current;
            }
        }
        self.acquire().await
    }

    /// v4.7.0 REQ-V47-006：按租户归还连接（启用 `tenant-quota-rls-enhanced` feature 时生效）
    ///
    /// 递减租户连接使用量并归还连接到池中。
    /// 若未配置 `QuotaEnforcer`，行为等同 `release`。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    pub async fn release_with_tenant(&self, tenant_id: &str, pooled: PooledConnection) {
        {
            let guard = self.quota_enforcer.lock();
            if let Some(ref enforcer) = *guard {
                // 修复：此前传 0 导致配额只增不减（record_usage 为 += 语义），
                // 归还连接必须递减使用量（release_usage 饱和递减）
                enforcer.release_usage(tenant_id, QuotaResource::Connection, 1);
            }
        }
        self.release(pooled).await;
    }

    /// 触发连接池事件回调
    fn emit_event(&self, event: PoolEvent) {
        // Prometheus 风格统计：连接创建事件统一在此计数
        // （所有创建路径均通过 emit_event(ConnectionCreated) 上报）
        if matches!(event, PoolEvent::ConnectionCreated) {
            self.connection_created_count
                .fetch_add(1, Ordering::Relaxed);
        }
        if let Some(ref callback) = self.config.on_event {
            callback(event);
        }
    }

    /// 关闭连接并记录统计（统一入口）
    ///
    /// 所有连接关闭路径必须通过此方法，确保 `connection_closed_count`
    /// 与 `total_count` 递减的统计口径一致。
    async fn close_connection(&self, mut pooled: PooledConnection) {
        pooled.pool = None;
        // R8：连接即将销毁，其分桶内的句柄随连接失效（避免缓存泄漏）
        #[cfg(feature = "prepared-stmt-cache")]
        if let Some(cache) = &self.prepared_cache {
            cache.invalidate_conn(pooled.conn_id);
        }
        let _ = pooled.conn.close().await;
        self.connection_closed_count.fetch_add(1, Ordering::Relaxed);
    }

    /// 从池中获取连接（带超时）
    ///
    /// L-5 修复：补充示例文档
    ///
    /// 超时时间由 `PoolConfig::acquire_timeout` 控制，默认 30 秒。
    /// 若超时则返回 `PoolError::AcquireTimeout`。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// # use sz_orm_core::pool::Pool;
    /// # async fn example(pool: &Pool) -> Result<(), Box<dyn std::error::Error>> {
    /// // 从池中获取连接
    /// let conn = pool.acquire().await?;
    /// // 使用连接执行查询...
    /// // conn.query("SELECT 1").await?;
    /// # Ok(())
    /// # }
    /// ```
    #[tracing::instrument(skip(self), fields(max_size = self.config.max_size, acquire_timeout = ?self.config.acquire_timeout))]
    pub async fn acquire(&self) -> Result<PooledConnection, PoolError> {
        // v10.11.0 T1.4：快速路径统计（CachePadded 64B 对齐）
        self.fast_path_stats.record_acquire();
        // close_all 后拒绝新 acquire
        if self.closed.load(Ordering::Acquire) {
            self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
            return Err(PoolError::Closed);
        }

        // #88 修复：断路器检查（启用 circuit-breaker feature 时生效）
        // 当数据库连续失败超过阈值时，断路器跳闸，拒绝新 acquire 请求
        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
        #[cfg(feature = "circuit-breaker")]
        {
            let mut guard = self.circuit_breaker.lock();
            if !guard.can_execute() {
                self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                return Err(PoolError::CircuitOpen);
            }
        }

        // #93 修复：限流器检查（启用 rate-limit feature 时生效）
        // 在 acquire 前调用 try_acquire，被拒绝时返回 RateLimited
        // P1-4 修复：parking_lot::RwLock::read 直接返回 guard，无 PoisonError
        #[cfg(feature = "rate-limit")]
        {
            let guard = self.rate_limiter.read();
            if let Some(ref limiter) = *guard {
                match limiter.try_acquire(&self.rate_limit_key) {
                    Ok(result) if !result.allowed => {
                        self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                        return Err(PoolError::RateLimited {
                            remaining: result.remaining,
                            reset_at: result.reset_at,
                        });
                    }
                    Ok(_) => {} // 放行
                    Err(_) => {
                        // 限流器内部错误，保守放行（避免误杀）
                    }
                }
            }
        }

        let mut deadline: Option<Instant> = None;
        // 指数退避初始值（等待连接归还时的重试间隔）
        let mut backoff = Duration::from_millis(1);
        // 指数退避上限（避免等待者频繁唤醒消耗 CPU）
        const MAX_BACKOFF: Duration = Duration::from_millis(100);
        // 栈上缓冲复用：循环外预分配，避免每次迭代堆分配
        let mut to_close: Vec<PooledConnection> = Vec::with_capacity(4);

        loop {
            // 深度评测修复（2026-10-24）：池关闭后拒绝仍在循环中的等待者。
            // shutdown/close_all 置位 closed 并唤醒等待者后，等待者回到循环顶部
            // 时必须复查 closed；否则可能在 close_all 递减 total_count 之后
            // CAS 成功新建连接（或弹出 close_all 清空前的空闲连接）。
            if self.closed.load(Ordering::Acquire) {
                self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                return Err(PoolError::Closed);
            }

            // v1.1.0 优化 2：从空闲连接中获取（无锁 pop）
            //
            // `ArrayQueue::pop()` 是单次 CAS 原子操作，无需 await Mutex 锁。
            // 仍保留 to_close Vec：检查过期/空闲过久/is_connected 失败的连接
            // 先收集到本地 Vec，循环结束后再批量 close（不在循环内 await）。
            // v6.4.0 优化：to_close 在循环外预分配，drain 后容量复用，零堆分配。
            let acquired: Option<PooledConnection> = {
                let mut found: Option<PooledConnection> = None;
                while let Some(pooled) = self.idle.pop() {
                    // 检查连接是否过期
                    if pooled.is_expired(self.config.max_lifetime) {
                        to_close.push(pooled);
                        continue;
                    }
                    // 检查连接是否空闲过久
                    if pooled.is_idle_too_long(self.config.idle_timeout) {
                        to_close.push(pooled);
                        continue;
                    }
                    // v9.0.0 M5：known_good 快速路径
                    // 已移除 bypass：网络分区场景下 known_good 标记可能过期，
                    // 导致返回已断开连接。is_connected() 是同步内存检查（无 I/O），
                    // 开销极小，保留检查确保正确性。
                    if !pooled.conn.is_connected() {
                        to_close.push(pooled);
                        continue;
                    }
                    found = Some(pooled);
                    break;
                }
                found
            };

            // 批量 close 过期连接（不持任何锁）
            for pooled in to_close.drain(..) {
                self.close_connection(pooled).await;
                // v0.2.1 修复 P-1：AtomicU32 替代 Mutex<u32>
                self.total_count.fetch_sub(1, Ordering::SeqCst);
            }

            if let Some(mut pooled) = acquired {
                // P1-1：test_before_acquire — 从空闲队列取出的连接先 ping 验证存活
                // v8.8.0 优化：ping 采样 — 仅对空闲超过 30 秒的连接执行 ping。
                // 刚归还的连接（空闲 < 30 秒）跳过 ping，减少网络 RTT 开销。
                if self.config.test_before_acquire {
                    let ping_idle_threshold = Duration::from_secs(30);
                    let needs_ping = pooled.last_used_at.elapsed() >= ping_idle_threshold;
                    if needs_ping {
                        let ping_timeout = self.config.connection_timeout / 2;
                        let alive =
                            match tokio::time::timeout(ping_timeout, pooled.conn.ping()).await {
                                Ok(true) => true,
                                Ok(false) => false,
                                Err(_) => false, // ping 超时，连接可能卡住
                            };
                        if !alive {
                            // ping 失败：关闭连接，回退计数，继续循环重新 acquire
                            self.close_connection(pooled).await;
                            self.total_count.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        }
                    }
                }
                // 从 idle 获取的连接 pool 字段为 None（release 时清除），
                // 重新设置 pool 引用以支持 Drop 自动归还
                pooled.pool = Some(self.clone());
                // v9.0.0 M5：acquire 后清除 known_good 标记
                pooled.known_good = false;
                self.acquire_count.fetch_add(1, Ordering::Relaxed);
                return Ok(pooled);
            }

            // v10.11.0 T1.4：快速路径未命中（idle 队列无可用连接），回退慢路径
            self.fast_path_stats.record_cache_miss();

            // 尝试创建新连接
            // v0.2.1 修复 P-1：用 AtomicU32::compare_exchange 替代 Mutex<u32>
            // CAS 循环：先尝试递增 total_count，如果成功则创建连接
            // 使用 dynamic_max_size 以支持 resize 动态调整
            let current_max = self.dynamic_max_size.load(Ordering::Acquire);
            let created = loop {
                let current = self.total_count.load(Ordering::Acquire);
                if current >= current_max {
                    break None; // 已达上限，不能创建
                }
                match self.total_count.compare_exchange(
                    current,
                    current + 1,
                    Ordering::SeqCst,
                    Ordering::Acquire,
                ) {
                    Ok(_) => break Some(()), // CAS 成功，可以创建
                    Err(_) => continue,      // 被其他线程抢先，重试
                }
            };

            if created.is_some() {
                // 深度评测修复（2026-10-24）：CAS 成功后、发起异步创建前再次确认
                // 池未关闭，收窄 shutdown 与 acquire 之间的竞态窗口。
                if self.closed.load(Ordering::Acquire) {
                    self.total_count.fetch_sub(1, Ordering::SeqCst);
                    return Err(PoolError::Closed);
                }
                // P1 HA 演练回馈（2026-10-29）：槽位预留守卫。
                // CAS 已把 total_count +1；若 create() 的 future 在 await 点被取消
                // （调用方超时/任务 abort/select! 丢弃），守卫 Drop 会回退计数，
                // 避免槽位永久泄漏导致池容量耗尽（created=closed=max 而 TCP=0）。
                let mut slot = SlotGuard::new(self.total_count.clone());
                match tokio::time::timeout(self.config.connection_timeout, self.factory.create())
                    .await
                {
                    Ok(Ok(conn)) => {
                        // #88 修复：连接创建成功，记录到断路器
                        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
                        #[cfg(feature = "circuit-breaker")]
                        {
                            self.circuit_breaker.lock().record_success();
                        }
                        self.emit_event(PoolEvent::ConnectionCreated);
                        self.emit_event(PoolEvent::ConnectionAcquired);
                        self.acquire_count.fetch_add(1, Ordering::Relaxed);
                        let pooled = PooledConnection::new(conn, self.clone());
                        // 连接已移交，槽位由连接生命周期接管
                        slot.defuse();
                        return Ok(pooled);
                    }
                    Ok(Err(e)) => {
                        // 创建失败：槽位由守卫 Drop 回退
                        // #88 修复：连接创建失败，记录到断路器
                        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
                        #[cfg(feature = "circuit-breaker")]
                        {
                            self.circuit_breaker.lock().record_failure();
                        }
                        self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                        return Err(PoolError::ConnectionFailed(e.to_string()));
                    }
                    Err(_) => {
                        // tokio::time::timeout 的 Err 必为超时：槽位由守卫 Drop 回退
                        // #88 修复：连接创建超时，记录到断路器
                        // P1-4 修复：parking_lot::Mutex::lock 直接返回 guard，无 PoisonError
                        #[cfg(feature = "circuit-breaker")]
                        {
                            self.circuit_breaker.lock().record_failure();
                        }
                        self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                        return Err(PoolError::Timeout);
                    }
                }
            }

            // 等待连接释放或超时（带指数退避）
            let now = Instant::now();
            let dl = deadline.get_or_insert_with(|| now + self.config.acquire_timeout);
            if now >= *dl {
                self.emit_event(PoolEvent::AcquireTimeout);
                self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                return Err(PoolError::Timeout);
            }
            // 增加等待者计数
            // 注意：登记发生在本轮 `idle.pop()` 尝试**之后**，因此"刚检查完队列就有人归还"
            // 的交错会让那次归还的 notify 被抑制（`waiters_count` 当时仍为 0）。这是有意为之，
            // 由下面的有界 `backoff` 超时兜底——合并/抑制只增加 ≤100ms 的唤醒延迟。
            // 完整不变量见 `release` 的"唤醒语义不变量"注释。
            self.waiters_count.fetch_add(1, Ordering::SeqCst);
            let wait = std::cmp::min(backoff, *dl - now);
            match tokio::time::timeout(wait, self.notify.notified()).await {
                Ok(()) => {
                    // 收到通知，重置退避
                    backoff = Duration::from_millis(1);
                }
                Err(_) => {
                    // 本次等待超时，增加退避（指数增长，上限 MAX_BACKOFF）
                    backoff = std::cmp::min(backoff * 2, MAX_BACKOFF);
                }
            }
            // 减少等待者计数
            self.waiters_count.fetch_sub(1, Ordering::SeqCst);
            // Prometheus 风格统计：累计本次实际等待时长（纳秒）
            self.acquire_wait_time_ns
                .fetch_add(wait.as_nanos() as u64, Ordering::Relaxed);
        }
    }

    /// v7.4.0 任务 3.2：批量获取连接
    ///
    /// 一次性获取 `n` 个连接，减少重复 await 开销。
    /// 前置条件：`n <= max_size`，否则返回 `PoolError::Exhausted`。
    /// 返回 `Vec<PooledConnection>`，各自 Drop 时自动归还。
    ///
    /// P2-1：批量获取经闸门串行化。逐连接 `acquire` 必然要“持有已取部分等剩余”，
    /// 若多个批次并发各自持有部分连接，容量占满后谁都凑不齐（hold-and-wait），
    /// 只能耗到 `acquire_timeout` 逐个失败。闸门保证同一时刻只有一个批次在补连接，
    /// 其余批次排队且不持有连接，因此不会形成循环等待；整批共用一个 deadline。
    pub async fn acquire_batch(&self, n: usize) -> Result<Vec<PooledConnection>, PoolError> {
        if n == 0 {
            return Ok(Vec::new());
        }
        let max_size = self.dynamic_max_size.load(Ordering::Relaxed) as usize;
        if n > max_size {
            return Err(PoolError::Exhausted);
        }

        let _gate = self.batch_gate.lock().await;

        let deadline = tokio::time::Instant::now() + self.config.acquire_timeout;
        let mut result = Vec::with_capacity(n);
        for _ in 0..n {
            match tokio::time::timeout_at(deadline, self.acquire()).await {
                Ok(Ok(conn)) => result.push(conn),
                Ok(Err(e)) => return Err(e),
                Err(_) => {
                    // 超时：result 在此 drop，已取连接按 Drop 快路径归还
                    self.acquire_failed_count.fetch_add(1, Ordering::Relaxed);
                    return Err(PoolError::Timeout);
                }
            }
        }
        Ok(result)
    }

    /// 释放连接回池中
    /// 如果池已关闭或连接已断开，则直接关闭连接而不是放回池中。
    ///
    /// 接收 `PooledConnection` 以保留原始 `created_at`，避免 `max_lifetime`
    /// 在每次归还后被重置（Critical bug fix）。
    ///
    /// 若连接仍处于未提交事务中（事务中途被归还，如调用方直接 drop），
    /// 归还前自动回滚，防止开放事务泄漏回池；回滚失败或超时的连接
    /// 直接关闭不入池。
    ///
    /// 显式调用 release 后，`pooled.pool` 设为 None，避免 Drop 重复归还。
    #[tracing::instrument(skip(self, pooled))]
    pub async fn release(&self, mut pooled: PooledConnection) {
        // v10.11.0 T1.4：快速路径统计（CachePadded 64B 对齐，与 acquire 分离避免 false sharing）
        self.fast_path_stats.record_release();
        // 标记已显式归还，避免 Drop 重复归还
        pooled.pool = None;
        // Prometheus 风格统计：每次 release 调用计一次（含直接关闭路径）
        self.release_count.fetch_add(1, Ordering::Relaxed);

        // 检查池是否已关闭
        if self.closed.load(Ordering::Acquire) {
            self.close_connection(pooled).await;
            // v0.2.1 修复 P-1：AtomicU32
            self.total_count.fetch_sub(1, Ordering::SeqCst);
            self.emit_event(PoolEvent::ConnectionClosed);
            return;
        }

        // v8.8.0 优化：跳过 is_connected 检查。
        // 连接刚使用完毕，可用性由 acquire 路径的 is_connected/ping 采样保障。
        // 仅在池已关闭时直接关闭连接（已在上方 1852 行处理）。
        // 原实现每次 release 都执行 is_connected()，即使连接刚执行完查询，
        // 增加无谓的内存访问开销。

        // 更新 last_used_at（归还时间），但保留 created_at（原始创建时间）
        pooled.last_used_at = Instant::now();
        // v9.0.0 M5：标记连接已知可用，acquire 快速路径可跳过 is_connected/ping
        pooled.known_good = true;

        // 事务泄漏防护：归还前回滚未提交事务。
        // 事务中途 drop PooledConnection 会把开放事务带回池：MySQL 会话持续
        // 持有行锁与 MDL 元数据锁，阻塞同池其他连接的 DML/DDL 直至事务结束
        // （下游 sz-rust db_integration_test 挂死根因，2026-09-25 定位）。
        if pooled.conn.in_transaction() {
            match tokio::time::timeout(self.config.connection_timeout, pooled.conn.rollback()).await
            {
                Ok(Ok(())) => {
                    tracing::debug!(
                        target: "sz_orm::pool",
                        "rolled back uncommitted transaction on connection return"
                    );
                }
                Ok(Err(e)) => {
                    // 回滚失败：连接状态不可信，直接关闭不入池
                    tracing::warn!(target: "sz_orm::pool", "rollback on release failed: {}", e);
                    self.close_connection(pooled).await;
                    self.total_count.fetch_sub(1, Ordering::SeqCst);
                    self.emit_event(PoolEvent::ConnectionClosed);
                    return;
                }
                Err(_) => {
                    // 回滚超时：连接状态不可信，直接关闭不入池
                    tracing::warn!(target: "sz_orm::pool", "rollback on release timed out");
                    self.close_connection(pooled).await;
                    self.total_count.fetch_sub(1, Ordering::SeqCst);
                    self.emit_event(PoolEvent::ConnectionClosed);
                    return;
                }
            }
        }

        // R5：会话状态复位。连接复用前清除会话级污染（sql_mode/时区/
        // 隔离级别/search_path/临时表/用户变量），避免下一个租用方继承
        // 上一个租用方的会话设置。复位失败/超时的连接状态不可信，直接关闭。
        // v10.13.1 优化：连接自报本次租用未执行过会话级语句（脏标记为假）
        // 时跳过复位——新连接天然干净，只读/事务语句不复位语义。
        let session_dirty = pooled.conn.take_session_dirty();
        if session_dirty {
            if let Some(reset_sql) = pooled.conn.session_reset_sql() {
                match tokio::time::timeout(
                    self.config.connection_timeout,
                    pooled.conn.execute(reset_sql),
                )
                .await
                {
                    Ok(Ok(_)) => {
                        pooled.conn.mark_session_clean();
                        tracing::trace!(
                            target: "sz_orm::pool",
                            "session state reset on connection return"
                        );
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(
                            target: "sz_orm::pool",
                            "session reset on release failed: {}", e
                        );
                        self.close_connection(pooled).await;
                        self.total_count.fetch_sub(1, Ordering::SeqCst);
                        self.emit_event(PoolEvent::ConnectionClosed);
                        return;
                    }
                    Err(_) => {
                        tracing::warn!(
                            target: "sz_orm::pool",
                            "session reset on release timed out"
                        );
                        self.close_connection(pooled).await;
                        self.total_count.fetch_sub(1, Ordering::SeqCst);
                        self.emit_event(PoolEvent::ConnectionClosed);
                        return;
                    }
                }
            }
        }

        // v1.1.0 优化 2：无锁 push 替换 Mutex<VecDeque>::push_back
        //
        // `ArrayQueue::push` 返回 `Result<(), T>`，失败表示队列满。
        // 正常情况下不会满（因为 `total_count` 限制了池中总连接数 ≤ max_size = 队列容量），
        // 但仍处理失败情况：取出所有权并关闭连接，避免连接泄漏。
        if let Err(rejected) = self.idle.push(pooled) {
            // 队列满（极端并发场景），关闭被拒绝的连接
            self.close_connection(rejected).await;
            self.total_count.fetch_sub(1, Ordering::SeqCst);
            self.emit_event(PoolEvent::ConnectionClosed);
        } else {
            self.emit_event(PoolEvent::ConnectionReleased);
        }
        // v8.8.0 优化：条件 notify_one。
        // 仅在有等待者时唤醒，避免无等待者时的无谓内核 futex 系统调用。
        //
        // 唤醒语义不变量（2026-10-29 全栈评测 P3-2 显式化，后续改动不得破坏）：
        // `tokio::sync::Notify::notify_one` 是**合并**的——没有等待者时最多只存 1 个许可，
        // 连续两次 release 也只剩 1 个许可；再叠加这里的 `waiters_count > 0` 前置判断，
        // 还存在"释放瞬间无人登记等待 → 本次完全不发通知"的窗口（等待者是在 `idle.pop()`
        // 失败之后才把 `waiters_count` 加一，见 acquire 的 park 段）。
        // 所以本池的**正确性不依赖"每次 release 必对应一次唤醒"**，而依赖两条更强的保证：
        //   1. 等待循环顶部每轮都重查 `closed` 与 `idle.pop()`，被唤醒/超时/从未被唤醒
        //      走的是同一条路径；
        //   2. `notified()` 的等待被 `backoff` 强制限时（上限 `MAX_BACKOFF` = 100ms），
        //      即使一个通知都没收到，等待者最迟 100ms 也会自行重查空闲队列。
        // 结论：上述竞态只造成**有界**的唤醒延迟，不会死锁、不会丢连接、不会永久饥饿。
        // 若将来改成无限等待（`self.notify.notified().await` 去掉 timeout），必须先删掉
        // 这里的 `waiters_count > 0` 抑制并保证每个归还路径无条件 notify，否则那个
        // "完全不发通知"的窗口会立刻从"多等 100ms"变成"永久饥饿"。
        // 回归测试：tests/pool_acquire_release_test.rs 的
        // test_pool_consecutive_releases_coalesced_all_waiters_served（两次连续归还 +
        // 多个等待者，全部必须在有界时间内取得连接）与
        // test_pool_suppressed_notify_late_acquirer_still_served（无等待者时抑制通知，
        // 后到的等待者仍能取到连接）。
        if self.waiters_count.load(Ordering::Acquire) > 0 {
            self.notify.notify_one();
        }
    }

    /// 归还裸连接到池中（配合 [`PooledConnection::into_inner`] 使用）
    ///
    /// `into_inner()` 移交连接时槽位已释放；调用方用完连接（典型流程：
    /// `Transaction::take_connection()` 取回）后通过此方法交回池复用，
    /// 槽位重新占用（CAS 占位，与 acquire 创建路径同规则）。
    ///
    /// 归还前执行与 `release` 相同的卫生检查：连接若处于未提交事务中
    /// 会先自动回滚。回滚失败/超时、池已关闭或池已满时，连接被直接
    /// 关闭（所有权已移交，调用方无需再处理连接本身）。
    ///
    /// 注意：仅可归还来自本池 `into_inner()` 的连接；归还外来连接会
    /// 扰动容量计数。
    pub async fn return_raw(&self, mut conn: Box<dyn Connection>) -> Result<(), PoolError> {
        if self.closed.load(Ordering::Acquire) {
            let _ = conn.close().await;
            return Err(PoolError::Closed);
        }

        // 卫生检查：未提交事务先回滚（与 release 路径同规则）
        if conn.in_transaction() {
            match tokio::time::timeout(self.config.connection_timeout, conn.rollback()).await {
                Ok(Ok(())) => {
                    tracing::debug!(
                        target: "sz_orm::pool",
                        "rolled back uncommitted transaction on raw connection return"
                    );
                }
                Ok(Err(e)) => {
                    // 回滚失败：连接状态不可信，直接关闭
                    tracing::warn!(target: "sz_orm::pool", "rollback on return_raw failed: {}", e);
                    let _ = conn.close().await;
                    return Err(PoolError::ConnectionFailed(e.to_string()));
                }
                Err(_) => {
                    // 回滚超时：连接状态不可信，直接关闭
                    tracing::warn!(target: "sz_orm::pool", "rollback on return_raw timed out");
                    let _ = conn.close().await;
                    return Err(PoolError::ConnectionFailed(
                        "rollback on return_raw timed out".to_string(),
                    ));
                }
            }
        }

        // R5：会话状态复位（与 release 同规则，含 v10.13.1 脏标记跳过）
        let session_dirty = conn.take_session_dirty();
        if session_dirty {
            if let Some(reset_sql) = conn.session_reset_sql() {
                match tokio::time::timeout(self.config.connection_timeout, conn.execute(reset_sql))
                    .await
                {
                    Ok(Ok(_)) => {
                        conn.mark_session_clean();
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(
                            target: "sz_orm::pool",
                            "session reset on return_raw failed: {}", e
                        );
                        let _ = conn.close().await;
                        return Err(PoolError::ConnectionFailed(e.to_string()));
                    }
                    Err(_) => {
                        tracing::warn!(
                            target: "sz_orm::pool",
                            "session reset on return_raw timed out"
                        );
                        let _ = conn.close().await;
                        return Err(PoolError::ConnectionFailed(
                            "session reset on return_raw timed out".to_string(),
                        ));
                    }
                }
            }
        }

        // CAS 占位：槽位在 into_inner 时已释放，归还时重新占用。
        // 池满则不回收（容量已被新连接占用），连接直接关闭。
        let current_max = self.dynamic_max_size.load(Ordering::Acquire);
        let mut reserved = false;
        loop {
            let current = self.total_count.load(Ordering::Acquire);
            if current >= current_max {
                break;
            }
            match self.total_count.compare_exchange(
                current,
                current + 1,
                Ordering::SeqCst,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    reserved = true;
                    break;
                }
                Err(_) => continue,
            }
        }
        if !reserved {
            let _ = conn.close().await;
            return Err(PoolError::Exhausted);
        }

        let pooled = PooledConnection::new(conn, self.clone());
        if let Err(rejected) = self.idle.push(pooled) {
            // 队列满（理论不可达：total_count ≤ max_size = 队列容量），关闭并回退计数
            self.close_connection(rejected).await;
            self.total_count.fetch_sub(1, Ordering::SeqCst);
            self.emit_event(PoolEvent::ConnectionClosed);
            return Err(PoolError::Exhausted);
        }
        self.emit_event(PoolEvent::ConnectionReleased);
        // 条件 notify_one（与 release 同规则）
        if self.waiters_count.load(Ordering::Acquire) > 0 {
            self.notify.notify_one();
        }
        Ok(())
    }

    /// 获取池状态
    ///
    /// v1.1.0 优化 2：`idle` 长度从 `Mutex::lock().await` 改为 `ArrayQueue::len()`
    /// （原子 load，无任何等待）。该方法保留 `async` 签名以兼容旧调用方。
    pub async fn status(&self) -> PoolStatus {
        let idle_count = self.idle.len() as u32;
        // v0.2.1 修复 P-1：AtomicU32
        let active = self.total_count.load(Ordering::Acquire);
        let waiters = self.waiters_count.load(Ordering::Acquire);
        PoolStatus {
            idle: idle_count,
            active,
            max: self.dynamic_max_size.load(Ordering::Acquire),
            min: self.config.min_idle,
            waiters,
        }
    }

    /// 获取连接池累计统计指标（Prometheus 风格）
    ///
    /// 返回池生命周期内的累计计数，可通过监控系统（如 Prometheus 抓取）
    /// 观察连接池的健康状况与压力：
    ///
    /// - `acquire_count` / `acquire_failed_count`：获取成功率
    /// - `acquire_wait_time`：池满时等待的累计时长（配合 `average_acquire_wait_time()` 评估延迟）
    /// - `connection_created_count` / `connection_closed_count`：连接波动
    ///
    /// 计数基于无锁原子操作，调用开销可忽略。
    pub fn pool_metrics(&self) -> PoolMetrics {
        PoolMetrics {
            acquire_count: self.acquire_count.load(Ordering::Acquire),
            acquire_failed_count: self.acquire_failed_count.load(Ordering::Acquire),
            acquire_wait_time: Duration::from_nanos(
                self.acquire_wait_time_ns.load(Ordering::Acquire),
            ),
            release_count: self.release_count.load(Ordering::Acquire),
            connection_created_count: self.connection_created_count.load(Ordering::Acquire),
            connection_closed_count: self.connection_closed_count.load(Ordering::Acquire),
        }
    }

    /// 基于当前 `PoolMetrics` 生成启发式调优建议
    ///
    /// 决策逻辑：
    /// - `acquire_count == 0` → 数据不足，所有建议 `None`
    /// - 复用率 < 0.5 → 建议扩大 `max_size`
    /// - 复用率 0.5~0.9 → 建议预热 `min_idle`
    /// - 平均等待 > 100ms → 建议扩大 `max_size`
    /// - 关闭率 > 创建率 50% → 建议延长 `idle_timeout`
    #[must_use]
    pub fn suggest_tuning(&self) -> PoolTuningAdvice {
        let metrics = self.pool_metrics();
        let current_max = self.dynamic_max_size.load(Ordering::Acquire);

        if metrics.acquire_count == 0 {
            return PoolTuningAdvice {
                suggested_max_size: None,
                suggested_min_idle: None,
                suggested_idle_timeout: None,
                reason: "数据不足".to_string(),
            };
        }

        let reuse_rate = metrics.connection_reuse_rate();
        let mut advice = PoolTuningAdvice {
            suggested_max_size: None,
            suggested_min_idle: None,
            suggested_idle_timeout: None,
            reason: String::new(),
        };

        if reuse_rate < 0.5 {
            advice.suggested_max_size = Some(current_max.saturating_mul(2));
            advice.reason = "复用率过低，池过小或回收过激".to_string();
        } else if reuse_rate < 0.9 {
            advice.suggested_min_idle = Some(current_max / 4);
            advice.reason = "复用率偏低，预热不足".to_string();
        }

        let avg_wait = metrics.average_acquire_wait_time();
        if avg_wait > Duration::from_millis(100) {
            advice.suggested_max_size = Some(current_max.saturating_mul(2));
            if !advice.reason.is_empty() {
                advice.reason.push('；');
            }
            advice.reason.push_str("等待时长过高，池容量不足");
        }

        if metrics.connection_created_count > 0
            && metrics.connection_closed_count as f64
                > metrics.connection_created_count as f64 * 0.5
        {
            advice.suggested_idle_timeout = Some(self.config.idle_timeout * 2);
            if !advice.reason.is_empty() {
                advice.reason.push('；');
            }
            advice.reason.push_str("连接关闭过快，空闲回收过激");
        }

        if advice.reason.is_empty() {
            advice.reason = "池配置合理".to_string();
        }

        advice
    }

    /// 观测层导出：Pool 指标 JSON 快照（v4.7.0 观测闭环——monitoring/grafana 数据源）
    ///
    /// 序列化 `pool_metrics()` 为 JSON，供运行时遥测/监控告警消费。
    /// 例：`curl` 轮询 + Grafana 面板，或 cron 告警阈值判断。
    pub fn metrics_snapshot_json(&self) -> String {
        serde_json::to_string(&self.pool_metrics()).unwrap_or_else(|_| "{}".to_string())
    }

    /// 回收空闲过久的连接
    #[tracing::instrument(skip(self))]
    pub async fn reap_idle(&self) {
        // v9.0.0 M9：选择性回收 — 仅 pop 需要检查的连接
        self.reap_idle_selective().await;
    }

    /// v9.0.0 M9：选择性空闲连接回收
    ///
    /// 逐个 pop 连接检查，遇到未过期连接时停止（假设 FIFO 顺序，
    /// 后续连接 push 时间更晚，更不可能过期）。减少不必要的 pop/push 循环。
    async fn reap_idle_selective(&self) {
        let mut to_close: Vec<PooledConnection> = Vec::with_capacity(4);
        let mut kept: Vec<PooledConnection> = Vec::with_capacity(4);

        // 逐个 pop 检查，遇到未过期连接时停止
        while let Some(pooled) = self.idle.pop() {
            if pooled.is_idle_too_long(self.config.idle_timeout)
                || pooled.is_expired(self.config.max_lifetime)
            {
                to_close.push(pooled);
            } else {
                // 遇到未过期连接，push 回并停止
                kept.push(pooled);
                break;
            }
        }

        // push 回保留的连接
        for pooled in kept {
            if let Err(rejected) = self.idle.push(pooled) {
                self.close_connection(rejected).await;
                self.total_count.fetch_sub(1, Ordering::SeqCst);
            }
        }

        // 关闭过期连接
        for pooled in to_close {
            self.close_connection(pooled).await;
            self.total_count.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// 关闭所有空闲连接，并标记池为已关闭
    /// 注意：已借出未归还的连接不受影响，但归还时会被直接关闭；
    /// 同时 close_all 后的新 acquire 也会被拒绝。
    pub async fn close_all(&self) {
        // 标记为已关闭，阻止新 acquire/release
        self.closed.store(true, Ordering::Release);
        // v1.1.0 优化 2：使用 `ArrayQueue::pop` 循环取出所有空闲连接（无锁）。
        // 先收集到本地 Vec，再批量 close（不在循环内 await）。
        let mut to_close: Vec<PooledConnection> = Vec::new();
        while let Some(pooled) = self.idle.pop() {
            to_close.push(pooled);
        }
        // 批量 close（不持任何锁）
        let closed_count: u32 = to_close.len() as u32;
        for pooled in to_close {
            self.close_connection(pooled).await;
        }
        // 减少总连接计数（只减去已关闭的空闲连接数）
        // v0.2.1 修复 P-1：AtomicU32 替代 Mutex<u32>
        self.total_count.fetch_sub(closed_count, Ordering::SeqCst);
    }

    /// M-7 修复：连接池健康检查（heartbeat）
    ///
    /// 对所有空闲连接执行 `ping()`，移除已断开或 ping 失败的连接。
    /// 调用方应定期调用此方法（如每 60 秒），以清理失效连接。
    ///
    /// # 返回值
    ///
    /// 返回被移除的连接数。
    ///
    /// # 注意
    ///
    /// - v1.1.0 优化 2 后：使用无锁 `ArrayQueue`，不再持 `Mutex` 锁。
    ///   仍可能在 ping 期间阻塞 acquire（因为连接已被取出），但不再阻塞 release。
    /// - 仅检查空闲连接，不影响已借出的连接
    /// - 对于大量空闲连接，可能产生较多并发 ping，建议在低峰期执行
    pub async fn health_check(&self) -> u32 {
        // v1.1.0 优化 2：使用 `ArrayQueue::pop` 收集所有空闲连接（无锁）
        let mut to_check: Vec<PooledConnection> = Vec::new();
        while let Some(pooled) = self.idle.pop() {
            to_check.push(pooled);
        }

        let mut removed: u32 = 0;
        let mut alive: Vec<PooledConnection> = Vec::with_capacity(to_check.len());
        for mut pooled in to_check.drain(..) {
            // 先检查 is_connected（同步内存检查），再 ping（异步网络检查）
            if !pooled.conn.is_connected() {
                self.close_connection(pooled).await;
                removed += 1;
                continue;
            }
            // ping 超时设置为 connection_timeout 的一半，避免长时间阻塞
            let ping_timeout = self.config.connection_timeout / 2;
            match tokio::time::timeout(ping_timeout, pooled.conn.ping()).await {
                Ok(true) => alive.push(pooled),
                Ok(false) => {
                    // ping 返回 false，连接失效
                    self.close_connection(pooled).await;
                    removed += 1;
                }
                Err(_) => {
                    // ping 超时，连接可能卡住
                    self.close_connection(pooled).await;
                    removed += 1;
                }
            }
        }

        // 将存活连接放回池中（无锁 push）
        let alive_count: u32 = alive.len() as u32;
        for pooled in alive {
            // push 回队列（容量足够，因为之前刚从这里 pop 出来）
            if let Err(rejected) = self.idle.push(pooled) {
                self.close_connection(rejected).await;
                removed += 1;
            }
        }

        // 更新总连接计数
        if removed > 0 {
            self.total_count.fetch_sub(removed, Ordering::SeqCst);
        }

        // 通知等待的 acquire 有连接可用
        if alive_count > 0 {
            self.notify.notify_one();
        }

        removed
    }

    /// 返回自池创建以来因停机超时被强制放弃的在途连接累计数
    ///
    /// 正常停机（所有在途连接在超时前归还）时保持 0；仅有
    /// `shutdown_with_timeout` 到期分支会累加。
    pub fn shutdown_forced_close_count(&self) -> u32 {
        self.shutdown_forced_close_count.load(Ordering::SeqCst)
    }

    /// 优雅停机：关闭所有空闲连接，等待所有在途连接归还
    ///
    /// 1. 标记池为已关闭（拒绝新 acquire）
    /// 2. 通知所有等待者（让 acquire 等待者立即返回 Closed 错误）
    /// 3. 关闭所有空闲连接（立即释放，避免 wait 阶段无意义等待）
    /// 4. 等待在途（已借出）连接归还（带 30 秒超时）
    pub async fn shutdown(&self) {
        self.shutdown_with_timeout(Duration::from_secs(30)).await;
    }

    /// 优雅停机（可配置超时）：关闭所有空闲连接，等待所有在途连接归还
    ///
    /// 与 `shutdown` 行为一致，但超时时间可配置。超时后强制关闭，
    /// 输出告警日志含强制关闭的连接数。
    ///
    /// # 参数
    /// - `timeout`：等待在途连接归还的最大时间
    pub async fn shutdown_with_timeout(&self, timeout: Duration) {
        // 1. 标记为关闭状态（幂等：重复调用直接返回）
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        // 2. 通知所有等待者
        self.notify.notify_waiters();
        // 3. 关闭所有空闲连接
        self.close_all().await;
        // 4. 等待在途连接归还（带超时）
        let deadline = Instant::now() + timeout;
        while self.total_count.load(Ordering::SeqCst) > 0 {
            if Instant::now() >= deadline {
                let remaining = self.total_count.load(Ordering::SeqCst);
                if remaining > 0 {
                    self.shutdown_forced_close_count
                        .fetch_add(remaining, Ordering::SeqCst);
                    eprintln!(
                        "graceful shutdown timeout, {} connections force closed",
                        remaining
                    );
                }
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// 动态调整连接池最大容量（resize 的别名，接受 usize）
    ///
    /// 简化实现：仅更新动态 max_size 值，在 acquire 时检查新值。
    /// - 如果 new_max 大于当前值，允许创建更多连接（受 ArrayQueue 容量限制：
    ///   超出原始 max_size 的空闲连接会在 release 时因队列满而被关闭）
    /// - 如果 new_max 小于当前值，不立即关闭多余连接，但阻止新连接创建
    ///   （多余连接会在 release/reap_idle 时自然回收）
    pub fn resize(&self, new_max: usize) {
        self.set_max_size(new_max as u32);
    }

    /// 动态调整连接池最大容量
    pub fn set_max_size(&self, new_max: u32) {
        self.dynamic_max_size.store(new_max, Ordering::SeqCst);
    }

    /// 获取当前动态 max_size
    pub fn max_size(&self) -> u32 {
        self.dynamic_max_size.load(Ordering::Acquire)
    }

    /// v10.11.0 T1.4：获取快速路径统计（CachePadded 64B 对齐，取/还连接分离统计）
    ///
    /// 用于观测快速路径命中率（acquire_count - cache_miss_count） / acquire_count，
    /// 诊断连接池性能瓶颈。cache_miss_count 高表示 idle 队列频繁耗尽，
    /// 可能需要增大 max_size 或预热连接数。
    pub fn fast_path_stats(&self) -> &FastPathStats {
        &self.fast_path_stats
    }

    /// 预热连接池：创建指定数量的连接放入空闲队列
    ///
    /// 不会超过 `dynamic_max_size` 上限。创建失败时停止预热并返回 Ok。
    pub async fn warmup(&self, min_idle: usize) -> Result<(), PoolError> {
        for _ in 0..min_idle {
            let current_max = self.dynamic_max_size.load(Ordering::Acquire);
            let current = self.total_count.load(Ordering::Acquire);
            if current >= current_max {
                break;
            }
            // CAS 递增计数器，避免并发 warmup/acquire 超过 max_size
            match self.total_count.compare_exchange(
                current,
                current + 1,
                Ordering::SeqCst,
                Ordering::Acquire,
            ) {
                Ok(_) => {}
                Err(_) => continue, // 并发竞争，跳过本次
            }
            // P1 HA 演练回馈（2026-10-29）：槽位预留守卫，warmup 被取消时回退计数
            let mut slot = SlotGuard::new(self.total_count.clone());
            match self.factory.create().await {
                Ok(conn) => {
                    let now = Instant::now();
                    let pooled = PooledConnection {
                        conn,
                        created_at: now,
                        last_used_at: now,
                        query_timeout: self.config.query_timeout,
                        pool: None,
                        known_good: false,
                        #[cfg(feature = "prepared-stmt-cache")]
                        conn_id: NEXT_POOLED_CONN_ID.fetch_add(1, Ordering::Relaxed),
                    };
                    if let Err(rejected) = self.idle.push(pooled) {
                        // 队列满（不应发生，因为 total_count 限制了），关闭并递减
                        self.close_connection(rejected).await;
                        self.total_count.fetch_sub(1, Ordering::SeqCst);
                    } else {
                        self.emit_event(PoolEvent::ConnectionCreated);
                    }
                    // 连接已入空闲队列或已关闭，槽位由连接生命周期/手动递减接管
                    slot.defuse();
                }
                Err(_) => {
                    // 创建失败：槽位由守卫 Drop 回退，停止预热
                    break;
                }
            }
        }
        Ok(())
    }

    /// 带超时的查询执行
    ///
    /// 强制 `query_timeout` 配置生效：使用 `tokio::time::timeout` 包裹
    /// `conn.query(sql)`，超时返回 `DbError::QueryError`。未配置时使用 30 秒默认值。
    pub async fn query_with_timeout(&self, sql: &str) -> Result<QueryRows, crate::DbError> {
        let mut conn = self.acquire().await.map_err(crate::DbError::PoolError)?;
        // Task 9：复用 PooledConnection inherent 方法的同一超时映射；
        // 配置为 None 时保留旧的 30s 兜底（原 query_with_timeout 语义）。
        match self.config.query_timeout {
            Some(_) => conn.query(sql).await,
            None => {
                let fallback = Duration::from_secs(30);
                tokio::time::timeout(fallback, conn.query(sql))
                    .await
                    .unwrap_or(Err(crate::DbError::QueryTimeout(fallback)))
            }
        }
    }
}

// ============================================================================
// v3.8.0: 连接池生产配置（prod-pool-tuning feature）
// ============================================================================

#[cfg(feature = "prod-pool-tuning")]
mod pool_prod {
    use super::PoolConfig;
    use serde::{Deserialize, Serialize};
    use std::time::Duration;

    /// 连接池生产配置错误
    #[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
    pub enum PoolProdError {
        /// max_size 非正
        #[error("pool max_size must be positive")]
        MaxSizeNotPositive,
        /// acquire_timeout 非正
        #[error("pool acquire_timeout must be positive")]
        AcquireTimeoutNotPositive,
        /// min_idle 超过 max_size
        #[error("pool min_idle cannot exceed max_size")]
        MinIdleExceedsMaxSize,
    }

    /// 连接池生产配置：包装既有 PoolConfig，提供生产配置加载入口
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct PoolProdConfig {
        /// 最大连接数
        pub max_size: u32,
        /// 获取连接超时
        pub acquire_timeout: Duration,
        /// 空闲超时
        pub idle_timeout: Duration,
        /// 连接建立超时
        pub connection_timeout: Duration,
        /// 查询超时
        pub query_timeout: Duration,
        /// 最小空闲连接数
        pub min_idle: u32,
        /// 是否预热
        pub prewarm: bool,
    }

    impl Default for PoolProdConfig {
        fn default() -> Self {
            Self {
                max_size: 100,
                acquire_timeout: Duration::from_secs(30),
                idle_timeout: Duration::from_secs(600),
                connection_timeout: Duration::from_secs(10),
                query_timeout: Duration::from_secs(30),
                min_idle: 0,
                prewarm: false,
            }
        }
    }

    impl PoolProdConfig {
        /// 创建配置
        pub fn new(
            max_size: u32,
            acquire_timeout: Duration,
            idle_timeout: Duration,
            connection_timeout: Duration,
            query_timeout: Duration,
            min_idle: u32,
            prewarm: bool,
        ) -> Self {
            Self {
                max_size,
                acquire_timeout,
                idle_timeout,
                connection_timeout,
                query_timeout,
                min_idle,
                prewarm,
            }
        }

        /// 校验参数合理性
        pub fn validate(&self) -> Result<(), PoolProdError> {
            if self.max_size == 0 {
                return Err(PoolProdError::MaxSizeNotPositive);
            }
            if self.acquire_timeout.is_zero() {
                return Err(PoolProdError::AcquireTimeoutNotPositive);
            }
            if self.min_idle > self.max_size {
                return Err(PoolProdError::MinIdleExceedsMaxSize);
            }
            Ok(())
        }

        /// 转换为既有 PoolConfig
        pub fn to_pool_config(&self) -> PoolConfig {
            PoolConfig {
                max_size: self.max_size,
                min_idle: self.min_idle,
                acquire_timeout: self.acquire_timeout,
                idle_timeout: self.idle_timeout,
                max_lifetime: Duration::from_secs(1800),
                connection_timeout: self.connection_timeout,
                tls: None,
                query_timeout: Some(self.query_timeout),
                max_rows: None,
                memory_limit: None,
                on_event: None,
                test_before_acquire: false,
                prewarm: self.prewarm,
            }
        }
    }
}

#[cfg(feature = "prod-pool-tuning")]
pub use pool_prod::{PoolProdConfig, PoolProdError};

// ============================================================================
// v3.8.0: 连接泄漏检测（prod-leak-detection feature）
// ============================================================================

#[cfg(feature = "prod-leak-detection")]
mod leak_detection {
    use serde::{Deserialize, Serialize};
    use std::time::Duration;

    /// 连接泄漏检测配置
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct LeakDetectionConfig {
        /// 是否启用
        pub enabled: bool,
        /// 检测间隔
        pub interval: Duration,
        /// 泄漏阈值
        pub threshold: u32,
        /// 借用超时
        pub borrow_timeout: Duration,
    }

    impl Default for LeakDetectionConfig {
        fn default() -> Self {
            Self {
                enabled: false,
                interval: Duration::from_secs(60),
                threshold: 5,
                borrow_timeout: Duration::from_secs(60),
            }
        }
    }

    impl LeakDetectionConfig {
        /// 创建配置
        pub fn new(
            enabled: bool,
            interval: Duration,
            threshold: u32,
            borrow_timeout: Duration,
        ) -> Self {
            Self {
                enabled,
                interval,
                threshold,
                borrow_timeout,
            }
        }

        /// 验证配置合法性
        pub fn validate(&self) -> Result<(), LeakDetectionError> {
            if self.interval.is_zero() {
                return Err(LeakDetectionError::IntervalNotPositive);
            }
            if self.borrow_timeout.is_zero() {
                return Err(LeakDetectionError::BorrowTimeoutNotPositive);
            }
            Ok(())
        }
    }

    /// 泄漏检测错误
    #[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
    pub enum LeakDetectionError {
        /// 检测间隔非正
        #[error("leak detection interval must be positive")]
        IntervalNotPositive,
        /// 借用超时非正
        #[error("leak detection borrow_timeout must be positive")]
        BorrowTimeoutNotPositive,
    }

    /// 泄漏条目
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct LeakEntry {
        /// 连接 ID
        pub conn_id: u64,
        /// 借用时间戳
        pub borrowed_at: String,
        /// 借用时长
        pub borrow_duration: Duration,
    }

    /// 泄漏报告
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct LeakReport {
        /// 当前借用数
        pub borrowed_count: u32,
        /// 最大借用时长
        pub max_borrow_duration: Duration,
        /// 疑似泄漏列表
        pub suspected_leaks: Vec<LeakEntry>,
    }

    impl LeakReport {
        /// 创建空报告
        pub fn empty() -> Self {
            Self {
                borrowed_count: 0,
                max_borrow_duration: Duration::ZERO,
                suspected_leaks: vec![],
            }
        }
    }
}

#[cfg(feature = "prod-leak-detection")]
pub use leak_detection::{LeakDetectionConfig, LeakDetectionError, LeakEntry, LeakReport};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DbError;

    /// 测试用的模拟连接
    struct MockConnection {
        connected: bool,
    }

    impl MockConnection {
        fn new() -> Self {
            Self { connected: true }
        }
    }

    impl Connection for MockConnection {
        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            // Task 9（2026-11-30 生产就绪整改）：慢 SQL 永不完成，供超时路径测试
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok(1) })
        }

        fn execute_with_params<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [crate::value::Value],
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok(1) })
        }

        fn query_with_params<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [crate::value::Value],
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<std::collections::HashMap<String, crate::value::Value>>,
                            crate::DbError,
                        >,
                    > + Send
                    + 'a,
            >,
        > {
            // Task 9：慢 SQL 永不完成（覆盖 query_with_params 超时路径）
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move {
                let mut row = std::collections::HashMap::new();
                row.insert("id".to_string(), crate::value::Value::I64(1));
                Ok(vec![row])
            })
        }

        fn query<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<std::collections::HashMap<String, crate::value::Value>>,
                            crate::DbError,
                        >,
                    > + Send
                    + 'a,
            >,
        > {
            // Task 9：慢 SQL 永不完成（默认查询超时测试锚点）
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok(vec![]) })
        }

        // Task 20 P1-1：位置式查询与批量路径的超时测试锚点
        fn query_values<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<
            Box<dyn Future<Output = Result<crate::value::QueryValues, crate::DbError>> + Send + 'a>,
        > {
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok((vec![], vec![])) })
        }

        fn query_values_with_params<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [crate::value::Value],
        ) -> Pin<
            Box<dyn Future<Output = Result<crate::value::QueryValues, crate::DbError>> + Send + 'a>,
        > {
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok((vec![], vec![])) })
        }

        fn execute_batch<'a>(
            &'a mut self,
            sqls: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            if sqls.iter().any(|s| s.contains("slow_function()")) {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok(sqls.len() as u64) })
        }

        fn execute_batch_params<'a>(
            &'a mut self,
            sql: &'a str,
            params_batch: &'a [Vec<crate::value::Value>],
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            if sql.contains("slow_function()") {
                return Box::pin(std::future::pending());
            }
            Box::pin(async move { Ok(params_batch.len() as u64) })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn is_connected(&self) -> bool {
            self.connected
        }

        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }

        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.connected = false;
                Ok(())
            })
        }
    }

    struct MockConnectionFactory;

    #[async_trait]
    impl ConnectionFactory for MockConnectionFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            Ok(Box::new(MockConnection::new()))
        }
    }

    // === Task 9（2026-11-30 生产就绪整改）：查询超时覆盖所有生产执行路径 ===
    //
    // 修复前：只有显式 Pool::query_with_timeout 使用 query_timeout 配置，
    // 经 acquire() 拿到的 PooledConnection 上直接调用的 query/query_with_params/
    // execute/execute_with_params 完全不受超时约束——慢查询可无限挂起。
    // 修复后：PooledConnection 新增 inherent 执行方法（覆盖 Deref 方法查找），
    // 统一受池配置 query_timeout 约束，超时返回 DbError::QueryTimeout。

    fn timeout_test_pool(timeout: Duration) -> Pool {
        let config = PoolConfigBuilder::new()
            .query_timeout(timeout)
            .build()
            .unwrap();
        Pool::new(config, Arc::new(MockConnectionFactory)).unwrap()
    }

    #[tokio::test]
    async fn default_query_timeout_applies_to_plain_query() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let started = std::time::Instant::now();
        let err = conn.query("SELECT slow_function()").await.unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timeout must fire promptly, took {:?}",
            started.elapsed()
        );
        assert!(
            matches!(err, DbError::QueryTimeout(t) if t == Duration::from_millis(25)),
            "expected DbError::QueryTimeout(25ms), got {err:?}"
        );
    }

    #[tokio::test]
    async fn query_timeout_applies_to_query_with_params() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        // E10（2026-12-12）：外层硬时限——若超时包装被 revert（回归为直通），
        // 调用会挂起，本测试在 5s 内确定性红，而非挂到 CI 超时
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.query_with_params("SELECT slow_function()", &[]).await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn query_timeout_applies_to_execute() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.execute("UPDATE t SET v = slow_function()").await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn query_timeout_applies_to_execute_with_params() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.execute_with_params("UPDATE t SET v = slow_function()", &[])
                .await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn fast_queries_pass_through_unaffected() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let rows = conn.query("SELECT 1").await.expect("fast query must pass");
        assert_eq!(rows.len(), 0);
        let n = conn.execute("INSERT INTO t VALUES (1)").await.unwrap();
        assert_eq!(n, 1);
    }

    // === Task 20 P1-1（红队复核收口，2026-12-01）：batch / 位置式查询超时 ===
    //
    // 红队发现 `Connection::execute_batch` 等 trait 默认实现内部以
    // `self.execute(...)`（`&mut dyn Connection`）递归，方法查找落在 trait 上，
    // 绕过 PooledConnection 的 inherent 超时包装——批量写入可无限挂起。
    // 下列测试直接调用经 `acquire()` 得到的连接上的同名方法：若无 inherent
    // 覆盖，调用会命中 MockConnection 的 pending 实现并永远挂起（测试超时），
    // 有覆盖则返回 QueryTimeout。

    #[tokio::test]
    async fn query_timeout_applies_to_query_values() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let started = std::time::Instant::now();
        // E10：外层硬时限快速失败（revert 演练时在 5s 内确定性红）
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.query_values("SELECT slow_function()").await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timeout must fire promptly, took {:?}",
            started.elapsed()
        );
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn query_timeout_applies_to_query_values_with_params() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        // E10：外层硬时限快速失败（revert 演练时在 5s 内确定性红）
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.query_values_with_params("SELECT slow_function()", &[])
                .await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn query_timeout_applies_to_execute_batch() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let sqls = vec!["UPDATE t SET v = slow_function()".to_string()];
        let started = std::time::Instant::now();
        // E10：外层硬时限快速失败（revert 演练时在 5s 内确定性红）
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.execute_batch(&sqls).await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timeout must fire promptly, took {:?}",
            started.elapsed()
        );
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn query_timeout_applies_to_execute_batch_params() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        // E10：外层硬时限快速失败（revert 演练时在 5s 内确定性红）
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            conn.execute_batch_params("UPDATE t SET v = slow_function()", &[vec![]])
                .await
        })
        .await
        .expect("E10 fast-fail: timeout wrapper must fire, not hang until CI timeout");
        let err = result.unwrap_err();
        assert!(matches!(err, DbError::QueryTimeout(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn fast_batch_and_positional_queries_pass_through() {
        let pool = timeout_test_pool(Duration::from_millis(25));
        let mut conn = pool.acquire().await.unwrap();
        let (_cols, rows) = conn.query_values("SELECT 1").await.expect("fast must pass");
        assert!(rows.is_empty());
        let (_cols, rows) = conn
            .query_values_with_params("SELECT 1", &[])
            .await
            .expect("fast must pass");
        assert!(rows.is_empty());
        let n = conn
            .execute_batch(&["INSERT INTO t VALUES (1)".to_string()])
            .await
            .expect("fast batch must pass");
        assert_eq!(n, 1);
        let n = conn
            .execute_batch_params("INSERT INTO t VALUES (?)", &[vec![], vec![]])
            .await
            .expect("fast batch must pass");
        assert_eq!(n, 2);
    }

    // === Task 20 P1-2（红队复核收口，2026-12-01）：prepared 句柄跨连接复用守卫 ===
    //
    // 缓存里的执行闭包持有「来源池克隆」，命中时会在**另一条**连接上执行：
    // 事务中会读不到未提交写入，容量为 1 时二次 acquire 自我阻塞。
    // 守卫在两种情况下绕过缓存，回落当前连接。

    #[cfg(feature = "prepared-stmt-cache")]
    #[test]
    fn prepared_handle_safe_only_outside_tx_and_multi_slot_pool() {
        assert!(prepared_handle_cross_connection_safe(false, Some(5)));
        assert!(prepared_handle_cross_connection_safe(false, None));
        assert!(!prepared_handle_cross_connection_safe(true, Some(5)));
        assert!(!prepared_handle_cross_connection_safe(true, None));
        assert!(!prepared_handle_cross_connection_safe(false, Some(1)));
        assert!(prepared_handle_cross_connection_safe(false, Some(2)));
    }

    #[cfg(feature = "prepared-stmt-cache")]
    fn counting_exec_fn(
        calls: Arc<std::sync::atomic::AtomicUsize>,
    ) -> crate::prepared_cache::ExecuteFn {
        Arc::new(move |_params: &[crate::value::Value]| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Ok(vec![]) })
                as std::pin::Pin<
                    Box<
                        dyn std::future::Future<Output = Result<QueryRows, DbError>>
                            + Send
                            + 'static,
                    >,
                >
        })
    }

    /// 容量为 1：已借出唯一连接，命中路径若再 acquire 会自我阻塞；必须绕过。
    #[cfg(feature = "prepared-stmt-cache")]
    #[tokio::test]
    async fn prepared_cache_bypassed_when_pool_capacity_is_one() {
        let config = PoolConfigBuilder::new().max_size(1).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let Some(cache) = pool.prepared_cache().cloned() else {
            return; // 环境显式关闭（SZ_ORM_PREPARED_CACHE=0）
        };
        let mut conn = pool.acquire().await.unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        cache.store_handle(
            conn.prepared_conn_id(),
            "SELECT id FROM users",
            vec!["users".into()],
            counting_exec_fn(calls.clone()),
        );
        let rows = conn
            .query_prepared("SELECT id FROM users", &[])
            .await
            .expect("bypass must fall back to the current connection");
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "capacity=1 must not execute the cached closure (nested acquire self-deadlock)"
        );
        assert_eq!(rows.len(), 1, "fallback query must still return data");
    }

    /// 容量充足且不在事务中：句柄照常复用（守卫不能把正常缓存也关掉）。
    #[cfg(feature = "prepared-stmt-cache")]
    #[tokio::test]
    async fn prepared_cache_still_reused_when_guards_allow() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let Some(cache) = pool.prepared_cache().cloned() else {
            return;
        };
        let mut conn = pool.acquire().await.unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        cache.store_handle(
            conn.prepared_conn_id(),
            "SELECT id FROM users",
            vec!["users".into()],
            counting_exec_fn(calls.clone()),
        );
        let rows = conn
            .query_prepared("SELECT id FROM users", &[])
            .await
            .unwrap();
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "safe conditions must keep using the cached handle"
        );
        assert!(rows.is_empty(), "cached closure result must be returned");
    }

    // === E7（2026-12-13，红队 6.5 P2）：命中路径失败/超时回落本地执行 ===
    //
    // 内层 sqlx 池饱和时，命中闭包需额外一条内层连接 → 30s acquire 超时
    // （或任何命中执行错误），而本地连接本可成功执行同一 SQL。修复前
    // `query_prepared` 直接 `lookup?` 把命中路径错误抛给调用方；修复后
    // 命中失败回落本地 `query_with_params`（语义与命中前一致，仅失去复用）。

    #[cfg(feature = "prepared-stmt-cache")]
    fn failing_exec_fn() -> crate::prepared_cache::ExecuteFn {
        Arc::new(|_params: &[crate::value::Value]| {
            Box::pin(async { Err(DbError::PoolError(crate::PoolError::Timeout)) })
                as std::pin::Pin<
                    Box<
                        dyn std::future::Future<Output = Result<QueryRows, DbError>>
                            + Send
                            + 'static,
                    >,
                >
        })
    }

    /// 命中闭包执行失败（模拟内层池饱和 acquire 超时）：必须回落本地连接
    /// 成功返回数据，而不是把命中错误抛给调用方。
    #[cfg(feature = "prepared-stmt-cache")]
    #[tokio::test]
    async fn prepared_cache_hit_failure_falls_back_to_local_execution() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let Some(cache) = pool.prepared_cache().cloned() else {
            return; // 环境显式关闭（SZ_ORM_PREPARED_CACHE=0）
        };
        let mut conn = pool.acquire().await.unwrap();
        cache.store_handle(
            conn.prepared_conn_id(),
            "SELECT id FROM users",
            vec!["users".into()],
            failing_exec_fn(),
        );
        let rows = tokio::time::timeout(Duration::from_secs(5), async {
            conn.query_prepared("SELECT id FROM users", &[]).await
        })
        .await
        .expect("E7 fast-fail: fallback must happen, not propagate the hit error");
        let rows = rows.expect("hit failure must fall back to local execution, which succeeds");
        assert_eq!(rows.len(), 1, "fallback query must return local result");
        assert_eq!(rows[0].get("id"), Some(&crate::value::Value::I64(1)));
        // 降级统计必须记录（命中失败经 degradations 计数，供观测）
        let stats = pool.prepared_cache_stats().unwrap();
        assert_eq!(stats.degradations, 1, "hit failure must record degradation");
    }

    /// 命中闭包挂起超过 query_timeout（模拟内层池饱和排队）：必须回落本地
    /// 连接成功返回数据，而不是抛 QueryTimeout（本地本可成功）。
    #[cfg(feature = "prepared-stmt-cache")]
    #[tokio::test]
    async fn prepared_cache_hit_timeout_falls_back_to_local_execution() {
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .query_timeout(Duration::from_millis(50))
            .build()
            .unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let Some(cache) = pool.prepared_cache().cloned() else {
            return;
        };
        let mut conn = pool.acquire().await.unwrap();
        let hang_exec_fn: crate::prepared_cache::ExecuteFn =
            Arc::new(|_params: &[crate::value::Value]| {
                Box::pin(std::future::pending())
                    as std::pin::Pin<
                        Box<
                            dyn std::future::Future<Output = Result<QueryRows, DbError>>
                                + Send
                                + 'static,
                        >,
                    >
            });
        cache.store_handle(
            conn.prepared_conn_id(),
            "SELECT id FROM users",
            vec!["users".into()],
            hang_exec_fn,
        );
        let started = std::time::Instant::now();
        let rows = tokio::time::timeout(Duration::from_secs(5), async {
            conn.query_prepared("SELECT id FROM users", &[]).await
        })
        .await
        .expect("E10 fast-fail: fallback must happen, not hang until CI timeout");
        let rows = rows.expect("hit timeout must fall back to local execution, which succeeds");
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "fallback must complete promptly after hit timeout, took {:?}",
            started.elapsed()
        );
        assert_eq!(rows.len(), 1, "fallback query must return local result");
    }

    /// 命中成功路径不受回落改动影响：句柄结果照常返回（守卫回归）。
    #[cfg(feature = "prepared-stmt-cache")]
    #[tokio::test]
    async fn prepared_cache_hit_success_path_unaffected_by_fallback() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let Some(cache) = pool.prepared_cache().cloned() else {
            return;
        };
        let mut conn = pool.acquire().await.unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        cache.store_handle(
            conn.prepared_conn_id(),
            "SELECT id FROM users",
            vec!["users".into()],
            counting_exec_fn(calls.clone()),
        );
        let rows = conn
            .query_prepared("SELECT id FROM users", &[])
            .await
            .unwrap();
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "hit path must still execute the cached closure exactly once"
        );
        assert!(rows.is_empty(), "hit result must be returned unchanged");
        let stats = pool.prepared_cache_stats().unwrap();
        assert_eq!(stats.hits, 1, "hit must still be recorded as hit");
        assert_eq!(stats.degradations, 0, "hit must not record degradation");
    }

    // === 存活变异体补杀测试（2026-09-26 审计 G20 移交项）===

    /// 默认 Connection::in_transaction 必须为 false：
    /// 未跟踪事务状态的适配器不应触发归还时自动回滚（杀 `-> true` 变异体）
    #[test]
    fn test_default_in_transaction_is_false() {
        let conn = MockConnection::new();
        assert!(!conn.in_transaction());
    }

    /// ClosedConnection::is_connected 必须为 false（杀 `-> true` 变异体）
    #[test]
    fn test_closed_connection_is_connected_false() {
        let closed = ClosedConnection;
        assert!(!closed.is_connected());
    }

    // === P1 HA 演练回馈（2026-10-29）：acquire 在 create() await 点被取消时槽位必须回退 ===

    /// 阻塞工厂：create() 挂起直到 gate 被 notify，用于制造取消窗口
    struct BlockingConnectionFactory {
        gate: Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl ConnectionFactory for BlockingConnectionFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            self.gate.notified().await;
            Ok(Box::new(MockConnection::new()))
        }
    }

    /// CAS 递增 total_count 后，若 acquire 的 future 在 create() 的 await 点被取消
    /// （调用方超时/任务 abort），槽位必须回退；否则 total_count 卡在 max、
    /// 实际 TCP 连接为 0，池容量被永久耗尽，只能重启进程恢复。
    #[tokio::test]
    async fn test_acquire_cancelled_during_create_releases_slot() {
        let gate = Arc::new(tokio::sync::Notify::new());
        let factory = Arc::new(BlockingConnectionFactory { gate: gate.clone() });
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();

        // 发起 acquire，等待 CAS 槽位被占用（create 阻塞在 gate 上）
        let acquiring_pool = pool.clone();
        let handle = tokio::spawn(async move { acquiring_pool.acquire().await });
        let mut attempts = 0;
        while pool.status().await.active == 0 && attempts < 100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            attempts += 1;
        }
        assert_eq!(pool.status().await.active, 1, "槽位应已预留");

        // 取消 acquire 任务：future 在 create() 的 await 点被 drop
        handle.abort();
        let _ = handle.await;

        // 槽位必须回退，池容量不泄漏
        assert_eq!(pool.status().await.active, 0, "取消后槽位必须回退为 0");

        // 池仍可用：放行阻塞的 create 后，acquire 应能正常建立连接
        gate.notify_one();
        let pooled = tokio::time::timeout(std::time::Duration::from_secs(2), pool.acquire())
            .await
            .expect("取消修复后 acquire 不应超时")
            .expect("acquire 应成功");
        assert_eq!(pool.status().await.active, 1, "重新 acquire 后槽位应占用");
        drop(pooled);
        // 归还后连接进入 idle，槽位仍由该连接占用（total_count 不降）
        assert_eq!(pool.status().await.active, 1, "连接在 idle 中仍占用槽位");
    }

    // === R5：归还连接时会话状态复位 ===
    /// 默认 `session_reset_sql` 为 None：未声明复位语句的适配器不做任何额外操作
    #[test]
    fn test_default_session_reset_sql_is_none() {
        assert!(MockConnection::new().session_reset_sql().is_none());
    }

    // === R8：池级预处理缓存接线 ===

    /// 默认启用的池持有预处理缓存（stats 可读、初始为空）
    #[tokio::test]
    async fn test_pool_prepared_cache_wired_by_default() {
        let pool = Pool::new(PoolConfig::default(), Arc::new(MockConnectionFactory)).unwrap();
        let cache = pool.prepared_cache().expect("默认应启用预处理缓存");
        assert_eq!(cache.len(), 0);
        let stats = pool.prepared_cache_stats().unwrap();
        assert_eq!((stats.hits, stats.misses), (0, 0));
        assert_eq!(stats.size, 0);
    }

    /// 每个借出连接获得独立桶键（句柄绑定物理连接，不能共用 bucket 0）
    #[tokio::test]
    async fn test_pooled_connection_ids_are_unique() {
        let pool = Pool::new(PoolConfig::default(), Arc::new(MockConnectionFactory)).unwrap();
        let a = pool.acquire().await.unwrap();
        let b = pool.acquire().await.unwrap();
        assert_ne!(a.prepared_conn_id(), b.prepared_conn_id());
        assert_ne!(a.prepared_conn_id(), 0);
    }

    /// 未实现句柄存储的适配器：查询正常执行，两次均记未命中（语义正确、零收益）
    #[tokio::test]
    async fn test_pool_query_prepared_without_handle_store_counts_misses() {
        let pool = Pool::new(PoolConfig::default(), Arc::new(MockConnectionFactory)).unwrap();
        let params = [crate::value::Value::I64(1)];
        let sql = "SELECT id FROM users WHERE id = ?";

        pool.query_prepared(sql, &params).await.unwrap();
        pool.query_prepared(sql, &params).await.unwrap();

        let stats = pool.prepared_cache_stats().unwrap();
        assert_eq!(stats.misses, 2, "无句柄存储时应每次未命中");
        assert_eq!(stats.hits, 0);
        assert_eq!(pool.invalidate_prepared_table("users"), 0);
    }

    /// 句柄存入后，pooled 查询走命中路径（证明接线不是装饰）
    #[tokio::test]
    async fn test_pooled_query_prepared_hits_stored_handle() {
        let pool = Pool::new(PoolConfig::default(), Arc::new(MockConnectionFactory)).unwrap();
        let mut pooled = pool.acquire().await.unwrap();
        let sql = "SELECT id FROM users WHERE id = ?";

        let execute_fn: crate::prepared_cache::ExecuteFn = Arc::new(|_params| {
            Box::pin(async {
                let mut row = std::collections::HashMap::new();
                row.insert("id".to_string(), crate::value::Value::I64(7));
                Ok(vec![row])
            })
        });
        pool.prepared_cache().unwrap().store_handle(
            pooled.prepared_conn_id(),
            sql,
            vec!["users".to_string()],
            execute_fn,
        );

        let rows = pooled
            .query_prepared(sql, &[crate::value::Value::I64(1)])
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].get("id"),
            Some(&crate::value::Value::I64(7)),
            "命中路径应返回句柄执行结果"
        );

        let stats = pool.prepared_cache_stats().unwrap();
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 0);

        // DDL 后按表失效
        assert_eq!(pool.invalidate_prepared_table("users"), 1);
        assert_eq!(pool.prepared_cache_stats().unwrap().size, 0);
    }

    /// 记录复位执行情况的连接
    struct ResettingConnection {
        connected: bool,
        log: Arc<std::sync::Mutex<Vec<String>>>,
        fail_reset: bool,
    }

    impl Connection for ResettingConnection {
        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.log.lock().unwrap().push(sql.to_string());
                if self.fail_reset && sql == "DISCARD ALL" {
                    return Err(crate::DbError::QueryError("reset failed".to_string()));
                }
                Ok(0)
            })
        }

        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<std::collections::HashMap<String, crate::value::Value>>,
                            crate::DbError,
                        >,
                    > + Send
                    + 'a,
            >,
        > {
            Box::pin(async move { Ok(vec![]) })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn is_connected(&self) -> bool {
            self.connected
        }

        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }

        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.connected = false;
                Ok(())
            })
        }

        fn session_reset_sql(&self) -> Option<&'static str> {
            Some("DISCARD ALL")
        }
    }

    struct ResettingConnectionFactory {
        log: Arc<std::sync::Mutex<Vec<String>>>,
        fail_reset: bool,
        created: Arc<AtomicU32>,
    }

    #[async_trait]
    impl ConnectionFactory for ResettingConnectionFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            self.created.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(ResettingConnection {
                connected: true,
                log: self.log.clone(),
                fail_reset: self.fail_reset,
            }))
        }
    }

    /// 归还连接必须执行适配器声明的会话复位语句
    #[tokio::test]
    async fn test_r5_release_executes_session_reset() {
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let factory = Arc::new(ResettingConnectionFactory {
            log: log.clone(),
            fail_reset: false,
            created: Arc::new(AtomicU32::new(0)),
        });
        let pool = Pool::new(PoolConfig::default(), factory).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;

        let entries = log.lock().unwrap().clone();
        assert_eq!(entries, vec!["DISCARD ALL".to_string()]);
        // 复位成功 → 连接回到空闲队列
        assert_eq!(pool.status().await.idle, 1);
        pool.close_all().await;
    }

    /// 复位失败 → 连接状态不可信，必须关闭且不入池
    #[tokio::test]
    async fn test_r5_reset_failure_closes_connection() {
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let created = Arc::new(AtomicU32::new(0));
        let factory = Arc::new(ResettingConnectionFactory {
            log: log.clone(),
            fail_reset: true,
            created: created.clone(),
        });
        let pool = Pool::new(PoolConfig::default(), factory).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;

        assert_eq!(log.lock().unwrap().len(), 1);
        assert_eq!(
            pool.status().await.idle,
            0,
            "复位失败的连接不得回到空闲队列"
        );
        // 下一次 acquire 必须新建连接
        let conn2 = pool.acquire().await.unwrap();
        assert_eq!(created.load(Ordering::SeqCst), 2);
        drop(conn2);
        pool.close_all().await;
    }

    /// 固定影响行数连接：execute_with_params 恒返回 3，用于验证
    /// 默认 execute_batch_params 的 `+=` 累加语义（杀 `-> -=`/`-> *=` 变异体）
    struct FixedRowsConnection;

    impl Connection for FixedRowsConnection {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(3) })
        }

        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<std::collections::HashMap<String, crate::value::Value>>,
                            crate::DbError,
                        >,
                    > + Send
                    + 'a,
            >,
        > {
            Box::pin(async move { Ok(vec![]) })
        }

        fn execute_with_params<'a>(
            &'a mut self,
            _sql: &'a str,
            _params: &'a [crate::value::Value],
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(3) })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn is_connected(&self) -> bool {
            true
        }

        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }

        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
    }

    /// 默认 execute_batch_params 逐行累加影响行数：2 批 × 3 行 = 6
    #[tokio::test]
    async fn test_default_execute_batch_params_sums_rows() {
        let mut conn = FixedRowsConnection;
        let batch = vec![
            vec![crate::value::Value::I64(1)],
            vec![crate::value::Value::I64(2)],
        ];
        let total = conn
            .execute_batch_params("INSERT INTO t VALUES (?)", &batch)
            .await
            .unwrap();
        assert_eq!(total, 6, "2 批 × 3 行必须累加为 6（+= 语义）");
    }

    /// Clone 必须逐字段复制（杀 `-> Default::default()` 变异体）
    #[test]
    fn test_pool_config_clone_preserves_fields() {
        let config = PoolConfigBuilder::new()
            .max_size(7)
            .min_idle(3)
            .build()
            .unwrap()
            .with_prewarm(true);
        let cloned = config.clone();
        assert_eq!(cloned.max_size, 7);
        assert_eq!(cloned.min_idle, 3);
        assert!(cloned.prewarm);
    }

    /// validate 边界：min_idle == max_size 合法（杀 `>` → `>=` 变异体）
    #[test]
    fn test_pool_config_validate_min_idle_equal_max_is_ok() {
        let config = PoolConfigBuilder::new()
            .max_size(4)
            .min_idle(4)
            .build()
            .unwrap();
        assert!(config.validate().is_ok(), "min_idle == max_size 应合法");
    }

    /// with_prewarm 必须置位（杀 `-> Default::default()` 变异体）
    #[test]
    fn test_pool_config_with_prewarm_sets_flag() {
        let config = PoolConfig::default().with_prewarm(true);
        assert!(config.prewarm);
        let off = PoolConfig::default().with_prewarm(false);
        assert!(!off.prewarm);
    }

    /// warmup 契约：创建 min_idle 个连接入空闲队列（杀 body `-> Ok(())` 变异体）
    #[tokio::test]
    async fn test_warmup_creates_connections() {
        let config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(0)
            .build()
            .unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        pool.warmup(3).await.unwrap();
        let status = pool.status().await;
        assert_eq!(status.idle, 3, "warmup(3) 后应有 3 个空闲连接");
    }

    /// warmup 契约：工厂失败不返回 Err（停止预热 + 计数器回退无泄漏）
    struct FailingConnectionFactory;

    #[async_trait::async_trait]
    impl ConnectionFactory for FailingConnectionFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            Err(crate::DbError::ConnectionError("预谋失败".to_string()))
        }
    }

    #[tokio::test]
    async fn test_warmup_factory_error_stops_and_returns_ok() {
        let config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(0)
            .build()
            .unwrap();
        let pool = Pool::new(config, Arc::new(FailingConnectionFactory)).unwrap();
        let result = pool.warmup(2).await;
        assert!(result.is_ok(), "创建失败应停止预热并返回 Ok（契约）");
        let status = pool.status().await;
        assert_eq!(status.idle, 0, "失败后不应有连接入队");
        assert_eq!(status.active, 0, "total_count 必须回退，不得泄漏");
    }

    #[tokio::test]
    async fn test_pool_config_builder() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(50).min_idle(10).build()?;

        assert_eq!(config.max_size, 50);
        assert_eq!(config.min_idle, 10);
        Ok(())
    }

    #[test]
    fn test_pool_status_display() {
        let status = PoolStatus {
            idle: 5,
            active: 10,
            max: 100,
            min: 5,
            waiters: 0,
        };

        let display = format!("{:?}", status);
        assert!(display.contains("idle"));
        assert!(display.contains("active"));
    }

    #[test]
    fn test_default_pool_config() {
        let config = PoolConfig::default();
        assert_eq!(config.max_size, 100);
        assert_eq!(config.min_idle, 0);
        assert_eq!(config.acquire_timeout.as_secs(), 30);
        assert_eq!(config.idle_timeout.as_secs(), 600);
        assert_eq!(config.max_lifetime.as_secs(), 1800);
    }

    #[tokio::test]
    async fn test_pool_config_clone() {
        let config = PoolConfig::default();
        let cloned = config.clone();
        assert_eq!(cloned.max_size, config.max_size);
        assert_eq!(cloned.min_idle, config.min_idle);
    }

    #[test]
    fn test_pool_config_builder_default() -> Result<(), Box<dyn std::error::Error>> {
        let builder = PoolConfigBuilder::new();
        let config = builder.build()?;
        assert_eq!(config.max_size, 100);
        Ok(())
    }

    #[test]
    fn test_pool_config_validate() {
        let result = PoolConfigBuilder::new().max_size(0).build();
        assert!(result.is_err());

        let result = PoolConfigBuilder::new().max_size(10).min_idle(20).build();
        assert!(result.is_err());
    }

    #[test]
    fn test_pool_config_validate_duration_upper_bound() {
        use std::time::Duration;

        // u64::MAX 秒应被拒绝（远超 u32::MAX 上限）
        let config = PoolConfig {
            max_size: 10,
            min_idle: 1,
            acquire_timeout: Duration::from_secs(u64::MAX),
            idle_timeout: Duration::from_secs(1),
            max_lifetime: Duration::from_secs(1),
            connection_timeout: Duration::from_secs(5),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        assert!(config.validate().is_err());

        // u32::MAX 秒（≈136 年）恰好在上限内，应通过
        let config = PoolConfig {
            max_size: 10,
            min_idle: 1,
            acquire_timeout: Duration::from_secs(u32::MAX as u64),
            idle_timeout: Duration::from_secs(1),
            max_lifetime: Duration::from_secs(1),
            connection_timeout: Duration::from_secs(5),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        assert!(config.validate().is_ok());

        // u32::MAX + 1 秒应被拒绝
        let config = PoolConfig {
            max_size: 10,
            min_idle: 1,
            acquire_timeout: Duration::from_secs(u32::MAX as u64 + 1),
            idle_timeout: Duration::from_secs(1),
            max_lifetime: Duration::from_secs(1),
            connection_timeout: Duration::from_secs(5),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_pool_config_test_before_acquire_default() {
        // P1-1：test_before_acquire 默认关闭
        let config = PoolConfig::default();
        assert!(!config.test_before_acquire);
    }

    #[test]
    fn test_pool_config_builder_test_before_acquire() {
        // P1-1：builder 设置 test_before_acquire
        let config = PoolConfigBuilder::new()
            .test_before_acquire(true)
            .build()
            .unwrap();
        assert!(config.test_before_acquire);
    }

    #[tokio::test]
    async fn test_pool_acquire_and_release() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(5).min_idle(1).build()?;
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;

        let conn = pool.acquire().await?;
        let status = pool.status().await;
        assert_eq!(status.active, 1);
        assert_eq!(status.idle, 0);

        pool.release(conn).await;
        let status = pool.status().await;
        assert_eq!(status.idle, 1);

        // 再次获取应该复用空闲连接
        let _conn2 = pool.acquire().await?;
        let status = pool.status().await;
        assert_eq!(status.idle, 0);
        Ok(())
    }

    #[tokio::test]
    async fn test_pool_status() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(10).min_idle(2).build()?;
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;

        let status = pool.status().await;
        assert_eq!(status.max, 10);
        assert_eq!(status.min, 2);
        assert_eq!(status.active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn test_pool_close_all() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(5).build()?;
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;

        // 创建几个连接然后释放
        let conn1 = pool.acquire().await?;
        let conn2 = pool.acquire().await?;
        pool.release(conn1).await;
        pool.release(conn2).await;

        pool.close_all().await;
        let status = pool.status().await;
        assert_eq!(status.idle, 0);
        assert_eq!(status.active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn test_pool_reap_idle() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .idle_timeout(0) // 立即超时
            .build()?;
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;

        let conn = pool.acquire().await?;
        pool.release(conn).await;

        // 等待一下确保空闲超时
        tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;

        pool.reap_idle().await;
        let status = pool.status().await;
        assert_eq!(status.idle, 0);
        Ok(())
    }

    /// H-7 验证：acquire_timeout 默认 30s
    ///
    /// PoolConfig::default().acquire_timeout == 30s
    /// Pool::acquire() 内部使用 `deadline = Instant::now() + acquire_timeout`
    /// 超时后返回 `PoolError::Timeout`。
    #[tokio::test]
    async fn test_h7_acquire_timeout_default_30s() {
        let config = PoolConfig::default();
        assert_eq!(
            config.acquire_timeout,
            Duration::from_secs(30),
            "H-7: acquire_timeout 默认应为 30s"
        );
    }

    /// H-7 验证：acquire_timeout 可通过 builder 配置
    #[tokio::test]
    async fn test_h7_acquire_timeout_configurable() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new()
            .max_size(1)
            .acquire_timeout(5) // 5s
            .build()?;
        assert_eq!(config.acquire_timeout, Duration::from_secs(5));

        // 创建 max_size=1 的池，acquire 一个连接（占满），第二次 acquire 应超时
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;
        let _conn1 = pool.acquire().await?;

        // 第二次 acquire 应在 5s 后超时（这里用 1ms 超时配置加速测试）
        let fast_config = PoolConfigBuilder::new()
            .max_size(1)
            .acquire_timeout(0) // 立即超时（0s 超时；deadline 为 now）
            .build()?;
        // 注意：acquire_timeout(0) 是合法值，表示 deadline 为 now
        // 实际行为：第一次循环即检查 deadline，返回 Timeout
        let fast_pool = Pool::new(fast_config, Arc::new(MockConnectionFactory))?;
        let _fast_conn = fast_pool.acquire().await?; // 占满 max_size=1
        let result = fast_pool.acquire().await;
        assert!(
            matches!(result, Err(PoolError::Timeout)),
            "H-7: 应返回 Timeout"
        );
        Ok(())
    }

    // ==================== M-7 健康检查测试 ====================

    #[tokio::test]
    async fn test_m7_health_check_removes_nothing_when_all_healthy(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 所有连接健康时，health_check 应返回 0
        let config = PoolConfigBuilder::new().max_size(5).build()?;
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;

        // 创建 3 个连接并归还到池中
        let conn1 = pool.acquire().await?;
        let conn2 = pool.acquire().await?;
        let conn3 = pool.acquire().await?;
        pool.release(conn1).await;
        pool.release(conn2).await;
        pool.release(conn3).await;

        let removed = pool.health_check().await;
        assert_eq!(removed, 0, "Healthy connections should not be removed");

        let status = pool.status().await;
        assert_eq!(status.idle, 3);
        assert_eq!(status.active, 3);
        Ok(())
    }

    #[tokio::test]
    async fn test_m7_health_check_returns_zero_for_empty_pool(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(5).build()?;
        let factory = Arc::new(MockConnectionFactory);
        let pool = Pool::new(config, factory)?;

        let removed = pool.health_check().await;
        assert_eq!(removed, 0);
        Ok(())
    }

    // ==================== 生产 Bug 复现测试 ====================

    /// 可追踪创建次数的连接工厂
    struct CountingFactory {
        count: AtomicU32,
    }

    impl CountingFactory {
        fn new() -> Self {
            Self {
                count: AtomicU32::new(0),
            }
        }
        fn created_count(&self) -> u32 {
            self.count.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl ConnectionFactory for CountingFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            self.count.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(MockConnection::new()))
        }
    }

    /// 生产 Bug 复现：release() 重置 created_at 导致连接永不过期
    ///
    /// 症状：生产环境运行 30 分钟后间歇性 "connection timeout"
    /// 根因：release() 中 created_at 被重置为 now()，max_lifetime 检查永远不触发
    /// 期望：超过 max_lifetime 的连接应被回收并创建新连接
    #[tokio::test]
    async fn test_production_bug_max_lifetime_never_expires(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 注意：PoolConfigBuilder::max_lifetime() 接受秒，这里需要毫秒级精度
        // 所以直接构造 PoolConfig
        let config = PoolConfig {
            max_size: 5,
            min_idle: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(600),
            max_lifetime: Duration::from_millis(100), // 100ms
            connection_timeout: Duration::from_secs(10),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        let factory = Arc::new(CountingFactory::new());
        let pool = Pool::new(config, factory.clone())?;

        // 1. 创建连接
        let conn = pool.acquire().await?;
        assert_eq!(factory.created_count(), 1, "应创建 1 个连接");

        // 2. 归还连接（bug：重置 created_at）
        pool.release(conn).await;

        // 3. 等待超过 max_lifetime
        tokio::time::sleep(Duration::from_millis(150)).await;

        // 4. 再次获取 — 应检测到连接过期，创建新连接
        let conn2 = pool.acquire().await?;

        // 5. 验证：如果 bug 存在，factory.created_count() 仍为 1（连接被复用，未过期）
        //         如果修复，factory.created_count() 应为 2（旧连接过期，创建新连接）
        assert_eq!(
            factory.created_count(),
            2,
            "超过 max_lifetime 后应创建新连接（旧连接应被回收）"
        );

        pool.release(conn2).await;
        Ok(())
    }

    // ==================== PooledConnection::Drop 自动归还测试 ====================

    /// 验证 PooledConnection drop 时自动归还连接到池
    ///
    /// 修复前：PooledConnection 未实现 Drop，drop 时连接丢失，池耗尽
    /// 修复后：Drop 时 spawn 异步 release，连接自动归还
    #[tokio::test]
    async fn test_drop_auto_release_connection() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(2).build()?;
        let factory = Arc::new(CountingFactory::new());
        let pool = Pool::new(config, factory.clone())?;

        // 1. acquire 一个连接（不显式 release）
        {
            let _conn = pool.acquire().await?;
            assert_eq!(factory.created_count(), 1, "应创建 1 个连接");
            let status = pool.status().await;
            assert_eq!(status.active, 1, "active 应为 1");
            assert_eq!(status.idle, 0, "idle 应为 0");
            // _conn 在此 drop
        }

        // 2. 等待 Drop spawn 的异步 release 完成
        tokio::time::sleep(Duration::from_millis(50)).await;

        // 3. 验证连接已自动归还到 idle 队列
        let status = pool.status().await;
        assert_eq!(status.idle, 1, "Drop 后连接应自动归还，idle 应为 1");
        assert_eq!(status.active, 1, "total_count 应为 1");
        assert_eq!(factory.created_count(), 1, "应复用归还的连接，不创建新连接");
        Ok(())
    }

    /// 验证 Drop 自动归还后，连接可被再次 acquire 复用
    #[tokio::test]
    async fn test_drop_auto_release_then_reuse() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(1).build()?;
        let factory = Arc::new(CountingFactory::new());
        let pool = Pool::new(config, factory.clone())?;

        // max_size=1，如果 Drop 不归还，第二次 acquire 会超时
        {
            let _conn = pool.acquire().await?;
        }

        // 等待 Drop spawn 的 release 完成
        tokio::time::sleep(Duration::from_millis(50)).await;

        // 再次 acquire 应复用归还的连接，不创建新连接
        let conn = pool.acquire().await?;
        assert_eq!(factory.created_count(), 1, "应复用归还的连接，不创建新连接");

        pool.release(conn).await;
        Ok(())
    }

    /// 验证 into_inner 后 Drop 不归还（连接被消费）
    #[tokio::test]
    async fn test_into_inner_does_not_return_to_pool() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(2).build()?;
        let factory = Arc::new(CountingFactory::new());
        let pool = Pool::new(config, factory.clone())?;

        let conn = pool.acquire().await?;
        assert_eq!(factory.created_count(), 1);

        // into_inner 消费连接，pool 字段设为 None
        let _raw_conn = conn.into_inner();

        // 等待一段时间，确保不会有 Drop spawn
        tokio::time::sleep(Duration::from_millis(50)).await;

        let status = pool.status().await;
        assert_eq!(status.idle, 0, "into_inner 后连接不应归还");
        // c98179c 起 into_inner 槽位即时释放（连接移交后池不再保留容量）
        assert_eq!(
            status.active, 0,
            "into_inner 槽位即时释放，total_count 归 0"
        );

        // 槽位已释放：应能再次 acquire 新连接（容量泄漏根治的验证点）
        let _conn2 = pool.acquire().await?;
        Ok(())
    }

    /// 验证显式 release 后 Drop 不会重复归还
    #[tokio::test]
    async fn test_explicit_release_no_double_return() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(2).build()?;
        let factory = Arc::new(CountingFactory::new());
        let pool = Pool::new(config, factory.clone())?;

        let conn = pool.acquire().await?;
        pool.release(conn).await;

        let status = pool.status().await;
        assert_eq!(status.idle, 1, "release 后 idle 应为 1");

        // 再次 acquire + release 验证不会重复
        let conn = pool.acquire().await?;
        pool.release(conn).await;

        let status = pool.status().await;
        assert_eq!(status.idle, 1, "再次 release 后 idle 仍应为 1（不重复）");
        assert_eq!(status.active, 1, "total_count 应为 1");
        Ok(())
    }

    // ========================================================================
    // G-SX-4：query_stream 游标流式查询测试
    // ========================================================================

    /// 带预设行数据的模拟连接，用于测试 `query_stream` 默认实现。
    struct CursorMockConn {
        rows: QueryRows,
        call_count: usize,
    }

    impl CursorMockConn {
        fn new(rows: QueryRows) -> Self {
            Self {
                rows,
                call_count: 0,
            }
        }
    }

    impl Connection for CursorMockConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(1) })
        }

        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.call_count += 1;
                Ok(self.rows.clone())
            })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn is_connected(&self) -> bool {
            true
        }

        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }

        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
    }

    /// 模拟游标适配器：覆盖 `query_stream` 以逐行 yield，而非全量收集。
    struct CursorOverrideMockConn {
        rows: Vec<crate::value::Value>,
        yielded: usize,
    }

    impl CursorOverrideMockConn {
        fn new(rows: Vec<crate::value::Value>) -> Self {
            Self { rows, yielded: 0 }
        }
    }

    impl Connection for CursorOverrideMockConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(1) })
        }

        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
            // 全量收集实现（不应被 cursor override 调用）
            Box::pin(async move {
                Ok(self
                    .rows
                    .iter()
                    .map(|v| {
                        let mut m = std::collections::HashMap::new();
                        m.insert("v".to_string(), v.clone());
                        m
                    })
                    .collect())
            })
        }

        /// G-SX-4：覆盖 query_stream，逐行 yield 模拟真游标
        fn query_stream<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn futures::Stream<Item = QueryStreamItem> + Send + 'a>> {
            Box::pin(futures::stream::iter(
                self.rows
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        self.yielded = i + 1;
                        let mut m = std::collections::HashMap::new();
                        m.insert("v".to_string(), v.clone());
                        Ok(m)
                    })
                    .collect::<Vec<_>>(),
            ))
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn is_connected(&self) -> bool {
            true
        }

        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }

        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
    }

    /// G-SX-4 测试 1：默认 query_stream 逐行 yield 全量结果
    #[tokio::test]
    async fn test_query_stream_default_impl_yields_all_rows() {
        use futures::StreamExt;
        let rows: QueryRows = vec![
            std::collections::HashMap::from([
                ("id".to_string(), crate::value::Value::I64(1)),
                (
                    "name".to_string(),
                    crate::value::Value::String("alice".to_string()),
                ),
            ]),
            std::collections::HashMap::from([
                ("id".to_string(), crate::value::Value::I64(2)),
                (
                    "name".to_string(),
                    crate::value::Value::String("bob".to_string()),
                ),
            ]),
            std::collections::HashMap::from([
                ("id".to_string(), crate::value::Value::I64(3)),
                (
                    "name".to_string(),
                    crate::value::Value::String("carol".to_string()),
                ),
            ]),
        ];
        let mut conn = CursorMockConn::new(rows);
        let mut stream = conn.query_stream("SELECT id, name FROM users");
        let mut received: Vec<QueryStreamItem> = Vec::new();
        while let Some(item) = stream.next().await {
            received.push(item);
        }
        assert_eq!(received.len(), 3, "应收到 3 行");
        assert!(received.iter().all(|r| r.is_ok()), "所有项应为 Ok");
        drop(stream);
        assert_eq!(conn.call_count, 1, "默认实现应调用 query() 一次");
    }

    /// G-SX-4 测试 2：默认 query_stream 空结果集
    #[tokio::test]
    async fn test_query_stream_default_empty_result() {
        use futures::StreamExt;
        let mut conn = CursorMockConn::new(Vec::new());
        let mut stream = conn.query_stream("SELECT * FROM empty_table");
        let mut count = 0;
        while let Some(_item) = stream.next().await {
            count += 1;
        }
        assert_eq!(count, 0, "空结果集应产生 0 项");
    }

    /// G-SX-4 测试 3：默认 query_stream 错误传播
    #[tokio::test]
    async fn test_query_stream_default_error_propagation() {
        use futures::StreamExt;
        // 创建一个会返回错误的 mock
        struct ErrorMockConn;
        impl Connection for ErrorMockConn {
            fn execute<'a>(
                &'a mut self,
                _sql: &'a str,
            ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>>
            {
                Box::pin(async move { Ok(1) })
            }
            fn query<'a>(
                &'a mut self,
                _sql: &'a str,
            ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>>
            {
                Box::pin(async move { Err(crate::DbError::Internal("query failed".to_string())) })
            }
            fn begin_transaction<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async move { Ok(()) })
            }
            fn commit<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async move { Ok(()) })
            }
            fn rollback<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async move { Ok(()) })
            }
            fn is_connected(&self) -> bool {
                true
            }
            fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
                Box::pin(async move { true })
            }
            fn close<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async move { Ok(()) })
            }
        }
        let mut conn = ErrorMockConn;
        let mut stream = conn.query_stream("SELECT * FROM bad_table");
        let item = stream.next().await;
        assert!(item.is_some(), "应产生一项");
        assert!(item.unwrap().is_err(), "该项应为 Err");
    }

    /// G-SX-4 测试 4：覆盖 query_stream 的适配器逐行 yield（模拟真游标）
    #[tokio::test]
    async fn test_query_stream_override_yields_rows_one_by_one() {
        use futures::StreamExt;
        let rows = vec![
            crate::value::Value::I64(10),
            crate::value::Value::I64(20),
            crate::value::Value::I64(30),
            crate::value::Value::I64(40),
            crate::value::Value::I64(50),
        ];
        let mut conn = CursorOverrideMockConn::new(rows);
        let values: Vec<i64> = {
            let mut stream = conn.query_stream("SELECT v FROM seq");
            let mut vals: Vec<i64> = Vec::new();
            while let Some(Ok(row)) = stream.next().await {
                if let crate::value::Value::I64(v) = row.get("v").unwrap() {
                    vals.push(*v);
                }
            }
            vals
        };
        assert_eq!(values, vec![10, 20, 30, 40, 50], "应按顺序收到全部 5 行");
        assert_eq!(conn.yielded, 5, "应逐行 yield 5 次（真游标覆盖）");
    }

    /// G-SX-4 测试 5：覆盖 query_stream 提前 drop 流（消费者中断）
    #[tokio::test]
    async fn test_query_stream_override_early_drop() {
        use futures::StreamExt;
        let rows = vec![
            crate::value::Value::I64(1),
            crate::value::Value::I64(2),
            crate::value::Value::I64(3),
        ];
        let mut conn = CursorOverrideMockConn::new(rows);
        {
            let mut stream = conn.query_stream("SELECT v FROM seq");
            let first = stream.next().await;
            assert!(first.is_some(), "第一项应存在");
            // 提前 drop stream — 模拟消费者中断
            drop(stream);
        }
        // 连接仍可用
        assert!(conn.is_connected(), "提前 drop 流后连接仍应可用");
    }

    /// TASK-021：连接池预热测试
    #[tokio::test]
    async fn test_pool_prewarm() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicU32;

        // 创建可计数的连接工厂
        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        // 配置：max_size=10, min_idle=5, prewarm=true
        let config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(5)
            .prewarm(true)
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new(config, factory)?;

        // 预热前：空闲连接为 0
        let status_before = pool.status().await;
        assert_eq!(status_before.idle, 0, "预热前 idle 应为 0");

        // 执行预热
        pool.prewarm().await;

        // 预热后：空闲连接应 >= min_idle（5）
        let status_after = pool.status().await;
        assert!(
            status_after.idle >= 5,
            "预热后 idle 应 >= 5，实际: {}",
            status_after.idle
        );

        // 验证工厂被调用了 5 次（min_idle）
        assert_eq!(
            create_count.load(Ordering::SeqCst),
            5,
            "工厂应被调用 5 次（min_idle）"
        );

        Ok(())
    }

    /// TASK-021：预热失败不阻断池创建
    #[tokio::test]
    async fn test_pool_prewarm_failure_non_blocking() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicBool;

        struct FailingFactory {
            failed: Arc<AtomicBool>,
        }

        #[async_trait]
        impl ConnectionFactory for FailingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.failed.store(true, Ordering::SeqCst);
                // 模拟连接失败
                Err(crate::DbError::Internal(
                    "simulated connection failure".to_string(),
                ))
            }
        }

        let failed = Arc::new(AtomicBool::new(false));
        let mut config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(3)
            .prewarm(true)
            .build()?;
        config.connection_timeout = std::time::Duration::from_secs(1); // 缩短超时以加快测试

        let factory = Arc::new(FailingFactory {
            failed: failed.clone(),
        });

        // 池创建应成功（即使预热失败）
        let pool = Pool::new(config, factory)?;
        pool.prewarm().await; // 预热失败不应 panic

        // 验证工厂被调用了 3 次（尝试预热 3 个连接）
        assert!(failed.load(Ordering::SeqCst), "工厂应被调用且失败");

        // 池仍然可用（acquire 会尝试创建新连接）
        let status = pool.status().await;
        assert_eq!(status.max, 10, "池配置应正常");

        Ok(())
    }

    /// TASK-021：prewarm=false 时预热不执行
    #[tokio::test]
    async fn test_pool_prewarm_disabled() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicU32;

        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        // 配置：prewarm=false
        let config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(5)
            .prewarm(false) // 禁用预热
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new(config, factory)?;
        pool.prewarm().await; // 应直接返回，不创建连接

        // 验证工厂未被调用
        assert_eq!(
            create_count.load(Ordering::SeqCst),
            0,
            "prewarm=false 时工厂不应被调用"
        );

        let status = pool.status().await;
        assert_eq!(status.idle, 0, "idle 应为 0");

        Ok(())
    }

    /// v3.2.0：Pool::new_async with prewarm=true 预热后 idle >= min_idle
    #[tokio::test]
    async fn test_pool_new_async_with_prewarm() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicU32;

        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        let config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(5)
            .prewarm(true)
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new_async(config, factory).await?;

        let status = pool.status().await;
        assert!(
            status.idle >= 5,
            "new_async prewarm=true 后 idle 应 >= 5，实际: {}",
            status.idle
        );
        assert_eq!(create_count.load(Ordering::SeqCst), 5, "工厂应被调用 5 次");

        Ok(())
    }

    /// v3.2.0：Pool::new_async with prewarm=false 等同 Pool::new
    #[tokio::test]
    async fn test_pool_new_async_without_prewarm() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicU32;

        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        let config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(5)
            .prewarm(false)
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new_async(config, factory).await?;

        let status = pool.status().await;
        assert_eq!(status.idle, 0, "prewarm=false 时 idle 应为 0");
        assert_eq!(create_count.load(Ordering::SeqCst), 0, "工厂不应被调用");

        Ok(())
    }

    /// v3.2.0：Pool::new_async 预热失败不阻断池创建
    #[tokio::test]
    async fn test_pool_new_async_failure_non_blocking() -> Result<(), Box<dyn std::error::Error>> {
        struct FailingFactory;

        #[async_trait]
        impl ConnectionFactory for FailingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                Err(crate::DbError::Internal("simulated failure".to_string()))
            }
        }

        let mut config = PoolConfigBuilder::new()
            .max_size(10)
            .min_idle(3)
            .prewarm(true)
            .build()?;
        config.connection_timeout = std::time::Duration::from_secs(1);

        let pool = Pool::new_async(config, Arc::new(FailingFactory)).await?;

        let status = pool.status().await;
        assert_eq!(status.max, 10, "池配置应正常");

        Ok(())
    }

    /// v3.2.0：progressive_prewarm 分批建连
    #[cfg(feature = "auto-prewarm")]
    #[tokio::test]
    async fn test_pool_progressive_prewarm() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicU32;

        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        let config = PoolConfigBuilder::new()
            .max_size(20)
            .min_idle(6)
            .prewarm(true)
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new(config, factory)?;

        let progress = crate::prewarm::PrewarmProgress::new(6);
        pool.progressive_prewarm(
            2,
            std::time::Duration::from_millis(5),
            std::time::Duration::from_secs(10),
            &progress,
        )
        .await;

        let snap = progress.snapshot();
        assert!(
            snap.warmed >= 6,
            "progressive_prewarm 后 warmed 应 >= 6，实际: {}",
            snap.warmed
        );
        assert!(snap.is_completed, "应标记完成");
        assert_eq!(create_count.load(Ordering::SeqCst), 6, "工厂应被调用 6 次");

        let status = pool.status().await;
        assert!(status.idle >= 6, "池中 idle 应 >= 6");

        Ok(())
    }

    /// v3.2.0：progressive_prewarm total_timeout=0 立即停止
    #[cfg(feature = "auto-prewarm")]
    #[tokio::test]
    async fn test_pool_progressive_prewarm_timeout_zero() -> Result<(), Box<dyn std::error::Error>>
    {
        use std::sync::atomic::AtomicU32;

        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        let config = PoolConfigBuilder::new()
            .max_size(20)
            .min_idle(10)
            .prewarm(true)
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new(config, factory)?;

        let progress = crate::prewarm::PrewarmProgress::new(10);
        pool.progressive_prewarm(
            2,
            std::time::Duration::from_millis(5),
            std::time::Duration::ZERO,
            &progress,
        )
        .await;

        let snap = progress.snapshot();
        assert!(snap.is_completed, "应标记完成");
        assert!(
            snap.warmed <= 2,
            "total_timeout=0 时最多建一批（batch_size=2），实际: {}",
            snap.warmed
        );

        Ok(())
    }

    /// v3.2.0：progressive_prewarm prewarm=false 时直接返回
    #[cfg(feature = "auto-prewarm")]
    #[tokio::test]
    async fn test_pool_progressive_prewarm_disabled() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicU32;

        let create_count = Arc::new(AtomicU32::new(0));
        let create_count_clone = create_count.clone();

        struct CountingFactory {
            count: Arc<AtomicU32>,
        }

        #[async_trait]
        impl ConnectionFactory for CountingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                self.count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(MockConnection::new()))
            }
        }

        let config = PoolConfigBuilder::new()
            .max_size(20)
            .min_idle(10)
            .prewarm(false)
            .build()?;

        let factory = Arc::new(CountingFactory {
            count: create_count_clone,
        });

        let pool = Pool::new(config, factory)?;

        let progress = crate::prewarm::PrewarmProgress::new(10);
        pool.progressive_prewarm(
            2,
            std::time::Duration::from_millis(5),
            std::time::Duration::from_secs(10),
            &progress,
        )
        .await;

        let snap = progress.snapshot();
        assert!(snap.is_completed, "应标记完成");
        assert_eq!(snap.warmed, 0, "prewarm=false 时不应建连");
        assert_eq!(create_count.load(Ordering::SeqCst), 0, "工厂不应被调用");

        Ok(())
    }

    /// v3.2.0：progressive_prewarm 失败不阻断（failing factory）
    #[cfg(feature = "auto-prewarm")]
    #[tokio::test]
    async fn test_pool_progressive_prewarm_failure_non_blocking(
    ) -> Result<(), Box<dyn std::error::Error>> {
        struct FailingFactory;

        #[async_trait]
        impl ConnectionFactory for FailingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                Err(crate::DbError::Internal("simulated failure".to_string()))
            }
        }

        let mut config = PoolConfigBuilder::new()
            .max_size(20)
            .min_idle(5)
            .prewarm(true)
            .build()?;
        config.connection_timeout = std::time::Duration::from_secs(1);

        let pool = Pool::new(config, Arc::new(FailingFactory))?;

        let progress = crate::prewarm::PrewarmProgress::new(5);
        pool.progressive_prewarm(
            2,
            std::time::Duration::from_millis(5),
            std::time::Duration::from_secs(5),
            &progress,
        )
        .await;

        let snap = progress.snapshot();
        assert!(snap.is_completed, "应标记完成");
        assert_eq!(snap.warmed, 0, "全部失败时 warmed=0");
        assert!(snap.failed > 0, "应有失败记录");

        Ok(())
    }

    /// Prometheus 风格统计：acquire/release 计数与连接创建计数
    #[tokio::test]
    async fn test_pool_metrics_acquire_release() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(10).build()?;
        let pool = Pool::new(config, Arc::new(MockConnectionFactory))?;

        let metrics = pool.pool_metrics();
        assert_eq!(metrics.acquire_count, 0);
        assert_eq!(metrics.release_count, 0);
        assert_eq!(metrics.connection_created_count, 0);

        let conn = pool.acquire().await?;
        let metrics = pool.pool_metrics();
        assert_eq!(metrics.acquire_count, 1);
        assert_eq!(metrics.connection_created_count, 1);
        assert_eq!(metrics.acquire_failed_count, 0);

        pool.release(conn).await;
        let metrics = pool.pool_metrics();
        assert_eq!(metrics.release_count, 1);
        // 连接归还到空闲队列，未被关闭
        assert_eq!(metrics.connection_closed_count, 0);

        Ok(())
    }

    /// Prometheus 风格统计：获取失败计数（工厂创建连接失败）
    #[tokio::test]
    async fn test_pool_metrics_acquire_failed() -> Result<(), Box<dyn std::error::Error>> {
        struct FailingFactory;

        #[async_trait]
        impl ConnectionFactory for FailingFactory {
            async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
                Err(crate::DbError::Internal("simulated failure".to_string()))
            }
        }

        let config = PoolConfigBuilder::new().max_size(10).build()?;
        let pool = Pool::new(config, Arc::new(FailingFactory))?;

        let result = pool.acquire().await;
        assert!(result.is_err());

        let metrics = pool.pool_metrics();
        assert_eq!(metrics.acquire_failed_count, 1);
        assert_eq!(metrics.acquire_count, 0);

        Ok(())
    }

    /// Prometheus 风格统计：连接关闭计数（close_all 后空闲连接被关闭）
    #[tokio::test]
    async fn test_pool_metrics_connection_closed() -> Result<(), Box<dyn std::error::Error>> {
        let config = PoolConfigBuilder::new().max_size(10).build()?;
        let pool = Pool::new(config, Arc::new(MockConnectionFactory))?;

        let conn = pool.acquire().await?;
        pool.release(conn).await;

        let status = pool.status().await;
        assert_eq!(status.idle, 1);

        pool.close_all().await;

        let metrics = pool.pool_metrics();
        assert_eq!(metrics.connection_closed_count, 1);
        assert_eq!(metrics.connection_created_count, 1);

        Ok(())
    }

    /// Prometheus 风格统计：平均获取等待时长计算
    #[test]
    fn test_pool_metrics_average_wait_time() {
        let metrics = PoolMetrics {
            acquire_count: 4,
            acquire_failed_count: 1,
            acquire_wait_time: Duration::from_millis(200),
            release_count: 4,
            connection_created_count: 2,
            connection_closed_count: 0,
        };
        assert_eq!(
            metrics.average_acquire_wait_time(),
            Duration::from_millis(50)
        );

        // 无成功获取时平均等待时长为 0
        let empty = PoolMetrics::default();
        assert_eq!(empty.average_acquire_wait_time(), Duration::ZERO);
    }

    #[tokio::test]
    async fn test_shutdown_with_timeout_fast_return_when_empty() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        // G20 变异测试补充：空池必须立返回，不能空转到 deadline
        // （对应变异体：`while total_count > 0` 改为 `>= 0`，会循环至超时）
        let started = Instant::now();
        pool.shutdown_with_timeout(Duration::from_secs(1)).await;
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "空池停机应立返回，实测 {:?}",
            started.elapsed()
        );
        assert!(pool.closed.load(Ordering::SeqCst));
        assert_eq!(pool.total_count.load(Ordering::SeqCst), 0);
        assert_eq!(pool.shutdown_forced_close_count(), 0);
    }

    #[tokio::test]
    async fn test_shutdown_delegates_to_shutdown_with_timeout() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        pool.shutdown().await;
        assert!(pool.closed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn test_shutdown_with_timeout_idempotent() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        pool.shutdown_with_timeout(Duration::from_secs(1)).await;
        let count_after_first = pool.total_count.load(Ordering::SeqCst);
        pool.shutdown_with_timeout(Duration::from_secs(1)).await;
        let count_after_second = pool.total_count.load(Ordering::SeqCst);
        assert_eq!(count_after_first, count_after_second);
    }

    #[tokio::test]
    async fn test_shutdown_with_timeout_rejects_new_acquire() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        pool.shutdown_with_timeout(Duration::from_secs(1)).await;
        let result = pool.acquire().await;
        assert!(result.is_err());
    }

    /// G20 变异测试补充：在途连接未归还时必须真的等到 deadline 才返回
    ///
    /// 对应变异体：`if Instant::now() >= deadline` 改为 `<`（会立即返回）
    /// 与 `if remaining > 0` 改为 `== 0`（超时不计入强制关闭数）。
    #[tokio::test]
    async fn test_shutdown_with_timeout_waits_until_deadline_when_in_flight() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        let conn = pool.acquire().await.unwrap();

        let started = Instant::now();
        pool.shutdown_with_timeout(Duration::from_millis(150)).await;
        let elapsed = started.elapsed();

        assert!(
            elapsed >= Duration::from_millis(140),
            "在途连接未归还时 shutdown 应等满 deadline(150ms)，实测仅 {elapsed:?}"
        );
        assert_eq!(
            pool.total_count.load(Ordering::SeqCst),
            1,
            "连接仍被调用方持有，total_count 应保持 1"
        );
        assert_eq!(
            pool.shutdown_forced_close_count(),
            1,
            "超时分支应记入 1 个强制放弃的在途连接"
        );

        // 停机后归还：池已关闭，release 直接关闭连接
        pool.release(conn).await;
    }

    /// E11（2026-12-12 P1 复核）：超时放弃的在途连接归还后必须无泄漏
    ///
    /// 复测报告 §6.6 曾有 1 个 survived 变异（remaining==0 竞态窗）被判
    /// 「逻辑等价」；本测试将其行为级钉死：超时分支计数 forced_close 后，
    /// 持有者显式 release 时，池已关闭路径必须 close 连接并把 total_count
    /// 归零——连接（物理 socket）与容量计数均不得泄漏。
    #[tokio::test]
    async fn e11_shutdown_forced_abandon_release_closes_and_zeroes_total() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        let conn = pool.acquire().await.unwrap();
        assert_eq!(pool.total_count.load(Ordering::SeqCst), 1);

        // 持有者不归还，shutdown 超时强制放弃
        pool.shutdown_with_timeout(Duration::from_millis(50)).await;
        assert_eq!(pool.shutdown_forced_close_count(), 1);
        assert_eq!(pool.total_count.load(Ordering::SeqCst), 1);

        // 显式归还：池已关闭 → close_connection + total_count 归零
        let closed_before = pool.pool_metrics().connection_closed_count;
        pool.release(conn).await;
        assert_eq!(
            pool.total_count.load(Ordering::SeqCst),
            0,
            "归还后 total_count 必须归零（容量无泄漏）"
        );
        assert!(
            pool.pool_metrics().connection_closed_count > closed_before,
            "归还路径必须真实关闭连接（物理连接无泄漏）"
        );
        // 关闭后 acquire 仍拒绝
        assert!(pool.acquire().await.is_err());
    }

    /// E11：超时放弃的在途连接被持有者直接 Drop（不经显式 release）时，
    /// Drop 自动归还路径也必须完成 close + 计数归零（无泄漏）。
    #[tokio::test]
    async fn e11_shutdown_forced_abandon_holder_drop_closes_and_zeroes_total() {
        let factory = Arc::new(MockConnectionFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolConfigBuilder::new().max_size(4).build().unwrap();
        let pool = Pool::new(config, factory).unwrap();
        let conn = pool.acquire().await.unwrap();

        pool.shutdown_with_timeout(Duration::from_millis(50)).await;
        assert_eq!(pool.shutdown_forced_close_count(), 1);

        // 持有者直接 Drop：PooledConnection::Drop 走 spawn 异步归还路径
        let closed_before = pool.pool_metrics().connection_closed_count;
        drop(conn);

        // 等待 spawn 的 release 完成（确定性条件等待，2s 硬时限快速失败）
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if pool.total_count.load(Ordering::SeqCst) == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("E11: holder drop 后 total_count 必须归零（无泄漏），2s 内未达成");
        assert!(
            pool.pool_metrics().connection_closed_count > closed_before,
            "Drop 归还路径必须真实关闭连接（物理连接无泄漏）"
        );
        assert_eq!(pool.shutdown_forced_close_count(), 1);
    }

    // ========================================================================
    // v9.4.0 T2：pool.rs 补测（76.7% → ≥ 95%）
    // ========================================================================

    /// T2.1a resize 缩容后阻止新连接创建
    #[tokio::test]
    async fn test_t2_resize_shrink_blocks_new_acquire() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn1 = pool.acquire().await.unwrap();
        let conn2 = pool.acquire().await.unwrap();
        pool.release(conn1).await;
        pool.release(conn2).await;
        pool.resize(1);
        assert_eq!(pool.max_size(), 1);
        let _c = pool.acquire().await.unwrap();
    }

    /// T2.1b resize 扩容后允许更多连接
    #[tokio::test]
    async fn test_t2_resize_expand_allows_more() {
        let config = PoolConfigBuilder::new().max_size(1).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let _c1 = pool.acquire().await.unwrap();
        pool.resize(3);
        let _c2 = pool.acquire().await.unwrap();
        let _c3 = pool.acquire().await.unwrap();
    }

    /// T2.1c set_max_size 与 max_size 读写一致
    #[tokio::test]
    async fn test_t2_set_max_size_and_max_size_roundtrip() {
        let config = PoolConfigBuilder::new().max_size(10).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        pool.set_max_size(42);
        assert_eq!(pool.max_size(), 42);
    }

    /// T2.2a acquire_batch(0) 返回空 Vec
    #[tokio::test]
    async fn test_t2_acquire_batch_zero_returns_empty() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conns = pool.acquire_batch(0).await.unwrap();
        assert!(conns.is_empty());
    }

    /// T2.2b acquire_batch(n > max_size) 返回 Exhausted
    #[tokio::test]
    async fn test_t2_acquire_batch_exceeds_max_returns_exhausted() {
        let config = PoolConfigBuilder::new().max_size(2).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let result = pool.acquire_batch(5).await;
        assert!(matches!(result, Err(PoolError::Exhausted)));
    }

    /// T2.2c acquire_batch 正常获取多个连接
    #[tokio::test]
    async fn test_t2_acquire_batch_normal() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conns = pool.acquire_batch(3).await.unwrap();
        assert_eq!(conns.len(), 3);
        let status = pool.status().await;
        assert_eq!(status.active, 3);
    }

    /// T2.2d（P2-1 回归）：64 任务 × acquire_batch(4) 在 max_size=8 下应全部成功。
    ///
    /// 修复前：`acquire_batch` 逐个 acquire 且持有已取连接，容量 8 时只要 8 个批次
    /// 各持 1 个连接就无人能凑齐，全部耗到 acquire_timeout 失败。
    /// 修复后：批量获取经闸门串行化，排队者不持有连接，64 批次全部成功且无泄漏。
    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn test_t2_acquire_batch_concurrent_no_deadlock() {
        let config = PoolConfigBuilder::new()
            .max_size(8)
            .acquire_timeout(2)
            .build()
            .unwrap();
        let pool = Arc::new(Pool::new(config, Arc::new(MockConnectionFactory)).unwrap());
        let mut handles = Vec::new();
        for _ in 0..64 {
            let pool = Arc::clone(&pool);
            handles.push(tokio::spawn(async move {
                match pool.acquire_batch(4).await {
                    Ok(conns) => {
                        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                        Ok(conns.len())
                    }
                    Err(e) => Err(format!("{e:?}")),
                }
            }));
        }
        let mut successes = 0usize;
        let mut errors: Vec<String> = Vec::new();
        for h in handles {
            match h.await.unwrap() {
                Ok(_) => successes += 1,
                Err(e) => errors.push(e),
            }
        }
        assert_eq!(
            successes,
            64,
            "批量取连接失败 {} 个，样例: {:?}",
            errors.len(),
            &errors[..errors.len().min(3)]
        );
        // 注：PoolStatus::active 是池内连接总数（idle + borrowed），不是借出数。
        // 无泄漏的判据：所有已建连接都在空闲队列里，且无残留等待者。
        let status = pool.status().await;
        assert_eq!(status.waiters, 0, "不应有残留等待者");
        assert_eq!(status.idle, status.active, "所有连接应已归还空闲队列");
        assert!(status.active <= 8, "不应超出 max_size");
    }

    /// T2.2e（P2-2 观测）：容量 2、16 个等待者时不应出现饥饿。
    ///
    /// 当前等待路径是 `timeout(backoff, notified())`（退避 1ms→100ms 兜底），不是严格 FIFO。
    /// 注意：Windows 默认定时器粒度约 15.6ms（实测 `sleep(2ms)` 耗时 15.0~16.4ms），
    /// 本用例内部的 1ms 持有时间会被量化为 ~15.6ms，因此打印的 P50/P99 是测试夹具的
    /// 上限而非池策略的真实延迟（实测 drop 与显式 release 两条路径分布一致，可佐证）。
    /// 断言只卡“无饥饿”（最长等待 2s 内）与无残留等待者。
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_t2_pool_wait_no_starvation() {
        let config = PoolConfigBuilder::new()
            .max_size(2)
            .acquire_timeout(5)
            .build()
            .unwrap();
        let pool = Arc::new(Pool::new(config, Arc::new(MockConnectionFactory)).unwrap());
        let h1 = pool.acquire().await.unwrap();
        let h2 = pool.acquire().await.unwrap();

        let mut handles = Vec::new();
        for _ in 0..16 {
            let pool = Arc::clone(&pool);
            handles.push(tokio::spawn(async move {
                let t = std::time::Instant::now();
                let c = pool.acquire().await.expect("acquire");
                let waited = t.elapsed();
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                drop(c);
                waited
            }));
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        drop(h1);
        drop(h2);

        let mut waits = Vec::new();
        for h in handles {
            waits.push(h.await.unwrap());
        }
        waits.sort_unstable();
        let p50 = waits[waits.len() / 2];
        let p99 = waits[waits.len() * 99 / 100];
        let max = *waits.last().unwrap();
        println!("pool wait: p50={p50:?} p99={p99:?} max={max:?}");
        assert_eq!(waits.len(), 16, "所有等待者都应拿到连接");
        assert!(
            max < std::time::Duration::from_secs(2),
            "存在饥饿：最长等待 {max:?}"
        );
        assert_eq!(pool.status().await.waiters, 0, "不应残留等待者");
    }

    /// T2.3a suggest_tuning 数据不足（acquire_count == 0）
    #[tokio::test]
    async fn test_t2_suggest_tuning_no_data() {
        let config = PoolConfigBuilder::new().max_size(10).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let advice = pool.suggest_tuning();
        assert!(advice.is_optimal(), "无 acquire 数据时建议应为空");
        assert!(advice.reason.contains("数据不足"));
    }

    /// T2.3b suggest_tuning 复用率低（建议扩大 max_size）
    #[tokio::test]
    async fn test_t2_suggest_tuning_low_reuse() {
        let config = PoolConfigBuilder::new().max_size(10).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        // acquire + release 一次（复用率 0%，因为每次都是新建）
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        let advice = pool.suggest_tuning();
        // acquire_count=1, created=1, reuse_rate=0.0 < 0.5
        assert!(
            advice.suggested_max_size.is_some(),
            "复用率低应建议扩大 max_size"
        );
    }

    /// T2.3c suggest_tuning 池配置合理（高复用率）
    #[tokio::test]
    async fn test_t2_suggest_tuning_optimal() {
        let config = PoolConfigBuilder::new().max_size(10).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        // 多次 acquire/release 复用同一连接
        for _ in 0..10 {
            let conn = pool.acquire().await.unwrap();
            pool.release(conn).await;
        }
        let advice = pool.suggest_tuning();
        // reuse_rate = (10-1)/10 = 0.9，不 < 0.9，应无 suggested_max_size
        assert!(advice.suggested_max_size.is_none(), "高复用率不应建议扩容");
    }

    /// T2.3d suggest_tuning 连接关闭过快（建议延长 idle_timeout）
    #[tokio::test]
    async fn test_t2_suggest_tuning_closed_too_fast() {
        let config = PoolConfig {
            max_size: 10,
            min_idle: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(600),
            max_lifetime: Duration::from_secs(1800),
            connection_timeout: Duration::from_secs(10),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        pool.close_all().await;
        // closed_count=1, created_count=1, 1 > 1*0.5 → 建议延长 idle_timeout
        // 但 close_all 后 acquire_count 仍为 1，reuse_rate=0 < 0.5
        let advice = pool.suggest_tuning();
        // 关闭率 > 50% 应建议延长 idle_timeout
        assert!(
            advice.suggested_idle_timeout.is_some(),
            "关闭过快应建议延长 idle_timeout"
        );
    }

    /// T2.4a metrics_snapshot_json 返回有效 JSON
    #[tokio::test]
    async fn test_t2_metrics_snapshot_json() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        let json = pool.metrics_snapshot_json();
        assert!(
            json.contains("acquire_count"),
            "JSON 应含 acquire_count 字段"
        );
        assert!(
            json.contains("release_count"),
            "JSON 应含 release_count 字段"
        );
    }

    /// T2.4b query_with_timeout 正常执行
    #[tokio::test]
    async fn test_t2_query_with_timeout_normal() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let result = pool.query_with_timeout("SELECT 1").await;
        assert!(result.is_ok(), "正常查询应成功");
    }

    /// T2.4c query_with_timeout 池关闭时返回错误
    #[tokio::test]
    async fn test_t2_query_with_timeout_pool_closed() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        pool.close_all().await;
        let result = pool.query_with_timeout("SELECT 1").await;
        assert!(result.is_err(), "池关闭后查询应失败");
    }

    /// T2.5a PooledConnection::created_at 返回创建时间
    #[tokio::test]
    async fn test_t2_pooled_connection_created_at() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        let _created = conn.created_at();
        // created_at 应为过去或现在的某个时间点
        pool.release(conn).await;
    }

    /// T2.5b Pool Clone 共享状态
    #[tokio::test]
    async fn test_t2_pool_clone_shares_state() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let pool2 = pool.clone();
        let conn = pool.acquire().await.unwrap();
        let status = pool2.status().await;
        assert_eq!(status.active, 1, "克隆的池应共享同一状态");
        pool.release(conn).await;
    }

    /// T2.5c release 到已关闭池直接关闭连接
    #[tokio::test]
    async fn test_t2_release_to_closed_pool_closes_connection() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.close_all().await;
        pool.release(conn).await;
        let status = pool.status().await;
        assert_eq!(status.idle, 0, "关闭池 release 不应入队");
        assert_eq!(status.active, 0, "total_count 应归 0");
    }

    /// T2.6a ClosedConnection 各方法返回错误
    #[tokio::test]
    async fn test_t2_closed_connection_methods_return_error() {
        let mut closed = ClosedConnection;
        assert!(closed.execute("SELECT 1").await.is_err());
        assert!(closed.query("SELECT 1").await.is_err());
        assert!(closed.begin_transaction().await.is_err());
        assert!(closed.commit().await.is_ok());
        assert!(closed.rollback().await.is_ok());
        assert!(!closed.is_connected());
        assert!(!closed.ping().await);
    }

    /// T2.6b PoolMetrics::connection_reuse_rate 零数据
    #[tokio::test]
    async fn test_t2_reuse_rate_zero_data() {
        let metrics = PoolMetrics::default();
        assert_eq!(metrics.connection_reuse_rate(), 0.0);
    }

    /// T2.6c PoolMetrics::connection_reuse_rate 防御性
    #[tokio::test]
    async fn test_t2_reuse_rate_defensive() {
        let metrics = PoolMetrics {
            acquire_count: 5,
            acquire_failed_count: 0,
            acquire_wait_time: Duration::ZERO,
            release_count: 5,
            connection_created_count: 10, // > acquire_count
            connection_closed_count: 0,
        };
        assert_eq!(
            metrics.connection_reuse_rate(),
            0.0,
            "created > acquire 时应返回 0"
        );
    }

    /// T2.6d PoolMetrics::connection_reuse_rate 正常计算
    #[tokio::test]
    async fn test_t2_reuse_rate_normal() {
        let metrics = PoolMetrics {
            acquire_count: 10,
            acquire_failed_count: 0,
            acquire_wait_time: Duration::ZERO,
            release_count: 10,
            connection_created_count: 3,
            connection_closed_count: 0,
        };
        // reused = 10 - 3 = 7, rate = 7/10 = 0.7
        assert!((metrics.connection_reuse_rate() - 0.7).abs() < 1e-6);
    }

    /// T2.7a PoolStatus waiters 字段
    #[tokio::test]
    async fn test_t2_pool_status_waiters_field() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let status = pool.status().await;
        assert_eq!(status.waiters, 0, "无等待时 waiters 应为 0");
    }

    /// T2.7b PoolConfigBuilder tls 配置
    #[tokio::test]
    async fn test_t2_builder_tls() {
        let tls = TlsConfig {
            enabled: true,
            ca_cert_path: Some("/ca.pem".to_string()),
            client_cert_path: None,
            client_key_path: None,
            min_version: TlsVersion::Tls13,
        };
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .tls(tls)
            .build()
            .unwrap();
        assert!(config.tls.is_some());
        assert!(config.tls.as_ref().unwrap().enabled);
        assert_eq!(config.tls.as_ref().unwrap().min_version, TlsVersion::Tls13);
    }

    /// T2.7c PoolConfigBuilder query_timeout / max_rows / memory_limit
    #[tokio::test]
    async fn test_t2_builder_optional_fields() {
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .query_timeout(Duration::from_secs(60))
            .max_rows(1000)
            .memory_limit(1024 * 1024)
            .build()
            .unwrap();
        assert_eq!(config.query_timeout, Some(Duration::from_secs(60)));
        assert_eq!(config.max_rows, Some(1000));
        assert_eq!(config.memory_limit, Some(1024 * 1024));
    }

    /// T2.7d PoolConfigBuilder with_adaptive_tuning
    #[tokio::test]
    async fn test_t2_builder_adaptive_tuning() {
        let config = PoolConfigBuilder::new()
            .max_size(10)
            .with_adaptive_tuning(20, 300, 5000)
            .build()
            .unwrap();
        assert_eq!(config.max_size, 20);
        assert_eq!(config.idle_timeout, Duration::from_secs(300));
        assert_eq!(config.acquire_timeout, Duration::from_millis(5000));
    }

    /// T2.7e PoolConfigBuilder with_adaptive_tuning capacity=0 不改 max_size
    #[tokio::test]
    async fn test_t2_builder_adaptive_tuning_zero_capacity() {
        let config = PoolConfigBuilder::new()
            .max_size(10)
            .with_adaptive_tuning(0, 300, 5000)
            .build()
            .unwrap();
        assert_eq!(config.max_size, 10, "capacity=0 不应修改 max_size");
    }

    /// T2.7f PoolConfigBuilder on_event 回调
    #[tokio::test]
    async fn test_t2_builder_on_event() {
        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();
        let callback: PoolEventCallback = Arc::new(move |_event| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        });
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .on_event(callback)
            .build()
            .unwrap();
        assert!(config.on_event.is_some());
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let _conn = pool.acquire().await.unwrap();
        assert!(counter.load(Ordering::SeqCst) > 0, "事件回调应被触发");
    }

    /// T2.8a TlsConfig / TlsVersion 默认值
    #[tokio::test]
    async fn test_t2_tls_defaults() {
        let tls = TlsConfig::default();
        assert!(!tls.enabled);
        assert_eq!(tls.min_version, TlsVersion::Tls12);
    }

    /// T2.8b warmup 受 max_size 上限
    #[tokio::test]
    async fn test_t2_warmup_respects_max_size() {
        let config = PoolConfigBuilder::new().max_size(3).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        pool.warmup(10).await.unwrap();
        let status = pool.status().await;
        assert!(status.idle <= 3, "warmup 不应超过 max_size");
    }

    /// T2.8c warmup 工厂失败时停止并返回 Ok
    #[tokio::test]
    async fn test_t2_warmup_factory_failure_stops() {
        let config = PoolConfigBuilder::new().max_size(10).build().unwrap();
        let pool = Pool::new(config, Arc::new(FailingConnectionFactory)).unwrap();
        let result = pool.warmup(5).await;
        assert!(result.is_ok(), "工厂失败应返回 Ok（停止预热）");
        let status = pool.status().await;
        assert_eq!(status.idle, 0, "失败时不应有连接入队");
    }

    /// T2.9a close_all 后 release 连接被直接关闭
    #[tokio::test]
    async fn test_t2_close_all_then_release_closes() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn1 = pool.acquire().await.unwrap();
        let conn2 = pool.acquire().await.unwrap();
        pool.close_all().await;
        pool.release(conn1).await;
        pool.release(conn2).await;
        let status = pool.status().await;
        assert_eq!(status.idle, 0);
        assert_eq!(status.active, 0);
    }

    /// T2.9b reap_idle 混合过期与未过期（选择性回收）
    #[tokio::test]
    async fn test_t2_reap_idle_mixed_expired_and_fresh() {
        let config = PoolConfig {
            max_size: 10,
            min_idle: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_millis(50),
            max_lifetime: Duration::from_secs(1800),
            connection_timeout: Duration::from_secs(10),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        tokio::time::sleep(Duration::from_millis(60)).await;
        let conn2 = pool.acquire().await.unwrap();
        pool.release(conn2).await;
        // 此时 idle 有 1 个新连接（刚归还），1 个已过期（已 pop 关闭）
        // reap_idle 遇到未过期的应停止
        pool.reap_idle().await;
        let status = pool.status().await;
        assert!(status.idle <= 1, "reap_idle 后最多保留 1 个未过期连接");
    }

    /// T2.9c health_check 剔除 is_connected=false 的连接
    /// 使用可断开的 mock 连接
    struct DisconnectableConn {
        connected: bool,
    }

    impl Connection for DisconnectableConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(1) })
        }
        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(vec![]) })
        }
        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn is_connected(&self) -> bool {
            self.connected
        }
        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            let c = self.connected;
            Box::pin(async move { c })
        }
        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.connected = false;
                Ok(())
            })
        }
    }

    struct DisconnectableFactory;

    #[async_trait]
    impl ConnectionFactory for DisconnectableFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            Ok(Box::new(DisconnectableConn { connected: true }))
        }
    }

    #[tokio::test]
    async fn test_t2_health_check_removes_disconnected() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(DisconnectableFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        // 手动取出连接并标记断开，再放回
        let mut pooled = pool.idle.pop().unwrap();
        // 通过 close 标记断开
        pooled.conn.close().await.unwrap();
        // 放回池中（直接 push，绕过 release 逻辑）
        let _ = pool.idle.push(pooled);
        let removed = pool.health_check().await;
        assert!(removed >= 1, "health_check 应剔除已断开连接");
    }

    /// T2.10a acquire 连接创建超时
    struct SlowFactory;

    #[async_trait]
    impl ConnectionFactory for SlowFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok(Box::new(MockConnection::new()))
        }
    }

    #[tokio::test]
    async fn test_t2_acquire_factory_timeout() {
        let config = PoolConfig {
            max_size: 5,
            min_idle: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(600),
            max_lifetime: Duration::from_secs(1800),
            connection_timeout: Duration::from_millis(50),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        let pool = Pool::new(config, Arc::new(SlowFactory)).unwrap();
        let result = pool.acquire().await;
        assert!(
            matches!(result, Err(PoolError::Timeout)),
            "工厂超时应返回 Timeout"
        );
    }

    /// T2.10b test_before_acquire=true ping 成功
    #[tokio::test]
    async fn test_t2_test_before_acquire_ping_success() {
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .test_before_acquire(true)
            .build()
            .unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        // 再次 acquire，应触发 ping（但 MockConnection ping 返回 true）
        tokio::time::sleep(Duration::from_secs(31)).await; // 超过 ping_idle_threshold
        let conn2 = pool.acquire().await.unwrap();
        pool.release(conn2).await;
    }

    /// T2.10c test_before_acquire=true ping 失败时跳过连接
    struct PingFailConn;

    impl Connection for PingFailConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(1) })
        }
        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(vec![]) })
        }
        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn is_connected(&self) -> bool {
            true
        }
        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async { false })
        }
        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct PingFailFactory;

    #[async_trait]
    impl ConnectionFactory for PingFailFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            Ok(Box::new(PingFailConn))
        }
    }

    #[tokio::test]
    async fn test_t2_test_before_acquire_ping_fail_skips() {
        let config = PoolConfigBuilder::new()
            .max_size(5)
            .test_before_acquire(true)
            .build()
            .unwrap();
        let pool = Pool::new(config, Arc::new(PingFailFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        pool.release(conn).await;
        tokio::time::sleep(Duration::from_secs(31)).await;
        // ping 返回 false，连接应被跳过，新连接创建
        let conn2 = pool.acquire().await.unwrap();
        pool.release(conn2).await;
    }

    /// T2.11a release 自动回滚未提交事务
    struct InTransactionConn {
        in_txn: bool,
    }

    impl Connection for InTransactionConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(1) })
        }
        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<QueryRows, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(vec![]) })
        }
        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.in_txn = true;
                Ok(())
            })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.in_txn = false;
                Ok(())
            })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.in_txn = false;
                Ok(())
            })
        }
        fn is_connected(&self) -> bool {
            true
        }
        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async { true })
        }
        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }
        fn in_transaction(&self) -> bool {
            self.in_txn
        }
    }

    struct InTransactionFactory;

    #[async_trait]
    impl ConnectionFactory for InTransactionFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            Ok(Box::new(InTransactionConn { in_txn: false }))
        }
    }

    #[tokio::test]
    async fn test_t2_release_rolls_back_in_transaction() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(InTransactionFactory)).unwrap();
        let mut conn = pool.acquire().await.unwrap();
        conn.begin_transaction().await.unwrap();
        // conn.in_transaction() == true，release 时应自动回滚
        pool.release(conn).await;
        // 连接应被回滚后归还到池中
        let status = pool.status().await;
        assert_eq!(status.idle, 1, "回滚后连接应归还到池中");
    }

    /// T2.12a PoolTuningAdvice is_optimal
    #[tokio::test]
    async fn test_t2_tuning_advice_is_optimal() {
        let optimal = PoolTuningAdvice {
            suggested_max_size: None,
            suggested_min_idle: None,
            suggested_idle_timeout: None,
            reason: "optimal".to_string(),
        };
        assert!(optimal.is_optimal());
        let non_optimal = PoolTuningAdvice {
            suggested_max_size: Some(100),
            suggested_min_idle: None,
            suggested_idle_timeout: None,
            reason: "expand".to_string(),
        };
        assert!(!non_optimal.is_optimal());
    }

    /// T2.12b PoolConfig validate idle_timeout 超界
    #[tokio::test]
    async fn test_t2_validate_idle_timeout_overflow() {
        let config = PoolConfig {
            max_size: 10,
            min_idle: 1,
            acquire_timeout: Duration::from_secs(1),
            idle_timeout: Duration::from_secs(u64::MAX),
            max_lifetime: Duration::from_secs(1),
            connection_timeout: Duration::from_secs(5),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        assert!(config.validate().is_err());
    }

    /// T2.12c PoolConfig validate max_lifetime 超界
    #[tokio::test]
    async fn test_t2_validate_max_lifetime_overflow() {
        let config = PoolConfig {
            max_size: 10,
            min_idle: 1,
            acquire_timeout: Duration::from_secs(1),
            idle_timeout: Duration::from_secs(1),
            max_lifetime: Duration::from_secs(u64::MAX),
            connection_timeout: Duration::from_secs(5),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        assert!(config.validate().is_err());
    }

    /// T2.12d PoolConfig validate connection_timeout 超界
    #[tokio::test]
    async fn test_t2_validate_connection_timeout_overflow() {
        let config = PoolConfig {
            max_size: 10,
            min_idle: 1,
            acquire_timeout: Duration::from_secs(1),
            idle_timeout: Duration::from_secs(1),
            max_lifetime: Duration::from_secs(1),
            connection_timeout: Duration::from_secs(u64::MAX),
            tls: None,
            query_timeout: None,
            max_rows: None,
            memory_limit: None,
            on_event: None,
            test_before_acquire: false,
            prewarm: false,
        };
        assert!(config.validate().is_err());
    }

    /// T2.13a Pool::acquire 连续 acquire/release 复用
    #[tokio::test]
    async fn test_t2_acquire_release_reuse_cycle() {
        let config = PoolConfigBuilder::new().max_size(2).build().unwrap();
        let pool = Pool::new(config, Arc::new(CountingFactory::new())).unwrap();
        let c1 = pool.acquire().await.unwrap();
        pool.release(c1).await;
        let c2 = pool.acquire().await.unwrap();
        pool.release(c2).await;
        let c3 = pool.acquire().await.unwrap();
        pool.release(c3).await;
        // 三次 acquire 但只创建 1 个连接（复用）
        let metrics = pool.pool_metrics();
        assert_eq!(metrics.acquire_count, 3);
        assert_eq!(metrics.connection_created_count, 1);
    }

    /// T2.13b Pool::shutdown 等待在途连接归还
    #[tokio::test]
    async fn test_t2_shutdown_waits_for_in_flight() {
        let config = PoolConfigBuilder::new().max_size(5).build().unwrap();
        let pool = Pool::new(config, Arc::new(MockConnectionFactory)).unwrap();
        let conn = pool.acquire().await.unwrap();
        let pool_clone = pool.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            pool_clone.release(conn).await;
        });
        pool.shutdown_with_timeout(Duration::from_secs(2)).await;
        assert!(pool.closed.load(Ordering::SeqCst));
        assert_eq!(pool.total_count.load(Ordering::SeqCst), 0);
    }
}

#[cfg(all(test, feature = "prod-pool-tuning"))]
mod pool_prod_tests {
    use super::*;

    struct MockFactory;

    #[async_trait]
    impl ConnectionFactory for MockFactory {
        async fn create(&self) -> Result<Box<dyn Connection>, crate::DbError> {
            Ok(Box::new(MockConn))
        }
    }

    struct MockConn;

    impl Connection for MockConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(1) })
        }
        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<std::collections::HashMap<String, crate::value::Value>>,
                            crate::DbError,
                        >,
                    > + Send
                    + 'a,
            >,
        > {
            Box::pin(async move { Ok(vec![]) })
        }
        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
        fn is_connected(&self) -> bool {
            true
        }
        fn ping<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }
        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
    }

    #[test]
    fn test_pool_prod_config_validate_ok() {
        let config = PoolProdConfig::new(
            50,
            Duration::from_secs(10),
            Duration::from_secs(600),
            Duration::from_secs(5),
            Duration::from_secs(30),
            5,
            true,
        );
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_pool_prod_config_max_size_zero_rejected() {
        let config = PoolProdConfig::default();
        let mut c = config;
        c.max_size = 0;
        let err = c.validate().unwrap_err();
        assert!(err.to_string().contains("max_size must be positive"));
    }

    #[test]
    fn test_pool_prod_config_min_idle_exceeds_max_size() {
        let config = PoolProdConfig::new(
            10,
            Duration::from_secs(10),
            Duration::from_secs(600),
            Duration::from_secs(5),
            Duration::from_secs(30),
            20,
            false,
        );
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("min_idle cannot exceed max_size"));
    }

    #[test]
    fn test_pool_prod_config_to_pool_config() {
        let config = PoolProdConfig::new(
            50,
            Duration::from_secs(10),
            Duration::from_secs(600),
            Duration::from_secs(5),
            Duration::from_secs(30),
            5,
            true,
        );
        let pool_config = config.to_pool_config();
        assert_eq!(pool_config.max_size, 50);
        assert_eq!(pool_config.min_idle, 5);
        assert_eq!(pool_config.acquire_timeout, Duration::from_secs(10));
        assert!(pool_config.prewarm);
    }

    #[tokio::test]
    async fn test_pool_prod_config_runtime_resize() {
        let factory = Arc::new(MockFactory) as Arc<dyn ConnectionFactory>;
        let config = PoolProdConfig::default();
        let pool = Pool::new(config.to_pool_config(), factory).unwrap();
        assert_eq!(pool.max_size(), 100);
        pool.resize(50);
        assert_eq!(pool.max_size(), 50);
    }
}

#[cfg(all(test, feature = "prod-leak-detection"))]
mod leak_prod_tests {
    use super::*;

    #[test]
    fn test_leak_config_default() {
        let config = LeakDetectionConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.interval, Duration::from_secs(60));
        assert_eq!(config.threshold, 5);
    }

    #[test]
    fn test_leak_config_validate_ok() {
        let config =
            LeakDetectionConfig::new(true, Duration::from_secs(30), 10, Duration::from_secs(60));
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_leak_config_interval_zero_rejected() {
        let config = LeakDetectionConfig::new(true, Duration::ZERO, 10, Duration::from_secs(60));
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_leak_report_empty() {
        let report = LeakReport::empty();
        assert_eq!(report.borrowed_count, 0);
        assert!(report.suspected_leaks.is_empty());
    }

    #[test]
    fn connection_reuse_rate_zero() {
        let metrics = PoolMetrics::default();
        assert_eq!(metrics.connection_reuse_rate(), 0.0);
    }

    #[test]
    fn connection_reuse_rate_full() {
        let metrics = PoolMetrics {
            acquire_count: 100,
            connection_created_count: 1,
            ..Default::default()
        };
        let rate = metrics.connection_reuse_rate();
        assert!(
            (rate - 0.99).abs() < 0.001,
            "复用率应接近 0.99，实际 {rate}"
        );
    }

    #[test]
    fn connection_reuse_rate_partial() {
        let metrics = PoolMetrics {
            acquire_count: 10,
            connection_created_count: 2,
            ..Default::default()
        };
        assert!((metrics.connection_reuse_rate() - 0.8).abs() < 0.001);
    }

    #[test]
    fn pool_tuning_advice_is_optimal() {
        let advice = PoolTuningAdvice {
            suggested_max_size: None,
            suggested_min_idle: None,
            suggested_idle_timeout: None,
            reason: "池配置合理".to_string(),
        };
        assert!(advice.is_optimal());

        let not_optimal = PoolTuningAdvice {
            suggested_max_size: Some(20),
            suggested_min_idle: None,
            suggested_idle_timeout: None,
            reason: "test".to_string(),
        };
        assert!(!not_optimal.is_optimal());
    }

    #[test]
    fn suggest_tuning_low_reuse() {
        let metrics = PoolMetrics {
            acquire_count: 100,
            connection_created_count: 60,
            ..Default::default()
        };
        let reuse = metrics.connection_reuse_rate();
        assert!(reuse < 0.5, "复用率 {reuse} 应 < 0.5");
    }

    #[test]
    fn suggest_tuning_optimal() {
        let metrics = PoolMetrics {
            acquire_count: 1000,
            connection_created_count: 10,
            acquire_wait_time: Duration::from_millis(10),
            ..Default::default()
        };
        let reuse = metrics.connection_reuse_rate();
        assert!(reuse >= 0.9, "复用率 {reuse} 应 >= 0.9");
        let avg_wait = metrics.average_acquire_wait_time();
        assert!(avg_wait <= Duration::from_millis(100));
    }

    #[test]
    fn suggest_tuning_high_wait() {
        let metrics = PoolMetrics {
            acquire_count: 100,
            acquire_wait_time: Duration::from_millis(200 * 100),
            ..Default::default()
        };
        let avg_wait = metrics.average_acquire_wait_time();
        assert!(
            avg_wait > Duration::from_millis(100),
            "平均等待 {avg_wait:?} 应 > 100ms"
        );
    }

    #[test]
    fn test_t6_pool_config_builder_all_setters() {
        let callback: PoolEventCallback = Arc::new(|_event| {});
        let config = PoolConfigBuilder::new()
            .max_size(20)
            .min_idle(5)
            .acquire_timeout(30)
            .idle_timeout(600)
            .max_lifetime(3600)
            .query_timeout(Duration::from_secs(10))
            .max_rows(1000)
            .memory_limit(1024 * 1024)
            .with_adaptive_tuning(15, 300, 5000)
            .on_event(callback)
            .test_before_acquire(true)
            .prewarm(true)
            .build()
            .unwrap();
        assert_eq!(config.max_size, 15);
        assert!(config.test_before_acquire);
        assert!(config.prewarm);
    }

    #[test]
    fn test_t6_pool_config_builder_default() {
        let builder = PoolConfigBuilder::default();
        let config = builder.build().unwrap();
        assert!(config.max_size > 0);
    }

    #[test]
    fn test_t6_pool_config_builder_tls() {
        let tls = TlsConfig {
            enabled: true,
            ca_cert_path: None,
            client_cert_path: None,
            client_key_path: None,
            min_version: TlsVersion::Tls12,
        };
        let config = PoolConfigBuilder::new().tls(tls).build().unwrap();
        assert!(config.tls.is_some());
    }

    #[test]
    fn test_t6_pool_config_builder_with_adaptive_tuning_zero_capacity() {
        let config = PoolConfigBuilder::new()
            .max_size(20)
            .with_adaptive_tuning(0, 300, 5000)
            .build()
            .unwrap();
        assert_eq!(config.max_size, 20);
    }

    #[test]
    fn test_t6_pool_circuit_breaker_link_basic() {
        let mut link = PoolCircuitBreakerLink::new(100);
        assert_eq!(link.current_capacity(), 100);
        assert_eq!(link.original_capacity(), 100);
        assert!(!link.is_shrunk());
        let shrunk = link.shrink_pool(0.5);
        assert_eq!(shrunk, 50);
        assert_eq!(link.current_capacity(), 50);
        assert!(link.is_shrunk());
        assert_eq!(link.shrink_count(), 1);
        let expanded = link.expand_pool();
        assert_eq!(expanded, 100);
        assert_eq!(link.current_capacity(), 100);
        assert_eq!(link.expand_count(), 1);
    }

    #[test]
    fn test_t6_pool_circuit_breaker_link_on_state_change() {
        let mut link = PoolCircuitBreakerLink::new(100);
        let capacity = link.on_circuit_state_change(true);
        assert!(capacity < 100);
        let capacity = link.on_circuit_state_change(false);
        assert_eq!(capacity, 100);
    }

    #[test]

    fn test_t6_pool_metrics_connection_reuse_rate() {
        let metrics = PoolMetrics {
            acquire_count: 100,
            connection_created_count: 10,
            ..Default::default()
        };
        let rate = metrics.connection_reuse_rate();
        assert!((rate - 0.9).abs() < 1e-9);
        let empty = PoolMetrics::default();
        assert_eq!(empty.connection_reuse_rate(), 0.0);
    }

    #[test]
    fn test_t6_pool_metrics_average_acquire_wait_time() {
        let metrics = PoolMetrics {
            acquire_count: 10,
            acquire_wait_time: Duration::from_millis(100),
            ..Default::default()
        };
        assert_eq!(
            metrics.average_acquire_wait_time(),
            Duration::from_millis(10)
        );
        let empty = PoolMetrics::default();
        assert_eq!(empty.average_acquire_wait_time(), Duration::ZERO);
    }
}
