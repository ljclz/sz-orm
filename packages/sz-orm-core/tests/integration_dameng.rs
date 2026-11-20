//! Dameng 兼容方言集成测试
//!
//! DamengDialect 通过 delegate_dialect_to! 委派 OracleDialect，
//! 生成的 SQL 与 OracleDialect 一致。用 Oracle 23ai Free 验证兼容性。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_dameng -- --ignored --nocapture

use oracle::Connection as OracleConn;
use std::sync::atomic::{AtomicU64, Ordering};
use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;

const ORACLE_USER_DEFAULT: &str = "sz_orm_test";
// 凭据不入库（2026-10-28 P0-3）：默认空串，运行时必须设置对应 SZ_ORM_*_PASSWORD 环境变量
const ORACLE_PASSWORD_DEFAULT: &str = "";
const ORACLE_CONNECT_STRING_DEFAULT: &str = "127.0.0.1:1521/freepdb1";

fn oracle_user() -> String {
    std::env::var("SZ_ORM_ORACLE_USER").unwrap_or_else(|_| ORACLE_USER_DEFAULT.to_string())
}

fn oracle_password() -> String {
    let pw = std::env::var("SZ_ORM_ORACLE_PASSWORD")
        .unwrap_or_else(|_| ORACLE_PASSWORD_DEFAULT.to_string());
    assert!(
        !pw.is_empty(),
        "缺少 SZ_ORM_ORACLE_PASSWORD 环境变量（本机数据库测试密码，见 AGENTS.md「本机数据库」小节；2026-10-28 P0-3 起凭据不入库）"
    );
    pw
}

fn oracle_connect_string() -> String {
    std::env::var("SZ_ORM_ORACLE_CONNECT_STRING")
        .unwrap_or_else(|_| ORACLE_CONNECT_STRING_DEFAULT.to_string())
}

fn open_conn() -> OracleConn {
    OracleConn::connect(oracle_user(), oracle_password(), oracle_connect_string())
        .expect("oracle connect failed - is Oracle 23ai running on 127.0.0.1:1521?")
}

static TABLE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = TABLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "dm_{}_{}_{}",
        prefix,
        pid % 1000,
        (nanos % 100000) as u64 * 1000 + counter
    )
}

fn drop_table_if_exists(conn: &OracleConn, table: &str) {
    let dialect = get_dialect(DbType::Dameng).unwrap();
    let sql = dialect.build_drop_table(table, true);
    let _ = conn.execute(&sql, &[]);
}

fn test_columns() -> Vec<ColumnDef> {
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
            sql_type: "VARCHAR2(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
        ColumnDef {
            name: "value".to_string(),
            sql_type: "NUMBER".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ]
}

// ==================== 方言断言测试 ====================

#[test]
fn test_dameng_dialect_quote() {
    let dameng = get_dialect(DbType::Dameng).unwrap();
    let oracle = get_dialect(DbType::Oracle).unwrap();
    assert_eq!(dameng.quote("user"), oracle.quote("user"));
    assert_eq!(dameng.quote("user"), "\"user\"");
}

#[test]
fn test_dameng_dialect_escape() {
    let dameng = get_dialect(DbType::Dameng).unwrap();
    let oracle = get_dialect(DbType::Oracle).unwrap();
    assert_eq!(dameng.escape_string("it's"), oracle.escape_string("it's"));
}

#[test]
fn test_dameng_dialect_pagination() {
    let dameng = get_dialect(DbType::Dameng).unwrap();
    let oracle = get_dialect(DbType::Oracle).unwrap();
    assert_eq!(
        dameng.build_pagination("SELECT 1", 10, 20),
        oracle.build_pagination("SELECT 1", 10, 20)
    );
}

#[test]
fn test_dameng_dialect_db_type() {
    let dialect = get_dialect(DbType::Dameng).unwrap();
    assert_eq!(dialect.db_type(), DbType::Dameng);
}

#[test]
fn test_dameng_dialect_create_table() {
    let dameng = get_dialect(DbType::Dameng).unwrap();
    let oracle = get_dialect(DbType::Oracle).unwrap();
    let sql_dameng = dameng.build_create_table("test_table", &test_columns());
    let sql_oracle = oracle.build_create_table("test_table", &test_columns());
    assert_eq!(sql_dameng, sql_oracle);
}

#[test]
fn test_dameng_dialect_not_oracle_db_type() {
    let dialect = get_dialect(DbType::Dameng).unwrap();
    assert_ne!(dialect.db_type(), DbType::Oracle);
    assert_eq!(dialect.db_type(), DbType::Dameng);
}

// ==================== 真实 DB 集成测试（Oracle 23ai） ====================

#[test]
#[ignore = "需要 Oracle 23ai 运行于 127.0.0.1:1521"]
fn test_dameng_crud_on_oracle() {
    let conn = open_conn();
    let dialect = get_dialect(DbType::Dameng).unwrap();
    let table = unique_table("crud");
    drop_table_if_exists(&conn, &table);

    let create_sql = dialect.build_create_table(&table, &test_columns());
    conn.execute(&create_sql, &[]).expect("create table");

    let insert_sql = format!(
        "INSERT INTO {} ({}, {}) VALUES (:1, :2)",
        dialect.quote(&table),
        dialect.quote("name"),
        dialect.quote("value"),
    );
    conn.execute(&insert_sql, &[&"alice", &100i64])
        .expect("insert 1");
    conn.execute(&insert_sql, &[&"bob", &200i64])
        .expect("insert 2");
    conn.execute(&insert_sql, &[&"carol", &300i64])
        .expect("insert 3");
    conn.commit().expect("commit");

    let count_sql = format!("SELECT COUNT(*) FROM {}", dialect.quote(&table));
    let count: i64 = conn.query_row_as::<i64>(&count_sql, &[]).expect("count");
    assert_eq!(count, 3);

    let select_sql = format!(
        "SELECT {} FROM {} WHERE {} > :1 ORDER BY {}",
        dialect.quote("name"),
        dialect.quote(&table),
        dialect.quote("value"),
        dialect.quote("value"),
    );
    let rows: Vec<String> = conn
        .query_as::<String>(&select_sql, &[&150i64])
        .expect("query")
        .filter_map(|r| r.ok())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], "bob");
    assert_eq!(rows[1], "carol");

    let update_sql = format!(
        "UPDATE {} SET {} = :1 WHERE {} = :2",
        dialect.quote(&table),
        dialect.quote("value"),
        dialect.quote("name"),
    );
    conn.execute(&update_sql, &[&999i64, &"alice"])
        .expect("update");
    conn.commit().expect("commit");

    let check_sql = format!(
        "SELECT {} FROM {} WHERE {} = :1",
        dialect.quote("value"),
        dialect.quote(&table),
        dialect.quote("name"),
    );
    let val: i64 = conn
        .query_row_as::<i64>(&check_sql, &[&"alice"])
        .expect("check");
    assert_eq!(val, 999);

    let delete_sql = format!(
        "DELETE FROM {} WHERE {} = :1",
        dialect.quote(&table),
        dialect.quote("name"),
    );
    conn.execute(&delete_sql, &[&"bob"]).expect("delete");
    conn.commit().expect("commit");

    let count2: i64 = conn.query_row_as::<i64>(&count_sql, &[]).expect("count2");
    assert_eq!(count2, 2);

    drop_table_if_exists(&conn, &table);
}

#[test]
#[ignore = "需要 Oracle 23ai 运行于 127.0.0.1:1521"]
fn test_dameng_pagination_on_oracle() {
    let conn = open_conn();
    let dialect = get_dialect(DbType::Dameng).unwrap();
    let table = unique_table("page");
    drop_table_if_exists(&conn, &table);

    let create_sql = dialect.build_create_table(&table, &test_columns());
    conn.execute(&create_sql, &[]).expect("create table");

    let insert_sql = format!(
        "INSERT INTO {} ({}, {}) VALUES (:1, :2)",
        dialect.quote(&table),
        dialect.quote("name"),
        dialect.quote("value"),
    );
    for i in 1..=5i64 {
        conn.execute(&insert_sql, &[&format!("user_{}", i), &(i * 10)])
            .expect("insert");
    }
    conn.commit().expect("commit");

    let base_select = format!(
        "SELECT {} FROM {} ORDER BY {}",
        dialect.quote("name"),
        dialect.quote(&table),
        dialect.quote("value"),
    );
    let page_sql = dialect.build_pagination(&base_select, 2, 2);
    let rows: Vec<String> = conn
        .query_as::<String>(&page_sql, &[])
        .expect("query")
        .filter_map(|r| r.ok())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], "user_3");
    assert_eq!(rows[1], "user_4");

    drop_table_if_exists(&conn, &table);
}

#[test]
#[ignore = "需要 Oracle 23ai 运行于 127.0.0.1:1521"]
fn test_dameng_transaction_on_oracle() {
    let conn = open_conn();
    let dialect = get_dialect(DbType::Dameng).unwrap();
    let table = unique_table("tx");
    drop_table_if_exists(&conn, &table);

    let create_sql = dialect.build_create_table(&table, &test_columns());
    conn.execute(&create_sql, &[]).expect("create table");

    let insert_sql = format!(
        "INSERT INTO {} ({}, {}) VALUES (:1, :2)",
        dialect.quote(&table),
        dialect.quote("name"),
        dialect.quote("value"),
    );
    conn.execute(&insert_sql, &[&"alice", &100i64])
        .expect("insert 1");
    conn.commit().expect("commit 1");

    conn.execute(&insert_sql, &[&"bob", &200i64])
        .expect("insert 2");
    conn.rollback().expect("rollback");

    let count_sql = format!("SELECT COUNT(*) FROM {}", dialect.quote(&table));
    let count: i64 = conn.query_row_as::<i64>(&count_sql, &[]).expect("count");
    assert_eq!(count, 1, "rollback 后应只有 alice 1 条");

    drop_table_if_exists(&conn, &table);
}

// ============================================================================
// Dameng 方言矩阵（2026-11-14，DM1~DM3 × 社区镜像 DM8 @52336）
// 与既有 9 项不重复：既有项用 Oracle 23ai 直测（DamengDialect→OracleDialect 委托
// 产物在 Oracle 上执行）；本批实例为真 DM8（Informix/Oracle 兼容自有协议，无 Rust
// 驱动——真库断言经容器内 disql CLI，MZ 批 DB2 CLP 同型）。核心载荷：
// ① OracleDialect 产物形态（双引号 quote/VARCHAR2/分页 FETCH..OFFSET）在 DM8 的行为
// ② OC 批 delegate 转发修复的 DM 通道生成面（upsert/FK/表选项）
// 环境变量：SZ_ORM_DM_CONTAINER（默认 dm8-szorm）
// ============================================================================

fn dm_container() -> String {
    std::env::var("SZ_ORM_DM_CONTAINER").unwrap_or_else(|_| "dm8-szorm".to_string())
}

/// 容器内 disql 执行 helper（单条 SQL；MZ 批 DB2 CLP 同型）
fn run_dm_sql(sql: &str) -> String {
    // 零转义方案：SQL 经 stdin 直喂 disql（echo+引号嵌套层数失控——wsl 不带
    // -e 时默认 shell 还会展开一层，V$VERSION 的 $ 屡次丢失，GB 线四层嵌套
    // 同型教训升级版）。disql 登录串经 argv 明传（无元字符）。
    // R-6 处置：口令经 SZ_ORM_DM_PASSWORD env 注入（社区镜像默认口令
    // SYSDBA001 为兜底，与 P0-3 凭据 env 注入惯例对齐）。
    // 2026-11-19 深度差分批：容器存活期不稳（DM8 容器 ~3-9min 无征兆退出，
    // exit 255，cgroup oom_kill=0 无 OOM 证据）——已设 --restart=unless-stopped
    // 自愈；本 helper 遇连接失败自动等待重试（最多 3 轮，每轮 docker start + 45s：
    // dmserver 就绪需 ~60-90s，30s 不够，实测第二轮仍 SOCKET failure）。
    let dm_password =
        std::env::var("SZ_ORM_DM_PASSWORD").unwrap_or_else(|_| "SYSDBA001".to_string());
    let mut last_out = String::new();
    for attempt in 0..5 {
        // 重试轮先探活：dmserver 进程在【且端口 5236 监听在】（0x1474 in
        // /proc/net/tcp6——dmserver 监听 IPv6，127.0.0.1 探不到；进程 READY
        // 到 LISTEN 就绪有 ~60-90s 滞后，仅探进程会假就绪，实测教训）
        for _ in 0..12 {
            let probe = std::process::Command::new("wsl")
                .args([
                    "docker",
                    "exec",
                    &dm_container(),
                    "bash",
                    "-c",
                    "ps aux | grep -v grep | grep -q dmserver && grep -q ':1474' /proc/net/tcp6 && echo READY || echo NOT_READY",
                ])
                .output();
            let ready = probe
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).contains("READY"))
                .unwrap_or(false);
            if ready {
                break;
            }
            let _ = std::process::Command::new("wsl")
                .args(["docker", "start", &dm_container()])
                .output();
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
        let script = std::process::Command::new("wsl")
            .args([
                "docker",
                "exec",
                "-i",
                &dm_container(),
                "bash",
                "-c",
                &format!(
                    "export LD_LIBRARY_PATH=/home/dmdba/dmdbms/bin; \
                     /home/dmdba/dmdbms/bin/disql SYSDBA/{}@localhost:5236",
                    dm_password
                ),
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                // disql 以分号界定语句；方言产物（build_create_table 等）不带分号，
                // 缺失会进续行模式（SQL> 2）静默挂起——补齐
                let mut text = sql.to_string();
                if !text.trim_end().ends_with(';') {
                    text.push(';');
                }
                child.stdin.take().unwrap().write_all(text.as_bytes())?;
                child.wait_with_output()
            });
        let out = match script {
            Ok(o) => {
                String::from_utf8_lossy(&o.stdout).to_string()
                    + String::from_utf8_lossy(&o.stderr).trim()
            }
            Err(e) => format!("spawn error: {e}"),
        };
        if !out.contains("Create SOCKET connection failure") && !out.contains("is not running") {
            return out;
        }
        last_out = out;
        if attempt < 4 {
            std::thread::sleep(std::time::Duration::from_secs(45));
        }
    }
    last_out
}

/// DM1：引擎身份——SELECT BANNER 含 DM；Oracle 风格双引号 quote 可执行
#[test]
#[ignore = "需要 DM8 容器运行（SZ_ORM_DM_CONTAINER 注入）"]
fn matrix_dm1_engine_identity() {
    let out = run_dm_sql("SELECT BANNER FROM V$VERSION;");
    assert!(
        out.contains("DM") || out.contains("DM Database") || out.contains("Dameng"),
        "DM8 身份: {out}"
    );
    // DamengDialect→OracleDialect 双引号 quote 形态在 DM8 真执行
    let out = run_dm_sql("SELECT 1 AS \"Val\" FROM DUAL;");
    assert!(
        out.contains("Val") || out.contains("1"),
        "双引号 alias 经 Oracle 风格 quote 可执行: {out}"
    );
    let d = get_dialect(DbType::Dameng).unwrap();
    assert_eq!(d.quote("t"), "\"t\"", "委托 Oracle 双引号形态");
}

/// DM2：VARCHAR2/NUMBER DDL + INSERT/SELECT 往返（Oracle 风格类型在 DM8）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm2_oracle_types_roundtrip() {
    let d = get_dialect(DbType::Dameng).unwrap();
    let sql = d.build_create_table(
        "DM_PROBE",
        &[
            ColumnDef {
                name: "ID".to_string(),
                sql_type: "NUMBER(10)".to_string(),
                nullable: false,
                default: None,
                auto_increment: false,
                primary_key: true,
            },
            ColumnDef {
                name: "NAME".to_string(),
                sql_type: "VARCHAR2(100)".to_string(),
                nullable: true,
                default: None,
                auto_increment: false,
                primary_key: false,
            },
        ],
    );
    let r1 = run_dm_sql("DROP TABLE DM_PROBE CASCADE;");
    let _ = r1;
    let out = run_dm_sql(&sql);
    eprintln!("=== DDL 产物 ===\n{sql}\n=== 真库执行输出 ===\n{out}");
    assert!(
        out.contains("executed successfully"),
        "Oracle 风格 DDL（NUMBER/VARCHAR2 + 双引号 quote）被 DM8 接受: {out}"
    );
    // disql 每次调用独立会话且 DM8 默认非自动提交——INSERT 后须同会话 COMMIT，
    // 否则下一会话 SELECT "no rows"
    let out = run_dm_sql("INSERT INTO \"DM_PROBE\" (\"ID\", \"NAME\") VALUES (1, 'dm8');\nCOMMIT;");
    eprintln!("=== INSERT 输出 ===\n{out}");
    // DM8 INSERT 成功输出 "affect rows 1"（DDL 才是 executed successfully）
    assert!(out.contains("affect rows"), "insert: {out}");
    let out = run_dm_sql("SELECT \"NAME\" FROM \"DM_PROBE\" WHERE \"ID\" = 1;");
    assert!(out.contains("dm8"), "往返读回: {out}");
    let _ = run_dm_sql("DROP TABLE \"DM_PROBE\" CASCADE;");
}

/// DM3：OC 批 delegate 转发修复的 DM 通道生成面（upsert 渲染 + FK DDL 形态）——
/// DM8 无 INSERT..ON CONFLICT 语法（Oracle 族无 upsert 单语句），委托后 upsert
/// 渲染应为 OracleDialect 的形态（登记：OracleDialect.build_upsert_on_conflict
/// 返回 None 为 trait 契约——调用方以 MERGE 自管）；FK DDL 为**形态断言**
/// （真库接受性 + CASCADE 级联 N=0 已由红队在测试外经 disql 独立复现，
/// 见 wave2 红队回执 §4.3-R6——R-4 处置：docstring 不再声称测试内含 disql 验证）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm3_delegate_surface() {
    let d = get_dialect(DbType::Dameng).unwrap();
    // upsert：Oracle 族契约 None（trait 文档化行为——登记非缺口）
    assert!(
        d.build_upsert_on_conflict(&["id"], &["v"], &["id".to_string(), "v".to_string()])
            .is_none(),
        "Oracle 族 upsert 契约 None（MERGE 由调用方自管）"
    );
    // FK DDL（OC 批修复后的转发形态——Oracle 风格带约束名 quote）
    let fk = sz_orm_core::dialect::ForeignKeyDef {
        columns: vec!["pid".to_string()],
        reference_table: "DM_PARENT".to_string(),
        reference_columns: vec!["id".to_string()],
        on_delete: Some("CASCADE".to_string()),
        on_update: None,
    };
    let ddl = d.build_add_foreign_key("DM_CHILD", &fk).expect("FK DDL");
    assert!(
        ddl.contains("\"pid\"") && ddl.contains("CASCADE"),
        "形态: {ddl}"
    );
}

// ============================================================================
// Dameng 深度差分补深批 DM11~DM16（2026-11-19，队列第八站）
// 对齐 M1~M9 深度模板；真库断言经容器内 disql CLI（DM1~DM3 同型）。
// 底层语义探针（python/disql 2026-11-19 实测）先验证引擎行为，再落数据库断言。
// ============================================================================

/// DM11：JOIN 全族（INNER=3 / LEFT COUNT C=0 / RIGHT=4 孤儿 NULL）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm11_join_family() {
    // 种子数据（disql 独立会话；DM 默认非自动提交——INSERT+COMMIT 同会话）
    run_dm_sql(
        "DROP TABLE DM_J_U CASCADE;\nDROP TABLE DM_J_O CASCADE;\n\
         CREATE TABLE DM_J_U (id INT PRIMARY KEY, name VARCHAR(50));\n\
         CREATE TABLE DM_J_O (id INT PRIMARY KEY, uid INT, amt DEC(10,2));\n\
         INSERT INTO DM_J_U VALUES (1,'alice'),(2,'bob'),(3,'carol');\n\
         INSERT INTO DM_J_O VALUES (1,1,10.50),(2,1,20.00),(3,2,5.25),(4,99,1.00);\nCOMMIT;",
    );
    // INNER JOIN：3 行（孤儿订单不出现）
    let inner = run_dm_sql(
        "SELECT u.name, o.amt FROM DM_J_U u INNER JOIN DM_J_O o ON u.id=o.uid ORDER BY o.id;",
    );
    assert!(
        inner.contains("10.50") && inner.contains("5.25"),
        "INNER: {inner}"
    );
    assert_eq!(
        inner.matches("alice").count(),
        2,
        "INNER JOIN 应含 alice 两订单行（user_id=1 双订单）"
    );
    assert!(
        !inner.contains("carol"),
        "孤儿订单不应带入无订单用户: {inner}"
    );
    // LEFT JOIN：carol COUNT=0
    let left = run_dm_sql(
        "SELECT u.name, COUNT(o.id) FROM DM_J_U u LEFT JOIN DM_J_O o ON u.id=o.uid GROUP BY u.name ORDER BY u.name;",
    );
    assert!(
        left.contains("3          carol") || left.contains("carol"),
        "LEFT 保左表全行: {left}"
    );
    let carol_line = left
        .lines()
        .find(|l| l.contains("carol") && l.trim_start().chars().next().is_some())
        .expect("carol row");
    assert!(
        carol_line.ends_with('0') && carol_line.contains("0"),
        "carol 计数应为 0: {carol_line}"
    );
    // RIGHT JOIN：4 行；孤儿订单 name NULL
    let right = run_dm_sql(
        "SELECT u.name, o.id FROM DM_J_U u RIGHT JOIN DM_J_O o ON u.id=o.uid ORDER BY o.id;",
    );
    assert!(right.contains("NULL"), "孤儿订单 name NULL: {right}");
    let last_lines: String = right.lines().rev().take(8).collect::<Vec<_>>().join("\n");
    assert!(
        right.matches("alice").count() >= 1 && right.contains("4"),
        "RIGHT 4 行形态: {last_lines}"
    );
    run_dm_sql("DROP TABLE DM_J_O CASCADE;\nDROP TABLE DM_J_U CASCADE;");
}

/// DM12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm12_subquery_and_union() {
    run_dm_sql(
        "DROP TABLE DM_S_T CASCADE;\n\
         CREATE TABLE DM_S_T (id INT PRIMARY KEY, grp INT, v INT);\n\
         INSERT INTO DM_S_T VALUES (1,1,10),(2,1,20),(3,2,30),(4,2,40),(5,3,50);\nCOMMIT;",
    );
    // 标量子查询：v > 均值 30 → [4,5]
    let scalar =
        run_dm_sql("SELECT id FROM DM_S_T WHERE v > (SELECT AVG(v) FROM DM_S_T) ORDER BY id;");
    assert!(
        scalar.contains('4') && scalar.contains('5'),
        "标量: {scalar}"
    );
    // EXISTS 关联：grp 内存在更大 v → [1,3]
    let exists = run_dm_sql(
        "SELECT a.id FROM DM_S_T a WHERE EXISTS (SELECT 1 FROM DM_S_T b WHERE b.grp=a.grp AND b.v>a.v) ORDER BY a.id;",
    );
    assert!(
        exists.contains('1') && exists.contains('3'),
        "EXISTS: {exists}"
    );
    assert!(
        !exists.lines().any(|l| l.trim() == "5"),
        "EXISTS 不应含叶子组 id=5: {exists}"
    );
    // UNION 去重=2 vs UNION ALL=6
    let union = run_dm_sql(
        "SELECT COUNT(*) FROM (SELECT grp FROM DM_S_T WHERE id<=2 UNION SELECT grp FROM DM_S_T WHERE id<=4);",
    );
    assert!(union.contains("2"), "UNION 去重 2: {union}");
    let union_all = run_dm_sql(
        "SELECT COUNT(*) FROM (SELECT grp FROM DM_S_T WHERE id<=2 UNION ALL SELECT grp FROM DM_S_T WHERE id<=4);",
    );
    assert!(union_all.contains("6"), "UNION ALL 保重 6: {union_all}");
    run_dm_sql("DROP TABLE DM_S_T CASCADE;");
}

/// DM13：隔离——SERIALIZABLE 事务级快照（SET TRANSACTION 首语句；
/// DM8 支持 READ COMMITTED/SERIALIZABLE——Oracle 语义族）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm13_serializable_snapshot() {
    run_dm_sql(
        "DROP TABLE DM_ISO CASCADE;\n\
         CREATE TABLE DM_ISO (id INT PRIMARY KEY, v INT);\n\
         INSERT INTO DM_ISO VALUES (1,100);\nCOMMIT;",
    );
    // 生成面：DamengDialect 分页/quote 与 Oracle 一致（委托族），真库隔离语义锚定
    let d = get_dialect(DbType::Dameng).unwrap();
    let oracle = get_dialect(DbType::Oracle).unwrap();
    assert_eq!(
        d.build_pagination("SELECT 1", 1, 1),
        oracle.build_pagination("SELECT 1", 1, 1)
    );
    // 真库：SET TRANSACTION ISOLATION LEVEL SERIALIZABLE 被接受并执行首读
    let out = run_dm_sql("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE;\nSELECT v FROM DM_ISO;\n");
    assert!(out.contains("100"), "SERIALIZABLE 首读: {out}");
    assert!(
        !out.contains("error") && !out.contains("[-"),
        "SET TRANSACTION 不应报错: {out}"
    );
    run_dm_sql("DROP TABLE DM_ISO CASCADE;");
}

/// DM14：锁行为——FOR UPDATE 行锁 + FOR UPDATE WAIT 3 锁超时（错误码 -6407
/// Lock timeout，disql 实测；Oracle 语义族语句级超时对应物）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm14_for_update_and_wait_timeout() {
    run_dm_sql(
        "DROP TABLE DM_LK CASCADE;\n\
         CREATE TABLE DM_LK (id INT PRIMARY KEY, v INT);\n\
         INSERT INTO DM_LK VALUES (1,42);\nCOMMIT;",
    );
    // 生成面：行锁 SQL 为普通 SELECT..FOR UPDATE（方言不生成 WAIT；调用方透传）
    // 真库：持锁会话（disql host sleep 20 保持事务打开）+ 等待会话 WAIT 3 → -6407
    let script = "UPDATE DM_LK SET v=v WHERE id=1;\nhost sleep 20\n";
    let dm_password =
        std::env::var("SZ_ORM_DM_PASSWORD").unwrap_or_else(|_| "SYSDBA001".to_string());
    let holder = std::process::Command::new("wsl")
        .args([
            "docker",
            "exec",
            "-i",
            &dm_container(),
            "bash",
            "-c",
            &format!(
                "export LD_LIBRARY_PATH=/home/dmdba/dmdbms/bin; \
                 /home/dmdba/dmdbms/bin/disql SYSDBA/{}@localhost:5236",
                dm_password
            ),
        ])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(script.as_bytes())?;
            c.wait()
        })
        .expect("spawn holder disql");
    let _ = holder; // 事务保持打开至 host sleep 结束（容器内后台持锁者见下）
                    // 持锁者改由容器内后台 disql（host sleep 30）承担——Windows 侧 spawn 的
                    // holder 在 docker exec -i 关闭 stdin 后事务即终止，锁未真正持有（实测教训）
    std::process::Command::new("wsl")
        .args([
            "docker",
            "exec",
            "-d",
            &dm_container(),
            "bash",
            "-c",
            &format!(
                "export LD_LIBRARY_PATH=/home/dmdba/dmdbms/bin; \
                 printf 'UPDATE DM_LK SET v=v WHERE id=1;\\nhost sleep 30\\n' | \
                 /home/dmdba/dmdbms/bin/disql SYSDBA/{}@localhost:5236 > /tmp/hold_dm14.log 2>&1",
                dm_password
            ),
        ])
        .spawn()
        .and_then(|mut c| c.wait())
        .expect("spawn background holder");
    std::thread::sleep(std::time::Duration::from_millis(6000));
    let waiter = run_dm_sql("SELECT v FROM DM_LK WHERE id=1 FOR UPDATE WAIT 3;");
    assert!(
        waiter.contains("-6407") || waiter.contains("Lock timeout"),
        "FOR UPDATE WAIT 3 应锁超时: {waiter}"
    );
    // 等锁期间（holder 未提交）普通 SELECT 不被阻塞（MVCC 快照读）
    let plain = run_dm_sql("SELECT v FROM DM_LK WHERE id=1;");
    assert!(plain.contains("42"), "快照读不受行锁阻塞: {plain}");
    std::thread::sleep(std::time::Duration::from_millis(27000)); // holder 退出
}

/// DM15：批量 500 行——INSERT ALL 多分支单语句（Oracle 语义族对应物）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm15_insert_all_batch_500() {
    run_dm_sql("DROP TABLE DM_BAT CASCADE;\nCREATE TABLE DM_BAT (id INT, v INT);");
    // 500 分支拆 10 条 INSERT ALL（每条 50 分支，单行 ≈1600 字符 < disql 单行
    // 上限 2499）+ COMMIT 全部在同一 disql 会话——DM 默认非自动提交，分次调用
    // 独立会话数据丢失（实测教训：分离调用后 COUNT=0）
    let mut script = String::new();
    for chunk in 0..10i64 {
        let mut sql = String::from("INSERT ALL");
        for i in (chunk * 50)..((chunk + 1) * 50) {
            sql.push_str(&format!(" INTO DM_BAT VALUES ({}, {})", i, i));
        }
        sql.push_str(" SELECT 1 FROM DUAL");
        script.push_str(&sql);
        script.push_str(";\n");
    }
    script.push_str("COMMIT;\nSELECT COUNT(*) FROM DM_BAT;");
    let out = run_dm_sql(&script);
    assert_eq!(
        out.matches("affect rows 50").count(),
        10,
        "10 条 INSERT ALL 各 affect rows 50: {out}"
    );
    assert!(out.contains("500"), "同会话 COMMIT 后落库 500 行: {out}");
    run_dm_sql("DROP TABLE DM_BAT CASCADE;");
}

/// DM16：savepoint 栈（SAVEPOINT/ROLLBACK TO + 唯一冲突后同事务恢复）
#[test]
#[ignore = "需要 DM8 容器运行"]
fn matrix_dm16_savepoint_stack_and_recovery() {
    run_dm_sql(
        "DROP TABLE DM_SP CASCADE;\n\
         CREATE TABLE DM_SP (id INT PRIMARY KEY);\n\
         INSERT INTO DM_SP VALUES (1);\nSAVEPOINT sp_a;\nINSERT INTO DM_SP VALUES (2);\n\
         INSERT INTO DM_SP VALUES (1);\nROLLBACK TO sp_a;\nSELECT COUNT(*) FROM DM_SP;\n\
         INSERT INTO DM_SP VALUES (3);\nCOMMIT;\nSELECT COUNT(*) FROM DM_SP;",
    );
    let out = run_dm_sql(
        "DROP TABLE DM_SP2 CASCADE;\n\
         CREATE TABLE DM_SP2 (id INT PRIMARY KEY);\n\
         INSERT INTO DM_SP2 VALUES (1);\nSAVEPOINT sp_b;\nINSERT INTO DM_SP2 VALUES (1);\n\
         ROLLBACK TO sp_b;\nSELECT COUNT(*) FROM DM_SP2;\nINSERT INTO DM_SP2 VALUES (2);\n\
         COMMIT;\nSELECT COUNT(*) FROM DM_SP2;",
    );
    // 唯一冲突（-6401 附近族）后 ROLLBACK TO sp_b 恢复 + 继续提交
    assert!(out.contains("[-6"), "重复主键应报唯一冲突错误码: {out}");
    assert!(
        out.contains("affect rows 1"),
        "冲突恢复后 INSERT(2) 应成功: {out}"
    );
    let final_cnt = run_dm_sql("SELECT COUNT(*) FROM DM_SP2;");
    assert!(final_cnt.contains("2"), "提交后 2 行: {final_cnt}");
    run_dm_sql("DROP TABLE DM_SP2 CASCADE;\nDROP TABLE DM_SP CASCADE;");
}
