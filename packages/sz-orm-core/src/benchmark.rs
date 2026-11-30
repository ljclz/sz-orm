//! # Benchmark 回归对比结构（`benchmark-suite` feature）
//!
//! 定义 `BenchPath` enum、`BaselinePoint`/`RegressionPoint`/`RegressionReport` 结构，
//! 用于 M2-T2 回归基准线对比。

use serde::{Deserialize, Serialize};

/// 六大核心基准路径
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BenchPath {
    /// 路径 1：查询构造
    QueryBuild,
    /// 路径 2：连接池
    Pool,
    /// 路径 3：缓存
    Cache,
    /// 路径 4：事务
    Transaction,
    /// 路径 5：序列化
    Serialization,
    /// 路径 6：流式查询
    Stream,
}

/// 基准线数据点
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BaselinePoint {
    /// 基准路径
    pub path: BenchPath,
    /// 基准点名称
    pub name: String,
    /// 均值（纳秒）
    pub mean_ns: f64,
    /// 标准差（纳秒）
    pub stddev_ns: f64,
    /// P99 延迟（纳秒）
    pub p99_ns: f64,
    /// 采集时间戳（Unix epoch 秒）
    pub timestamp: u64,
}

/// 回归对比数据点
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegressionPoint {
    /// 基准路径
    pub path: BenchPath,
    /// 基准点名称
    pub name: String,
    /// 当前均值（纳秒）
    pub current_mean_ns: f64,
    /// 基线均值（纳秒）
    pub baseline_mean_ns: f64,
    /// 变化百分比（正数=回退，负数=改善）
    pub change_percent: f64,
    /// 是否标记为回退（≥10% 变化）
    pub is_regression: bool,
}

/// 回归报告
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegressionReport {
    /// 报告生成时间戳
    pub timestamp: u64,
    /// 所有对比数据点
    pub points: Vec<RegressionPoint>,
    /// 回退数据点数量
    pub regression_count: usize,
    /// 改善数据点数量
    pub improvement_count: usize,
}

impl RegressionReport {
    /// 从对比点列表生成报告
    pub fn from_points(points: Vec<RegressionPoint>) -> Self {
        let regression_count = points
            .iter()
            .filter(|p| p.is_regression && p.change_percent > 0.0)
            .count();
        let improvement_count = points.iter().filter(|p| p.change_percent < 0.0).count();
        Self {
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            points,
            regression_count,
            improvement_count,
        }
    }
}

/// 计算变化百分比并判断是否为回退（≥10%）
pub fn compute_change(current: f64, baseline: f64) -> (f64, bool) {
    if baseline == 0.0 {
        return (0.0, false);
    }
    let change_percent = ((current - baseline) / baseline) * 100.0;
    let is_regression = change_percent.abs() >= 10.0;
    (change_percent, is_regression)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str, change_percent: f64, is_regression: bool) -> RegressionPoint {
        RegressionPoint {
            path: BenchPath::QueryBuild,
            name: name.to_string(),
            current_mean_ns: 0.0,
            baseline_mean_ns: 0.0,
            change_percent,
            is_regression,
        }
    }

    // ── 盲区修复批三：RegressionReport::from_points 计数方向 ──

    #[test]
    fn test_from_points_counts_regression_and_improvement_exactly() {
        // 杀 `p.change_percent > 0.0` 的 `<`→`>` 突变（回退/改善互换）与
        // is_regression && 过滤突变：混合序列必须逐点正确分桶。
        let report = RegressionReport::from_points(vec![
            point("r1", 25.0, true),   // 回退：is_regression && >0
            point("r2", -30.0, true),  // is_regression 但 change<0 → 改善
            point("i1", -12.5, false), // 改善
            point("n1", 0.0, false),   // 零变化：两侧过滤器均不计
            point("n2", 5.0, false),   // is_regression=false → 不计回退
        ]);
        assert_eq!(report.regression_count, 1, "仅 r1 计入回退");
        assert_eq!(report.improvement_count, 2, "r2/i1 计入改善，n1/n2 不计");
        assert_eq!(report.points.len(), 5, "点集必须原样保留");
        assert!(report.timestamp > 0, "时间戳必须为正");
    }

    #[test]
    fn test_from_points_direction_is_sign_not_flag_driven() {
        // 方向语义：change_percent 符号决定改善/回退分桶（与 is_regression
        // 交叉验证）——`>`→`>=` 突变会把 0.0 点误计入改善/回退 → 杀灭。
        let report = RegressionReport::from_points(vec![
            point("zero", 0.0, true),   // 0.0 + is_regression：>0 不成立 → 不计回退
            point("zero2", 0.0, false), // 0.0：<0 不成立 → 不计改善
        ]);
        assert_eq!(report.regression_count, 0, "0.0 不得计入回退（> 严格）");
        assert_eq!(report.improvement_count, 0, "0.0 不得计入改善（< 严格）");

        let empty = RegressionReport::from_points(vec![]);
        assert_eq!(empty.regression_count, 0);
        assert_eq!(empty.improvement_count, 0);
        assert!(empty.points.is_empty());
    }

    #[test]
    fn test_compute_change_boundaries() {
        // 配套 compute_change 边界：恰 10.0% 触发回退（abs >= 10），
        // 9.99% 不触发；baseline=0 安全返回 (0.0, false)。
        let (p, r) = compute_change(110.0, 100.0);
        assert_eq!(p, 10.0);
        assert!(r, "恰 10% 应回退");
        let (p2, r2) = compute_change(109.999, 100.0);
        assert!(!r2, "9.999% 不得回退");
        assert!(
            (p2 - 9.999).abs() < 1e-9,
            "9.999% 精确百分比亦断言（防 r2 恒真退化为幻影）"
        );
        let (p3, r3) = compute_change(90.0, 100.0);
        assert_eq!(p3, -10.0);
        assert!(r3, "负向 10% 亦回退（abs）");
        let (p4, r4) = compute_change(5.0, 0.0);
        assert_eq!((p4, r4), (0.0, false), "baseline=0 必须安全返回");
    }
}
