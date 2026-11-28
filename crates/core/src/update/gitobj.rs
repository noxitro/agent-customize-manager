//! git's object ids, computed by acm (P5): the SHA-1 of a blob
//! (`blob <len>\0` and the bytes) and of a tree built again from its
//! entries (mode `40000` for a folder, entries in git's order), to check
//! that what was fetched is what the source's file list says.
//!
//! GitHub's file lists write a folder's mode as `040000`; inside a tree
//! object git writes `40000` ([`Mode::tree_str`]). The order of a tree's
//! entries is the order of their names as bytes, a folder's name read as
//! if it ended with `/` ([`tree_id`]).

use sha1::{Digest, Sha1};

/// A git object id (SHA-1).
pub type Oid = [u8; 20];

/// The id of the empty blob.
pub const EMPTY_BLOB: &str = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
/// The id of the empty tree.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// The mode of a tree entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// `100644`
    File,
    /// `100755`
    Exec,
    /// `40000` (`040000` in GitHub's lists)
    Tree,
    /// `120000`: a symbolic link.
    Link,
    /// `160000`: a submodule (a commit of another repository).
    Gitlink,
}

impl Mode {
    /// The mode as GitHub's file list writes it (`100644`, `040000`, ...).
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "100644" => Some(Mode::File),
            "100755" => Some(Mode::Exec),
            "040000" | "40000" => Some(Mode::Tree),
            "120000" => Some(Mode::Link),
            "160000" => Some(Mode::Gitlink),
            _ => None,
        }
    }

    /// The mode as a tree object holds it (`40000` for a folder).
    pub fn tree_str(self) -> &'static str {
        match self {
            Mode::File => "100644",
            Mode::Exec => "100755",
            Mode::Tree => "40000",
            Mode::Link => "120000",
            Mode::Gitlink => "160000",
        }
    }

    /// The `type` GitHub's list gives an entry of this mode.
    pub fn kind(self) -> &'static str {
        match self {
            Mode::File | Mode::Exec | Mode::Link => "blob",
            Mode::Tree => "tree",
            Mode::Gitlink => "commit",
        }
    }
}

/// The id of an object of `kind` (`blob`, `tree`) with this content.
fn object_id(kind: &str, content: &[u8]) -> Oid {
    let mut h = Sha1::new();
    h.update(kind.as_bytes());
    h.update(b" ");
    h.update(content.len().to_string().as_bytes());
    h.update([0u8]);
    h.update(content);
    let mut out = [0u8; 20];
    out.copy_from_slice(&h.finalize());
    out
}

/// The id of a blob of these bytes (what `git hash-object` prints).
pub fn blob_id(bytes: &[u8]) -> Oid {
    object_id("blob", bytes)
}

/// The id of the same bytes with every `\r\n` read as `\n` (a copy that a
/// checkout wrote with Windows line endings), when they hold any.
pub fn blob_id_lf(bytes: &[u8]) -> Option<Oid> {
    if !bytes.windows(2).any(|w| w == b"\r\n") {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(blob_id(&out))
}

/// One entry of a tree: its mode, its name (one part, no `/`) and the id
/// of what it points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub mode: Mode,
    pub name: String,
    pub id: Oid,
}

/// The id of the tree of these entries, in git's order whatever their
/// order here.
pub fn tree_id(entries: &[TreeEntry]) -> Oid {
    let mut sorted: Vec<&TreeEntry> = entries.iter().collect();
    sorted.sort_by_key(|e| sort_key(e));
    let mut content = Vec::new();
    for e in sorted {
        content.extend_from_slice(e.mode.tree_str().as_bytes());
        content.push(b' ');
        content.extend_from_slice(e.name.as_bytes());
        content.push(0);
        content.extend_from_slice(&e.id);
    }
    object_id("tree", &content)
}

/// git compares the names of a tree's entries as bytes, a folder's name
/// as if it ended with `/`.
fn sort_key(e: &TreeEntry) -> Vec<u8> {
    let mut k = e.name.as_bytes().to_vec();
    if e.mode == Mode::Tree {
        k.push(b'/');
    }
    k
}

/// The 40 lower-case hex digits of an id.
pub fn hex(id: &Oid) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

/// An id from 40 hex digits (either case); `None` for anything else.
pub fn parse_hex(s: &str) -> Option<Oid> {
    let b = s.as_bytes();
    if b.len() != 40 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut out = [0u8; 20];
    for (i, pair) in b.chunks(2).enumerate() {
        out[i] = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(out)
}

/// The first 7 digits of an id written in hex, as versions are shown.
pub fn short(hex: &str) -> String {
    hex.chars().take(7).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(mode: Mode, name: &str, id: Oid) -> TreeEntry {
        TreeEntry {
            mode,
            name: name.into(),
            id,
        }
    }

    #[test]
    fn empty_objects_have_git_s_ids() {
        assert_eq!(hex(&blob_id(b"")), EMPTY_BLOB);
        assert_eq!(hex(&tree_id(&[])), EMPTY_TREE);
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(
            hex(&blob_id(b"hello\n")),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }

    #[test]
    fn line_endings_are_read_both_ways() {
        assert_eq!(blob_id_lf(b"a\nb\n"), None);
        assert_eq!(blob_id_lf(b"hello\r\n"), Some(blob_id(b"hello\n")));
        // A lone `\r` stays.
        assert_eq!(blob_id_lf(b"a\rb\r\n"), Some(blob_id(b"a\rb\n")));
    }

    /// A folder sorts as if its name ended with `/`: `a.txt` (`.` is
    /// before `/`) comes before the folder `a`, `ab` after it.
    #[test]
    fn entries_follow_git_s_order() {
        let f = blob_id(b"x");
        let t = tree_id(&[]);
        let a = [
            entry(Mode::File, "ab", f),
            entry(Mode::Tree, "a", t),
            entry(Mode::File, "a.txt", f),
            entry(Mode::Exec, "Z", f),
        ];
        let mut b = a.clone();
        b.reverse();
        assert_eq!(tree_id(&a), tree_id(&b));
        // The content in that order, built by hand.
        let mut content = Vec::new();
        for (m, n, id) in [
            ("100755", "Z", f),
            ("100644", "a.txt", f),
            ("40000", "a", t),
            ("100644", "ab", f),
        ] {
            content.extend_from_slice(format!("{m} {n}\0").as_bytes());
            content.extend_from_slice(&id);
        }
        assert_eq!(tree_id(&a), object_id("tree", &content));
    }

    #[test]
    fn modes_and_hex() {
        assert_eq!(Mode::parse("040000"), Some(Mode::Tree));
        assert_eq!(Mode::parse("40000"), Some(Mode::Tree));
        assert_eq!(Mode::Tree.tree_str(), "40000");
        assert_eq!(Mode::parse("100664"), None);
        assert_eq!(Mode::Gitlink.kind(), "commit");
        let id = blob_id(b"");
        assert_eq!(parse_hex(&hex(&id)), Some(id));
        assert_eq!(parse_hex(&EMPTY_BLOB.to_uppercase()), Some(id));
        assert_eq!(parse_hex("xyz"), None);
        assert_eq!(parse_hex(&"g".repeat(40)), None);
        assert_eq!(short(EMPTY_BLOB), "e69de29");
    }
}
