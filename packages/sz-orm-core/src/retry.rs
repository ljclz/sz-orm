//! 通用错误重试器
//!
//! 支持指数退避 + 抖动的可配置重试策略
//!
//! # 可重试分类（E9，2026-12-12）
//!
//! [`retry_with_backoff`] 依据 [`DbError::is_retryable`] 判定是否重试：
//! - 连接类错误（`ConnectionError` / `ConnectionTimeout` / `PoolError::Timeout`）：
//!   自动重试——语句未到达服务端，无重复执行风险；
//! - **查询超时（`QueryTimeout`）默认不重试**：语句可能已在服务端执行，
//!   非幂等写入重试会重复执行。幂等操作（SELECT/UPSERT/唯一键防重写入）
//!   的调用方应自行包裹：
//!
//! ```ignore
//! // 幂等操作显式开启查询超时重试：
//! retry_with_backoff(&policy, || async {
//!     let r = op().await?;
//!     match r {
//!         Err(e) if e.is_retryable_if_idempotent() => Err(e), // 交给重试器需要自定义判定
//!         other => Ok(other),
//!     }
//! });
//! ```
//!
//! 更简洁的做法：在操作闭包内把超时错误重映射后返回，或直接用
//! `RetryPolicy` + 自行判断 `is_retryable_if_idempotent`。

use std::future::Future;
use std::time::Duration;

use crate::error::DbError;

/// 重试策略
#[derive(Debug, Clone)]
pub struct RetryPolicy {
    /// 最大重试次数
    pub max_retries: u32,
    /// 初始延迟
    pub initial_delay: Duration,
    /// 最大延迟
    pub max_delay: Duration,
    /// 退避因子
    pub backoff_factor: f64,
    /// 是否添加抖动
    pub jitter: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_delay: Duration::from_millis(10),
            max_delay: Duration::from_secs(1),
            backoff_factor: 2.0,
            jitter: true,
        }
    }
}

impl RetryPolicy {
    /// 计算第 n 次重试的延迟
    pub fn delay(&self, retry: u32) -> Duration {
        let base = self.initial_delay.as_millis() as f64;
        let delay_ms = base * self.backoff_factor.powi(retry as i32);
        let delay = Duration::from_millis(delay_ms as u64).min(self.max_delay);
        if self.jitter {
            // 简单抖动：在 50%-150% 范围内随机
            let jitter_factor = 0.5 + rand_simple();
            Duration::from_millis((delay.as_millis() as f64 * jitter_factor) as u64)
        } else {
            delay
        }
    }
}

/// 简单伪随机（不依赖 rand crate）
fn rand_simple() -> f64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(12345);
    let s = SEED.fetch_add(2654435761, Ordering::Relaxed);
    (s % 1000) as f64 / 1000.0
}

/// 带重试执行异步操作
///
/// 根据 `RetryPolicy` 重试可重试的 `DbError`，使用指数退避 + 抖动策略。
pub async fn retry_with_backoff<F, Fut, T>(
    policy: &RetryPolicy,
    mut operation: F,
) -> Result<T, DbError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, DbError>>,
{
    let mut last_err = None;
    for attempt in 0..=policy.max_retries {
        match operation().await {
            Ok(result) => return Ok(result),
            Err(e) => {
                if !e.is_retryable() || attempt == policy.max_retries {
                    return Err(e);
                }
                last_err = Some(e);
                tokio::time::sleep(policy.delay(attempt)).await;
            }
        }
    }
    Err(last_err.unwrap_or(DbError::Internal("retry exhausted".into())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[test]
    fn test_retry_policy_default() {
        let p = RetryPolicy::default();
        assert_eq!(p.max_retries, 3);
        assert_eq!(p.initial_delay, Duration::from_millis(10));
        assert_eq!(p.max_delay, Duration::from_secs(1));
        assert!((p.backoff_factor - 2.0).abs() < f64::EPSILON);
        assert!(p.jitter);
    }

    #[test]
    fn test_retry_policy_delay_within_bounds() {
        let p = RetryPolicy {
            jitter: false,
            ..Default::default()
        };
        let d0 = p.delay(0);
        let d1 = p.delay(1);
        // 无抖动时：delay(0) = 10ms, delay(1) = 20ms
        assert_eq!(d0, Duration::from_millis(10));
        assert_eq!(d1, Duration::from_millis(20));
    }

    #[test]
    fn test_retry_policy_delay_capped_at_max() {
        let p = RetryPolicy {
            jitter: false,
            max_delay: Duration::from_millis(50),
            ..Default::default()
        };
        // retry=10 → base * 2^10 = 10240ms，应被限制到 50ms
        let d = p.delay(10);
        assert_eq!(d, Duration::from_millis(50));
    }

    #[test]
    fn test_retry_policy_delay_jitter_bounds_and_spread() {
        // 抖动语义钉死：jitter=true 时 delay ∈ [0.5d, 1.5d) 且样本有散布。
        // initial=1000ms、retry=0 → d=1000ms。定向杀灭变异体：
        // 0.5+rand→0.5*rand（全 <500）、乘→加（全 ≥1000）、rand_simple→0.0（无散布）、
        // rand_simple→-1.0（越下界）、/→%（越上界）。
        let p = RetryPolicy {
            initial_delay: Duration::from_millis(1000),
            max_delay: Duration::from_secs(10),
            jitter: true,
            ..Default::default()
        };
        let mut min = u64::MAX;
        let mut max = 0u64;
        for _ in 0..200 {
            let ms = p.delay(0).as_millis() as u64;
            assert!(
                (500..1500).contains(&ms),
                "jitter 延迟应落在 [500, 1500) ms，实测 {ms}ms"
            );
            min = min.min(ms);
            max = max.max(ms);
        }
        assert!(
            min < 1000,
            "应有样本低于基准 1000ms（下抖动生效），实测 min={min}ms"
        );
        assert!(
            max > min,
            "样本应有散布（rand_simple 非常量），min={min}ms max={max}ms"
        );
    }

    #[tokio::test]
    async fn test_retry_succeeds_first_attempt() {
        let policy = RetryPolicy::default();
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        let result: Result<u32, DbError> = retry_with_backoff(&policy, || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Ok(42u32)
            }
        })
        .await;
        assert_eq!(result.unwrap(), 42);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn test_retry_retries_on_retryable_error() {
        let policy = RetryPolicy {
            max_retries: 3,
            initial_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
            jitter: false,
            ..Default::default()
        };
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        let result: Result<u32, DbError> = retry_with_backoff(&policy, || {
            let c = c.clone();
            async move {
                let n = c.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    Err(DbError::ConnectionError("timeout".to_string()))
                } else {
                    Ok(42u32)
                }
            }
        })
        .await;
        assert_eq!(result.unwrap(), 42);
        assert_eq!(counter.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn test_retry_does_not_retry_non_retryable_error() {
        let policy = RetryPolicy::default();
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        let result: Result<u32, DbError> = retry_with_backoff(&policy, || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Err(DbError::QueryError("syntax error".to_string()))
            }
        })
        .await;
        assert!(result.is_err());
        // 非可重试错误应立即返回，不重试
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn test_retry_exhausted_after_max_retries() {
        let policy = RetryPolicy {
            max_retries: 2,
            initial_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
            jitter: false,
            ..Default::default()
        };
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        let result: Result<u32, DbError> = retry_with_backoff(&policy, || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Err(DbError::ConnectionError("timeout".to_string()))
            }
        })
        .await;
        assert!(result.is_err());
        // max_retries=2 → 尝试 3 次（attempt 0,1,2）
        assert_eq!(counter.load(Ordering::SeqCst), 3);
    }

    // === E9（2026-12-12）：QueryTimeout 默认不重试（非幂等写入防重复执行） ===

    #[tokio::test]
    async fn e9_query_timeout_is_not_retried_by_retry_with_backoff() {
        let policy = RetryPolicy {
            max_retries: 3,
            initial_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
            jitter: false,
            ..Default::default()
        };
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        let result: Result<u32, DbError> = retry_with_backoff(&policy, || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Err(DbError::QueryTimeout(Duration::from_millis(1)))
            }
        })
        .await;
        assert!(result.is_err());
        // 查询超时不可自动重试：仅尝试 1 次，防止非幂等写入重复执行
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "QueryTimeout 默认不可重试（E9 收紧）"
        );
    }

    #[tokio::test]
    async fn e9_connection_timeout_still_retried_by_retry_with_backoff() {
        let policy = RetryPolicy {
            max_retries: 2,
            initial_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
            jitter: false,
            ..Default::default()
        };
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        let result: Result<u32, DbError> = retry_with_backoff(&policy, || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Err(DbError::ConnectionTimeout("t".to_string()))
            }
        })
        .await;
        assert!(result.is_err());
        // 连接类超时仍自动重试（语句未到达服务端）
        assert_eq!(
            counter.load(Ordering::SeqCst),
            3,
            "连接类超时应重试 max_retries=2 → 共 3 次尝试"
        );
    }
}
