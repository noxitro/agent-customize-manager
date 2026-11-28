//! One-time launch codes and session tokens.
//!
//! The browser is opened with `/?code=<one-time code>`. The server swaps a valid,
//! unused code for a session token that lives in an `HttpOnly; SameSite=Strict`
//! cookie. Every secret is 256 bits from the OS RNG and every comparison is done in
//! constant time. Secrets are never logged.

use std::fmt;
use std::time::{Duration, Instant};

use acm_core::text;
use acm_core::text::Text;
use subtle::ConstantTimeEq;

/// How long an unused launch code stays valid.
pub const CODE_TTL: Duration = Duration::from_secs(5 * 60);
/// Upper bound on outstanding launch codes (relaunches issue new ones).
const MAX_CODES: usize = 16;
/// Upper bound on live sessions; the oldest is dropped beyond this.
const MAX_SESSIONS: usize = 32;

/// Error from the OS random number generator (with the generator's own
/// words, not translated).
#[derive(Debug, thiserror::Error)]
pub struct RandomError(pub(crate) String);

impl RandomError {
    pub fn text(&self) -> Text {
        text!(
            "OS の乱数を取得できません: {why}",
            "Could not get random numbers from the OS: {why}",
            why = self.0,
        )
    }
}

/// Japanese (the logs).
impl fmt::Display for RandomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text().ja())
    }
}

/// Returns 32 random bytes from the OS, hex encoded (64 chars).
pub fn random_token() -> Result<String, RandomError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| RandomError(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Constant-time string comparison (the length itself is not secret).
pub fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

#[derive(Debug, Default)]
pub struct Auth {
    codes: Vec<(String, Instant)>,
    sessions: Vec<String>,
}

impl Auth {
    /// Issues a new single-use launch code.
    pub fn issue_code(&mut self) -> Result<String, RandomError> {
        self.prune(Instant::now());
        if self.codes.len() >= MAX_CODES {
            self.codes.remove(0);
        }
        let code = random_token()?;
        self.codes.push((code.clone(), Instant::now()));
        Ok(code)
    }

    /// Consumes `code` if it is outstanding and unexpired.
    pub fn redeem_code(&mut self, code: &str) -> bool {
        self.redeem_code_at(code, Instant::now())
    }

    fn redeem_code_at(&mut self, code: &str, now: Instant) -> bool {
        self.prune(now);
        // Compare against every entry so timing does not reveal the position.
        let mut hit = None;
        for (i, (c, _)) in self.codes.iter().enumerate() {
            if ct_eq(c, code) {
                hit = Some(i);
            }
        }
        match hit {
            Some(i) => {
                self.codes.remove(i);
                true
            }
            None => false,
        }
    }

    /// Creates a new session token.
    pub fn create_session(&mut self) -> Result<String, RandomError> {
        if self.sessions.len() >= MAX_SESSIONS {
            self.sessions.remove(0);
        }
        let token = random_token()?;
        self.sessions.push(token.clone());
        Ok(token)
    }

    /// `true` if `token` is a live session.
    pub fn is_session(&self, token: &str) -> bool {
        self.sessions
            .iter()
            .fold(false, |acc, s| acc | ct_eq(s, token))
    }

    fn prune(&mut self, now: Instant) {
        self.codes
            .retain(|(_, issued)| now.saturating_duration_since(*issued) < CODE_TTL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_hex() {
        let a = random_token().unwrap();
        let b = random_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn code_is_single_use() {
        let mut auth = Auth::default();
        let code = auth.issue_code().unwrap();
        assert!(!auth.redeem_code("wrong"));
        assert!(auth.redeem_code(&code));
        assert!(!auth.redeem_code(&code));
    }

    #[test]
    fn code_expires() {
        let mut auth = Auth::default();
        let code = auth.issue_code().unwrap();
        let later = Instant::now() + CODE_TTL + Duration::from_secs(1);
        assert!(!auth.redeem_code_at(&code, later));
    }

    #[test]
    fn sessions_validate() {
        let mut auth = Auth::default();
        let t = auth.create_session().unwrap();
        assert!(auth.is_session(&t));
        assert!(!auth.is_session(""));
        assert!(!auth.is_session(&t[..63]));
    }

    #[test]
    fn random_error_reads_in_both_languages() {
        let e = RandomError("no entropy".into());
        crate::tests::assert_english(&e.text(), "RandomError");
        assert_eq!(e.to_string(), "OS の乱数を取得できません: no entropy");
        assert_eq!(
            e.text().en(),
            "Could not get random numbers from the OS: no entropy"
        );
    }

    #[test]
    fn ct_eq_basics() {
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert!(!ct_eq("abc", "abcd"));
    }
}
