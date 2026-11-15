//! Minimal HTTP/1.1 client for talking to an acm server on 127.0.0.1.
//!
//! Used by a second launch to ask the running instance for a fresh launch code,
//! and by the integration tests (which need full control over `Host`, `Origin`
//! and friends). It always sends `Connection: close` and reads to EOF.

use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Cap on the response size this client accepts.
const MAX_RESPONSE: usize = 4 * 1024 * 1024;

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
pub async fn send(port: u16, req: &Request<'_>, timeout: Duration) -> io::Result<Response> {
    tokio::time::timeout(timeout, send_inner(port, req))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "応答がありません"))?
}

async fn send_inner(port: u16, req: &Request<'_>) -> io::Result<Response> {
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
            return Err(invalid("応答が大きすぎます"));
        }
    }
    parse_response(&raw)
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn parse_response(raw: &[u8]) -> io::Result<Response> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| invalid("HTTP ヘッダーが不完全です"))?;
    let head =
        std::str::from_utf8(&raw[..split]).map_err(|_| invalid("HTTP ヘッダーが不正です"))?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| invalid("ステータス行が不正です"))?;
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

fn decode_chunked(mut data: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| invalid("chunk が不正です"))?;
        let size_str =
            std::str::from_utf8(&data[..line_end]).map_err(|_| invalid("chunk が不正です"))?;
        let size_hex = size_str.split(';').next().unwrap_or_default().trim();
        let size =
            usize::from_str_radix(size_hex, 16).map_err(|_| invalid("chunk の長さが不正です"))?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        let needed = size
            .checked_add(2)
            .ok_or_else(|| invalid("chunk の長さが不正です"))?;
        if data.len() < needed {
            return Err(invalid("chunk が途中で切れています"));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(parse_response(b"nonsense").is_err());
        // A chunk size of usize::MAX must not overflow.
        assert!(
            parse_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nab\r\n0\r\n\r\n"
            )
            .is_err()
        );
        assert!(parse_response(b"HTTP/1.1 abc\r\n\r\n").is_err());
    }
}
