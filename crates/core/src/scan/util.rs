//! Small helpers: display paths, ids, timestamps.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

/// Removes the Windows verbatim prefix (`\\?\`, `\\?\UNC\`).
pub fn strip_verbatim(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.to_string()
    }
}

/// Forward-slash form without the verbatim prefix or a trailing slash.
pub fn slash_form(p: &Path) -> String {
    let s = strip_verbatim(&p.to_string_lossy()).replace('\\', "/");
    if s.len() > 1 && s.ends_with('/') && !s.ends_with(":/") {
        s.trim_end_matches('/').to_string()
    } else {
        s
    }
}

/// Hides the folder name after `Users` in every path of `text`
/// (`C:\Users\<name>\...`, `C:\\Users\\<name>` in JSON, `/c/Users/<name>`):
/// a user name can appear outside the home that is shown as `~`.
pub fn mask_user_dirs(text: &str) -> String {
    const MASK: &str = "<user>";
    let is_sep = |c: char| c == '\\' || c == '/';
    // A user name may contain spaces: only a separator, a quote or the end
    // of the line ends it (hiding too much is the safe side).
    let ends_segment = |c: char| is_sep(c) || c.is_control() || "\"'`,;|<>*?".contains(c);
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let at_users = lower[i..].starts_with("users")
            && text[..i].chars().next_back().is_some_and(is_sep)
            && text[i + 5..].chars().next().is_some_and(is_sep);
        if !at_users {
            let c = text[i..].chars().next().expect("in bounds");
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        out.push_str(&text[i..i + 5]);
        i += 5;
        while let Some(c) = text[i..].chars().next().filter(|c| is_sep(*c)) {
            out.push(c);
            i += 1;
        }
        let rest = &text[i..];
        let end = rest.find(ends_segment).unwrap_or(rest.len());
        if end > 0 {
            out.push_str(MASK);
            i += end;
        }
    }
    out
}

/// Display paths: home replaced by `~`, forward slashes.
#[derive(Debug, Clone)]
pub struct Display {
    homes: Vec<String>,
}

impl Display {
    pub fn new(home: &Path) -> Self {
        let mut homes = vec![slash_form(home)];
        if let Ok(c) = std::fs::canonicalize(home) {
            let c = slash_form(&c);
            if !homes.iter().any(|h| h.eq_ignore_ascii_case(&c)) {
                homes.push(c);
            }
        }
        homes.retain(|h| !h.is_empty());
        Self { homes }
    }

    pub fn path(&self, p: &Path) -> String {
        let s = slash_form(p);
        for h in &self.homes {
            let Some(head) = s.get(..h.len()) else {
                continue;
            };
            if head.eq_ignore_ascii_case(h) {
                let rest = &s[h.len()..];
                if rest.is_empty() || rest.starts_with('/') {
                    return format!("~{rest}");
                }
            }
        }
        s
    }
}

/// Opaque, URL-safe, stable id: first 16 hex digits of SHA-256(kind, key).
pub fn asset_id(kind: &str, key: &str) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_bytes());
    h.update([0u8]);
    h.update(key.as_bytes());
    let digest = h.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// `true` for ids produced by [`asset_id`].
pub fn is_asset_id(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// RFC 3339 / ISO 8601 UTC timestamp (seconds precision).
pub fn iso8601(t: SystemTime) -> Option<String> {
    let secs = t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    ))
}

/// Modification time of a file as ISO 8601.
pub fn mtime(p: &Path) -> Option<String> {
    iso8601(std::fs::metadata(p).ok()?.modified().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn display_replaces_home() {
        let d = Display {
            homes: vec!["C:/Users/u".into()],
        };
        assert_eq!(
            d.path(Path::new(r"\\?\C:\Users\U\.agents\skills\x")),
            "~/.agents/skills/x"
        );
        assert_eq!(d.path(Path::new(r"C:\Users\u")), "~");
        assert_eq!(d.path(Path::new(r"C:\Users\uu\x")), "C:/Users/uu/x");
        assert_eq!(d.path(Path::new(r"E:\dev\x")), "E:/dev/x");
        assert_eq!(
            slash_form(&PathBuf::from(r"\\?\UNC\srv\share\x")),
            "//srv/share/x"
        );
    }

    #[test]
    fn user_folder_names_are_masked() {
        for (text, want) in [
            (r"at C:\Users\someone\x.js:1", r"at C:\Users\<user>\x.js:1"),
            (
                r#"{"p":"D:\\Users\\Some One\\a"}"#,
                r#"{"p":"D:\\Users\\<user>\\a"}"#,
            ),
            (
                "/c/users/名前/bin and C:/Users/x",
                "/c/users/<user>/bin and C:/Users/<user>",
            ),
            (r"D:\work\users-guide\x", r"D:\work\users-guide\x"),
            ("no users here", "no users here"),
            (r"C:\Users\", r"C:\Users\"),
        ] {
            assert_eq!(mask_user_dirs(text), want, "{text}");
        }
    }

    #[test]
    fn ids_are_stable_hex() {
        let a = asset_id("skill", "c:\\x");
        assert_eq!(a, asset_id("skill", "c:\\x"));
        assert_ne!(a, asset_id("agent", "c:\\x"));
        assert!(is_asset_id(&a));
        assert!(!is_asset_id("../etc"));
        assert!(!is_asset_id("ABCDEF0123456789"));
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso8601(UNIX_EPOCH).unwrap(), "1970-01-01T00:00:00Z");
        let t = UNIX_EPOCH + Duration::from_secs(1_794_614_400 + 3661);
        assert_eq!(iso8601(t).unwrap(), "2026-11-14T01:01:01Z");
        let leap = UNIX_EPOCH + Duration::from_secs(951_782_400); // 2000-02-29
        assert_eq!(iso8601(leap).unwrap(), "2000-02-29T00:00:00Z");
    }
}
