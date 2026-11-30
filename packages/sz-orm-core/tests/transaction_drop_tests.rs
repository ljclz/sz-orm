//! Task 13（F-13tx，2026-11-30 生产就绪整改）：事务 Drop 回滚完成语义。
//!
//! 修复前：`Transaction::drop` 对 Active 事务 spawn 后台 rollback 任务后**立即**
//! 标记 `RolledBack` 并返回——fire-and-forget。调用方 drop 后立即查询可能看到
//! 未回滚的数据（竞态）；runtime 关闭时后台任务可能根本不执行，连接带着
//! 未回滚事务归还池。
//! 修复后：Drop 在运行时存在时**阻塞等待回滚完成**（`Handle::block_on` +
//! `block_in_place`）后才标记 `RolledBack`；无运行时上下文时同步降级路径等待；
//! 两种路径都保证 drop 返回前回滚已生效或已记录失败。
//!
//! 行为级验收：drop 后立即查询共享 db，插入必须不可见（回滚已完成）。

use std::sync::Arc;

use common::{InMemoryDb, TransactionalConnection};
use sz_orm_core::{Connection, TransactOptions, Transaction};
use tokio::sync::Mutex;

#[path = "common/mod.rs"]
mod common;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drop_waits_for_rollback_before_returning() {
    let db = Arc::new(Mutex::new(InMemoryDb::new()));
    {
        let mut guard = db.lock().await;
        guard.create_table("users");
    }
    let mut conn = TransactionalConnection::new(db.clone());
    conn.begin_transaction().await.unwrap();

    let mut tx = Transaction::new(Box::new(conn), TransactOptions::default());
    tx.execute("INSERT INTO users (id, name, age) VALUES (1, 'Alice', 30)")
        .await
        .unwrap();
    assert!(tx.is_active());
    drop(tx); // 未 commit/rollback——Drop 兜底必须等待回滚完成

    // Drop 返回后回滚必须已生效：插入不可见（修复前 fire-and-forget 存在竞态，
    // 此断言在旧实现下偶发失败）
    let guard = db.lock().await;
    assert_eq!(
        guard.count("users"),
        0,
        "drop must wait for rollback completion: inserted row must be invisible"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_commit_after_drop_semantics_unchanged() {
    // 对照组：显式 commit 后 drop 不得再回滚（状态机前进，数据保留）
    let db = Arc::new(Mutex::new(InMemoryDb::new()));
    {
        let mut guard = db.lock().await;
        guard.create_table("users");
    }
    let mut conn = TransactionalConnection::new(db.clone());
    conn.begin_transaction().await.unwrap();

    let mut tx = Transaction::new(Box::new(conn), TransactOptions::default());
    tx.execute("INSERT INTO users (id, name, age) VALUES (1, 'Alice', 30)")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    drop(tx);

    let guard = db.lock().await;
    assert_eq!(
        guard.count("users"),
        1,
        "committed transaction must survive drop"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rollback_method_still_works_before_drop() {
    // 对照组：显式 rollback 后 drop 不得重复回滚（幂等，状态非 Active 时跳过）
    let db = Arc::new(Mutex::new(InMemoryDb::new()));
    {
        let mut guard = db.lock().await;
        guard.create_table("users");
    }
    let mut conn = TransactionalConnection::new(db.clone());
    conn.begin_transaction().await.unwrap();

    let mut tx = Transaction::new(Box::new(conn), TransactOptions::default());
    tx.execute("INSERT INTO users (id, name, age) VALUES (1, 'Alice', 30)")
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    drop(tx);

    let guard = db.lock().await;
    assert_eq!(guard.count("users"), 0);
}
