//! MCP server entries → [`McpSummary`]. Only the shape survives: the executable's
//! file name, the number of args, key names of `env` / `headers`, and the URL
//! without user info, query or fragment. Values never leave this module.

use serde_json::Value;

use crate::model::{McpSummary, Transport};

const EXE_EXTS: [&str; 6] = [".exe", ".cmd", ".bat", ".ps1", ".com", ".sh"];

/// `true` for `C:` style drive prefixes.
fn has_drive(token: &str) -> bool {
    let b = token.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// A file name that is safe to show: letters, digits and `._+-` only.
/// Anything else (`:`, `@`, `=`, spaces, ...) may be part of an argument.
fn safe_name(name: &str) -> Option<String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'));
    ok.then(|| name.to_string())
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

fn has_exe_ext(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    EXE_EXTS.iter().any(|e| lower.ends_with(e))
}

/// A token after the first one that cannot continue a path with spaces: an
/// option, another path, a URL, or anything shaped like `key=value` / `a@b`.
fn starts_new_argument(token: &str) -> bool {
    token.starts_with(['-', '/', '\\'])
        || has_drive(token)
        || token.contains("://")
        || token.contains(['=', '@', ':'])
}

/// The executable's file name only: no directory and no inline arguments.
/// `None` when no safe name can be told apart from arguments.
///
/// * `"C:\a b\x.exe" args` → the quoted path's file name;
/// * a first token starting with a drive (`C:`) is joined with the next tokens only
///   while no token starts a new argument ([`starts_new_argument`]), up to the
///   first one ending in an executable extension, and only when that joined
///   drive path exists as a file (`C:\Program Files\nodejs\node.exe --x`).
///   A path with spaces cannot be told apart from `C:\tools\run x\TOKEN.sh`
///   by its text alone, so the file system decides; UNC paths are never
///   looked up (no network access);
/// * otherwise the first token (`npx -y pkg`, `env KEY=V node.exe`).
pub fn command_file_name(command: &str) -> Option<String> {
    command_file_name_with(command, &|p| std::path::Path::new(p).is_file())
}

/// [`command_file_name`] with an injectable "is this an existing file" check.
pub fn command_file_name_with(command: &str, is_file: &dyn Fn(&str) -> bool) -> Option<String> {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return safe_name(file_name(rest.split('"').next().unwrap_or("")));
    }
    let mut tokens = c.split(' ');
    let first = tokens.next().unwrap_or("");
    // Only a drive path may continue past a space (see above).
    if has_drive(first) && !has_exe_ext(first) {
        let mut acc = first.to_string();
        for t in tokens {
            if t.is_empty() || starts_new_argument(t) {
                break;
            }
            acc.push(' ');
            acc.push_str(t);
            if has_exe_ext(t) {
                if is_file(&acc) {
                    return safe_name(file_name(&acc));
                }
                break;
            }
        }
    }
    safe_name(file_name(c.split_whitespace().next().unwrap_or("")))
}

/// `true` when `authority` cannot be a host: it has a `:` that is not followed
/// by a port (digits only) and it is not an IPv6 literal (`[...]`). Such an
/// authority is the start of user info whose password contains `/`, `?` or `#`.
fn is_broken_userinfo(authority: &str) -> bool {
    if authority.starts_with('[') {
        return false;
    }
    match authority.find(':') {
        Some(i) => !authority[i + 1..].bytes().all(|b| b.is_ascii_digit()),
        None => false,
    }
}

/// URL with user info removed and the query / fragment replaced by `?…` / `#…`.
/// Host and port of a well-formed URL are kept as they are.
///
/// User info is what precedes the last `@` of the authority. A broken URL whose
/// password contains `/`, `?` or `#` (`https://user:pa/ss@host`) has an
/// authority like `user:pa` with no valid port; then everything up to the next
/// `@` is user info too.
pub fn mask_url(url: &str) -> String {
    let url = url.trim();
    let scheme_end = url
        .find("://")
        .filter(|&i| !url[..i].contains(['/', '?', '#', '@']));
    let (scheme, mut rest) = match scheme_end {
        Some(i) => (Some(&url[..i]), &url[i + 3..]),
        None => (None, url),
    };
    loop {
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        if let Some(at) = authority.rfind('@') {
            rest = &rest[at + 1..];
        } else if is_broken_userinfo(authority)
            && let Some(at) = rest.find('@')
        {
            rest = &rest[at + 1..];
        } else {
            break;
        }
    }
    let (before_frag, frag) = match rest.find('#') {
        Some(i) => (&rest[..i], true),
        None => (rest, false),
    };
    let (base, query) = match before_frag.find('?') {
        Some(i) => (&before_frag[..i], true),
        None => (before_frag, false),
    };
    let mut out = match scheme {
        Some(sch) => format!("{sch}://{base}"),
        None => base.to_string(),
    };
    if query {
        out.push_str("?…");
    }
    if frag {
        out.push_str("#…");
    }
    out
}

fn keys(v: Option<&Value>) -> Option<Vec<String>> {
    let mut k: Vec<String> = v?.as_object()?.keys().cloned().collect();
    if k.is_empty() {
        return None;
    }
    k.sort();
    Some(k)
}

/// Summarises one server entry. `None` when the entry is not an object.
pub fn summarize(entry: &Value, config_file: &str) -> Option<McpSummary> {
    let obj = entry.as_object()?;
    let ty = obj
        .get("type")
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase);
    let command = obj.get("command").and_then(Value::as_str);
    let url = obj.get("url").and_then(Value::as_str);
    let transport = match ty.as_deref() {
        Some("stdio") | Some("local") => Transport::Stdio,
        Some("http") | Some("streamable-http") | Some("streamablehttp") => Transport::Http,
        Some("sse") => Transport::Sse,
        Some(_) => Transport::Unknown,
        None if command.is_some() => Transport::Stdio,
        None if url.is_some() => Transport::Http,
        None => Transport::Unknown,
    };
    let args = obj.get("args").and_then(Value::as_array).map(Vec::len);
    Some(McpSummary {
        transport,
        command: command.and_then(command_file_name),
        arg_count: if command.is_some() {
            Some(args.unwrap_or(0))
        } else {
            args
        },
        url: url.map(mask_url),
        env_keys: keys(obj.get("env")),
        header_keys: keys(obj.get("headers")),
        config_file: Some(config_file.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// No file exists: the default for the text-only rules.
    fn name(c: &str) -> Option<String> {
        command_file_name_with(c, &|_| false)
    }

    #[test]
    fn command_is_reduced_to_file_name() {
        assert_eq!(name("npx").as_deref(), Some("npx"));
        assert_eq!(name("npx -y @scope/secret-pkg").as_deref(), Some("npx"));
        assert_eq!(name(r"C:\tools\srv.exe --x").as_deref(), Some("srv.exe"));
        assert_eq!(name("\"C:\\a b\\uvx.cmd\" run").as_deref(), Some("uvx.cmd"));
        assert_eq!(name("/usr/bin/python3").as_deref(), Some("python3"));
        assert_eq!(name(""), None);
    }

    /// A drive path with spaces is joined only when the joined path is a file.
    #[test]
    fn path_with_spaces_needs_an_existing_file() {
        let node = r"C:\Program Files\nodejs\node.exe";
        let exists = |p: &str| p == node;
        assert_eq!(
            command_file_name_with(&format!("{node} --token abc"), &exists).as_deref(),
            Some("node.exe")
        );
        assert_eq!(
            command_file_name_with(node, &exists).as_deref(),
            Some("node.exe")
        );
        // Without the file the text alone does not decide: first token only.
        assert_eq!(
            name(&format!("{node} --token abc")).as_deref(),
            Some("Program")
        );
        // Same shape as a path with spaces, but not a file: never the arg.
        assert_eq!(name(r"C:\tools\run x\TOKEN123.sh").as_deref(), Some("run"));
        // Only drive paths are joined: even if "everything exists", a command
        // name or a `/` path is never joined with its arguments.
        let all = |_: &str| true;
        assert_eq!(
            command_file_name_with(r"npx Files\TOKEN123.exe", &all).as_deref(),
            Some("npx")
        );
        assert_eq!(
            command_file_name_with("/opt/bin/tool x/TOKEN123.sh", &all).as_deref(),
            Some("tool")
        );
        // Tokens that start a new argument stop the join even if a file exists.
        assert_eq!(
            command_file_name_with(r"C:\tools\run --url TOKEN123.exe", &all).as_deref(),
            Some("run")
        );
        assert_eq!(
            command_file_name_with(r"C:\tools\run key=TOKEN123.exe", &all).as_deref(),
            Some("run")
        );
    }

    /// The real file system: `C:\Program Files\nodejs\node.exe` when Node is
    /// installed there (as on the development PC).
    #[test]
    fn real_program_files_path() {
        let node = r"C:\Program Files\nodejs\node.exe";
        let out = command_file_name(&format!("{node} --token abc"));
        if std::path::Path::new(node).is_file() {
            assert_eq!(out.as_deref(), Some("node.exe"));
        } else {
            assert_eq!(out.as_deref(), Some("Program"));
        }
    }

    /// Inline arguments must never come out as the command (review findings).
    #[test]
    fn inline_arguments_never_leak() {
        let cases = [
            (
                "npx -y mcp-remote https://user:TOKEN123@example.com",
                Some("npx"),
            ),
            ("uvx srv --api-key sk-TOKEN123.com", Some("uvx")),
            ("docker run -e KEY=TOKEN123 img.sh", Some("docker")),
            ("curl -u user:TOPSECRET@host.com", Some("curl")),
            ("env KEY=SECRET node.exe", Some("env")),
            // Second review: path-like first token without an extension.
            (
                "/usr/local/bin/npx mcp-remote https://TOKEN123.example.com",
                Some("npx"),
            ),
            (
                r"C:\tools\run --url https://host/v1/sk-TOKEN123.com",
                Some("run"),
            ),
            ("/opt/bin/tool --key-file /home/u/TOKEN123.sh", Some("tool")),
            (r"C:\py\python C:\proj\server.sh", Some("python")),
            // More shapes.
            (r"C:\tools\srv --key user:SECRET.exe", Some("srv")),
            (r"C:\tools\srv --key=SECRET.exe", Some("srv")),
            ("https://user:TOKEN123@example.com", None),
            ("\"user:SECRET@x\" y", None),
            ("C:\\x\\KEY=SECRET.exe", None),
        ];
        for (input, expected) in cases {
            for out in [name(input), command_file_name_with(input, &|_| true)] {
                assert_eq!(out.as_deref(), expected, "{input}");
                let shown = out.unwrap_or_default();
                assert!(
                    !shown.contains("TOKEN") && !shown.contains("SECRET"),
                    "{input} -> {shown}"
                );
            }
        }
    }

    #[test]
    fn url_masking() {
        assert_eq!(
            mask_url("https://user:pw@example.com:8443/mcp?key=SECRET#frag"),
            "https://example.com:8443/mcp?…#…"
        );
        assert_eq!(
            mask_url("http://127.0.0.1:3000/sse"),
            "http://127.0.0.1:3000/sse"
        );
        assert_eq!(mask_url("example.com/x?token=1"), "example.com/x?…");
        assert_eq!(mask_url("https://a@b@host/x"), "https://host/x");
        assert_eq!(mask_url("https://TOKEN@host/x"), "https://host/x");
        assert_eq!(mask_url("http://u:p@[::1]:8080/x"), "http://[::1]:8080/x");
        assert_eq!(mask_url("user:pw@host/x?q"), "host/x?…");
        assert_eq!(mask_url("https://host/users/@me"), "https://host/users/@me");
    }

    /// Well-formed URLs keep host and port, whatever `@` / `:` follow
    /// (second review findings).
    #[test]
    fn host_and_port_are_kept() {
        let cases = [
            ("https://host:8080/users/@me", "https://host:8080/users/@me"),
            (
                "http://localhost:3000/@scope/pkg",
                "http://localhost:3000/@scope/pkg",
            ),
            (
                "https://host:8080/x?email=a@b.example",
                "https://host:8080/x?…",
            ),
            ("http://[::1]/a@b", "http://[::1]/a@b"),
            ("https://host/a:b/@c", "https://host/a:b/@c"),
            ("https://host:/x@y", "https://host:/x@y"),
            ("http://[::1]:3000/a@b", "http://[::1]:3000/a@b"),
        ];
        for (input, expected) in cases {
            assert_eq!(mask_url(input), expected, "{input}");
        }
    }

    /// Broken user info (password with `/`, `?`, `#`) is still removed.
    #[test]
    fn broken_user_info_is_removed() {
        let cases = [
            ("https://user:pa/ss@host/x", "https://host/x"),
            ("https://user:p?ss@host/", "https://host/"),
            ("https://user:p#ss@host/", "https://host/"),
            ("https://user:p/a@b@host/x", "https://host/x"),
        ];
        for (input, expected) in cases {
            assert_eq!(mask_url(input), expected, "{input}");
        }
        for u in [
            "https://user:pa/ss@host/x",
            "https://user:p?ss@host/",
            "http://u:SECRET@h",
            "x?redirect=https://u:SECRET@h",
        ] {
            assert!(
                !mask_url(u).contains("ss@") && !mask_url(u).contains("SECRET"),
                "{u}"
            );
        }
    }

    #[test]
    fn summary_keeps_shape_only() {
        let s = summarize(
            &json!({"command": "C:\\tools\\srv.exe", "args": ["--key", "SECRET"], "env": {"B": "x", "A": "y"}}),
            "~/.claude.json",
        )
        .unwrap();
        assert_eq!(s.transport, Transport::Stdio);
        assert_eq!(s.command.as_deref(), Some("srv.exe"));
        assert_eq!(s.arg_count, Some(2));
        assert_eq!(s.env_keys, Some(vec!["A".into(), "B".into()]));
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("SECRET") && !text.contains("tools"));

        let s = summarize(
            &json!({"type": "sse", "url": "https://h/p?t=SECRET", "headers": {"Authorization": "Bearer SECRET"}}),
            "f",
        )
        .unwrap();
        assert_eq!(s.transport, Transport::Sse);
        assert_eq!(s.url.as_deref(), Some("https://h/p?…"));
        assert_eq!(s.header_keys, Some(vec!["Authorization".into()]));
        assert_eq!(s.arg_count, None);
        assert!(!serde_json::to_string(&s).unwrap().contains("SECRET"));

        assert_eq!(
            summarize(&json!({"type": "local", "command": "x"}), "f")
                .unwrap()
                .transport,
            Transport::Stdio
        );
        assert_eq!(
            summarize(&json!({"type": "ws", "url": "ws://h"}), "f")
                .unwrap()
                .transport,
            Transport::Unknown
        );
        assert!(summarize(&json!("str"), "f").is_none());
    }
}
