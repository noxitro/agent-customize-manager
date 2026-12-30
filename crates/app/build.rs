//! Decides which directory is embedded as the web UI.
//!
//! * `ui/dist/index.html` exists → embed `ui/dist` (cfg `acm_ui_built`).
//! * otherwise → write a placeholder page into `$OUT_DIR/ui-placeholder` and embed
//!   that instead, so `cargo build` works before the UI has been built. It says
//!   so in both languages of the screen, one after the other.
//!
//! Nothing under `ui/` is ever created or modified by this script.

use std::path::PathBuf;

const PLACEHOLDER: &str = r#"<!doctype html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>acm</title>
</head>
<body style="font-family: 'Yu Gothic UI', 'Segoe UI', sans-serif; margin: 2rem;">
<h1 style="font-size: 1.25rem;">画面がビルドされていません</h1>
<p>ui フォルダで <code>npm run build</code> を実行してから、acm をビルドし直してください。</p>
<div lang="en">
<h2 style="font-size: 1.25rem;">The screen has not been built</h2>
<p>Run <code>npm run build</code> in the ui folder, then build acm again.</p>
</div>
</body>
</html>
"#; // i18n-allow: 仮の画面(両言語を並べる)

fn main() {
    // The icon, the version and the manifest of acm.exe.
    tauri_build::build();
    println!("cargo::rustc-check-cfg=cfg(acm_ui_built)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=icons");

    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let dist = manifest_dir.join("..").join("..").join("ui").join("dist");
    // Watching a missing path makes cargo re-run this script on every build, which
    // is what we want until the UI appears. Once it exists, changes inside it
    // trigger a rebuild so release builds embed the latest UI.
    println!("cargo::rerun-if-changed={}", dist.display());

    if dist.join("index.html").is_file() {
        println!("cargo::rustc-cfg=acm_ui_built");
        return;
    }

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let placeholder = out_dir.join("ui-placeholder");
    std::fs::create_dir_all(&placeholder).expect("create placeholder dir");
    std::fs::write(placeholder.join("index.html"), PLACEHOLDER).expect("write placeholder");
    // A build warning is a log for the developer: it stays in Japanese.
    println!(
        "cargo::warning=ui/dist が無いため、仮の画面を埋め込みます(ui で npm run build を実行してください)" // i18n-allow: ビルドの警告(開発者向けのログ)
    );
}
