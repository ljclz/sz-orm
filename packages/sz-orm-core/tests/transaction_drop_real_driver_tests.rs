//! Task 13（F-13tx 复核 P2-1 放行条件）：真实驱动的事务 Drop 同步回滚验证。
//!
//! 复核发现：`Transaction::drop` 在专用线程临时 runtime 上驱动回滚——
//! SQLite（libsqlite3-sys 同步调用、无 async IO 资源）完全有效；MySQL/PG 的
//! socket 注册在原 runtime IO driver 上，跨 runtime IO 约束可能 panic 或回滚
//! 未同步生效（降级为断连回滚）。本测试在真实实例可用时行为级复验：drop 后
//! 立即在新连接上查询，插入必须不可见（服务端回滚已生效）。
//!
//! Task 20 P1-3（红队复核收口，2026-12-01）：本用例已接入
//! `.github/workflows/ci.yml` 的真实库 job（`--ignored`），不再只是本地未跑。
//!
//! 凭据仅经环境变量注入；无实例时 not-run（显式 ignored，不冒充通过）。

use std::sync::Arc;

use sz_orm_core::{Pool, PoolConfigBuilder, TransactOptions, Transaction, Value};
use sz_orm_sqlx::{MySqlPoolHandle, SqlxMySqlConnectionFactory};

#[tokio::test]
#[ignore = "需要 MySQL 实例：set SZ_ORM_MYSQL_URL（disposable 实例），--ignored 运行"]
async fn mysql_drop_waits_for_rollback_insert_invisible() {
    let url = std::env::var("SZ_ORM_MYSQL_URL").expect("set SZ_ORM_MYSQL_URL");
    let handle = Arc::new(MySqlPoolHandle::connect(&url).await.expect("connect mysql"));
    let factory = Arc::new(SqlxMySqlConnectionFactory::new(handle));
    let pool = Pool::new(
        PoolConfigBuilder::new().max_size(4).build().unwrap(),
        factory,
    )
    .expect("pool");

    let table = format!(
        "t_tx_drop_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    {
        let mut conn = pool.acquire().await.unwrap();
        conn.execute(&format!(
            "CREATE TABLE {table} (id INT PRIMARY KEY, v VARCHAR(64))"
        ))
        .await
        .unwrap();
    }

    // 事务内插入 → 不 commit/rollback → drop（必须等待回滚完成或显性失败）
    {
        let raw = pool.acquire().await.unwrap();
        let mut conn = raw.into_inner();
        conn.begin_transaction().await.unwrap();
        let mut tx = Transaction::new(conn, TransactOptions::default());
        tx.execute(&format!(
            "INSERT INTO {table} (id, v) VALUES (1, 'pending')"
        ))
        .await
        .unwrap();
        drop(tx);
    }

    // drop 返回后：新连接必须看不到未提交行（真实驱动回滚已生效）
    let mut verify = pool.acquire().await.unwrap();
    let rows = verify
        .query_with_params(
            &format!("SELECT id FROM {table} WHERE id = ?"),
            &[Value::I64(1)],
        )
        .await
        .unwrap();
    assert!(
        rows.is_empty(),
        "uncommitted row must be invisible after drop (real-driver rollback): got {rows:?}"
    );

    let mut cleanup = pool.acquire().await.unwrap();
    cleanup.execute(&format!("DROP TABLE {table}")).await.ok();
}
