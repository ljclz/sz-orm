//! SAP HANA 方言真连集成测试（B5 补 target，2026-11-28）
//!
//! SAP HANA 为 SQL 生成型方言，无 Rust 驱动，真连走容器内 `hdbsql` CLI。
//! HXE 容器必须 `--privileged` 且 `seccomp=unconfined`（move_pages syscall）。
//!
//! 运行方式：
//! ```text
//! docker run -d --name sz-b5-hana --privileged --ulimit nofile=1048576:1048576 \
//!   -p 39017:39017 -p 39041-39045:39041-39045 \
//!   -v hxe:/hana/mounts saplabs/hanaexpress:latest --passwords URL
//! SZ_ORM_SAPHANA_CONTAINER=sz-b5-hana SZ_ORM_SAPHANA_PASSWORD='<pwd>' \
//!   cargo test -p sz-orm-core --test integration_saphana -- --nocapture
//! ```
//!
//! 未设置 `SZ_ORM_SAPHANA_CONTAINER` 时用例直接跳过（不 panic、不假红）。
//! 表名按运行唯一生成，避免重复运行时的残留表冲突。

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

fn container() -> Option<String> {
    std::env::var("SZ_ORM_SAPHANA_CONTAINER")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

fn password() -> String {
    std::env::var("SZ_ORM_SAPHANA_PASSWORD").unwrap_or_else(|_| "HanaExpress1".to_string())
}

fn database() -> String {
    std::env::var("SZ_ORM_SAPHANA_DATABASE").unwrap_or_else(|_| "SYSTEMDB".to_string())
}

static TABLE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let n = TABLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("SH_{}_{}_{}_{n}", prefix, pid % 1000, nanos % 100000)
}

/// 单次 hdbsql 执行；via_wsl 走 WSL daemon（历史批次镜像全在 WSL 侧）。
/// B5 实测根因：wsl.exe 对参数做二次 shell 解析——`bash -c '<script>'` 的单引号
/// 被吃掉，`$(find ...)` 提前在 WSL 侧执行（/hana 不存在 → 空 → exec ""）。
/// 修复：不用 bash -c，改用纯 `bash` + stdin 直喂脚本（wsl.exe 不解析 stdin 流），
/// hdbsql 由 exec 接管后从同管道继续读 SQL。
fn exec_hdbsql(via_wsl: bool, c: &str, script: &str, sql: &str) -> std::process::Output {
    let mut cmd = if via_wsl {
        let mut k = std::process::Command::new("wsl");
        k.args(["docker", "exec", "-i", c, "bash"]);
        k
    } else {
        let mut k = std::process::Command::new("docker");
        k.args(["exec", "-i", c, "bash"]);
        k
    };
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().expect("docker exec 启动失败");
    let input = format!("{script}\n{sql}");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(input.as_bytes())
        .expect("写入 hdbsql 输入失败");
    child.wait_with_output().expect("等待 hdbsql 失败")
}

/// 在容器内执行一段 hdbsql 脚本，返回 stdout；未配置容器时返回 None。
///
/// B5 实测：HXE 镜像内 hdbsql 不在 PATH（位于 /hana/shared/HXE/exe/…版本号…/hdbsql），
/// 直接调 "hdbsql" 会 exec 失败；经 bash -c 动态 find 定位后执行。
/// 容器可能位于 Windows Docker Desktop 或 WSL daemon（历史批次镜像在 WSL），
/// 原生 docker 报 No such container 时自动经 `wsl docker` 重试。
fn run_sql(sql: &str) -> Option<String> {
    let c = container()?;
    // 脚本内不得出现单引号；凭据由 Rust 侧 format! 注入（默认值无引号字符）
    let script = format!(
        "HDBSQL=$(find /hana /usr/sap -name hdbsql 2>/dev/null | head -1); \
         exec \"$HDBSQL\" -i 90 -d {db} -u SYSTEM -p {pw}",
        db = database(),
        pw = password()
    );
    let mut out = exec_hdbsql(false, &c, &script, sql);
    let err_text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() && err_text.contains("No such container") {
        // 容器在 WSL daemon（历史批次镜像全在 WSL 侧）
        out = exec_hdbsql(true, &c, &script, sql);
    }
    assert!(
        out.status.success(),
        "hdbsql 执行失败: {}{}",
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
            sql_type: "NVARCHAR(64)".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ]
}

/// SH1：双引号标识符在真库可建表/写读（含混合大小写表名）。
#[test]
fn sh1_quote_roundtrip() {
    let dialect = get_dialect(DbType::SapHana).expect("SapHana dialect");
    let table = unique_table("MIXED_Case");
    let sql = dialect.build_create_table(&table, &columns());
    assert!(
        sql.to_uppercase().contains("CREATE COLUMN TABLE"),
        "HANA 建表应为 CREATE COLUMN TABLE: {sql}"
    );
    assert!(
        sql.contains(&format!("\"{table}\"")),
        "建表必须 quote 表名: {sql}"
    );

    let Some(out) = run_sql(&format!(
        "CREATE COLUMN TABLE \"{table}\" (\"id\" BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, \"name\" NVARCHAR(64));\n\
         INSERT INTO \"{table}\" (\"name\") VALUES ('Alice');\n\
         SELECT \"name\" FROM \"{table}\";\n"
    )) else {
        eprintln!("跳过：未配置 SZ_ORM_SAPHANA_CONTAINER");
        return;
    };
    assert!(out.contains("Alice"), "真库应回读 Alice，实际输出: {out}");
}

/// SH2：IDENTITY 列自增在真库生效。
#[test]
fn sh2_identity_column() {
    let dialect = get_dialect(DbType::SapHana).expect("SapHana dialect");
    assert_eq!(
        dialect.auto_increment_keyword(),
        "GENERATED BY DEFAULT AS IDENTITY"
    );
    let table = unique_table("ID");

    let Some(out) = run_sql(&format!(
        "CREATE COLUMN TABLE {table} (id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, name NVARCHAR(16));\n\
         INSERT INTO {table} (name) VALUES ('a');\n\
         INSERT INTO {table} (name) VALUES ('b');\n\
         SELECT COUNT(*), MAX(id) FROM {table};\n"
    )) else {
        eprintln!("跳过：未配置 SZ_ORM_SAPHANA_CONTAINER");
        return;
    };
    assert!(out.contains('2'), "应有 2 行且 id 到 2，实际: {out}");
}

/// SH3：|| 拼接语义在真库与方言生成面一致。
#[test]
fn sh3_concat_semantics() {
    let dialect = get_dialect(DbType::SapHana).expect("SapHana dialect");
    assert_eq!(dialect.concat(&["a", "b"]), "a || b");

    let Some(out) = run_sql("SELECT 'a' || 'b' FROM DUMMY;\n") else {
        eprintln!("跳过：未配置 SZ_ORM_SAPHANA_CONTAINER");
        return;
    };
    assert!(out.contains("ab"), "|| 应拼接为 ab，实际: {out}");
}

/// SH4：LIMIT/OFFSET 分页生成面在真库可执行且边界正确。
#[test]
fn sh4_limit_offset_pagination() {
    let dialect = get_dialect(DbType::SapHana).expect("SapHana dialect");
    let probe = dialect.build_pagination("SELECT name FROM sh_page ORDER BY name", 2, 1);
    assert!(
        probe.ends_with("LIMIT 1 OFFSET 1"),
        "HANA 分页应为 LIMIT 1 OFFSET 1: {probe}"
    );
    let table = unique_table("PAGE");
    let query = dialect.build_pagination(&format!("SELECT name FROM {table} ORDER BY name"), 2, 1);

    let Some(out) = run_sql(&format!(
        "CREATE COLUMN TABLE {table} (name NVARCHAR(16));\n\
         INSERT INTO {table} VALUES ('a');\n\
         INSERT INTO {table} VALUES ('b');\n\
         INSERT INTO {table} VALUES ('c');\n\
         {query};\n"
    )) else {
        eprintln!("跳过：未配置 SZ_ORM_SAPHANA_CONTAINER");
        return;
    };
    assert!(out.contains('b'), "第 2 页应返回 b，实际: {out}");
}
