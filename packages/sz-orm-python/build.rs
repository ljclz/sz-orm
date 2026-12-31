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
    // E12-python-debt：构建期探测解释器 sys.base_prefix，注入编译期常量
    // SZ_ORM_PYTHON_HOME_HINT，测试期免外部 PYTHONHOME 环境变量可跑。
    // 构建期探测与 pyo3 同源（PATH 中 `python` 优先），保证与链接的
    // pythonXY.dll 版本一致；运行时探测仅作兜底。
    emit_python_home_hint();
    // BL-H7 第二臂：Windows 上 pyo3 嵌入式测试二进制静态导入 pythonXY.dll，
    // DLL 解析先于 main 执行——运行时注入救不了 STATUS_DLL_NOT_FOUND
    // （0xc0000135 实锚）。把 pythonXY.dll 复制到 OUT_DIR 同级的测试产物
    // 目录（deps/），加载器按「可执行文件同目录」搜索即命中，免外部供给。
    copy_python_dll_for_tests();
}

/// 构建期把 `pythonXY.dll` 复制到测试二进制所在目录（`OUT_DIR` 的父目录
/// 即 `deps/`，`cargo test` 的 unittests 就在这里）。
///
/// DLL 文件名从解释器安装根（`sys.base_prefix`）实测枚举 `python*.dll`，
/// 不硬编码版本号（3.8/3.12 双版本历史坑）。找不到解释器或非 Windows
/// 时为无操作（Linux 走 libpython 静态/动态链接路径，无需此供给）。
fn copy_python_dll_for_tests() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    // OUT_DIR = <target>/<profile>/build/sz-orm-python-<hash>/out，
    // 测试二进制位于 <target>/<profile>/deps/，向上三级即得。
    let Some(deps_dir) = std::path::Path::new(&out_dir)
        .ancestors()
        .nth(3)
        .map(|p| p.join("deps"))
    else {
        return;
    };
    for candidate in ["python", "python3"] {
        let Ok(output) = std::process::Command::new(candidate)
            .args(["-c", "import sys, os; print(sys.base_prefix)"])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let base = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if base.is_empty() {
            continue;
        }
        let base_dir = std::path::PathBuf::from(&base);
        let entries = match std::fs::read_dir(&base_dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // python3.dll（转发 DLL）与 pythonXY.dll（实现 DLL）都要复制
            if name.starts_with("python") && name.ends_with(".dll") {
                let src = base_dir.join(entry.file_name());
                let dst = deps_dir.join(entry.file_name());
                if let Ok(meta_src) = std::fs::metadata(&src) {
                    // 目标已存在且同大小时跳过（幂等，避免每次重编译复制）
                    if let Ok(meta_dst) = std::fs::metadata(&dst) {
                        if meta_src.len() == meta_dst.len() {
                            continue;
                        }
                    }
                    let _ = std::fs::copy(&src, &dst);
                }
            }
        }
        return;
    }
}

/// 构建期把 `sys.base_prefix` 写入 `SZ_ORM_PYTHON_HOME_HINT` 环境变量
/// （经 `env!` 读成编译期常量）。探测失败时不注入，测试期走运行时兜底。
/// BL-H7：取安装根 `sys.base_prefix` 而非 `sys.prefix`——venv 宿主布局下
/// venv 根无 `Lib/encodings`，作 PYTHONHOME 会在 init_fs_encoding 致命。
fn emit_python_home_hint() {
    for candidate in ["python", "python3"] {
        let output = std::process::Command::new(candidate)
            .args(["-c", "import sys; print(sys.base_prefix)"])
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
