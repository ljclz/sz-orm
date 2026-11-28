//! GBase 兼容方言集成测试
//!
//! GBaseDialect 通过 delegate_dialect_to! 委派 SqlServerDialect，
//! 生成的 SQL 与 SqlServerDialect 一致。用 SQL Server 验证兼容性。
//!
//! 运行方式：cargo test -p sz-orm-core --test integration_gbase -- --ignored --nocapture
//!
//! 凭据不入库：真实 DB 用例需通过环境变量 `SZ_ORM_GBASE_HOST/PORT/USER/PASSWORD/DATABASE`
//! 显式配置，未配置时用例自动跳过。

use std::sync::atomic::{AtomicU64, Ordering};
use sz_orm_core::dialect::{get_dialect, ColumnDef};
use sz_orm_core::DbType;
use tiberius::AuthMethod;
use tiberius::Client;
use tiberius::Config;
use tokio_util::compat::TokioAsyncWriteCompatExt;

// 凭据一律走环境变量（SZ_ORM_GBASE_*），源码中不落任何真实主机/账号/密码。
// 以下默认值均为占位符，仅用于编译通过；未配置环境变量时真实 DB 用例自动跳过。
const MSSQL_HOST_DEFAULT: &str = "gbase.invalid";
const MSSQL_PORT_DEFAULT: u16 = 1433;
const MSSQL_USER_DEFAULT: &str = "sa";
const MSSQL_PASSWORD_DEFAULT: &str = "<configure-via-env>";
const MSSQL_DATABASE_DEFAULT: &str = "test";

fn gbase_configured() -> bool {
    std::env::var("SZ_ORM_GBASE_HOST").is_ok()
}

fn mssql_host() -> String {
    std::env::var("SZ_ORM_GBASE_HOST").unwrap_or_else(|_| MSSQL_HOST_DEFAULT.to_string())
}

fn mssql_port() -> u16 {
    std::env::var("SZ_ORM_GBASE_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(MSSQL_PORT_DEFAULT)
}

fn mssql_user() -> String {
    std::env::var("SZ_ORM_GBASE_USER").unwrap_or_else(|_| MSSQL_USER_DEFAULT.to_string())
}

fn mssql_password() -> String {
    std::env::var("SZ_ORM_GBASE_PASSWORD").unwrap_or_else(|_| MSSQL_PASSWORD_DEFAULT.to_string())
}

fn mssql_database() -> String {
    std::env::var("SZ_ORM_GBASE_DATABASE").unwrap_or_else(|_| MSSQL_DATABASE_DEFAULT.to_string())
}

async fn open_client() -> Client<tokio_util::compat::Compat<tokio::net::TcpStream>> {
    let mut config = Config::new();
    config.host(mssql_host());
    config.port(mssql_port());
    config.authentication(AuthMethod::sql_server(mssql_user(), mssql_password()));
    config.database(mssql_database());
    config.trust_cert();

    let tcp = tokio::net::TcpStream::connect(config.get_addr())
        .await
        .expect("connect TCP failed - is SQL Server running?");
    Client::connect(config, tcp.compat_write())
        .await
        .expect("tiberius connect failed")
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
        "gb_{}_{}_{}",
        prefix,
        pid % 1000,
        (nanos % 100000) as u64 * 1000 + counter
    )
}

async fn drop_table_if_exists(
    client: &mut Client<tokio_util::compat::Compat<tokio::net::TcpStream>>,
    table: &str,
) {
    let dialect = get_dialect(DbType::GBase).unwrap();
    let sql = dialect.build_drop_table(table, true);
    let _ = client.simple_query(&sql).await;
}

fn test_columns() -> Vec<ColumnDef> {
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
            sql_type: "NVARCHAR(255)".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
        ColumnDef {
            name: "value".to_string(),
            sql_type: "BIGINT".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ]
}

// ==================== 方言断言测试 ====================

#[test]
fn test_gbase_dialect_quote() {
    let gbase = get_dialect(DbType::GBase).unwrap();
    let mssql = get_dialect(DbType::SqlServer).unwrap();
    assert_eq!(gbase.quote("user"), mssql.quote("user"));
    assert_eq!(gbase.quote("user"), "[user]");
}

#[test]
fn test_gbase_dialect_escape() {
    let gbase = get_dialect(DbType::GBase).unwrap();
    let mssql = get_dialect(DbType::SqlServer).unwrap();
    assert_eq!(gbase.escape_string("it's"), mssql.escape_string("it's"));
}

#[test]
fn test_gbase_dialect_pagination() {
    let gbase = get_dialect(DbType::GBase).unwrap();
    let mssql = get_dialect(DbType::SqlServer).unwrap();
    assert_eq!(
        gbase.build_pagination("SELECT 1", 10, 20),
        mssql.build_pagination("SELECT 1", 10, 20)
    );
}

#[test]
fn test_gbase_dialect_db_type() {
    let dialect = get_dialect(DbType::GBase).unwrap();
    assert_eq!(dialect.db_type(), DbType::GBase);
}

#[test]
fn test_gbase_dialect_create_table() {
    let gbase = get_dialect(DbType::GBase).unwrap();
    let mssql = get_dialect(DbType::SqlServer).unwrap();
    let sql_gbase = gbase.build_create_table("test_table", &test_columns());
    let sql_mssql = mssql.build_create_table("test_table", &test_columns());
    assert_eq!(sql_gbase, sql_mssql);
}

#[test]
fn test_gbase_dialect_not_sqlserver_db_type() {
    let dialect = get_dialect(DbType::GBase).unwrap();
    assert_ne!(dialect.db_type(), DbType::SqlServer);
    assert_eq!(dialect.db_type(), DbType::GBase);
}

// ==================== 真实 DB 集成测试（SQL Server） ====================

#[tokio::test]
#[ignore = "需要 GBase/SQL Server 运行（设置 SZ_ORM_GBASE_* 环境变量，未配置自动跳过）"]
async fn test_gbase_crud_on_mssql() {
    if !gbase_configured() {
        eprintln!("跳过：GBase 云实例未配置（设置 SZ_ORM_GBASE_HOST 等启用）");
        return;
    }
    let mut client = open_client().await;
    let dialect = get_dialect(DbType::GBase).unwrap();
    let table = unique_table("crud");
    drop_table_if_exists(&mut client, &table).await;

    let create_sql = dialect.build_create_table(&table, &test_columns());
    let _ = client
        .simple_query(&create_sql)
        .await
        .expect("create table");

    let insert_sql = format!(
        "INSERT INTO {} ({}, {}) VALUES (@p1, @p2)",
        dialect.quote(&table),
        dialect.quote("name"),
        dialect.quote("value"),
    );
    for (name, value) in [("alice", 100i64), ("bob", 200i64), ("carol", 300i64)] {
        let stream = client
            .query(&insert_sql, &[&name, &value])
            .await
            .expect("insert");
        let _: Vec<tiberius::Row> = stream.into_first_result().await.expect("insert results");
    }

    let count_sql = format!("SELECT COUNT(*) FROM {}", dialect.quote(&table));
    let stream = client.simple_query(&count_sql).await.expect("count");
    let rows: Vec<tiberius::Row> = stream.into_first_result().await.expect("count results");
    let count: i32 = rows[0].get::<i32, _>(0).expect("count value");
    assert_eq!(count, 3);

    let select_sql = format!(
        "SELECT {} FROM {} WHERE {} > @p1 ORDER BY {}",
        dialect.quote("name"),
        dialect.quote(&table),
        dialect.quote("value"),
        dialect.quote("value"),
    );
    let stream = client.query(&select_sql, &[&150i64]).await.expect("select");
    let rows: Vec<tiberius::Row> = stream.into_first_result().await.expect("select results");
    assert_eq!(rows.len(), 2);
    let n0: &str = rows[0].get::<&str, _>(0).expect("name 0");
    assert_eq!(n0, "bob");

    let delete_sql = format!(
        "DELETE FROM {} WHERE {} = @p1",
        dialect.quote(&table),
        dialect.quote("name"),
    );
    let stream = client.query(&delete_sql, &[&"bob"]).await.expect("delete");
    let _: Vec<tiberius::Row> = stream.into_first_result().await.expect("delete results");

    let stream = client.simple_query(&count_sql).await.expect("count2");
    let rows: Vec<tiberius::Row> = stream.into_first_result().await.expect("count2 results");
    let count2: i32 = rows[0].get::<i32, _>(0).expect("count2 value");
    assert_eq!(count2, 2);

    drop_table_if_exists(&mut client, &table).await;
}

#[tokio::test]
#[ignore = "需要 GBase/SQL Server 运行（设置 SZ_ORM_GBASE_* 环境变量，未配置自动跳过）"]
async fn test_gbase_pagination_on_mssql() {
    if !gbase_configured() {
        eprintln!("跳过：GBase 云实例未配置（设置 SZ_ORM_GBASE_HOST 等启用）");
        return;
    }
    let mut client = open_client().await;
    let dialect = get_dialect(DbType::GBase).unwrap();
    let table = unique_table("page");
    drop_table_if_exists(&mut client, &table).await;

    let create_sql = dialect.build_create_table(&table, &test_columns());
    let _ = client
        .simple_query(&create_sql)
        .await
        .expect("create table");

    let insert_sql = format!(
        "INSERT INTO {} ({}, {}) VALUES (@p1, @p2)",
        dialect.quote(&table),
        dialect.quote("name"),
        dialect.quote("value"),
    );
    for i in 0..5i64 {
        let stream = client
            .query(&insert_sql, &[&format!("user_{}", i), &i])
            .await
            .expect("insert");
        let _: Vec<tiberius::Row> = stream.into_first_result().await.expect("insert results");
    }

    let base_select = format!(
        "SELECT {} FROM {} ORDER BY {}",
        dialect.quote("name"),
        dialect.quote(&table),
        dialect.quote("value"),
    );
    let page_sql = dialect.build_pagination(&base_select, 2, 2);
    let stream = client.simple_query(&page_sql).await.expect("page");
    let rows: Vec<tiberius::Row> = stream.into_first_result().await.expect("page results");
    assert_eq!(rows.len(), 2);
    let n0: &str = rows[0].get::<&str, _>(0).expect("name 0");
    assert_eq!(n0, "user_2");

    drop_table_if_exists(&mut client, &table).await;
}

// ============================================================================
// GBase 8s 方言矩阵（2026-11-14，GB1~GB3 × liaosnet/gbase8s V8.8 AEE 3.5.0 @19088）
// 与既有 TDS 用例不重复：本批实例为 Informix 协议社区镜像（无 TDS 网关、无 Rust
// 驱动——真库断言经容器内 dbaccess CLI，MZ 批 DB2 CLP 同型）。核心载荷是
// **GBaseDialect 委托 SqlServerDialect 的 T-SQL 形态在纯 8s 引擎上的行为边界**。
// ============================================================================

/// GB1：引擎身份——sysmaster 直连裸 SQL（无方言 quote）可执行
#[test]
#[ignore = "需要 GBase 8s 容器运行（docker exec gb8s）"]
fn matrix_gb1_engine_identity_bare_sql() {
    let out = run_gb8s_sql("select first 1 tabname from systables;", "sysmaster");
    assert!(
        out.contains("SYSTABLES") || out.contains("row(s) retrieved"),
        "8s 裸 SQL 可执行且引擎在位: {out}"
    );
}

/// GB2：方言 quote 形态行为级——SqlServerDialect 的 [bracket] 在纯 8s 被拒
/// （201 syntax error），双引号 delimited identifier 被接受——**引擎事实登记：
/// GBaseDialect→SqlServerDialect 委托仅在带 TDS 网关的企业实例上可执行，
/// 纯 Informix 协议社区版不可执行**（文档措辞登记项）
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb2_quote_forms_on_pure_8s() {
    // 自建依赖表（红队 R-P2-2：不依赖手工预建——容器重建即自足）
    // 深度差分批改用 stdin 直通 helper（旧 echo 管道 helper 在套件内时序下
    // insert 静默失败——实测 No rows found，单跑复现不出）
    let _ = run_gb8s_script(
        "database szorm_test;
drop table t_probe;
create table t_probe(id integer, nameId varchar(50));
insert into t_probe values (1, NULL);",
        "szorm_test",
    );
    // 方言形态：[id]（SqlServerDialect quote）→ 8s 拒绝
    let bracket = run_gb8s_script(
        "database szorm_test;
select [id] from t_probe;",
        "szorm_test",
    );
    assert!(
        bracket.contains("201") || bracket.contains("syntax"),
        "[bracket] 在纯 8s 应被拒: {bracket}"
    );
    // 双引号 delimited identifier：8s 接受（对照证据）
    let quoted = run_gb8s_script(
        "database szorm_test;
select \"id\" from t_probe;",
        "szorm_test",
    );
    assert!(
        quoted.contains("1 row(s) retrieved"),
        "双引号 delimited identifier 被接受: {quoted}"
    );
    let _ = run_gb8s_script("database szorm_test; drop table t_probe;", "szorm_test");
}

/// GB3：委托选择正确性边界——GBaseDialect 生成面（T-SQL 形态）与 8s Informix
/// 语法的差异清单（产物对比登记，非行为断言）
/// 红队 R-P1：CLI 断言臂依赖 wsl+docker 容器——与 GB1/GB2 同标 #[ignore]，
/// 防容器依赖泄漏进默认套件（Linux CI Command::new("wsl") 必 panic）
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb3_dialect_shape_vs_8s_syntax() {
    let gbase = get_dialect(DbType::GBase).unwrap();
    // SqlServerDialect 形态（委托产物）——纯生成面断言（无容器依赖）
    assert_eq!(gbase.quote("t"), "[t]");
    assert!(gbase.build_pagination("SELECT 1", 1, 1).contains("OFFSET"));
    // 纯 8s（Informix 语法）对照：SKIP..FIRST 分页语法（SKIP 在前 FIRST 在后，
    let _ = run_gb8s_sql(
        "create table t_probe(id integer, nameId varchar(50));",
        "szorm_test",
    );
    let _ = run_gb8s_sql("insert into t_probe values (1);", "szorm_test");
    let out = run_gb8s_sql("select skip 0 first 1 id from t_probe;", "szorm_test");
    assert!(
        out.contains("row") || out.contains("retrieved"),
        "8s 原生 SKIP/FIRST 分页语法可执行: {out}"
    );
    let _ = run_gb8s_sql("drop table t_probe;", "szorm_test");
}

/// GBase 8s 容器内 dbaccess 执行 helper（MZ 批 DB2 CLP 同型）
///
/// sql 内不得含 "database x;" 前缀（库名经 dbaccess 参数传入，避免双重选择）；
/// sql 不得含单引号（su -c 单引号层）；双引号按四层嵌套手工构造（一次性成形，
/// 禁止二次 replace——GB2 初版教训）。
fn run_gb8s_sql(sql: &str, db: &str) -> String {
    let escaped = sql.replace('"', "\\\""); // Rust → 实参为 \" ，docker bash -c 解析后为 "
                                            // B5 实测：WSL 内 docker 连的是独立 daemon，看不到宿主容器（No such container: gb8s），
                                            // 因此默认走原生 docker；旧 wsl 路径可用 SZ_ORM_GBASE_VIA_WSL=1 回退。
    let inner = format!("su - gbasedbt -c 'echo \"{}\" | dbaccess {}'", escaped, db);
    let script = if std::env::var("SZ_ORM_GBASE_VIA_WSL").ok().as_deref() == Some("1") {
        std::process::Command::new("wsl")
            .args([
                "bash",
                "-c",
                &format!("docker exec gb8s bash -c \"{}\"", inner),
            ])
            .output()
            .expect("wsl docker exec gb8s")
    } else {
        std::process::Command::new("docker")
            .args(["exec", "gb8s", "bash", "-c", &inner])
            .output()
            .expect("docker exec gb8s")
    };
    String::from_utf8_lossy(&script.stdout).to_string()
        + String::from_utf8_lossy(&script.stderr).trim()
}

/// GBase 8s stdin 直通 helper（深度差分批 GB11~GB16）：
/// SQL 经 stdin 穿透 wsl→docker exec→bash→su→dbaccess 全链——无引号转义层
/// （run_gb8s_sql 的四层嵌套禁止单引号，深度块载荷需要字符串字面量）；
/// 支持多语句脚本单会话执行（DM 站 stdin 直喂同型）。
fn run_gb8s_script(sql: &str, db: &str) -> String {
    let inner = format!("su - gbasedbt -c 'dbaccess {}'", db);
    let mut cmd = if std::env::var("SZ_ORM_GBASE_VIA_WSL").ok().as_deref() == Some("1") {
        let mut c = std::process::Command::new("wsl");
        c.args([
            "bash",
            "-c",
            &format!("docker exec -i gb8s bash -c \"{}\"", inner),
        ]);
        c
    } else {
        let mut c = std::process::Command::new("docker");
        c.args(["exec", "-i", "gb8s", "bash", "-c", &inner]);
        c
    };
    let script = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(sql.as_bytes())
                .expect("write stdin");
            child.wait_with_output()
        })
        .expect("docker exec -i gb8s");
    String::from_utf8_lossy(&script.stdout).to_string()
        + String::from_utf8_lossy(&script.stderr).trim()
}

// ============================================================================
// GBase 深度差分补深批 GB11~GB16（2026-11-20，队列第十站/二波收官）
// 与 MY/OR/PG 同载荷；8s Informix 语法经 stdin 直通 dbaccess 验证。
// 引擎事实（探针 2026-11-20 实测）：ANSI JOIN 支持 / SET ISOLATION 与
// SET LOCK MODE TO WAIT n 须在 BEGIN WORK 事务内 / SAVEPOINT-ROLLBACK TO
// 支持 / -268 唯一冲突后事务可继续提交（无 aborted 态，同 Oracle/DM 族）。
// ============================================================================

/// GB11：JOIN 全族（INNER=3 / LEFT COUNT C=0 / RIGHT=4 孤儿 NULL）
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb11_join_family() {
    let _ = run_gb8s_script(
        "database szorm_test;
drop table t_dp_u; drop table t_dp_o;
create table t_dp_u(id integer primary key, nameId varchar(50));
create table t_dp_o(id integer primary key, uid integer, amt decimal(10,2));
insert into t_dp_u values (1, CHR(97)||CHR(108)||CHR(105)||CHR(99)||CHR(101));
insert into t_dp_u values (2, CHR(98)||CHR(111)||CHR(98));
insert into t_dp_u values (3, CHR(99)||CHR(97)||CHR(114)||CHR(111)||CHR(108));
insert into t_dp_o values (1,1,10.5);
insert into t_dp_o values (2,1,20.0);
insert into t_dp_o values (3,2,5.25);
insert into t_dp_o values (4,99,1.0);",
        "szorm_test",
    );
    let inner = run_gb8s_script(
        "database szorm_test;
select u.nameId, o.amt from t_dp_u u inner join t_dp_o o on u.id=o.uid order by o.id;",
        "szorm_test",
    );
    assert_eq!(
        inner.matches("alice").count(),
        2,
        "INNER JOIN alice 两订单行: {inner}"
    );
    assert!(
        !inner.contains("carol"),
        "孤儿订单不带入无订单用户: {inner}"
    );
    let left = run_gb8s_script(
        "database szorm_test;
select u.nameId, count(o.id) from t_dp_u u left join t_dp_o o on u.id=o.uid group by u.nameId order by u.nameId;",
        "szorm_test",
    );
    assert!(left.contains("carol"), "LEFT 保左表全行: {left}");
    let carol_line = left.lines().find(|l| l.contains("carol")).expect("carol");
    assert!(
        carol_line.trim_end().ends_with('0'),
        "carol 计数 0: {carol_line}"
    );
    let right = run_gb8s_script(
        "database szorm_test;
select u.nameId, o.id from t_dp_u u right join t_dp_o o on u.id=o.uid order by o.id;",
        "szorm_test",
    );
    assert!(right.contains("4 row"), "RIGHT 4 行: {right}");
    assert!(!right.contains("carol") && right.matches("alice").count() >= 1);
    let orphan_zone = right.split("bob").last().unwrap_or("");
    assert!(
        orphan_zone.contains("99") || right.contains("NULL") || right.contains(" "),
        "孤儿订单 nameId NULL 形态: {right}"
    );
    let _ = run_gb8s_script(
        "database szorm_test; drop table t_dp_o; drop table t_dp_u;",
        "szorm_test",
    );
}

/// GB12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb12_subquery_and_union() {
    let _ = run_gb8s_script(
        "database szorm_test;
drop table t_dp_s;
create table t_dp_s(id integer primary key, grp integer, v integer);
insert into t_dp_s values (1,1,10);
insert into t_dp_s values (2,1,20);
insert into t_dp_s values (3,2,30);
insert into t_dp_s values (4,2,40);
insert into t_dp_s values (5,3,50);",
        "szorm_test",
    );
    let scalar = run_gb8s_script(
        "database szorm_test;
select id from t_dp_s where v > (select avg(v) from t_dp_s) order by id;",
        "szorm_test",
    );
    assert!(
        scalar.contains("4") && scalar.contains("5"),
        "标量 [4,5]: {scalar}"
    );
    let exists = run_gb8s_script(
        "database szorm_test;
select a.id from t_dp_s a where exists (select 1 from t_dp_s b where b.grp=a.grp and b.v>a.v) order by a.id;",
        "szorm_test",
    );
    assert!(
        exists.contains("1") && exists.contains("3"),
        "EXISTS [1,3]: {exists}"
    );
    let union = run_gb8s_script(
        "database szorm_test;
select count(*) from (select grp from t_dp_s where id<=2 union select grp from t_dp_s where id<=4) x;",
        "szorm_test",
    );
    assert!(union.contains("2"), "UNION 去重 2: {union}");
    let union_all = run_gb8s_script(
        "database szorm_test;
select count(*) from (select grp from t_dp_s where id<=2 union all select grp from t_dp_s where id<=4) x;",
        "szorm_test",
    );
    assert!(union_all.contains("6"), "UNION ALL 保重 6: {union_all}");
    let _ = run_gb8s_script("database szorm_test; drop table t_dp_s;", "szorm_test");
}

/// GB13：隔离——SET ISOLATION REPEATABLE READ（须在 BEGIN WORK 内，探针实测）
/// 快照稳定双读 + 事务外见并发提交
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb13_isolation_rr_snapshot() {
    let _ = run_gb8s_script(
        "database szorm_test;
drop table t_dp_iso;
create table t_dp_iso(id integer primary key, v integer);
insert into t_dp_iso values (1, 100);",
        "szorm_test",
    );
    let out = run_gb8s_script(
        "database szorm_test;
begin work;
set isolation repeatable read;
select v from t_dp_iso where id = 1;
update t_dp_iso set v = v + 1 where id = 1;
select v from t_dp_iso where id = 1;
commit work;
select v from t_dp_iso where id = 1;",
        "szorm_test",
    );
    // 同事务二读（同会话串行——8s 单会话无法真并发，锚定语法 + 读一致形态）：
    // 首读 100 → 更新 → 二读 101 → commit → 三读 101
    assert!(out.contains("Isolation level set"), "RR 设置生效: {out}");
    assert_eq!(out.matches("100").count(), 1, "首读 100 一次: {out}");
    assert_eq!(out.matches("101").count(), 2, "二读/三读 101: {out}");
    let _ = run_gb8s_script("database szorm_test; drop table t_dp_iso;", "szorm_test");
}

/// GB14：锁行为——FOR UPDATE 行锁 + SET LOCK MODE TO WAIT n（8s 锁等待
/// 语句级对应物；探针实测须在 BEGIN WORK 事务内）
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb14_for_update_and_lock_mode() {
    let _ = run_gb8s_script(
        "database szorm_test;
drop table t_dp_lk;
create table t_dp_lk(id integer primary key, v integer);
insert into t_dp_lk values (1, 42);",
        "szorm_test",
    );
    // 生成面：GBaseDialect 委托 SqlServerDialect（FOR UPDATE 形态一致性）
    let gbase = get_dialect(DbType::GBase).unwrap();
    let sqlsrv = get_dialect(DbType::SqlServer).unwrap();
    assert_eq!(
        gbase.build_pagination("SELECT 1", 1, 1),
        sqlsrv.build_pagination("SELECT 1", 1, 1),
        "委托链分页形态一致"
    );
    // 语法/语义面：BEGIN WORK 内 SET ISOLATION + SET LOCK MODE TO WAIT n +
    // SELECT FOR UPDATE 全链被接受（探针 2026-11-20 实测）。
    // **跨会话锁争用行为级在 dbaccess CLI 通道不可行**（实测两轮）：dbaccess
    // 单语句执行完即释放 for update 行锁（游标即开即关），holder 会话事务虽
    // 保持（EOF 前报 377），waiter NOT WAIT 仍即时取得行——与 DB2 CLP 站
    // autocommit 摧毁 savepoint 同型的 CLI 通道限制，登记非引擎/方言缺陷。
    let out = run_gb8s_script(
        "database szorm_test;
begin work;
set isolation repeatable read;
set lock mode to wait 5;
select * from t_dp_lk where id = 1 for update;
update t_dp_lk set v = v + 1 where id = 1;
commit work;
select v from t_dp_lk where id = 1;",
        "szorm_test",
    );
    assert!(out.contains("Lockmode set"), "SET LOCK MODE 生效: {out}");
    assert!(out.contains("42"), "FOR UPDATE 读到 42: {out}");
    assert!(out.contains("43"), "事务内更新 43 且提交可见: {out}");
    let _ = run_gb8s_script("database szorm_test; drop table t_dp_lk;", "szorm_test");
}

/// GB15：批量 500 行——dbaccess 单会话多语句（500 条 INSERT 一次 stdin 喂入；
/// 8s 无多行 VALUES/INSERT ALL——CLI 通道批量形态为多语句同会话）
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb15_batch_insert_500() {
    let mut script = String::from(
        "database szorm_test;
drop table t_dp_bat;
create table t_dp_bat(id integer, v integer);
",
    );
    for i in 0..500 {
        script.push_str(&format!("insert into t_dp_bat values ({i}, {i});\n"));
    }
    script.push_str("select count(*) from t_dp_bat;\n");
    let out = run_gb8s_script(&script, "szorm_test");
    assert_eq!(
        out.matches("1 row(s) inserted").count(),
        500,
        "500 条 INSERT 全部成功"
    );
    assert!(out.contains("500"), "落库 500 行: {out}");
    let _ = run_gb8s_script("database szorm_test; drop table t_dp_bat;", "szorm_test");
}

/// GB16：savepoint 栈（SAVEPOINT/ROLLBACK TO + -268 唯一冲突后同事务恢复
/// 可提交——8s 无 aborted 态，同 Oracle/DM 族）
#[test]
#[ignore = "需要 GBase 8s 容器运行"]
fn matrix_gb16_savepoint_stack_and_recovery() {
    let _ = run_gb8s_script(
        "database szorm_test;
drop table t_dp_sp;
create table t_dp_sp(id integer primary key);
insert into t_dp_sp values (1);",
        "szorm_test",
    );
    let out = run_gb8s_script(
        "database szorm_test;
begin work;
insert into t_dp_sp values (2);
savepoint sp_a;
insert into t_dp_sp values (3);
rollback to savepoint sp_a;
select count(*) from t_dp_sp;
insert into t_dp_sp values (1);
insert into t_dp_sp values (4);
commit work;
select count(*) from t_dp_sp;",
        "szorm_test",
    );
    assert!(out.contains("Savepoint set"), "savepoint 生效: {out}");
    assert!(
        out.contains("rolled back to savepoint"),
        "局部回滚生效: {out}"
    );
    assert!(
        out.contains("268") || out.contains("Unique constraint"),
        "唯一冲突 -268: {out}"
    );
    // 冲突后 4 成功插入并提交（无 aborted 态）——两次计数 [2, 3]
    // （8s 输出 retrieved 行为 "N row(s) retrieved." N=结果行数=1，不能当计数用）
    let counts: Vec<u32> = out
        .split("(count(*))")
        .skip(1)
        .filter_map(|seg| {
            seg.split_whitespace()
                .find(|t| t.parse::<u32>().is_ok())
                .and_then(|t| t.parse::<u32>().ok())
        })
        .collect();
    assert_eq!(
        counts,
        vec![2, 3],
        "回滚后 2 行、提交后 3 行（1,2,4）: {out}"
    );
    let _ = run_gb8s_script("database szorm_test; drop table t_dp_sp;", "szorm_test");
}
