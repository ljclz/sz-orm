//! Value 类型定义
//!
//! 数据库操作的统一值表示

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

/// 数据库值类型
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[non_exhaustive]
pub enum Value {
    /// Null 值
    #[default]
    Null,

    /// 布尔值
    Bool(bool),

    /// 8 位有符号整数
    I8(i8),

    /// 16 位有符号整数
    I16(i16),

    /// 32 位有符号整数
    I32(i32),

    /// 64 位有符号整数
    I64(i64),

    /// 8 位无符号整数
    U8(u8),

    /// 16 位无符号整数
    U16(u16),

    /// 32 位无符号整数
    U32(u32),

    /// 64 位无符号整数
    U64(u64),

    /// 32 位浮点数
    F32(f32),

    /// 64 位浮点数
    F64(f64),

    /// 高精度十进制数（NUMERIC/DECIMAL），以字符串形式存储避免 f64 精度丢失
    Decimal(String),

    /// 字符串值
    String(String),

    /// 字节值
    Bytes(Vec<u8>),

    /// UUID 值（以字符串形式存储）
    Uuid(String),

    /// 日期值（ISO 8601 格式）
    Date(String),

    /// 日期时间值（ISO 8601 格式）
    DateTime(String),

    /// 时间值
    Time(String),

    /// JSON 值
    Json(String),

    /// 值数组
    Array(Vec<Value>),

    /// 基于 HashMap 的对象值，用于存储关系数据
    Object(std::collections::HashMap<String, Value>),

    /// v3.4.0 M3-T5：`Box<str>` 优化变体（perf-box-str feature）
    ///
    /// 用于不需要修改字符串的场景，`Box<str>` 为 16 字节（指针 + 长度），
    /// 比 `String`（24 字节：指针 + 长度 + 容量）节省 8 字节/值。
    #[cfg(feature = "perf-box-str")]
    BoxedStr(Box<str>),
}

// ---------------------------------------------------------------------------
// FromQueryResult trait
// ---------------------------------------------------------------------------

/// 从 `Value` 反序列化查询结果行的字段值。
///
/// 由 `#[derive(FromQueryResult)]` 自动为结构体生成实现，
/// 也可手动为自定义类型实现。
///
/// # 示例
///
/// ```ignore
/// use sz_orm_core::value::{Value, FromQueryResult};
///
/// #[derive(FromQueryResult)]
/// struct User {
///     id: i64,
///     name: String,
/// }
///
/// let row = vec![
///     ("id".to_string(), Value::from(1i64)),
///     ("name".to_string(), Value::from("Alice")),
/// ];
/// let user = User::from_row(&row).unwrap();
/// assert_eq!(user.id, 1);
/// ```
pub trait FromQueryResult: Sized {
    /// 从单个 `Value` 提取字段值
    ///
    /// 对结构体类型无意义（结构体由多列组成，不能从单个 Value 构造），
    /// 因此提供默认实现返回错误。仅基础标量类型（i64, String, bool 等）
    /// 需要真正重写此方法。
    fn from_value(_value: &Value) -> Result<Self, String> {
        Err(
            "from_value not implemented for this type; use from_query_result for structs"
                .to_string(),
        )
    }

    /// 从一行数据（列名→值的 HashMap 表示）构建自身
    fn from_row(row: &std::collections::HashMap<String, Value>) -> Result<Self, String> {
        Self::from_query_result(row)
    }

    /// 从一行数据构建自身（主入口，由 `#[derive(FromQueryResult)]` 自动生成）
    fn from_query_result(_row: &std::collections::HashMap<String, Value>) -> Result<Self, String> {
        Err("from_query_result not implemented for this type".to_string())
    }

    /// 返回该类型期望的列名列表（由 `#[derive(FromQueryResult)]` 自动生成）。
    ///
    /// 用于 `query_as!` 宏在 `db-verify` 模式下做编译期列名交叉验证：
    /// 确保 SQL 的 SELECT 列全部出现在结构体字段中。
    fn row_desc() -> Vec<&'static str> {
        Vec::new()
    }

    /// 返回该类型期望的列名 + SQL 类型列表（由 `#[derive(FromQueryResult)]` 自动生成）。
    ///
    /// 用于 `query_as!` 宏在 `db-verify` 模式下做编译期列类型匹配验证：
    /// 确保 SQL 的 SELECT 列类型与结构体字段类型兼容。
    ///
    /// 返回格式：`&[(&'static str, &'static str)]`，例如 `[("id", "bigint"), ("name", "varchar")]`。
    /// SQL 类型名使用 `INFORMATION_SCHEMA.DATA_TYPE`（MySQL）或 `udt_name`（PostgreSQL）
    /// 的规范化小写形式。
    fn column_types() -> &'static [(&'static str, &'static str)] {
        &[]
    }
}

/// 列名枚举抽象（P2-2：由 `#[derive(ColumnEnum)]` 自动实现）。
///
/// 从结构体字段自动生成 `<StructName>Column` 枚举，每个变体对应一个数据库列：
/// ```rust,ignore
/// #[derive(ColumnEnum)]
/// struct User { id: i64, name: String }
///
/// let col = UserColumn::Id;
/// assert_eq!(col.as_str(), "id");
/// ```
///
/// 支持 `#[column(name = "...")]` 覆盖列名（与 `#[derive(FromQueryResult)]` 一致）。
pub trait ColumnTrait {
    /// 返回当前变体对应的数据库列名。
    fn as_str(&self) -> &'static str;
    /// 返回全部列变体（保持结构体字段声明顺序）。
    fn all() -> Vec<Self>
    where
        Self: Sized;
}

/// 编译期字符串相等比较（const 上下文专用，供 `query_as!` 生成的编译期验证代码使用）。
///
/// `str == str` 在 const 上下文中不可用（`PartialEq` 非 const），
/// 因此提供逐字节比较的 const 实现。
pub const fn __sz_orm_const_str_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let mut i = 0;
    while i < ab.len() {
        if ab[i] != bb[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// 编译期 SQL 类型兼容性比较（const 上下文专用，供 `query_as!` 生成的编译期验证代码使用）。
///
/// 与 `sz-orm-macros` crate 内 `types_compatible()` 保持同一分类逻辑：
/// 将类型名映射到逻辑分类（整数/浮点/文本/二进制/时间/JSON/UUID 等），
/// 分类相同即视为兼容（如 `BIGINT` 与 `INT8`）。
pub const fn __sz_orm_const_types_compatible(
    actual_db_type: &str,
    expected_rust_type: &str,
) -> bool {
    // 逐字节大小写不敏感比较（const 上下文不支持 to_uppercase()/slice range 索引）
    const fn ci_eq(t: &str, pat: &[u8]) -> bool {
        let tb = t.as_bytes();
        if tb.len() != pat.len() {
            return false;
        }
        let mut i = 0;
        while i < tb.len() {
            let c = tb[i];
            let u = if c >= b'a' && c <= b'z' { c - 32 } else { c };
            if u != pat[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    const fn classify(t: &str) -> u8 {
        if ci_eq(t, b"BOOLEAN") || ci_eq(t, b"BOOL") {
            1
        } else if ci_eq(t, b"TINYINT") {
            2
        } else if ci_eq(t, b"SMALLINT") || ci_eq(t, b"INT2") {
            3
        } else if ci_eq(t, b"INT")
            || ci_eq(t, b"INT4")
            || ci_eq(t, b"OID")
            || ci_eq(t, b"MEDIUMINT")
            || ci_eq(t, b"INTEGER")
        {
            4
        } else if ci_eq(t, b"BIGINT") || ci_eq(t, b"INT8") {
            5
        } else if ci_eq(t, b"TINYINT UNSIGNED") {
            6
        } else if ci_eq(t, b"SMALLINT UNSIGNED") {
            7
        } else if ci_eq(t, b"INT UNSIGNED") || ci_eq(t, b"MEDIUMINT UNSIGNED") {
            8
        } else if ci_eq(t, b"BIGINT UNSIGNED") {
            9
        } else if ci_eq(t, b"FLOAT") || ci_eq(t, b"FLOAT4") || ci_eq(t, b"REAL") {
            10
        } else if ci_eq(t, b"DOUBLE") || ci_eq(t, b"FLOAT8") {
            11
        } else if ci_eq(t, b"DECIMAL")
            || ci_eq(t, b"NUMERIC")
            || ci_eq(t, b"NEWDECIMAL")
            || ci_eq(t, b"MONEY")
        {
            12
        } else if ci_eq(t, b"TEXT")
            || ci_eq(t, b"VARCHAR")
            || ci_eq(t, b"CHAR")
            || ci_eq(t, b"NAME")
            || ci_eq(t, b"CLOB")
            || ci_eq(t, b"STRING")
        {
            13
        } else if ci_eq(t, b"BLOB")
            || ci_eq(t, b"BYTEA")
            || ci_eq(t, b"BINARY")
            || ci_eq(t, b"VARBINARY")
        {
            14
        } else if ci_eq(t, b"DATE") {
            15
        } else if ci_eq(t, b"DATETIME") || ci_eq(t, b"TIMESTAMP") || ci_eq(t, b"TIMESTAMPTZ") {
            16
        } else if ci_eq(t, b"TIME") || ci_eq(t, b"TIMETZ") {
            17
        } else if ci_eq(t, b"JSON") || ci_eq(t, b"JSONB") {
            18
        } else if ci_eq(t, b"UUID") {
            19
        } else {
            0
        }
    }
    let a = classify(actual_db_type);
    let b = classify(expected_rust_type);
    a == b || a == 0 || b == 0
}

// 基础类型的 FromQueryResult 实现

macro_rules! impl_from_query_result_int {
    ($t:ty, $variant:ident) => {
        impl FromQueryResult for $t {
            fn from_value(value: &Value) -> Result<Self, String> {
                match value {
                    // 精确匹配对应变体；数据库整数变体间不做隐式截断转换，
                    // 需要转换时由调用方显式处理。
                    Value::$variant(n) => Ok(*n as $t),
                    Value::Null => Err("NULL value cannot be converted to integer".to_string()),
                    other => Err(format!("cannot convert {:?} to {}", other, stringify!($t))),
                }
            }
        }
    };
}

impl_from_query_result_int!(i64, I64);
impl_from_query_result_int!(i32, I32);
impl_from_query_result_int!(i16, I16);
impl_from_query_result_int!(i8, I8);
impl_from_query_result_int!(u64, U64);
impl_from_query_result_int!(u32, U32);
impl_from_query_result_int!(u16, U16);
impl_from_query_result_int!(u8, U8);

macro_rules! impl_from_query_result_float {
    ($t:ty, $variant:ident) => {
        impl FromQueryResult for $t {
            fn from_value(value: &Value) -> Result<Self, String> {
                match value {
                    Value::$variant(n) => Ok(*n as $t),
                    Value::Null => Err("NULL value cannot be converted to float".to_string()),
                    other => Err(format!("cannot convert {:?} to {}", other, stringify!($t))),
                }
            }
        }
    };
}

impl_from_query_result_float!(f64, F64);
impl_from_query_result_float!(f32, F32);

impl FromQueryResult for bool {
    fn from_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::Bool(b) => Ok(*b),
            Value::I64(n) => Ok(*n != 0),
            Value::Null => Err("NULL value cannot be converted to bool".to_string()),
            other => Err(format!("cannot convert {:?} to bool", other)),
        }
    }
}

impl FromQueryResult for String {
    fn from_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::String(s) => Ok(s.clone()),
            Value::Decimal(s) => Ok(s.clone()),
            Value::Uuid(s) => Ok(s.clone()),
            Value::Date(s) => Ok(s.clone()),
            Value::DateTime(s) => Ok(s.clone()),
            Value::Time(s) => Ok(s.clone()),
            Value::Json(s) => Ok(s.clone()),
            Value::Null => Err("NULL value cannot be converted to String".to_string()),
            other => Err(format!("cannot convert {:?} to String", other)),
        }
    }
}

impl<T: FromQueryResult> FromQueryResult for Option<T> {
    fn from_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::Null => Ok(None),
            other => T::from_value(other).map(Some),
        }
    }
}

// 基础类型实现后，为 Option<T> 补充 from_row 不支持的兜底
impl FromQueryResult for () {
    fn from_value(_value: &Value) -> Result<Self, String> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 快捷函数：从 QueryRows 中提取 Vec<T>
// ---------------------------------------------------------------------------

/// 将 `QueryRows` 转换为 `Vec<T>`，其中 `T: FromQueryResult`。
///
/// # 示例
///
/// ```ignore
/// let users: Vec<User> = rows_to::<User>(rows)?;
/// ```
pub fn rows_to<T: FromQueryResult>(rows: &crate::pool::QueryRows) -> Result<Vec<T>, String> {
    rows.iter().map(T::from_query_result).collect()
}

impl Value {
    /// v9.0.0 M8：低开销克隆
    ///
    /// 对 Copy 变体（Null/Bool/I8-I64/U8-U64/F32/F64）零堆分配直接复制，
    /// 对非 Copy 变体（String/Bytes/Decimal/Array/Object 等）退化为 `clone`。
    /// 语义等价于 `Clone::clone`，用于批量插入等高频路径减少不必要的堆分配。
    #[inline]
    pub fn clonecheap(&self) -> Self {
        match self {
            Value::Null => Value::Null,
            Value::Bool(v) => Value::Bool(*v),
            Value::I8(v) => Value::I8(*v),
            Value::I16(v) => Value::I16(*v),
            Value::I32(v) => Value::I32(*v),
            Value::I64(v) => Value::I64(*v),
            Value::U8(v) => Value::U8(*v),
            Value::U16(v) => Value::U16(*v),
            Value::U32(v) => Value::U32(*v),
            Value::U64(v) => Value::U64(*v),
            Value::F32(v) => Value::F32(*v),
            Value::F64(v) => Value::F64(*v),
            other => other.clone(),
        }
    }

    /// 判断是否为 null
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// 判断是否为布尔值
    pub fn is_bool(&self) -> bool {
        matches!(self, Value::Bool(_))
    }

    /// 判断是否为整数
    pub fn is_i64(&self) -> bool {
        matches!(self, Value::I64(_))
    }

    /// 判断是否为浮点数
    pub fn is_f64(&self) -> bool {
        matches!(self, Value::F64(_))
    }

    /// 判断是否为字符串
    pub fn is_string(&self) -> bool {
        matches!(self, Value::String(_))
    }

    /// 判断是否为字节
    pub fn is_bytes(&self) -> bool {
        matches!(self, Value::Bytes(_))
    }

    /// 判断是否为对象
    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// 判断是否为 JSON 值
    pub fn is_json(&self) -> bool {
        matches!(self, Value::Json(_))
    }

    /// 从 HashMap 构造 Value
    pub fn from_map(map: std::collections::HashMap<String, Value>) -> Self {
        Value::Object(map)
    }

    /// 若可能，返回 &str 形式的值
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            Value::Decimal(s) => Some(s),
            _ => None,
        }
    }

    /// 若可能，返回 i64 形式的值
    /// 支持 F32/F64 → i64 的有损转换（数据库 SUM/AVG 等聚合函数常返回浮点类型）
    /// U64 → i64 使用 `try_from`，超过 `i64::MAX` 时返回 `None`（避免静默截断为负数）
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::I8(v) => Some(*v as i64),
            Value::I16(v) => Some(*v as i64),
            Value::I32(v) => Some(*v as i64),
            Value::I64(v) => Some(*v),
            Value::U8(v) => Some(*v as i64),
            Value::U16(v) => Some(*v as i64),
            Value::U32(v) => Some(*v as i64),
            Value::U64(v) => i64::try_from(*v).ok(),
            Value::F32(v) => Some(*v as i64),
            Value::F64(v) => Some(*v as i64),
            Value::Bool(v) => Some(if *v { 1 } else { 0 }),
            Value::String(s) => s.parse::<i64>().ok(),
            Value::Decimal(s) => s.parse::<i64>().ok(),
            _ => None,
        }
    }

    /// 若可能，返回 i32 形式的值
    /// 浮点 → i32 为有损转换；超出 `i32` 范围的整数返回 `None`
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Value::I8(v) => Some(*v as i32),
            Value::I16(v) => Some(*v as i32),
            Value::I32(v) => Some(*v),
            Value::I64(v) => i32::try_from(*v).ok(),
            Value::U8(v) => Some(*v as i32),
            Value::U16(v) => Some(*v as i32),
            Value::U32(v) => i32::try_from(*v).ok(),
            Value::U64(v) => i32::try_from(*v).ok(),
            Value::F32(v) => Some(*v as i32),
            Value::F64(v) => Some(*v as i32),
            Value::Bool(v) => Some(if *v { 1 } else { 0 }),
            Value::String(s) => s.parse::<i32>().ok(),
            Value::Decimal(s) => s.parse::<i32>().ok(),
            _ => None,
        }
    }

    /// 若可能，返回 u32 形式的值
    /// 负数返回 `None`；浮点 → u32 为有损转换
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Value::I8(v) => u32::try_from(*v).ok(),
            Value::I16(v) => u32::try_from(*v).ok(),
            Value::I32(v) => u32::try_from(*v).ok(),
            Value::I64(v) => u32::try_from(*v).ok(),
            Value::U8(v) => Some(*v as u32),
            Value::U16(v) => Some(*v as u32),
            Value::U32(v) => Some(*v),
            Value::U64(v) => u32::try_from(*v).ok(),
            Value::F32(v) => Some(*v as u32),
            Value::F64(v) => Some(*v as u32),
            Value::Bool(v) => Some(if *v { 1 } else { 0 }),
            Value::String(s) => s.parse::<u32>().ok(),
            Value::Decimal(s) => s.parse::<u32>().ok(),
            _ => None,
        }
    }

    /// 若可能，返回 u64 形式的值
    /// 负数返回 `None`；浮点 → u64 为有损转换
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::I8(v) => u64::try_from(*v).ok(),
            Value::I16(v) => u64::try_from(*v).ok(),
            Value::I32(v) => u64::try_from(*v).ok(),
            Value::I64(v) => u64::try_from(*v).ok(),
            Value::U8(v) => Some(*v as u64),
            Value::U16(v) => Some(*v as u64),
            Value::U32(v) => Some(*v as u64),
            Value::U64(v) => Some(*v),
            Value::F32(v) => Some(*v as u64),
            Value::F64(v) => Some(*v as u64),
            Value::Bool(v) => Some(if *v { 1 } else { 0 }),
            Value::String(s) => s.parse::<u64>().ok(),
            Value::Decimal(s) => s.parse::<u64>().ok(),
            _ => None,
        }
    }

    /// 若可能，返回 f64 形式的值
    /// 支持整数类型 → f64 的转换
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::F32(v) => Some(*v as f64),
            Value::F64(v) => Some(*v),
            Value::I8(v) => Some(*v as f64),
            Value::I16(v) => Some(*v as f64),
            Value::I32(v) => Some(*v as f64),
            Value::I64(v) => Some(*v as f64),
            Value::U8(v) => Some(*v as f64),
            Value::U16(v) => Some(*v as f64),
            Value::U32(v) => Some(*v as f64),
            Value::U64(v) => Some(*v as f64),
            Value::Bool(v) => Some(if *v { 1.0 } else { 0.0 }),
            Value::Decimal(s) => s.parse::<f64>().ok(),
            _ => None,
        }
    }

    /// 若可能，返回 bool 形式的值
    /// 支持整数（非 0 即真）、浮点（非 0.0 即真）、字符串（"1"/"true"/"yes"/"on" 为真）的转换
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(v) => Some(*v),
            Value::I8(v) => Some(*v != 0),
            Value::I16(v) => Some(*v != 0),
            Value::I32(v) => Some(*v != 0),
            Value::I64(v) => Some(*v != 0),
            Value::U8(v) => Some(*v != 0),
            Value::U16(v) => Some(*v != 0),
            Value::U32(v) => Some(*v != 0),
            Value::U64(v) => Some(*v != 0),
            Value::F32(v) => Some(*v != 0.0),
            Value::F64(v) => Some(*v != 0.0),
            Value::String(s) => match s.to_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            },
            Value::Null => Some(false),
            _ => None,
        }
    }

    /// 若可能，返回字节切片形式（&[u8]）的值
    /// 字符串类型会返回其 UTF-8 字节
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(v) => Some(v),
            Value::String(s) => Some(s.as_bytes()),
            _ => None,
        }
    }

    /// 转换为 SQL 参数字符串（用于直接拼接 SQL 语句）
    /// 字符串类型会进行转义并加引号；字节类型转换为 X'..' 形式
    ///
    /// # 安全性警告
    ///
    /// 本方法使用简单的 `'` → `''` 转义，对 PostgreSQL/SQLite 默认配置安全，
    /// 但对 MySQL 默认配置（backslash 是转义字符）不安全：含 `\` 的字符串
    /// 可能被 MySQL 误解。**生产环境请使用 [`Value::to_param_with_dialect`]**
    /// 以获得方言感知的转义。
    pub fn to_param(&self) -> Cow<'_, str> {
        match self {
            Value::Null => Cow::Borrowed("NULL"),
            Value::Bool(b) => Cow::Owned(if *b { "TRUE" } else { "FALSE" }.to_string()),
            Value::I8(v) => Cow::Owned(v.to_string()),
            Value::I16(v) => Cow::Owned(v.to_string()),
            Value::I32(v) => Cow::Owned(v.to_string()),
            Value::I64(v) => Cow::Owned(v.to_string()),
            Value::U8(v) => Cow::Owned(v.to_string()),
            Value::U16(v) => Cow::Owned(v.to_string()),
            Value::U32(v) => Cow::Owned(v.to_string()),
            Value::U64(v) => Cow::Owned(v.to_string()),
            Value::F32(v) => Cow::Owned(v.to_string()),
            Value::F64(v) => Cow::Owned(v.to_string()),
            Value::Decimal(s) => Cow::Owned(s.clone()),
            Value::String(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            #[cfg(feature = "perf-box-str")]
            Value::BoxedStr(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            Value::Bytes(b) => Cow::Owned(format!("X'{}'", hex_encode(b))),
            Value::Uuid(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            Value::Date(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            Value::DateTime(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            Value::Time(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            Value::Json(s) => Cow::Owned(format!("'{}'", escape_string(s))),
            Value::Array(arr) => {
                let params: Vec<String> = arr.iter().map(|v| v.to_param().into_owned()).collect();
                Cow::Owned(format!("({})", params.join(", ")))
            }
            Value::Object(_) => Cow::Borrowed("NULL"),
        }
    }

    /// v0.2.2 修复 H-1：方言感知的 SQL 参数转换
    ///
    /// 与 [`to_param`](Self::to_param) 的区别：字符串类型使用 `dialect.escape_string()`
    /// 而非简单的 `'` → `''` 转义，确保在所有方言下都安全：
    ///
    /// - **MySQL**：转义 `\`、`'`、`\0`、`\n`、`\r`、`\t`、`\x1a`
    /// - **PostgreSQL**：仅转义 `'`（依赖 `standard_conforming_strings=on` 默认配置）
    /// - **SQLite**：仅转义 `'`
    ///
    /// # 推荐用法
    ///
    /// ```ignore
    /// use sz_orm_core::{DbType, get_dialect};
    /// let dialect = get_dialect(DbType::MySQL)?;
    /// let v = Value::String("hello\\nworld".to_string());
    /// let param = v.to_param_with_dialect(&**dialect);
    /// ```
    pub fn to_param_with_dialect(&self, dialect: &dyn crate::dialect::Dialect) -> Cow<'_, str> {
        match self {
            Value::Null => Cow::Borrowed("NULL"),
            Value::Bool(b) => Cow::Owned(if *b { "TRUE" } else { "FALSE" }.to_string()),
            Value::I8(v) => Cow::Owned(v.to_string()),
            Value::I16(v) => Cow::Owned(v.to_string()),
            Value::I32(v) => Cow::Owned(v.to_string()),
            Value::I64(v) => Cow::Owned(v.to_string()),
            Value::U8(v) => Cow::Owned(v.to_string()),
            Value::U16(v) => Cow::Owned(v.to_string()),
            Value::U32(v) => Cow::Owned(v.to_string()),
            Value::U64(v) => Cow::Owned(v.to_string()),
            Value::F32(v) => Cow::Owned(v.to_string()),
            Value::F64(v) => Cow::Owned(v.to_string()),
            Value::Decimal(s) => Cow::Owned(s.clone()),
            Value::String(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            #[cfg(feature = "perf-box-str")]
            Value::BoxedStr(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            Value::Bytes(b) => Cow::Owned(format!("X'{}'", hex_encode(b))),
            Value::Uuid(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            Value::Date(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            Value::DateTime(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            Value::Time(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            Value::Json(s) => Cow::Owned(format!("'{}'", dialect.escape_string(s))),
            Value::Array(arr) => {
                let params: Vec<String> = arr
                    .iter()
                    .map(|v| v.to_param_with_dialect(dialect).into_owned())
                    .collect();
                Cow::Owned(format!("({})", params.join(", ")))
            }
            Value::Object(_) => Cow::Borrowed("NULL"),
        }
    }

    /// 从任何实现了 `Into<Value>` 的类型构造 Value
    pub fn from<T: Into<Value>>(v: T) -> Self {
        v.into()
    }

    /// v3.4.0 M3-T5：创建 `BoxedStr` 变体（perf-box-str feature）
    ///
    /// `Box<str>` 为 16 字节（指针 + 长度），比 `String`（24 字节）节省 8 字节。
    /// 适用于不需要修改字符串的场景。
    #[cfg(feature = "perf-box-str")]
    pub fn boxed_str(s: impl Into<Box<str>>) -> Self {
        Value::BoxedStr(s.into())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => write!(f, "NULL"),
            Value::Bool(b) => write!(f, "{}", b),
            Value::I8(v) => write!(f, "{}", v),
            Value::I16(v) => write!(f, "{}", v),
            Value::I32(v) => write!(f, "{}", v),
            Value::I64(v) => write!(f, "{}", v),
            Value::U8(v) => write!(f, "{}", v),
            Value::U16(v) => write!(f, "{}", v),
            Value::U32(v) => write!(f, "{}", v),
            Value::U64(v) => write!(f, "{}", v),
            Value::F32(v) => write!(f, "{}", v),
            Value::F64(v) => write!(f, "{}", v),
            Value::Decimal(v) => write!(f, "{}", v),
            Value::String(v) => write!(f, "'{}'", v),
            #[cfg(feature = "perf-box-str")]
            Value::BoxedStr(v) => write!(f, "'{}'", v),
            Value::Bytes(v) => write!(f, "X'{}'", hex_encode(v)),
            Value::Uuid(v) => write!(f, "'{}'", v),
            Value::Date(v) => write!(f, "'{}'", v),
            Value::DateTime(v) => write!(f, "'{}'", v),
            Value::Time(v) => write!(f, "'{}'", v),
            Value::Json(v) => write!(f, "'{}'", v),
            Value::Array(v) => {
                let items: Vec<String> = v.iter().map(|i| format!("{}", i)).collect();
                write!(f, "({})", items.join(", "))
            }
            Value::Object(map) => {
                let items: Vec<String> = map.iter().map(|(k, v)| format!("{}: {}", k, v)).collect();
                write!(f, "{{{}}}", items.join(", "))
            }
        }
    }
}

impl From<()> for Value {
    fn from(_: ()) -> Self {
        Value::Null
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<i8> for Value {
    fn from(v: i8) -> Self {
        Value::I8(v)
    }
}

impl From<i16> for Value {
    fn from(v: i16) -> Self {
        Value::I16(v)
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::I32(v)
    }
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::I64(v)
    }
}

impl From<u8> for Value {
    fn from(v: u8) -> Self {
        Value::U8(v)
    }
}

impl From<u16> for Value {
    fn from(v: u16) -> Self {
        Value::U16(v)
    }
}

impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::U32(v)
    }
}

impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Value::U64(v)
    }
}

impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Value::F32(v)
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::F64(v)
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_string())
    }
}

impl From<Vec<u8>> for Value {
    fn from(v: Vec<u8>) -> Self {
        Value::Bytes(v)
    }
}

impl From<&[u8]> for Value {
    fn from(v: &[u8]) -> Self {
        Value::Bytes(v.to_vec())
    }
}

impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Self {
        Value::Array(v)
    }
}

/// 字符串字面量转义（v0.2.1 修复 Critical D-1）
///
/// # 旧实现的问题
///
/// 旧实现同时使用 `'` → `''`（标准 SQL）和 `\` → `\\`（MySQL 风格）转义，
/// 导致在 PostgreSQL/SQLite 等不把 `\` 作为转义字符的方言下数据完整性受损
/// （写入 `\\n` 字面量而非 `\n`）。
///
/// # 新实现
///
/// 只使用标准 SQL 转义：`'` → `''`。
///
/// - **SQL 注入防御**：`'` 被转义为 `''`，攻击者无法突破字符串字面量
/// - **数据完整性**：在所有方言（MySQL/PG/SQLite/Oracle）下数据保持原样
/// - **MySQL 兼容性**：MySQL 默认把 `\` 作为转义字符，但我们不主动转义 `\`，
///   所以写入的 `\` 会被 MySQL 解析为字面 `\`（与 PG/SQLite 一致）
///
/// # 注意
///
/// 对于需要方言感知转义的场景（如 MySQL 的 `NO_BACKSLASH_ESCAPES` 模式），
/// 应使用 `Dialect::escape_string()` 方法。
fn escape_string(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len() + s.chars().filter(|&c| c == '\'').count());
    for c in s.chars() {
        if c == '\'' {
            escaped.push_str("''");
        } else {
            escaped.push(c);
        }
    }
    escaped
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// 列类型枚举（v1.1.0 新增）
///
/// 用于 `row_to_value_*` 函数的预解析列类型分派，避免每行每列做字符串 `match`。
/// 适配器在第一行解析列类型为 `Vec<ColType>`，后续行复用枚举分派（编译器优化为跳转表）。
///
/// # 性能优势
///
/// - 字符串 `match type_name` 无法被 LLVM 优化为跳转表（`&str` 比较）
/// - 枚举 `match col_type` 编译为跳转表，O(1) 且缓存友好
/// - 在 SELECT ALL 大结果集场景下，每行每列节省 1 次字符串比较
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColType {
    /// 布尔类型（SQLite BOOLEAN / MySQL BOOLEAN/TINYINT(1) / PG BOOL / Oracle Boolean）
    Bool,
    /// 8 位有符号整数（MySQL TINYINT）
    I8,
    /// 16 位有符号整数（MySQL SMALLINT / PG INT2）
    I16,
    /// 32 位有符号整数（MySQL INT/MEDIUMINT / PG INT4）
    I32,
    /// 64 位有符号整数（MySQL BIGINT / PG INT8 / SQLite INTEGER / Oracle NUMBER）
    I64,
    /// 8 位无符号整数（MySQL TINYINT UNSIGNED）
    U8,
    /// 16 位无符号整数（MySQL SMALLINT UNSIGNED）
    U16,
    /// 32 位无符号整数（MySQL INT UNSIGNED/MEDIUMINT UNSIGNED）
    U32,
    /// 64 位无符号整数（MySQL BIGINT UNSIGNED）
    U64,
    /// 32 位浮点数（MySQL FLOAT / PG FLOAT4 / SQLite REAL）
    F32,
    /// 64 位浮点数（MySQL DOUBLE / PG FLOAT8 / Oracle BinaryDouble）
    F64,
    /// 高精度十进制数（MySQL DECIMAL/NUMERIC/NEWDECIMAL / PG NUMERIC / Oracle NUMBER(p,s)）
    Decimal,
    /// 字符串类型（TEXT/VARCHAR/CHAR/CLOB 等）
    String,
    /// 字节类型（BLOB/BYTEA/RAW 等）
    Bytes,
    /// 日期类型（DATE）
    Date,
    /// 日期时间类型（DATETIME/TIMESTAMP）
    DateTime,
    /// 时间类型（TIME）
    Time,
    /// JSON 类型
    Json,
    /// UUID 类型
    Uuid,
    /// 数组类型（PG TEXT[]/VARCHAR[]/BPCHAR[]/NAME[] 等，元素按 String 解码）
    Array,
    /// 未知类型（回退到 i64 → f64 → bool → String 顺序尝试）
    Unknown,
}

impl ColType {
    /// 从数据库类型名解析为 ColType（通用回退实现）
    ///
    /// 各适配器应优先使用自己专门的 `parse_col_type_<db>` 函数（覆盖数据库特有类型名），
    /// 此函数作为通用回退，覆盖最常见的标准 SQL 类型名。
    ///
    /// # 注意
    ///
    /// "INTEGER" 在通用映射中被归为 I32（与 MySQL INT/PG INT4 一致）。
    /// **SQLite 适配器必须使用 [`ColType::parse_sqlite`]**：SQLite 的 INTEGER
    /// 类型采用动态存储，可容纳 64 位整数（sqlx 默认按 i64 解码），若按 I32
    /// 解码会在数值超过 i32::MAX 时截断。
    pub fn from_type_name(type_name: &str) -> Self {
        match type_name {
            "BOOLEAN" | "BOOL" => Self::Bool,
            "TINYINT" => Self::I8,
            "SMALLINT" | "INT2" => Self::I16,
            "INT" | "INT4" | "OID" | "MEDIUMINT" | "INTEGER" => Self::I32,
            "BIGINT" | "INT8" => Self::I64,
            "TINYINT UNSIGNED" => Self::U8,
            "SMALLINT UNSIGNED" => Self::U16,
            "INT UNSIGNED" | "MEDIUMINT UNSIGNED" => Self::U32,
            "BIGINT UNSIGNED" => Self::U64,
            "FLOAT" | "FLOAT4" | "REAL" => Self::F32,
            "DOUBLE" | "FLOAT8" => Self::F64,
            "DECIMAL" | "NUMERIC" | "NEWDECIMAL" | "MONEY" => Self::Decimal,
            "TEXT" | "VARCHAR" | "CHAR" | "NAME" => Self::String,
            "BLOB" | "BYTEA" => Self::Bytes,
            "DATE" => Self::Date,
            "DATETIME" | "TIMESTAMP" => Self::DateTime,
            "TIME" => Self::Time,
            "JSON" => Self::Json,
            "UUID" => Self::Uuid,
            _ => Self::Unknown,
        }
    }

    /// SQLite 专用列类型解析
    ///
    /// SQLite 使用动态类型系统（type affinity），同一列可存储 INT/REAL/TEXT/BLOB 任意类型。
    /// sqlx 报告的类型名遵循 SQLite 的"声明类型"（declared type）规则：
    ///
    /// - **INTEGER**：实际可容纳 8 字节整数（最大 2^63-1），sqlx 默认按 `i64` 解码。
    ///   若按 I32 解码，数值超过 `i32::MAX` 会静默截断。
    /// - **INT/INTEGER/BIGINT** 等：在 SQLite 中都按 INTEGER 亲和性处理，应统一映射为 I64。
    /// - **REAL/FLOAT/DOUBLE**：映射为 F64（SQLite REAL 是 8 字节 IEEE 754）。
    /// - **TEXT/CLOB**：映射为 String。
    /// - **BLOB**：映射为 Bytes。
    /// - **NUMERIC/DECIMAL**：保留为 Decimal（按字符串解码避免精度丢失）。
    /// - **BOOLEAN**：SQLite 无原生 BOOLEAN，存为 INTEGER 0/1，但声明 BOOLEAN 时按 Bool 解码。
    /// - **DATETIME/TIMESTAMP/DATE/TIME**：SQLite 通常以 TEXT 存储，按 String 解码。
    /// - **JSON**：SQLite 4.x 后有 JSON 类型，按 String 解码（保留原始 JSON 文本）。
    pub fn parse_sqlite(type_name: &str) -> Self {
        // SQLite type_info 可能返回空字符串（NULL 或表达式结果），按 Unknown 处理
        if type_name.is_empty() {
            return Self::Unknown;
        }
        match type_name.to_uppercase().as_str() {
            // SQLite INTEGER 亲和性：实际为 64 位有符号整数
            "INTEGER" | "INT" | "BIGINT" | "INT8" | "INT4" | "INT2" | "TINYINT" | "SMALLINT"
            | "MEDIUMINT" => Self::I64,
            "BOOLEAN" | "BOOL" => Self::Bool,
            "REAL" | "FLOAT" | "DOUBLE" | "FLOAT8" | "DOUBLE PRECISION" => Self::F64,
            "DECIMAL" | "NUMERIC" => Self::Decimal,
            "TEXT" | "CLOB" | "VARCHAR" | "CHAR" | "NAME" => Self::String,
            "BLOB" => Self::Bytes,
            "DATE" => Self::Date,
            "DATETIME" | "TIMESTAMP" => Self::DateTime,
            "TIME" => Self::Time,
            "JSON" => Self::Json,
            _ => Self::Unknown,
        }
    }

    /// MySQL 专用列类型解析
    ///
    /// MySQL 类型名来自 `Column::type_info().name()`，遵循 MySQL 协议报告的类型名。
    pub fn parse_mysql(type_name: &str) -> Self {
        match type_name.to_uppercase().as_str() {
            "TINYINT" => Self::I8,
            "SMALLINT" => Self::I16,
            "INT" | "INTEGER" | "MEDIUMINT" => Self::I32,
            "BIGINT" => Self::I64,
            "TINYINT UNSIGNED" => Self::U8,
            "SMALLINT UNSIGNED" => Self::U16,
            "INT UNSIGNED" | "MEDIUMINT UNSIGNED" => Self::U32,
            "BIGINT UNSIGNED" => Self::U64,
            "FLOAT" => Self::F32,
            "DOUBLE" => Self::F64,
            "DECIMAL" | "NUMERIC" | "NEWDECIMAL" => Self::Decimal,
            "VARCHAR" | "CHAR" | "TEXT" | "TINYTEXT" | "MEDIUMTEXT" | "LONGTEXT" | "ENUM"
            | "SET" => Self::String,
            "BLOB" | "TINYBLOB" | "MEDIUMBLOB" | "LONGBLOB" | "BINARY" | "VARBINARY" => Self::Bytes,
            "DATE" => Self::Date,
            "DATETIME" | "TIMESTAMP" => Self::DateTime,
            "TIME" => Self::Time,
            "YEAR" => Self::I16,
            "JSON" => Self::Json,
            "BOOLEAN" | "BOOL" => Self::Bool,
            _ => Self::from_type_name(type_name),
        }
    }

    /// PostgreSQL 专用列类型解析
    ///
    /// PostgreSQL 类型名来自 `Column::type_info().name()`，使用 PG 内部类型名（如 INT4/INT8/FLOAT8）。
    pub fn parse_postgres(type_name: &str) -> Self {
        match type_name.to_uppercase().as_str() {
            "BOOL" => Self::Bool,
            "INT2" | "SMALLINT" => Self::I16,
            "INT4" | "INTEGER" | "INT" => Self::I32,
            "INT8" | "BIGINT" => Self::I64,
            "FLOAT4" | "REAL" => Self::F32,
            "FLOAT8" | "DOUBLE PRECISION" => Self::F64,
            "NUMERIC" | "DECIMAL" | "MONEY" => Self::Decimal,
            "TEXT" | "VARCHAR" | "CHAR" | "BPCHAR" | "NAME" | "CITEXT" => Self::String,
            // 一维字符串数组：sqlx 对 TEXT[]/VARCHAR[]/CHAR[]/NAME[]（OID
            // 1009/1015/1014/1003）的 type_info 名即 "XXX[]" 形态；
            // `Vec<String>` 解码通道的 array_compatible 接受这四种元素类型
            "TEXT[]" | "VARCHAR[]" | "CHAR[]" | "NAME[]" => Self::Array,
            "BYTEA" => Self::Bytes,
            "DATE" => Self::Date,
            "TIMESTAMP" | "TIMESTAMPTZ" => Self::DateTime,
            "TIME" | "TIMETZ" => Self::Time,
            "JSON" | "JSONB" => Self::Json,
            "UUID" => Self::Uuid,
            "OID" => Self::I32,
            _ => Self::from_type_name(type_name),
        }
    }
}

/// 位置式查询结果类型
///
/// 用于 `Connection::query_values` / `query_values_with_params`，绕过
/// `HashMap<String, Value>` 行映射的开销，直接返回列名 + 按列顺序的值矩阵。
///
/// # 性能优势
///
/// - 普通 `query` 返回 `Vec<HashMap<String, Value>>`，每行每列需哈希计算 + 字符串克隆
/// - `QueryValues` 返回 `(Vec<String>, Vec<Vec<Value>>)`，列名只分配一次，
///   每行值按列序号直接 `Vec::push`，无哈希计算
/// - 在 SELECT ALL 大结果集场景下，比 `query` 提升 30%~50%
///
/// # 用法
///
/// ```rust,ignore
/// let (names, values_matrix): QueryValues = conn.query_values("SELECT id, name FROM users").await?;
/// // names = ["id", "name"]
/// // values_matrix[0] = [Value::I64(1), Value::String("Alice".into())]
/// ```
pub type QueryValues = (Vec<String>, Vec<Vec<Value>>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_value_is_null() {
        assert!(Value::Null.is_null());
        assert!(!Value::I64(0).is_null());
    }

    // ---- P0-2：编译期 const 辅助函数测试 ----

    #[test]
    fn test_const_str_eq() {
        assert!(__sz_orm_const_str_eq("id", "id"));
        assert!(__sz_orm_const_str_eq("user_id", "user_id"));
        assert!(!__sz_orm_const_str_eq("id", "ID"));
        assert!(!__sz_orm_const_str_eq("id", "idd"));
        assert!(!__sz_orm_const_str_eq("", "id"));
        assert!(__sz_orm_const_str_eq("", ""));
    }

    #[test]
    fn test_const_types_compatible_same_category() {
        // 同一逻辑分类 → 兼容
        assert!(__sz_orm_const_types_compatible("BIGINT", "BIGINT"));
        assert!(__sz_orm_const_types_compatible("bigint", "BIGINT"));
        assert!(__sz_orm_const_types_compatible("INT8", "BIGINT")); // PG 风格
        assert!(__sz_orm_const_types_compatible("varchar", "TEXT"));
        assert!(__sz_orm_const_types_compatible("VARCHAR", "VARCHAR"));
        assert!(__sz_orm_const_types_compatible("timestamp", "DATETIME"));
        assert!(__sz_orm_const_types_compatible("int4", "INT"));
        assert!(__sz_orm_const_types_compatible("jsonb", "JSON"));
        assert!(__sz_orm_const_types_compatible("numeric", "DECIMAL"));
    }

    #[test]
    fn test_const_types_compatible_different_category() {
        // 不同逻辑分类 → 不兼容
        assert!(!__sz_orm_const_types_compatible("BIGINT", "TEXT"));
        assert!(!__sz_orm_const_types_compatible("VARCHAR", "INT"));
        assert!(!__sz_orm_const_types_compatible("JSON", "BIGINT"));
        assert!(!__sz_orm_const_types_compatible("BLOB", "DATE"));
        assert!(!__sz_orm_const_types_compatible("DOUBLE", "INT"));
    }

    #[test]
    fn test_const_types_compatible_unknown_tolerant() {
        // 未知类型分类为 0 → 容忍（不误报）
        assert!(__sz_orm_const_types_compatible("CUSTOM_TYPE", "BIGINT"));
        assert!(__sz_orm_const_types_compatible("BIGINT", "CUSTOM_TYPE"));
        assert!(__sz_orm_const_types_compatible("UNKNOWN1", "UNKNOWN2"));
    }

    #[test]
    fn test_col_type_from_type_name() {
        // 标准类型
        assert_eq!(ColType::from_type_name("BOOLEAN"), ColType::Bool);
        assert_eq!(ColType::from_type_name("TINYINT"), ColType::I8);
        assert_eq!(ColType::from_type_name("SMALLINT"), ColType::I16);
        assert_eq!(ColType::from_type_name("INT"), ColType::I32);
        assert_eq!(ColType::from_type_name("BIGINT"), ColType::I64);
        assert_eq!(ColType::from_type_name("INT UNSIGNED"), ColType::U32);
        assert_eq!(ColType::from_type_name("FLOAT"), ColType::F32);
        assert_eq!(ColType::from_type_name("DOUBLE"), ColType::F64);
        assert_eq!(ColType::from_type_name("TEXT"), ColType::String);
        assert_eq!(ColType::from_type_name("BLOB"), ColType::Bytes);
        assert_eq!(ColType::from_type_name("DATE"), ColType::Date);
        assert_eq!(ColType::from_type_name("TIMESTAMP"), ColType::DateTime);
        assert_eq!(ColType::from_type_name("JSON"), ColType::Json);
        // PG 风格
        assert_eq!(ColType::from_type_name("INT2"), ColType::I16);
        assert_eq!(ColType::from_type_name("INT4"), ColType::I32);
        assert_eq!(ColType::from_type_name("INT8"), ColType::I64);
        assert_eq!(ColType::from_type_name("FLOAT4"), ColType::F32);
        assert_eq!(ColType::from_type_name("FLOAT8"), ColType::F64);
        assert_eq!(ColType::from_type_name("BYTEA"), ColType::Bytes);
        // 未知类型
        assert_eq!(ColType::from_type_name("UNKNOWN_TYPE"), ColType::Unknown);
        assert_eq!(ColType::from_type_name(""), ColType::Unknown);
    }

    #[test]
    fn test_value_as_i64() {
        assert_eq!(Value::I64(42).as_i64(), Some(42));
        assert_eq!(Value::I32(42).as_i64(), Some(42));
        assert_eq!(Value::Bool(true).as_i64(), Some(1));
        assert!(Value::String("test".to_string()).as_i64().is_none());
    }

    #[test]
    fn test_value_as_f64() {
        assert_eq!(Value::F64(2.5).as_f64(), Some(2.5));
        assert_eq!(Value::I64(42).as_f64(), Some(42.0));
    }

    #[test]
    fn test_value_as_str() {
        assert_eq!(Value::String("hello".to_string()).as_str(), Some("hello"));
    }

    #[test]
    fn test_value_to_param() {
        assert_eq!(Value::Null.to_param(), "NULL");
        assert_eq!(Value::Bool(true).to_param(), "TRUE");
        assert_eq!(Value::I64(42).to_param(), "42");
        assert_eq!(Value::String("test".to_string()).to_param(), "'test'");
        assert_eq!(Value::String("it's".to_string()).to_param(), "'it''s'");
    }

    #[test]
    fn test_value_into() {
        let v: Value = 42i64.into();
        assert_eq!(v, Value::I64(42));

        let v: Value = "hello".into();
        assert_eq!(v, Value::String("hello".to_string()));

        let arr: Vec<Value> = vec![Value::I64(1), Value::I64(2)];
        let v: Value = arr.into();
        assert_eq!(v, Value::Array(vec![Value::I64(1), Value::I64(2)]));
    }

    #[test]
    fn test_value_display() {
        assert_eq!(format!("{}", Value::Null), "NULL");
        assert_eq!(format!("{}", Value::Bool(true)), "true");
        assert_eq!(format!("{}", Value::I64(42)), "42");
        assert_eq!(format!("{}", Value::String("test".to_string())), "'test'");
    }

    /// M3-T5.2：Box<str> vs String 内存占用对比
    #[test]
    fn test_box_str_size() {
        let string_size = std::mem::size_of::<String>();
        let box_str_size = std::mem::size_of::<Box<str>>();
        assert_eq!(string_size, 24);
        assert_eq!(box_str_size, 16);
        assert_eq!(string_size - box_str_size, 8);
    }

    /// M3-T5：BoxedStr 变体行为验证
    #[cfg(feature = "perf-box-str")]
    #[test]
    fn test_boxed_str_variant() {
        let v = Value::boxed_str("hello");
        assert_eq!(format!("{}", v), "'hello'");
        assert_eq!(v.to_param(), "'hello'");
    }

    // ---- T26b：覆盖率提升测试 ----

    #[test]
    fn t26v_clonecheap_copy() {
        assert_eq!(Value::Null.clonecheap(), Value::Null);
        assert_eq!(Value::Bool(true).clonecheap(), Value::Bool(true));
        assert_eq!(Value::I8(-1).clonecheap(), Value::I8(-1));
        assert_eq!(Value::I16(-2).clonecheap(), Value::I16(-2));
        assert_eq!(Value::I32(-3).clonecheap(), Value::I32(-3));
        assert_eq!(Value::I64(-4).clonecheap(), Value::I64(-4));
        assert_eq!(Value::U8(5).clonecheap(), Value::U8(5));
        assert_eq!(Value::U16(6).clonecheap(), Value::U16(6));
        assert_eq!(Value::U32(7).clonecheap(), Value::U32(7));
        assert_eq!(Value::U64(8).clonecheap(), Value::U64(8));
        assert_eq!(Value::F32(1.5).clonecheap(), Value::F32(1.5));
        assert_eq!(Value::F64(2.5).clonecheap(), Value::F64(2.5));
    }

    #[test]
    fn t26v_clonecheap_non_copy() {
        let s = Value::String("hello".to_string());
        assert_eq!(s.clonecheap(), s);
        let b = Value::Bytes(vec![1, 2, 3]);
        assert_eq!(b.clonecheap(), b);
        let d = Value::Decimal("1.23".to_string());
        assert_eq!(d.clonecheap(), d);
        let arr = Value::Array(vec![Value::I64(1)]);
        assert_eq!(arr.clonecheap(), arr);
        let obj = Value::Object(std::collections::HashMap::from([(
            "k".to_string(),
            Value::I64(1),
        )]));
        assert_eq!(obj.clonecheap(), obj);
        assert_eq!(
            Value::Uuid("u".to_string()).clonecheap(),
            Value::Uuid("u".to_string())
        );
        assert_eq!(
            Value::Date("d".to_string()).clonecheap(),
            Value::Date("d".to_string())
        );
        assert_eq!(
            Value::DateTime("dt".to_string()).clonecheap(),
            Value::DateTime("dt".to_string())
        );
        assert_eq!(
            Value::Time("t".to_string()).clonecheap(),
            Value::Time("t".to_string())
        );
        assert_eq!(
            Value::Json("j".to_string()).clonecheap(),
            Value::Json("j".to_string())
        );
    }

    #[test]
    fn t26v_is_predicates() {
        assert!(Value::Bool(false).is_bool());
        assert!(Value::I64(0).is_i64());
        assert!(Value::F64(0.0).is_f64());
        assert!(Value::String("x".to_string()).is_string());
        assert!(Value::Bytes(vec![]).is_bytes());
        assert!(Value::Object(std::collections::HashMap::new()).is_object());
        assert!(!Value::Null.is_bool());
        assert!(!Value::Bool(true).is_i64());
        assert!(!Value::I64(1).is_f64());
        assert!(!Value::F64(1.0).is_string());
        assert!(!Value::String("y".to_string()).is_bytes());
        assert!(!Value::Bytes(vec![1]).is_object());
    }

    #[test]
    fn t26v_from_map() {
        let map = std::collections::HashMap::from([("k".to_string(), Value::I64(1))]);
        let v = Value::from_map(map);
        assert!(v.is_object());
        assert_eq!(v.to_param(), "NULL");
    }

    #[test]
    fn t26v_as_str() {
        assert_eq!(Value::String("hello".to_string()).as_str(), Some("hello"));
        assert_eq!(Value::Decimal("1.23".to_string()).as_str(), Some("1.23"));
        assert!(Value::I64(42).as_str().is_none());
        assert!(Value::Null.as_str().is_none());
    }

    #[test]
    fn t26v_as_i64_int_variants() {
        assert_eq!(Value::I8(-1).as_i64(), Some(-1));
        assert_eq!(Value::I16(-2).as_i64(), Some(-2));
        assert_eq!(Value::I32(-3).as_i64(), Some(-3));
        assert_eq!(Value::I64(42).as_i64(), Some(42));
        assert_eq!(Value::U8(5).as_i64(), Some(5));
        assert_eq!(Value::U16(6).as_i64(), Some(6));
        assert_eq!(Value::U32(7).as_i64(), Some(7));
        assert_eq!(Value::U64(8).as_i64(), Some(8));
    }

    #[test]
    fn t26v_as_i64_u64_overflow() {
        assert_eq!(Value::U64(u64::MAX).as_i64(), None);
        assert_eq!(Value::U64(i64::MAX as u64).as_i64(), Some(i64::MAX));
    }

    #[test]
    fn t26v_as_i64_float_bool() {
        assert_eq!(Value::F32(1.5).as_i64(), Some(1));
        assert_eq!(Value::F64(2.5).as_i64(), Some(2));
        assert_eq!(Value::Bool(true).as_i64(), Some(1));
        assert_eq!(Value::Bool(false).as_i64(), Some(0));
    }

    #[test]
    fn t26v_as_i64_string_decimal() {
        assert_eq!(Value::String("42".to_string()).as_i64(), Some(42));
        assert!(Value::String("test".to_string()).as_i64().is_none());
        assert_eq!(Value::Decimal("42".to_string()).as_i64(), Some(42));
        assert!(Value::Decimal("1.23".to_string()).as_i64().is_none());
    }

    #[test]
    fn t26v_as_i64_null_other() {
        assert!(Value::Null.as_i64().is_none());
        assert!(Value::Bytes(vec![1]).as_i64().is_none());
        assert!(Value::Array(vec![]).as_i64().is_none());
        assert!(Value::Date("d".to_string()).as_i64().is_none());
    }

    #[test]
    fn t26v_as_i32_variants() {
        assert_eq!(Value::I8(-1).as_i32(), Some(-1));
        assert_eq!(Value::I16(-2).as_i32(), Some(-2));
        assert_eq!(Value::I32(-3).as_i32(), Some(-3));
        assert_eq!(Value::I64(42).as_i32(), Some(42));
        assert_eq!(Value::U8(5).as_i32(), Some(5));
        assert_eq!(Value::U16(6).as_i32(), Some(6));
        assert_eq!(Value::U32(7).as_i32(), Some(7));
        assert_eq!(Value::U64(8).as_i32(), Some(8));
        assert_eq!(Value::String("42".to_string()).as_i32(), Some(42));
        assert!(Value::String("x".to_string()).as_i32().is_none());
        assert!(Value::Null.as_i32().is_none());
    }

    #[test]
    fn t26v_as_i32_out_of_range() {
        assert_eq!(Value::I64(i64::MAX).as_i32(), None);
        assert_eq!(Value::U32(u32::MAX).as_i32(), None);
        assert_eq!(Value::U64(u64::MAX).as_i32(), None);
    }

    #[test]
    fn t26v_as_u32_variants() {
        assert_eq!(Value::U8(5).as_u32(), Some(5));
        assert_eq!(Value::U16(6).as_u32(), Some(6));
        assert_eq!(Value::U32(7).as_u32(), Some(7));
        assert_eq!(Value::U64(8).as_u32(), Some(8));
        assert_eq!(Value::I32(42).as_u32(), Some(42));
        assert_eq!(Value::String("42".to_string()).as_u32(), Some(42));
        assert!(Value::String("x".to_string()).as_u32().is_none());
        assert!(Value::Null.as_u32().is_none());
    }

    #[test]
    fn t26v_as_u32_rejects_negative_and_overflow() {
        assert_eq!(Value::I32(-1).as_u32(), None);
        assert_eq!(Value::I64(-1).as_u32(), None);
        assert_eq!(Value::U64(u64::MAX).as_u32(), None);
    }

    #[test]
    fn t26v_as_u64_variants() {
        assert_eq!(Value::U8(5).as_u64(), Some(5));
        assert_eq!(Value::U16(6).as_u64(), Some(6));
        assert_eq!(Value::U32(7).as_u64(), Some(7));
        assert_eq!(Value::U64(u64::MAX).as_u64(), Some(u64::MAX));
        assert_eq!(Value::I32(42).as_u64(), Some(42));
        assert_eq!(Value::String("42".to_string()).as_u64(), Some(42));
        assert!(Value::String("x".to_string()).as_u64().is_none());
        assert!(Value::Null.as_u64().is_none());
    }

    #[test]
    fn t26v_as_u64_rejects_negative() {
        assert_eq!(Value::I64(-1).as_u64(), None);
        assert_eq!(Value::I8(-1).as_u64(), None);
    }

    #[test]
    fn t26v_as_f64_all() {
        assert_eq!(Value::F32(1.5).as_f64(), Some(1.5));
        assert_eq!(Value::F64(2.5).as_f64(), Some(2.5));
        assert_eq!(Value::I8(-1).as_f64(), Some(-1.0));
        assert_eq!(Value::I16(-2).as_f64(), Some(-2.0));
        assert_eq!(Value::I32(-3).as_f64(), Some(-3.0));
        assert_eq!(Value::I64(42).as_f64(), Some(42.0));
        assert_eq!(Value::U8(5).as_f64(), Some(5.0));
        assert_eq!(Value::U16(6).as_f64(), Some(6.0));
        assert_eq!(Value::U32(7).as_f64(), Some(7.0));
        assert_eq!(Value::U64(8).as_f64(), Some(8.0));
        assert_eq!(Value::Bool(true).as_f64(), Some(1.0));
        assert_eq!(Value::Bool(false).as_f64(), Some(0.0));
        assert_eq!(Value::Decimal("1.5".to_string()).as_f64(), Some(1.5));
        assert!(Value::Decimal("abc".to_string()).as_f64().is_none());
        assert!(Value::Null.as_f64().is_none());
        assert!(Value::String("1.5".to_string()).as_f64().is_none());
        assert!(Value::Bytes(vec![]).as_f64().is_none());
    }

    #[test]
    fn t26v_as_bool_int_float() {
        assert_eq!(Value::Bool(true).as_bool(), Some(true));
        assert_eq!(Value::Bool(false).as_bool(), Some(false));
        assert_eq!(Value::I8(1).as_bool(), Some(true));
        assert_eq!(Value::I8(0).as_bool(), Some(false));
        assert_eq!(Value::I16(1).as_bool(), Some(true));
        assert_eq!(Value::I32(1).as_bool(), Some(true));
        assert_eq!(Value::I64(1).as_bool(), Some(true));
        assert_eq!(Value::U8(1).as_bool(), Some(true));
        assert_eq!(Value::U16(1).as_bool(), Some(true));
        assert_eq!(Value::U32(1).as_bool(), Some(true));
        assert_eq!(Value::U64(1).as_bool(), Some(true));
        assert_eq!(Value::F32(1.5).as_bool(), Some(true));
        assert_eq!(Value::F32(0.0).as_bool(), Some(false));
        assert_eq!(Value::F64(1.5).as_bool(), Some(true));
        assert_eq!(Value::F64(0.0).as_bool(), Some(false));
    }

    #[test]
    fn t26v_as_bool_string() {
        assert_eq!(Value::String("1".to_string()).as_bool(), Some(true));
        assert_eq!(Value::String("true".to_string()).as_bool(), Some(true));
        assert_eq!(Value::String("yes".to_string()).as_bool(), Some(true));
        assert_eq!(Value::String("on".to_string()).as_bool(), Some(true));
        assert_eq!(Value::String("TRUE".to_string()).as_bool(), Some(true));
        assert_eq!(Value::String("0".to_string()).as_bool(), Some(false));
        assert_eq!(Value::String("false".to_string()).as_bool(), Some(false));
        assert_eq!(Value::String("no".to_string()).as_bool(), Some(false));
        assert_eq!(Value::String("off".to_string()).as_bool(), Some(false));
        assert!(Value::String("maybe".to_string()).as_bool().is_none());
    }

    #[test]
    fn t26v_as_bool_null_other() {
        assert_eq!(Value::Null.as_bool(), Some(false));
        assert!(Value::Decimal("1".to_string()).as_bool().is_none());
        assert!(Value::Bytes(vec![]).as_bool().is_none());
        assert!(Value::Array(vec![]).as_bool().is_none());
        assert!(Value::Object(std::collections::HashMap::new())
            .as_bool()
            .is_none());
    }

    #[test]
    fn t26v_as_bytes() {
        assert_eq!(
            Value::Bytes(vec![1, 2, 3]).as_bytes(),
            Some(&[1u8, 2, 3][..])
        );
        assert_eq!(
            Value::String("abc".to_string()).as_bytes(),
            Some(&b"abc"[..])
        );
        assert!(Value::I64(42).as_bytes().is_none());
        assert!(Value::Null.as_bytes().is_none());
    }

    #[test]
    fn t26v_to_param_numeric() {
        assert_eq!(Value::Null.to_param(), "NULL");
        assert_eq!(Value::Bool(true).to_param(), "TRUE");
        assert_eq!(Value::Bool(false).to_param(), "FALSE");
        assert_eq!(Value::I8(-1).to_param(), "-1");
        assert_eq!(Value::I16(-2).to_param(), "-2");
        assert_eq!(Value::I32(-3).to_param(), "-3");
        assert_eq!(Value::I64(42).to_param(), "42");
        assert_eq!(Value::U8(5).to_param(), "5");
        assert_eq!(Value::U16(6).to_param(), "6");
        assert_eq!(Value::U32(7).to_param(), "7");
        assert_eq!(Value::U64(8).to_param(), "8");
        assert_eq!(Value::F32(1.5).to_param(), "1.5");
        assert_eq!(Value::F64(2.5).to_param(), "2.5");
        assert_eq!(Value::Decimal("1.23".to_string()).to_param(), "1.23");
    }

    #[test]
    fn t26v_to_param_string_like() {
        assert_eq!(Value::String("test".to_string()).to_param(), "'test'");
        assert_eq!(Value::String("it's".to_string()).to_param(), "'it''s'");
        assert_eq!(Value::Uuid("u".to_string()).to_param(), "'u'");
        assert_eq!(
            Value::Date("2026-01-01".to_string()).to_param(),
            "'2026-01-01'"
        );
        assert_eq!(
            Value::DateTime("2026-01-01T00:00:00".to_string()).to_param(),
            "'2026-01-01T00:00:00'"
        );
        assert_eq!(Value::Time("00:00:00".to_string()).to_param(), "'00:00:00'");
        assert_eq!(
            Value::Json("{\"a\":1}".to_string()).to_param(),
            "'{\"a\":1}'"
        );
    }

    #[test]
    fn t26v_to_param_bytes() {
        assert_eq!(Value::Bytes(vec![]).to_param(), "X''");
        assert_eq!(Value::Bytes(vec![0x01, 0xff]).to_param(), "X'01ff'");
    }

    #[test]
    fn t26v_to_param_array_object() {
        let arr = Value::Array(vec![Value::I64(1), Value::String("a".to_string())]);
        assert_eq!(arr.to_param(), "(1, 'a')");
        let obj = Value::Object(std::collections::HashMap::from([(
            "k".to_string(),
            Value::I64(1),
        )]));
        assert_eq!(obj.to_param(), "NULL");
    }

    #[test]
    fn t26v_to_param_with_dialect() {
        use crate::dialect::MySqlDialect;
        let dialect = MySqlDialect;
        assert_eq!(Value::Null.to_param_with_dialect(&dialect), "NULL");
        assert_eq!(Value::I64(42).to_param_with_dialect(&dialect), "42");
        assert_eq!(Value::Bool(true).to_param_with_dialect(&dialect), "TRUE");
        assert_eq!(
            Value::String("hello'world".to_string()).to_param_with_dialect(&dialect),
            "'hello\\'world'"
        );
        assert_eq!(
            Value::Bytes(vec![0x01, 0xff]).to_param_with_dialect(&dialect),
            "X'01ff'"
        );
        let arr = Value::Array(vec![Value::I64(1), Value::I64(2)]);
        assert_eq!(arr.to_param_with_dialect(&dialect), "(1, 2)");
        let obj = Value::Object(std::collections::HashMap::new());
        assert_eq!(obj.to_param_with_dialect(&dialect), "NULL");
    }

    #[test]
    fn t26v_display_all() {
        assert_eq!(format!("{}", Value::Null), "NULL");
        assert_eq!(format!("{}", Value::Bool(true)), "true");
        assert_eq!(format!("{}", Value::Bool(false)), "false");
        assert_eq!(format!("{}", Value::I8(-1)), "-1");
        assert_eq!(format!("{}", Value::I16(-2)), "-2");
        assert_eq!(format!("{}", Value::I32(-3)), "-3");
        assert_eq!(format!("{}", Value::I64(42)), "42");
        assert_eq!(format!("{}", Value::U8(5)), "5");
        assert_eq!(format!("{}", Value::U16(6)), "6");
        assert_eq!(format!("{}", Value::U32(7)), "7");
        assert_eq!(format!("{}", Value::U64(8)), "8");
        assert_eq!(format!("{}", Value::F32(1.5)), "1.5");
        assert_eq!(format!("{}", Value::F64(2.5)), "2.5");
        assert_eq!(format!("{}", Value::Decimal("1.23".to_string())), "1.23");
        assert_eq!(format!("{}", Value::String("x".to_string())), "'x'");
        assert_eq!(format!("{}", Value::Bytes(vec![0x01, 0xff])), "X'01ff'");
        assert_eq!(format!("{}", Value::Uuid("u".to_string())), "'u'");
        assert_eq!(format!("{}", Value::Date("d".to_string())), "'d'");
        assert_eq!(format!("{}", Value::DateTime("dt".to_string())), "'dt'");
        assert_eq!(format!("{}", Value::Time("t".to_string())), "'t'");
        assert_eq!(format!("{}", Value::Json("j".to_string())), "'j'");
        assert_eq!(
            format!("{}", Value::Array(vec![Value::I64(1), Value::I64(2)])),
            "(1, 2)"
        );
        let obj = Value::Object(std::collections::HashMap::from([(
            "k".to_string(),
            Value::I64(1),
        )]));
        assert_eq!(format!("{}", obj), "{k: 1}");
    }

    #[test]
    fn t26v_from_integers() {
        assert_eq!(Value::from(-1i8), Value::I8(-1));
        assert_eq!(Value::from(-2i16), Value::I16(-2));
        assert_eq!(Value::from(-3i32), Value::I32(-3));
        assert_eq!(Value::from(42i64), Value::I64(42));
        assert_eq!(Value::from(5u8), Value::U8(5));
        assert_eq!(Value::from(6u16), Value::U16(6));
        assert_eq!(Value::from(7u32), Value::U32(7));
        assert_eq!(Value::from(8u64), Value::U64(8));
        let v: Value = ().into();
        assert_eq!(v, Value::Null);
        let v: Value = true.into();
        assert_eq!(v, Value::Bool(true));
    }

    #[test]
    fn t26v_from_floats_strings() {
        assert_eq!(Value::from(1.5f32), Value::F32(1.5));
        assert_eq!(Value::from(2.5f64), Value::F64(2.5));
        let v: Value = "hello".into();
        assert_eq!(v, Value::String("hello".to_string()));
        let v: Value = String::from("world").into();
        assert_eq!(v, Value::String("world".to_string()));
    }

    #[test]
    fn t26v_from_collections() {
        let v: Value = vec![1u8, 2, 3].into();
        assert_eq!(v, Value::Bytes(vec![1, 2, 3]));
        let v: Value = [1u8, 2, 3].as_slice().into();
        assert_eq!(v, Value::Bytes(vec![1, 2, 3]));
        let arr: Vec<Value> = vec![Value::I64(1), Value::I64(2)];
        let v: Value = arr.into();
        assert_eq!(v, Value::Array(vec![Value::I64(1), Value::I64(2)]));
    }

    #[test]
    fn t26v_from_value_int_errors() {
        assert!(i64::from_value(&Value::Null).is_err());
        assert!(i64::from_value(&Value::Bool(true)).is_err());
        assert!(i64::from_value(&Value::String("x".to_string())).is_err());
        assert!(i32::from_value(&Value::I64(42)).is_err());
        assert!(u8::from_value(&Value::Null).is_err());
        assert_eq!(i64::from_value(&Value::I64(42)), Ok(42));
        assert_eq!(u32::from_value(&Value::U32(7)), Ok(7));
    }

    #[test]
    fn t26v_from_value_float_errors() {
        assert!(f64::from_value(&Value::Null).is_err());
        assert!(f64::from_value(&Value::Bool(true)).is_err());
        assert!(f32::from_value(&Value::I64(42)).is_err());
        assert_eq!(f64::from_value(&Value::F64(2.5)), Ok(2.5));
        assert_eq!(f32::from_value(&Value::F32(1.5)), Ok(1.5));
    }

    #[test]
    fn t26v_from_value_bool_all() {
        assert_eq!(bool::from_value(&Value::Bool(true)), Ok(true));
        assert_eq!(bool::from_value(&Value::Bool(false)), Ok(false));
        assert_eq!(bool::from_value(&Value::I64(1)), Ok(true));
        assert_eq!(bool::from_value(&Value::I64(0)), Ok(false));
        assert!(bool::from_value(&Value::Null).is_err());
        assert!(bool::from_value(&Value::String("true".to_string())).is_err());
    }

    #[test]
    fn t26v_from_value_string_all() {
        assert_eq!(
            String::from_value(&Value::String("x".to_string())),
            Ok("x".to_string())
        );
        assert_eq!(
            String::from_value(&Value::Decimal("1.23".to_string())),
            Ok("1.23".to_string())
        );
        assert_eq!(
            String::from_value(&Value::Uuid("u".to_string())),
            Ok("u".to_string())
        );
        assert_eq!(
            String::from_value(&Value::Date("d".to_string())),
            Ok("d".to_string())
        );
        assert_eq!(
            String::from_value(&Value::DateTime("dt".to_string())),
            Ok("dt".to_string())
        );
        assert_eq!(
            String::from_value(&Value::Time("t".to_string())),
            Ok("t".to_string())
        );
        assert_eq!(
            String::from_value(&Value::Json("j".to_string())),
            Ok("j".to_string())
        );
        assert!(String::from_value(&Value::Null).is_err());
        assert!(String::from_value(&Value::I64(42)).is_err());
    }

    #[test]
    fn t26v_from_value_option_and_unit() {
        assert_eq!(Option::<i64>::from_value(&Value::Null), Ok(None));
        assert_eq!(Option::<i64>::from_value(&Value::I64(42)), Ok(Some(42)));
        assert!(Option::<i64>::from_value(&Value::Bool(true)).is_err());
        assert_eq!(<()>::from_value(&Value::Null), Ok(()));
        assert_eq!(<()>::from_value(&Value::I64(42)), Ok(()));
    }

    #[test]
    fn t26v_from_query_result_defaults() {
        let row = std::collections::HashMap::new();
        assert!(i64::from_query_result(&row).is_err());
        assert!(i64::from_row(&row).is_err());
        assert!(i64::row_desc().is_empty());
        assert!(i64::column_types().is_empty());
    }

    #[test]
    fn t26v_rows_to() {
        let empty: crate::pool::QueryRows = vec![];
        let result: Vec<i64> = rows_to::<i64>(&empty).unwrap();
        assert!(result.is_empty());
        let row = std::collections::HashMap::from([("id".to_string(), Value::I64(1))]);
        let rows: crate::pool::QueryRows = vec![row];
        assert!(rows_to::<i64>(&rows).is_err());
    }

    #[test]
    fn t26v_col_type_parse_sqlite() {
        assert_eq!(ColType::parse_sqlite(""), ColType::Unknown);
        assert_eq!(ColType::parse_sqlite("INTEGER"), ColType::I64);
        assert_eq!(ColType::parse_sqlite("INT"), ColType::I64);
        assert_eq!(ColType::parse_sqlite("BIGINT"), ColType::I64);
        assert_eq!(ColType::parse_sqlite("TINYINT"), ColType::I64);
        assert_eq!(ColType::parse_sqlite("BOOLEAN"), ColType::Bool);
        assert_eq!(ColType::parse_sqlite("REAL"), ColType::F64);
        assert_eq!(ColType::parse_sqlite("DOUBLE"), ColType::F64);
        assert_eq!(ColType::parse_sqlite("DECIMAL"), ColType::Decimal);
        assert_eq!(ColType::parse_sqlite("TEXT"), ColType::String);
        assert_eq!(ColType::parse_sqlite("BLOB"), ColType::Bytes);
        assert_eq!(ColType::parse_sqlite("DATE"), ColType::Date);
        assert_eq!(ColType::parse_sqlite("DATETIME"), ColType::DateTime);
        assert_eq!(ColType::parse_sqlite("TIME"), ColType::Time);
        assert_eq!(ColType::parse_sqlite("JSON"), ColType::Json);
        assert_eq!(ColType::parse_sqlite("UNKNOWN"), ColType::Unknown);
    }

    #[test]
    fn t26v_col_type_parse_mysql() {
        assert_eq!(ColType::parse_mysql("TINYINT"), ColType::I8);
        assert_eq!(ColType::parse_mysql("SMALLINT"), ColType::I16);
        assert_eq!(ColType::parse_mysql("INT"), ColType::I32);
        assert_eq!(ColType::parse_mysql("BIGINT"), ColType::I64);
        assert_eq!(ColType::parse_mysql("YEAR"), ColType::I16);
        assert_eq!(ColType::parse_mysql("FLOAT"), ColType::F32);
        assert_eq!(ColType::parse_mysql("DOUBLE"), ColType::F64);
        assert_eq!(ColType::parse_mysql("DECIMAL"), ColType::Decimal);
        assert_eq!(ColType::parse_mysql("ENUM"), ColType::String);
        assert_eq!(ColType::parse_mysql("LONGBLOB"), ColType::Bytes);
        assert_eq!(ColType::parse_mysql("DATE"), ColType::Date);
        assert_eq!(ColType::parse_mysql("DATETIME"), ColType::DateTime);
        assert_eq!(ColType::parse_mysql("JSON"), ColType::Json);
        assert_eq!(ColType::parse_mysql("BOOLEAN"), ColType::Bool);
        assert_eq!(ColType::parse_mysql("UUID"), ColType::Uuid);
    }

    #[test]
    fn t26v_col_type_parse_postgres() {
        assert_eq!(ColType::parse_postgres("BOOL"), ColType::Bool);
        assert_eq!(ColType::parse_postgres("INT2"), ColType::I16);
        assert_eq!(ColType::parse_postgres("INT4"), ColType::I32);
        assert_eq!(ColType::parse_postgres("INT8"), ColType::I64);
        assert_eq!(ColType::parse_postgres("OID"), ColType::I32);
        assert_eq!(ColType::parse_postgres("FLOAT4"), ColType::F32);
        assert_eq!(ColType::parse_postgres("FLOAT8"), ColType::F64);
        assert_eq!(ColType::parse_postgres("NUMERIC"), ColType::Decimal);
        assert_eq!(ColType::parse_postgres("MONEY"), ColType::Decimal);
        assert_eq!(ColType::parse_postgres("BPCHAR"), ColType::String);
        assert_eq!(ColType::parse_postgres("CITEXT"), ColType::String);
        assert_eq!(ColType::parse_postgres("BYTEA"), ColType::Bytes);
        assert_eq!(ColType::parse_postgres("TIMETZ"), ColType::Time);
        assert_eq!(ColType::parse_postgres("TIMESTAMPTZ"), ColType::DateTime);
        assert_eq!(ColType::parse_postgres("JSONB"), ColType::Json);
        assert_eq!(ColType::parse_postgres("UUID"), ColType::Uuid);
    }

    #[test]
    fn t26v_const_str_eq_edge() {
        assert!(__sz_orm_const_str_eq("a", "a"));
        assert!(!__sz_orm_const_str_eq("a", "b"));
        assert!(!__sz_orm_const_str_eq("ab", "ba"));
        assert!(!__sz_orm_const_str_eq("abc", "ab"));
    }

    #[test]
    fn t26v_const_types_compatible_categories() {
        assert!(__sz_orm_const_types_compatible("TINYINT", "TINYINT"));
        assert!(__sz_orm_const_types_compatible("SMALLINT", "INT2"));
        assert!(__sz_orm_const_types_compatible(
            "TINYINT UNSIGNED",
            "TINYINT UNSIGNED"
        ));
        assert!(__sz_orm_const_types_compatible("FLOAT", "REAL"));
        assert!(__sz_orm_const_types_compatible("DOUBLE", "FLOAT8"));
        assert!(__sz_orm_const_types_compatible("MONEY", "DECIMAL"));
        assert!(__sz_orm_const_types_compatible("BLOB", "BYTEA"));
        assert!(__sz_orm_const_types_compatible("TIME", "TIMETZ"));
        assert!(__sz_orm_const_types_compatible("UUID", "UUID"));
        assert!(__sz_orm_const_types_compatible("BOOL", "BOOLEAN"));
        assert!(!__sz_orm_const_types_compatible("TINYINT", "SMALLINT"));
        assert!(!__sz_orm_const_types_compatible("FLOAT", "DOUBLE"));
        assert!(!__sz_orm_const_types_compatible("DATE", "TIME"));
        assert!(!__sz_orm_const_types_compatible("UUID", "TEXT"));
    }
}
