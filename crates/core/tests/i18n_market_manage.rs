//! The sentences of managing marketplaces (stage M): every one of
//! `acm_core::market::manage::words` reads in both languages, names no
//! button and ends alike in both; a refused source reads in English as a
//! problem; a CLI's own words are masked; the commands for the person; and
//! the confirmation screen's part of a marketplace's plan
//! (`MarketPlanView`) has the shape of `ui/src/lib/types.ts`, with the
//! cautions a harness always needs. Nothing here starts a process or
//! touches the real profile: every path is under a temp dir.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use acm_core::market::manage::source::SourceError;
use acm_core::market::manage::words::{self, fail, input, manual, plan, reason, result, row};
use acm_core::market::manage::{
    Dependent, MarketAction, MarketNetwork, MarketPlanInfo, OtherProjects, PluginsFate,
    PredictedWrite, WriteChange,
};
use acm_core::market::model::{MarketSourceKind, MarketplaceSource};
use acm_core::model::{HarnessId, MarketCode, Scope};
use acm_core::paths::Paths;
use acm_core::text::{Describe, Text, has_japanese};
use acm_core::write::display;
use acm_core::write::engine::{Plan, PlanKind, WriteError};
use acm_core::write::subject::{MarketSubject, Subject};
use serde_json::{Value, json};

const CLAUDE: HarnessId = HarnessId::Claude;
const COPILOT: HarnessId = HarnessId::Copilot;
const CODEX: HarnessId = HarnessId::Codex;
const KINDS: [MarketSourceKind; 8] = [
    MarketSourceKind::Github,
    MarketSourceKind::Git,
    MarketSourceKind::Url,
    MarketSourceKind::Directory,
    MarketSourceKind::File,
    MarketSourceKind::BuiltIn,
    MarketSourceKind::Claudeai,
    MarketSourceKind::Unknown,
];

/// The buttons of managing marketplaces (docs of stage M), which no server
/// sentence names.
const BUTTONS_EN: [&str; 8] = [
    "Add with the CLI",
    "Remove with the CLI",
    "Remove with its plugins",
    "Undo the addition",
    "Add it again",
    "Manage marketplaces",
    "Show listings",
    "Review the addition",
];
const BUTTONS_JA: [&str; 6] = [
    "CLI で追加する",
    "CLI で削除する",
    "追加を取り消す",
    "もう一度追加する",
    "marketplace を管理",
    "掲載を見る",
];

/// Both languages are there, the English holds no Japanese, nothing of a
/// template is left, no button is named, and both end the same way.
fn english(t: &Text, what: &str) {
    assert!(!t.ja().is_empty(), "{what}: no Japanese ({t:?})");
    assert!(!t.en().is_empty(), "{what}: no English ({t:?})");
    assert!(!has_japanese(t.en()), "{what}: {}", t.en());
    assert!(has_japanese(t.ja()), "{what}: {}", t.ja());
    for s in [t.ja(), t.en()] {
        assert!(!s.contains('{') && !s.contains('}'), "{what}: {s}");
        assert!(
            !s.contains('\'') && !s.contains('"'),
            "{what}: straight quotes in {s}"
        );
    }
    for b in BUTTONS_EN {
        assert!(!t.en().contains(b), "{what}: names {b}: {}", t.en());
    }
    for b in BUTTONS_JA {
        assert!(!t.ja().contains(&format!("「{b}」")), "{what}: {}", t.ja());
    }
    assert_eq!(
        t.ja().ends_with('。'),
        t.en().ends_with('.'),
        "{what}: {} / {}",
        t.ja(),
        t.en()
    );
}

fn all_english(all: Vec<(&str, Text)>) {
    for (what, t) in all {
        english(&t, what);
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

#[test]
fn the_refusals_of_acm_and_of_a_source_read_in_english() {
    let mut all = vec![
        ("not_yet", words::not_yet()),
        ("not_a_market_command", words::not_a_market_command()),
        ("not_a_market_harness", words::not_a_market_harness(CLAUDE)),
        ("list_copilot_only", words::list_copilot_only()),
        ("cli_moved", words::cli_moved("CODEX_HOME", "codex")),
        ("empty", input::empty()),
        ("too_long", input::too_long(1024)),
        ("control", input::control()),
        ("leading_dash", input::leading_dash()),
        ("verbatim", input::verbatim()),
        ("network", input::network()),
        ("not_fixed_drive", input::not_fixed_drive()),
        ("tilde", input::tilde()),
        ("file_url", input::file_url()),
        ("http_url", input::http_url()),
        ("ssh", input::ssh()),
        ("other_scheme", input::other_scheme()),
        ("relative", input::relative()),
        ("unknown_form", input::unknown_form()),
        ("ref_in_source", input::ref_in_source()),
        ("url_credentials", input::url_credentials()),
        ("url_fragment", input::url_fragment()),
        ("url_form", input::url_form()),
        ("url_dots", input::url_dots()),
        ("path_dots", input::path_dots()),
        ("path_hash", input::path_hash()),
        ("path_missing", input::path_missing("~/m")),
        ("folder_only", input::folder_only(CODEX)),
        ("not_json_file", input::not_json_file()),
        ("manifest_missing", input::manifest_missing()),
        ("manifest_no_name", input::manifest_no_name("~/m.json")),
        (
            "manifest_no_plugins",
            input::manifest_no_plugins("~/m.json"),
        ),
        ("name_invalid", input::name_invalid(CLAUDE, "a b")),
        ("name_invalid codex", input::name_invalid(CODEX, "a.b")),
        ("reserved", input::reserved("inline")),
        ("exists", input::exists("tools")),
        ("ref_invalid", input::ref_invalid()),
    ];
    for h in [CLAUDE, COPILOT, CODEX] {
        all.push(("ref_not_taken", input::ref_not_taken(h)));
    }
    for a in [MarketAction::Add, MarketAction::Remove, MarketAction::List] {
        all.push(("not_restorable", words::not_restorable(a)));
    }
    all_english(all);
}

#[test]
fn the_rows_and_the_reasons_read_in_english() {
    let file = "~/.claude/settings.json";
    all_english(vec![
        ("declared_only", row::declared_only()),
        ("declared_only_reason", row::declared_only_reason()),
        (
            "declared_only_by_hand",
            row::declared_only_by_hand(file, "tools"),
        ),
        ("built_in", row::built_in()),
        ("claudeai_synced", row::claudeai_synced()),
        ("same_name_other_case", row::same_name_other_case()),
        ("name_not_passable", row::name_not_passable()),
        ("copilot_default", row::copilot_default()),
        ("copy_only", row::copy_only()),
        ("cli_only", row::cli_only()),
        ("not_listed_by_copilot", row::not_listed_by_copilot()),
        ("copilot_npm", row::copilot_npm("pkg")),
        ("copilot_unknown_kind", row::copilot_unknown_kind()),
        ("unsupported_by_hand", row::unsupported_by_hand(file, "x")),
        ("inaccessible", row::inaccessible(COPILOT)),
        ("inaccessible claude", row::inaccessible(CLAUDE)),
        ("codex_default", row::codex_default()),
        ("codex_personal", row::codex_personal()),
        ("codex_home_differs", row::codex_home_differs("D:/home")),
        ("link_on_the_way", row::link_on_the_way("~/copy")),
        ("cli_missing", reason::cli_missing("Codex")),
        ("cli_missing_codex", reason::cli_missing_codex()),
        ("settings_unreadable", reason::settings_unreadable()),
        (
            "claude_settings_unreadable",
            reason::claude_settings_unreadable(),
        ),
        (
            "claude_installed_unreadable",
            reason::claude_installed_unreadable(),
        ),
        ("codex_on_path", reason::codex_on_path()),
        ("codex_cli_missing_add", reason::codex_cli_missing_add()),
        ("not_strict", reason::not_strict(file, "JSON")),
        ("project_installs", reason::project_installs()),
        ("project_folder_warning", reason::project_folder_warning()),
        ("cli_only_not_asked", reason::cli_only_not_asked()),
        ("cli_only_has_plugins", reason::cli_only_has_plugins()),
        ("cli_only_claude_name", reason::cli_only_claude_name()),
        ("not_found", reason::not_found()),
    ]);
}

#[test]
fn the_confirmation_reads_in_english() {
    let mut all = vec![
        ("claude_clone", plan::claude_clone()),
        ("claude_download", plan::claude_download()),
        ("claude_state", plan::claude_state()),
        ("claude_known_removed", plan::claude_known_removed("t")),
        (
            "claude_settings_removed",
            plan::claude_settings_removed("t"),
        ),
        (
            "claude_installed_removed",
            plan::claude_installed_removed("t"),
        ),
        ("copy_removed", plan::copy_removed()),
        (
            "copilot_settings_removed",
            plan::copilot_settings_removed("t"),
        ),
        (
            "copilot_settings_forced",
            plan::copilot_settings_forced("t"),
        ),
        ("copilot_clone", plan::copilot_clone()),
        (
            "copilot_plugins_removed",
            plan::copilot_plugins_removed("t"),
        ),
        ("copilot_config", plan::copilot_config()),
        ("codex_config_removed", plan::codex_config_removed("t")),
        ("codex_clone", plan::codex_clone()),
        ("codex_helpers", plan::codex_helpers()),
        ("net_claude_github", plan::net_claude_github()),
        ("net_claude_fetch", plan::net_claude_fetch()),
        ("net_copilot_gh", plan::net_copilot_gh()),
        ("net_copilot_clone", plan::net_copilot_clone()),
        ("net_copilot_api", plan::net_copilot_api()),
        ("net_codex_clone", plan::net_codex_clone()),
        ("net_codex_maybe", plan::net_codex_maybe()),
        ("claude_official_removal", plan::claude_official_removal()),
        ("claude_may_add_again", plan::claude_may_add_again()),
        ("git_copy_goes", plan::git_copy_goes("~/copy")),
        ("source_folder_stays", plan::source_folder_stays("~/src")),
        ("old_cache_goes", plan::old_cache_goes()),
        ("saved_options_may_go", plan::saved_options_may_go()),
        ("claude_options_removed", plan::claude_options_removed("t")),
        ("cannot_add_back", plan::cannot_add_back(Some("~/x.json"))),
        ("cannot_add_back no file", plan::cannot_add_back(None)),
        ("other_projects 1", plan::other_projects(1)),
        ("other_projects 3", plan::other_projects(3)),
        ("copilot_force_config", plan::copilot_force_config()),
        ("codex_plugins_stay", plan::codex_plugins_stay()),
        ("codex_folder_stays", plan::codex_folder_stays()),
        ("copilot_private_unknown", plan::copilot_private_unknown()),
        ("no_restore", plan::no_restore()),
        (
            "removed_plugins_stay_removed",
            plan::removed_plugins_stay_removed(),
        ),
    ];
    for name in [Some("t"), None] {
        all.push(("claude_known_added", plan::claude_known_added(name)));
        all.push(("claude_settings_added", plan::claude_settings_added(name)));
        all.push(("copilot_settings_added", plan::copilot_settings_added(name)));
        all.push(("codex_config_added", plan::codex_config_added(name)));
    }
    for kind in KINDS {
        all.push(("source_read", plan::source_read(kind)));
    }
    all_english(all);
    assert!(
        plan::other_projects(1)
            .en()
            .contains("1 other project keep")
    );
    assert!(plan::other_projects(2).en().contains("2 other projects"));
}

#[test]
fn the_results_and_the_failures_read_in_english() {
    let p = "~/.claude/settings.json";
    let names = [s("a@t"), s("b@t")];
    all_english(vec![
        ("added", result::added("t", None)),
        ("added 1", result::added("t", Some(1))),
        ("added 3", result::added("t", Some(3))),
        ("already_added", result::already_added()),
        ("source_changed", result::source_changed()),
        ("declaration_added", result::declaration_added("t")),
        ("removed", result::removed("t")),
        ("listed 1", result::listed(1)),
        ("listed 2", result::listed(2)),
        (
            "copilot_recorded_in_config",
            result::copilot_recorded_in_config(),
        ),
        (
            "other_entries_added",
            result::other_entries_added(p, &names),
        ),
        ("copy_left", result::copy_left("~/copy")),
        ("original_kept", result::original_kept(p, "~/.acm/b")),
        ("invalid_source", fail::claude(Some("invalid_source"), "")),
        ("not_configured", fail::claude(Some("not_configured"), "")),
        (
            "error_permission",
            fail::claude(Some("error_permission"), ""),
        ),
        ("error_unknown", fail::claude(Some("error_unknown"), "boom")),
        ("no code", fail::claude(None, "boom")),
        ("codex", fail::codex("boom")),
        ("codex_unreadable_after", fail::codex_unreadable_after(p)),
        ("sign_in_hint", fail::sign_in_hint()),
        ("not_added", fail::not_added("copilot")),
        ("which_was_added", fail::which_was_added(p)),
        ("name_differs", fail::name_differs("a", "b")),
        ("source_differs", fail::source_differs(p, "t")),
        ("not_recorded", fail::not_recorded(p, "t")),
        ("still_recorded", fail::still_recorded(p, "t")),
        ("other_values_changed", fail::other_values_changed(p)),
        ("no_manifest", fail::no_manifest("~/copy")),
        ("copy_not_removed", fail::copy_not_removed("~/copy")),
        ("has_plugins", fail::has_plugins()),
        ("plugins_changed", fail::plugins_changed()),
        ("still_listed", fail::still_listed("t")),
        ("list_unreadable", fail::list_unreadable()),
        ("may_be_left", fail::may_be_left(&names)),
    ]);
    assert!(result::added("t", Some(1)).en().ends_with("(1 plugin)"));
    assert!(result::added("t", Some(3)).en().ends_with("(3 plugins)"));
    // The names are listed under the sentence, not in it.
    assert!(!fail::has_plugins().en().contains('@'));
}

#[test]
fn a_cli_message_is_masked_and_kept_on_one_line() {
    let message = "fetch https://u:SECRET@example.com/x?t=SECRET failed\n\
                   in C:\\Users\\someone\\x";
    let t = fail::claude(Some("error_unknown"), message);
    for s in [t.ja(), t.en()] {
        assert!(!s.contains("SECRET") && !s.contains("someone"), "{s}");
        assert!(!s.contains('\n'), "{s}");
        assert!(s.contains("example.com") && s.contains("<user>"), "{s}");
    }
    // A name cannot add lines or hide text either.
    let t = result::removed("a\nb\u{202E}c");
    assert!(t.en().contains("a bc"), "{}", t.en());
}

#[test]
fn a_refused_source_reads_in_english_as_a_problem() {
    for (code, reason) in [
        (MarketCode::SourceInvalid, input::ssh()),
        (MarketCode::NameInvalid, input::name_invalid(CODEX, "a.b")),
        (MarketCode::Reserved, input::reserved("inline")),
        (MarketCode::Exists, input::exists("tools")),
    ] {
        let e = WriteError::from(SourceError {
            code,
            reason: reason.clone(),
        });
        let p = e.problem();
        assert!(!p.lines.is_empty());
        for l in &p.lines {
            english(l, code.as_str());
        }
        assert!(p.message().en().contains(reason.en()), "{:?}", p.message());
    }
}

#[test]
fn the_titles_of_the_plans_read_in_english() {
    for harness in [CLAUDE, COPILOT, CODEX] {
        for action in [MarketAction::Add, MarketAction::Remove, MarketAction::List] {
            let title = Subject::Market(subject(harness, action)).title();
            assert!(!title.en().is_empty() && !has_japanese(title.en()));
        }
    }
}

#[test]
fn the_commands_for_the_person() {
    let run = |command: &str| {
        format!(
            r"New-Item -ItemType Directory -Force $HOME\.acm\run | Out-Null; Push-Location $HOME\.acm\run -ErrorAction Stop; {command}; Pop-Location"
        )
    };
    assert_eq!(
        manual::claude_remove("tools"),
        run("claude plugin marketplace remove -- tools")
    );
    assert_eq!(
        manual::claude_remove("a b;c"),
        run("claude plugin marketplace remove -- 'a b;c'")
    );
    assert_eq!(
        manual::claude_directory_off(),
        run("claude plugin marketplace remove anthropic-plugin-directory")
    );
    assert_eq!(
        manual::claude_directory_on(),
        "claude plugin marketplace add anthropic-plugin-directory"
    );
    assert_eq!(
        manual::copilot_remove_force("tools"),
        "copilot plugin marketplace remove --force tools"
    );
    assert_eq!(
        manual::codex_add("o/r", None),
        "codex plugin marketplace add o/r"
    );
    assert_eq!(
        manual::codex_add(r"C:\my market", Some("v1")),
        r"codex plugin marketplace add 'C:\my market' --ref v1"
    );
    assert_eq!(
        manual::codex_remove("$(x)"),
        "codex plugin marketplace remove '$(x)'"
    );
}

// ---- MarketPlanView ---------------------------------------------------------------

fn subject(harness: HarnessId, action: MarketAction) -> MarketSubject {
    MarketSubject {
        harness,
        action,
        name: Some("tools".into()),
        source_kind: None,
        source_shown: String::new(),
        readd: None,
        force: false,
        removed: Vec::new(),
    }
}

fn info(harness: HarnessId) -> MarketPlanInfo {
    MarketPlanInfo {
        harness,
        action: MarketAction::Remove,
        name: None,
        force: false,
        source: None,
        source_read: None,
        writes: Vec::new(),
        plugins: Vec::new(),
        plugins_fate: None,
        other_projects: None,
        network: Vec::new(),
        cautions: Vec::new(),
        cleanup: Vec::new(),
        cleanup_entries: Vec::new(),
        comments_lost: Vec::new(),
        no_readd: None,
    }
}

/// Every optional part set.
fn full_info(home: &Path) -> MarketPlanInfo {
    MarketPlanInfo {
        harness: COPILOT,
        action: MarketAction::Remove,
        name: Some("tools".into()),
        force: true,
        source: Some(MarketplaceSource {
            kind: MarketSourceKind::Git,
            shown: "https://u:SECRET@example.com/t.git".into(),
            git_ref: Some("v1".into()),
            sub: None,
        }),
        source_read: None,
        writes: vec![PredictedWrite {
            path: home.join(".copilot").join("settings.json"),
            what: plan::copilot_settings_forced("tools"),
            change: WriteChange::Edit,
        }],
        plugins: vec![Dependent {
            key: "a@tools".into(),
            scope: Some(Scope::User),
            project: Some(home.join("src").join("app")),
            enabled: Some(false),
            installed: true,
        }],
        plugins_fate: Some(PluginsFate::Uninstalled),
        other_projects: Some(OtherProjects {
            count: 7,
            shown: (0..7).map(|i| home.join(format!("p{i}"))).collect(),
        }),
        network: vec![MarketNetwork {
            host: "github.com".into(),
            what: plan::net_copilot_gh(),
            by: "gh".into(),
        }],
        cautions: vec![plan::copilot_force_config()],
        cleanup: (0..display::MAX_FOLDER_PATHS + 3)
            .map(|i| home.join("copies").join(format!("c{i}")))
            .collect(),
        cleanup_entries: (0..display::MAX_FOLDER_PATHS + 2)
            .map(|i| format!("p{i}@tools"))
            .collect(),
        comments_lost: Vec::new(),
        no_readd: Some(plan::cannot_add_back(Some("~/.copilot/settings.json"))),
    }
}

fn plan_of(market: Option<MarketPlanInfo>) -> Plan {
    let mut p = Plan::new(
        PlanKind::Market,
        words::not_yet(),
        None,
        None,
        vec![],
        vec![],
        vec![],
        vec![],
    );
    if let Some(m) = market {
        p = p.with_market(m);
    }
    p
}

fn view_of(paths: &Paths, market: Option<MarketPlanInfo>) -> Value {
    serde_json::to_value(display::view(paths, &plan_of(market))).unwrap()
}

/// The keys of `interface MarketPlanView` in `ui/src/lib/types.ts` (the
/// nested ones too).
fn ts_keys() -> BTreeSet<String> {
    let ts = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/types.ts"),
    )
    .unwrap();
    let start = ts
        .find("export interface MarketPlanView {")
        .expect("MarketPlanView in types.ts");
    let block = &ts[start..];
    let block = &block[..block.find("\n}").unwrap()];
    // Only the declarations: the comments hold words with colons too.
    let block: String = block
        .split("/*")
        .enumerate()
        .map(|(i, part)| match part.split_once("*/") {
            Some((_, rest)) if i > 0 => rest,
            _ => part,
        })
        .collect();
    let block = block.as_str();
    let mut keys = BTreeSet::new();
    let b = block.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let start = i;
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let mut j = i;
            if j < b.len() && b[j] == b'?' {
                j += 1;
            }
            if j < b.len() && b[j] == b':' {
                keys.insert(block[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    keys
}

fn json_keys(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.insert(k.clone());
                // Server sentences (`Text`), not keys of the view.
                if !matches!(k.as_str(), "what" | "read" | "cautions" | "noReadd") {
                    json_keys(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| json_keys(x, out)),
        _ => {}
    }
}

#[test]
fn the_view_has_the_shape_of_types_ts() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let mut full = full_info(tmp.path());
    full.comments_lost = vec![paths.copilot_settings()];
    full.plugins
        .extend((0..display::MAX_FOLDER_PATHS + 1).map(|i| Dependent {
            key: format!("p{i}@tools"),
            scope: None,
            project: None,
            enabled: None,
            installed: false,
        }));
    let mut plan_ = plan_of(Some(full));
    plan_.kept = vec![paths.copilot_settings()];
    let v = serde_json::to_value(display::view(&paths, &plan_)).unwrap();
    let market = &v["market"];
    let mut keys = BTreeSet::new();
    json_keys(market, &mut keys);
    assert_eq!(keys, ts_keys());

    assert_eq!(v["kind"], "market");
    assert_eq!(market["harness"], "copilot");
    assert_eq!(market["action"], "remove");
    assert_eq!(market["force"], true);
    assert_eq!(market["pluginsFate"], "uninstalled");
    assert_eq!(market["source"]["kind"], "git");
    assert_eq!(market["source"]["gitRef"], "v1");
    assert_eq!(
        market["source"]["read"],
        serde_json::to_value(plan::source_read(MarketSourceKind::Git)).unwrap()
    );
    assert_eq!(
        market["writes"][0],
        json!({
            "path": "~/.copilot/settings.json",
            "what": plan::copilot_settings_forced("tools"),
            "change": "edit",
        })
    );
    assert_eq!(
        market["plugins"].as_array().unwrap().len(),
        display::MAX_FOLDER_PATHS
    );
    assert_eq!(market["pluginsMore"], 2);
    assert_eq!(market["cleanupEntries"][0], "p0@tools");
    assert_eq!(market["cleanupEntriesMore"], 2);
    assert_eq!(market["cleanupSettings"], "~/.copilot/settings.json");
    assert_eq!(
        market["plugins"][0],
        json!({
            "key": "a@tools",
            "scope": "user",
            "project": "~/src/app",
            "enabled": false,
            "installed": true,
        })
    );
    // Five other projects are named, all are counted.
    assert_eq!(market["otherProjects"]["count"], 7);
    assert_eq!(
        market["otherProjects"]["shown"],
        json!(["~/p0", "~/p1", "~/p2", "~/p3", "~/p4"])
    );
    assert_eq!(market["network"][0]["by"], "gh");
    assert_eq!(
        market["cleanup"].as_array().unwrap().len(),
        display::MAX_FOLDER_PATHS
    );
    assert_eq!(market["cleanup"][0], "~/copies/c0");
    assert_eq!(market["cleanupMore"], 3);
    // Masked again where it leaves, whoever made it.
    assert!(!v.to_string().contains("SECRET"), "{market:#}");
    let home = tmp.path().to_string_lossy().replace('\\', "/");
    assert!(!market.to_string().contains(&home), "{market:#}");
}

#[test]
fn the_parts_a_plan_does_not_have_are_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let v = view_of(&paths, Some(info(CLAUDE)));
    let market = v["market"].as_object().unwrap();
    assert_eq!(
        market.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "action", "cautions", "harness", "network", "plugins", "writes"
        ])
    );
    assert_eq!(v["market"]["cautions"], json!([]));
    // Other plans have no such part at all.
    assert!(view_of(&paths, None).get("market").is_none());
}

#[test]
fn a_user_folder_outside_the_home_is_hidden() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let mut m = info(CLAUDE);
    m.writes = vec![PredictedWrite {
        path: PathBuf::from("D:/Users/someone/market"),
        what: plan::copy_removed(),
        change: WriteChange::Delete,
    }];
    let v = view_of(&paths, Some(m));
    assert_eq!(v["market"]["writes"][0]["path"], "D:/Users/<user>/market");
    assert_eq!(v["market"]["writes"][0]["change"], "delete");
}

#[test]
fn the_cautions_are_the_plans_own_each_once() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let cautions = |m: MarketPlanInfo| view_of(&paths, Some(m))["market"]["cautions"].clone();
    let list = |all: &[Text]| serde_json::to_value(all).unwrap();
    let own = plan::copilot_force_config();

    // The screen says the clean-up, the lost comments and closing the app
    // from the other fields: the server adds no caution of its own.
    for action in [MarketAction::Add, MarketAction::Remove, MarketAction::List] {
        let mut m = info(COPILOT);
        m.action = action;
        assert_eq!(cautions(m), list(&[]));
    }
    let mut m = info(COPILOT);
    m.cautions = vec![own.clone(), own.clone()];
    assert_eq!(cautions(m), list(&[own]));
    let mut m = info(CODEX);
    m.cautions = vec![plan::codex_plugins_stay()];
    assert_eq!(cautions(m), list(&[plan::codex_plugins_stay()]));
}

/// The files copied for the record and the settings whose comments are lost,
/// in the `~` form.
#[test]
fn the_kept_files_and_the_lost_comments_are_named() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let settings = paths.copilot_settings();
    let mut m = info(COPILOT);
    m.comments_lost = vec![settings.clone()];
    let mut p = plan_of(Some(m));
    p.kept = vec![settings];
    let v = serde_json::to_value(display::view(&paths, &p)).unwrap();
    assert_eq!(v["market"]["kept"], json!(["~/.copilot/settings.json"]));
    assert_eq!(
        v["market"]["commentsLost"],
        json!(["~/.copilot/settings.json"])
    );
}
