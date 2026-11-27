//! acm application: local HTTP server that serves the embedded UI and API.

pub mod auth;
pub mod instance;
pub mod logging;
pub mod notify;
pub mod prefs;
pub mod rawhttp;
pub mod server;

use std::net::Ipv4Addr;
use std::time::Duration;

use acm_core::paths::Paths;
use tokio::net::TcpListener;

/// Idle time after which the server stops by itself.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Largest accepted `--idle-timeout-secs` (7 days).
pub const MAX_IDLE_TIMEOUT_SECS: u64 = 7 * 24 * 60 * 60;

/// How long a second launch waits for the running instance to answer.
const RELAUNCH_WAIT: Duration = Duration::from_secs(5);

/// Upper bound on draining connections after a shutdown request.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Command-line options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Print the URL to stderr instead of opening the browser.
    pub no_browser: bool,
    /// Fixed port for development (default: random).
    pub port: Option<u16>,
    /// Idle timeout override in seconds (tests and development).
    pub idle_timeout_secs: Option<u64>,
}

pub const USAGE: &str = "使い方: acm [--no-browser] [--port <番号>] [--idle-timeout-secs <秒>]";

/// Parses command-line arguments (without the program name).
pub fn parse_args<I, S>(args: I) -> Result<Args, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut out = Args {
        no_browser: false,
        port: None,
        idle_timeout_secs: None,
    };
    let mut it = args.into_iter().map(Into::into);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--no-browser" => out.no_browser = true,
            "--port" => {
                let v = it.next().ok_or("--port には番号が必要です")?;
                out.port = Some(
                    v.parse()
                        .map_err(|_| format!("--port の値が不正です: {v}"))?,
                );
            }
            "--idle-timeout-secs" => {
                let v = it.next().ok_or("--idle-timeout-secs には秒数が必要です")?;
                let secs: u64 = v
                    .parse()
                    .map_err(|_| format!("--idle-timeout-secs の値が不正です: {v}"))?;
                if secs == 0 {
                    return Err("--idle-timeout-secs は 1 以上にしてください".into());
                }
                if secs > MAX_IDLE_TIMEOUT_SECS {
                    return Err(format!(
                        "--idle-timeout-secs は {MAX_IDLE_TIMEOUT_SECS}(7 日)以下にしてください"
                    ));
                }
                out.idle_timeout_secs = Some(secs);
            }
            other => return Err(format!("不明な引数です: {other}\n{USAGE}")),
        }
    }
    Ok(out)
}

/// Resolved runtime configuration.
#[derive(Debug, Clone)]
pub struct Config {
    pub paths: Paths,
    pub port: u16,
    pub open_browser: bool,
    pub idle_timeout: Duration,
}

impl Config {
    pub fn from_args(args: &Args, paths: Paths) -> Self {
        Self {
            paths,
            port: args.port.unwrap_or(0),
            open_browser: !args.no_browser,
            idle_timeout: args
                .idle_timeout_secs
                .map(Duration::from_secs)
                .unwrap_or(DEFAULT_IDLE_TIMEOUT),
        }
    }
}

/// URL that opens the UI and redeems `code`.
pub fn launch_url(port: u16, code: &str) -> String {
    format!("http://127.0.0.1:{port}/?code={code}")
}

/// Opens the browser at `url`, or prints it to stderr with `--no-browser`.
/// When the browser cannot be started the URL is printed and, in release builds
/// (no console), shown in a message box; `wait` blocks until it is closed (the
/// caller is about to exit), otherwise the box runs on its own thread.
fn open_ui(url: &str, open_browser: bool, wait: bool) {
    if open_browser {
        match open::that_detached(url) {
            Ok(()) => return,
            Err(e) => {
                log::error!("ブラウザを開けませんでした: {e}");
                if notify::ENABLED {
                    // The URL carries a one-time code: show it, never log it.
                    let text = notify::browser_failed_text(url);
                    if wait {
                        notify::message_box("acm", &text, false);
                    } else {
                        std::thread::spawn(move || notify::message_box("acm", &text, false));
                    }
                }
            }
        }
    }
    // The URL carries a one-time code: print it, never log it.
    eprintln!("URL: {url}");
}

/// Full launch: reuse a running instance, or become the server.
pub async fn run(config: Config) -> Result<(), Error> {
    let lock = match instance::acquire_or_ask(&config.paths, RELAUNCH_WAIT)
        .await
        .map_err(|e| format!("起動中の acm に接続できませんでした: {e}"))?
    {
        instance::Launch::Serve(lock) => *lock,
        instance::Launch::Running { port, code } => {
            log::info!("起動中の acm(ポート {port})の画面を開き直します");
            open_ui(&launch_url(port, &code), config.open_browser, true);
            return Ok(());
        }
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)).await?;
    let secret = auth::random_token()?;
    let server = server::start(
        listener,
        secret.clone(),
        config.idle_timeout,
        config.paths.clone(),
    )
    .await?;
    let pid = std::process::id();
    lock.write_info(&instance::ServerInfo {
        pid,
        port: server.port,
        relaunch_secret: secret,
    })?;
    log::info!(
        "acm {} を 127.0.0.1:{} で起動しました",
        env!("CARGO_PKG_VERSION"),
        server.port
    );
    open_ui(
        &launch_url(server.port, &server.initial_code),
        config.open_browser,
        false,
    );

    let state = server.state.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            log::info!("Ctrl+C を受け取りました");
            state.request_shutdown();
        }
    });

    let mut stopped = server.state.subscribe_shutdown();
    let mut serve = std::pin::pin!(server.wait());
    let result = tokio::select! {
        r = &mut serve => r,
        _ = async {
            let _ = stopped.wait_for(|s| *s).await;
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        } => {
            log::warn!("接続の終了を待ちきれなかったため、強制的に停止します");
            Ok(())
        }
    };
    if let Err(e) = lock.remove_info(pid) {
        log::warn!("server.json を削除できませんでした: {e}");
    }
    log::info!("acm を停止しました");
    result.map_err(Into::into)
}

/// Entry point used by `main`: parses args, sets up logging and runs.
pub fn main_entry<I, S>(args: I) -> Result<(), Error>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args = parse_args(args)?;
    let paths = Paths::resolve()?;
    logging::init(&paths, !cfg!(debug_assertions))?;
    let config = Config::from_args(&args, paths);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run(config));
    if let Err(e) = &result {
        log::error!("{e}");
    }
    log::logger().flush();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let a = parse_args(["--no-browser", "--port", "5000", "--idle-timeout-secs", "3"]).unwrap();
        assert!(a.no_browser);
        assert_eq!(a.port, Some(5000));
        assert_eq!(a.idle_timeout_secs, Some(3));
        let d = parse_args(Vec::<String>::new()).unwrap();
        assert_eq!(
            d,
            Args {
                no_browser: false,
                port: None,
                idle_timeout_secs: None
            }
        );
        assert!(parse_args(["--port"]).is_err());
        assert!(parse_args(["--port", "x"]).is_err());
        assert!(parse_args(["--idle-timeout-secs", "0"]).is_err());
        assert!(parse_args(["--idle-timeout-secs", "604800"]).is_ok());
        assert!(parse_args(["--idle-timeout-secs", "604801"]).is_err());
        assert!(parse_args(["--idle-timeout-secs", "18446744073709551615"]).is_err());
        assert!(parse_args(["--bogus"]).is_err());
    }

    #[test]
    fn config_defaults() {
        let a = parse_args(Vec::<String>::new()).unwrap();
        let c = Config::from_args(&a, Paths::from_home("h"));
        assert_eq!(c.port, 0);
        assert!(c.open_browser);
        assert_eq!(c.idle_timeout, DEFAULT_IDLE_TIMEOUT);
    }
}
