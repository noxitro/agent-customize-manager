//! A scan of the sources for sentences without their English
//! (`acm_core::text`): every Japanese string literal in `crates/core/src`,
//! `crates/app/src` and `crates/app/build.rs` must be the Japanese template
//! of a `text!`. Allowed besides:
//!
//! - inside `log::{trace,debug,info,warn,error}!` (logs stay in Japanese);
//! - inside items marked `#[cfg(test)]`;
//! - comments and doc comments;
//! - `crates/core/src/text/mod.rs` (the macro itself);
//! - a line that ends with `// i18n-allow: <why>`.
//!
//! It also checks that a `text!`'s English holds no Japanese (code that a
//! `cfg` leaves out is not compiled, so its `const` check never runs), that
//! a `text!` without arguments has no `{` `}`, that no argument is made
//! with `.to_string()`, `format!`, `.ja()`, `.en()`, `.pick(`,
//! `Text::verbatim` or `.display()`, that `Text::verbatim` and `Text::__new`
//! are not used outside `text/` and `write/subject.rs`, and that no
//! `#[error("…")]` holds Japanese.
//!
//! It is ignored until every area is translated:
//!
//! ```text
//! cargo test -p acm-core --test i18n_lint -- --ignored
//! ```
//!
//! `ACM_I18N_FILES=crates/core/src/text/,crates/app/src/prefs.rs` limits it
//! to the files whose path (from the workspace root, with `/`) starts with
//! one of the prefixes. `ACM_I18N_DUMP=<file>` writes every (Japanese,
//! English) pair of `text!` to `<file>` (a relative path is under
//! `target/`), for a person to read the English as a list.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use acm_core::text::has_japanese;
use proc_macro2::{Spacing, Span, TokenStream, TokenTree};
use syn::visit::{self, Visit};

const LOG_MACROS: [&str; 5] = ["trace", "debug", "info", "warn", "error"];
const FORBIDDEN_METHODS: [&str; 5] = ["to_string", "ja", "en", "pick", "display"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/core is two folders down")
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// The files to scan, as (path from the workspace root with `/`, path).
fn sources(root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    rust_files(&root.join("crates/core/src"), &mut files);
    rust_files(&root.join("crates/app/src"), &mut files);
    files.push(root.join("crates/app/build.rs"));
    let prefixes: Vec<String> = std::env::var("ACM_I18N_FILES")
        .unwrap_or_default()
        .split(',')
        .map(|p| p.trim().replace('\\', "/"))
        .filter(|p| !p.is_empty())
        .collect();
    files
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, p)
        })
        .filter(|(rel, _)| prefixes.is_empty() || prefixes.iter().any(|x| rel.starts_with(x)))
        .collect()
}

struct Finding {
    file: String,
    line: usize,
    what: &'static str,
    text: String,
}

struct Pair {
    file: String,
    line: usize,
    ja: String,
    en: String,
}

struct Lint<'a> {
    file: &'a str,
    lines: Vec<&'a str>,
    /// Japanese literals are fine everywhere in this file.
    literals_ok: bool,
    /// `Text::verbatim` / `Text::__new` are fine in this file.
    verbatim_ok: bool,
    findings: Vec<Finding>,
    pairs: Vec<Pair>,
}

fn cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("cfg")
            && a.meta
                .require_list()
                .is_ok_and(|l| l.tokens.to_string().trim() == "test")
    })
}

fn item_attrs(i: &syn::Item) -> &[syn::Attribute] {
    use syn::Item::*;
    match i {
        Const(x) => &x.attrs,
        Enum(x) => &x.attrs,
        ExternCrate(x) => &x.attrs,
        Fn(x) => &x.attrs,
        ForeignMod(x) => &x.attrs,
        Impl(x) => &x.attrs,
        Macro(x) => &x.attrs,
        Mod(x) => &x.attrs,
        Static(x) => &x.attrs,
        Struct(x) => &x.attrs,
        Trait(x) => &x.attrs,
        TraitAlias(x) => &x.attrs,
        Type(x) => &x.attrs,
        Union(x) => &x.attrs,
        Use(x) => &x.attrs,
        _ => &[],
    }
}

/// The value of a string or char literal token.
fn literal_value(l: &proc_macro2::Literal) -> Option<String> {
    match syn::Lit::new(l.clone()) {
        syn::Lit::Str(s) => Some(s.value()),
        syn::Lit::Char(c) => Some(c.value().to_string()),
        _ => None,
    }
}

/// `a`, `b` split at the commas outside any group.
fn split_args(ts: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut out = vec![Vec::new()];
    for t in ts {
        match &t {
            TokenTree::Punct(p) if p.as_char() == ',' => out.push(Vec::new()),
            _ => out.last_mut().unwrap().push(t),
        }
    }
    if out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

fn is_punct(t: Option<&TokenTree>, c: char) -> bool {
    matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

fn ident_is(t: Option<&TokenTree>, names: &[&str]) -> bool {
    matches!(t, Some(TokenTree::Ident(i)) if names.iter().any(|n| i == n))
}

/// `Text :: verbatim` (or `__new`) starting at `i`.
fn verbatim_at(v: &[TokenTree], i: usize) -> bool {
    ident_is(v.get(i), &["Text"])
        && matches!(v.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':' && p.spacing() == Spacing::Joint)
        && is_punct(v.get(i + 2), ':')
        && ident_is(v.get(i + 3), &["verbatim", "__new"])
}

impl<'a> Lint<'a> {
    fn allowed_line(&self, span: Span) -> bool {
        let (a, b) = (span.start().line, span.end().line);
        (a..=b.max(a)).any(|n| {
            n >= 1
                && self
                    .lines
                    .get(n - 1)
                    .is_some_and(|l| l.contains("// i18n-allow:"))
        })
    }

    fn report(&mut self, span: Span, what: &'static str, text: impl Into<String>) {
        if self.allowed_line(span) {
            return;
        }
        self.findings.push(Finding {
            file: self.file.to_string(),
            line: span.start().line,
            what,
            text: text.into(),
        });
    }

    fn literal(&mut self, span: Span, value: &str) {
        if !self.literals_ok && has_japanese(value) {
            self.report(span, "japanese literal", value);
        }
    }

    fn verbatim(&mut self, span: Span) {
        if !self.verbatim_ok {
            self.report(span, "Text::verbatim / __new outside text/", "");
        }
    }

    /// Tokens of a macro other than `text!` or a log macro.
    fn tokens(&mut self, ts: TokenStream) {
        let v: Vec<TokenTree> = ts.into_iter().collect();
        let mut i = 0;
        while i < v.len() {
            if let (Some(TokenTree::Ident(name)), true, Some(TokenTree::Group(g))) =
                (v.get(i), is_punct(v.get(i + 1), '!'), v.get(i + 2))
            {
                self.macro_call(&name.to_string(), g.stream(), name.span());
                i += 3;
                continue;
            }
            if verbatim_at(&v, i) {
                self.verbatim(v[i].span());
            }
            match &v[i] {
                TokenTree::Literal(l) => {
                    if let Some(s) = literal_value(l) {
                        self.literal(l.span(), &s);
                    }
                }
                TokenTree::Group(g) => self.tokens(g.stream()),
                _ => {}
            }
            i += 1;
        }
    }

    fn macro_call(&mut self, name: &str, ts: TokenStream, span: Span) {
        if LOG_MACROS.contains(&name) {
            return;
        }
        if name == "text" {
            self.text_macro(ts, span);
        } else {
            self.tokens(ts);
        }
    }

    /// Something in the arguments of a `text!` that makes a language's
    /// sentence out of the other's.
    fn forbidden(&mut self, v: &[TokenTree]) {
        let mut i = 0;
        while i < v.len() {
            if is_punct(v.get(i), '.') && ident_is(v.get(i + 1), &FORBIDDEN_METHODS) {
                self.report(v[i + 1].span(), "text! argument", v[i + 1].to_string());
            }
            if ident_is(v.get(i), &["format"]) && is_punct(v.get(i + 1), '!') {
                self.report(v[i].span(), "text! argument", "format!");
            }
            if verbatim_at(v, i) {
                self.report(v[i].span(), "text! argument", "Text::verbatim");
            }
            // A nested macro call checks its own arguments.
            let nested = matches!(v.get(i), Some(TokenTree::Ident(_)))
                && is_punct(v.get(i + 1), '!')
                && matches!(v.get(i + 2), Some(TokenTree::Group(_)));
            if nested {
                i += 3;
                continue;
            }
            if let TokenTree::Group(g) = &v[i] {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                self.forbidden(&inner);
            }
            i += 1;
        }
    }

    fn text_macro(&mut self, ts: TokenStream, span: Span) {
        let args = split_args(ts);
        let lit = |a: Option<&Vec<TokenTree>>| match a.map(Vec::as_slice) {
            Some([TokenTree::Literal(l)]) => literal_value(l).map(|s| (s, l.span())),
            _ => None,
        };
        let (Some((ja, _)), Some((en, en_span))) = (lit(args.first()), lit(args.get(1))) else {
            // `text!($ja, ...)` in the macro's own definition, or a call that
            // does not compile anyway.
            for a in &args {
                self.tokens(a.iter().cloned().collect());
            }
            return;
        };
        if has_japanese(&en) {
            self.report(en_span, "japanese in text! English", en.clone());
        }
        let named = &args[2..];
        if named.is_empty() && [&ja, &en].iter().any(|s| s.contains(['{', '}'])) {
            self.report(span, "braces in text! without arguments", ja.clone());
        }
        for a in named {
            // `name = value`
            let value = a.get(2..).unwrap_or_default();
            self.forbidden(value);
            self.tokens(value.iter().cloned().collect());
        }
        self.pairs.push(Pair {
            file: self.file.to_string(),
            line: span.start().line,
            ja,
            en,
        });
    }
}

impl<'ast> Visit<'ast> for Lint<'_> {
    fn visit_item(&mut self, i: &'ast syn::Item) {
        if !cfg_test(item_attrs(i)) {
            visit::visit_item(self, i);
        }
    }

    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        if !cfg_test(&i.attrs) {
            visit::visit_impl_item_fn(self, i);
        }
    }

    fn visit_attribute(&mut self, a: &'ast syn::Attribute) {
        // Doc comments are fine; `#[error("…")]` is the Display of an error
        // shown to the person.
        if a.path().is_ident("error")
            && let Ok(l) = a.meta.require_list()
        {
            for t in l.tokens.clone() {
                if let TokenTree::Literal(lit) = &t
                    && let Some(s) = literal_value(lit)
                    && has_japanese(&s)
                {
                    self.report(lit.span(), "japanese in #[error]", s);
                }
            }
        }
    }

    fn visit_lit_str(&mut self, l: &'ast syn::LitStr) {
        self.literal(l.span(), &l.value());
    }

    fn visit_lit_char(&mut self, l: &'ast syn::LitChar) {
        self.literal(l.span(), &l.value().to_string());
    }

    fn visit_path(&mut self, p: &'ast syn::Path) {
        let segs: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
        if let [.., a, b] = segs.as_slice()
            && a == "Text"
            && (b == "verbatim" || b == "__new")
        {
            self.verbatim(p.segments.last().unwrap().ident.span());
        }
        visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let name = m
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        let span = m
            .path
            .segments
            .last()
            .map_or_else(Span::call_site, |s| s.ident.span());
        // `macro_rules!` bodies are scanned like any other tokens.
        self.macro_call(&name, m.tokens.clone(), span);
    }
}

fn lint(root: &Path) -> (Vec<Finding>, Vec<Pair>) {
    let mut findings = Vec::new();
    let mut pairs = Vec::new();
    for (rel, path) in sources(root) {
        let src = std::fs::read_to_string(&path).unwrap();
        let file = syn::parse_file(&src).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let mut l = Lint {
            file: &rel,
            lines: src.lines().collect(),
            literals_ok: rel == "crates/core/src/text/mod.rs",
            verbatim_ok: rel.starts_with("crates/core/src/text/")
                || rel == "crates/core/src/write/subject.rs",
            findings: Vec::new(),
            pairs: Vec::new(),
        };
        l.visit_file(&file);
        findings.append(&mut l.findings);
        pairs.append(&mut l.pairs);
    }
    (findings, pairs)
}

#[test]
#[ignore = "until every sentence has its English (see the module docs)"]
fn sentences_have_their_english() {
    let root = workspace();
    let (findings, pairs) = lint(&root);
    if let Some(dump) = std::env::var_os("ACM_I18N_DUMP").filter(|v| !v.is_empty()) {
        let dump = PathBuf::from(dump);
        let dump = if dump.is_absolute() {
            dump
        } else {
            root.join("target").join(dump)
        };
        let mut text = String::new();
        for p in &pairs {
            let _ = writeln!(text, "{}:{}\t{}\t{}", p.file, p.line, p.ja, p.en);
        }
        if let Some(dir) = dump.parent() {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(&dump, text).unwrap();
        println!("{} pairs written to {}", pairs.len(), dump.display());
    }
    let mut report = String::new();
    for f in &findings {
        let _ = writeln!(report, "{}:{}: {}: {}", f.file, f.line, f.what, f.text);
    }
    assert!(
        findings.is_empty(),
        "{} findings ({} text! pairs seen):\n{report}",
        findings.len(),
        pairs.len()
    );
}

/// The scan itself, on a small source.
#[test]
fn the_scan_finds_what_it_should() {
    let src = r#"
        const A: &str = "日本語";
        const B: &str = "ascii";
        const C: &str = "許す"; // i18n-allow: test
        fn f() {
            log::info!("ログは日本語");
            let _ = text!("{p} です", "is {p}", p = p);
            let _ = text!("日本語", "日本語");
            let _ = text!("{x}", "{x}");
            let _ = text!("{p}", "{p}", p = p.to_string());
            let _ = format!("{}", "埋め込み");
            let _ = Text::verbatim("x");
        }
        #[derive(thiserror::Error)]
        enum E {
            #[error("エラー")]
            A,
        }
        #[cfg(test)]
        mod tests {
            const T: &str = "テスト";
        }
        /// 説明の日本語
        fn g() {}
    "#;
    let file = syn::parse_file(src).unwrap();
    let mut l = Lint {
        file: "x.rs",
        lines: src.lines().collect(),
        literals_ok: false,
        verbatim_ok: false,
        findings: Vec::new(),
        pairs: Vec::new(),
    };
    l.visit_file(&file);
    let got: Vec<(&str, &str)> = l
        .findings
        .iter()
        .map(|f| (f.what, f.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("japanese literal", "日本語"),
            ("japanese in text! English", "日本語"),
            ("braces in text! without arguments", "{x}"),
            ("text! argument", "to_string"),
            ("japanese literal", "埋め込み"),
            ("Text::verbatim / __new outside text/", ""),
            ("japanese in #[error]", "エラー"),
        ]
    );
    assert_eq!(l.pairs.len(), 4);
    assert_eq!(l.pairs[0].en, "is {p}");
}
