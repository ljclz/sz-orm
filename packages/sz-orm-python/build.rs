//! sz-orm-python 构建脚本。
//!
//! Linux 上 `cargo test` 构建的是测试可执行文件，需要显式链接 libpython（否则链接器
//! 报未定义符号如 `PyType_IsSubtype`）；而 `extension-module` 构建的 cdylib 恰恰不能
//! 链接 libpython（maturin 的 manylinux 审计会直接失败），两者必须分开处理。

fn main() {
    // 扩展模块构建不注入任何 libpython 链接指令
    if std::env::var_os("CARGO_FEATURE_EXTENSION_MODULE").is_none() {
        link_libpython_for_tests();
    }
    // E12-python-debt：构建期探测解释器 sys.prefix，注入编译期常量
    // SZ_ORM_PYTHON_HOME_HINT，测试期免外部 PYTHONHOME 环境变量可跑。
    // 构建期探测与 pyo3 同源（PATH 中 `python` 优先），保证与链接的
    // pythonXY.dll 版本一致；运行时探测仅作兜底。
    emit_python_home_hint();
}

/// 构建期把 `sys.prefix` 写入 `SZ_ORM_PYTHON_HOME_HINT` 环境变量
/// （经 `env!` 读成编译期常量）。探测失败时不注入，测试期走运行时兜底。
fn emit_python_home_hint() {
    for candidate in ["python", "python3"] {
        let output = std::process::Command::new(candidate)
            .args(["-c", "import sys; print(sys.prefix)"])
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                let prefix = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !prefix.is_empty() && std::path::Path::new(&prefix).exists() {
                    println!("cargo:rustc-env=SZ_ORM_PYTHON_HOME_HINT={prefix}");
                    return;
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn link_libpython_for_tests() {
    let output = std::process::Command::new("python3-config")
        .arg("--embed")
        .arg("--ldflags")
        .output();
    if let Ok(output) = output {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for part in stdout.split_whitespace() {
                if let Some(lib) = part.strip_prefix("-l") {
                    println!("cargo:rustc-link-lib={lib}");
                } else if let Some(dir) = part.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={dir}");
                }
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn link_libpython_for_tests() {}
