//! The window of acm: Tauri shows the screen that the local server
//! ([`acm_app::server`]) serves, and keeps acm itself up to date.
//!
//! The server runs on its own thread, exactly as with `--no-browser`. The
//! window opens the launch URL like a browser would; it gets no Tauri command,
//! so the screen has nothing more than the server's API.
//!
//! # Updates
//!
//! Shortly after the start and every few hours acm reads `latest.json` of the
//! newest GitHub release. A newer installer is downloaded and its signature
//! verified (the key is in `tauri.conf.json`). It is then installed
//!
//! * when the user presses "restart to update": acm closes, the installer runs
//!   and starts the new version; or
//! * when the user closes acm: the installer runs silently, and the next launch
//!   is the new version.
//!
//! Either way only after the server has stopped, so never during a write. Only
//! an installed acm updates itself; one run from a build folder does not.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use acm_app::app_update::{Request, Stage};
use acm_app::server::AppState;
use acm_app::{Config, Opened, StartError, block_on, instance, notify, open_ui, run_with};
use acm_core::paths::{ACM_HOME_ENV, Paths};
use acm_core::text;
use acm_core::text::Lang;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_updater::{Update, UpdaterExt};

const WINDOW: &str = "main";
const TITLE: &str = "Agent Customize Manager";

/// The first check waits until the first screen is up.
const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// The plugin sets no limit on a download of its own.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The window is shown at the latest after this, even if the page is not.
const SHOW_ANYWAY: Duration = Duration::from_secs(3);
/// Time for the page to send its last changed settings.
const LAST_WORDS: Duration = Duration::from_millis(150);

/// Debug builds only (tests): where to look for updates instead of GitHub.
#[cfg(debug_assertions)]
const TEST_ENDPOINT_ENV: &str = "ACM_TEST_UPDATE_ENDPOINT";

/// A downloaded installer whose signature was verified.
struct Downloaded {
    update: Update,
    bytes: Vec<u8>,
}

/// What the window and the updates share.
struct Shell {
    server: Arc<AppState>,
    paths: Paths,
    lang: Lang,
    checking: AtomicBool,
    downloaded: Mutex<Option<Downloaded>>,
    closing: AtomicBool,
    /// Start the new version after installing it.
    restart: AtomicBool,
}

/// Serves and shows the window until it is closed, or brings the window of the
/// running acm to the front.
pub fn run(config: Config) -> Result<(), StartError> {
    let (paths, lang) = (config.paths.clone(), config.lang);
    let (tx, rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        block_on(run_with(config, move |opened| {
            let _ = tx.send(opened);
        }))
    });
    let join = move || {
        server
            .join()
            .unwrap_or_else(|_| Err(StartError::Server(io::Error::other("panic"))))
    };
    match rx.recv() {
        // The server never came up; it knows why.
        Err(_) => join(),
        Ok(Opened::Other { url }) => {
            if !show_running(&paths) {
                // That one has no window (`--no-browser`).
                open_ui(&url, true, true, lang);
            }
            join()
        }
        Ok(Opened::Own { url, state }) => {
            let shell = Arc::new(Shell {
                server: state.clone(),
                paths,
                lang,
                checking: AtomicBool::new(false),
                downloaded: Mutex::new(None),
                closing: AtomicBool::new(false),
                restart: AtomicBool::new(false),
            });
            let result = Arc::new(Mutex::new(Ok(())));
            let ended = result.clone();
            let app = match build(&url, shell.clone()) {
                Ok(app) => app,
                Err(e) => {
                    state.request_shutdown();
                    let _ = join();
                    return Err(StartError::Window(io::Error::other(e)));
                }
            };
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let r = join();
                let ok = r.is_ok();
                *ended.lock().unwrap_or_else(|e| e.into_inner()) = r;
                if ok {
                    install(&shell);
                }
                handle.exit(0);
            });
            app.run_return(|_, _| {});
            std::mem::replace(
                &mut *result.lock().unwrap_or_else(|e| e.into_inner()),
                Ok(()),
            )
        }
    }
}

/// Asks the running acm to come to the front. Windows lets it only when this
/// process, which the user just started, hands the right over.
fn show_running(paths: &Paths) -> bool {
    let Ok(Some(info)) = instance::read_info(paths) else {
        return false;
    };
    #[cfg(windows)]
    // SAFETY: takes a process id by value; any value is allowed.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(info.pid);
    }
    let mut shown = false;
    let _ = block_on(async {
        shown = instance::request_show(&info, Duration::from_secs(2)).await;
        Ok(())
    });
    shown
}

fn build(url: &str, shell: Arc<Shell>) -> tauri::Result<tauri::App> {
    let fake_home = std::env::var_os(ACM_HOME_ENV).is_some_and(|v| !v.is_empty());
    let start: Url = url
        .parse()
        .map_err(|_| tauri::Error::InvalidWebviewUrl("URL"))?;
    let mut builder =
        tauri::Builder::default().plugin(tauri_plugin_updater::Builder::new().build());
    if !fake_home {
        builder = builder.plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        );
    }
    let on_close = shell.clone();
    builder
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // The server stops first (a write in progress is finished);
                // then `run` installs what is ready and ends the app.
                api.prevent_close();
                close(window.app_handle(), &on_close);
            }
        })
        .setup(move |app| {
            let origin = start.origin();
            let mut window =
                WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(start.clone()))
                    .title(TITLE)
                    .inner_size(1360.0, 860.0)
                    .min_inner_size(480.0, 480.0)
                    // Shown when the page is there: no white flash.
                    .visible(false)
                    .initialization_script("window.__ACM_DESKTOP__ = true;")
                    .on_page_load(|window, page| {
                        if page.event() == PageLoadEvent::Finished {
                            let _ = window.show();
                        }
                    })
                    // The window stays on acm; links open in the browser.
                    .on_navigation(move |to| {
                        let inside = to.origin() == origin;
                        if !inside {
                            open_link(to);
                        }
                        inside
                    })
                    .on_new_window(|to, _| {
                        open_link(&to);
                        NewWindowResponse::Deny
                    });
            if fake_home {
                window = window.data_directory(shell.paths.state_dir().join("webview"));
            }
            window.build()?;

            let handle = app.handle().clone();
            shell.server.on_show(move || show(&handle));
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(SHOW_ANYWAY);
                if let Some(w) = handle.get_webview_window(WINDOW)
                    && !w.is_visible().unwrap_or(true)
                {
                    let _ = w.show();
                }
            });
            start_updates(app.handle(), &shell);
            Ok(())
        })
        .build(tauri::generate_context!())
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Opens a web page in the default browser (nothing but `http` and `https`).
fn open_link(url: &Url) {
    if matches!(url.scheme(), "http" | "https")
        && let Err(e) = open::that_detached(url.as_str())
    {
        log::error!("ブラウザを開けませんでした: {e}");
    }
}

fn close(app: &AppHandle, shell: &Arc<Shell>) {
    if shell.closing.swap(true, Ordering::SeqCst) {
        return;
    }
    let window = app.get_webview_window(WINDOW);
    if let Some(w) = &window {
        // What a browser tells a page that is closed: it sends the settings
        // that were just changed.
        let _ = w.eval("window.dispatchEvent(new Event('pagehide'))");
    }
    let shell = shell.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LAST_WORDS).await;
        shell.server.shutdown_when_idle().await;
        if let Some(w) = window {
            let _ = w.hide();
        }
    });
}

// ---- updates of acm itself -------------------------------------------------

/// The installer puts `uninstall.exe` next to acm.
fn installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("uninstall.exe").is_file()))
        .unwrap_or(false)
}

#[cfg(debug_assertions)]
fn test_endpoint() -> Option<Url> {
    std::env::var(TEST_ENDPOINT_ENV).ok()?.parse().ok()
}

#[cfg(not(debug_assertions))]
fn test_endpoint() -> Option<Url> {
    None
}

/// Where the installer of a silent update is put; removed at the next start.
fn update_dir(paths: &Paths) -> PathBuf {
    paths.state_dir().join("app-update")
}

fn start_updates(app: &AppHandle, shell: &Arc<Shell>) {
    let dir = update_dir(&shell.paths);
    if dir.exists()
        && let Err(e) = std::fs::remove_dir_all(&dir)
    {
        log::warn!("前回の更新のファイルを消せませんでした: {e}");
    }
    if !installed() && test_endpoint().is_none() {
        log::info!("インストールした acm ではないので、acm 自身の更新は確認しません");
        return;
    }
    let (handle, sh) = (app.clone(), shell.clone());
    shell.server.app_update().listen(move |r| match r {
        Request::Check => check(&handle, &sh, false),
        Request::Install => {
            let ready = sh.downloaded.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(d) = &*ready {
                sh.server.app_update().set(Stage::Installing {
                    version: d.update.version.clone(),
                });
                sh.restart.store(true, Ordering::SeqCst);
                drop(ready);
                close(&handle, &sh);
            }
        }
    });
    let (handle, sh) = (app.clone(), shell.clone());
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            check(&handle, &sh, true);
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

/// Looks for a newer version and downloads it. `quiet`: a failure is only
/// logged (nobody asked).
fn check(app: &AppHandle, shell: &Arc<Shell>, quiet: bool) {
    if shell.checking.swap(true, Ordering::SeqCst) {
        return;
    }
    shell.server.app_update().begin_check();
    let (app, shell) = (app.clone(), shell.clone());
    tauri::async_runtime::spawn(async move {
        if let Err(e) = look(&app, &shell).await {
            log::warn!("acm の更新を確認できませんでした: {e}");
            let why = format!("{e}");
            let problem = text!(
                "acm の更新を確認できませんでした({why})",
                "Could not check for an update of acm ({why})",
                why = why,
            );
            shell.server.app_update().fail(problem, quiet);
        }
        shell.checking.store(false, Ordering::SeqCst);
    });
}

async fn look(app: &AppHandle, shell: &Shell) -> tauri_plugin_updater::Result<()> {
    let state = shell.server.app_update();
    let ready = || {
        let d = shell.downloaded.lock().unwrap_or_else(|e| e.into_inner());
        d.as_ref().map(|d| d.update.version.clone())
    };
    let mut builder = app.updater_builder().timeout(CHECK_TIMEOUT);
    if let Some(url) = test_endpoint() {
        builder = builder.endpoints(vec![url])?;
    }
    let Some(mut update) = builder.build()?.check().await? else {
        // Also when a release was taken back after its download.
        *shell.downloaded.lock().unwrap_or_else(|e| e.into_inner()) = None;
        state.set(Stage::Latest);
        return Ok(());
    };
    let version = update.version.clone();
    let had = ready();
    if had.as_ref() == Some(&version) {
        return Ok(());
    }
    log::info!("acm {version} をダウンロードします");
    if had.is_none() {
        state.set(Stage::Downloading {
            version: version.clone(),
        });
    }
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    // Verifies the signature; what does not pass is dropped.
    let bytes = update.download(|_, _| {}, || {}).await?;
    log::info!("acm {version} の準備ができました({} バイト)", bytes.len());
    *shell.downloaded.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Downloaded { update, bytes });
    // Closing already: it is installed all the same, or at the next launch.
    if !shell.closing.load(Ordering::SeqCst) {
        state.set(Stage::Ready { version });
    }
    Ok(())
}

/// Installs the downloaded version, if there is one. The server has stopped.
fn install(shell: &Shell) {
    let Some(d) = shell
        .downloaded
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        return;
    };
    log::info!("acm {} をインストールします", d.update.version);
    log::logger().flush();
    let restart = shell.restart.load(Ordering::SeqCst);
    let error = if restart {
        // Ends this process when the installer has started.
        d.update.install(&d.bytes).err().map(|e| e.to_string())
    } else {
        install_silently(&update_dir(&shell.paths), &d.bytes)
            .err()
            .map(|e| e.to_string())
    };
    if let Some(e) = error {
        log::error!("acm の更新をインストールできませんでした: {e}");
        if restart && notify::ENABLED {
            let t = text!(
                "acm の更新をインストールできませんでした。\n\n{why}",
                "Could not install the update of acm.\n\n{why}",
                why = e,
            );
            notify::message_box(TITLE, t.pick(shell.lang), true);
        }
    }
}

/// Runs the installer without a window and without starting acm afterwards
/// (the plugin's own installation always starts it).
fn install_silently(dir: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let setup = dir.join("acm-setup.exe");
    std::fs::write(&setup, bytes)?;
    Command::new(setup).args(["/S", "/UPDATE"]).spawn()?;
    Ok(())
}
