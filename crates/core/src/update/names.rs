//! Names that come from a source (an upstream file list) and where a write
//! may go (P5).
//!
//! A relative path from a source is checked part by part before it is
//! joined to a folder ([`check_relative`]): no empty part, no `.` or `..`,
//! no leading `/`, no `\` (another separator on Windows), no NUL or other
//! control character, no character the screen does not show (a bidi mark
//! or override, a zero-width joiner: the person would read another name
//! than the one written), none of `<>:"|?*`, no trailing dot or space, no name
//! Windows reserves (`CON`, `COM1.txt`, ...) and no 8.3 short name (`~`
//! and a digit, which may alias another file).
//!
//! Whether a path lies in a folder is decided part by part on the
//! normalised paths ([`contains`], [`inside`]), never by comparing strings:
//! `…\skills\pdf` does not contain `…\skills\pdf-tools`, and `~/.acm` does
//! not contain `~/.acm-x`.

use std::path::{Path, PathBuf};

use crate::safefs::normalize;
use crate::text::Text;

/// Why a name from a source is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadName {
    /// The path, or one of its parts, is empty.
    Empty,
    /// It starts with `/`.
    Absolute,
    /// A part is `.` or `..`.
    Dots,
    /// A part holds `\`.
    Backslash,
    /// A part holds NUL or another control character.
    Control,
    /// A part holds a character that is not shown (a bidi mark or
    /// override, a zero-width joiner, ...): the screen would show another
    /// name than the one written.
    Invisible,
    /// A part holds one of `<>:"|?*`.
    Forbidden,
    /// A part ends with a dot or a space.
    Trailing,
    /// A part is a name Windows reserves (`CON`, `NUL.txt`, `COM1`, ...).
    Reserved,
    /// A part has the form of an 8.3 short name (`PROGRA~1`).
    ShortName,
    /// The joined path is not inside the folder.
    Outside,
}

impl BadName {
    /// Why, without an end (it goes in parentheses).
    fn why(self) -> Text {
        match self {
            BadName::Empty => crate::text!("空の部分があります", "it has an empty part"),
            BadName::Absolute => crate::text!("/ で始まります", "it starts with /"),
            BadName::Dots => crate::text!(". か .. の部分があります", "it has a . or .. part"),
            BadName::Backslash => crate::text!("\\ を含みます", "it holds a \\"),
            BadName::Control => crate::text!("制御文字を含みます", "it holds a control character"),
            BadName::Invisible => crate::text!(
                "画面に出ない文字(文字の向きの指定など)を含みます",
                "it holds a character that is not shown (such as a text direction mark)"
            ),
            BadName::Forbidden => crate::text!(
                "Windows の名前に使えない文字を含みます",
                "it holds a character that Windows does not allow in names"
            ),
            BadName::Trailing => {
                crate::text!("末尾が点か空白です", "it ends with a dot or a space")
            }
            BadName::Reserved => crate::text!(
                "Windows が予約している名前です",
                "it is a name that Windows reserves"
            ),
            BadName::ShortName => crate::text!(
                "~ と数字のある、Windows の短い名前の形です",
                "it has the form of a Windows short name, with ~ and a digit"
            ),
            BadName::Outside => {
                crate::text!("フォルダーの外を指します", "it points outside the folder")
            }
        }
    }

    /// The reason a name `name` (as the source gave it) is refused, as a
    /// sentence without an end. The name is cut to one short line.
    pub fn text(self, name: &str) -> Text {
        let name = crate::market::text::line(name, 120);
        crate::text!(
            "取得元の「{name}」は、ファイルの名前として使えません({why})",
            "acm does not use “{name}” from the source as a file name ({why})",
            name = name,
            why = self.why(),
        )
    }
}

/// Names Windows reserves, whatever their extension.
const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// `true` for a name Windows reserves: `CON`, `PRN`, `AUX`, `NUL`,
/// `COM0`-`COM9`, `LPT0`-`LPT9` (also with `¹²³`), `CONIN$`, `CONOUT$`,
/// alone or before an extension (`nul.txt`, `COM1 .md`), in any case.
pub fn is_reserved(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
    let up = stem.to_uppercase();
    if RESERVED.contains(&up.as_str()) {
        return true;
    }
    let mut chars = up.chars();
    let head: String = chars.by_ref().take(3).collect();
    let rest: Vec<char> = chars.collect();
    (head == "COM" || head == "LPT")
        && rest.len() == 1
        && (rest[0].is_ascii_digit() || matches!(rest[0], '¹' | '²' | '³'))
}

/// `true` for a part that looks like an 8.3 short name: a `~` followed by
/// a digit (`PROGRA~1`, `AB12~3.TXT`).
pub fn looks_short(part: &str) -> bool {
    let b = part.as_bytes();
    b.windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit())
}

/// Checks one part of a relative path (see the module docs).
pub fn check_part(part: &str) -> Result<(), BadName> {
    if part.is_empty() {
        return Err(BadName::Empty);
    }
    if part == "." || part == ".." {
        return Err(BadName::Dots);
    }
    if part.contains('\\') {
        return Err(BadName::Backslash);
    }
    if part.chars().any(char::is_control) {
        return Err(BadName::Control);
    }
    if part.chars().any(crate::market::text::is_unsafe) {
        return Err(BadName::Invisible);
    }
    if part.contains(['<', '>', ':', '"', '|', '?', '*']) {
        return Err(BadName::Forbidden);
    }
    if part.ends_with('.') || part.ends_with(' ') {
        return Err(BadName::Trailing);
    }
    if is_reserved(part) {
        return Err(BadName::Reserved);
    }
    if looks_short(part) {
        return Err(BadName::ShortName);
    }
    Ok(())
}

/// Checks a `/`-separated relative path from a source, part by part, and
/// returns its parts.
pub fn check_relative(rel: &str) -> Result<Vec<&str>, BadName> {
    if rel.is_empty() {
        return Err(BadName::Empty);
    }
    if rel.starts_with('/') {
        return Err(BadName::Absolute);
    }
    let parts: Vec<&str> = rel.split('/').collect();
    for p in &parts {
        check_part(p)?;
    }
    Ok(parts)
}

/// `root` joined with the checked relative path `rel`, which must end up
/// strictly inside `root` ([`inside`]).
pub fn join_checked(root: &Path, rel: &str) -> Result<PathBuf, BadName> {
    let parts = check_relative(rel)?;
    let mut out = root.to_path_buf();
    out.extend(parts);
    if !inside(root, &out) {
        return Err(BadName::Outside);
    }
    Ok(out)
}

/// The parts of a path for comparisons: normalised ([`normalize`]: lower
/// case, `.` and `..` resolved, no `\\?\`), split at the separators.
pub fn parts(p: &Path) -> Vec<String> {
    normalize(p)
        .split('\\')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// `true` when `p` is `root` or lies below it, part by part.
pub fn contains(root: &Path, p: &Path) -> bool {
    let (r, q) = (parts(root), parts(p));
    !r.is_empty() && q.len() >= r.len() && q[..r.len()] == r[..]
}

/// `true` when `p` lies strictly below `root`, part by part.
pub fn inside(root: &Path, p: &Path) -> bool {
    let (r, q) = (parts(root), parts(p));
    !r.is_empty() && q.len() > r.len() && q[..r.len()] == r[..]
}

/// `true` when `a` and `b` are the same path once normalised.
pub fn same(a: &Path, b: &Path) -> bool {
    parts(a) == parts(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names_pass() {
        for ok in [
            "SKILL.md",
            "scripts/run.py",
            "a/b/c/d.txt",
            ".github/x.yml",
            "name with spaces.md",
            "日本語.md",
            "con-tools/x",
            "COM10",
            "LPT",
            "a~b",
            "x.~tmp",
        ] {
            assert!(check_relative(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn unsafe_names_are_refused() {
        let cases: &[(&str, BadName)] = &[
            ("", BadName::Empty),
            ("a//b", BadName::Empty),
            ("a/", BadName::Empty),
            ("/etc/x", BadName::Absolute),
            ("..", BadName::Dots),
            ("a/../b", BadName::Dots),
            ("./a", BadName::Dots),
            ("..\\x", BadName::Backslash),
            ("a\\b", BadName::Backslash),
            ("a/..\\..\\x", BadName::Backslash),
            ("a\0b", BadName::Control),
            ("a\nb", BadName::Control),
            ("a\u{7f}", BadName::Control),
            // Shown as another name than the one written.
            ("evil\u{202E}dm.exe", BadName::Invisible),
            ("a\u{200B}b", BadName::Invisible),
            ("dir/x\u{2066}y", BadName::Invisible),
            ("\u{FEFF}SKILL.md", BadName::Invisible),
            ("a:b", BadName::Forbidden),
            ("C:x", BadName::Forbidden),
            ("file.txt:stream", BadName::Forbidden),
            ("a<b", BadName::Forbidden),
            ("a|b", BadName::Forbidden),
            ("a?", BadName::Forbidden),
            ("a*", BadName::Forbidden),
            ("a\"b", BadName::Forbidden),
            ("dir./x", BadName::Trailing),
            ("x ", BadName::Trailing),
            ("CON", BadName::Reserved),
            ("con", BadName::Reserved),
            ("nul.txt", BadName::Reserved),
            ("dir/AUX.md", BadName::Reserved),
            ("COM1", BadName::Reserved),
            ("lpt9.log", BadName::Reserved),
            ("COM¹", BadName::Reserved),
            ("CONIN$", BadName::Reserved),
            ("PRN .md", BadName::Reserved),
            ("PROGRA~1", BadName::ShortName),
            ("dir/AB12~3.TXT", BadName::ShortName),
        ];
        for (name, want) in cases {
            assert_eq!(check_relative(name), Err(*want), "{name:?}");
        }
    }

    #[test]
    fn a_joined_name_stays_in_its_folder() {
        let root = Path::new("C:/h/.agents/skills/pdf");
        assert_eq!(
            join_checked(root, "scripts/x.py").unwrap(),
            root.join("scripts").join("x.py")
        );
        assert_eq!(join_checked(root, "..\\x"), Err(BadName::Backslash));
        assert_eq!(join_checked(root, "../pdf-tools/x"), Err(BadName::Dots));
    }

    /// Part by part: a folder does not contain its longer-named sibling.
    #[test]
    fn containment_is_by_parts() {
        let pdf = Path::new("C:/h/.agents/skills/pdf");
        assert!(contains(pdf, pdf));
        assert!(!inside(pdf, pdf));
        assert!(inside(pdf, &pdf.join("SKILL.md")));
        assert!(contains(pdf, Path::new("C:/H/.Agents/Skills/PDF/a/b")));
        assert!(!contains(pdf, Path::new("C:/h/.agents/skills/pdf-tools")));
        assert!(!contains(
            pdf,
            Path::new("C:/h/.agents/skills/pdf-tools/SKILL.md")
        ));
        assert!(!contains(pdf, Path::new("C:/h/.agents/skills")));
        // `..` is resolved before the comparison.
        assert!(!contains(pdf, Path::new("C:/h/.agents/skills/pdf/../x")));
        assert!(contains(pdf, Path::new("C:/h/.agents/skills/x/../pdf/y")));
        // The `\\?\` form is the same path.
        assert!(contains(pdf, Path::new(r"\\?\C:\h\.agents\skills\pdf\y")));
        let acm = Path::new("C:/h/.acm");
        assert!(contains(acm, Path::new("C:/h/.acm/backups/x")));
        assert!(!contains(acm, Path::new("C:/h/.acm-x/backups")));
        assert!(!contains(acm, Path::new("C:/h/.acm-x")));
        assert!(same(acm, Path::new(r"C:\H\.ACM")));
    }

    #[test]
    fn reasons_read_in_both_languages() {
        let t = BadName::Backslash.text("a\\b");
        assert!(t.ja().contains("「a\\b」"), "{}", t.ja());
        assert_eq!(
            t.en(),
            "acm does not use “a\\b” from the source as a file name (it holds a \\)"
        );
        let t = BadName::Reserved.text("x\ny");
        assert!(!t.en().contains('\n'), "{}", t.en());
    }
}
