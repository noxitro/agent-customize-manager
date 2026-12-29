//! The update of acm itself, as the screen sees it.
//!
//! The server does not look for updates: the window (`desktop` in the binary)
//! does, with Tauri's updater, and writes what it finds here. The screen reads
//! it with `GET /api/app-update` and asks for a check or the installation
//! through the same path. Without a window (`--no-browser`) nobody listens, and
//! the screen is told that updates are not supported.

use std::sync::{Mutex, MutexGuard};

use acm_core::text::Text;
use serde::Serialize;

/// Where the update of acm stands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Stage {
    /// Not checked yet.
    #[default]
    Idle,
    Checking,
    /// The last check found nothing newer.
    Latest,
    Downloading {
        version: String,
    },
    /// Downloaded and its signature verified; installed on request or when acm
    /// is closed.
    Ready {
        version: String,
    },
    /// acm is closing to be replaced.
    Installing {
        version: String,
    },
    Failed {
        problem: Text,
    },
}

/// What the screen asks the window for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Check,
    Install,
}

type Handler = Box<dyn Fn(Request) + Send + Sync>;

/// Shared between the server and the window.
#[derive(Default)]
pub struct AppUpdate {
    stage: Mutex<Stage>,
    handler: Mutex<Option<Handler>>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppUpdate {
    pub fn stage(&self) -> Stage {
        locked(&self.stage).clone()
    }

    pub fn set(&self, stage: Stage) {
        *locked(&self.stage) = stage;
    }

    /// The window takes the requests from now on.
    pub fn listen(&self, f: impl Fn(Request) + Send + Sync + 'static) {
        *locked(&self.handler) = Some(Box::new(f));
    }

    pub fn supported(&self) -> bool {
        locked(&self.handler).is_some()
    }

    /// Passes a request on; `false` when nobody listens.
    pub fn ask(&self, r: Request) -> bool {
        match &*locked(&self.handler) {
            Some(f) => {
                f(r);
                true
            }
            None => false,
        }
    }

    /// Starts a check unless one runs. A version that is already downloaded
    /// stays installable during a later check, so the stage is left alone then.
    /// `false`: there is nothing to start.
    pub fn begin_check(&self) -> bool {
        let mut s = locked(&self.stage);
        match &*s {
            Stage::Checking | Stage::Downloading { .. } | Stage::Installing { .. } => false,
            Stage::Ready { .. } => true,
            Stage::Idle | Stage::Latest | Stage::Failed { .. } => {
                *s = Stage::Checking;
                true
            }
        }
    }

    /// A failed check. `quiet` (the scheduled ones): back to "not checked" and
    /// only the log knows, so a PC that is offline is not told so every few
    /// hours. A version that is ready stays ready.
    pub fn fail(&self, problem: Text, quiet: bool) {
        let mut s = locked(&self.stage);
        if matches!(&*s, Stage::Ready { .. }) {
            return;
        }
        *s = if quiet {
            Stage::Idle
        } else {
            Stage::Failed { problem }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ready() -> Stage {
        Stage::Ready {
            version: "1.2.3".into(),
        }
    }

    #[test]
    fn requests_need_a_listener() {
        let u = AppUpdate::default();
        assert!(!u.supported());
        assert!(!u.ask(Request::Check));
        let n = Arc::new(AtomicUsize::new(0));
        let seen = n.clone();
        u.listen(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        assert!(u.supported() && u.ask(Request::Install));
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn one_check_at_a_time() {
        let u = AppUpdate::default();
        assert!(u.begin_check());
        assert_eq!(u.stage(), Stage::Checking);
        assert!(!u.begin_check());
    }

    #[test]
    fn a_ready_version_survives_a_later_check_and_its_failure() {
        let u = AppUpdate::default();
        u.set(ready());
        assert!(u.begin_check());
        assert_eq!(u.stage(), ready());
        u.fail(Text::verbatim("x"), false);
        assert_eq!(u.stage(), ready());
    }

    #[test]
    fn a_scheduled_failure_is_not_shown() {
        let u = AppUpdate::default();
        u.begin_check();
        u.fail(Text::verbatim("x"), true);
        assert_eq!(u.stage(), Stage::Idle);
        u.begin_check();
        u.fail(Text::verbatim("x"), false);
        assert!(matches!(u.stage(), Stage::Failed { .. }));
    }

    #[test]
    fn the_stage_is_sent_with_its_name() {
        let v = serde_json::to_value(ready()).unwrap();
        assert_eq!(v, serde_json::json!({"state": "ready", "version": "1.2.3"}));
    }
}
