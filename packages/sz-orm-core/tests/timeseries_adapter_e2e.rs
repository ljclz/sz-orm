//! Timeseries 适配层端到端测试
use chrono::Utc;
use sz_orm_core::timeseries_adapter::{
    timeseries_insert_metric, timeseries_query_count, timeseries_query_range,
};
use sz_orm_timeseries::Metric;

#[test]
fn test_timeseries_insert_and_query() {
    // Task 19（F-18）：原测试丢弃插入结果、仅断言查询 Ok（幻影——查询永远返回空集也过）。
    // 改为行为级：唯一 metric 名 + 断言插入成功、范围查询命中该行且值精确。
    let name = format!("cpu-{}", Utc::now().timestamp_nanos_opt().unwrap());
    let metric = Metric::new(&name, Utc::now(), 42.0);
    timeseries_insert_metric(&metric).expect("insert must succeed");
    let start = Utc::now() - chrono::Duration::hours(1);
    let end = Utc::now() + chrono::Duration::hours(1);
    let rows = timeseries_query_range(&name, start, end).expect("query_range must succeed");
    assert_eq!(rows.len(), 1, "unique metric must be visible exactly once");
    assert_eq!(rows[0].value, 42.0, "metric value must round-trip");
}

#[test]
fn test_timeseries_count_increments() {
    let before = timeseries_query_count();
    let metric = Metric::new("mem", Utc::now(), 100.0);
    let _ = timeseries_insert_metric(&metric);
    let after = timeseries_query_count();
    assert!(after > before);
}
