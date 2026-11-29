//! The git working tree a linked skill's real folder is in (P5), found from
//! the files alone: the scan never starts git (`git status` would run the
//! person's `core.fsmonitor` program and may write the index).
//!
//! The search goes up from the real folder and looks at `<folder>/.git` by
//! its attributes only. It never looks at a folder that is the home, the
//! OS's own home or one that holds them ([`Paths::git_search_ceilings`]):
//! a toplevel there would take in every harness's settings. For a fake
//! home it stays strictly inside the folder that holds the fake home (a
//! test's temporary folder), so a test never looks at the real profile,
//! even when its temporary folder lies inside it. It does not look at
//! network locations or drive roots, and stops after [`MAX_LEVELS`]
//! folders. What it found for a folder is kept for the rest of the scan.
//!
//! `HEAD` is read as text through [`SafeFs`]: `.git/HEAD`, then the loose
//! ref (`refs/heads/<branch>`) or `packed-refs`. A reftable repository has
//! no such files: its `HEAD` is unknown, and so is its fingerprint.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::model::GitFacts;
use crate::paths::Paths;
use crate::safefs::{SafeFs, normalize};
use crate::scan::util::Display;
use crate::update::names;

/// How many folders the search looks at, at most.
pub const MAX_LEVELS: usize = 40;
const MAX_HEAD_BYTES: u64 = 4 * 1024;
const MAX_REFS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// What `<folder>/.git` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotGit {
    /// A folder: the toplevel of a working tree.
    Dir,
    /// A file or a link (a submodule, a linked worktree, ...).
    Other,
}

/// The working tree found above a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub toplevel: PathBuf,
    pub dot_git: DotGit,
}

/// One search for `.git` folders, for one scan.
#[derive(Debug)]
pub struct Search {
    /// Never looked at, nor any folder that holds one of them.
    ceilings: Vec<PathBuf>,
    /// For a fake home: only folders strictly inside one of these (the
    /// same folder as written and as resolved; none: nothing is searched).
    within: Option<Vec<PathBuf>>,
    /// "Is this drive letter local?" (replaced in tests).
    drive_check: fn(u8) -> bool,
    /// What `<folder>/.git` is (replaced in tests).
    probe: fn(&Path) -> Option<DotGit>,
    drives: HashMap<u8, bool>,
    /// By normalised folder: what the search found at or above it.
    found: HashMap<String, Option<Found>>,
    /// Every `<folder>/.git` looked at, when they are recorded (tests).
    pub probes: Option<Vec<PathBuf>>,
}

/// `<folder>/.git` as the file system says, without following a link.
fn probe_disk(dot_git: &Path) -> Option<DotGit> {
    let m = std::fs::symlink_metadata(dot_git).ok()?;
    Some(if m.is_dir() {
        DotGit::Dir
    } else {
        DotGit::Other
    })
}

/// The drive letter of an absolute path (`C:\…`, `\\?\C:\…`); `None` for
/// UNC paths and anything else.
fn drive_letter(p: &Path) -> Option<u8> {
    match p.components().next()? {
        Component::Prefix(pre) => match pre.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => Some(d.to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    }
}

impl Search {
    /// The search of a scan of `paths`.
    pub fn new(paths: &Paths) -> Self {
        Search::with(
            paths.git_search_ceilings(),
            paths.git_search_within(),
            crate::scan::mcp::drive_is_local,
            probe_disk,
        )
    }

    /// A search with its own limits and probes (tests).
    pub fn with(
        ceilings: Vec<PathBuf>,
        within: Option<Vec<PathBuf>>,
        drive_check: fn(u8) -> bool,
        probe: fn(&Path) -> Option<DotGit>,
    ) -> Self {
        Search {
            ceilings,
            within,
            drive_check,
            probe,
            drives: HashMap::new(),
            found: HashMap::new(),
            probes: None,
        }
    }

    fn local(&mut self, p: &Path) -> bool {
        let Some(letter) = drive_letter(p) else {
            return false;
        };
        if let Some(&known) = self.drives.get(&letter) {
            return known;
        }
        let local = (self.drive_check)(letter);
        self.drives.insert(letter, local);
        local
    }

    /// The search does not look at `dir` (nor above it).
    fn stops_at(&self, dir: &Path) -> bool {
        if dir.parent().is_none() || names::parts(dir).len() < 2 {
            return true;
        }
        if let Some(w) = &self.within
            && !w.iter().any(|w| names::inside(w, dir))
        {
            return true;
        }
        self.ceilings.iter().any(|c| names::contains(dir, c))
    }

    /// The working tree whose `.git` is at `start` or the nearest folder
    /// above it, within the limits (see the module docs).
    pub fn find(&mut self, start: &Path) -> Option<Found> {
        if !start.is_absolute() || !self.local(start) {
            return None;
        }
        let mut visited: Vec<String> = Vec::new();
        let mut result = None;
        let mut dir = Some(start.to_path_buf());
        let mut levels = 0;
        while let Some(d) = dir {
            if levels >= MAX_LEVELS || self.stops_at(&d) {
                break;
            }
            let key = normalize(&d);
            if let Some(known) = self.found.get(&key) {
                result = known.clone();
                break;
            }
            visited.push(key);
            let dot = d.join(".git");
            if let Some(list) = &mut self.probes {
                list.push(dot.clone());
            }
            if let Some(kind) = (self.probe)(&dot) {
                result = Some(Found {
                    toplevel: d.clone(),
                    dot_git: kind,
                });
                break;
            }
            levels += 1;
            dir = d.parent().map(Path::to_path_buf);
        }
        for key in visited {
            self.found.insert(key, result.clone());
        }
        result
    }
}

/// A full object id (SHA-1 or SHA-256), lower case.
pub fn is_object_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A ref name acm reads as a file: `refs/…`, every part a safe file name.
fn readable_ref(name: &str) -> bool {
    name.starts_with("refs/") && names::check_relative(name).is_ok()
}

fn read_text(fs: &SafeFs, p: &Path, max: u64) -> Option<String> {
    let bytes = fs.read_all(p, max).ok()?;
    String::from_utf8(bytes).ok()
}

/// The commit a ref points at, from its loose file or `packed-refs`.
fn read_ref(fs: &SafeFs, git_dir: &Path, name: &str) -> Option<String> {
    let mut file = git_dir.to_path_buf();
    for part in name.split('/') {
        file.push(part);
    }
    if let Some(t) = read_text(fs, &file, MAX_HEAD_BYTES) {
        let t = t.trim();
        return is_object_id(t).then(|| t.to_ascii_lowercase());
    }
    let packed = read_text(fs, &git_dir.join("packed-refs"), MAX_REFS_BYTES)?;
    packed
        .lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with('^'))
        .filter_map(|l| l.trim_end().split_once(' '))
        .find(|(_, r)| *r == name)
        .map(|(sha, _)| sha)
        .filter(|sha| is_object_id(sha))
        .map(str::to_ascii_lowercase)
}

/// `true` when the repository keeps its refs in a reftable (no ref files).
pub fn is_reftable(git_dir: &Path) -> bool {
    git_dir.join("reftable").is_dir()
}

/// `true` for a partial clone (`git clone --filter=…`): its `.git/config`
/// names a promisor remote (`remote.<name>.promisor`, a
/// `partialclonefilter`) or `extensions.partialClone`, or it holds a
/// promisor pack (`objects/pack/*.promisor`). git fetches the objects such
/// a repository lacks from its remote on its own, so a check or a plan
/// would use the network and write to `.git` where acm says it does not;
/// acm neither checks nor updates one. Read from the files (git is not
/// started); `include` is not followed.
pub fn is_partial_clone(git_dir: &Path) -> bool {
    let promisor_pack = std::fs::read_dir(git_dir.join("objects").join("pack")).is_ok_and(|d| {
        d.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".promisor")
        })
    });
    if promisor_pack {
        return true;
    }
    let config = git_dir.join("config");
    let small =
        std::fs::metadata(&config).is_ok_and(|m| m.is_file() && m.len() <= MAX_CONFIG_BYTES);
    let Some(text) = small
        .then(|| std::fs::read(&config).ok())
        .flatten()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
    else {
        return false;
    };
    let truthy = |v: &str| {
        matches!(
            v.to_ascii_lowercase().as_str(),
            "" | "true" | "yes" | "on" | "1"
        )
    };
    let mut section: Option<(String, Option<String>)> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.starts_with('[') {
            section = section_of(line);
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some((k, v)) => (k.trim().to_ascii_lowercase(), config_value(v)),
            // A key without `=` is true.
            None => (line.to_ascii_lowercase(), String::new()),
        };
        let partial = match section.as_ref().map(|(s, sub)| (s.as_str(), sub.is_some())) {
            Some(("extensions", false)) => key == "partialclone" && !value.is_empty(),
            Some(("remote", true)) => {
                (key == "promisor" && truthy(&value))
                    || (key == "partialclonefilter" && !value.is_empty())
            }
            _ => false,
        };
        if partial {
            return true;
        }
    }
    false
}

/// `(HEAD, branch)` of the repository whose `.git` folder is `git_dir`:
/// the commit is `None` when it cannot be read from the files (a reftable,
/// a branch with no commit yet), the branch is `None` when `HEAD` is
/// detached.
pub fn read_head(fs: &SafeFs, git_dir: &Path) -> (Option<String>, Option<String>) {
    if is_reftable(git_dir) {
        return (None, None);
    }
    let Some(text) = read_text(fs, &git_dir.join("HEAD"), MAX_HEAD_BYTES) else {
        return (None, None);
    };
    let text = text.trim();
    if let Some(name) = text.strip_prefix("ref:") {
        let name = name.trim();
        if !readable_ref(name) {
            return (None, None);
        }
        let branch = name.strip_prefix("refs/heads/").map(str::to_string);
        // A reftable repository's `HEAD` file points at this placeholder.
        if branch.as_deref() == Some(".invalid") {
            return (None, None);
        }
        return (read_ref(fs, git_dir, name), branch);
    }
    if is_object_id(text) {
        return (Some(text.to_ascii_lowercase()), None);
    }
    (None, None)
}

/// The facts of the working tree `found` (its `HEAD` read as text).
pub fn facts(fs: &SafeFs, found: &Found) -> GitFacts {
    let git_dir = found.toplevel.join(".git");
    let (head, branch) = match found.dot_git {
        DotGit::Dir => read_head(fs, &git_dir),
        DotGit::Other => (None, None),
    };
    GitFacts {
        toplevel: found.toplevel.clone(),
        git_dir,
        head,
        branch,
    }
}

// ---- the remote, for the source column ----------------------------------------

/// Where a remote URL points, without user info, port, query or `.git`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// `host` and the path on it (`owner/repo`).
    Host { host: String, path: String },
    /// A folder on this computer (a path or a `file://` URL).
    Local(String),
}

/// `url` of `git remote`, reduced to what can be shown (user info and the
/// query are taken off first, as for an MCP server's URL).
pub fn place_of(url: &str) -> Place {
    let masked = crate::scan::mcp::mask_url(url);
    let url = masked.as_str();
    let clean_path = |p: &str| {
        let p = p.split(['?', '#']).next().unwrap_or_default();
        let p = p.trim_matches('/');
        p.strip_suffix(".git").unwrap_or(p).to_string()
    };
    if let Some((scheme, rest)) = url.split_once("://")
        && !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        if scheme.eq_ignore_ascii_case("file") {
            // `file:///C:/x` → `C:/x`; `file://server/share/x` and
            // `file:////server/share/x` are on a server (reached over the
            // network).
            if let Some(unc) = rest.strip_prefix("//") {
                return unc_place(unc).unwrap_or_else(|| Place::Local(format!("//{unc}")));
            }
            if !rest.starts_with('/') {
                let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
                if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                    return Place::Host {
                        host: host.to_ascii_lowercase(),
                        path: clean_path(path),
                    };
                }
            }
            let p = rest.strip_prefix('/').unwrap_or(rest);
            let p = p
                .strip_prefix("localhost/")
                .or_else(|| p.strip_prefix("LOCALHOST/"))
                .unwrap_or(p);
            let p = match p.as_bytes() {
                [_, b':', ..] => p.to_string(),
                _ => format!("/{p}"),
            };
            return Place::Local(p);
        }
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        let host = authority.rsplit('@').next().unwrap_or_default();
        let host = if host.starts_with('[') {
            host.split_inclusive(']').next().unwrap_or(host)
        } else {
            host.split(':').next().unwrap_or(host)
        };
        return Place::Host {
            host: host.to_ascii_lowercase(),
            path: clean_path(&rest[end..]),
        };
    }
    // A UNC path (`\\server\share\…`, `//server/share/…`): on a server.
    if let Some(unc) = url.strip_prefix(r"\\").or_else(|| url.strip_prefix("//"))
        && let Some(place) = unc_place(unc)
    {
        return place;
    }
    // scp-like `[user@]host:path` (not a drive letter, nothing before `:`
    // that looks like a path).
    if let Some((before, after)) = url.split_once(':')
        && before.len() > 1
        && !before.contains(['/', '\\'])
    {
        let host = before.rsplit('@').next().unwrap_or(before);
        if !host.is_empty() {
            return Place::Host {
                host: host.to_ascii_lowercase(),
                path: clean_path(after),
            };
        }
    }
    Place::Local(url.to_string())
}

/// The server and path of a UNC path without its leading `\\` (`None` for
/// `\\?\…` and `\\.\…`, paths on this PC).
fn unc_place(unc: &str) -> Option<Place> {
    if unc.starts_with(['?', '.']) {
        return None;
    }
    let mut parts = unc.split(['/', '\\']).filter(|p| !p.is_empty());
    let host = parts.next()?.to_ascii_lowercase();
    let path: Vec<&str> = parts.collect();
    let path = path.join("/");
    let path = path.strip_suffix(".git").unwrap_or(&path).to_string();
    Some(Place::Host { host, path })
}

/// The drive letter (`Z:`) of a source column made by [`label`] when it
/// is a folder on a drive mapped to a network share.
pub fn network_drive_of_label(label: &str) -> Option<String> {
    let b = label.strip_prefix("git: ")?.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        .then(|| b[0].to_ascii_uppercase())
        .filter(|l| crate::scan::mcp::drive_is_network(*l))
        .map(|l| format!("{}:", l as char))
}

/// The source column of a git skill: `git: <host>/<path>`, or `git:` and
/// the local folder of the remote (or of the working tree, without one).
pub fn label(place: Option<&Place>, toplevel: &Path, display: &Display) -> String {
    match place {
        Some(Place::Host { host, path }) if path.is_empty() => format!("git: {host}"),
        Some(Place::Host { host, path }) => format!("git: {host}/{path}"),
        Some(Place::Local(p)) => format!("git: {}", display.path(Path::new(p))),
        None => format!("git: {}", display.path(toplevel)),
    }
}

/// The host in a source column made by [`label`] (`None` for a local
/// folder).
pub fn host_of_label(label: &str) -> Option<&str> {
    let shown = label.strip_prefix("git: ")?;
    let b = shown.as_bytes();
    let local = shown.starts_with(['~', '/', '\\']) || b.get(1) == Some(&b':');
    if local {
        return None;
    }
    shown.split('/').next().filter(|h| !h.is_empty())
}

/// A value of `.git/config`: quotes removed, a comment cut off.
fn config_value(raw: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut chars = raw.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            '#' | ';' if !quoted => break,
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// `[section "sub"]` (or the old `[section.sub]`) → (section in lower
/// case, subsection).
fn section_of(line: &str) -> Option<(String, Option<String>)> {
    let inner = line.strip_prefix('[')?.split(']').next()?.trim();
    if let Some((name, rest)) = inner.split_once(char::is_whitespace) {
        let sub = rest.trim().trim_matches('"').to_string();
        return Some((name.to_ascii_lowercase(), Some(sub)));
    }
    match inner.split_once('.') {
        Some((name, sub)) => Some((name.to_ascii_lowercase(), Some(sub.to_string()))),
        None => Some((inner.to_ascii_lowercase(), None)),
    }
}

/// Where the branch's remote (else `origin`, else the first remote) points,
/// read from `.git/config` (`include` and `insteadOf` are not followed: it
/// is only shown). `None` without a remote URL, or when the branch tracks
/// a local branch (`remote = .`).
pub fn remote_place(fs: &SafeFs, git_dir: &Path, branch: Option<&str>) -> Option<Place> {
    let text = read_text(fs, &git_dir.join("config"), MAX_CONFIG_BYTES)?;
    let mut section: Option<(String, Option<String>)> = None;
    let mut urls: Vec<(String, String)> = Vec::new();
    let mut branch_remote: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.starts_with('[') {
            section = section_of(line);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        match &section {
            Some((s, Some(name)))
                if s == "remote" && key == "url" && !urls.iter().any(|(n, _)| n == name) =>
            {
                urls.push((name.clone(), config_value(value)));
            }
            Some((s, Some(name)))
                if s == "branch" && key == "remote" && branch.is_some_and(|b| b == name) =>
            {
                branch_remote = Some(config_value(value));
            }
            _ => {}
        }
    }
    let url = match branch_remote.as_deref() {
        Some(".") => return None,
        Some(r) => urls.iter().find(|(n, _)| n == r),
        None => None,
    }
    .or_else(|| urls.iter().find(|(n, _)| n == "origin"))
    .or_else(|| urls.first())?;
    Some(place_of(&url.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_git(_: &Path) -> Option<DotGit> {
        None
    }

    fn git_at_dev(p: &Path) -> Option<DotGit> {
        (normalize(p) == normalize(Path::new(r"C:\Users\someone\dev\.git"))).then_some(DotGit::Dir)
    }

    /// The real home's rules, on made-up paths (nothing is read from the
    /// disk): the search never looks at the home's `.git` or above it.
    #[test]
    fn stops_before_the_home() {
        let home = PathBuf::from(r"C:\Users\someone");
        let mut s = Search::with(vec![home.clone()], None, |_| true, no_git);
        s.probes = Some(Vec::new());
        assert_eq!(s.find(Path::new(r"C:\Users\someone\dev\skills\x")), None);
        let probes: Vec<String> = s
            .probes
            .take()
            .unwrap()
            .iter()
            .map(|p| normalize(p))
            .collect();
        assert_eq!(
            probes,
            [
                r"c:\users\someone\dev\skills\x\.git",
                r"c:\users\someone\dev\skills\.git",
                r"c:\users\someone\dev\.git",
            ]
        );
        // Outside the home: up to (not into) the drive root.
        let mut s = Search::with(vec![home.clone()], None, |_| true, no_git);
        s.probes = Some(Vec::new());
        s.find(Path::new(r"D:\repos\r\x"));
        let probes: Vec<String> = s
            .probes
            .take()
            .unwrap()
            .iter()
            .map(|p| normalize(p))
            .collect();
        assert_eq!(
            probes,
            [r"d:\repos\r\x\.git", r"d:\repos\r\.git", r"d:\repos\.git"]
        );
        // Above the home (`C:\Users\x`): `C:\Users` holds the home.
        let mut s = Search::with(vec![home.clone()], None, |_| true, no_git);
        s.probes = Some(Vec::new());
        s.find(Path::new(r"C:\Users\other\x"));
        let probes: Vec<String> = s
            .probes
            .take()
            .unwrap()
            .iter()
            .map(|p| normalize(p))
            .collect();
        assert_eq!(probes, [r"c:\users\other\x\.git", r"c:\users\other\.git"]);
    }

    #[test]
    fn finds_and_remembers() {
        let home = PathBuf::from(r"C:\Users\someone");
        let mut s = Search::with(vec![home], None, |_| true, git_at_dev);
        s.probes = Some(Vec::new());
        let found = s.find(Path::new(r"C:\Users\someone\dev\skills\a")).unwrap();
        assert_eq!(found.toplevel, PathBuf::from(r"C:\Users\someone\dev"));
        assert_eq!(found.dot_git, DotGit::Dir);
        let n = s.probes.as_ref().unwrap().len();
        // A sibling asks only for its own folder; the rest is remembered.
        assert_eq!(
            s.find(Path::new(r"C:\Users\someone\dev\skills\b")),
            Some(found)
        );
        assert_eq!(s.probes.as_ref().unwrap().len(), n + 1);
    }

    #[test]
    fn stays_inside_a_fake_home_parent_and_on_local_drives() {
        let mut s = Search::with(
            vec![PathBuf::from(r"C:\t\1\home")],
            Some(vec![PathBuf::from(r"C:\t\1")]),
            |_| true,
            no_git,
        );
        s.probes = Some(Vec::new());
        s.find(Path::new(r"C:\t\1\repos\r\x"));
        s.find(Path::new(r"C:\t\2\x"));
        let probes: Vec<String> = s
            .probes
            .take()
            .unwrap()
            .iter()
            .map(|p| normalize(p))
            .collect();
        assert_eq!(
            probes,
            [
                r"c:\t\1\repos\r\x\.git",
                r"c:\t\1\repos\r\.git",
                r"c:\t\1\repos\.git"
            ]
        );
        // A network drive, a UNC path, a relative path: nothing is looked at.
        let mut s = Search::with(Vec::new(), None, |d| d != b'Z', no_git);
        s.probes = Some(Vec::new());
        s.find(Path::new(r"Z:\share\x"));
        s.find(Path::new(r"\\server\share\x"));
        s.find(Path::new(r"relative\x"));
        assert!(s.probes.unwrap().is_empty());
    }

    /// A fake home written through a junction, searched from the resolved
    /// folders the scan starts from: its `.git` is never looked at (the
    /// ceiling is compared resolved too), and a working tree beside it is
    /// still found (so is the folder it stays inside) (I-3).
    #[test]
    fn a_home_given_through_a_junction_still_stops_the_search() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        let home_real = real.join("box").join("home");
        for d in [
            home_real.join(".git"),
            home_real.join("notes/skills/x"),
            real.join("box/repo/.git"),
            real.join("box/repo/skills/y"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        let link = tmp.path().join("j");
        junction::create(&real, &link).unwrap();
        let paths = Paths::from_home(link.join("box").join("home"));
        let mut s = Search::new(&paths);
        s.probes = Some(Vec::new());
        let resolved = |p: PathBuf| {
            PathBuf::from(crate::scan::util::strip_verbatim(
                &std::fs::canonicalize(p).unwrap().to_string_lossy(),
            ))
        };
        let x = resolved(home_real.join("notes/skills/x"));
        assert_eq!(s.find(&x), None, "the home is not a working tree");
        let probes: Vec<String> = s
            .probes
            .take()
            .unwrap()
            .iter()
            .map(|p| normalize(p))
            .collect();
        assert_eq!(probes.len(), 3, "{probes:?}");
        assert!(
            probes.iter().all(|p| !p.ends_with(r"\home\.git")),
            "{probes:?}"
        );
        let y = resolved(real.join("box/repo/skills/y"));
        let found = s.find(&y).expect("the working tree beside the home");
        assert!(names::same(
            &found.toplevel,
            &resolved(real.join("box/repo"))
        ));
        // The written forms are kept as well.
        let ceilings = paths.git_search_ceilings();
        assert!(ceilings.iter().any(|c| names::same(c, paths.home())));
        assert!(
            ceilings
                .iter()
                .any(|c| names::same(c, &resolved(home_real.clone())))
        );
    }

    #[test]
    fn stops_after_the_level_limit() {
        let mut deep = PathBuf::from(r"D:\");
        for i in 0..60 {
            deep.push(format!("d{i}"));
        }
        let mut s = Search::with(Vec::new(), None, |_| true, no_git);
        s.probes = Some(Vec::new());
        s.find(&deep);
        assert_eq!(s.probes.unwrap().len(), MAX_LEVELS);
    }

    #[test]
    fn remote_urls_are_reduced() {
        let host = |h: &str, p: &str| Place::Host {
            host: h.into(),
            path: p.into(),
        };
        for (url, want) in [
            (
                "https://github.com/owner/repo.git",
                host("github.com", "owner/repo"),
            ),
            (
                "https://user:TOKEN@GitHub.com:443/owner/repo/?x=SECRET#f",
                host("github.com", "owner/repo"),
            ),
            (
                "git@github.com:owner/repo.git",
                host("github.com", "owner/repo"),
            ),
            (
                "ssh://git@gitlab.example:2222/g/r.git",
                host("gitlab.example", "g/r"),
            ),
            ("http://[::1]:8080/r", host("[::1]", "r")),
            ("https://u:pa/ss@host.example/x", host("host.example", "x")),
            (
                "file:///C:/repos/bare.git",
                Place::Local("C:/repos/bare.git".into()),
            ),
            (
                r"C:\repos\bare.git",
                Place::Local(r"C:\repos\bare.git".into()),
            ),
            ("../bare", Place::Local("../bare".into())),
            (
                "file://localhost/C:/repos/bare.git",
                Place::Local("C:/repos/bare.git".into()),
            ),
            // On a share: its server is reached over the network (C-3).
            (r"\\NAS\git\tools.git", host("nas", "git/tools")),
            ("//nas/git/tools.git", host("nas", "git/tools")),
            ("file://nas/git/tools.git", host("nas", "git/tools")),
            ("file:////nas/git/tools.git", host("nas", "git/tools")),
        ] {
            assert_eq!(place_of(url), want, "{url}");
        }
        let d = Display::new(Path::new(r"C:\Users\someone"));
        let l = label(
            Some(&place_of(r"\\nas\git\tools.git")),
            Path::new("C:/r"),
            &d,
        );
        assert_eq!(
            (l.as_str(), host_of_label(&l)),
            ("git: nas/git/tools", Some("nas"))
        );
        // A fixed disk is not a network drive.
        assert_eq!(network_drive_of_label("git: C:/repos/x"), None);
        assert_eq!(network_drive_of_label("git: ~/x"), None);
        let d = Display::new(Path::new(r"C:\Users\someone"));
        let top = Path::new(r"C:\Users\someone\dev\r");
        let l = label(Some(&place_of("https://u:p@github.com/o/r.git")), top, &d);
        assert_eq!(l, "git: github.com/o/r");
        assert_eq!(host_of_label(&l), Some("github.com"));
        let l = label(
            Some(&Place::Local(r"C:\Users\someone\bare".into())),
            top,
            &d,
        );
        assert_eq!(l, "git: ~/bare");
        assert_eq!(host_of_label(&l), None);
        let l = label(None, top, &d);
        assert_eq!(l, "git: ~/dev/r");
        assert_eq!(host_of_label(&l), None);
        assert_eq!(host_of_label("git: D:/x"), None);
        assert_eq!(host_of_label("owner/repo"), None);
    }

    /// A partial clone, from its config or a promisor pack (I-1, C-1).
    #[test]
    fn partial_clones_are_told_from_their_files() {
        let tmp = tempfile::tempdir().unwrap();
        let git_dir = tmp.path().join(".git");
        std::fs::create_dir_all(git_dir.join("objects/pack")).unwrap();
        let config = git_dir.join("config");
        assert!(!is_partial_clone(&git_dir), "no config");
        for (text, partial) in [
            (
                "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = x\n",
                false,
            ),
            ("[remote \"origin\"]\n\turl = x\n\tpromisor = true\n", true),
            ("[remote \"origin\"]\n\tpromisor = false\n", false),
            (
                "[remote \"origin\"]\n\tpartialclonefilter = blob:none\n",
                true,
            ),
            ("[extensions]\n\tpartialClone = origin\n", true),
            ("[core]\n\tpromisor = true\n", false),
        ] {
            std::fs::write(&config, text).unwrap();
            assert_eq!(is_partial_clone(&git_dir), partial, "{text}");
        }
        std::fs::write(&config, "[core]\n").unwrap();
        std::fs::write(git_dir.join("objects/pack/pack-1.promisor"), "").unwrap();
        assert!(is_partial_clone(&git_dir));
    }

    #[test]
    fn config_sections_and_values() {
        assert_eq!(
            section_of(r#"[remote "origin"]"#),
            Some(("remote".into(), Some("origin".into())))
        );
        assert_eq!(
            section_of("[Branch.main]"),
            Some(("branch".into(), Some("main".into())))
        );
        assert_eq!(section_of("[core]"), Some(("core".into(), None)));
        assert_eq!(config_value(r#" "a b" # note"#), "a b");
        assert_eq!(config_value("x ; y"), "x");
    }
}
