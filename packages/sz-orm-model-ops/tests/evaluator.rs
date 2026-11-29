//! TASK-028 集成测试：NL2SQL 评估框架端到端验证
//!
//! 11.0.0 收敛注记：v10.x 模拟执行版 `evaluate()` 已移除（B7-1），
//! 本套件全部迁移至 `evaluate_with_executor` + `SimulatedExecutor`（保持原模拟语义：恒回 `json!({"sql":..., "rows":[]})`）。

use std::sync::Arc;

use sz_orm_model_ops::evaluator::{
    EvalFailure, EvalResult, EvalSample, FailureType, Nl2SqlEvaluator, SqlExecutor,
};

/// 模拟执行器（替代 v10.x 内建模拟执行语义）
struct SimulatedExecutor;

#[async_trait::async_trait]
impl SqlExecutor for SimulatedExecutor {
    async fn execute(&self, sql: &str) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({"sql": sql, "rows": []}))
    }
}

fn make_test_samples() -> Vec<EvalSample> {
    vec![
        EvalSample {
            nl_query: "查询所有用户".to_string(),
            expected_sql: "SELECT * FROM users".to_string(),
            expected_results: serde_json::json!({"sql": "SELECT * FROM users", "rows": []}),
        },
        EvalSample {
            nl_query: "统计订单数".to_string(),
            expected_sql: "SELECT COUNT(*) FROM orders".to_string(),
            expected_results: serde_json::json!({"sql": "SELECT COUNT(*) FROM orders", "rows": []}),
        },
        EvalSample {
            nl_query: "查询活跃用户".to_string(),
            expected_sql: "SELECT * FROM users WHERE status = 'active'".to_string(),
            expected_results: serde_json::json!({"sql": "SELECT * FROM users WHERE status = 'active'", "rows": []}),
        },
    ]
}

#[tokio::test]
async fn test_evaluate_all_correct() {
    let evaluator = Nl2SqlEvaluator::new();
    let samples = make_test_samples();
    let result = evaluator
        .evaluate_with_executor(
            &samples,
            |nl| {
                if nl.contains("所有用户") {
                    Ok("SELECT * FROM users".to_string())
                } else if nl.contains("订单数") {
                    Ok("SELECT COUNT(*) FROM orders".to_string())
                } else {
                    Ok("SELECT * FROM users WHERE status = 'active'".to_string())
                }
            },
            Arc::new(SimulatedExecutor),
        )
        .await
        .unwrap();

    assert_eq!(result.total_samples, 3);
    assert_eq!(result.exact_match_accuracy, 1.0);
    assert_eq!(result.execution_accuracy, 1.0);
    assert!(result.failures.is_empty());
}

#[tokio::test]
async fn test_evaluate_with_sql_mismatch() {
    let evaluator = Nl2SqlEvaluator::new();
    let samples = make_test_samples();
    let result = evaluator
        .evaluate_with_executor(
            &samples,
            |nl| {
                if nl.contains("所有用户") {
                    Ok("SELECT * FROM users".to_string())
                } else if nl.contains("订单数") {
                    Ok("SELECT count(*) from orders".to_string())
                } else {
                    Ok("SELECT * FROM users WHERE status = 'active'".to_string())
                }
            },
            Arc::new(SimulatedExecutor),
        )
        .await
        .unwrap();

    assert_eq!(result.exact_match_accuracy, 1.0, "归一化后应匹配");
}

#[tokio::test]
async fn test_evaluate_with_generation_error() {
    let evaluator = Nl2SqlEvaluator::new();
    let samples = make_test_samples();
    let result = evaluator
        .evaluate_with_executor(
            &samples,
            |_| Err("模型不可用".to_string()),
            Arc::new(SimulatedExecutor),
        )
        .await
        .unwrap();

    assert_eq!(result.execution_accuracy, 0.0);
    assert_eq!(result.failures.len(), 3);
    assert!(result
        .failures
        .iter()
        .all(|f| f.failure_type == FailureType::GenerationFailed));
}

#[tokio::test]
async fn test_evaluate_partial_success() {
    let evaluator = Nl2SqlEvaluator::new();
    let samples = make_test_samples();
    let result = evaluator
        .evaluate_with_executor(
            &samples,
            |nl| {
                if nl.contains("所有用户") {
                    Ok("SELECT * FROM users".to_string())
                } else {
                    Err("无法生成".to_string())
                }
            },
            Arc::new(SimulatedExecutor),
        )
        .await
        .unwrap();

    assert_eq!(result.execution_accuracy, 1.0 / 3.0);
    assert_eq!(result.failures.len(), 2);
}

#[test]
fn test_generate_report_content() {
    let evaluator = Nl2SqlEvaluator::new();
    let result = EvalResult {
        total_samples: 10,
        execution_accuracy: 0.8,
        exact_match_accuracy: 0.6,
        failures: vec![EvalFailure {
            sample_index: 3,
            nl_query: "测试".to_string(),
            expected_sql: "SELECT 1".to_string(),
            generated_sql: "SELECT 2".to_string(),
            failure_type: FailureType::SqlMismatch,
        }],
    };
    let report = evaluator.generate_report(&result);
    assert!(report.contains("NL2SQL 评估报告"));
    assert!(report.contains("执行准确率"));
    assert!(report.contains("精确匹配率"));
    assert!(report.contains("失败详情"));
    assert!(report.contains("样本 #3"));
}

#[tokio::test]
async fn test_empty_samples() {
    let evaluator = Nl2SqlEvaluator::new();
    let result = evaluator
        .evaluate_with_executor(
            &[],
            |_| Ok("SELECT 1".to_string()),
            Arc::new(SimulatedExecutor),
        )
        .await
        .unwrap();
    assert_eq!(result.total_samples, 0);
    assert_eq!(result.execution_accuracy, 0.0);
    assert_eq!(result.exact_match_accuracy, 0.0);
}
