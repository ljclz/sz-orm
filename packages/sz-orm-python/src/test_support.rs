//! 测试支撑模块（仅 `#[cfg(test)]` 编译）。
//!
//! 目标：消除 `cargo test -p sz-orm-python` 对外部 `PYTHONHOME` 环境变量的依赖
//! （账本 E12-python-debt）。Windows 上 Python 常安装在非标准位置（本机为
//! `C:\Program Files\python`），pyo3 嵌入式解释器在未设置 `PYTHONHOME` 时
//! 找不到 `encodings` 模块，直接 `Fatal Python error: init_fs_encoding` 崩溃。
//!
//! 策略：在 `prepare_freethreaded_python()` 之前探测 PATH 中的 `python`/
//! `python3` 解释器，取其 `sys.base_prefix`（安装根，BL-H7）作为 `PYTHONHOME`
//! 注入进程环境。用户已显式设置 `PYTHONHOME` 时完全不覆盖（用户配置优先）。
//! 探测失败（PATH 无 Python）时不注入——保持既有失败形态（显式报错，
//! 而非静默吞掉），CI 场景由 `scripts/run-sz-orm-python-tests.sh` 接线并 SKIP。
//! 注意：`pythonXY.dll` 的加载解析先于 main 执行，运行时注入救不了
//! `STATUS_DLL_NOT_FOUND`——该臂由 build.rs 的编译期 DLL 供给覆盖。

use std::process::Command;

/// 探测并注入 `PYTHONHOME`（幂等，可多次调用）。
///
/// 返回 `Some(prefix)` 表示本次注入成功；`None` 表示已有 `PYTHONHOME`
/// 或探测不到可用解释器（保持现状，不覆盖用户配置）。
pub fn ensure_python_home() -> Option<String> {
    if std::env::var_os("PYTHONHOME").is_some() {
        return None;
    }
    // 编译期提示优先：构建脚本用与 pyo3 同源的解释器解析顺序（python 优先）
    // 探得 sys.base_prefix，与链接的 pythonXY.dll 版本保证一致。
    if let Ok(hint) = std::env::var("SZ_ORM_PYTHON_HOME_HINT") {
        if !hint.is_empty() && std::path::Path::new(&hint).exists() {
            std::env::set_var("PYTHONHOME", &hint);
            return Some(hint);
        }
    }
    let prefix = probe_python_prefix()?;
    std::env::set_var("PYTHONHOME", &prefix);
    Some(prefix)
}

/// 运行 PATH 中的 `python`/`python3`，读取 `sys.base_prefix`。
///
/// BL-H7：venv 宿主布局下 `sys.prefix` 是 venv 根（无 `Lib/encodings`），
/// 作为 `PYTHONHOME` 会在 `init_fs_encoding` 阶段 Fatal（EXIT=101 实锚）；
/// 嵌入式解释器需要的是安装根 `sys.base_prefix`。
///
/// 顺序刻意 `python` 优先：pyo3 0.20 构建期也是先找 `python`（本机构建配置
/// 锁定 `python38`，见 `pyo3-ffi` build output `lib_name=python38`），嵌入式
/// 二进制链接的 `pythonXY.dll` 版本必须与 `PYTHONHOME` 指向的标准库匹配，
/// 版本不匹配会在 `init_sys_streams` 阶段 Fatal（3.11 home + 3.8 实测复现）。
fn probe_python_prefix() -> Option<String> {
    for candidate in ["python", "python3"] {
        let output = Command::new(candidate)
            .args(["-c", "import sys; print(sys.base_prefix)"])
            .output()
            .ok()?;
        if !output.status.success() {
            continue;
        }
        let prefix = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !prefix.is_empty() && std::path::Path::new(&prefix).exists() {
            return Some(prefix);
        }
    }
    None
}

/// 测试用解释器初始化入口：先保证 `PYTHONHOME`，再准备嵌入式解释器。
pub fn init_python() {
    ensure_python_home();
    // extension-module 模式下不自动初始化解释器，测试需显式准备
    pyo3::prepare_freethreaded_python();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_probe_python_prefix_returns_existing_dir() {
        // 探测结果若存在，必须指向真实存在的目录
        if let Some(prefix) = probe_python_prefix() {
            assert!(
                std::path::Path::new(&prefix).exists(),
                "probed prefix must exist: {prefix}"
            );
        }
        // 探测不到也是合法结果（无 Python 环境），不强制断言
    }
}
