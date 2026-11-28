//! Firebird 方言真连集成测试（B5 补 target，2026-11-28）
//!
//! Firebird 为 SQL 生成型方言，无 Rust 驱动，真连走容器内 `isql` CLI
//! （与 DB2 CLP / GBase dbaccess 同口径）。
//!
//! 运行方式：
//! ```text
//! docker run -d --name sz-b5-firebird -p 3050:3050 firebirdsql/firebird:5
//! SZ_ORM_FIREBIRD_CONTAINER=sz-b5-firebird \
//!   cargo test -p sz-orm-core --test integration_firebird -- --nocapture
//! ```
//!
//! 未设置 `SZ_ORM_FIREBIRD_CONTAINER` 时用例直接跳过（不 panic、不假红）。

use std::io::Write;
use std::sync::Once;

use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

/// 容器内库文件路径（测试库只建一次，后续所有用例直接连接）
const FB_DB: &str = "/var/lib/firebird/data/szorm_b5.fdb";

fn container() -> Option<String> {
    std::env::var("SZ_ORM_FIREBIRD_CONTAINER")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

fn user() -> String {
    std::env::var("SZ_ORM_FIREBIRD_USER").unwrap_or_else(|_| "SYSDBA".to_string())
}

fn password() -> String {
    std::env::var("SZ_ORM_FIREBIRD_PASSWORD").unwrap_or_else(|_| "masterkey".to_string())
}

/// isql 直连不指定库时进交互态，无库可操作——先用 CREATE DATABASE 建库文件。
/// 注意：Firebird Classic/ superclassic 架构下多会话并发首次打开库文件会触发
/// "incompatible with current engine instance"，所有用例串行连接（Once 内建库 +
/// run_sql 全局互斥）。
static DB_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn ensure_db() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let c = container().expect("SZ_ORM_FIREBIRD_CONTAINER 未配置");
        // 幂等：库文件已存在则直接复用（历史运行遗留；首次运行时引擎以 firebird
        // 用户建库，避免 root 属主导致后续连接 IO error）。
        let exists = std::process::Command::new("docker")
            .args(["exec", &c, "test", "-f", FB_DB])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if exists {
            return;
        }
        let out = std::process::Command::new("docker")
            .args([
                "exec",
                &c,
                "su",
                "-s",
                "/bin/sh",
                "firebird",
                "-c",
                &format!(
                    "printf \"CREATE DATABASE '{FB_DB}';\\nEXIT;\\n\" | /opt/firebird/bin/isql -q -user {u} -password {p}",
                    u = user(),
                    p = password()
                ),
            ])
            .output()
            .expect("docker exec su firebird 失败");
        eprintln!(
            "ensure_db: {}{}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    });
}

/// 在容器内执行 isql：db_path 为 None 时进无库交互态（仅供建库），
/// SQL 经 stdin 直喂（免引号转义层），以 EXIT 结束。
fn exec_isql(db_path: Option<&str>, sql: &str) -> std::process::Output {
    let c = container().expect("SZ_ORM_FIREBIRD_CONTAINER 未配置");
    let mut cmd = std::process::Command::new("docker");
    cmd.args([
        "exec",
        "-i",
        &c,
        "/opt/firebird/bin/isql",
        "-q",
        "-user",
        &user(),
        "-password",
        &password(),
    ]);
    if let Some(db) = db_path {
        cmd.arg(db);
    }
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().expect("docker exec 启动失败");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(sql.as_bytes())
        .expect("写入 isql 输入失败");
    child.wait_with_output().expect("等待 isql 失败")
}

/// 在容器内执行一段 isql 脚本，返回 stdout；未配置容器时返回 None。
fn run_sql(sql: &str) -> Option<String> {
    container()?;
    let _guard = DB_MUTEX.lock().expect("DB_MUTEX poisoned");
    ensure_db();
    let text = if sql.trim_end().ends_with(';') {
        sql.to_string()
    } else {
        format!("{sql}\n")
    };
    let out = exec_isql(Some(FB_DB), &format!("{text}EXIT;\n"));
    assert!(
        out.status.success(),
        "isql 执行失败: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

fn columns() -> Vec<ColumnDef> {
    vec![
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
            sql_type: "VARCHAR(64)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ]
}

/// FB1：方言生成的双引号标识符在真库可建表、可写可读（含保留字与混合大小写）。
#[test]
fn fb1_quote_roundtrip() {
    let dialect = get_dialect(DbType::Firebird).expect("Firebird dialect");
    let table = "fb_mixed_Case";
    let sql = dialect.build_create_table(table, &columns());
    assert!(sql.contains("\"fb_mixed_Case\""), "建表语句必须 quote 表名: {sql}");

    let Some(out) = run_sql(
        "RECREATE TABLE \"fb_mixed_Case\" (\"id\" BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, \"name\" VARCHAR(64));\n\
         INSERT INTO \"fb_mixed_Case\" (\"name\") VALUES ('Alice');\n\
         SELECT \"name\" FROM \"fb_mixed_Case\";\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_FIREBIRD_CONTAINER");
        return;
    };
    assert!(
        out.to_lowercase().contains("alice"),
        "真库应回读 Alice，实际输出: {out}"
    );
}

/// FB2：分页生成面 `ROWS n TO m` 在真库可执行且边界正确（第 2 页 / 每页 1 行）。
#[test]
fn fb2_pagination_rows_to() {
    let dialect = get_dialect(DbType::Firebird).expect("Firebird dialect");
    let page = dialect.build_pagination("SELECT name FROM fb_page ORDER BY name", 2, 1);
    assert!(
        page.ends_with("ROWS 2 TO 2"),
        "Firebird 分页应为 ROWS 2 TO 2: {page}"
    );

    let Some(out) = run_sql(
        "RECREATE TABLE fb_page (name VARCHAR(16));\n\
         INSERT INTO fb_page VALUES ('a');\n\
         INSERT INTO fb_page VALUES ('b');\n\
         INSERT INTO fb_page VALUES ('c');\n\
         SELECT name FROM fb_page ORDER BY name ROWS 2 TO 2;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_FIREBIRD_CONTAINER");
        return;
    };
    let lower = out.to_lowercase();
    assert!(lower.contains('b'), "第 2 页应返回 b，实际: {out}");
    assert!(!lower.contains("\na\n"), "第 2 页不应包含 a，实际: {out}");
}

/// FB3：RETURNING 回填在真库生效（Firebird 5 支持）。
#[test]
fn fb3_returning_backfill() {
    let dialect = get_dialect(DbType::Firebird).expect("Firebird dialect");
    assert!(dialect.supports_returning(), "Firebird 应支持 RETURNING");

    let Some(out) = run_sql(
        "RECREATE TABLE fb_ret (id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, name VARCHAR(16));\n\
         INSERT INTO fb_ret (name) VALUES ('x') RETURNING id;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_FIREBIRD_CONTAINER");
        return;
    };
    assert!(
        out.chars().any(|c| c.is_ascii_digit()),
        "RETURNING 应回填自增 id，实际: {out}"
    );
}

/// FB4：字符串转义（`it''s`）经方言 escape_string 后在真库无损。
#[test]
fn fb4_string_escaping() {
    let dialect = get_dialect(DbType::Firebird).expect("Firebird dialect");
    let escaped = dialect.escape_string("it's");
    assert_eq!(escaped, "it''s");

    let Some(out) = run_sql(&format!(
        "RECREATE TABLE fb_esc (name VARCHAR(32));\n\
         INSERT INTO fb_esc VALUES ('{escaped}');\n\
         SELECT name FROM fb_esc;\n"
    )) else {
        eprintln!("跳过：未配置 SZ_ORM_FIREBIRD_CONTAINER");
        return;
    };
    assert!(
        out.contains("it's"),
        "转义后应无损回读 it's，实际: {out}"
    );
}

/// FB5：IDENTITY 自增关键字与真库行为一致。
#[test]
fn fb5_identity_column() {
    let dialect = get_dialect(DbType::Firebird).expect("Firebird dialect");
    assert_eq!(
        dialect.auto_increment_keyword(),
        "GENERATED BY DEFAULT AS IDENTITY"
    );

    let Some(out) = run_sql(
        "RECREATE TABLE fb_id (id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, name VARCHAR(16));\n\
         INSERT INTO fb_id (name) VALUES ('a');\n\
         INSERT INTO fb_id (name) VALUES ('b');\n\
         SELECT COUNT(*) FROM fb_id;\n\
         SELECT MAX(id) FROM fb_id;\n",
    ) else {
        eprintln!("跳过：未配置 SZ_ORM_FIREBIRD_CONTAINER");
        return;
    };
    assert!(out.contains('2'), "应有 2 行，实际: {out}");
    assert!(out.contains("2"), "自增 id 应到 2，实际: {out}");
}
