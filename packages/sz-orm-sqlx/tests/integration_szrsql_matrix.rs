//! szrsql 全功能矩阵 × PG18 差分集成测试（v10.13.x 矩阵差分评测新增）
//!
//! 载荷为 2026-11-09 矩阵差分评测（docs/assessment/2026-11-09-szrsql-matrix-differential.md）
//! 中 szrsql 与 PG18 **行为一致** 的能力块；差分发现的上游缺陷项以
//! `#[ignore = "szrsql 上游 <缺陷>"]` 留档（详见报告 bug 清单）。
//!
//! 运行：cargo test -p sz-orm-sqlx --test integration_szrsql_matrix -- --ignored
//! 凭据经环境变量 `SZ_ORM_SZRSQL_URL` 注入（默认本机 trust 6543）。

use std::sync::Arc;

use sz_orm_core::{Connection, Pool, PoolConfigBuilder, Value};
use sz_orm_sqlx::{PgPoolHandle, SqlxPgConnectionFactory};

/// 默认 szrsql 连接 URL；`SZ_ORM_SZRSQL_URL` 覆盖。
const SZRSQL_URL_DEFAULT: &str = "szrsql://postgres:trust@127.0.0.1:6543/postgres";

fn szrsql_url() -> String {
    std::env::var("SZ_ORM_SZRSQL_URL").unwrap_or_else(|_| SZRSQL_URL_DEFAULT.to_string())
}

async fn try_pool() -> Option<sz_orm_sqlx::AnyPool> {
    sz_orm_sqlx::AnyPool::connect(&szrsql_url()).await.ok()
}

fn unique_table(prefix: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}_{}_{}", prefix, pid, nanos % 1_000_000)
}

/// M1：QueryBuilder 同型 SQL（group/having/NULL 排序/join/subquery/union）在 szrsql 执行
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m1_querybuilder_shape_sql() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m1");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, cat TEXT, val INT, note TEXT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {table} VALUES (1,'a',10,NULL),(2,'a',20,'x'),(3,'b',NULL,'y'),(4,'b',40,NULL),(5,'c',50,'x'),(6,NULL,60,'y')"
    ))
    .await
    .unwrap();

    // 聚合 + HAVING + NULLS LAST（与 PG18 对拍一致，评测 Q1）
    let rows = conn
        .query(&format!(
            "SELECT cat, count(*), sum(val) FROM {table} GROUP BY cat HAVING count(*) > 1 ORDER BY cat NULLS LAST"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2, "group/having 应返回 2 组（a/b）");

    // LEFT JOIN + 子查询
    let rows = conn
        .query(&format!(
            "SELECT a.id FROM {table} a LEFT JOIN {table} b ON a.cat = b.cat AND b.val > 20 WHERE a.val > (SELECT avg(val) FROM {table}) ORDER BY a.id"
        ))
        .await
        .unwrap();
    assert!(!rows.is_empty(), "LEFT JOIN + 子查询应返回行");

    // UNION
    let rows = conn
        .query(&format!(
            "SELECT cat FROM {table} WHERE val < 25 UNION SELECT cat FROM {table} WHERE val > 45 ORDER BY cat NULLS LAST"
        ))
        .await
        .unwrap();
    assert!(!rows.is_empty());

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M2：表达式层（ILIKE/DISTINCT ON/CAST/字符串函数/coalesce/greatest）
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m2_expression_layer() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m2");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, cat TEXT, val INT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {table} VALUES (1,'Abc',10),(2,'abd',20),(3,NULL,30)"
    ))
    .await
    .unwrap();

    // ILIKE（PG 特化分支）
    let rows = conn
        .query(&format!(
            "SELECT id FROM {table} WHERE cat ILIKE 'AB%' ORDER BY id"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2, "ILIKE 'AB%' 应命中 Abc/abd");

    // DISTINCT ON
    let rows = conn
        .query(&format!(
            "SELECT DISTINCT ON (cat) id, cat FROM {table} WHERE cat IS NOT NULL ORDER BY cat, id"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2, "DISTINCT ON(cat) 应返回 2 组");

    // CAST + 字符串函数 + coalesce/greatest
    let rows = conn
        .query(&format!(
            "SELECT id, CAST(val AS TEXT) AS s, upper(coalesce(cat,'z')) AS u, greatest(val, 15) AS g FROM {table} ORDER BY id"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M3：DDL 变体（IF NOT EXISTS/部分索引/表达式索引/COMMENT/ALTER）
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m3_ddl_variants() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m3");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, name TEXT NOT NULL, age INT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!("CREATE INDEX idx_{table}_name ON {table} (name)"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE INDEX idx_{table}_partial ON {table} (age) WHERE age > 18"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "CREATE INDEX idx_{table}_expr ON {table} (upper(name))"
    ))
    .await
    .unwrap();
    conn.execute(&format!("COMMENT ON TABLE {table} IS 'matrix test'"))
        .await
        .unwrap();
    conn.execute(&format!("ALTER TABLE {table} ADD COLUMN extra TEXT"))
        .await
        .unwrap();
    conn.execute(&format!(
        "ALTER TABLE {table} ALTER COLUMN age SET DEFAULT 0"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_{table}_name ON {table} (name)"
    ))
    .await
    .unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M3b：savepoint 栈（sz-orm 8 层嵌套语义的子集验证：两层 ROLLBACK TO）
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m3b_savepoint_stack() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m3b");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {table} (id INT PRIMARY KEY)"))
        .await
        .unwrap();

    conn.begin_transaction().await.unwrap();
    conn.execute(&format!("INSERT INTO {table} VALUES (1)"))
        .await
        .unwrap();
    conn.execute("SAVEPOINT sp1").await.unwrap();
    conn.execute(&format!("INSERT INTO {table} VALUES (2)"))
        .await
        .unwrap();
    conn.execute("ROLLBACK TO SAVEPOINT sp1").await.unwrap();
    conn.commit().await.unwrap();

    let rows = conn
        .query(&format!("SELECT id FROM {table}"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "ROLLBACK TO sp1 后应只剩 1 行");

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M5：DISCARD ALL / RESET ALL —— 上游分项处置（2026-11-10→11-11）：
/// - DISCARD ALL/SEQUENCES/PLANS/TEMP：上游已修复（0d16260c），此处断言通过
/// - RESET [ALL|name]：上游已于 239e1502 实现（会话 GUC 复位）；本测试
///   最初留档为"次要上游缺口"（PG 族 session_reset_sql = DISCARD ALL，不依赖
///   RESET），2026-11-11 用户确认该缺口实际已于上游闭环、早前复测系旧二进制
///   （16:29 前构建，见 szrsql eafd3e80 回执），故恢复正断言。
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m5_discard_reset() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    // DISCARD 各族已修复
    conn.execute("DISCARD ALL").await.unwrap();
    conn.execute("DISCARD SEQUENCES").await.unwrap();
    conn.execute("DISCARD PLANS").await.unwrap();
    conn.execute("DISCARD TEMP").await.unwrap();
    // RESET ALL 复位全部会话 GUC（上游 239e1502 实现 → LogicalPlan::Reset{name:None}）
    conn.execute("RESET ALL").await.unwrap();
    // RESET <单段 GUC> 复位单个会话变量
    conn.execute("SET application_name = 'sz-orm-test'")
        .await
        .unwrap();
    conn.execute("RESET application_name").await.unwrap();
    let rows = conn
        .query("SELECT current_setting('application_name')")
        .await
        .unwrap();
    let val = match rows[0].get("current_setting") {
        Some(sz_orm_core::Value::String(s)) => s.as_str(),
        _ => "",
    };
    // RESET 后 application_name 复位到缺省值（空串）
    assert_eq!(val, "", "RESET application_name 后应复位到缺省值");
}

/// M6：批量 1000 行 INSERT + 游标（DECLARE/FETCH）
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m6_batch_and_cursor() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m6");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, s TEXT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {table} SELECT g, 'row' || g FROM generate_series(1, 1000) g"
    ))
    .await
    .unwrap();
    let rows = conn
        .query(&format!("SELECT count(*) FROM {table}"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);

    // 游标流式读
    conn.begin_transaction().await.unwrap();
    conn.execute(&format!(
        "DECLARE mx_cur CURSOR FOR SELECT id FROM {table} ORDER BY id LIMIT 5"
    ))
    .await
    .unwrap();
    let rows = conn.query("FETCH 3 FROM mx_cur").await.unwrap();
    assert_eq!(rows.len(), 3, "FETCH 3 应返回 3 行");
    let rows = conn.query("FETCH 2 FROM mx_cur").await.unwrap();
    assert_eq!(rows.len(), 2, "续 FETCH 2 应返回 2 行");
    conn.execute("CLOSE mx_cur").await.unwrap();
    conn.commit().await.unwrap();

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M7：SET 会话变量 + 错误后连接恢复（连接池健康检查依赖）
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m7_session_and_error_recovery() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m7");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {table} (id INT PRIMARY KEY)"))
        .await
        .unwrap();
    conn.execute(&format!("INSERT INTO {table} VALUES (1)"))
        .await
        .unwrap();

    // 语句级错误后同一连接继续可用（池故障剔除不误杀）
    let dup = conn
        .execute(&format!("INSERT INTO {table} VALUES (1)"))
        .await;
    assert!(dup.is_err(), "重复主键应报错");
    let n = conn
        .execute(&format!("INSERT INTO {table} VALUES (2)"))
        .await
        .unwrap();
    assert_eq!(n, 1, "错误后连接应继续可用");

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M8：RETURNING 全家 + lastval 缺口留档
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m8_returning() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m8");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id BIGSERIAL PRIMARY KEY, v TEXT)"
    ))
    .await
    .unwrap();

    let rows = conn
        .query(&format!(
            "INSERT INTO {table} (v) VALUES ('a') RETURNING id"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "INSERT..RETURNING 应回填主键");

    let rows = conn
        .query(&format!(
            "UPDATE {table} SET v = 'b' WHERE id = 1 RETURNING id, v"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "UPDATE..RETURNING 应返回 1 行");

    let rows = conn
        .query(&format!("DELETE FROM {table} WHERE id = 1 RETURNING id"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "DELETE..RETURNING 应返回 1 行");

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M8b：lastval() —— 上批留档项；上游 UP-5 已修复（df878ad5），现按 PG 语义
/// 验证正序用法（先 nextval 触碰序列再 lastval，未触碰即调 lastval 与 PG 一样
/// 报 currval/lastval not yet defined——本测试验证合法路径而非留档失败）。
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m8b_lastval() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m8b");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id BIGSERIAL PRIMARY KEY, v TEXT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!("INSERT INTO {table} (v) VALUES ('a')"))
        .await
        .unwrap();
    // 序列已被 INSERT 触碰 → lastval 合法且应返回刚插入行的序列值
    let rows = conn.query("SELECT lastval()").await.unwrap();
    assert!(!rows.is_empty(), "INSERT 后 lastval() 应返回值");
    assert_eq!(
        rows.len(),
        1,
        "lastval() 应返回 1 行（BIGSERIAL 序列已被 INSERT 触碰）"
    );
    // 未触碰序列前 lastval 报错也应与 PG 一致（新连接上先调 lastval）
    let mut conn2 = pool.create().await.unwrap();
    let err = conn2.query("SELECT lastval()").await;
    assert!(
        err.is_err(),
        "未触碰序列时 lastval() 应报错（与 PG lastval is not yet defined 一致）"
    );
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M9：IS NOT DISTINCT FROM —— 上游 P0 缺陷已修复（szrsql 侧差分验证 + 2026-11-10
/// sz-orm 侧真连复验通过），恢复正常回归面。
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m9_is_distinct_from() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m9");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {table} (id INT PRIMARY KEY, v INT)"))
        .await
        .unwrap();
    conn.execute(&format!("INSERT INTO {table} VALUES (1, 10), (2, NULL)"))
        .await
        .unwrap();
    let rows = conn
        .query(&format!(
            "SELECT id FROM {table} WHERE v IS NOT DISTINCT FROM 10"
        ))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "IS NOT DISTINCT FROM 应 NULL 安全命中 1 行");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M9b：参数化查询 + 大参数个数（60 参数上限探针，差分一致项沉淀）
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m9b_many_params() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let placeholders: Vec<String> = (1..=60).map(|i| format!("${i}")).collect();
    let sql = format!("SELECT {}", placeholders.join(" || '::' || "));
    let params: Vec<Value> = (1..=60).map(|i| Value::I64(i as i64)).collect();
    let rows = conn.query_with_params(&sql, &params).await.unwrap();
    assert_eq!(rows.len(), 1, "60 参数拼接查询应返回 1 行");
}

/// M9c：保留字/Unicode 标识符（加引号）——差分一致项沉淀
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m9c_quoted_identifiers() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    // 保留字表名/列名（加引号）
    conn.execute("DROP TABLE IF EXISTS \"order\"")
        .await
        .unwrap();
    conn.execute("CREATE TABLE \"order\" (\"select\" INT PRIMARY KEY)")
        .await
        .unwrap();
    conn.execute("INSERT INTO \"order\" (\"select\") VALUES (1)")
        .await
        .unwrap();
    let rows = conn
        .query("SELECT \"select\" FROM \"order\" WHERE \"select\" = 1")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);

    // Unicode 标识符
    conn.execute("DROP TABLE IF EXISTS 表_测试").await.unwrap();
    conn.execute("CREATE TABLE 表_测试 (标识符 INT PRIMARY KEY, 值 TEXT)")
        .await
        .unwrap();
    let n = conn
        .execute_with_params(
            "INSERT INTO 表_测试 (标识符, 值) VALUES ($1, $2)",
            &[Value::I64(1), Value::String("值内容".into())],
        )
        .await
        .unwrap();
    assert_eq!(n, 1);
    let rows = conn
        .query("SELECT 值 FROM 表_测试 WHERE 标识符 = 1")
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);

    conn.execute("DROP TABLE IF EXISTS 表_测试").await.unwrap();
    conn.execute("DROP TABLE IF EXISTS \"order\"")
        .await
        .unwrap();
}

/// M9d：三值 NULL 边界（= NULL 恒空 / NOT (val>10) 不含 NULL 行 / 聚合空集 NULL）——差分一致项沉淀
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m9d_three_valued_null() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let table = unique_table("mx_m9d");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, val INT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!("INSERT INTO {table} VALUES (1, 10), (2, NULL)"))
        .await
        .unwrap();

    // = NULL 恒空
    let rows = conn
        .query_with_params(
            &format!("SELECT id FROM {table} WHERE val = $1"),
            &[Value::Null],
        )
        .await
        .unwrap();
    assert!(rows.is_empty(), "= NULL 应恒空");

    // NOT (val > 5) 不含 NULL 行
    let rows = conn
        .query(&format!(
            "SELECT id FROM {table} WHERE NOT (val > 5) ORDER BY id"
        ))
        .await
        .unwrap();
    assert!(rows.is_empty(), "NOT (val>5) 不应含 NULL 行");

    // 空集聚合返回 NULL 行
    let rows = conn
        .query(&format!("SELECT sum(val) FROM {table} WHERE id > 100"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "空集聚合应返回 1 行（NULL）");

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M4：隔离级别真语义 —— 上游缺陷已修复（szrsql 侧差分验证 + 2026-11-10
/// sz-orm 侧真连复验通过），恢复正常回归面。
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m4_repeatable_read_snapshot() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let pool = Arc::new(pool);
    let table = unique_table("mx_m4");
    {
        let mut conn = pool.create().await.unwrap();
        conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
            .await
            .unwrap();
        conn.execute(&format!("CREATE TABLE {table} (id INT PRIMARY KEY, v INT)"))
            .await
            .unwrap();
        conn.execute(&format!("INSERT INTO {table} VALUES (1, 100)"))
            .await
            .unwrap();
    }
    // 会话 A：REPEATABLE READ 读 → 会话 B 提交更新 → A 再读，两次应一致
    let mut a = pool.create().await.unwrap();
    a.execute("BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .await
        .unwrap();
    let rows = a
        .query(&format!("SELECT v FROM {table} WHERE id = 1"))
        .await
        .unwrap();
    let first = match rows[0].get("v") {
        Some(sz_orm_core::Value::I64(n)) => *n,
        _ => 0,
    };

    let pool_b = Arc::clone(&pool);
    let table_b = table.clone();
    let writer = tokio::spawn(async move {
        let mut b = pool_b.create().await.unwrap();
        b.execute(&format!("UPDATE {table_b} SET v = 200 WHERE id = 1"))
            .await
            .unwrap();
    });
    writer.await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let rows = a
        .query(&format!("SELECT v FROM {table} WHERE id = 1"))
        .await
        .unwrap();
    let second = match rows[0].get("v") {
        Some(sz_orm_core::Value::I64(n)) => *n,
        _ => 0,
    };
    a.execute("COMMIT").await.unwrap();
    assert_eq!(
        first, second,
        "REPEATABLE READ 下两次读应一致（PG RR 快照语义）"
    );
    let mut c = pool.create().await.unwrap();
    c.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// M5b：会话污染归还后的池路径稳定性验证 —— szrsql 2026-11-10 起 DISCARD ALL
/// 已支持（0d16260c），复位成功不再触发"关闭重建"容错分支；本载荷保留验证
/// 脏归还后池的租用/容量收敛正常。复位失败→连接关闭重建的容错语义由池
/// release 路径 Ok(Err) 分支保证（pool.rs），以 sz-orm 侧单元测试覆盖。
#[tokio::test]
#[ignore = "需要 szrsql 服务在 127.0.0.1:6543"]
async fn matrix_m5b_session_reset_failure_degrades_gracefully() {
    let url = szrsql_url();
    if try_pool().await.is_none() {
        eprintln!("skip: szrsql 未启动");
        return;
    }
    let pg_url = url.replacen("szrsql://", "postgres://", 1);
    let handle = Arc::new(PgPoolHandle::connect(&pg_url).await.unwrap());
    let factory = Arc::new(SqlxPgConnectionFactory::new(handle));
    let config = PoolConfigBuilder::new()
        .max_size(2)
        .min_idle(0)
        .acquire_timeout(10)
        .build()
        .unwrap();
    let pool = Pool::new(config, factory).unwrap();

    let table = unique_table("mx_m5b");
    // 1) 租用连接做会话级污染（SET 会话变量 → 脏标记）后归还，
    //    触发 release 路径的 DISCARD ALL → szrsql 解析失败 → 连接被关闭
    {
        let mut conn = pool.acquire().await.unwrap();
        conn.execute("SET application_name = 'm5b_probe'")
            .await
            .unwrap();
        conn.execute(&format!("CREATE TABLE IF NOT EXISTS {table} (id INT)"))
            .await
            .unwrap();
        pool.release(conn).await;
    }
    // 2) 再次租用：应拿到新建连接，正常工作；循环验证池稳定
    for i in 0..5u32 {
        let mut conn = pool.acquire().await.unwrap();
        let sql = format!("SELECT {i} AS n");
        let rows = conn.query(&sql).await.unwrap();
        assert_eq!(rows.len(), 1, "复位失败关闭连接后第 {i} 次租用应正常");
        pool.release(conn).await;
    }
    let status = pool.status().await;
    assert!(
        status.active <= 2,
        "DISCARD 失败关闭连接后池容量应收敛，active={}",
        status.active
    );
    let mut conn = pool.acquire().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

// ============================================================================
// SZ 批（2026-11-13）：delegate 宏转发缺口修复（OC 批 dialect.rs:2147-2172）的
// SzRSQL 通道真连验证——SZ1~SZ3。M1~M9 既有载荷未覆盖 upsert/表选项/FK 三个
// OC 批新转发 API 在委托方言上的行为；本批补齐。
// ============================================================================

use sz_orm_core::dialect::{get_dialect, ColumnDef, ForeignKeyDef, TableOption};

/// SzRSQL 方言（委托 PG）：生成面 helper
fn szrsql_dialect() -> Box<dyn sz_orm_core::dialect::Dialect> {
    get_dialect(DbType2::Szrsql).expect("Szrsql 方言可用")
}

use sz_orm_core::DbType as DbType2;

/// SZ1：upsert 委托链——SzrsqlDialect.build_upsert_on_conflict 非 None（修复前
/// 落 trait 默认返回 None，build_batch_upsert_with_params 对 SzRSQL 不可用），
/// 渲染 PG 形态 ON CONFLICT..EXCLUDED，并真库执行行为级验证
#[tokio::test]
#[ignore = "需要 szrsql 运行（SZ_ORM_SZRSQL_URL 注入）"]
async fn matrix_sz1_delegate_upsert_forwarded() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let pool = Arc::new(pool);
    let d = szrsql_dialect();
    let table = unique_table("mx_sz1");

    // 生成面：委托 PG 的 EXCLUDED 渲染（修复前 None）
    let clause = d
        .build_upsert_on_conflict(&["id"], &["v"], &["id".to_string(), "v".to_string()])
        .expect("委托修复后 SzRSQL 支持 upsert 渲染");
    assert!(
        clause.contains("ON CONFLICT") && clause.contains("EXCLUDED"),
        "PG 形态渲染: {clause}"
    );

    let mut conn = pool.create().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!("CREATE TABLE {table} (id INT PRIMARY KEY, v INT)"))
        .await
        .unwrap();
    // 真库执行：upsert 插入 + 冲突更新
    conn.execute(&format!(
        "INSERT INTO {table} (id, v) VALUES (1, 10) {clause}"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {table} (id, v) VALUES (1, 99) {clause}"
    ))
    .await
    .unwrap();
    let rows = conn
        .query(&format!("SELECT v FROM {table} WHERE id = 1"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    // szrsql 数值列宽度不定（2026-11-27 tip 起 v 列报 INT4→Value::I32；
    // 旧 tip 报 INT8→Value::I64）——经 value_as_i64 多宽度统一解码
    assert_eq!(
        value_as_i64(rows[0].get("v")),
        99,
        "冲突更新生效（EXCLUDED 通道）"
    );
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// SZ2：表选项委托链——build_create_table_with_options 随 PG（修复前落 trait
/// 默认 render_table_options 空串=静默忽略）；PG 方言默认实现忽略选项（登记
/// 契约：PG 族无表选项渲染，产物与 build_create_table 一致）——本载荷验证
/// 「转发存在 + 产物合法可执行」，契约差异登记
#[tokio::test]
#[ignore = "需要 szrsql 运行"]
async fn matrix_sz2_delegate_table_options_forwarded() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let pool = Arc::new(pool);
    let d = szrsql_dialect();
    let table = unique_table("mx_sz2");
    let cols = vec![ColumnDef {
        name: "id".to_string(),
        sql_type: "INT".to_string(),
        nullable: false,
        default: None,
        auto_increment: false,
        primary_key: true,
    }];

    // 修复前：委托方言调用该方法与 build_create_table 等价（选项被静默忽略）——
    // 修复后经转发走 PG 的 render_table_options（PG 亦无表选项渲染，产物一致）
    let base = d.build_create_table(&table, &cols);
    let with_opts = d.build_create_table_with_options(
        &table,
        &cols,
        &[
            TableOption::Engine("InnoDB".to_string()),
            TableOption::Charset("utf8mb4".to_string()),
        ],
    );
    assert_eq!(
        base, with_opts,
        "PG 族契约：表选项忽略，产物与 base 一致（转发到位且不注入 MySQL 语法）"
    );
    let mut conn = pool.create().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&with_opts).await.expect("产物可执行");
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// SZ3：FK 动作委托链——build_add_foreign_key 随 PG（修复前走 trait 默认 ANSI）；
/// SzRSQL 对 ADD CONSTRAINT FK 的接受度真库验证（PG 语法族）
#[tokio::test]
#[ignore = "需要 szrsql 运行"]
async fn matrix_sz3_delegate_fk_forwarded() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let pool = Arc::new(pool);
    let d = szrsql_dialect();
    let parent = unique_table("mx_sz3_p");
    let child = unique_table("mx_sz3_c");
    let parent_cols = vec![ColumnDef {
        name: "id".to_string(),
        sql_type: "INT".to_string(),
        nullable: false,
        default: None,
        auto_increment: false,
        primary_key: true,
    }];
    let child_cols = vec![
        ColumnDef {
            name: "id".to_string(),
            sql_type: "INT".to_string(),
            nullable: false,
            default: None,
            auto_increment: false,
            primary_key: true,
        },
        ColumnDef {
            name: "pid".to_string(),
            sql_type: "INT".to_string(),
            nullable: true,
            default: None,
            auto_increment: false,
            primary_key: false,
        },
    ];

    let mut conn = pool.create().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {child}"))
        .await
        .ok();
    conn.execute(&format!("DROP TABLE IF EXISTS {parent}"))
        .await
        .ok();
    conn.execute(&d.build_create_table(&parent, &parent_cols))
        .await
        .expect("parent create");
    conn.execute(&d.build_create_table(&child, &child_cols))
        .await
        .expect("child create");

    // 生成面：委托 PG 的 FK DDL（约束名 quote + ON DELETE CASCADE 白名单校验）
    let fk = ForeignKeyDef {
        columns: vec!["pid".to_string()],
        reference_table: parent.clone(),
        reference_columns: vec!["id".to_string()],
        on_delete: Some("CASCADE".to_string()),
        on_update: None,
    };
    let ddl = d.build_add_foreign_key(&child, &fk).expect("FK DDL 生成");
    assert!(
        ddl.contains("\"pid\"") && ddl.contains("CASCADE"),
        "形态: {ddl}"
    );
    conn.execute(&ddl).await.expect("ADD CONSTRAINT FK 被接受");

    // 行为级：CASCADE 生效（删父行 → 子行级联消失）
    conn.execute(&format!("INSERT INTO {parent} (id) VALUES (1)"))
        .await
        .unwrap();
    conn.execute(&format!("INSERT INTO {child} (id, pid) VALUES (10, 1)"))
        .await
        .unwrap();
    conn.execute(&format!("DELETE FROM {parent} WHERE id = 1"))
        .await
        .unwrap();
    let rows = conn
        .query(&format!("SELECT id FROM {child} WHERE pid = 1"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 0, "ON DELETE CASCADE 级联生效");

    conn.execute(&format!("DROP TABLE IF EXISTS {child}"))
        .await
        .ok();
    conn.execute(&format!("DROP TABLE IF EXISTS {parent}"))
        .await
        .ok();
}

// ============================================================================
// SZ4~SZ5：边界能力对称补验（2026-11-14 增量）——MY10(B4)/PG6 CTE builder 与
// PG7 FTS 生成面在 szrsql 通道的真连钉死（「委托族自动惠及」对 szrsql 的落地证据）
// ============================================================================

use std::collections::HashMap;

use sz_orm_core::{Model, ModelExt, QueryBuilder};

struct SzDummyModel;
impl Model for SzDummyModel {
    type PrimaryKey = i64;
    fn table_name() -> &'static str {
        "dummy"
    }
    fn pk(&self) -> Self::PrimaryKey {
        0
    }
    fn set_pk(&mut self, _pk: Self::PrimaryKey) {}
}
impl ModelExt for SzDummyModel {
    fn columns() -> Vec<&'static str> {
        vec!["id", "name", "value"]
    }
    fn fillable() -> Vec<&'static str> {
        vec!["name", "value"]
    }
    fn guarded() -> Vec<&'static str> {
        vec!["id"]
    }
    fn hidden() -> Vec<&'static str> {
        vec![]
    }
    fn relations() -> HashMap<&'static str, sz_orm_core::Relation> {
        HashMap::new()
    }
    fn fill(&mut self, _data: HashMap<String, Value>) {}
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({})
    }
}

/// SZ4：CTE builder 委托链——with_cte / with_recursive_cte 经 SzrsqlDialect
/// （PG 族委托）真库执行：非递归半连接（CTE 参数先于主查询参数）+ 递归计数。
/// MY10(B4)/PG6 的 szrsql 通道对称验证——此前仅 PG 侧验证，本测试钉死 szrsql 通道。
#[tokio::test]
#[ignore = "需要 szrsql 运行（SZ_ORM_SZRSQL_URL 注入）"]
async fn matrix_sz4_cte_builder_forwarded() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let pool = Arc::new(pool);
    let table = unique_table("mx_sz4");

    let mut conn = pool.create().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, name TEXT, v INT)"
    ))
    .await
    .unwrap();
    conn.execute(&format!(
        "INSERT INTO {table} (id, name, v) VALUES (1, 'a', 1), (2, 'b', 2), (3, 'c', 3)"
    ))
    .await
    .unwrap();

    // 非递归：WITH kids AS (SELECT ...) 主查询 FROM kids 计数
    let kids_sql = format!("SELECT \"id\" FROM \"{table}\" WHERE \"v\" > ?");
    let (sql, params) = QueryBuilder::<SzDummyModel>::new(szrsql_dialect())
        .table("kids")
        .with_cte("kids", kids_sql, vec![Value::I64(1)])
        .expect("with_cte 委托链可用")
        .select_expr(vec!["count(*)"])
        .build_select_with_params();
    assert!(
        sql.starts_with("WITH "),
        "CTE 前缀应渲染（委托 PG 族）：{sql}"
    );
    assert_eq!(
        params,
        vec![Value::I64(1)],
        "CTE 参数应先于主查询参数（MY10 绑定序契约）"
    );
    // 上游缺陷留档（2026-11-27 复测发现，tip e8aeda04c）：CTE + $1 绑参经扩展
    // 协议（sqlx/裸 socket 均复现，匿名/命名/带 OID/Describe/cast 全形态）报
    // M1 guard "no parameter $1 in this plan"——substitute_parameters_in_plan
    // 的 With 节点覆盖在扩展协议 plan 缓存路径漏替（简单协议字面量正常；
    // psycopg2 探针不可作对照——其 mogrify 内联参数从未走绑参）。断言保持
    // PG 正确语义，当前预期 FAILED 直至上游修复。
    let result = conn.query_with_params(&sql, &params).await;
    if result.is_ok() {
        // 上游修复后自动转正：断言 PG 语义
        let rows = result.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            value_as_i64(rows[0].get("count")),
            2,
            "CTE 过滤 v>1 应命中 2 行"
        );
    } else {
        panic!(
            "CTE+绑参扩展协议仍触发 M1 guard（上游缺陷留档中）: {:?}",
            result.unwrap_err()
        );
    }

    // 递归：WITH RECURSIVE seq AS (锚 UNION ALL 递归) 计数 1..=5（主查询 FROM seq）
    let seq_sql = "SELECT 1 AS n UNION ALL SELECT n+1 FROM seq WHERE n < 5";
    let (sql2, params2) = QueryBuilder::<SzDummyModel>::new(szrsql_dialect())
        .table("seq")
        .with_recursive_cte("seq", seq_sql, vec![])
        .expect("with_recursive_cte 委托链可用")
        .select_expr(vec!["count(*)"])
        .build_select_with_params();
    assert!(sql2.contains("WITH RECURSIVE"), "递归 CTE 前缀：{sql2}");
    assert!(params2.is_empty(), "递归 CTE 无参数");
    let rows2 = conn.query(&sql2).await.unwrap();
    assert_eq!(rows2.len(), 1);
    assert_eq!(
        value_as_i64(rows2[0].get("count")),
        5,
        "递归 CTE 1..5 应计 5 行"
    );

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

/// SZ5：FTS 生成面委托链——full_text_search（PG 族 to_tsvector @@ to_tsquery，
/// 列名 quote 由 G-OR9 家族横向修复保证）真库执行命中；to_tsquery 操作符透传。
#[tokio::test]
#[ignore = "需要 szrsql 运行（SZ_ORM_SZRSQL_URL 注入）"]
async fn matrix_sz5_fts_to_tsquery_forwarded() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let pool = Arc::new(pool);
    let table = unique_table("mx_sz5");
    let d = szrsql_dialect();

    let mut conn = pool.create().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {table} (id INT PRIMARY KEY, \"titleText\" TEXT NOT NULL)"
    ))
    .await
    .unwrap();
    // id 显式提供：PG 语义对无默认值的 PK 列缺省 INSERT 报 23502（2026-11-25
    // szrsql master 15cdf46bd 起与 PG 对齐严格拒绝；旧版宽松自动补 id）。
    // 实测该非法 INSERT 的错误状态会污染服务器端共享缓存，连带 M4/SZ1/SZ4
    // 假失败——修正后套件 23/23 稳定（psycopg2 探针证 23502 与 PG18 一致）。
    conn.execute(&format!(
        "INSERT INTO {table} (id, \"titleText\") VALUES (1, 'quick brown fox'),(2, 'lazy dog')"
    ))
    .await
    .unwrap();

    // 混合大小写列名 quote 往返（G-OR9 家族）+ 真库命中
    let expr = d.full_text_search(&["titleText"], "fox");
    assert!(
        expr.contains("\"titleText\""),
        "FTS 列应 quote（G-OR9 家族修复）：{expr}"
    );
    let s = format!("SELECT count(*) AS c FROM {table} WHERE {expr}");
    let rows = conn.query(&s).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        value_as_i64(rows[0].get("c")),
        1,
        "to_tsvector @@ to_tsquery('fox') 应命中 1 行"
    );

    // to_tsquery 操作符透传（'quick & fox'）
    let expr2 = d.full_text_search(&["titleText"], "quick & fox");
    let s2 = format!("SELECT count(*) AS c FROM {table} WHERE {expr2}");
    let rows2 = conn.query(&s2).await.unwrap();
    assert_eq!(rows2.len(), 1);
    assert_eq!(
        value_as_i64(rows2[0].get("c")),
        1,
        "to_tsquery 操作符 '&' 应生效"
    );

    conn.execute(&format!("DROP TABLE IF EXISTS {table}"))
        .await
        .unwrap();
}

// ============================================================================
// 深度差分补齐 SZ11~SZ13（2026-11-20，对齐全队列六块深度模板）
// M4（RR 快照）/ M3b（savepoint 栈）/ M6（批量）已覆盖其余三块；
// 本批补 JOIN 全族 / 子查询+UNION / 锁行为 三块（PG 语义族同载荷）。
// ============================================================================

/// 深度差分批：szrsql 数值列宽度不定（I64/I32/I16 均可能）——统一解码
fn value_as_i64(v: Option<&sz_orm_core::Value>) -> i64 {
    match v {
        Some(sz_orm_core::Value::I64(n)) => *n,
        Some(sz_orm_core::Value::I32(n)) => *n as i64,
        Some(sz_orm_core::Value::I16(n)) => *n as i64,
        Some(sz_orm_core::Value::U32(n)) => *n as i64,
        _ => i64::MIN, // 哨兵：解码失败可见化
    }
}

/// SZ11：JOIN 全族（INNER=3 / LEFT COUNT C=0 / RIGHT=4 孤儿 NULL）
#[tokio::test]
#[ignore = "需要 szrsql 服务"]
async fn matrix_sz11_join_family() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let u = unique_table("sz11u");
    let o = unique_table("sz11o");
    conn.execute(&format!("DROP TABLE IF EXISTS {u}"))
        .await
        .unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {o}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {u} (id INT PRIMARY KEY, name TEXT NOT NULL)"
    ))
    .await
    .expect("create users");
    conn.execute(&format!(
        "CREATE TABLE {o} (id INT PRIMARY KEY, uid INT, amt NUMERIC(10,2) NOT NULL)"
    ))
    .await
    .expect("create orders");
    for (i, name) in [(1, "alice"), (2, "bob"), (3, "carol")] {
        conn.execute(&format!("INSERT INTO {u} VALUES ({i}, '{name}')"))
            .await
            .expect("seed user");
    }
    for (i, uid, amt) in [
        (1, 1, "10.50"),
        (2, 1, "20.00"),
        (3, 2, "5.25"),
        (4, 99, "1.00"),
    ] {
        conn.execute(&format!("INSERT INTO {o} VALUES ({i}, {uid}, {amt})"))
            .await
            .expect("seed order");
    }
    // INNER JOIN：3 行（孤儿订单不出现）
    let rows = conn
        .query(&format!(
            "SELECT u.name, o.amt::TEXT FROM {u} u INNER JOIN {o} o ON u.id = o.uid ORDER BY o.id"
        ))
        .await
        .expect("inner join");
    assert_eq!(rows.len(), 3, "INNER JOIN 行数（孤儿订单不出现）");
    // LEFT JOIN：carol COUNT=0
    let rows = conn
        .query(&format!(
            "SELECT u.name, COUNT(o.id)::BIGINT AS cnt FROM {u} u LEFT JOIN {o} o ON u.id = o.uid GROUP BY u.name ORDER BY u.name"
        ))
        .await
        .expect("left join");
    assert_eq!(rows.len(), 3, "LEFT 保左表全行");
    let mut carol_cnt = -1i64;
    for row in &rows {
        let name = match row.get("name") {
            Some(sz_orm_core::Value::String(n)) => n.clone(),
            _ => String::new(),
        };
        if name == "carol" {
            carol_cnt = value_as_i64(row.get("cnt"));
        }
    }
    // 上游缺陷已修复（2026-11-21 szrsql 53607d467：扩展协议参数替换全量递归
    // 补齐 + DROP TABLE 同步失效 fast_path_table_cache；同日 sz-orm 侧 master tip
    // 6ed44c94f 隔离 worktree 重建真连复验，套件 23/23 全绿）：
    // 历史——2026-11-20 深度差分补深发现 LEFT JOIN 无匹配行的 COUNT(o.id) 返回 1
    // （NULL 行被计入计数，等价 COUNT(*) 语义），与 ClickHouse defaultValue 填充同型。
    assert_eq!(
        carol_cnt, 0,
        "无订单用户计数 0（PG LEFT JOIN + COUNT 语义）"
    );
    // RIGHT JOIN：4 行；孤儿订单 name NULL
    let rows = conn
        .query(&format!(
            "SELECT u.name, o.id FROM {u} u RIGHT JOIN {o} o ON u.id = o.uid ORDER BY o.id"
        ))
        .await
        .expect("right join");
    assert_eq!(rows.len(), 4, "RIGHT 4 行（含孤儿）");
    conn.execute(&format!("DROP TABLE IF EXISTS {o}"))
        .await
        .ok();
    conn.execute(&format!("DROP TABLE IF EXISTS {u}"))
        .await
        .ok();
}

/// SZ12：子查询家族（标量/EXISTS 关联）+ UNION 去重 vs UNION ALL 保重
#[tokio::test]
#[ignore = "需要 szrsql 服务"]
async fn matrix_sz12_subquery_and_union() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let mut conn = pool.create().await.unwrap();
    let t = unique_table("sz12");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    conn.execute(&format!(
        "CREATE TABLE {t} (id INT PRIMARY KEY, grp INT, v INT)"
    ))
    .await
    .expect("create t");
    for (i, grp, v) in [(1, 1, 10), (2, 1, 20), (3, 2, 30), (4, 2, 40), (5, 3, 50)] {
        conn.execute(&format!("INSERT INTO {t} VALUES ({i}, {grp}, {v})"))
            .await
            .expect("seed t");
    }
    // 标量子查询：v > 均值 30 → [4,5]
    let rows = conn
        .query(&format!(
            "SELECT id FROM {t} WHERE v > (SELECT AVG(v) FROM {t}) ORDER BY id"
        ))
        .await
        .expect("scalar subquery");
    let ids: Vec<i64> = rows.iter().map(|r| value_as_i64(r.get("id"))).collect();
    assert_eq!(ids, vec![4, 5], "标量子查询均值过滤");
    // EXISTS 关联：grp 内存在更大 v → [1,3]
    let rows = conn
        .query(&format!(
            "SELECT a.id FROM {t} a WHERE EXISTS (SELECT 1 FROM {t} b WHERE b.grp = a.grp AND b.v > a.v) ORDER BY a.id"
        ))
        .await
        .expect("exists");
    let ids: Vec<i64> = rows.iter().map(|r| value_as_i64(r.get("id"))).collect();
    assert_eq!(ids, vec![1, 3], "EXISTS 关联子查询");
    // UNION 去重=2 vs UNION ALL=6
    let rows = conn
        .query(&format!(
            "SELECT COUNT(*)::BIGINT AS c FROM (SELECT grp FROM {t} WHERE id <= 2 UNION SELECT grp FROM {t} WHERE id <= 4) x"
        ))
        .await
        .expect("union count");
    let c1 = value_as_i64(rows[0].get("c"));
    assert_eq!(c1, 2, "UNION 去重 2");
    let rows = conn
        .query(&format!(
            "SELECT COUNT(*)::BIGINT AS c FROM (SELECT grp FROM {t} WHERE id <= 2 UNION ALL SELECT grp FROM {t} WHERE id <= 4) x"
        ))
        .await
        .expect("union all count");
    let c2 = value_as_i64(rows[0].get("c"));
    assert_eq!(c2, 6, "UNION ALL 保重 6");
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .ok();
}

/// SZ13：锁行为——FOR UPDATE + lock_timeout（PG 语义族语句级超时 55P03）
#[tokio::test]
#[ignore = "需要 szrsql 服务"]
async fn matrix_sz13_for_update_and_lock_timeout() {
    let Some(pool) = try_pool().await else {
        eprintln!("skip: szrsql 未启动");
        return;
    };
    let t = unique_table("sz13");
    {
        let mut conn = pool.create().await.unwrap();
        conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
            .await
            .unwrap();
        conn.execute(&format!("CREATE TABLE {t} (id INT PRIMARY KEY, v INT)"))
            .await
            .unwrap();
        conn.execute(&format!("INSERT INTO {t} VALUES (1, 42)"))
            .await
            .unwrap();
    }
    // 会话 A：BEGIN + FOR UPDATE 锁行（手工 SQL 事务——M4 同型）
    let mut a = pool.create().await.unwrap();
    a.execute("BEGIN").await.unwrap();
    a.query(&format!("SELECT v FROM {t} WHERE id = 1 FOR UPDATE"))
        .await
        .expect("lock row");
    // 会话 B：SET LOCAL lock_timeout='300ms' + FOR UPDATE → 55P03
    let mut b = pool.create().await.unwrap();
    b.execute("BEGIN").await.unwrap();
    b.execute("SET LOCAL lock_timeout = '300ms'").await.unwrap();
    let res = b
        .query(&format!("SELECT v FROM {t} WHERE id = 1 FOR UPDATE"))
        .await;
    // 上游缺陷留档（2026-11-27 复测发现，tip e8aeda04c）：lock_timeout 失效——
    // A 锁行后 B 带超时的 FOR UPDATE 不报 55P03 反而返回空集（psycopg2 复刻确认；
    // NOWAIT 形态 55P03 正常对照，锁本体有效，仅 lock_timeout GUC 未接线到锁等待）。
    // 断言保持 PG 正确语义，当前预期 FAILED 直至上游修复。
    assert!(
        res.is_err(),
        "lock_timeout 应报错（上游缺陷留档中，现为 {:?}）",
        res.map(|r| r.len())
    );
    b.execute("ROLLBACK").await.ok();
    // A 提交释放锁后，新会话 NOWAIT 立即可得
    a.execute("COMMIT").await.unwrap();
    let mut c = pool.create().await.unwrap();
    c.execute("BEGIN").await.unwrap();
    let rows = c
        .query(&format!("SELECT v FROM {t} WHERE id = 1 FOR UPDATE NOWAIT"))
        .await
        .expect("acquire after release");
    let v = value_as_i64(rows[0].get("v"));
    assert_eq!(v, 42, "锁释放后 NOWAIT 立即取得行");
    c.execute("COMMIT").await.ok();
    let mut conn = pool.create().await.unwrap();
    conn.execute(&format!("DROP TABLE IF EXISTS {t}"))
        .await
        .ok();
}
