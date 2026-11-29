//! MCP server entries → [`McpSummary`]. Only the shape survives: the executable's
//! file name, the number of args, key names of `env` / `headers`, and the URL
//! without user info, query or fragment. Values never leave this module.
//!
//! Every harness writes its servers differently. The adapters turn an entry
//! into a [`Shape`] (borrowing the values) and [`Shape::summary`] reduces it;
//! [`summarize`] is the `mcpServers` / `servers` JSON form of Claude Code,
//! Copilot and VS Code.

use std::cell::RefCell;
use std::collections::HashMap;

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
///   by its text alone, so the file system decides. When the joined path is
///   not a file, the answer is `None`: the first token alone (`Program`) would
///   be a wrong name. Only local fixed drives are looked up ([`FileProbe`]);
/// * otherwise the first token (`npx -y pkg`, `env KEY=V node.exe`).
pub fn command_file_name(command: &str) -> Option<String> {
    let probe = FileProbe::new();
    command_file_name_with(command, &|p| probe.is_file(p))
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
                // Either the whole path names a file, or nothing safe can be said.
                return if is_file(&acc) {
                    safe_name(file_name(&acc))
                } else {
                    None
                };
            }
        }
    }
    safe_name(file_name(c.split_whitespace().next().unwrap_or("")))
}

/// The program of an argv-style command (`["node", "server.js"]`, Codex's
/// `command`, Strata's program): one path without inline arguments, so a
/// drive path with spaces ending in an executable extension is taken as it is
/// (`C:\Program Files\nodejs\node.exe`), as long as no part of it looks like
/// an argument. Any other value with whitespace may carry arguments
/// (`"npx -y pkg"` written as the program); it gets the
/// [`command_file_name_with`] treatment.
pub fn program_file_name(program: &str, is_file: &dyn Fn(&str) -> bool) -> Option<String> {
    let p = program.trim();
    if p.contains(char::is_whitespace) {
        let mut tokens = p.split(' ');
        let first = tokens.next().unwrap_or("");
        let one_path = has_drive(first)
            && has_exe_ext(p)
            && !p.contains(['\t', '\n', '\r'])
            && tokens.all(|t| !t.is_empty() && !starts_new_argument(t));
        if !one_path {
            return command_file_name_with(p, is_file);
        }
    }
    safe_name(file_name(p))
}

/// Cached "is this an existing file" check for one scan.
///
/// Only paths on a local fixed drive (`DRIVE_FIXED`) or a RAM disk are looked
/// up. Mapped network drives, removable and optical drives, UNC paths and
/// anything else answer "no" without touching the file system: a
/// disconnected network drive or an empty card reader must not stall a scan
/// (or pop up a "no disk" prompt). The drive type of each letter and the
/// answer for each path are remembered, so one scan asks at most once.
#[derive(Debug)]
pub struct FileProbe {
    /// "Is this drive letter local?" ([`drive_is_local`]; replaced in tests).
    drive_check: fn(u8) -> bool,
    drives: RefCell<HashMap<u8, bool>>,
    files: RefCell<HashMap<String, bool>>,
}

impl Default for FileProbe {
    fn default() -> Self {
        Self::with_drive_check(drive_is_local)
    }
}

impl FileProbe {
    pub fn new() -> Self {
        Self::default()
    }

    /// A probe that asks `drive_check` whether a drive letter may be looked up.
    pub fn with_drive_check(drive_check: fn(u8) -> bool) -> Self {
        Self {
            drive_check,
            drives: RefCell::default(),
            files: RefCell::default(),
        }
    }

    pub fn is_file(&self, path: &str) -> bool {
        if let Some(&known) = self.files.borrow().get(path) {
            return known;
        }
        let b = path.as_bytes();
        let answer = has_drive(path)
            && b.get(2).is_some_and(|c| *c == b'\\' || *c == b'/')
            && self.drive_is_local(b[0].to_ascii_uppercase())
            && std::path::Path::new(path).is_file();
        self.files.borrow_mut().insert(path.to_string(), answer);
        answer
    }

    fn drive_is_local(&self, letter: u8) -> bool {
        if let Some(&known) = self.drives.borrow().get(&letter) {
            return known;
        }
        let local = (self.drive_check)(letter);
        self.drives.borrow_mut().insert(letter, local);
        local
    }
}

/// `true` for a fixed disk or a RAM disk (see [`FileProbe`]).
#[cfg(windows)]
pub(crate) fn drive_is_local(letter: u8) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_RAMDISK: u32 = 6;
    let root: [u16; 4] = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == DRIVE_FIXED || kind == DRIVE_RAMDISK
}

#[cfg(not(windows))]
pub(crate) fn drive_is_local(_letter: u8) -> bool {
    false
}

/// `true` for a drive letter mapped to a network share (`DRIVE_REMOTE`).
#[cfg(windows)]
pub(crate) fn drive_is_network(letter: u8) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_REMOTE: u32 = 4;
    let root: [u16; 4] = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == DRIVE_REMOTE
}

#[cfg(not(windows))]
pub(crate) fn drive_is_network(_letter: u8) -> bool {
    false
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

/// `s` (a program's output) with every address in it masked
/// ([`mask_url`]): each word with `://`, or with both `@` and `:` (git's
/// `user@host:path`), words being split at white space and quotes. The
/// punctuation around an address (`(`, `[`, `<` before it; `)`, `]`, `>`,
/// `,`, `.`, `;`, `:` after it, a closing bracket only when it has no
/// opening one in the address) is kept outside the mask. The rest is kept
/// as it is, line breaks included.
pub fn mask_urls_in(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.contains("://") || (word.contains('@') && word.contains(':')) {
            let (lead, core, trail) = around_address(word);
            out.push_str(lead);
            out.push_str(&mask_url(core));
            out.push_str(trail);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in s.chars() {
        if c.is_whitespace() || matches!(c, '\'' | '"' | '`') {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// A word split into the punctuation before an address, the address, and
/// the punctuation after it (see [`mask_urls_in`]).
fn around_address(word: &str) -> (&str, &str, &str) {
    let start = word
        .find(|c: char| !matches!(c, '(' | '[' | '<'))
        .unwrap_or(word.len());
    let (lead, rest) = word.split_at(start);
    let mut end = rest.len();
    while let Some(c) = rest[..end].chars().next_back() {
        let core = &rest[..end - c.len_utf8()];
        let unopened =
            |open: char, close: char| core.matches(open).count() < core.matches(close).count() + 1;
        let strip = match c {
            ',' | '.' | ';' | ':' | '>' => true,
            ')' => unopened('(', ')'),
            ']' => unopened('[', ']'),
            _ => false,
        };
        if !strip {
            break;
        }
        end -= c.len_utf8();
    }
    let (core, trail) = rest.split_at(end);
    (lead, core, trail)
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

/// Key names of an object (values are never looked at).
pub fn keys(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

/// How the executable is written.
#[derive(Debug, Clone, Copy)]
pub enum Command<'a> {
    /// A command line that may hold inline arguments (`"npx -y pkg"`).
    Line(&'a str),
    /// The program alone (argv\[0\]); see [`program_file_name`].
    Program(&'a str),
}

/// The parts of a server entry that a summary may show. Built by the
/// adapters from borrowed values; only [`Shape::summary`] turns it into
/// output.
#[derive(Debug, Clone, Default)]
pub struct Shape<'a> {
    /// Declared transport (`type`), lower-cased by [`Shape::summary`].
    pub kind: Option<&'a str>,
    pub command: Option<Command<'a>>,
    pub arg_count: Option<usize>,
    pub url: Option<&'a str>,
    pub env_keys: Vec<String>,
    pub header_keys: Vec<String>,
}

impl Shape<'_> {
    pub fn summary(&self, config_file: &str, is_file: &dyn Fn(&str) -> bool) -> McpSummary {
        let ty = self.kind.map(str::to_ascii_lowercase);
        let transport = match ty.as_deref() {
            Some("stdio") | Some("local") => Transport::Stdio,
            Some("http") | Some("streamable-http") | Some("streamablehttp") | Some("remote") => {
                Transport::Http
            }
            Some("sse") => Transport::Sse,
            Some(_) => Transport::Unknown,
            None if self.command.is_some() => Transport::Stdio,
            None if self.url.is_some() => Transport::Http,
            None => Transport::Unknown,
        };
        let command = self.command.and_then(|c| match c {
            Command::Line(s) => command_file_name_with(s, is_file),
            Command::Program(s) => program_file_name(s, is_file),
        });
        let sorted = |k: &[String]| {
            let mut k = k.to_vec();
            k.sort();
            k.dedup();
            (!k.is_empty()).then_some(k)
        };
        McpSummary {
            transport,
            command,
            arg_count: if self.command.is_some() {
                Some(self.arg_count.unwrap_or(0))
            } else {
                self.arg_count
            },
            url: self.url.map(mask_url),
            env_keys: sorted(&self.env_keys),
            header_keys: sorted(&self.header_keys),
            config_file: Some(config_file.to_string()),
        }
    }
}

/// The `mcpServers` / `servers` JSON form (`command` string + `args`, `env`,
/// `headers`). `None` when the entry is not an object.
pub fn json_shape(entry: &Value) -> Option<Shape<'_>> {
    let obj = entry.as_object()?;
    Some(Shape {
        kind: obj.get("type").and_then(Value::as_str),
        command: obj
            .get("command")
            .and_then(Value::as_str)
            .map(Command::Line),
        arg_count: obj.get("args").and_then(Value::as_array).map(Vec::len),
        url: obj.get("url").and_then(Value::as_str),
        env_keys: keys(obj.get("env")),
        header_keys: keys(obj.get("headers")),
    })
}

/// Summarises one server entry of the JSON form. `None` when the entry is
/// not an object.
pub fn summarize(entry: &Value, config_file: &str) -> Option<McpSummary> {
    let probe = FileProbe::new();
    summarize_with(entry, config_file, &|p| probe.is_file(p))
}

/// [`summarize`] with an injectable existence check.
pub fn summarize_with(
    entry: &Value,
    config_file: &str,
    is_file: &dyn Fn(&str) -> bool,
) -> Option<McpSummary> {
    Some(json_shape(entry)?.summary(config_file, is_file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// An address in brackets or at the end of a sentence keeps the
    /// punctuation around it (the mask ends at the address).
    #[test]
    fn addresses_in_text_keep_their_punctuation() {
        assert_eq!(mask_urls_in("(https://h/x?q=1)"), "(https://h/x?…)");
        assert_eq!(
            mask_urls_in("pinned in C:\\pins.json (https://u:p@pins.example/x?t=SECRET)"),
            "pinned in C:\\pins.json (https://pins.example/x?…)"
        );
        assert_eq!(
            mask_urls_in("see https://u:p@h/x?t=1. Then"),
            "see https://h/x?…. Then"
        );
        assert_eq!(
            mask_urls_in("[https://h/x#f], <https://h/y>;"),
            "[https://h/x#…], <https://h/y>;"
        );
        // A bracket that belongs to the address stays in it.
        assert_eq!(
            mask_urls_in("(https://en.example/wiki/Foo_(bar))"),
            "(https://en.example/wiki/Foo_(bar))"
        );
        assert_eq!(
            mask_urls_in("git@github.com:o/r.git:"),
            "github.com:o/r.git:"
        );
        assert_eq!(mask_urls_in("no address (here)."), "no address (here).");
    }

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
        // Without the file the text alone does not decide: no name at all
        // (the first token, `Program`, would be wrong).
        assert_eq!(name(&format!("{node} --token abc")), None);
        assert_eq!(name(node), None);
        // Same shape as a path with spaces, but not a file: never the arg.
        assert_eq!(name(r"C:\tools\run x\TOKEN123.sh"), None);
        // No join was tried (the next token starts an argument): first token.
        assert_eq!(name(r"C:\tools\run --x y.exe").as_deref(), Some("run"));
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
            assert_eq!(out, None);
        }
    }

    /// Network paths are never looked up and answers are cached.
    #[test]
    fn probe_skips_unc_and_caches() {
        let probe = FileProbe::new();
        assert!(!probe.is_file(r"\\server\share\x.exe"));
        assert!(!probe.is_file("relative\\x.exe"));
        assert!(
            !probe.is_file("C:"),
            "drive-relative paths are not looked up"
        );
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("tool.exe");
        std::fs::write(&f, "").unwrap();
        let s = f.to_string_lossy().into_owned();
        let local = drive_is_local(s.as_bytes()[0].to_ascii_uppercase());
        assert_eq!(probe.is_file(&s), local);
        std::fs::remove_file(&f).unwrap();
        // Cached: the answer does not change within one probe.
        assert_eq!(probe.is_file(&s), local);
        assert!(!FileProbe::new().is_file(&s));
        assert_eq!(probe.files.borrow().len(), 4);
    }

    /// The drive type decides whether a path is looked up at all, and each
    /// letter is asked once per probe.
    #[test]
    fn drive_type_gates_the_lookup() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn remote(_: u8) -> bool {
            CALLS.fetch_add(1, Ordering::SeqCst);
            false
        }
        fn local(_: u8) -> bool {
            true
        }
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("tool.exe");
        std::fs::write(&f, "").unwrap();
        let s = f.to_string_lossy().into_owned();
        assert!(has_drive(&s), "temp dir on a drive letter: {s}");
        // A drive that is not local is never looked up, even for a real file.
        let probe = FileProbe::with_drive_check(remote);
        assert!(!probe.is_file(&s));
        assert!(!probe.is_file(&format!("{s}.other")));
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "one question per letter");
        // A local drive is looked up.
        let probe = FileProbe::with_drive_check(local);
        assert!(probe.is_file(&s));
        assert!(!probe.is_file(&format!("{s}.missing")));
        // A command line with a spaced drive path follows the same rule.
        let dir = tmp.path().join("my dir");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("tool.exe"), "").unwrap();
        let line = format!("{} --flag", dir.join("tool.exe").to_string_lossy());
        let p = FileProbe::with_drive_check(local);
        assert_eq!(
            command_file_name_with(&line, &|x| p.is_file(x)).as_deref(),
            Some("tool.exe")
        );
        let r = FileProbe::with_drive_check(remote);
        assert_eq!(command_file_name_with(&line, &|x| r.is_file(x)), None);
    }

    #[test]
    fn program_names() {
        let none = |_: &str| false;
        assert_eq!(
            program_file_name(r"C:\Program Files\nodejs\node.exe", &none).as_deref(),
            Some("node.exe")
        );
        assert_eq!(program_file_name("uvx", &none).as_deref(), Some("uvx"));
        // Arguments written into the program never come out.
        assert_eq!(
            program_file_name("npx -y @scope/SECRET-pkg", &none).as_deref(),
            Some("npx")
        );
        assert_eq!(program_file_name("KEY=SECRET", &none), None);
        // A path with spaces must not contain anything argument-like.
        assert_eq!(
            program_file_name(r"C:\tools\run --key SECRET.exe", &none).as_deref(),
            Some("run")
        );
        assert_eq!(
            program_file_name(r"C:\tools\run key=SECRET.exe", &none).as_deref(),
            Some("run")
        );
        assert_eq!(
            program_file_name(r"C:\a b\SECRET", &none).as_deref(),
            Some("a")
        );
        assert_eq!(program_file_name("", &none), None);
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
