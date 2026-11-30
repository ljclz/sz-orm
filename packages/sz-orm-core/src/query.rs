//! 查询构造器
//!
//! 提供类似 ThinkORM 的链式查询构造 API
//!
//! # P0-1 软删除集成（v1.3.0+）
//!
//! 当 `M: Model` 实现了 `soft_delete_field()` 返回 `Some(field)` 时，
//! `QueryBuilder` 会在以下场景自动追加 `WHERE {field} IS NULL`：
//! - `build_select` / `build_select_with_params`
//! - `build_count` / `build_exists` / `build_max` / `build_min` / `build_sum` / `build_avg`
//! - `build_update` / `build_update_with_params`（防止更新已删除记录）
//! - `build_delete` / `build_delete_with_params`（自动转为 `UPDATE SET {field} = NOW()`）
//!
//! 使用 `without_soft_delete()` 可临时禁用软删除过滤（用于查询已删除记录）。
//!
//! # P0-2 参数化 WHERE 条件（v1.3.0+）
//!
//! 新增类型安全的参数化 WHERE API：
//! - `where_eq(field, value)` / `where_ne` / `where_gt` / `where_ge` / `where_lt` / `where_le`
//! - `where_like(field, pattern)`
//!
//! 这些方法使用 `?` 占位符 + `Value` 绑定，杜绝 SQL 注入。
//! v5.0.0 已移除 `where_cond(condition: impl Into<String>)` 字符串拼接 API（注入风险）。

use crate::db_type::DbType;
use crate::dialect::Dialect;
use crate::dialect::LockType;
use crate::model::Model;
use crate::typed::TypedColumn;
use crate::value::Value;
use std::fmt;
use std::fmt::Write as _;
use std::time::Duration;
use sz_orm_macros::{api_beta, api_stable};

/// 用于构造 SQL 查询的查询构造器
pub struct QueryBuilder<M: Model> {
    table: Option<String>,
    select_columns: Vec<String>,
    select_mode: crate::partial_model::SelectMode,
    where_conditions: Vec<WhereCondition>,
    order_by: Vec<OrderClause>,
    group_by: Vec<String>,
    having_conditions: Vec<WhereCondition>,
    limit_value: Option<usize>,
    offset_value: Option<usize>,
    joins: Vec<JoinClause>,
    dialect: Box<dyn Dialect>,
    /// v6.4.0：方言种类枚举（用于 match 分发替代 vtable 查找）
    ///
    /// 当 `perf-enum-dispatch` feature 启用时，热路径优先用 `dialect_kind.quote_into()`
    /// 替代 `dialect.quote_into()`，避免动态分发的 vtable 间接寻址开销。
    /// 未知方言（`DialectKind::from_db_type` 返回 `None`）回退到 `dialect.quote_into()`。
    #[cfg(feature = "perf-enum-dispatch")]
    dialect_kind: Option<crate::dialect::DialectKind>,
    /// P0-1：是否禁用软删除过滤（true 表示禁用，查询包含已删除记录）
    soft_delete_disabled: bool,
    /// P0-3：当前租户 ID（运行时注入）。设置后自动追加 `WHERE {tenant_field} = ?`
    tenant_id_value: Option<i64>,
    /// P0-3：是否禁用租户过滤（true 表示禁用，跨租户查询）
    tenant_disabled: bool,
    /// P2-5：Keyset 分页游标条件（field, value, direction）
    ///
    /// 设置后，`build_select`/`build_select_with_params` 会追加 `WHERE {field} > ?` 或
    /// `WHERE {field} < ?` 条件（取决于排序方向），实现基于游标的高效分页。
    /// 与 OFFSET 分页相比，Keyset 分页在大数据集下性能稳定，不受数据插入/删除影响。
    keyset_cursor: Option<KeysetCursor>,
    /// P2-2：查询缓存 TTL（TASK-022）
    ///
    /// 设置后，查询结果会被缓存指定时长。相同 SQL + 参数在 TTL 内返回缓存结果。
    /// 空结果也会缓存（TTL 缩短为 1/10），避免缓存穿透。
    cache_ttl: Option<Duration>,
    /// P2-3：行锁类型（TASK-025/026）
    ///
    /// 设置后，`build_select`/`build_select_with_params` 会在 SQL 末尾追加锁子句。
    /// - `ForUpdate`：排他锁（`FOR UPDATE`）
    /// - `Shared`：共享锁（`FOR SHARE` / `LOCK IN SHARE MODE`）
    ///
    /// SQLite 不支持行锁，设置后会返回 `DbError::QueryError`。
    lock_type: Option<LockType>,
    /// MY10 边界补齐 B4：CTE 子句（`WITH [RECURSIVE] name AS (...)` 前缀）
    ///
    /// 仅 `build_select_with_params` 与 `sql()` 渲染（UPDATE/DELETE 的 CTE
    /// 语法各方言差异大，不在本能力范围）。CTE 参数先于主查询参数绑定。
    ctes: Vec<CteClause>,
    /// P2-4：INSERT OR IGNORE 标志（TASK-028）
    ///
    /// 设置后，`build_insert` 会生成 `INSERT IGNORE INTO`（MySQL）或
    /// `INSERT OR IGNORE INTO`（PG/SQLite），避免主键/唯一键冲突时报错。
    insert_or_ignore: bool,
    /// v4.7.0 REQ-V47-006：RLS 策略增强器（启用 `tenant-quota-rls-enhanced` feature 时生效）
    ///
    /// 设置后，`build_where_clause_with_params_options` 会追加增强 RLS 条件
    ///（多条件组合 + 参数化绑定），在租户条件之后。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    rls_enhancer: Option<std::sync::Arc<crate::tenant_quota_rls::RlsPolicyEnhancer>>,
    #[allow(dead_code)]
    model: std::marker::PhantomData<M>,
}

/// MY10 边界补齐 B4：CTE 子句
///
/// 通过 [`QueryBuilder::with_cte`] / [`QueryBuilder::with_recursive_cte`] 添加；
/// 仅 `build_select_with_params` 与 `sql()` 渲染。CTE 参数先于主查询参数绑定
/// （MySQL 占位符从左到右对齐）。
#[derive(Debug, Clone)]
pub struct CteClause {
    /// CTE 名称（经 validate_identifier_with_max 校验）
    pub name: String,
    /// CTE 查询体（调用方信任的逃生口，同 `select_expr` 口径；可含 `?` 占位符）
    pub sql: String,
    /// CTE 参数（先于主查询参数绑定）
    pub params: Vec<Value>,
    /// 是否递归（任一 CTE 递归时整条子句以 `WITH RECURSIVE` 开头——MySQL/PG 语法）
    pub recursive: bool,
}

/// P2-5：Keyset 分页游标
///
/// 表示一个基于排序字段值的分页游标。结合 `ORDER BY {field} {direction}` 和
/// `WHERE {field} {op} ?` 实现游标分页。
///
/// - `After(value)` + `Asc`：查询 `field > value` 的记录（下一页）
/// - `Before(value)` + `Desc`：查询 `field < value` 的记录（上一页）
#[derive(Debug, Clone)]
struct KeysetCursor {
    /// 排序字段名
    field: String,
    /// 游标值（上一页/下一页最后一行的该字段值）
    value: Value,
    /// 游标方向：After = 下一页（field > value），Before = 上一页（field < value）
    direction: KeysetDirection,
}

/// P2-5：Keyset 游标方向
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeysetDirection {
    /// 下一页：`WHERE field > cursor_value`（配合 ASC 排序）
    After,
    /// 上一页：`WHERE field < cursor_value`（配合 DESC 排序）
    Before,
}

/// 聚合表达式（HAVING 条件专用，审计 M-5）
///
/// 函数名限制在 COUNT/SUM/AVG/MIN/MAX 白名单；`Sum`/`Avg`/`Min`/`Max`
/// 内列名须通过 `sql_safety::validate_identifier` 校验并 quote。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AggExpr {
    /// `COUNT(*)`
    CountStar,
    /// `SUM(column)`
    Sum(String),
    /// `AVG(column)`
    Avg(String),
    /// `MIN(column)`
    Min(String),
    /// `MAX(column)`
    Max(String),
}

impl AggExpr {
    /// 校验聚合表达式（列名标识符校验），失败返回 `DbError::InvalidInput`
    pub fn validate(&self) -> Result<(), crate::DbError> {
        match self {
            AggExpr::CountStar => Ok(()),
            AggExpr::Sum(col) | AggExpr::Avg(col) | AggExpr::Min(col) | AggExpr::Max(col) => {
                crate::sql_safety::validate_identifier(col, "aggregate column")
            }
        }
    }

    /// 渲染为 SQL 片段（`COUNT(*)` / `SUM(\`col\`)`），调用前须已通过 [`Self::validate`]
    fn render(&self, dialect: &dyn crate::dialect::Dialect) -> String {
        match self {
            AggExpr::CountStar => "COUNT(*)".to_string(),
            AggExpr::Sum(col) => format!("SUM({})", dialect.quote(col)),
            AggExpr::Avg(col) => format!("AVG({})", dialect.quote(col)),
            AggExpr::Min(col) => format!("MIN({})", dialect.quote(col)),
            AggExpr::Max(col) => format!("MAX({})", dialect.quote(col)),
        }
    }
}

/// 将条件 SQL 中的 `?` 占位符按顺序替换为内联字面量
///
/// 用于无参数绑定的 SQL 构建路径（`build_select` 等）。`values` 为空时
/// 原样返回（如 R9 默认拒绝的恒假条件 `1 = 0`）。
fn inline_condition_values(mut sql: String, values: &[Value], dialect: &dyn Dialect) -> String {
    for value in values {
        sql = sql.replacen('?', &value.to_param_with_dialect(dialect), 1);
    }
    sql
}

/// HAVING 比较运算符（审计 M-5）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HavingOp {
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `<`
    Lt,
    /// `<=`
    Le,
}

impl HavingOp {
    /// SQL 运算符文本
    pub fn as_sql(&self) -> &'static str {
        match self {
            HavingOp::Eq => "=",
            HavingOp::Ne => "!=",
            HavingOp::Gt => ">",
            HavingOp::Ge => ">=",
            HavingOp::Lt => "<",
            HavingOp::Le => "<=",
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum WhereCondition {
    /// 原始字符串条件（AND）— **存在注入风险，不推荐使用**
    ///
    /// 保留以兼容复杂表达式如 `age > 18 AND status = 'active'`。
    /// 调用方必须确保字符串来自可信来源。
    And(String),
    /// 原始字符串条件（OR）— **存在注入风险，不推荐使用**
    Or(String),
    /// M-5：参数化 HAVING 条件 `<聚合> <op> ?`，值走绑定参数
    Having(AggExpr, HavingOp, Value),
    /// P0-2：参数化等值条件 `field = ?`
    Eq(String, Value),
    /// P0-2：参数化不等条件 `field != ?`
    Ne(String, Value),
    /// P0-2：参数化大于条件 `field > ?`
    Gt(String, Value),
    /// P0-2：参数化大于等于条件 `field >= ?`
    Ge(String, Value),
    /// P0-2：参数化小于条件 `field < ?`
    Lt(String, Value),
    /// P0-2：参数化小于等于条件 `field <= ?`
    Le(String, Value),
    /// P0-2：参数化 LIKE 条件 `field LIKE ?`
    Like(String, Value),
    /// P0-2：参数化 OR 等值条件 `OR field = ?`
    OrEq(String, Value),
    /// P0-2：参数化 OR 不等条件 `OR field != ?`
    OrNe(String, Value),
    /// P0-2：参数化 OR 大于条件 `OR field > ?`
    OrGt(String, Value),
    /// P0-2：参数化 OR 大于等于条件 `OR field >= ?`
    OrGe(String, Value),
    /// P0-2：参数化 OR 小于条件 `OR field < ?`
    OrLt(String, Value),
    /// P0-2：参数化 OR 小于等于条件 `OR field <= ?`
    OrLe(String, Value),
    /// P0-2：参数化 OR LIKE 条件 `OR field LIKE ?`
    OrLike(String, Value),
    In(String, Vec<Value>),
    NotIn(String, Vec<Value>),
    Between(String, Value, Value),
    NotBetween(String, Value, Value),
    Null(String),
    NotNull(String),
    Exists(String),
    NotExists(String),
    /// M4-T4.3: 类型化表达式条件（参数化 SQL 片段 + 参数值）
    TypedExpr(String, Vec<Value>),
}

#[derive(Debug, Clone)]
struct OrderClause {
    field: String,
    direction: OrderDirection,
}

#[derive(Debug, Clone)]
enum OrderDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum JoinClause {
    Inner(String, String, String),
    Left(String, String, String),
    Right(String, String, String),
    Cross(String, String),
    /// 关联关系 JOIN（P-F-2, v2.1.0）：存储 (join_kind, from_table, from_key, to_table, to_key)
    /// 渲染为 `{join_kind} {quote(to_table)} ON {quote(from_table)}.{quote(from_key)} = {quote(to_table)}.{quote(to_key)}`
    Relation(
        crate::relation_trait::JoinKind,
        String,
        String,
        String,
        String,
    ),
}

/// v6.4.0：将 usize 数字写入 buf，无中间分配（替代 `write!` 的 `format_args!` 机制）
fn push_usize_to_string<W: fmt::Write>(n: usize, buf: &mut W) {
    if n == 0 {
        let _ = buf.write_char('0');
        return;
    }
    let mut digits = [0u8; 20];
    let mut len = 0;
    let mut val = n;
    while val > 0 {
        digits[len] = b'0' + (val % 10) as u8;
        val /= 10;
        len += 1;
    }
    for i in (0..len).rev() {
        let _ = buf.write_char(digits[i] as char);
    }
}

impl<M: Model> QueryBuilder<M> {
    /// 创建查询构造器
    pub fn new(dialect: Box<dyn Dialect>) -> Self {
        #[cfg(feature = "perf-enum-dispatch")]
        let dialect_kind = crate::dialect::DialectKind::from_db_type(dialect.db_type());
        Self {
            table: None,
            select_columns: Vec::new(),
            select_mode: crate::partial_model::SelectMode::All,
            where_conditions: Vec::new(),
            order_by: Vec::new(),
            group_by: Vec::new(),
            having_conditions: Vec::new(),
            limit_value: None,
            offset_value: None,
            joins: Vec::new(),
            dialect,
            #[cfg(feature = "perf-enum-dispatch")]
            dialect_kind,
            soft_delete_disabled: false,
            tenant_id_value: None,
            tenant_disabled: false,
            keyset_cursor: None,
            cache_ttl: None,
            lock_type: None,
            ctes: Vec::new(),
            insert_or_ignore: false,
            #[cfg(feature = "tenant-quota-rls-enhanced")]
            rls_enhancer: None,
            model: std::marker::PhantomData,
        }
    }

    /// 添加 CTE（MY10 边界补齐 B4）——`WITH name AS (cte_sql) SELECT ...`
    ///
    /// - `name` 经方言感知标识符校验（非法即 `DbError::InvalidInput`）
    /// - `cte_sql` 为**调用方信任的逃生口**（同 [`QueryBuilder::select_expr`]
    ///   口径），可含 `?` 占位符，对应 `params` 按序绑定且**先于主查询参数**
    /// - **已知限制**（红队复核缺陷 3）：`sql()` 内联路径的参数内联工具
    ///   `inline_condition_values` 不感知字符串字面量——CTE SQL 的字符串
    ///   字面量内不得含 `?` 字符，否则内联替换会错位；参数化路径
    ///   （`build_select_with_params`）不受此限制
    /// - 仅 `build_select_with_params` / `sql()` 渲染
    pub fn with_cte(
        mut self,
        name: impl Into<String>,
        cte_sql: impl Into<String>,
        params: Vec<Value>,
    ) -> Result<Self, crate::DbError> {
        self.push_cte(name, cte_sql, params, false)?;
        Ok(self)
    }

    /// 添加递归 CTE——`WITH RECURSIVE name AS (cte_sql) SELECT ...`
    ///
    /// MySQL 8.0 / PostgreSQL 均要求递归子句使用 `RECURSIVE` 关键字；同一条
    /// WITH 内混合非递归 CTE 时（任一递归）整条子句都带 `RECURSIVE`（两方言一致）。
    pub fn with_recursive_cte(
        mut self,
        name: impl Into<String>,
        cte_sql: impl Into<String>,
        params: Vec<Value>,
    ) -> Result<Self, crate::DbError> {
        self.push_cte(name, cte_sql, params, true)?;
        Ok(self)
    }

    fn push_cte(
        &mut self,
        name: impl Into<String>,
        cte_sql: impl Into<String>,
        params: Vec<Value>,
        recursive: bool,
    ) -> Result<(), crate::DbError> {
        let name = name.into();
        crate::sql_safety::validate_identifier_with_max(
            &name,
            "cte name",
            self.dialect.max_identifier_len(),
        )?;
        self.ctes.push(CteClause {
            name,
            sql: cte_sql.into(),
            params,
            recursive,
        });
        Ok(())
    }

    /// 渲染 WITH 前缀（含尾随空格）：`WITH [RECURSIVE] `n` AS (sql), ... `
    ///
    /// `inline_params = true` 时（`sql()` 内联路径）CTE 参数内联渲染；
    /// `false` 时原样保留 `?` 占位符（参数由调用方先于主查询绑定）。
    fn render_cte_prefix(&self, inline_params: bool) -> String {
        if self.ctes.is_empty() {
            return String::new();
        }
        let mut prefix = String::from("WITH ");
        if self.ctes.iter().any(|c| c.recursive) {
            // OR10 边界补齐：关键字方言感知——Oracle 递归因子化不带 RECURSIVE
            // （recursive_cte_keyword 返回空串）；MySQL/PG 维持 "RECURSIVE "
            prefix.push_str(self.dialect.recursive_cte_keyword());
        }
        for (i, cte) in self.ctes.iter().enumerate() {
            if i > 0 {
                prefix.push_str(", ");
            }
            self.quote_into(&cte.name, &mut prefix);
            prefix.push_str(" AS (");
            if inline_params {
                prefix.push_str(&inline_condition_values(
                    cte.sql.clone(),
                    &cte.params,
                    &*self.dialect,
                ));
            } else {
                prefix.push_str(&cte.sql);
            }
            prefix.push(')');
        }
        prefix.push(' ');
        prefix
    }

    /// v6.4.0：引用标识符到 buf（优先 enum 分发，回退到 vtable）
    #[inline]
    fn quote_into(&self, identifier: &str, buf: &mut String) {
        #[cfg(feature = "perf-enum-dispatch")]
        if let Some(kind) = self.dialect_kind {
            kind.quote_into(identifier, buf);
            return;
        }
        // 回退必须调用 `self.dialect.quote_into`（vtable）。调用 `self.quote_into`
        // 会在 dialect_kind == None（DuckDB/ClickHouse/Firebird 等非枚举方言）时
        // 无限递归栈溢出（2026-11-11 L2 路径对拍发现，tests/path_parity.rs 绕过测试）。
        self.dialect.quote_into(identifier, buf);
    }

    /// 设置查询表名
    pub fn table(mut self, table: impl Into<String>) -> Self {
        let table_name = table.into(); // v3.3.0 multi-tenant-enhanced：Schema 隔离策略下重写表名
        #[cfg(feature = "multi-tenant-enhanced")]
        {
            if let Some(ctx) = crate::tenant_context::TenantContext::current() {
                if ctx.isolation_strategy
                    == crate::tenant_context::IsolationStrategy::SchemaIsolation
                {
                    self.table = Some(crate::tenant_context::SchemaIsolationRouter::rewrite_table(
                        &table_name,
                        ctx.tenant_id,
                    ));
                    return self;
                }
            }
        }
        self.table = Some(table_name);
        self
    }

    /// P0-1：临时禁用软删除过滤，用于查询已删除的记录。
    ///
    /// 等价于 SeaORM 的 `Entity::find().filter(Column::DeletedAt.is_not_null())`
    /// 或 Laravel Eloquent 的 `Model::withTrashed()`。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    ///
    /// // 查询包含已软删除的用户
    /// let sql = QueryBuilder::<User>::new(Box::new(MySqlDialect))
    ///     .table("users")
    ///     .without_soft_delete()
    ///     .build_select();
    /// // 不会自动追加 WHERE deleted_at IS NULL
    /// ```
    pub fn without_soft_delete(mut self) -> Self {
        self.soft_delete_disabled = true;
        self
    }

    /// P0-1：返回软删除过滤是否被禁用
    pub fn is_soft_delete_disabled(&self) -> bool {
        self.soft_delete_disabled
    }

    /// P2-2：设置查询缓存 TTL（TASK-022）
    ///
    /// 设置后，查询结果会被缓存指定时长。相同 SQL + 参数在 TTL 内返回缓存结果。
    /// 空结果也会缓存（TTL 缩短为 1/10），避免缓存穿透。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    /// use std::time::Duration;
    ///
    /// // 缓存热点查询 5 分钟
    /// let sql = QueryBuilder::<User>::new(Box::new(MySqlDialect))
    ///     .table("users")
    ///     .where_eq("status", 1)
    ///     .cache_ttl(Duration::from_secs(300))
    ///     .build_select_with_params();
    /// ```
    pub fn cache_ttl(mut self, ttl: Duration) -> Self {
        self.cache_ttl = Some(ttl);
        self
    }

    /// P2-2：返回当前缓存 TTL
    pub fn get_cache_ttl(&self) -> Option<Duration> {
        self.cache_ttl
    }

    /// P2-2：使用 L2Cache 执行查询（v4.7.0 幻影交付修复：接线 `cache_ttl` → `L2Cache`）
    ///
    /// 如果设置了 `cache_ttl`，则通过 `L2Cache::get_or_load_query` 缓存查询结果；
    /// 如果未设置 `cache_ttl`，则直接调用 `loader` 执行查询。
    ///
    /// # 生产调用点
    ///
    /// 此方法调用 `get_cache_ttl()` 并将结果传递给 `L2Cache::get_or_load_query`，
    /// 构成 `QueryBuilder::get_cache_ttl → L2Cache::get_or_load_query` 的生产调用链。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    /// use sz_orm_core::l2_cache::L2Cache;
    /// use std::time::Duration;
    ///
    /// let cache = L2Cache::new();
    /// let qb = QueryBuilder::<User>::new(Box::new(MySqlDialect))
    ///     .table("users")
    ///     .where_eq("status", 1)
    ///     .cache_ttl(Duration::from_secs(300));
    /// let rows = qb.execute_with_cache(&cache, "users", || async {
    ///     conn.query_with_params(sql, params).await
    /// }).await?;
    /// ```
    pub async fn execute_with_cache<F, Fut>(
        &self,
        cache: &crate::l2_cache::L2Cache,
        table: &str,
        loader: F,
    ) -> Result<crate::pool::QueryRows, crate::DbError>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<crate::pool::QueryRows, crate::DbError>>,
    {
        let (sql, params) = self.build_select_with_params();
        match self.get_cache_ttl() {
            Some(ttl) => {
                cache
                    .get_or_load_query(table, &sql, &params, ttl, loader)
                    .await
            }
            None => loader().await,
        }
    }

    /// P2-3：设置排他锁（FOR UPDATE）（TASK-025）
    ///
    /// 锁定查询结果行，其他事务无法读取或修改这些行，直到当前事务提交。
    ///
    /// # 各方言行为
    ///
    /// - MySQL：生成 `FOR UPDATE`
    /// - PostgreSQL：生成 `FOR UPDATE`
    /// - SQLite：返回 `Err(DbError::QueryError)`（不支持行锁）
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    ///
    /// // 锁定用户行以供更新
    /// let sql = QueryBuilder::<User>::new(Box::new(MySqlDialect))
    ///     .table("users")
    ///     .where_eq("id", 1)
    ///     .lock_for_update()
    ///     .build_select_with_params();
    /// // 生成：SELECT * FROM users WHERE id = ? FOR UPDATE
    /// ```
    pub fn lock_for_update(mut self) -> Result<Self, crate::error::DbError> {
        if !self.dialect.supports_lock_for_update() {
            return Err(crate::error::DbError::QueryError(
                "FOR UPDATE lock is not supported by this dialect".to_string(),
            ));
        }
        self.lock_type = Some(LockType::ForUpdate);
        Ok(self)
    }

    /// P2-3：设置共享锁（FOR SHARE / LOCK IN SHARE MODE）（TASK-026）
    ///
    /// 锁定查询结果行，其他事务可读取但无法修改这些行，直到当前事务提交。
    ///
    /// # 各方言行为
    ///
    /// - MySQL：生成 `LOCK IN SHARE MODE`
    /// - PostgreSQL：生成 `FOR SHARE`
    /// - SQLite：返回 `Err(DbError::QueryError)`（不支持行锁）
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::PostgreSqlDialect;
    ///
    /// // 共享锁定用户行
    /// let sql = QueryBuilder::<User>::new(Box::new(PostgreSqlDialect))
    ///     .table("users")
    ///     .where_eq("id", 1)
    ///     .lock_shared()
    ///     .build_select_with_params();
    /// // 生成：SELECT * FROM users WHERE id = ? FOR SHARE
    /// ```
    pub fn lock_shared(mut self) -> Result<Self, crate::error::DbError> {
        if !self.dialect.supports_lock_shared() {
            return Err(crate::error::DbError::QueryError(
                "Shared lock is not supported by this dialect".to_string(),
            ));
        }
        self.lock_type = Some(LockType::Shared);
        Ok(self)
    }

    /// P2-4：设置 INSERT OR IGNORE 标志（TASK-028）
    ///
    /// 设置后，`build_insert` 会生成 `INSERT IGNORE INTO`（MySQL）或
    /// `INSERT OR IGNORE INTO`（PG/SQLite），避免主键/唯一键冲突时报错。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    ///
    /// // 忽略重复插入
    /// let sql = QueryBuilder::<User>::new(Box::new(MySqlDialect))
    ///     .table("users")
    ///     .insert_or_ignore()
    ///     .build_insert(&[("name", Value::String("Alice".to_string()))]);
    /// // 生成：INSERT IGNORE INTO `users` (`name`) VALUES (?)
    /// ```
    pub fn insert_or_ignore(mut self) -> Self {
        self.insert_or_ignore = true;
        self
    }

    /// P2-3：返回当前锁类型
    pub fn get_lock_type(&self) -> Option<LockType> {
        self.lock_type
    }

    /// P2-4：返回 INSERT OR IGNORE 标志
    pub fn is_insert_or_ignore(&self) -> bool {
        self.insert_or_ignore
    }

    /// P0-4：克隆当前 `QueryBuilder` 用于 COUNT 查询。
    ///
    /// 保留 `table` / `joins` / `where_conditions` / `group_by` / `having_conditions`
    /// 以及软删除 / 租户过滤设置，清空 `select_columns` / `order_by` / `limit` / `offset` / `keyset_cursor`。
    ///
    /// 用于 `PaginatorTrait` 的 COUNT 子查询构造。
    pub fn clone_for_count(&self) -> Self {
        Self {
            table: self.table.clone(),
            select_columns: Vec::new(),
            select_mode: crate::partial_model::SelectMode::All,
            where_conditions: self.where_conditions.clone(),
            order_by: Vec::new(),
            group_by: self.group_by.clone(),
            having_conditions: self.having_conditions.clone(),
            limit_value: None,
            offset_value: None,
            joins: self.joins.clone(),
            dialect: self.dialect.clone_box(),
            #[cfg(feature = "perf-enum-dispatch")]
            dialect_kind: self.dialect_kind,
            soft_delete_disabled: self.soft_delete_disabled,
            tenant_id_value: self.tenant_id_value,
            tenant_disabled: self.tenant_disabled,
            keyset_cursor: None,
            cache_ttl: None,         // COUNT 查询不缓存
            lock_type: None,         // COUNT 查询不加锁
            ctes: self.ctes.clone(), // COUNT 保留 CTE（WITH 计数场景）
            insert_or_ignore: false, // COUNT 查询不使用 INSERT
            #[cfg(feature = "tenant-quota-rls-enhanced")]
            rls_enhancer: self.rls_enhancer.clone(),
            model: std::marker::PhantomData,
        }
    }

    /// P0-1：返回当前 Model 的软删除字段名（若启用）
    ///
    /// 内部使用，用于 `build_*` 方法决定是否追加 `WHERE {field} IS NULL`。
    fn soft_delete_field(&self) -> Option<&'static str> {
        if self.soft_delete_disabled {
            return None;
        }
        M::soft_delete_field()
    }

    /// P0-1：构造软删除过滤条件 SQL 片段（不含 `AND` 前缀）
    ///
    /// 返回 `None` 表示无需过滤；返回 `Some(sql)` 表示追加 `AND {sql}` 到 WHERE 子句。
    fn build_soft_delete_condition(&self) -> Option<String> {
        self.soft_delete_field()
            .map(|field| format!("{} IS NULL", self.dialect.quote(field)))
    }

    // ===================== P0-3 多租户过滤 =====================

    /// P0-3：设置当前租户 ID，启用多租户自动过滤。
    ///
    /// 当 `M::tenant_field()` 返回 `Some(field)` 时，`QueryBuilder` 会在以下场景
    /// 自动追加 `WHERE {field} = ?`（参数化，值通过 `params` 绑定）：
    /// - `build_select` / `build_select_with_params`
    /// - `build_count` / `build_exists` / `build_max` / `build_min` / `build_sum` / `build_avg`
    /// - `build_update` / `build_update_with_params`（防止跨租户更新）
    /// - `build_delete` / `build_delete_with_params`（防止跨租户删除）
    ///
    /// 使用 `without_tenant()` 可临时禁用租户过滤（用于跨租户管理查询）。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    ///
    /// let (sql, params) = QueryBuilder::<Order>::new(Box::new(MySqlDialect))
    ///     .table("orders")
    ///     .with_tenant_id(42)
    ///     .build_select_with_params();
    /// // sql => "SELECT * FROM `orders` WHERE `tenant_id` = ?"
    /// // params => [Value::I64(42)]
    /// ```
    pub fn with_tenant_id(mut self, tenant_id: i64) -> Self {
        self.tenant_id_value = Some(tenant_id);
        self
    }

    /// P0-3：临时禁用租户过滤，用于跨租户管理查询。
    ///
    /// 等价于 Laravel Eloquent 的全局作用域禁用。
    ///
    /// # 安全警告
    ///
    /// 此方法禁用租户隔离，可能导致跨租户数据泄露。
    /// v9.2.0 安全修复 #5：调用时记录 `warn` 级审计日志，便于事后追溯。
    /// 仅在确需跨租户管理查询时使用，并确保调用方已通过权限校验。
    #[tracing::instrument(skip(self), fields(op = "without_tenant", table = ?self.table), level = "warn")]
    pub fn without_tenant(mut self) -> Self {
        tracing::warn!(
            table = ?self.table,
            "Tenant isolation disabled via without_tenant() — ensure caller has admin authority"
        );
        self.tenant_disabled = true;
        self
    }

    /// v4.7.0 REQ-V47-006：配置 RLS 策略增强器（启用 `tenant-quota-rls-enhanced` feature 时生效）
    ///
    /// 设置后，`build_select_with_params` 等 WHERE 构建方法会追加增强 RLS 条件
    ///（多条件组合 + 参数化绑定），在租户条件之后。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    pub fn with_rls_policy_enhancer(
        mut self,
        enhancer: std::sync::Arc<crate::tenant_quota_rls::RlsPolicyEnhancer>,
    ) -> Self {
        self.rls_enhancer = Some(enhancer);
        self
    }

    /// P0-3：返回租户过滤是否被禁用
    pub fn is_tenant_disabled(&self) -> bool {
        self.tenant_disabled
    }

    /// P0-3：返回当前 Model 的租户字段名（若启用且未禁用）
    ///
    /// 内部使用，用于 `build_*` 方法决定是否追加租户条件。
    fn tenant_field(&self) -> Option<&'static str> {
        if self.tenant_disabled {
            return None;
        }
        M::tenant_field()
    }

    /// P0-3：返回当前租户 ID（若设置了且未禁用）
    ///
    /// v3.3.0 `multi-tenant-enhanced` feature：当显式 `with_tenant_id` 未设置时，
    /// 自动从 `TenantContext::current()` 读取（上下文自动注入）。
    /// 既有显式 `with_tenant_id` 优先，行为不变。
    fn tenant_id_value(&self) -> Option<i64> {
        if self.tenant_disabled {
            return None;
        }
        if let Some(tid) = self.tenant_id_value {
            return Some(tid);
        }
        #[cfg(feature = "multi-tenant-enhanced")]
        {
            if let Some(ctx) = crate::tenant_context::TenantContext::current() {
                return Some(ctx.tenant_id);
            }
        }
        None
    }

    /// P0-3：构造租户过滤条件（SQL 片段 + 参数值）
    ///
    /// 返回 `None` 表示无需过滤（模型无租户字段或显式 `without_tenant()`）；
    /// 返回 `Some((sql, values))` 表示追加 `AND {sql}` 并把 `values` 加入参数列表。
    ///
    /// R9（默认拒绝）：模型声明了租户字段但未提供租户上下文时，追加恒假条件
    /// `1 = 0`，查询返回空集，避免越权读全表。跨租户管理查询必须显式
    /// [`QueryBuilder::without_tenant`]。
    fn build_tenant_condition(&self) -> Option<(String, Vec<Value>)> {
        let field = self.tenant_field()?;
        match self.tenant_id_value() {
            Some(tid) => Some((
                format!("{} = ?", self.dialect.quote(field)),
                vec![Value::I64(tid)],
            )),
            None => Some(("1 = 0".to_string(), Vec::new())),
        }
    }

    /// v3.3.0 `multi-tenant-enhanced`：强制要求租户上下文，未设置时返回错误
    ///
    /// 当 `multi-tenant-enhanced` feature 启用且模型有 `tenant_field` 且
    /// 未显式 `with_tenant_id` 且未 `without_tenant` 且上下文未设置时，
    /// 返回 `DbError::TenantError("TenantContextRequired")`。
    #[cfg(feature = "multi-tenant-enhanced")]
    fn require_tenant_condition(&self) -> Result<Option<(String, Vec<Value>)>, crate::DbError> {
        if self.tenant_field().is_none() {
            return Ok(None);
        }
        if self.tenant_id_value.is_some() {
            return Ok(self.build_tenant_condition());
        }
        if crate::tenant_context::TenantContext::current().is_some() {
            return Ok(self.build_tenant_condition());
        }
        Err(crate::DbError::TenantError(
            "TenantContextRequired: multi-tenant-enhanced feature enabled but no tenant context set"
                .to_string(),
        ))
    }

    /// 设置 SELECT 列（审计 M-6）：每个列名经 `sql_safety::validate_identifier` 校验并 quote。
    ///
    /// 校验失败时返回 `DbError::InvalidInput`——非法列名在构建期即被拦截，
    /// 不再裸拼进 SELECT 列表。复杂表达式（`COUNT(*)`、`users.id AS uid`、`*`）
    /// 请使用 [`QueryBuilder::select_expr`]。
    ///
    /// # 示例
    ///
    /// ```
    /// # use sz_orm_core::{get_dialect, DbType, QueryBuilder};
    /// # struct M; impl sz_orm_core::Model for M {
    /// #     type PrimaryKey = i64;
    /// #     fn table_name() -> &'static str { "users" }
    /// #     fn pk(&self) -> Self::PrimaryKey { 0 }
    /// #     fn set_pk(&mut self, _: Self::PrimaryKey) {}
    /// # }
    /// let d = get_dialect(DbType::MySQL).unwrap();
    /// let qb = QueryBuilder::<M>::new(d)
    ///     .select(vec!["id", "name"])
    ///     .expect("valid columns");
    /// # let _ = qb;
    /// ```
    pub fn select(mut self, columns: Vec<&str>) -> Result<Self, crate::DbError> {
        let mut quoted = Vec::with_capacity(columns.len());
        for col in columns {
            crate::sql_safety::validate_identifier(col, "select column")?;
            quoted.push(self.dialect.quote(col));
        }
        self.select_columns = quoted;
        Ok(self)
    }

    /// 设置 SELECT 表达式列（审计 M-6 逃生口）：原样拼接，不做标识符校验与 quote。
    ///
    /// 用于复杂表达式（`COUNT(*)`、`users.id AS uid`、`*`）。
    /// **调用方必须确保表达式来自可信来源**（硬编码或已经过校验），
    /// 否则存在 SQL 注入风险。
    pub fn select_expr(mut self, columns: Vec<&str>) -> Self {
        self.select_columns = columns.into_iter().map(|s| s.to_string()).collect();
        self
    }

    /// SELECT 列的显式安全变体——与 [`QueryBuilder::select`] 等价。
    ///
    /// 保留以兼容旧调用方；新代码请直接使用 [`QueryBuilder::select`]。
    pub fn select_quoted(self, columns: Vec<&str>) -> Result<Self, crate::DbError> {
        self.select(columns)
    }
    #[api_stable]

    /// P0-2：参数化等值条件 `field = ?`（AND 关系）。
    ///
    /// 值通过 `?` 占位符绑定，杜绝 SQL 注入。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::Value;
    ///
    /// builder
    ///     .where_eq("status", Value::String("active".into()))
    ///     .where_eq("tenant_id", Value::I64(42));
    /// ```
    pub fn where_eq(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Eq(field.into(), value));
        self
    }

    /// M4-T3.3: 类型安全参数化等值条件 `col = ?`（AND 关系）。
    ///
    /// 接受 `Column<T>` 替代 `&str`，编译期保证列引用属于指定表。
    /// 需启用 `type-safe-columns` feature。
    #[cfg(feature = "type-safe-columns")]
    pub fn where_eq_col<T: crate::column::Schema>(
        mut self,
        col: crate::column::Column<T>,
        value: Value,
    ) -> Self {
        self.where_conditions
            .push(WhereCondition::Eq(col.name().to_string(), value));
        self
    }

    /// M4-T4.3: 类型安全表达式条件（AND 关系）。
    ///
    /// 接受 `TypedExpression<SqlType = Bool>`，编译期保证表达式类型安全。
    /// 需启用 `type-safe-columns` feature。
    #[cfg(feature = "type-safe-columns")]
    pub fn where_expr<E: crate::typed_ast::TypedExpression<SqlType = crate::typed_ast::Bool>>(
        mut self,
        expr: E,
    ) -> Self {
        let (sql, params) = expr.to_sql(&*self.dialect);
        let values: Vec<Value> = params.into_iter().map(Value::String).collect();
        self.where_conditions
            .push(WhereCondition::TypedExpr(sql, values));
        self
    }
    #[api_stable]

    /// P0-2：参数化不等条件 `field != ?`（AND 关系）。
    pub fn where_ne(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Ne(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化大于条件 `field > ?`（AND 关系）。
    pub fn where_gt(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Gt(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化大于等于条件 `field >= ?`（AND 关系）。
    pub fn where_ge(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Ge(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化小于条件 `field < ?`（AND 关系）。
    pub fn where_lt(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Lt(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化小于等于条件 `field <= ?`（AND 关系）。
    pub fn where_le(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Le(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 LIKE 条件 `field LIKE ?`（AND 关系）。
    ///
    /// 调用方负责在 `pattern` 中包含 `%` 通配符。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::Value;
    ///
    /// builder.where_like("name", Value::String("%alice%".into()));
    /// ```
    pub fn where_like(mut self, field: impl Into<String>, pattern: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Like(field.into(), pattern));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR 等值条件 `OR field = ?`。
    ///
    /// 值通过 `?` 占位符绑定，杜绝 SQL 注入。OR 条件会与相邻的 OR 条件组合成 `(cond1 OR cond2)` 形式。
    pub fn or_where_eq(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrEq(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR 不等条件 `OR field != ?`。
    pub fn or_where_ne(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrNe(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR 大于条件 `OR field > ?`。
    pub fn or_where_gt(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrGt(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR 大于等于条件 `OR field >= ?`。
    pub fn or_where_ge(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrGe(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR 小于条件 `OR field < ?`。
    pub fn or_where_lt(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrLt(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR 小于等于条件 `OR field <= ?`。
    pub fn or_where_le(mut self, field: impl Into<String>, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrLe(field.into(), value));
        self
    }
    #[api_stable]

    /// P0-2：参数化 OR LIKE 条件 `OR field LIKE ?`。
    pub fn or_where_like(mut self, field: impl Into<String>, pattern: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::OrLike(field.into(), pattern));
        self
    }
    #[api_stable]

    /// 添加 IN 条件
    pub fn where_in(mut self, field: impl Into<String>, values: Vec<Value>) -> Self {
        self.where_conditions
            .push(WhereCondition::In(field.into(), values));
        self
    }

    /// 添加 NOT IN 条件
    pub fn where_not_in(mut self, field: impl Into<String>, values: Vec<Value>) -> Self {
        self.where_conditions
            .push(WhereCondition::NotIn(field.into(), values));
        self
    }
    #[api_stable]

    /// 添加 BETWEEN 条件
    pub fn where_between(mut self, field: impl Into<String>, start: Value, end: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Between(field.into(), start, end));
        self
    }

    /// 添加 NOT BETWEEN 条件
    pub fn where_not_between(mut self, field: impl Into<String>, start: Value, end: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::NotBetween(field.into(), start, end));
        self
    }
    #[api_stable]

    /// 添加 IS NULL 条件
    pub fn where_null(mut self, field: impl Into<String>) -> Self {
        self.where_conditions
            .push(WhereCondition::Null(field.into()));
        self
    }

    /// 添加 IS NOT NULL 条件
    pub fn where_not_null(mut self, field: impl Into<String>) -> Self {
        self.where_conditions
            .push(WhereCondition::NotNull(field.into()));
        self
    }

    /// 添加升序排序
    pub fn order_by(mut self, field: impl Into<String>) -> Self {
        self.order_by.push(OrderClause {
            field: field.into(),
            direction: OrderDirection::Asc,
        });
        self
    }

    /// 添加降序排序
    pub fn order_desc(mut self, field: impl Into<String>) -> Self {
        self.order_by.push(OrderClause {
            field: field.into(),
            direction: OrderDirection::Desc,
        });
        self
    }

    /// 添加 GROUP BY 字段
    pub fn group_by(mut self, field: impl Into<String>) -> Self {
        self.group_by.push(field.into());
        self
    }

    // -----------------------------------------------------------------------
    // 类型安全列引用（TypedColumn）变体
    // 以下方法接受实现 TypedColumn 的零大小标记类型，在编译期确保列名
    // 与表归属正确，避免字符串列名拼写错误逃逸到运行时。
    // -----------------------------------------------------------------------
    #[api_beta]

    /// 类型安全 `where_eq`：通过 [`TypedColumn`] 标记类型指定列。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::typed::TypedColumn;
    /// // 假设 typed_query! 生成了 users::col_id
    /// QueryBuilder::<User>::new()
    ///     .where_eq_typed::<users::col_id>(Value::from(1i64))
    ///     .build();
    /// // 生成：WHERE `id` = ?
    /// ```
    pub fn where_eq_typed<C: TypedColumn>(mut self, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Eq(C::NAME.to_string(), value));
        self
    }

    /// 类型安全 `where_ne`。
    pub fn where_ne_typed<C: TypedColumn>(mut self, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Ne(C::NAME.to_string(), value));
        self
    }

    /// 类型安全 `where_gt`。
    pub fn where_gt_typed<C: TypedColumn>(mut self, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Gt(C::NAME.to_string(), value));
        self
    }

    /// 类型安全 `where_ge`。
    pub fn where_ge_typed<C: TypedColumn>(mut self, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Ge(C::NAME.to_string(), value));
        self
    }

    /// 类型安全 `where_lt`。
    pub fn where_lt_typed<C: TypedColumn>(mut self, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Lt(C::NAME.to_string(), value));
        self
    }

    /// 类型安全 `where_le`。
    pub fn where_le_typed<C: TypedColumn>(mut self, value: Value) -> Self {
        self.where_conditions
            .push(WhereCondition::Le(C::NAME.to_string(), value));
        self
    }

    /// 类型安全 `where_null`。
    pub fn where_null_typed<C: TypedColumn>(mut self) -> Self {
        self.where_conditions
            .push(WhereCondition::Null(C::NAME.to_string()));
        self
    }

    /// 类型安全 `where_not_null`。
    pub fn where_not_null_typed<C: TypedColumn>(mut self) -> Self {
        self.where_conditions
            .push(WhereCondition::NotNull(C::NAME.to_string()));
        self
    }

    /// 类型安全 `order_by`（升序）。
    pub fn order_by_typed<C: TypedColumn>(mut self) -> Self {
        self.order_by.push(OrderClause {
            field: C::NAME.to_string(),
            direction: OrderDirection::Asc,
        });
        self
    }

    /// 类型安全 `order_desc`。
    pub fn order_desc_typed<C: TypedColumn>(mut self) -> Self {
        self.order_by.push(OrderClause {
            field: C::NAME.to_string(),
            direction: OrderDirection::Desc,
        });
        self
    }

    /// 类型安全 `group_by`。
    pub fn group_by_typed<C: TypedColumn>(mut self) -> Self {
        self.group_by.push(C::NAME.to_string());
        self
    }

    /// 类型安全 `select`：添加单个列到 SELECT 列表。
    ///
    /// 多次调用追加列；与 `select`/`select_quoted` 混用时注意顺序。
    pub fn select_typed<C: TypedColumn>(mut self) -> Self {
        self.select_columns.push(C::NAME.to_string());
        self
    }

    /// 类型安全 `select`：一次性添加多个列。
    pub fn select_typed_cols<C: TypedColumn, const N: usize>(mut self) -> Self {
        // 此方法用于固定数量列的场景；泛型 C 作为占位，实际列名由宏展开填充
        // 对于多列场景，推荐链式调用 select_typed::<Col1>().select_typed::<Col2>()
        self.select_columns.push(C::NAME.to_string());
        self
    }

    /// 添加参数化 HAVING 条件：`<聚合表达式> <op> ?`，值走绑定参数（审计 M-5）。
    ///
    /// 聚合函数限制在 COUNT/SUM/AVG/MIN/MAX 白名单，列名经
    /// `sql_safety::validate_identifier` 校验并 quote——不再接受原始字符串拼入 HAVING，
    /// 消除全库唯一残余注入面。多次调用以 AND 连接。
    ///
    /// # 示例
    ///
    /// ```
    /// # use sz_orm_core::{get_dialect, DbType, QueryBuilder, Value, AggExpr, HavingOp};
    /// # struct M; impl sz_orm_core::Model for M {
    /// #     type PrimaryKey = i64;
    /// #     fn table_name() -> &'static str { "orders" }
    /// #     fn pk(&self) -> Self::PrimaryKey { 0 }
    /// #     fn set_pk(&mut self, _: Self::PrimaryKey) {}
    /// # }
    /// let d = get_dialect(DbType::MySQL).unwrap();
    /// let qb = QueryBuilder::<M>::new(d)
    ///     .group_by("user_id")
    ///     .having(AggExpr::CountStar, HavingOp::Gt, Value::I64(5))
    ///     .expect("valid aggregate");
    /// # let _ = qb;
    /// ```
    pub fn having(
        mut self,
        agg: AggExpr,
        op: HavingOp,
        value: Value,
    ) -> Result<Self, crate::DbError> {
        agg.validate()?;
        self.having_conditions
            .push(WhereCondition::Having(agg, op, value));
        Ok(self)
    }

    /// 设置 LIMIT
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit_value = Some(limit);
        self
    }

    /// 设置 OFFSET
    pub fn offset(mut self, offset: usize) -> Self {
        self.offset_value = Some(offset);
        self
    }

    /// 设置分页（页码从 1 开始）
    pub fn page(mut self, page: usize, page_size: usize) -> Self {
        self.limit_value = Some(page_size);
        self.offset_value = Some((page.saturating_sub(1)) * page_size);
        self
    }

    /// P2-5：基于游标的 Keyset 分页 — 查询指定字段值之后的记录（下一页）
    ///
    /// 生成 `WHERE {field} > ? ORDER BY {field} ASC LIMIT {page_size}`。
    /// 适用于按主键或时间戳递增遍历大表的场景，性能不受数据插入/删除影响。
    ///
    /// # 参数
    ///
    /// - `field`：排序字段（通常是主键或索引列，如 `id`、`created_at`）
    /// - `cursor_value`：当前页最后一条记录的该字段值
    /// - `page_size`：每页大小
    ///
    /// # 示例
    ///
    /// ```
    /// use sz_orm_core::{QueryBuilder, DbType, dialect::get_dialect, Value};
    /// # use sz_orm_core::{Model, ModelExt};
    /// # #[derive(Clone, Debug)]
    /// # struct User { id: i64 }
    /// # impl Model for User {
    /// #     type PrimaryKey = i64;
    /// #     fn table_name() -> &'static str { "users" }
    /// #     fn pk(&self) -> i64 { self.id }
    /// #     fn set_pk(&mut self, pk: i64) { self.id = pk; }
    /// # }
    /// # impl ModelExt for User {
    /// #     fn columns() -> Vec<&'static str> { vec!["id"] }
    /// #     fn fillable() -> Vec<&'static str> { vec![] }
    /// #     fn guarded() -> Vec<&'static str> { vec!["id"] }
    /// #     fn hidden() -> Vec<&'static str> { vec![] }
    /// #     fn relations() -> std::collections::HashMap<&'static str, sz_orm_core::Relation> { Default::default() }
    /// #     fn fill(&mut self, _: std::collections::HashMap<String, Value>) {}
    /// #     fn to_json(&self) -> serde_json::Value { serde_json::json!({}) }
    /// # }
    /// let dialect = get_dialect(DbType::MySQL).unwrap();
    /// let builder = QueryBuilder::<User>::new(dialect)
    ///     .keyset_after("id", Value::I64(100), 20);
    /// let (sql, params) = builder.build_select_with_params();
    /// // 方言会引用字段名（如 MySQL 的 `id`），去除引号后检查
    /// let sql_clean = sql.replace('`', "").replace('"', "");
    /// assert!(sql_clean.contains("id > ?"));
    /// assert!(sql.to_uppercase().contains("ORDER BY"));
    /// assert!(sql.to_uppercase().contains("ASC"));
    /// assert!(sql.contains("LIMIT 20"));
    /// assert_eq!(params, vec![Value::I64(100)]);
    /// ```
    pub fn keyset_after(
        mut self,
        field: impl Into<String>,
        cursor_value: Value,
        page_size: usize,
    ) -> Self {
        let field_str = field.into();
        // 自动设置 ORDER BY ASC（若字段已存在则更新方向为 ASC，保证 keyset 语义一致）
        if let Some(existing) = self.order_by.iter_mut().find(|o| o.field == field_str) {
            existing.direction = OrderDirection::Asc;
        } else {
            self.order_by.push(OrderClause {
                field: field_str.clone(),
                direction: OrderDirection::Asc,
            });
        }
        self.limit_value = Some(page_size);
        // 清除 offset（keyset 与 offset 互斥）
        self.offset_value = None;
        self.keyset_cursor = Some(KeysetCursor {
            field: field_str,
            value: cursor_value,
            direction: KeysetDirection::After,
        });
        self
    }

    /// P2-5：基于游标的 Keyset 分页 — 查询指定字段值之前的记录（上一页）
    ///
    /// 生成 `WHERE {field} < ? ORDER BY {field} DESC LIMIT {page_size}`。
    /// 适用于反向遍历场景。
    ///
    /// # 参数
    ///
    /// - `field`：排序字段
    /// - `cursor_value`：当前页第一条记录的该字段值
    /// - `page_size`：每页大小
    ///
    /// # 示例
    ///
    /// ```
    /// use sz_orm_core::{QueryBuilder, DbType, dialect::get_dialect, Value};
    /// # use sz_orm_core::{Model, ModelExt};
    /// # #[derive(Clone, Debug)]
    /// # struct User { id: i64 }
    /// # impl Model for User {
    /// #     type PrimaryKey = i64;
    /// #     fn table_name() -> &'static str { "users" }
    /// #     fn pk(&self) -> i64 { self.id }
    /// #     fn set_pk(&mut self, pk: i64) { self.id = pk; }
    /// # }
    /// # impl ModelExt for User {
    /// #     fn columns() -> Vec<&'static str> { vec!["id"] }
    /// #     fn fillable() -> Vec<&'static str> { vec![] }
    /// #     fn guarded() -> Vec<&'static str> { vec!["id"] }
    /// #     fn hidden() -> Vec<&'static str> { vec![] }
    /// #     fn relations() -> std::collections::HashMap<&'static str, sz_orm_core::Relation> { Default::default() }
    /// #     fn fill(&mut self, _: std::collections::HashMap<String, Value>) {}
    /// #     fn to_json(&self) -> serde_json::Value { serde_json::json!({}) }
    /// # }
    /// let dialect = get_dialect(DbType::MySQL).unwrap();
    /// let builder = QueryBuilder::<User>::new(dialect)
    ///     .keyset_before("id", Value::I64(100), 20);
    /// let (sql, params) = builder.build_select_with_params();
    /// // 方言会引用字段名（如 MySQL 的 `id`），去除引号后检查
    /// let sql_clean = sql.replace('`', "").replace('"', "");
    /// assert!(sql_clean.contains("id < ?"));
    /// assert!(sql.to_uppercase().contains("ORDER BY"));
    /// assert!(sql.to_uppercase().contains("DESC"));
    /// assert!(sql.contains("LIMIT 20"));
    /// assert_eq!(params, vec![Value::I64(100)]);
    /// ```
    pub fn keyset_before(
        mut self,
        field: impl Into<String>,
        cursor_value: Value,
        page_size: usize,
    ) -> Self {
        let field_str = field.into();
        // 自动设置 ORDER BY DESC（若字段已存在则更新方向为 DESC，保证 keyset 语义一致）
        if let Some(existing) = self.order_by.iter_mut().find(|o| o.field == field_str) {
            existing.direction = OrderDirection::Desc;
        } else {
            self.order_by.push(OrderClause {
                field: field_str.clone(),
                direction: OrderDirection::Desc,
            });
        }
        self.limit_value = Some(page_size);
        self.offset_value = None;
        self.keyset_cursor = Some(KeysetCursor {
            field: field_str,
            value: cursor_value,
            direction: KeysetDirection::Before,
        });
        self
    }

    /// 添加 INNER JOIN
    pub fn join_inner(
        mut self,
        table: impl Into<String>,
        on_left: impl Into<String>,
        on_right: impl Into<String>,
    ) -> Self {
        self.joins.push(JoinClause::Inner(
            table.into(),
            on_left.into(),
            on_right.into(),
        ));
        self
    }

    /// 添加 LEFT JOIN
    pub fn join_left(
        mut self,
        table: impl Into<String>,
        on_left: impl Into<String>,
        on_right: impl Into<String>,
    ) -> Self {
        self.joins.push(JoinClause::Left(
            table.into(),
            on_left.into(),
            on_right.into(),
        ));
        self
    }

    /// 添加 RIGHT JOIN
    pub fn join_right(
        mut self,
        table: impl Into<String>,
        on_left: impl Into<String>,
        on_right: impl Into<String>,
    ) -> Self {
        self.joins.push(JoinClause::Right(
            table.into(),
            on_left.into(),
            on_right.into(),
        ));
        self
    }

    /// 基于 `RelationTrait` 的类型安全 JOIN（P-F-2, v2.1.0）
    ///
    /// 根据 `RelationDef::kind.default_join_type()` 自动决定 INNER 或 LEFT JOIN。
    /// 编译期拒绝字符串参数，防 SQL 注入。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::RelationTrait;
    ///
    /// #[derive(RelationTrait)]
    /// #[relation(has_many = "orders", fk = "user_id")]
    /// struct Order;
    ///
    /// let sql = User::find()
    ///     .join(&Order)  // HasMany → LEFT JOIN
    ///     .build_select();
    /// // 生成: SELECT * FROM users LEFT JOIN orders ON users.id = orders.user_id
    /// ```
    pub fn join(mut self, relation: &dyn crate::relation_trait::RelationTrait) -> Self {
        let def = relation.def();
        let join_kind = def.kind.default_join_type();
        self.joins.push(JoinClause::Relation(
            join_kind,
            def.from_entity.to_string(),
            def.from_key.to_string(),
            def.to_entity.to_string(),
            def.to_key.to_string(),
        ));
        self
    }

    /// 强制 LEFT JOIN 的关联查询（P-F-2, v2.1.0）
    ///
    /// 与 `join()` 类似，但始终使用 LEFT JOIN，不论 `RelationKind`。
    pub fn left_join(mut self, relation: &dyn crate::relation_trait::RelationTrait) -> Self {
        let def = relation.def();
        self.joins.push(JoinClause::Relation(
            crate::relation_trait::JoinKind::Left,
            def.from_entity.to_string(),
            def.from_key.to_string(),
            def.to_entity.to_string(),
            def.to_key.to_string(),
        ));
        self
    }

    /// 进入部分选择模式（P-F-3, v2.1.0）
    ///
    /// 调用后清空默认的 `SELECT *`，需通过 `.column()` 指定查询列。
    /// 追平 SeaORM `select_only()` API。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// let sql = User::find()
    ///     .select_only()
    ///     .column("id")
    ///     .column("name")
    ///     .build_select();
    /// // SELECT id, name FROM users
    /// ```
    pub fn select_only(mut self) -> Self {
        self.select_mode = crate::partial_model::SelectMode::Partial;
        self.select_columns.clear();
        self
    }

    /// 添加查询列（P-F-3, v2.1.0）
    ///
    /// 在 `select_only()` 模式下添加列到 SELECT 子句。
    ///
    /// 与 [`QueryBuilder::select`] 一致：列名先经 `sql_safety::validate_identifier`
    /// 校验，再按方言引用（`quote`），杜绝标识符注入。需要原始 SQL 表达式
    /// （`COUNT(*)`、`*`、`a + b` 等）时请使用 [`QueryBuilder::select_expr`]。
    ///
    /// # 错误
    ///
    /// 列名非法（含 SQL 元字符、以数字开头、空串、超长）时返回 `DbError::InvalidInput`。
    pub fn column(mut self, column: impl Into<String>) -> Result<Self, crate::DbError> {
        let column = column.into();
        crate::sql_safety::validate_identifier(&column, "select column")?;
        self.select_columns.push(self.dialect.quote(&column));
        Ok(self)
    }

    /// 批量添加查询列（P-F-3, v2.1.0）
    ///
    /// 与 [`QueryBuilder::select`] 一致：每个列名先校验再引用。需要原始 SQL
    /// 表达式时请使用 [`QueryBuilder::select_expr`]。
    pub fn columns(mut self, cols: Vec<impl Into<String>>) -> Result<Self, crate::DbError> {
        for col in cols {
            let col = col.into();
            crate::sql_safety::validate_identifier(&col, "select column")?;
            self.select_columns.push(self.dialect.quote(&col));
        }
        Ok(self)
    }

    /// 添加聚合表达式列（P-F-3, v2.1.0）
    ///
    /// 将聚合表达式渲染为 `FUNC(col) AS alias` 推入 SELECT 子句。别名先经
    /// `sql_safety::validate_identifier` 校验并按方言引用，杜绝别名注入。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::partial_model::Expr;
    ///
    /// let sql = User::find()
    ///     .select_only()
    ///     .column_as(Expr::count("id"), "total")
    ///     .build_select();
    /// // SELECT COUNT(id) AS `total` FROM users
    /// ```
    pub fn column_as(
        mut self,
        expr: crate::partial_model::Expr,
        alias: impl Into<String>,
    ) -> Result<Self, crate::DbError> {
        let alias = alias.into();
        crate::sql_safety::validate_identifier(&alias, "select alias")?;
        self.select_columns.push(format!(
            "{} AS {}",
            expr.render(),
            self.dialect.quote(&alias)
        ));
        Ok(self)
    }
    #[api_stable]

    /// 构建 SELECT SQL 语句
    ///
    /// L-5 修复：补充示例文档
    ///
    /// 根据 `table`、`select_columns`、`where_conditions`、`joins`、`order_by`、
    /// `group_by`、`having`、`limit`、`offset` 等条件拼装最终 SQL。
    /// 若未通过 `table()` 指定表名，则使用 `M::table_name()`。
    ///
    /// # 示例
    ///
    /// ```ignore
    /// use sz_orm_core::query::QueryBuilder;
    /// use sz_orm_core::dialect::MySqlDialect;
    /// use sz_orm_core::model::Model;
    ///
    /// #[derive(Default)]
    /// struct User;
    /// impl Model for User {
    ///     type PrimaryKey = i64;
    ///     fn table_name() -> &'static str { "users" }
    ///     fn pk(&self) -> Self::PrimaryKey { 0 }
    ///     fn set_pk(&mut self, _: Self::PrimaryKey) {}
    /// }
    ///
    /// let sql = QueryBuilder::<User>::new(Box::new(MySqlDialect))
    ///     .select(vec!["id", "name"])
    ///     .where_gt("age", Value::I64(18))
    ///     .order_by("id DESC")
    ///     .limit(10)
    ///     .sql();
    /// // sql => "SELECT id, name FROM `users` WHERE age > 18 ORDER BY id DESC LIMIT 10"
    /// ```
    #[tracing::instrument(skip(self), fields(op = "select"))]
    pub fn sql(&self) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let columns = if self.select_columns.is_empty() {
            "*".to_string()
        } else {
            self.select_columns.join(", ")
        };

        // MY10 B4：内联路径同样渲染 WITH 前缀（CTE 参数内联，P0-2 口径）
        let cte_prefix = self.render_cte_prefix(true);
        let mut sql = crate::sql_buffer::SqlBuffer::from_str(&format!(
            "{}SELECT {} FROM {}",
            cte_prefix,
            columns,
            self.dialect.quote(&table)
        ));

        for join in &self.joins {
            match join {
                JoinClause::Inner(t, l, r) => {
                    let _ = write!(
                        sql,
                        " INNER JOIN {} ON {} = {}",
                        self.dialect.quote(t),
                        self.dialect.quote(l),
                        self.dialect.quote(r)
                    );
                }
                JoinClause::Left(t, l, r) => {
                    let _ = write!(
                        sql,
                        " LEFT JOIN {} ON {} = {}",
                        self.dialect.quote(t),
                        self.dialect.quote(l),
                        self.dialect.quote(r)
                    );
                }
                JoinClause::Right(t, l, r) => {
                    let _ = write!(
                        sql,
                        " RIGHT JOIN {} ON {} = {}",
                        self.dialect.quote(t),
                        self.dialect.quote(l),
                        self.dialect.quote(r)
                    );
                }
                JoinClause::Cross(t, on) => {
                    let _ = write!(
                        sql,
                        " CROSS JOIN {} ON {}",
                        self.dialect.quote(t),
                        self.dialect.quote(on)
                    );
                }
                JoinClause::Relation(kind, ft, fk, tt, tk) => {
                    let _ = write!(
                        sql,
                        " {} {} ON {}.{} = {}.{}",
                        kind.as_sql(),
                        self.dialect.quote(tt),
                        self.dialect.quote(ft),
                        self.dialect.quote(fk),
                        self.dialect.quote(tt),
                        self.dialect.quote(tk)
                    );
                }
            }
        }

        // P0-1：build_where_clause 内部已处理软删除条件，即使 where_conditions 为空也可能返回非空
        let where_clause = self.build_where_clause();
        if !where_clause.is_empty() {
            sql.push_str(&where_clause);
        }

        if !self.group_by.is_empty() {
            let cols: Vec<String> = self
                .group_by
                .iter()
                .map(|c| self.dialect.quote(c))
                .collect();
            sql.push_str(" GROUP BY ");
            sql.push_str(&cols.join(", "));
        }

        if !self.having_conditions.is_empty() {
            sql.push_str(" HAVING ");
            for (i, cond) in self.having_conditions.iter().enumerate() {
                if i > 0 {
                    sql.push_str(" AND ");
                }
                match cond {
                    WhereCondition::And(c) => sql.push_str(c),
                    // M-5：无参数版本将值经方言转义内联（与参数化 where 条件同模式）
                    WhereCondition::Having(agg, op, value) => {
                        sql.push_str(&format!(
                            "{} {} {}",
                            agg.render(&*self.dialect),
                            op.as_sql(),
                            value.to_param_with_dialect(&*self.dialect)
                        ));
                    }
                    _ => {}
                }
            }
        }

        if !self.order_by.is_empty() {
            let order_cols: Vec<String> = self
                .order_by
                .iter()
                .map(|o| {
                    let dir = match o.direction {
                        OrderDirection::Asc => " ASC",
                        OrderDirection::Desc => " DESC",
                    };
                    format!("{}{}", self.dialect.quote(&o.field), dir)
                })
                .collect();
            sql.push_str(" ORDER BY ");
            sql.push_str(&order_cols.join(", "));
        }

        if self.limit_value.is_some() || self.offset_value.is_some() {
            // SQL Server 的 OFFSET…FETCH 强制要求 ORDER BY；无排序时补占位排序
            if self.dialect.requires_order_by_for_pagination() && self.order_by.is_empty() {
                sql.push_str(" ORDER BY (SELECT NULL)");
            }
            if let Some(clause) = self
                .dialect
                .build_pagination_clause(self.limit_value, self.offset_value)
            {
                sql.push_str(&clause);
            }
        }

        // 行锁子句统一走方言能力
        if let Some(lock_type) = &self.lock_type {
            if let Some(lock_clause) = self.dialect.build_lock_clause(*lock_type) {
                sql.push(' ');
                sql.push_str(&lock_clause);
            }
        }

        sql.into_string()
    }

    /// 三值 NULL 语义的 Eq/Ne 条件片段渲染（MY6 方言矩阵 G1 修复）。
    ///
    /// `where_eq(col, Value::Null)` 生成 `col IS NULL`（而非 `= NULL`/`= ?`——
    /// SQL 三值逻辑下 `col = NULL` 恒为 UNKNOWN，结果恒空，属静默错误结果）；
    /// `where_ne(col, Value::Null)` 相应生成 `col IS NOT NULL`。
    /// 非 Null 值仍走参数化占位符（`= ?`/`!= ?`）。
    ///
    /// 返回 `(片段, 是否产生绑定参数)`：Null 时无参数。
    fn render_eq_fragment(
        &self,
        field: &str,
        value: &Value,
        negated: bool,
        or_prefix: bool,
    ) -> (String, bool) {
        let mut s = String::with_capacity(field.len() + 16);
        if or_prefix {
            s.push_str("OR ");
        }
        self.quote_into(field, &mut s);
        if value.is_null() {
            s.push_str(if negated { " IS NOT NULL" } else { " IS NULL" });
            (s, false)
        } else {
            s.push_str(if negated { " != ?" } else { " = ?" });
            (s, true)
        }
    }

    /// 构建 WHERE 子句（处理所有条件类型：And/Or/In/NotIn/Between/Null/Eq/Ne/Gt/Lt/Like 等）
    ///
    /// P0-1：自动追加软删除过滤条件（`AND {soft_delete_field} IS NULL`）
    ///
    /// 返回空字符串表示无 WHERE 子句
    fn build_where_clause(&self) -> String {
        self.build_where_clause_with_options(true)
    }

    /// 构建 WHERE 子句（可控制是否追加软删除过滤）。
    ///
    /// `include_soft_delete = true`：追加 `AND {soft_delete_field} IS NULL`（默认行为）
    /// `include_soft_delete = false`：不追加软删除过滤（用于 `build_force_delete`）
    ///
    /// P0-3：租户条件总是追加（若启用），不受 `include_soft_delete` 控制。
    /// 物理删除也应受租户隔离约束，跨租户操作需显式 `without_tenant()`。
    fn build_where_clause_with_options(&self, include_soft_delete: bool) -> String {
        // P0-1：构造软删除条件（若有且启用）
        let soft_delete_cond = if include_soft_delete {
            self.build_soft_delete_condition()
        } else {
            None
        };

        // P0-3：构造租户条件（若有且启用）— 无参数版本内嵌转义值
        // v9.2.0 安全修复 #4：multi-tenant-enhanced feature 启用时强制要求租户上下文
        #[cfg(feature = "multi-tenant-enhanced")]
        let tenant_cond = self
            .require_tenant_condition()
            .expect("TenantContextRequired: multi-tenant-enhanced feature enabled but no tenant context set")
            .map(|(sql, values)| inline_condition_values(sql, &values, &*self.dialect));
        #[cfg(not(feature = "multi-tenant-enhanced"))]
        let tenant_cond = self
            .build_tenant_condition()
            .map(|(sql, values)| inline_condition_values(sql, &values, &*self.dialect));

        // 无用户条件且无软删除条件且无租户条件且无 keyset 游标 → 空 WHERE
        if self.where_conditions.is_empty()
            && soft_delete_cond.is_none()
            && tenant_cond.is_none()
            && self.keyset_cursor.is_none()
        {
            return String::new();
        }

        // 将每个条件转换为字符串，OR 条件标记前缀
        let mut conditions: Vec<String> = self
            .where_conditions
            .iter()
            .map(|cond| match cond {
                WhereCondition::And(c) => c.clone(),
                WhereCondition::Or(c) => format!("OR {}", c),
                // P0-2：参数化条件在无参数版本中直接 inline 值（用于 build_select 等无参数绑定场景）
                // G1（MY6）：Eq/Ne 值为 Null 时生成 IS [NOT] NULL，杜绝三值逻辑恒空
                WhereCondition::Eq(f, v) => {
                    let col = self.dialect.quote(f);
                    if v.is_null() {
                        format!("{col} IS NULL")
                    } else {
                        format!("{} = {}", col, v.to_param_with_dialect(&*self.dialect))
                    }
                }
                WhereCondition::Ne(f, v) => {
                    let col = self.dialect.quote(f);
                    if v.is_null() {
                        format!("{col} IS NOT NULL")
                    } else {
                        format!("{} != {}", col, v.to_param_with_dialect(&*self.dialect))
                    }
                }
                WhereCondition::Gt(f, v) => format!(
                    "{} > {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::Ge(f, v) => format!(
                    "{} >= {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::Lt(f, v) => format!(
                    "{} < {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::Le(f, v) => format!(
                    "{} <= {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::Like(f, v) => format!(
                    "{} LIKE {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::OrEq(f, v) => {
                    let col = self.dialect.quote(f);
                    if v.is_null() {
                        format!("OR {col} IS NULL")
                    } else {
                        format!("OR {} = {}", col, v.to_param_with_dialect(&*self.dialect))
                    }
                }
                WhereCondition::OrNe(f, v) => {
                    let col = self.dialect.quote(f);
                    if v.is_null() {
                        format!("OR {col} IS NOT NULL")
                    } else {
                        format!("OR {} != {}", col, v.to_param_with_dialect(&*self.dialect))
                    }
                }
                WhereCondition::OrGt(f, v) => format!(
                    "OR {} > {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::OrGe(f, v) => format!(
                    "OR {} >= {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::OrLt(f, v) => format!(
                    "OR {} < {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::OrLe(f, v) => format!(
                    "OR {} <= {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::OrLike(f, v) => format!(
                    "OR {} LIKE {}",
                    self.dialect.quote(f),
                    v.to_param_with_dialect(&*self.dialect)
                ),
                WhereCondition::In(f, vals) => {
                    // v0.2.2 修复 H-1：使用方言感知的转义
                    let vals_str: Vec<String> = vals
                        .iter()
                        .map(|v| v.to_param_with_dialect(&*self.dialect).to_string())
                        .collect();
                    format!("{} IN ({})", self.dialect.quote(f), vals_str.join(", "))
                }
                WhereCondition::NotIn(f, vals) => {
                    let vals_str: Vec<String> = vals
                        .iter()
                        .map(|v| v.to_param_with_dialect(&*self.dialect).to_string())
                        .collect();
                    format!("{} NOT IN ({})", self.dialect.quote(f), vals_str.join(", "))
                }
                WhereCondition::Between(f, start, end) => {
                    format!(
                        "{} BETWEEN {} AND {}",
                        self.dialect.quote(f),
                        start.to_param_with_dialect(&*self.dialect),
                        end.to_param_with_dialect(&*self.dialect)
                    )
                }
                WhereCondition::NotBetween(f, start, end) => {
                    format!(
                        "{} NOT BETWEEN {} AND {}",
                        self.dialect.quote(f),
                        start.to_param_with_dialect(&*self.dialect),
                        end.to_param_with_dialect(&*self.dialect)
                    )
                }
                WhereCondition::Null(f) => format!("{} IS NULL", self.dialect.quote(f)),
                WhereCondition::NotNull(f) => format!("{} IS NOT NULL", self.dialect.quote(f)),
                WhereCondition::Exists(s) => format!("EXISTS ({})", s),
                WhereCondition::NotExists(s) => format!("NOT EXISTS ({})", s),
                WhereCondition::TypedExpr(sql, _) => sql.clone(),
                // M-5：Having 仅出现在 HAVING 子句，防御性空串
                WhereCondition::Having(..) => String::new(),
            })
            .collect();

        // P0-1：追加软删除条件（作为最后一个 AND 条件）
        if let Some(sd_cond) = soft_delete_cond {
            conditions.push(sd_cond);
        }

        // P0-3：追加租户条件（在软删除之后，作为 AND 条件）
        if let Some(t_cond) = tenant_cond {
            conditions.push(t_cond);
        }

        // P2-5：追加 keyset 游标条件（在租户条件之后，内嵌转义值）
        if let Some(ref cursor) = self.keyset_cursor {
            let op = match cursor.direction {
                KeysetDirection::After => ">",
                KeysetDirection::Before => "<",
            };
            conditions.push(format!(
                "{} {} {}",
                self.dialect.quote(&cursor.field),
                op,
                cursor.value.to_param_with_dialect(&*self.dialect)
            ));
        }

        if conditions.is_empty() {
            return String::new();
        }

        // OR 分组逻辑：将相邻的 OR 条件组合成 (cond1 OR cond2) 形式
        // 边界处理：如果第一个条件就是 OR（不合理但需防御），当作 AND 处理
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut current_group: Vec<String> = Vec::new();
        for cond in conditions.iter() {
            if let Some(stripped) = cond.strip_prefix("OR ") {
                // OR 条件：无论是否首个，都把 OR 前缀去掉当作普通条件加入当前组
                current_group.push(stripped.to_string());
            } else {
                // AND 条件：如果当前组非空，先保存
                if !current_group.is_empty() {
                    groups.push(std::mem::take(&mut current_group));
                }
                current_group.push(cond.clone());
            }
        }
        if !current_group.is_empty() {
            groups.push(current_group);
        }

        let group_strs: Vec<String> = groups
            .iter()
            .map(|g| {
                if g.len() == 1 {
                    g[0].clone()
                } else {
                    format!("({})", g.join(" OR "))
                }
            })
            .collect();

        // SAFETY: group_strs 来自 WhereCondition::Eq/Gt 等参数化变体渲染，值已绑定为 ? 占位符或内联常量
        format!(" WHERE {}", group_strs.join(" AND "))
    }
    #[api_stable]

    /// 构建 SELECT SQL + 参数绑定（v5.0.0 统一签名，返回 `(String, Vec<Value>)`）
    ///
    /// v5.0.0 Breaking Change：`build_select()` 返回类型从 `String` 改为 `(String, Vec<Value>)`。
    /// 如需纯 SQL 字符串（参数内联渲染），请使用 [`sql()`](Self::sql) 方法。
    #[tracing::instrument(skip(self), fields(op = "select"))]
    pub fn build_select(&self) -> (String, Vec<Value>) {
        self.build_select_with_params()
    }
    #[api_stable]

    /// 构建 INSERT SQL + 参数绑定（v5.0.0 统一签名）
    #[tracing::instrument(skip(self, data), fields(op = "insert"))]
    pub fn build_insert(
        &self,
        data: &std::collections::HashMap<String, Value>,
    ) -> (String, Vec<Value>) {
        self.build_insert_with_params(data)
    }

    /// 构建 INSERT SQL（纯 SQL，参数内联渲染）

    #[api_stable]
    #[tracing::instrument(skip(self, data), fields(op = "insert"))]
    pub fn sql_insert(&self, data: &std::collections::HashMap<String, Value>) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        if data.is_empty() {
            return String::new();
        }

        let columns: Vec<String> = data.keys().map(|k| self.dialect.quote(k)).collect();
        // v0.2.2 修复 H-1：使用方言感知的转义
        let values: Vec<String> = data
            .values()
            .map(|v| v.to_param_with_dialect(&*self.dialect).to_string())
            .collect();

        crate::sql_buffer::SqlBuffer::from_str(&format!(
            "INSERT INTO {} ({}) VALUES ({})",
            self.dialect.quote(&table),
            columns.join(", "),
            values.join(", ")
        ))
        .into_string()
    }
    #[api_stable]

    /// 构建 UPDATE SQL + 参数绑定（v5.0.0 统一签名）
    #[tracing::instrument(skip(self, data), fields(op = "update"))]
    pub fn build_update(
        &self,
        data: &std::collections::HashMap<String, Value>,
    ) -> (String, Vec<Value>) {
        self.build_update_with_params(data)
    }

    /// 构建 UPDATE SQL（纯 SQL，参数内联渲染）

    #[api_stable]
    #[tracing::instrument(skip(self, data), fields(op = "update"))]
    pub fn sql_update(&self, data: &std::collections::HashMap<String, Value>) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        if data.is_empty() {
            return String::new();
        }

        let set_clauses: Vec<String> = data
            .iter()
            .map(|(k, v)| {
                format!(
                    "{} = {}",
                    self.dialect.quote(k),
                    v.to_param_with_dialect(&*self.dialect)
                )
            })
            .collect();

        let mut sql = crate::sql_buffer::SqlBuffer::from_str(&format!(
            "UPDATE {} SET {}",
            self.dialect.quote(&table),
            set_clauses.join(", ")
        ));

        sql.push_str(&self.build_where_clause());
        sql.into_string()
    }
    #[api_stable]

    /// 构建 DELETE SQL 语句。
    ///
    /// **P0-1 软删除集成（v1.3.0+）**：当 `M: Model` 实现了 `soft_delete_field()`
    /// 返回 `Some(field)` 且未调用 `without_soft_delete()` 时，本方法自动生成
    /// `UPDATE {table} SET {field} = NOW() WHERE ...` 而非 `DELETE FROM ...`。
    ///
    /// 这与 SeaORM 的 `ActiveModelBehavior::after_delete` + `ActiveValue::Set`
    /// 行为对齐：删除操作实际是软删除 UPDATE。
    ///
    /// 若需物理删除，请使用 [`build_force_delete`](Self::build_force_delete)。
    /// 构建 DELETE SQL + 参数绑定（v5.0.0 统一签名）
    #[tracing::instrument(skip(self), fields(op = "delete"))]
    pub fn build_delete(&self) -> (String, Vec<Value>) {
        self.build_delete_with_params()
    }

    /// 构建 DELETE SQL（纯 SQL，参数内联渲染）

    #[api_stable]
    #[tracing::instrument(skip(self), fields(op = "delete"))]
    pub fn sql_delete(&self) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        // P0-1：软删除启用时转为 UPDATE SET {field} = NOW()
        if let Some(field) = self.soft_delete_field() {
            let where_clause = self.build_where_clause();
            return format!(
                "UPDATE {} SET {} = NOW(){}",
                self.dialect.quote(&table),
                self.dialect.quote(field),
                where_clause
            );
        }

        let mut sql = crate::sql_buffer::SqlBuffer::from_str(&format!(
            "DELETE FROM {}",
            self.dialect.quote(&table)
        ));
        sql.push_str(&self.build_where_clause());
        sql.into_string()
    }

    /// 构建物理 DELETE SQL 语句（绕过软删除）。
    ///
    /// 即使 Model 实现了 `soft_delete_field()`，也生成 `DELETE FROM ...`，
    /// 且**不追加** `WHERE deleted_at IS NULL` 过滤（保留用户指定的 WHERE 条件）。
    /// 用于管理员强制清除场景。
    ///
    /// # 安全警告
    ///
    /// 物理删除不可恢复，请谨慎使用。
    pub fn build_force_delete(&self) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!("DELETE FROM {}", self.dialect.quote(&table));
        // P0-1：物理删除不追加软删除过滤（include_soft_delete = false）
        sql.push_str(&self.build_where_clause_with_options(false));
        sql
    }

    // ===================== 参数绑定版本（v1.1.0 新增） =====================

    /// 构建 WHERE 子句（参数绑定版本）。
    ///
    /// P0-1：自动追加软删除过滤条件（`AND {soft_delete_field} IS NULL`，无参数）
    ///
    /// 将 `In`/`NotIn`/`Between`/`NotBetween`/`Eq`/`Ne`/`Gt`/`Ge`/`Lt`/`Le`/`Like`
    /// 条件中的值替换为 `?` 占位符，值收集到 `params` 向量中。
    /// `And`/`Or`/`Exists` 等原始字符串条件不提取参数（调用方负责安全）。
    fn build_where_clause_with_params(&self) -> (String, Vec<Value>) {
        // 默认包含软删除条件
        self.build_where_clause_with_params_options(true)
    }

    /// 构建参数化 WHERE 子句（可控是否包含软删除条件）
    ///
    /// # 参数
    ///
    /// - `include_soft_delete`：true 时追加软删除条件；false 时跳过（用于物理删除等场景）
    ///
    /// P0-3：租户条件总是追加（若启用），不受 `include_soft_delete` 控制。
    /// 租户值通过 `?` 占位符绑定，加入 `params` 列表末尾。
    fn build_where_clause_with_params_options(
        &self,
        include_soft_delete: bool,
    ) -> (String, Vec<Value>) {
        // P0-1：构造软删除条件（若有且启用，无参数）
        let soft_delete_cond = if include_soft_delete {
            self.build_soft_delete_condition()
        } else {
            None
        };

        // P0-3：构造租户条件（若有且启用）— 参数化版本保留 (sql, value)
        // v9.2.0 安全修复 #4：multi-tenant-enhanced feature 启用时强制要求租户上下文
        #[cfg(feature = "multi-tenant-enhanced")]
        let tenant_cond = self
            .require_tenant_condition()
            .expect("TenantContextRequired: multi-tenant-enhanced feature enabled but no tenant context set");
        #[cfg(not(feature = "multi-tenant-enhanced"))]
        let tenant_cond = self.build_tenant_condition();

        // v4.7.0 REQ-V47-006：构造增强 RLS 条件（启用 tenant-quota-rls-enhanced feature 时生效）
        #[cfg(feature = "tenant-quota-rls-enhanced")]
        let rls_cond: Option<(String, Vec<Value>)> = {
            if let Some(ref enhancer) = self.rls_enhancer {
                if let Some(ref table) = self.table {
                    if let Some(tid) = self.tenant_id_value() {
                        match enhancer.enhance_query(table, &tid.to_string()) {
                            Ok(Some(c)) => Some((c.sql_fragment, c.params)),
                            Ok(None) => None,
                            // P0-F08（2026-11-30 生产就绪整改）：RLS 增强器错误
                            // （策略冲突/配额拒绝）失败关闭——注入拒绝全部行的谓词，
                            // 保留一条错误日志记录原始策略冲突，不再静默省略 RLS。
                            Err(e) => {
                                tracing::error!(
                                    "RLS enhancer failed for table {table:?} (tenant {tid}), failing closed: {e}"
                                );
                                Some(("1 = 0".to_string(), Vec::new()))
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        #[cfg(not(feature = "tenant-quota-rls-enhanced"))]
        let rls_cond: Option<(String, Vec<Value>)> = None;

        // 无用户条件且无软删除条件且无租户条件且无 keyset 游标且无 RLS 条件 → 空 WHERE
        if self.where_conditions.is_empty()
            && soft_delete_cond.is_none()
            && tenant_cond.is_none()
            && self.keyset_cursor.is_none()
            && rls_cond.is_none()
        {
            return (String::new(), Vec::new());
        }

        let mut params = Vec::new();

        // 快速路径：无额外条件 + 无 OR → 直接写入 result，跳过 conditions Vec
        let has_extra = soft_delete_cond.is_some()
            || tenant_cond.is_some()
            || rls_cond.is_some()
            || self.keyset_cursor.is_some();
        if !has_extra {
            let has_or = self.where_conditions.iter().any(|c| {
                matches!(
                    c,
                    WhereCondition::Or(_)
                        | WhereCondition::OrEq(..)
                        | WhereCondition::OrNe(..)
                        | WhereCondition::OrGt(..)
                        | WhereCondition::OrGe(..)
                        | WhereCondition::OrLt(..)
                        | WhereCondition::OrLe(..)
                        | WhereCondition::OrLike(..)
                )
            });
            if !has_or {
                let mut result = String::with_capacity(7 + self.where_conditions.len() * 32);
                result.push_str(" WHERE ");
                for (i, cond) in self.where_conditions.iter().enumerate() {
                    if i > 0 {
                        result.push_str(" AND ");
                    }
                    match cond {
                        WhereCondition::And(c) => result.push_str(c),
                        WhereCondition::Eq(f, v) => {
                            let (frag, has_param) = self.render_eq_fragment(f, v, false, false);
                            if has_param {
                                params.push(v.clone());
                            }
                            result.push_str(&frag);
                        }
                        WhereCondition::Ne(f, v) => {
                            let (frag, has_param) = self.render_eq_fragment(f, v, true, false);
                            if has_param {
                                params.push(v.clone());
                            }
                            result.push_str(&frag);
                        }
                        WhereCondition::Gt(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" > ?");
                        }
                        WhereCondition::Ge(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" >= ?");
                        }
                        WhereCondition::Lt(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" < ?");
                        }
                        WhereCondition::Le(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" <= ?");
                        }
                        WhereCondition::Like(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" LIKE ?");
                        }
                        WhereCondition::In(f, vals) => {
                            params.extend(vals.iter().cloned());
                            self.quote_into(f, &mut result);
                            result.push_str(" IN (");
                            for (j, _) in vals.iter().enumerate() {
                                if j > 0 {
                                    result.push_str(", ");
                                }
                                result.push('?');
                            }
                            result.push(')');
                        }
                        WhereCondition::NotIn(f, vals) => {
                            params.extend(vals.iter().cloned());
                            self.quote_into(f, &mut result);
                            result.push_str(" NOT IN (");
                            for (j, _) in vals.iter().enumerate() {
                                if j > 0 {
                                    result.push_str(", ");
                                }
                                result.push('?');
                            }
                            result.push(')');
                        }
                        WhereCondition::Between(f, start, end) => {
                            params.push(start.clone());
                            params.push(end.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" BETWEEN ? AND ?");
                        }
                        WhereCondition::NotBetween(f, start, end) => {
                            params.push(start.clone());
                            params.push(end.clone());
                            self.quote_into(f, &mut result);
                            result.push_str(" NOT BETWEEN ? AND ?");
                        }
                        WhereCondition::Null(f) => {
                            self.quote_into(f, &mut result);
                            result.push_str(" IS NULL");
                        }
                        WhereCondition::NotNull(f) => {
                            self.quote_into(f, &mut result);
                            result.push_str(" IS NOT NULL");
                        }
                        WhereCondition::Exists(s) => {
                            result.push_str("EXISTS (");
                            result.push_str(s);
                            result.push(')');
                        }
                        WhereCondition::NotExists(s) => {
                            result.push_str("NOT EXISTS (");
                            result.push_str(s);
                            result.push(')');
                        }
                        WhereCondition::TypedExpr(sql, expr_params) => {
                            params.extend(expr_params.iter().cloned());
                            result.push_str(sql);
                        }
                        WhereCondition::Having(..) => {}
                        _ => {}
                    }
                }
                return (result, params);
            }
        }

        let mut conditions: Vec<String> = Vec::with_capacity(self.where_conditions.len() + 4);
        for cond in self.where_conditions.iter() {
            match cond {
                WhereCondition::And(c) => conditions.push(c.clone()),
                WhereCondition::Or(c) => {
                    let mut s = String::with_capacity(c.len() + 4);
                    s.push_str("OR ");
                    s.push_str(c);
                    conditions.push(s);
                }
                WhereCondition::Eq(f, v) => {
                    let (frag, has_param) = self.render_eq_fragment(f, v, false, false);
                    if has_param {
                        params.push(v.clone());
                    }
                    conditions.push(frag);
                }
                WhereCondition::Ne(f, v) => {
                    let (frag, has_param) = self.render_eq_fragment(f, v, true, false);
                    if has_param {
                        params.push(v.clone());
                    }
                    conditions.push(frag);
                }
                WhereCondition::Gt(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 5);
                    self.quote_into(f, &mut s);
                    s.push_str(" > ?");
                    conditions.push(s);
                }
                WhereCondition::Ge(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 6);
                    self.quote_into(f, &mut s);
                    s.push_str(" >= ?");
                    conditions.push(s);
                }
                WhereCondition::Lt(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 5);
                    self.quote_into(f, &mut s);
                    s.push_str(" < ?");
                    conditions.push(s);
                }
                WhereCondition::Le(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 6);
                    self.quote_into(f, &mut s);
                    s.push_str(" <= ?");
                    conditions.push(s);
                }
                WhereCondition::Like(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 8);
                    self.quote_into(f, &mut s);
                    s.push_str(" LIKE ?");
                    conditions.push(s);
                }
                WhereCondition::OrEq(f, v) => {
                    let (frag, has_param) = self.render_eq_fragment(f, v, false, true);
                    if has_param {
                        params.push(v.clone());
                    }
                    conditions.push(frag);
                }
                WhereCondition::OrNe(f, v) => {
                    let (frag, has_param) = self.render_eq_fragment(f, v, true, true);
                    if has_param {
                        params.push(v.clone());
                    }
                    conditions.push(frag);
                }
                WhereCondition::OrGt(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 8);
                    s.push_str("OR ");
                    self.quote_into(f, &mut s);
                    s.push_str(" > ?");
                    conditions.push(s);
                }
                WhereCondition::OrGe(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 9);
                    s.push_str("OR ");
                    self.quote_into(f, &mut s);
                    s.push_str(" >= ?");
                    conditions.push(s);
                }
                WhereCondition::OrLt(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 8);
                    s.push_str("OR ");
                    self.quote_into(f, &mut s);
                    s.push_str(" < ?");
                    conditions.push(s);
                }
                WhereCondition::OrLe(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 9);
                    s.push_str("OR ");
                    self.quote_into(f, &mut s);
                    s.push_str(" <= ?");
                    conditions.push(s);
                }
                WhereCondition::OrLike(f, v) => {
                    params.push(v.clone());
                    let mut s = String::with_capacity(f.len() + 11);
                    s.push_str("OR ");
                    self.quote_into(f, &mut s);
                    s.push_str(" LIKE ?");
                    conditions.push(s);
                }
                WhereCondition::In(f, vals) => {
                    params.extend(vals.iter().cloned());
                    let mut s = String::with_capacity(f.len() + vals.len() * 2 + 7);
                    self.quote_into(f, &mut s);
                    s.push_str(" IN (");
                    for (i, _) in vals.iter().enumerate() {
                        if i > 0 {
                            s.push_str(", ");
                        }
                        s.push('?');
                    }
                    s.push(')');
                    conditions.push(s);
                }
                WhereCondition::NotIn(f, vals) => {
                    params.extend(vals.iter().cloned());
                    let mut s = String::with_capacity(f.len() + vals.len() * 2 + 11);
                    self.quote_into(f, &mut s);
                    s.push_str(" NOT IN (");
                    for (i, _) in vals.iter().enumerate() {
                        if i > 0 {
                            s.push_str(", ");
                        }
                        s.push('?');
                    }
                    s.push(')');
                    conditions.push(s);
                }
                WhereCondition::Between(f, start, end) => {
                    params.push(start.clone());
                    params.push(end.clone());
                    let mut s = String::with_capacity(f.len() + 18);
                    self.quote_into(f, &mut s);
                    s.push_str(" BETWEEN ? AND ?");
                    conditions.push(s);
                }
                WhereCondition::NotBetween(f, start, end) => {
                    params.push(start.clone());
                    params.push(end.clone());
                    let mut s = String::with_capacity(f.len() + 22);
                    self.quote_into(f, &mut s);
                    s.push_str(" NOT BETWEEN ? AND ?");
                    conditions.push(s);
                }
                WhereCondition::Null(f) => {
                    let mut s = String::with_capacity(f.len() + 9);
                    self.quote_into(f, &mut s);
                    s.push_str(" IS NULL");
                    conditions.push(s);
                }
                WhereCondition::NotNull(f) => {
                    let mut s = String::with_capacity(f.len() + 13);
                    self.quote_into(f, &mut s);
                    s.push_str(" IS NOT NULL");
                    conditions.push(s);
                }
                WhereCondition::Exists(s) => {
                    let mut out = String::with_capacity(s.len() + 9);
                    out.push_str("EXISTS (");
                    out.push_str(s);
                    out.push(')');
                    conditions.push(out);
                }
                WhereCondition::NotExists(s) => {
                    let mut out = String::with_capacity(s.len() + 13);
                    out.push_str("NOT EXISTS (");
                    out.push_str(s);
                    out.push(')');
                    conditions.push(out);
                }
                WhereCondition::TypedExpr(sql, expr_params) => {
                    params.extend(expr_params.iter().cloned());
                    conditions.push(sql.clone());
                }
                WhereCondition::Having(..) => conditions.push(String::new()),
            }
        }

        // P0-1：追加软删除条件（作为最后一个 AND 条件，无参数）
        if let Some(sd_cond) = soft_delete_cond {
            conditions.push(sd_cond);
        }

        // P0-3：追加租户条件（在软删除之后，参数化绑定）
        if let Some((t_sql, t_values)) = tenant_cond {
            conditions.push(t_sql);
            params.extend(t_values);
        }

        // v4.7.0 REQ-V47-006：追加增强 RLS 条件（在租户条件之后，参数化绑定）
        if let Some((rls_sql, rls_params)) = rls_cond {
            conditions.push(rls_sql);
            params.extend(rls_params);
        }

        // P2-5：追加 keyset 游标条件（在租户条件之后，参数化绑定）
        if let Some(ref cursor) = self.keyset_cursor {
            let op = match cursor.direction {
                KeysetDirection::After => " > ?",
                KeysetDirection::Before => " < ?",
            };
            let mut s = String::with_capacity(cursor.field.len() + 5);
            self.quote_into(&cursor.field, &mut s);
            s.push_str(op);
            conditions.push(s);
            params.push(cursor.value.clone());
        }

        if conditions.is_empty() {
            return (String::new(), params);
        }

        let has_or = conditions.iter().any(|c| c.starts_with("OR "));
        if !has_or {
            let mut result =
                String::with_capacity(7 + conditions.iter().map(|s| s.len() + 5).sum::<usize>());
            result.push_str(" WHERE ");
            for (i, c) in conditions.iter().enumerate() {
                if i > 0 {
                    result.push_str(" AND ");
                }
                result.push_str(c);
            }
            return (result, params);
        }

        // OR 分组逻辑：与 build_where_clause 相同
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut current_group: Vec<String> = Vec::new();
        for cond in conditions.iter() {
            if let Some(stripped) = cond.strip_prefix("OR ") {
                current_group.push(stripped.to_string());
            } else {
                if !current_group.is_empty() {
                    groups.push(std::mem::take(&mut current_group));
                }
                current_group.push(cond.clone());
            }
        }
        if !current_group.is_empty() {
            groups.push(current_group);
        }

        let group_strs: Vec<String> = groups
            .iter()
            .map(|g| {
                if g.len() == 1 {
                    g[0].clone()
                } else {
                    format!("({})", g.join(" OR "))
                }
            })
            .collect();

        // SAFETY: group_strs 来自 WhereCondition::Eq/Gt 等参数化变体渲染，值已绑定为 ? 占位符
        let mut result =
            String::with_capacity(7 + group_strs.iter().map(|s| s.len() + 5).sum::<usize>());
        result.push_str(" WHERE ");
        for (i, g) in group_strs.iter().enumerate() {
            if i > 0 {
                result.push_str(" AND ");
            }
            result.push_str(g);
        }
        (result, params)
    }

    /// 按 ID 批量查询（原生 `WHERE id IN (?, ?, ...)` 单次查询）。
    ///
    /// 自动去重 + 分块（每块 ≤ 999，SQLite IN 上限），返回所有匹配行。
    /// 空_ids 返回空 Vec。返回 `Vec<HashMap<String, Value>>`（原始行），
    /// 调用方自行用 `Model::from_value` 还原为 `Vec<M>`。
    pub async fn find_by_ids(
        &self,
        conn: &mut dyn crate::pool::Connection,
        ids: &[i64],
    ) -> Result<Vec<std::collections::HashMap<String, Value>>, crate::DbError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let unique_ids: Vec<i64> = {
            let s: std::collections::HashSet<i64> = ids.iter().copied().collect();
            s.into_iter().collect()
        };
        const CHUNK: usize = 999;
        let mut all_rows = Vec::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(CHUNK) {
            let id_values: Vec<Value> = chunk.iter().map(|&id| Value::I64(id)).collect();
            let (sql, params) = QueryBuilder::<M>::new(self.dialect.clone_box())
                .table(M::table_name())
                .where_in(M::pk_name(), id_values)
                .build_select_with_params();
            let rows = conn.query_with_params(&sql, &params).await?;
            all_rows.extend(rows);
        }
        Ok(all_rows)
    }

    /// 构建 SELECT SQL（参数绑定版本）。
    ///
    /// WHERE 子句中的值使用 `?` 占位符，值通过 `params` 返回。
    /// 适用于 `Connection::query_with_params()`。
    pub fn build_select_with_params(&self) -> (String, Vec<Value>) {
        let table = self.table.as_deref().unwrap_or_else(|| M::table_name());

        let columns_len = if self.select_columns.is_empty() {
            1
        } else {
            self.select_columns
                .iter()
                .map(|c| c.len() + 2)
                .sum::<usize>()
        };

        // v8.8.0 优化：精确预分配容量，减少 String 扩容重分配。
        // 逐 join/order_by 计算实际字符串长度，替代粗略的 * 48 / * 24 估算。
        // quote_into 对每个标识符添加 2 个引号字符（开+闭）。
        let joins_len: usize = self
            .joins
            .iter()
            .map(|j| match j {
                JoinClause::Inner(t, l, r) => 19 + t.len() + l.len() + r.len() + 6,
                JoinClause::Left(t, l, r) => 18 + t.len() + l.len() + r.len() + 6,
                JoinClause::Right(t, l, r) => 19 + t.len() + l.len() + r.len() + 6,
                JoinClause::Cross(t, on) => 16 + t.len() + on.len() + 4,
                JoinClause::Relation(_, ft, fk, tt, tk) => {
                    20 + ft.len() + fk.len() + tt.len() * 2 + tk.len() + 10
                }
            })
            .sum();

        let order_by_len: usize = self
            .order_by
            .iter()
            .map(|o| o.field.len() + 6)
            .sum::<usize>();

        let group_by_len: usize = self.group_by.iter().map(|c| c.len() + 4).sum::<usize>();

        let capacity = 16
            + columns_len
            + table.len()
            + 2
            + joins_len
            + self.where_conditions.len() * 32
            + group_by_len
            + self.having_conditions.len() * 32
            + order_by_len
            + 32;
        let mut sql = String::with_capacity(capacity);
        // MY10 边界补齐 B4：WITH [RECURSIVE] ... 前缀（CTE 占位符先于主查询）
        sql.push_str(&self.render_cte_prefix(false));
        sql.push_str("SELECT ");
        if self.select_columns.is_empty() {
            sql.push('*');
        } else {
            for (i, col) in self.select_columns.iter().enumerate() {
                if i > 0 {
                    sql.push_str(", ");
                }
                sql.push_str(col);
            }
        }
        sql.push_str(" FROM ");
        self.quote_into(table, &mut sql);

        for join in &self.joins {
            match join {
                JoinClause::Inner(t, l, r) => {
                    sql.push_str(" INNER JOIN ");
                    self.quote_into(t, &mut sql);
                    sql.push_str(" ON ");
                    self.quote_into(l, &mut sql);
                    sql.push_str(" = ");
                    self.quote_into(r, &mut sql);
                }
                JoinClause::Left(t, l, r) => {
                    sql.push_str(" LEFT JOIN ");
                    self.quote_into(t, &mut sql);
                    sql.push_str(" ON ");
                    self.quote_into(l, &mut sql);
                    sql.push_str(" = ");
                    self.quote_into(r, &mut sql);
                }
                JoinClause::Right(t, l, r) => {
                    sql.push_str(" RIGHT JOIN ");
                    self.quote_into(t, &mut sql);
                    sql.push_str(" ON ");
                    self.quote_into(l, &mut sql);
                    sql.push_str(" = ");
                    self.quote_into(r, &mut sql);
                }
                JoinClause::Cross(t, on) => {
                    sql.push_str(" CROSS JOIN ");
                    self.quote_into(t, &mut sql);
                    sql.push_str(" ON ");
                    self.quote_into(on, &mut sql);
                }
                JoinClause::Relation(kind, ft, fk, tt, tk) => {
                    sql.push(' ');
                    sql.push_str(kind.as_sql());
                    sql.push(' ');
                    self.quote_into(tt, &mut sql);
                    sql.push_str(" ON ");
                    self.quote_into(ft, &mut sql);
                    sql.push('.');
                    self.quote_into(fk, &mut sql);
                    sql.push_str(" = ");
                    self.quote_into(tt, &mut sql);
                    sql.push('.');
                    self.quote_into(tk, &mut sql);
                }
            }
        }

        // MY10 B4：CTE 参数先于主查询参数绑定（占位符从左到右对齐）
        let mut params: Vec<Value> = self
            .ctes
            .iter()
            .flat_map(|c| c.params.iter().cloned())
            .collect();

        // v6.3 快速路径：无软删除/租户/RLS/keyset + 无 OR → 直接写入 sql
        let no_soft_delete = self.soft_delete_disabled || M::soft_delete_field().is_none();
        // v9.3.0 安全修复：multi-tenant-enhanced 下禁止快速路径绕过强制租户上下文检查。
        // 未禁用且模型有 tenant_field 时必须走慢速路径调用 require_tenant_condition()，
        // 否则无租户上下文的查询会在快速路径中被静默构建（绕过 v9.2.0 强制要求）。
        // R9：非增强模式同样如此——有租户字段就必须走慢速路径，由
        // `build_tenant_condition` 追加 `1 = 0` 实现默认拒绝，不得走快速路径放行全表。
        let no_tenant = self.tenant_disabled || M::tenant_field().is_none();
        #[cfg(feature = "tenant-quota-rls-enhanced")]
        let no_rls = self.rls_enhancer.is_none();
        #[cfg(not(feature = "tenant-quota-rls-enhanced"))]
        let no_rls = true;
        let no_keyset = self.keyset_cursor.is_none();

        if no_soft_delete && no_tenant && no_rls && no_keyset && !self.where_conditions.is_empty() {
            let has_or = self.where_conditions.iter().any(|c| {
                matches!(
                    c,
                    WhereCondition::Or(_)
                        | WhereCondition::OrEq(..)
                        | WhereCondition::OrNe(..)
                        | WhereCondition::OrGt(..)
                        | WhereCondition::OrGe(..)
                        | WhereCondition::OrLt(..)
                        | WhereCondition::OrLe(..)
                        | WhereCondition::OrLike(..)
                )
            });
            if !has_or {
                sql.push_str(" WHERE ");
                for (i, cond) in self.where_conditions.iter().enumerate() {
                    if i > 0 {
                        sql.push_str(" AND ");
                    }
                    match cond {
                        WhereCondition::And(c) => sql.push_str(c),
                        WhereCondition::Eq(f, v) => {
                            let (frag, has_param) = self.render_eq_fragment(f, v, false, false);
                            if has_param {
                                params.push(v.clone());
                            }
                            sql.push_str(&frag);
                        }
                        WhereCondition::Ne(f, v) => {
                            let (frag, has_param) = self.render_eq_fragment(f, v, true, false);
                            if has_param {
                                params.push(v.clone());
                            }
                            sql.push_str(&frag);
                        }
                        WhereCondition::Gt(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" > ?");
                        }
                        WhereCondition::Ge(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" >= ?");
                        }
                        WhereCondition::Lt(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" < ?");
                        }
                        WhereCondition::Le(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" <= ?");
                        }
                        WhereCondition::Like(f, v) => {
                            params.push(v.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" LIKE ?");
                        }
                        WhereCondition::In(f, vals) => {
                            params.extend(vals.iter().cloned());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" IN (");
                            for (j, _) in vals.iter().enumerate() {
                                if j > 0 {
                                    sql.push_str(", ");
                                }
                                sql.push('?');
                            }
                            sql.push(')');
                        }
                        WhereCondition::NotIn(f, vals) => {
                            params.extend(vals.iter().cloned());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" NOT IN (");
                            for (j, _) in vals.iter().enumerate() {
                                if j > 0 {
                                    sql.push_str(", ");
                                }
                                sql.push('?');
                            }
                            sql.push(')');
                        }
                        WhereCondition::Between(f, start, end) => {
                            params.push(start.clone());
                            params.push(end.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" BETWEEN ? AND ?");
                        }
                        WhereCondition::NotBetween(f, start, end) => {
                            params.push(start.clone());
                            params.push(end.clone());
                            self.quote_into(f, &mut sql);
                            sql.push_str(" NOT BETWEEN ? AND ?");
                        }
                        WhereCondition::Null(f) => {
                            self.quote_into(f, &mut sql);
                            sql.push_str(" IS NULL");
                        }
                        WhereCondition::NotNull(f) => {
                            self.quote_into(f, &mut sql);
                            sql.push_str(" IS NOT NULL");
                        }
                        WhereCondition::Exists(s) => {
                            sql.push_str("EXISTS (");
                            sql.push_str(s);
                            sql.push(')');
                        }
                        WhereCondition::NotExists(s) => {
                            sql.push_str("NOT EXISTS (");
                            sql.push_str(s);
                            sql.push(')');
                        }
                        WhereCondition::TypedExpr(sql_expr, expr_params) => {
                            params.extend(expr_params.iter().cloned());
                            sql.push_str(sql_expr);
                        }
                        WhereCondition::Having(..) => {}
                        _ => {}
                    }
                }
            } else {
                let (where_clause, where_params) = self.build_where_clause_with_params();
                if !where_clause.is_empty() {
                    sql.push_str(&where_clause);
                    // P0-F04（2026-11-30 生产就绪整改）：CTE 参数已先行收集于 params，
                    // 慢路径必须追加而非覆盖，否则 CTE 占位符与绑定参数错位。
                    params.extend(where_params);
                }
            }
        } else {
            // P0-1：build_where_clause_with_params 内部已处理软删除条件
            let (where_clause, where_params) = self.build_where_clause_with_params();
            if !where_clause.is_empty() {
                sql.push_str(&where_clause);
                // P0-F04（2026-11-30 生产就绪整改）：同上——追加而非覆盖，
                // 保住慢路径（软删除/租户/RLS/keyset）下的 CTE 参数。
                params.extend(where_params);
            }
        }

        if !self.group_by.is_empty() {
            sql.push_str(" GROUP BY ");
            for (i, c) in self.group_by.iter().enumerate() {
                if i > 0 {
                    sql.push_str(", ");
                }
                self.quote_into(c, &mut sql);
            }
        }

        if !self.having_conditions.is_empty() {
            sql.push_str(" HAVING ");
            for (i, cond) in self.having_conditions.iter().enumerate() {
                if i > 0 {
                    sql.push_str(" AND ");
                }
                match cond {
                    WhereCondition::And(c) => sql.push_str(c),
                    // M-5：参数化 HAVING，值走绑定参数
                    WhereCondition::Having(agg, op, value) => {
                        params.push(value.clone());
                        let _ = write!(sql, "{} {} ?", agg.render(&*self.dialect), op.as_sql());
                    }
                    _ => {}
                }
            }
        }

        if !self.order_by.is_empty() {
            sql.push_str(" ORDER BY ");
            for (i, o) in self.order_by.iter().enumerate() {
                if i > 0 {
                    sql.push_str(", ");
                }
                self.quote_into(&o.field, &mut sql);
                match o.direction {
                    OrderDirection::Asc => sql.push_str(" ASC"),
                    OrderDirection::Desc => sql.push_str(" DESC"),
                }
            }
        }

        if self.limit_value.is_some() || self.offset_value.is_some() {
            // SQL Server 的 OFFSET…FETCH 强制要求 ORDER BY；无排序时补占位排序
            if self.dialect.requires_order_by_for_pagination() && self.order_by.is_empty() {
                sql.push_str(" ORDER BY (SELECT NULL)");
            }
            if let Some(clause) = self
                .dialect
                .build_pagination_clause(self.limit_value, self.offset_value)
            {
                sql.push_str(&clause);
            }
        }

        // P2-3：追加行锁子句（TASK-025/026）
        if let Some(lock_type) = &self.lock_type {
            if let Some(lock_clause) = self.dialect.build_lock_clause(*lock_type) {
                sql.push(' ');
                sql.push_str(&lock_clause);
            }
        }

        (sql, params)
    }

    /// 构建 INSERT SQL（参数绑定版本）。
    pub fn build_insert_with_params(
        &self,
        data: &std::collections::HashMap<String, Value>,
    ) -> (String, Vec<Value>) {
        let table = self.table.as_deref().unwrap_or_else(|| M::table_name());
        if data.is_empty() {
            return (String::new(), Vec::new());
        }

        let mut params = Vec::with_capacity(data.len());
        let capacity = 32 + table.len() + data.len() * 6;
        let mut sql = String::with_capacity(capacity);

        if self.insert_or_ignore {
            sql.push_str(&self.dialect.build_insert_or_ignore_prefix(table));
        } else {
            sql.push_str("INSERT INTO ");
            self.quote_into(table, &mut sql);
        }
        sql.push_str(" (");

        for (i, (k, v)) in data.iter().enumerate() {
            if i > 0 {
                sql.push_str(", ");
            }
            self.quote_into(k, &mut sql);
            params.push(v.clone());
        }

        sql.push_str(") VALUES (");
        for i in 0..data.len() {
            if i > 0 {
                sql.push_str(", ");
            }
            sql.push('?');
        }
        sql.push(')');
        if self.insert_or_ignore {
            // PostgreSQL 族的忽略语义在尾部：ON CONFLICT DO NOTHING
            sql.push_str(self.dialect.build_insert_or_ignore_suffix());
        }
        (sql, params)
    }

    /// P2-6：构建批量 INSERT SQL（参数绑定版本）。
    ///
    /// 生成 `INSERT INTO t (c1, c2) VALUES (?, ?), (?, ?), ...` 形式的多行插入 SQL。
    /// 所有行的列必须一致（取第一行的列顺序）；空行列表返回空 SQL。
    ///
    /// **L3 实现深度**：使用参数化占位符 `?`，所有值通过 `params` 绑定，杜绝 SQL 注入。
    pub fn build_batch_insert_with_params(
        &self,
        rows: &[std::collections::HashMap<String, Value>],
    ) -> (String, Vec<Value>) {
        let table = self.table.as_deref().unwrap_or_else(|| M::table_name());
        if rows.is_empty() {
            return (String::new(), Vec::new());
        }

        let first_row = &rows[0];
        let columns: Vec<&String> = first_row.keys().collect();
        let is_pg = self.dialect.db_type() == DbType::PostgreSQL;

        let capacity = 32
            + table.len()
            + columns.iter().map(|c| c.len() + 4).sum::<usize>()
            + rows.len() * (columns.len() * (if is_pg { 5 } else { 3 }) + 6);
        let mut sql = String::with_capacity(capacity);
        let mut params = Vec::with_capacity(rows.len() * columns.len());

        sql.push_str("INSERT INTO ");
        self.quote_into(table, &mut sql);
        sql.push_str(" (");
        for (i, col) in columns.iter().enumerate() {
            if i > 0 {
                sql.push_str(", ");
            }
            self.quote_into(col, &mut sql);
        }
        sql.push_str(") VALUES ");

        let mut param_idx = 1usize;
        for (row_i, row) in rows.iter().enumerate() {
            if row_i > 0 {
                sql.push_str(", ");
            }
            sql.push('(');
            for (col_i, col) in columns.iter().enumerate() {
                if col_i > 0 {
                    sql.push_str(", ");
                }
                match row.get(*col) {
                    Some(v) => {
                        params.push(v.clonecheap());
                        if is_pg {
                            sql.push('$');
                            push_usize_to_string(param_idx, &mut sql);
                            param_idx += 1;
                        } else {
                            sql.push('?');
                        }
                    }
                    None => {
                        sql.push_str("NULL");
                    }
                }
            }
            sql.push(')');
        }
        (sql, params)
    }

    /// P2-6：构建批量 Upsert SQL（参数绑定版本）。
    ///
    /// 在 `build_batch_insert_with_params` 基础上追加冲突处理子句：
    /// - MySQL: `ON DUPLICATE KEY UPDATE col=VALUES(col), ...`
    /// - PostgreSQL/SQLite: `ON CONFLICT (conflict_cols) DO UPDATE SET col=EXCLUDED.col, ...`
    /// - Oracle/SQL Server/ClickHouse/Db2: 返回 `Err(DbError::InvalidInput)`（不支持）
    ///
    /// # 参数
    /// - `rows`: 批量数据行（所有行的列必须一致）
    /// - `conflict_columns`: 冲突检测列（主键/唯一键）；MySQL 自动检测可传空
    /// - `update_columns`: 冲突时更新的列；空切片表示更新所有非冲突列
    ///
    /// # 返回
    /// - `Ok((sql, params))`: 生成的 SQL 和参数列表
    /// - `Err(DbError::InvalidInput)`: 方言不支持 upsert 或 rows 为空
    ///
    /// **L3 实现深度**：
    /// 1. SQL 下推：冲突处理由数据库执行，非内存判断
    /// 2. 参数化：所有值通过 `?` 占位符绑定，不拼接用户值
    /// 3. 实际执行：生成标准 INSERT...ON CONFLICT/ON DUPLICATE KEY SQL
    pub fn build_batch_upsert_with_params(
        &self,
        rows: &[std::collections::HashMap<String, Value>],
        conflict_columns: &[&str],
        update_columns: &[&str],
    ) -> Result<(String, Vec<Value>), crate::DbError> {
        if rows.is_empty() {
            return Err(crate::DbError::InvalidInput(
                "build_batch_upsert_with_params: rows cannot be empty".to_string(),
            ));
        }

        // 构建批量 INSERT 部分
        let (insert_sql, params) = self.build_batch_insert_with_params(rows);
        if insert_sql.is_empty() {
            return Err(crate::DbError::InvalidInput(
                "build_batch_upsert_with_params: failed to build INSERT part".to_string(),
            ));
        }

        // 取所有列名（原始未 quote）
        let all_columns: Vec<String> = rows[0].keys().cloned().collect();

        // 调用方言生成冲突处理子句
        let conflict_clause = self
            .dialect
            .build_upsert_on_conflict(conflict_columns, update_columns, &all_columns)
            .ok_or_else(|| {
                crate::DbError::InvalidInput(format!(
                    "build_batch_upsert_with_params: dialect {:?} does not support upsert (ON CONFLICT / ON DUPLICATE KEY UPDATE). Consider using MERGE statement or individual upserts instead.",
                    self.dialect.db_type()
                ))
            })?;

        let sql = format!("{} {}", insert_sql, conflict_clause);
        Ok((sql, params))
    }

    /// 构建 UPDATE SQL（参数绑定版本）。
    /// 参数顺序：SET 参数在前，WHERE 参数在后。
    pub fn build_update_with_params(
        &self,
        data: &std::collections::HashMap<String, Value>,
    ) -> (String, Vec<Value>) {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());
        if data.is_empty() {
            return (String::new(), Vec::new());
        }

        let mut set_clauses = Vec::with_capacity(data.len());
        let mut params = Vec::with_capacity(data.len());
        for (k, v) in data.iter() {
            set_clauses.push(format!("{} = ?", self.dialect.quote(k)));
            params.push(v.clone());
        }

        let mut sql = format!(
            "UPDATE {} SET {}",
            self.dialect.quote(&table),
            set_clauses.join(", ")
        );

        // P0-1：build_where_clause_with_params 内部已处理软删除条件
        let (where_clause, where_params) = self.build_where_clause_with_params();
        if !where_clause.is_empty() {
            sql.push_str(&where_clause);
            params.extend(where_params);
        }

        (sql, params)
    }

    /// 构建 DELETE SQL（参数绑定版本）。
    ///
    /// **P0-1 软删除集成（v1.3.0+）**：当 Model 启用软删除时，自动生成
    /// `UPDATE {table} SET {field} = NOW() WHERE ...` 而非 `DELETE FROM ...`。
    /// 参数列表为空（NOW() 由数据库填充）。
    pub fn build_delete_with_params(&self) -> (String, Vec<Value>) {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        // P0-1：软删除启用时转为 UPDATE SET {field} = NOW()
        if let Some(field) = self.soft_delete_field() {
            let (where_clause, where_params) = self.build_where_clause_with_params();
            let sql = format!(
                "UPDATE {} SET {} = NOW(){}",
                self.dialect.quote(&table),
                self.dialect.quote(field),
                where_clause
            );
            return (sql, where_params);
        }

        let mut sql = format!("DELETE FROM {}", self.dialect.quote(&table));
        let mut params = Vec::new();

        let (where_clause, where_params) = self.build_where_clause_with_params();
        if !where_clause.is_empty() {
            sql.push_str(&where_clause);
            params = where_params;
        }

        (sql, params)
    }

    /// 构建物理 DELETE SQL（参数绑定版本，绕过软删除）。
    ///
    /// 即使 Model 启用软删除，也生成 `DELETE FROM ...`，且不追加软删除过滤。
    pub fn build_force_delete_with_params(&self) -> (String, Vec<Value>) {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!("DELETE FROM {}", self.dialect.quote(&table));
        let mut params = Vec::new();

        // P0-1：物理删除不追加软删除过滤，使用 build_where_clause_with_params_no_soft_delete
        let (where_clause, where_params) = self.build_where_clause_with_params_options(false);
        if !where_clause.is_empty() {
            sql.push_str(&where_clause);
            params = where_params;
        }

        (sql, params)
    }

    /// 构建 COUNT 查询 SQL，返回 `SELECT COUNT(*) as total FROM <table> <where>`
    pub fn build_count(&self) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!(
            "SELECT COUNT(*) as total FROM {}",
            self.dialect.quote(&table)
        );
        sql.push_str(&self.build_where_clause());
        sql
    }

    /// 构建 EXISTS 查询 SQL，返回 `SELECT EXISTS(SELECT 1 FROM <table> <where> LIMIT 1)`
    pub fn build_exists(&self) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!("SELECT 1 FROM {}", self.dialect.quote(&table));
        sql.push_str(&self.build_where_clause());
        sql.push_str(" LIMIT 1");
        format!("SELECT EXISTS({})", sql)
    }

    /// 构建 MAX 聚合查询 SQL，返回 `SELECT MAX(<field>) as max_val FROM <table> <where>`
    pub fn build_max(&self, field: &str) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!(
            "SELECT MAX({}) as max_val FROM {}",
            self.dialect.quote(field),
            self.dialect.quote(&table)
        );
        sql.push_str(&self.build_where_clause());
        sql
    }

    /// 构建 MIN 聚合查询 SQL，返回 `SELECT MIN(<field>) as min_val FROM <table> <where>`
    pub fn build_min(&self, field: &str) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!(
            "SELECT MIN({}) as min_val FROM {}",
            self.dialect.quote(field),
            self.dialect.quote(&table)
        );
        sql.push_str(&self.build_where_clause());
        sql
    }

    /// 构建 SUM 聚合查询 SQL，返回 `SELECT SUM(<field>) as sum_val FROM <table> <where>`
    pub fn build_sum(&self, field: &str) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!(
            "SELECT SUM({}) as sum_val FROM {}",
            self.dialect.quote(field),
            self.dialect.quote(&table)
        );
        sql.push_str(&self.build_where_clause());
        sql
    }

    /// 构建 AVG 聚合查询 SQL，返回 `SELECT AVG(<field>) as avg_val FROM <table> <where>`
    pub fn build_avg(&self, field: &str) -> String {
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());

        let mut sql = format!(
            "SELECT AVG({}) as avg_val FROM {}",
            self.dialect.quote(field),
            self.dialect.quote(&table)
        );
        sql.push_str(&self.build_where_clause());
        sql
    }

    /// 校验生成的 SELECT SQL 语句
    /// 检查 SQL 语法、JOIN 列名、表名合法性
    pub fn validate(&self) -> Result<(), Vec<sz_orm_sql_validator::SqlValidationError>> {
        let sql = self.sql();
        let mut errors = Vec::new();

        if let Err(e) = sz_orm_sql_validator::validate_select(&sql) {
            errors.push(e);
        }

        // 校验 JOIN 子句产生的 SQL 是否合法
        if !self.joins.is_empty() {
            for join in &self.joins {
                match join {
                    JoinClause::Inner(_, left, right)
                    | JoinClause::Left(_, left, right)
                    | JoinClause::Right(_, left, right) => {
                        if let Err(e) = sz_orm_sql_validator::validate_column_name(left) {
                            errors.push(e);
                        }
                        if let Err(e) = sz_orm_sql_validator::validate_column_name(right) {
                            errors.push(e);
                        }
                    }
                    JoinClause::Relation(_, ft, fk, tt, tk) => {
                        for ident in [ft.as_str(), fk.as_str(), tt.as_str(), tk.as_str()] {
                            if let Err(e) = sz_orm_sql_validator::validate_column_name(ident) {
                                errors.push(e);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // 校验表名合法性
        let table = self
            .table
            .clone()
            .unwrap_or_else(|| M::table_name().to_string());
        if let Err(e) = sz_orm_sql_validator::validate_table_name(&table) {
            errors.push(e);
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// 校验生成的 INSERT SQL 语句
    /// 含空数据检测（EmptyInsertData 错误）
    pub fn validate_insert(
        &self,
        data: &std::collections::HashMap<String, Value>,
    ) -> Result<(), Vec<sz_orm_sql_validator::SqlValidationError>> {
        let sql = self.sql_insert(data);
        let mut errors = Vec::new();

        if sql.is_empty() {
            errors.push(sz_orm_sql_validator::SqlValidationError::EmptyInsertData);
            return Err(errors);
        }

        if let Err(e) = sz_orm_sql_validator::validate_insert(&sql) {
            errors.push(e);
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// 校验生成的 UPDATE SQL 语句
    /// 含空数据检测（EmptyUpdateData 错误）
    pub fn validate_update(
        &self,
        data: &std::collections::HashMap<String, Value>,
    ) -> Result<(), Vec<sz_orm_sql_validator::SqlValidationError>> {
        let sql = self.sql_update(data);
        let mut errors = Vec::new();

        if sql.is_empty() {
            errors.push(sz_orm_sql_validator::SqlValidationError::EmptyUpdateData);
            return Err(errors);
        }

        if let Err(e) = sz_orm_sql_validator::validate_update(&sql) {
            errors.push(e);
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// 校验生成的 DELETE SQL 语句
    pub fn validate_delete(&self) -> Result<(), Vec<sz_orm_sql_validator::SqlValidationError>> {
        let sql = self.sql_delete();
        let mut errors = Vec::new();

        if let Err(e) = sz_orm_sql_validator::validate_delete(&sql) {
            errors.push(e);
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// QueryBuilder 方法 requiring ModelExt（v2.2.0 B-3 select_exclude）
impl<M: Model + crate::model::ModelExt> QueryBuilder<M> {
    /// 排除指定字段查询（v2.2.0 B-3，与 `select_only` 互补）
    ///
    /// 从实体全部列中减去排除列，设置 Partial 模式查询保留列。
    ///
    /// # 错误
    ///
    /// - 排除不存在的字段 → `Err(DbError::InvalidInput)`
    /// - 排除所有字段 → `Err(DbError::InvalidInput)`
    ///
    /// # 示例
    ///
    /// ```ignore
    /// let sql = User::find()
    ///     .select_exclude(&["avatar", "blob_data"])?
    ///     .build_select();
    /// // SELECT id, name, email FROM users（排除 avatar 和 blob_data）
    /// ```
    pub fn select_exclude(mut self, fields: &[&str]) -> Result<Self, crate::DbError> {
        let all_columns = M::columns();
        let exclude_set: std::collections::HashSet<&str> = fields.iter().copied().collect();

        for field in fields {
            if !all_columns.contains(field) {
                return Err(crate::DbError::InvalidInput(format!(
                    "排除的字段不存在: {}",
                    field
                )));
            }
        }

        let retained: Vec<String> = all_columns
            .into_iter()
            .filter(|c| !exclude_set.contains(*c))
            .map(|s| s.to_string())
            .collect();

        if retained.is_empty() {
            return Err(crate::DbError::InvalidInput("不能排除所有字段".to_string()));
        }

        self.select_mode = crate::partial_model::SelectMode::Partial;
        self.select_columns = retained;
        Ok(self)
    }
}

impl<M: Model> fmt::Debug for QueryBuilder<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QueryBuilder")
            .field("table", &self.table)
            .field("select_columns", &self.select_columns)
            .field("where_conditions", &self.where_conditions.len())
            .field("limit", &self.limit_value)
            .finish()
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use crate::db_type::DbType;
    use crate::dialect::get_dialect;

    struct TestModel;
    impl Model for TestModel {
        type PrimaryKey = i64;

        fn table_name() -> &'static str {
            "test_models"
        }

        fn pk(&self) -> Self::PrimaryKey {
            1
        }

        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}
    }

    // P0-F04（2026-11-30 生产就绪整改）：CTE 慢路径参数覆盖回归测试。
    // OR 条件、软删除、租户、RLS、keyset 五个慢路径都不得丢弃 CTE 参数，
    // 且 CTE 参数必须先于主查询参数（占位符从左到右对齐）。
    struct CteSdModel;
    impl Model for CteSdModel {
        type PrimaryKey = i64;

        fn table_name() -> &'static str {
            "cte_sd_models"
        }

        fn pk(&self) -> Self::PrimaryKey {
            0
        }

        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}

        fn soft_delete_field() -> Option<&'static str> {
            Some("deleted_at")
        }
    }

    struct CteTenantModel;
    impl Model for CteTenantModel {
        type PrimaryKey = i64;

        fn table_name() -> &'static str {
            "cte_tenant_models"
        }

        fn pk(&self) -> Self::PrimaryKey {
            0
        }

        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}

        fn tenant_field() -> Option<&'static str> {
            Some("tenant_id")
        }
    }

    #[test]
    fn cte_params_survive_or_where_slow_path() {
        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::PostgreSQL).unwrap())
            .table("users")
            .select(vec!["id", "name"])
            .expect("valid columns")
            .with_cte(
                "active_users",
                "SELECT id FROM users WHERE status = ?",
                vec![Value::String("active".into())],
            )
            .expect("valid cte")
            .where_eq("tenant_id", Value::I64(7))
            .or_where_eq("role", Value::String("admin".into()));

        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("active_users"), "CTE prefix missing: {sql}");
        assert_eq!(
            params,
            vec![
                Value::String("active".into()),
                Value::I64(7),
                Value::String("admin".into()),
            ],
            "CTE param must precede OR-path WHERE params; sql = {sql}"
        );
    }

    #[test]
    fn cte_params_survive_soft_delete_slow_path() {
        let qb = QueryBuilder::<CteSdModel>::new(get_dialect(DbType::PostgreSQL).unwrap())
            .table("users")
            .select(vec!["id"])
            .expect("valid columns")
            .with_cte(
                "active_users",
                "SELECT id FROM users WHERE status = ?",
                vec![Value::String("active".into())],
            )
            .expect("valid cte")
            .where_eq("tenant_id", Value::I64(7));

        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("active_users"), "CTE prefix missing: {sql}");
        assert!(
            sql.contains("deleted_at"),
            "soft-delete slow path expected: {sql}"
        );
        assert_eq!(
            params.first(),
            Some(&Value::String("active".into())),
            "CTE param must survive soft-delete slow path; sql = {sql}"
        );
    }

    #[test]
    fn cte_params_survive_tenant_slow_path() {
        let qb = QueryBuilder::<CteTenantModel>::new(get_dialect(DbType::PostgreSQL).unwrap())
            .table("users")
            .select(vec!["id"])
            .expect("valid columns")
            .with_cte(
                "active_users",
                "SELECT id FROM users WHERE status = ?",
                vec![Value::String("active".into())],
            )
            .expect("valid cte")
            .with_tenant_id(7);

        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("active_users"), "CTE prefix missing: {sql}");
        assert_eq!(
            params.first(),
            Some(&Value::String("active".into())),
            "CTE param must survive tenant slow path; sql = {sql}"
        );
    }

    #[test]
    fn cte_params_survive_keyset_slow_path() {
        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::PostgreSQL).unwrap())
            .table("users")
            .select(vec!["id"])
            .expect("valid columns")
            .with_cte(
                "active_users",
                "SELECT id FROM users WHERE status = ?",
                vec![Value::String("active".into())],
            )
            .expect("valid cte")
            .keyset_after("id", Value::I64(100), 20);

        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("active_users"), "CTE prefix missing: {sql}");
        assert_eq!(
            params.first(),
            Some(&Value::String("active".into())),
            "CTE param must survive keyset slow path; sql = {sql}"
        );
        assert!(
            params.contains(&Value::I64(100)),
            "keyset cursor param expected: {sql:?}"
        );
    }

    #[cfg(feature = "tenant-quota-rls-enhanced")]
    #[test]
    fn cte_params_survive_rls_slow_path() {
        use std::sync::Arc;

        let enhancer = Arc::new(crate::tenant_quota_rls::RlsPolicyEnhancer::new());
        enhancer
            .with_policy(crate::tenant_quota_rls::EnhancedRlsPolicy::new(
                "users",
                crate::tenant_security::Principal::new(7, vec![]),
            ))
            .expect("policy registration");

        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::PostgreSQL).unwrap())
            .table("users")
            .select(vec!["id"])
            .expect("valid columns")
            .with_cte(
                "active_users",
                "SELECT id FROM users WHERE status = ?",
                vec![Value::String("active".into())],
            )
            .expect("valid cte")
            .with_tenant_id(7)
            .with_rls_policy_enhancer(enhancer);

        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("active_users"), "CTE prefix missing: {sql}");
        assert_eq!(
            params.first(),
            Some(&Value::String("active".into())),
            "CTE param must survive RLS slow path; sql = {sql}"
        );
    }

    // P0-F08（2026-11-30 生产就绪整改）：RLS 增强器错误必须失败关闭。
    // 策略属于租户 2、请求属于租户 1 → enhance_query 返回 RlsPolicyConflict；
    // 修复前 `Err(_) => None` 静默省略 RLS 条件（fail-open），修复后必须产生
    // `1 = 0` 拒绝全部行的谓词。
    #[cfg(feature = "tenant-quota-rls-enhanced")]
    #[test]
    fn rls_policy_conflict_fails_closed() {
        use std::sync::Arc;

        let enhancer = Arc::new(crate::tenant_quota_rls::RlsPolicyEnhancer::new());
        enhancer
            .with_policy(crate::tenant_quota_rls::EnhancedRlsPolicy::new(
                "users",
                crate::tenant_security::Principal::new(2, vec![]),
            ))
            .expect("policy registration");

        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::Sqlite).unwrap())
            .table("users")
            .with_tenant_id(1)
            .with_rls_policy_enhancer(enhancer);

        let (sql, _) = qb.build_select_with_params();
        assert!(sql.contains("1 = 0"), "SQL must fail closed: {sql}");
    }

    #[test]
    fn test_query_builder_select() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").select(vec!["id", "name"])?.sql();
        assert!(sql.contains("SELECT `id`, `name` FROM"));
        assert!(sql.contains("`users`"));
        Ok(())
    }

    #[test]
    fn test_query_builder_where() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder
            .table("users")
            .where_eq("status", crate::value::Value::String("active".into()))
            .where_gt("age", crate::value::Value::I64(18))
            .sql();

        assert!(sql.contains("WHERE"));
        assert!(sql.contains("`status` = 'active'"));
        assert!(sql.contains("`age` > 18"));
        Ok(())
    }

    #[test]
    fn test_query_builder_order_by() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder
            .table("users")
            .order_by("created_at")
            .order_desc("id")
            .sql();

        assert!(sql.contains("ORDER BY"));
        assert!(sql.contains("`created_at` ASC"));
        assert!(sql.contains("`id` DESC"));
        Ok(())
    }

    #[test]
    fn test_query_builder_limit_offset() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").limit(10).offset(20).sql();

        assert!(sql.contains("LIMIT 10"));
        assert!(sql.contains("OFFSET 20"));
        Ok(())
    }

    #[test]
    fn test_query_builder_page() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").page(3, 20).sql();

        assert!(sql.contains("LIMIT 20"));
        assert!(sql.contains("OFFSET 40"));
        Ok(())
    }

    #[test]
    fn test_query_builder_insert() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("test".to_string()));
        data.insert("age".to_string(), Value::I64(25));

        let sql = builder.table("users").sql_insert(&data);

        assert!(sql.contains("INSERT INTO"));
        assert!(sql.contains("`name`"));
        assert!(sql.contains("'test'"));
        Ok(())
    }

    #[test]
    fn test_query_builder_update() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("updated".to_string()));

        let sql = builder
            .table("users")
            .where_eq("id", Value::I64(1))
            .sql_update(&data);

        assert!(sql.contains("UPDATE"));
        assert!(sql.contains("`name` = 'updated'"));
        assert!(sql.contains("WHERE"));
        Ok(())
    }

    #[test]
    fn test_query_builder_delete() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder
            .table("users")
            .where_eq("id", Value::I64(1))
            .sql_delete();

        assert!(sql.contains("DELETE FROM"));
        assert!(sql.contains("WHERE"));
        Ok(())
    }

    #[test]
    fn test_query_builder_count() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").build_count();

        assert!(sql.contains("SELECT COUNT(*)"));
        assert!(sql.contains("FROM"));
        Ok(())
    }

    #[test]
    fn test_query_builder_where_in() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder
            .table("users")
            .where_in("id", vec![Value::I64(1), Value::I64(2), Value::I64(3)])
            .sql();

        assert!(sql.contains("IN ("));
        Ok(())
    }

    #[test]
    fn test_query_builder_where_between() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder
            .table("users")
            .where_between("age", Value::I64(18), Value::I64(30))
            .sql();

        assert!(sql.contains("BETWEEN"));
        Ok(())
    }

    #[test]
    fn test_query_builder_where_null() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").where_null("deleted_at").sql();

        assert!(sql.contains("IS NULL"));
        Ok(())
    }

    #[test]
    fn test_query_builder_join() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder
            .table("users")
            .join_inner("posts", "users.id", "posts.user_id")
            .sql();

        assert!(sql.contains("INNER JOIN"));
        assert!(sql.contains("`posts`"));
        Ok(())
    }

    #[test]
    fn test_query_builder_group_by() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").group_by("status").sql();

        assert!(sql.contains("GROUP BY"));
        assert!(sql.contains("`status`"));
        Ok(())
    }

    #[test]
    fn test_query_builder_max() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").build_max("score");

        assert!(sql.contains("MAX("));
        assert!(sql.contains("`score`"));
        Ok(())
    }

    #[test]
    fn test_query_builder_min() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("users").build_min("price");

        assert!(sql.contains("MIN("));
        assert!(sql.contains("`price`"));
        Ok(())
    }

    #[test]
    fn test_query_builder_sum() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("orders").build_sum("amount");

        assert!(sql.contains("SUM("));
        assert!(sql.contains("`amount`"));
        Ok(())
    }

    #[test]
    fn test_query_builder_avg() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let sql = builder.table("scores").build_avg("value");

        assert!(sql.contains("AVG("));
        assert!(sql.contains("`value`"));
        Ok(())
    }

    #[test]
    fn test_validator_select() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let result = builder
            .table("users")
            .select(vec!["id", "name"])?
            .validate();
        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn test_validator_select_with_join() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let result = builder
            .table("users")
            .join_inner("posts", "users.id", "posts.user_id")
            .validate();
        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn test_validator_insert() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("test".to_string()));

        let result = builder.table("users").validate_insert(&data);
        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn test_validator_insert_empty_data() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let data = std::collections::HashMap::new();
        let result = builder.table("users").validate_insert(&data);
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn test_validator_update() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("updated".to_string()));

        let result = builder.table("users").validate_update(&data);
        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn test_validator_update_empty_data() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let data = std::collections::HashMap::new();
        let result = builder.table("users").validate_update(&data);
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn test_validator_delete() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        let result = builder
            .table("users")
            .where_eq("id", Value::I64(1))
            .validate_delete();
        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn test_validator_delete_no_where() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        // DELETE without WHERE still produces valid SQL (just no filter)
        let result = builder.table("users").validate_delete();
        assert!(result.is_ok());
        Ok(())
    }

    // ==================== M-3 select_quoted 测试 ====================

    #[test]
    fn test_m3_select_quoted_valid_columns() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);
        let builder = builder.table("users").select_quoted(vec!["id", "name"])?;
        let sql = builder.sql();
        // 应自动 quote 列名
        assert!(sql.contains("SELECT `id`, `name` FROM"));
        assert!(sql.contains("`users`"));
        Ok(())
    }

    #[test]
    fn test_m3_select_quoted_rejects_sql_injection() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);

        // SQL 注入尝试：分号 + DROP TABLE
        let result = builder
            .table("users")
            .select_quoted(vec!["id; DROP TABLE users"]);
        assert!(result.is_err());

        // 含引号
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);
        let result = builder.table("users").select_quoted(vec!["name'"]);
        assert!(result.is_err());

        // 数字开头
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);
        let result = builder.table("users").select_quoted(vec!["1col"]);
        assert!(result.is_err());

        // 含空格
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);
        let result = builder.table("users").select_quoted(vec!["col name"]);
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn test_m3_select_quoted_postgresql_dialect() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::PostgreSQL)?;
        let builder = QueryBuilder::<TestModel>::new(dialect);
        let builder = builder.table("users").select_quoted(vec!["id", "name"])?;
        let sql = builder.sql();
        // PostgreSQL 使用双引号
        assert!(sql.contains("SELECT \"id\", \"name\" FROM"));
        assert!(sql.contains("\"users\""));
        Ok(())
    }

    // ==================== P0-1 软删除集成行为测试 ====================

    /// 软删除测试模型：实现 soft_delete_field() 返回 "deleted_at"
    struct SoftDeleteModel;
    impl Model for SoftDeleteModel {
        type PrimaryKey = i64;

        fn table_name() -> &'static str {
            "soft_users"
        }

        fn pk(&self) -> Self::PrimaryKey {
            1
        }

        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}

        fn soft_delete_field() -> Option<&'static str> {
            Some("deleted_at")
        }
    }

    /// 行为级测试 L3-1：软删除模型 build_select 自动追加 `WHERE deleted_at IS NULL`
    ///
    /// 用户视角：查询软删除模型时，自动过滤已删除记录，无需手动写条件。
    #[test]
    fn test_p01_soft_delete_select_auto_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<SoftDeleteModel>::new(dialect);
        let sql = builder.table("soft_users").sql();
        // 必须自动追加软删除过滤
        assert!(
            sql.contains("`deleted_at` IS NULL"),
            "软删除模型 SELECT 必须自动追加 `deleted_at` IS NULL，实际: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-2：软删除模型 + 用户 WHERE 条件，软删除条件以 AND 追加
    #[test]
    fn test_p01_soft_delete_select_with_user_where() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .where_eq("status", Value::String("active".into()))
            .sql();
        // 用户条件 + 软删除条件 同时存在
        assert!(sql.contains("`status` = "), "用户条件应保留: {}", sql);
        assert!(
            sql.contains("`deleted_at` IS NULL"),
            "软删除条件应自动追加: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-3：without_soft_delete() 临时禁用软删除过滤
    ///
    /// 用户视角：管理员查询已删除记录时，可禁用自动过滤。
    #[test]
    fn test_p01_soft_delete_without_soft_delete() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .without_soft_delete()
            .sql();
        // 不应包含软删除过滤
        assert!(
            !sql.contains("`deleted_at` IS NULL"),
            "without_soft_delete 应禁用过滤，实际: {}",
            sql
        );
        // 也应无 WHERE 子句（因为用户未提供任何条件）
        assert!(
            !sql.contains("WHERE"),
            "无用户条件 + 禁用软删除应无 WHERE 子句: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-4：软删除模型 build_delete 自动转为 UPDATE
    ///
    /// 用户视角：调用 delete 实际是软删除 UPDATE，不是物理 DELETE。
    #[test]
    fn test_p01_soft_delete_delete_becomes_update() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .where_eq("id", Value::I64(42))
            .sql_delete();
        // 应生成 UPDATE 而非 DELETE
        assert!(
            sql.starts_with("UPDATE"),
            "软删除模型的 build_delete 应生成 UPDATE，实际: {}",
            sql
        );
        assert!(
            !sql.contains("DELETE FROM"),
            "不应生成 DELETE FROM: {}",
            sql
        );
        assert!(
            sql.contains("`deleted_at` = NOW()"),
            "应设置 deleted_at = NOW(): {}",
            sql
        );
        // 软删除条件应自动追加，防止更新已删除记录
        assert!(
            sql.contains("`deleted_at` IS NULL"),
            "软删除 UPDATE 应追加 deleted_at IS NULL 防止重复删除: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-5：build_force_delete 物理删除，不追加软删除过滤
    ///
    /// 用户视角：管理员强制清除时使用 build_force_delete。
    #[test]
    fn test_p01_soft_delete_force_delete() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .where_eq("id", Value::I64(99))
            .build_force_delete();
        // 应生成 DELETE FROM
        assert!(
            sql.starts_with("DELETE FROM"),
            "build_force_delete 应生成 DELETE FROM，实际: {}",
            sql
        );
        // 不应追加软删除过滤
        assert!(
            !sql.contains("`deleted_at` IS NULL"),
            "物理删除不应追加软删除过滤: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-6：build_select_with_params 自动追加软删除条件（参数化版本）
    #[test]
    fn test_p01_soft_delete_select_with_params() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .where_eq("id", Value::I64(1))
            .build_select_with_params();
        assert!(
            sql.contains("`deleted_at` IS NULL"),
            "参数化版本也应自动追加软删除: {}",
            sql
        );
        assert_eq!(params.len(), 1, "参数应为 1 个（用户 where_eq 的值）");
        assert_eq!(params[0], Value::I64(1));
        Ok(())
    }

    /// 行为级测试 L3-7：build_delete_with_params 自动转为 UPDATE
    #[test]
    fn test_p01_soft_delete_delete_with_params_becomes_update() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .where_eq("id", Value::I64(7))
            .build_delete_with_params();
        assert!(sql.starts_with("UPDATE"), "应生成 UPDATE: {}", sql);
        assert!(
            sql.contains("`deleted_at` = NOW()"),
            "应设置 NOW(): {}",
            sql
        );
        assert_eq!(params.len(), 1, "参数应为 1 个（WHERE 的值）");
        Ok(())
    }

    /// 行为级测试 L3-8：build_force_delete_with_params 物理删除（参数化版本）
    #[test]
    fn test_p01_soft_delete_force_delete_with_params() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .where_eq("id", Value::I64(11))
            .build_force_delete_with_params();
        assert!(sql.starts_with("DELETE FROM"), "应生成 DELETE: {}", sql);
        assert!(
            !sql.contains("`deleted_at` IS NULL"),
            "不应追加软删除过滤: {}",
            sql
        );
        assert_eq!(params.len(), 1);
        Ok(())
    }

    /// 行为级测试 L3-9：非软删除模型 TestModel 不追加软删除条件
    ///
    /// 用户视角：未启用软删除的模型行为不变。
    #[test]
    fn test_p01_non_soft_delete_model_unchanged() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .sql();
        assert!(
            !sql.contains("deleted_at"),
            "非软删除模型不应追加 deleted_at: {}",
            sql
        );
        // build_delete 仍生成 DELETE FROM
        let dialect = get_dialect(DbType::MySQL)?;
        let del_sql = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .sql_delete();
        assert!(
            del_sql.starts_with("DELETE FROM"),
            "非软删除模型 build_delete 应生成 DELETE: {}",
            del_sql
        );
        Ok(())
    }

    /// 行为级测试 L3-10：build_count 也应自动追加软删除条件
    #[test]
    fn test_p01_soft_delete_count_auto_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<SoftDeleteModel>::new(dialect)
            .table("soft_users")
            .build_count();
        assert!(
            sql.contains("`deleted_at` IS NULL"),
            "build_count 也应追加软删除过滤: {}",
            sql
        );
        Ok(())
    }

    // ==================== P0-2 参数化查询注入防护测试 ====================

    /// 行为级测试 L3-11：where_eq 使用 `?` 占位符，值收集到 params
    ///
    /// 用户视角：参数化查询杜绝 SQL 注入。
    #[test]
    fn test_p02_where_eq_uses_placeholder() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("name", Value::String("alice".into()))
            .build_select_with_params();
        // SQL 中应含 `?` 占位符，不应内嵌值
        assert!(sql.contains("`name` = ?"), "应使用 ? 占位符: {}", sql);
        assert!(!sql.contains("'alice'"), "不应内嵌值到 SQL: {}", sql);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::String("alice".into()));
        Ok(())
    }

    /// v6.2 性能优化：验证 build_select_with_params 优化后参数化路径不退化。
    ///
    /// 使用含单引号的值 `O'Brien`，确认值走 `?` 占位符而非字符串拼接，
    /// 杜绝 SQL 注入风险。
    #[test]
    fn build_select_with_params_no_string_concat() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("name", Value::String("O'Brien".into()))
            .build_select_with_params();
        assert!(sql.contains("`name` = ?"), "应使用 ? 占位符: {}", sql);
        assert!(
            !sql.contains("O'Brien"),
            "不应将值内嵌到 SQL（字符串拼接）: {}",
            sql
        );
        assert!(
            !sql.contains("O\\'Brien"),
            "不应将转义值内嵌到 SQL: {}",
            sql
        );
        assert_eq!(params.len(), 1, "应有 1 个参数: {:?}", params);
        assert_eq!(params[0], Value::String("O'Brien".into()));
        Ok(())
    }

    /// 行为级测试 L3-12：where_like 使用 `?` 占位符
    #[test]
    fn test_p02_where_like_uses_placeholder() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_like("name", Value::String("%alice%".into()))
            .build_select_with_params();
        assert!(sql.contains("`name` LIKE ?"), "应使用 LIKE ?: {}", sql);
        assert!(!sql.contains("%alice%"), "不应内嵌 pattern: {}", sql);
        assert_eq!(params.len(), 1);
        Ok(())
    }

    /// 行为级测试 L3-12a：where_ne 使用 `?` 占位符
    ///
    /// 验证 P0-2 参数化 API where_ne 生成 `field != ?` 且值不内嵌。
    #[test]
    fn test_p02_where_ne_uses_placeholder() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_ne("status", Value::I64(0))
            .build_select_with_params();
        assert!(sql.contains("`status` != ?"), "应使用 != ?: {}", sql);
        assert!(!sql.contains("!= 0"), "不应内嵌值: {}", sql);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::I64(0));
        Ok(())
    }

    /// 行为级测试 L3-12b：where_ge 使用 `?` 占位符
    ///
    /// 验证 P0-2 参数化 API where_ge 生成 `field >= ?` 且值不内嵌。
    #[test]
    fn test_p02_where_ge_uses_placeholder() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_ge("age", Value::I64(18))
            .build_select_with_params();
        assert!(sql.contains("`age` >= ?"), "应使用 >= ?: {}", sql);
        assert!(!sql.contains(">= 18"), "不应内嵌值: {}", sql);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::I64(18));
        Ok(())
    }

    /// 行为级测试 L3-12c：where_lt 使用 `?` 占位符
    ///
    /// 验证 P0-2 参数化 API where_lt 生成 `field < ?` 且值不内嵌。
    #[test]
    fn test_p02_where_lt_uses_placeholder() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_lt("score", Value::F64(60.0))
            .build_select_with_params();
        assert!(sql.contains("`score` < ?"), "应使用 < ?: {}", sql);
        assert!(!sql.contains("< 60"), "不应内嵌值: {}", sql);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::F64(60.0));
        Ok(())
    }

    /// 行为级测试 L3-13：注入攻击防护 - 值含 SQL 关键字也不会被解释执行
    ///
    /// 用户视角：即使用户输入 `'; DROP TABLE users; --`，也不会造成注入。
    #[test]
    fn test_p02_injection_protection_drop_table() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let evil_input = "'; DROP TABLE users; --".to_string();
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("name", Value::String(evil_input.clone()))
            .build_select_with_params();
        // SQL 中不应出现 DROP TABLE
        assert!(!sql.contains("DROP TABLE"), "SQL 注入未防护: {}", sql);
        // 整个恶意字符串应作为单一参数传递
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::String(evil_input));
        // SQL 中只有 1 个 `?`
        assert_eq!(sql.matches('?').count(), 1);
        Ok(())
    }

    /// 行为级测试 L3-14：注入攻击防护 - OR 1=1 经典攻击
    #[test]
    fn test_p02_injection_protection_or_one_equals_one() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let evil = "' OR '1'='1".to_string();
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("name", Value::String(evil.clone()))
            .build_select_with_params();
        assert!(!sql.contains("OR '1'='1'"), "OR 1=1 注入未防护: {}", sql);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::String(evil));
        Ok(())
    }

    /// 行为级测试 L3-15：多参数顺序正确（WHERE a = ? AND b = ?）
    #[test]
    fn test_p02_multiple_params_order() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("name", Value::String("alice".into()))
            .where_gt("age", Value::I64(18))
            .where_le("score", Value::F64(99.5))
            .build_select_with_params();
        assert_eq!(sql.matches('?').count(), 3, "应有 3 个占位符: {}", sql);
        assert_eq!(params.len(), 3);
        // 参数顺序应与 WHERE 子句出现顺序一致
        assert_eq!(params[0], Value::String("alice".into()));
        assert_eq!(params[1], Value::I64(18));
        assert_eq!(params[2], Value::F64(99.5));
        Ok(())
    }

    /// 行为级测试 L3-16：where_in 参数化
    #[test]
    fn test_p02_where_in_uses_placeholders() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_in("id", vec![Value::I64(1), Value::I64(2), Value::I64(3)])
            .build_select_with_params();
        assert!(
            sql.contains("`id` IN (?, ?, ?)"),
            "应使用 3 个占位符: {}",
            sql
        );
        assert_eq!(params.len(), 3);
        Ok(())
    }

    /// 行为级测试 L3-17：where_between 参数化
    #[test]
    fn test_p02_where_between_uses_placeholders() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_between("age", Value::I64(18), Value::I64(65))
            .build_select_with_params();
        assert!(
            sql.contains("`age` BETWEEN ? AND ?"),
            "应使用 2 个占位符: {}",
            sql
        );
        assert_eq!(params.len(), 2);
        assert_eq!(params[0], Value::I64(18));
        assert_eq!(params[1], Value::I64(65));
        Ok(())
    }

    /// 行为级测试 L3-18：UPDATE 参数化版本 - SET 参数在前，WHERE 参数在后
    #[test]
    fn test_p02_update_params_order_set_before_where() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("bob".into()));
        data.insert("age".to_string(), Value::I64(30));
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(99))
            .build_update_with_params(&data);
        // SET 子句应有 2 个占位符，WHERE 子句 1 个，共 3 个
        assert_eq!(sql.matches('?').count(), 3, "应有 3 个 ?: {}", sql);
        assert_eq!(params.len(), 3);
        // 前 2 个为 SET 参数，最后 1 个为 WHERE 参数
        // 注意：HashMap 迭代顺序未指定，仅校验 WHERE 参数在最后
        assert_eq!(params[2], Value::I64(99));
        Ok(())
    }

    /// 行为级测试 L3-19：build_where_clause（无参数版本）参数化条件内嵌值
    ///
    /// 验证无参数版本（build_select）对参数化条件的处理：直接内嵌转义值。
    #[test]
    fn test_p02_build_where_clause_inlines_value() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("name", Value::String("alice".into()))
            .sql();
        // 无参数版本应内嵌值（依赖 to_param_with_dialect 转义）
        assert!(
            sql.contains("`name` = "),
            "无参数版本应含 WHERE 条件: {}",
            sql
        );
        // 不应含 `?`（无参数版本）
        assert!(
            !sql.contains("`name` = ?"),
            "无参数版本不应使用 ? 占位符: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-20：is_soft_delete_disabled 反映状态
    #[test]
    fn test_p01_is_soft_delete_disabled_flag() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<SoftDeleteModel>::new(dialect);
        assert!(!builder.is_soft_delete_disabled(), "默认应启用软删除过滤");
        let builder =
            QueryBuilder::<SoftDeleteModel>::new(get_dialect(DbType::MySQL)?).without_soft_delete();
        assert!(
            builder.is_soft_delete_disabled(),
            "without_soft_delete 后应反映禁用状态"
        );
        Ok(())
    }

    // ==================== P0-3 多租户自动过滤行为测试 ====================

    /// 多租户测试模型：实现 tenant_field() 返回 "tenant_id"
    struct TenantModel;
    impl Model for TenantModel {
        type PrimaryKey = i64;

        fn table_name() -> &'static str {
            "orders"
        }

        fn pk(&self) -> Self::PrimaryKey {
            1
        }

        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}

        fn tenant_field() -> Option<&'static str> {
            Some("tenant_id")
        }
    }

    /// 同时实现软删除 + 多租户的模型
    struct SoftDeleteAndTenantModel;
    impl Model for SoftDeleteAndTenantModel {
        type PrimaryKey = i64;

        fn table_name() -> &'static str {
            "documents"
        }

        fn pk(&self) -> Self::PrimaryKey {
            1
        }

        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}

        fn soft_delete_field() -> Option<&'static str> {
            Some("deleted_at")
        }

        fn tenant_field() -> Option<&'static str> {
            Some("tenant_id")
        }
    }

    /// 行为级测试 L3-21：多租户模型 + with_tenant_id 自动追加 WHERE tenant_id = ?
    ///
    /// 用户视角：设置租户 ID 后，查询自动过滤当前租户数据。
    #[test]
    fn test_p03_tenant_select_auto_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(42)
            .build_select_with_params();
        assert!(
            sql.contains("`tenant_id` = ?"),
            "多租户模型应自动追加 tenant_id = ?: {}",
            sql
        );
        assert_eq!(params.len(), 1, "应有 1 个参数（tenant_id 值）");
        assert_eq!(params[0], Value::I64(42));
        Ok(())
    }

    /// 行为级测试 L3-22：多租户模型 + 用户 WHERE 条件 + 租户条件
    #[test]
    fn test_p03_tenant_select_with_user_where() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(7)
            .where_eq("status", Value::String("active".into()))
            .build_select_with_params();
        assert!(sql.contains("`status` = ?"), "用户条件应保留: {}", sql);
        assert!(
            sql.contains("`tenant_id` = ?"),
            "租户条件应自动追加: {}",
            sql
        );
        assert_eq!(params.len(), 2, "应有 2 个参数");
        // 第 1 个为用户 where_eq 的值，第 2 个为 tenant_id
        assert_eq!(params[0], Value::String("active".into()));
        assert_eq!(params[1], Value::I64(7));
        Ok(())
    }

    /// 行为级测试 L3-23：without_tenant() 临时禁用租户过滤
    ///
    /// 用户视角：管理员跨租户查询时禁用自动过滤。
    #[test]
    fn test_p03_tenant_without_tenant() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(42)
            .without_tenant()
            .build_select_with_params();
        assert!(
            !sql.contains("`tenant_id` = ?"),
            "without_tenant 应禁用过滤: {}",
            sql
        );
        assert_eq!(params.len(), 0, "不应有租户参数");
        Ok(())
    }

    /// 行为级测试 L3-24：多租户模型 build_delete 自动追加租户条件
    ///
    /// 用户视角：删除操作自动限定在当前租户，防止跨租户删除。
    #[test]
    fn test_p03_tenant_delete_auto_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(99)
            .where_eq("id", Value::I64(1))
            .build_delete_with_params();
        assert!(
            sql.contains("`tenant_id` = ?"),
            "删除应自动追加租户条件: {}",
            sql
        );
        // 2 个参数：where_eq(id=1) + tenant_id=99
        assert_eq!(params.len(), 2);
        assert_eq!(params[0], Value::I64(1));
        assert_eq!(params[1], Value::I64(99));
        Ok(())
    }

    /// 行为级测试 L3-25：多租户模型 build_update 自动追加租户条件
    #[test]
    fn test_p03_tenant_update_auto_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let mut data = std::collections::HashMap::new();
        data.insert("status".to_string(), Value::String("shipped".into()));
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(5)
            .where_eq("id", Value::I64(10))
            .build_update_with_params(&data);
        assert!(
            sql.contains("`tenant_id` = ?"),
            "更新应自动追加租户条件: {}",
            sql
        );
        // 3 个参数：SET status + WHERE id + tenant_id
        assert_eq!(params.len(), 3);
        // 最后一个应为 tenant_id
        assert_eq!(params[2], Value::I64(5));
        Ok(())
    }

    /// 行为级测试 L3-26：多租户模型 build_count 自动追加租户条件
    #[test]
    fn test_p03_tenant_count_auto_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let sql = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(42)
            .build_count();
        assert!(
            sql.contains("`tenant_id` = 42"),
            "build_count 应追加租户条件（无参数版本内嵌值）: {}",
            sql
        );
        Ok(())
    }

    /// 行为级测试 L3-27：非多租户模型 TestModel 不追加租户条件
    ///
    /// 用户视角：未启用多租户的模型行为不变。
    #[test]
    fn test_p03_non_tenant_model_unchanged() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        // 即使设置了 with_tenant_id，非多租户模型也不应追加
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .with_tenant_id(42)
            .build_select_with_params();
        assert!(
            !sql.contains("tenant_id"),
            "非多租户模型不应追加 tenant_id: {}",
            sql
        );
        assert_eq!(params.len(), 0);
        Ok(())
    }

    /// 行为级测试 L3-28：多租户模型未设置 tenant_id 时默认拒绝（R9）
    ///
    /// R9：模型声明租户字段但无租户上下文时，追加恒假条件 `1 = 0`，
    /// 查询返回空集（不再放行全表）。跨租户查询须显式 `without_tenant()`。
    /// v9.2.0 安全修复 #4：multi-tenant-enhanced feature 下改为强制要求上下文（见 test_mt_no_context_panics）
    #[cfg(not(feature = "multi-tenant-enhanced"))]
    #[test]
    fn test_p03_tenant_no_id_default_deny() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .build_select_with_params();
        assert!(
            sql.contains("1 = 0"),
            "未设置 tenant_id 时应追加恒假条件（默认拒绝）: {}",
            sql
        );
        assert!(
            !sql.contains("tenant_id` = ?"),
            "默认拒绝路径不应绑定租户参数: {}",
            sql
        );
        assert_eq!(params.len(), 0);
        Ok(())
    }

    /// R9：显式 `without_tenant()` 才能跨租户查询（管理场景）
    #[cfg(not(feature = "multi-tenant-enhanced"))]
    #[test]
    fn test_p03_tenant_no_id_without_tenant_allows() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .without_tenant()
            .build_select_with_params();
        assert!(
            !sql.contains("1 = 0"),
            "without_tenant 后不应默认拒绝: {}",
            sql
        );
        assert_eq!(params.len(), 0);
        Ok(())
    }

    /// 行为级测试 L3-29：软删除 + 多租户组合，两个条件同时追加
    ///
    /// 用户视角：同时启用软删除和多租户时，查询自动追加两个条件。
    #[test]
    fn test_p03_soft_delete_and_tenant_combined() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<SoftDeleteAndTenantModel>::new(dialect)
            .table("documents")
            .with_tenant_id(100)
            .where_eq("title", Value::String("report".into()))
            .build_select_with_params();
        // 软删除条件
        assert!(
            sql.contains("`deleted_at` IS NULL"),
            "应追加软删除条件: {}",
            sql
        );
        // 租户条件
        assert!(sql.contains("`tenant_id` = ?"), "应追加租户条件: {}", sql);
        // 用户条件
        assert!(sql.contains("`title` = ?"), "用户条件应保留: {}", sql);
        // 2 个参数：where_eq(title) + tenant_id（软删除 IS NULL 无参数）
        assert_eq!(params.len(), 2);
        assert_eq!(params[0], Value::String("report".into()));
        assert_eq!(params[1], Value::I64(100));
        Ok(())
    }

    /// 行为级测试 L3-30：without_tenant + without_soft_delete 同时禁用
    #[test]
    fn test_p03_without_tenant_and_soft_delete() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<SoftDeleteAndTenantModel>::new(dialect)
            .table("documents")
            .with_tenant_id(100)
            .without_tenant()
            .without_soft_delete()
            .build_select_with_params();
        assert!(
            !sql.contains("`deleted_at` IS NULL"),
            "应禁用软删除: {}",
            sql
        );
        assert!(!sql.contains("`tenant_id` = ?"), "应禁用租户: {}", sql);
        assert_eq!(params.len(), 0);
        Ok(())
    }

    /// 行为级测试 L3-31：is_tenant_disabled 反映状态
    #[test]
    fn test_p03_is_tenant_disabled_flag() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TenantModel>::new(dialect);
        assert!(!builder.is_tenant_disabled(), "默认应启用租户过滤");
        let builder = QueryBuilder::<TenantModel>::new(get_dialect(DbType::MySQL)?)
            .with_tenant_id(1)
            .without_tenant();
        assert!(
            builder.is_tenant_disabled(),
            "without_tenant 后应反映禁用状态"
        );
        Ok(())
    }

    /// 行为级测试 L3-32：build_force_delete 保留租户条件（防止跨租户物理删除）
    ///
    /// 用户视角：物理删除也应受租户隔离约束，跨租户操作需显式 without_tenant()。
    #[test]
    fn test_p03_tenant_force_delete_keeps_tenant_filter() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TenantModel>::new(dialect)
            .table("orders")
            .with_tenant_id(42)
            .where_eq("id", Value::I64(999))
            .build_force_delete_with_params();
        // 物理删除不应追加软删除（TenantModel 未实现软删除，无影响）
        // 但应保留租户条件
        assert!(
            sql.contains("`tenant_id` = ?"),
            "物理删除应保留租户条件: {}",
            sql
        );
        assert_eq!(params.len(), 2);
        assert_eq!(params[0], Value::I64(999));
        assert_eq!(params[1], Value::I64(42));
        Ok(())
    }

    // ─── v3.3.0 multi-tenant-enhanced：上下文自动注入测试 ──────────────

    /// 既有 with_tenant_id 行为不变（显式优先于上下文自动注入）
    #[cfg(feature = "multi-tenant-enhanced")]
    #[tokio::test]
    async fn test_mt_explicit_tenant_id_takes_priority() -> Result<(), crate::DbError> {
        let ctx = crate::tenant_context::TenantContext::new(
            99,
            crate::tenant_context::IsolationStrategy::RowLevel,
        );
        ctx.scope(async {
            // 显式 with_tenant_id(42) 应优先于上下文的 tenant_id=99
            let (sql, params) =
                QueryBuilder::<TenantModel>::new(get_dialect(DbType::MySQL).unwrap())
                    .table("orders")
                    .with_tenant_id(42)
                    .build_select_with_params();
            assert!(sql.contains("`tenant_id` = ?"), "应追加租户条件: {}", sql);
            assert_eq!(params.len(), 1);
            assert_eq!(params[0], Value::I64(42), "显式 tenant_id 应优先");
        })
        .await;
        Ok(())
    }

    /// 上下文自动注入：未显式 with_tenant_id 时从 TenantContext 读取
    #[cfg(feature = "multi-tenant-enhanced")]
    #[tokio::test]
    async fn test_mt_context_auto_inject() -> Result<(), crate::DbError> {
        let ctx = crate::tenant_context::TenantContext::new(
            77,
            crate::tenant_context::IsolationStrategy::RowLevel,
        );
        ctx.scope(async {
            let (sql, params) =
                QueryBuilder::<TenantModel>::new(get_dialect(DbType::MySQL).unwrap())
                    .table("orders")
                    .build_select_with_params();
            assert!(
                sql.contains("`tenant_id` = ?"),
                "应从上下文自动追加租户条件: {}",
                sql
            );
            assert_eq!(params.len(), 1);
            assert_eq!(params[0], Value::I64(77), "应从上下文注入 tenant_id");
        })
        .await;
        Ok(())
    }

    /// Schema 隔离策略：表名重写为 tenant_{id}_{table}
    #[cfg(feature = "multi-tenant-enhanced")]
    #[tokio::test]
    async fn test_mt_schema_isolation_table_rewrite() -> Result<(), crate::DbError> {
        let ctx = crate::tenant_context::TenantContext::new(
            42,
            crate::tenant_context::IsolationStrategy::SchemaIsolation,
        );
        ctx.scope(async {
            let (sql, _params) =
                QueryBuilder::<TenantModel>::new(get_dialect(DbType::MySQL).unwrap())
                    .table("orders")
                    .build_select_with_params();
            assert!(
                sql.contains("tenant_42_orders"),
                "Schema 隔离应重写表名: {}",
                sql
            );
        })
        .await;
        Ok(())
    }

    /// v9.2.0 安全修复 #4：feature 启用但未设置上下文时 panic（强制要求租户上下文）
    #[cfg(feature = "multi-tenant-enhanced")]
    #[test]
    #[should_panic(expected = "TenantContextRequired")]
    fn test_mt_no_context_no_change() {
        let (_sql, _params) = QueryBuilder::<TenantModel>::new(get_dialect(DbType::MySQL).unwrap())
            .table("orders")
            .build_select_with_params();
    }

    // ---- TypedColumn 类型安全方法测试 ----

    struct TcUsersTable;
    impl crate::typed::TypedTable for TcUsersTable {
        const NAME: &'static str = "users";
    }
    struct TcColId;
    impl crate::typed::TypedColumn for TcColId {
        const NAME: &'static str = "id";
        type Table = TcUsersTable;
        type RustType = i64;
        type SqlType = crate::typed_ast::Untyped;
    }
    struct TcColName;
    impl crate::typed::TypedColumn for TcColName {
        const NAME: &'static str = "name";
        type Table = TcUsersTable;
        type RustType = String;
        type SqlType = crate::typed_ast::Untyped;
    }

    #[test]
    fn test_where_eq_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .where_eq_typed::<TcColId>(Value::I64(42))
            .build_select_with_params();
        assert!(sql.contains("`id` = ?"));
        assert_eq!(params[0], Value::I64(42));
        Ok(())
    }

    #[test]
    fn test_order_by_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, _) = QueryBuilder::<TestModel>::new(dialect)
            .order_by_typed::<TcColName>()
            .build_select_with_params();
        assert!(sql.contains("ORDER BY"));
        assert!(sql.contains("`name`"));
        Ok(())
    }

    #[test]
    fn test_select_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, _) = QueryBuilder::<TestModel>::new(dialect)
            .select_typed::<TcColId>()
            .select_typed::<TcColName>()
            .build_select_with_params();
        assert!(sql.contains("SELECT"));
        // select_columns are joined as-is (not quoted by build_select_with_params)
        assert!(sql.contains("id"));
        assert!(sql.contains("name"));
        Ok(())
    }

    #[test]
    fn test_where_null_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, _) = QueryBuilder::<TestModel>::new(dialect)
            .where_null_typed::<TcColName>()
            .build_select_with_params();
        assert!(sql.contains("`name` IS NULL"));
        Ok(())
    }

    #[test]
    fn test_where_not_null_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, _) = QueryBuilder::<TestModel>::new(dialect)
            .where_not_null_typed::<TcColName>()
            .build_select_with_params();
        assert!(sql.contains("`name` IS NOT NULL"));
        Ok(())
    }

    #[test]
    fn test_group_by_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, _) = QueryBuilder::<TestModel>::new(dialect)
            .group_by_typed::<TcColName>()
            .build_select_with_params();
        assert!(sql.contains("GROUP BY"));
        assert!(sql.contains("`name`"));
        Ok(())
    }

    #[test]
    fn test_where_gt_typed() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .where_gt_typed::<TcColId>(Value::I64(10))
            .build_select_with_params();
        assert!(sql.contains("`id` > ?"));
        assert_eq!(params[0], Value::I64(10));
        Ok(())
    }

    // ---- P2-3：行锁查询测试（TASK-025/026） ----

    #[test]
    fn test_lock_for_update_mysql() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_for_update()?
            .build_select_with_params();
        assert!(sql.contains("SELECT * FROM `users`"));
        assert!(sql.contains("WHERE `id` = ?"));
        assert!(sql.contains("FOR UPDATE"));
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::I64(1));
        Ok(())
    }

    #[test]
    fn test_lock_shared_mysql() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_shared()?
            .build_select_with_params();
        assert!(sql.contains("SELECT * FROM `users`"));
        assert!(sql.contains("WHERE `id` = ?"));
        assert!(sql.contains("LOCK IN SHARE MODE"));
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::I64(1));
        Ok(())
    }

    #[test]
    fn test_lock_for_update_postgresql() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::PostgreSQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_for_update()?
            .build_select_with_params();
        assert!(sql.contains("SELECT * FROM \"users\""));
        assert!(sql.contains("WHERE \"id\" = ?"));
        assert!(sql.contains("FOR UPDATE"));
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::I64(1));
        Ok(())
    }

    #[test]
    fn test_lock_shared_postgresql() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::PostgreSQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_shared()?
            .build_select_with_params();
        assert!(sql.contains("SELECT * FROM \"users\""));
        assert!(sql.contains("WHERE \"id\" = ?"));
        assert!(sql.contains("FOR SHARE"));
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::I64(1));
        Ok(())
    }

    #[test]
    fn test_lock_for_update_sqlite_should_fail() {
        let dialect = get_dialect(DbType::Sqlite).unwrap();
        let result = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_for_update();
        assert!(result.is_err(), "SQLite 不应支持 FOR UPDATE 锁");
        let err = result.err().unwrap();
        assert!(
            format!("{:?}", err).contains("FOR UPDATE lock is not supported"),
            "错误信息应说明不支持行锁"
        );
    }

    #[test]
    fn test_lock_shared_sqlite_should_fail() {
        let dialect = get_dialect(DbType::Sqlite).unwrap();
        let result = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_shared();
        assert!(result.is_err(), "SQLite 不应支持共享锁");
        let err = result.err().unwrap();
        assert!(
            format!("{:?}", err).contains("Shared lock is not supported"),
            "错误信息应说明不支持共享锁"
        );
    }

    #[test]
    fn test_lock_with_limit_and_offset() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("status", Value::String("active".into()))
            .limit(10)
            .offset(20)
            .lock_for_update()?
            .build_select_with_params();
        assert!(sql.contains("WHERE `status` = ?"));
        assert!(sql.contains("LIMIT 10"));
        assert!(sql.contains("OFFSET 20"));
        assert!(sql.contains("FOR UPDATE"));
        assert_eq!(params.len(), 1);
        Ok(())
    }

    // ---- P2-4：INSERT OR IGNORE 测试（TASK-027/028） ----

    #[test]
    fn test_insert_or_ignore_mysql() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("Alice".into()));
        data.insert("age".to_string(), Value::I64(30));

        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .insert_or_ignore()
            .build_insert_with_params(&data);
        assert!(sql.contains("INSERT IGNORE INTO `users`"));
        // HashMap 迭代顺序不确定，检查列名都存在即可
        assert!(sql.contains("`name`"), "SQL 应包含 name 列: {}", sql);
        assert!(sql.contains("`age`"), "SQL 应包含 age 列: {}", sql);
        assert!(sql.contains("VALUES (?, ?)"));
        assert_eq!(params.len(), 2);
        Ok(())
    }

    #[test]
    fn test_insert_or_ignore_postgresql() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::PostgreSQL)?;
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("Bob".into()));

        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .insert_or_ignore()
            .build_insert_with_params(&data);
        assert!(sql.starts_with("INSERT INTO \"users\""));
        assert!(
            sql.ends_with("ON CONFLICT DO NOTHING"),
            "PostgreSQL 必须使用 ON CONFLICT DO NOTHING 实现忽略语义: {}",
            sql
        );
        assert!(
            !sql.contains("OR IGNORE"),
            "PG 不支持 INSERT OR IGNORE: {}",
            sql
        );
        assert!(sql.contains("(\"name\")"));
        assert!(sql.contains("VALUES (?)"));
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::String("Bob".into()));
        Ok(())
    }

    #[test]
    fn test_insert_or_ignore_sqlite() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::Sqlite)?;
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("Charlie".into()));

        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .insert_or_ignore()
            .build_insert_with_params(&data);
        assert!(sql.contains("INSERT OR IGNORE INTO \"users\""));
        assert!(sql.contains("(\"name\")"));
        assert!(sql.contains("VALUES (?)"));
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::String("Charlie".into()));
        Ok(())
    }

    #[test]
    fn test_insert_normal_without_ignore() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("Dave".into()));

        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .build_insert_with_params(&data);
        assert!(sql.contains("INSERT INTO `users`"));
        assert!(!sql.contains("IGNORE"), "普通插入不应包含 IGNORE");
        assert_eq!(params.len(), 1);
        assert_eq!(params[0], Value::String("Dave".into()));
        Ok(())
    }

    #[test]
    fn test_insert_or_ignore_empty_data() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let data = std::collections::HashMap::new();

        let (sql, params) = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .insert_or_ignore()
            .build_insert_with_params(&data);
        assert!(sql.is_empty(), "空数据应返回空 SQL");
        assert!(params.is_empty());
        Ok(())
    }

    // ---- P2-3：方言支持性测试（TASK-029） ----

    #[test]
    fn test_dialect_supports_lock_for_update() -> Result<(), crate::DbError> {
        let mysql = get_dialect(DbType::MySQL)?;
        let pg = get_dialect(DbType::PostgreSQL)?;
        let sqlite = get_dialect(DbType::Sqlite)?;
        let clickhouse = get_dialect(DbType::ClickHouse)?;
        let duckdb = get_dialect(DbType::DuckDB)?;

        assert!(mysql.supports_lock_for_update(), "MySQL 应支持 FOR UPDATE");
        assert!(
            pg.supports_lock_for_update(),
            "PostgreSQL 应支持 FOR UPDATE"
        );
        assert!(
            !sqlite.supports_lock_for_update(),
            "SQLite 不应支持 FOR UPDATE"
        );
        assert!(
            !clickhouse.supports_lock_for_update(),
            "ClickHouse 是列式 OLAP，不应支持 FOR UPDATE"
        );
        assert!(
            !duckdb.supports_lock_for_update(),
            "DuckDB 不应支持 FOR UPDATE"
        );
        Ok(())
    }

    #[test]
    fn test_dialect_supports_lock_shared() -> Result<(), crate::DbError> {
        let mysql = get_dialect(DbType::MySQL)?;
        let pg = get_dialect(DbType::PostgreSQL)?;
        let sqlite = get_dialect(DbType::Sqlite)?;
        let clickhouse = get_dialect(DbType::ClickHouse)?;
        let duckdb = get_dialect(DbType::DuckDB)?;

        assert!(mysql.supports_lock_shared(), "MySQL 应支持共享锁");
        assert!(pg.supports_lock_shared(), "PostgreSQL 应支持共享锁");
        assert!(!sqlite.supports_lock_shared(), "SQLite 不应支持共享锁");
        assert!(
            !clickhouse.supports_lock_shared(),
            "ClickHouse 是列式 OLAP，不应支持共享锁"
        );
        assert!(!duckdb.supports_lock_shared(), "DuckDB 不应支持共享锁");
        assert!(
            !get_dialect(DbType::Oracle)?.supports_lock_shared(),
            "Oracle 无行级共享锁语法"
        );
        assert!(
            !get_dialect(DbType::SqlServer)?.supports_lock_for_update(),
            "SQL Server 行锁使用表提示，不支持尾随 FOR UPDATE"
        );
        Ok(())
    }

    // ---- R4：QueryBuilder 分页/锁子句方言化 ----

    #[test]
    fn test_r4_query_builder_oracle_pagination_uses_offset_fetch() -> Result<(), crate::DbError> {
        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::Oracle)?)
            .table("users")
            .limit(10)
            .offset(20);
        let (sql, _) = qb.build_select_with_params();
        assert!(
            sql.contains("OFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY"),
            "Oracle 分页必须使用 OFFSET…FETCH: {}",
            sql
        );
        assert!(!sql.contains("LIMIT"), "Oracle 不应出现 LIMIT: {}", sql);
        Ok(())
    }

    #[test]
    fn test_r4_query_builder_mssql_pagination_requires_order_by() -> Result<(), crate::DbError> {
        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::SqlServer)?)
            .table("users")
            .limit(10)
            .offset(20);
        let (sql, _) = qb.build_select_with_params();
        assert!(
            sql.contains("ORDER BY (SELECT NULL) OFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY"),
            "SQL Server 分页必须带 ORDER BY + OFFSET/FETCH: {}",
            sql
        );

        // 已有显式排序时不注入占位排序
        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::SqlServer)?)
            .table("users")
            .order_by("id")
            .limit(10);
        let (sql, _) = qb.build_select_with_params();
        assert!(sql.contains("ORDER BY [id] ASC OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY"));
        assert_eq!(sql.matches("ORDER BY").count(), 1);
        Ok(())
    }

    #[test]
    fn test_r4_lock_clause_emitted_only_when_supported() -> Result<(), crate::DbError> {
        // Oracle：FOR UPDATE 支持
        let qb = QueryBuilder::<TestModel>::new(get_dialect(DbType::Oracle)?)
            .table("users")
            .lock_for_update()?;
        let (sql, _) = qb.build_select_with_params();
        assert!(
            sql.ends_with("FOR UPDATE"),
            "Oracle 应输出 FOR UPDATE: {}",
            sql
        );

        // Oracle：共享锁不支持 → 构建阶段必须报错
        let err = QueryBuilder::<TestModel>::new(get_dialect(DbType::Oracle)?)
            .table("users")
            .lock_shared();
        assert!(err.is_err(), "Oracle 共享锁应在构建阶段被拒绝");

        // SQLite：不支持 FOR UPDATE → 构建阶段报错
        assert!(QueryBuilder::<TestModel>::new(get_dialect(DbType::Sqlite)?)
            .table("users")
            .lock_for_update()
            .is_err());
        Ok(())
    }

    #[test]
    fn test_get_lock_type_and_is_insert_or_ignore() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;

        // 默认值
        let builder = QueryBuilder::<TestModel>::new(dialect);
        assert!(builder.get_lock_type().is_none(), "默认无锁");
        assert!(!builder.is_insert_or_ignore(), "默认不忽略插入");

        // 设置锁后
        let builder = QueryBuilder::<TestModel>::new(get_dialect(DbType::MySQL)?)
            .table("users")
            .lock_for_update()?;
        assert_eq!(builder.get_lock_type(), Some(LockType::ForUpdate));

        // 设置忽略插入后
        let builder = QueryBuilder::<TestModel>::new(get_dialect(DbType::MySQL)?)
            .table("users")
            .insert_or_ignore();
        assert!(builder.is_insert_or_ignore());

        Ok(())
    }

    struct TestModelWithColumns;
    impl Model for TestModelWithColumns {
        type PrimaryKey = i64;
        fn table_name() -> &'static str {
            "test_with_cols"
        }
        fn pk(&self) -> Self::PrimaryKey {
            0
        }
        fn set_pk(&mut self, _pk: Self::PrimaryKey) {}
    }
    impl crate::model::ModelExt for TestModelWithColumns {
        fn columns() -> Vec<&'static str> {
            vec!["id", "name", "email", "avatar", "blob_data"]
        }
        fn fillable() -> Vec<&'static str> {
            vec!["name", "email", "avatar", "blob_data"]
        }
        fn guarded() -> Vec<&'static str> {
            vec!["id"]
        }
        fn hidden() -> Vec<&'static str> {
            vec!["blob_data"]
        }
        fn relations() -> std::collections::HashMap<&'static str, crate::model::Relation> {
            std::collections::HashMap::new()
        }
        fn fill(&mut self, _data: std::collections::HashMap<String, crate::value::Value>) {}
        fn to_json(&self) -> serde_json::Value {
            serde_json::Value::Null
        }
    }

    #[test]
    fn test_select_exclude_basic() -> Result<(), crate::DbError> {
        let dialect = get_dialect(DbType::MySQL)?;
        let builder = QueryBuilder::<TestModelWithColumns>::new(dialect)
            .table("users")
            .select_exclude(&["avatar", "blob_data"])?;
        let sql = builder.sql();
        assert!(sql.contains("id"));
        assert!(sql.contains("name"));
        assert!(sql.contains("email"));
        assert!(!sql.contains("avatar"));
        assert!(!sql.contains("blob_data"));
        Ok(())
    }

    #[test]
    fn test_select_exclude_nonexistent_field() {
        let dialect = get_dialect(DbType::MySQL).unwrap();
        let result = QueryBuilder::<TestModelWithColumns>::new(dialect)
            .table("users")
            .select_exclude(&["nonexistent"]);
        assert!(result.is_err());
    }

    #[test]
    fn test_select_exclude_all_fields() {
        let dialect = get_dialect(DbType::MySQL).unwrap();
        let result = QueryBuilder::<TestModelWithColumns>::new(dialect)
            .table("users")
            .select_exclude(&["id", "name", "email", "avatar", "blob_data"]);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(matches!(err, crate::DbError::InvalidInput(_)));
    }

    // ===== cache_ttl → L2Cache 集成测试（v4.7.0 幻影交付修复）=====

    #[tokio::test]
    async fn test_execute_with_cache_ttl_hit() {
        use crate::l2_cache::L2Cache;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let dialect = get_dialect(DbType::MySQL).unwrap();
        let cache = L2Cache::new();
        let qb = QueryBuilder::<TestModel>::new(dialect)
            .table("users")
            .where_eq("status", Value::I64(1))
            .cache_ttl(Duration::from_secs(300));

        let call_count = Arc::new(AtomicU64::new(0));
        let cc1 = Arc::clone(&call_count);
        let rows1 = qb
            .execute_with_cache(&cache, "users", || async move {
                cc1.fetch_add(1, Ordering::SeqCst);
                let mut row = std::collections::HashMap::new();
                row.insert("id".to_string(), Value::I64(1));
                Ok(vec![row])
            })
            .await
            .unwrap();
        assert_eq!(rows1.len(), 1);
        assert_eq!(call_count.load(Ordering::SeqCst), 1);

        let cc2 = Arc::clone(&call_count);
        let rows2 = qb
            .execute_with_cache(&cache, "users", || async move {
                cc2.fetch_add(1, Ordering::SeqCst);
                let mut row = std::collections::HashMap::new();
                row.insert("id".to_string(), Value::I64(2));
                Ok(vec![row])
            })
            .await
            .unwrap();
        assert_eq!(rows2.len(), 1);
        assert_eq!(rows2[0].get("id"), Some(&Value::I64(1)));
        assert_eq!(
            call_count.load(Ordering::SeqCst),
            1,
            "second call should hit cache, not loader"
        );
    }

    #[tokio::test]
    async fn test_execute_with_cache_no_ttl_bypasses_cache() {
        use crate::l2_cache::L2Cache;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;

        let dialect = get_dialect(DbType::MySQL).unwrap();
        let cache = L2Cache::new();
        let qb = QueryBuilder::<TestModel>::new(dialect).table("users");

        let call_count = Arc::new(AtomicU64::new(0));
        let cc1 = Arc::clone(&call_count);
        let rows1 = qb
            .execute_with_cache(&cache, "users", || async move {
                cc1.fetch_add(1, Ordering::SeqCst);
                Ok(vec![])
            })
            .await
            .unwrap();
        assert!(rows1.is_empty());

        let cc2 = Arc::clone(&call_count);
        let rows2 = qb
            .execute_with_cache(&cache, "users", || async move {
                cc2.fetch_add(1, Ordering::SeqCst);
                Ok(vec![])
            })
            .await
            .unwrap();
        assert!(rows2.is_empty());
        assert_eq!(
            call_count.load(Ordering::SeqCst),
            2,
            "without ttl, loader should be called each time"
        );
    }

    #[test]
    fn test_push_usize_to_string() {
        let cases = [
            0usize,
            1,
            9,
            10,
            99,
            100,
            999,
            1000,
            9999,
            10000,
            99999999,
            usize::MAX,
        ];
        for n in cases {
            let mut buf = String::new();
            push_usize_to_string(n, &mut buf);
            assert_eq!(buf, n.to_string(), "failed for n={}", n);
        }
    }

    struct MockConnection {
        data: Vec<std::collections::HashMap<String, Value>>,
        query_call_count: std::sync::atomic::AtomicUsize,
    }

    impl MockConnection {
        fn new(data: Vec<std::collections::HashMap<String, Value>>) -> Self {
            Self {
                data,
                query_call_count: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn call_count(&self) -> usize {
            self.query_call_count
                .load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl crate::pool::Connection for MockConnection {
        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<u64, crate::DbError>> + Send + 'a>,
        > {
            let _ = sql;
            Box::pin(async move { Ok(0) })
        }
        fn query<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<crate::pool::QueryRows, crate::DbError>>
                    + Send
                    + 'a,
            >,
        > {
            let _ = sql;
            Box::pin(async move { Ok(Vec::new()) })
        }
        fn begin_transaction<'a>(
            &'a mut self,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<(), crate::DbError>> + Send + 'a>,
        > {
            Box::pin(async move { Ok(()) })
        }
        fn commit<'a>(
            &'a mut self,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<(), crate::DbError>> + Send + 'a>,
        > {
            Box::pin(async move { Ok(()) })
        }
        fn rollback<'a>(
            &'a mut self,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<(), crate::DbError>> + Send + 'a>,
        > {
            Box::pin(async move { Ok(()) })
        }
        fn is_connected(&self) -> bool {
            true
        }
        fn ping<'a>(
            &'a mut self,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
            Box::pin(async move { true })
        }
        fn close<'a>(
            &'a mut self,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<(), crate::DbError>> + Send + 'a>,
        > {
            Box::pin(async move { Ok(()) })
        }
        fn query_with_params<'a>(
            &'a mut self,
            sql: &'a str,
            params: &'a [Value],
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<crate::pool::QueryRows, crate::DbError>>
                    + Send
                    + 'a,
            >,
        > {
            self.query_call_count
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = sql;
            let id_set: std::collections::HashSet<i64> =
                params.iter().filter_map(|v| v.as_i64()).collect();
            let rows: Vec<std::collections::HashMap<String, Value>> = self
                .data
                .iter()
                .filter(|row| {
                    row.get("id")
                        .and_then(|v| v.as_i64())
                        .is_some_and(|id| id_set.contains(&id))
                })
                .cloned()
                .collect();
            Box::pin(async move { Ok(rows) })
        }
    }

    fn make_test_rows(n: usize) -> Vec<std::collections::HashMap<String, Value>> {
        (1..=n)
            .map(|i| {
                let mut row = std::collections::HashMap::new();
                row.insert("id".to_string(), Value::I64(i as i64));
                row.insert("name".to_string(), Value::String(format!("user{}", i)));
                row
            })
            .collect()
    }

    #[tokio::test]
    async fn test_find_by_ids_empty() {
        let mut conn = MockConnection::new(make_test_rows(10));
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect));
        let rows = qb.find_by_ids(&mut conn, &[]).await.unwrap();
        assert!(rows.is_empty());
    }

    #[tokio::test]
    async fn test_find_by_ids_dedup() {
        let mut conn = MockConnection::new(make_test_rows(10));
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect));
        let rows = qb.find_by_ids(&mut conn, &[1, 1, 2, 2, 3]).await.unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(conn.call_count(), 1);
    }

    #[tokio::test]
    async fn test_find_by_ids_chunk_999() {
        let mut conn = MockConnection::new(make_test_rows(999));
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect));
        let ids: Vec<i64> = (1..=999).collect();
        let rows = qb.find_by_ids(&mut conn, &ids).await.unwrap();
        assert_eq!(rows.len(), 999);
        assert_eq!(conn.call_count(), 1);
    }

    #[tokio::test]
    async fn test_find_by_ids_chunk_1000() {
        let mut conn = MockConnection::new(make_test_rows(1000));
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect));
        let ids: Vec<i64> = (1..=1000).collect();
        let rows = qb.find_by_ids(&mut conn, &ids).await.unwrap();
        assert_eq!(rows.len(), 1000);
        assert_eq!(conn.call_count(), 2);
    }

    #[tokio::test]
    async fn test_find_by_ids_chunk_2000() {
        let mut conn = MockConnection::new(make_test_rows(2000));
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect));
        let ids: Vec<i64> = (1..=2000).collect();
        let rows = qb.find_by_ids(&mut conn, &ids).await.unwrap();
        assert_eq!(rows.len(), 2000);
        assert_eq!(conn.call_count(), 3);
    }

    // ===== v9.4.0 T1: query.rs 补测（81.3% → ≥ 95%）=====

    #[test]
    fn test_v940_t1_1_nested_and_or_parentheses() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("a", Value::I64(1))
            .where_eq("b", Value::I64(2))
            .or_where_eq("c", Value::I64(3))
            .where_eq("d", Value::I64(4));
        let (sql, params) = qb.build_select();
        assert!(sql.contains("WHERE"), "sql: {}", sql);
        assert!(params.len() >= 4, "params: {:?}", params);
    }

    #[test]
    fn test_v940_t1_1b_complex_or_chain() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .where_eq("a", Value::I64(1))
            .or_where_eq("b", Value::I64(2))
            .or_where_eq("c", Value::I64(3));
        let (sql, params) = qb.build_select();
        assert!(sql.contains("OR"), "sql: {}", sql);
        assert_eq!(params.len(), 3);
    }

    #[test]
    fn test_v940_t1_2_where_in_param_binding() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .where_in("id", vec![Value::I64(1), Value::I64(2), Value::I64(3)]);
        let (sql, params) = qb.build_select();
        assert!(sql.contains("IN"), "sql: {}", sql);
        assert_eq!(params.len(), 3, "params: {:?}", params);
    }

    #[test]
    fn test_v940_t1_2b_where_not_in_param_binding() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .where_not_in("id", vec![Value::I64(1), Value::I64(2)]);
        let (sql, params) = qb.build_select();
        assert!(sql.contains("NOT IN"), "sql: {}", sql);
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn test_v940_t1_2c_where_between_param_binding() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .where_between("age", Value::I64(18), Value::I64(65));
        let (sql, params) = qb.build_select();
        assert!(sql.contains("BETWEEN"), "sql: {}", sql);
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn test_v940_t1_3_join_inner() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .join_inner("users", "user_id", "id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("INNER JOIN"), "sql: {}", sql);
        assert!(sql.contains("users"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_3b_join_left() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .join_left("users", "user_id", "id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("LEFT JOIN"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_3c_join_right() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .join_right("users", "user_id", "id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("RIGHT JOIN"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_4_group_by_having() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .group_by("user_id")
            .having(AggExpr::CountStar, HavingOp::Gt, Value::I64(5))
            .unwrap();
        let (sql, params) = qb.build_select();
        assert!(sql.contains("GROUP BY"), "sql: {}", sql);
        assert!(sql.contains("HAVING"), "sql: {}", sql);
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn test_v940_t1_4b_group_by_multiple() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .group_by("user_id")
            .group_by("status");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("GROUP BY"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_5_select_star_default() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("SELECT"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_5b_select_explicit_columns() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .select(vec!["id", "name", "email"])
            .unwrap();
        let (sql, _) = qb.build_select();
        assert!(sql.contains("id"), "sql: {}", sql);
        assert!(sql.contains("name"), "sql: {}", sql);
        assert!(sql.contains("email"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_6_invalid_column_semicolon_rejected() {
        let result = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .select(vec!["id; DROP TABLE users"]);
        assert!(result.is_err(), "含分号列名应被拒绝");
    }

    #[test]
    fn test_v940_t1_6b_invalid_column_quote_rejected() {
        let result = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .select(vec!["name' OR '1'='1"]);
        assert!(result.is_err(), "含单引号列名应被拒绝");
    }

    #[test]
    fn test_v940_t1_7_empty_where_query() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let (sql, params) = qb.build_select();
        assert!(!sql.contains("WHERE"), "无 WHERE 条件: sql: {}", sql);
        assert_eq!(params.len(), 0);
    }

    #[test]
    fn test_v940_t1_8_all_where_operators() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .where_eq("a", Value::I64(1))
            .where_ne("b", Value::I64(2))
            .where_gt("c", Value::I64(3))
            .where_ge("d", Value::I64(4))
            .where_lt("e", Value::I64(5))
            .where_le("f", Value::I64(6))
            .where_like("g", Value::String("%pattern%".to_string()));
        let (sql, params) = qb.build_select();
        assert!(sql.contains("WHERE"), "sql: {}", sql);
        assert_eq!(params.len(), 7, "params: {:?}", params);
    }

    #[test]
    fn test_v940_t1_8b_or_where_operators() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .where_eq("a", Value::I64(1))
            .or_where_ne("b", Value::I64(2))
            .or_where_gt("c", Value::I64(3))
            .or_where_ge("d", Value::I64(4))
            .or_where_lt("e", Value::I64(5))
            .or_where_le("f", Value::I64(6))
            .or_where_like("g", Value::String("%x%".to_string()));
        let (sql, params) = qb.build_select();
        assert!(sql.contains("OR"), "sql: {}", sql);
        assert_eq!(params.len(), 7);
    }

    #[test]
    fn test_v940_t1_8c_order_by_limit_offset() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .order_by("name")
            .limit(10)
            .offset(20);
        let (sql, _) = qb.build_select();
        assert!(sql.contains("ORDER BY"), "sql: {}", sql);
        assert!(sql.contains("LIMIT"), "sql: {}", sql);
        assert!(sql.contains("OFFSET"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8d_order_desc() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .order_desc("created_at");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("ORDER BY"), "sql: {}", sql);
        assert!(sql.contains("DESC"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8e_build_insert() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("Alice".to_string()));
        data.insert("email".to_string(), Value::String("a@b.c".to_string()));
        let (sql, params) = qb.build_insert(&data);
        assert!(sql.contains("INSERT"), "sql: {}", sql);
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn test_v940_t1_8f_build_update() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("Bob".to_string()));
        let (sql, params) = qb.build_update(&data);
        assert!(sql.contains("UPDATE"), "sql: {}", sql);
        assert!(sql.contains("WHERE"), "sql: {}", sql);
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn test_v940_t1_8g_build_delete() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let (sql, params) = qb.build_delete();
        assert!(sql.contains("DELETE"), "sql: {}", sql);
        assert!(sql.contains("WHERE"), "sql: {}", sql);
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn test_v940_t1_8h_sqlite_dialect() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let (sql, _) = qb.build_select();
        assert!(sql.contains("SELECT"), "sql: {}", sql);
        assert!(
            sql.contains("\"users\"") || sql.contains("users"),
            "sql: {}",
            sql
        );
    }

    #[test]
    fn test_v940_t1_8i_postgresql_dialect() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::PostgreSqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let (sql, _) = qb.build_select();
        assert!(sql.contains("SELECT"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8j_tenant_id() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .with_tenant_id(100)
            .where_eq("id", Value::I64(1));
        let (sql, _params) = qb.build_select();
        assert!(sql.contains("WHERE"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8k_without_tenant() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .with_tenant_id(100)
            .without_tenant()
            .where_eq("id", Value::I64(1));
        let (sql, params) = qb.build_select();
        assert!(sql.contains("WHERE"), "sql: {}", sql);
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn test_v940_t1_8l_cache_ttl() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .cache_ttl(std::time::Duration::from_secs(300));
        assert_eq!(
            qb.get_cache_ttl(),
            Some(std::time::Duration::from_secs(300))
        );
    }

    #[test]
    fn test_v940_t1_8m_without_soft_delete() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .without_soft_delete();
        assert!(qb.is_soft_delete_disabled());
    }

    #[test]
    fn test_v940_t1_8n_clone_for_count() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::I64(1));
        let count_qb = qb.clone_for_count();
        let (sql, _) = count_qb.build_select();
        assert!(sql.contains("SELECT"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8o_insert_or_ignore() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .insert_or_ignore();
        assert!(qb.is_insert_or_ignore());
    }

    #[test]
    fn test_v940_t1_8p_lock_for_update_mysql() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_for_update()
            .unwrap();
        let (sql, _) = qb.build_select();
        assert!(sql.contains("FOR UPDATE"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8q_lock_shared_postgresql() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::PostgreSqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1))
            .lock_shared()
            .unwrap();
        let (sql, _) = qb.build_select();
        assert!(sql.contains("FOR SHARE"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8r_select_expr() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .select_expr(vec!["COUNT(*) AS cnt"]);
        let (sql, _) = qb.build_select();
        assert!(sql.contains("COUNT"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8s_where_null() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("deleted_at", Value::Null);
        let (sql, params) = qb.build_select();
        assert!(sql.contains("WHERE"), "sql: {}", sql);
        assert!(
            sql.contains("IS NULL") || !params.is_empty(),
            "sql: {}",
            sql
        );
    }

    #[test]
    fn test_v940_t1_8t_multiple_joins() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .join_inner("users", "user_id", "id")
            .join_left("products", "product_id", "id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("INNER JOIN"), "sql: {}", sql);
        assert!(sql.contains("LEFT JOIN"), "sql: {}", sql);
    }

    #[test]
    fn test_v940_t1_8u_build_force_delete() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let sql = qb.build_force_delete();
        assert!(sql.contains("DELETE"), "sql: {}", sql);
    }

    #[test]
    fn t26q_batch_insert_with_params_mysql() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let mut row1 = std::collections::HashMap::new();
        row1.insert("name".to_string(), Value::String("a".to_string()));
        row1.insert("age".to_string(), Value::I64(1));
        let mut row2 = std::collections::HashMap::new();
        row2.insert("name".to_string(), Value::String("b".to_string()));
        row2.insert("age".to_string(), Value::I64(2));
        let (sql, params) = qb.build_batch_insert_with_params(&[row1, row2]);
        assert!(sql.contains("INSERT INTO"));
        assert!(sql.contains("?"));
        assert_eq!(params.len(), 4);
    }

    #[test]
    fn t26q_batch_insert_with_params_pg() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::PostgreSqlDialect))
            .table("users");
        let mut row1 = std::collections::HashMap::new();
        row1.insert("name".to_string(), Value::String("a".to_string()));
        let (sql, params) = qb.build_batch_insert_with_params(&[row1]);
        assert!(sql.contains("INSERT INTO"));
        assert!(sql.contains("$1"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_batch_insert_with_params_empty() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let (sql, params) = qb.build_batch_insert_with_params(&[]);
        assert!(sql.is_empty());
        assert!(params.is_empty());
    }

    /// OR10（Oracle 边界补齐）：递归 CTE 关键字方言感知——Oracle 无 RECURSIVE
    /// 关键字（递归子查询因子化），生成 `WITH "org_tree" AS (...)`；
    /// MySQL 维持 `WITH RECURSIVE`（上方 t_my10_recursive_cte_prefix）。
    #[test]
    fn t_or10_recursive_cte_keyword_dialect_aware() {
        // Oracle：不带 RECURSIVE（真库 ORA-02000 拒绝带关键字的形态）
        let oracle_qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::OracleDialect))
            .table("org_tree")
            .with_recursive_cte(
                "org_tree",
                "SELECT id FROM org WHERE parent_id IS NULL",
                vec![],
            )
            .unwrap()
            .select(vec!["id"])
            .unwrap();
        let (oracle_sql, _) = oracle_qb.build_select_with_params();
        assert!(
            oracle_sql.starts_with("WITH \"org_tree\" AS ("),
            "Oracle 递归 CTE 不应生成 RECURSIVE 关键字: {oracle_sql}"
        );
        assert!(
            !oracle_sql.contains("RECURSIVE"),
            "Oracle 生成面应无 RECURSIVE 字样: {oracle_sql}"
        );

        // 关键字覆写面：trait 默认 "RECURSIVE "，Oracle 空串
        assert_eq!(
            crate::dialect::MySqlDialect.recursive_cte_keyword(),
            "RECURSIVE "
        );
        assert_eq!(crate::dialect::OracleDialect.recursive_cte_keyword(), "");
    }

    #[test]
    fn t26q_batch_upsert_with_params_mysql() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let mut row1 = std::collections::HashMap::new();
        row1.insert("id".to_string(), Value::I64(1));
        row1.insert("name".to_string(), Value::String("a".to_string()));
        let result = qb.build_batch_upsert_with_params(&[row1], &["id"], &["name"]);
        assert!(result.is_ok());
        let (sql, params) = result.unwrap();
        assert!(sql.contains("INSERT"));
        assert!(sql.contains("ON DUPLICATE KEY UPDATE"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_batch_upsert_with_params_empty() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let result = qb.build_batch_upsert_with_params(&[], &["id"], &["name"]);
        assert!(result.is_err());
    }

    #[test]
    fn t26q_batch_upsert_with_params_sqlite() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::SqliteDialect)).table("users");
        let mut row1 = std::collections::HashMap::new();
        row1.insert("id".to_string(), Value::I64(1));
        row1.insert("name".to_string(), Value::String("a".to_string()));
        let result = qb.build_batch_upsert_with_params(&[row1], &["id"], &["name"]);
        assert!(result.is_ok());
        let (sql, _) = result.unwrap();
        assert!(sql.contains("INSERT"));
        assert!(sql.contains("ON CONFLICT"));
    }

    /// MY10（B4）：CTE 前缀渲染 + 参数顺序（CTE 参数先于主查询参数）
    #[test]
    fn t_my10_cte_param_ordering() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("active")
            .with_cte(
                "active",
                "SELECT `id` FROM `org` WHERE `parent_id` = ?",
                vec![Value::I64(1)],
            )
            .unwrap()
            .select(vec!["id"])
            .unwrap()
            .where_gt("id", Value::I64(2));
        let (sql, params) = qb.build_select_with_params();
        assert!(
            sql.starts_with(
                "WITH `active` AS (SELECT `id` FROM `org` WHERE `parent_id` = ?) SELECT"
            ),
            "CTE 前缀渲染: {sql}"
        );
        // 参数顺序：CTE 参数(1) 在前，主查询参数(2) 在后
        assert_eq!(params, vec![Value::I64(1), Value::I64(2)]);
    }

    /// MY10（B4）：递归 CTE——任一递归时整条子句带 RECURSIVE（MySQL 语法）
    #[test]
    fn t_my10_recursive_cte_prefix() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("org_tree")
            .with_recursive_cte(
                "org_tree",
                "SELECT `id`, 1 AS depth FROM `org` WHERE `parent_id` IS NULL",
                vec![],
            )
            .unwrap()
            .with_cte("aux", "SELECT 1", vec![])
            .unwrap()
            .select(vec!["id"])
            .unwrap();
        let (sql, params) = qb.build_select_with_params();
        assert!(
            sql.starts_with("WITH RECURSIVE `org_tree` AS (SELECT `id`, 1 AS depth FROM `org` WHERE `parent_id` IS NULL), `aux` AS (SELECT 1) SELECT"),
            "混合 CTE 统一 RECURSIVE 前缀: {sql}"
        );
        assert!(params.is_empty());
    }

    /// MY10（B4）：sql() 内联路径——CTE 参数内联渲染
    #[test]
    fn t_my10_cte_inline_sql_path() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("active")
            .with_cte(
                "active",
                "SELECT `id` FROM `org` WHERE `parent_id` = ?",
                vec![Value::I64(1)],
            )
            .unwrap()
            .select(vec!["id"])
            .unwrap();
        let sql = qb.sql();
        assert!(
            sql.contains("WITH `active` AS (SELECT `id` FROM `org` WHERE `parent_id` = 1) SELECT"),
            "内联路径 CTE 参数内联: {sql}"
        );
        assert!(!sql.contains('?'), "内联路径不应残留占位符: {sql}");
    }

    /// MY10（B4）：CTE 名称非法 → fail-closed
    #[test]
    fn t_my10_cte_name_validation() {
        let result = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("t")
            .with_cte("bad name; DROP TABLE x", "SELECT 1", vec![]);
        assert!(result.is_err(), "CTE 名称含元字符必须被拒绝");
    }

    #[test]
    fn t26q_keyset_after_basic() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .keyset_after("id", Value::I64(100), 20);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("id > ?") || sql.contains("`id` > ?"));
        assert!(sql.to_uppercase().contains("ORDER BY"));
        assert!(sql.contains("LIMIT 20"));
        assert_eq!(params, vec![Value::I64(100)]);
    }

    #[test]
    fn t26q_keyset_before_basic() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .keyset_before("id", Value::I64(50), 10);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("id < ?") || sql.contains("`id` < ?"));
        assert!(sql.to_uppercase().contains("DESC"));
        assert!(sql.contains("LIMIT 10"));
        assert_eq!(params, vec![Value::I64(50)]);
    }

    #[test]
    fn t26q_keyset_after_with_existing_order() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .order_desc("id")
            .keyset_after("id", Value::I64(100), 20);
        let (sql, _) = qb.build_select_with_params();
        assert!(sql.to_uppercase().contains("ASC"));
    }

    #[test]
    fn t26q_select_only_and_column() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .select_only()
            .column("name")
            .expect("valid column");
        let sql = qb.build_select();
        assert!(sql.0.contains("`name`"));
    }

    #[test]
    fn t26q_columns_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .select_only()
            .columns(vec!["name", "email"])
            .expect("valid columns");
        let sql = qb.build_select();
        assert!(sql.0.contains("`name`"));
        assert!(sql.0.contains("`email`"));
    }

    #[test]
    fn t26q_where_not_between() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_not_between("age", Value::I64(18), Value::I64(30));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("NOT BETWEEN"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_where_not_in() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_not_in("id", vec![Value::I64(1), Value::I64(2), Value::I64(3)]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("NOT IN"));
        assert_eq!(params.len(), 3);
    }

    #[test]
    fn t26q_or_where_like() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".to_string()))
            .or_where_like("name", Value::String("%admin%".to_string()));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("OR"));
        assert!(sql.contains("LIKE"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_or_where_ne_gt_lt_le() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1))
            .or_where_ne("status", Value::String("banned".to_string()))
            .or_where_gt("age", Value::I64(18))
            .or_where_lt("age", Value::I64(65))
            .or_where_le("score", Value::I64(100));
        let (sql, _) = qb.build_select_with_params();
        assert!(sql.contains("OR"));
    }

    #[test]
    fn t26q_join_right_basic() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_right("profiles", "users.id", "profiles.user_id");
        let sql = qb.build_select();
        assert!(sql.0.to_uppercase().contains("RIGHT JOIN"));
    }

    #[test]
    fn t26q_insert_or_ignore_flag() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .insert_or_ignore();
        assert!(qb.is_insert_or_ignore());
    }

    #[test]
    fn t26q_lock_type_check() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .lock_for_update()
            .unwrap();
        assert!(qb.get_lock_type().is_some());
    }

    #[test]
    fn t26q_cache_ttl_get() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .cache_ttl(std::time::Duration::from_secs(60));
        assert_eq!(qb.get_cache_ttl(), Some(std::time::Duration::from_secs(60)));
    }

    #[test]
    fn t26q_is_soft_delete_disabled() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .without_soft_delete();
        assert!(qb.is_soft_delete_disabled());
    }

    #[test]
    fn t26q_is_tenant_disabled() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .without_tenant();
        assert!(qb.is_tenant_disabled());
    }

    #[test]
    fn t26q_build_count_with_table() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".to_string()));
        let sql = qb.build_count();
        assert!(sql.to_uppercase().contains("COUNT"));
        assert!(sql.contains("users"));
    }

    #[test]
    fn t26q_build_exists_with_table() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let sql = qb.build_exists();
        assert!(sql.to_uppercase().contains("EXISTS"));
    }

    #[test]
    fn t26q_build_max_min_sum_avg() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        assert!(qb.build_max("score").to_uppercase().contains("MAX"));
        assert!(qb.build_min("score").to_uppercase().contains("MIN"));
        assert!(qb.build_sum("score").to_uppercase().contains("SUM"));
        assert!(qb.build_avg("score").to_uppercase().contains("AVG"));
    }

    #[test]
    fn t26q_build_select_with_params_pg() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::PostgreSqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1))
            .where_eq("name", Value::String("a".to_string()));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("?") || sql.contains("$"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_build_update_with_params_pg() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::PostgreSqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("updated".to_string()));
        let (sql, params) = qb.build_update_with_params(&data);
        assert!(sql.contains("UPDATE"));
        assert!(params.len() >= 2);
    }

    #[test]
    fn t26q_build_delete_with_params_pg() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::PostgreSqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let (sql, params) = qb.build_delete_with_params();
        assert!(sql.contains("DELETE"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_build_force_delete_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let (sql, params) = qb.build_force_delete_with_params();
        assert!(sql.contains("DELETE"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_sql_insert_method() {
        let qb =
            QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect)).table("users");
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("a".to_string()));
        let sql = qb.sql_insert(&data);
        assert!(sql.contains("INSERT"));
    }

    #[test]
    fn t26q_sql_update_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let mut data = std::collections::HashMap::new();
        data.insert("name".to_string(), Value::String("b".to_string()));
        let sql = qb.sql_update(&data);
        assert!(sql.contains("UPDATE"));
    }

    #[test]
    fn t26q_sql_delete_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("id", Value::I64(1));
        let sql = qb.sql_delete();
        assert!(sql.contains("DELETE"));
    }

    #[test]
    fn t26q_page_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .page(3, 20);
        let sql = qb.build_select();
        assert!(sql.0.contains("LIMIT 20"));
        assert!(sql.0.contains("OFFSET 40"));
    }

    #[test]
    fn t26q_clone_for_count_preserves_table() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".to_string()));
        let count_qb = qb.clone_for_count();
        let sql = count_qb.build_count();
        assert!(sql.contains("users"));
    }

    #[test]
    fn t26q_with_tenant_id_sets_tenant() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .with_tenant_id(42);
        let _ = qb.build_select_with_params();
    }

    #[test]
    fn t26q_fast_path_where_ne_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_ne("status", Value::String("banned".into()));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" != ?"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_where_gt_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_gt("age", Value::I64(18));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" > ?"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_where_ge_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_ge("age", Value::I64(18));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" >= ?"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_where_lt_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_lt("age", Value::I64(65));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" < ?"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_where_le_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_le("age", Value::I64(65));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" <= ?"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_where_like_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_like("name", Value::String("%john%".into()));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" LIKE ?"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_where_between_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_between("age", Value::I64(18), Value::I64(65));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" BETWEEN ? AND ?"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_fast_path_where_not_between_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_not_between("age", Value::I64(18), Value::I64(65));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" NOT BETWEEN ? AND ?"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_fast_path_where_null_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_null("deleted_at");
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" IS NULL"));
        assert_eq!(params.len(), 0);
    }

    #[test]
    fn t26q_fast_path_where_not_null_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_not_null("email");
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" IS NOT NULL"));
        assert_eq!(params.len(), 0);
    }

    #[test]
    fn t26q_fast_path_where_in_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_in("id", vec![Value::I64(1), Value::I64(2), Value::I64(3)]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" IN (?, ?, ?)"));
        assert_eq!(params.len(), 3);
    }

    #[test]
    fn t26q_fast_path_where_not_in_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_not_in("id", vec![Value::I64(1), Value::I64(2)]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" NOT IN (?, ?)"));
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn t26q_fast_path_having_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .group_by("dept")
            .having(AggExpr::CountStar, HavingOp::Gt, Value::I64(5))
            .unwrap();
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" HAVING "));
        assert!(sql.contains("COUNT(*)"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_fast_path_multiple_conditions_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".into()))
            .where_ne("role", Value::String("admin".into()))
            .where_gt("age", Value::I64(18))
            .where_lt("age", Value::I64(65))
            .where_like("name", Value::String("%test%".into()))
            .where_null("deleted_at");
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" = ?"));
        assert!(sql.contains(" != ?"));
        assert!(sql.contains(" > ?"));
        assert!(sql.contains(" < ?"));
        assert!(sql.contains(" LIKE ?"));
        assert!(sql.contains(" IS NULL"));
        assert_eq!(params.len(), 5);
    }

    #[test]
    fn t26q_regular_path_where_ne_with_or() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".into()))
            .or_where_eq("role", Value::String("admin".into()))
            .where_ne("dept", Value::String("hr".into()));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" != ?"));
        assert!(sql.contains("OR "));
        assert_eq!(params.len(), 3);
    }

    #[test]
    fn t26q_regular_path_all_where_variants_with_or() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .or_where_eq("a", Value::I64(1))
            .where_ne("b", Value::I64(2))
            .where_gt("c", Value::I64(3))
            .where_ge("d", Value::I64(4))
            .where_lt("e", Value::I64(5))
            .where_le("f", Value::I64(6))
            .where_like("g", Value::String("%x%".into()))
            .where_between("h", Value::I64(1), Value::I64(10))
            .where_not_between("i", Value::I64(2), Value::I64(8))
            .where_null("j")
            .where_not_null("k")
            .where_in("l", vec![Value::I64(1), Value::I64(2)])
            .where_not_in("m", vec![Value::I64(3), Value::I64(4)]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" != ?"));
        assert!(sql.contains(" > ?"));
        assert!(sql.contains(" >= ?"));
        assert!(sql.contains(" < ?"));
        assert!(sql.contains(" <= ?"));
        assert!(sql.contains(" LIKE ?"));
        assert!(sql.contains(" BETWEEN ? AND ?"));
        assert!(sql.contains(" NOT BETWEEN ? AND ?"));
        assert!(sql.contains(" IS NULL"));
        assert!(sql.contains(" IS NOT NULL"));
        assert!(sql.contains(" IN (?, ?)"));
        assert!(sql.contains(" NOT IN (?, ?)"));
        assert_eq!(params.len(), 15);
    }

    #[test]
    fn t26q_regular_path_or_variants() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("a", Value::I64(1))
            .or_where_ne("b", Value::I64(2))
            .or_where_gt("c", Value::I64(3))
            .or_where_ge("d", Value::I64(4))
            .or_where_lt("e", Value::I64(5))
            .or_where_le("f", Value::I64(6))
            .or_where_like("g", Value::String("%x%".into()));
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("OR "));
        assert_eq!(params.len(), 7);
    }

    #[test]
    fn t26q_regular_path_having_with_or() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".into()))
            .or_where_eq("role", Value::String("admin".into()))
            .group_by("dept")
            .having(
                AggExpr::Sum("salary".to_string()),
                HavingOp::Gt,
                Value::I64(100000),
            )
            .unwrap();
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" HAVING "));
        assert!(sql.contains("SUM("));
        assert_eq!(params.len(), 3);
    }

    #[test]
    fn t26q_build_select_inner_join() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_inner("orders", "users.id", "orders.user_id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains(" INNER JOIN "));
    }

    #[test]
    fn t26q_build_select_left_join_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_left("orders", "users.id", "orders.user_id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains(" LEFT JOIN "));
    }

    #[test]
    fn t26q_build_select_right_join_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_right("orders", "users.id", "orders.user_id");
        let (sql, _) = qb.build_select();
        assert!(sql.contains(" RIGHT JOIN "));
    }

    #[test]
    fn t26q_build_select_with_params_inner_join() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_inner("orders", "users.id", "orders.user_id");
        let (sql, _) = qb.build_select_with_params();
        assert!(sql.contains(" INNER JOIN "));
    }

    #[test]
    fn t26q_build_select_with_params_left_join_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_left("orders", "users.id", "orders.user_id");
        let (sql, _) = qb.build_select_with_params();
        assert!(sql.contains(" LEFT JOIN "));
    }

    #[test]
    fn t26q_build_select_with_params_right_join_method() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .join_right("orders", "users.id", "orders.user_id");
        let (sql, _) = qb.build_select_with_params();
        assert!(sql.contains(" RIGHT JOIN "));
    }

    #[test]
    fn t26q_agg_expr_validate_all() {
        assert!(AggExpr::CountStar.validate().is_ok());
        assert!(AggExpr::Sum("salary".to_string()).validate().is_ok());
        assert!(AggExpr::Avg("age".to_string()).validate().is_ok());
        assert!(AggExpr::Min("age".to_string()).validate().is_ok());
        assert!(AggExpr::Max("age".to_string()).validate().is_ok());
        assert!(AggExpr::Sum("bad'col".to_string()).validate().is_err());
    }

    #[test]
    fn t26q_having_op_all_variants() {
        assert_eq!(HavingOp::Eq.as_sql(), "=");
        assert_eq!(HavingOp::Ne.as_sql(), "!=");
        assert_eq!(HavingOp::Gt.as_sql(), ">");
        assert_eq!(HavingOp::Ge.as_sql(), ">=");
        assert_eq!(HavingOp::Lt.as_sql(), "<");
        assert_eq!(HavingOp::Le.as_sql(), "<=");
    }

    #[test]
    fn t26q_having_all_agg_types() {
        let dialect = Box::new(crate::dialect::MySqlDialect);
        let qb = QueryBuilder::<TestModel>::new(dialect)
            .table("orders")
            .group_by("dept")
            .having(AggExpr::CountStar, HavingOp::Gt, Value::I64(5))
            .unwrap()
            .having(
                AggExpr::Sum("amount".to_string()),
                HavingOp::Ge,
                Value::I64(1000),
            )
            .unwrap()
            .having(
                AggExpr::Avg("amount".to_string()),
                HavingOp::Lt,
                Value::I64(500),
            )
            .unwrap()
            .having(
                AggExpr::Min("amount".to_string()),
                HavingOp::Ne,
                Value::I64(0),
            )
            .unwrap()
            .having(
                AggExpr::Max("amount".to_string()),
                HavingOp::Le,
                Value::I64(9999),
            )
            .unwrap();
        let (sql, _) = qb.build_select();
        assert!(sql.contains("COUNT(*)"));
        assert!(sql.contains("SUM("));
        assert!(sql.contains("AVG("));
        assert!(sql.contains("MIN("));
        assert!(sql.contains("MAX("));
    }

    #[test]
    fn t26q_having_all_ops_with_params() {
        let dialect = Box::new(crate::dialect::MySqlDialect);
        let qb = QueryBuilder::<TestModel>::new(dialect)
            .table("orders")
            .group_by("dept")
            .having(AggExpr::CountStar, HavingOp::Eq, Value::I64(10))
            .unwrap()
            .having(AggExpr::CountStar, HavingOp::Ne, Value::I64(0))
            .unwrap()
            .having(AggExpr::CountStar, HavingOp::Gt, Value::I64(5))
            .unwrap()
            .having(AggExpr::CountStar, HavingOp::Ge, Value::I64(1))
            .unwrap()
            .having(AggExpr::CountStar, HavingOp::Lt, Value::I64(100))
            .unwrap()
            .having(AggExpr::CountStar, HavingOp::Le, Value::I64(50))
            .unwrap();
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("="));
        assert!(sql.contains("!="));
        assert!(sql.contains(">"));
        assert!(sql.contains(">="));
        assert!(sql.contains("<"));
        assert!(sql.contains("<="));
        assert_eq!(params.len(), 6);
    }

    #[test]
    fn t26q_fast_path_in_build_select() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".into()))
            .where_ne("role", Value::String("banned".into()))
            .where_gt("age", Value::I64(18))
            .where_between("score", Value::I64(0), Value::I64(100))
            .where_null("deleted_at");
        let (sql, _) = qb.build_select();
        assert!(sql.contains("WHERE"));
        assert!(sql.contains("AND"));
    }

    #[test]
    fn t26q_regular_path_in_build_select() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_eq("status", Value::String("active".into()))
            .or_where_eq("role", Value::String("admin".into()))
            .where_ne("dept", Value::String("hr".into()));
        let (sql, _) = qb.build_select();
        assert!(sql.contains("WHERE"));
        assert!(sql.contains("OR"));
    }

    #[test]
    fn t26q_build_select_having_no_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .group_by("dept")
            .having(AggExpr::CountStar, HavingOp::Gt, Value::I64(5))
            .unwrap();
        let (sql, _) = qb.build_select();
        assert!(sql.contains(" HAVING "));
        assert!(sql.contains("COUNT(*)"));
    }

    #[test]
    fn t26q_where_in_empty_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_in("id", vec![]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" IN ()"));
        assert_eq!(params.len(), 0);
    }

    #[test]
    fn t26q_where_not_in_empty_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_not_in("id", vec![]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" NOT IN ()"));
        assert_eq!(params.len(), 0);
    }

    #[test]
    fn t26q_fast_path_single_in_with_params() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("users")
            .where_in("id", vec![Value::I64(42)]);
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains(" IN (?)"));
        assert_eq!(params.len(), 1);
    }

    #[test]
    fn t26q_combo_where_and_having_fast_path() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .where_eq("status", Value::String("paid".into()))
            .where_between("amount", Value::I64(100), Value::I64(1000))
            .group_by("customer_id")
            .having(
                AggExpr::Sum("amount".to_string()),
                HavingOp::Gt,
                Value::I64(5000),
            )
            .unwrap();
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("WHERE"));
        assert!(sql.contains("BETWEEN"));
        assert!(sql.contains("GROUP BY"));
        assert!(sql.contains("HAVING"));
        assert_eq!(params.len(), 4);
    }

    #[test]
    fn t26q_combo_where_and_having_regular_path() {
        let qb = QueryBuilder::<TestModel>::new(Box::new(crate::dialect::MySqlDialect))
            .table("orders")
            .where_eq("status", Value::String("paid".into()))
            .or_where_eq("status", Value::String("pending".into()))
            .where_between("amount", Value::I64(100), Value::I64(1000))
            .group_by("customer_id")
            .having(
                AggExpr::Avg("amount".to_string()),
                HavingOp::Le,
                Value::I64(500),
            )
            .unwrap();
        let (sql, params) = qb.build_select_with_params();
        assert!(sql.contains("WHERE"));
        assert!(sql.contains("OR"));
        assert!(sql.contains("BETWEEN"));
        assert!(sql.contains("GROUP BY"));
        assert!(sql.contains("HAVING"));
        assert_eq!(params.len(), 5);
    }
}
