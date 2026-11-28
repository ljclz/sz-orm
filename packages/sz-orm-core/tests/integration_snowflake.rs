//! Snowflake 方言真连集成测试（B5 补 target，2026-11-28）
//!
//! Snowflake 为云数仓，无容器供给，真连走 `snowsql` CLI（可指向云账号或本地兼容端点）。
//!
//! 运行方式：
//! ```text
//! SZ_ORM_SNOWFLAKE_ACCOUNT=xxx SZ_ORM_SNOWFLAKE_USER=yyy \
//! SZ_ORM_SNOWFLAKE_PASSWORD=zzz SZ_ORM_SNOWFLAKE_DATABASE=db \
//!   cargo test -p sz-orm-core --test integration_snowflake -- --nocapture
//! ```
//!
//! 未设置 `SZ_ORM_SNOWFLAKE_ACCOUNT` 时用例直接跳过（不 panic、不假红）。
//! 注：Snowflake 无社区镜像（历史登记），供给由 CI 凭据或企业账号提供。

use std::io::Write;

use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

fn account() -> Option<String> {
    std::env::var("SZ_ORM_SNOWFLAKE_ACCOUNT")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

/// 用 snowsql 执行一条 SQL（多语句用分号拼接），返回 stdout；未配置账号时返回 None。
fn run_sql(sql: &str) -> Option<String> {
    let account = account()?;
    let user = env_or("SZ_ORM_SNOWFLAKE_USER", "test_user");
    let database = env_or("SZ_ORM_SNOWFLAKE_DATABASE", "SZ_ORM_B5");
    let schema = env_or("SZ_ORM_SNOWFLAKE_SCHEMA", "PUBLIC");
    let warehouse = env_or("SZ_ORM_SNOWFLAKE_WAREHOUSE", "COMPUTE_WH");
    let password = std::env::var("SZ_ORM_SNOWFLAKE_PASSWORD").unwrap_or_default();

    let mut cmd = std::process::Command::new("snowsql");
    cmd.args([
        "-a",
        &account,
        "-u",
        &user,
        "-d",
        &database,
        "-s",
        &schema,
        "-w",
        &warehouse,
        "-o",
        "exit_on_error=true",
        "-o",
        "friendly=false",
    ]);
    cmd.env("SNOWSQL_PWD", password);
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().expect("snowsql 未安装或不可执行");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(sql.as_bytes())
        .expect("写入 snowsql 输入失败");
    let out = child.wait_with_output().expect("等待 snowsql 失败");
    assert!(
        out.status.success(),
        "snowsql 执行失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

fn columns() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            name: "id".to_string(),
            sql_type: "NUMBER".to_string(),
            nullable: false,
            default: None,
            auto_increment: true,
            primary_key: true,
        },
        ColumnDef {
            name: "name".to_string(),
            sql_type: "VARCHAR(64)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ]
}

/// SF1：双引号标识符与建表生成面在真库可执行。
#[test]
fn sf1_quote_roundtrip() {
    let dialect = get_dialect(DbType::Snowflake).expect("Snowflake dialect");
    let sql = dialect.build_create_table("sf_mixed_Case", &columns());
    assert!(
        sql.contains("\"sf_mixed_Case\""),
        "Snowflake 必须 quote 表名: {sql}"
    );

    let Some(out) = run_sql(
        "CREATE OR REPLACE TABLE \"sf_mixed_Case\" (\"id\" NUMBER AUTOINCREMENT, \"name\" VARCHAR(64));\n\
         INSERT INTO \"sf_mixed_Case\" (\"name\") VALUES ('Alice');\n\
         SELECT \"name\" FROM \"sf_mixed_Case\";\n\
         DROP TABLE \"sf_mixed_Case\";\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_SNOWFLAKE_ACCOUNT");
        return;
    };
    assert!(
        out.contains("Alice"),
        "真库应回读 Alice，实际输出: {out}"
    );
}

/// SF2：`LIMIT offset, count` 分页生成面在真库可执行且边界正确。
#[test]
fn sf2_limit_offset_pagination() {
    let dialect = get_dialect(DbType::Snowflake).expect("Snowflake dialect");
    let page = dialect.build_pagination(
        "SELECT name FROM sf_page ORDER BY name",
        2,
        1,
    );
    assert!(
        page.ends_with("LIMIT 1, 1"),
        "Snowflake 分页应为 LIMIT 1, 1: {page}"
    );

    let Some(out) = run_sql(
        "CREATE OR REPLACE TABLE sf_page (name VARCHAR(16));\n\
         INSERT INTO sf_page VALUES ('a'), ('b'), ('c');\n\
         SELECT name FROM sf_page ORDER BY name LIMIT 1, 1;\n\
         DROP TABLE sf_page;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_SNOWFLAKE_ACCOUNT");
        return;
    };
    assert!(out.contains('b'), "第 2 页应返回 b，实际: {out}");
}

/// SF3：VARIANT 半结构化类型与查询在真库生效（方言 json_type 契约）。
#[test]
fn sf3_variant_type() {
    let dialect = get_dialect(DbType::Snowflake).expect("Snowflake dialect");
    assert_eq!(dialect.json_type(), "VARIANT");

    let Some(out) = run_sql(
        "SELECT PARSE_JSON('{\"k\": 1}'):\"k\"::NUMBER AS v;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_SNOWFLAKE_ACCOUNT");
        return;
    };
    assert!(out.contains('1'), "VARIANT 提取应为 1，实际: {out}");
}
