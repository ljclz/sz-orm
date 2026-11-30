//! Task 12（F-12，2026-11-30 生产就绪整改）：SingleFlight leader 取消安全。
//!
//! 修复前：leader 在执行 `loader().await` 前插入 inflight 条目，但没有取消守卫
//! ——leader future 被取消（如调用方 select!/timeout 丢弃）时 inflight 条目遗留，
//! 后续 follower 订阅该条目的 broadcast 通道并永久等待（tx 存活在 map 中，
//! recv 永不返回 Closed），同键请求被毒化。
//! 修复后：RAII guard 持有 leader token；Drop 时（仅当仍是本 leader 的条目）
//! 清理 inflight 并向 follower 广播取消结果，follower 可立即重试或转正为新 leader。

use std::time::Duration;

use sz_orm_core::l2_cache::L2Cache;
use sz_orm_core::Value;

#[tokio::test]
async fn cancelled_leader_does_not_poison_inflight() {
    let cache = L2Cache::new();

    // Leader A：加载 10 秒，但调用方 10ms 后放弃（select! 丢弃其 future）
    let first = cache.get_or_load_query(
        "users",
        "SELECT id FROM users WHERE id = ?",
        &[Value::I64(1)],
        Duration::from_secs(30),
        || async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok(Vec::new())
        },
    );
    tokio::select! {
        _ = first => {},
        _ = tokio::time::sleep(Duration::from_millis(10)) => {},
    }

    // Leader A 已被取消：第二次请求必须立即完成（清理后转正为新 leader），
    // 而不是挂在遗留的 inflight 条目上永久等待。
    let second = tokio::time::timeout(
        Duration::from_secs(1),
        cache.get_or_load_query(
            "users",
            "SELECT id FROM users WHERE id = ?",
            &[Value::I64(1)],
            Duration::from_secs(30),
            || async { Ok(Vec::new()) },
        ),
    )
    .await
    .expect("second request must not hang on stale inflight entry (leader cancellation poisons followers)");
    assert!(second.is_ok(), "second request must succeed: {second:?}");
}

#[tokio::test]
async fn follower_of_cancelled_leader_receives_cancellation_and_retries() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let cache = Arc::new(L2Cache::new());
    let calls = Arc::new(AtomicUsize::new(0));

    // Leader A：慢加载；Follower B 与其并发等待
    let cache_a = Arc::clone(&cache);
    let leader = tokio::spawn(async move {
        cache_a
            .get_or_load_query(
                "orders",
                "SELECT id FROM orders WHERE region = ?",
                &[Value::String("eu".into())],
                Duration::from_secs(30),
                || async {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    Ok(Vec::new())
                },
            )
            .await
    });

    // 让 leader 先注册 inflight
    tokio::time::sleep(Duration::from_millis(20)).await;

    let cache_b = Arc::clone(&cache);
    let calls_b = Arc::clone(&calls);
    let follower = tokio::spawn(async move {
        cache_b
            .get_or_load_query(
                "orders",
                "SELECT id FROM orders WHERE region = ?",
                &[Value::String("eu".into())],
                Duration::from_secs(30),
                move || {
                    calls_b.fetch_add(1, Ordering::SeqCst);
                    async { Ok(Vec::new()) }
                },
            )
            .await
    });

    // Follower 已进入等待
    tokio::time::sleep(Duration::from_millis(20)).await;
    leader.abort(); // 取消 leader

    // Follower 必须在有限时间内返回（取消广播），而不是永久挂起；
    // 收到取消结果后回源加载（loader 被调用一次）
    let result = tokio::time::timeout(Duration::from_secs(2), follower)
        .await
        .expect("follower must not hang after leader cancellation");
    assert!(result.is_ok(), "follower task must complete: {result:?}");
    let follower_result = result.unwrap();
    assert!(
        follower_result.is_ok(),
        "follower falls back to its own loader after cancellation: {follower_result:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "follower must fall back to its own loader exactly once"
    );
}
