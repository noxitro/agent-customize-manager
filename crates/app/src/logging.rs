//! Tiny logger: stderr in debug builds, `~/.acm/acm.log` in release builds.
//!
//! The log file is appended to and rotated once it passes [`MAX_LOG_BYTES`]
//! (the previous file is kept as `acm.log.old`). Callers must never log tokens,
//! launch codes or the relaunch secret.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use acm_core::paths::Paths;
use log::{LevelFilter, Log, Metadata, Record};

/// Size at which the log file is rotated.
pub const MAX_LOG_BYTES: u64 = 512 * 1024;

enum Sink {
    Stderr,
    File(File),
}

struct Logger {
    sink: Mutex<Sink>,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("{} {:5} {}\n", timestamp(), record.level(), record.args());
        let mut sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        let _ = match &mut *sink {
            Sink::Stderr => io::stderr().write_all(line.as_bytes()),
            Sink::File(f) => f.write_all(line.as_bytes()),
        };
    }

    fn flush(&self) {
        let mut sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        let _ = match &mut *sink {
            Sink::Stderr => io::stderr().flush(),
            Sink::File(f) => f.flush(),
        };
    }
}

/// Installs the logger. `to_file` selects `~/.acm/acm.log` instead of stderr.
pub fn init(paths: &Paths, to_file: bool) -> io::Result<()> {
    let sink = if to_file {
        paths.ensure_state_dir()?;
        let path = paths.log_file();
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
            std::fs::rename(&path, path.with_extension("log.old"))?;
        }
        Sink::File(OpenOptions::new().create(true).append(true).open(path)?)
    } else {
        Sink::Stderr
    };
    let logger = Box::new(Logger {
        sink: Mutex::new(sink),
    });
    // A second init (e.g. in tests) keeps the first logger; that is fine.
    if log::set_boxed_logger(logger).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    Ok(())
}

/// UTC timestamp `YYYY-MM-DDTHH:MM:SSZ` without pulling in a date crate.
fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_utc(secs)
}

fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_instants() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
