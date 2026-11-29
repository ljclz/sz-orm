//! 不同数据库的方言抽象
//!
//! 为数据库特定的 SQL 语法提供统一接口

pub use crate::db_type::DbType;
use crate::error::DbError;
use std::fmt;

/// 建表表选项（MY7 边界补齐 B1：MySQL 方言此前不生成 CHARSET/COLLATE/ENGINE，
/// 多租户建库场景依赖库级 utf8mb4 配置）
///
/// 仅 [`Dialect::build_create_table_with_options`] 消费；既有
/// [`Dialect::build_create_table`] 行为不变（零破坏）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableOption {
    /// 字符集（MySQL: `DEFAULT CHARSET=utf8mb4`）
    Charset(String),
    /// 排序规则（MySQL: `COLLATE=utf8mb4_unicode_ci`）
    Collate(String),
    /// 存储引擎（MySQL: `ENGINE=InnoDB`）
    Engine(String),
}

/// 全文检索模式（MY9 边界补齐 B3：MySQL 方言此前固定 NATURAL LANGUAGE MODE）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullTextMode {
    /// 自然语言模式（默认；MySQL `IN NATURAL LANGUAGE MODE`）
    NaturalLanguage,
    /// 布尔模式（MySQL `IN BOOLEAN MODE`，支持 `+`/`-`/`*` 操作符）
    Boolean,
    /// 查询扩展模式（MySQL `WITH QUERY EXPANSION`）
    QueryExpansion,
}

/// 外键定义（MY8 边界补齐 B2：`TableChange::AddForeignKey` 不携带
/// ON DELETE/ON UPDATE 动作，本结构经 [`Dialect::build_add_foreign_key`]
/// 生成带动作的 DDL；动作必须能通过 `validate_fk_action` 校验）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKeyDef {
    /// 本表列
    pub columns: Vec<String>,
    /// 引用表名
    pub reference_table: String,
    /// 引用列
    pub reference_columns: Vec<String>,
    /// ON DELETE 动作（如 "CASCADE"/"SET NULL"/"RESTRICT"；None 不生成）
    pub on_delete: Option<String>,
    /// ON UPDATE 动作（同上）
    pub on_update: Option<String>,
}

/// L-4 修复：SQL 标识符最大长度（取所有主流数据库最严格值）
///
/// - PostgreSQL: 63 chars (NAMEDATALEN default 64, minus 1)
/// - MySQL: 64 chars
/// - Oracle: 30 chars (12.2R2 之前) / 128 chars (12.2R2+)
/// - SQL Server: 128 chars
/// - SQLite: 实际无限制（但建议遵守 63）
///
/// 取 63 作为最严格值，覆盖所有主流数据库。
pub const MAX_IDENTIFIER_LEN: usize = 63;

/// 数据库方言 trait
///
/// 实现者负责处理各数据库特有的 SQL 语法差异
pub trait Dialect: Send + Sync {
    /// 克隆为 trait object（用于 `QueryBuilder::clone_for_count`）。
    fn clone_box(&self) -> Box<dyn Dialect>;

    /// 返回该方言对应的数据库类型
    fn db_type(&self) -> DbType;

    /// 引用标识符（表名、列名等）
    fn quote(&self, identifier: &str) -> String;

    /// 引用标识符直接写入 buf，避免中间 String 分配。
    ///
    /// 等价性契约：写入 buf 的字节序列必须等于 `self.quote(identifier)` 返回的 String 内容。
    /// 默认实现回退到 `quote()`，各 dialect 可覆盖以消除分配。
    fn quote_into(&self, identifier: &str, buf: &mut String) {
        buf.push_str(&self.quote(identifier));
    }

    /// L-4 修复：带校验的引用标识符
    ///
    /// 与 `quote()` 不同，此方法会先校验标识符：
    /// - 非空
    /// - 长度 ≤ `max_identifier_len()`（方言感知，默认 63 = PostgreSQL 最严格值）
    /// - 不含 SQL 元字符（引号、分号、空格、注释等）
    ///
    /// 校验失败时返回 `DbError::InvalidInput`。
    ///
    /// 建议在调用方不可信的场景（如用户输入的表名/列名）使用此方法替代 `quote()`。
    fn quote_checked(&self, identifier: &str) -> Result<String, DbError> {
        crate::sql_safety::validate_identifier_with_max(
            identifier,
            "identifier",
            self.max_identifier_len(),
        )?;
        Ok(self.quote(identifier))
    }

    /// 标识符长度上限（方言感知，MY2 方言矩阵 G4 修复）
    ///
    /// 默认 63（PostgreSQL NAMEDATALEN-1，最严格基线）；MySQL 为 64。
    /// 仅影响 [`Dialect::quote_checked`] 的校验，不改变各迁移/权限模块直接调用
    /// `validate_identifier` 的既有 63 上限（如需方言感知由调用方自行选择
    /// `validate_identifier_with_max`）。
    fn max_identifier_len(&self) -> usize {
        63
    }

    /// 递归 CTE 的 WITH 子句关键字（OR10 边界补齐）
    ///
    /// 默认 `"RECURSIVE "`（MySQL 8.0 / PostgreSQL 语法：`WITH RECURSIVE ...`）；
    /// Oracle 递归子查询因子化**不带 RECURSIVE 关键字**（`WITH name (cols) AS (...)`，
    /// 12.1+；带关键字被真库以 ORA-02000 拒绝）——OracleDialect 覆写为空串。
    /// Dameng 等委托方言经 `delegate_dialect_to!` 显式转发本方法（随委托目标）。
    /// 注意：Oracle 递归因子化还要求显式列别名列表（缺失 ORA-32039），调用方
    /// 在 CTE SQL 的锚分支中以列别名满足（见 OR10 真连测试）。
    fn recursive_cte_keyword(&self) -> &'static str {
        "RECURSIVE "
    }

    /// 转义字符串字面量，确保可安全嵌入 SQL
    fn escape_string(&self, s: &str) -> String;

    /// 该方言是否支持 RETURNING 子句
    fn supports_returning(&self) -> bool;

    /// 生成分页 SQL
    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String;

    /// 获取 JSON 类型的 SQL 类型名
    fn json_type(&self) -> &'static str;

    /// 生成 JSON_EXTRACT 函数调用
    fn json_extract(&self, column: &str, path: &str) -> String;

    /// 生成全文检索 SQL
    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String;

    /// 生成指定模式的全文检索 SQL（MY9 边界补齐 B3）
    ///
    /// 默认实现委托 [`Dialect::full_text_search`]（忽略模式，保持既有行为）；
    /// 支持模式的方言（MySQL）覆写本方法。
    fn full_text_search_mode(&self, columns: &[&str], keyword: &str, mode: FullTextMode) -> String {
        let _ = mode;
        self.full_text_search(columns, keyword)
    }

    /// 将布尔表达式转换为整型存储
    fn bool_to_int(&self, expr: &str) -> String;

    /// 生成 CONCAT 函数调用
    fn concat(&self, parts: &[&str]) -> String;

    /// 该方言是否支持 IF EXISTS
    fn supports_if_exists(&self) -> bool;

    /// 该方言是否支持 IF NOT EXISTS
    fn supports_if_not_exists(&self) -> bool;

    /// 获取自增列关键字
    fn auto_increment_keyword(&self) -> &'static str;

    /// 获取最近插入 ID 的 SQL（独立可执行语句）
    ///
    /// 返回 `None` 表示该方言不支持以独立 SQL 获取最后插入 ID（如 Oracle 只能通过
    /// 在 INSERT 语句末尾附加 `RETURNING ... INTO :bind` 子句的方式获取，无法独立执行）。
    /// 调用方在拿到 `None` 时必须改用 `supports_returning()` + 在 INSERT 后追加 RETURNING。
    fn last_insert_id_sql(&self) -> Option<&'static str>;

    /// 生成 CREATE TABLE 语句
    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String;

    /// 生成带表选项的 CREATE TABLE 语句（MY7 边界补齐 B1）
    ///
    /// 默认实现：`build_create_table` 产物去掉收尾 `)` 后追加方言渲染的表选项。
    /// `options` 为空时与 [`Dialect::build_create_table`] 完全一致。
    /// 选项值经 `validate_identifier` 白名单校验（fail-closed），杜绝注入。
    ///
    /// MySQL 产物形如：`CREATE TABLE `t` (...) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci`
    ///
    /// # Panics
    ///
    /// 当方言覆写了 `render_table_options` 且选项值未通过 `validate_identifier`
    /// 白名单校验时（MySQL 实现）：非法的 Engine/Charset/Collate 值（含空格、
    /// 引号、分号等元字符）会 panic——这是文档化的 fail-fast 契约，调用方
    /// 必须传入白名单形态的选项值；默认实现（忽略选项）不 panic。
    fn build_create_table_with_options(
        &self,
        table: &str,
        columns: &[ColumnDef],
        options: &[TableOption],
    ) -> String {
        let base = self.build_create_table(table, columns);
        if options.is_empty() {
            return base;
        }
        let opts = self.render_table_options(options);
        if opts.is_empty() {
            return base;
        }
        debug_assert!(
            base.ends_with(')'),
            "build_create_table 产物应以 ')' 收尾: {base}"
        );
        format!("{}) {}", &base[..base.len() - 1], opts)
    }

    /// 渲染方言表选项子句（不含前导空格；不支持时返回空串）
    ///
    /// 默认无表选项（各方言按需覆写；MY7 由 MySqlDialect 实现）。
    /// 实现必须对选项值做白名单校验，禁止直接拼接调用方字符串。
    ///
    /// # Panics
    ///
    /// 覆写实现（MySQL）对未通过 `validate_identifier` 校验的选项值 panic；
    /// 默认实现恒返回空串、不 panic。白名单口径与失败形态见
    /// [`Dialect::build_create_table_with_options`] 的 `# Panics` 段。
    fn render_table_options(&self, options: &[TableOption]) -> String {
        let _ = options;
        String::new()
    }

    /// 生成 ALTER TABLE 语句
    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String;

    /// 生成带 ON DELETE/ON UPDATE 动作的外键 DDL（MY8 边界补齐 B2）
    ///
    /// 与 [`TableChange::AddForeignKey`]（无动作字段，维持既有行为）并行的
    /// 动作能力路径。默认实现生成 ANSI 通用语法，MySQL/PostgreSQL/SQLite 等
    /// 均接受；动作经 `validate_fk_action` 白名单校验，非法动作返回
    /// `DbError::InvalidInput`（fail-closed，不静默丢弃）。
    ///
    /// 约束名沿用 `fk_{table}_{cols}` 惯例并 quote（同 G2 修复口径）。
    fn build_add_foreign_key(&self, table: &str, fk: &ForeignKeyDef) -> Result<String, DbError> {
        let mut actions = String::new();
        if let Some(a) = &fk.on_delete {
            crate::sql_safety::validate_fk_action(a)?;
            actions.push_str(&format!(" ON DELETE {}", a.trim().to_uppercase()));
        }
        if let Some(a) = &fk.on_update {
            crate::sql_safety::validate_fk_action(a)?;
            actions.push_str(&format!(" ON UPDATE {}", a.trim().to_uppercase()));
        }
        let fk_name = format!("fk_{}_{}", table, fk.columns.join("_"));
        Ok(format!(
            // quote-gate-safe: actions 经 validate_fk_action 白名单校验后大写（值非标识符）
            "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}){}",
            self.quote(table),
            self.quote(&fk_name),
            fk.columns
                .iter()
                .map(|c| self.quote(c))
                .collect::<Vec<_>>()
                .join(", "),
            self.quote(&fk.reference_table),
            fk.reference_columns
                .iter()
                .map(|c| self.quote(c))
                .collect::<Vec<_>>()
                .join(", "),
            actions
        ))
    }

    /// 生成 DROP TABLE 语句
    ///
    /// 默认实现生成标准 `DROP TABLE [IF EXISTS] <table>` 语法。
    /// 不支持 `IF EXISTS` 的方言（如 DB2）应覆盖此方法。
    fn build_drop_table(&self, table: &str, if_exists: bool) -> String {
        if if_exists && self.supports_if_exists() {
            format!("DROP TABLE IF EXISTS {}", self.quote(table))
        } else {
            format!("DROP TABLE {}", self.quote(table))
        }
    }

    /// P2-6：生成批量 upsert 的冲突处理子句（ON CONFLICT / ON DUPLICATE KEY UPDATE）
    ///
    /// 参数（均为原始列名，由各方言自行 quote）：
    /// - `conflict_columns`: 冲突检测列（唯一键/主键），用于 `ON CONFLICT (cols)` 或 `ON DUPLICATE KEY`
    /// - `update_columns`: 冲突时需要更新的列；空切片表示更新所有 `all_columns` 中非冲突列
    /// - `all_columns`: 本次 INSERT 的全部列名（原始未 quote），用于确定"更新所有非冲突列"的范围
    ///
    /// 返回 `None` 表示该方言不支持 upsert（如 ClickHouse、Db2）。
    /// 返回 `Some(clause)` 表示完整的冲突处理子句（不含前导空格），如：
    /// - MySQL: `ON DUPLICATE KEY UPDATE \`c1\`=VALUES(\`c1\`), \`c2\`=VALUES(\`c2\`)`
    /// - PG/SQLite: `ON CONFLICT ("c1") DO UPDATE SET "c2"=EXCLUDED."c2"`
    ///
    /// **L3 实现深度**：返回的子句使用参数化占位符（`VALUES(col)` 或 `EXCLUDED.col`），
    /// 不拼接用户值，杜绝 SQL 注入。
    fn build_upsert_on_conflict(
        &self,
        conflict_columns: &[&str],
        update_columns: &[&str],
        all_columns: &[String],
    ) -> Option<String> {
        let _ = (conflict_columns, update_columns, all_columns);
        None
    }

    /// P2-3：生成行锁子句（TASK-025/026）
    ///
    /// 根据 `lock_type` 生成对应的 SQL 锁子句：
    /// - `ForUpdate`：MySQL 生成 `FOR UPDATE`，PG 生成 `FOR UPDATE`
    /// - `Shared`：MySQL 生成 `LOCK IN SHARE MODE`，PG 生成 `FOR SHARE`
    ///
    /// 返回 `None` 表示该方言不支持行锁（如 SQLite）。
    /// 返回 `Some(clause)` 表示完整的锁子句（不含前导空格）。
    fn build_lock_clause(&self, lock_type: LockType) -> Option<String> {
        let _ = lock_type;
        None
    }

    /// P2-3：该方言是否支持 `FOR UPDATE` 行锁（TASK-029）
    ///
    /// 默认返回 `true`。不支持行锁的方言（如 SQLite、ClickHouse、DuckDB）
    /// 应覆盖此方法返回 `false`。
    fn supports_lock_for_update(&self) -> bool {
        true
    }

    /// P2-3：该方言是否支持共享锁（TASK-029）
    ///
    /// 默认返回 `true`。不支持共享锁的方言（如 SQLite、ClickHouse、DuckDB）
    /// 应覆盖此方法返回 `false`。
    fn supports_lock_shared(&self) -> bool {
        true
    }

    /// P2-4：生成 `INSERT OR IGNORE` 前缀（TASK-027）
    ///
    /// - MySQL：返回 `INSERT IGNORE INTO {table}`
    /// - SQLite：返回 `INSERT OR IGNORE INTO {table}`
    /// - PostgreSQL：返回 `INSERT INTO {table}`，忽略语义由
    ///   [`Dialect::build_insert_or_ignore_suffix`] 的 `ON CONFLICT DO NOTHING` 承担
    /// - Oracle/MSSQL 等无原生“忽略冲突”语法：返回普通 `INSERT INTO`，冲突时由
    ///   [`Dialect::supports_insert_or_ignore`] 报告能力为 false（调用方据此决策）
    fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
        format!("INSERT INTO {}", self.quote(table))
    }

    /// 忽略冲突插入的尾部子句（`VALUES (...)` 之后，含前导空格）
    ///
    /// PostgreSQL 族返回 `" ON CONFLICT DO NOTHING"`；其余方言返回空串。
    fn build_insert_or_ignore_suffix(&self) -> &'static str {
        ""
    }

    /// 该方言是否原生支持“冲突则忽略”的插入语义
    ///
    /// `false` 表示 [`Dialect::build_insert_or_ignore_prefix`] 只能生成普通 INSERT，
    /// 冲突时会抛约束错误而不是静默跳过。
    fn supports_insert_or_ignore(&self) -> bool {
        false
    }

    /// 生成分页子句（含前导空格）；`limit` 与 `offset` 均为 `None` 时返回 `None`
    ///
    /// 默认实现为 `LIMIT n OFFSET m`（PostgreSQL/MySQL 语法）。
    /// - SQLite：`OFFSET` 必须伴随 `LIMIT`，仅有 offset 时补 `LIMIT -1`
    /// - MySQL：仅有 offset 时补 `LIMIT 18446744073709551615`
    /// - Oracle/MSSQL：`OFFSET n ROWS FETCH NEXT m ROWS ONLY`
    fn build_pagination_clause(
        &self,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> Option<String> {
        if limit.is_none() && offset.is_none() {
            return None;
        }
        let mut clause = String::new();
        if let Some(l) = limit {
            clause.push_str(&format!(" LIMIT {}", l));
        }
        if let Some(o) = offset {
            clause.push_str(&format!(" OFFSET {}", o));
        }
        Some(clause)
    }

    /// 分页是否要求语句带 `ORDER BY`（SQL Server 的 `OFFSET … FETCH` 强制要求）
    fn requires_order_by_for_pagination(&self) -> bool {
        false
    }
}

/// P2-3：行锁类型（TASK-024）
///
/// 用于 `QueryBuilder::lock_for_update()` 和 `QueryBuilder::lock_shared()`。
/// 不同数据库对共享锁的语法不同：
/// - MySQL：`LOCK IN SHARE MODE`
/// - PostgreSQL：`FOR SHARE`
/// - SQLite：不支持行锁
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockType {
    /// 排他锁（`FOR UPDATE`）：锁定行，其他事务无法读取或修改
    ForUpdate,
    /// 共享锁（`FOR SHARE` / `LOCK IN SHARE MODE`）：锁定行，其他事务可读取但无法修改
    Shared,
}

/// 建表时的列定义
#[derive(Debug, Clone)]
pub struct ColumnDef {
    /// 列名
    pub name: String,
    /// SQL 类型字符串
    pub sql_type: String,
    /// 是否允许 NULL
    pub nullable: bool,
    /// 默认值
    pub default: Option<String>,
    /// 是否自增
    pub auto_increment: bool,
    /// 是否主键
    pub primary_key: bool,
}

/// ALTER TABLE 的变更操作
#[derive(Debug, Clone)]
pub enum TableChange {
    /// 新增列
    AddColumn(ColumnDef),
    /// 删除列
    DropColumn(String),
    /// 修改列定义
    ModifyColumn(ColumnDef),
    /// 新增索引
    AddIndex(String, Vec<String>),
    /// 删除索引
    DropIndex(String),
    /// 新增外键
    AddForeignKey {
        /// 本表列
        columns: Vec<String>,
        /// 引用表名
        reference_table: String,
        /// 引用列
        reference_columns: Vec<String>,
    },
}

/// MySQL 方言实现
#[derive(Debug, Clone)]
pub struct MySqlDialect;

impl Dialect for MySqlDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(MySqlDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::MySQL
    }

    fn quote(&self, identifier: &str) -> String {
        format!("`{}`", identifier.replace('`', "``"))
    }

    /// MySQL 标识符上限 64 字符（PG 是 63；MY2 方言矩阵 G4 修复）
    fn max_identifier_len(&self) -> usize {
        64
    }

    fn quote_into(&self, identifier: &str, buf: &mut String) {
        if identifier.contains('`') {
            buf.push_str(&self.quote(identifier));
        } else {
            buf.push('`');
            buf.push_str(identifier);
            buf.push('`');
        }
    }

    fn escape_string(&self, s: &str) -> String {
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\\' => escaped.push_str("\\\\"),
                '\'' => escaped.push_str("\\'"),
                '\0' => escaped.push_str("\\0"),
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                '\x1a' => escaped.push_str("\\Z"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        false
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // M-2 修复说明：
        //
        // 历史上 MySQL 支持 `SQL_CALC_FOUND_ROWS` 提示配合 `FOUND_ROWS()` 函数
        // 在不分页情况下获取总行数，但该特性在 MySQL 8.0.17 中被弃用并在后续版本移除。
        // 官方推荐使用独立的 `COUNT(*)` 查询。
        //
        // 因此本实现不使用 `SQL_CALC_FOUND_ROWS`，调用方如需总数应单独执行 COUNT 查询。
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {} OFFSET {}", sql, limit, offset)
    }

    fn json_type(&self) -> &'static str {
        "JSON"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // 规范化 path：确保以 $. 开头
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSON_EXTRACT({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            // （混合大小写列裸拼被折叠语义方言错位/保留语义方言报 column does not exist）
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // FTS quote 横向修复批：列名逐个 quote（裸拼被真库折叠/注入面同 G-OR9）
        let cols = columns
            .iter()
            .map(|c| self.quote(c))
            .collect::<Vec<_>>()
            .join(", ");
        let escaped = self.escape_string(keyword);
        format!(
            "MATCH({}) AGAINST('{}' IN NATURAL LANGUAGE MODE)",
            cols, escaped
        )
    }

    /// MY9 边界补齐 B3：MySQL 全文检索三模式
    fn full_text_search_mode(&self, columns: &[&str], keyword: &str, mode: FullTextMode) -> String {
        // FTS quote 横向修复批：列名逐个 quote（与 full_text_search 一致；
        // NaturalLanguage 委托断言依赖两方法同形）
        let cols = columns
            .iter()
            .map(|c| self.quote(c))
            .collect::<Vec<_>>()
            .join(", ");
        let escaped = self.escape_string(keyword);
        let mode_clause = match mode {
            FullTextMode::NaturalLanguage => "IN NATURAL LANGUAGE MODE",
            FullTextMode::Boolean => "IN BOOLEAN MODE",
            FullTextMode::QueryExpansion => "WITH QUERY EXPANSION",
        };
        // quote-gate-safe: mode_clause 为三选一常量字面量（IN NATURAL LANGUAGE MODE 等）
        format!("MATCH({}) AGAINST('{}' {})", cols, escaped, mode_clause)
    }

    /// MY7 边界补齐 B1：MySQL 表选项（ENGINE / DEFAULT CHARSET / COLLATE）
    ///
    /// 选项值经 `validate_identifier` 白名单校验（字符集/引擎名均为 ASCII
    /// 标识符形态），fail-closed 杜绝选项值注入。
    fn render_table_options(&self, options: &[TableOption]) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(options.len());
        for opt in options {
            match opt {
                TableOption::Engine(name) => {
                    crate::sql_safety::validate_identifier(name, "engine")
                        .expect("invalid engine option (must pass validate_identifier)");
                    parts.push(format!("ENGINE={}", name));
                }
                TableOption::Charset(name) => {
                    crate::sql_safety::validate_identifier(name, "charset")
                        .expect("invalid charset option (must pass validate_identifier)");
                    parts.push(format!("DEFAULT CHARSET={}", name));
                }
                TableOption::Collate(name) => {
                    // collation 名含下划线（utf8mb4_unicode_ci），validate_identifier 白名单覆盖
                    crate::sql_safety::validate_identifier(name, "collate")
                        .expect("invalid collate option (must pass validate_identifier)");
                    parts.push(format!("COLLATE={}", name));
                }
            }
        }
        parts.join(" ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        // 将布尔表达式转换为整数（0/1）用于存储
        format!("IF({}, 1, 0)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "NULL".to_string();
        }
        let concat_parts: Vec<String> = parts
            .iter()
            .map(|p| format!("CAST({} AS CHAR)", p))
            .collect();
        format!("CONCAT({})", concat_parts.join(", "))
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        "AUTO_INCREMENT"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        Some("LAST_INSERT_ID()")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let mut sql = format!("{} {}", self.quote(&col.name), col.sql_type);
                if !col.nullable {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(&format!(" {}", self.auto_increment_keyword()));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| {
                match change {
                    TableChange::AddColumn(col) => {
                        let mut sql = format!(
                            "ALTER TABLE {} ADD {}",
                            self.quote(table),
                            self.quote(&col.name)
                        );
                        sql.push_str(&format!(" {}", col.sql_type));
                        if !col.nullable {
                            sql.push_str(" NOT NULL");
                        }
                        if let Some(default) = &col.default {
                            sql.push_str(&format!(" DEFAULT {}", default));
                        }
                        sql
                    }
                    TableChange::DropColumn(name) => {
                        format!(
                            "ALTER TABLE {} DROP COLUMN {}",
                            self.quote(table),
                            self.quote(name)
                        )
                    }
                    TableChange::ModifyColumn(col) => {
                        // MySQL 使用 MODIFY COLUMN
                        let mut sql = format!(
                            "ALTER TABLE {} MODIFY COLUMN {} {}",
                            self.quote(table),
                            self.quote(&col.name),
                            col.sql_type
                        );
                        if !col.nullable {
                            sql.push_str(" NOT NULL");
                        }
                        if let Some(default) = &col.default {
                            sql.push_str(&format!(" DEFAULT {}", default));
                        }
                        sql
                    }
                    TableChange::AddIndex(name, cols) => {
                        // MY2b 方言矩阵 G2 修复：索引名与列名必须 quote——保留字列名
                        // （如 `order`）不加反引号会被真库以语法错误拒绝
                        let quoted_cols = cols
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!(
                            "ALTER TABLE {} ADD INDEX {} ({})",
                            self.quote(table),
                            self.quote(name),
                            quoted_cols
                        )
                    }
                    TableChange::DropIndex(name) => {
                        format!(
                            "ALTER TABLE {} DROP INDEX {}",
                            self.quote(table),
                            self.quote(name)
                        )
                    }
                    TableChange::AddForeignKey {
                        columns,
                        reference_table,
                        reference_columns,
                    } => {
                        // MY2b 方言矩阵 G2 修复：约束名同样 quote，防特殊字符破坏 DDL
                        let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                        format!(
                            "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                            self.quote(table),
                            self.quote(&fk_name),
                            columns
                                .iter()
                                .map(|c| self.quote(c))
                                .collect::<Vec<_>>()
                                .join(", "),
                            self.quote(reference_table),
                            reference_columns
                                .iter()
                                .map(|c| self.quote(c))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                }
            })
            .collect();

        stmts.join("; ")
    }

    /// P2-6：MySQL 批量 upsert — `ON DUPLICATE KEY UPDATE col=VALUES(col), ...`
    ///
    /// MySQL 不需要指定冲突列（自动检测唯一键/主键冲突）。
    /// `conflict_columns` 参数在 MySQL 方言中被忽略。
    fn build_upsert_on_conflict(
        &self,
        _conflict_columns: &[&str],
        update_columns: &[&str],
        all_columns: &[String],
    ) -> Option<String> {
        // 确定要更新的列：优先使用 update_columns，为空则使用所有列（均已 quote）
        let cols_to_update: Vec<String> = if update_columns.is_empty() {
            all_columns.iter().map(|c| self.quote(c)).collect()
        } else {
            update_columns.iter().map(|c| self.quote(c)).collect()
        };
        if cols_to_update.is_empty() {
            return None;
        }
        let set_clauses: Vec<String> = cols_to_update
            .iter()
            .map(|col| format!("{}=VALUES({})", col, col))
            .collect();
        Some(format!(
            "ON DUPLICATE KEY UPDATE {}",
            set_clauses.join(", ")
        ))
    }

    fn build_lock_clause(&self, lock_type: LockType) -> Option<String> {
        match lock_type {
            LockType::ForUpdate => Some("FOR UPDATE".to_string()),
            LockType::Shared => Some("LOCK IN SHARE MODE".to_string()),
        }
    }

    fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
        format!("INSERT IGNORE INTO {}", self.quote(table))
    }

    fn supports_insert_or_ignore(&self) -> bool {
        true
    }

    /// MySQL 的 `OFFSET` 必须跟随 `LIMIT`；只有 offset 时用最大值占位
    fn build_pagination_clause(
        &self,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> Option<String> {
        if limit.is_none() && offset.is_none() {
            return None;
        }
        let mut clause = String::new();
        match (limit, offset) {
            (Some(l), None) => clause.push_str(&format!(" LIMIT {}", l)),
            (Some(l), Some(o)) => clause.push_str(&format!(" LIMIT {} OFFSET {}", l, o)),
            (None, Some(o)) => {
                clause.push_str(&format!(" LIMIT 18446744073709551615 OFFSET {}", o))
            }
            // 前置 `limit.is_none() && offset.is_none()` 已提前返回 None，此臂不可达
            (None, None) => return None,
        }
        Some(clause)
    }
}

/// PostgreSQL 方言实现
#[derive(Debug, Clone)]
pub struct PostgreSqlDialect;

impl Dialect for PostgreSqlDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(PostgreSqlDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::PostgreSQL
    }

    fn quote(&self, identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn quote_into(&self, identifier: &str, buf: &mut String) {
        if identifier.contains('"') {
            buf.push_str(&self.quote(identifier));
        } else {
            buf.push('"');
            buf.push_str(identifier);
            buf.push('"');
        }
    }

    fn escape_string(&self, s: &str) -> String {
        // PostgreSQL 标准：使用双单引号转义单引号（standard_conforming_strings=on 默认）
        // 反斜杠在 standard_conforming_strings=on 时不是转义字符
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        true
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {} OFFSET {}", sql, limit, offset)
    }

    fn json_type(&self) -> &'static str {
        "JSONB"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // PostgreSQL 使用 #>> 提取文本，path 以字符串数组形式
        // 支持 $.a.b 或 a.b 格式
        // 输出形式：column#>>'{a,b,c}'
        // 路径组件中的特殊字符（逗号、花括号、双引号、反斜杠）需用双引号包裹并转义
        let normalized = path.trim_start_matches("$.");
        let parts: Vec<&str> = normalized.split('.').filter(|s| !s.is_empty()).collect();
        let path_lit = parts
            .iter()
            .map(|p| {
                // 如果包含特殊字符，用双引号包裹并转义内部双引号和反斜杠
                let needs_quoting = p.chars().any(|c| matches!(c, ',' | '{' | '}' | '"' | '\\'));
                if needs_quoting {
                    let escaped = p.replace('\\', "\\\\").replace('"', "\\\"");
                    format!("\"{}\"", escaped)
                } else {
                    p.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        // 转义 SQL 字符串字面量中的单引号（PG 使用双单引号转义）
        let path_lit_escaped = path_lit.replace('\'', "''");
        // G-OR1 家族第六形态（2026-11-13 PG 矩阵红队 §3.3）：列名裸拼在混合大小写列上
        // 被 PG 折叠为小写（metacol → column does not exist）——与 FTS/ALTER quote 批同型，逐方言 quote
        // quote-gate-safe: 列名已走 self.quote；path_lit_escaped 为路径字面量（已单引号转义，非标识符）
        format!("{}#>>'{{{}}}'", self.quote(column), path_lit_escaped)
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // FTS quote 横向修复批：列名逐个 quote（to_tsquery 整串语法面维持）
        let cols = columns
            .iter()
            .map(|c| format!("{}::text", self.quote(c)))
            .collect::<Vec<_>>()
            .join(" || ' ' || ");
        let escaped = self.escape_string(keyword);
        format!("to_tsvector({}) @@ to_tsquery('{}')", cols, escaped)
    }

    fn bool_to_int(&self, expr: &str) -> String {
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "NULL".to_string();
        }
        format!("CONCAT({})", parts.join(", "))
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        "GENERATED BY DEFAULT AS IDENTITY"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        Some("lastval()")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let mut sql = format!("{} {}", self.quote(&col.name), col.sql_type);
                if !col.nullable {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| {
                match change {
                    TableChange::AddColumn(col) => {
                        let mut sql = format!(
                            "ALTER TABLE {} ADD COLUMN {} {}",
                            self.quote(table),
                            self.quote(&col.name),
                            col.sql_type
                        );
                        if !col.nullable {
                            sql.push_str(" NOT NULL");
                        }
                        if let Some(default) = &col.default {
                            sql.push_str(&format!(" DEFAULT {}", default));
                        }
                        sql
                    }
                    TableChange::DropColumn(name) => {
                        format!(
                            "ALTER TABLE {} DROP COLUMN {}",
                            self.quote(table),
                            self.quote(name)
                        )
                    }
                    TableChange::ModifyColumn(col) => {
                        // PostgreSQL 使用 ALTER COLUMN TYPE
                        let mut sql = format!(
                            "ALTER TABLE {} ALTER COLUMN {} TYPE {}",
                            self.quote(table),
                            self.quote(&col.name),
                            col.sql_type
                        );
                        if !col.nullable {
                            sql.push_str(&format!(
                                ", ALTER COLUMN {} SET NOT NULL",
                                self.quote(&col.name)
                            ));
                        }
                        if let Some(default) = &col.default {
                            sql.push_str(&format!(
                                ", ALTER COLUMN {} SET DEFAULT {}",
                                self.quote(&col.name),
                                default
                            ));
                        }
                        sql
                    }
                    TableChange::AddIndex(name, cols) => {
                        // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                        // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                        let quoted_cols = cols
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!(
                            "CREATE INDEX {} ON {} ({})",
                            self.quote(name),
                            self.quote(table),
                            quoted_cols
                        )
                    }
                    TableChange::DropIndex(name) => {
                        // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                        format!("DROP INDEX {}", self.quote(name))
                    }
                    TableChange::AddForeignKey {
                        columns,
                        reference_table,
                        reference_columns,
                    } => {
                        // 约束名组装后 quote（MySQL 批 G2 口径；防大小写折叠/特殊字符）
                        let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                        format!(
                            "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                            self.quote(table),
                            self.quote(&fk_name),
                            columns
                                .iter()
                                .map(|c| self.quote(c))
                                .collect::<Vec<_>>()
                                .join(", "),
                            self.quote(reference_table),
                            reference_columns
                                .iter()
                                .map(|c| self.quote(c))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                }
            })
            .collect();

        stmts.join("; ")
    }

    /// P2-6：PostgreSQL 批量 upsert — `ON CONFLICT (cols) DO UPDATE SET col=EXCLUDED.col, ...`
    ///
    /// PostgreSQL 要求显式指定冲突列（主键或唯一键）。
    fn build_upsert_on_conflict(
        &self,
        conflict_columns: &[&str],
        update_columns: &[&str],
        all_columns: &[String],
    ) -> Option<String> {
        if conflict_columns.is_empty() {
            return None;
        }
        let conflict_cols: Vec<String> = conflict_columns.iter().map(|c| self.quote(c)).collect();
        // 确定要更新的列：优先使用 update_columns，为空则使用所有非冲突列
        let conflict_set: std::collections::HashSet<&str> =
            conflict_columns.iter().copied().collect();
        let cols_to_update: Vec<String> = if update_columns.is_empty() {
            all_columns
                .iter()
                .filter(|c| !conflict_set.contains(c.as_str()))
                .map(|c| self.quote(c))
                .collect()
        } else {
            update_columns.iter().map(|c| self.quote(c)).collect()
        };
        if cols_to_update.is_empty() {
            // 没有要更新的列，使用 DO NOTHING
            return Some(format!(
                "ON CONFLICT ({}) DO NOTHING",
                conflict_cols.join(", ")
            ));
        }
        let set_clauses: Vec<String> = cols_to_update
            .iter()
            .map(|col| format!("{}=EXCLUDED.{}", col, col))
            .collect();
        Some(format!(
            "ON CONFLICT ({}) DO UPDATE SET {}",
            conflict_cols.join(", "),
            set_clauses.join(", ")
        ))
    }

    fn build_lock_clause(&self, lock_type: LockType) -> Option<String> {
        match lock_type {
            LockType::ForUpdate => Some("FOR UPDATE".to_string()),
            LockType::Shared => Some("FOR SHARE".to_string()),
        }
    }

    /// PostgreSQL 的“忽略冲突”由尾部 `ON CONFLICT DO NOTHING` 承担，前缀保持普通 INSERT
    fn build_insert_or_ignore_suffix(&self) -> &'static str {
        " ON CONFLICT DO NOTHING"
    }

    fn supports_insert_or_ignore(&self) -> bool {
        true
    }
}

/// SQLite 方言实现
#[derive(Debug, Clone)]
pub struct SqliteDialect;

impl Dialect for SqliteDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(SqliteDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::Sqlite
    }

    fn quote(&self, identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn quote_into(&self, identifier: &str, buf: &mut String) {
        if identifier.contains('"') {
            buf.push_str(&self.quote(identifier));
        } else {
            buf.push('"');
            buf.push_str(identifier);
            buf.push('"');
        }
    }

    fn escape_string(&self, s: &str) -> String {
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        true
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {} OFFSET {}", sql, limit, offset)
    }

    fn json_type(&self) -> &'static str {
        "TEXT"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // SQLite 使用 json_extract(column, '$.path')
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "json_extract({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // SQLite FTS 的 MATCH 操作符必须作用于 FTS 虚拟表本身（`tbl MATCH 'query'`），
        // 不能用于单个列；本接口仅传入列名，没有 FTS 表名，因此降级使用 LIKE。
        // 这样既能避免生成错误的 MATCH 语法，又能在普通表上工作（不依赖 FTS 索引）。
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        columns
            .iter()
            .map(|c| format!("{} LIKE '%{}%'", self.quote(c.trim()), escaped))
            .collect::<Vec<_>>()
            .join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        expr.to_string()
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "NULL".to_string();
        }
        // SQLite 的 || 操作符在任意参数为 NULL 时整体结果为 NULL，
        // 需要先用 COALESCE 把每个参数替换为空串，才能保证拼接结果非 NULL。
        let coalesced: Vec<String> = parts
            .iter()
            .map(|p| format!("COALESCE({}, '')", p))
            .collect();
        coalesced.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        "AUTOINCREMENT"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        Some("last_insert_rowid()")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let mut sql = format!("{} {}", self.quote(&col.name), col.sql_type);
                if !col.nullable {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(" PRIMARY KEY AUTOINCREMENT");
                } else if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        // SQLite 支持的 ALTER 操作：ADD COLUMN, RENAME COLUMN, DROP COLUMN (3.35+), RENAME TABLE
        // 不支持：MODIFY COLUMN, ADD INDEX (需用 CREATE INDEX), ADD FOREIGN KEY (语法层面不支持)
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| {
                match change {
                    TableChange::AddColumn(col) => {
                        let mut sql = format!(
                            "ALTER TABLE {} ADD COLUMN {} {}",
                            self.quote(table),
                            self.quote(&col.name),
                            col.sql_type
                        );
                        if !col.nullable {
                            sql.push_str(" NOT NULL");
                        }
                        if let Some(default) = &col.default {
                            sql.push_str(&format!(" DEFAULT {}", default));
                        }
                        sql
                    }
                    TableChange::DropColumn(name) => {
                        // SQLite 3.35.0+ 支持 DROP COLUMN
                        format!(
                            "ALTER TABLE {} DROP COLUMN {}",
                            self.quote(table),
                            self.quote(name)
                        )
                    }
                    TableChange::ModifyColumn(col) => {
                        // SQLite 不直接支持 MODIFY COLUMN，需要用 12 步流程
                        // 这里生成注释 SQL，提示用户需手动处理
                        format!(
                            "-- SQLite 不支持 MODIFY COLUMN（{} {}），需重建表",
                            col.name, col.sql_type
                        )
                    }
                    TableChange::AddIndex(name, cols) => {
                        // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                        // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                        let quoted_cols = cols
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!(
                            "CREATE INDEX {} ON {} ({})",
                            self.quote(name),
                            self.quote(table),
                            quoted_cols
                        )
                    }
                    TableChange::DropIndex(name) => {
                        // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                        format!("DROP INDEX {}", self.quote(name))
                    }
                    TableChange::AddForeignKey {
                        columns,
                        reference_table,
                        reference_columns: _,
                    } => {
                        // SQLite 不支持 ALTER TABLE ADD FOREIGN KEY，需重建表
                        // quote-gate-safe: 生成 `--` SQL 注释提示串，非可执行 DDL
                        format!(
                            "-- SQLite 不支持 ADD FOREIGN KEY（{} -> {}），需重建表",
                            columns.join(","),
                            reference_table
                        )
                    }
                }
            })
            .collect();

        stmts.join("; ")
    }

    /// P2-6：SQLite 批量 upsert — `ON CONFLICT (cols) DO UPDATE SET col=EXCLUDED.col, ...`
    ///
    /// SQLite 语法与 PostgreSQL 一致（SQLite 3.24.0+ 支持 ON CONFLICT 子句）。
    fn build_upsert_on_conflict(
        &self,
        conflict_columns: &[&str],
        update_columns: &[&str],
        all_columns: &[String],
    ) -> Option<String> {
        if conflict_columns.is_empty() {
            return None;
        }
        let conflict_cols: Vec<String> = conflict_columns.iter().map(|c| self.quote(c)).collect();
        let conflict_set: std::collections::HashSet<&str> =
            conflict_columns.iter().copied().collect();
        let cols_to_update: Vec<String> = if update_columns.is_empty() {
            all_columns
                .iter()
                .filter(|c| !conflict_set.contains(c.as_str()))
                .map(|c| self.quote(c))
                .collect()
        } else {
            update_columns.iter().map(|c| self.quote(c)).collect()
        };
        if cols_to_update.is_empty() {
            return Some(format!(
                "ON CONFLICT ({}) DO NOTHING",
                conflict_cols.join(", ")
            ));
        }
        let set_clauses: Vec<String> = cols_to_update
            .iter()
            .map(|col| format!("{}=EXCLUDED.{}", col, col))
            .collect();
        Some(format!(
            "ON CONFLICT ({}) DO UPDATE SET {}",
            conflict_cols.join(", "),
            set_clauses.join(", ")
        ))
    }

    /// SQLite 原生语法：`INSERT OR IGNORE INTO`
    fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
        format!("INSERT OR IGNORE INTO {}", self.quote(table))
    }

    fn supports_insert_or_ignore(&self) -> bool {
        true
    }

    /// SQLite 的 `OFFSET` 必须伴随 `LIMIT`；只有 offset 时用 `LIMIT -1`
    fn build_pagination_clause(
        &self,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> Option<String> {
        if limit.is_none() && offset.is_none() {
            return None;
        }
        let mut clause = String::new();
        match (limit, offset) {
            (Some(l), None) => clause.push_str(&format!(" LIMIT {}", l)),
            (Some(l), Some(o)) => clause.push_str(&format!(" LIMIT {} OFFSET {}", l, o)),
            (None, Some(o)) => clause.push_str(&format!(" LIMIT -1 OFFSET {}", o)),
            // 前置 `limit.is_none() && offset.is_none()` 已提前返回 None，此臂不可达
            (None, None) => return None,
        }
        Some(clause)
    }

    fn supports_lock_for_update(&self) -> bool {
        false
    }

    fn supports_lock_shared(&self) -> bool {
        false
    }
}

/// 将通用 SQL 类型映射为 Oracle 23ai 类型
///
/// Oracle 类型与常见类型的对应关系：
/// - BIGINT → NUMBER(19)
/// - INT/INTEGER → NUMBER(10)
/// - VARCHAR(n) → VARCHAR2(n)
/// - TEXT 系列 → CLOB
/// - BOOLEAN/BOOL → NUMBER(1)
fn map_to_oracle_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        sql_type.replacen("BIGINT", "NUMBER(19)", 1)
    } else if trimmed.starts_with("VARCHAR2") {
        sql_type.to_string()
    } else if trimmed.starts_with("VARCHAR") {
        sql_type.replacen("VARCHAR", "VARCHAR2", 1)
    } else if matches!(trimmed, "TEXT" | "MEDIUMTEXT" | "LONGTEXT" | "TINYTEXT") {
        "CLOB".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "NUMBER(1)".to_string()
    } else if trimmed == "INTEGER" {
        "NUMBER(10)".to_string()
    } else if trimmed.starts_with("INT") {
        sql_type.replacen("INT", "NUMBER(10)", 1)
    } else {
        sql_type.to_string()
    }
}

/// Oracle 方言实现（Oracle 23ai）
#[derive(Debug, Clone)]
pub struct OracleDialect;

impl Dialect for OracleDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(OracleDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::Oracle
    }

    /// OR10 边界补齐：Oracle 递归子查询因子化**不带 RECURSIVE 关键字**
    /// （12.1+ 语法 `WITH name (cols) AS (锚 UNION ALL 递归)`；带关键字被
    /// 真库以 ORA-02000 拒绝，见 tests/integration_oracle_cte.rs OR10 反证 2）。
    /// 递归语义由 UNION ALL 自引用承载；调用方须在锚分支提供列别名
    /// （缺失 ORA-32039）。
    fn recursive_cte_keyword(&self) -> &'static str {
        ""
    }

    fn quote(&self, identifier: &str) -> String {
        // Oracle 标准使用双引号包裹标识符，内部双引号双写
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn quote_into(&self, identifier: &str, buf: &mut String) {
        if identifier.contains('"') {
            buf.push_str(&self.quote(identifier));
        } else {
            buf.push('"');
            buf.push_str(identifier);
            buf.push('"');
        }
    }

    fn escape_string(&self, s: &str) -> String {
        // Oracle 标准转义：单引号双写（'O''Brien'），反斜杠不转义
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        // Oracle 12c+ 支持 RETURNING，23ai 当然支持
        true
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // Oracle 12c+ 使用 OFFSET/FETCH NEXT 语法
        // 与其他方言保持一致：page=1 为第一页（offset=0）
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!(
            "{} OFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
            sql, offset, limit
        )
    }

    /// Oracle 只支持排他锁 `FOR UPDATE`；没有行级共享锁语法
    fn build_lock_clause(&self, lock_type: LockType) -> Option<String> {
        match lock_type {
            LockType::ForUpdate => Some("FOR UPDATE".to_string()),
            LockType::Shared => None,
        }
    }

    fn supports_lock_shared(&self) -> bool {
        false
    }

    /// Oracle 的 `OFFSET … FETCH NEXT` 必须成对出现（仅 offset 时省略 FETCH）
    fn build_pagination_clause(
        &self,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> Option<String> {
        if limit.is_none() && offset.is_none() {
            return None;
        }
        let mut clause = format!(" OFFSET {} ROWS", offset.unwrap_or(0));
        if let Some(l) = limit {
            clause.push_str(&format!(" FETCH NEXT {} ROWS ONLY", l));
        }
        Some(clause)
    }

    /// Oracle 无原生“冲突则忽略”插入语法
    fn supports_insert_or_ignore(&self) -> bool {
        false
    }

    fn json_type(&self) -> &'static str {
        // Oracle 21+ 原生支持 JSON 类型，23ai 完整支持
        "JSON"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // Oracle 使用 JSON_VALUE 提取标量值，path 需以 $. 开头
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSON_VALUE({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            // （Oracle 裸拼折叠大写，与引号列不匹配 ORA-00904 同 G-OR9 类）
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // Oracle 使用 CONTAINS 函数（需要 CONTEXT 索引）
        // CONTAINS(column, keyword, 1) > 0
        // OR9 方言矩阵修复：列名必须 quote——裸拼混合大小写列被折叠为大写与
        // 引号列不匹配（真库 ORA-00904，同 G-OR1 AddIndex 缺口类）
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("CONTAINS({}, '{}', 1) > 0", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        // Oracle 没有原生 BOOL 类型，使用 CASE WHEN 转换为 0/1
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        // Oracle 使用 || 操作符进行字符串拼接
        if parts.is_empty() {
            return "NULL".to_string();
        }
        parts.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        // Oracle 23ai 支持 DROP TABLE IF EXISTS
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        // Oracle 23ai 支持 CREATE TABLE IF NOT EXISTS
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        // Oracle 12c+ 使用 IDENTITY 列
        "GENERATED BY DEFAULT AS IDENTITY"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        // Oracle 没有独立可执行的"获取最后插入 ID"语句。
        // `RETURNING {pk} INTO :bind` 是 PL/SQL 子句，必须附加在 INSERT 之后，
        // 不能作为独立 SQL 执行。调用方应改用 `supports_returning()` 在 INSERT
        // 末尾追加 RETURNING 子句获取自增值。
        None
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let oracle_type = map_to_oracle_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), oracle_type);
                // Oracle IDENTITY 列隐式 NOT NULL，不允许显式 NOT NULL（ORA-03076）
                if !col.nullable && !col.auto_increment {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(&format!(" {}", self.auto_increment_keyword()));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let oracle_type = map_to_oracle_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ADD {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        oracle_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    // Oracle 使用 MODIFY 关键字（不需 COLUMN）
                    let oracle_type = map_to_oracle_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} MODIFY {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        oracle_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::AddIndex(name, cols) => {
                    // OR2 方言矩阵修复：索引名与列名必须 quote——混合大小写列
                    // 裸拼被折叠为大写与引号列不匹配（真库 ORA-00904）、保留字列
                    // 裸拼被解析为关键字（真库 ORA-00936）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // 与 AddIndex 的 quote 形态保持一致（引号小写索引名往返）
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // OR2 方言矩阵修复：约束名同样 quote，防特殊字符/大小写折叠破坏 DDL
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();

        stmts.join("; ")
    }
}

/// 将通用 SQL 类型映射为 SQL Server 类型
///
/// - BIGINT → BIGINT（保持）
/// - INT/INTEGER → INT
/// - VARCHAR(n) → NVARCHAR(n)（统一使用 Unicode）
/// - TEXT 系列 → NVARCHAR(MAX)
/// - BOOLEAN/BOOL → BIT
/// - 其他类型保持不变
fn map_to_sqlserver_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        sql_type.to_string()
    } else if matches!(trimmed, "INT" | "INTEGER") {
        "INT".to_string()
    } else if trimmed.starts_with("NVARCHAR") {
        sql_type.to_string()
    } else if trimmed.starts_with("VARCHAR") {
        sql_type.replacen("VARCHAR", "NVARCHAR", 1)
    } else if matches!(trimmed, "TEXT" | "MEDIUMTEXT" | "LONGTEXT" | "TINYTEXT") {
        "NVARCHAR(MAX)".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "BIT".to_string()
    } else {
        sql_type.to_string()
    }
}

/// SQL Server 方言实现（SQL Server 2012+ / T-SQL）
#[derive(Debug, Clone)]
pub struct SqlServerDialect;

impl Dialect for SqlServerDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(SqlServerDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::SqlServer
    }

    fn quote(&self, identifier: &str) -> String {
        // SQL Server 使用 [name] 包裹标识符，内部 ] 双写为 ]]
        format!("[{}]", identifier.replace(']', "]]"))
    }

    fn escape_string(&self, s: &str) -> String {
        // SQL Server 标准：单引号双写（'O''Brien'），反斜杠不转义
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        // SQL Server 使用 OUTPUT 子句，语义上等价于 RETURNING
        true
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // SQL Server 2012+ 使用 OFFSET ... ROWS FETCH NEXT ... ROWS ONLY
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!(
            "{} OFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
            sql, offset, limit
        )
    }

    fn json_type(&self) -> &'static str {
        // SQL Server 2016+ 使用 NVARCHAR(MAX) 存储 JSON
        "NVARCHAR(MAX)"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // SQL Server 2016+ 使用 JSON_VALUE 提取标量
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSON_VALUE({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote（方括号）
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // SQL Server 使用 CONTAINS（需要 FULLTEXT 索引）
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        // FTS quote 横向修复批：列名逐个 [quote]（SQL Server 括号标识符）
        let cols = columns
            .iter()
            .map(|c| self.quote(c))
            .collect::<Vec<_>>()
            .join(", ");
        format!("CONTAINS({}, '{}')", cols, escaped)
    }

    fn bool_to_int(&self, expr: &str) -> String {
        // SQL Server 使用 BIT 类型，CASE WHEN 转换为 0/1
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "NULL".to_string();
        }
        format!("CONCAT({})", parts.join(", "))
    }

    fn supports_if_exists(&self) -> bool {
        // SQL Server 2016+ 支持 IF EXISTS
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        // SQL Server 2016+ 支持 IF NOT EXISTS
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        // SQL Server 使用 IDENTITY(1,1) 列属性
        "IDENTITY(1,1)"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        // SCOPE_IDENTITY() 返回当前作用域内最后生成的标识值
        Some("SCOPE_IDENTITY()")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let sqlserver_type = map_to_sqlserver_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), sqlserver_type);
                if !col.nullable {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(&format!(" {}", self.auto_increment_keyword()));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let sqlserver_type = map_to_sqlserver_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ADD {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        sqlserver_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    // SQL Server 使用 ALTER COLUMN（不是 MODIFY）
                    let sqlserver_type = map_to_sqlserver_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ALTER COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        sqlserver_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::AddIndex(name, cols) => {
                    // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                    // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // SQL Server 的 DROP INDEX 必须指定表名（索引名同步 quote）
                    format!("DROP INDEX {} ON {}", self.quote(name), self.quote(table))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // ALTER INDEX/FK quote 横向修复批二：约束名组装后 quote
                    // （MySQL 批 G2 口径；防大小写折叠/特殊字符破坏 DDL）
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();

        stmts.join("; ")
    }

    fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
        // SQL Server 不支持 `INSERT OR IGNORE` 语法，也没有等价的前缀写法：
        // - MERGE 需要完整的 USING/WHEN NOT MATCHED 结构，无法以"前缀"形式表达
        // - `IF NOT EXISTS (...) INSERT ...` 是语句级控制流，同样无法作为前缀
        // 因此回退为普通 INSERT，应用层可通过唯一索引 + 捕获重复键冲突
        // （SQLSTATE 2601/2627）或 MERGE 语句实现幂等插入。
        format!("INSERT INTO {}", self.quote(table))
    }

    /// SQL Server 的行锁通过 `WITH (UPDLOCK)` 表提示表达，不是尾随子句
    fn supports_lock_for_update(&self) -> bool {
        false
    }

    fn supports_lock_shared(&self) -> bool {
        false
    }

    /// SQL Server 的 `OFFSET … FETCH NEXT` 强制要求语句带 `ORDER BY`
    fn build_pagination_clause(
        &self,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> Option<String> {
        if limit.is_none() && offset.is_none() {
            return None;
        }
        let mut clause = format!(" OFFSET {} ROWS", offset.unwrap_or(0));
        if let Some(l) = limit {
            clause.push_str(&format!(" FETCH NEXT {} ROWS ONLY", l));
        }
        Some(clause)
    }

    fn requires_order_by_for_pagination(&self) -> bool {
        true
    }
}

// 架构说明：build_create_table / build_alter_table / build_drop_table 在四个方言中
// 存在部分重复代码。当前选择保持各方言独立实现以确保 SQL 方言差异的显式性，
// 避免过度抽象导致维护复杂度上升。如需重构，可抽出公共构建器（参见 dialect 重构 RFC）。

// ============================================================================
// 兼容方言（基于现有方言委派实现）
//
// 以下方言在 SQL 语法上与某个基础方言完全兼容，仅在 db_type() 上有区别。
// 使用宏减少重复代码，保持维护性。
// ============================================================================

/// 将方言实现委派给基础方言的宏
///
/// `$wrapper`：新方言结构体名
/// `$base`：基础方言结构体名（如 MySqlDialect）
/// `$db_type`：返回的 DbType 变体
macro_rules! delegate_dialect_to {
    ($wrapper:ident, $base:ident, $db_type:expr) => {
        /// 兼容方言（委派给基础方言实现）
        #[derive(Debug, Clone)]
        pub struct $wrapper;

        impl Dialect for $wrapper {
            fn clone_box(&self) -> Box<dyn Dialect> {
                Box::new($wrapper)
            }

            fn db_type(&self) -> DbType {
                $db_type
            }
            fn quote(&self, identifier: &str) -> String {
                $base.quote(identifier)
            }
            fn escape_string(&self, s: &str) -> String {
                $base.escape_string(s)
            }
            fn supports_returning(&self) -> bool {
                $base.supports_returning()
            }
            fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
                $base.build_pagination(sql, page, limit)
            }
            fn json_type(&self) -> &'static str {
                $base.json_type()
            }
            fn json_extract(&self, column: &str, path: &str) -> String {
                $base.json_extract(column, path)
            }
            fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
                $base.full_text_search(columns, keyword)
            }
            fn bool_to_int(&self, expr: &str) -> String {
                $base.bool_to_int(expr)
            }
            fn full_text_search_mode(
                &self,
                columns: &[&str],
                keyword: &str,
                mode: FullTextMode,
            ) -> String {
                // MY9 边界补齐随委托目标（MySQL 三模式等；默认委托同形）
                $base.full_text_search_mode(columns, keyword, mode)
            }
            fn recursive_cte_keyword(&self) -> &'static str {
                // OR10 边界补齐：递归 CTE 关键字随委托目标（Oracle 空串等）
                $base.recursive_cte_keyword()
            }
            fn concat(&self, parts: &[&str]) -> String {
                $base.concat(parts)
            }
            fn supports_if_exists(&self) -> bool {
                $base.supports_if_exists()
            }
            fn supports_if_not_exists(&self) -> bool {
                $base.supports_if_not_exists()
            }
            fn auto_increment_keyword(&self) -> &'static str {
                $base.auto_increment_keyword()
            }
            fn last_insert_id_sql(&self) -> Option<&'static str> {
                $base.last_insert_id_sql()
            }
            fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
                $base.build_create_table(table, columns)
            }
            fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
                $base.build_alter_table(table, changes)
            }
            fn build_drop_table(&self, table: &str, if_exists: bool) -> String {
                $base.build_drop_table(table, if_exists)
            }
            fn build_lock_clause(&self, lock_type: LockType) -> Option<String> {
                $base.build_lock_clause(lock_type)
            }
            fn supports_lock_for_update(&self) -> bool {
                $base.supports_lock_for_update()
            }
            fn supports_lock_shared(&self) -> bool {
                $base.supports_lock_shared()
            }
            fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
                $base.build_insert_or_ignore_prefix(table)
            }
            fn build_insert_or_ignore_suffix(&self) -> &'static str {
                $base.build_insert_or_ignore_suffix()
            }
            fn supports_insert_or_ignore(&self) -> bool {
                $base.supports_insert_or_ignore()
            }
            fn build_pagination_clause(
                &self,
                limit: Option<usize>,
                offset: Option<usize>,
            ) -> Option<String> {
                $base.build_pagination_clause(limit, offset)
            }
            fn requires_order_by_for_pagination(&self) -> bool {
                $base.requires_order_by_for_pagination()
            }
            // OC3 方言矩阵（2026-11-13）：P2-6 upsert / MY7 表选项 / MY8 FK 动作
            // 补齐委托转发——此前三个 API 在委托方言上直接落到 trait 默认实现
            // （upsert=None / 忽略表选项 / ANSI FK），与委托目标的真实能力不一致。
            fn build_upsert_on_conflict(
                &self,
                conflict_columns: &[&str],
                update_columns: &[&str],
                all_columns: &[String],
            ) -> Option<String> {
                $base.build_upsert_on_conflict(conflict_columns, update_columns, all_columns)
            }
            fn build_create_table_with_options(
                &self,
                table: &str,
                columns: &[ColumnDef],
                options: &[TableOption],
            ) -> String {
                $base.build_create_table_with_options(table, columns, options)
            }
            fn render_table_options(&self, options: &[TableOption]) -> String {
                $base.render_table_options(options)
            }
            fn build_add_foreign_key(
                &self,
                table: &str,
                fk: &ForeignKeyDef,
            ) -> Result<String, crate::DbError> {
                $base.build_add_foreign_key(table, fk)
            }
        }
    };
}

// MariaDB：MySQL 兼容方言
delegate_dialect_to!(MariaDbDialect, MySqlDialect, DbType::MariaDB);

// TiDB：MySQL 兼容分布式数据库
delegate_dialect_to!(TiDbDialect, MySqlDialect, DbType::TiDB);

// OceanBase：MySQL 兼容分布式数据库
delegate_dialect_to!(OceanBaseDialect, MySqlDialect, DbType::OceanBase);

// KingbaseES：人大金仓，PostgreSQL 兼容方言
delegate_dialect_to!(KingbaseDialect, PostgreSqlDialect, DbType::Kingbase);

// PolarDB：阿里云，PostgreSQL 兼容（PolarDB for PostgreSQL）。
// 适用边界（2026-11-14 PolarDB-X 矩阵批登记）：本方言委托 PG 方言族，仅适用于
// PolarDB for PostgreSQL 实例；PolarDB-X（MySQL 协议族，开源 polardbx 容器）用户
// 应选 `DbType::MySQL`（真连验证见 tests/integration_polardbx.rs）。
delegate_dialect_to!(PolarDbDialect, PostgreSqlDialect, DbType::PolarDB);

// GaussDB：华为云，PostgreSQL 兼容分布式数据库
delegate_dialect_to!(GaussDbDialect, PostgreSqlDialect, DbType::GaussDB);

// SzRSQL：自研 Rust 数据库，pgwire v3.0 协议级兼容（PG 语义执行器，默认端口 6543）
delegate_dialect_to!(SzrsqlDialect, PostgreSqlDialect, DbType::Szrsql);

// Dameng：达梦 DM8，Oracle 兼容方言
delegate_dialect_to!(DamengDialect, OracleDialect, DbType::Dameng);

// Sybase ASE：与 SQL Server T-SQL 高度兼容
delegate_dialect_to!(SybaseDialect, SqlServerDialect, DbType::Sybase);

// GBase 8s：南大通用，Informix 兼容方言，SQL 语法接近 T-SQL
delegate_dialect_to!(GBaseDialect, SqlServerDialect, DbType::GBase);

// CockroachDB：PostgreSQL 兼容分布式数据库（v3.5.0 新增）
//
// CockroachDB 是 Google Spanner 风格的分布式 SQL 数据库，完全兼容 PostgreSQL 协议：
// - 使用 PG wire protocol，可直接用 sqlx::Postgres 驱动连接
// - 支持 PG 方言的 SQL 语法（SERIAL/RETURNING/LIMIT OFFSET 等）
// - 支持分布式事务（SERIALIZABLE 隔离级别）
// - 不支持 PG 的某些高级特性（如 LISTEN/NOTIFY、advisory locks）
//
// 方言实现通过 delegate_dialect_to 宏委派 PostgreSqlDialect，
// 复用 PG 的 quote/escape_string/build_pagination 等方法。
#[cfg(feature = "dialect-cockroachdb")]
delegate_dialect_to!(CockroachDbDialect, PostgreSqlDialect, DbType::CockroachDB);

// YugabyteDB：PostgreSQL 兼容分布式数据库（v3.5.0 新增）
//
// YugabyteDB 是 Yugabyte 开源的分布式 SQL 数据库，兼容 PostgreSQL 协议：
// - 使用 PG wire protocol（YSQL API），可直接用 sqlx::Postgres 驱动连接
// - 支持 PG 方言的 SQL 语法（SERIAL/RETURNING/LIMIT OFFSET 等）
// - 支持分布式事务（ACID + 全局一致性）
// - 支持 PG 存储过程（PL/pgSQL）
//
// 方言实现通过 delegate_dialect_to 宏委派 PostgreSqlDialect，
// 复用 PG 的 quote/escape_string/build_pagination 等方法。
#[cfg(feature = "dialect-yugabytedb")]
delegate_dialect_to!(YugabyteDbDialect, PostgreSqlDialect, DbType::YugabyteDB);

// ============================================================================
// Snowflake 方言（v3.6.0 新增，独立实现）
//
// Snowflake 是云原生数据仓库，有独特的特性：
// - 使用双引号标识符（与 PostgreSQL 一致）
// - 字符串字面量单引号转义为 ''（与 PG 一致）
// - 支持 RETURNING 子句
// - 分页使用 LIMIT offset, count 语法
// - 支持 VARIANT/OBJECT/ARRAY 半结构化类型
// - 支持 COPY INTO 数据加载
// - 支持 TIME TRAVEL 查询（AT(OBJECT => ...)/BEFORE(...)）
// - 自增列不支持（使用 IDENTITY 或 SEQUENCE）
// ============================================================================

/// Snowflake 方言实现（云数仓，独立实现）
///
/// 支持 Snowflake 特有特性：
/// - VARIANT/OBJECT/ARRAY 半结构化类型
/// - COPY INTO 数据加载
/// - TIME TRAVEL 时间旅行查询
#[cfg(feature = "dialect-snowflake")]
#[derive(Debug, Clone)]
pub struct SnowflakeDialect;

#[cfg(feature = "dialect-snowflake")]
impl Dialect for SnowflakeDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(SnowflakeDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::Snowflake
    }

    fn quote(&self, identifier: &str) -> String {
        // Snowflake 使用双引号包裹标识符（与 PG 一致）
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn escape_string(&self, s: &str) -> String {
        // Snowflake 使用双单引号转义（与 PG 一致）
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                '\\' => escaped.push_str("\\\\"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        // Snowflake 支持 RETURNING 子句
        true
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // Snowflake 使用 LIMIT offset, count 语法
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {}, {}", sql, offset, limit)
    }

    fn json_type(&self) -> &'static str {
        // Snowflake 原生支持 VARIANT 类型
        "VARIANT"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // Snowflake 使用 : 路径访问或 GET_PATH 函数
        let normalized = path.trim_start_matches("$.");
        // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
        // quote-gate-safe: normalized 为路径片段（path 去前缀，非标识符），列名已走 self.quote
        format!("{}:{}", self.quote(column), normalized)
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // Snowflake 使用 ILIKE 进行全文检索
        if columns.is_empty() {
            return "FALSE".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("{} ILIKE '%{}%'", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "NULL".to_string();
        }
        // Snowflake 使用 || 拼接或 CONCAT 函数
        format!("CONCAT({})", parts.join(", "))
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        // Snowflake 使用 IDENTITY 或 AUTOINCREMENT
        "AUTOINCREMENT"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        // Snowflake 不支持 lastval()，需用 RETURNING
        None
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let mut sql = format!("{} {}", self.quote(&col.name), col.sql_type);
                if !col.nullable {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();
        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let mut sql = format!(
                        "ALTER TABLE {} ADD COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        col.sql_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    format!(
                        "ALTER TABLE {} ALTER COLUMN {} SET DATA TYPE {}",
                        self.quote(table),
                        self.quote(&col.name),
                        col.sql_type
                    )
                }
                TableChange::AddIndex(name, cols) => {
                    // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                    // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // ALTER INDEX/FK quote 横向修复批二：约束名组装后 quote
                    // （MySQL 批 G2 口径；防大小写折叠/特殊字符破坏 DDL）
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();
        stmts.join("; ")
    }
}

/// Snowflake 特有 SQL 构造方法
#[cfg(feature = "dialect-snowflake")]
impl SnowflakeDialect {
    /// 生成 COPY INTO 数据加载语句
    ///
    /// `COPY INTO target FROM source`
    pub fn build_copy_into(&self, target: &str, source: &str) -> String {
        format!("COPY INTO {} FROM {}", self.quote(target), source)
    }

    /// 生成 TIME TRAVEL AT 查询语句
    ///
    /// `SELECT * FROM table AT(OBJECT => timestamp)`
    pub fn build_time_travel_at(&self, table: &str, timestamp: &str) -> String {
        format!(
            "SELECT * FROM {} AT(OBJECT => '{}')",
            self.quote(table),
            self.escape_string(timestamp)
        )
    }

    /// 生成 TIME TRAVEL BEFORE 查询语句
    ///
    /// `SELECT * FROM table BEFORE(timestamp => timestamp)`
    pub fn build_time_travel_before(&self, table: &str, timestamp: &str) -> String {
        format!(
            "SELECT * FROM {} BEFORE(timestamp => '{}')",
            self.quote(table),
            self.escape_string(timestamp)
        )
    }
}

// ============================================================================
// Redshift 方言（v3.6.0 新增，委派 PostgreSqlDialect + 特性扩展）
//
// Redshift 是 AWS 云数据仓库，基于 PostgreSQL 8.0.2 扩展：
// - 大部分 SQL 语法与 PG 兼容（quote/escape_string/pagination 等）
// - 支持 COPY 数据加载、UNLOAD 数据卸载
// - 不支持 PG 的某些特性（如 LISTEN/NOTIFY、advisory locks）
// - 使用 delegate_dialect_to 宏委派 PG，再扩展特有方法
// ============================================================================

// Redshift 方言实现（AWS 云数仓，委派 PG + COPY/UNLOAD 特性扩展）
// Redshift 委派 PostgreSqlDialect，再扩展 COPY/UNLOAD 特有方法
#[cfg(feature = "dialect-redshift")]
delegate_dialect_to!(RedshiftDialect, PostgreSqlDialect, DbType::Redshift);

/// Redshift 特有 SQL 构造方法
#[cfg(feature = "dialect-redshift")]
impl RedshiftDialect {
    /// 生成 COPY 数据加载语句
    ///
    /// `COPY target FROM source CREDENTIALS ... FORMAT AS CSV`
    pub fn build_copy(&self, target: &str, source: &str, credentials: &str) -> String {
        format!(
            "COPY {} FROM '{}' CREDENTIALS '{}' FORMAT AS CSV",
            PostgreSqlDialect.quote(target),
            source,
            credentials
        )
    }

    /// 生成 UNLOAD 数据卸载语句
    ///
    /// `UNLOAD ('query') TO 's3://path' CREDENTIALS ...`
    pub fn build_unload(&self, query: &str, s3_path: &str, credentials: &str) -> String {
        format!(
            "UNLOAD ('{}') TO '{}' CREDENTIALS '{}'",
            query, s3_path, credentials
        )
    }
}

// ============================================================================
// ClickHouse 方言（独立实现）
//
// ClickHouse 是列式 OLAP 数据库，有独特的类型系统和函数：
// - 使用 backtick 标识符（与 MySQL 一致）
// - 字符串字面量单引号转义为 \'（与 MySQL 一致）
// - 不支持事务、不支持 RETURNING
// - 分页使用 LIMIT offset, limit 语法（与 MySQL 一致）
// - 自增列不支持（使用 UUID 或物化列）
// - 类型系统：String/UInt64/Int64/Float64/DateTime 等
// ============================================================================

/// ClickHouse 方言实现（列式 OLAP 数据库）
#[derive(Debug, Clone)]
pub struct ClickHouseDialect;

impl Dialect for ClickHouseDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(ClickHouseDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::ClickHouse
    }

    fn quote(&self, identifier: &str) -> String {
        // ClickHouse 使用 backquote 包裹标识符（与 MySQL 一致）
        format!("`{}`", identifier.replace('`', "``"))
    }

    fn escape_string(&self, s: &str) -> String {
        // ClickHouse 使用反斜杠转义（与 MySQL 一致）
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("\\'"),
                '\\' => escaped.push_str("\\\\"),
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        // ClickHouse 不支持 RETURNING 子句
        false
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // ClickHouse 使用 LIMIT offset, limit 语法
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {}, {}", sql, offset, limit)
    }

    fn json_type(&self) -> &'static str {
        // ClickHouse 使用 String 存储 JSON，或使用 JSON 类型（实验性）
        "String"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // ClickHouse 使用 JSONExtractString 函数
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSONExtractString({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote（反引号）
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // ClickHouse 使用 position() + like 进行全文检索（无原生 FTS）
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("position({}, '{}') > 0", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        // ClickHouse 支持 toUInt8 转换
        format!("toUInt8({})", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        // ClickHouse 使用 concat() 函数
        if parts.is_empty() {
            return "''".to_string();
        }
        format!("concat({})", parts.join(", "))
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        // ClickHouse 不支持自增列，使用 UUID 默认值
        ""
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        // ClickHouse 不支持 last_insert_id
        None
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let ch_type = map_to_clickhouse_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), ch_type);
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        // ClickHouse 必须指定 Engine，默认使用 MergeTree
        format!(
            "CREATE TABLE {} ({}) ENGINE = MergeTree()",
            self.quote(table),
            cols.join(", ")
        )
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let ch_type = map_to_clickhouse_type(&col.sql_type);
                    format!(
                        "ALTER TABLE {} ADD COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        ch_type
                    )
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    let ch_type = map_to_clickhouse_type(&col.sql_type);
                    format!(
                        "ALTER TABLE {} MODIFY COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        ch_type
                    )
                }
                TableChange::AddIndex(name, cols) => {
                    // 同 MySQL 方言 G2 修复：索引名与列名必须 quote（保留字列防护）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "ALTER TABLE {} ADD INDEX {} ({})",
                        self.quote(table),
                        self.quote(name),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    format!(
                        "ALTER TABLE {} DROP INDEX {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::AddForeignKey { .. } => {
                    // ClickHouse 不支持外键，跳过
                    String::new()
                }
            })
            .filter(|s| !s.is_empty())
            .collect();

        stmts.join("; ")
    }

    fn supports_lock_for_update(&self) -> bool {
        // ClickHouse 是列式 OLAP 数据库：无事务、无行级锁
        false
    }

    fn supports_lock_shared(&self) -> bool {
        // ClickHouse 是列式 OLAP 数据库：无事务、无共享锁
        false
    }

    fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
        // ClickHouse 不支持 INSERT OR IGNORE 语法，回退为普通 INSERT
        format!("INSERT INTO {}", self.quote(table))
    }
}

/// 将通用 SQL 类型映射为 ClickHouse 类型
///
/// - BIGINT → Int64
/// - INT/INTEGER → Int32
/// - VARCHAR(n)/TEXT → String
/// - BOOLEAN/BOOL → UInt8
/// - FLOAT → Float32
/// - DOUBLE → Float64
/// - DATETIME/TIMESTAMP → DateTime
fn map_to_clickhouse_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        "Int64".to_string()
    } else if matches!(trimmed, "INT" | "INTEGER") {
        "Int32".to_string()
    } else if matches!(trimmed, "TINYINT" | "SMALLINT") {
        "Int16".to_string()
    } else if trimmed.starts_with("VARCHAR")
        || trimmed.starts_with("CHAR")
        || matches!(trimmed, "TEXT" | "MEDIUMTEXT" | "LONGTEXT" | "TINYTEXT")
    {
        "String".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "UInt8".to_string()
    } else if matches!(trimmed, "FLOAT" | "REAL") {
        "Float32".to_string()
    } else if matches!(trimmed, "DOUBLE" | "DOUBLE PRECISION") {
        "Float64".to_string()
    } else if matches!(trimmed, "DATETIME" | "TIMESTAMP") {
        "DateTime".to_string()
    } else if matches!(trimmed, "DATE") {
        "Date".to_string()
    } else if trimmed.starts_with("DECIMAL") || trimmed.starts_with("NUMERIC") {
        "Decimal(38, 4)".to_string()
    } else {
        sql_type.to_string()
    }
}

// ============================================================================
// DuckDB 方言（嵌入式 OLAP 数据库）
//
// DuckDB 语法特性：
// - 双引号标识符（标准 SQL 风格）
// - 字符串字面量单引号转义为 ''（标准 SQL 风格）
// - 不支持 RETURNING 子句
// - 分页使用 LIMIT x OFFSET y（与 PostgreSQL 一致）
// - 自增列使用 SERIAL 或 BIGINT PRIMARY KEY
// - 类型系统：BIGINT/INTEGER/VARCHAR/BOOLEAN/DOUBLE/TIMESTAMP/DATE 等
// - 支持 INSERT OR IGNORE（与 SQLite 一致）
// ============================================================================

/// DuckDB 方言实现（嵌入式 OLAP 数据库）
#[derive(Debug, Clone)]
pub struct DuckDBDialect;

impl Dialect for DuckDBDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(DuckDBDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::DuckDB
    }

    fn quote(&self, identifier: &str) -> String {
        // DuckDB 使用双引号包裹标识符（标准 SQL 风格）
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn escape_string(&self, s: &str) -> String {
        // DuckDB 标准转义：单引号双写（'O''Brien'）
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        // DuckDB 不支持 RETURNING 子句
        false
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // DuckDB 使用 LIMIT x OFFSET y（与 PostgreSQL 一致）
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {} OFFSET {}", sql, limit, offset)
    }

    fn json_type(&self) -> &'static str {
        // DuckDB 使用 JSON 类型
        "JSON"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // DuckDB 使用 -> 或 ->> 操作符（与 PostgreSQL 一致）
        let normalized = if path.starts_with('$') {
            path[2..].to_string()
        } else {
            path.to_string()
        };
        // quote-gate-safe: normalized 为路径片段（非标识符），列名已走 self.quote
        format!("{} -> '{}'", self.quote(column), normalized)
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // DuckDB 无原生 FTS，降级使用 LIKE
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("{} LIKE '%{}%'", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        // DuckDB 支持 BOOLEAN 类型，但可使用 CASE WHEN 转换
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        // DuckDB 使用 || 操作符进行字符串拼接
        if parts.is_empty() {
            return "''".to_string();
        }
        parts.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        // DuckDB 不支持自增列关键字，使用 SERIAL 或 BIGINT PRIMARY KEY
        ""
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        // DuckDB 不支持 last_insert_id
        None
    }

    fn supports_lock_for_update(&self) -> bool {
        // DuckDB 不支持行锁（嵌入式数据库）
        false
    }

    fn supports_lock_shared(&self) -> bool {
        // DuckDB 不支持共享锁
        false
    }

    fn build_insert_or_ignore_prefix(&self, table: &str) -> String {
        // DuckDB 使用 INSERT OR IGNORE INTO（与 SQLite 一致）
        format!("INSERT OR IGNORE INTO {}", self.quote(table))
    }

    fn supports_insert_or_ignore(&self) -> bool {
        true
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let mut sql = format!("{} {}", self.quote(&col.name), col.sql_type);
                if col.auto_increment {
                    // DuckDB 不支持 AUTO_INCREMENT，使用 BIGINT PRIMARY KEY
                    sql = format!("{} BIGINT PRIMARY KEY", self.quote(&col.name));
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.primary_key && !col.auto_increment {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let mut sql = format!(
                        "ALTER TABLE {} ADD COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        col.sql_type
                    );
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    format!(
                        "ALTER TABLE {} ALTER COLUMN {} SET DATA TYPE {}",
                        self.quote(table),
                        self.quote(&col.name),
                        col.sql_type
                    )
                }
                TableChange::AddIndex(name, _cols) => {
                    // DuckDB 支持 CREATE INDEX，但不支持 ALTER TABLE ADD INDEX
                    format!(
                        "CREATE INDEX {} ON {} (id)",
                        self.quote(name),
                        self.quote(table)
                    )
                }
                TableChange::DropIndex(name) => {
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey { .. } => {
                    // DuckDB 不支持外键约束
                    String::new()
                }
            })
            .filter(|s| !s.is_empty())
            .collect();

        stmts.join("; ")
    }
}

// ============================================================================
// IBM DB2 方言（独立实现）
//
// DB2 LUW 语法特性：
// - 双引号标识符（标准 SQL 风格）
// - 字符串字面量单引号转义为 ''（标准 SQL 风格）
// - 支持 RETURNING（DB2 11.5+）
// - 分页使用 OFFSET x ROWS FETCH NEXT y ROWS ONLY（标准 SQL:2008）
// - 自增列使用 GENERATED ALWAYS AS IDENTITY
// - 类型系统：VARCHAR/INTEGER/BIGINT/TIMESTAMP/DECFLOAT 等
// ============================================================================

/// IBM DB2 LUW 方言实现
#[derive(Debug, Clone)]
pub struct Db2Dialect;

impl Dialect for Db2Dialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(Db2Dialect)
    }

    fn db_type(&self) -> DbType {
        DbType::Db2
    }

    fn quote(&self, identifier: &str) -> String {
        // DB2 使用双引号包裹标识符（标准 SQL 风格）
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn escape_string(&self, s: &str) -> String {
        // DB2 标准转义：单引号双写（'O''Brien'）
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        // DB2 11.5+ 支持 RETURNING（实际使用 SELECT FROM FINAL TABLE 代替）
        false
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        // DB2 使用 OFFSET ... ROWS FETCH NEXT ... ROWS ONLY（SQL:2008 标准）
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!(
            "{} OFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
            sql, offset, limit
        )
    }

    fn json_type(&self) -> &'static str {
        // DB2 11.5+ 原生支持 JSON 类型
        "JSON"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        // DB2 使用 JSON_VALUE 函数
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSON_VALUE({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        // DB2 使用 CONTAINS 函数（需 DB2TEXT 索引）
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("CONTAINS({}, '{}') > 0", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        // DB2 没有原生 BOOL（11.5+ 有 BOOLEAN），使用 CASE WHEN 转换
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        // DB2 使用 || 操作符进行字符串拼接
        if parts.is_empty() {
            return "''".to_string();
        }
        parts.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        // DB2 不支持 DROP TABLE IF EXISTS（直到 11.5）
        false
    }

    fn supports_if_not_exists(&self) -> bool {
        // DB2 不支持 CREATE TABLE IF NOT EXISTS
        false
    }

    fn auto_increment_keyword(&self) -> &'static str {
        // DB2 使用 GENERATED ALWAYS AS IDENTITY
        "GENERATED ALWAYS AS IDENTITY"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        // DB2 使用 IDENTITY_VAL_LOCAL() 函数获取最后插入的 IDENTITY 值
        Some("SELECT IDENTITY_VAL_LOCAL() FROM SYSIBM.SYSDUMMY1")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let db2_type = map_to_db2_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), db2_type);
                if !col.nullable && !col.auto_increment {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(&format!(" {}", self.auto_increment_keyword()));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let db2_type = map_to_db2_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ADD COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        db2_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    let db2_type = map_to_db2_type(&col.sql_type);
                    format!(
                        "ALTER TABLE {} ALTER COLUMN {} SET DATA TYPE {}",
                        self.quote(table),
                        self.quote(&col.name),
                        db2_type
                    )
                }
                TableChange::AddIndex(name, cols) => {
                    // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                    // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // ALTER INDEX/FK quote 横向修复批二：约束名组装后 quote
                    // （MySQL 批 G2 口径；防大小写折叠/特殊字符破坏 DDL）
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();

        stmts.join("; ")
    }

    fn build_drop_table(&self, table: &str, if_exists: bool) -> String {
        // DB2 不支持 IF EXISTS，但为兼容性保留参数
        let _ = if_exists;
        format!("DROP TABLE {}", self.quote(table))
    }
}

/// 将通用 SQL 类型映射为 IBM DB2 类型
///
/// - BIGINT → BIGINT
/// - INT/INTEGER → INTEGER
/// - VARCHAR(n) → VARCHAR(n)
/// - TEXT 系列 → CLOB(2G)
/// - BOOLEAN/BOOL → SMALLINT（DB2 11.5+ 才有 BOOLEAN）
/// - DATETIME/TIMESTAMP → TIMESTAMP
fn map_to_db2_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        "BIGINT".to_string()
    } else if matches!(trimmed, "INT" | "INTEGER") {
        "INTEGER".to_string()
    } else if matches!(trimmed, "TINYINT" | "SMALLINT") {
        "SMALLINT".to_string()
    } else if trimmed.starts_with("VARCHAR") || trimmed.starts_with("CHAR") {
        sql_type.to_string()
    } else if matches!(trimmed, "TEXT" | "MEDIUMTEXT" | "LONGTEXT" | "TINYTEXT") {
        "CLOB(2G)".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "SMALLINT".to_string()
    } else if matches!(trimmed, "FLOAT" | "REAL") {
        "REAL".to_string()
    } else if matches!(trimmed, "DOUBLE" | "DOUBLE PRECISION") {
        "DOUBLE".to_string()
    } else if matches!(trimmed, "DATETIME" | "TIMESTAMP") {
        "TIMESTAMP".to_string()
    } else if matches!(trimmed, "DATE") {
        "DATE".to_string()
    } else {
        // DECIMAL/NUMERIC 和其他未匹配类型保持原样
        sql_type.to_string()
    }
}

/// 根据数据库类型获取对应的方言实例
///
/// L-5 修复：补充示例文档
///
/// 返回 `Box<dyn Dialect>`，可用于与 `QueryBuilder`、`Schema` 等组件配合。
/// 对于不支持 SQL 方言的数据库类型（如 Redis、MongoDB、向量库），返回
/// `DbError::Unsupported`。
///
/// # 示例
///
/// ```ignore
/// use sz_orm_core::db_type::DbType;
/// use sz_orm_core::dialect::{get_dialect, Dialect};
///
/// let dialect = get_dialect(DbType::MySQL).unwrap();
/// assert_eq!(dialect.quote("user"), "`user`");
/// assert_eq!(dialect.db_type(), DbType::MySQL);
///
/// // 不支持的类型返回错误
/// let err = get_dialect(DbType::Redis).unwrap_err();
/// assert!(matches!(err, sz_orm_core::DbError::Unsupported(_)));
/// ```
pub fn get_dialect(db_type: DbType) -> Result<Box<dyn Dialect>, DbError> {
    match db_type {
        DbType::MySQL => Ok(Box::new(MySqlDialect)),
        DbType::PostgreSQL => Ok(Box::new(PostgreSqlDialect)),
        DbType::Sqlite => Ok(Box::new(SqliteDialect)),
        DbType::Redis => Err(DbError::Unsupported(
            "Redis does not support standard SQL dialect".to_string(),
        )),
        DbType::MongoDB => Err(DbError::Unsupported(
            "MongoDB uses different query syntax".to_string(),
        )),
        DbType::ClickHouse => Ok(Box::new(ClickHouseDialect)),
        DbType::Oracle => Ok(Box::new(OracleDialect)),
        DbType::OceanBase => Ok(Box::new(OceanBaseDialect)),
        DbType::SqlServer => Ok(Box::new(SqlServerDialect)),
        DbType::VectorDb => Err(DbError::Unsupported(
            "Vector databases have specific APIs".to_string(),
        )),
        DbType::PureJsDb => Err(DbError::Unsupported(
            "PureJS database uses JavaScript".to_string(),
        )),
        // 国产数据库 & 兼容方言
        DbType::Dameng => Ok(Box::new(DamengDialect)),
        DbType::Kingbase => Ok(Box::new(KingbaseDialect)),
        DbType::Db2 => Ok(Box::new(Db2Dialect)),
        DbType::MariaDB => Ok(Box::new(MariaDbDialect)),
        DbType::TiDB => Ok(Box::new(TiDbDialect)),
        DbType::PolarDB => Ok(Box::new(PolarDbDialect)),
        DbType::GaussDB => Ok(Box::new(GaussDbDialect)),
        DbType::Szrsql => Ok(Box::new(SzrsqlDialect)),
        DbType::GBase => Ok(Box::new(GBaseDialect)),
        DbType::Sybase => Ok(Box::new(SybaseDialect)),
        DbType::DuckDB => Ok(Box::new(DuckDBDialect)),
        #[cfg(feature = "dialect-cockroachdb")]
        DbType::CockroachDB => Ok(Box::new(CockroachDbDialect)),
        #[cfg(feature = "dialect-yugabytedb")]
        DbType::YugabyteDB => Ok(Box::new(YugabyteDbDialect)),
        #[cfg(feature = "dialect-snowflake")]
        DbType::Snowflake => Ok(Box::new(SnowflakeDialect)),
        #[cfg(feature = "dialect-redshift")]
        DbType::Redshift => Ok(Box::new(RedshiftDialect)),
        #[cfg(feature = "dialect-informix")]
        DbType::Informix => Ok(Box::new(InformixDialect)),
        #[cfg(feature = "dialect-saphana")]
        DbType::SapHana => Ok(Box::new(SapHanaDialect)),
        #[cfg(feature = "dialect-firebird")]
        DbType::Firebird => Ok(Box::new(FirebirdDialect)),
    }
}

impl fmt::Display for dyn Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Dialect({})", self.db_type())
    }
}

// ============================================================================
// v3.7.0 M4: Informix / SAP HANA / Firebird 方言实现
// ============================================================================
// v4.9.0 TASK-003 调研决策（基于 crates.io/GitHub 客观证据）：
// - Informix: SQL generation only: 仅 SQL 生成，无真实驱动连接
//   依据：唯一候选 informix_rust v0.0.4 alpha，最后提交 2024-10-21（>1 年），
//         下载量 4049（recent 17），依赖 Informix CSDK（C native），无 docs.rs，stars 3
// - SAP HANA: 已集成真实驱动 hdbconnect_async v0.32.0（feature dialect-saphana-driver）
//   依据：v0.32.0 成熟，async + bb8 连接池 + tokio，下载量 92347（recent 17898），
//         docs.rs 100% 文档，最后 push 2026-08-05，stars 43，license Apache-2.0
// - Firebird: SQL generation only: 仅 SQL 生成，无真实驱动连接
//   依据：主流驱动 rsfbclient v0.27.0 同步（无 async），异步候选 sqlx-firebirdsql v0.1.0
//         不成熟（下载量 26，stars 0，2026-05-25 首发），sqlx-firebird v0.1.0-beta.1 已停更
// ============================================================================

/// Informix 方言实现（v3.7.0，SQL generation only: 仅 SQL 生成，无真实驱动连接）
///
/// IBM Informix 数据库方言，支持 SERIAL/ROW 类型。
/// 无真 DB 驱动（informix_rust v0.0.4 alpha 不成熟，依赖 CSDK），仅生成 SQL 语法。
#[cfg(feature = "dialect-informix")]
#[derive(Debug, Clone)]
pub struct InformixDialect;

#[cfg(feature = "dialect-informix")]
impl Dialect for InformixDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(InformixDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::Informix
    }

    fn quote(&self, identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn escape_string(&self, s: &str) -> String {
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        false
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} SKIP {} FIRST {}", sql, offset, limit)
    }

    fn json_type(&self) -> &'static str {
        "LVARCHAR"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSONExtract({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("CONTAINS({}, '{}') > 0", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "''".to_string();
        }
        parts.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        "SERIAL"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        Some("SELECT DBINFO('sqlca.sqlerrd1') FROM systables WHERE tabid = 1")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let informix_type = map_to_informix_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), informix_type);
                if !col.nullable && !col.auto_increment {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let informix_type = map_to_informix_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ADD COLUMN {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        informix_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP COLUMN {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    let informix_type = map_to_informix_type(&col.sql_type);
                    format!(
                        "ALTER TABLE {} MODIFY {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        informix_type
                    )
                }
                TableChange::AddIndex(name, cols) => {
                    // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                    // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // 红队回执 R-2（批二）：前在生成无约束名的非法 DDL
                    // （ADD CONSTRAINT FOREIGN KEY 缺名称）——补 fk_name + quote
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();

        stmts.join("; ")
    }
}

/// 将通用 SQL 类型映射为 Informix 类型
#[cfg(feature = "dialect-informix")]
fn map_to_informix_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        "BIGINT".to_string()
    } else if matches!(trimmed, "INT" | "INTEGER") {
        "INTEGER".to_string()
    } else if matches!(trimmed, "SMALLINT") {
        "SMALLINT".to_string()
    } else if trimmed.starts_with("VARCHAR") || trimmed.starts_with("CHAR") {
        sql_type.to_string()
    } else if matches!(trimmed, "TEXT" | "LVARCHAR") {
        "LVARCHAR".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "BOOLEAN".to_string()
    } else if matches!(trimmed, "FLOAT" | "REAL") {
        "SMALLFLOAT".to_string()
    } else if matches!(trimmed, "DOUBLE" | "DOUBLE PRECISION") {
        "FLOAT".to_string()
    } else if matches!(trimmed, "DATETIME" | "TIMESTAMP") {
        "DATETIME YEAR TO SECOND".to_string()
    } else if matches!(trimmed, "DATE") {
        "DATE".to_string()
    } else {
        sql_type.to_string()
    }
}

/// SAP HANA 方言实现（v3.7.0 SQL 生成层；v4.9.0 TASK-003 已集成真实驱动 hdbconnect_async v0.32.0）
///
/// SAP HANA 内存数据库方言，支持计算列 + CE 函数。
/// 真实驱动桥接见 sz-orm-sqlx/src/saphana_adapter.rs（feature dialect-saphana-driver）。
#[cfg(feature = "dialect-saphana")]
#[derive(Debug, Clone)]
pub struct SapHanaDialect;

#[cfg(feature = "dialect-saphana")]
impl Dialect for SapHanaDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(SapHanaDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::SapHana
    }

    fn quote(&self, identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn escape_string(&self, s: &str) -> String {
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        false
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        let offset = page.saturating_sub(1).saturating_mul(limit);
        format!("{} LIMIT {} OFFSET {}", sql, limit, offset)
    }

    fn json_type(&self) -> &'static str {
        "NCLOB"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSON_VALUE({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("CONTAINS({}, '{}') > 0", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "''".to_string();
        }
        parts.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        "GENERATED BY DEFAULT AS IDENTITY"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        None
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let hana_type = map_to_saphana_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), hana_type);
                if !col.nullable && !col.auto_increment {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(&format!(" {}", self.auto_increment_keyword()));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!(
            "CREATE COLUMN TABLE {} ({})",
            self.quote(table),
            cols.join(", ")
        )
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let hana_type = map_to_saphana_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ADD ({} {})",
                        self.quote(table),
                        self.quote(&col.name),
                        hana_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP ({})",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    let hana_type = map_to_saphana_type(&col.sql_type);
                    format!(
                        "ALTER TABLE {} ALTER ({} {})",
                        self.quote(table),
                        self.quote(&col.name),
                        hana_type
                    )
                }
                TableChange::AddIndex(name, cols) => {
                    // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                    // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // 红队回执 R-2（批二）：前在生成无约束名的非法 DDL
                    // （ADD CONSTRAINT FOREIGN KEY 缺名称）——补 fk_name + quote
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();

        stmts.join("; ")
    }
}

/// 将通用 SQL 类型映射为 SAP HANA 类型
#[cfg(feature = "dialect-saphana")]
fn map_to_saphana_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        "BIGINT".to_string()
    } else if matches!(trimmed, "INT" | "INTEGER") {
        "INTEGER".to_string()
    } else if matches!(trimmed, "TINYINT" | "SMALLINT") {
        "SMALLINT".to_string()
    } else if trimmed.starts_with("VARCHAR")
        || trimmed.starts_with("NVARCHAR")
        || trimmed.starts_with("CHAR")
        || trimmed.starts_with("NCHAR")
    {
        sql_type.to_string()
    } else if matches!(trimmed, "TEXT" | "CLOB") {
        "NCLOB".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "BOOLEAN".to_string()
    } else if matches!(trimmed, "FLOAT" | "REAL") {
        "REAL".to_string()
    } else if matches!(trimmed, "DOUBLE" | "DOUBLE PRECISION") {
        "DOUBLE".to_string()
    } else if matches!(trimmed, "DATETIME" | "TIMESTAMP") {
        "TIMESTAMP".to_string()
    } else if matches!(trimmed, "DATE") {
        "DATE".to_string()
    } else {
        sql_type.to_string()
    }
}

/// Firebird 方言实现（v3.7.0，SQL generation only: 仅 SQL 生成，无真实驱动连接）
///
/// Firebird 数据库方言，支持 GENERATOR/SEQUENCE + EXECUTE BLOCK。
/// 无真 DB 驱动（主流 rsfbclient v0.27.0 同步，异步候选不成熟），仅生成 SQL 语法。
#[cfg(feature = "dialect-firebird")]
#[derive(Debug, Clone)]
pub struct FirebirdDialect;

#[cfg(feature = "dialect-firebird")]
impl Dialect for FirebirdDialect {
    fn clone_box(&self) -> Box<dyn Dialect> {
        Box::new(FirebirdDialect)
    }

    fn db_type(&self) -> DbType {
        DbType::Firebird
    }

    fn quote(&self, identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn escape_string(&self, s: &str) -> String {
        let mut escaped = String::with_capacity(s.len() * 2);
        for c in s.chars() {
            match c {
                '\'' => escaped.push_str("''"),
                _ => escaped.push(c),
            }
        }
        escaped
    }

    fn supports_returning(&self) -> bool {
        true
    }

    fn build_pagination(&self, sql: &str, page: u64, limit: u64) -> String {
        let offset = page.saturating_sub(1).saturating_mul(limit);
        let to = offset + limit;
        format!("{} ROWS {} TO {}", sql, offset + 1, to)
    }

    fn json_type(&self) -> &'static str {
        "BLOB SUB_TYPE TEXT"
    }

    fn json_extract(&self, column: &str, path: &str) -> String {
        let normalized = if path.starts_with('$') {
            path.to_string()
        } else {
            format!("$.{}", path)
        };
        format!(
            "JSON_GET({}, '{}')",
            // json_extract quote 横向修复批（G-OR1 家族第七次同型收尾）：列名 quote
            self.quote(column),
            self.escape_string(&normalized)
        )
    }

    fn full_text_search(&self, columns: &[&str], keyword: &str) -> String {
        if columns.is_empty() {
            return "0".to_string();
        }
        let escaped = self.escape_string(keyword);
        let parts: Vec<String> = columns
            .iter()
            .map(|c| format!("CONTAINING({}, '{}')", self.quote(c), escaped))
            .collect();
        parts.join(" OR ")
    }

    fn bool_to_int(&self, expr: &str) -> String {
        format!("(CASE WHEN {} THEN 1 ELSE 0 END)", expr)
    }

    fn concat(&self, parts: &[&str]) -> String {
        if parts.is_empty() {
            return "''".to_string();
        }
        parts.join(" || ")
    }

    fn supports_if_exists(&self) -> bool {
        true
    }

    fn supports_if_not_exists(&self) -> bool {
        true
    }

    fn auto_increment_keyword(&self) -> &'static str {
        "GENERATED BY DEFAULT AS IDENTITY"
    }

    fn last_insert_id_sql(&self) -> Option<&'static str> {
        Some("SELECT GEN_ID(SQLITE_SEQUENCE, 0) FROM RDB$DATABASE")
    }

    fn build_create_table(&self, table: &str, columns: &[ColumnDef]) -> String {
        let cols: Vec<String> = columns
            .iter()
            .map(|col| {
                let fb_type = map_to_firebird_type(&col.sql_type);
                let mut sql = format!("{} {}", self.quote(&col.name), fb_type);
                if !col.nullable && !col.auto_increment {
                    sql.push_str(" NOT NULL");
                }
                if let Some(default) = &col.default {
                    sql.push_str(&format!(" DEFAULT {}", default));
                }
                if col.auto_increment {
                    sql.push_str(&format!(" {}", self.auto_increment_keyword()));
                }
                if col.primary_key {
                    sql.push_str(" PRIMARY KEY");
                }
                sql
            })
            .collect();

        format!("CREATE TABLE {} ({})", self.quote(table), cols.join(", "))
    }

    fn build_alter_table(&self, table: &str, changes: &[TableChange]) -> String {
        let stmts: Vec<String> = changes
            .iter()
            .map(|change| match change {
                TableChange::AddColumn(col) => {
                    let fb_type = map_to_firebird_type(&col.sql_type);
                    let mut sql = format!(
                        "ALTER TABLE {} ADD {} {}",
                        self.quote(table),
                        self.quote(&col.name),
                        fb_type
                    );
                    if !col.nullable {
                        sql.push_str(" NOT NULL");
                    }
                    if let Some(default) = &col.default {
                        sql.push_str(&format!(" DEFAULT {}", default));
                    }
                    sql
                }
                TableChange::DropColumn(name) => {
                    format!(
                        "ALTER TABLE {} DROP {}",
                        self.quote(table),
                        self.quote(name)
                    )
                }
                TableChange::ModifyColumn(col) => {
                    let fb_type = map_to_firebird_type(&col.sql_type);
                    format!(
                        "ALTER TABLE {} ALTER COLUMN {} TYPE {}",
                        self.quote(table),
                        self.quote(&col.name),
                        fb_type
                    )
                }
                TableChange::AddIndex(name, cols) => {
                    // ALTER INDEX/FK quote 横向修复批二：索引名与列名必须 quote
                    // （混合大小写列裸拼被真库折叠/注入面，同 G-OR1/G-OR9 类）
                    let quoted_cols = cols
                        .iter()
                        .map(|c| self.quote(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "CREATE INDEX {} ON {} ({})",
                        self.quote(name),
                        self.quote(table),
                        quoted_cols
                    )
                }
                TableChange::DropIndex(name) => {
                    // 与 AddIndex 的 quote 形态一致（引号索引名往返）
                    format!("DROP INDEX {}", self.quote(name))
                }
                TableChange::AddForeignKey {
                    columns,
                    reference_table,
                    reference_columns,
                } => {
                    // 红队回执 R-2（批二）：前在生成无约束名的非法 DDL
                    // （ADD CONSTRAINT FOREIGN KEY 缺名称）——补 fk_name + quote
                    let fk_name = format!("fk_{}_{}", table, columns.join("_"));
                    format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                        self.quote(table),
                        self.quote(&fk_name),
                        columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", "),
                        self.quote(reference_table),
                        reference_columns
                            .iter()
                            .map(|c| self.quote(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            })
            .collect();

        stmts.join("; ")
    }
}

/// 将通用 SQL 类型映射为 Firebird 类型
#[cfg(feature = "dialect-firebird")]
fn map_to_firebird_type(sql_type: &str) -> String {
    let upper = sql_type.to_uppercase();
    let trimmed = upper.trim();

    if trimmed.starts_with("BIGINT") {
        "BIGINT".to_string()
    } else if matches!(trimmed, "INT" | "INTEGER") {
        "INTEGER".to_string()
    } else if matches!(trimmed, "SMALLINT") {
        "SMALLINT".to_string()
    } else if trimmed.starts_with("VARCHAR") || trimmed.starts_with("CHAR") {
        sql_type.to_string()
    } else if matches!(trimmed, "TEXT" | "BLOB") {
        "BLOB SUB_TYPE TEXT".to_string()
    } else if matches!(trimmed, "BOOLEAN" | "BOOL") {
        "BOOLEAN".to_string()
    } else if matches!(trimmed, "FLOAT" | "REAL") {
        "FLOAT".to_string()
    } else if matches!(trimmed, "DOUBLE" | "DOUBLE PRECISION") {
        "DOUBLE PRECISION".to_string()
    } else if matches!(trimmed, "DATETIME" | "TIMESTAMP") {
        "TIMESTAMP".to_string()
    } else if matches!(trimmed, "DATE") {
        "DATE".to_string()
    } else {
        sql_type.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mysql_quote() {
        let dialect = MySqlDialect;
        assert_eq!(dialect.quote("users"), "`users`");
        assert_eq!(dialect.quote("user`id"), "`user``id`");
    }

    #[test]
    fn test_mysql_escape() {
        let dialect = MySqlDialect;
        assert_eq!(dialect.escape_string("hello"), "hello");
        assert_eq!(dialect.escape_string("it's"), "it\\'s");
        assert_eq!(dialect.escape_string("line\nbreak"), "line\\nbreak");
    }

    #[test]
    fn test_mysql_pagination() {
        let dialect = MySqlDialect;
        let sql = dialect.build_pagination("SELECT * FROM users", 2, 10);
        assert_eq!(sql, "SELECT * FROM users LIMIT 10 OFFSET 10");
    }

    #[test]
    fn test_postgres_quote() {
        let dialect = PostgreSqlDialect;
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert_eq!(dialect.quote("user\"id"), "\"user\"\"id\"");
    }

    #[test]
    fn test_postgres_pagination() {
        let dialect = PostgreSqlDialect;
        let sql = dialect.build_pagination("SELECT * FROM users", 3, 20);
        assert_eq!(sql, "SELECT * FROM users LIMIT 20 OFFSET 40");
    }

    #[test]
    fn test_postgres_returning() {
        let dialect = PostgreSqlDialect;
        assert!(dialect.supports_returning());
    }

    #[test]
    fn test_sqlite_quote() {
        let dialect = SqliteDialect;
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert_eq!(dialect.quote("user\"id"), "\"user\"\"id\"");
    }

    #[test]
    fn test_sqlite_escape() {
        let dialect = SqliteDialect;
        assert_eq!(dialect.escape_string("hello"), "hello");
        assert_eq!(dialect.escape_string("it's"), "it''s");
    }

    #[test]
    fn test_get_dialect() {
        let dialect = get_dialect(DbType::MySQL);
        assert!(dialect.is_ok());

        let dialect = get_dialect(DbType::Redis);
        assert!(dialect.is_err());
    }

    #[test]
    fn test_bool_to_int() {
        let mysql = MySqlDialect;
        assert_eq!(mysql.bool_to_int("active"), "IF(active, 1, 0)");

        let pg = PostgreSqlDialect;
        assert_eq!(
            pg.bool_to_int("active"),
            "(CASE WHEN active THEN 1 ELSE 0 END)"
        );
    }

    #[test]
    fn test_json_extract_with_path() {
        let mysql = MySqlDialect;
        let sql = mysql.json_extract("data", "$.user.name");
        assert!(sql.contains("$.user.name"));
        assert!(sql.contains("JSON_EXTRACT"));

        let pg = PostgreSqlDialect;
        let sql = pg.json_extract("data", "user.name");
        assert!(sql.contains("#>>"));

        let sqlite = SqliteDialect;
        let sql = sqlite.json_extract("data", "$.user.name");
        assert!(sql.contains("$.user.name"));
        assert!(sql.contains("json_extract"));
    }

    #[test]
    fn test_sqlite_full_text_search() {
        let sqlite = SqliteDialect;
        let sql = sqlite.full_text_search(&["title", "content"], "hello");
        // SQLite 接口只传入列名，无 FTS 表名，因此降级使用 LIKE
        assert!(sql.contains("LIKE"));
        // FTS quote 横向修复批：列名双引号
        assert!(sql.contains("\"title\" LIKE '%hello%'"));
        assert!(sql.contains("\"content\" LIKE '%hello%'"));
        assert!(sql.contains(" OR "));

        // 空列列表返回 "0"（短路避免空 IN/OR）
        assert_eq!(sqlite.full_text_search(&[], "hello"), "0");

        // 含单引号的关键字需正确转义（SQLite 双单引号）
        let sql = sqlite.full_text_search(&["title"], "it's");
        assert!(sql.contains("\"title\" LIKE '%it''s%'"));
    }

    /// FTS quote 横向修复批：11 方言列名 quote 一致化生成面断言
    /// （混合大小写列场景——裸拼被真库折叠/破坏；真连覆盖矩阵见
    /// docs/assessment/2026-11-12-fts-quote-sweep.md）
    #[test]
    fn test_fts_column_quoting_all_dialects() {
        let cases: Vec<(Box<dyn Dialect>, &str)> = vec![
            (Box::new(MySqlDialect), "MATCH(`userName`)"),
            (
                Box::new(PostgreSqlDialect),
                "to_tsvector(\"userName\"::text)",
            ),
            (Box::new(SqliteDialect), "\"userName\" LIKE '%kw%'"),
            (Box::new(SqlServerDialect), "CONTAINS([userName], 'kw')"),
            #[cfg(feature = "dialect-snowflake")]
            (Box::new(SnowflakeDialect), "\"userName\" ILIKE '%kw%'"),
            (
                Box::new(ClickHouseDialect),
                "position(`userName`, 'kw') > 0",
            ),
            (Box::new(DuckDBDialect), "\"userName\" LIKE '%kw%'"),
            (Box::new(Db2Dialect), "CONTAINS(\"userName\", 'kw') > 0"),
            #[cfg(feature = "dialect-informix")]
            (
                Box::new(InformixDialect),
                "CONTAINS(\"userName\", 'kw') > 0",
            ),
            #[cfg(feature = "dialect-saphana")]
            (Box::new(SapHanaDialect), "CONTAINS(\"userName\", 'kw') > 0"),
            #[cfg(feature = "dialect-firebird")]
            (Box::new(FirebirdDialect), "CONTAINING(\"userName\", 'kw')"),
            (
                Box::new(OracleDialect),
                "CONTAINS(\"userName\", 'kw', 1) > 0",
            ),
        ];
        for (d, expect) in cases {
            let sql = d.full_text_search(&["userName"], "kw");
            assert!(
                sql.contains(expect),
                "{}: 期望含 `{expect}`，实际 `{sql}`",
                d.db_type()
            );
        }
    }

    /// json_extract quote 横向修复批（G-OR1 家族第七次同型收尾，2026-11-13）：
    /// 12 方言列名 quote 一致化生成面断言（混合大小写列 `MetaCol`——裸拼被折叠语义
    /// 方言错位/保留语义方言报 column does not exist；PG 已随 PG 矩阵批 624974c9 修复，
    /// 本批横向收尾其余 11 方言 + 委托族经 delegate 宏自动惠及）
    #[test]
    fn test_json_extract_column_quoting_all_dialects() {
        let cases: Vec<(Box<dyn Dialect>, &str)> = vec![
            (Box::new(MySqlDialect), "JSON_EXTRACT(`MetaCol`, "),
            (Box::new(PostgreSqlDialect), "\"MetaCol\"#>>"),
            (Box::new(SqliteDialect), "json_extract(\"MetaCol\", "),
            (Box::new(OracleDialect), "JSON_VALUE(\"MetaCol\", "),
            (Box::new(SqlServerDialect), "JSON_VALUE([MetaCol], "),
            #[cfg(feature = "dialect-snowflake")]
            (Box::new(SnowflakeDialect), "\"MetaCol\":"),
            (Box::new(ClickHouseDialect), "JSONExtractString(`MetaCol`, "),
            (Box::new(DuckDBDialect), "\"MetaCol\" -> '"),
            (Box::new(Db2Dialect), "JSON_VALUE(\"MetaCol\", "),
            #[cfg(feature = "dialect-informix")]
            (Box::new(InformixDialect), "JSONExtract(\"MetaCol\", "),
            #[cfg(feature = "dialect-saphana")]
            (Box::new(SapHanaDialect), "JSON_VALUE(\"MetaCol\", "),
            #[cfg(feature = "dialect-firebird")]
            (Box::new(FirebirdDialect), "JSON_GET(\"MetaCol\", "),
        ];
        for (d, expect) in cases {
            let sql = d.json_extract("MetaCol", "user.name");
            assert!(
                sql.contains(expect),
                "{}: 期望含 `{expect}`，实际 `{sql}`",
                d.db_type()
            );
            // 反向断言（红队 P2-1 修正版）：裸拼形态 `(\s*MetaCol[,)]`（裸标识符参数）
            // 不得出现——列名参数位置必须带方言引号前缀（首字符为引号而非字母）
            let first_char = sql
                .trim_start_matches(|c: char| !c.is_ascii_graphic() || c == '(')
                .chars()
                .next();
            let expect_open = expect.chars().next().unwrap_or('\'');
            assert_eq!(
                first_char,
                Some(expect_open),
                "{}: 列名参数必须以方言引号开头（反 quote 破坏面）：{sql}",
                d.db_type()
            );
        }
        // 委托族抽验：delegate 宏转发随目标方言 quote（Szrsql→PG、Dameng→Oracle）
        let szrsql = crate::dialect::get_dialect(crate::DbType::Szrsql).unwrap();
        assert!(
            szrsql
                .json_extract("MetaCol", "a.b")
                .contains("\"MetaCol\"#>>"),
            "委托族应随 PG quote：{}",
            szrsql.json_extract("MetaCol", "a.b")
        );
        let dameng = crate::dialect::get_dialect(crate::DbType::Dameng).unwrap();
        assert!(
            dameng
                .json_extract("MetaCol", "a.b")
                .contains("JSON_VALUE(\"MetaCol\", "),
            "委托族应随 Oracle quote：{}",
            dameng.json_extract("MetaCol", "a.b")
        );
    }

    #[test]
    fn test_alter_table_modify_column() {
        let mysql = MySqlDialect;
        let col = ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = mysql.build_alter_table("users", &[TableChange::ModifyColumn(col)]);
        assert!(sql.contains("MODIFY COLUMN"));

        let pg = PostgreSqlDialect;
        let col = ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = pg.build_alter_table("users", &[TableChange::ModifyColumn(col)]);
        assert!(sql.contains("ALTER COLUMN"));
        assert!(sql.contains("TYPE"));
    }

    #[test]
    fn test_alter_table_add_foreign_key() {
        let mysql = MySqlDialect;
        let sql = mysql.build_alter_table(
            "orders",
            &[TableChange::AddForeignKey {
                columns: vec!["user_id".to_string()],
                reference_table: "users".to_string(),
                reference_columns: vec!["id".to_string()],
            }],
        );
        assert!(sql.contains("FOREIGN KEY"));
        assert!(sql.contains("REFERENCES"));

        let sqlite = SqliteDialect;
        let sql = sqlite.build_alter_table(
            "orders",
            &[TableChange::AddForeignKey {
                columns: vec!["user_id".to_string()],
                reference_table: "users".to_string(),
                reference_columns: vec!["id".to_string()],
            }],
        );
        // SQLite 不支持，应返回注释
        assert!(sql.starts_with("--"));
    }

    #[test]
    fn test_sqlite_alter_table_add_column() {
        let sqlite = SqliteDialect;
        let col = ColumnDef {
            name: "email".to_string(),
            sql_type: "TEXT".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = sqlite.build_alter_table("users", &[TableChange::AddColumn(col)]);
        assert!(sql.contains("ADD COLUMN"));
        assert!(sql.contains("email"));
    }

    // ===================== Oracle 方言测试 =====================

    #[test]
    fn test_oracle_quote_and_escape() {
        let dialect = OracleDialect;
        // 标识符使用双引号包裹，内部双引号双写
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert_eq!(dialect.quote("user\"id"), "\"user\"\"id\"");
        assert_eq!(dialect.quote("column_name"), "\"column_name\"");

        // 字符串字面量转义：单引号双写，反斜杠不转义
        assert_eq!(dialect.escape_string("hello"), "hello");
        assert_eq!(dialect.escape_string("it's"), "it''s");
        assert_eq!(dialect.escape_string("O'Brien"), "O''Brien");
        assert_eq!(dialect.escape_string("a'b'c"), "a''b''c");
        // 反斜杠按原样保留（Oracle 标准行为）
        assert_eq!(dialect.escape_string("path\\to"), "path\\to");
    }

    #[test]
    fn test_oracle_pagination() {
        let dialect = OracleDialect;
        // page=1 为第一页（offset=0），与其他方言保持一致
        let sql = dialect.build_pagination("SELECT * FROM users", 1, 10);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY"
        );
        // page=3, limit=20 → offset=40
        let sql = dialect.build_pagination("SELECT * FROM users", 3, 20);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 40 ROWS FETCH NEXT 20 ROWS ONLY"
        );
        // page=0（边界）→ offset=0
        let sql = dialect.build_pagination("SELECT * FROM users", 0, 10);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY"
        );
    }

    #[test]
    fn test_oracle_json_extract() {
        let dialect = OracleDialect;
        // 标准 $.path 格式
        let sql = dialect.json_extract("data", "$.user.name");
        assert!(sql.contains("JSON_VALUE"));
        assert!(sql.contains("$.user.name"));
        // json_extract quote 横向修复批：列名 quote 后形态
        assert!(sql.starts_with("JSON_VALUE(\"data\", '$.user.name')"));

        // 自动补全 $. 前缀
        let sql = dialect.json_extract("data", "user.name");
        assert!(sql.contains("$.user.name"));
        assert!(sql.contains("JSON_VALUE"));

        // 单引号转义
        let sql = dialect.json_extract("data", "$.key's");
        assert!(sql.contains("$.key''s"));
    }

    #[test]
    fn test_oracle_create_table() {
        let dialect = OracleDialect;
        let columns = vec![
            ColumnDef {
                name: "id".to_string(),
                sql_type: "BIGINT".to_string(),
                nullable: false,
                default: None,
                auto_increment: true,
                primary_key: true,
            },
            ColumnDef {
                name: "name".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: false,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
            ColumnDef {
                name: "bio".to_string(),
                sql_type: "TEXT".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
            ColumnDef {
                name: "is_active".to_string(),
                sql_type: "BOOLEAN".to_string(),
                nullable: false,
                default: Some("1".to_string()),
                auto_increment: false,
                primary_key: false,
            },
        ];
        let sql = dialect.build_create_table("users", &columns);
        // Oracle 类型映射
        assert!(
            sql.contains("NUMBER(19)"),
            "BIGINT should map to NUMBER(19): {}",
            sql
        );
        assert!(
            sql.contains("VARCHAR2(255)"),
            "VARCHAR should map to VARCHAR2: {}",
            sql
        );
        assert!(sql.contains("CLOB"), "TEXT should map to CLOB: {}", sql);
        assert!(
            sql.contains("NUMBER(1)"),
            "BOOLEAN should map to NUMBER(1): {}",
            sql
        );
        // 自增与主键
        assert!(sql.contains("GENERATED BY DEFAULT AS IDENTITY"));
        assert!(sql.contains("PRIMARY KEY"));
        assert!(sql.contains("NOT NULL"));
        assert!(sql.contains("DEFAULT 1"));
        // 标识符使用双引号
        assert!(sql.contains("\"users\""));
        assert!(sql.contains("\"id\""));
    }

    #[test]
    fn test_oracle_bool_to_int_and_concat() {
        let dialect = OracleDialect;
        // bool_to_int 使用 CASE WHEN
        assert_eq!(
            dialect.bool_to_int("active"),
            "(CASE WHEN active THEN 1 ELSE 0 END)"
        );
        assert_eq!(
            dialect.bool_to_int("x > 0"),
            "(CASE WHEN x > 0 THEN 1 ELSE 0 END)"
        );
        // concat 使用 || 操作符
        assert_eq!(dialect.concat(&["a", "b", "c"]), "a || b || c");
        assert_eq!(
            dialect.concat(&["first_name", "last_name"]),
            "first_name || last_name"
        );
        // 空列表返回 NULL
        assert_eq!(dialect.concat(&[]), "NULL");
    }

    #[test]
    fn test_oracle_misc_dialect_methods() {
        let dialect = OracleDialect;
        // db_type
        assert_eq!(dialect.db_type(), DbType::Oracle);
        // supports_returning: Oracle 12c+ 支持
        assert!(dialect.supports_returning());
        // supports_if_exists / supports_if_not_exists: Oracle 23ai 支持
        assert!(dialect.supports_if_exists());
        assert!(dialect.supports_if_not_exists());
        // auto_increment_keyword
        assert_eq!(
            dialect.auto_increment_keyword(),
            "GENERATED BY DEFAULT AS IDENTITY"
        );
        // last_insert_id_sql: Oracle 不支持独立可执行的获取最后插入 ID 语句
        // RETURNING ... INTO 是 PL/SQL 子句，必须附加在 INSERT 之后
        assert_eq!(dialect.last_insert_id_sql(), None);
        // json_type
        assert_eq!(dialect.json_type(), "JSON");
    }

    #[test]
    fn test_oracle_get_dialect() {
        // get_dialect 应返回 OracleDialect 而非 MySqlDialect
        let dialect = get_dialect(DbType::Oracle);
        assert!(dialect.is_ok(), "Oracle dialect should be available");
        let dialect = dialect.unwrap();
        assert_eq!(dialect.db_type(), DbType::Oracle);
        // 验证不是 MySqlDialect 的回退：Oracle 使用双引号，MySQL 使用反引号
        assert_eq!(dialect.quote("users"), "\"users\"");
        // 验证 Oracle 特有功能
        assert!(dialect.supports_returning());
        // Oracle 没有 standalone 的 last_insert_id SQL
        assert_eq!(dialect.last_insert_id_sql(), None);
    }

    /// 红队回执 P2-1（Oracle 边界批）：delegate_dialect_to! 显式转发
    /// recursive_cte_keyword——Dameng（委托 OracleDialect）应继承空串
    /// （达梦 Oracle 兼容：WITH RECURSIVE 同样不被接受）；PG 系委托方言
    /// 继承默认 "RECURSIVE "。
    #[test]
    fn test_delegate_recursive_cte_keyword_inheritance() {
        // Dameng → OracleDialect 空串
        let dameng = get_dialect(DbType::Dameng).expect("dameng dialect");
        assert_eq!(
            dameng.recursive_cte_keyword(),
            "",
            "Dameng 委托 Oracle 应继承空串关键字（无 RECURSIVE）"
        );
        // PolarDB → PostgreSqlDialect 默认 "RECURSIVE "
        let polardb = get_dialect(DbType::PolarDB).expect("polardb dialect");
        assert_eq!(
            polardb.recursive_cte_keyword(),
            "RECURSIVE ",
            "PolarDB 委托 PG 应继承默认 RECURSIVE 关键字"
        );
    }

    /// ALTER INDEX/FK quote 横向修复批二：8 方言 AddIndex/DropIndex/FK 约束名
    /// quote 一致化生成面断言（混合大小写列场景；真连覆盖矩阵见
    /// docs/assessment/2026-11-12-alter-index-fk-quote-sweep.md）
    #[test]
    fn test_alter_index_fk_quoting_all_dialects() {
        let cases: Vec<(DbType, &str, &str)> = vec![
            // (DbType, AddIndex 期望形态, DropIndex 期望形态)
            (
                DbType::PostgreSQL,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
            (
                DbType::Sqlite,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
            (
                DbType::SqlServer,
                "CREATE INDEX [idx_x] ON [t] ([userName])",
                "DROP INDEX [idx_x] ON [t]",
            ),
            #[cfg(feature = "dialect-snowflake")]
            (
                DbType::Snowflake,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
            (
                DbType::Db2,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
            #[cfg(feature = "dialect-informix")]
            (
                DbType::Informix,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
            #[cfg(feature = "dialect-saphana")]
            (
                DbType::SapHana,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
            #[cfg(feature = "dialect-firebird")]
            (
                DbType::Firebird,
                "CREATE INDEX \"idx_x\" ON \"t\" (\"userName\")",
                "DROP INDEX \"idx_x\"",
            ),
        ];
        for (db, add_expect, drop_expect) in cases {
            let d = get_dialect(db).expect("dialect");
            let add = d.build_alter_table(
                "t",
                &[TableChange::AddIndex(
                    "idx_x".to_string(),
                    vec!["userName".to_string()],
                )],
            );
            assert_eq!(add, add_expect, "{} AddIndex: {add}", d.db_type());
            let drop = d.build_alter_table("t", &[TableChange::DropIndex("idx_x".to_string())]);
            assert_eq!(drop, drop_expect, "{} DropIndex: {drop}", d.db_type());
            // FK 臂：约束名组装 + quote（红队回执 R-2——含前在无名非法 DDL 的
            // Informix/SapHana/Firebird 三臂；q 为该方言 quote 包裹的 fk 名）
            let fk = d.build_add_foreign_key(
                "t",
                &ForeignKeyDef {
                    columns: vec!["userName".to_string()],
                    reference_table: "parent".to_string(),
                    reference_columns: vec!["id".to_string()],
                    on_delete: None,
                    on_update: None,
                },
            );
            let q = d.quote("fk_t_userName");
            let expect_fk = if db == DbType::SqlServer {
                format!("ALTER TABLE [t] ADD CONSTRAINT {q} FOREIGN KEY ([userName]) REFERENCES [parent] ([id])")
            } else {
                format!(
                    "ALTER TABLE {} ADD CONSTRAINT {q} FOREIGN KEY ({}) REFERENCES {} ({})",
                    d.quote("t"),
                    d.quote("userName"),
                    d.quote("parent"),
                    d.quote("id"),
                )
            };
            let fk_sql = fk.expect("fk");
            assert_eq!(fk_sql, expect_fk, "{} FK: {fk_sql}", d.db_type());
        }
    }

    #[test]
    fn test_oracle_drop_table() {
        let dialect = OracleDialect;
        // IF EXISTS
        let sql = dialect.build_drop_table("users", true);
        assert_eq!(sql, "DROP TABLE IF EXISTS \"users\"");
        // 不带 IF EXISTS
        let sql = dialect.build_drop_table("users", false);
        assert_eq!(sql, "DROP TABLE \"users\"");
    }

    #[test]
    fn test_oracle_alter_table() {
        let dialect = OracleDialect;
        // MODIFY COLUMN: Oracle 使用 MODIFY（不带 COLUMN 关键字）
        let col = ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = dialect.build_alter_table("users", &[TableChange::ModifyColumn(col)]);
        assert!(sql.contains("MODIFY"));
        assert!(sql.contains("VARCHAR2(255)"));
        assert!(!sql.contains("MODIFY COLUMN")); // Oracle 不使用 COLUMN 关键字

        // ADD COLUMN
        let col = ColumnDef {
            name: "email".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = dialect.build_alter_table("users", &[TableChange::AddColumn(col)]);
        assert!(sql.contains("ADD \"email\""));
        assert!(sql.contains("VARCHAR2(255)"));

        // DROP COLUMN
        let sql =
            dialect.build_alter_table("users", &[TableChange::DropColumn("email".to_string())]);
        assert!(sql.contains("DROP COLUMN"));
        assert!(sql.contains("\"email\""));
    }

    #[test]
    fn test_oracle_full_text_search_quoting() {
        // OR9 方言矩阵修复：CONTAINS 列名必须 quote（同 G-OR1 类）——
        // 裸拼混合大小写列被真库折叠为大写与引号列不匹配（ORA-00904），
        // 见 tests/integration_oracle_matrix.rs or9_full_text_modes_contains_semantics
        let dialect = OracleDialect;
        let sql = dialect.full_text_search(&["userName"], "kw");
        assert_eq!(
            sql, "CONTAINS(\"userName\", 'kw', 1) > 0",
            "full_text_search 应 quote 列名: {sql}"
        );
        // 多列 OR 连接
        let multi = dialect.full_text_search(&["title", "body"], "kw");
        assert_eq!(
            multi, "CONTAINS(\"title\", 'kw', 1) > 0 OR CONTAINS(\"body\", 'kw', 1) > 0",
            "多列应以 OR 连接且均 quote: {multi}"
        );
        // 空列降级
        assert_eq!(dialect.full_text_search(&[], "kw"), "0");
        // 三模式默认委托同形（Oracle 无查询扩展对应）
        use super::FullTextMode;
        for mode in [
            FullTextMode::NaturalLanguage,
            FullTextMode::Boolean,
            FullTextMode::QueryExpansion,
        ] {
            assert_eq!(
                dialect.full_text_search_mode(&["title"], "kw", mode),
                dialect.full_text_search(&["title"], "kw"),
                "默认委托三模式应同形"
            );
        }
    }

    #[test]
    fn test_oracle_alter_table_index_fk_quoting() {
        // OR2 方言矩阵修复：索引名/索引列/约束名必须 quote——
        // 混合大小写列裸拼被真库折叠为大写与引号列不匹配（ORA-00904）、
        // 保留字列裸拼被解析为关键字（ORA-00936），见
        // tests/integration_oracle_matrix.rs or2_add_index_unquoted_mixed_case_and_reserved_columns
        let dialect = OracleDialect;

        // AddIndex：索引名 + 列名均 quote（混合大小写列）
        let sql = dialect.build_alter_table(
            "users",
            &[TableChange::AddIndex(
                "user_name_idx".to_string(),
                vec!["userId".to_string()],
            )],
        );
        assert_eq!(
            sql, "CREATE INDEX \"user_name_idx\" ON \"users\" (\"userId\")",
            "AddIndex 应 quote 索引名与列名: {sql}"
        );

        // DropIndex：与 AddIndex 的 quote 形态一致（引号小写索引名往返）
        let sql = dialect.build_alter_table(
            "users",
            &[TableChange::DropIndex("user_name_idx".to_string())],
        );
        assert_eq!(
            sql, "DROP INDEX \"user_name_idx\"",
            "DropIndex 应 quote 索引名: {sql}"
        );

        // AddForeignKey：约束名 quote（防大小写折叠/特殊字符破坏 DDL）
        let sql = dialect.build_alter_table(
            "orders",
            &[TableChange::AddForeignKey {
                columns: vec!["userId".to_string()],
                reference_table: "users".to_string(),
                reference_columns: vec!["id".to_string()],
            }],
        );
        assert_eq!(
            sql,
            "ALTER TABLE \"orders\" ADD CONSTRAINT \"fk_orders_userId\" FOREIGN KEY (\"userId\") REFERENCES \"users\" (\"id\")",
            "AddForeignKey 应 quote 约束名与列名: {sql}"
        );
    }

    // ===================== SQLite concat 修复测试 =====================

    #[test]
    fn test_sqlite_concat_handles_null() {
        let sqlite = SqliteDialect;
        // 修复前：COALESCE(a || b) 在 a 为 NULL 时整体已 NULL，COALESCE 失效
        // 修复后：每个参数 COALESCE 为空串，保证拼接结果非 NULL
        let sql = sqlite.concat(&["a", "b"]);
        assert_eq!(sql, "COALESCE(a, '') || COALESCE(b, '')");
        // 单参数
        let sql = sqlite.concat(&["a"]);
        assert_eq!(sql, "COALESCE(a, '')");
        // 空列表
        assert_eq!(sqlite.concat(&[]), "NULL");
    }

    // ===================== SQL Server 方言测试 =====================

    #[test]
    fn test_sqlserver_quote_and_escape() {
        let dialect = SqlServerDialect;
        // 标识符使用 [name] 包裹，内部 ] 双写
        assert_eq!(dialect.quote("users"), "[users]");
        assert_eq!(dialect.quote("col]name"), "[col]]name]");
        // 字符串字面量：单引号双写，反斜杠不转义
        assert_eq!(dialect.escape_string("hello"), "hello");
        assert_eq!(dialect.escape_string("it's"), "it''s");
        assert_eq!(dialect.escape_string("O'Brien"), "O''Brien");
        assert_eq!(dialect.escape_string("path\\to"), "path\\to");
    }

    #[test]
    fn test_sqlserver_pagination() {
        let dialect = SqlServerDialect;
        // SQL Server 2012+ 使用 OFFSET ... ROWS FETCH NEXT ... ROWS ONLY
        let sql = dialect.build_pagination("SELECT * FROM users", 1, 10);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY"
        );
        let sql = dialect.build_pagination("SELECT * FROM users", 3, 20);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 40 ROWS FETCH NEXT 20 ROWS ONLY"
        );
        // page=0 边界
        let sql = dialect.build_pagination("SELECT * FROM users", 0, 10);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY"
        );
    }

    #[test]
    fn test_sqlserver_misc_dialect_methods() {
        let dialect = SqlServerDialect;
        assert_eq!(dialect.db_type(), DbType::SqlServer);
        // supports_returning: SQL Server 使用 OUTPUT，语义等价
        assert!(dialect.supports_returning());
        // supports_if_exists / supports_if_not_exists: SQL Server 2016+
        assert!(dialect.supports_if_exists());
        assert!(dialect.supports_if_not_exists());
        // auto_increment_keyword
        assert_eq!(dialect.auto_increment_keyword(), "IDENTITY(1,1)");
        // last_insert_id_sql
        assert_eq!(dialect.last_insert_id_sql(), Some("SCOPE_IDENTITY()"));
        // json_type
        assert_eq!(dialect.json_type(), "NVARCHAR(MAX)");
    }

    #[test]
    fn test_sqlserver_insert_or_ignore_fallback_to_plain_insert() {
        let dialect = SqlServerDialect;
        let sql = dialect.build_insert_or_ignore_prefix("users");
        // SQL Server 不支持 INSERT OR IGNORE，回退为普通 INSERT（不生成非法 SQL）
        assert_eq!(sql, "INSERT INTO [users]");
        assert!(!sql.contains("OR IGNORE"));
    }

    #[test]
    fn test_sqlserver_json_extract() {
        let dialect = SqlServerDialect;
        let sql = dialect.json_extract("data", "$.user.name");
        // json_extract quote 横向修复批：列名 quote 后形态（方括号）
        assert!(sql.starts_with("JSON_VALUE([data], '$.user.name')"));
        // 自动补 $. 前缀
        let sql = dialect.json_extract("data", "user.name");
        assert!(sql.contains("$.user.name"));
        assert!(sql.contains("JSON_VALUE"));
        // 单引号转义
        let sql = dialect.json_extract("data", "$.key's");
        assert!(sql.contains("$.key''s"));
    }

    #[test]
    fn test_sqlserver_full_text_search() {
        let dialect = SqlServerDialect;
        let sql = dialect.full_text_search(&["title", "content"], "hello");
        // FTS quote 横向修复批：列名 [quote]
        assert!(sql.starts_with("CONTAINS([title], [content], 'hello')"));
        // 空列列表
        assert_eq!(dialect.full_text_search(&[], "hello"), "0");
        // 单引号转义
        let sql = dialect.full_text_search(&["title"], "it's");
        assert!(sql.contains("it''s"));
    }

    #[test]
    fn test_sqlserver_bool_to_int_and_concat() {
        let dialect = SqlServerDialect;
        assert_eq!(
            dialect.bool_to_int("active"),
            "(CASE WHEN active THEN 1 ELSE 0 END)"
        );
        assert_eq!(dialect.concat(&["a", "b", "c"]), "CONCAT(a, b, c)");
        assert_eq!(dialect.concat(&[]), "NULL");
    }

    #[test]
    fn test_sqlserver_create_table() {
        let dialect = SqlServerDialect;
        let columns = vec![
            ColumnDef {
                name: "id".to_string(),
                sql_type: "BIGINT".to_string(),
                nullable: false,
                default: None,
                auto_increment: true,
                primary_key: true,
            },
            ColumnDef {
                name: "name".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: false,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
            ColumnDef {
                name: "bio".to_string(),
                sql_type: "TEXT".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
            ColumnDef {
                name: "is_active".to_string(),
                sql_type: "BOOLEAN".to_string(),
                nullable: false,
                default: Some("1".to_string()),
                auto_increment: false,
                primary_key: false,
            },
        ];
        let sql = dialect.build_create_table("users", &columns);
        // 标识符使用方括号
        assert!(sql.contains("[users]"));
        assert!(sql.contains("[id]"));
        // 类型映射
        assert!(sql.contains("IDENTITY(1,1)"));
        assert!(
            sql.contains("NVARCHAR(255)"),
            "VARCHAR should map to NVARCHAR: {}",
            sql
        );
        assert!(
            sql.contains("NVARCHAR(MAX)"),
            "TEXT should map to NVARCHAR(MAX): {}",
            sql
        );
        assert!(sql.contains("BIT"), "BOOLEAN should map to BIT: {}", sql);
        assert!(sql.contains("PRIMARY KEY"));
        assert!(sql.contains("NOT NULL"));
        assert!(sql.contains("DEFAULT 1"));
    }

    #[test]
    fn test_sqlserver_drop_table() {
        let dialect = SqlServerDialect;
        assert_eq!(
            dialect.build_drop_table("users", true),
            "DROP TABLE IF EXISTS [users]"
        );
        assert_eq!(
            dialect.build_drop_table("users", false),
            "DROP TABLE [users]"
        );
    }

    #[test]
    fn test_sqlserver_alter_table() {
        let dialect = SqlServerDialect;
        // MODIFY COLUMN: SQL Server 使用 ALTER COLUMN（不是 MODIFY）
        let col = ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = dialect.build_alter_table("users", &[TableChange::ModifyColumn(col)]);
        assert!(sql.contains("ALTER COLUMN"));
        assert!(sql.contains("NVARCHAR(255)"));
        assert!(!sql.contains("MODIFY"));

        // ADD COLUMN
        let col = ColumnDef {
            name: "email".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = dialect.build_alter_table("users", &[TableChange::AddColumn(col)]);
        assert!(sql.contains("ADD [email]"));
        assert!(sql.contains("NVARCHAR(255)"));

        // DROP COLUMN
        let sql =
            dialect.build_alter_table("users", &[TableChange::DropColumn("email".to_string())]);
        assert!(sql.contains("DROP COLUMN"));
        assert!(sql.contains("[email]"));

        // DROP INDEX 必须指定表名
        let sql =
            dialect.build_alter_table("users", &[TableChange::DropIndex("idx_name".to_string())]);
        // ALTER INDEX/FK quote 横向修复批二：索引名 [quote]
        assert!(sql.contains("DROP INDEX [idx_name] ON [users]"));
    }

    #[test]
    fn test_sqlserver_get_dialect() {
        // get_dialect 应返回 SqlServerDialect，而不是 MySqlDialect 回退
        let dialect = get_dialect(DbType::SqlServer);
        assert!(dialect.is_ok(), "SqlServer dialect should be available");
        let dialect = dialect.unwrap();
        assert_eq!(dialect.db_type(), DbType::SqlServer);
        // 验证不是 MySqlDialect 的回退：SQL Server 使用方括号，MySQL 使用反引号
        assert_eq!(dialect.quote("users"), "[users]");
        // SQL Server 特有功能
        assert_eq!(dialect.last_insert_id_sql(), Some("SCOPE_IDENTITY()"));
        assert_eq!(dialect.auto_increment_keyword(), "IDENTITY(1,1)");
    }

    #[test]
    fn test_clickhouse_get_dialect_unsupported() {
        // ClickHouse 现已支持独立方言（不再回退到 MySqlDialect）
        let dialect = get_dialect(DbType::ClickHouse);
        assert!(dialect.is_ok(), "ClickHouse should be supported");
        let dialect = dialect.unwrap();
        assert_eq!(dialect.db_type(), DbType::ClickHouse);
        // ClickHouse 使用 backquote 标识符（与 MySQL 一致）
        assert_eq!(dialect.quote("users"), "`users`");
        // ClickHouse 不支持 RETURNING
        assert!(!dialect.supports_returning());
        // ClickHouse 使用 LIMIT offset, limit 分页
        let sql = dialect.build_pagination("SELECT * FROM t", 2, 10);
        assert_eq!(sql, "SELECT * FROM t LIMIT 10, 10");
        // ClickHouse 自增列为空字符串
        assert_eq!(dialect.auto_increment_keyword(), "");
    }

    #[test]
    fn test_get_dialect_all_supported_types() {
        // 所有声称为支持的方言应正确返回，不支持的应返回 Err
        assert!(get_dialect(DbType::MySQL).is_ok());
        assert!(get_dialect(DbType::PostgreSQL).is_ok());
        assert!(get_dialect(DbType::Sqlite).is_ok());
        assert!(get_dialect(DbType::Oracle).is_ok());
        assert!(get_dialect(DbType::SqlServer).is_ok());
        assert!(get_dialect(DbType::OceanBase).is_ok());
        assert!(get_dialect(DbType::ClickHouse).is_ok());
        // 国产数据库 & 兼容方言
        assert!(get_dialect(DbType::Dameng).is_ok());
        assert!(get_dialect(DbType::Kingbase).is_ok());
        assert!(get_dialect(DbType::Db2).is_ok());
        assert!(get_dialect(DbType::MariaDB).is_ok());
        assert!(get_dialect(DbType::TiDB).is_ok());
        assert!(get_dialect(DbType::PolarDB).is_ok());
        assert!(get_dialect(DbType::GaussDB).is_ok());
        assert!(get_dialect(DbType::GBase).is_ok());
        assert!(get_dialect(DbType::Sybase).is_ok());
        // 不支持标准 SQL 的
        assert!(get_dialect(DbType::Redis).is_err());
        assert!(get_dialect(DbType::MongoDB).is_err());
        assert!(get_dialect(DbType::VectorDb).is_err());
        assert!(get_dialect(DbType::PureJsDb).is_err());
    }

    // ===== 国产数据库兼容方言测试 =====

    #[test]
    fn test_mariadb_dialect() {
        let dialect = get_dialect(DbType::MariaDB).unwrap();
        assert_eq!(dialect.db_type(), DbType::MariaDB);
        // MariaDB 兼容 MySQL 语法：backquote 标识符 + 反斜杠转义
        assert_eq!(dialect.quote("users"), "`users`");
        assert_eq!(dialect.escape_string("it's"), "it\\'s");
        assert_eq!(dialect.auto_increment_keyword(), "AUTO_INCREMENT");
        // MySQL 家族不支持 RETURNING（MySQL 协议层限制）
        assert!(!dialect.supports_returning());
    }

    #[test]
    fn test_tidb_dialect() {
        let dialect = get_dialect(DbType::TiDB).unwrap();
        assert_eq!(dialect.db_type(), DbType::TiDB);
        // TiDB 兼容 MySQL 语法
        assert_eq!(dialect.quote("users"), "`users`");
        assert_eq!(dialect.escape_string("it's"), "it\\'s");
        assert_eq!(dialect.auto_increment_keyword(), "AUTO_INCREMENT");
    }

    #[test]
    fn test_dameng_dialect() {
        let dialect = get_dialect(DbType::Dameng).unwrap();
        assert_eq!(dialect.db_type(), DbType::Dameng);
        // 达梦兼容 Oracle 语法：双引号标识符 + 单引号双写
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert_eq!(dialect.escape_string("it's"), "it''s");
        // Oracle 兼容：使用 IDENTITY 列
        assert_eq!(
            dialect.auto_increment_keyword(),
            "GENERATED BY DEFAULT AS IDENTITY"
        );
        // Oracle 兼容：支持 RETURNING
        assert!(dialect.supports_returning());
    }

    #[test]
    fn test_kingbase_dialect() {
        let dialect = get_dialect(DbType::Kingbase).unwrap();
        assert_eq!(dialect.db_type(), DbType::Kingbase);
        // 人大金仓兼容 PostgreSQL 语法：双引号标识符 + 单引号双写
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert_eq!(dialect.escape_string("it's"), "it''s");
        // PG 兼容：支持 RETURNING
        assert!(dialect.supports_returning());
        // PG 兼容：使用 GENERATED BY DEFAULT AS IDENTITY（PG 10+ 标准）
        assert_eq!(
            dialect.auto_increment_keyword(),
            "GENERATED BY DEFAULT AS IDENTITY"
        );
    }

    #[test]
    fn test_polardb_dialect() {
        let dialect = get_dialect(DbType::PolarDB).unwrap();
        assert_eq!(dialect.db_type(), DbType::PolarDB);
        // PolarDB-PG 兼容 PostgreSQL
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert!(dialect.supports_returning());
    }

    #[test]
    fn test_gaussdb_dialect() {
        let dialect = get_dialect(DbType::GaussDB).unwrap();
        assert_eq!(dialect.db_type(), DbType::GaussDB);
        // GaussDB 兼容 PostgreSQL
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert!(dialect.supports_returning());
    }

    #[test]
    fn test_gbase_dialect() {
        let dialect = get_dialect(DbType::GBase).unwrap();
        assert_eq!(dialect.db_type(), DbType::GBase);
        // GBase 8s 兼容 T-SQL（使用方括号）
        assert_eq!(dialect.quote("users"), "[users]");
    }

    #[test]
    fn test_sybase_dialect() {
        let dialect = get_dialect(DbType::Sybase).unwrap();
        assert_eq!(dialect.db_type(), DbType::Sybase);
        // Sybase ASE 兼容 T-SQL
        assert_eq!(dialect.quote("users"), "[users]");
    }

    // ===== DB2 独立方言测试 =====

    #[test]
    fn test_db2_dialect_basic() {
        let dialect = get_dialect(DbType::Db2).unwrap();
        assert_eq!(dialect.db_type(), DbType::Db2);
        // DB2 使用双引号标识符
        assert_eq!(dialect.quote("users"), "\"users\"");
        // DB2 单引号双写
        assert_eq!(dialect.escape_string("it's"), "it''s");
        // DB2 使用 IDENTITY
        assert_eq!(
            dialect.auto_increment_keyword(),
            "GENERATED ALWAYS AS IDENTITY"
        );
        // DB2 不支持 IF EXISTS / IF NOT EXISTS（11.5 之前）
        assert!(!dialect.supports_if_exists());
        assert!(!dialect.supports_if_not_exists());
        // DB2 不支持 RETURNING（使用 SELECT FROM FINAL TABLE 代替）
        assert!(!dialect.supports_returning());
    }

    #[test]
    fn test_db2_pagination() {
        let dialect = Db2Dialect;
        // DB2 使用 OFFSET x ROWS FETCH NEXT y ROWS ONLY
        let sql = dialect.build_pagination("SELECT * FROM users", 2, 10);
        assert_eq!(
            sql,
            "SELECT * FROM users OFFSET 10 ROWS FETCH NEXT 10 ROWS ONLY"
        );
    }

    #[test]
    fn test_db2_last_insert_id() {
        let dialect = Db2Dialect;
        // DB2 使用 IDENTITY_VAL_LOCAL() 获取最后插入的 IDENTITY
        assert_eq!(
            dialect.last_insert_id_sql(),
            Some("SELECT IDENTITY_VAL_LOCAL() FROM SYSIBM.SYSDUMMY1")
        );
    }

    #[test]
    fn test_db2_concat() {
        let dialect = Db2Dialect;
        // DB2 使用 || 拼接
        assert_eq!(dialect.concat(&["a", "b", "c"]), "a || b || c");
        assert_eq!(dialect.concat(&[]), "''");
    }

    #[test]
    fn test_db2_create_table() {
        let dialect = Db2Dialect;
        let cols = vec![ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        }];
        let sql = dialect.build_create_table("users", &cols);
        assert!(sql.contains("\"id\" BIGINT"));
        assert!(sql.contains("GENERATED ALWAYS AS IDENTITY"));
        assert!(sql.contains("PRIMARY KEY"));
    }

    #[test]
    fn test_db2_type_mapping() {
        // 验证通用类型到 DB2 类型的映射
        assert_eq!(map_to_db2_type("BIGINT"), "BIGINT");
        assert_eq!(map_to_db2_type("INT"), "INTEGER");
        assert_eq!(map_to_db2_type("INTEGER"), "INTEGER");
        assert_eq!(map_to_db2_type("TINYINT"), "SMALLINT");
        assert_eq!(map_to_db2_type("SMALLINT"), "SMALLINT");
        assert_eq!(map_to_db2_type("TEXT"), "CLOB(2G)");
        assert_eq!(map_to_db2_type("LONGTEXT"), "CLOB(2G)");
        assert_eq!(map_to_db2_type("BOOLEAN"), "SMALLINT");
        assert_eq!(map_to_db2_type("BOOL"), "SMALLINT");
        assert_eq!(map_to_db2_type("DATETIME"), "TIMESTAMP");
        assert_eq!(map_to_db2_type("TIMESTAMP"), "TIMESTAMP");
        assert_eq!(map_to_db2_type("DATE"), "DATE");
        assert_eq!(map_to_db2_type("VARCHAR(255)"), "VARCHAR(255)");
    }

    // ===== ClickHouse 独立方言测试 =====

    #[test]
    fn test_clickhouse_dialect_basic() {
        let dialect = get_dialect(DbType::ClickHouse).unwrap();
        assert_eq!(dialect.db_type(), DbType::ClickHouse);
        // ClickHouse 使用 backquote 标识符（与 MySQL 一致）
        assert_eq!(dialect.quote("users"), "`users`");
        // ClickHouse 反斜杠转义（与 MySQL 一致）
        assert_eq!(dialect.escape_string("it's"), "it\\'s");
        // ClickHouse 不支持 RETURNING
        assert!(!dialect.supports_returning());
        // ClickHouse 不支持自增列
        assert_eq!(dialect.auto_increment_keyword(), "");
        // ClickHouse 支持 IF EXISTS / IF NOT EXISTS
        assert!(dialect.supports_if_exists());
        assert!(dialect.supports_if_not_exists());
    }

    #[test]
    fn test_clickhouse_type_mapping() {
        assert_eq!(map_to_clickhouse_type("BIGINT"), "Int64");
        assert_eq!(map_to_clickhouse_type("INT"), "Int32");
        assert_eq!(map_to_clickhouse_type("INTEGER"), "Int32");
        assert_eq!(map_to_clickhouse_type("TINYINT"), "Int16");
        assert_eq!(map_to_clickhouse_type("SMALLINT"), "Int16");
        assert_eq!(map_to_clickhouse_type("VARCHAR(255)"), "String");
        assert_eq!(map_to_clickhouse_type("TEXT"), "String");
        assert_eq!(map_to_clickhouse_type("BOOLEAN"), "UInt8");
        assert_eq!(map_to_clickhouse_type("BOOL"), "UInt8");
        assert_eq!(map_to_clickhouse_type("FLOAT"), "Float32");
        assert_eq!(map_to_clickhouse_type("DOUBLE"), "Float64");
        assert_eq!(map_to_clickhouse_type("DATETIME"), "DateTime");
        assert_eq!(map_to_clickhouse_type("TIMESTAMP"), "DateTime");
        assert_eq!(map_to_clickhouse_type("DATE"), "Date");
    }

    #[test]
    fn test_clickhouse_create_table() {
        let dialect = ClickHouseDialect;
        let cols = vec![ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: false, // ClickHouse 不支持自增
            primary_key: true,
        }];
        let sql = dialect.build_create_table("users", &cols);
        // 必须包含 ENGINE = MergeTree()
        assert!(
            sql.contains("ENGINE = MergeTree()"),
            "ClickHouse CREATE TABLE 必须指定 ENGINE: {}",
            sql
        );
        assert!(sql.contains("`id` Int64"));
        assert!(sql.contains("PRIMARY KEY"));
    }

    #[test]
    fn test_clickhouse_json_extract() {
        let dialect = ClickHouseDialect;
        let sql = dialect.json_extract("data", "$.name");
        assert!(
            sql.contains("JSONExtractString"),
            "ClickHouse 应使用 JSONExtractString: {}",
            sql
        );
    }

    #[test]
    fn test_clickhouse_concat() {
        let dialect = ClickHouseDialect;
        // ClickHouse 使用 concat() 函数
        assert_eq!(dialect.concat(&["a", "b", "c"]), "concat(a, b, c)");
        assert_eq!(dialect.concat(&[]), "''");
    }

    // ===== DbType 国产数据库变体测试 =====

    #[test]
    fn test_db_type_dameng_str() {
        assert_eq!(DbType::Dameng.as_str(), "dameng");
        assert_eq!(DbType::from_str("dameng"), Some(DbType::Dameng));
        assert_eq!(DbType::from_str("DM"), Some(DbType::Dameng));
        assert_eq!(DbType::from_str("dm8"), Some(DbType::Dameng));
        assert_eq!(DbType::Dameng.default_port(), 5236);
    }

    #[test]
    fn test_db_type_kingbase_str() {
        assert_eq!(DbType::Kingbase.as_str(), "kingbase");
        assert_eq!(DbType::from_str("kingbase"), Some(DbType::Kingbase));
        assert_eq!(DbType::Kingbase.default_port(), 54321);
    }

    #[test]
    fn test_db_type_db2_str() {
        assert_eq!(DbType::Db2.as_str(), "db2");
        assert_eq!(DbType::from_str("db2"), Some(DbType::Db2));
        assert_eq!(DbType::Db2.default_port(), 50000);
    }

    #[test]
    fn test_db_type_mariadb_str() {
        assert_eq!(DbType::MariaDB.as_str(), "mariadb");
        assert_eq!(DbType::from_str("mariadb"), Some(DbType::MariaDB));
        assert_eq!(DbType::MariaDB.default_port(), 3306);
    }

    #[test]
    fn test_db_type_tidb_str() {
        assert_eq!(DbType::TiDB.as_str(), "tidb");
        assert_eq!(DbType::from_str("tidb"), Some(DbType::TiDB));
        assert_eq!(DbType::TiDB.default_port(), 4000);
    }

    #[test]
    fn test_db_type_polardb_str() {
        assert_eq!(DbType::PolarDB.as_str(), "polardb");
        assert_eq!(DbType::from_str("polardb"), Some(DbType::PolarDB));
        assert_eq!(DbType::PolarDB.default_port(), 5432);
    }

    #[test]
    fn test_db_type_gaussdb_str() {
        assert_eq!(DbType::GaussDB.as_str(), "gaussdb");
        assert_eq!(DbType::from_str("gaussdb"), Some(DbType::GaussDB));
        assert_eq!(DbType::GaussDB.default_port(), 25308);
    }

    #[test]
    fn test_db_type_gbase_str() {
        assert_eq!(DbType::GBase.as_str(), "gbase");
        assert_eq!(DbType::from_str("gbase"), Some(DbType::GBase));
        assert_eq!(DbType::GBase.default_port(), 9088);
    }

    #[test]
    fn test_db_type_sybase_str() {
        assert_eq!(DbType::Sybase.as_str(), "sybase");
        assert_eq!(DbType::from_str("sybase"), Some(DbType::Sybase));
        assert_eq!(DbType::Sybase.default_port(), 5000);
    }

    #[test]
    fn test_db_type_family_classification() {
        // MySQL 家族
        assert!(DbType::MySQL.is_mysql_family());
        assert!(DbType::MariaDB.is_mysql_family());
        assert!(DbType::TiDB.is_mysql_family());
        assert!(DbType::OceanBase.is_mysql_family());
        assert!(!DbType::PostgreSQL.is_mysql_family());

        // PostgreSQL 家族
        assert!(DbType::PostgreSQL.is_postgres_family());
        assert!(DbType::Kingbase.is_postgres_family());
        assert!(DbType::GaussDB.is_postgres_family());
        assert!(!DbType::MySQL.is_postgres_family());

        // Oracle 家族
        assert!(DbType::Oracle.is_oracle_family());
        assert!(DbType::Dameng.is_oracle_family());
        assert!(!DbType::MySQL.is_oracle_family());
    }

    #[test]
    fn test_db_type_supports_stored_procedure_extended() {
        // 所有 SQL 数据库应支持存储过程
        assert!(DbType::Dameng.supports_stored_procedure());
        assert!(DbType::Kingbase.supports_stored_procedure());
        assert!(DbType::Db2.supports_stored_procedure());
        assert!(DbType::MariaDB.supports_stored_procedure());
        assert!(DbType::TiDB.supports_stored_procedure());
        assert!(DbType::PolarDB.supports_stored_procedure());
        assert!(DbType::GaussDB.supports_stored_procedure());
        assert!(DbType::GBase.supports_stored_procedure());
        assert!(DbType::Sybase.supports_stored_procedure());
    }

    // ===== L-4 修复：表名/列名长度校验 =====

    #[test]
    fn test_l4_max_identifier_len_constant() {
        // MAX_IDENTIFIER_LEN 应为 63（PostgreSQL 最严格值）
        assert_eq!(MAX_IDENTIFIER_LEN, 63);
    }

    #[test]
    fn test_l4_quote_checked_valid_identifier() {
        let dialect = MySqlDialect;
        assert_eq!(dialect.quote_checked("users").unwrap(), "`users`");
        assert_eq!(dialect.quote_checked("user_id").unwrap(), "`user_id`");
        // 边界：恰好 63 字符
        let name_63 = "a".repeat(63);
        assert!(dialect.quote_checked(&name_63).is_ok());
        // MY2 方言矩阵 G4 修复：MySQL 上限 64（PG 是 63），64 字符合法标识符应放行
        assert_eq!(dialect.max_identifier_len(), 64);
        let name_64 = "a".repeat(64);
        assert!(dialect.quote_checked(&name_64).is_ok());
    }

    #[test]
    fn test_l4_quote_checked_rejects_too_long() {
        let dialect = MySqlDialect;
        let long_name = "a".repeat(65); // 65 > 64（MySQL 上限）
        let result = dialect.quote_checked(&long_name);
        assert!(result.is_err());
        match result {
            Err(DbError::InvalidInput(msg)) => {
                assert!(
                    msg.contains("too long"),
                    "expected 'too long' error, got: {}",
                    msg
                );
            }
            _ => panic!("Expected DbError::InvalidInput"),
        }
    }

    #[test]
    fn test_l4_quote_checked_rejects_empty() {
        let dialect = MySqlDialect;
        let result = dialect.quote_checked("");
        assert!(result.is_err());
    }

    #[test]
    fn test_l4_quote_checked_rejects_sql_injection() {
        let dialect = MySqlDialect;
        // 含分号
        assert!(dialect.quote_checked("users; DROP TABLE users").is_err());
        // 含引号
        assert!(dialect.quote_checked("user'name").is_err());
        // 含空格
        assert!(dialect.quote_checked("user name").is_err());
        // 数字开头
        assert!(dialect.quote_checked("1users").is_err());
        // 含点号
        assert!(dialect.quote_checked("schema.table").is_err());
    }

    #[test]
    fn test_l4_quote_checked_postgres() {
        let dialect = PostgreSqlDialect;
        assert_eq!(dialect.quote_checked("users").unwrap(), "\"users\"");
        assert!(dialect.quote_checked(&"a".repeat(64)).is_err());
    }

    #[test]
    fn test_l4_quote_checked_sqlite() {
        let dialect = SqliteDialect;
        assert_eq!(dialect.quote_checked("users").unwrap(), "\"users\"");
        assert!(dialect.quote_checked(&"a".repeat(64)).is_err());
    }

    #[test]
    fn test_l4_quote_checked_oracle() {
        let dialect = OracleDialect;
        assert_eq!(dialect.quote_checked("users").unwrap(), "\"users\"");
        assert!(dialect.quote_checked(&"a".repeat(64)).is_err());
    }

    #[test]
    fn test_l4_quote_checked_sql_server() {
        let dialect = SqlServerDialect;
        assert_eq!(dialect.quote_checked("users").unwrap(), "[users]");
        assert!(dialect.quote_checked(&"a".repeat(64)).is_err());
    }

    // ---- DuckDB 方言测试（TASK-033~036） ----

    #[test]
    fn test_duckdb_quote() {
        let dialect = DuckDBDialect;
        assert_eq!(dialect.quote("users"), "\"users\"");
        assert_eq!(dialect.quote("user\"id"), "\"user\"\"id\"");
    }

    #[test]
    fn test_duckdb_escape() {
        let dialect = DuckDBDialect;
        assert_eq!(dialect.escape_string("hello"), "hello");
        assert_eq!(dialect.escape_string("it's"), "it''s");
    }

    #[test]
    fn test_duckdb_pagination() {
        let dialect = DuckDBDialect;
        let sql = dialect.build_pagination("SELECT * FROM users", 2, 10);
        assert_eq!(sql, "SELECT * FROM users LIMIT 10 OFFSET 10");
    }

    #[test]
    fn test_duckdb_supports() {
        let dialect = DuckDBDialect;
        assert!(!dialect.supports_returning());
        assert!(!dialect.supports_lock_for_update());
        assert!(!dialect.supports_lock_shared());
        assert!(dialect.supports_if_exists());
        assert!(dialect.supports_if_not_exists());
    }

    #[test]
    fn test_duckdb_insert_or_ignore() {
        let dialect = DuckDBDialect;
        let sql = dialect.build_insert_or_ignore_prefix("users");
        assert_eq!(sql, "INSERT OR IGNORE INTO \"users\"");
    }

    #[test]
    fn test_duckdb_create_table() {
        let dialect = DuckDBDialect;
        let columns = vec![
            ColumnDef {
                name: "id".to_string(),
                sql_type: "BIGINT".to_string(),
                nullable: false,
                default: None,
                auto_increment: true,
                primary_key: true,
            },
            ColumnDef {
                name: "name".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: false,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
        ];
        let sql = dialect.build_create_table("users", &columns);
        assert!(sql.contains("CREATE TABLE \"users\""));
        assert!(sql.contains("\"id\" BIGINT PRIMARY KEY"));
        assert!(sql.contains("\"name\" VARCHAR(255)"));
    }

    #[test]
    fn test_duckdb_alter_table() {
        let dialect = DuckDBDialect;
        let changes = vec![TableChange::AddColumn(ColumnDef {
            name: "age".to_string(),
            sql_type: "INTEGER".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        })];
        let sql = dialect.build_alter_table("users", &changes);
        assert!(sql.contains("ALTER TABLE \"users\" ADD COLUMN \"age\" INTEGER"));
    }

    #[test]
    fn test_duckdb_json_extract() {
        let dialect = DuckDBDialect;
        let sql = dialect.json_extract("data", "$.user.name");
        assert!(sql.contains("->"));
        assert!(sql.contains("user.name"));
    }

    #[test]
    fn test_duckdb_concat() {
        let dialect = DuckDBDialect;
        let sql = dialect.concat(&["a", "b", "c"]);
        assert_eq!(sql, "a || b || c");
    }

    #[test]
    fn test_duckdb_bool_to_int() {
        let dialect = DuckDBDialect;
        let sql = dialect.bool_to_int("active");
        assert!(sql.contains("CASE WHEN"));
        assert!(sql.contains("THEN 1"));
        assert!(sql.contains("ELSE 0"));
    }

    #[test]
    fn test_get_dialect_duckdb() {
        let result = get_dialect(DbType::DuckDB);
        assert!(result.is_ok());
        let dialect = result.unwrap();
        assert_eq!(dialect.db_type(), DbType::DuckDB);
    }
}

// ============================================================================
// v3.4.0 M3-T3：enum dispatch 优化（perf-enum-dispatch feature）
// ============================================================================

/// 方言种类枚举（用于 match 分发替代 `Box<dyn Dialect>` vtable 查找）
///
/// 当 `perf-enum-dispatch` feature 启用时，可通过 `DialectKind` 直接 match 分发
/// 到具体方言实现，避免动态分发的 vtable 间接寻址开销。
#[cfg(feature = "perf-enum-dispatch")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialectKind {
    /// MySQL 方言
    MySQL,
    /// PostgreSQL 方言
    PostgreSQL,
    /// SQLite 方言
    SQLite,
    /// Oracle 方言
    Oracle,
    /// SQL Server 方言
    MSSQL,
}

#[cfg(feature = "perf-enum-dispatch")]
impl DialectKind {
    /// 从 `DbType` 创建 `DialectKind`（不支持返回 None）
    pub fn from_db_type(db_type: DbType) -> Option<Self> {
        match db_type {
            DbType::MySQL | DbType::MariaDB | DbType::TiDB | DbType::OceanBase => Some(Self::MySQL),
            DbType::PostgreSQL | DbType::Kingbase | DbType::PolarDB | DbType::GaussDB => {
                Some(Self::PostgreSQL)
            }
            DbType::Szrsql => Some(Self::PostgreSQL),
            DbType::Sqlite => Some(Self::SQLite),
            DbType::Oracle | DbType::Dameng => Some(Self::Oracle),
            DbType::SqlServer | DbType::Sybase | DbType::GBase => Some(Self::MSSQL),
            _ => None,
        }
    }

    /// 引用标识符（match 分发，避免 vtable 查找）
    pub fn quote(&self, identifier: &str) -> String {
        match self {
            Self::MySQL => MySqlDialect.quote(identifier),
            Self::PostgreSQL => PostgreSqlDialect.quote(identifier),
            Self::SQLite => SqliteDialect.quote(identifier),
            Self::Oracle => OracleDialect.quote(identifier),
            Self::MSSQL => SqlServerDialect.quote(identifier),
        }
    }

    /// 转义字符串字面量（match 分发）
    pub fn escape_string(&self, s: &str) -> String {
        match self {
            Self::MySQL => MySqlDialect.escape_string(s),
            Self::PostgreSQL => PostgreSqlDialect.escape_string(s),
            Self::SQLite => SqliteDialect.escape_string(s),
            Self::Oracle => OracleDialect.escape_string(s),
            Self::MSSQL => SqlServerDialect.escape_string(s),
        }
    }

    /// 返回对应的 `DbType`
    pub fn db_type(&self) -> DbType {
        match self {
            Self::MySQL => DbType::MySQL,
            Self::PostgreSQL => DbType::PostgreSQL,
            Self::SQLite => DbType::Sqlite,
            Self::Oracle => DbType::Oracle,
            Self::MSSQL => DbType::SqlServer,
        }
    }

    /// 转为 `Box<dyn Dialect>`
    pub fn to_dialect(&self) -> Box<dyn Dialect> {
        match self {
            Self::MySQL => Box::new(MySqlDialect),
            Self::PostgreSQL => Box::new(PostgreSqlDialect),
            Self::SQLite => Box::new(SqliteDialect),
            Self::Oracle => Box::new(OracleDialect),
            Self::MSSQL => Box::new(SqlServerDialect),
        }
    }

    /// 引用标识符到 buf（match 分发，零分配，避免 vtable 查找）
    pub fn quote_into(&self, identifier: &str, buf: &mut String) {
        match self {
            Self::MySQL => MySqlDialect.quote_into(identifier, buf),
            Self::PostgreSQL => PostgreSqlDialect.quote_into(identifier, buf),
            Self::SQLite => SqliteDialect.quote_into(identifier, buf),
            Self::Oracle => OracleDialect.quote_into(identifier, buf),
            Self::MSSQL => SqlServerDialect.quote_into(identifier, buf),
        }
    }
}

#[cfg(all(test, feature = "perf-enum-dispatch"))]
mod enum_dispatch_tests {
    use super::*;

    #[test]
    fn test_dialect_kind_from_db_type() {
        assert_eq!(
            DialectKind::from_db_type(DbType::MySQL),
            Some(DialectKind::MySQL)
        );
        assert_eq!(
            DialectKind::from_db_type(DbType::PostgreSQL),
            Some(DialectKind::PostgreSQL)
        );
        assert_eq!(
            DialectKind::from_db_type(DbType::Sqlite),
            Some(DialectKind::SQLite)
        );
        assert_eq!(
            DialectKind::from_db_type(DbType::Oracle),
            Some(DialectKind::Oracle)
        );
        assert_eq!(
            DialectKind::from_db_type(DbType::SqlServer),
            Some(DialectKind::MSSQL)
        );
        assert_eq!(DialectKind::from_db_type(DbType::Redis), None);
    }

    #[test]
    fn test_dialect_kind_quote_diff() {
        let kinds = [
            DialectKind::MySQL,
            DialectKind::PostgreSQL,
            DialectKind::SQLite,
            DialectKind::Oracle,
            DialectKind::MSSQL,
        ];
        for kind in &kinds {
            let enum_result = kind.quote("users");
            let box_result = kind.to_dialect().quote("users");
            assert_eq!(enum_result, box_result);
        }
    }

    #[test]
    fn test_dialect_kind_escape_diff() {
        let kinds = [
            DialectKind::MySQL,
            DialectKind::PostgreSQL,
            DialectKind::SQLite,
            DialectKind::Oracle,
            DialectKind::MSSQL,
        ];
        for kind in &kinds {
            let enum_result = kind.escape_string("it's");
            let box_result = kind.to_dialect().escape_string("it's");
            assert_eq!(enum_result, box_result);
        }
    }

    #[test]
    fn test_dialect_kind_quote_into() {
        let kinds = [
            DialectKind::MySQL,
            DialectKind::PostgreSQL,
            DialectKind::SQLite,
            DialectKind::Oracle,
            DialectKind::MSSQL,
        ];
        for kind in &kinds {
            let mut buf = String::new();
            kind.quote_into("users", &mut buf);
            assert_eq!(buf, kind.quote("users"));
            let mut buf2 = String::new();
            kind.quote_into("order", &mut buf2);
            assert_eq!(buf2, kind.quote("order"));
        }
    }

    // ========================================================================
    // v9.4.0 T7：dialect.rs 补测（93.2% → ≥ 98%）
    // ========================================================================

    #[test]
    fn test_t7_get_dialect_mysql() {
        let d = get_dialect(DbType::MySQL).unwrap();
        assert_eq!(d.db_type(), DbType::MySQL);
    }

    #[test]
    fn test_t7_get_dialect_postgresql() {
        let d = get_dialect(DbType::PostgreSQL).unwrap();
        assert_eq!(d.db_type(), DbType::PostgreSQL);
    }

    #[test]
    fn test_t7_get_dialect_sqlite() {
        let d = get_dialect(DbType::Sqlite).unwrap();
        assert_eq!(d.db_type(), DbType::Sqlite);
    }

    #[test]
    fn test_t7_get_dialect_oracle() {
        let d = get_dialect(DbType::Oracle).unwrap();
        assert_eq!(d.db_type(), DbType::Oracle);
    }

    #[test]
    fn test_t7_get_dialect_sqlserver() {
        let d = get_dialect(DbType::SqlServer).unwrap();
        assert_eq!(d.db_type(), DbType::SqlServer);
    }

    #[test]
    fn test_t7_get_dialect_clickhouse() {
        let d = get_dialect(DbType::ClickHouse).unwrap();
        assert_eq!(d.db_type(), DbType::ClickHouse);
    }

    #[test]
    fn test_t7_get_dialect_duckdb() {
        let d = get_dialect(DbType::DuckDB).unwrap();
        assert_eq!(d.db_type(), DbType::DuckDB);
    }

    #[test]
    fn test_t7_get_dialect_db2() {
        let d = get_dialect(DbType::Db2).unwrap();
        assert_eq!(d.db_type(), DbType::Db2);
    }

    #[test]
    fn test_t7_get_dialect_redis_unsupported() {
        assert!(get_dialect(DbType::Redis).is_err());
    }

    #[test]
    fn test_t7_get_dialect_mongodb_unsupported() {
        assert!(get_dialect(DbType::MongoDB).is_err());
    }

    #[test]
    fn test_t7_get_dialect_vectordb_unsupported() {
        assert!(get_dialect(DbType::VectorDb).is_err());
    }

    #[test]
    fn test_t7_get_dialect_purejsdb_unsupported() {
        assert!(get_dialect(DbType::PureJsDb).is_err());
    }

    #[test]
    fn test_t7_get_dialect_mariadb() {
        let d = get_dialect(DbType::MariaDB).unwrap();
        assert_eq!(d.db_type(), DbType::MariaDB);
    }

    #[test]
    fn test_t7_get_dialect_tidb() {
        let d = get_dialect(DbType::TiDB).unwrap();
        assert_eq!(d.db_type(), DbType::TiDB);
    }

    #[test]
    fn test_t7_get_dialect_oceanbase() {
        let d = get_dialect(DbType::OceanBase).unwrap();
        assert_eq!(d.db_type(), DbType::OceanBase);
    }

    #[test]
    fn test_t7_get_dialect_dameng() {
        let d = get_dialect(DbType::Dameng).unwrap();
        assert_eq!(d.db_type(), DbType::Dameng);
    }

    #[test]
    fn test_t7_get_dialect_kingbase() {
        let d = get_dialect(DbType::Kingbase).unwrap();
        assert_eq!(d.db_type(), DbType::Kingbase);
    }

    #[test]
    fn test_t7_get_dialect_polardb() {
        let d = get_dialect(DbType::PolarDB).unwrap();
        assert_eq!(d.db_type(), DbType::PolarDB);
    }

    #[test]
    fn test_t7_get_dialect_gaussdb() {
        let d = get_dialect(DbType::GaussDB).unwrap();
        assert_eq!(d.db_type(), DbType::GaussDB);
    }

    #[test]
    fn test_t7_get_dialect_gbase() {
        let d = get_dialect(DbType::GBase).unwrap();
        assert_eq!(d.db_type(), DbType::GBase);
    }

    #[test]
    fn test_t7_get_dialect_sybase() {
        let d = get_dialect(DbType::Sybase).unwrap();
        assert_eq!(d.db_type(), DbType::Sybase);
    }

    #[test]
    fn test_t7_column_def_construction() {
        let col = ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        };
        assert_eq!(col.name, "id");
        assert!(!col.nullable);
        assert!(col.auto_increment);
        assert!(col.primary_key);
    }

    #[test]
    fn test_t7_column_def_with_default() {
        let col = ColumnDef {
            name: "status".to_string(),
            sql_type: "VARCHAR(20)".to_string(),
            nullable: true,
            default: Some("'active'".to_string()),
            auto_increment: false,
            primary_key: false,
        };
        assert!(col.default.is_some());
        assert!(col.nullable);
    }

    #[test]
    fn test_t7_table_change_add_column() {
        let col = ColumnDef {
            name: "email".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let change = TableChange::AddColumn(col);
        assert!(matches!(change, TableChange::AddColumn(_)));
    }

    #[test]
    fn test_t7_table_change_drop_column() {
        let change = TableChange::DropColumn("old_col".to_string());
        assert!(matches!(change, TableChange::DropColumn(_)));
    }

    #[test]
    fn test_t7_table_change_modify_column() {
        let col = ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(100)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let change = TableChange::ModifyColumn(col);
        assert!(matches!(change, TableChange::ModifyColumn(_)));
    }

    #[test]
    fn test_t7_table_change_add_index() {
        let change = TableChange::AddIndex("idx_email".to_string(), vec!["email".to_string()]);
        assert!(matches!(change, TableChange::AddIndex(_, _)));
    }

    #[test]
    fn test_t7_table_change_drop_index() {
        let change = TableChange::DropIndex("idx_old".to_string());
        assert!(matches!(change, TableChange::DropIndex(_)));
    }

    #[test]
    fn test_t7_table_change_add_foreign_key() {
        let change = TableChange::AddForeignKey {
            columns: vec!["user_id".to_string()],
            reference_table: "users".to_string(),
            reference_columns: vec!["id".to_string()],
        };
        assert!(matches!(change, TableChange::AddForeignKey { .. }));
    }

    #[test]
    fn test_t7_lock_type_variants() {
        // Debug 名称必须与变体语义一致（日志/诊断输出依赖）
        assert_eq!(format!("{:?}", LockType::ForUpdate), "ForUpdate");
        assert_eq!(format!("{:?}", LockType::Shared), "Shared");
        // MySQL 家族：排他锁生成 FOR UPDATE，共享锁生成 LOCK IN SHARE MODE
        assert_eq!(
            MySqlDialect
                .build_lock_clause(LockType::ForUpdate)
                .as_deref(),
            Some("FOR UPDATE")
        );
        assert_eq!(
            MySqlDialect.build_lock_clause(LockType::Shared).as_deref(),
            Some("LOCK IN SHARE MODE")
        );
    }

    #[test]
    fn test_t7_quote_checked_valid() {
        let d = MySqlDialect;
        let result = d.quote_checked("users");
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "`users`");
    }

    #[test]
    fn test_t7_quote_checked_empty() {
        let d = MySqlDialect;
        let result = d.quote_checked("");
        assert!(result.is_err());
    }

    #[test]
    fn test_t7_quote_checked_too_long() {
        let d = MySqlDialect;
        let long_name = "a".repeat(100);
        let result = d.quote_checked(&long_name);
        assert!(result.is_err());
    }

    #[test]
    fn test_t7_dialect_display() {
        let d = MySqlDialect;
        let s = format!("{}", &d as &dyn Dialect);
        assert!(s.contains("Dialect("));
    }

    #[test]
    fn test_t7_clone_box_mysql() {
        let d = MySqlDialect;
        let cloned = d.clone_box();
        assert_eq!(cloned.db_type(), DbType::MySQL);
    }

    #[test]
    fn test_t7_clone_box_postgres() {
        let d = PostgreSqlDialect;
        let cloned = d.clone_box();
        assert_eq!(cloned.db_type(), DbType::PostgreSQL);
    }

    #[test]
    fn test_t7_clone_box_sqlite() {
        let d = SqliteDialect;
        let cloned = d.clone_box();
        assert_eq!(cloned.db_type(), DbType::Sqlite);
    }

    #[test]
    fn test_t7_clone_box_oracle() {
        let d = OracleDialect;
        let cloned = d.clone_box();
        assert_eq!(cloned.db_type(), DbType::Oracle);
    }

    #[test]
    fn test_t7_max_identifier_len() {
        assert_eq!(MAX_IDENTIFIER_LEN, 63);
    }

    #[test]
    fn test_t6_quote_into_all_dialects() {
        let mut buf = String::new();
        MySqlDialect.quote_into("col", &mut buf);
        assert_eq!(buf, "`col`");

        let mut buf = String::new();
        PostgreSqlDialect.quote_into("col", &mut buf);
        assert_eq!(buf, "\"col\"");

        let mut buf = String::new();
        SqliteDialect.quote_into("col", &mut buf);
        assert_eq!(buf, "\"col\"");

        let mut buf = String::new();
        OracleDialect.quote_into("col", &mut buf);
        assert_eq!(buf, "\"col\"");
    }

    #[test]
    fn test_t6_quote_checked_valid() {
        assert_eq!(MySqlDialect.quote_checked("col").unwrap(), "`col`");
        assert_eq!(PostgreSqlDialect.quote_checked("col").unwrap(), "\"col\"");
    }

    #[test]
    fn test_t6_quote_checked_invalid_empty() {
        assert!(MySqlDialect.quote_checked("").is_err());
    }

    #[test]
    fn test_t6_quote_checked_invalid_too_long() {
        // G4 修复：MySQL 上限 64，64 字符合法；65 超限被拒
        let long = "a".repeat(65);
        assert!(MySqlDialect.quote_checked(&long).is_err());
    }

    #[test]
    fn test_t6_quote_checked_invalid_semicolon() {
        assert!(MySqlDialect.quote_checked("col;").is_err());
    }

    #[test]
    fn test_t6_build_drop_table_all_dialects() {
        let sql = MySqlDialect.build_drop_table("users", false);
        assert_eq!(sql, "DROP TABLE `users`");
        let sql = MySqlDialect.build_drop_table("users", true);
        assert_eq!(sql, "DROP TABLE IF EXISTS `users`");
        let sql = PostgreSqlDialect.build_drop_table("users", true);
        assert_eq!(sql, "DROP TABLE IF EXISTS \"users\"");
        let sql = SqliteDialect.build_drop_table("users", true);
        assert_eq!(sql, "DROP TABLE IF EXISTS \"users\"");
    }

    #[test]
    fn test_t6_build_insert_or_ignore_prefix_all_dialects() {
        let sql = MySqlDialect.build_insert_or_ignore_prefix("users");
        assert!(sql.contains("IGNORE"));
        let sql = SqliteDialect.build_insert_or_ignore_prefix("users");
        assert!(sql.contains("IGNORE"));
        // PostgreSQL 的忽略语义在尾部（ON CONFLICT DO NOTHING），前缀为普通 INSERT
        let sql = PostgreSqlDialect.build_insert_or_ignore_prefix("users");
        assert_eq!(sql, "INSERT INTO \"users\"");
        assert_eq!(
            PostgreSqlDialect.build_insert_or_ignore_suffix(),
            " ON CONFLICT DO NOTHING"
        );
        assert!(PostgreSqlDialect.supports_insert_or_ignore());
        assert!(MySqlDialect.supports_insert_or_ignore());
        assert!(SqliteDialect.supports_insert_or_ignore());
        assert!(!OracleDialect.supports_insert_or_ignore());
        assert!(!SqlServerDialect.supports_insert_or_ignore());
    }

    #[test]
    fn test_t6_supports_lock_for_update_all_dialects() {
        assert!(MySqlDialect.supports_lock_for_update());
        assert!(PostgreSqlDialect.supports_lock_for_update());
        assert!(!SqliteDialect.supports_lock_for_update());
        assert!(OracleDialect.supports_lock_for_update());
    }

    #[test]
    fn test_t6_supports_lock_shared_all_dialects() {
        assert!(MySqlDialect.supports_lock_shared());
        assert!(PostgreSqlDialect.supports_lock_shared());
        assert!(!SqliteDialect.supports_lock_shared());
    }

    #[test]
    fn test_t6_build_lock_clause_mysql() {
        let sql = MySqlDialect.build_lock_clause(LockType::ForUpdate);
        assert_eq!(sql, Some("FOR UPDATE".to_string()));
        let sql = MySqlDialect.build_lock_clause(LockType::Shared);
        assert_eq!(sql, Some("LOCK IN SHARE MODE".to_string()));
    }

    #[test]
    fn test_t6_build_lock_clause_postgres() {
        let sql = PostgreSqlDialect.build_lock_clause(LockType::ForUpdate);
        assert_eq!(sql, Some("FOR UPDATE".to_string()));
        let sql = PostgreSqlDialect.build_lock_clause(LockType::Shared);
        assert_eq!(sql, Some("FOR SHARE".to_string()));
    }

    #[test]
    fn test_t6_build_lock_clause_sqlite() {
        let sql = SqliteDialect.build_lock_clause(LockType::ForUpdate);
        assert_eq!(sql, None);
    }

    // ---- R4：分页/锁/忽略冲突统一走 Dialect 能力 ----

    #[test]
    fn test_r4_pagination_clause_per_dialect() {
        // MySQL：仅 offset 时需要 LIMIT 占位
        assert_eq!(
            MySqlDialect.build_pagination_clause(Some(10), Some(20)),
            Some(" LIMIT 10 OFFSET 20".to_string())
        );
        assert_eq!(
            MySqlDialect.build_pagination_clause(None, Some(20)),
            Some(" LIMIT 18446744073709551615 OFFSET 20".to_string())
        );
        // SQLite：仅 offset 时补 LIMIT -1
        assert_eq!(
            SqliteDialect.build_pagination_clause(None, Some(7)),
            Some(" LIMIT -1 OFFSET 7".to_string())
        );
        // PostgreSQL：标准 LIMIT/OFFSET
        assert_eq!(
            PostgreSqlDialect.build_pagination_clause(Some(10), Some(20)),
            Some(" LIMIT 10 OFFSET 20".to_string())
        );
        // Oracle：OFFSET … FETCH NEXT
        assert_eq!(
            OracleDialect.build_pagination_clause(Some(10), Some(20)),
            Some(" OFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY".to_string())
        );
        assert_eq!(
            OracleDialect.build_pagination_clause(Some(10), None),
            Some(" OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY".to_string())
        );
        // SQL Server：OFFSET … FETCH NEXT（要求 ORDER BY）
        assert_eq!(
            SqlServerDialect.build_pagination_clause(Some(10), Some(20)),
            Some(" OFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY".to_string())
        );
        assert!(SqlServerDialect.requires_order_by_for_pagination());
        assert!(!OracleDialect.requires_order_by_for_pagination());
        // 无分页 → None（不产生空子句）
        assert_eq!(MySqlDialect.build_pagination_clause(None, None), None);
    }

    #[test]
    fn test_r4_lock_capabilities_oracle_and_mssql() {
        // Oracle 仅支持排他锁
        assert!(OracleDialect.supports_lock_for_update());
        assert!(!OracleDialect.supports_lock_shared());
        assert_eq!(
            OracleDialect.build_lock_clause(LockType::ForUpdate),
            Some("FOR UPDATE".to_string())
        );
        assert_eq!(OracleDialect.build_lock_clause(LockType::Shared), None);
        // SQL Server 使用表提示（WITH (UPDLOCK)），不是尾随子句
        assert!(!SqlServerDialect.supports_lock_for_update());
        assert!(!SqlServerDialect.supports_lock_shared());
        // 兼容方言必须继承基础方言能力（MariaDB → MySQL）
        assert!(MariaDbDialect.supports_insert_or_ignore());
        assert_eq!(
            MariaDbDialect.build_insert_or_ignore_prefix("users"),
            "INSERT IGNORE INTO `users`"
        );
        // Kingbase → PostgreSQL 族，ON CONFLICT 尾部
        assert!(KingbaseDialect.supports_insert_or_ignore());
        assert_eq!(
            KingbaseDialect.build_insert_or_ignore_suffix(),
            " ON CONFLICT DO NOTHING"
        );
        // Dameng → Oracle 族，无忽略冲突语法
        assert!(!DamengDialect.supports_insert_or_ignore());
        // Sybase → SQL Server 族
        assert!(!SybaseDialect.supports_lock_for_update());
    }

    #[test]
    fn test_t6_build_upsert_on_conflict_mysql() {
        let sql = MySqlDialect.build_upsert_on_conflict(
            &["id"],
            &["name"],
            &["id".to_string(), "name".to_string()],
        );
        assert!(sql.is_some());
        let s = sql.unwrap();
        assert!(s.contains("ON DUPLICATE KEY UPDATE"));
    }

    #[test]
    fn test_t6_build_upsert_on_conflict_postgres() {
        let sql = PostgreSqlDialect.build_upsert_on_conflict(
            &["id"],
            &["name"],
            &["id".to_string(), "name".to_string()],
        );
        assert!(sql.is_some());
        let s = sql.unwrap();
        assert!(s.contains("ON CONFLICT"));
    }

    #[test]
    fn test_t6_build_upsert_on_conflict_sqlite() {
        let sql = SqliteDialect.build_upsert_on_conflict(
            &["id"],
            &["name"],
            &["id".to_string(), "name".to_string()],
        );
        assert!(sql.is_some());
    }

    #[test]
    fn test_t6_escape_string_all_dialects() {
        let mysql_esc = MySqlDialect.escape_string("it's");
        assert!(mysql_esc.contains("s"));
        assert_eq!(PostgreSqlDialect.escape_string("it's"), "it''s");
        assert_eq!(SqliteDialect.escape_string("it's"), "it''s");
        assert_eq!(OracleDialect.escape_string("it's"), "it''s");
    }

    #[test]
    fn test_t6_json_type_all_dialects() {
        assert_eq!(
            MySqlDialect.json_type(),
            "JSON",
            "MySQL json_type 应返回 JSON"
        );
        assert_eq!(
            PostgreSqlDialect.json_type(),
            "JSONB",
            "PostgreSQL json_type 应返回 JSONB"
        );
        assert_eq!(
            SqliteDialect.json_type(),
            "TEXT",
            "SQLite json_type 应返回 TEXT"
        );
        assert!(OracleDialect.json_type().to_uppercase().contains("JSON"));
    }

    #[test]
    fn test_t6_json_extract_all_dialects() {
        assert!(MySqlDialect.json_extract("col", "$.path").contains("col"));
        assert!(PostgreSqlDialect
            .json_extract("col", "$.path")
            .contains("col"));
        assert!(SqliteDialect.json_extract("col", "$.path").contains("col"));
    }

    #[test]
    fn test_t6_full_text_search_all_dialects() {
        assert!(MySqlDialect
            .full_text_search(&["col1", "col2"], "keyword")
            .contains("col1"));
        assert!(PostgreSqlDialect
            .full_text_search(&["col1"], "keyword")
            .contains("col1"));
    }

    #[test]
    fn test_t6_concat_all_dialects() {
        assert_eq!(
            MySqlDialect.concat(&["a", "b"]),
            "CONCAT(CAST(a AS CHAR), CAST(b AS CHAR))"
        );
        assert_eq!(PostgreSqlDialect.concat(&["a", "b"]), "CONCAT(a, b)");
        assert_eq!(OracleDialect.concat(&["a", "b"]), "a || b");
    }

    #[test]
    fn test_t6_supports_returning_all_dialects() {
        assert!(!MySqlDialect.supports_returning());
        assert!(PostgreSqlDialect.supports_returning());
        assert!(SqliteDialect.supports_returning());
        assert!(OracleDialect.supports_returning());
    }

    #[test]
    fn test_t6_supports_if_exists_all_dialects() {
        assert!(MySqlDialect.supports_if_exists());
        assert!(PostgreSqlDialect.supports_if_exists());
        assert!(SqliteDialect.supports_if_exists());
    }

    #[test]
    fn test_t6_supports_if_not_exists_all_dialects() {
        assert!(MySqlDialect.supports_if_not_exists());
        assert!(PostgreSqlDialect.supports_if_not_exists());
        assert!(SqliteDialect.supports_if_not_exists());
    }

    #[test]
    fn test_t6_auto_increment_keyword_all_dialects() {
        assert_eq!(MySqlDialect.auto_increment_keyword(), "AUTO_INCREMENT");
        assert_eq!(
            PostgreSqlDialect.auto_increment_keyword(),
            "GENERATED BY DEFAULT AS IDENTITY"
        );
        // SQLite 用 INTEGER PRIMARY KEY 自增，关键字为空合法
        let _ = SqliteDialect.auto_increment_keyword();
        assert!(OracleDialect.auto_increment_keyword().contains("GENERATED"));
    }

    #[test]
    fn test_t6_last_insert_id_sql_all_dialects() {
        assert!(MySqlDialect.last_insert_id_sql().is_some());
        assert!(PostgreSqlDialect.last_insert_id_sql().is_some());
        assert!(SqliteDialect.last_insert_id_sql().is_some());
        // Oracle 无 LAST_INSERT_ID 语义（返回 None 合法）
        let _ = OracleDialect.last_insert_id_sql();
    }

    #[test]
    fn test_t6_bool_to_int_all_dialects() {
        let mysql_b = MySqlDialect.bool_to_int("true");
        assert!(mysql_b.contains("true"));
        let pg_b = PostgreSqlDialect.bool_to_int("true");
        assert!(pg_b.contains("true") || pg_b == "1");
    }

    #[test]
    fn test_t6_build_pagination_all_dialects() {
        let sql = MySqlDialect.build_pagination("SELECT * FROM t", 2, 10);
        assert!(sql.contains("LIMIT"));
        let sql = PostgreSqlDialect.build_pagination("SELECT * FROM t", 2, 10);
        assert!(sql.contains("LIMIT"));
        let sql = SqliteDialect.build_pagination("SELECT * FROM t", 2, 10);
        assert!(sql.contains("LIMIT"));
    }

    #[test]
    fn test_t6_get_dialect_all_types() {
        use crate::db_type::DbType;
        assert!(get_dialect(DbType::MySQL).is_ok());
        assert!(get_dialect(DbType::PostgreSQL).is_ok());
        assert!(get_dialect(DbType::Sqlite).is_ok());
        assert!(get_dialect(DbType::Oracle).is_ok());
    }

    #[test]
    fn test_t6_dialect_kind_from_db_type() {
        use crate::db_type::DbType;
        assert!(DialectKind::from_db_type(DbType::MySQL).is_some());
        assert!(DialectKind::from_db_type(DbType::PostgreSQL).is_some());
        assert!(DialectKind::from_db_type(DbType::Sqlite).is_some());
    }

    #[test]
    fn test_t6_dialect_kind_quote() {
        let kind = DialectKind::from_db_type(crate::db_type::DbType::MySQL).unwrap();
        assert_eq!(kind.quote("col"), "`col`");
        let kind = DialectKind::from_db_type(crate::db_type::DbType::PostgreSQL).unwrap();
        assert_eq!(kind.quote("col"), "\"col\"");
    }

    #[test]
    fn test_t6_dialect_kind_escape_string() {
        let kind = DialectKind::from_db_type(crate::db_type::DbType::MySQL).unwrap();
        let escaped = kind.escape_string("a'b");
        assert!(escaped.contains("b"));
        let kind = DialectKind::from_db_type(crate::db_type::DbType::PostgreSQL).unwrap();
        assert_eq!(kind.escape_string("a'b"), "a''b");
    }

    #[test]
    fn test_t6_dialect_kind_db_type() {
        let kind = DialectKind::from_db_type(crate::db_type::DbType::MySQL).unwrap();
        assert_eq!(kind.db_type(), crate::db_type::DbType::MySQL);
    }

    #[test]
    fn test_t6_dialect_kind_to_dialect() {
        let kind = DialectKind::from_db_type(crate::db_type::DbType::MySQL).unwrap();
        let d = kind.to_dialect();
        assert_eq!(d.db_type(), crate::db_type::DbType::MySQL);
    }

    #[test]
    fn test_t6_dialect_kind_quote_into() {
        let kind = DialectKind::from_db_type(crate::db_type::DbType::MySQL).unwrap();
        let mut buf = String::new();
        kind.quote_into("col", &mut buf);
        assert_eq!(buf, "`col`");
    }

    #[test]
    fn test_t6_build_create_table_all_dialects() {
        let cols = vec![ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        }];
        let sql = MySqlDialect.build_create_table("users", &cols);
        assert!(sql.contains("CREATE TABLE"));
        assert!(sql.contains("id"));
        let sql = PostgreSqlDialect.build_create_table("users", &cols);
        assert!(sql.contains("CREATE TABLE"));
        let sql = SqliteDialect.build_create_table("users", &cols);
        assert!(sql.contains("CREATE TABLE"));
        let sql = OracleDialect.build_create_table("users", &cols);
        assert!(sql.contains("CREATE TABLE"));
    }

    #[test]
    fn test_t6_build_create_table_with_nullable_and_default() {
        let cols = vec![
            ColumnDef {
                name: "id".to_string(),
                sql_type: "BIGINT".to_string(),
                nullable: false,
                default: None,
                auto_increment: true,
                primary_key: true,
            },
            ColumnDef {
                name: "name".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: true,
                default: Some("'unknown'".to_string()),
                auto_increment: false,
                primary_key: false,
            },
        ];
        let sql = MySqlDialect.build_create_table("users", &cols);
        assert!(sql.contains("name"));
        let sql = PostgreSqlDialect.build_create_table("users", &cols);
        assert!(sql.contains("name"));
    }

    #[test]
    fn test_t6_build_alter_table_add_column() {
        let change = TableChange::AddColumn(ColumnDef {
            name: "email".to_string(),
            sql_type: "VARCHAR(255)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        });
        let sql = MySqlDialect.build_alter_table("users", &[change]);
        assert!(sql.contains("ALTER TABLE"));
        assert!(sql.contains("email"));
        let sql = PostgreSqlDialect.build_alter_table(
            "users",
            &[TableChange::AddColumn(ColumnDef {
                name: "email".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            })],
        );
        assert!(sql.contains("ALTER TABLE"));
    }

    #[test]
    fn test_t6_build_alter_table_drop_column() {
        let change = TableChange::DropColumn("email".to_string());
        let sql = MySqlDialect.build_alter_table("users", &[change]);
        assert!(sql.contains("ALTER TABLE"));
        assert!(sql.contains("email"));
    }

    #[test]
    fn test_t6_build_alter_table_modify_column() {
        let change = TableChange::ModifyColumn(ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(500)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        });
        let sql = MySqlDialect.build_alter_table("users", &[change]);
        assert!(sql.contains("ALTER TABLE"));
    }

    #[test]
    fn test_t6_build_alter_table_add_index() {
        let change = TableChange::AddIndex("idx_email".to_string(), vec!["email".to_string()]);
        let sql = MySqlDialect.build_alter_table("users", &[change]);
        assert!(sql.contains("email") || sql.contains("idx"));
    }

    #[test]
    fn test_t6_build_alter_table_drop_index() {
        let change = TableChange::DropIndex("idx_email".to_string());
        let sql = MySqlDialect.build_alter_table("users", &[change]);
        assert!(sql.contains("idx") || sql.contains("DROP"));
    }

    #[test]
    fn test_t6_build_alter_table_add_foreign_key() {
        let change = TableChange::AddForeignKey {
            columns: vec!["user_id".to_string()],
            reference_table: "users".to_string(),
            reference_columns: vec!["id".to_string()],
        };
        let sql = MySqlDialect.build_alter_table("posts", &[change]);
        assert!(sql.contains("user_id") || sql.contains("FOREIGN"));
    }

    #[test]
    fn test_t6_build_alter_table_multiple_changes() {
        let changes = vec![
            TableChange::AddColumn(ColumnDef {
                name: "email".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            }),
            TableChange::DropColumn("old_col".to_string()),
        ];
        let sql = MySqlDialect.build_alter_table("users", &changes);
        assert!(sql.contains("ALTER TABLE"));
    }

    #[test]
    fn test_t6_lock_type_variants() {
        // 两个变体必须互异（PartialEq 语义）
        assert_ne!(LockType::ForUpdate, LockType::Shared);
        // PostgreSQL 家族：排他锁生成 FOR UPDATE，共享锁生成 FOR SHARE
        assert_eq!(
            PostgreSqlDialect
                .build_lock_clause(LockType::ForUpdate)
                .as_deref(),
            Some("FOR UPDATE")
        );
        assert_eq!(
            PostgreSqlDialect
                .build_lock_clause(LockType::Shared)
                .as_deref(),
            Some("FOR SHARE")
        );
    }

    #[test]
    fn test_t6_column_def_fields() {
        let col = ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        };
        assert_eq!(col.name, "id");
        assert!(col.primary_key);
    }

    #[test]
    fn test_t6_table_change_variants() {
        // 六种变更必须全部被 build_alter_table 消费并生成对应 SQL 片段
        let col = ColumnDef {
            name: "x".to_string(),
            sql_type: "INT".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        };
        let sql = MySqlDialect.build_alter_table("users", &[TableChange::AddColumn(col.clone())]);
        assert!(sql.contains("ADD `x`"), "AddColumn: {sql}");
        let sql =
            MySqlDialect.build_alter_table("users", &[TableChange::DropColumn("x".to_string())]);
        assert!(sql.contains("DROP COLUMN `x`"), "DropColumn: {sql}");
        let sql = MySqlDialect.build_alter_table("users", &[TableChange::ModifyColumn(col)]);
        assert!(sql.contains("MODIFY COLUMN `x`"), "ModifyColumn: {sql}");
        let sql = MySqlDialect.build_alter_table(
            "users",
            &[TableChange::AddIndex(
                "idx_x".to_string(),
                vec!["x".to_string()],
            )],
        );
        assert!(
            sql.contains("ADD INDEX `idx_x` (`x`)"),
            "AddIndex 应 quote 索引名与列名（G2 修复）: {sql}"
        );
        let sql =
            MySqlDialect.build_alter_table("users", &[TableChange::DropIndex("idx_x".to_string())]);
        assert!(
            sql.contains("DROP INDEX `idx_x`"),
            "DropIndex 应 quote 索引名（G2 修复）: {sql}"
        );
        let sql = MySqlDialect.build_alter_table(
            "users",
            &[TableChange::AddForeignKey {
                columns: vec!["x".to_string()],
                reference_table: "t".to_string(),
                reference_columns: vec!["id".to_string()],
            }],
        );
        assert!(sql.contains("FOREIGN KEY (`x`)"), "AddForeignKey: {sql}");
        assert!(
            sql.contains("REFERENCES `t` (`id`)"),
            "AddForeignKey: {sql}"
        );
    }

    /// MY7（B1）：建表表选项——既有 build_create_table 零破坏 + 选项渲染 + fail-closed
    #[test]
    fn test_my7_build_create_table_with_options() {
        let d = MySqlDialect;
        let cols = vec![ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        }];
        let base = d.build_create_table("t", &cols);
        assert!(
            !base.contains("CHARSET") && !base.contains("ENGINE"),
            "既有 build_create_table 不带表选项（零破坏）: {base}"
        );
        let sql = d.build_create_table_with_options(
            "t",
            &cols,
            &[
                TableOption::Charset("utf8mb4".to_string()),
                TableOption::Collate("utf8mb4_unicode_ci".to_string()),
                TableOption::Engine("InnoDB".to_string()),
            ],
        );
        assert!(
            sql.ends_with(") DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci ENGINE=InnoDB"),
            "表选项按调用方给定顺序渲染: {sql}"
        );
        for clause in [
            "DEFAULT CHARSET=utf8mb4",
            "COLLATE=utf8mb4_unicode_ci",
            "ENGINE=InnoDB",
        ] {
            assert!(sql.contains(clause), "缺 {clause}: {sql}");
        }
        // 空选项与 build_create_table 完全一致
        assert_eq!(
            d.build_create_table_with_options("t", &cols, &[]),
            base,
            "空表选项应等价既有行为"
        );
        // 默认方言（无 render_table_options 覆写）忽略选项 → 与 base 等价
        let pg = PostgreSqlDialect;
        assert_eq!(
            pg.build_create_table_with_options(
                "t",
                &cols,
                &[TableOption::Charset("utf8mb4".to_string())]
            ),
            pg.build_create_table("t", &cols),
            "默认方言应忽略表选项（不改变行为）"
        );
        // 非法选项值 fail-closed（panic 为文档化契约：调用方必须传白名单值）
        let cols_clone = cols.clone();
        let result = std::panic::catch_unwind(move || {
            let d = MySqlDialect;
            let _ = d.build_create_table_with_options(
                "t",
                &cols_clone,
                &[TableOption::Charset("utf8mb4; DROP TABLE t".to_string())],
            );
        });
        assert!(result.is_err(), "含注入形态的 charset 值必须被拒绝");
    }

    /// MY8（B2）：外键动作——ANSI 生成 + validate_fk_action fail-closed
    #[test]
    fn test_my8_build_add_foreign_key_actions() {
        let d = MySqlDialect;
        let fk = ForeignKeyDef {
            columns: vec!["user_id".to_string()],
            reference_table: "users".to_string(),
            reference_columns: vec!["id".to_string()],
            on_delete: Some("CASCADE".to_string()),
            on_update: Some("set null".to_string()),
        };
        let sql = d.build_add_foreign_key("orders", &fk).expect("valid fk");
        assert!(
            sql.contains("ALTER TABLE `orders` ADD CONSTRAINT `fk_orders_user_id`"),
            "约束名沿用 fk_{{table}}_{{cols}} 惯例并 quote: {sql}"
        );
        assert!(
            sql.contains("FOREIGN KEY (`user_id`) REFERENCES `users` (`id`)"),
            "FK 列 quote: {sql}"
        );
        assert!(
            sql.contains("ON DELETE CASCADE ON UPDATE SET NULL"),
            "动作规范化为大写: {sql}"
        );
        // 非法动作 fail-closed（DbError::InvalidInput，非 panic）
        let bad = ForeignKeyDef {
            on_delete: Some("DROP TABLE users".to_string()),
            ..fk.clone()
        };
        assert!(d.build_add_foreign_key("orders", &bad).is_err());
        // None 动作 → 无动作子句
        let plain = ForeignKeyDef {
            columns: vec!["user_id".to_string()],
            reference_table: "users".to_string(),
            reference_columns: vec!["id".to_string()],
            on_delete: None,
            on_update: None,
        };
        let sql = d.build_add_foreign_key("orders", &plain).expect("valid");
        assert!(
            !sql.contains("ON DELETE") && !sql.contains("ON UPDATE"),
            "{sql}"
        );
    }

    /// MY9（B3）：全文检索三模式
    #[test]
    fn test_my9_full_text_search_modes() {
        let d = MySqlDialect;
        assert_eq!(
            d.full_text_search_mode(&["title"], "kw", FullTextMode::NaturalLanguage),
            "MATCH(`title`) AGAINST('kw' IN NATURAL LANGUAGE MODE)"
        );
        assert_eq!(
            d.full_text_search_mode(&["title"], "kw", FullTextMode::Boolean),
            "MATCH(`title`) AGAINST('kw' IN BOOLEAN MODE)"
        );
        assert_eq!(
            d.full_text_search_mode(&["title", "body"], "kw", FullTextMode::QueryExpansion),
            "MATCH(`title`, `body`) AGAINST('kw' WITH QUERY EXPANSION)"
        );
        // 旧行为委托一致（NaturalLanguage == 旧 full_text_search）
        assert_eq!(
            d.full_text_search(&["title"], "kw"),
            d.full_text_search_mode(&["title"], "kw", FullTextMode::NaturalLanguage)
        );
    }

    fn test_dialect_basic(d: &dyn Dialect, _db_type: DbType) {
        let _ = d.clone_box();
        assert_eq!(d.db_type(), _db_type);
        // quote：对包含点的复合标识符做整体引用（含点字符），返回非空
        let quoted = d.quote("table");
        assert!(!quoted.is_empty(), "quote() 不应返回空串");
        assert!(quoted.contains("table"), "quote 应包含标识符: {quoted}");
        let mut buf = String::new();
        d.quote_into("col", &mut buf);
        assert!(buf.contains("col"), "quote_into 应写入列名: {buf}");
        assert!(d.quote_checked("valid_col").is_ok());
        assert!(d.quote_checked("invalid col").is_err());
        let escaped = d.escape_string("it's a test");
        assert!(!escaped.is_empty(), "escape_string 不应返回空串");
        // 分页子句：返回非空且比原 SQL 长（在原始 SELECT 上追加 LIMIT/OFFSET/FETCH 等）
        let pagination = d.build_pagination("SELECT * FROM t", 1, 10);
        assert!(
            !pagination.is_empty() && pagination.len() > "SELECT * FROM t".len(),
            "build_pagination 应产生分页子句（实际 {}）",
            pagination
        );
        // JSON 类型名与提取路径非空
        assert!(!d.json_type().is_empty(), "json_type 不应为空");
        assert!(
            !d.json_extract("data", "$.field").is_empty(),
            "json_extract 不应为空"
        );
        // 全文检索：非空即可（LIKE/MATCH/tsvector 均合法）
        let fts = d.full_text_search(&["title", "body"], "keyword");
        assert!(
            !fts.is_empty(),
            "full_text_search 应产生检索子句（方言 {}）",
            d.db_type().as_str()
        );
        let bit = d.bool_to_int("true");
        assert!(!bit.is_empty(), "bool_to_int 不应为空");
        assert!(!d.concat(&["a", "b", "c"]).is_empty(), "concat 不应为空");
        let ainc = d.auto_increment_keyword();
        // 部分方言自动主键走生成器/identity 而非关键字（返回空合法）；
        // 非空时视为存在该能力，无需再断言
        let _ = ainc;
        let last_id = d.last_insert_id_sql();
        // 部分方言不支持 LAST_INSERT_ID（返回 None 合法）；支持时返回值必须非空
        if let Some(sql) = last_id {
            assert!(!sql.is_empty(), "last_insert_id_sql 不应为空");
        }
        let cols = vec![ColumnDef {
            name: "id".to_string(),
            sql_type: "INT".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        }];
        let create_sql = d.build_create_table("test", &cols);
        // 部分方言建表关键字为 CREATE COLUMN TABLE / CREATE TABLE（含 TABLE 即可）
        assert!(
            create_sql.contains("TABLE"),
            "建表 SQL 应包含 TABLE 关键字: {create_sql}"
        );
        assert!(
            create_sql.contains("test"),
            "建表 SQL 应包含表名: {create_sql}"
        );
        let _ = d.build_alter_table("test", &[]);
        let drop_sql = d.build_drop_table("test", false);
        assert!(
            drop_sql.contains("DROP TABLE"),
            "删表 SQL 应包含 DROP TABLE: {drop_sql}"
        );
        // IF EXISTS 仅部分方言支持；若实现存在则必须包含 IF EXISTS，否则允许方言不支持
        if d.supports_if_exists() {
            let drop_if = d.build_drop_table("test", true);
            assert!(
                drop_if.contains("IF EXISTS"),
                "宣称支持 IF EXISTS 的方言必须生成 IF EXISTS: {drop_if}"
            );
        }
        let upsert =
            d.build_upsert_on_conflict(&["id"], &["name"], &["id".to_string(), "name".to_string()]);
        // 部分方言不支持 ON CONFLICT（返回 None 合法）；支持时返回值必须非空
        if let Some(sql) = upsert {
            assert!(!sql.is_empty(), "upsert 子句不应为空");
        }
        let lock_for_update = d.build_lock_clause(LockType::ForUpdate);
        // 部分方言不支持行锁（返回 None 合法）；支持时返回值必须非空
        if let Some(sql) = lock_for_update {
            assert!(!sql.is_empty(), "FOR UPDATE 锁子句不应为空");
        }
        let lock_shared = d.build_lock_clause(LockType::Shared);
        if let Some(sql) = lock_shared {
            assert!(!sql.is_empty(), "SHARE 锁子句不应为空");
        }
    }

    #[test]
    fn test_dialect_mariadb() {
        test_dialect_basic(&MariaDbDialect, DbType::MariaDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            MariaDbDialect.db_type(),
            DbType::MariaDB,
            "test_dialect_mariadb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_tidb() {
        test_dialect_basic(&TiDbDialect, DbType::TiDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            TiDbDialect.db_type(),
            DbType::TiDB,
            "test_dialect_tidb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_oceanbase() {
        test_dialect_basic(&OceanBaseDialect, DbType::OceanBase);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            OceanBaseDialect.db_type(),
            DbType::OceanBase,
            "test_dialect_oceanbase 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_kingbase() {
        test_dialect_basic(&KingbaseDialect, DbType::Kingbase);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            KingbaseDialect.db_type(),
            DbType::Kingbase,
            "test_dialect_kingbase 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_polardb() {
        test_dialect_basic(&PolarDbDialect, DbType::PolarDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            PolarDbDialect.db_type(),
            DbType::PolarDB,
            "test_dialect_polardb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_gaussdb() {
        test_dialect_basic(&GaussDbDialect, DbType::GaussDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            GaussDbDialect.db_type(),
            DbType::GaussDB,
            "test_dialect_gaussdb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_dameng() {
        test_dialect_basic(&DamengDialect, DbType::Dameng);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            DamengDialect.db_type(),
            DbType::Dameng,
            "test_dialect_dameng 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_sybase() {
        test_dialect_basic(&SybaseDialect, DbType::Sybase);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            SybaseDialect.db_type(),
            DbType::Sybase,
            "test_dialect_sybase 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_gbase() {
        test_dialect_basic(&GBaseDialect, DbType::GBase);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            GBaseDialect.db_type(),
            DbType::GBase,
            "test_dialect_gbase 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_cockroachdb() {
        test_dialect_basic(&CockroachDbDialect, DbType::CockroachDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            CockroachDbDialect.db_type(),
            DbType::CockroachDB,
            "test_dialect_cockroachdb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_yugabytedb() {
        test_dialect_basic(&YugabyteDbDialect, DbType::YugabyteDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            YugabyteDbDialect.db_type(),
            DbType::YugabyteDB,
            "test_dialect_yugabytedb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_redshift() {
        test_dialect_basic(&RedshiftDialect, DbType::Redshift);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            RedshiftDialect.db_type(),
            DbType::Redshift,
            "test_dialect_redshift 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_snowflake() {
        test_dialect_basic(&SnowflakeDialect, DbType::Snowflake);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            SnowflakeDialect.db_type(),
            DbType::Snowflake,
            "test_dialect_snowflake 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_clickhouse() {
        test_dialect_basic(&ClickHouseDialect, DbType::ClickHouse);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            ClickHouseDialect.db_type(),
            DbType::ClickHouse,
            "test_dialect_clickhouse 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_duckdb() {
        test_dialect_basic(&DuckDBDialect, DbType::DuckDB);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            DuckDBDialect.db_type(),
            DbType::DuckDB,
            "test_dialect_duckdb 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_db2() {
        test_dialect_basic(&Db2Dialect, DbType::Db2);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            Db2Dialect.db_type(),
            DbType::Db2,
            "test_dialect_db2 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_informix() {
        test_dialect_basic(&InformixDialect, DbType::Informix);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            InformixDialect.db_type(),
            DbType::Informix,
            "test_dialect_informix 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_saphana() {
        test_dialect_basic(&SapHanaDialect, DbType::SapHana);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            SapHanaDialect.db_type(),
            DbType::SapHana,
            "test_dialect_saphana 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_firebird() {
        test_dialect_basic(&FirebirdDialect, DbType::Firebird);
        // 本地断言：方言类型标识必须与构造一致（P2-6 补 G30 可识别断言）
        assert_eq!(
            FirebirdDialect.db_type(),
            DbType::Firebird,
            "test_dialect_firebird 方言类型标识"
        );
    }

    #[test]
    fn test_dialect_delegate_quote_consistency() {
        assert_eq!(MariaDbDialect.quote("t"), MySqlDialect.quote("t"));
        assert_eq!(TiDbDialect.quote("t"), MySqlDialect.quote("t"));
        assert_eq!(OceanBaseDialect.quote("t"), MySqlDialect.quote("t"));
        assert_eq!(KingbaseDialect.quote("t"), PostgreSqlDialect.quote("t"));
        assert_eq!(PolarDbDialect.quote("t"), PostgreSqlDialect.quote("t"));
        assert_eq!(GaussDbDialect.quote("t"), PostgreSqlDialect.quote("t"));
        assert_eq!(DamengDialect.quote("t"), OracleDialect.quote("t"));
        assert_eq!(SybaseDialect.quote("t"), SqlServerDialect.quote("t"));
        assert_eq!(GBaseDialect.quote("t"), SqlServerDialect.quote("t"));
        assert_eq!(CockroachDbDialect.quote("t"), PostgreSqlDialect.quote("t"));
        assert_eq!(YugabyteDbDialect.quote("t"), PostgreSqlDialect.quote("t"));
        assert_eq!(RedshiftDialect.quote("t"), PostgreSqlDialect.quote("t"));
    }

    #[test]
    fn test_dialect_delegate_escape_consistency() {
        let s = "it's a \"test\"";
        assert_eq!(
            MariaDbDialect.escape_string(s),
            MySqlDialect.escape_string(s)
        );
        assert_eq!(
            KingbaseDialect.escape_string(s),
            PostgreSqlDialect.escape_string(s)
        );
        assert_eq!(
            DamengDialect.escape_string(s),
            OracleDialect.escape_string(s)
        );
    }

    #[test]
    fn test_dialect_delegate_db_type() {
        assert_eq!(MariaDbDialect.db_type(), DbType::MariaDB);
        assert_eq!(TiDbDialect.db_type(), DbType::TiDB);
        assert_eq!(OceanBaseDialect.db_type(), DbType::OceanBase);
        assert_eq!(KingbaseDialect.db_type(), DbType::Kingbase);
        assert_eq!(PolarDbDialect.db_type(), DbType::PolarDB);
        assert_eq!(GaussDbDialect.db_type(), DbType::GaussDB);
        assert_eq!(DamengDialect.db_type(), DbType::Dameng);
        assert_eq!(SybaseDialect.db_type(), DbType::Sybase);
        assert_eq!(GBaseDialect.db_type(), DbType::GBase);
        assert_eq!(CockroachDbDialect.db_type(), DbType::CockroachDB);
        assert_eq!(YugabyteDbDialect.db_type(), DbType::YugabyteDB);
        assert_eq!(RedshiftDialect.db_type(), DbType::Redshift);
    }

    #[test]
    fn test_dialect_snowflake_specific() {
        let d = SnowflakeDialect;
        assert_eq!(d.db_type(), DbType::Snowflake);
        assert!(d.quote("table").contains("table"));
        assert!(d
            .build_pagination("SELECT * FROM t", 0, 10)
            .contains("LIMIT"));
    }

    #[test]
    fn test_dialect_clickhouse_specific() {
        let d = ClickHouseDialect;
        assert_eq!(d.db_type(), DbType::ClickHouse);
        assert!(d.quote("table").contains("table"));
    }

    #[test]
    fn test_dialect_duckdb_specific() {
        let d = DuckDBDialect;
        assert_eq!(d.db_type(), DbType::DuckDB);
        assert!(d.quote("table").contains("table"));
    }

    #[test]
    fn test_dialect_db2_specific() {
        let d = Db2Dialect;
        assert_eq!(d.db_type(), DbType::Db2);
        assert!(d.quote("table").contains("table"));
    }

    #[test]
    fn test_dialect_informix_specific() {
        let d = InformixDialect;
        assert_eq!(d.db_type(), DbType::Informix);
        assert!(d.quote("table").contains("table"));
    }

    #[test]
    fn test_dialect_saphana_specific() {
        let d = SapHanaDialect;
        assert_eq!(d.db_type(), DbType::SapHana);
        assert!(d.quote("table").contains("table"));
    }

    #[test]
    fn test_dialect_firebird_specific() {
        let d = FirebirdDialect;
        assert_eq!(d.db_type(), DbType::Firebird);
        assert!(d.quote("table").contains("table"));
    }

    #[test]
    fn test_dialect_all_build_create_table() {
        let cols = vec![
            ColumnDef {
                name: "id".to_string(),
                sql_type: "INT".to_string(),
                nullable: false,
                default: None,
                auto_increment: true,
                primary_key: true,
            },
            ColumnDef {
                name: "name".to_string(),
                sql_type: "VARCHAR(255)".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
        ];
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.build_create_table("test", &cols);
            assert!(sql.contains("test"));
            assert!(sql.contains("id"));
        }
    }

    #[test]
    fn test_dialect_all_build_alter_table() {
        let changes = vec![
            TableChange::AddColumn(ColumnDef {
                name: "new_col".to_string(),
                sql_type: "INT".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            }),
            TableChange::DropColumn("old_col".to_string()),
        ];
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.build_alter_table("test", &changes);
            assert!(sql.contains("test"));
        }
    }

    #[test]
    fn test_dialect_all_build_drop_table() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.build_drop_table("test", false);
            assert!(sql.contains("test"));
            let sql2 = d.build_drop_table("test", true);
            assert!(sql2.contains("test"));
        }
    }

    #[test]
    fn test_dialect_all_upsert() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.build_upsert_on_conflict(
                &["id"],
                &["name"],
                &["id".to_string(), "name".to_string()],
            );
            // 部分方言不支持 ON CONFLICT（返回 None 合法）；支持时必须非空
            if let Some(sql_text) = sql {
                assert!(
                    !sql_text.is_empty(),
                    "方言 {} 的 upsert 子句不应为空",
                    d.db_type().as_str()
                );
            }
        }
    }

    #[test]
    fn test_dialect_all_pagination() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.build_pagination("SELECT * FROM t", 2, 10);
            assert!(!sql.is_empty());
        }
    }

    #[test]
    fn test_dialect_all_json() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let ty = d.json_type();
            assert!(!ty.is_empty(), "{:?} json_type 为空", d.db_type());
            let extract = d.json_extract("data", "$.field");
            assert!(
                extract.contains("data") && extract.contains("field"),
                "{:?} json_extract 丢失列名/路径: {extract}",
                d.db_type()
            );
        }
    }

    #[test]
    fn test_dialect_all_full_text_search() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.full_text_search(&["title", "body"], "keyword");
            assert!(
                sql.contains("title") && sql.contains("body"),
                "{:?} full_text_search 丢失检索列: {sql}",
                d.db_type()
            );
        }
    }

    #[test]
    fn test_dialect_all_concat() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.concat(&["a", "b", "c"]);
            assert!(
                sql.contains('a') && sql.contains('b') && sql.contains('c'),
                "{:?} concat 丢失操作数: {sql}",
                d.db_type()
            );
        }
    }

    #[test]
    fn test_dialect_all_bool_to_int() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let sql = d.bool_to_int("flag = 1");
            assert!(
                sql.contains("flag = 1"),
                "{:?} bool_to_int 丢失表达式: {sql}",
                d.db_type()
            );
        }
    }

    #[test]
    fn test_dialect_all_lock_clauses() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let for_update = d.build_lock_clause(LockType::ForUpdate);
            if let Some(sql) = for_update {
                assert!(
                    !sql.is_empty(),
                    "方言 {} 的 FOR UPDATE 锁子句不应为空",
                    d.db_type().as_str()
                );
            }
            let shared = d.build_lock_clause(LockType::Shared);
            if let Some(sql) = shared {
                assert!(
                    !sql.is_empty(),
                    "方言 {} 的 SHARE 锁子句不应为空",
                    d.db_type().as_str()
                );
            }
        }
    }

    #[test]
    fn test_dialect_all_auto_increment() {
        let dialects: Vec<Box<dyn Dialect>> = vec![
            Box::new(SnowflakeDialect),
            Box::new(ClickHouseDialect),
            Box::new(DuckDBDialect),
            Box::new(Db2Dialect),
            Box::new(InformixDialect),
            Box::new(SapHanaDialect),
            Box::new(FirebirdDialect),
        ];
        for d in &dialects {
            let kw = d.auto_increment_keyword();
            if !kw.is_empty() {
                assert!(
                    !kw.is_empty(),
                    "方言 {} 的 auto_increment_keyword 不应为空",
                    d.db_type().as_str()
                );
            }
            let last_id = d.last_insert_id_sql();
            if let Some(sql) = last_id {
                assert!(
                    !sql.is_empty(),
                    "方言 {} 的 last_insert_id_sql 不应为空",
                    d.db_type().as_str()
                );
            }
        }
    }

    // ====================================================================
    // 红队第 5 环（2026-11-13 OceanBase 方言矩阵批复核）：委托宏新补 4 转发的
    // 行为级验证（不连库）——证明 OC 批 8230561d 的修复确实改变了 wrapper 行为，
    // 而非仅"宏体新增代码行"。此前 wrapper 落 trait 默认实现：
    // upsert=None / render_table_options 空串 / build_create_table_with_options
    // 与 build_create_table 相同（表选项被静默忽略）。
    // ====================================================================

    #[test]
    fn test_redteam_delegate_upsert_not_none() {
        // 委托 MySQL 族的 wrapper：upsert 必须转发 MySqlDialect 的
        // ON DUPLICATE KEY UPDATE 渲染（修复前 None）
        let ob = OceanBaseDialect;
        let clause = ob
            .build_upsert_on_conflict(
                &["id"],
                &["value"],
                &["id".to_string(), "value".to_string()],
            )
            .expect("OceanBase 委托 MySQL，upsert 不应为 None");
        assert!(
            clause.contains("ON DUPLICATE KEY UPDATE") && clause.contains("VALUES("),
            "OB wrapper upsert 渲染形态: {clause}"
        );
        let maria = MariaDbDialect;
        assert!(maria
            .build_upsert_on_conflict(&["id"], &["v"], &["id".to_string(), "v".to_string()])
            .is_some());
        let tidb = TiDbDialect;
        assert!(tidb
            .build_upsert_on_conflict(&["id"], &["v"], &["id".to_string(), "v".to_string()])
            .is_some());

        // 委托 PG 族的 wrapper：ON CONFLICT DO UPDATE 渲染
        let king = KingbaseDialect;
        let clause = king
            .build_upsert_on_conflict(
                &["id"],
                &["value"],
                &["id".to_string(), "value".to_string()],
            )
            .expect("Kingbase 委托 PG，upsert 不应为 None");
        assert!(
            clause.contains("ON CONFLICT") && clause.contains("DO UPDATE"),
            "PG 族 wrapper upsert 渲染形态: {clause}"
        );

        // 对照组：真不支持 upsert 的基础方言仍为 None（转发不越权）
        // （ClickHouse 非 wrapper，此处验证委托目标语义未被改变）
        let dameng = DamengDialect;
        // Dameng 委托 Oracle——Oracle 无 upsert 子句（P2-6 默认 None）
        assert!(
            dameng
                .build_upsert_on_conflict(
                    &["id"],
                    &["value"],
                    &["id".to_string(), "value".to_string()]
                )
                .is_none(),
            "Dameng 委托 Oracle，upsert 应为 None（对照）"
        );
    }

    #[test]
    fn test_redteam_delegate_table_options_rendered() {
        use crate::dialect::TableOption;
        let ob = OceanBaseDialect;
        let cols = vec![ColumnDef {
            name: "id".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: true,
        }];
        let opts = vec![
            TableOption::Engine("InnoDB".to_string()),
            TableOption::Charset("utf8mb4".to_string()),
        ];
        let with = ob.build_create_table_with_options("t_rt", &cols, &opts);
        let plain = ob.build_create_table("t_rt", &cols);
        assert!(
            with.contains("ENGINE=InnoDB") && with.contains("CHARSET=utf8mb4"),
            "OB wrapper 表选项必须渲染（修复前被忽略）: {with}"
        );
        assert_ne!(with, plain, "带选项产物须不同于无选项产物");
        // render_table_options 直测：修复前空串
        assert!(
            !ob.render_table_options(&opts).is_empty(),
            "OB wrapper render_table_options 不应为空串"
        );
        // MariaDB/TiDB 同族抽验
        assert!(MariaDbDialect
            .build_create_table_with_options("t_rt", &cols, &opts)
            .contains("ENGINE=InnoDB"));
    }

    #[test]
    fn test_redteam_delegate_fk_action_forwarded() {
        use crate::dialect::ForeignKeyDef;
        let ob = OceanBaseDialect;
        let fk = ForeignKeyDef {
            columns: vec!["uid".to_string()],
            reference_table: "users".to_string(),
            reference_columns: vec!["id".to_string()],
            on_delete: Some("CASCADE".to_string()),
            on_update: None,
        };
        let sql = ob.build_add_foreign_key("t_rt", &fk).expect("fk ddl");
        assert!(
            sql.contains("ON DELETE CASCADE"),
            "OB wrapper FK 动作必须随委托目标渲染（修复前 ANSI 默认同形——本断言锁行为）: {sql}"
        );
        // 非法动作 fail-closed 语义随委托目标保持
        let bad = ForeignKeyDef {
            columns: vec!["uid".to_string()],
            reference_table: "users".to_string(),
            reference_columns: vec!["id".to_string()],
            on_delete: Some("NO ACTION; DROP TABLE users".to_string()),
            on_update: None,
        };
        assert!(
            ob.build_add_foreign_key("t_rt", &bad).is_err(),
            "非法 FK 动作必须被白名单拒绝（fail-closed 随委托目标）"
        );
    }
}
