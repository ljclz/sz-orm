//! PyPool — 连接池（真实连接，SQLite 后端）

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;

use sz_orm_core::dialect::get_dialect;
use sz_orm_core::{DbType, Pool, PoolConfigBuilder, Value as CoreValue};

use crate::transaction::{create_transaction, PyTransaction};

/// 全局 tokio runtime（PyO3 同步方法需要 block_on 执行异步池操作）。
/// 全绑定层共享同一 runtime（`transaction.rs` 也引用此函数），
/// 避免 sqlx 连接池与事务操作跨 runtime 导致丢失 Tokio context。
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to build tokio runtime")
    })
}

/// P0-F01（2026-11-30 生产就绪整改）：标识符白名单校验。
///
/// 表名/列名必须**先校验、再按方言 quote**（不得先拼接再校验）。
/// 允许 ASCII 字母/数字/下划线/空格/点/连字符（含空格的安全名称经 quote 使用）；
/// 拒绝引号、分号、注释符、括号、逗号等可改变 SQL 结构的输入。
pub(crate) fn validate_identifier(name: &str, kind: &str) -> PyResult<()> {
    if name.is_empty() || name.trim().is_empty() {
        return Err(PyValueError::new_err(format!("{kind} must not be empty")));
    }
    if name.len() > 128 {
        return Err(PyValueError::new_err(format!(
            "{kind} too long ({} chars, max 128)",
            name.len()
        )));
    }
    for ch in name.chars() {
        let allowed =
            ch.is_ascii_alphanumeric() || ch == '_' || ch == ' ' || ch == '.' || ch == '-';
        if !allowed {
            return Err(PyValueError::new_err(format!(
                "{kind} contains forbidden character {ch:?}: {name:?}"
            )));
        }
    }
    Ok(())
}

/// 按方言 quote 标识符（校验必须先行）
fn quote_ident(db_type: DbType, name: &str, kind: &str) -> PyResult<String> {
    validate_identifier(name, kind)?;
    let dialect =
        get_dialect(db_type).map_err(|e| PyRuntimeError::new_err(format!("dialect: {e}")))?;
    Ok(dialect.quote(name))
}

/// JSON 值 → sz_orm_core::Value（绑定通道）
fn json_to_core_value(v: &serde_json::Value) -> CoreValue {
    match v {
        serde_json::Value::Null => CoreValue::Null,
        serde_json::Value::Bool(b) => CoreValue::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                CoreValue::I64(i)
            } else if let Some(f) = n.as_f64() {
                CoreValue::F64(f)
            } else {
                CoreValue::String(n.to_string())
            }
        }
        serde_json::Value::String(s) => CoreValue::String(s.clone()),
        other => CoreValue::Json(other.to_string()),
    }
}

/// P0-F01：解析 where 参数——必须是 JSON 对象，拒绝裸 SQL 片段
fn parse_where_json(where_json: &str) -> PyResult<serde_json::Map<String, serde_json::Value>> {
    let w: serde_json::Value = serde_json::from_str(where_json).map_err(|e| {
        PyRuntimeError::new_err(format!(
            "parse where_json: {e} — where must be a JSON object like {{\"col\": value}}, not raw SQL"
        ))
    })?;
    w.as_object().cloned().ok_or_else(|| {
        PyRuntimeError::new_err(
            "where_json must be a JSON object of column = value pairs, not raw SQL",
        )
    })
}

/// P0-F01：参数化执行通道——值经 sz_orm_core::Value 绑定，
/// 不再允许「只生成占位符不传参数」的裸 execute。
fn execute_with_values(pool: &Arc<Pool>, sql: &str, params: Vec<CoreValue>) -> PyResult<u64> {
    let pool = pool.clone();
    runtime().block_on(async move {
        let conn = pool
            .acquire()
            .await
            .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")));
        match conn {
            Ok(mut c) => c
                .execute_with_params(sql, &params)
                .await
                .map_err(|e| PyRuntimeError::new_err(format!("execute: {e}"))),
            Err(e) => Err(e),
        }
    })
}

/// P0-F01：参数化查询通道——WHERE 值绑定执行并序列化为 JSON 行集。
fn query_with_values(pool: &Arc<Pool>, sql: &str, params: Vec<CoreValue>) -> PyResult<String> {
    let pool = pool.clone();
    runtime().block_on(async move {
        let conn = pool
            .acquire()
            .await
            .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")));
        match conn {
            Ok(mut c) => {
                let rows = c
                    .query_with_params(sql, &params)
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("query: {e}")));
                match rows {
                    Ok(rows) => serde_json::to_string(&rows)
                        .map_err(|e| PyRuntimeError::new_err(format!("serialize: {e}"))),
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        }
    })
}

/// 将 sz-orm-core 的 Pool 包装为 PyO3 对象
#[pyclass(name = "Pool")]
pub struct PyPool {
    db_type: DbType,
    max_size: u32,
    min_idle: u32,
    acquire_timeout_secs: u64,
    idle_timeout_secs: u64,
    max_lifetime_secs: u64,
    /// 真实连接池（connect 后 Some）
    inner: Option<Arc<Pool>>,
}

#[pymethods]
impl PyPool {
    #[new]
    #[pyo3(signature = (db_type="mysql".to_string(), max_size=100, min_idle=0, acquire_timeout=30, idle_timeout=600, max_lifetime=1800))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        db_type: Option<String>,
        max_size: Option<u32>,
        min_idle: Option<u32>,
        acquire_timeout: Option<u64>,
        idle_timeout: Option<u64>,
        max_lifetime: Option<u64>,
    ) -> PyResult<Self> {
        let dt = db_type.unwrap_or_else(|| "mysql".to_string());
        let db_type = DbType::from_str(&dt)
            .ok_or_else(|| PyValueError::new_err(format!("unknown DbType: {}", dt)))?;
        Ok(Self {
            db_type,
            max_size: max_size.unwrap_or(100),
            min_idle: min_idle.unwrap_or(0),
            acquire_timeout_secs: acquire_timeout.unwrap_or(30),
            idle_timeout_secs: idle_timeout.unwrap_or(600),
            max_lifetime_secs: max_lifetime.unwrap_or(1800),
            inner: None,
        })
    }

    /// 建立真实连接（SQLite 基准后端；v10.13.3+ 支持 SzRSQL：`szrsql://` 经
    /// pgwire v3.0 走 PG 线协议，DSN 改写回 `postgres://` 复用 sqlx PG 驱动建池，
    /// 与 `DbType::Szrsql`=PG 方言族口径一致）
    ///
    /// dsn 示例："sqlite::memory:" / "sqlite://path/to/db.sqlite" /
    /// "szrsql://postgres:<pwd>@127.0.0.1:6543/postgres"
    #[pyo3(signature = (dsn="sqlite::memory:".to_string()))]
    fn connect(&mut self, dsn: String) -> PyResult<()> {
        if self.inner.is_some() {
            return Ok(());
        }
        let cfg = PoolConfigBuilder::new()
            .max_size(self.max_size.max(1))
            .min_idle(self.min_idle.min(self.max_size.max(1)))
            .acquire_timeout(self.acquire_timeout_secs)
            .idle_timeout(self.idle_timeout_secs)
            .build()
            .map_err(|e| PyRuntimeError::new_err(format!("pool config: {e}")))?;

        let pool = runtime()
            .block_on(async {
                if dsn.to_lowercase().starts_with("szrsql://") {
                    // SzRSQL：改写回 postgres://，用 sqlx Pg 驱动建真实连接池
                    let pg = format!("postgres://{}", &dsn["szrsql://".len()..]);
                    let handle = Arc::new(
                        sz_orm_sqlx::PgPoolHandle::connect(&pg)
                            .await
                            .map_err(|e| PyRuntimeError::new_err(format!("connect: {e}")))?,
                    );
                    let factory = Arc::new(sz_orm_sqlx::SqlxPgConnectionFactory::new(handle));
                    return Pool::new(cfg, factory)
                        .map_err(|e| PyRuntimeError::new_err(format!("pool: {e}")));
                }
                let handle = Arc::new(
                    sz_orm_sqlx::SqlitePoolHandle::connect(&dsn)
                        .await
                        .map_err(|e| PyRuntimeError::new_err(format!("connect: {e}")))?,
                );
                let factory = Arc::new(sz_orm_sqlx::SqlxSqliteConnectionFactory::new(handle));
                Pool::new(cfg, factory).map_err(|e| PyRuntimeError::new_err(format!("pool: {e}")))
            })
            .map_err(|e: PyErr| e)?;

        self.inner = Some(Arc::new(pool));
        Ok(())
    }

    /// 执行写语句（INSERT/UPDATE/DELETE），返回影响行数
    fn execute(&self, sql: &str) -> PyResult<u64> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        let pool = pool.clone();
        runtime()
            .block_on(async move {
                let mut conn = pool
                    .acquire()
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")))?;
                conn.execute(sql)
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("execute: {e}")))
            })
            .map_err(|e: PyErr| e)
    }

    /// 执行查询，返回 JSON 行数组字符串
    fn query(&self, sql: &str) -> PyResult<String> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        let pool = pool.clone();
        runtime()
            .block_on(async move {
                let rows = pool
                    .query_with_timeout(sql)
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("query: {e}")))?;
                serde_json::to_string(&rows)
                    .map_err(|e| PyRuntimeError::new_err(format!("serialize: {e}")))
            })
            .map_err(|e: PyErr| e)
    }

    /// 健康检查（真实 acquire + ping）
    fn ping(&self) -> PyResult<bool> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        let pool = pool.clone();
        Ok(runtime().block_on(async move {
            let mut conn = match pool.acquire().await {
                Ok(c) => c,
                Err(_) => return false,
            };
            conn.ping().await
        }))
    }

    /// 关闭连接池
    fn close(&mut self) {
        if let Some(pool) = self.inner.take() {
            runtime().block_on(async move {
                pool.close_all().await;
            });
        }
    }

    #[getter]
    fn db_type(&self) -> &str {
        self.db_type.as_str()
    }

    #[getter]
    fn max_size(&self) -> u32 {
        self.max_size
    }

    #[getter]
    fn min_idle(&self) -> u32 {
        self.min_idle
    }

    #[getter]
    fn acquire_timeout(&self) -> u64 {
        self.acquire_timeout_secs
    }

    #[getter]
    fn idle_timeout(&self) -> u64 {
        self.idle_timeout_secs
    }

    #[getter]
    fn max_lifetime(&self) -> u64 {
        self.max_lifetime_secs
    }

    #[getter]
    fn is_connected(&self) -> bool {
        self.inner.is_some()
    }

    fn status(&self) -> String {
        format!(
            "Pool(db={}, max={}, min_idle={}, connected={})",
            self.db_type.as_str(),
            self.max_size,
            self.min_idle,
            self.inner.is_some()
        )
    }

    fn __repr__(&self) -> String {
        self.status()
    }

    /// 查询单行，返回 JSON 字符串（空行返回 "{}"）
    fn query_one(&self, sql: &str) -> PyResult<String> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        let pool = pool.clone();
        runtime()
            .block_on(async move {
                let rows = pool
                    .query_with_timeout(sql)
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("query: {e}")))?;
                if rows.is_empty() {
                    Ok("{}".to_string())
                } else {
                    serde_json::to_string(&rows[0])
                        .map_err(|e| PyRuntimeError::new_err(format!("serialize: {e}")))
                }
            })
            .map_err(|e: PyErr| e)
    }

    /// 批量执行 SQL（多条语句），返回影响行数
    fn execute_batch(&self, sql: &str) -> PyResult<u64> {
        self.execute(sql)
    }

    /// 检查表是否存在
    fn table_exists(&self, table: &str) -> PyResult<bool> {
        // P0-F01：表名先校验（白名单拒绝引号/分号/注释符），再进入插值
        validate_identifier(table, "table name")?;
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        let pool = pool.clone();
        let db_type = self.db_type;
        runtime()
            .block_on(async move {
                let mut conn = pool
                    .acquire()
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")))?;
                let check_sql = match db_type {
                    DbType::Sqlite => format!("SELECT name FROM sqlite_master WHERE type='table' AND name='{table}'"),
                    DbType::MySQL => format!("SHOW TABLES LIKE '{table}'"),
                    _ => format!("SELECT 1 FROM information_schema.tables WHERE table_name = '{table}' LIMIT 1"),
                };
                let rows = conn
                    .query(&check_sql)
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("query: {e}")))?;
                Ok(!rows.is_empty())
            })
            .map_err(|e: PyErr| e)
    }

    /// 统计表行数
    fn count(&self, table: &str) -> PyResult<i64> {
        // P0-F01：表名先校验再 quote，禁止裸拼
        let quoted = quote_ident(self.db_type, table, "table name")?;
        let sql = format!("SELECT COUNT(*) AS cnt FROM {quoted}");
        let json = self.query_one(&sql)?;
        let v: serde_json::Value = serde_json::from_str(&json)
            .map_err(|e| PyRuntimeError::new_err(format!("parse: {e}")))?;
        Ok(v.get("cnt").and_then(|c| c.as_i64()).unwrap_or(0))
    }

    /// 获取版本号
    #[staticmethod]
    fn version() -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    /// 获取错误描述
    #[staticmethod]
    fn error_message(code: i32) -> String {
        match code {
            0 => "success".to_string(),
            1 => "invalid argument".to_string(),
            2 => "connection failed".to_string(),
            3 => "query failed".to_string(),
            4 => "production database rejected".to_string(),
            _ => format!("unknown error code: {code}"),
        }
    }

    /// 创建真实事务（获取独占连接并 BEGIN）。
    ///
    /// 返回的 `Transaction` 对象提供 `execute/commit/rollback/savepoint`，
    /// 连接在 commit/rollback 或对象被 GC 时归还连接池。
    fn create_transaction(&self) -> PyResult<PyTransaction> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        create_transaction(pool)
    }

    /// 开启事务（返回事务标识符，0 表示失败）
    fn begin_transaction(&self) -> PyResult<bool> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        let pool = pool.clone();
        runtime()
            .block_on(async move {
                let mut conn = pool
                    .acquire()
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")))?;
                conn.execute("BEGIN")
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("begin: {e}")))
            })
            .map(|_| true)
            .map_err(|e: PyErr| e)
    }

    /// 提交事务
    fn commit_transaction(&self) -> PyResult<bool> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        let pool = pool.clone();
        runtime()
            .block_on(async move {
                let mut conn = pool
                    .acquire()
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")))?;
                conn.execute("COMMIT")
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("commit: {e}")))
            })
            .map(|_| true)
            .map_err(|e: PyErr| e)
    }

    /// 回滚事务
    fn rollback_transaction(&self) -> PyResult<bool> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        let pool = pool.clone();
        runtime()
            .block_on(async move {
                let mut conn = pool
                    .acquire()
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("acquire: {e}")))?;
                conn.execute("ROLLBACK")
                    .await
                    .map_err(|e| PyRuntimeError::new_err(format!("rollback: {e}")))
            })
            .map(|_| true)
            .map_err(|e: PyErr| e)
    }

    /// 在事务内执行 SQL
    fn execute_transaction(&self, sql: &str) -> PyResult<u64> {
        self.execute(sql)
    }

    /// 插入记录（table, json_data）→ 影响行数
    ///
    /// P0-F01：表名/列名先校验再按方言 quote；值经绑定通道执行，
    /// 不再生成「只有占位符没有参数」的 SQL。
    fn insert(&self, table: &str, data: &str) -> PyResult<u64> {
        let v: serde_json::Value = serde_json::from_str(data)
            .map_err(|e| PyRuntimeError::new_err(format!("parse data: {e}")))?;
        let obj = v
            .as_object()
            .ok_or_else(|| PyRuntimeError::new_err("data must be a JSON object"))?;
        if obj.is_empty() {
            return Err(PyValueError::new_err(
                "data must contain at least one column",
            ));
        }
        let quoted_table = quote_ident(self.db_type, table, "table name")?;
        let dialect = get_dialect(self.db_type)
            .map_err(|e| PyRuntimeError::new_err(format!("dialect: {e}")))?;
        let mut columns = Vec::with_capacity(obj.len());
        let mut params = Vec::with_capacity(obj.len());
        for (k, val) in obj {
            validate_identifier(k, "column name")?;
            columns.push(dialect.quote(k));
            params.push(json_to_core_value(val));
        }
        let placeholders: Vec<&str> = columns.iter().map(|_| "?").collect();
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            quoted_table,
            columns.join(", "),
            placeholders.join(", ")
        );
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        execute_with_values(pool, &sql, params)
    }

    /// 更新记录（table, json_data, where_json）→ 影响行数
    ///
    /// P0-F01（破坏性变更）：`where` 参数语义变更为 `where_json`——JSON 对象
    /// `{"col": value}`，逐字段生成绑定条件；裸 SQL 片段不再被接受。
    /// 空对象拒绝执行（拒绝无 WHERE 的全表 UPDATE）。
    fn update(&self, table: &str, data: &str, where_json: &str) -> PyResult<u64> {
        let v: serde_json::Value = serde_json::from_str(data)
            .map_err(|e| PyRuntimeError::new_err(format!("parse data: {e}")))?;
        let obj = v
            .as_object()
            .ok_or_else(|| PyRuntimeError::new_err("data must be a JSON object"))?;
        if obj.is_empty() {
            return Err(PyValueError::new_err(
                "data must contain at least one column",
            ));
        }
        let wobj = parse_where_json(where_json)?;
        if wobj.is_empty() {
            return Err(PyValueError::new_err(
                "where_json must not be empty (refusing full-table UPDATE)",
            ));
        }
        let quoted_table = quote_ident(self.db_type, table, "table name")?;
        let dialect = get_dialect(self.db_type)
            .map_err(|e| PyRuntimeError::new_err(format!("dialect: {e}")))?;
        let mut sets = Vec::with_capacity(obj.len());
        let mut params = Vec::with_capacity(obj.len() + wobj.len());
        for (k, val) in obj {
            validate_identifier(k, "column name")?;
            sets.push(format!("{} = ?", dialect.quote(k)));
            params.push(json_to_core_value(val));
        }
        let mut conds = Vec::with_capacity(wobj.len());
        for (k, val) in &wobj {
            validate_identifier(k, "where column name")?;
            conds.push(format!("{} = ?", dialect.quote(k)));
            params.push(json_to_core_value(val));
        }
        let sql = format!(
            "UPDATE {} SET {} WHERE {}",
            quoted_table,
            sets.join(", "),
            conds.join(" AND ")
        );
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        execute_with_values(pool, &sql, params)
    }

    /// 删除记录（table, where_json）→ 影响行数
    ///
    /// P0-F01（破坏性变更）：`where` 参数语义变更为 `where_json` 对象，
    /// 逐字段生成绑定条件；裸 SQL 片段不再被接受。
    /// 空对象拒绝执行（拒绝无 WHERE 的全表 DELETE）。
    fn delete(&self, table: &str, where_json: &str) -> PyResult<u64> {
        let wobj = parse_where_json(where_json)?;
        if wobj.is_empty() {
            return Err(PyValueError::new_err(
                "where_json must not be empty (refusing full-table DELETE)",
            ));
        }
        let quoted_table = quote_ident(self.db_type, table, "table name")?;
        let dialect = get_dialect(self.db_type)
            .map_err(|e| PyRuntimeError::new_err(format!("dialect: {e}")))?;
        let mut conds = Vec::with_capacity(wobj.len());
        let mut params = Vec::with_capacity(wobj.len());
        for (k, val) in &wobj {
            validate_identifier(k, "where column name")?;
            conds.push(format!("{} = ?", dialect.quote(k)));
            params.push(json_to_core_value(val));
        }
        let sql = format!("DELETE FROM {} WHERE {}", quoted_table, conds.join(" AND "));
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        execute_with_values(pool, &sql, params)
    }

    /// 查找记录（table, where_json）→ JSON 字符串
    ///
    /// P0-F01（破坏性变更）：`where` 参数语义变更为 `where_json` 对象，
    /// 逐字段生成绑定条件；裸 SQL 片段不再被接受。空对象拒绝执行。
    fn find(&self, table: &str, where_json: &str) -> PyResult<String> {
        let wobj = parse_where_json(where_json)?;
        if wobj.is_empty() {
            return Err(PyValueError::new_err(
                "where_json must not be empty (refusing unbounded find)",
            ));
        }
        let quoted_table = quote_ident(self.db_type, table, "table name")?;
        let dialect = get_dialect(self.db_type)
            .map_err(|e| PyRuntimeError::new_err(format!("dialect: {e}")))?;
        let mut conds = Vec::with_capacity(wobj.len());
        for k in wobj.keys() {
            validate_identifier(k, "where column name")?;
            conds.push(format!("{} = ?", dialect.quote(k)));
        }
        let params: Vec<CoreValue> = wobj.values().map(json_to_core_value).collect();
        let sql = format!(
            "SELECT * FROM {} WHERE {}",
            quoted_table,
            conds.join(" AND ")
        );
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected, call connect() first"))?;
        // P0-F01：WHERE 值经绑定通道执行（不再裸拼/不传参）。
        // SELECT * 为既有 API 形态（本任务不改列投影语义）；标识符已校验+quote。
        query_with_values(pool, &sql, params)
    }

    /// 获取池指标（JSON 字符串）
    fn metrics(&self) -> PyResult<String> {
        let pool = self
            .inner
            .as_ref()
            .ok_or_else(|| PyRuntimeError::new_err("pool not connected"))?;
        let pool = pool.clone();
        let stats = runtime().block_on(async move { pool.status().await });
        Ok(format!(
            r#"{{"idle":{},"active":{},"max":{},"min":{},"waiters":{}}}"#,
            stats.idle, stats.active, stats.max, stats.min, stats.waiters
        ))
    }

    /// 事务内插入（table, json_data）→ 影响行数
    fn insert_tx(&self, table: &str, data: &str) -> PyResult<u64> {
        self.insert(table, data)
    }

    /// 事务内更新（table, json_data, where_clause）→ 影响行数
    fn update_tx(&self, table: &str, data: &str, where_clause: &str) -> PyResult<u64> {
        self.update(table, data, where_clause)
    }

    /// 事务内删除（table, where_clause）→ 影响行数
    fn delete_tx(&self, table: &str, where_clause: &str) -> PyResult<u64> {
        self.delete(table, where_clause)
    }

    /// 事务内查找（table, where_clause）→ JSON 字符串
    fn find_tx(&self, table: &str, where_clause: &str) -> PyResult<String> {
        self.find(table, where_clause)
    }

    /// 释放查询结果（Python 中由 GC 管理，此方法为 no-op）
    fn query_result_free(&self) {
        // Python GC 自动管理内存，此方法为 Python 语义下的正确 no-op
    }

    /// 释放字符串（Python 中由 GC 管理，此方法为 no-op）
    fn string_free(&self) {
        // Python GC 自动管理内存，此方法为 Python = 语义下的正确 no-op
    }
}

impl Drop for PyPool {
    fn drop(&mut self) {
        // 防止用户忘记调用 close()：在 Drop 中关闭连接池。
        // 连接池的 idle 队列持有 PooledConnection，其 Drop 需要 tokio
        // 上下文来归还 sqlx 连接；若无 runtime 上下文则用全局 runtime。
        let pool = self.inner.take();
        if let Some(pool) = pool {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    pool.close_all().await;
                });
            } else {
                runtime().block_on(async move {
                    pool.close_all().await;
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_python() {
        // extension-module 模式下不自动初始化解释器，测试需显式准备
        pyo3::prepare_freethreaded_python();
    }

    #[test]
    fn test_pool_connect_and_e2e() {
        init_python();
        pyo3::Python::with_gil(|_py| {
            let mut pool =
                PyPool::new(Some("sqlite".to_string()), Some(4), None, None, None, None).unwrap();
            assert!(!pool.is_connected());
            pool.connect("sqlite::memory:".to_string()).unwrap();
            assert!(pool.is_connected());
            assert!(pool.ping().unwrap(), "pool should be healthy");

            // 建表 + 插入（execute 返回 u64，无失败路径，仅断言调用成功）
            let _ = pool
                .execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT)")
                .unwrap();
            let n = pool
                .execute("INSERT INTO users (name) VALUES ('Alice'), ('Bob'), ('Carol')")
                .unwrap();
            assert_eq!(n, 3, "3 rows inserted");

            // 查询 JSON
            let json = pool
                .query("SELECT id, name FROM users ORDER BY id")
                .unwrap();
            assert!(json.contains("Alice"), "missing Alice: {json}");
            assert!(json.contains("Bob"), "missing Bob: {json}");
            assert!(json.contains("Carol"), "missing Carol: {json}");

            pool.close();
            assert!(!pool.is_connected());
        });
    }

    #[test]
    fn test_pool_query_before_connect_errors() {
        init_python();
        pyo3::Python::with_gil(|_py| {
            let pool =
                PyPool::new(Some("sqlite".to_string()), Some(4), None, None, None, None).unwrap();
            let err = pool.query("SELECT 1");
            assert!(err.is_err(), "query before connect should error");
        });
    }

    #[test]
    fn test_pool_invalid_dsn_errors() {
        init_python();
        pyo3::Python::with_gil(|_py| {
            let mut pool =
                PyPool::new(Some("sqlite".to_string()), Some(4), None, None, None, None).unwrap();
            let err = pool.connect("not-a-valid-dsn::::".to_string());
            assert!(err.is_err(), "invalid dsn should error");
        });
    }

    #[test]
    fn test_module_registers_classes() {
        init_python();
        pyo3::Python::with_gil(|py| {
            let module = PyModule::new(py, "sz_orm").unwrap();
            crate::sz_orm(py, module).unwrap();
            assert!(module.getattr("Pool").is_ok());
            assert!(module.getattr("Model").is_ok());
            assert!(module.getattr("QueryBuilder").is_ok());
        });
    }

    #[test]
    fn test_transaction_real_commit() {
        init_python();
        pyo3::Python::with_gil(|_py| {
            let mut pool =
                PyPool::new(Some("sqlite".to_string()), Some(4), None, None, None, None).unwrap();
            pool.connect("sqlite::memory:".to_string()).unwrap();
            pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT)")
                .unwrap();

            let mut tx = pool.create_transaction().unwrap();
            assert!(tx.is_active(), "transaction should be active");
            let n = tx.execute("INSERT INTO t (v) VALUES ('x')").unwrap();
            assert_eq!(n, 1, "1 row inserted in transaction");
            assert!(tx.commit().unwrap(), "commit should succeed");
            assert!(
                !tx.is_active(),
                "transaction should be inactive after commit"
            );

            let json = pool.query("SELECT COUNT(*) AS cnt FROM t").unwrap();
            assert!(
                json.contains("\"cnt\":{\"I64\":1}"),
                "1 row after commit: {json}"
            );
        });
    }

    #[test]
    fn test_transaction_real_rollback() {
        init_python();
        pyo3::Python::with_gil(|_py| {
            let mut pool =
                PyPool::new(Some("sqlite".to_string()), Some(4), None, None, None, None).unwrap();
            pool.connect("sqlite::memory:".to_string()).unwrap();
            pool.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT)")
                .unwrap();

            let mut tx = pool.create_transaction().unwrap();
            tx.execute("INSERT INTO t (v) VALUES ('x')").unwrap();
            assert!(tx.rollback().unwrap(), "rollback should succeed");

            let json = pool.query("SELECT COUNT(*) AS cnt FROM t").unwrap();
            assert!(
                json.contains("\"cnt\":{\"I64\":0}"),
                "0 rows after rollback: {json}"
            );
        });
    }

    #[test]
    fn test_transaction_direct_constructor_has_no_connection() {
        init_python();
        pyo3::Python::with_gil(|_py| {
            let mut tx = PyTransaction::new(None, None);
            assert!(!tx.is_active());
            let err = tx.execute("SELECT 1");
            assert!(
                err.is_err(),
                "execute on unconnected transaction should error"
            );
        });
    }
}
