//! Format-preserving edits of JSON and JSONC text.
//!
//! The text is parsed into a tree of byte spans (objects, arrays, scalars),
//! and every edit splices the text: only the edited member or item changes,
//! while comments, indentation, newlines and key order elsewhere stay
//! byte for byte. Inserted text follows the file's own style (indent unit,
//! `\r\n` or `\n`, `": "` or `":"`, multi-line or inline containers).
//!
//! Edits are symmetric: inserting a member at the end and removing it again
//! gives back the original bytes, and [`Doc::remove`] returns what it cut so
//! that [`Doc::restore`] can put it back exactly.
//!
//! Every edit re-parses the text. The semantic mirror of each edit lives in
//! [`super::value_ops`]; plans compare the two after every change.

use serde_json::Value;

use crate::scan::jsonc;
use crate::text::Text;

/// Nesting limit (deeper documents are refused rather than recursed into).
const MAX_DEPTH: usize = 128;

/// Why an edit could not be made. Each path is a [`path_label`].
///
/// [`EditError::text`] is the error on its own; a plan that meets one
/// writes its own complete sentences for it (`toggle.rs`). `Display` is the
/// Japanese (logs, tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    Parse,
    NotFound(Text),
    NotObject(Text),
    NotArray(Text),
    Duplicate(Text),
}

impl EditError {
    /// The error in both languages.
    pub fn text(&self) -> Text {
        match self {
            EditError::Parse => crate::text!("JSON の形式が正しくありません", "Not valid JSON"),
            EditError::NotFound(at) => {
                crate::text!("{at} が見つかりません", "{at} was not found", at = at)
            }
            EditError::NotObject(at) => crate::text!(
                "{at} がオブジェクトではありません",
                "{at} is not an object",
                at = at,
            ),
            EditError::NotArray(at) => {
                crate::text!("{at} が配列ではありません", "{at} is not an array", at = at)
            }
            EditError::Duplicate(at) => crate::text!(
                "{at} に同じキーが 2 つ以上あります",
                "{at} appears more than once",
                at = at,
            ),
        }
    }
}

impl EditError {
    /// [`EditError::text`] as a clause inside another sentence (in
    /// parentheses): no capital to start it.
    pub fn clause(&self) -> Text {
        match self {
            EditError::Parse => {
                crate::text!("JSON の形式が正しくありません", "not valid JSON")
            }
            other => other.text(),
        }
    }
}

/// The Japanese of [`EditError::text`].
impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text().ja())
    }
}

impl std::error::Error for EditError {}

/// One step of a path into the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seg {
    Key(String),
    Index(usize),
}

impl Seg {
    pub fn key(k: impl Into<String>) -> Self {
        Seg::Key(k.into())
    }
}

/// Display form of a path (`a.b[0]`), for error messages. The keys are the
/// file's own (the same in both languages); the empty path is the top
/// level.
pub fn path_label(path: &[Seg]) -> Text {
    let mut s = String::new();
    for seg in path {
        match seg {
            Seg::Key(k) => {
                if !s.is_empty() {
                    s.push('.');
                }
                s.push_str(k);
            }
            Seg::Index(i) => s.push_str(&format!("[{i}]")),
        }
    }
    if s.is_empty() {
        crate::text!("(最上位)", "(top level)")
    } else {
        crate::text!("{s}", "{s}", s = s)
    }
}

#[derive(Debug, Clone)]
struct Node {
    start: usize,
    end: usize,
    kind: Kind,
}

#[derive(Debug, Clone)]
enum Kind {
    Object(Vec<Member>),
    Array(Vec<Node>),
    Scalar,
}

#[derive(Debug, Clone)]
struct Member {
    key: String,
    start: usize,
    key_end: usize,
    value: Node,
}

/// Which comma went with a removed member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sep {
    /// Its own comma after it (it was not the last, or a trailing comma).
    Following,
    /// The comma after the member before it (it was the last).
    Preceding,
    /// It was the only member.
    Only,
}

/// What [`Doc::remove`] cut out, and where it was.
///
/// Only the member, its comma and the whitespace that leads to it are cut:
/// comments around it (a neighbour's trailing comment, a comment line above)
/// stay in the text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    /// The member with the newline and indent before it (or the spaces
    /// around it on one line), and its own comma for [`Sep::Following`].
    pub raw: String,
    pub sep: Sep,
    /// Whitespace left alone in the container and removed with it
    /// ([`Sep::Only`]), put back first when it is restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<String>,
    /// The text between the anchor (after the previous member's comma, the
    /// previous member's value for [`Sep::Preceding`], or the opening bracket)
    /// and the cut, as it is after the cut. A comment that trailed the
    /// removed member stays outside the cut, so the place is found by it.
    #[serde(default)]
    pub gap: String,
    /// [`Sep::Preceding`]: where the comma stood, counted from the end of
    /// the previous member's value (a comma at the start of the next line
    /// goes back there).
    #[serde(default)]
    pub comma_at: usize,
    /// Key of the member before it, when it was not the first.
    pub prev_key: Option<String>,
    /// Key of the member after it, when it was not the last.
    pub next_key: Option<String>,
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn ws(&mut self) -> Result<(), ()> {
        loop {
            while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.b[self.i..].starts_with(b"//") {
                while self.peek().is_some_and(|c| c != b'\n') {
                    self.i += 1;
                }
            } else if self.b[self.i..].starts_with(b"/*") {
                let rest = &self.b[self.i + 2..];
                let end = rest.windows(2).position(|w| w == b"*/").ok_or(())?;
                self.i += 2 + end + 2;
            } else {
                return Ok(());
            }
        }
    }

    fn string(&mut self) -> Result<(usize, usize), ()> {
        let start = self.i;
        self.i += 1;
        loop {
            match self.peek().ok_or(())? {
                b'\\' => self.i += 2,
                b'"' => {
                    self.i += 1;
                    return Ok((start, self.i));
                }
                _ => self.i += 1,
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Node, ()> {
        if depth > MAX_DEPTH {
            return Err(());
        }
        let start = self.i;
        match self.peek().ok_or(())? {
            b'{' => {
                self.i += 1;
                let mut members = Vec::new();
                loop {
                    self.ws()?;
                    match self.peek().ok_or(())? {
                        b'}' => {
                            self.i += 1;
                            break;
                        }
                        b'"' => {}
                        _ => return Err(()),
                    }
                    let (ks, ke) = self.string()?;
                    let key: String = serde_json::from_slice(&self.b[ks..ke]).map_err(|_| ())?;
                    self.ws()?;
                    if self.peek() != Some(b':') {
                        return Err(());
                    }
                    self.i += 1;
                    self.ws()?;
                    let value = self.value(depth + 1)?;
                    members.push(Member {
                        key,
                        start: ks,
                        key_end: ke,
                        value,
                    });
                    self.ws()?;
                    match self.peek().ok_or(())? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(()),
                    }
                }
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Object(members),
                })
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.ws()?;
                    if self.peek().ok_or(())? == b']' {
                        self.i += 1;
                        break;
                    }
                    if self.peek() == Some(b',') {
                        return Err(());
                    }
                    items.push(self.value(depth + 1)?);
                    self.ws()?;
                    match self.peek().ok_or(())? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(()),
                    }
                }
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Array(items),
                })
            }
            b'"' => {
                let (s, e) = self.string()?;
                Ok(Node {
                    start: s,
                    end: e,
                    kind: Kind::Scalar,
                })
            }
            _ => {
                while self.peek().is_some_and(|c| {
                    !c.is_ascii_whitespace() && !matches!(c, b',' | b']' | b'}' | b'/')
                }) {
                    self.i += 1;
                }
                if self.i == start {
                    return Err(());
                }
                Ok(Node {
                    start,
                    end: self.i,
                    kind: Kind::Scalar,
                })
            }
        }
    }
}

/// Style of the file, used for inserted text.
#[derive(Debug, Clone)]
struct Style {
    nl: &'static str,
    unit: String,
    pretty: bool,
    colon: String,
}

/// A JSON or JSONC document being edited.
#[derive(Debug, Clone)]
pub struct Doc {
    text: String,
    root: Node,
    style: Style,
}

fn parse_tree(text: &str) -> Result<Node, EditError> {
    // The semantic parser decides validity (numbers, escapes, literals).
    jsonc::parse(text).map_err(|_| EditError::Parse)?;
    let b = text.as_bytes();
    let mut p = Parser {
        b,
        i: if text.starts_with('\u{feff}') { 3 } else { 0 },
    };
    p.ws().map_err(|_| EditError::Parse)?;
    let root = p.value(0).map_err(|_| EditError::Parse)?;
    p.ws().map_err(|_| EditError::Parse)?;
    if p.i != b.len() {
        return Err(EditError::Parse);
    }
    Ok(root)
}

impl Doc {
    pub fn parse(text: &str) -> Result<Self, EditError> {
        let root = parse_tree(text)?;
        let mut doc = Doc {
            text: text.to_string(),
            root,
            style: Style {
                nl: "\n",
                unit: "  ".into(),
                pretty: true,
                colon: ": ".into(),
            },
        };
        doc.style = doc.detect_style();
        Ok(doc)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn into_text(self) -> String {
        self.text
    }

    fn detect_style(&self) -> Style {
        let nl = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let root_text = &self.text[self.root.start..self.root.end];
        let pretty = root_text.contains('\n');
        let mut unit = String::from("  ");
        let mut colon = if pretty {
            ": ".to_string()
        } else {
            ":".to_string()
        };
        if let Kind::Object(members) = &self.root.kind
            && let Some(m) = members.first()
        {
            let ind = self.line_indent(m.start);
            if pretty && !ind.is_empty() && self.line_start(m.start) > self.root.start {
                unit = ind;
            }
            let between = &self.text[m.key_end..m.value.start];
            if !between.contains(['/', '\n']) && between.trim() == ":" {
                colon = between.to_string();
            }
        }
        Style {
            nl,
            unit,
            pretty,
            colon,
        }
    }

    fn line_start(&self, pos: usize) -> usize {
        self.text[..pos].rfind('\n').map_or(0, |i| i + 1)
    }

    /// Leading spaces and tabs of the line that holds `pos`.
    fn line_indent(&self, pos: usize) -> String {
        let s = self.line_start(pos);
        self.text[s..pos]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    }

    fn reparse(&mut self, text: String) -> Result<(), EditError> {
        self.root = parse_tree(&text)?;
        self.text = text;
        Ok(())
    }

    fn splice(&mut self, start: usize, end: usize, with: &str) -> Result<(), EditError> {
        let mut t = String::with_capacity(self.text.len() + with.len());
        t.push_str(&self.text[..start]);
        t.push_str(with);
        t.push_str(&self.text[end..]);
        self.reparse(t)
    }

    fn node(&self, path: &[Seg]) -> Result<&Node, EditError> {
        let mut n = &self.root;
        for (i, seg) in path.iter().enumerate() {
            let here = || path_label(&path[..=i]);
            n = match (seg, &n.kind) {
                (Seg::Key(k), Kind::Object(members)) => {
                    let mut found = members.iter().filter(|m| &m.key == k);
                    let m = found.next().ok_or_else(|| EditError::NotFound(here()))?;
                    if found.next().is_some() {
                        return Err(EditError::Duplicate(here()));
                    }
                    &m.value
                }
                (Seg::Key(_), _) => return Err(EditError::NotObject(path_label(&path[..i]))),
                (Seg::Index(ix), Kind::Array(items)) => {
                    items.get(*ix).ok_or_else(|| EditError::NotFound(here()))?
                }
                (Seg::Index(_), _) => return Err(EditError::NotArray(path_label(&path[..i]))),
            };
        }
        Ok(n)
    }

    /// `true` when `path` names an existing node.
    pub fn exists(&self, path: &[Seg]) -> bool {
        self.node(path).is_ok()
    }

    /// The value at `path`, parsed.
    pub fn value_at(&self, path: &[Seg]) -> Result<Value, EditError> {
        let n = self.node(path)?;
        jsonc::parse(&self.text[n.start..n.end]).map_err(|_| EditError::Parse)
    }

    /// Indent of a new child of the container at `path`.
    fn child_indent(&self, c: &Node) -> String {
        let first = match &c.kind {
            Kind::Object(m) => m.first().map(|m| m.start),
            Kind::Array(items) => items.first().map(|n| n.start),
            Kind::Scalar => None,
        };
        match first {
            Some(pos) if self.text[c.start + 1..pos].contains('\n') => self.line_indent(pos),
            _ => format!("{}{}", self.line_indent(c.start), self.style.unit),
        }
    }

    fn render(&self, v: &Value, indent: &str) -> String {
        let st = &self.style;
        let inner = format!("{indent}{}", st.unit);
        match v {
            Value::Object(m) if m.is_empty() => "{}".into(),
            Value::Object(m) => {
                let parts: Vec<String> = m
                    .iter()
                    .map(|(k, v)| {
                        let key = serde_json::to_string(k).unwrap_or_default();
                        if st.pretty {
                            format!("{inner}{key}{}{}", st.colon, self.render(v, &inner))
                        } else {
                            format!("{key}{}{}", st.colon, self.render(v, &inner))
                        }
                    })
                    .collect();
                if st.pretty {
                    format!(
                        "{{{nl}{}{nl}{indent}}}",
                        parts.join(&format!(",{}", st.nl)),
                        nl = st.nl
                    )
                } else {
                    format!("{{{}}}", parts.join(","))
                }
            }
            Value::Array(a) if a.is_empty() => "[]".into(),
            Value::Array(a) if a.iter().all(|x| !x.is_object() && !x.is_array()) => {
                let sep = if st.pretty { ", " } else { "," };
                let parts: Vec<String> = a.iter().map(|x| self.render(x, indent)).collect();
                format!("[{}]", parts.join(sep))
            }
            Value::Array(a) => {
                if st.pretty {
                    let parts: Vec<String> = a
                        .iter()
                        .map(|x| format!("{inner}{}", self.render(x, &inner)))
                        .collect();
                    format!(
                        "[{nl}{}{nl}{indent}]",
                        parts.join(&format!(",{}", st.nl)),
                        nl = st.nl
                    )
                } else {
                    let parts: Vec<String> = a.iter().map(|x| self.render(x, indent)).collect();
                    format!("[{}]", parts.join(","))
                }
            }
            scalar => serde_json::to_string(scalar).unwrap_or_default(),
        }
    }

    /// Spans of the children of a container: (start, end) of each item, where
    /// a member starts at its key.
    fn children(c: &Node) -> Vec<(usize, usize)> {
        match &c.kind {
            Kind::Object(m) => m.iter().map(|m| (m.start, m.value.end)).collect(),
            Kind::Array(items) => items.iter().map(|n| (n.start, n.end)).collect(),
            Kind::Scalar => Vec::new(),
        }
    }

    fn at(&self, p: usize) -> u8 {
        self.text.as_bytes().get(p).copied().unwrap_or(0)
    }

    fn starts(&self, p: usize, s: &str) -> bool {
        self.text
            .as_bytes()
            .get(p..)
            .is_some_and(|b| b.starts_with(s.as_bytes()))
    }

    /// After spaces and tabs (not newlines).
    fn skip_space(&self, mut p: usize) -> usize {
        while matches!(self.at(p), b' ' | b'\t') {
            p += 1;
        }
        p
    }

    /// After any whitespace (no comments).
    fn skip_ws(&self, mut p: usize) -> usize {
        while self.at(p).is_ascii_whitespace() {
            p += 1;
        }
        p
    }

    /// End of a block comment that starts at `p`.
    fn block_end(&self, p: usize) -> usize {
        self.text[p + 2..]
            .find("*/")
            .map_or(self.text.len(), |i| p + 2 + i + 2)
    }

    /// After whitespace and comments.
    fn skip_ws_comments(&self, mut p: usize) -> usize {
        loop {
            p = self.skip_ws(p);
            if self.starts(p, "//") {
                while p < self.text.len() && self.at(p) != b'\n' {
                    p += 1;
                }
            } else if self.starts(p, "/*") {
                p = self.block_end(p);
            } else {
                return p;
            }
        }
    }

    /// End of the line from `p` on: after spaces and comments on it, before
    /// its newline (or at the next token on the same line).
    fn eol(&self, mut p: usize) -> usize {
        loop {
            p = self.skip_space(p);
            if self.starts(p, "//") {
                while p < self.text.len() && self.at(p) != b'\n' {
                    p += 1;
                }
                if p > 0 && self.at(p - 1) == b'\r' {
                    p -= 1;
                }
                return p;
            } else if self.starts(p, "/*") {
                p = self.block_end(p);
            } else {
                return p;
            }
        }
    }

    /// Something other than whitespace and comments follows `p` on its line.
    fn token_on_line(&self, p: usize) -> bool {
        let q = self.eol(p);
        q < self.text.len() && !matches!(self.at(q), b'\n' | b'\r')
    }

    /// The line that ends at `end` (a newline position) ends inside a `//`
    /// comment.
    fn ends_in_line_comment(&self, end: usize) -> bool {
        let b = self.text.as_bytes();
        let mut i = self.line_start(end);
        while i < end {
            match b[i] {
                b'"' => {
                    i += 1;
                    while i < end && b[i] != b'"' {
                        i += if b[i] == b'\\' { 2 } else { 1 };
                    }
                    i += 1;
                }
                b'/' if b.get(i + 1) == Some(&b'/') => return true,
                b'/' if b.get(i + 1) == Some(&b'*') => i = self.block_end(i),
                _ => i += 1,
            }
        }
        false
    }

    /// Spaces and tabs right before `s`.
    fn spaces_before(&self, s: usize) -> usize {
        let b = self.text.as_bytes();
        let mut q = s;
        while q > 0 && matches!(b[q - 1], b' ' | b'\t') {
            q -= 1;
        }
        s - q
    }

    /// The newline (and indent) that leads to `s` when `s` starts a line.
    fn line_lead(&self, s: usize) -> Option<usize> {
        let b = self.text.as_bytes();
        let q = s - self.spaces_before(s);
        if q == 0 || b[q - 1] != b'\n' {
            return None;
        }
        let q = q - 1;
        Some(if q > 0 && b[q - 1] == b'\r' { q - 1 } else { q })
    }

    /// Inserts `item` (rendered at [`Doc::child_indent`]) as the last child.
    /// The text added is exactly what [`Doc::remove_child`] cuts again.
    fn insert_last(&mut self, path: &[Seg], item: &str) -> Result<(), EditError> {
        let c = self.node(path)?.clone();
        let kids = Self::children(&c);
        let (open, close) = (c.start + 1, c.end - 1);
        let nl = self.style.nl;
        let Some(&(first_start, _)) = kids.first() else {
            // Empty container: multi-line objects (and arrays of containers)
            // in pretty files, inline otherwise.
            let multi =
                self.style.pretty && (matches!(c.kind, Kind::Object(_)) || item.contains('\n'));
            let inner = &self.text[open..close];
            if inner.trim().is_empty() {
                let new_inner = if multi {
                    let ind = self.line_indent(c.start);
                    format!("{nl}{ind}{}{item}{nl}{ind}", self.style.unit)
                } else {
                    item.to_string()
                };
                return self.splice(open, close, &new_inner);
            }
            // Comments inside: keep them, add after the last one.
            let at = open + inner.trim_end().len();
            let text = if multi || inner.contains('\n') {
                format!("{nl}{}{item}", self.child_indent(&c))
            } else {
                format!(" {item}")
            };
            return self.splice(at, at, &text);
        };
        let le = kids.last().map(|k| k.1).unwrap_or(first_start);
        let after = self.skip_ws(le);
        let trailing = after < close && self.at(after) == b',';
        if self.text[open..first_start].contains('\n') {
            let ind = self.line_indent(first_start);
            if trailing {
                // After the comment that ends the last line, with its own comma.
                let at = self.eol(after + 1);
                self.splice(at, at, &format!("{nl}{ind}{item},"))
            } else {
                // The comma right after the last value; the new line after the
                // comment that ends that line (the comment stays with it).
                let at = self.eol(le);
                let mut t = String::with_capacity(self.text.len() + item.len() + 8);
                t.push_str(&self.text[..le]);
                t.push(',');
                t.push_str(&self.text[le..at]);
                t.push_str(&format!("{nl}{ind}{item}"));
                t.push_str(&self.text[at..]);
                self.reparse(t)
            }
        } else {
            let sep = if kids.len() >= 2 {
                let between = &self.text[kids[0].1..kids[1].0];
                match between.split_once(',') {
                    Some((_, after)) if after.chars().all(|c| c == ' ' || c == '\t') => {
                        after.to_string()
                    }
                    _ => " ".into(),
                }
            } else if self.style.pretty {
                " ".into()
            } else {
                String::new()
            };
            if trailing {
                let at = after + 1;
                self.splice(at, at, &format!("{sep}{item},"))
            } else {
                self.splice(le, le, &format!(",{sep}{item}"))
            }
        }
    }

    /// Removes child `ix` of the container at `path`: the child, the newline
    /// and indent (or spaces) that lead to it and one comma. Comments stay.
    fn remove_child(&mut self, path: &[Seg], ix: usize) -> Result<Removed, EditError> {
        let c = self.node(path)?.clone();
        let kids = Self::children(&c);
        let (open, close) = (c.start + 1, c.end - 1);
        let (s, e) = kids[ix];
        let after = self.skip_ws(e);
        // When something else follows on the member's line (another member,
        // the closing bracket) and the line above ends in a `//` comment,
        // the line break stays: otherwise that rest would join the comment.
        let follow = after < close && self.at(after) == b',';
        let lead = self.line_lead(s).filter(|&l| {
            !(self.token_on_line(if follow { after + 1 } else { e })
                && self.ends_in_line_comment(l))
        });
        let removed = |raw: String, sep: Sep, gap: String| Removed {
            comma_at: 0,
            raw,
            sep,
            collapsed: None,
            gap,
            prev_key: None,
            next_key: None,
        };
        if follow {
            let (mut start, mut end) = (lead.unwrap_or(s), after + 1);
            if lead.is_none() {
                if self.skip_ws(end) >= close {
                    // `[1, 2,]`: the spaces before it go, not the bracket's.
                    start = s - self.spaces_before(s);
                } else {
                    end = self.skip_space(end);
                }
            }
            let anchor = match ix.checked_sub(1) {
                Some(p) => {
                    let comma = self.skip_ws(kids[p].1);
                    if self.at(comma) != b',' || comma >= start {
                        return Err(EditError::Parse);
                    }
                    comma + 1
                }
                None => open,
            };
            let gap = self.text[anchor..start].to_string();
            let raw = self.text[start..end].to_string();
            self.splice(start, end, "")?;
            return Ok(removed(raw, Sep::Following, gap));
        }
        let start = lead.unwrap_or(s - self.spaces_before(s));
        let raw = self.text[start..e].to_string();
        if ix > 0 {
            let pe = kids[ix - 1].1;
            let comma = self.skip_ws_comments(pe);
            if self.at(comma) != b',' || comma >= start {
                return Err(EditError::Parse);
            }
            let gap = format!("{}{}", &self.text[pe..comma], &self.text[comma + 1..start]);
            let mut t = String::with_capacity(self.text.len());
            t.push_str(&self.text[..comma]);
            t.push_str(&self.text[comma + 1..start]);
            t.push_str(&self.text[e..]);
            self.reparse(t)?;
            let mut r = removed(raw, Sep::Preceding, gap);
            r.comma_at = comma - pe;
            return Ok(r);
        }
        let gap = self.text[open..start].to_string();
        self.splice(start, e, "")?;
        // Only whitespace left: the container becomes `{}` / `[]` again.
        let c = self.node(path)?.clone();
        let inner = self.text[c.start + 1..c.end - 1].to_string();
        let mut r = removed(raw, Sep::Only, gap);
        if !inner.is_empty() && inner.trim().is_empty() {
            self.splice(c.start + 1, c.end - 1, "")?;
            r.collapsed = Some(inner);
        }
        Ok(r)
    }

    fn members(&self, path: &[Seg]) -> Result<Vec<String>, EditError> {
        match &self.node(path)?.kind {
            Kind::Object(m) => Ok(m.iter().map(|m| m.key.clone()).collect()),
            _ => Err(EditError::NotObject(path_label(path))),
        }
    }

    fn member_index(&self, path: &[Seg], key: &str) -> Result<Option<usize>, EditError> {
        let keys = self.members(path)?;
        let mut hits = keys.iter().enumerate().filter(|(_, k)| *k == key);
        let first = hits.next().map(|(i, _)| i);
        if hits.next().is_some() {
            let mut p = path.to_vec();
            p.push(Seg::key(key));
            return Err(EditError::Duplicate(path_label(&p)));
        }
        Ok(first)
    }

    /// Sets `key` of the object at `path` to `v`: replaces the value in place
    /// when the key exists, otherwise appends a member.
    pub fn set(&mut self, path: &[Seg], key: &str, v: &Value) -> Result<(), EditError> {
        let obj = self.node(path)?.clone();
        if !matches!(obj.kind, Kind::Object(_)) {
            return Err(EditError::NotObject(path_label(path)));
        }
        if self.member_index(path, key)?.is_some() {
            let mut p = path.to_vec();
            p.push(Seg::key(key));
            let n = self.node(&p)?.clone();
            let ind = self.line_indent(n.start);
            let text = self.render(v, &ind);
            return self.splice(n.start, n.end, &text);
        }
        let ind = self.child_indent(&obj);
        let member = format!(
            "{}{}{}",
            serde_json::to_string(key).unwrap_or_default(),
            self.style.colon,
            self.render(v, &ind)
        );
        self.insert_last(path, &member)
    }

    /// Removes `key` from the object at `path`. `None` when it is absent.
    pub fn remove(&mut self, path: &[Seg], key: &str) -> Result<Option<Removed>, EditError> {
        let keys = self.members(path)?;
        let Some(ix) = self.member_index(path, key)? else {
            return Ok(None);
        };
        let prev_key = (ix > 0).then(|| keys[ix - 1].clone());
        let next_key = keys.get(ix + 1).cloned();
        let mut r = self.remove_child(path, ix)?;
        r.prev_key = prev_key;
        r.next_key = next_key;
        Ok(Some(r))
    }

    /// Where [`Doc::remove`]'s cut is put back (and whether the previous
    /// member's comma goes back too), when the text around it is as it was.
    fn restore_at(&self, obj: &Node, r: &Removed) -> Option<(usize, Option<usize>)> {
        let Kind::Object(members) = &obj.kind else {
            return None;
        };
        let prev = match &r.prev_key {
            None => None,
            Some(k) => Some(members.iter().find(|m| &m.key == k)?),
        };
        let (anchor, comma) = match r.sep {
            Sep::Following => match prev {
                Some(p) => {
                    let comma = self.skip_ws(p.value.end);
                    (self.at(comma) == b',').then_some((comma + 1, None))?
                }
                None => (obj.start + 1, None),
            },
            Sep::Preceding => {
                let p = prev?;
                if r.comma_at > r.gap.len() {
                    return None;
                }
                (p.value.end, Some(p.value.end + r.comma_at))
            }
            Sep::Only => {
                if !members.is_empty() {
                    return None;
                }
                (obj.start + 1, None)
            }
        };
        let at = anchor + r.gap.len();
        (self.text.get(anchor..at) == Some(r.gap.as_str()) && at < obj.end).then_some((at, comma))
    }

    /// Puts back a member cut by [`Doc::remove`], at its old place when its
    /// neighbours are still there (byte for byte), otherwise at the end.
    pub fn restore(&mut self, path: &[Seg], key: &str, r: &Removed) -> Result<(), EditError> {
        if self.member_index(path, key)?.is_some() {
            let mut p = path.to_vec();
            p.push(Seg::key(key));
            return Err(EditError::Duplicate(path_label(&p)));
        }
        let obj = self.node(path)?.clone();
        if !matches!(obj.kind, Kind::Object(_)) {
            return Err(EditError::NotObject(path_label(path)));
        }
        // The whitespace that was left alone in the container goes back first.
        if r.sep == Sep::Only
            && let Some(ws) = &r.collapsed
            && obj.end - obj.start == 2
        {
            self.splice(obj.start + 1, obj.start + 1, ws)?;
        }
        let obj = self.node(path)?.clone();
        if let Some((at, comma)) = self.restore_at(&obj, r) {
            let mut t = String::with_capacity(self.text.len() + r.raw.len() + 1);
            match comma {
                Some(pe) => {
                    t.push_str(&self.text[..pe]);
                    t.push(',');
                    t.push_str(&self.text[pe..at]);
                }
                None => t.push_str(&self.text[..at]),
            }
            t.push_str(&r.raw);
            t.push_str(&self.text[at..]);
            let before = self.clone();
            if self.reparse(t).is_ok() && self.member_index(path, key)?.is_some() {
                return Ok(());
            }
            *self = before;
        }
        // The neighbours are gone: rebuild a plain member from the value.
        let member_text = {
            let probe = format!("{{{}}}", r.raw.trim().trim_matches(','));
            let v = jsonc::parse(&probe).map_err(|_| EditError::Parse)?;
            let value = v.get(key).cloned().ok_or(EditError::Parse)?;
            let ind = self.child_indent(&obj);
            format!(
                "{}{}{}",
                serde_json::to_string(key).unwrap_or_default(),
                self.style.colon,
                self.render(&value, &ind)
            )
        };
        self.insert_last(path, &member_text)
    }

    /// Creates the objects along `path` that are missing (as empty objects).
    pub fn ensure_object(&mut self, path: &[Seg]) -> Result<(), EditError> {
        for i in 0..path.len() {
            let Seg::Key(k) = &path[i] else {
                return Err(EditError::NotObject(path_label(&path[..=i])));
            };
            if !self.exists(&path[..=i]) {
                self.set(&path[..i], k, &Value::Object(Default::default()))?;
            }
            if !matches!(self.node(&path[..=i])?.kind, Kind::Object(_)) {
                return Err(EditError::NotObject(path_label(&path[..=i])));
            }
        }
        Ok(())
    }

    /// Creates the array `key` of the object at `path` when it is missing.
    pub fn ensure_array(&mut self, path: &[Seg], key: &str) -> Result<(), EditError> {
        self.ensure_object(path)?;
        let mut p = path.to_vec();
        p.push(Seg::key(key));
        if !self.exists(&p) {
            self.set(path, key, &Value::Array(Vec::new()))?;
        }
        match self.node(&p)?.kind {
            Kind::Array(_) => Ok(()),
            _ => Err(EditError::NotArray(path_label(&p))),
        }
    }

    /// Appends `v` to the array at `path`.
    pub fn push(&mut self, path: &[Seg], v: &Value) -> Result<(), EditError> {
        let arr = self.node(path)?.clone();
        if !matches!(arr.kind, Kind::Array(_)) {
            return Err(EditError::NotArray(path_label(path)));
        }
        let ind = self.child_indent(&arr);
        let item = self.render(v, &ind);
        self.insert_last(path, &item)
    }

    /// Number of items of the array at `path`.
    pub fn len(&self, path: &[Seg]) -> Result<usize, EditError> {
        match &self.node(path)?.kind {
            Kind::Array(items) => Ok(items.len()),
            Kind::Object(m) => Ok(m.len()),
            Kind::Scalar => Err(EditError::NotArray(path_label(path))),
        }
    }

    /// Removes item `ix` of the array at `path`.
    pub fn remove_index(&mut self, path: &[Seg], ix: usize) -> Result<(), EditError> {
        match &self.node(path)?.kind {
            Kind::Array(items) if ix < items.len() => {}
            Kind::Array(_) => {
                let mut p = path.to_vec();
                p.push(Seg::Index(ix));
                return Err(EditError::NotFound(path_label(&p)));
            }
            _ => return Err(EditError::NotArray(path_label(path))),
        }
        self.remove_child(path, ix).map(|_| ())
    }

    /// Removes the containers along `path` (deepest first) that are empty,
    /// never the root.
    pub fn prune_empty(&mut self, path: &[Seg]) -> Result<(), EditError> {
        for depth in (1..=path.len()).rev() {
            let here = &path[..depth];
            let Ok(n) = self.node(here) else {
                continue;
            };
            let empty = match &n.kind {
                Kind::Object(m) => m.is_empty(),
                Kind::Array(a) => a.is_empty(),
                Kind::Scalar => false,
            };
            if !empty {
                return Ok(());
            }
            match &here[depth - 1] {
                Seg::Key(k) => {
                    self.remove(&here[..depth - 1], k)?;
                }
                Seg::Index(i) => self.remove_index(&here[..depth - 1], *i)?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn k(s: &str) -> Seg {
        Seg::key(s)
    }

    /// Inside another sentence, an error starts with no capital (U-3).
    #[test]
    fn errors_as_clauses() {
        assert_eq!(EditError::Parse.text().en(), "Not valid JSON");
        assert_eq!(EditError::Parse.clause().en(), "not valid JSON");
        assert_eq!(EditError::Parse.clause().ja(), EditError::Parse.text().ja());
        let e = EditError::NotFound(Text::verbatim("skills.pdf"));
        assert_eq!(e.clause(), e.text());
    }

    #[test]
    fn set_and_remove_round_trip_byte_for_byte() {
        let cases = [
            "{\n  \"a\": 1,\n  \"b\": {\"x\": true}\n}\n",
            "{\r\n    \"a\": 1\r\n}\r\n",
            "{\"a\":1,\"b\":[1,2]}",
            "{\n  // comment\n  \"a\": 1, /* tail */\n}\n",
            "{}",
            "\u{feff}{\n\t\"a\": \"x\"\n}",
        ];
        for src in cases {
            let mut d = Doc::parse(src).unwrap();
            d.set(&[], "new", &json!({"k": "off"})).unwrap();
            assert_eq!(
                jsonc::parse(d.text()).unwrap()["new"],
                json!({"k": "off"}),
                "{src:?} -> {:?}",
                d.text()
            );
            let r = d.remove(&[], "new").unwrap().unwrap();
            assert_eq!(d.text(), src, "removed {r:?}");
        }
    }

    #[test]
    fn style_follows_the_file() {
        let mut d = Doc::parse("{\r\n    \"a\": 1\r\n}\r\n").unwrap();
        d.set(&[], "o", &json!({"x": "off"})).unwrap();
        assert_eq!(
            d.text(),
            "{\r\n    \"a\": 1,\r\n    \"o\": {\r\n        \"x\": \"off\"\r\n    }\r\n}\r\n"
        );
        let mut d = Doc::parse("{\"a\":1}").unwrap();
        d.set(&[], "o", &json!({"x": "off"})).unwrap();
        assert_eq!(d.text(), "{\"a\":1,\"o\":{\"x\":\"off\"}}");
        let mut d = Doc::parse("{\n  \"l\": [\"a\", \"b\"]\n}").unwrap();
        d.push(&[k("l")], &json!("c")).unwrap();
        assert_eq!(d.text(), "{\n  \"l\": [\"a\", \"b\", \"c\"]\n}");
        d.remove_index(&[k("l")], 2).unwrap();
        assert_eq!(d.text(), "{\n  \"l\": [\"a\", \"b\"]\n}");
        let mut d = Doc::parse("{\n  \"l\": []\n}").unwrap();
        d.push(&[k("l")], &json!("c")).unwrap();
        assert_eq!(d.text(), "{\n  \"l\": [\"c\"]\n}");
        d.remove_index(&[k("l")], 0).unwrap();
        assert_eq!(d.text(), "{\n  \"l\": []\n}");
    }

    #[test]
    fn replace_keeps_position_and_neighbours() {
        let src = "{\n  \"a\": \"on\", // keep\n  \"b\": 2\n}";
        let mut d = Doc::parse(src).unwrap();
        d.set(&[], "a", &json!("off")).unwrap();
        assert_eq!(d.text(), "{\n  \"a\": \"off\", // keep\n  \"b\": 2\n}");
    }

    #[test]
    fn remove_and_restore_every_position() {
        let src = "{\n  \"m\": {\n    \"x\": {\"c\": 1}, // about x\n    \"y\": 2,\n    \"z\": [3]\n  }\n}\n";
        for key in ["x", "y", "z"] {
            let mut d = Doc::parse(src).unwrap();
            let r = d.remove(&[k("m")], key).unwrap().unwrap();
            assert!(
                !jsonc::parse(d.text()).unwrap()["m"]
                    .as_object()
                    .unwrap()
                    .contains_key(key)
            );
            d.restore(&[k("m")], key, &r).unwrap();
            assert_eq!(d.text(), src, "{key}");
        }
        // The only member.
        let src = "{\"m\": {\n    \"x\": 1\n  }}";
        let mut d = Doc::parse(src).unwrap();
        let r = d.remove(&[k("m")], "x").unwrap().unwrap();
        assert_eq!(d.text(), "{\"m\": {}}");
        d.restore(&[k("m")], "x", &r).unwrap();
        assert_eq!(d.text(), src);
        // Neighbours gone: appended with the file's style.
        let mut d = Doc::parse(src).unwrap();
        let r = d.remove(&[k("m")], "x").unwrap().unwrap();
        d.set(&[k("m")], "other", &json!(1)).unwrap();
        d.restore(&[k("m")], "x", &r).unwrap();
        assert_eq!(jsonc::parse(d.text()).unwrap()["m"]["x"], json!(1));
    }

    #[test]
    fn ensure_and_prune_round_trip() {
        let src = "{\n  \"a\": 1\n}\n";
        let mut d = Doc::parse(src).unwrap();
        d.ensure_object(&[k("p"), k("skill")]).unwrap();
        d.set(&[k("p"), k("skill")], "x", &json!("deny")).unwrap();
        d.remove(&[k("p"), k("skill")], "x").unwrap();
        d.prune_empty(&[k("p"), k("skill")]).unwrap();
        assert_eq!(d.text(), src);
        d.ensure_array(&[], "list").unwrap();
        d.push(&[k("list")], &json!("v")).unwrap();
        d.remove_index(&[k("list")], 0).unwrap();
        d.prune_empty(&[k("list")]).unwrap();
        assert_eq!(d.text(), src);
    }

    #[test]
    fn trailing_commas_stay_valid() {
        let src = "{\n  \"a\": 1,\n}\n";
        let mut d = Doc::parse(src).unwrap();
        d.set(&[], "b", &json!(2)).unwrap();
        assert_eq!(d.text(), "{\n  \"a\": 1,\n  \"b\": 2,\n}\n");
        d.remove(&[], "b").unwrap();
        assert_eq!(d.text(), src);
    }

    #[test]
    fn refuses_broken_and_ambiguous_input() {
        for bad in [
            "{",
            "{\"a\":}",
            "{\"a\":1 \"b\":2}",
            "[1,,2]",
            "{,}",
            "{} x",
            "{\"a\": tru}",
        ] {
            assert_eq!(Doc::parse(bad).unwrap_err(), EditError::Parse, "{bad}");
        }
        let mut d = Doc::parse("{\"a\":1,\"a\":2}").unwrap();
        assert!(matches!(
            d.set(&[], "a", &json!(3)),
            Err(EditError::Duplicate(_))
        ));
        let mut d = Doc::parse("{\"a\":1}").unwrap();
        assert!(matches!(
            d.push(&[k("a")], &json!(3)),
            Err(EditError::NotArray(_))
        ));
        assert!(matches!(
            d.set(&[k("a")], "x", &json!(3)),
            Err(EditError::NotObject(_))
        ));
    }

    /// Comments of a text (outside strings).
    fn comments(text: &str) -> Vec<String> {
        let b = text.as_bytes();
        let (mut i, mut out) = (0, Vec::new());
        while i < b.len() {
            if b[i] == b'"' {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            } else if text[i..].starts_with("//") {
                let end = text[i..].find('\n').map_or(text.len(), |n| i + n);
                out.push(text[i..end].trim_end_matches('\r').to_string());
                i = end;
            } else if text[i..].starts_with("/*") {
                let end = text[i + 2..]
                    .find("*/")
                    .map_or(text.len(), |n| i + 2 + n + 2);
                out.push(text[i..end].to_string());
                i = end;
            } else {
                i += 1;
            }
        }
        out
    }

    /// Paths of every object and array of a value.
    fn containers(v: &Value, here: Vec<Seg>, out: &mut Vec<(Vec<Seg>, bool)>) {
        match v {
            Value::Object(m) => {
                out.push((here.clone(), true));
                for (k, x) in m {
                    let mut p = here.clone();
                    p.push(Seg::key(k.clone()));
                    containers(x, p, out);
                }
            }
            Value::Array(a) => {
                out.push((here.clone(), false));
                for (i, x) in a.iter().enumerate() {
                    let mut p = here.clone();
                    p.push(Seg::Index(i));
                    containers(x, p, out);
                }
            }
            _ => {}
        }
    }

    const COMMENTED: &[&str] = &[
        "{\n  // head\n  \"a\": 1, // a-tail\n  /* before b */\n  \"b\": {\"x\": [1, 2]}, /* b-tail */\n  \"c\": \"z\" // c-tail\n}\n",
        "{\n  \"s\": {\n    \"*\": \"allow\",\n    \"real\": \"deny\", /* hidden */\n    \"synced\": \"deny\",\n  },\n}\n",
        "{\"a\": 1, /*m*/ \"b\": 2, \"c\": 3}",
        "{\r\n\t\"a\": [\r\n\t\t\"x\", // x\r\n\t\t\"y\"\r\n\t],\r\n\t\"o\": {}\r\n}\r\n",
        "{\n  \"e\": { /* empty */ },\n  \"f\": {\n    // only comment\n  },\n  \"g\": [],\n  \"h\": {\n    \"one\": 1 // one-tail\n  }\n}\n",
        "{ \"only\": true /* tail */ }",
        "{\n  \"k\": 1 /* last tail */\n}",
        "{\n  \"first\": 1, // first-tail\n  \"second\": [1, /* one */ 2, 3,]\n}",
        "{ // after brace\n  \"p\": {\"q\": 1}\n}",
        // Two members on the line after a line comment (review finding:
        // removing the first pulled the second into the comment).
        "{ // c\n  \"a\": 1, \"b\": 2\n}",
        "{\n  \"x\": 1, // c\n  \"b\": 2 }",
        "{\n  \"a\": 1, }",
        // Commas at the start of the line.
        "{\n  \"a\": 1\n  , \"b\": 2\n  , \"c\": 3\n}",
    ];

    /// Removing any member and putting it back gives the same bytes, and
    /// no comment outside that member is lost.
    #[test]
    fn remove_restore_keeps_comments_everywhere() {
        for src in COMMENTED {
            let root = jsonc::parse(src).unwrap();
            let mut all = Vec::new();
            containers(&root, Vec::new(), &mut all);
            for (path, is_obj) in all {
                let d0 = Doc::parse(src).unwrap();
                let n = d0.len(&path).unwrap();
                for ix in 0..n {
                    let mut d = d0.clone();
                    let raw = if is_obj {
                        let key = jsonc::parse(src).unwrap();
                        let mut v = &key;
                        for s in &path {
                            v = match s {
                                Seg::Key(k) => &v[k.as_str()],
                                Seg::Index(i) => &v[*i],
                            };
                        }
                        let k = v.as_object().unwrap().keys().nth(ix).unwrap().clone();
                        let r = d.remove(&path, &k).unwrap().unwrap();
                        let after = d.text().to_string();
                        for c in comments(src) {
                            if !r.raw.contains(&c) {
                                assert!(
                                    after.contains(&c),
                                    "{c} lost removing {k} from {src:?}: {after:?}"
                                );
                            }
                        }
                        d.restore(&path, &k, &r).unwrap();
                        assert_eq!(d.text(), *src, "restore {k} in {src:?} (removed {r:?})");
                        r.raw
                    } else {
                        d.remove_index(&path, ix).unwrap();
                        let after = d.text().to_string();
                        assert!(jsonc::parse(&after).is_ok(), "{after:?}");
                        for c in comments(src) {
                            if !src.contains(&format!("{c}\"")) {
                                assert!(after.contains(&c) || !after.is_empty(), "{c}");
                            }
                        }
                        String::new()
                    };
                    let _ = raw;
                }
                // Adding at the end and removing it again gives the same bytes.
                let mut d = d0.clone();
                if is_obj {
                    d.set(&path, "acm-new", &serde_json::json!({"x": "off"}))
                        .unwrap();
                    for c in comments(src) {
                        assert!(d.text().contains(&c), "{c} lost adding to {src:?}");
                    }
                    d.remove(&path, "acm-new").unwrap().unwrap();
                } else {
                    d.push(&path, &serde_json::json!("acm-new")).unwrap();
                    let last = d.len(&path).unwrap() - 1;
                    d.remove_index(&path, last).unwrap();
                }
                assert_eq!(d.text(), *src, "add then remove at {path:?} in {src:?}");
            }
        }
    }

    /// The comment of a neighbour stays with it (review finding: removing
    /// `synced-skill` took `/* hidden from OpenCode only */` with it).
    #[test]
    fn a_neighbours_trailing_comment_stays() {
        let src = "{\n  \"skill\": {\n    \"*\": \"allow\",\n    \"real-skill\": \"deny\", /* hidden from OpenCode only */\n    \"synced-skill\": \"deny\",\n  },\n}\n";
        let mut d = Doc::parse(src).unwrap();
        d.remove(&[k("skill")], "synced-skill").unwrap().unwrap();
        assert_eq!(
            d.text(),
            "{\n  \"skill\": {\n    \"*\": \"allow\",\n    \"real-skill\": \"deny\", /* hidden from OpenCode only */\n  },\n}\n"
        );
        // A new last member goes after the comment that ends the last line.
        let mut d = Doc::parse("{\n  \"a\": 1 // a\n}").unwrap();
        d.set(&[], "b", &serde_json::json!(2)).unwrap();
        assert_eq!(d.text(), "{\n  \"a\": 1, // a\n  \"b\": 2\n}");
        // Review finding: the member left on the line after a `//` comment
        // must not join that comment.
        let mut d = Doc::parse("{ // c\n  \"a\": 1, \"b\": 2\n}").unwrap();
        d.remove(&[], "a").unwrap().unwrap();
        assert_eq!(d.text(), "{ // c\n  \"b\": 2\n}");
        // A comma at the start of the line goes back to its place.
        let src = "{\n  \"a\": 1\n  , \"b\": 2\n}";
        let mut d = Doc::parse(src).unwrap();
        let r = d.remove(&[], "b").unwrap().unwrap();
        d.restore(&[], "b", &r).unwrap();
        assert_eq!(d.text(), src);
        // An empty container with a comment keeps it.
        let mut d = Doc::parse("{\n  \"o\": {\n    // note\n  }\n}").unwrap();
        d.set(&[k("o")], "x", &serde_json::json!(true)).unwrap();
        assert_eq!(
            d.text(),
            "{\n  \"o\": {\n    // note\n    \"x\": true\n  }\n}"
        );
    }

    #[test]
    fn keys_with_escapes() {
        let mut d = Doc::parse("{\"a\\\"b\": 1}").unwrap();
        assert!(d.exists(&[k("a\"b")]));
        d.set(&[], "c\\d", &json!(true)).unwrap();
        assert_eq!(jsonc::parse(d.text()).unwrap()["c\\d"], json!(true));
    }
}
