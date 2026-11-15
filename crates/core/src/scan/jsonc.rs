//! Minimal JSONC reader (VS Code's `mcp.json`): drops `//` and `/* */` comments
//! and trailing commas, then hands the text to `serde_json`. Read-only use only.

/// Returns plain JSON text equivalent to `src`.
pub fn strip(src: &str) -> String {
    let b = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            // Copy a string literal verbatim, honouring escapes.
            out.push(c);
            i += 1;
            while i < b.len() {
                let d = b[i];
                out.push(d);
                i += 1;
                if d == b'\\' && i < b.len() {
                    out.push(b[i]);
                    i += 1;
                } else if d == b'"' {
                    break;
                }
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(b.len());
            out.push(b' ');
        } else if c == b',' {
            // Drop the comma when the next significant character closes a container.
            let mut j = i + 1;
            loop {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if b.get(j) == Some(&b'/') && b.get(j + 1) == Some(&b'/') {
                    while j < b.len() && b[j] != b'\n' {
                        j += 1;
                    }
                } else if b.get(j) == Some(&b'/') && b.get(j + 1) == Some(&b'*') {
                    j += 2;
                    while j < b.len() && !(b[j] == b'*' && b.get(j + 1) == Some(&b'/')) {
                        j += 1;
                    }
                    j = (j + 2).min(b.len());
                } else {
                    break;
                }
            }
            if !matches!(b.get(j), Some(b'}') | Some(b']')) {
                out.push(c);
            }
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    // Only ASCII bytes were removed, so the result is still valid UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

/// Parses JSONC text (a leading byte order mark is allowed).
pub fn parse(src: &str) -> Result<serde_json::Value, serde_json::Error> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    serde_json::from_str(&strip(src))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_comments_and_trailing_commas() {
        let src = r#"{
  // comment with "quotes"
  "servers": {
    "a": { "url": "http://x/y?z=1//not-a-comment", }, /* block */
    "b": [1, 2, /* x */ ],
  },
}"#;
        assert_eq!(
            parse(src).unwrap(),
            json!({"servers": {"a": {"url": "http://x/y?z=1//not-a-comment"}, "b": [1, 2]}})
        );
        assert_eq!(parse(r#"{"a":"q\"//x"}"#).unwrap(), json!({"a": "q\"//x"}));
        assert!(parse("{ \"a\": }").is_err());
    }
}
