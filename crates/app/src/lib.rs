//! acm application: local HTTP server that serves the embedded UI and API.

pub mod app_update;
pub mod auth;
pub mod instance;
pub mod lang;
pub mod logging;
pub mod notify;
pub mod prefs;
pub mod rawhttp;
pub mod server;

use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use acm_core::paths::{Paths, PathsError};
use acm_core::text;
use acm_core::text::{Lang, Text};
use tokio::net::TcpListener;

use crate::auth::RandomError;
use crate::instance::RelaunchError;

/// Idle time after which a server without a window stops by itself.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Largest accepted `--idle-timeout-secs` (7 days).
pub const MAX_IDLE_TIMEOUT_SECS: u64 = 7 * 24 * 60 * 60;

/// How long a second launch waits for the running instance to answer.
const RELAUNCH_WAIT: Duration = Duration::from_secs(5);

/// Upper bound on draining connections after a shutdown request.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Command-line options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Only serve, and print the URL to stderr instead of opening the window
    /// (development and tests).
    pub no_browser: bool,
    /// Fixed port for development (default: random).
    pub port: Option<u16>,
    /// Idle timeout override in seconds (tests and development).
    pub idle_timeout_secs: Option<u64>,
}

/// The usage line, shown after an argument acm does not know.
pub fn usage() -> Text {
    text!(
        "使い方: acm [--no-browser] [--port <番号>] [--idle-timeout-secs <秒>]",
        "Usage: acm [--no-browser] [--port <number>] [--idle-timeout-secs <seconds>]",
    )
}

/// A command line acm does not accept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgError {
    /// `--port` without a value.
    PortMissing,
    /// `--port` with a value that is not a port number.
    PortInvalid(String),
    /// `--idle-timeout-secs` without a value.
    IdleMissing,
    /// `--idle-timeout-secs` with a value that is not a number of seconds.
    IdleInvalid(String),
    /// `--idle-timeout-secs 0`.
    IdleZero,
    /// `--idle-timeout-secs` over [`MAX_IDLE_TIMEOUT_SECS`].
    IdleTooLong,
    /// An argument acm does not know.
    Unknown(String),
}

impl ArgError {
    /// The sentence (without the usage line; see [`StartError::text`]).
    pub fn text(&self) -> Text {
        match self {
            ArgError::PortMissing => text!("--port には番号が必要です", "--port needs a number"),
            ArgError::PortInvalid(v) => text!(
                "--port の値が不正です: {v}",
                "--port has an invalid value: {v}",
                v = v,
            ),
            ArgError::IdleMissing => text!(
                "--idle-timeout-secs には秒数が必要です",
                "--idle-timeout-secs needs a number of seconds",
            ),
            ArgError::IdleInvalid(v) => text!(
                "--idle-timeout-secs の値が不正です: {v}",
                "--idle-timeout-secs has an invalid value: {v}",
                v = v,
            ),
            ArgError::IdleZero => text!(
                "--idle-timeout-secs は 1 以上にしてください",
                "--idle-timeout-secs must be 1 or more",
            ),
            ArgError::IdleTooLong => text!(
                "--idle-timeout-secs は {max}(7 日)以下にしてください",
                "--idle-timeout-secs must be {max} (7 days) or less",
                max = MAX_IDLE_TIMEOUT_SECS,
            ),
            ArgError::Unknown(a) => text!("不明な引数です: {a}", "Unknown argument: {a}", a = a),
        }
    }
}

/// Japanese (the logs and the tests).
impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text().ja())
    }
}

/// Parses command-line arguments (without the program name).
pub fn parse_args<I, S>(args: I) -> Result<Args, ArgError>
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
                let v = it.next().ok_or(ArgError::PortMissing)?;
                out.port = Some(v.parse().map_err(|_| ArgError::PortInvalid(v))?);
            }
            "--idle-timeout-secs" => {
                let v = it.next().ok_or(ArgError::IdleMissing)?;
                let secs: u64 = v.parse().map_err(|_| ArgError::IdleInvalid(v))?;
                if secs == 0 {
                    return Err(ArgError::IdleZero);
                }
                if secs > MAX_IDLE_TIMEOUT_SECS {
                    return Err(ArgError::IdleTooLong);
                }
                out.idle_timeout_secs = Some(secs);
            }
            _ => return Err(ArgError::Unknown(arg)),
        }
    }
    Ok(out)
}

/// Why acm could not start (or stopped with an error).
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The command line.
    Args(ArgError),
    /// No home folder was found.
    NoHome(PathsError),
    /// The log file could not be opened.
    Logging(io::Error),
    /// Another acm holds the lock but gave no launch code.
    Relaunch(RelaunchError),
    /// The port could not be opened.
    Bind(io::Error),
    /// The OS gave no random numbers.
    Random(RandomError),
    /// The server failed to start, or stopped with an error.
    Server(io::Error),
    /// `server.json` could not be written.
    Info(io::Error),
    /// The async runtime could not be made.
    Runtime(io::Error),
    /// The window could not be made (no WebView2 runtime, ...).
    Window(io::Error),
}

impl StartError {
    /// The headline: what failed. An unknown argument gets the usage on
    /// the next line.
    pub fn text(&self) -> Text {
        match self {
            StartError::Args(e @ ArgError::Unknown(_)) => text!(
                "{e}\n{usage}",
                "{e}\n{usage}",
                e = e.text(),
                usage = usage(),
            ),
            StartError::Args(e) => e.text(),
            StartError::NoHome(e) => e.text(),
            StartError::Logging(_) => text!(
                "ログファイル ~/.acm/acm.log を開けませんでした",
                "Could not open the log file ~/.acm/acm.log",
            ),
            StartError::Relaunch(e) => e.text(),
            StartError::Bind(_) => text!(
                "127.0.0.1 で待ち受けられませんでした",
                "Could not listen on 127.0.0.1",
            ),
            StartError::Random(e) => e.text(),
            StartError::Server(e) => match random_of(e) {
                Some(r) => r.text(),
                None => text!("サーバーを動かせませんでした", "Could not run the server"),
            },
            StartError::Info(_) => text!(
                "~/.acm/server.json を書き込めませんでした",
                "Could not write ~/.acm/server.json",
            ),
            StartError::Runtime(_) => text!(
                "非同期の実行環境を用意できませんでした",
                "Could not set up the async runtime",
            ),
            StartError::Window(_) => text!(
                "画面を開けませんでした。Microsoft Edge WebView2 ランタイムが入っているか確かめてください",
                "Could not open the window. Check that the Microsoft Edge WebView2 runtime is installed",
            ),
        }
    }

    /// What the OS said about it, in the OS's language (not translated).
    pub fn detail(&self) -> Option<String> {
        match self {
            StartError::Args(_) | StartError::NoHome(_) | StartError::Random(_) => None,
            // Its words are in the headline already ([`StartError::text`]).
            StartError::Server(e) if random_of(e).is_some() => None,
            StartError::Relaunch(e) => e.detail(),
            StartError::Logging(e)
            | StartError::Bind(e)
            | StartError::Server(e)
            | StartError::Info(e)
            | StartError::Runtime(e)
            | StartError::Window(e) => Some(e.to_string()),
        }
    }

    /// The headline and, when there is one, the detail on the next line
    /// (stderr).
    pub fn message(&self) -> Text {
        match self.detail() {
            Some(d) => text!(
                "{t}\n詳細: {d}",
                "{t}\nDetails: {d}",
                t = self.text(),
                d = d,
            ),
            None => self.text(),
        }
    }
}

/// The [`RandomError`] a server start failed with (its first launch code),
/// told like [`StartError::Random`] rather than as the OS's words (its
/// `Display` is Japanese).
fn random_of(e: &io::Error) -> Option<&RandomError> {
    e.get_ref().and_then(|i| i.downcast_ref::<RandomError>())
}

/// Japanese (the logs and the tests).
impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message().ja())
    }
}

/// A launch that failed, and the language to say it in.
#[derive(Debug)]
pub struct Failure {
    /// The language of the launch ([`lang::startup_lang`]).
    pub lang: Lang,
    pub error: StartError,
}

/// The message in the language of the launch (stderr).
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.error.message().pick(self.lang))
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// Resolved runtime configuration.
#[derive(Debug, Clone)]
pub struct Config {
    pub paths: Paths,
    /// The language of the notices of this launch.
    pub lang: Lang,
    pub port: u16,
    pub open_browser: bool,
    pub idle_timeout: Duration,
}

impl Config {
    pub fn from_args(args: &Args, paths: Paths, lang: Lang) -> Self {
        Self {
            paths,
            lang,
            port: args.port.unwrap_or(0),
            open_browser: !args.no_browser,
            idle_timeout: args.idle_timeout_secs.map(Duration::from_secs).unwrap_or(
                if args.no_browser {
                    DEFAULT_IDLE_TIMEOUT
                } else {
                    // acm runs as long as its window is open.
                    Duration::MAX
                },
            ),
        }
    }
}

/// URL that opens the UI and redeems `code`.
pub fn launch_url(port: u16, code: &str) -> String {
    format!("http://127.0.0.1:{port}/?code={code}")
}

/// Opens the browser at `url`, or prints it to stderr with `--no-browser`.
/// When the browser cannot be started the URL is printed and, in release builds
/// (no console), shown in a message box in `lang`; `wait` blocks until it is
/// closed (the caller is about to exit), otherwise the box runs on its own thread.
pub fn open_ui(url: &str, open_browser: bool, wait: bool, lang: Lang) {
    if open_browser {
        match open::that_detached(url) {
            Ok(()) => return,
            Err(e) => {
                log::error!("ブラウザを開けませんでした: {e}");
                if notify::ENABLED {
                    // The URL carries a one-time code: show it, never log it.
                    let text = notify::browser_failed_text(url, lang);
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

/// What a launch turned into, told to the caller of [`run_with`] once.
pub enum Opened {
    /// This process serves; `url` opens the screen.
    Own {
        url: String,
        state: Arc<server::AppState>,
    },
    /// Another acm serves; `url` opens its screen.
    Other { url: String },
}

/// Full launch with the screen in the default browser, or its URL on stderr.
pub async fn run(config: Config) -> Result<(), StartError> {
    let (open_browser, lang) = (config.open_browser, config.lang);
    run_with(config, move |opened| match opened {
        Opened::Own { url, .. } => open_ui(&url, open_browser, false, lang),
        Opened::Other { url } => open_ui(&url, open_browser, true, lang),
    })
    .await
}

/// Full launch: reuse a running instance, or become the server. `opened` runs
/// once the screen can be opened.
pub async fn run_with(config: Config, opened: impl FnOnce(Opened)) -> Result<(), StartError> {
    let lock = match instance::acquire_or_ask(&config.paths, RELAUNCH_WAIT)
        .await
        .map_err(StartError::Relaunch)?
    {
        instance::Launch::Serve(lock) => *lock,
        instance::Launch::Running { port, code } => {
            log::info!("起動中の acm(ポート {port})の画面を開き直します");
            opened(Opened::Other {
                url: launch_url(port, &code),
            });
            return Ok(());
        }
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port))
        .await
        .map_err(StartError::Bind)?;
    let secret = auth::random_token().map_err(StartError::Random)?;
    let server = server::start(
        listener,
        secret.clone(),
        config.idle_timeout,
        config.paths.clone(),
    )
    .await
    .map_err(StartError::Server)?;
    let pid = std::process::id();
    lock.write_info(&instance::ServerInfo {
        pid,
        port: server.port,
        relaunch_secret: secret,
    })
    .map_err(StartError::Info)?;
    log::info!(
        "acm {} を 127.0.0.1:{} で起動しました",
        env!("CARGO_PKG_VERSION"),
        server.port
    );
    opened(Opened::Own {
        url: launch_url(server.port, &server.initial_code),
        state: server.state.clone(),
    });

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
    result.map_err(StartError::Server)
}

/// Runs `launch` to its end on a runtime of this thread.
pub fn block_on(launch: impl Future<Output = Result<(), StartError>>) -> Result<(), StartError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(StartError::Runtime)
        .and_then(|runtime| runtime.block_on(launch))
}

/// Entry point used by `main`: decides the language, parses args, sets up
/// logging and runs: with `--no-browser` only the server, otherwise `window`.
/// A failure carries the language to tell it in.
pub fn main_entry<I, S>(
    args: I,
    window: impl FnOnce(Config) -> Result<(), StartError>,
) -> Result<(), Failure>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    // The language comes first, so that every failure below is told in it.
    let paths = Paths::resolve();
    let lang = lang::startup_lang(paths.as_ref().ok());
    let fail = |error| Failure { lang, error };
    let args = parse_args(args).map_err(|e| fail(StartError::Args(e)))?;
    let paths = paths.map_err(|e| fail(StartError::NoHome(e)))?;
    logging::init(&paths, !cfg!(debug_assertions)).map_err(|e| fail(StartError::Logging(e)))?;
    let config = Config::from_args(&args, paths, lang);
    let result = if config.open_browser {
        window(config)
    } else {
        block_on(run(config))
    };
    if let Err(e) = &result {
        // Logs stay in Japanese, whatever the language of the launch.
        match e.detail() {
            Some(d) => log::error!("{}(詳細: {d})", e.text().ja()),
            None => log::error!("{}", e.text().ja()),
        }
    }
    log::logger().flush();
    result.map_err(fail)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use acm_core::text::has_japanese;

    /// Both languages are there, and the English holds no Japanese.
    pub(crate) fn assert_english(t: &Text, what: &str) {
        assert!(!t.ja().is_empty(), "{what}: no Japanese");
        assert!(!t.en().is_empty(), "{what}: no English");
        assert!(!has_japanese(t.en()), "{what}: {}", t.en());
    }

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
        assert_eq!(parse_args(["--port"]), Err(ArgError::PortMissing));
        assert_eq!(
            parse_args(["--port", "x"]),
            Err(ArgError::PortInvalid("x".into()))
        );
        assert_eq!(
            parse_args(["--idle-timeout-secs"]),
            Err(ArgError::IdleMissing)
        );
        assert_eq!(
            parse_args(["--idle-timeout-secs", "0"]),
            Err(ArgError::IdleZero)
        );
        assert!(parse_args(["--idle-timeout-secs", "604800"]).is_ok());
        assert_eq!(
            parse_args(["--idle-timeout-secs", "604801"]),
            Err(ArgError::IdleTooLong)
        );
        assert_eq!(
            parse_args(["--idle-timeout-secs", "18446744073709551615"]),
            Err(ArgError::IdleTooLong)
        );
        assert_eq!(
            parse_args(["--idle-timeout-secs", "-1"]),
            Err(ArgError::IdleInvalid("-1".into()))
        );
        assert_eq!(
            parse_args(["--bogus"]),
            Err(ArgError::Unknown("--bogus".into()))
        );
    }

    #[test]
    fn argument_errors_read_as_before_in_japanese() {
        assert_eq!(
            ArgError::PortInvalid("x".into()).to_string(),
            "--port の値が不正です: x"
        );
        assert_eq!(
            ArgError::IdleTooLong.to_string(),
            "--idle-timeout-secs は 604800(7 日)以下にしてください"
        );
        let t = StartError::Args(ArgError::Unknown("--bogus".into())).text();
        assert_eq!(
            t.ja(),
            "不明な引数です: --bogus\n使い方: acm [--no-browser] [--port <番号>] [--idle-timeout-secs <秒>]"
        );
        assert_eq!(
            t.en(),
            "Unknown argument: --bogus\nUsage: acm [--no-browser] [--port <number>] [--idle-timeout-secs <seconds>]"
        );
        // Only an unknown argument gets the usage.
        assert_eq!(
            StartError::Args(ArgError::PortMissing).text(),
            ArgError::PortMissing.text()
        );
    }

    #[test]
    fn config_defaults() {
        let a = parse_args(Vec::<String>::new()).unwrap();
        let c = Config::from_args(&a, Paths::from_home("h"), Lang::En);
        assert_eq!(c.port, 0);
        assert!(c.open_browser);
        assert_eq!(c.idle_timeout, Duration::MAX, "runs as long as its window");
        assert_eq!(c.lang, Lang::En);
        let a = parse_args(["--no-browser"]).unwrap();
        let c = Config::from_args(&a, Paths::from_home("h"), Lang::En);
        assert_eq!(c.idle_timeout, DEFAULT_IDLE_TIMEOUT);
    }

    /// Every variant, with no wildcard: a new variant must be added here.
    fn arg_index(e: &ArgError) -> usize {
        match e {
            ArgError::PortMissing => 0,
            ArgError::PortInvalid(_) => 1,
            ArgError::IdleMissing => 2,
            ArgError::IdleInvalid(_) => 3,
            ArgError::IdleZero => 4,
            ArgError::IdleTooLong => 5,
            ArgError::Unknown(_) => 6,
        }
    }
    const ARG_VARIANTS: usize = 7;

    fn arg_samples() -> Vec<ArgError> {
        vec![
            ArgError::PortMissing,
            ArgError::PortInvalid("x".into()),
            ArgError::IdleMissing,
            ArgError::IdleInvalid("y".into()),
            ArgError::IdleZero,
            ArgError::IdleTooLong,
            ArgError::Unknown("--bogus".into()),
        ]
    }

    /// Every variant, with no wildcard: a new variant must be added here.
    fn start_index(e: &StartError) -> usize {
        match e {
            StartError::Args(_) => 0,
            StartError::NoHome(_) => 1,
            StartError::Logging(_) => 2,
            StartError::Relaunch(_) => 3,
            StartError::Bind(_) => 4,
            StartError::Random(_) => 5,
            StartError::Server(_) => 6,
            StartError::Info(_) => 7,
            StartError::Runtime(_) => 8,
            StartError::Window(_) => 9,
        }
    }
    const START_VARIANTS: usize = 10;

    /// A sample of each variant (ASCII arguments; every argument error and
    /// every relaunch error).
    pub(crate) fn start_samples() -> Vec<StartError> {
        let os = || io::Error::other("os says no");
        let mut v: Vec<StartError> = arg_samples().into_iter().map(StartError::Args).collect();
        v.extend(
            crate::instance::tests::samples()
                .into_iter()
                .map(StartError::Relaunch),
        );
        v.extend([
            StartError::NoHome(PathsError::NoHome),
            StartError::Logging(os()),
            StartError::Bind(os()),
            StartError::Random(RandomError("no entropy".into())),
            StartError::Server(os()),
            // The first launch code (`server::start_with_options`).
            StartError::Server(io::Error::other(RandomError("no entropy".into()))),
            StartError::Info(os()),
            StartError::Runtime(os()),
            StartError::Window(os()),
        ]);
        v
    }

    #[test]
    fn every_argument_error_has_english() {
        let samples = arg_samples();
        let mut seen: Vec<usize> = samples.iter().map(arg_index).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, (0..ARG_VARIANTS).collect::<Vec<_>>());
        for e in &samples {
            assert_english(&e.text(), &format!("{e:?}"));
        }
        assert_english(&usage(), "usage");
    }

    #[test]
    fn every_start_error_has_english() {
        let samples = start_samples();
        let mut seen: Vec<usize> = samples.iter().map(start_index).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, (0..START_VARIANTS).collect::<Vec<_>>());
        for e in &samples {
            let what = format!("{e:?}");
            assert_english(&e.text(), &what);
            assert_english(&e.message(), &what);
        }
    }

    #[test]
    fn the_detail_is_the_os_s_words_on_the_next_line() {
        let e = StartError::Bind(io::Error::other("address in use"));
        assert_eq!(e.detail().as_deref(), Some("address in use"));
        assert_eq!(
            e.message().en(),
            "Could not listen on 127.0.0.1\nDetails: address in use"
        );
        assert_eq!(
            e.to_string(),
            "127.0.0.1 で待ち受けられませんでした\n詳細: address in use"
        );
        assert_eq!(StartError::Args(ArgError::IdleZero).detail(), None);
    }

    /// The server's first launch code comes back as an I/O error that holds
    /// a [`RandomError`]: it is told as one, not as the OS's words.
    #[test]
    fn a_random_error_from_the_server_start_is_told_as_one() {
        let r = || RandomError("no entropy".into());
        let e = StartError::Server(io::Error::other(r()));
        assert_eq!(e.text(), StartError::Random(r()).text());
        assert_eq!(e.detail(), None);
        assert_eq!(
            e.message().en(),
            "Could not get random numbers from the OS: no entropy"
        );
        // Any other error of the server keeps its words as the detail.
        let e = StartError::Server(io::Error::other("os says no"));
        assert_eq!(e.text().en(), "Could not run the server");
        assert_eq!(e.detail().as_deref(), Some("os says no"));
    }

    #[test]
    fn a_failure_is_told_in_its_language() {
        let f = |lang| Failure {
            lang,
            error: StartError::Args(ArgError::Unknown("--bogus".into())),
        };
        let en = f(Lang::En).to_string();
        assert!(
            en.starts_with("Unknown argument: --bogus\nUsage: acm"),
            "{en}"
        );
        assert!(!has_japanese(&en), "{en}");
        let ja = f(Lang::Ja).to_string();
        assert!(
            ja.starts_with("不明な引数です: --bogus\n使い方: acm"),
            "{ja}"
        );
    }
}
