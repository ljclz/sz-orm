//! phantom1 接线契约测试（进程内）
//!
//! 背景（BL-H4/F11）：原实现从测试里 spawn `cargo run -p sz-orm-cli -- phantom1-wiring`，
//! 嵌套 cargo 与工作区其它构建/变异跑争抢 target 目录锁与 CPU，负载下会假红（失败点漂移）。
//! 现改为直接调用同版本库内函数 `sz_orm_cli::phantom1_wiring::run_all()`：
//! 断言内容不变（33 个符号接线 + 行为断言），不再触发构建，结果对机器负载不敏感。

#[test]
fn test_phantom1_wiring_all_symbols() {
    sz_orm_cli::phantom1_wiring::run_all().expect("phantom1-wiring 接线断言应全部通过");
}
