//! Schema Sync — 自动结构同步
//!
//! # 概述
//!
//! 比较实体定义与 DB 现有表结构差异，自动生成并执行 DDL（CREATE/ALTER TABLE）。
//! **禁止破坏性 DDL**（ADR-v2.1.0-004）：不生成 DROP TABLE / DROP COLUMN。
//!
//! # 工作流
//!
//! 1. `introspect(conn)` → 读取 DB 现有表结构
//! 2. `diff(entity, db)` → 计算 6 类变更
//! 3. 检查破坏性变更 → 若有则返回 `Err(DestructiveChangeDetected)`
//! 4. `generate(diff)` → 生成 DDL 语句
//! 5. `sync(conn)` → 事务内执行 DDL
//!
//! # 示例
//!
//! ```ignore
//! use sz_orm_core::schema_sync::{SchemaSync, TableDef, ColumnDef};
//!
//! let entity_tables = vec![
//!     TableDef::new("users", vec![
//!         ColumnDef::new("id", "BIGINT", false, true, None),
//!         ColumnDef::new("email", "VARCHAR(255)", false, false, None),
//!     ]),
//! ];
//!
//! let sync = SchemaSync::new(entity_tables);
//! let ddl = sync.sync_dry_run(&mut conn).await?;
//! // ddl: ["ALTER TABLE users ADD COLUMN email VARCHAR(255)"]
//! ```

use std::collections::HashMap;

use crate::pool::Connection;
use crate::{DbError, DbType};

// ============================================================================
// 类型定义
// ============================================================================

/// 列定义
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDef {
    /// 列名
    pub name: String,
    /// SQL 类型（如 "VARCHAR(255)"、"BIGINT"）
    pub sql_type: String,
    /// 是否允许 NULL
    pub nullable: bool,
    /// 是否主键
    pub primary_key: bool,
    /// 默认值（None 表示无默认值）
    pub default: Option<String>,
}

impl ColumnDef {
    /// 创建新的列定义
    pub fn new(
        name: impl Into<String>,
        sql_type: impl Into<String>,
        nullable: bool,
        primary_key: bool,
        default: Option<String>,
    ) -> Self {
        Self {
            name: name.into(),
            sql_type: sql_type.into(),
            nullable,
            primary_key,
            default,
        }
    }
}

/// 表定义
#[derive(Debug, Clone, PartialEq)]
pub struct TableDef {
    /// 表名
    pub name: String,
    /// 列定义列表
    pub columns: Vec<ColumnDef>,
}

impl TableDef {
    /// 创建新的表定义
    pub fn new(name: impl Into<String>, columns: Vec<ColumnDef>) -> Self {
        Self {
            name: name.into(),
            columns,
        }
    }

    /// 按列名查找列
    pub fn get_column(&self, name: &str) -> Option<&ColumnDef> {
        self.columns.iter().find(|c| c.name == name)
    }
}

/// Schema 差异
#[derive(Debug, Clone, Default)]
pub struct SchemaDiff {
    /// 新增的表（实体有，DB 无）
    pub added_tables: Vec<TableDef>,
    /// 删除的表（DB 有，实体无）— 破坏性，仅记录不执行
    pub dropped_tables: Vec<String>,
    /// 新增的列（实体有，DB 无）
    pub added_columns: Vec<(String, ColumnDef)>,
    /// 删除的列（DB 有，实体无）— 破坏性，仅记录不执行
    pub dropped_columns: Vec<(String, String)>,
    /// 类型变更的列
    pub type_changed_columns: Vec<(String, ColumnDef, ColumnDef)>,
    /// 重命名的列（启发式：同位置不同名）
    pub renamed_columns: Vec<(String, String, String)>,
}

impl SchemaDiff {
    /// 是否为空（无任何变更）
    pub fn is_empty(&self) -> bool {
        self.added_tables.is_empty()
            && self.dropped_tables.is_empty()
            && self.added_columns.is_empty()
            && self.dropped_columns.is_empty()
            && self.type_changed_columns.is_empty()
            && self.renamed_columns.is_empty()
    }

    /// 是否含破坏性变更
    pub fn has_destructive_changes(&self) -> bool {
        !self.dropped_tables.is_empty() || !self.dropped_columns.is_empty()
    }
}

/// 同步结果
#[derive(Debug, Clone)]
pub struct SyncResult {
    /// 受影响表名列表
    pub affected_tables: Vec<String>,
    /// 执行的 DDL 语句列表
    pub executed_ddl: Vec<String>,
}

/// 破坏性同步确认枚举（v2.2.0 B-2）
///
/// 调用 [`SchemaSync::destructive_sync`] 时必须显式传入确认值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// 确认执行破坏性 DDL
    Yes,
    /// 拒绝执行破坏性 DDL
    No,
}

/// 数据迁移钩子 trait（v2.2.0 B-2）
///
/// 在执行破坏性 DDL 前调用，允许用户执行数据备份或迁移。
/// 手动解糖 async（与 `Connection` trait 一致）。
pub trait DataMigrationHook: Send + Sync {
    /// 删除列前钩子（可执行数据备份）
    fn before_drop_column<'a>(
        &'a self,
        conn: &'a mut dyn Connection,
        table: &'a str,
        column: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), DbError>> + Send + 'a>>;

    /// 重命名列前钩子（可执行数据校验）
    fn before_rename_column<'a>(
        &'a self,
        conn: &'a mut dyn Connection,
        table: &'a str,
        old_name: &'a str,
        new_name: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), DbError>> + Send + 'a>>;
}

/// 破坏性同步结果（v2.2.0 B-2）
#[derive(Debug, Clone)]
pub struct DestructiveSyncResult {
    /// 执行的 DDL 语句列表
    pub executed_ddl: Vec<String>,
    /// 调用的钩子次数
    pub hooks_called: usize,
    /// 审计日志条目数
    pub audit_entries: usize,
}

// ============================================================================
// diff 纯函数
// ============================================================================

/// 比较实体定义与 DB 现有表结构，输出 6 类变更
///
/// # 参数
///
/// - `entity`：实体定义的表结构列表
/// - `db`：DB 现有的表结构列表
///
/// # 返回
///
/// `SchemaDiff` 含 6 类变更
pub fn diff(entity: &[TableDef], db: &[TableDef]) -> SchemaDiff {
    let mut result = SchemaDiff::default();

    let db_map: std::collections::HashMap<&str, &TableDef> =
        db.iter().map(|t| (t.name.as_str(), t)).collect();
    let entity_map: std::collections::HashMap<&str, &TableDef> =
        entity.iter().map(|t| (t.name.as_str(), t)).collect();

    // 新增/删除的表
    for t in entity {
        if !db_map.contains_key(t.name.as_str()) {
            result.added_tables.push(t.clone());
        }
    }
    for t in db {
        if !entity_map.contains_key(t.name.as_str()) {
            result.dropped_tables.push(t.name.clone());
        }
    }

    // 列级 diff（仅比较两边都存在的表）
    for entity_table in entity {
        if let Some(db_table) = db_map.get(entity_table.name.as_str()) {
            diff_columns(&mut result, entity_table, db_table);
        }
    }

    result
}

/// 比较两个表的列差异
fn diff_columns(result: &mut SchemaDiff, entity: &TableDef, db: &TableDef) {
    diff_columns_with_threshold(result, entity, db, 2, 0.3);
}

/// 比较两个表的列差异（带重命名检测阈值，v2.2.0 B-2）
fn diff_columns_with_threshold(
    result: &mut SchemaDiff,
    entity: &TableDef,
    db: &TableDef,
    max_distance: usize,
    max_ratio: f64,
) {
    let db_col_map: std::collections::HashMap<&str, &ColumnDef> =
        db.columns.iter().map(|c| (c.name.as_str(), c)).collect();
    let entity_col_map: std::collections::HashMap<&str, &ColumnDef> = entity
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();

    let mut added_columns: Vec<&ColumnDef> = Vec::new();
    let mut dropped_columns: Vec<&ColumnDef> = Vec::new();

    for col in &entity.columns {
        if !db_col_map.contains_key(col.name.as_str()) {
            added_columns.push(col);
        }
    }
    for col in &db.columns {
        if !entity_col_map.contains_key(col.name.as_str()) {
            dropped_columns.push(col);
        }
    }

    // 重命名检测：Levenshtein 启发式（v2.2.0 B-2）
    let mut renamed_added: Vec<usize> = Vec::new();
    let mut renamed_dropped: Vec<usize> = Vec::new();
    for (i, dropped_col) in dropped_columns.iter().enumerate() {
        if renamed_dropped.contains(&i) {
            continue;
        }
        for (j, added_col) in added_columns.iter().enumerate() {
            if renamed_added.contains(&j) {
                continue;
            }
            if dropped_col.sql_type != added_col.sql_type {
                continue;
            }
            let dist = levenshtein(&dropped_col.name, &added_col.name);
            let ratio = dist as f64 / dropped_col.name.len().max(added_col.name.len()) as f64;
            if dist <= max_distance || ratio <= max_ratio {
                result.renamed_columns.push((
                    entity.name.clone(),
                    dropped_col.name.clone(),
                    added_col.name.clone(),
                ));
                renamed_dropped.push(i);
                renamed_added.push(j);
                break;
            }
        }
    }

    for (j, col) in added_columns.iter().enumerate() {
        if !renamed_added.contains(&j) {
            result
                .added_columns
                .push((entity.name.clone(), (*col).clone()));
        }
    }
    for (i, col) in dropped_columns.iter().enumerate() {
        if !renamed_dropped.contains(&i) {
            result
                .dropped_columns
                .push((entity.name.clone(), col.name.clone()));
        }
    }

    // 类型变更
    for entity_col in &entity.columns {
        if let Some(db_col) = db_col_map.get(entity_col.name.as_str()) {
            if entity_col.sql_type != db_col.sql_type || entity_col.nullable != db_col.nullable {
                result.type_changed_columns.push((
                    entity.name.clone(),
                    (*db_col).clone(),
                    entity_col.clone(),
                ));
            }
        }
    }
}

/// Levenshtein 编辑距离（v2.2.0 B-2）
fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();

    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }

    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];

    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = if a_chars[i - 1] == b_chars[j - 1] {
                0
            } else {
                1
            };
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[n]
}

// ============================================================================
// DDL 生成
// ============================================================================

/// DDL 生成器 trait
pub trait DdlGenerator: Send + Sync {
    /// 根据 SchemaDiff 生成 DDL 语句列表
    ///
    /// **不生成破坏性 DDL**（DROP TABLE / DROP COLUMN）。
    fn generate(&self, diff: &SchemaDiff) -> Result<Vec<String>, DbError>;
}

/// 校验 schema 标识符（表名/列名），复用 `sql_safety::validate_identifier`。
fn validate_schema_identifier(name: &str, kind: &str) -> Result<(), DbError> {
    crate::sql_safety::validate_identifier(name, kind)
}

/// 校验单个列定义（列名 + 类型 + 默认值）。
fn validate_column_def(col: &ColumnDef) -> Result<(), DbError> {
    validate_schema_identifier(&col.name, "column")?;
    crate::sql_safety::validate_sql_type(&col.sql_type)?;
    if let Some(d) = &col.default {
        crate::sql_safety::validate_default_value(d)?;
    }
    Ok(())
}

/// 校验新增列条目（表名 + 列定义）。
fn validate_added_column(table: &str, col: &ColumnDef) -> Result<(), DbError> {
    validate_schema_identifier(table, "table")?;
    validate_column_def(col)
}

/// 校验重命名列条目（表名 + 新旧列名）。
fn validate_renamed_column(table: &str, old: &str, new: &str) -> Result<(), DbError> {
    validate_schema_identifier(table, "table")?;
    validate_schema_identifier(old, "column")?;
    validate_schema_identifier(new, "column")
}

/// MySQL DDL 生成器
pub struct MySqlDdlGenerator;

impl DdlGenerator for MySqlDdlGenerator {
    fn generate(&self, diff: &SchemaDiff) -> Result<Vec<String>, DbError> {
        let mut ddl = Vec::new();

        // 新增表
        for table in &diff.added_tables {
            ddl.push(generate_create_table_mysql(table)?);
        }

        // 新增列
        for (table, col) in &diff.added_columns {
            validate_added_column(table, col)?;
            ddl.push(format!(
                "ALTER TABLE {} ADD COLUMN {} {}{}{}",
                table,
                col.name,
                col.sql_type,
                if col.nullable { "" } else { " NOT NULL" },
                if col.primary_key { " PRIMARY KEY" } else { "" }
            ));
        }

        // 类型变更
        for (table, _old, new) in &diff.type_changed_columns {
            validate_added_column(table, new)?;
            ddl.push(format!(
                "ALTER TABLE {} MODIFY COLUMN {} {}{}",
                table,
                new.name,
                new.sql_type,
                if new.nullable { "" } else { " NOT NULL" }
            ));
        }

        // 重命名
        for (table, old, new) in &diff.renamed_columns {
            validate_renamed_column(table, old, new)?;
            ddl.push(format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                table, old, new
            ));
        }

        Ok(ddl)
    }
}

/// 生成 MySQL CREATE TABLE（含标识符/类型/默认值校验）
fn generate_create_table_mysql(table: &TableDef) -> Result<String, DbError> {
    validate_schema_identifier(&table.name, "table")?;
    let columns: Vec<String> = table
        .columns
        .iter()
        .map(|c| {
            validate_column_def(c)?;
            Ok(format!(
                "{} {}{}{}{}",
                c.name,
                c.sql_type,
                if c.nullable { "" } else { " NOT NULL" },
                if c.primary_key { " PRIMARY KEY" } else { "" },
                c.default
                    .as_ref()
                    .map(|d| format!(" DEFAULT {}", d))
                    .unwrap_or_default()
            ))
        })
        .collect::<Result<Vec<String>, DbError>>()?;

    Ok(format!(
        "CREATE TABLE {} ({})",
        table.name,
        columns.join(", ")
    ))
}

/// PostgreSQL DDL 生成器
pub struct PgDdlGenerator;

impl DdlGenerator for PgDdlGenerator {
    fn generate(&self, diff: &SchemaDiff) -> Result<Vec<String>, DbError> {
        let mut ddl = Vec::new();

        for table in &diff.added_tables {
            ddl.push(generate_create_table_mysql(table)?); // PG 语法与 MySQL 类似
        }

        for (table, col) in &diff.added_columns {
            validate_added_column(table, col)?;
            ddl.push(format!(
                "ALTER TABLE {} ADD COLUMN {} {}{}{}",
                table,
                col.name,
                col.sql_type,
                if col.nullable { "" } else { " NOT NULL" },
                if col.primary_key { " PRIMARY KEY" } else { "" }
            ));
        }

        for (table, _old, new) in &diff.type_changed_columns {
            validate_added_column(table, new)?;
            ddl.push(format!(
                "ALTER TABLE {} ALTER COLUMN {} TYPE {}",
                table, new.name, new.sql_type
            ));
        }

        for (table, old, new) in &diff.renamed_columns {
            validate_renamed_column(table, old, new)?;
            ddl.push(format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                table, old, new
            ));
        }

        Ok(ddl)
    }
}

/// SQLite DDL 生成器
pub struct SqliteDdlGenerator;

impl DdlGenerator for SqliteDdlGenerator {
    fn generate(&self, diff: &SchemaDiff) -> Result<Vec<String>, DbError> {
        let mut ddl = Vec::new();

        for table in &diff.added_tables {
            ddl.push(generate_create_table_mysql(table)?);
        }

        for (table, col) in &diff.added_columns {
            validate_added_column(table, col)?;
            // SQLite 新增列必须允许 NULL 或有默认值
            ddl.push(format!(
                "ALTER TABLE {} ADD COLUMN {} {}{}",
                table,
                col.name,
                col.sql_type,
                col.default
                    .as_ref()
                    .map(|d| format!(" DEFAULT {}", d))
                    .unwrap_or_else(|| " DEFAULT NULL".to_string())
            ));
        }

        // SQLite 不支持 ALTER COLUMN TYPE，返回错误
        if !diff.type_changed_columns.is_empty() {
            return Err(DbError::Unsupported(
                "SQLite does not support altering column type; table rebuild required".to_string(),
            ));
        }

        for (table, old, new) in &diff.renamed_columns {
            validate_renamed_column(table, old, new)?;
            ddl.push(format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                table, old, new
            ));
        }

        Ok(ddl)
    }
}

/// Oracle DDL 生成器
pub struct OracleDdlGenerator;

impl DdlGenerator for OracleDdlGenerator {
    fn generate(&self, diff: &SchemaDiff) -> Result<Vec<String>, DbError> {
        let mut ddl = Vec::new();

        for table in &diff.added_tables {
            ddl.push(generate_create_table_mysql(table)?);
        }

        for (table, col) in &diff.added_columns {
            validate_added_column(table, col)?;
            ddl.push(format!(
                "ALTER TABLE {} ADD ({} {}{}{})",
                table,
                col.name,
                col.sql_type,
                if col.nullable { "" } else { " NOT NULL" },
                if col.primary_key { " PRIMARY KEY" } else { "" }
            ));
        }

        for (table, _old, new) in &diff.type_changed_columns {
            validate_added_column(table, new)?;
            ddl.push(format!(
                "ALTER TABLE {} MODIFY ({} {}{})",
                table,
                new.name,
                new.sql_type,
                if new.nullable { "" } else { " NOT NULL" }
            ));
        }

        for (table, old, new) in &diff.renamed_columns {
            validate_renamed_column(table, old, new)?;
            ddl.push(format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                table, old, new
            ));
        }

        Ok(ddl)
    }
}

/// MSSQL DDL 生成器
pub struct MssqlDdlGenerator;

impl DdlGenerator for MssqlDdlGenerator {
    fn generate(&self, diff: &SchemaDiff) -> Result<Vec<String>, DbError> {
        let mut ddl = Vec::new();

        for table in &diff.added_tables {
            ddl.push(generate_create_table_mysql(table)?);
        }

        for (table, col) in &diff.added_columns {
            validate_added_column(table, col)?;
            ddl.push(format!(
                "ALTER TABLE {} ADD {} {}{}{}",
                table,
                col.name,
                col.sql_type,
                if col.nullable { "" } else { " NOT NULL" },
                if col.primary_key { " PRIMARY KEY" } else { "" }
            ));
        }

        for (table, _old, new) in &diff.type_changed_columns {
            validate_added_column(table, new)?;
            ddl.push(format!(
                "ALTER TABLE {} ALTER COLUMN {} {}{}",
                table,
                new.name,
                new.sql_type,
                if new.nullable { "" } else { " NOT NULL" }
            ));
        }

        for (table, old, new) in &diff.renamed_columns {
            validate_renamed_column(table, old, new)?;
            ddl.push(format!(
                "EXEC sp_rename '{}.{}', '{}', 'COLUMN'",
                table, old, new
            ));
        }

        Ok(ddl)
    }
}

// ============================================================================
// SchemaSync 协调器
// ============================================================================

/// Schema Sync 协调器
pub struct SchemaSync {
    /// 实体定义的表结构
    entity_tables: Vec<TableDef>,
    /// DDL 生成器
    ddl_generator: Box<dyn DdlGenerator>,
    /// 重命名检测最大 Levenshtein 距离（v2.2.0 B-2）
    rename_max_distance: usize,
    /// 重命名检测最大距离/长度比（v2.2.0 B-2）
    rename_max_ratio: f64,
}

impl SchemaSync {
    /// 创建 SchemaSync（按方言选择 DDL 生成器）
    pub fn new(entity_tables: Vec<TableDef>) -> Self {
        Self {
            entity_tables,
            ddl_generator: Box::new(MySqlDdlGenerator),
            rename_max_distance: 2,
            rename_max_ratio: 0.3,
        }
    }

    /// 创建 SchemaSync（指定 DDL 生成器）
    pub fn with_generator(
        entity_tables: Vec<TableDef>,
        ddl_generator: Box<dyn DdlGenerator>,
    ) -> Self {
        Self {
            entity_tables,
            ddl_generator,
            rename_max_distance: 2,
            rename_max_ratio: 0.3,
        }
    }

    /// 配置重命名检测阈值（v2.2.0 B-2）
    pub fn with_rename_threshold(mut self, max_distance: usize, max_ratio: f64) -> Self {
        self.rename_max_distance = max_distance;
        self.rename_max_ratio = max_ratio;
        self
    }

    /// 干运行：计算 DDL 但不执行
    ///
    /// 1. introspect → 读取 DB 现有表结构
    /// 2. diff → 计算变更
    /// 3. 检查破坏性变更 → 若有则返回 `Err(DestructiveChangeDetected)`
    /// 4. generate → 生成 DDL
    pub async fn sync_dry_run(&self, conn: &mut dyn Connection) -> Result<Vec<String>, DbError> {
        let db_tables = introspect(conn).await?;
        let diff_result = self.diff_against(&db_tables);

        if diff_result.has_destructive_changes() {
            return Err(DbError::Internal(format!(
                "DestructiveChangeDetected: dropped_tables={:?}, dropped_columns={:?}",
                diff_result.dropped_tables, diff_result.dropped_columns
            )));
        }

        self.ddl_generator.generate(&diff_result)
    }

    /// 执行同步：事务内执行 DDL
    ///
    /// 1. sync_dry_run → 获取 DDL
    /// 2. begin_transaction
    /// 3. 逐条执行 DDL
    /// 4. commit / rollback
    pub async fn sync(&self, conn: &mut dyn Connection) -> Result<SyncResult, DbError> {
        let ddl = self.sync_dry_run(conn).await?;

        if ddl.is_empty() {
            return Ok(SyncResult {
                affected_tables: Vec::new(),
                executed_ddl: Vec::new(),
            });
        }

        conn.begin_transaction().await?;

        let mut executed = Vec::new();
        for ddl_stmt in &ddl {
            match conn.execute(ddl_stmt).await {
                Ok(_) => executed.push(ddl_stmt.clone()),
                Err(e) => {
                    let _ = conn.rollback().await;
                    return Err(DbError::Internal(format!(
                        "DDL execution failed: {} — SQL: {}",
                        e, ddl_stmt
                    )));
                }
            }
        }

        conn.commit().await?;

        Ok(SyncResult {
            affected_tables: self.entity_tables.iter().map(|t| t.name.clone()).collect(),
            executed_ddl: executed,
        })
    }

    /// 仅计算 diff（不连接 DB）
    pub fn diff_against(&self, db_tables: &[TableDef]) -> SchemaDiff {
        let mut result = SchemaDiff::default();

        let db_map: std::collections::HashMap<&str, &TableDef> =
            db_tables.iter().map(|t| (t.name.as_str(), t)).collect();
        let entity_map: std::collections::HashMap<&str, &TableDef> = self
            .entity_tables
            .iter()
            .map(|t| (t.name.as_str(), t))
            .collect();

        for t in &self.entity_tables {
            if !db_map.contains_key(t.name.as_str()) {
                result.added_tables.push(t.clone());
            }
        }
        for t in db_tables {
            if !entity_map.contains_key(t.name.as_str()) {
                result.dropped_tables.push(t.name.clone());
            }
        }

        for entity_table in &self.entity_tables {
            if let Some(db_table) = db_map.get(entity_table.name.as_str()) {
                diff_columns_with_threshold(
                    &mut result,
                    entity_table,
                    db_table,
                    self.rename_max_distance,
                    self.rename_max_ratio,
                );
            }
        }

        result
    }

    /// 执行破坏性同步（v2.2.0 B-2）
    ///
    /// 显式执行破坏性 DDL（DROP COLUMN / RENAME COLUMN），需 `Confirm::Yes` 确认。
    /// 事务内原子执行，每条破坏性 DDL 前调用对应钩子。
    ///
    /// # 参数
    ///
    /// - `conn`：数据库连接
    /// - `confirm`：显式确认（必须 `Confirm::Yes` 才执行）
    /// - `hooks`：可选数据迁移钩子
    ///
    /// # 异常处理
    ///
    /// - `confirm == Confirm::No` → 返回 `Err` 要求显式确认
    /// - 钩子失败 → ROLLBACK 返回 Err
    /// - DDL 执行失败 → ROLLBACK 返回 Err
    pub async fn destructive_sync(
        &self,
        conn: &mut dyn Connection,
        confirm: Confirm,
        hooks: Option<&dyn DataMigrationHook>,
    ) -> Result<DestructiveSyncResult, DbError> {
        if confirm != Confirm::Yes {
            return Err(DbError::InvalidInput(
                "破坏性同步需要显式确认：请传入 Confirm::Yes".to_string(),
            ));
        }

        let db_tables = introspect(conn).await?;
        let diff_result = self.diff_against(&db_tables);
        let ddl = self.ddl_generator.generate(&diff_result)?;

        let mut destructive_ddl = Vec::new();
        for (table, col) in &diff_result.dropped_columns {
            destructive_ddl.push(format!("ALTER TABLE {} DROP COLUMN {}", table, col));
        }
        for (table, old, new) in &diff_result.renamed_columns {
            destructive_ddl.push(format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                table, old, new
            ));
        }

        let all_ddl: Vec<String> = ddl.into_iter().chain(destructive_ddl).collect();
        if all_ddl.is_empty() {
            return Ok(DestructiveSyncResult {
                executed_ddl: Vec::new(),
                hooks_called: 0,
                audit_entries: 0,
            });
        }

        conn.begin_transaction().await?;

        let mut executed = Vec::new();
        let mut hooks_called = 0usize;

        for ddl_stmt in &all_ddl {
            if let Some(hook) = hooks {
                if ddl_stmt.contains("DROP COLUMN") {
                    let parts: Vec<&str> = ddl_stmt.split_whitespace().collect();
                    if parts.len() >= 5 {
                        let table = parts[2];
                        let column = parts[4];
                        if let Err(e) = hook.before_drop_column(conn, table, column).await {
                            let _ = conn.rollback().await;
                            return Err(DbError::Hook(format!(
                                "before_drop_column 钩子失败: {}",
                                e
                            )));
                        }
                        hooks_called += 1;
                    }
                } else if ddl_stmt.contains("RENAME COLUMN") {
                    let parts: Vec<&str> = ddl_stmt.split_whitespace().collect();
                    if parts.len() >= 6 {
                        let table = parts[2];
                        let old_name = parts[4];
                        let new_name = parts[6];
                        if let Err(e) = hook
                            .before_rename_column(conn, table, old_name, new_name)
                            .await
                        {
                            let _ = conn.rollback().await;
                            return Err(DbError::Hook(format!(
                                "before_rename_column 钩子失败: {}",
                                e
                            )));
                        }
                        hooks_called += 1;
                    }
                }
            }

            match conn.execute(ddl_stmt).await {
                Ok(_) => executed.push(ddl_stmt.clone()),
                Err(e) => {
                    let _ = conn.rollback().await;
                    return Err(DbError::Internal(format!(
                        "DDL execution failed: {} — SQL: {}",
                        e, ddl_stmt
                    )));
                }
            }
        }

        conn.commit().await?;

        Ok(DestructiveSyncResult {
            audit_entries: executed.len(),
            executed_ddl: executed,
            hooks_called,
        })
    }
}

// ============================================================================
// 内省（P0-F06：真实实现——SQLite/MySQL/PostgreSQL 读取真实表结构；
// 其余后端失败关闭，禁止用空列表冒充空库）
// ============================================================================

/// 从 DB 读取现有表结构
///
/// P0-F06（2026-11-30 生产就绪整改）：此前为「永远返回空列表」的简化实现，
/// 非空数据库被当作空库，schema diff 与破坏性同步分析不可信。
/// 现按后端分流：
///
/// - SQLite：`sqlite_master` + `PRAGMA table_info`
/// - MySQL/MariaDB：`information_schema.columns`（`DATABASE()` 作用域）
/// - PostgreSQL：`information_schema.columns`（`current_schema()` 作用域）
/// - 其余后端 / 未声明类型的连接：`DbError::Unsupported`（失败关闭）
pub async fn introspect(conn: &mut dyn Connection) -> Result<Vec<TableDef>, DbError> {
    match conn.db_type() {
        Some(DbType::Sqlite) => introspect_sqlite(conn).await,
        Some(DbType::MySQL) | Some(DbType::MariaDB) => introspect_mysql(conn).await,
        Some(DbType::PostgreSQL) => introspect_pg(conn).await,
        Some(other) => Err(DbError::Unsupported(format!(
            "schema introspection not supported for {other:?}"
        ))),
        None => Err(DbError::Unsupported(
            "schema introspection not supported: connection does not declare its database type"
                .to_string(),
        )),
    }
}

/// 元数据行取字符串（大小写自适应：MySQL 部分版本元数据列名返回大写）
fn metadata_str(row: &HashMap<String, crate::value::Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        for candidate in [key.to_string(), key.to_uppercase(), key.to_lowercase()] {
            match row.get(&candidate) {
                Some(crate::value::Value::String(s)) => return Some(s.clone()),
                // MySQL/MariaDB 适配器把文本列解码为 Bytes（见 sz-orm-sqlx any.rs 的
                // MySqlTypeInfo::VAR_STRING 分支），非 UTF-8 的元数据直接跳过。
                Some(crate::value::Value::Bytes(b)) => {
                    if let Ok(s) = std::str::from_utf8(b) {
                        return Some(s.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// 元数据行取整数值（PRAGMA notnull/pk 等）
fn metadata_i64(row: &HashMap<String, crate::value::Value>, keys: &[&str]) -> Option<i64> {
    for key in keys {
        for candidate in [key.to_string(), key.to_uppercase(), key.to_lowercase()] {
            if let Some(v) = row.get(&candidate) {
                if let Some(n) = v.as_i64() {
                    return Some(n);
                }
            }
        }
    }
    None
}

/// 元数据行取布尔值（PG is_pk 为 Bool；PRAGMA 0/1 为 I64）
fn metadata_bool(row: &HashMap<String, crate::value::Value>, keys: &[&str]) -> Option<bool> {
    for key in keys {
        for candidate in [key.to_string(), key.to_uppercase(), key.to_lowercase()] {
            if let Some(v) = row.get(&candidate) {
                match v {
                    crate::value::Value::Bool(b) => return Some(*b),
                    other => {
                        if let Some(n) = other.as_i64() {
                            return Some(n != 0);
                        }
                    }
                }
            }
        }
    }
    None
}

/// 元数据行取默认值（字符串或 NULL）
fn metadata_default(row: &HashMap<String, crate::value::Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        for candidate in [key.to_string(), key.to_uppercase(), key.to_lowercase()] {
            match row.get(&candidate) {
                Some(crate::value::Value::String(s)) => return Some(s.clone()),
                // MySQL 的 COLUMN_DEFAULT 也是 Bytes；不解码会把 Debug/Display 形态
                //（如 "Bytes([49])"）当成默认值写进 diff 结果。
                Some(crate::value::Value::Bytes(b)) => {
                    if let Ok(s) = std::str::from_utf8(b) {
                        return Some(s.to_string());
                    }
                    return None;
                }
                Some(crate::value::Value::Null) | None => continue,
                Some(other) => return Some(other.to_string()),
            }
        }
    }
    None
}

/// SQLite 内省：`sqlite_master` 列表 + 每表 `PRAGMA table_info`
async fn introspect_sqlite(conn: &mut dyn Connection) -> Result<Vec<TableDef>, DbError> {
    let rows = conn
        .query(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .await?;
    let mut tables = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(name) = metadata_str(&row, &["name"]) else {
            continue;
        };
        // 表名来自 sqlite_master 本身，但仍不得裸拼进 PRAGMA：
        // 含双引号的标识符会改变语句结构——失败关闭而不是猜测转义。
        if name.contains('"') || name.contains('\0') {
            return Err(DbError::Unsupported(format!(
                "schema introspection: unsupported SQLite table name {name:?}"
            )));
        }
        let pragma = format!("PRAGMA table_info(\"{name}\")");
        let cols = conn.query(&pragma).await?;
        let mut columns = Vec::with_capacity(cols.len());
        for c in cols {
            let Some(cname) = metadata_str(&c, &["name"]) else {
                continue;
            };
            let ctype = metadata_str(&c, &["type"]).unwrap_or_default();
            let notnull = metadata_i64(&c, &["notnull"]).unwrap_or(0) != 0;
            let pk = metadata_i64(&c, &["pk"]).unwrap_or(0) > 0;
            // SQLite PRAGMA notnull 对 INTEGER PRIMARY KEY 可能为 0，但主键本身隐含非空
            let nullable = !notnull && !pk;
            let default = metadata_default(&c, &["dflt_value"]);
            columns.push(ColumnDef::new(cname, ctype, nullable, pk, default));
        }
        tables.push(TableDef::new(name, columns));
    }
    Ok(tables)
}

/// MySQL/MariaDB 内省：information_schema.columns（DATABASE() 作用域）
async fn introspect_mysql(conn: &mut dyn Connection) -> Result<Vec<TableDef>, DbError> {
    let rows = conn
        .query(
            "SELECT table_name, column_name, column_type, is_nullable, column_key, column_default \
             FROM information_schema.columns \
             WHERE table_schema = DATABASE() \
             ORDER BY table_name, ordinal_position",
        )
        .await?;
    group_metadata_rows(rows, &["column_name", "COLUMN_NAME"])
}

/// PostgreSQL 内省：information_schema.columns（current_schema() 作用域）+ PK 关联
async fn introspect_pg(conn: &mut dyn Connection) -> Result<Vec<TableDef>, DbError> {
    let rows = conn
        .query(
            "SELECT c.table_name, c.column_name, c.data_type, c.is_nullable, \
                    c.column_default, c.character_maximum_length, \
                    (kcu.column_name IS NOT NULL) AS is_pk \
             FROM information_schema.columns c \
             LEFT JOIN information_schema.table_constraints tc \
               ON tc.table_schema = c.table_schema AND tc.table_name = c.table_name \
              AND tc.constraint_type = 'PRIMARY KEY' \
             LEFT JOIN information_schema.key_column_usage kcu \
               ON kcu.constraint_name = tc.constraint_name \
              AND kcu.table_schema = tc.table_schema AND kcu.column_name = c.column_name \
             WHERE c.table_schema = current_schema() \
             ORDER BY c.table_name, c.ordinal_position",
        )
        .await?;
    // F-RT1（Task 3 红队复核条件）：is_pk 必须按列级 kcu.column_name 判定——
    // table_constraints 无 column_name 列，按 tc.constraint_name 判定会对
    // 有主键表的所有列恒真（表级误判），产生虚假可密性差异。
    group_metadata_rows(rows, &["column_name", "COLUMN_NAME"])
}

/// 将 information_schema 行集按表分组为 TableDef（保持 table_name 首次出现顺序）
fn group_metadata_rows(
    rows: Vec<HashMap<String, crate::value::Value>>,
    column_name_keys: &[&str],
) -> Result<Vec<TableDef>, DbError> {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<ColumnDef>> = HashMap::new();
    for row in rows {
        let Some(table) = metadata_str(&row, &["table_name", "TABLE_NAME"]) else {
            continue;
        };
        let Some(column) = metadata_str(&row, column_name_keys) else {
            continue;
        };
        // MySQL 用完整 column_type（如 varchar(255)）；PG 用 data_type + 长度
        let mut sql_type = metadata_str(&row, &["column_type", "COLUMN_TYPE"])
            .or_else(|| metadata_str(&row, &["data_type", "DATA_TYPE"]))
            .unwrap_or_default();
        if let Some(len) = metadata_i64(
            &row,
            &["character_maximum_length", "CHARACTER_MAXIMUM_LENGTH"],
        ) {
            if sql_type.contains("char") && !sql_type.contains('(') {
                sql_type = format!("{sql_type}({len})");
            }
        }
        let is_nullable = metadata_str(&row, &["is_nullable", "IS_NULLABLE"]).unwrap_or_default();
        // MySQL：column_key 是 'PRI'/'UNI'/'MUL' 字符串；PG：is_pk 是布尔。两者取其一。
        let pk = metadata_str(&row, &["column_key", "COLUMN_KEY"])
            .map(|k| k.eq_ignore_ascii_case("PRI"))
            .or_else(|| metadata_bool(&row, &["is_pk", "IS_PK"]))
            .unwrap_or(false);
        let nullable = is_nullable.eq_ignore_ascii_case("YES") && !pk;
        let default = metadata_default(&row, &["column_default", "COLUMN_DEFAULT"]);
        if !grouped.contains_key(&table) {
            order.push(table.clone());
        }
        grouped
            .entry(table)
            .or_default()
            .push(ColumnDef::new(column, sql_type, nullable, pk, default));
    }
    Ok(order
        .into_iter()
        .map(|name| {
            let columns = grouped.remove(&name).unwrap_or_default();
            TableDef::new(name, columns)
        })
        .collect())
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn make_column(name: &str, sql_type: &str) -> ColumnDef {
        ColumnDef::new(name, sql_type, true, false, None)
    }

    fn make_table(name: &str, columns: Vec<ColumnDef>) -> TableDef {
        TableDef::new(name, columns)
    }

    #[test]
    fn test_diff_add_table() {
        let entity = vec![make_table("users", vec![make_column("id", "BIGINT")])];
        let db = vec![];

        let result = diff(&entity, &db);

        assert_eq!(result.added_tables.len(), 1);
        assert_eq!(result.added_tables[0].name, "users");
    }

    #[test]
    fn test_diff_drop_table() {
        let entity = vec![];
        let db = vec![make_table("legacy", vec![make_column("id", "BIGINT")])];

        let result = diff(&entity, &db);

        assert_eq!(result.dropped_tables.len(), 1);
        assert_eq!(result.dropped_tables[0], "legacy");
        assert!(result.has_destructive_changes());
    }

    #[test]
    fn test_diff_add_column() {
        let entity = vec![make_table(
            "users",
            vec![
                make_column("id", "BIGINT"),
                make_column("email", "VARCHAR(255)"),
            ],
        )];
        let db = vec![make_table("users", vec![make_column("id", "BIGINT")])];

        let result = diff(&entity, &db);

        assert_eq!(result.added_columns.len(), 1);
        assert_eq!(result.added_columns[0].0, "users");
        assert_eq!(result.added_columns[0].1.name, "email");
    }

    #[test]
    fn test_diff_drop_column() {
        let entity = vec![make_table("users", vec![make_column("id", "BIGINT")])];
        let db = vec![make_table(
            "users",
            vec![
                make_column("id", "BIGINT"),
                make_column("legacy_col", "TEXT"),
            ],
        )];

        let result = diff(&entity, &db);

        assert_eq!(result.dropped_columns.len(), 1);
        assert_eq!(
            result.dropped_columns[0],
            ("users".to_string(), "legacy_col".to_string())
        );
        assert!(result.has_destructive_changes());
    }

    #[test]
    fn test_diff_type_change() {
        let entity = vec![make_table(
            "users",
            vec![
                make_column("id", "BIGINT"),
                make_column("name", "VARCHAR(255)"),
            ],
        )];
        let db = vec![make_table(
            "users",
            vec![
                make_column("id", "BIGINT"),
                make_column("name", "VARCHAR(100)"),
            ],
        )];

        let result = diff(&entity, &db);

        assert_eq!(result.type_changed_columns.len(), 1);
        assert_eq!(result.type_changed_columns[0].0, "users");
        assert_eq!(result.type_changed_columns[0].1.sql_type, "VARCHAR(100)");
        assert_eq!(result.type_changed_columns[0].2.sql_type, "VARCHAR(255)");
    }

    #[test]
    fn test_diff_no_change() {
        let entity = vec![make_table("users", vec![make_column("id", "BIGINT")])];
        let db = vec![make_table("users", vec![make_column("id", "BIGINT")])];

        let result = diff(&entity, &db);

        assert!(result.is_empty());
    }

    #[test]
    fn test_mysql_ddl_add_table() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table(
                "users",
                vec![ColumnDef::new("id", "BIGINT", false, true, None)],
            )],
            ..Default::default()
        };

        let ddl = MySqlDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("CREATE TABLE users"));
        assert!(ddl[0].contains("id BIGINT NOT NULL PRIMARY KEY"));
    }

    #[test]
    fn test_mysql_ddl_add_column() {
        let diff_result = SchemaDiff {
            added_columns: vec![(
                "users".to_string(),
                ColumnDef::new("email", "VARCHAR(255)", false, false, None),
            )],
            ..Default::default()
        };

        let ddl = MySqlDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("ALTER TABLE users ADD COLUMN email VARCHAR(255) NOT NULL"));
    }

    #[test]
    fn test_pg_ddl_type_change() {
        let diff_result = SchemaDiff {
            type_changed_columns: vec![(
                "users".to_string(),
                ColumnDef::new("name", "VARCHAR(100)", true, false, None),
                ColumnDef::new("name", "VARCHAR(255)", true, false, None),
            )],
            ..Default::default()
        };

        let ddl = PgDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("ALTER TABLE users ALTER COLUMN name TYPE VARCHAR(255)"));
    }

    #[test]
    fn test_sqlite_ddl_type_change_unsupported() {
        let diff_result = SchemaDiff {
            type_changed_columns: vec![(
                "users".to_string(),
                ColumnDef::new("name", "VARCHAR(100)", true, false, None),
                ColumnDef::new("name", "VARCHAR(255)", true, false, None),
            )],
            ..Default::default()
        };

        let result = SqliteDdlGenerator.generate(&diff_result);
        assert!(result.is_err());
    }

    #[test]
    fn test_oracle_ddl_add_column() {
        let diff_result = SchemaDiff {
            added_columns: vec![(
                "users".to_string(),
                ColumnDef::new("email", "VARCHAR2(255)", true, false, None),
            )],
            ..Default::default()
        };

        let ddl = OracleDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("ALTER TABLE users ADD (email VARCHAR2(255))"));
    }

    #[test]
    fn test_mssql_ddl_rename() {
        let diff_result = SchemaDiff {
            renamed_columns: vec![(
                "users".to_string(),
                "old_name".to_string(),
                "new_name".to_string(),
            )],
            ..Default::default()
        };

        let ddl = MssqlDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("EXEC sp_rename 'users.old_name', 'new_name', 'COLUMN'"));
    }

    #[test]
    fn test_destructive_change_detected() {
        let diff_result = SchemaDiff {
            dropped_columns: vec![("users".to_string(), "legacy".to_string())],
            ..Default::default()
        };

        assert!(diff_result.has_destructive_changes());
    }

    #[test]
    fn test_schema_diff_is_empty() {
        let empty = SchemaDiff::default();
        assert!(empty.is_empty());

        let non_empty = SchemaDiff {
            added_columns: vec![(
                "users".to_string(),
                ColumnDef::new("email", "VARCHAR(255)", true, false, None),
            )],
            ..Default::default()
        };
        assert!(!non_empty.is_empty());
    }

    #[test]
    fn test_sync_result() {
        let result = SyncResult {
            affected_tables: vec!["users".to_string()],
            executed_ddl: vec!["ALTER TABLE users ADD COLUMN email VARCHAR(255)".to_string()],
        };
        assert_eq!(result.affected_tables.len(), 1);
        assert_eq!(result.executed_ddl.len(), 1);
    }

    #[test]
    fn test_levenshtein() {
        assert_eq!(levenshtein("user_name", "username"), 1);
        assert_eq!(levenshtein("name", "title"), 4);
        assert_eq!(levenshtein("abc", "abc"), 0);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("abc", ""), 3);
    }

    #[test]
    fn test_rename_detection() {
        let entity = vec![TableDef::new(
            "users",
            vec![
                ColumnDef::new("id", "BIGINT", false, true, None),
                ColumnDef::new("username", "VARCHAR(255)", true, false, None),
            ],
        )];
        let db = vec![TableDef::new(
            "users",
            vec![
                ColumnDef::new("id", "BIGINT", false, true, None),
                ColumnDef::new("user_name", "VARCHAR(255)", true, false, None),
            ],
        )];
        let diff_result = diff(&entity, &db);
        assert!(!diff_result.renamed_columns.is_empty());
        assert_eq!(
            diff_result.renamed_columns[0],
            (
                "users".to_string(),
                "user_name".to_string(),
                "username".to_string()
            )
        );
        assert!(diff_result.dropped_columns.is_empty());
        assert!(diff_result.added_columns.is_empty());
    }

    #[test]
    fn test_rename_no_match_different_type() {
        let entity = vec![TableDef::new(
            "users",
            vec![
                ColumnDef::new("id", "BIGINT", false, true, None),
                ColumnDef::new("username", "INT", true, false, None),
            ],
        )];
        let db = vec![TableDef::new(
            "users",
            vec![
                ColumnDef::new("id", "BIGINT", false, true, None),
                ColumnDef::new("user_name", "VARCHAR(255)", true, false, None),
            ],
        )];
        let diff_result = diff(&entity, &db);
        assert!(diff_result.renamed_columns.is_empty());
        assert!(!diff_result.dropped_columns.is_empty());
        assert!(!diff_result.added_columns.is_empty());
    }

    #[test]
    fn test_rename_no_match_distance_too_large() {
        let entity = vec![TableDef::new(
            "users",
            vec![
                ColumnDef::new("id", "BIGINT", false, true, None),
                ColumnDef::new("title", "VARCHAR(255)", true, false, None),
            ],
        )];
        let db = vec![TableDef::new(
            "users",
            vec![
                ColumnDef::new("id", "BIGINT", false, true, None),
                ColumnDef::new("name", "VARCHAR(255)", true, false, None),
            ],
        )];
        let diff_result = diff(&entity, &db);
        assert!(diff_result.renamed_columns.is_empty());
    }

    #[test]
    fn test_confirm_enum() {
        assert_eq!(Confirm::Yes, Confirm::Yes);
        assert_ne!(Confirm::Yes, Confirm::No);
    }

    #[test]
    fn test_destructive_sync_result() {
        let result = DestructiveSyncResult {
            executed_ddl: vec!["ALTER TABLE users DROP COLUMN old_col".to_string()],
            hooks_called: 1,
            audit_entries: 1,
        };
        assert_eq!(result.executed_ddl.len(), 1);
        assert_eq!(result.hooks_called, 1);
    }

    #[test]
    fn test_schema_sync_with_rename_threshold() {
        let sync = SchemaSync::new(vec![]).with_rename_threshold(5, 0.5);
        assert_eq!(sync.rename_max_distance, 5);
        assert!((sync.rename_max_ratio - 0.5).abs() < f64::EPSILON);
    }

    // T26g 新增测试 — 提升覆盖率

    /// 测试用 MockConnection：记录执行过的 SQL 与事务调用
    struct T26ssMockConn {
        executed: Vec<String>,
        begin_count: u32,
        commit_count: u32,
        rollback_count: u32,
    }

    impl T26ssMockConn {
        fn new() -> Self {
            Self {
                executed: Vec::new(),
                begin_count: 0,
                commit_count: 0,
                rollback_count: 0,
            }
        }
    }

    impl Connection for T26ssMockConn {
        fn db_type(&self) -> Option<DbType> {
            // P0-F06：模拟空 SQLite 库（query 返回空行集 → sqlite_master 无表），
            // 供 sync_dry_run/sync 既有测试维持「空库生成建表 DDL」语义。
            Some(DbType::Sqlite)
        }

        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, DbError>> + Send + 'a>>
        {
            Box::pin(async move {
                self.executed.push(sql.to_string());
                Ok(1)
            })
        }

        fn query<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<crate::pool::QueryRows, DbError>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async move { Ok(Vec::new()) })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), DbError>> + Send + 'a>>
        {
            Box::pin(async move {
                self.begin_count += 1;
                Ok(())
            })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), DbError>> + Send + 'a>>
        {
            Box::pin(async move {
                self.commit_count += 1;
                Ok(())
            })
        }

        fn rollback<'a>(
            &'a mut self,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), DbError>> + Send + 'a>>
        {
            Box::pin(async move {
                self.rollback_count += 1;
                Ok(())
            })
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
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), DbError>> + Send + 'a>>
        {
            Box::pin(async move { Ok(()) })
        }
    }

    #[test]
    fn t26ss_get_column_found_and_missing() {
        let table = make_table(
            "users",
            vec![
                make_column("id", "BIGINT"),
                make_column("email", "VARCHAR(255)"),
            ],
        );
        assert!(table.get_column("id").is_some());
        assert!(table.get_column("email").is_some());
        assert!(table.get_column("missing").is_none());
    }

    #[test]
    fn t26ss_destructive_dropped_table_only() {
        let diff_result = SchemaDiff {
            dropped_tables: vec!["legacy".to_string()],
            ..Default::default()
        };
        assert!(diff_result.has_destructive_changes());
    }

    #[test]
    fn t26ss_is_empty_all_fields_populated() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table("a", vec![make_column("id", "BIGINT")])],
            dropped_tables: vec!["b".to_string()],
            added_columns: vec![("c".to_string(), make_column("x", "INT"))],
            dropped_columns: vec![("d".to_string(), "y".to_string())],
            type_changed_columns: vec![(
                "e".to_string(),
                make_column("z", "INT"),
                make_column("z", "BIGINT"),
            )],
            renamed_columns: vec![("f".to_string(), "old".to_string(), "new".to_string())],
        };
        assert!(!diff_result.is_empty());
    }

    #[test]
    fn t26ss_mysql_ddl_type_change_and_rename() {
        let diff_result = SchemaDiff {
            type_changed_columns: vec![(
                "users".to_string(),
                ColumnDef::new("age", "INT", true, false, None),
                ColumnDef::new("age", "BIGINT", false, false, None),
            )],
            renamed_columns: vec![(
                "users".to_string(),
                "old_name".to_string(),
                "new_name".to_string(),
            )],
            ..Default::default()
        };
        let ddl = MySqlDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 2);
        assert!(ddl[0].contains("ALTER TABLE users MODIFY COLUMN age BIGINT NOT NULL"));
        assert!(ddl[1].contains("ALTER TABLE users RENAME COLUMN old_name TO new_name"));
    }

    #[test]
    fn t26ss_pg_ddl_add_table_column_rename() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table("t", vec![make_column("id", "BIGINT")])],
            added_columns: vec![(
                "u".to_string(),
                ColumnDef::new("email", "VARCHAR(255)", false, false, None),
            )],
            renamed_columns: vec![("v".to_string(), "a".to_string(), "b".to_string())],
            ..Default::default()
        };
        let ddl = PgDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 3);
        assert!(ddl[0].contains("CREATE TABLE t"));
        assert!(ddl[1].contains("ALTER TABLE u ADD COLUMN email VARCHAR(255) NOT NULL"));
        assert!(ddl[2].contains("ALTER TABLE v RENAME COLUMN a TO b"));
    }

    #[test]
    fn t26ss_sqlite_ddl_add_table_column_rename_with_default() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table("t", vec![make_column("id", "BIGINT")])],
            added_columns: vec![(
                "u".to_string(),
                ColumnDef::new("age", "INT", true, false, Some("0".to_string())),
            )],
            renamed_columns: vec![("v".to_string(), "a".to_string(), "b".to_string())],
            ..Default::default()
        };
        let ddl = SqliteDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 3);
        assert!(ddl[0].contains("CREATE TABLE t"));
        assert!(ddl[1].contains("ALTER TABLE u ADD COLUMN age INT DEFAULT 0"));
        assert!(ddl[2].contains("ALTER TABLE v RENAME COLUMN a TO b"));
    }

    #[test]
    fn t26ss_sqlite_ddl_add_column_default_null() {
        let diff_result = SchemaDiff {
            added_columns: vec![(
                "u".to_string(),
                ColumnDef::new("age", "INT", true, false, None),
            )],
            ..Default::default()
        };
        let ddl = SqliteDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("ALTER TABLE u ADD COLUMN age INT DEFAULT NULL"));
    }

    #[test]
    fn t26ss_oracle_ddl_all_branches() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table("t", vec![make_column("id", "BIGINT")])],
            added_columns: vec![(
                "u".to_string(),
                ColumnDef::new("email", "VARCHAR2(255)", false, true, None),
            )],
            type_changed_columns: vec![(
                "v".to_string(),
                ColumnDef::new("age", "INT", true, false, None),
                ColumnDef::new("age", "BIGINT", false, false, None),
            )],
            renamed_columns: vec![("w".to_string(), "a".to_string(), "b".to_string())],
            ..Default::default()
        };
        let ddl = OracleDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 4);
        assert!(ddl[0].contains("CREATE TABLE t"));
        assert!(ddl[1].contains("ALTER TABLE u ADD (email VARCHAR2(255) NOT NULL PRIMARY KEY)"));
        assert!(ddl[2].contains("ALTER TABLE v MODIFY (age BIGINT NOT NULL)"));
        assert!(ddl[3].contains("ALTER TABLE w RENAME COLUMN a TO b"));
    }

    #[test]
    fn t26ss_mssql_ddl_all_branches() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table("t", vec![make_column("id", "BIGINT")])],
            added_columns: vec![(
                "u".to_string(),
                ColumnDef::new("email", "VARCHAR(255)", false, false, None),
            )],
            type_changed_columns: vec![(
                "v".to_string(),
                ColumnDef::new("age", "INT", true, false, None),
                ColumnDef::new("age", "BIGINT", false, false, None),
            )],
            renamed_columns: vec![("w".to_string(), "a".to_string(), "b".to_string())],
            ..Default::default()
        };
        let ddl = MssqlDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 4);
        assert!(ddl[0].contains("CREATE TABLE t"));
        assert!(ddl[1].contains("ALTER TABLE u ADD email VARCHAR(255) NOT NULL"));
        assert!(ddl[2].contains("ALTER TABLE v ALTER COLUMN age BIGINT NOT NULL"));
        assert!(ddl[3].contains("EXEC sp_rename 'w.a', 'b', 'COLUMN'"));
    }

    #[test]
    fn t26ss_create_table_with_default_value() {
        let diff_result = SchemaDiff {
            added_tables: vec![make_table(
                "users",
                vec![ColumnDef::new(
                    "status",
                    "INT",
                    false,
                    false,
                    Some("1".to_string()),
                )],
            )],
            ..Default::default()
        };
        let ddl = MySqlDdlGenerator.generate(&diff_result).unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("status INT NOT NULL DEFAULT 1"));
    }

    #[test]
    fn t26ss_sync_with_generator_custom() {
        let sync = SchemaSync::with_generator(vec![], Box::new(PgDdlGenerator));
        assert_eq!(sync.rename_max_distance, 2);
        let diff_result = sync.diff_against(&[]);
        assert!(diff_result.is_empty());
    }

    #[test]
    fn t26ss_diff_against_add_table_and_drop_table() {
        let entity = vec![make_table("users", vec![make_column("id", "BIGINT")])];
        let db = vec![make_table("legacy", vec![make_column("id", "BIGINT")])];
        let sync = SchemaSync::new(entity);
        let result = sync.diff_against(&db);
        assert_eq!(result.added_tables.len(), 1);
        assert_eq!(result.added_tables[0].name, "users");
        assert_eq!(result.dropped_tables, vec!["legacy".to_string()]);
    }

    #[tokio::test]
    async fn t26ss_introspect_mock_empty_db_returns_empty() {
        // P0-F06：mock 声明 SQLite 且 sqlite_master 查询返回空 → 空库合法地返回空列表。
        // 非空库/未声明后端的行为由 tests/schema_sync_introspection.rs 行为级验证。
        let mut conn = T26ssMockConn::new();
        let tables = introspect(&mut conn).await.unwrap();
        assert!(tables.is_empty());
    }

    #[tokio::test]
    async fn t26ss_sync_dry_run_empty_db() {
        let entity = vec![make_table("users", vec![make_column("id", "BIGINT")])];
        let sync = SchemaSync::new(entity);
        let mut conn = T26ssMockConn::new();
        let ddl = sync.sync_dry_run(&mut conn).await.unwrap();
        assert_eq!(ddl.len(), 1);
        assert!(ddl[0].contains("CREATE TABLE users"));
    }

    #[tokio::test]
    async fn t26ss_sync_dry_run_empty_entity_empty_ddl() {
        let entity: Vec<TableDef> = vec![];
        let sync = SchemaSync::new(entity);
        let mut conn = T26ssMockConn::new();
        let ddl = sync.sync_dry_run(&mut conn).await.unwrap();
        assert!(ddl.is_empty());
    }

    #[tokio::test]
    async fn t26ss_sync_no_diff_empty_ddl() {
        let entity = vec![make_table("users", vec![make_column("id", "BIGINT")])];
        let sync = SchemaSync::new(entity);
        let mut conn = T26ssMockConn::new();
        let result = sync.sync(&mut conn).await.unwrap();
        assert_eq!(result.executed_ddl.len(), 1);
        assert_eq!(result.affected_tables, vec!["users".to_string()]);
        assert_eq!(conn.begin_count, 1);
        assert_eq!(conn.commit_count, 1);
    }

    #[tokio::test]
    async fn t26ss_destructive_sync_no_confirm_rejected() {
        let entity: Vec<TableDef> = vec![];
        let sync = SchemaSync::new(entity);
        let mut conn = T26ssMockConn::new();
        let result = sync.destructive_sync(&mut conn, Confirm::No, None).await;
        assert!(result.is_err());
        assert!(matches!(result.unwrap_err(), DbError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn t26ss_destructive_sync_empty_result() {
        let entity: Vec<TableDef> = vec![];
        let sync = SchemaSync::new(entity);
        let mut conn = T26ssMockConn::new();
        let result = sync
            .destructive_sync(&mut conn, Confirm::Yes, None)
            .await
            .unwrap();
        assert!(result.executed_ddl.is_empty());
        assert_eq!(result.hooks_called, 0);
        assert_eq!(result.audit_entries, 0);
    }

    #[tokio::test]
    async fn t26ss_destructive_sync_with_ddl_no_hook() {
        let entity = vec![make_table("new_table", vec![make_column("id", "BIGINT")])];
        let sync = SchemaSync::new(entity);
        let mut conn = T26ssMockConn::new();
        let result = sync
            .destructive_sync(&mut conn, Confirm::Yes, None)
            .await
            .unwrap();
        assert_eq!(result.executed_ddl.len(), 1);
        assert!(result.executed_ddl[0].contains("CREATE TABLE new_table"));
        assert_eq!(result.hooks_called, 0);
        assert_eq!(result.audit_entries, 1);
        assert_eq!(conn.begin_count, 1);
        assert_eq!(conn.commit_count, 1);
    }

    /// MySQL 适配器把文本列解码为 `Value::Bytes`（sz-orm-sqlx `any.rs` 的 VAR_STRING 分支），
    /// 不是 `Value::String`。2026-12-03 G7 真库实跑抓出：`metadata_str` 只认 `String`，
    /// 导致 `introspect_mysql` 把每一行都跳过、返回空表清单（PG 走 String 分支所以正常）。
    #[test]
    fn test_group_metadata_rows_accepts_mysql_bytes() {
        let mut row = HashMap::new();
        row.insert(
            "TABLE_NAME".to_string(),
            crate::value::Value::Bytes(b"sz_orm_introspect_probe".to_vec()),
        );
        row.insert(
            "COLUMN_NAME".to_string(),
            crate::value::Value::Bytes(b"id".to_vec()),
        );
        row.insert(
            "COLUMN_TYPE".to_string(),
            crate::value::Value::Bytes(b"bigint".to_vec()),
        );
        row.insert(
            "IS_NULLABLE".to_string(),
            crate::value::Value::Bytes(b"NO".to_vec()),
        );
        row.insert(
            "COLUMN_KEY".to_string(),
            crate::value::Value::Bytes(b"PRI".to_vec()),
        );

        let tables = group_metadata_rows(vec![row], &["column_name", "COLUMN_NAME"])
            .expect("group mysql-shaped rows");
        assert_eq!(tables.len(), 1, "MySQL bytes rows must not be dropped");
        assert_eq!(tables[0].name, "sz_orm_introspect_probe");
        let id = tables[0].get_column("id").expect("id column");
        assert!(id.primary_key, "COLUMN_KEY=PRI must mark the column as PK");
        assert!(!id.nullable, "IS_NULLABLE=NO must not be nullable");
    }

    // ===== E6-TAIL 夜批（2026-12-29）：missed 13 条杀灭测试 =====
    // 变异重跑（verify-tail-schema_sync-r2）暴露 metadata_* 辅助与后端内省臂
    // 无直接断言面，13 条变异体存活。以下逐条定向杀灭（行为级，非配置断言）。

    use crate::value::Value;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;

    type Row = HashMap<String, Value>;

    /// 按 SQL 形态路由固定行集的 mock 连接
    struct CannedRowsMockConn {
        backend: DbType,
        sqlite_master: Vec<Row>,
        pragma: Vec<Row>,
        info_schema: Vec<Row>,
    }

    impl Connection for CannedRowsMockConn {
        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<u64, DbError>> + Send + 'a>> {
            Box::pin(async { Ok(0) })
        }

        fn query<'a>(
            &'a mut self,
            sql: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Row>, DbError>> + Send + 'a>> {
            let sql = sql.to_string();
            let master = self.sqlite_master.clone();
            let pragma = self.pragma.clone();
            let info = self.info_schema.clone();
            Box::pin(async move {
                if sql.starts_with("SELECT name FROM sqlite_master") {
                    Ok(master)
                } else if sql.starts_with("PRAGMA") {
                    Ok(pragma)
                } else if sql.contains("information_schema.columns") {
                    Ok(info)
                } else {
                    Ok(Vec::new())
                }
            })
        }

        fn begin_transaction<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }

        fn commit<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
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

        fn close<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<(), DbError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }

        fn db_type(&self) -> Option<DbType> {
            Some(self.backend)
        }
    }

    fn tokio_block<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(f)
    }

    /// 杀 970 `metadata_i64 -> Some(1)`：精确值 2 不得坍缩为 1；缺失/非数值必须 None
    #[test]
    fn test_metadata_i64_exact_value_and_missing() {
        let mut row: Row = HashMap::new();
        row.insert("notnull".to_string(), Value::I64(2));
        row.insert("NOTNULL".to_string(), Value::I64(5));
        assert_eq!(metadata_i64(&row, &["notnull"]), Some(2));
        assert_eq!(metadata_i64(&row, &["NOTNULL"]), Some(5));
        assert_eq!(metadata_i64(&row, &["absent"]), None);
        let mut bad: Row = HashMap::new();
        bad.insert("pk".to_string(), Value::String("x".to_string()));
        assert_eq!(metadata_i64(&bad, &["pk"]), None);
    }

    /// 杀 984 `metadata_bool -> Some(true)/Some(false)` 与 991 `!= → ==`
    #[test]
    fn test_metadata_bool_true_false_and_zero_semantics() {
        let mut row: Row = HashMap::new();
        row.insert("a".to_string(), Value::Bool(true));
        row.insert("b".to_string(), Value::Bool(false));
        row.insert("c".to_string(), Value::I64(7));
        row.insert("d".to_string(), Value::I64(0));
        assert_eq!(metadata_bool(&row, &["a"]), Some(true));
        assert_eq!(metadata_bool(&row, &["b"]), Some(false));
        // 非 0 即真：!=0 语义被 ==0 替换后 7 会误判为 false
        assert_eq!(metadata_bool(&row, &["c"]), Some(true));
        assert_eq!(metadata_bool(&row, &["d"]), Some(false));
        assert_eq!(metadata_bool(&row, &["absent"]), None);
    }

    /// 杀 1003 `metadata_default -> None / Some(String::new())`
    #[test]
    fn test_metadata_default_string_bytes_and_missing() {
        let mut row: Row = HashMap::new();
        row.insert(
            "dflt_value".to_string(),
            Value::String("CURRENT_TIMESTAMP".to_string()),
        );
        assert_eq!(
            metadata_default(&row, &["dflt_value"]),
            Some("CURRENT_TIMESTAMP".to_string())
        );
        let mut bytes_row: Row = HashMap::new();
        bytes_row.insert("dflt_value".to_string(), Value::Bytes(b"0".to_vec()));
        assert_eq!(
            metadata_default(&bytes_row, &["dflt_value"]),
            Some("0".to_string())
        );
        assert_eq!(metadata_default(&HashMap::new(), &["dflt_value"]), None);
    }

    /// 杀 1051 `> → >=`（sqlite pk 判定）与 1053 `delete !`（nullable 双否定）
    #[tokio::test]
    async fn test_introspect_sqlite_pk_notnull_nullable_matrix() {
        let mut pk_col: Row = HashMap::new();
        pk_col.insert("name".to_string(), Value::String("id".to_string()));
        pk_col.insert("type".to_string(), Value::String("INTEGER".to_string()));
        pk_col.insert("notnull".to_string(), Value::I64(0));
        pk_col.insert("pk".to_string(), Value::I64(1));
        let mut notnull_col: Row = HashMap::new();
        notnull_col.insert("name".to_string(), Value::String("email".to_string()));
        notnull_col.insert("type".to_string(), Value::String("TEXT".to_string()));
        notnull_col.insert("notnull".to_string(), Value::I64(1));
        notnull_col.insert("pk".to_string(), Value::I64(0));
        let mut plain_col: Row = HashMap::new();
        plain_col.insert("name".to_string(), Value::String("note".to_string()));
        plain_col.insert("type".to_string(), Value::String("TEXT".to_string()));
        plain_col.insert("notnull".to_string(), Value::I64(0));
        plain_col.insert("pk".to_string(), Value::I64(0));
        let mut master: Row = HashMap::new();
        master.insert("name".to_string(), Value::String("t1".to_string()));

        let mut conn = CannedRowsMockConn {
            backend: DbType::Sqlite,
            sqlite_master: vec![master],
            pragma: vec![pk_col, notnull_col, plain_col],
            info_schema: Vec::new(),
        };
        let tables = introspect(&mut conn).await.expect("introspect sqlite");
        assert_eq!(tables.len(), 1);
        let id = tables[0].get_column("id").expect("id");
        assert!(id.primary_key, "PRAGMA pk=1 must be primary key");
        assert!(!id.nullable, "PK column is implicitly non-nullable");
        let email = tables[0].get_column("email").expect("email");
        assert!(
            !email.primary_key,
            "pk=0 must not be PK（> 被 >= 替换后 0 误判为 PK）"
        );
        assert!(
            !email.nullable,
            "notnull=1 must be non-nullable（! 被删除后误判 nullable）"
        );
        let note = tables[0].get_column("note").expect("note");
        assert!(!note.primary_key);
        assert!(note.nullable, "notnull=0 && pk=0 must be nullable");
    }

    /// 杀 1064 `introspect_mysql -> Ok(vec![])`：MySQL information_schema 行必须成表
    #[tokio::test]
    async fn test_introspect_mysql_canned_rows_not_empty() {
        let mut row: Row = HashMap::new();
        row.insert("table_name".to_string(), Value::String("users".to_string()));
        row.insert("column_name".to_string(), Value::String("id".to_string()));
        row.insert(
            "column_type".to_string(),
            Value::String("bigint".to_string()),
        );
        row.insert("is_nullable".to_string(), Value::String("NO".to_string()));
        row.insert("column_key".to_string(), Value::String("PRI".to_string()));
        let mut conn = CannedRowsMockConn {
            backend: DbType::MySQL,
            sqlite_master: Vec::new(),
            pragma: Vec::new(),
            info_schema: vec![row],
        };
        let tables = introspect(&mut conn).await.expect("introspect mysql");
        assert_eq!(tables.len(), 1, "MySQL canned rows must produce one table");
        assert_eq!(tables[0].name, "users");
        let id = tables[0].get_column("id").expect("id");
        assert!(id.primary_key);
        assert!(!id.nullable);
    }

    /// 杀 1077 `introspect_pg -> Ok(vec![])`：PG is_pk 布尔臂 + char 长度拼接臂
    #[tokio::test]
    async fn test_introspect_pg_canned_rows_pk_bool_and_type_len() {
        let mut row: Row = HashMap::new();
        row.insert(
            "table_name".to_string(),
            Value::String("orders".to_string()),
        );
        row.insert("column_name".to_string(), Value::String("id".to_string()));
        row.insert(
            "data_type".to_string(),
            Value::String("character varying".to_string()),
        );
        row.insert("character_maximum_length".to_string(), Value::I64(64));
        row.insert("is_nullable".to_string(), Value::String("NO".to_string()));
        row.insert("is_pk".to_string(), Value::Bool(true));
        let mut conn = CannedRowsMockConn {
            backend: DbType::PostgreSQL,
            sqlite_master: Vec::new(),
            pragma: Vec::new(),
            info_schema: vec![row],
        };
        let tables = introspect(&mut conn).await.expect("introspect pg");
        assert_eq!(tables.len(), 1, "PG canned rows must produce one table");
        let id = tables[0].get_column("id").expect("id");
        assert!(id.primary_key, "PG is_pk=Bool(true) must be PK");
        assert_eq!(id.sql_type, "character varying(64)");
    }

    /// 杀 1121 `&& → ||` / `delete !`：char 长度拼接只对无括号字符类型生效
    #[test]
    fn test_group_rows_char_len_wrap_only_unparenthesized_char() {
        let mut varchar_row: Row = HashMap::new();
        varchar_row.insert("table_name".to_string(), Value::String("t".to_string()));
        varchar_row.insert("column_name".to_string(), Value::String("a".to_string()));
        varchar_row.insert(
            "data_type".to_string(),
            Value::String("varchar".to_string()),
        );
        varchar_row.insert("character_maximum_length".to_string(), Value::I64(64));
        varchar_row.insert("is_nullable".to_string(), Value::String("YES".to_string()));
        let tables = group_metadata_rows(vec![varchar_row], &["column_name"]).expect("varchar row");
        assert_eq!(tables[0].get_column("a").unwrap().sql_type, "varchar(64)");

        let mut decimal_row: Row = HashMap::new();
        decimal_row.insert("table_name".to_string(), Value::String("t".to_string()));
        decimal_row.insert("column_name".to_string(), Value::String("b".to_string()));
        decimal_row.insert(
            "data_type".to_string(),
            Value::String("decimal(10,2)".to_string()),
        );
        decimal_row.insert("character_maximum_length".to_string(), Value::I64(64));
        decimal_row.insert("is_nullable".to_string(), Value::String("YES".to_string()));
        let tables = group_metadata_rows(vec![decimal_row], &["column_name"]).expect("decimal row");
        // 非字符类型且已带括号：不得二次包裹
        assert_eq!(tables[0].get_column("b").unwrap().sql_type, "decimal(10,2)");
    }

    /// 杀 1131 `&& → ||`：nullable = IS_NULLABLE=YES 且非主键，两者缺一不可
    #[test]
    fn test_group_rows_nullable_requires_yes_and_not_pk() {
        let mk = |nullable: &str, key: Option<&str>| {
            let mut row: Row = HashMap::new();
            row.insert("table_name".to_string(), Value::String("t".to_string()));
            row.insert("column_name".to_string(), Value::String("c".to_string()));
            row.insert("column_type".to_string(), Value::String("int".to_string()));
            row.insert(
                "is_nullable".to_string(),
                Value::String(nullable.to_string()),
            );
            if let Some(k) = key {
                row.insert("column_key".to_string(), Value::String(k.to_string()));
            }
            row
        };
        // YES + 非 PK → nullable
        let t = group_metadata_rows(vec![mk("YES", Some("MUL"))], &["column_name"]).unwrap();
        assert!(
            t[0].get_column("c").unwrap().nullable,
            "YES+MUL must be nullable"
        );
        // NO → 不可空（|| 变异下会误判可空）
        let t = group_metadata_rows(vec![mk("NO", Some("MUL"))], &["column_name"]).unwrap();
        assert!(
            !t[0].get_column("c").unwrap().nullable,
            "NO must not be nullable"
        );
        // YES + PRI 主键 → 不可空（|| 变异下会误判可空）
        let t = group_metadata_rows(vec![mk("YES", Some("PRI"))], &["column_name"]).unwrap();
        assert!(
            !t[0].get_column("c").unwrap().nullable,
            "YES+PRI must not be nullable"
        );
        // PG 布尔臂：IS_PK Bool(false) → nullable；I64(0) → nullable
        let mut pg_row = mk("YES", None);
        pg_row.insert("is_pk".to_string(), Value::Bool(false));
        let t = group_metadata_rows(vec![pg_row], &["column_name"]).unwrap();
        assert!(t[0].get_column("c").unwrap().nullable);
        let mut pg_row0 = mk("YES", None);
        pg_row0.insert("is_pk".to_string(), Value::I64(0));
        let t = group_metadata_rows(vec![pg_row0], &["column_name"]).unwrap();
        assert!(t[0].get_column("c").unwrap().nullable);
    }
}
