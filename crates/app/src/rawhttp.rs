//! Minimal HTTP/1.1 client for talking to an acm server on 127.0.0.1.
//!
//! Used by a second launch to ask the running instance for a fresh launch code,
//! and by the integration tests (which need full control over `Host`, `Origin`
//! and friends). It always sends `Connection: close` and reads to EOF.

use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use acm_core::text;
use acm_core::text::Text;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Cap on the response size this client accepts.
const MAX_RESPONSE: usize = 4 * 1024 * 1024;

/// Why a request failed.
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    /// Connecting, writing or reading failed.
    Io(io::Error),
    /// No answer in time, or not an answer this client reads.
    Proto(ProtoError),
}

impl From<io::Error> for HttpError {
    fn from(e: io::Error) -> Self {
        HttpError::Io(e)
    }
}

impl From<ProtoError> for HttpError {
    fn from(e: ProtoError) -> Self {
        HttpError::Proto(e)
    }
}

/// The OS's words for [`HttpError::Io`], Japanese for [`HttpError::Proto`]
/// (the logs and the tests).
impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Io(e) => e.fmt(f),
            HttpError::Proto(p) => p.fmt(f),
        }
    }
}

/// What was wrong with the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProtoError {
    /// Nothing came back in time.
    NoResponse,
    /// Over [`MAX_RESPONSE`].
    TooLarge,
    /// The header does not end.
    HeaderIncomplete,
    /// The header is not UTF-8.
    BadHeader,
    /// The status line has no status code.
    BadStatus,
    /// A chunk's size line is broken.
    BadChunk,
    /// A chunk's size is not a number (or too large).
    BadChunkLen,
    /// A chunk ends before its size.
    Truncated,
}

impl ProtoError {
    /// A reason without an end (it follows a sentence and `: `).
    pub fn text(&self) -> Text {
        match self {
            ProtoError::NoResponse => text!("応答がありません", "no response"),
            ProtoError::TooLarge => text!("応答が大きすぎます", "the response is too large"),
            ProtoError::HeaderIncomplete => {
                text!("HTTP ヘッダーが不完全です", "the HTTP header is incomplete")
            }
            ProtoError::BadHeader => {
                text!("HTTP ヘッダーが不正です", "the HTTP header is not valid")
            }
            ProtoError::BadStatus => {
                text!("ステータス行が不正です", "the status line is not valid")
            }
            ProtoError::BadChunk => text!("chunk が不正です", "a chunk is not valid"),
            ProtoError::BadChunkLen => {
                text!("chunk の長さが不正です", "a chunk length is not valid")
            }
            ProtoError::Truncated => text!("chunk が途中で切れています", "a chunk is cut short"),
        }
    }
}

/// Japanese (the logs and the tests).
impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text().ja())
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    /// Header names are lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// First value of header `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Body as UTF-8 text (lossy).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// A request to send. `host: None` omits the `Host` header entirely.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub host: Option<String>,
    pub headers: Vec<(&'a str, String)>,
    pub body: &'a [u8],
}

impl<'a> Request<'a> {
    /// Request with the correct `Host` for `port`.
    pub fn new(method: &'a str, path: &'a str, port: u16) -> Self {
        Self {
            method,
            path,
            host: Some(format!("127.0.0.1:{port}")),
            headers: Vec::new(),
            body: b"",
        }
    }

    pub fn header(mut self, name: &'a str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn host(mut self, host: Option<&str>) -> Self {
        self.host = host.map(str::to_string);
        self
    }
}

/// Sends `req` to `127.0.0.1:port` and reads the whole response.
pub async fn send(port: u16, req: &Request<'_>, timeout: Duration) -> Result<Response, HttpError> {
    tokio::time::timeout(timeout, send_inner(port, req))
        .await
        .map_err(|_| ProtoError::NoResponse)?
}

async fn send_inner(port: u16, req: &Request<'_>) -> Result<Response, HttpError> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    let mut head = format!("{} {} HTTP/1.1\r\n", req.method, req.path);
    if let Some(host) = &req.host {
        head.push_str(&format!("Host: {host}\r\n"));
    }
    for (k, v) in &req.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        req.body.len()
    ));
    // One write: a server that answers before reading the body (a refused
    // request) may close the connection, and a second write would fail.
    let mut out = head.into_bytes();
    out.extend_from_slice(req.body);
    stream.write_all(&out).await?;
    stream.flush().await?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if raw.len() > MAX_RESPONSE {
            return Err(ProtoError::TooLarge.into());
        }
    }
    Ok(parse_response(&raw)?)
}

fn parse_response(raw: &[u8]) -> Result<Response, ProtoError> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(ProtoError::HeaderIncomplete)?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| ProtoError::BadHeader)?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or(ProtoError::BadStatus)?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let rest = &raw[split + 4..];
    let chunked = headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.eq_ignore_ascii_case("chunked"));
    let body = if chunked {
        decode_chunked(rest)?
    } else {
        rest.to_vec()
    };
    Ok(Response {
        status,
        headers,
        body,
    })
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, ProtoError> {
    let mut out = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(ProtoError::BadChunk)?;
        let size_str = std::str::from_utf8(&data[..line_end]).map_err(|_| ProtoError::BadChunk)?;
        let size_hex = size_str.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| ProtoError::BadChunkLen)?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        let needed = size.checked_add(2).ok_or(ProtoError::BadChunkLen)?;
        if data.len() < needed {
            return Err(ProtoError::Truncated);
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every variant, with no wildcard: a new variant must be added here.
    fn index(e: &ProtoError) -> usize {
        match e {
            ProtoError::NoResponse => 0,
            ProtoError::TooLarge => 1,
            ProtoError::HeaderIncomplete => 2,
            ProtoError::BadHeader => 3,
            ProtoError::BadStatus => 4,
            ProtoError::BadChunk => 5,
            ProtoError::BadChunkLen => 6,
            ProtoError::Truncated => 7,
        }
    }
    const VARIANTS: usize = 8;

    pub(crate) fn samples() -> Vec<ProtoError> {
        vec![
            ProtoError::NoResponse,
            ProtoError::TooLarge,
            ProtoError::HeaderIncomplete,
            ProtoError::BadHeader,
            ProtoError::BadStatus,
            ProtoError::BadChunk,
            ProtoError::BadChunkLen,
            ProtoError::Truncated,
        ]
    }

    #[test]
    fn every_proto_error_has_english() {
        let samples = samples();
        let mut seen: Vec<usize> = samples.iter().map(index).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, (0..VARIANTS).collect::<Vec<_>>());
        for e in &samples {
            crate::tests::assert_english(&e.text(), &format!("{e:?}"));
            assert_eq!(e.to_string(), e.text().ja());
            assert_eq!(HttpError::from(*e).to_string(), e.text().ja());
        }
        // The OS's words are shown as they are.
        let io = HttpError::from(io::Error::other("refused"));
        assert_eq!(io.to_string(), "refused");
    }

    #[test]
    fn parses_plain_and_chunked() {
        let r =
            parse_response(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\nhello").unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.header("content-type"), Some("text/plain"));
        assert_eq!(r.text(), "hello");

        let r = parse_response(
            b"HTTP/1.1 201 Created\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(r.status, 201);
        assert_eq!(r.text(), "abcde");
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(
            parse_response(b"nonsense").unwrap_err(),
            ProtoError::HeaderIncomplete
        );
        // A chunk size of usize::MAX must not overflow.
        assert_eq!(
            parse_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nab\r\n0\r\n\r\n"
            )
            .unwrap_err(),
            ProtoError::BadChunkLen
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 abc\r\n\r\n").unwrap_err(),
            ProtoError::BadStatus
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\xff\r\n\r\n").unwrap_err(),
            ProtoError::BadHeader
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab")
                .unwrap_err(),
            ProtoError::Truncated
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n")
                .unwrap_err(),
            ProtoError::BadChunkLen
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3").unwrap_err(),
            ProtoError::BadChunk
        );
    }

    #[tokio::test]
    async fn a_closed_port_is_the_os_s_error() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let req = Request::new("GET", "/", port);
        // Windows retries a refused connection for about two seconds.
        let r = send(port, &req, Duration::from_secs(10)).await;
        assert!(matches!(r, Err(HttpError::Io(_))), "{r:?}");
    }

    #[tokio::test]
    async fn no_answer_in_time_is_no_response() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // Accepts, then says nothing.
        let held = tokio::spawn(async move {
            let (s, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(s);
        });
        let req = Request::new("GET", "/", port);
        let r = send(port, &req, Duration::from_millis(200)).await;
        assert!(
            matches!(r, Err(HttpError::Proto(ProtoError::NoResponse))),
            "{r:?}"
        );
        held.abort();
    }
}
