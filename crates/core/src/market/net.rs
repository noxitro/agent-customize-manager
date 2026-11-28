//! Outbound HTTP for the marketplace (the only network access acm makes).
//!
//! Rules enforced here, whatever the adapters ask for:
//! - only `https` to the hosts in [`ALLOWED_HOSTS`] (default port, no user
//!   info), checked before connecting and again for every redirect;
//! - at most [`MAX_REDIRECTS`] redirects, each to an allowed URL;
//! - a connect and a total timeout, and at most [`MAX_BODY_BYTES`] of body;
//! - a generic User-Agent, no cookies, no `Referer`, no credentials of any
//!   kind (nothing reads a token, so nothing can send one);
//! - no proxy: `HTTP(S)_PROXY` and the like are ignored, so the connection
//!   goes to the allowed host itself.
//!
//! Adapters go through the [`Fetch`] trait so tests can replace the network.

use std::borrow::Cow;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use url::Url;

use crate::text;
use crate::text::{Lang, Localize, Text};

/// Hosts acm may contact. Everything else is refused before connecting.
pub const ALLOWED_HOSTS: [&str; 3] = [
    "registry.modelcontextprotocol.io",
    "api.github.com",
    "raw.githubusercontent.com",
];

/// Upper bound of one response body.
pub const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
/// Redirects followed per request (each one must be allowed too).
pub const MAX_REDIRECTS: usize = 5;
/// Connect timeout.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Total time for one request, body included.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Generic client name: no user, machine or path information.
pub const USER_AGENT: &str = concat!("agent-customize-manager/", env!("CARGO_PKG_VERSION"));

/// Which URLs may be requested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    https_hosts: Vec<String>,
    /// Tests only: also allow `http://127.0.0.1:<port>`.
    loopback_port: Option<u16>,
}

impl Policy {
    /// The policy of the shipped program: [`ALLOWED_HOSTS`] over https.
    pub fn production() -> Self {
        Self {
            https_hosts: ALLOWED_HOSTS.iter().map(|h| h.to_string()).collect(),
            loopback_port: None,
        }
    }

    /// Allows nothing at all (tests that must stay offline).
    pub fn deny_all() -> Self {
        Self {
            https_hosts: Vec::new(),
            loopback_port: None,
        }
    }

    /// Tests: plain http to one local port and nothing else.
    pub fn loopback_for_tests(port: u16) -> Self {
        Self {
            https_hosts: Vec::new(),
            loopback_port: Some(port),
        }
    }

    /// `true` when `url` may be requested.
    pub fn allows(&self, url: &Url) -> bool {
        if !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        match url.scheme() {
            "https" => {
                url.port().is_none()
                    && self
                        .https_hosts
                        .iter()
                        .any(|h| h.eq_ignore_ascii_case(host))
            }
            "http" => {
                self.loopback_port.is_some()
                    && url.port() == self.loopback_port
                    && host == "127.0.0.1"
            }
            _ => false,
        }
    }
}

/// One GET, optionally conditional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl FetchRequest {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            etag: None,
            last_modified: None,
        }
    }
}

/// A successful answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchOutcome {
    Fresh {
        body: Vec<u8>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
    /// 304 to a conditional request: the cached copy is still current.
    NotModified,
}

/// Why a request failed. The sentence ([`FetchError::text`]) is shown in the
/// UI, after the name of the catalog; `Display` is its Japanese (the logs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    NotAllowed,
    Redirect,
    TooLarge,
    Timeout,
    NotFound,
    /// 403 or 429: GitHub's limit for requests without a token.
    RateLimited(u16),
    Status(u16),
    Network,
}

impl FetchError {
    /// The reason in both languages (no end, like the other reasons).
    pub fn text(&self) -> Text {
        match self {
            FetchError::NotAllowed => {
                text!("許可していない接続先です", "The destination is not allowed")
            }
            FetchError::Redirect => text!(
                "許可していない接続先への転送を止めました",
                "acm stopped a redirect to a destination that is not allowed"
            ),
            FetchError::TooLarge => text!(
                "応答が大きすぎるため、読むのをやめました",
                "The response was too large, so acm stopped reading it"
            ),
            FetchError::Timeout => {
                text!("時間内に応答がありませんでした", "No response came in time")
            }
            FetchError::NotFound => text!(
                "見つかりませんでした(HTTP 404)",
                "It was not found (HTTP 404)"
            ),
            // The screen's button is not named (its name may change).
            FetchError::RateLimited(code) => text!(
                "回数の上限に達した可能性があります(HTTP {code})。しばらくしてから取得し直してください",
                "The request limit may have been reached (HTTP {code}). Fetch it again after a while",
                code = code,
            ),
            FetchError::Status(code) => text!(
                "取得できませんでした(HTTP {code})",
                "Could not fetch it (HTTP {code})",
                code = code,
            ),
            FetchError::Network => text!("接続できませんでした", "Could not connect"),
        }
    }
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text().ja())
    }
}

impl std::error::Error for FetchError {}

impl Localize for FetchError {
    fn localize(&self, l: Lang) -> Cow<'_, str> {
        Cow::Owned(self.text().pick(l).to_owned())
    }
}

/// The network as the adapters see it.
pub trait Fetch: Send + Sync {
    fn get(
        &self,
        req: FetchRequest,
    ) -> impl Future<Output = Result<FetchOutcome, FetchError>> + Send;
}

/// The real network client (reqwest with the OS's TLS).
#[derive(Debug, Clone)]
pub struct HttpFetcher {
    client: reqwest::Client,
    policy: Arc<Policy>,
    max_bytes: usize,
}

impl HttpFetcher {
    /// Client with the default limits. Building it does not touch the network.
    pub fn new(policy: Policy) -> Result<Self, FetchError> {
        Self::with_limits(policy, MAX_BODY_BYTES, REQUEST_TIMEOUT)
    }

    /// Client with explicit limits (tests).
    pub fn with_limits(
        policy: Policy,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<Self, FetchError> {
        let policy = Arc::new(policy);
        let p = policy.clone();
        // `previous()` lists the URLs already requested, so it is `n` while the
        // n-th redirect is being decided: up to MAX_REDIRECTS are followed.
        let redirect = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > MAX_REDIRECTS || !p.allows(attempt.url()) {
                attempt.error(FetchError::Redirect)
            } else {
                attempt.follow()
            }
        });
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(redirect)
            .referer(false)
            // Connect to the allowed hosts directly: a proxy from the
            // environment would be another host.
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT.min(timeout))
            .timeout(timeout)
            .build()
            .map_err(|_| FetchError::Network)?;
        Ok(Self {
            client,
            policy,
            max_bytes,
        })
    }

    async fn run(&self, req: FetchRequest) -> Result<FetchOutcome, FetchError> {
        let url = Url::parse(&req.url).map_err(|_| FetchError::NotAllowed)?;
        if !self.policy.allows(&url) {
            return Err(FetchError::NotAllowed);
        }
        let conditional = req.etag.is_some() || req.last_modified.is_some();
        let mut builder = self.client.get(url);
        if let Some(e) = &req.etag {
            builder = builder.header(reqwest::header::IF_NONE_MATCH, e);
        }
        if let Some(m) = &req.last_modified {
            builder = builder.header(reqwest::header::IF_MODIFIED_SINCE, m);
        }
        let mut res = builder.send().await.map_err(map_error)?;
        let status = res.status().as_u16();
        if status == 304 && conditional {
            return Ok(FetchOutcome::NotModified);
        }
        match status {
            200 => {}
            404 => return Err(FetchError::NotFound),
            403 | 429 => return Err(FetchError::RateLimited(status)),
            // A redirect that was not followed (e.g. to a non-http scheme).
            300..=399 => return Err(FetchError::Redirect),
            s => return Err(FetchError::Status(s)),
        }
        if res
            .content_length()
            .is_some_and(|n| n > self.max_bytes as u64)
        {
            return Err(FetchError::TooLarge);
        }
        let header = |name: reqwest::header::HeaderName| {
            res.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let etag = header(reqwest::header::ETAG);
        let last_modified = header(reqwest::header::LAST_MODIFIED);
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(map_error)? {
            if body.len() + chunk.len() > self.max_bytes {
                return Err(FetchError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(FetchOutcome::Fresh {
            body,
            etag,
            last_modified,
        })
    }
}

fn map_error(e: reqwest::Error) -> FetchError {
    if e.is_redirect() {
        FetchError::Redirect
    } else if e.is_timeout() {
        FetchError::Timeout
    } else {
        FetchError::Network
    }
}

impl Fetch for HttpFetcher {
    fn get(
        &self,
        req: FetchRequest,
    ) -> impl Future<Output = Result<FetchOutcome, FetchError>> + Send {
        self.run(req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(p: &Policy, u: &str) -> bool {
        p.allows(&Url::parse(u).unwrap())
    }

    #[test]
    fn production_policy_is_https_to_three_hosts() {
        let p = Policy::production();
        assert!(allowed(
            &p,
            "https://registry.modelcontextprotocol.io/v0.1/servers"
        ));
        assert!(allowed(&p, "https://api.github.com/repos/a/b"));
        assert!(allowed(&p, "https://RAW.githubusercontent.com/a/b/HEAD/x"));
        assert!(!allowed(&p, "http://api.github.com/repos/a/b"));
        assert!(!allowed(&p, "https://api.github.com:8443/"));
        assert!(!allowed(&p, "https://user:pw@api.github.com/"));
        assert!(!allowed(&p, "https://api.github.com.example.com/"));
        assert!(!allowed(&p, "https://github.com/a/b"));
        assert!(!allowed(&p, "http://127.0.0.1:80/"));
        assert!(!allowed(&p, "file:///C:/x"));
        assert!(!allowed(&p, "javascript:alert(1)"));
    }

    #[test]
    fn loopback_policy_is_one_port() {
        let p = Policy::loopback_for_tests(4567);
        assert!(allowed(&p, "http://127.0.0.1:4567/x"));
        assert!(!allowed(&p, "http://127.0.0.1:4568/x"));
        assert!(!allowed(&p, "http://localhost:4567/x"));
        assert!(!allowed(&p, "https://api.github.com/"));
        assert!(!allowed(&Policy::deny_all(), "https://api.github.com/"));
    }
}
