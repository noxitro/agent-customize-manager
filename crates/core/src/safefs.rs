//! Guarded, read-only file access.
//!
//! Every file the scanner opens goes through [`SafeFs`]. It refuses the
//! credential files in [`Paths::denied_files`] and any file named `.env` /
//! `.env.*` in three steps:
//!
//! 1. lexically, before any file system call (also refusing `$` shares of this
//!    PC, such as `\\localhost\C$`, which alias local drives; `$` shares of
//!    other hosts are left to step 3);
//! 2. after opening, on the handle itself, so nothing can be swapped between the
//!    check and the read: the handle's final path (all links resolved) is checked
//!    again, and
//! 3. its volume serial and file index are compared with those of the denied
//!    files that exist, which also catches hard links.
//!
//! Only then is anything read from that same handle. The identities of the
//! denied files are taken with an attribute-only handle; their contents are
//! never read. Nothing here writes, creates or deletes anything.

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::paths::Paths;

/// Why a guarded read failed.
///
/// Its `Display` is a short technical name and is never shown to the
/// person: every caller matches the variant and writes its own sentence
/// with the path (`acm_core::text::common`).
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The path is on the deny-list (lexically, by the handle's final path or
    /// by file identity). Nothing was read from it.
    #[error("denied")]
    Denied,
    #[error("not found")]
    NotFound,
    #[error("too large")]
    TooLarge,
    #[error("io")]
    Io(#[source] std::io::Error),
}

impl From<std::io::Error> for ReadError {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::NotFound {
            ReadError::NotFound
        } else {
            ReadError::Io(e)
        }
    }
}

/// Bytes read from a file, possibly cut at the limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bytes {
    pub data: Vec<u8>,
    pub truncated: bool,
}

/// Read-only file access with a deny-list.
#[derive(Debug, Clone)]
pub struct SafeFs {
    /// Normalised (see [`normalize`]) denied paths, lexical form.
    denied: Vec<String>,
    /// Denied files expressed through their canonical parent directory.
    denied_canonical: Vec<String>,
    /// (volume serial, file index) of the denied files that exist.
    denied_ids: Vec<FileId>,
    /// This PC's name (`COMPUTERNAME`), for UNC aliases.
    computer: Option<String>,
}

/// Volume serial number and file index of an open file.
type FileId = (u64, u64);

#[cfg(windows)]
mod handle {
    use std::ffi::OsString;
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
        GetFileInformationByHandle, GetFinalPathNameByHandleW, VOLUME_NAME_DOS,
    };

    use super::FileId;

    /// Final path of the open file (links resolved), `\\?\` form.
    pub fn final_path(file: &File) -> Option<PathBuf> {
        let h = file.as_raw_handle();
        let mut buf = vec![0u16; 512];
        loop {
            // SAFETY: `h` is a valid handle owned by `file`; `buf` has the
            // length passed in.
            let n = unsafe {
                GetFinalPathNameByHandleW(
                    h,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
                )
            } as usize;
            if n == 0 {
                return None;
            }
            if n < buf.len() {
                buf.truncate(n);
                return Some(PathBuf::from(OsString::from_wide(&buf)));
            }
            buf.resize(n + 1, 0);
        }
    }

    /// Volume serial and file index of the open file.
    pub fn file_id(file: &File) -> Option<FileId> {
        // SAFETY: plain-old-data out parameter, zero is a valid bit pattern.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: valid handle owned by `file`, valid out pointer.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        (ok != 0).then(|| {
            (
                u64::from(info.dwVolumeSerialNumber),
                (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
            )
        })
    }

    /// Identity of a file through an attribute-only handle (no read access).
    pub fn id_of_path(path: &Path) -> Option<FileId> {
        let f = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .open(path)
            .ok()?;
        file_id(&f)
    }
}

#[cfg(not(windows))]
mod handle {
    use std::fs::File;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use super::FileId;

    pub fn final_path(file: &File) -> Option<PathBuf> {
        let _ = file;
        None
    }

    pub fn file_id(file: &File) -> Option<FileId> {
        let m = file.metadata().ok()?;
        Some((m.dev(), m.ino()))
    }

    pub fn id_of_path(path: &Path) -> Option<FileId> {
        let m = std::fs::metadata(path).ok()?;
        Some((m.dev(), m.ino()))
    }
}

/// Names that reach this PC over UNC.
fn is_local_host(server: &str, computer: Option<&str>) -> bool {
    let s = server.to_ascii_lowercase();
    matches!(
        s.as_str(),
        "localhost" | "::1" | "[::1]" | "0--1.ipv6-literal.net" | "."
    ) || s.starts_with("127.")
        || computer.is_some_and(|c| c.eq_ignore_ascii_case(&s))
}

/// `\\<this PC>\share$\...`: an administrative share of this PC aliases a
/// local drive and so bypasses path comparisons. `$` shares of other hosts
/// (`\\nas\dev$`) are ordinary; an alias through them is caught by identity.
fn is_local_dollar_share(path: &Path, computer: Option<&str>) -> bool {
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                share.to_string_lossy().ends_with('$')
                    && is_local_host(&server.to_string_lossy(), computer)
            }
            _ => false,
        },
        _ => false,
    }
}

/// Lower-cased, `\`-separated, `.`/`..`-collapsed form of a path, without the
/// `\\?\` verbatim prefix. Used only for comparisons.
pub fn normalize(path: &Path) -> String {
    let mut prefix = String::new();
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                prefix = match p.kind() {
                    Prefix::VerbatimDisk(d) | Prefix::Disk(d) => format!("{}:", d as char),
                    Prefix::VerbatimUNC(server, share) | Prefix::UNC(server, share) => format!(
                        r"\\{}\{}",
                        server.to_string_lossy(),
                        share.to_string_lossy()
                    ),
                    Prefix::Verbatim(s) | Prefix::DeviceNS(s) => s.to_string_lossy().into_owned(),
                };
            }
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
        }
    }
    let mut out = prefix;
    for p in parts {
        out.push('\\');
        out.push_str(&p);
    }
    out.to_lowercase()
}

/// `true` for `.env` and `.env.<anything>` (case-insensitive).
fn is_env_file(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|n| n == ".env" || n.starts_with(".env."))
}

impl SafeFs {
    pub fn new(paths: &Paths) -> Self {
        let files = paths.denied_files();
        let denied = files.iter().map(|p| normalize(p)).collect();
        // Resolve the parent directories (never the files themselves).
        let denied_canonical = files
            .iter()
            .filter_map(|f| {
                let parent = std::fs::canonicalize(f.parent()?).ok()?;
                Some(normalize(&parent.join(f.file_name()?)))
            })
            .collect();
        let denied_ids = files.iter().filter_map(|f| handle::id_of_path(f)).collect();
        Self {
            denied,
            denied_canonical,
            denied_ids,
            computer: std::env::var("COMPUTERNAME").ok().filter(|c| !c.is_empty()),
        }
    }

    /// Lexical check: no file system access.
    pub fn is_denied(&self, path: &Path) -> bool {
        if is_env_file(path) || is_local_dollar_share(path, self.computer.as_deref()) {
            return true;
        }
        let n = normalize(path);
        self.denied.contains(&n) || self.denied_canonical.contains(&n)
    }

    /// Checks an open handle: its final path and its identity. Fails closed
    /// when either cannot be determined (Windows).
    fn check_handle(&self, file: &File) -> Result<(), ReadError> {
        match handle::final_path(file) {
            Some(p) if self.is_denied(&p) => return Err(ReadError::Denied),
            Some(_) => {}
            None if cfg!(windows) => return Err(ReadError::Denied),
            None => {}
        }
        match handle::file_id(file) {
            Some(id) if self.denied_ids.contains(&id) => Err(ReadError::Denied),
            Some(_) => Ok(()),
            None => Err(ReadError::Denied),
        }
    }

    /// Reads at most `max` bytes. Denied paths fail with [`ReadError::Denied`]:
    /// lexically before touching them, otherwise after opening but before
    /// reading anything.
    pub fn read(&self, path: &Path, max: u64) -> Result<Bytes, ReadError> {
        if self.is_denied(path) {
            return Err(ReadError::Denied);
        }
        let file = File::open(path)?;
        self.check_handle(&file)?;
        let mut data = Vec::new();
        file.take(max.saturating_add(1)).read_to_end(&mut data)?;
        let truncated = data.len() as u64 > max;
        if truncated {
            data.truncate(max as usize);
        }
        Ok(Bytes { data, truncated })
    }

    /// Reads a whole file of at most `max` bytes; larger files are an error.
    pub fn read_all(&self, path: &Path, max: u64) -> Result<Vec<u8>, ReadError> {
        let b = self.read(path, max)?;
        if b.truncated {
            return Err(ReadError::TooLarge);
        }
        Ok(b.data)
    }
}

/// Canonical path, or `None` when it cannot be resolved (broken link, missing).
pub fn real_path(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn normalize_is_case_and_separator_insensitive() {
        assert_eq!(
            normalize(Path::new(r"C:\Users\A\.claude\..\.claude\x.json")),
            normalize(Path::new("c:/users/a/.claude/x.json"))
        );
        assert_eq!(
            normalize(Path::new(r"\\?\C:\Users\A")),
            normalize(Path::new(r"C:\users\a"))
        );
    }

    #[test]
    fn deny_list_refuses_without_touching_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path()).with_dsh_home(tmp.path().join("dsh"));
        let fs_guard = SafeFs::new(&paths);
        // None of these files exist: a NotFound would mean the guard touched them.
        for p in paths.denied_files() {
            assert!(!p.exists());
            assert!(
                matches!(fs_guard.read(&p, 1024), Err(ReadError::Denied)),
                "{p:?}"
            );
        }
        for p in [
            tmp.path().join("proj").join(".env"),
            tmp.path().join("proj").join(".ENV.local"),
            tmp.path()
                .join(".claude")
                .join("..")
                .join(".claude")
                .join(".credentials.json"),
            PathBuf::from(
                tmp.path()
                    .join(".CODEX")
                    .join("AUTH.JSON")
                    .to_string_lossy()
                    .replace('\\', "/"),
            ),
        ] {
            assert!(
                matches!(fs_guard.read(&p, 1024), Err(ReadError::Denied)),
                "{p:?}"
            );
        }
        // A normal missing file is NotFound (proves the check above was lexical).
        assert!(matches!(
            fs_guard.read(&tmp.path().join("nope.json"), 1024),
            Err(ReadError::NotFound)
        ));
    }

    #[test]
    fn hard_links_and_file_symlinks_to_secrets_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let cred = paths.claude_credentials();
        fs::create_dir_all(cred.parent().unwrap()).unwrap();
        fs::write(&cred, b"SECRET-TOKEN").unwrap();
        let codex = paths.codex_auth();
        fs::create_dir_all(codex.parent().unwrap()).unwrap();
        fs::write(&codex, b"SECRET-KEY").unwrap();
        let guard = SafeFs::new(&paths);

        // Hard links need no privilege: the name and folder look harmless.
        let other = tmp.path().join("elsewhere");
        fs::create_dir_all(&other).unwrap();
        for (i, target) in [&cred, &codex].into_iter().enumerate() {
            let hl = other.join(format!("notes{i}.md"));
            fs::hard_link(target, &hl).unwrap();
            assert!(
                matches!(guard.read(&hl, 1024), Err(ReadError::Denied)),
                "hard link {i}"
            );
        }
        // A junction to a folder holding a hard link.
        let jn = tmp.path().join("jn");
        junction::create(&other, &jn).unwrap();
        assert!(matches!(
            guard.read(&jn.join("notes0.md"), 1024),
            Err(ReadError::Denied)
        ));
        // A file symlink (needs the privilege; skipped without it).
        let sl = other.join("link.md");
        if std::os::windows::fs::symlink_file(&cred, &sl).is_ok() {
            assert!(matches!(guard.read(&sl, 1024), Err(ReadError::Denied)));
        } else {
            eprintln!("symlink privilege missing: file symlink case skipped");
        }
        // An ordinary file next to them is still readable.
        let ok = other.join("plain.md");
        fs::write(&ok, b"fine").unwrap();
        assert_eq!(guard.read_all(&ok, 100).unwrap(), b"fine");
    }

    #[test]
    fn local_dollar_shares_are_refused_lexically() {
        let mut guard = SafeFs::new(&Paths::from_home("h"));
        guard.computer = Some("MYPC".into());
        for p in [
            r"\\localhost\C$\Users\x\notes.md",
            r"\\?\UNC\127.0.0.1\c$\x.json",
            r"\\mypc\D$\x.json",
        ] {
            assert!(guard.is_denied(Path::new(p)), "{p}");
        }
        for p in [
            r"\\nas\dev$\proj\.mcp.json",
            r"\\server\share$\x",
            r"\\localhost\public\x.json",
            r"\\wsl.localhost\Ubuntu\home\x\.mcp.json",
        ] {
            assert!(!guard.is_denied(Path::new(p)), "{p}");
        }
    }

    /// Passes the lexical check, refused only by the handle's final path: a
    /// file symlink with a harmless name pointing at a `.env` file (`.env` is
    /// refused by name, not by identity, so step 3 cannot catch it).
    #[test]
    fn final_path_of_the_handle_is_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = SafeFs::new(&Paths::from_home(tmp.path()));
        let env = tmp.path().join("proj").join(".env");
        fs::create_dir_all(env.parent().unwrap()).unwrap();
        fs::write(&env, b"TOKEN=SECRET").unwrap();
        let link = tmp.path().join("notes.md");
        if std::os::windows::fs::symlink_file(&env, &link).is_err() {
            eprintln!("symlink privilege missing: skipped");
            return;
        }
        assert!(!guard.is_denied(&link), "the lexical check must pass");
        assert!(matches!(guard.read(&link, 1024), Err(ReadError::Denied)));
        // Through a junction to the folder holding the symlink: same result.
        let jn = tmp.path().join("jn");
        junction::create(tmp.path(), &jn).unwrap();
        assert!(!guard.is_denied(&jn.join("notes.md")));
        assert!(matches!(
            guard.read(&jn.join("notes.md"), 1024),
            Err(ReadError::Denied)
        ));
    }

    /// Reads the real credential file of a fake home through the
    /// `\\localhost\<drive>$` alias. Needs the administrative share (usually
    /// on for administrators): `cargo test -p acm-core -- --ignored unc_alias`
    #[test]
    #[ignore = "depends on the C$ administrative share"]
    fn unc_alias_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let cred = paths.claude_credentials();
        fs::create_dir_all(cred.parent().unwrap()).unwrap();
        fs::write(&cred, b"SECRET-TOKEN").unwrap();
        let guard = SafeFs::new(&paths);
        let real = fs::canonicalize(&cred).unwrap();
        let s = real.to_string_lossy();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        let (drive, rest) = s.split_once(":\\").unwrap();
        let alias = PathBuf::from(format!(r"\\localhost\{drive}$\{rest}"));
        println!("alias readable by std: {}", fs::read(&alias).is_ok());
        assert!(matches!(guard.read(&alias, 1024), Err(ReadError::Denied)));
        // Even without the lexical `$` rule the handle identity matches.
        let file = File::open(&alias).unwrap();
        assert!(matches!(guard.check_handle(&file), Err(ReadError::Denied)));
    }

    #[test]
    fn deny_list_refuses_existing_secret_and_links_to_it() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let cred = paths.claude_credentials();
        fs::create_dir_all(cred.parent().unwrap()).unwrap();
        fs::write(&cred, b"SECRET-TOKEN").unwrap();
        let guard = SafeFs::new(&paths);
        assert!(matches!(guard.read(&cred, 1024), Err(ReadError::Denied)));

        // A directory junction whose target holds the credential file.
        let link_dir = tmp.path().join("innocent");
        junction::create(paths.claude_dir(), &link_dir).unwrap();
        let via_link = link_dir.join(".credentials.json");
        assert!(matches!(
            guard.read(&via_link, 1024),
            Err(ReadError::Denied)
        ));
    }

    #[test]
    fn reads_and_truncates() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = SafeFs::new(&Paths::from_home(tmp.path()));
        let f = tmp.path().join("a.txt");
        fs::write(&f, b"0123456789").unwrap();
        let b = guard.read(&f, 4).unwrap();
        assert_eq!(b.data, b"0123");
        assert!(b.truncated);
        let b = guard.read(&f, 10).unwrap();
        assert!(!b.truncated);
        assert!(matches!(guard.read_all(&f, 4), Err(ReadError::TooLarge)));
        assert_eq!(guard.read_all(&f, 100).unwrap(), b"0123456789");
    }
}
