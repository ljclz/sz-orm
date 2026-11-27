//! G20 变异盲区补测（P3 批）：sqlx/any.rs MySQL/PG row decode 臂真库边界往返
//!
//! 此前 cargo-mutants 全量扫描（sz-orm-sqlx 887 变异体，杀率 43.9%）中，
//! any.rs 的 MySQL/PG 解码分支仅靠 SQLite 内存库无法触达。本套件对两库
//! decode 臂做精确值往返（0 值/负值/NULL/空串/单元素/i64::MIN/MAX/u64::MAX/
//! NUMERIC 38 位），覆盖 `query`（ColType 预解析路径）、`query_with_params`
//! （MySQL 字符串 match 路径，含 i8→u8 回退臂）、`query_values`（位置式路径）。
//!
//! 运行：CARGO_TARGET_DIR=D:/cargo-target-p3 \
//!       cargo test -p sz-orm-sqlx --test integration_any_decode -- --ignored
//!
//! 门控：#[ignore] + env 双保险——`SZ_ORM_MYSQL_URL` 未配置时 MySQL 测试
//! 自动跳过；PG 沿用 any_pg_test.rs 的 env-or-default 模式
//! （postgres://postgres:test123@127.0.0.1:5432/sz_orm_test 已在既有测试公开）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use sz_orm_core::{Connection, Value};
use sz_orm_sqlx::AnyPool;

static TABLE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 全局唯一表名（测试线程并行 + 重复运行不冲突）
fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = TABLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{}_{}_{}", pid, nanos % 1_000_000, counter)
}

/// MySQL DSN：env 未配置返回 None（测试自动跳过）——密码不入库
fn mysql_url() -> Option<String> {
    std::env::var("SZ_ORM_MYSQL_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

/// PG DSN：env-or-default（与 any_pg_test.rs 同模式）
fn pg_url() -> String {
    std::env::var("SZ_ORM_PG_URL")
        .unwrap_or_else(|_| "postgres://postgres:test123@127.0.0.1:5432/sz_orm_test".to_string())
}

// ===================== MySQL decode 臂 =====================

/// 有符号整型边界：i8/i16/i32/i64 的 MIN/MAX 与 0 值
#[tokio::test]
#[ignore]
async fn my_decode_signed_int_boundaries() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_signed");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {t} (a TINYINT, b SMALLINT, c INT, d BIGINT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {t} VALUES (-128, -32768, -2147483648, -9223372036854775808), \
         (0, 0, 0, 0), \
         (127, 32767, 2147483647, 9223372036854775807)"
    ))
    .await
    .unwrap();
    let rows: Vec<HashMap<String, Value>> = conn
        .query(&format!("SELECT a, b, c, d FROM {t} ORDER BY d"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    // i64::MIN / 0 / i64::MAX 逐列精确值
    assert_eq!(rows[0].get("a"), Some(&Value::I8(-128)));
    assert_eq!(rows[0].get("b"), Some(&Value::I16(-32768)));
    assert_eq!(rows[0].get("c"), Some(&Value::I32(-2147483648)));
    assert_eq!(rows[0].get("d"), Some(&Value::I64(i64::MIN)));
    assert_eq!(rows[1].get("a"), Some(&Value::I8(0)));
    assert_eq!(rows[1].get("b"), Some(&Value::I16(0)));
    assert_eq!(rows[1].get("c"), Some(&Value::I32(0)));
    assert_eq!(rows[1].get("d"), Some(&Value::I64(0)));
    assert_eq!(rows[2].get("a"), Some(&Value::I8(127)));
    assert_eq!(rows[2].get("b"), Some(&Value::I16(32767)));
    assert_eq!(rows[2].get("c"), Some(&Value::I32(2147483647)));
    assert_eq!(rows[2].get("d"), Some(&Value::I64(i64::MAX)));
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

/// 无符号整型边界：U8/U16/U32/U64 的 0 值与 MAX（u64::MAX = 18446744073709551615）
///
/// 双路径覆盖：`query`（ColType 预解析 U8..=U64 臂）与 `query_with_params`
/// （字符串 match 路径，TINYINT UNSIGNED 命中 `"TINYINT" | "TINYINT UNSIGNED"`
/// 联合臂的 i8 失败 → u8 回退分支）。
#[tokio::test]
#[ignore]
async fn my_decode_unsigned_int_boundaries() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_unsigned");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {t} (a TINYINT UNSIGNED, b SMALLINT UNSIGNED, \
         c INT UNSIGNED, d BIGINT UNSIGNED)"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {t} VALUES (0, 0, 0, 0), \
         (255, 65535, 4294967295, 18446744073709551615)"
    ))
    .await
    .unwrap();
    // 路径 1：query → ColType 预解析（U8/U16/U32/U64 臂）
    let rows = conn
        .query(&format!("SELECT a, b, c, d FROM {t} ORDER BY d"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get("a"), Some(&Value::U8(0)));
    assert_eq!(rows[0].get("b"), Some(&Value::U16(0)));
    assert_eq!(rows[0].get("c"), Some(&Value::U32(0)));
    assert_eq!(rows[0].get("d"), Some(&Value::U64(0)));
    assert_eq!(rows[1].get("a"), Some(&Value::U8(255)));
    assert_eq!(rows[1].get("b"), Some(&Value::U16(65535)));
    assert_eq!(rows[1].get("c"), Some(&Value::U32(4294967295)));
    assert_eq!(rows[1].get("d"), Some(&Value::U64(18446744073709551615)));
    // 路径 2：query_with_params → 字符串 match 路径（i8 Err → u8 回退臂）
    // 参数非空以避免回落到 query 路径；LIMIT 子句不引入参数，故补恒真谓词 1=?
    let rows2 = conn
        .query_with_params(
            &format!("SELECT a, b, c, d FROM {t} WHERE 1 = ? ORDER BY d"),
            &[Value::I32(1)],
        )
        .await
        .unwrap();
    assert_eq!(rows2.len(), 2);
    assert_eq!(
        rows2[1].get("a"),
        Some(&Value::U8(255)),
        "字符串 match 路径 i8 解码失败必须回退 u8"
    );
    assert_eq!(
        rows2[1].get("d"),
        Some(&Value::U64(18446744073709551615)),
        "字符串 match 路径 i64 解码失败必须回退 u64（u64::MAX 不截断为负数）"
    );
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

/// 浮点：F32/F64 精确值（负值/0 值/负零语义由 f64 比较保证）
#[tokio::test]
#[ignore]
async fn my_decode_float_double() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_float");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {t} (f FLOAT, d DOUBLE)"))
        .await
        .unwrap();
    conn.execute(&format!("INSERT INTO {t} VALUES (0.5, -2.5), (-0.5, 0.0)"))
        .await
        .unwrap();
    let rows = conn
        .query(&format!("SELECT f, d FROM {t} ORDER BY d"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    // ORDER BY d: 第一行 d=-2.5（f=0.5），第二行 d=0.0（f=-0.5）
    assert_eq!(rows[0].get("f"), Some(&Value::F32(0.5)));
    assert_eq!(rows[0].get("d"), Some(&Value::F64(-2.5)));
    assert_eq!(rows[1].get("f"), Some(&Value::F32(-0.5)));
    assert_eq!(rows[1].get("d"), Some(&Value::F64(0.0)));
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

/// DECIMAL 38 位：BigDecimal 通道无截断（负值/0/38 位有效数字）
#[tokio::test]
#[ignore]
async fn my_decode_decimal_38_digit() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_decimal");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {t} (v DECIMAL(38,6))"))
        .await
        .unwrap();
    conn.execute(&format!(
        "INSERT INTO {t} VALUES (123456789012345678901234567890.123456), \
         (-123456789012345678901234567890.123456), (0.000000)"
    ))
    .await
    .unwrap();
    let rows = conn
        .query(&format!("SELECT v FROM {t} ORDER BY v"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0].get("v"),
        Some(&Value::Decimal(
            "-123456789012345678901234567890.123456".to_string()
        )),
        "负 38 位 DECIMAL 逐字符保真"
    );
    // 登记事实：bigdecimal::BigDecimal::to_string 对全零值归一化掉 scale
    // （MySQL 返回 0.000000，解码后为 "0"）——数值精确相等，仅文本形态差异
    assert_eq!(rows[1].get("v"), Some(&Value::Decimal("0".to_string())));
    assert_eq!(
        rows[2].get("v"),
        Some(&Value::Decimal(
            "123456789012345678901234567890.123456".to_string()
        ))
    );
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

/// 字符串/二进制：NULL 与空串严格区分（VARCHAR 空串 → String("")，
/// VARBINARY 空值 → Bytes(vec![])，NULL → Value::Null）
#[tokio::test]
#[ignore]
async fn my_decode_empty_vs_null_string_bytes() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_emptynull");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {t} (id INT, s VARCHAR(64), b VARBINARY(64))"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {t} VALUES (1, '', ''), (2, 'hello', 0xDEADBEEF), (3, NULL, NULL)"
    ))
    .await
    .unwrap();
    let rows = conn
        .query(&format!("SELECT id, s, b FROM {t} ORDER BY id"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].get("s"), Some(&Value::String(String::new())));
    assert_eq!(rows[0].get("b"), Some(&Value::Bytes(Vec::new())));
    assert_eq!(rows[1].get("s"), Some(&Value::String("hello".to_string())));
    assert_eq!(
        rows[1].get("b"),
        Some(&Value::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]))
    );
    assert_eq!(rows[2].get("s"), Some(&Value::Null));
    assert_eq!(rows[2].get("b"), Some(&Value::Null));
    // 位置式路径（query_values）同断言
    let (names, matrix) = conn
        .query_values(&format!("SELECT id, s, b FROM {t} ORDER BY id"))
        .await
        .unwrap();
    assert_eq!(names, vec!["id", "s", "b"]);
    assert_eq!(matrix[0][1], Value::String(String::new()));
    assert_eq!(matrix[0][2], Value::Bytes(Vec::new()));
    assert_eq!(matrix[2][1], Value::Null);
    assert_eq!(matrix[2][2], Value::Null);
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

/// 时间类型：DATE/DATETIME/TIME 按 chrono 解码（二进制协议下按 String
/// 解码必然失败 → 静默 NULL 的缺陷形态在此探针化）
#[tokio::test]
#[ignore]
async fn my_decode_date_datetime_time() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_time");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {t} (d DATE, dt DATETIME, tm TIME)"))
        .await
        .unwrap();
    conn.execute(&format!(
        "INSERT INTO {t} VALUES ('2026-01-02', '2026-01-02 03:04:05', '23:59:59')"
    ))
    .await
    .unwrap();
    let rows = conn
        .query(&format!("SELECT d, dt, tm FROM {t}"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("d"),
        Some(&Value::Date("2026-01-02".to_string()))
    );
    assert_eq!(
        rows[0].get("dt"),
        Some(&Value::DateTime("2026-01-02 03:04:05".to_string()))
    );
    assert_eq!(
        rows[0].get("tm"),
        Some(&Value::Time("23:59:59".to_string()))
    );
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

/// MySQL JSON 列解码：serde_json::Value 通道（修复批四转正）。
///
/// 缺陷史：parse_mysql 将 "JSON" 归为 ColType::Json，`row_to_value_with_coltype_mysql`
/// 的 Json 臂曾按 `Option<String>` try_get——sqlx MySQL 驱动对 MYSQL_TYPE_JSON
/// 列拒绝 String 解码（str compatible 列表不含 Json，sqlx-mysql 0.8.6 types/str.rs）
/// → Err → 静默 Value::Null。修复批改为 `Option<serde_json::Value>` 通道
/// （sqlx-mysql `Json<T>` compatible 含 ColumnType::Json，types/json.rs:17-20），
/// 序列化为 sz-orm `Value::Json` 字符串形态。双路径（query ColType 臂 +
/// query_with_params 字符串 match 臂）均须精确 JSON 内容往返。
#[tokio::test]
#[ignore]
async fn my_decode_json_registered_boundary() {
    let Some(url) = mysql_url() else { return };
    let pool = AnyPool::connect(&url).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("g20_my_json");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {t} (j JSON)"))
        .await
        .unwrap();
    conn.execute(&format!(
        "INSERT INTO {t} VALUES ('{{\"k\": 1, \"s\": \"v\"}}')"
    ))
    .await
    .unwrap();
    // 路径 1：query（ColType::Json 臂）——精确 JSON 内容往返
    let rows = conn.query(&format!("SELECT j FROM {t}")).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("j"),
        Some(&Value::Json("{\"k\":1,\"s\":\"v\"}".to_string())),
        "JSON 列经 serde_json::Value 通道解码并紧凑序列化"
    );
    // 路径 2：query_with_params（字符串 match 臂）同形态
    let rows2 = conn
        .query_with_params(&format!("SELECT j FROM {t} WHERE 1 = ?"), &[Value::I32(1)])
        .await
        .unwrap();
    assert_eq!(
        rows2[0].get("j"),
        Some(&Value::Json("{\"k\":1,\"s\":\"v\"}".to_string())),
        "字符串 match 路径 JSON 同样精确往返"
    );
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
}

// ===================== PostgreSQL decode 臂 =====================

/// 整型边界：INT2/INT4/INT8 的 MIN/MAX 与 0 值
#[tokio::test]
#[ignore]
async fn pg_decode_int_boundaries() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let rows = conn
        .query(
            // 注意：UNION 会把各臂折叠为公共类型（INT2/INT4 → INT4），
            // 必须用 VALUES 逐行 cast 保持各列原生类型
            "SELECT * FROM (VALUES \
             ((-32768)::INT2, (-2147483648)::INT4, (-9223372036854775808)::INT8), \
             (0::INT2, 0::INT4, 0::INT8), \
             (32767::INT2, 2147483647::INT4, 9223372036854775807::INT8)) t(a, b, c) \
             ORDER BY c",
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].get("a"), Some(&Value::I16(-32768)));
    assert_eq!(rows[0].get("b"), Some(&Value::I32(-2147483648)));
    assert_eq!(rows[0].get("c"), Some(&Value::I64(i64::MIN)));
    assert_eq!(rows[1].get("a"), Some(&Value::I16(0)));
    assert_eq!(rows[1].get("b"), Some(&Value::I32(0)));
    assert_eq!(rows[1].get("c"), Some(&Value::I64(0)));
    assert_eq!(rows[2].get("a"), Some(&Value::I16(32767)));
    assert_eq!(rows[2].get("b"), Some(&Value::I32(2147483647)));
    assert_eq!(rows[2].get("c"), Some(&Value::I64(i64::MAX)));
}

/// NUMERIC(38,6)：BigDecimal 通道逐位保真（负值/0/38 位有效数字）
#[tokio::test]
#[ignore]
async fn pg_decode_numeric_38_digit() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let rows = conn
        .query(
            "SELECT v FROM (VALUES \
             (123456789012345678901234567890.123456::NUMERIC(38,6)), \
             (-123456789012345678901234567890.123456::NUMERIC(38,6)), \
             (0.000000::NUMERIC(38,6))) t(v) ORDER BY v",
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0].get("v"),
        Some(&Value::Decimal(
            "-123456789012345678901234567890.123456".to_string()
        ))
    );
    // 同 MySQL 臂：bigdecimal 全零值归一化掉 scale
    assert_eq!(rows[1].get("v"), Some(&Value::Decimal("0".to_string())));
    assert_eq!(
        rows[2].get("v"),
        Some(&Value::Decimal(
            "123456789012345678901234567890.123456".to_string()
        ))
    );
}

/// FLOAT8/BOOL：精确 f64 与 true/false 双值
#[tokio::test]
#[ignore]
async fn pg_decode_float8_and_bool() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let rows = conn
        .query("SELECT 1234.5678901234::FLOAT8 AS f, TRUE AS t, FALSE AS e")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    // 13 位有效数字非近似常量值，FLOAT8 全精度往返
    assert_eq!(rows[0].get("f"), Some(&Value::F64(1234.5678901234)));
    assert_eq!(rows[0].get("t"), Some(&Value::Bool(true)));
    assert_eq!(rows[0].get("e"), Some(&Value::Bool(false)));
    // 负值/0 值
    let rows = conn
        .query("SELECT (-1.5)::FLOAT8 AS f, 0.0::FLOAT8 AS z")
        .await
        .unwrap();
    assert_eq!(rows[0].get("f"), Some(&Value::F64(-1.5)));
    assert_eq!(rows[0].get("z"), Some(&Value::F64(0.0)));
}

/// TEXT/BYTEA：NULL 与空值严格区分（TEXT 空串 → String("")，
/// BYTEA 空值 → Bytes(vec![])，NULL → Value::Null）
#[tokio::test]
#[ignore]
async fn pg_decode_empty_vs_null_text_bytea() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let rows = conn
        .query(
            "SELECT t, b FROM (VALUES \
             (''::TEXT, ''::BYTEA), \
             ('hello'::TEXT, '\\x00ff10'::BYTEA), \
             (NULL::TEXT, NULL::BYTEA)) v(t, b) ORDER BY t NULLS LAST",
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].get("t"), Some(&Value::String(String::new())));
    assert_eq!(rows[0].get("b"), Some(&Value::Bytes(Vec::new())));
    assert_eq!(rows[1].get("t"), Some(&Value::String("hello".to_string())));
    assert_eq!(
        rows[1].get("b"),
        Some(&Value::Bytes(vec![0x00, 0xff, 0x10]))
    );
    assert_eq!(rows[2].get("t"), Some(&Value::Null));
    assert_eq!(rows[2].get("b"), Some(&Value::Null));
}

/// TIMESTAMPTZ/UUID/JSONB：TIMESTAMPTZ 归一化 UTC 微秒格式、
/// UUID 字符串往返、JSONB serde_json 紧凑序列化
#[tokio::test]
#[ignore]
async fn pg_decode_timestamptz_uuid_jsonb() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let rows = conn
        .query(
            "SELECT '2026-01-02 03:04:05+00'::TIMESTAMPTZ AS ts, \
             'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'::UUID AS u, \
             '{\"k\": 1}'::JSONB AS j",
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("ts"),
        Some(&Value::DateTime("2026-01-02T03:04:05.000000Z".to_string())),
        "TIMESTAMPTZ 必须归一化为 UTC 微秒格式"
    );
    assert_eq!(
        rows[0].get("u"),
        Some(&Value::String(
            "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11".to_string()
        ))
    );
    assert_eq!(
        rows[0].get("j"),
        Some(&Value::Json("{\"k\":1}".to_string())),
        "JSONB 经 serde_json 紧凑序列化"
    );
}

/// NULL 边界：NULL::INT8 / NULL::TEXT / NULL::BOOL 全 Null（位置式路径
/// query_values_with_params 走 row_to_value_pg 逐列 Result 臂）
#[tokio::test]
#[ignore]
async fn pg_decode_null_boundary_query_values_params() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let (names, matrix) = conn
        .query_values_with_params(
            "SELECT $1::INT8 AS a, $2::TEXT AS b, NULL::BOOL AS c",
            &[Value::Null, Value::Null],
        )
        .await
        .unwrap();
    assert_eq!(names, vec!["a", "b", "c"]);
    assert_eq!(matrix.len(), 1);
    assert_eq!(matrix[0][0], Value::Null);
    assert_eq!(matrix[0][1], Value::Null);
    assert_eq!(matrix[0][2], Value::Null);
}

/// TEXT[] 数组解码：Value::Array 臂（修复批四转正）。
///
/// 缺陷史：parse_postgres 曾将 `TEXT[]`（OID 1009）归 Unknown，回退链
/// i64→f64→bool→String 全部失败后静默 Null，`Value::Array` 无公共 decode
/// 通道可达。修复批新增 `ColType::Array` 变体 + `Vec<String>` 解码臂
/// （sqlx-postgres `PgHasArrayType for str` 的 array_compatible 接受
/// TEXT/VARCHAR/BPCHAR/NAME 元素类型，types/str.rs:36-44 + types/mod.rs:306）。
#[tokio::test]
#[ignore]
async fn pg_decode_text_array_registered_boundary() {
    let pool = AnyPool::connect(&pg_url()).await.unwrap();
    let mut conn = pool.create().await.unwrap();
    let rows = conn
        .query("SELECT ARRAY['a','b']::TEXT[] AS multi, ARRAY['x']::TEXT[] AS single")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("multi"),
        Some(&Value::Array(vec![
            Value::String("a".to_string()),
            Value::String("b".to_string())
        ])),
        "TEXT[] 多元素经 Vec<String> 通道解码为 Value::Array"
    );
    assert_eq!(
        rows[0].get("single"),
        Some(&Value::Array(vec![Value::String("x".to_string())])),
        "TEXT[] 单元素同上"
    );
}
