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
//! 供给事实：`ibmcom/informix-developer-database` 经 daocloud 镜像源可拉取；
//! 容器内 dbaccess 不在默认 PATH，需 `INFORMIXDIR/INFORMIXSERVER/LD_LIBRARY_PATH`，
//! 且 ANSI 双引号标识符必须 `DELIMIDENT=y`（否则双引号被当字符串字面量 → 201）。
//!
//! 表名按运行唯一生成，避免重复运行时的残留表冲突（dbaccess 遇错即整体非零退出）。

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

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

fn informix_dir() -> String {
    std::env::var("SZ_ORM_INFORMIX_DIR").unwrap_or_else(|_| "/opt/ibm/informix".to_string())
}

fn informix_server() -> String {
    std::env::var("SZ_ORM_INFORMIX_SERVER").unwrap_or_else(|_| "informix".to_string())
}

static TABLE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 生成本次运行唯一的表名（Informix 默认小写存储，故用纯小写 + 下划线）。
fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let n = TABLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("ix_{}_{}_{}_{n}", prefix, pid % 1000, nanos % 100000)
}

/// 在容器内执行一段 dbaccess 脚本，返回 stdout；未配置容器时返回 None。
fn run_sql(sql: &str) -> Option<String> {
    let c = container()?;
    let dir = informix_dir();
    let server = informix_server();
    let mut cmd = std::process::Command::new("docker");
    cmd.args([
        "exec",
        "-i",
        "-e",
        &format!("INFORMIXDIR={dir}"),
        "-e",
        &format!("INFORMIXSERVER={server}"),
        "-e",
        &format!("LD_LIBRARY_PATH={dir}/lib:{dir}/lib/esql"),
        "-e",
        &format!("PATH={dir}/bin:/usr/bin:/bin"),
        // 纯 Informix 默认把双引号当字符串字面量，ANSI 标识符必须 DELIMIDENT=y
        "-e",
        "DELIMIDENT=y",
        &c,
        &format!("{dir}/bin/dbaccess"),
        &database(),
        "-",
    ]);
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

/// IX1：双引号标识符（纯 Informix 语义，DELIMIDENT=y）在真库可建表/写读。
#[test]
fn ix1_quote_roundtrip() {
    let dialect = get_dialect(DbType::Informix).expect("Informix dialect");
    let table = unique_table("mixed_case");
    let sql = dialect.build_create_table(&table, &columns());
    assert!(
        sql.contains(&format!("\"{table}\"")),
        "Informix 必须用双引号 quote 表名: {sql}"
    );
    assert!(
        !sql.contains('['),
        "纯 Informix 不接受方括号标识符: {sql}"
    );

    let Some(out) = run_sql(&format!(
        "CREATE TABLE \"{table}\" (\"id\" SERIAL, \"name\" VARCHAR(64));\n\
         INSERT INTO \"{table}\" (\"name\") VALUES ('Alice');\n\
         SELECT \"name\" FROM \"{table}\";\n"
    )) else {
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
    let table = unique_table("serial_id");

    let Some(out) = run_sql(&format!(
        "CREATE TABLE {table} (id SERIAL, name VARCHAR(16));\n\
         INSERT INTO {table} (name) VALUES ('a');\n\
         INSERT INTO {table} (name) VALUES ('b');\n\
         SELECT COUNT(*) FROM {table};\n"
    )) else {
        eprintln!("跳过：未配置 SZ_ORM_INFORMIX_CONTAINER");
        return;
    };
    assert!(out.contains('2'), "应有 2 行，实际: {out}");
}

/// IX3：SKIP/FIRST 分页生成面在真库可执行且边界正确。
#[test]
fn ix3_skip_first_pagination() {
    let dialect = get_dialect(DbType::Informix).expect("Informix dialect");
    let page = dialect.build_pagination("SELECT name FROM ix_page ORDER BY name", 2, 1);
    assert!(
        page.ends_with("SKIP 1 FIRST 1"),
        "Informix 分页应为 SKIP 1 FIRST 1: {page}"
    );
    let table = unique_table("page");
    let query = dialect.build_pagination(
        &format!("SELECT name FROM {table} ORDER BY name"),
        2,
        1,
    );

    let Some(out) = run_sql(&format!(
        "CREATE TABLE {table} (name VARCHAR(16));\n\
         INSERT INTO {table} VALUES ('a');\n\
         INSERT INTO {table} VALUES ('b');\n\
         INSERT INTO {table} VALUES ('c');\n\
         {query};\n"
    )) else {
        eprintln!("跳过：未配置 SZ_ORM_INFORMIX_CONTAINER");
        return;
    };
    assert!(out.contains('b'), "第 2 页应返回 b，实际: {out}");
}
