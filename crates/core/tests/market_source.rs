//! The input check of a marketplace's source
//! (`acm_core::market::manage::source`, stage M): what is accepted and as
//! which form, what is refused with which code and sentence, the branches
//! and tags, the names and the reserved names. Everything is in a fake home
//! under a temp dir; the check starts no process and connects nowhere.

use std::fs;
use std::path::PathBuf;

use acm_core::market::manage::source::{self, SourceError, SourceSpec};
use acm_core::market::manage::words::{self, input as refusal};
use acm_core::market::model::MarketSourceKind as Kind;
use acm_core::model::{HarnessId, MarketCode};
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::text::{Text, common};
use acm_core::write::engine::WriteError;

const CLAUDE: HarnessId = HarnessId::Claude;
const COPILOT: HarnessId = HarnessId::Copilot;
const CODEX: HarnessId = HarnessId::Codex;
const ALL: [HarnessId; 3] = [CLAUDE, COPILOT, CODEX];

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    fs: SafeFs,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let paths = Paths::from_home(&root);
    let fs = SafeFs::new(&paths);
    Home {
        _tmp: tmp,
        root,
        paths,
        fs,
    }
}

impl Home {
    fn parse(
        &self,
        harness: HarnessId,
        input: &str,
        git_ref: Option<&str>,
    ) -> Result<SourceSpec, SourceError> {
        source::parse(&self.paths, &self.fs, harness, input, git_ref)
    }

    fn ok(&self, harness: HarnessId, input: &str) -> SourceSpec {
        self.parse(harness, input, None)
            .unwrap_or_else(|e| panic!("{harness:?} {input:?}: {}", e.reason.en()))
    }

    fn err(&self, harness: HarnessId, input: &str) -> SourceError {
        match self.parse(harness, input, None) {
            Ok(s) => panic!("{harness:?} {input:?} accepted: {s:?}"),
            Err(e) => e,
        }
    }

    fn refused(&self, harness: HarnessId, input: &str, code: MarketCode, reason: Text) {
        let e = self.err(harness, input);
        assert_eq!(
            (e.code, e.reason.en()),
            (code, reason.en()),
            "{harness:?} {input:?}"
        );
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }

    /// The folder `rel` with a manifest at `manifest` naming `name`;
    /// returns the folder as the person would type it.
    fn market(&self, rel: &str, manifest: &str, name: &str) -> String {
        self.write(
            &format!("{rel}/{manifest}"),
            &format!(r#"{{"name":"{name}","plugins":[]}}"#),
        );
        self.text(rel)
    }

    /// The absolute path of `rel`, with the system's separator.
    fn text(&self, rel: &str) -> String {
        let mut p = self.root.clone();
        p.extend(rel.split('/'));
        p.to_str().unwrap().to_string()
    }
}

/// The manifest a folder of each harness has first.
fn manifest_of(harness: HarnessId) -> &'static str {
    source::manifest_candidates(harness)[0]
}

#[test]
fn what_is_not_passed_on_is_refused() {
    let h = home();
    let table: &[(&str, Text)] = &[
        ("", refusal::empty()),
        ("  \n ", refusal::empty()),
        ("-x", refusal::leading_dash()),
        ("--help", refusal::leading_dash()),
        ("a\u{7}b", refusal::control()),
        ("owner/re\u{200B}po", refusal::control()),
        ("owner/repo\nx", refusal::control()),
        ("file:///C:/x", refusal::file_url()),
        ("FILE://x", refusal::file_url()),
        ("http://example.com/m.git", refusal::http_url()),
        ("git://example.com/x", refusal::other_scheme()),
        ("ftp://example.com/x", refusal::other_scheme()),
        ("https://u:p@example.com/x", refusal::url_credentials()),
        ("https://token@example.com/x", refusal::url_credentials()),
        (
            "https://example.com/x?token=SECRET",
            refusal::url_credentials(),
        ),
        ("https://example.com/x#frag", refusal::url_fragment()),
        ("https://example.com/a/../b", refusal::url_dots()),
        ("https://example.com/a/%2E%2e/b", refusal::url_dots()),
        ("https://", refusal::url_form()),
        ("https://-bad.example/x", refusal::url_form()),
        ("https://exa_mple.com/x", refusal::url_form()),
        ("https://example.com:abc/x", refusal::url_form()),
        ("https://example.com:70000/x", refusal::url_form()),
        ("https://example.com/a b", refusal::url_form()),
        (r"https://example.com\x", refusal::url_form()),
        ("git@github.com:o/r.git", refusal::ssh()),
        ("ssh://git@github.com/o/r", refusal::ssh()),
        ("github.com:o/r", refusal::ssh()),
        ("..", refusal::relative()),
        ("../market", refusal::relative()),
        ("./market", refusal::relative()),
        (r"a\b", refusal::relative()),
        (r"\market", refusal::relative()),
        ("C:market", refusal::relative()),
        (".claude/skills", refusal::relative()),
        (r"\\server\share", refusal::network()),
        ("//server/share", refusal::network()),
        (r"\\?\C:\market", refusal::verbatim()),
        ("//?/C:/market", refusal::verbatim()),
        (r"\\.\pipe\x", refusal::verbatim()),
        (r"\\?\UNC\server\share", refusal::verbatim()),
        ("~/market", refusal::tilde()),
        (r"~\market", refusal::tilde()),
        ("o/r#main", refusal::ref_in_source()),
        ("o/r@v1", refusal::ref_in_source()),
        ("just-a-word", refusal::unknown_form()),
        ("a/b/c", refusal::unknown_form()),
    ];
    for harness in ALL {
        for (input, reason) in table {
            h.refused(harness, input, MarketCode::SourceInvalid, reason.clone());
        }
    }
    // Nothing that was refused is quoted back.
    for input in [
        "https://u:SECRET@example.com/x",
        "https://example.com/x?token=SECRET",
        "https://example.com/x#SECRET",
    ] {
        let e = h.err(CLAUDE, input);
        assert!(
            !e.reason.ja().contains("SECRET") && !e.reason.en().contains("SECRET"),
            "{}",
            e.reason.en()
        );
    }
}

#[test]
fn a_source_is_at_most_1024_characters() {
    let h = home();
    let start = "https://example.com/";
    let longest = format!("{start}{}", "a".repeat(1024 - start.len()));
    assert_eq!(h.ok(COPILOT, &longest).arg(), longest);
    // Spaces around it do not count.
    h.ok(COPILOT, &format!("  {longest}  "));
    h.refused(
        COPILOT,
        &format!("{longest}a"),
        MarketCode::SourceInvalid,
        refusal::too_long(source::MAX_SOURCE_CHARS),
    );
}

#[test]
fn only_the_three_harnesses_have_marketplaces_to_manage() {
    let h = home();
    for harness in [HarnessId::Opencode, HarnessId::Strata] {
        h.refused(
            harness,
            "owner/repo",
            MarketCode::SourceInvalid,
            words::not_a_market_harness(harness),
        );
        assert!(source::manifest_candidates(harness).is_empty());
    }
}

#[test]
fn owner_repo_is_a_github_source() {
    let h = home();
    for harness in ALL {
        let s = h.ok(harness, "  some-org/some.repo_1 ");
        assert_eq!(s.kind(), Kind::Github);
        assert_eq!(s.arg(), "some-org/some.repo_1");
        assert_eq!(s.arg_with_ref(), "some-org/some.repo_1");
        assert_eq!(s.shown(), "some-org/some.repo_1");
        assert_eq!((s.git_ref(), s.name()), (None, None));
    }
}

#[test]
fn claude_takes_an_https_url_as_git_or_as_a_manifest() {
    let h = home();
    let git = [
        "https://example.com/team/market.git",
        "https://example.com/team/market.git/",
        "https://dev.azure.com/org/project/_git/market",
        "https://github.com/owner/repo",
        "https://github.com/owner/repo/",
        "https://GitHub.com/owner/repo",
        "https://gitlab.com/group/project",
        "https://gitlab.com/group/sub/project",
        "HTTPS://example.com/x.git",
    ];
    let url = [
        "https://example.com/marketplace.json",
        "https://example.com/market",
        "https://example.com:8443/a/marketplace.json",
        "https://github.com/owner/repo/raw/main/marketplace.json",
        "https://github.com/owner",
        "https://gitlab.com/group/project/-/raw/main/marketplace.json",
        "https://gitlab.com/group/marketplace.json",
    ];
    for u in git {
        let s = h.ok(CLAUDE, u);
        assert_eq!((s.kind(), s.arg()), (Kind::Git, u), "{u}");
        assert_eq!(s.name(), None);
    }
    for u in url {
        assert_eq!(h.ok(CLAUDE, u).kind(), Kind::Url, "{u}");
    }
    // Copilot and Codex clone any of them.
    for harness in [COPILOT, CODEX] {
        for u in git.iter().chain(&url) {
            assert_eq!(h.ok(harness, u).kind(), Kind::Git, "{harness:?} {u}");
        }
    }
    // An `@` after the host is part of the path.
    h.ok(CLAUDE, "https://example.com/a@b/market.git");
}

#[test]
fn a_branch_or_tag_goes_with_a_git_source() {
    let h = home();
    let with = |harness, input: &str, r: &str| h.parse(harness, input, Some(r));
    for r in ["main", "v1.2.3", "feature/new_thing", "release-2", "  v1  "] {
        let s = with(CLAUDE, "o/r", r).unwrap();
        assert_eq!(s.git_ref(), Some(r.trim()), "{r}");
        assert_eq!(s.arg(), "o/r");
        assert_eq!(s.arg_with_ref(), format!("o/r#{}", r.trim()));
    }
    let long = "a".repeat(101);
    for r in [
        "-x", "/x", "x/", "a..b", "a//b", "x.lock", "a b", "a;b", "a#b", "a@b", "é", &long,
    ] {
        let e = with(CODEX, "o/r", r).expect_err(r);
        // The form shows it at the ref's field, not at the source.
        assert_eq!(e.code, MarketCode::RefInvalid, "{r}");
        assert_eq!(e.reason, refusal::ref_invalid(), "{r}");
    }
    with(CODEX, "o/r", &"a".repeat(100)).unwrap();
    // An empty field is no ref.
    for r in ["", "   "] {
        assert_eq!(with(COPILOT, "o/r", r).unwrap().git_ref(), None);
    }

    // Which sources take one.
    let git = "https://example.com/x.git";
    let manifest = "https://example.com/marketplace.json";
    with(CLAUDE, git, "v1").unwrap();
    with(CODEX, git, "v1").unwrap();
    with(COPILOT, "o/r", "v1").unwrap();
    let folder = h.market("m", manifest_of(CLAUDE), "mine");
    let file = h.write("f/mine.json", r#"{"name":"mine","plugins":[]}"#);
    for (harness, input) in [
        (CLAUDE, manifest),
        (CLAUDE, folder.as_str()),
        (CLAUDE, file.to_str().unwrap()),
        (COPILOT, git),
        (COPILOT, folder.as_str()),
        (CODEX, folder.as_str()),
    ] {
        let e = with(harness, input, "v1").expect_err(input);
        assert_eq!(e.code, MarketCode::RefInvalid, "{input}");
        assert_eq!(e.reason, refusal::ref_not_taken(harness), "{input}");
    }

    // The ref is part of what an approval is bound to.
    let a = with(CLAUDE, "o/r", "v1").unwrap();
    let b = with(CLAUDE, "o/r", "v2").unwrap();
    assert_ne!(a.canonical(), b.canonical());
    assert_ne!(a.canonical(), h.ok(CLAUDE, "o/r").canonical());
}

#[test]
fn a_folder_with_a_manifest_is_a_directory_source() {
    let h = home();
    for harness in ALL {
        let rel = format!("my markets/{harness:?}");
        // Spaces are fine: no shell is involved.
        let folder = h.market(&rel, manifest_of(harness), "my-market");
        let s = h.ok(harness, &folder);
        assert_eq!(s.kind(), Kind::Directory);
        assert_eq!(s.arg(), folder);
        assert_eq!(s.name(), Some("my-market"));
        assert_eq!(s.shown(), format!("~/{rel}"));
        // A trailing separator, a `.` and (Windows) forward slashes go.
        let typed = format!("{}/./", folder.replace('\\', "/"));
        assert_eq!(h.ok(harness, &typed).arg(), folder, "{typed}");
    }
}

#[test]
fn a_folder_must_hold_a_manifest_that_reads() {
    let h = home();
    for harness in ALL {
        let missing = h.text("nowhere");
        let e = h.err(harness, &missing);
        assert_eq!(e.reason, refusal::path_missing("~/nowhere"));

        fs::create_dir_all(h.root.join("empty")).unwrap();
        h.refused(
            harness,
            &h.text("empty"),
            MarketCode::SourceInvalid,
            refusal::manifest_missing(),
        );
    }
    let at = ".claude-plugin/marketplace.json";
    h.write("broken/.claude-plugin/marketplace.json", "{");
    assert_eq!(
        h.err(CLAUDE, &h.text("broken")).reason,
        common::invalid_json(&format!("~/broken/{at}"), "JSON")
    );
    for (rel, text) in [
        ("no-name", r#"{"plugins":[]}"#),
        ("empty-name", r#"{"name":"","plugins":[]}"#),
        ("number-name", r#"{"name":1}"#),
        ("a-list", "[]"),
    ] {
        h.write(&format!("{rel}/{at}"), text);
        assert_eq!(
            h.err(CLAUDE, &h.text(rel)).reason,
            refusal::manifest_no_name(&format!("~/{rel}/{at}")),
            "{rel}"
        );
    }
    // A byte order mark is read past.
    h.write(&format!("bom/{at}"), "\u{FEFF}{\"name\":\"with-bom\"}");
    assert_eq!(h.ok(CLAUDE, &h.text("bom")).name(), Some("with-bom"));
}

#[test]
fn the_manifest_is_the_first_candidate_of_the_harness() {
    let h = home();
    h.market("both", ".claude-plugin/marketplace.json", "claude-one");
    h.market("both", "marketplace.json", "root-one");
    h.market("both", ".agents/plugins/marketplace.json", "agents-one");
    let both = h.text("both");
    assert_eq!(h.ok(CLAUDE, &both).name(), Some("claude-one"));
    assert_eq!(h.ok(COPILOT, &both).name(), Some("root-one"));
    assert_eq!(h.ok(CODEX, &both).name(), Some("agents-one"));

    // Each later candidate counts when the earlier ones are not there.
    for harness in ALL {
        for (i, candidate) in source::manifest_candidates(harness).iter().enumerate() {
            let folder = h.market(&format!("only/{harness:?}{i}"), candidate, "only-one");
            assert_eq!(
                h.ok(harness, &folder).name(),
                Some("only-one"),
                "{candidate}"
            );
        }
    }
    // A folder with Claude Code's manifest only is Codex's too, not a
    // folder with Codex's only Claude Code's.
    let codex = h.market("codex-only", ".agents/plugins/marketplace.json", "c");
    h.refused(
        CLAUDE,
        &codex,
        MarketCode::SourceInvalid,
        refusal::manifest_missing(),
    );
}

#[test]
fn dots_and_hash_in_a_path_are_refused() {
    let h = home();
    let folder = h.market("a#b", manifest_of(CLAUDE), "mine");
    h.market("a#b", "marketplace.json", "mine");
    h.market("plain", manifest_of(CLAUDE), "mine");
    for harness in ALL {
        h.refused(
            harness,
            &folder,
            MarketCode::SourceInvalid,
            refusal::path_hash(),
        );
        for typed in ["plain/../plain", "plain/.. /plain", "plain/.../x"] {
            h.refused(
                harness,
                &format!("{}/{typed}", h.root.to_str().unwrap()),
                MarketCode::SourceInvalid,
                refusal::path_dots(),
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn only_a_drive_of_this_pc_is_looked_at() {
    let h = home();
    // A drive letter that is not there is not a fixed drive (a mapped
    // drive that is disconnected is a network one).
    let free = ('D'..='Z')
        .rev()
        .find(|d| !PathBuf::from(format!(r"{d}:\")).exists())
        .expect("a free drive letter");
    let e = h.err(CLAUDE, &format!(r"{free}:\market"));
    assert!(
        e.reason == refusal::not_fixed_drive() || e.reason == refusal::network(),
        "{}",
        e.reason.en()
    );
    // A stream of a file.
    h.write("s.json", r#"{"name":"s","plugins":[]}"#);
    h.refused(
        CLAUDE,
        &format!("{}:stream", h.text("s.json")),
        MarketCode::SourceInvalid,
        refusal::unknown_form(),
    );
}

#[cfg(windows)]
#[test]
fn the_verbatim_form_codex_records_is_taken_off() {
    let h = home();
    let folder = h.market("recorded", manifest_of(CODEX), "recorded");
    let recorded = format!(r"\\?\{folder}");
    // Typed by the person: refused.
    h.refused(
        CODEX,
        &recorded,
        MarketCode::SourceInvalid,
        refusal::verbatim(),
    );
    // Recorded by Codex: the same source as the plain path.
    let s = source::parse_recorded(&h.paths, &h.fs, CODEX, &recorded, None).unwrap();
    assert_eq!(s, h.ok(CODEX, &folder));
    // Only Codex writes that form, and only before a drive letter.
    for (harness, input) in [
        (CLAUDE, recorded.as_str()),
        (COPILOT, recorded.as_str()),
        (CODEX, r"\\?\UNC\server\share"),
        (CODEX, r"\\?\Volume{0}\x"),
    ] {
        let e = source::parse_recorded(&h.paths, &h.fs, harness, input, None).unwrap_err();
        assert_eq!(e.reason, refusal::verbatim(), "{harness:?} {input}");
    }
    // Other recorded sources go through the same check.
    let s = source::parse_recorded(&h.paths, &h.fs, CODEX, "o/r", Some("v1")).unwrap();
    assert_eq!((s.arg(), s.git_ref()), ("o/r", Some("v1")));
    source::parse_recorded(&h.paths, &h.fs, CODEX, "https://u:p@h/x", None).unwrap_err();
}

#[test]
fn only_claude_takes_a_json_file() {
    let h = home();
    let file = h.write("f/Market.JSON", r#"{"name":"from-file","plugins":[]}"#);
    let file = file.to_str().unwrap();
    let s = h.ok(CLAUDE, file);
    assert_eq!((s.kind(), s.name()), (Kind::File, Some("from-file")));
    assert_eq!(s.shown(), "~/f/Market.JSON");
    for harness in [COPILOT, CODEX] {
        h.refused(
            harness,
            file,
            MarketCode::SourceInvalid,
            refusal::folder_only(harness),
        );
    }
    let text = h.write("f/market.txt", r#"{"name":"x","plugins":[]}"#);
    h.refused(
        CLAUDE,
        text.to_str().unwrap(),
        MarketCode::SourceInvalid,
        refusal::not_json_file(),
    );
    let bare = h.write("f/bare.json", r#"{"name":"x"}"#);
    assert_eq!(
        h.err(CLAUDE, bare.to_str().unwrap()).reason,
        refusal::manifest_no_plugins("~/f/bare.json")
    );
}

#[test]
fn names_passed_to_a_cli() {
    let longest = "a".repeat(64);
    let longer = "a".repeat(65);
    for harness in ALL {
        for name in ["a", "9", "A_b-c9", "trailing-", longest.as_str()] {
            assert!(source::name_ok(harness, name), "{harness:?} {name}");
        }
        for name in [
            "",
            "-a",
            "_a",
            ".a",
            "a..b",
            "a b",
            "a/b",
            r"a\b",
            "a@b",
            "a;b",
            "a\"b",
            "é",
            longer.as_str(),
        ] {
            assert!(!source::name_ok(harness, name), "{harness:?} {name:?}");
        }
    }
    assert!(source::name_ok(CLAUDE, "a.b"));
    assert!(source::name_ok(COPILOT, "a.b"));
    assert!(!source::name_ok(CODEX, "a.b"));

    // The name of a local source is read from its manifest and checked.
    let h = home();
    for harness in ALL {
        let folder = h.market(
            &format!("bad/{harness:?}"),
            manifest_of(harness),
            "bad name",
        );
        h.refused(
            harness,
            &folder,
            MarketCode::NameInvalid,
            refusal::name_invalid(harness, "bad name"),
        );
    }
    let dotted = h.market("dotted", manifest_of(CODEX), "a.b");
    h.refused(
        CODEX,
        &dotted,
        MarketCode::NameInvalid,
        refusal::name_invalid(CODEX, "a.b"),
    );
}

#[test]
fn reserved_names_are_refused_for_a_local_source() {
    let h = home();
    let n = std::cell::Cell::new(0);
    let local = |harness, name: &str| {
        n.set(n.get() + 1);
        let folder = h.market(&format!("r/{}", n.get()), manifest_of(harness), name);
        h.parse(harness, &folder, None)
    };
    let reserved = |harness, name: &str| {
        let e = local(harness, name).expect_err(name);
        assert_eq!(e.code, MarketCode::Reserved, "{harness:?} {name}");
        assert_eq!(e.reason, refusal::reserved(name), "{harness:?} {name}");
    };
    for name in [
        "claude-plugins-official",
        "claude-code-marketplace",
        "Claude-Plugins-Official",
        // Other spellings of the same name.
        "claude.plugins.official",
        "claude-plugins-official.",
        "anthropic-plugin-directory",
        "claude-community",
        "inline",
        "builtin",
        "claudeai-anything",
        "ClaudeAI.x",
        "constructor",
        "toString",
    ] {
        reserved(CLAUDE, name);
    }
    // `_` is not another spelling of `-`, and the member names are exact.
    for name in [
        "my-claude",
        "claude-plugins",
        "claudeai_x",
        "Constructor",
        "tostring",
    ] {
        local(CLAUDE, name).unwrap();
    }
    reserved(COPILOT, "awesome-copilot");
    local(COPILOT, "claude-plugins-official").unwrap();
    for name in ["openai-curated", "openai-bundled", "workspace-directory"] {
        reserved(CODEX, name);
    }
    local(CODEX, "awesome-copilot").unwrap();

    // The curated marketplace Codex has on disk keeps its name.
    local(CODEX, "synced-by-codex").unwrap();
    let curated = h.paths.codex_curated().join(manifest_of(CODEX));
    fs::create_dir_all(curated.parent().unwrap()).unwrap();
    fs::write(&curated, r#"{"name":"synced-by-codex"}"#).unwrap();
    reserved(CODEX, "synced-by-codex");

    // A remote source's name is the CLI's to judge.
    h.ok(CLAUDE, "anthropics/claude-plugins-official");
}

#[test]
fn a_registered_name_is_refused() {
    let registered = ["one", "Two"];
    source::check_unregistered("three", registered).unwrap();
    for name in ["one", "ONE", "two"] {
        let e = source::check_unregistered(name, registered).expect_err(name);
        assert_eq!(e.code, MarketCode::Exists);
        assert_eq!(e.reason, refusal::exists(name));
    }
}

#[test]
fn a_refusal_keeps_its_code_in_the_write_error() {
    let h = home();
    let e = h.err(CLAUDE, "file:///x");
    match WriteError::from(e) {
        WriteError::Refused {
            code,
            reason,
            paths,
        } => {
            assert_eq!(code, "market_source_invalid");
            assert_eq!(reason, refusal::file_url());
            assert!(paths.is_empty());
        }
        other => panic!("{other:?}"),
    }
}
