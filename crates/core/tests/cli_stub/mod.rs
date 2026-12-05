//! Stand-in `claude`, `copilot` and `codex` for tests: `stub.js` behind
//! npm-style shims, found through a test `PATH` (never the real CLIs).
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// A modern npm cmd shim that runs `node <dp0>\<entry>`.
fn shim(entry: &str) -> String {
    [
        "@ECHO off",
        "GOTO start",
        ":find_dp0",
        "SET dp0=%~dp0",
        "EXIT /b",
        ":start",
        "SETLOCAL",
        "CALL :find_dp0",
        "",
        "IF EXIST \"%dp0%\\node.exe\" (",
        "  SET \"_prog=%dp0%\\node.exe\"",
        ") ELSE (",
        "  SET \"_prog=node\"",
        "  SET PATHEXT=%PATHEXT:;.JS;=;%",
        ")",
        "",
        &format!(
            "endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\{entry}\" %*"
        ),
        "",
    ]
    .join("\r\n")
}

/// The folder of `node.exe` on the process's `PATH`.
pub fn node_dir() -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .find(|d| d.join("node.exe").is_file())
        .expect("node.exe on PATH (the UI build needs it too)")
}

/// Installs a stand-in command `name` in `dir` that runs the JavaScript
/// `js` with node (an npm-style shim); returns the test `PATH` (that
/// folder, then node's).
pub fn install_script(dir: &Path, name: &str, js: &str) -> OsString {
    let pkg = dir.join("node_modules").join("stub");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join(format!("{name}.js")), js).unwrap();
    fs::write(
        dir.join(format!("{name}.cmd")),
        shim(&format!("node_modules\\stub\\{name}.js")),
    )
    .unwrap();
    std::env::join_paths([dir.to_path_buf(), node_dir()]).unwrap()
}

/// Installs the stand-in `claude`, `copilot` and `codex` in `dir`; returns
/// the test `PATH` (that folder, then node's).
pub fn install(dir: &Path) -> OsString {
    let stub = include_str!("stub.js");
    let pkg = dir.join("node_modules").join("stub");
    fs::create_dir_all(&pkg).unwrap();
    for name in ["claude", "copilot", "codex"] {
        fs::write(pkg.join(format!("{name}.js")), stub).unwrap();
        fs::write(
            dir.join(format!("{name}.cmd")),
            shim(&format!("node_modules\\stub\\{name}.js")),
        )
        .unwrap();
    }
    std::env::join_paths([dir.to_path_buf(), node_dir()]).unwrap()
}
