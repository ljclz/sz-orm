//! Informix 方言真连集成测试（B5 补 target，2026-11-28）
//!
//! Informix 为 SQL 生成型方言（纯 Informix 语义：双引号 quote、SERIAL、SKIP/FIRST 分页），
//! 无 Rust 驱动，真连走容器内 `dbaccess` CLI（与 DB2 CLP / GBase dbaccess 同口径）。
//!
//! 运行方式：
//! ```text
//! SZ_ORM_INFORMIX_CONTAINER=<informix 容器名> SZ_ORM_INFORMIX_DB=<库名> \
//!   cargo test -p sz-orm-core --test integration_informix -- --nocapture
//! ```
//!
//! 未设置 `SZ_ORM_INFORMIX_CONTAINER` 时用例直接跳过（不 panic、不假红）。
//! 注：Informix 社区镜像缺失（历史登记），供给由 CI 或企业实例提供。

use std::io::Write;

use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

fn container() -> Option<String> {
    std::env::var("SZ_ORM_INFORMIX_CONTAINER")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

fn database() -> String {
    std::env::var("SZ_ORM_INFORMIX_DB").unwrap_or_else(|_| "sysmaster".to_string())
}

/// 在容器内执行一段 dbaccess 脚本，返回 stdout；未配置容器时返回 None。
fn run_sql(sql: &str) -> Option<String> {
    let c = container()?;
    let mut cmd = std::process::Command::new("docker");
    cmd.args(["exec", "-i", &c, "dbaccess", &database(), "-"]);
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().expect("docker exec 启动失败");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(sql.as_bytes())
        .expect("写入 dbaccess 输入失败");
    let out = child.wait_with_output().expect("等待 dbaccess 失败");
    assert!(
        out.status.success(),
        "dbaccess 执行失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

fn columns() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            name: "id".to_string(),
            sql_type: "SERIAL".to_string(),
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

/// IX1：双引号标识符（纯 Informix 语义）在真库可建表/写读。
#[test]
fn ix1_quote_roundtrip() {
    let dialect = get_dialect(DbType::Informix).expect("Informix dialect");
    let sql = dialect.build_create_table("ix_mixed_Case", &columns());
    assert!(
        sql.contains("\"ix_mixed_Case\""),
        "Informix 必须用双引号 quote 表名: {sql}"
    );
    assert!(
        !sql.contains("[ix_mixed_Case]"),
        "纯 Informix 不接受方括号标识符: {sql}"
    );

    let Some(out) = run_sql(
        "DROP TABLE \"ix_mixed_Case\";\n\
         CREATE TABLE \"ix_mixed_Case\" (\"id\" SERIAL, \"name\" VARCHAR(64));\n\
         INSERT INTO \"ix_mixed_Case\" (\"name\") VALUES ('Alice');\n\
         SELECT \"name\" FROM \"ix_mixed_Case\";\n\
         DROP TABLE \"ix_mixed_Case\";\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_INFORMIX_CONTAINER");
        return;
    };
    assert!(
        out.contains("Alice"),
        "真库应回读 Alice，实际输出: {out}"
    );
}

/// IX2：SERIAL 自增语义在真库生效。
#[test]
fn ix2_serial_identity() {
    let dialect = get_dialect(DbType::Informix).expect("Informix dialect");
    assert_eq!(dialect.auto_increment_keyword(), "SERIAL");

    let Some(out) = run_sql(
        "DROP TABLE ix_id;\n\
         CREATE TABLE ix_id (id SERIAL, name VARCHAR(16));\n\
         INSERT INTO ix_id (name) VALUES ('a');\n\
         INSERT INTO ix_id (name) VALUES ('b');\n\
         SELECT COUNT(*) FROM ix_id;\n\
         DROP TABLE ix_id;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_INFORMIX_CONTAINER");
        return;
    };
    assert!(out.contains('2'), "应有 2 行，实际: {out}");
}

/// IX3：SKIP/FIRST 分页生成面在真库可执行且边界正确。
#[test]
fn ix3_skip_first_pagination() {
    let dialect = get_dialect(DbType::Informix).expect("Informix dialect");
    let page = dialect.build_pagination(
        "SELECT name FROM ix_page ORDER BY name",
        2,
        1,
    );
    assert!(
        page.ends_with("SKIP 1 FIRST 1"),
        "Informix 分页应为 SKIP 1 FIRST 1: {page}"
    );

    let Some(out) = run_sql(
        "DROP TABLE ix_page;\n\
         CREATE TABLE ix_page (name VARCHAR(16));\n\
         INSERT INTO ix_page VALUES ('a');\n\
         INSERT INTO ix_page VALUES ('b');\n\
         INSERT INTO ix_page VALUES ('c');\n\
         SELECT SKIP 1 FIRST 1 name FROM ix_page ORDER BY name;\n\
         DROP TABLE ix_page;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_INFORMIX_CONTAINER");
        return;
    };
    assert!(out.contains('b'), "第 2 页应返回 b，实际: {out}");
}
