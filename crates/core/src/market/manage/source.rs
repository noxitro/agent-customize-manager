//! The input check of a marketplace's source (stage M): the server decides
//! (the screen only looks ahead). A [`SourceSpec`] is made here only, by
//! [`parse`] (or [`parse_recorded`]): every source acm passes to a CLI,
//! records for adding it again ([`super::Readd`]) or binds a plan to went
//! through it.
//!
//! Accepted, after trimming, at most [`MAX_SOURCE_CHARS`] characters:
//!
//! - `owner/repo` (a branch or tag comes in its own field);
//! - an `https` URL without user information, query or fragment: refused,
//!   never masked and passed on, so that no token becomes an argument.
//!   Claude Code takes some as a git repository and the others as the URL
//!   of a `marketplace.json`; Copilot and Codex take them as git;
//! - an absolute path on a fixed drive of this PC: a folder with a manifest
//!   of the harness that has a `name`, or (Claude Code only) such a `.json`
//!   file.
//!
//! A name and the reserved names are checked for local sources only, whose
//! manifest can be read here; a remote one is the CLI's to judge, and its
//! result is checked after the run. Nothing here starts a process or
//! connects to the network.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::market::text::{is_owner_repo, is_unsafe};
use crate::model::{HarnessId, MarketCode};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};
use crate::scan::mcp::mask_url;
use crate::scan::util::{Display, mask_user_dirs};
use crate::text::{Text, common};
use crate::update::plugins::is_network_path;
use crate::write::engine::WriteError;

use super::super::model::MarketSourceKind;
use super::words;
use super::words::input as refusal;

/// Characters a source may have.
pub const MAX_SOURCE_CHARS: usize = 1024;
/// Characters a branch or tag may have.
const MAX_REF_CHARS: usize = 100;
/// Characters a marketplace's name may have.
const MAX_NAME_CHARS: usize = 64;
/// Largest manifest read.
const MAX_MANIFEST: u64 = 16 * 1024 * 1024;

/// Claude Code's reserved marketplace names (the "Reserved names" table of
/// code.claude.com/docs/en/plugins/marketplace-reference, read 2026-12-05),
/// except the JavaScript member names of [`CLAUDE_RESERVED_MEMBERS`]. Only
/// the CLI can tell whether a remote source is Anthropic's own; a local one
/// never is. The CLI's checks for names that imitate these stay its own.
const CLAUDE_RESERVED: &[&str] = &[
    // official
    "claude-code-marketplace",
    "claude-code-plugins",
    "claude-plugins-official",
    "anthropic-marketplace",
    "anthropic-plugins",
    "agent-skills",
    "anthropic-agent-skills",
    "life-sciences",
    "knowledge-work-plugins",
    "claude-for-legal",
    "claude-for-financial-services",
    "financial-services-plugins",
    "first-party-plugins",
    "claude-tag-plugins",
    // community
    "claude-community",
    "claude-plugins-community",
    "healthcare",
    // the built-in directory
    "anthropic-plugin-directory",
    "claude-plugin-directory",
    // internal
    "inline",
    "builtin",
    "skills-dir",
    "synced",
    "claude-plugin-test",
];

/// Reserved by Claude Code as they are written (members of a JavaScript
/// object); the same table.
const CLAUDE_RESERVED_MEMBERS: &[&str] = &[
    "constructor",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
];

/// The names Codex keeps for its own marketplaces (openai/codex,
/// `codex-rs/core-plugins/src/` `marketplace_policy.rs`, `lib.rs` and
/// `remote.rs`, read 2026-12-05). The name of the curated marketplace on
/// disk is added to them ([`codex_curated_name`]).
const CODEX_RESERVED: &[&str] = &[
    "openai-curated",
    "openai-api-curated",
    "openai-bundled",
    "openai-bundled-alpha",
    "openai-primary-runtime",
    "openai-curated-remote",
    "created-by-me-remote",
    "workspace-directory",
    "workspace-shared-with-me",
    "workspace-shared-with-me-private",
    "workspace-shared-with-me-unlisted",
];

/// A source that passed the input check. Never translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpec {
    kind: MarketSourceKind,
    /// What the CLI is given: `owner/repo`, the URL, the absolute path.
    arg: String,
    git_ref: Option<String>,
    /// For the person: the URL masked, the path in the `~` form with user
    /// folder names hidden.
    shown: String,
    /// The name in the manifest of a local source.
    name: Option<String>,
}

impl SourceSpec {
    pub fn kind(&self) -> MarketSourceKind {
        self.kind
    }

    /// Without the ref.
    pub fn arg(&self) -> &str {
        &self.arg
    }

    pub fn git_ref(&self) -> Option<&str> {
        self.git_ref.as_deref()
    }

    /// The one argument Claude Code and Copilot take: [`Self::arg`], with
    /// `#ref` when there is a ref. (Codex takes `--ref` instead.)
    pub fn arg_with_ref(&self) -> String {
        match &self.git_ref {
            Some(r) => format!("{}#{r}", self.arg),
            None => self.arg.clone(),
        }
    }

    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The marketplace's name: known before the run for a local source
    /// only (acm does not fetch a remote one to learn it).
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The form a plan's approval is bound to: the kind, what the CLI is
    /// given and the ref.
    pub fn canonical(&self) -> String {
        format!(
            "{:?}\0{}\0{}",
            self.kind,
            self.arg,
            self.git_ref.as_deref().unwrap_or("")
        )
    }
}

/// Why a source was refused, with its code (`market_source_invalid`,
/// `market_name_invalid`, `market_reserved`, `market_exists`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    pub code: MarketCode,
    pub reason: Text,
}

impl From<SourceError> for WriteError {
    fn from(e: SourceError) -> Self {
        WriteError::Refused {
            code: e.code.as_str(),
            reason: e.reason,
            paths: Vec::new(),
        }
    }
}

fn invalid(reason: Text) -> SourceError {
    SourceError {
        code: MarketCode::SourceInvalid,
        reason,
    }
}

/// Checks `input` (and `git_ref`) as a source of a marketplace for
/// `harness`. A path is looked at only on a fixed drive of this PC, and its
/// manifest read through `fs`. Whether the name is registered already is
/// [`check_unregistered`]'s (a source to add again was just removed).
pub fn parse(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    input: &str,
    git_ref: Option<&str>,
) -> Result<SourceSpec, SourceError> {
    if !matches!(
        harness,
        HarnessId::Claude | HarnessId::Copilot | HarnessId::Codex
    ) {
        return Err(invalid(words::not_a_market_harness(harness)));
    }
    let s = input.trim();
    if s.is_empty() {
        return Err(invalid(refusal::empty()));
    }
    if s.chars().count() > MAX_SOURCE_CHARS {
        return Err(invalid(refusal::too_long(MAX_SOURCE_CHARS)));
    }
    if s.chars().any(is_unsafe) {
        return Err(invalid(refusal::control()));
    }
    if s.starts_with('-') {
        return Err(invalid(refusal::leading_dash()));
    }
    let git_ref = git_ref.map(str::trim).filter(|r| !r.is_empty());
    let form = form(harness, s).map_err(invalid)?;
    if let Some(r) = git_ref {
        let kind = match form {
            Form::Remote(kind) => kind,
            // A folder or a file: neither takes a ref.
            Form::Local => MarketSourceKind::Directory,
        };
        check_ref(harness, kind, r).map_err(invalid)?;
    }
    match form {
        Form::Local => local(paths, fs, harness, s),
        Form::Remote(kind) => Ok(SourceSpec {
            kind,
            arg: s.to_string(),
            git_ref: git_ref.map(str::to_string),
            shown: match kind {
                MarketSourceKind::Github => s.to_string(),
                _ => mask_url(s),
            },
            name: None,
        }),
    }
}

/// [`parse`] for a source a harness recorded (to add it again, or to show
/// the command that would). Codex writes a local source in the `\\?\C:\…`
/// form, which is taken off first; what a person types in that form is
/// still refused.
pub fn parse_recorded(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    source: &str,
    git_ref: Option<&str>,
) -> Result<SourceSpec, SourceError> {
    let source = match harness {
        HarnessId::Codex => plain_drive_path(source.trim()),
        _ => source,
    };
    parse(paths, fs, harness, source, git_ref)
}

/// `\\?\C:\…` without its prefix; anything else as it is.
fn plain_drive_path(s: &str) -> &str {
    match s.strip_prefix(r"\\?\") {
        Some(rest) if matches!(rest.as_bytes(), [d, b':', b'\\', ..] if d.is_ascii_alphabetic()) => {
            rest
        }
        _ => s,
    }
}

/// Whether acm passes `name` to the CLI of `harness`: a letter or digit,
/// then letters, digits, `.`, `_` and `-`, 64 characters at most, without
/// `..`; Codex takes no `.` at all.
pub fn name_ok(harness: HarnessId, name: &str) -> bool {
    let b = name.as_bytes();
    b.first().is_some_and(u8::is_ascii_alphanumeric)
        && b.len() <= MAX_NAME_CHARS
        && !name.contains("..")
        && b.iter().all(|&c| {
            c.is_ascii_alphanumeric()
                || matches!(c, b'_' | b'-')
                || (c == b'.' && harness != HarnessId::Codex)
        })
}

/// Refuses a name that is among the `registered` ones (`market_exists`).
/// Names that differ only in case count as the same.
pub fn check_unregistered<'a>(
    name: &str,
    registered: impl IntoIterator<Item = &'a str>,
) -> Result<(), SourceError> {
    if registered.into_iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(SourceError {
            code: MarketCode::Exists,
            reason: refusal::exists(name),
        });
    }
    Ok(())
}

/// The manifests a folder may have, in the order the harness looks for
/// them (from the folder's root).
pub fn manifest_candidates(harness: HarnessId) -> &'static [&'static str] {
    match harness {
        HarnessId::Claude => &[".claude-plugin/marketplace.json"],
        HarnessId::Copilot => &[
            "marketplace.json",
            ".plugin/marketplace.json",
            ".github/plugin/marketplace.json",
            ".claude-plugin/marketplace.json",
        ],
        HarnessId::Codex => &[
            ".agents/plugins/marketplace.json",
            ".agents/plugins/api_marketplace.json",
            ".claude-plugin/marketplace.json",
            ".cursor-plugin/marketplace.json",
        ],
        _ => &[],
    }
}

// ---- the form of a source -----------------------------------------------------

#[derive(Clone, Copy)]
enum Form {
    Remote(MarketSourceKind),
    Local,
}

fn form(harness: HarnessId, s: &str) -> Result<Form, Text> {
    let slashed = s.replace('/', "\\");
    if slashed.starts_with(r"\\?\") || slashed.starts_with(r"\\.\") {
        return Err(refusal::verbatim());
    }
    if is_network_path(s) {
        return Err(refusal::network());
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("file:") {
        return Err(refusal::file_url());
    }
    if lower.starts_with("http://") {
        return Err(refusal::http_url());
    }
    if ["ssh://", "git+ssh://", "ssh+git://"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return Err(refusal::ssh());
    }
    if lower.starts_with("https://") {
        return https(harness, &s["https://".len()..]).map(Form::Remote);
    }
    if lower.contains("://") {
        return Err(refusal::other_scheme());
    }
    if s.starts_with('~') {
        return Err(refusal::tilde());
    }
    if Path::new(s).is_absolute() {
        return Ok(Form::Local);
    }
    // `C:folder`: relative to the folder drive C is at.
    if matches!(s.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic()) {
        return Err(refusal::relative());
    }
    // git's `user@host:path` and `host:path`.
    if let Some((before, _)) = s.split_once(':')
        && !before.contains(['/', '\\'])
        && before.contains(['@', '.'])
    {
        return Err(refusal::ssh());
    }
    if s.starts_with('.') || s.contains('\\') {
        return Err(refusal::relative());
    }
    if is_owner_repo(s) {
        return Ok(Form::Remote(MarketSourceKind::Github));
    }
    if let Some(i) = s.find(['#', '@'])
        && is_owner_repo(&s[..i])
    {
        return Err(refusal::ref_in_source());
    }
    Err(refusal::unknown_form())
}

/// An `https` URL, from after the scheme. Parsed here as it is written, so
/// that what is checked is what the CLI gets.
fn https(harness: HarnessId, rest: &str) -> Result<MarketSourceKind, Text> {
    if rest.contains('?') {
        return Err(refusal::url_credentials());
    }
    let end = rest.find(['/', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err(refusal::url_credentials());
    }
    if rest.contains('#') {
        return Err(refusal::url_fragment());
    }
    if rest.chars().any(|c| c.is_whitespace() || c == '\\') {
        return Err(refusal::url_form());
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let host_ok = host
        .bytes()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'));
    let port_ok =
        port.is_none_or(|p| p.bytes().all(|c| c.is_ascii_digit()) && p.parse::<u16>().is_ok());
    if !host_ok || !port_ok {
        return Err(refusal::url_form());
    }
    if path
        .split('/')
        .any(|seg| seg.to_ascii_lowercase().replace("%2e", ".") == "..")
    {
        return Err(refusal::url_dots());
    }
    Ok(match harness {
        HarnessId::Claude => claude_url_kind(host, path),
        _ => MarketSourceKind::Git,
    })
}

/// How Claude Code reads an `https` URL: a git repository, or a
/// `marketplace.json` to download (code.claude.com/docs, plugin
/// marketplaces).
fn claude_url_kind(host: &str, path: &str) -> MarketSourceKind {
    let path = path.trim_end_matches('/');
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let github = host.eq_ignore_ascii_case("github.com") && segments.len() == 2;
    let gitlab = host.eq_ignore_ascii_case("gitlab.com")
        && segments.len() >= 2
        && !path.ends_with(".json")
        && !segments.contains(&"-");
    if path.ends_with(".git") || path.contains("/_git/") || github || gitlab {
        MarketSourceKind::Git
    } else {
        MarketSourceKind::Url
    }
}

/// A branch or tag for a source of `kind`.
fn check_ref(harness: HarnessId, kind: MarketSourceKind, r: &str) -> Result<(), Text> {
    let taken = match kind {
        MarketSourceKind::Github => true,
        // Copilot with a URL has not been tried.
        MarketSourceKind::Git => harness != HarnessId::Copilot,
        _ => false,
    };
    if !taken {
        return Err(refusal::ref_not_taken(harness));
    }
    let ok = r.len() <= MAX_REF_CHARS
        && r.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'/' | b'-'))
        && !r.starts_with(['-', '/'])
        && !r.ends_with('/')
        && !r.ends_with(".lock")
        && !r.contains("..")
        && !r.contains("//");
    if ok {
        Ok(())
    } else {
        Err(refusal::ref_invalid())
    }
}

// ---- a local source -------------------------------------------------------------

/// An absolute path as it goes to the CLI (`\` only, no `.` segment and no
/// trailing `\`), on a fixed drive. Nothing on the drive is looked at
/// before its type is known.
#[cfg(windows)]
fn normalize_local(s: &str) -> Result<String, Text> {
    use crate::scan::mcp::{drive_is_local, drive_is_network};

    let s = s.replace('/', "\\");
    let (letter, rest) = match s.as_bytes() {
        [d, b':', b'\\', ..] if d.is_ascii_alphabetic() => (d.to_ascii_uppercase(), &s[3..]),
        _ => return Err(refusal::unknown_form()),
    };
    let mut segments = Vec::new();
    for segment in rest.split('\\') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        // Windows drops trailing dots and spaces: `.. ` is `..`.
        if segment.trim_end_matches([' ', '.']).is_empty() {
            return Err(refusal::path_dots());
        }
        // A stream of a file (`name:stream`).
        if segment.contains(':') {
            return Err(refusal::unknown_form());
        }
        segments.push(segment);
    }
    if drive_is_network(letter) {
        return Err(refusal::network());
    }
    if !drive_is_local(letter) {
        return Err(refusal::not_fixed_drive());
    }
    Ok(format!("{}{}", &s[..3], segments.join("\\")))
}

#[cfg(not(windows))]
fn normalize_local(s: &str) -> Result<String, Text> {
    let mut segments = Vec::new();
    for segment in s.split('/') {
        match segment {
            "" | "." => {}
            ".." => return Err(refusal::path_dots()),
            _ => segments.push(segment),
        }
    }
    Ok(format!("/{}", segments.join("/")))
}

fn local(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    s: &str,
) -> Result<SourceSpec, SourceError> {
    if s.contains('#') {
        return Err(invalid(refusal::path_hash()));
    }
    let arg = normalize_local(s).map_err(invalid)?;
    let display = Display::new(paths.home());
    let shown_of = |p: &Path| mask_user_dirs(&display.path(p));
    let path = PathBuf::from(&arg);
    let shown = shown_of(&path);
    let meta = std::fs::metadata(&path).map_err(|_| invalid(refusal::path_missing(&shown)))?;
    let (kind, manifest) = if meta.is_dir() {
        let found = manifest_candidates(harness)
            .iter()
            .map(|rel| path.join(rel))
            .find(|p| p.is_file())
            .ok_or_else(|| invalid(refusal::manifest_missing()))?;
        (MarketSourceKind::Directory, found)
    } else if harness != HarnessId::Claude {
        return Err(invalid(refusal::folder_only(harness)));
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        (MarketSourceKind::File, path.clone())
    } else {
        return Err(invalid(refusal::not_json_file()));
    };
    let at = shown_of(&manifest);
    let value = read_manifest(fs, &manifest, &at).map_err(invalid)?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| invalid(refusal::manifest_no_name(&at)))?;
    if kind == MarketSourceKind::File && !value.get("plugins").is_some_and(Value::is_array) {
        return Err(invalid(refusal::manifest_no_plugins(&at)));
    }
    if !name_ok(harness, name) {
        return Err(SourceError {
            code: MarketCode::NameInvalid,
            reason: refusal::name_invalid(harness, name),
        });
    }
    if reserved(paths, fs, harness, name) {
        return Err(SourceError {
            code: MarketCode::Reserved,
            reason: refusal::reserved(name),
        });
    }
    Ok(SourceSpec {
        kind,
        arg,
        git_ref: None,
        shown,
        name: Some(name.to_string()),
    })
}

/// A manifest as JSON (`at` is how it is shown).
fn read_manifest(fs: &SafeFs, path: &Path, at: &str) -> Result<Value, Text> {
    let data = fs.read_all(path, MAX_MANIFEST).map_err(|e| match e {
        ReadError::Denied => common::read_denied(at),
        ReadError::TooLarge => common::read_too_large(at),
        _ => common::read_failed(at),
    })?;
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
    serde_json::from_slice(data).map_err(|_| common::invalid_json(at, "JSON"))
}

// ---- reserved names -------------------------------------------------------------

/// Whether `harness` keeps `name` for itself.
fn reserved(paths: &Paths, fs: &SafeFs, harness: HarnessId, name: &str) -> bool {
    match harness {
        HarnessId::Claude => claude_reserved(name),
        HarnessId::Copilot => name == "awesome-copilot",
        HarnessId::Codex => {
            CODEX_RESERVED.contains(&name) || codex_curated_name(paths, fs).as_deref() == Some(name)
        }
        _ => false,
    }
}

/// The table's names in any case and "another spelling" of them (trailing
/// dots dropped, every symbol but `_` read as `-`), and the names that
/// start with `claudeai-`.
fn claude_reserved(name: &str) -> bool {
    if CLAUDE_RESERVED_MEMBERS.contains(&name) {
        return true;
    }
    let spelled: String = name
        .trim_end_matches('.')
        .chars()
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
            '_' => '_',
            _ => '-',
        })
        .collect();
    CLAUDE_RESERVED.contains(&spelled.as_str()) || spelled.starts_with("claudeai-")
}

/// The name of the curated marketplace Codex keeps on disk.
fn codex_curated_name(paths: &Paths, fs: &SafeFs) -> Option<String> {
    let root = paths.codex_curated();
    let manifest = manifest_candidates(HarnessId::Codex)
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.is_file())?;
    let value = read_manifest(fs, &manifest, "").ok()?;
    value.get("name")?.as_str().map(str::to_string)
}
