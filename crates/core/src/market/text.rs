//! Cleaning of strings that come from a marketplace (untrusted input).
//!
//! The UI renders every string as text, never as HTML. Here they are also cut
//! to a sane length and stripped of control and bidirectional-override
//! characters, and links are reduced to plain `https` URLs.

use url::Url;

/// Longest name / title / version / catalog label kept.
pub const MAX_NAME: usize = 200;
/// Longest one-line description kept for the list.
pub const MAX_DESCRIPTION: usize = 1_000;
/// Longest link kept.
pub const MAX_URL: usize = 2_048;
/// Largest multi-line text (SKILL.md body) kept, in bytes.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Characters that are never kept: C0 / C1 controls (callers decide about
/// `\n` and `\t`), bidi marks / embeddings / overrides / isolates (including
/// the Arabic letter mark), zero-width joiners, the BOM and the invisible
/// tag characters.
pub(crate) fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}')
}

/// Cuts `s` to at most `max` characters, marking the cut with `…`.
fn cut_chars(s: String, max: usize) -> String {
    if s.chars().count() <= max {
        return s;
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// One line: unsafe characters dropped, whitespace (newlines included)
/// collapsed to single spaces, at most `max` characters.
pub fn line(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max * 4));
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if is_unsafe(c) {
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
        if out.len() > max * 4 + 8 {
            break;
        }
    }
    cut_chars(out, max)
}

/// `line` of an optional JSON-ish string; empty results become `None`.
pub fn opt_line(s: Option<&str>, max: usize) -> Option<String> {
    s.map(|v| line(v, max)).filter(|v| !v.is_empty())
}

/// Multi-line text: `\n` and `\t` kept (`\r\n` becomes `\n`), other unsafe
/// characters dropped, at most `max_bytes` bytes (cut on a character
/// boundary). Returns the text and whether it was cut.
pub fn block(s: &str, max_bytes: usize) -> (String, bool) {
    let mut out = String::with_capacity(s.len().min(max_bytes));
    let mut truncated = false;
    for c in s.chars() {
        if c == '\r' {
            continue;
        }
        if is_unsafe(c) && c != '\n' && c != '\t' {
            continue;
        }
        if out.len() + c.len_utf8() > max_bytes {
            truncated = true;
            break;
        }
        out.push(c);
    }
    (out, truncated)
}

/// A link the UI may show: `https` only, a host, no user info, at most
/// [`MAX_URL`] long. Anything else (`javascript:`, `http:`, `file:`, relative
/// paths, credentials in the URL) is dropped.
pub fn https_url(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.len() > MAX_URL || s.chars().any(is_unsafe) {
        return None;
    }
    let u = Url::parse(s).ok()?;
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    let host = u.host_str()?;
    if host.is_empty() {
        return None;
    }
    let mut out = u.to_string();
    // `https://github.com/o/r.git` → the page of the repository.
    if host.eq_ignore_ascii_case("github.com")
        && let Some(stripped) = out.strip_suffix(".git")
    {
        out = stripped.to_string();
    }
    (out.len() <= MAX_URL).then_some(out)
}

/// `owner/repo` with GitHub's allowed characters only.
pub fn is_owner_repo(s: &str) -> bool {
    let mut parts = s.split('/');
    let (Some(o), Some(r), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.len() <= 100
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    ok(o) && ok(r)
}

/// `owner/repo` of a `https://github.com/owner/repo(.git)` URL.
pub fn github_repo_of(url: &str) -> Option<String> {
    let u = Url::parse(url.trim()).ok()?;
    if u.scheme() != "https" || !u.host_str()?.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let mut segs = u.path_segments()?;
    let owner = segs.next()?;
    let repo = segs.next()?.trim_end_matches(".git");
    let r = format!("{owner}/{repo}");
    is_owner_repo(&r).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_drops_controls_and_bidi() {
        assert_eq!(line("a\u{0}b\u{7}c", 10), "abc");
        assert_eq!(line("  x \n\t y  ", 10), "x y");
        assert_eq!(line("ab\u{202E}cd\u{2066}", 10), "abcd");
        assert_eq!(line("a\u{061C}b", 10), "ab");
        // Tag characters can smuggle invisible text.
        assert_eq!(line("ok\u{E0001}\u{E0069}\u{E0067}\u{E007F}", 10), "ok");
        assert_eq!(block("x\u{E0041}\ny\u{061C}", 100).0, "x\ny");
        assert_eq!(https_url("https://e.com/\u{E0041}"), None);
        assert_eq!(line("\u{1b}[31mred", 10), "[31mred");
        assert_eq!(line("abcdef", 4), "abc…");
        assert_eq!(
            line("<script>alert(1)</script>", 100),
            "<script>alert(1)</script>"
        );
        let long = "x".repeat(100_000);
        assert_eq!(line(&long, 50).chars().count(), 50);
    }

    #[test]
    fn block_keeps_lines() {
        let (t, cut) = block("a\r\nb\tc\u{0}\u{202E}", 100);
        assert_eq!(t, "a\nb\tc");
        assert!(!cut);
        let (t, cut) = block("あいうえお", 7);
        assert_eq!(t, "あい");
        assert!(cut);
    }

    #[test]
    fn only_https_links() {
        assert_eq!(
            https_url("https://example.com/a").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            https_url("https://github.com/o/r.git").as_deref(),
            Some("https://github.com/o/r")
        );
        for bad in [
            "javascript:alert(1)",
            " JavaScript:alert(1)",
            "http://example.com/",
            "data:text/html,<b>x</b>",
            "file:///C:/x",
            "//example.com/x",
            "/relative",
            "https://user:pw@example.com/",
            "https://exa\u{202E}mple.com/",
            "vbscript:x",
        ] {
            assert_eq!(https_url(bad), None, "{bad}");
        }
        assert_eq!(
            https_url(&format!("https://e.com/{}", "a".repeat(3000))),
            None
        );
    }

    #[test]
    fn repos() {
        assert!(is_owner_repo("anthropics/skills"));
        assert!(!is_owner_repo("a/b/c"));
        assert!(!is_owner_repo("../x"));
        assert!(!is_owner_repo("a/b?x"));
        assert_eq!(
            github_repo_of("https://github.com/o/r.git").as_deref(),
            Some("o/r")
        );
        assert_eq!(github_repo_of("https://gitlab.com/o/r"), None);
    }
}
