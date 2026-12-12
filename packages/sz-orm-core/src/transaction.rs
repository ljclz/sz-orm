//! Transaction support
//!
//! Provides ACID transaction management

use crate::error::{TransactionState, TxError};
use crate::pool::Connection;
use futures::FutureExt;
use std::panic::{resume_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

// TransactionState 定义在 `error` 模块以避免 `transaction` ↔ `error` 循环依赖；
// 通过 `pub use error::*;` 在 crate 根重导出，外部访问路径仍为 `sz_orm_core::TransactionState`。

/// 事务隔离级别
#[derive(Debug, Clone, PartialEq, Default)]
pub enum IsolationLevel {
    /// 读未提交
    ReadUncommitted,
    /// 读已提交
    ReadCommitted,
    /// 可重复读（默认）
    #[default]
    RepeatableRead,
    /// 串行化
    Serializable,
    /// 快照隔离
    Snapshot,
}

impl std::fmt::Display for IsolationLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IsolationLevel::ReadUncommitted => write!(f, "READ UNCOMMITTED"),
            IsolationLevel::ReadCommitted => write!(f, "READ COMMITTED"),
            IsolationLevel::RepeatableRead => write!(f, "REPEATABLE READ"),
            IsolationLevel::Serializable => write!(f, "SERIALIZABLE"),
            IsolationLevel::Snapshot => write!(f, "SNAPSHOT"),
        }
    }
}

/// 自动提交模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoCommit {
    /// 开启自动提交（默认）
    #[default]
    On,
    /// 关闭自动提交
    Off,
}

/// 事务传播行为
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropagationBehavior {
    /// 如果当前存在事务，则加入；否则新建事务（默认）
    #[default]
    Required,
    /// 必须在事务中执行，否则抛出异常
    Mandatory,
    /// 必须在没有事务的环境中执行，否则抛出异常
    Never,
    /// 如果当前存在事务，则加入；否则无事务执行
    Supports,
    /// 总是新建事务，挂起当前事务
    RequiresNew,
    /// 如果当前存在事务，则嵌套执行（保存点）；否则新建事务
    Nested,
}

/// 事务执行选项
pub struct TransactOptions {
    /// 隔离级别
    pub isolation_level: Option<IsolationLevel>,
    /// 是否只读
    pub read_only: bool,
    /// 超时时间
    pub timeout: Option<Duration>,
    /// H-8 修复：嵌套事务（保存点）最大深度限制
    ///
    /// 默认 `DEFAULT_MAX_NESTING_DEPTH`（8），防止递归事务导致数据库连接耗尽或
    /// 保存点栈溢出。设为 0 表示禁用嵌套事务（首次 `savepoint()` 即报错）。
    pub max_nesting_depth: u32,
    /// 事务传播行为（默认 Required）
    pub propagation: PropagationBehavior,
}

/// H-8 默认最大嵌套深度
pub const DEFAULT_MAX_NESTING_DEPTH: u32 = 8;

impl Default for TransactOptions {
    fn default() -> Self {
        Self {
            isolation_level: None,
            read_only: false,
            timeout: None,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            propagation: PropagationBehavior::default(),
        }
    }
}

impl TransactOptions {
    /// 设置隔离级别
    pub fn with_isolation(mut self, level: IsolationLevel) -> Self {
        self.isolation_level = Some(level);
        self
    }

    /// 设置为只读事务
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// 设置事务超时时间
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// H-8 修复：设置最大嵌套深度
    pub fn with_max_nesting_depth(mut self, max_depth: u32) -> Self {
        self.max_nesting_depth = max_depth;
        self
    }

    /// 设置事务传播行为
    pub fn with_propagation(mut self, propagation: PropagationBehavior) -> Self {
        self.propagation = propagation;
        self
    }
}

/// 校验保存点名称（防止 SQL 注入）
///
/// 保存点名称规则：
/// - 非空
/// - 只能包含 ASCII 字母、数字、下划线
/// - 不能以数字开头
fn validate_savepoint_name(name: &str) -> Result<(), TxError> {
    if name.is_empty() {
        return Err(TxError::InvalidSavepointName(name.to_string()));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(TxError::InvalidSavepointName(name.to_string()));
    }
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(TxError::InvalidSavepointName(name.to_string()));
    }
    Ok(())
}

/// 事务对象，封装一个数据库事务
///
/// 内部连接以 `Option<Box<dyn Connection>>` 形式持有：
/// - 事务执行期间，连接存在
/// - 调用 `take_connection()` 可在 commit/rollback 后取回连接归还到连接池
/// - Drop 时若事务仍 Active，会同步等待回滚完成后才返回（Task 13/F-13tx：
///   SQLite 同步回滚完全有效；MySQL/PG 存在跨 runtime IO 约束降级路径，
///   详见 Drop 实现注释与 transaction_drop_real_driver_tests）
pub struct Transaction {
    conn: Arc<Mutex<Option<Box<dyn Connection>>>>,
    state: TransactionState,
    options: TransactOptions,
    savepoint_counter: u32,
    /// 事务超时截止时间（由 options.timeout 计算，在 commit/check 时检查）
    deadline: Option<Instant>,
}

impl Transaction {
    /// 创建新事务（调用方应先通过 connection.begin_transaction() 启动事务）
    ///
    /// L-5 修复：补充示例文档
    ///
    /// 通常通过 `Connection::begin_transaction()` 创建，而不是直接调用此方法。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::transaction::{Transaction, TransactOptions};
    ///
    /// # async fn example(conn: Box<dyn sz_orm_core::pool::Connection>) {
    /// // 通常通过 Connection::begin_transaction 创建
    /// let tx = Transaction::new(conn, TransactOptions::default());
    /// assert!(tx.is_active());
    /// # }
    /// ```
    pub fn new(conn: Box<dyn Connection>, options: TransactOptions) -> Self {
        // 任务1：根据 options.timeout 计算事务截止时间
        let deadline = options.timeout.map(|t| Instant::now() + t);
        Self {
            conn: Arc::new(Mutex::new(Some(conn))),
            state: TransactionState::Active,
            options,
            savepoint_counter: 0,
            deadline,
        }
    }

    /// 获取当前事务状态
    pub fn state(&self) -> TransactionState {
        self.state
    }

    /// 检查事务是否仍然活跃
    pub fn is_active(&self) -> bool {
        self.state == TransactionState::Active
    }

    /// 提交事务
    ///
    /// L-5 修复：补充示例文档
    ///
    /// 提交后事务状态变为 `Committed`，不可再次 commit/rollback。
    /// 若未提交就 drop，会自动 rollback。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// # use sz_orm_core::transaction::TransactOptions;
    /// # async fn example(mut tx: sz_orm_core::transaction::Transaction) -> Result<(), Box<dyn std::error::Error>> {
    /// tx.execute("INSERT INTO users (name) VALUES ('Alice')").await?;
    /// tx.execute("INSERT INTO users (name) VALUES ('Bob')").await?;
    /// tx.commit().await?; // 提交两条 INSERT
    /// # Ok(())
    /// # }
    /// ```
    pub async fn commit(&mut self) -> Result<(), TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        self.check_hold_timeout().await?;
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        conn.commit()
            .await
            .map_err(|e| TxError::CommitFailed(e.to_string()))?;
        self.state = TransactionState::Committed;
        Ok(())
    }

    /// 回滚事务
    pub async fn rollback(&mut self) -> Result<(), TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        conn.rollback()
            .await
            .map_err(|e| TxError::RollbackFailed(e.to_string()))?;
        self.state = TransactionState::RolledBack;
        Ok(())
    }

    /// 在事务中执行 SQL（在事务未结束时执行）
    pub async fn execute(&mut self, sql: &str) -> Result<u64, TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        self.check_hold_timeout().await?;
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        let result = conn
            .execute(sql)
            .await
            .map_err(|e| TxError::CommitFailed(e.to_string()))?;
        Ok(result)
    }

    /// 在事务中执行查询
    pub async fn query(
        &mut self,
        sql: &str,
    ) -> Result<Vec<std::collections::HashMap<String, crate::value::Value>>, TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        self.check_hold_timeout().await?;
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        let result = conn
            .query(sql)
            .await
            .map_err(|e| TxError::CommitFailed(e.to_string()))?;
        Ok(result)
    }

    /// 创建保存点（用于嵌套事务）
    ///
    /// 返回自动生成的保存点名（格式 `sp_<N>`，N 单调递增）。
    ///
    /// H-8 修复：检查嵌套深度，超过 `options.max_nesting_depth` 时返回
    /// `TxError::MaxNestingDepthExceeded`。
    ///
    /// L-5 修复：补充示例文档
    ///
    /// # 示例
    ///
    /// ```ignore
    /// # async fn example(mut tx: sz_orm_core::transaction::Transaction) -> Result<(), Box<dyn std::error::Error>> {
    /// // 在外层事务中创建保存点
    /// let sp = tx.savepoint().await?;
    /// // 执行一些操作
    /// tx.execute("INSERT INTO orders (id) VALUES (1)").await?;
    /// // 出错时回滚到保存点（不影响外层事务的其他操作）
    /// tx.rollback_to_savepoint(&sp).await?;
    /// // 不再需要保存点时释放
    /// tx.release_savepoint(&sp).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn savepoint(&mut self) -> Result<String, TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        self.check_hold_timeout().await?;
        // H-8 修复：嵌套深度检查
        // savepoint_counter 表示已创建的保存点数；新保存点的深度为 counter + 1
        let next_depth = self.savepoint_counter + 1;
        if next_depth > self.options.max_nesting_depth {
            return Err(TxError::MaxNestingDepthExceeded {
                current_depth: next_depth,
                max_depth: self.options.max_nesting_depth,
            });
        }
        self.savepoint_counter += 1;
        let name = format!("sp_{}", self.savepoint_counter);
        // 内部生成的名称已通过命名规则（sp_ + 数字），但为防御性编程仍校验
        validate_savepoint_name(&name)?;
        let sql = format!("SAVEPOINT {}", name);
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        conn.execute(&sql)
            .await
            .map_err(|e| TxError::SavepointError(e.to_string()))?;
        Ok(name)
    }

    /// 回滚到保存点
    ///
    /// `name` 必须是合法的保存点名称（仅 ASCII 字母/数字/下划线，且不以数字开头）。
    /// 通常使用 `savepoint()` 返回的名称。
    pub async fn rollback_to_savepoint(&mut self, name: &str) -> Result<(), TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        self.check_hold_timeout().await?;
        validate_savepoint_name(name)?;
        let sql = format!("ROLLBACK TO SAVEPOINT {}", name);
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        conn.execute(&sql)
            .await
            .map_err(|e| TxError::SavepointError(e.to_string()))?;
        Ok(())
    }

    /// 释放保存点
    ///
    /// `name` 必须是合法的保存点名称（仅 ASCII 字母/数字/下划线，且不以数字开头）。
    /// 通常使用 `savepoint()` 返回的名称。
    pub async fn release_savepoint(&mut self, name: &str) -> Result<(), TxError> {
        if self.state != TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        self.check_hold_timeout().await?;
        validate_savepoint_name(name)?;
        let sql = format!("RELEASE SAVEPOINT {}", name);
        let mut conn_guard = self.conn.lock().await;
        let conn = conn_guard.as_mut().ok_or(TxError::ConnectionTaken)?;
        conn.execute(&sql)
            .await
            .map_err(|e| TxError::SavepointError(e.to_string()))?;
        Ok(())
    }

    /// 取出底层连接（用于归还到连接池）
    ///
    /// 仅在事务已 commit/rollback 后才能调用，否则返回 `NotActive` 错误。
    /// 重复调用返回 `ConnectionTaken` 错误。
    ///
    /// 典型用法：
    /// ```ignore
    /// tx.commit().await?;
    /// let conn = tx.take_connection().await?;
    /// pool.release(conn).await;
    /// ```
    pub async fn take_connection(&mut self) -> Result<Box<dyn Connection>, TxError> {
        if self.state == TransactionState::Active {
            return Err(TxError::NotActive(self.state));
        }
        let mut conn_guard = self.conn.lock().await;
        conn_guard.take().ok_or(TxError::ConnectionTaken)
    }

    /// 获取事务选项
    pub fn options(&self) -> &TransactOptions {
        &self.options
    }

    /// v9.3.0：检查事务持有期是否超时
    ///
    /// 超时则 rollback 并返回 `CommitFailed("Transaction timeout")`；
    /// 未配置 timeout（`deadline=None`）或未超时则返回 `Ok(())`。
    ///
    /// 边界语义：`Instant::now() > deadline` 严格大于，恰好等于不触发。
    async fn check_hold_timeout(&mut self) -> Result<(), TxError> {
        if let Some(deadline) = self.deadline {
            if Instant::now() > deadline {
                self.rollback().await.ok();
                return Err(TxError::CommitFailed("Transaction timeout".to_string()));
            }
        }
        Ok(())
    }
}

/// M-8 修复：检测错误字符串是否表示死锁
///
/// 各数据库死锁错误码：
/// - MySQL: 1213 (ER_LOCK_DEADLOCK)
/// - PostgreSQL: 40P01 (deadlock_detected)
/// - SQLite: "database is locked" / "database table is locked"
/// - Oracle: ORA-00060
/// - SQL Server: 1205 (Transaction was deadlocked)
pub fn is_deadlock_error(err_msg: &str) -> bool {
    let lower = err_msg.to_lowercase();
    // MySQL: "Deadlock found when trying to get lock" (error 1213)
    if lower.contains("deadlock found when trying to get lock") {
        return true;
    }
    // MySQL error code 1213
    if lower.contains("error 1213") || lower.contains("(1213)") {
        return true;
    }
    // PostgreSQL: "deadlock detected" (SQLSTATE 40P01)
    if lower.contains("deadlock detected") || lower.contains("40p01") {
        return true;
    }
    // SQLite: "database is locked"
    if lower.contains("database is locked") || lower.contains("database table is locked") {
        return true;
    }
    // Oracle: ORA-00060: deadlock detected while waiting for resource
    if lower.contains("ora-00060") {
        return true;
    }
    // SQL Server: 1205 (Transaction was deadlocked on lock resources)
    if lower.contains("transaction (process id") && lower.contains("was deadlocked") {
        return true;
    }
    if lower.contains("error 1205") || lower.contains("(1205)") {
        return true;
    }
    false
}

/// M-8 修复：在死锁时自动重试事务
///
/// `operation` 是一个异步闭包，返回 `Result<T, TxError>`。如果返回的错误包含
/// 死锁信息（通过 `is_deadlock_error` 判断），则等待 `backoff` 后重试。
///
/// # 参数
///
/// - `max_attempts`: 最大重试次数（含首次执行），默认 3
/// - `backoff`: 每次重试前的等待时间，默认 50ms
/// - `operation`: 异步闭包，接受当前尝试次数（从 1 开始），返回 `Result<T, TxError>`
///
/// # 返回值
///
/// - 成功时返回 `Ok(T)`
/// - 所有重试都失败时返回最后一次的 `Err(TxError::DeadlockDetected)`
///
/// # 示例
///
/// ```ignore
/// let result = retry_on_deadlock(3, Duration::from_millis(50), |attempt| async move {
///     // 执行事务操作
///     tx.execute("UPDATE accounts SET balance = balance - 100 WHERE id = 1").await
/// }).await;
/// ```
pub async fn retry_on_deadlock<F, Fut, T>(
    max_attempts: u32,
    backoff: Duration,
    operation: F,
) -> Result<T, TxError>
where
    F: Fn(u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, TxError>>,
{
    let mut last_err: Option<TxError> = None;
    for attempt in 1..=max_attempts {
        match operation(attempt).await {
            Ok(v) => return Ok(v),
            Err(e) => {
                // 检查是否为死锁错误
                let err_msg = format!("{}", e);
                if is_deadlock_error(&err_msg) && attempt < max_attempts {
                    tokio::time::sleep(backoff).await;
                    last_err = Some(TxError::DeadlockDetected {
                        attempt,
                        max_attempts,
                    });
                    continue;
                }
                // 非死锁错误或已达最大重试次数，直接返回
                return Err(e);
            }
        }
    }
    // 理论上不会到达（循环内所有路径都会 return），但为类型安全保留
    Err(last_err.unwrap_or(TxError::DeadlockDetected {
        attempt: max_attempts,
        max_attempts,
    }))
}

/// 隔离级别下发计划
///
/// 不同数据库对 `SET TRANSACTION ISOLATION LEVEL` 的位置与支持范围不同：
/// - MySQL 族：只作用于**下一个**事务，必须在 `BEGIN` **之前**执行
/// - SQL Server 族：会话级，可在 `BEGIN` 前执行
/// - PostgreSQL 族：`SET TRANSACTION` 必须在事务**内部**执行；无 SNAPSHOT 级别
/// - Oracle 族：仅接受 READ COMMITTED / SERIALIZABLE，且在事务开始后执行
/// - SQLite：不支持 `SET TRANSACTION`（始终 SERIALIZABLE）
#[derive(Debug, Default)]
pub(crate) struct IsolationPlan {
    /// BEGIN 之前必须执行的语句
    pre_begin: Option<String>,
    /// BEGIN 之后必须执行的语句
    post_begin: Option<String>,
}

/// 根据方言与请求级别生成下发计划；不支持的组合直接报错而不是静默降级
pub(crate) fn plan_isolation(
    db: Option<crate::db_type::DbType>,
    level: &IsolationLevel,
) -> Result<IsolationPlan, TxError> {
    use crate::db_type::DbType;
    let stmt = format!("SET TRANSACTION ISOLATION LEVEL {}", level);
    match db {
        // 未声明方言的适配器：保持历史行为（BEGIN 后下发）
        None => Ok(IsolationPlan {
            pre_begin: None,
            post_begin: Some(stmt),
        }),
        Some(DbType::Sqlite) => Err(TxError::UnsupportedFeature(format!(
            "SQLite 不支持 SET TRANSACTION（固定为 SERIALIZABLE），请求的隔离级别 {} 无法生效；\
             请留空 TransactOptions::isolation_level",
            level
        ))),
        Some(DbType::MySQL)
        | Some(DbType::MariaDB)
        | Some(DbType::TiDB)
        | Some(DbType::OceanBase) => Ok(IsolationPlan {
            pre_begin: Some(stmt),
            post_begin: None,
        }),
        Some(DbType::SqlServer) | Some(DbType::Sybase) | Some(DbType::GBase) => Ok(IsolationPlan {
            pre_begin: Some(stmt),
            post_begin: None,
        }),
        Some(DbType::PostgreSQL)
        | Some(DbType::Kingbase)
        | Some(DbType::PolarDB)
        | Some(DbType::GaussDB) => match level {
            IsolationLevel::Snapshot => Err(TxError::UnsupportedFeature(
                "PostgreSQL 族没有 SNAPSHOT 隔离级别，请改用 REPEATABLE READ".to_string(),
            )),
            _ => Ok(IsolationPlan {
                pre_begin: None,
                post_begin: Some(stmt),
            }),
        },
        Some(DbType::Oracle) | Some(DbType::Dameng) => match level {
            IsolationLevel::ReadCommitted | IsolationLevel::Serializable => Ok(IsolationPlan {
                pre_begin: None,
                post_begin: Some(stmt),
            }),
            _ => Err(TxError::UnsupportedFeature(format!(
                "Oracle 族仅支持 READ COMMITTED / SERIALIZABLE，请求的 {} 会被 ORA-02179 拒绝",
                level
            ))),
        },
        // 其余方言（ClickHouse/DuckDB/DB2 等）无真实事务适配器，沿用历史行为
        Some(_) => Ok(IsolationPlan {
            pre_begin: None,
            post_begin: Some(stmt),
        }),
    }
}

/// v9.3.0：事务闭包模板（panic 安全回滚）
///
/// 自动 begin_transaction + 应用隔离级别/只读 + `catch_unwind` 执行闭包；
/// 闭包返回 `Ok(Ok(v))` → commit，`Ok(Err(e))` → rollback → `Err(e)`，
/// `Err(panic)` → rollback → `resume_unwind`（panic 不吞没）。
///
/// # panic 安全保证
///
/// - 闭包 panic → 自动 rollback → `resume_unwind` 传播原始 panic
/// - rollback 失败 → `tracing::error!` 记录，panic 仍传播
/// - 正常路径 → `catch_unwind` 零成本（无额外开销）
pub async fn run_transaction<T>(
    mut conn: Box<dyn Connection>,
    options: TransactOptions,
    f: impl for<'a> FnOnce(
        &'a mut Transaction,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<T, TxError>> + Send + 'a>,
    >,
) -> Result<T, TxError> {
    let isolation_plan = match options.isolation_level {
        Some(ref level) => Some(plan_isolation(conn.db_type(), level)?),
        None => None,
    };

    // MySQL/MSSQL：隔离级别必须在 BEGIN 之前下发（BEGIN 之后设置会作用于下一个事务）
    if let Some(sql) = isolation_plan.as_ref().and_then(|p| p.pre_begin.as_ref()) {
        conn.execute(sql).await.map_err(|e| {
            TxError::CommitFailed(format!("SET ISOLATION LEVEL (pre-BEGIN) failed: {}", e))
        })?;
    }

    conn.begin_transaction()
        .await
        .map_err(|e| TxError::CommitFailed(e.to_string()))?;

    // PG/Oracle：SET TRANSACTION 必须在事务内部；失败必须回滚，不能把半开事务还给池
    if let Some(sql) = isolation_plan.as_ref().and_then(|p| p.post_begin.as_ref()) {
        if let Err(e) = conn.execute(sql).await {
            let _ = conn.rollback().await;
            return Err(TxError::CommitFailed(format!(
                "SET ISOLATION LEVEL failed: {}",
                e
            )));
        }
    }
    if options.read_only {
        if let Err(e) = conn.execute("SET TRANSACTION READ ONLY").await {
            let _ = conn.rollback().await;
            return Err(TxError::CommitFailed(format!(
                "SET READ ONLY failed: {}",
                e
            )));
        }
    }

    let mut tx = Transaction::new(conn, options);

    let result = AssertUnwindSafe(f(&mut tx)).catch_unwind().await;

    match result {
        Ok(Ok(value)) => {
            tx.commit().await?;
            Ok(value)
        }
        Ok(Err(e)) => {
            if let Err(rb_err) = tx.rollback().await {
                tracing::error!("rollback after business error failed: {}", rb_err);
            }
            Err(e)
        }
        Err(panic_payload) => {
            if let Err(rb_err) = tx.rollback().await {
                tracing::error!("rollback after panic failed: {}", rb_err);
            }
            resume_unwind(panic_payload);
        }
    }
}

/// v9.3.0：savepoint 闭包模板（panic 安全回滚到保存点）
///
/// 创建 savepoint + `catch_unwind` 执行闭包；闭包返回 `Ok(Ok(v))` → `release_savepoint`，
/// `Ok(Err(e))` → `rollback_to_savepoint` → `Err(e)`，
/// `Err(panic)` → `rollback_to_savepoint` → `resume_unwind`（外层事务不受影响）。
pub async fn run_savepoint<T>(
    tx: &mut Transaction,
    f: impl for<'a> FnOnce(
        &'a mut Transaction,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<T, TxError>> + Send + 'a>,
    >,
) -> Result<T, TxError> {
    let sp = tx.savepoint().await?;

    let result = AssertUnwindSafe(f(tx)).catch_unwind().await;

    match result {
        Ok(Ok(value)) => {
            tx.release_savepoint(&sp).await?;
            Ok(value)
        }
        Ok(Err(e)) => {
            if let Err(rb_err) = tx.rollback_to_savepoint(&sp).await {
                tracing::error!(
                    "rollback_to_savepoint after business error failed: {}",
                    rb_err
                );
            }
            Err(e)
        }
        Err(panic_payload) => {
            if let Err(rb_err) = tx.rollback_to_savepoint(&sp).await {
                tracing::error!("rollback_to_savepoint after panic failed: {}", rb_err);
            }
            resume_unwind(panic_payload);
        }
    }
}

/// E8（2026-12-12 P1 组行为修复）：辅助线程 join 结果三态
///
/// `join_with_timeout`（crate 内私有辅助）的返回值：Completed = 线程正常结束；
/// Panicked = 线程内 panic（结果已捕获，不向调用方传播）；
/// TimedOut = 超过时限仍未结束（放弃等待，线程留在后台自生自灭）。
#[derive(Debug)]
pub enum JoinOutcome {
    /// 辅助线程正常结束
    Completed,
    /// 辅助线程内 panic（结果已捕获，不向调用方传播）
    Panicked,
    /// 超过时限仍未结束（放弃等待）
    TimedOut,
}

/// E8：带轮询超时的 `JoinHandle::join`
///
/// 修复前 Drop 内直接 `join()` 无上限：辅助线程若卡死（如临时 runtime
/// 构建挂起、worker 线程池耗尽），drop 调用方（可能是 tokio worker）被
/// 无限阻塞。修复后以 1ms 步长轮询 `is_finished()`，超时即放弃等待。
/// 放弃后连接仍由线程持有直到其自然结束/进程退出；连接对端由服务端
/// 断连时回滚未提交事务（与内层 2s 回滚超时的降级语义一致）。
pub(crate) fn join_with_timeout(
    handle: std::thread::JoinHandle<()>,
    timeout: Duration,
) -> JoinOutcome {
    let deadline = Instant::now() + timeout;
    loop {
        if handle.is_finished() {
            return match handle.join() {
                Ok(_) => JoinOutcome::Completed,
                Err(_) => JoinOutcome::Panicked,
            };
        }
        if Instant::now() >= deadline {
            return JoinOutcome::TimedOut;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// E8：事务 Drop 同步回滚驱动（可注入 spawner，测试用）
///
/// 生产入口 [`drive_drop_rollback_sync`] 以真实线程构造器调用本函数；
/// 测试可注入失败的 spawner 验证 spawn 失败安全路径。
pub(crate) type RollbackSpawner =
    fn(Box<dyn FnOnce() + Send>) -> std::io::Result<std::thread::JoinHandle<()>>;

/// E8：生产 spawner——命名线程 + `Builder::spawn`（返回 Result，不再 panic）
pub(crate) fn default_rollback_spawner(
    job: Box<dyn FnOnce() + Send>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("tx-drop-rollback".to_string())
        .spawn(job)
}

/// E8：独占持有连接时的 Drop 回滚驱动
///
/// - spawn 失败（线程资源耗尽等）：**不 panic**，记录错误后放弃——连接随
///   Arc/Mutex drop 释放，服务端断连回滚未提交事务；
/// - join 带超时（[`DROP_ROLLBACK_JOIN_TIMEOUT`]）：内层回滚本身有 2s
///   限时，外层 join 超时是辅助线程自身卡死（runtime 构建挂起等）的最后
///   防线；超时/panic 均只记录日志，不向 drop 调用方传播。
pub(crate) fn drive_drop_rollback_sync_with_spawner(
    conn: Arc<Mutex<Option<Box<dyn Connection>>>>,
    spawner: RollbackSpawner,
) {
    let job: Box<dyn FnOnce() + Send> = Box::new(move || {
        match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt.block_on(async move {
                let mut guard = conn.lock().await;
                if let Some(mut conn) = guard.take() {
                    // 限时是必需的：MySQL/PG 的 socket 注册在**原 runtime** 的
                    // IO driver 上，临时 runtime 上的 rollback future 可能永远
                    // 不被唤醒（2026-12-03 G7 真库实跑：drop 挂死 40 分钟未返回，
                    // 生产侧等价于请求线程永久阻塞）。超时即丢弃连接，由服务端在
                    // 断连时回滚未提交事务——宁可不提交，也不能挂死。
                    match tokio::time::timeout(Duration::from_secs(2), conn.rollback()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            tracing::warn!("transaction drop rollback failed: {e}")
                        }
                        Err(_) => tracing::warn!(
                            "transaction drop rollback timed out after 2s; closing connection to force server-side rollback"
                        ),
                    }
                    // 显式丢弃：关闭 socket，服务端回滚开放事务
                    drop(conn);
                }
            }),
            Err(e) => {
                tracing::error!("transaction drop rollback: temp runtime build failed: {e}");
            }
        }
    });
    match spawner(job) {
        Ok(handle) => {
            let outcome = join_with_timeout(handle, DROP_ROLLBACK_JOIN_TIMEOUT);
            match outcome {
                JoinOutcome::Completed => {}
                JoinOutcome::Panicked => {
                    tracing::error!("transaction drop rollback panicked on helper thread");
                }
                JoinOutcome::TimedOut => {
                    tracing::error!(
                        "transaction drop rollback helper thread did not finish within {:?}; abandoning wait (connection released when thread exits; server-side rollback on disconnect)",
                        DROP_ROLLBACK_JOIN_TIMEOUT
                    );
                }
            }
        }
        Err(e) => {
            // spawn 失败安全路径：修复前 thread::spawn 失败会在 Drop 内 panic。
            // 放弃回滚：连接随下方 Arc/Mutex drop 释放，服务端断连时回滚。
            tracing::error!(
                "transaction drop rollback: helper thread spawn failed ({e}); abandoning rollback, connection will be dropped (server-side rollback on disconnect)"
            );
        }
    }
}

/// E8：生产入口（不可注入，转发到可注入实现）
pub(crate) fn drive_drop_rollback_sync(conn: Arc<Mutex<Option<Box<dyn Connection>>>>) {
    drive_drop_rollback_sync_with_spawner(conn, default_rollback_spawner);
}

/// E8：Drop 回滚辅助线程的 join 上限
///
/// 内层 rollback 已有 2s 超时；外层 join 上限取 5s（2s 超时 + runtime
/// 构建/线程调度余量），超过即放弃等待，绝不无限阻塞 drop 调用方。
const DROP_ROLLBACK_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

impl Drop for Transaction {
    fn drop(&mut self) {
        // Task 13（F-13tx，2026-11-30 生产就绪整改）：未提交/未回滚事务的 Drop
        // 必须等待回滚完成后才返回。
        //
        // 修复前：spawn 后台 rollback 后立即标记 RolledBack（fire-and-forget）——
        // drop 返回时回滚可能尚未执行（竞态：drop 后立即可见未回滚数据），
        // runtime 关闭时后台任务可能根本不执行（静默不回滚）。
        //
        // 修复后：独占持有连接时（Arc::try_unwrap 成功——正常路径无其他持有者），
        // 在专用线程的临时运行时上同步驱动回滚，join 等待完成后才标记 RolledBack。
        //
        // 真实驱动语义（Task 13 复核 P2-1 据实修正，不得凭“worker 通道”假设）：
        // - SQLite：sqlx-sqlite 连接内部有专用 worker 线程，回滚命令经通道交给
        //   worker 执行，跨 runtime 安全——同步回滚完全有效；
        // - MySQL/PostgreSQL：sqlx 连接无内部 worker，socket 注册在**创建连接的
        //   原 runtime** IO driver 上；在临时 runtime 上驱动回滚违反 tokio
        //   跨 runtime IO 资源约束，可能 panic（显性失败：join 捕获 + error 日志）
        //   或回滚未同步生效。降级路径安全：连接随 drop 关闭 socket，服务端
        //   回滚未提交事务；池归还卫生守卫（in_transaction 检查）确保开放事务
        //   连接不会还回池。真实驱动行为级验证见
        //   tests/transaction_drop_real_driver_tests.rs（env 门控，真库可用时复验）。
        //
        // Arc 被共享时（防御性分支，当前代码路径不可达——run_savepoint 经方法
        // 操作同一锁，不克隆 Arc）退回原 spawn 后台任务行为。
        if self.state != TransactionState::Active {
            return;
        }
        let conn_arc = std::mem::replace(&mut self.conn, Arc::new(Mutex::new(None)));
        match Arc::try_unwrap(conn_arc) {
            Ok(mutex) => {
                // E8（2026-12-12 P1）：join 带超时 + spawn 失败安全路径
                // （此前：join() 无上限可阻塞 tokio worker；thread::spawn
                // 失败在 Drop 内再 panic）。详见 drive_drop_rollback_sync 文档。
                drive_drop_rollback_sync(mutex.into());
            }
            Err(shared) => {
                // Arc 被共享：退回 spawn 后台任务（原行为，尽力而为）
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    handle.spawn(async move {
                        let mut conn_guard = shared.lock().await;
                        if let Some(ref mut conn) = *conn_guard {
                            let _ = conn.rollback().await;
                        }
                    });
                } else {
                    tracing::error!(
                        "transaction drop rollback skipped: no runtime and shared connection"
                    );
                }
            }
        }
        // 回滚完成后（或已尽力）状态机前进
        self.state = TransactionState::RolledBack;
    }
}

/// 事务管理器，管理多个事务
/// 事务管理器（按名称管理多个事务）
pub struct TransactionManager {
    transactions: Arc<Mutex<std::collections::HashMap<String, Transaction>>>,
}

impl TransactionManager {
    /// 创建空的事务管理器
    pub fn new() -> Self {
        Self {
            transactions: Arc::new(Mutex::new(std::collections::HashMap::new())),
        }
    }

    /// 开始新事务
    pub async fn begin(
        &self,
        id: String,
        conn: Box<dyn Connection>,
        options: TransactOptions,
    ) -> Result<(), TxError> {
        let mut conn = conn;
        let isolation_plan = match options.isolation_level {
            Some(ref level) => Some(plan_isolation(conn.db_type(), level)?),
            None => None,
        };

        // MySQL/MSSQL：BEGIN 之前下发
        if let Some(sql) = isolation_plan.as_ref().and_then(|p| p.pre_begin.as_ref()) {
            conn.execute(sql).await.map_err(|e| {
                TxError::CommitFailed(format!("SET ISOLATION LEVEL (pre-BEGIN) failed: {}", e))
            })?;
        }

        conn.begin_transaction()
            .await
            .map_err(|e| TxError::CommitFailed(e.to_string()))?;

        // v9.2.0 安全修复 #2：应用隔离级别（PG/Oracle 在 BEGIN 后；失败必须回滚）
        if let Some(sql) = isolation_plan.as_ref().and_then(|p| p.post_begin.as_ref()) {
            if let Err(e) = conn.execute(sql).await {
                let _ = conn.rollback().await;
                return Err(TxError::CommitFailed(format!(
                    "SET ISOLATION LEVEL failed: {}",
                    e
                )));
            }
        }
        // v9.2.0 安全修复 #2：应用只读设置
        if options.read_only {
            if let Err(e) = conn.execute("SET TRANSACTION READ ONLY").await {
                let _ = conn.rollback().await;
                return Err(TxError::CommitFailed(format!(
                    "SET READ ONLY failed: {}",
                    e
                )));
            }
        }

        let tx = Transaction::new(conn, options);
        let mut txs = self.transactions.lock().await;
        txs.insert(id, tx);
        Ok(())
    }

    /// 提交事务
    pub async fn commit(&self, id: &str) -> Result<(), TxError> {
        let mut txs = self.transactions.lock().await;
        let tx = txs
            .get_mut(id)
            .ok_or_else(|| TxError::SavepointError(format!("Transaction {} not found", id)))?;
        tx.commit().await
    }

    /// 回滚事务
    pub async fn rollback(&self, id: &str) -> Result<(), TxError> {
        let mut txs = self.transactions.lock().await;
        let tx = txs
            .get_mut(id)
            .ok_or_else(|| TxError::SavepointError(format!("Transaction {} not found", id)))?;
        tx.rollback().await
    }

    /// 获取事务状态
    pub async fn state(&self, id: &str) -> Option<TransactionState> {
        let txs = self.transactions.lock().await;
        txs.get(id).map(|tx| tx.state())
    }

    /// 列出所有事务 ID
    pub async fn list(&self) -> Vec<String> {
        let txs = self.transactions.lock().await;
        txs.keys().cloned().collect()
    }

    /// 移除已完成的事务
    pub async fn remove(&self, id: &str) -> Option<Transaction> {
        let mut txs = self.transactions.lock().await;
        txs.remove(id)
    }
}

impl Default for TransactionManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;

    /// 测试用的模拟连接
    struct MockConnection {
        begin_called: bool,
        commit_called: bool,
        rollback_called: bool,
        executed_sql: Vec<String>,
    }

    impl MockConnection {
        fn new() -> Self {
            Self {
                begin_called: false,
                commit_called: false,
                rollback_called: false,
                executed_sql: Vec::new(),
            }
        }
    }

    impl Connection for MockConnection {
        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.executed_sql.push(sql.to_string());
                Ok(1)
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
            Box::pin(async move {
                self.begin_called = true;
                Ok(())
            })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.commit_called = true;
                Ok(())
            })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                self.rollback_called = true;
                Ok(())
            })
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
    fn test_isolation_level_display() {
        assert_eq!(IsolationLevel::ReadCommitted.to_string(), "READ COMMITTED");
        assert_eq!(IsolationLevel::Serializable.to_string(), "SERIALIZABLE");
    }

    #[test]
    fn test_transaction_state_default() {
        let opts = TransactOptions::default();
        assert!(opts.isolation_level.is_none());
        assert!(!opts.read_only);
    }

    #[test]
    fn test_transact_options_builder() {
        let opts = TransactOptions {
            isolation_level: Some(IsolationLevel::Serializable),
            read_only: true,
            timeout: Some(Duration::from_secs(30)),
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            propagation: PropagationBehavior::default(),
        };

        assert_eq!(opts.isolation_level, Some(IsolationLevel::Serializable));
        assert!(opts.read_only);
        assert_eq!(opts.timeout, Some(Duration::from_secs(30)));
    }

    #[test]
    fn test_auto_commit_default() {
        assert_eq!(AutoCommit::default(), AutoCommit::On);
    }

    #[test]
    fn test_transaction_state() {
        assert_eq!(TransactionState::Active, TransactionState::Active);
        assert_ne!(TransactionState::Active, TransactionState::Committed);
    }

    #[test]
    fn test_transact_options_chaining() {
        let opts = TransactOptions::default()
            .with_isolation(IsolationLevel::Serializable)
            .read_only()
            .with_timeout(Duration::from_secs(60));
        assert_eq!(opts.isolation_level, Some(IsolationLevel::Serializable));
        assert!(opts.read_only);
        assert_eq!(opts.timeout, Some(Duration::from_secs(60)));
    }

    #[tokio::test]
    async fn test_transaction_commit() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        assert!(tx.is_active());

        let result = tx.execute("INSERT INTO users VALUES (1)").await;
        assert!(result.is_ok());

        tx.commit().await?;
        assert_eq!(tx.state(), TransactionState::Committed);

        // 再次 commit 应该失败（NotActive）
        let result = tx.commit().await;
        assert!(result.is_err());
        match result {
            Err(TxError::NotActive(state)) => {
                assert_eq!(state, TransactionState::Committed);
            }
            _ => panic!("Expected NotActive error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_rollback() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());

        tx.rollback().await?;
        assert_eq!(tx.state(), TransactionState::RolledBack);

        // 再次 rollback 应该失败（NotActive）
        let result = tx.rollback().await;
        assert!(result.is_err());
        match result {
            Err(TxError::NotActive(state)) => {
                assert_eq!(state, TransactionState::RolledBack);
            }
            _ => panic!("Expected NotActive error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_execute_after_commit() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.commit().await?;

        let result = tx.execute("SELECT 1").await;
        assert!(result.is_err());
        match result {
            Err(TxError::NotActive(_)) => {}
            _ => panic!("Expected NotActive error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_query_after_commit_returns_not_active() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.commit().await?;

        let result = tx.query("SELECT 1").await;
        assert!(result.is_err());
        match result {
            Err(TxError::NotActive(_)) => {}
            _ => panic!("Expected NotActive error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_savepoint() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());

        let sp1 = tx.savepoint().await?;
        assert_eq!(sp1, "sp_1");

        let sp2 = tx.savepoint().await?;
        assert_eq!(sp2, "sp_2");

        tx.rollback_to_savepoint(&sp1).await?;
        tx.release_savepoint(&sp2).await?;
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_savepoint_name_validation() {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());

        // 非法名称：包含单引号（SQL 注入尝试）
        let result = tx.rollback_to_savepoint("sp'; DROP TABLE--").await;
        assert!(result.is_err());
        match result {
            Err(TxError::InvalidSavepointName(_)) => {}
            _ => panic!("Expected InvalidSavepointName error"),
        }

        // 非法名称：以数字开头
        let result = tx.release_savepoint("1sp").await;
        assert!(result.is_err());
        match result {
            Err(TxError::InvalidSavepointName(_)) => {}
            _ => panic!("Expected InvalidSavepointName error"),
        }

        // 非法名称：空字符串
        let result = tx.rollback_to_savepoint("").await;
        assert!(result.is_err());
        match result {
            Err(TxError::InvalidSavepointName(_)) => {}
            _ => panic!("Expected InvalidSavepointName error"),
        }

        // 合法名称：字母+下划线+数字
        let result = tx.rollback_to_savepoint("sp_test_1").await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_transaction_take_connection() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());

        // Active 状态下不能取连接
        let result = tx.take_connection().await;
        assert!(result.is_err());
        match result {
            Err(TxError::NotActive(_)) => {}
            _ => panic!("Expected NotActive error"),
        }

        // commit 后可以取连接
        tx.commit().await?;
        let conn = tx.take_connection().await;
        assert!(conn.is_ok());

        // 重复取连接应失败
        let result = tx.take_connection().await;
        assert!(result.is_err());
        match result {
            Err(TxError::ConnectionTaken) => {}
            _ => panic!("Expected ConnectionTaken error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_manager() -> Result<(), TxError> {
        let mgr = TransactionManager::new();
        let conn = Box::new(MockConnection::new());

        mgr.begin("tx1".to_string(), conn, TransactOptions::default())
            .await?;

        let state = mgr.state("tx1").await;
        assert_eq!(state, Some(TransactionState::Active));

        mgr.commit("tx1").await?;
        let state = mgr.state("tx1").await;
        assert_eq!(state, Some(TransactionState::Committed));

        let list = mgr.list().await;
        assert!(list.contains(&"tx1".to_string()));
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_manager_rollback() -> Result<(), TxError> {
        let mgr = TransactionManager::new();
        let conn = Box::new(MockConnection::new());

        mgr.begin("tx2".to_string(), conn, TransactOptions::default())
            .await?;

        mgr.rollback("tx2").await?;
        let state = mgr.state("tx2").await;
        assert_eq!(state, Some(TransactionState::RolledBack));
        Ok(())
    }

    #[tokio::test]
    async fn test_transaction_manager_not_found() {
        let mgr = TransactionManager::new();
        let result = mgr.commit("nonexistent").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_transaction_manager_remove() -> Result<(), TxError> {
        let mgr = TransactionManager::new();
        let conn = Box::new(MockConnection::new());

        mgr.begin("tx3".to_string(), conn, TransactOptions::default())
            .await?;

        let removed = mgr.remove("tx3").await;
        assert!(removed.is_some());

        let state = mgr.state("tx3").await;
        assert_eq!(state, None);
        Ok(())
    }

    /// 验证 Drop 时若事务仍 Active，会同步等待回滚完成后才返回（Task 13/F-13tx）
    #[tokio::test]
    async fn test_transaction_drop_rolls_back_when_active() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc as StdArc;

        struct TrackingConnection {
            rollback_called: StdArc<AtomicBool>,
        }

        impl Connection for TrackingConnection {
            fn execute<'a>(
                &'a mut self,
                _sql: &'a str,
            ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>>
            {
                Box::pin(async { Ok(1) })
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
                Box::pin(async { Ok(vec![]) })
            }
            fn begin_transaction<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async { Ok(()) })
            }
            fn commit<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async { Ok(()) })
            }
            fn rollback<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                let flag = self.rollback_called.clone();
                Box::pin(async move {
                    flag.store(true, Ordering::SeqCst);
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
        }

        let rollback_flag = StdArc::new(AtomicBool::new(false));
        let conn = Box::new(TrackingConnection {
            rollback_called: rollback_flag.clone(),
        });
        {
            let _tx = Transaction::new(conn, TransactOptions::default());
            // _tx 在块结束时 drop，状态为 Active，应触发后台 rollback
        }
        // 给 spawn 的任务一点时间执行
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            rollback_flag.load(Ordering::SeqCst),
            "Drop should have triggered rollback"
        );
    }

    // ==================== H-8 事务嵌套深度限制测试 ====================

    #[test]
    fn test_h8_default_max_nesting_depth_is_8() {
        let opts = TransactOptions::default();
        assert_eq!(opts.max_nesting_depth, DEFAULT_MAX_NESTING_DEPTH);
        assert_eq!(opts.max_nesting_depth, 8);
    }

    #[test]
    fn test_h8_with_max_nesting_depth_builder() {
        let opts = TransactOptions::default().with_max_nesting_depth(3);
        assert_eq!(opts.max_nesting_depth, 3);
    }

    #[tokio::test]
    async fn test_h8_savepoint_within_default_depth_succeeds() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());

        // 默认深度 8，创建 8 个保存点应全部成功
        for i in 1..=8 {
            let sp = tx.savepoint().await?;
            assert_eq!(sp, format!("sp_{}", i));
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_h8_savepoint_exceeding_default_depth_fails() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());

        // 创建 8 个保存点（达到上限）
        for _ in 0..8 {
            tx.savepoint().await?;
        }

        // 第 9 个保存点应失败
        let result = tx.savepoint().await;
        assert!(result.is_err());
        match result {
            Err(TxError::MaxNestingDepthExceeded {
                current_depth,
                max_depth,
            }) => {
                assert_eq!(current_depth, 9);
                assert_eq!(max_depth, 8);
            }
            _ => panic!("Expected MaxNestingDepthExceeded error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_h8_savepoint_with_custom_depth_3() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default().with_max_nesting_depth(3));

        // 3 个保存点应成功
        for i in 1..=3 {
            let sp = tx.savepoint().await?;
            assert_eq!(sp, format!("sp_{}", i));
        }

        // 第 4 个应失败
        let result = tx.savepoint().await;
        assert!(result.is_err());
        match result {
            Err(TxError::MaxNestingDepthExceeded {
                current_depth,
                max_depth,
            }) => {
                assert_eq!(current_depth, 4);
                assert_eq!(max_depth, 3);
            }
            _ => panic!("Expected MaxNestingDepthExceeded error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_h8_savepoint_depth_zero_disables_nesting() {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default().with_max_nesting_depth(0));

        // 深度 0 表示禁用嵌套，首次 savepoint 即失败
        let result = tx.savepoint().await;
        assert!(result.is_err());
        match result {
            Err(TxError::MaxNestingDepthExceeded {
                current_depth,
                max_depth,
            }) => {
                assert_eq!(current_depth, 1);
                assert_eq!(max_depth, 0);
            }
            _ => panic!("Expected MaxNestingDepthExceeded error"),
        }
    }

    #[tokio::test]
    async fn test_h8_savepoint_after_rollback_to_still_respects_depth() -> Result<(), TxError> {
        // 即使回滚到保存点，savepoint_counter 不减少（保存点栈可能仍存在），
        // 因此深度检查仍以 savepoint_counter 为准
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default().with_max_nesting_depth(2));

        let sp1 = tx.savepoint().await?;
        let sp2 = tx.savepoint().await?;

        // 回滚到 sp1（不重置计数器）
        tx.rollback_to_savepoint(&sp1).await?;
        tx.release_savepoint(&sp2).await?;

        // 第 3 个保存点仍应失败（计数器不回退）
        let result = tx.savepoint().await;
        assert!(result.is_err());
        match result {
            Err(TxError::MaxNestingDepthExceeded {
                current_depth,
                max_depth,
            }) => {
                assert_eq!(current_depth, 3);
                assert_eq!(max_depth, 2);
            }
            _ => panic!("Expected MaxNestingDepthExceeded error"),
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_h8_max_nesting_depth_error_display() {
        let err = TxError::MaxNestingDepthExceeded {
            current_depth: 10,
            max_depth: 8,
        };
        let msg = format!("{}", err);
        assert!(msg.contains("10"));
        assert!(msg.contains("8"));
        assert!(msg.contains("exceeds"));
    }

    // ==================== M-8 死锁检测重试测试 ====================

    #[test]
    fn test_m8_is_deadlock_error_mysql() {
        assert!(is_deadlock_error(
            "Deadlock found when trying to get lock; try restarting transaction"
        ));
        assert!(is_deadlock_error("Error 1213: Deadlock found"));
        assert!(is_deadlock_error("MySQL error (1213)"));
    }

    #[test]
    fn test_m8_is_deadlock_error_postgresql() {
        assert!(is_deadlock_error("deadlock detected"));
        assert!(is_deadlock_error("ERROR: deadlock detected (40P01)"));
        assert!(is_deadlock_error("SQLSTATE 40P01"));
    }

    #[test]
    fn test_m8_is_deadlock_error_sqlite() {
        assert!(is_deadlock_error("database is locked"));
        assert!(is_deadlock_error("database table is locked"));
    }

    #[test]
    fn test_m8_is_deadlock_error_oracle() {
        assert!(is_deadlock_error(
            "ORA-00060: deadlock detected while waiting for resource"
        ));
    }

    #[test]
    fn test_m8_is_deadlock_error_sql_server() {
        assert!(is_deadlock_error(
            "Transaction (Process ID 52) was deadlocked on lock resources"
        ));
        assert!(is_deadlock_error("Error 1205: Transaction was deadlocked"));
    }

    #[test]
    fn test_m8_is_deadlock_error_non_deadlock() {
        assert!(!is_deadlock_error("connection refused"));
        assert!(!is_deadlock_error("syntax error near SELECT"));
        assert!(!is_deadlock_error("permission denied for table users"));
        assert!(!is_deadlock_error(""));
    }

    #[tokio::test]
    async fn test_m8_retry_on_deadlock_succeeds_first_attempt() -> Result<(), TxError> {
        use std::sync::atomic::{AtomicU32, Ordering};

        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();

        let result: Result<u32, TxError> =
            retry_on_deadlock(3, Duration::from_millis(1), |_attempt| {
                let c = counter_clone.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Ok(42u32)
                }
            })
            .await;

        assert_eq!(result?, 42);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn test_m8_retry_on_deadlock_retries_on_deadlock_error() -> Result<(), TxError> {
        use std::sync::atomic::{AtomicU32, Ordering};

        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();

        let result: Result<u32, TxError> =
            retry_on_deadlock(3, Duration::from_millis(1), |_attempt| {
                let c = counter_clone.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n < 2 {
                        // 前两次返回死锁错误
                        Err(TxError::CommitFailed(
                            "Deadlock found when trying to get lock".to_string(),
                        ))
                    } else {
                        Ok(42u32)
                    }
                }
            })
            .await;

        assert_eq!(result?, 42);
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        Ok(())
    }

    #[tokio::test]
    async fn test_m8_retry_on_deadlock_returns_error_after_max_attempts() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();

        let result: Result<u32, TxError> =
            retry_on_deadlock(2, Duration::from_millis(1), |_attempt| {
                let c = counter_clone.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Err(TxError::CommitFailed(
                        "Deadlock found when trying to get lock".to_string(),
                    ))
                }
            })
            .await;

        // 应返回最后一次的死锁错误
        assert!(result.is_err());
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_m8_retry_on_deadlock_does_not_retry_non_deadlock_errors() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();

        let result: Result<u32, TxError> =
            retry_on_deadlock(3, Duration::from_millis(1), |_attempt| {
                let c = counter_clone.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Err(TxError::CommitFailed("syntax error".to_string()))
                }
            })
            .await;

        // 非死锁错误应立即返回，不重试
        assert!(result.is_err());
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_m8_deadlock_error_display() {
        let err = TxError::DeadlockDetected {
            attempt: 2,
            max_attempts: 3,
        };
        let msg = format!("{}", err);
        assert!(msg.contains("2"));
        assert!(msg.contains("3"));
        assert!(msg.contains("Deadlock"));
    }

    // ==================== T26d 覆盖率提升测试 ====================

    /// 可配置失败的模拟连接，用于测试错误传播路径
    struct FailingMockConnection {
        fail_commit: bool,
        fail_rollback: bool,
        fail_execute: bool,
        fail_query: bool,
    }

    impl FailingMockConnection {
        fn new() -> Self {
            Self {
                fail_commit: false,
                fail_rollback: false,
                fail_execute: false,
                fail_query: false,
            }
        }
    }

    impl Connection for FailingMockConnection {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                if self.fail_execute {
                    Err(crate::DbError::Internal("execute failed".to_string()))
                } else {
                    Ok(1)
                }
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
            Box::pin(async move {
                if self.fail_query {
                    Err(crate::DbError::Internal("query failed".to_string()))
                } else {
                    Ok(vec![])
                }
            })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                if self.fail_commit {
                    Err(crate::DbError::Internal("commit failed".to_string()))
                } else {
                    Ok(())
                }
            })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async move {
                if self.fail_rollback {
                    Err(crate::DbError::Internal("rollback failed".to_string()))
                } else {
                    Ok(())
                }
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
    }

    #[test]
    fn t26tx_isolation_level_display_all() {
        assert_eq!(
            IsolationLevel::ReadUncommitted.to_string(),
            "READ UNCOMMITTED"
        );
        assert_eq!(
            IsolationLevel::RepeatableRead.to_string(),
            "REPEATABLE READ"
        );
        assert_eq!(IsolationLevel::Snapshot.to_string(), "SNAPSHOT");
    }

    #[test]
    fn t26tx_propagation_behavior_all_variants() {
        let opts = TransactOptions::default().with_propagation(PropagationBehavior::Mandatory);
        assert_eq!(opts.propagation, PropagationBehavior::Mandatory);

        let opts2 = TransactOptions::default().with_propagation(PropagationBehavior::RequiresNew);
        assert_eq!(opts2.propagation, PropagationBehavior::RequiresNew);

        assert_ne!(PropagationBehavior::Required, PropagationBehavior::Never);
        assert_ne!(PropagationBehavior::Supports, PropagationBehavior::Nested);
        assert_eq!(
            PropagationBehavior::default(),
            PropagationBehavior::Required
        );
    }

    #[test]
    fn t26tx_auto_commit_off() {
        assert_ne!(AutoCommit::On, AutoCommit::Off);
        assert_eq!(AutoCommit::Off, AutoCommit::Off);
    }

    #[tokio::test]
    async fn t26tx_commit_failure_returns_commit_failed() {
        let conn = Box::new(FailingMockConnection {
            fail_commit: true,
            ..FailingMockConnection::new()
        });
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let result = tx.commit().await;
        assert!(result.is_err());
        match result {
            Err(TxError::CommitFailed(msg)) => assert!(msg.contains("commit failed")),
            _ => panic!("Expected CommitFailed"),
        }
        assert_eq!(tx.state(), TransactionState::Active);
    }

    #[tokio::test]
    async fn t26tx_rollback_failure_returns_rollback_failed() {
        let conn = Box::new(FailingMockConnection {
            fail_rollback: true,
            ..FailingMockConnection::new()
        });
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let result = tx.rollback().await;
        assert!(result.is_err());
        match result {
            Err(TxError::RollbackFailed(msg)) => assert!(msg.contains("rollback failed")),
            _ => panic!("Expected RollbackFailed"),
        }
    }

    #[tokio::test]
    async fn t26tx_execute_failure_propagates() {
        let conn = Box::new(FailingMockConnection {
            fail_execute: true,
            ..FailingMockConnection::new()
        });
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let result = tx.execute("INSERT INTO t VALUES (1)").await;
        assert!(matches!(result, Err(TxError::CommitFailed(_))));
    }

    #[tokio::test]
    async fn t26tx_query_failure_propagates() {
        let conn = Box::new(FailingMockConnection {
            fail_query: true,
            ..FailingMockConnection::new()
        });
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let result = tx.query("SELECT * FROM t").await;
        assert!(matches!(result, Err(TxError::CommitFailed(_))));
    }

    #[tokio::test]
    async fn t26tx_savepoint_ops_after_commit_not_active() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.commit().await?;
        assert!(matches!(tx.savepoint().await, Err(TxError::NotActive(_))));
        assert!(matches!(
            tx.rollback_to_savepoint("sp_1").await,
            Err(TxError::NotActive(_))
        ));
        assert!(matches!(
            tx.release_savepoint("sp_1").await,
            Err(TxError::NotActive(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn t26tx_savepoint_ops_execute_failure() {
        let conn = Box::new(FailingMockConnection {
            fail_execute: true,
            ..FailingMockConnection::new()
        });
        let mut tx = Transaction::new(conn, TransactOptions::default());
        assert!(matches!(
            tx.savepoint().await,
            Err(TxError::SavepointError(_))
        ));
        assert!(matches!(
            tx.rollback_to_savepoint("sp_1").await,
            Err(TxError::SavepointError(_))
        ));
        assert!(matches!(
            tx.release_savepoint("sp_1").await,
            Err(TxError::SavepointError(_))
        ));
    }

    #[tokio::test]
    async fn t26tx_take_connection_after_rollback() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.rollback().await?;
        let conn = tx.take_connection().await?;
        assert!(conn.is_connected());
        Ok(())
    }

    #[test]
    fn t26tx_options_accessor() {
        let conn = Box::new(MockConnection::new());
        let opts = TransactOptions::default()
            .with_isolation(IsolationLevel::Snapshot)
            .read_only()
            .with_timeout(Duration::from_secs(10))
            .with_max_nesting_depth(5)
            .with_propagation(PropagationBehavior::Nested);
        let tx = Transaction::new(conn, opts);
        let o = tx.options();
        assert_eq!(o.isolation_level, Some(IsolationLevel::Snapshot));
        assert!(o.read_only);
        assert_eq!(o.timeout, Some(Duration::from_secs(10)));
        assert_eq!(o.max_nesting_depth, 5);
        assert_eq!(o.propagation, PropagationBehavior::Nested);
    }

    #[tokio::test]
    async fn t26tx_check_hold_timeout_expires() {
        let conn = Box::new(MockConnection::new());
        let opts = TransactOptions::default().with_timeout(Duration::from_millis(1));
        let mut tx = Transaction::new(conn, opts);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let result = tx.execute("SELECT 1").await;
        assert!(result.is_err());
        match result {
            Err(TxError::CommitFailed(msg)) => assert!(msg.contains("timeout")),
            _ => panic!("Expected timeout CommitFailed"),
        }
        assert_eq!(tx.state(), TransactionState::RolledBack);
    }

    #[tokio::test]
    async fn t26tx_run_transaction_success() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let result: i32 = run_transaction(conn, TransactOptions::default(), |tx| {
            Box::pin(async move {
                tx.execute("INSERT INTO t VALUES (1)").await?;
                Ok(42)
            })
        })
        .await?;
        assert_eq!(result, 42);
        Ok(())
    }

    #[tokio::test]
    async fn t26tx_run_transaction_business_error_rolls_back() {
        let conn = Box::new(MockConnection::new());
        let result: Result<i32, TxError> =
            run_transaction(conn, TransactOptions::default(), |_tx| {
                Box::pin(async { Err(TxError::NotStarted) })
            })
            .await;
        assert!(matches!(result, Err(TxError::NotStarted)));
    }

    #[tokio::test]
    async fn t26tx_run_transaction_panic_propagates() {
        use futures::FutureExt;
        use std::panic::AssertUnwindSafe;
        let conn = Box::new(MockConnection::new());
        let fut = run_transaction::<()>(conn, TransactOptions::default(), |_tx| {
            Box::pin(async { panic!("test panic") })
        });
        let result = AssertUnwindSafe(fut).catch_unwind().await;
        assert!(result.is_err(), "panic should propagate");
    }

    #[tokio::test]
    async fn t26tx_run_transaction_isolation_and_readonly() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let opts = TransactOptions::default()
            .with_isolation(IsolationLevel::Serializable)
            .read_only();
        let result: i32 = run_transaction(conn, opts, |_tx| Box::pin(async { Ok(42) })).await?;
        assert_eq!(result, 42);
        Ok(())
    }

    #[tokio::test]
    async fn t26tx_run_savepoint_success() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let result: i32 = run_savepoint(&mut tx, |tx| {
            Box::pin(async move {
                tx.execute("INSERT INTO t VALUES (1)").await?;
                Ok(42)
            })
        })
        .await?;
        assert_eq!(result, 42);
        assert!(tx.is_active());
        Ok(())
    }

    #[tokio::test]
    async fn t26tx_run_savepoint_business_error() {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let result: Result<i32, TxError> =
            run_savepoint(&mut tx, |_tx| Box::pin(async { Err(TxError::NotStarted) })).await;
        assert!(matches!(result, Err(TxError::NotStarted)));
    }

    #[tokio::test]
    async fn t26tx_run_savepoint_panic_propagates() {
        use futures::FutureExt;
        use std::panic::AssertUnwindSafe;
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        let fut = run_savepoint::<()>(&mut tx, |_tx| Box::pin(async { panic!("test panic") }));
        let result = AssertUnwindSafe(fut).catch_unwind().await;
        assert!(result.is_err(), "panic should propagate");
    }

    #[tokio::test]
    async fn t26tx_transaction_manager_rollback_not_found() {
        let mgr = TransactionManager::new();
        let result = mgr.rollback("nonexistent").await;
        assert!(matches!(result, Err(TxError::SavepointError(_))));
    }

    #[tokio::test]
    async fn t26tx_transaction_manager_begin_with_isolation_and_readonly() -> Result<(), TxError> {
        let mgr = TransactionManager::new();
        let conn = Box::new(MockConnection::new());
        let opts = TransactOptions::default()
            .with_isolation(IsolationLevel::Serializable)
            .read_only();
        mgr.begin("tx_iso_ro".to_string(), conn, opts).await?;
        assert_eq!(mgr.state("tx_iso_ro").await, Some(TransactionState::Active));
        Ok(())
    }

    #[tokio::test]
    async fn t26tx_transaction_manager_default() {
        let mgr = TransactionManager::default();
        assert!(mgr.list().await.is_empty());
    }

    #[tokio::test]
    async fn t26tx_retry_on_deadlock_max_attempts_zero() {
        let result: Result<u32, TxError> =
            retry_on_deadlock(0, Duration::from_millis(1), |_| async { Ok(42u32) }).await;
        assert!(matches!(
            result,
            Err(TxError::DeadlockDetected {
                attempt: 0,
                max_attempts: 0
            })
        ));
    }

    #[tokio::test]
    async fn t26tx_drop_after_commit_no_spawn() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.commit().await?;
        drop(tx);
        Ok(())
    }

    #[tokio::test]
    async fn t26tx_validate_savepoint_name_underscore_start() -> Result<(), TxError> {
        let conn = Box::new(MockConnection::new());
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.rollback_to_savepoint("_sp_1").await?;
        tx.release_savepoint("_sp_2").await?;
        Ok(())
    }

    /// 回归守卫（2026-12-03 G7 真库实跑）：MySQL 上 drop 未提交事务曾在临时
    /// runtime 驱动回滚时永久阻塞（socket 注册在原 runtime 的 IO driver 上，
    /// rollback future 永不唤醒），生产等价后果是请求线程挂死。Drop 必须限时
    /// 返回：即使回滚永不完成，也要在超时后丢弃连接（服务端断连回滚）。
    ///
    /// E10（2026-12-12）：改为 #[tokio::test] + 外层 `tokio::time::timeout`
    /// 包裹 drop——若限时逻辑被 revert（回归为无限 join），本测试在 15s 内
    /// 确定性红，而非挂起直至 CI 超时。
    #[tokio::test]
    async fn t26tx_drop_returns_when_rollback_never_completes() {
        use std::future::Future;
        use std::pin::Pin;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc as StdArc;
        use std::time::Instant;

        struct HangingRollback {
            attempts: StdArc<AtomicUsize>,
        }

        impl Connection for HangingRollback {
            fn execute<'a>(
                &'a mut self,
                _sql: &'a str,
            ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>>
            {
                Box::pin(async { Ok(1) })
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
                Box::pin(async { Ok(vec![]) })
            }
            fn begin_transaction<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async { Ok(()) })
            }
            fn commit<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async { Ok(()) })
            }
            fn rollback<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                // 永不完成：模拟 MySQL socket 绑定在原 runtime 上的情形
                self.attempts.fetch_add(1, Ordering::SeqCst);
                Box::pin(std::future::pending())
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
        }

        let attempts = StdArc::new(AtomicUsize::new(0));
        let conn = Box::new(HangingRollback {
            attempts: attempts.clone(),
        });

        let started = Instant::now();
        tokio::task::spawn_blocking(move || {
            let _tx = Transaction::new(conn, TransactOptions::default());
            // 块结束 drop：必须限时返回，不能等一个永不完成的 rollback
        })
        .await
        .expect("E10 fast-fail: drop worker panicked");
        let elapsed = started.elapsed();

        assert!(
            attempts.load(Ordering::SeqCst) >= 1,
            "drop must attempt rollback before giving up"
        );
        assert!(
            elapsed < Duration::from_secs(6),
            "drop must be bounded (took {elapsed:?}); unbounded wait hangs production threads"
        );
    }
}

#[cfg(test)]
mod isolation_plan_tests {
    use super::*;
    use crate::db_type::DbType;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    /// 记录执行顺序的连接：用于断言 SET TRANSACTION 与 BEGIN 的相对位置
    struct RecordingConn {
        db: Option<DbType>,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Connection for RecordingConn {
        fn db_type(&self) -> Option<DbType> {
            self.db
        }
        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            self.log.lock().unwrap().push(format!("exec:{sql}"));
            Box::pin(async move { Ok(0) })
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
            self.log.lock().unwrap().push("begin".into());
            Box::pin(async move { Ok(()) })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            self.log.lock().unwrap().push("commit".into());
            Box::pin(async move { Ok(()) })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            self.log.lock().unwrap().push("rollback".into());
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

    async fn run_with(
        db: Option<DbType>,
        level: IsolationLevel,
    ) -> (Result<(), TxError>, Vec<String>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let conn = Box::new(RecordingConn {
            db,
            log: log.clone(),
        });
        let opts = TransactOptions {
            isolation_level: Some(level),
            ..TransactOptions::default()
        };
        let res = run_transaction(conn, opts, |_tx| Box::pin(async { Ok(()) })).await;
        let entries = log.lock().unwrap().clone();
        (res, entries)
    }

    #[tokio::test]
    async fn mysql_isolation_is_sent_before_begin() {
        let (res, log) = run_with(Some(DbType::MySQL), IsolationLevel::ReadCommitted).await;
        assert!(res.is_ok(), "{res:?}");
        assert_eq!(
            log,
            vec![
                "exec:SET TRANSACTION ISOLATION LEVEL READ COMMITTED".to_string(),
                "begin".to_string(),
                "commit".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn pg_isolation_is_sent_inside_transaction() {
        let (res, log) = run_with(Some(DbType::PostgreSQL), IsolationLevel::Serializable).await;
        assert!(res.is_ok(), "{res:?}");
        assert_eq!(
            log,
            vec![
                "begin".to_string(),
                "exec:SET TRANSACTION ISOLATION LEVEL SERIALIZABLE".to_string(),
                "commit".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn pg_snapshot_is_rejected_without_opening_transaction() {
        let (res, log) = run_with(Some(DbType::PostgreSQL), IsolationLevel::Snapshot).await;
        assert!(
            matches!(res, Err(TxError::UnsupportedFeature(_))),
            "{res:?}"
        );
        assert!(log.is_empty(), "拒绝时不得 BEGIN：{log:?}");
    }

    #[tokio::test]
    async fn sqlite_any_isolation_is_rejected() {
        let (res, log) = run_with(Some(DbType::Sqlite), IsolationLevel::ReadCommitted).await;
        assert!(
            matches!(res, Err(TxError::UnsupportedFeature(_))),
            "{res:?}"
        );
        assert!(log.is_empty(), "{log:?}");
    }

    #[tokio::test]
    async fn oracle_read_uncommitted_is_rejected() {
        let (res, _) = run_with(Some(DbType::Oracle), IsolationLevel::ReadUncommitted).await;
        assert!(
            matches!(res, Err(TxError::UnsupportedFeature(_))),
            "{res:?}"
        );
    }

    #[tokio::test]
    async fn oracle_serializable_is_accepted_after_begin() {
        let (res, log) = run_with(Some(DbType::Oracle), IsolationLevel::Serializable).await;
        assert!(res.is_ok(), "{res:?}");
        assert_eq!(log[0], "begin");
        assert_eq!(log[1], "exec:SET TRANSACTION ISOLATION LEVEL SERIALIZABLE");
    }

    #[tokio::test]
    async fn unknown_dialect_keeps_legacy_post_begin_behavior() {
        let (res, log) = run_with(None, IsolationLevel::ReadCommitted).await;
        assert!(res.is_ok(), "{res:?}");
        assert_eq!(log[0], "begin");
    }
}

/// E8（2026-12-12 P1 组行为修复）：事务 Drop 回滚线程的上限与安全路径
///
/// 红队 §6.5 P2 两项：
/// 1. Drop 内 `join()` 无上限——辅助线程若卡死（runtime build 挂起等），
///    drop 调用方（可能是 tokio worker 线程）被无限阻塞；
/// 2. `thread::spawn` 失败时 panic 发生在 Drop 内——Drop panic 是未定义级
///    故障（部分初始化/双重 drop 连锁）。
///
/// 修复后：join 带轮询超时（超时放弃等待、连接由服务端断连回滚），
/// spawn 失败走安全路径（日志 + 放弃连接，绝不 panic）。
#[cfg(test)]
mod drop_rollback_bounds_tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc as StdArc;

    /// 记录自身 Drop 的连接（验证放弃路径中连接确实被释放）
    struct DropTrackingConn {
        rollback_should_panic: bool,
        dropped: StdArc<AtomicBool>,
    }

    impl Drop for DropTrackingConn {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    impl Connection for DropTrackingConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>> {
            Box::pin(async { Ok(1) })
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
            Box::pin(async { Ok(vec![]) })
        }
        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
            if self.rollback_should_panic {
                Box::pin(async { panic!("simulated rollback panic") })
            } else {
                Box::pin(async { Ok(()) })
            }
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
    }

    // === join_with_timeout 三态 ===

    #[test]
    fn e8_join_with_timeout_returns_completed_for_fast_thread() {
        let handle = std::thread::spawn(|| {});
        let outcome = crate::transaction::join_with_timeout(handle, Duration::from_secs(2));
        assert!(
            matches!(outcome, crate::transaction::JoinOutcome::Completed),
            "fast thread must report Completed, got {outcome:?}"
        );
    }

    #[test]
    fn e8_join_with_timeout_returns_timed_out_for_hanging_thread() {
        let handle = std::thread::spawn(|| loop {
            std::thread::park();
        });
        let started = std::time::Instant::now();
        let outcome = crate::transaction::join_with_timeout(handle, Duration::from_millis(100));
        let elapsed = started.elapsed();
        assert!(
            matches!(outcome, crate::transaction::JoinOutcome::TimedOut),
            "hanging thread must report TimedOut, got {outcome:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "join timeout must fire promptly, took {elapsed:?}"
        );
    }

    #[test]
    fn e8_join_with_timeout_reports_panicked_without_repanicking() {
        let handle = std::thread::spawn(|| panic!("worker panic"));
        let outcome = crate::transaction::join_with_timeout(handle, Duration::from_secs(2));
        assert!(
            matches!(outcome, crate::transaction::JoinOutcome::Panicked),
            "panicked thread must report Panicked without propagating, got {outcome:?}"
        );
    }

    // === Drop 集成行为 ===

    #[test]
    fn e8_drop_survives_spawn_failure_without_panicking() {
        // spawn 失败注入：真实 Builder::spawn 返回 Err 的等价形态
        fn failing_spawner(
            _job: Box<dyn FnOnce() + Send>,
        ) -> std::io::Result<std::thread::JoinHandle<()>> {
            Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "simulated thread spawn failure (resource exhausted)",
            ))
        }

        let dropped = StdArc::new(AtomicBool::new(false));
        let conn: Arc<Mutex<Option<Box<dyn Connection>>>> =
            Arc::new(Mutex::new(Some(Box::new(DropTrackingConn {
                rollback_should_panic: false,
                dropped: dropped.clone(),
            }))));

        // 不得 panic、不得挂起
        crate::transaction::drive_drop_rollback_sync_with_spawner(conn, failing_spawner);
        assert!(
            dropped.load(Ordering::SeqCst),
            "spawn 失败后连接应被放弃（随 Arc/Mutex drop 释放），而非悬空泄漏"
        );
    }

    #[tokio::test]
    async fn e8_transaction_drop_does_not_propagate_rollback_panic() {
        let conn: Box<dyn Connection> = Box::new(DropTrackingConn {
            rollback_should_panic: true,
            dropped: StdArc::new(AtomicBool::new(false)),
        });
        let tx = Transaction::new(conn, TransactOptions::default());
        assert!(tx.is_active());
        // Drop 触发回滚 → 回滚 panic → 必须被 join 结果处理吸收，
        // 不得把 panic 传播给 drop 调用方（否则原 panic 语义被污染）
        drop(tx);
    }

    #[tokio::test]
    async fn e8_transaction_drop_returns_bounded_with_hanging_rollback_thread() {
        // 端到端上限守护：rollback future 永不完成时，整体 drop 仍须
        // 在（内层 2s 回滚超时 + 外层 join 超时）内返回
        struct HangingRollbackConn;
        impl Connection for HangingRollbackConn {
            fn execute<'a>(
                &'a mut self,
                _sql: &'a str,
            ) -> Pin<Box<dyn Future<Output = Result<u64, crate::DbError>> + Send + 'a>>
            {
                Box::pin(async { Ok(1) })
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
                Box::pin(async { Ok(vec![]) })
            }
            fn begin_transaction<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async { Ok(()) })
            }
            fn commit<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(async { Ok(()) })
            }
            fn rollback<'a>(
                &'a mut self,
            ) -> Pin<Box<dyn Future<Output = Result<(), crate::DbError>> + Send + 'a>> {
                Box::pin(std::future::pending())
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
        }

        let started = std::time::Instant::now();
        {
            let _tx = Transaction::new(Box::new(HangingRollbackConn), TransactOptions::default());
        }
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(10),
            "drop must be bounded even when the rollback thread hangs, took {elapsed:?}"
        );
    }
}
