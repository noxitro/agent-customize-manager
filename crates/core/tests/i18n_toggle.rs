//! The English of switching (`write/toggle.rs`, `write/jsonc_edit.rs`):
//! every variant of `PlanError` and `EditError`, and every plan the fixture
//! gives, for every asset and harness, on and off (the reasons acm cannot
//! switch something, the harnesses left as they are, the notes, the file
//! summaries and the titles). The Japanese of the same sentences is checked
//! by the other tests.
//!
//! An MCP server the scan itself found blocked is left out: its reason is
//! the scan's sentence, not one of switching.

mod cli_stub;
mod fixture;

use std::collections::BTreeSet;

use acm_core::model::{Asset, AssetsResponse, HarnessId, Kind, Origin};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::{Describe, Problem, Text, has_japanese};
use acm_core::write::engine::{self, Hooks, Plan, WriteError};
use acm_core::write::jsonc_edit::{Doc, EditError, Seg, path_label};
use acm_core::write::subject::Subject;
use acm_core::write::toggle::{self, PlanError, Request};
use serde_json::json;

/// What the checks found wrong, and what they saw (so a walk that sees
/// nothing fails too).
#[derive(Default)]
struct Report {
    bad: Vec<String>,
    titles: usize,
    notes: usize,
    skipped: usize,
    summaries: usize,
    reasons: usize,
    codes: BTreeSet<&'static str>,
}

impl Report {
    /// A sentence in both languages: neither is empty, the English has no
    /// Japanese, and a Japanese sentence did not stay as the English.
    fn text(&mut self, at: &str, t: &Text) {
        if t.ja().is_empty() || t.en().is_empty() {
            self.bad.push(format!("{at}: empty: {t:?}"));
        } else if has_japanese(t.en()) {
            self.bad
                .push(format!("{at}: Japanese in the English: {t:?}"));
        } else if has_japanese(t.ja()) && t.ja() == t.en() {
            self.bad.push(format!("{at}: no English: {t:?}"));
        }
    }

    fn problem(&mut self, at: &str, p: &Problem) {
        if p.lines.is_empty() {
            self.bad.push(format!("{at}: no lines"));
        }
        for (i, l) in p.lines.iter().enumerate() {
            self.text(&format!("{at} line {i}"), l);
        }
        if let Some(s) = &p.state {
            self.text(&format!("{at} state"), s);
        }
        if let Some(b) = &p.backup {
            self.text(&format!("{at} backup"), &b.text);
        }
        self.text(&format!("{at} message"), &p.message());
    }

    fn plan(&mut self, at: &str, p: &Plan) {
        self.titles += 1;
        self.text(&format!("{at} title"), &p.title);
        for (i, n) in p.notes.iter().enumerate() {
            self.notes += 1;
            self.text(&format!("{at} note {i}"), n);
        }
        for s in &p.skipped {
            self.skipped += 1;
            self.text(&format!("{at} skipped {:?}", s.harness), &s.reason);
        }
        for c in &p.changes {
            for (what, t) in [("summary", &c.summary), ("warning", &c.warning)] {
                if let Some(t) = t {
                    self.summaries += 1;
                    self.text(&format!("{at} {what} {}", c.path.display()), t);
                }
            }
        }
    }

    fn result(&mut self, at: &str, r: &Result<Plan, PlanError>) {
        match r {
            Ok(p) => self.plan(at, p),
            Err(e) => {
                self.codes.insert(e.code());
                self.problem(at, &e.problem());
            }
        }
    }

    /// Why acm cannot switch a reader (the listing).
    fn readers(&mut self, r: &AssetsResponse) {
        for a in r.assets.iter().filter(|a| !blocked_by_scan(a)) {
            for rd in &a.readers {
                if let Some(why) = &rd.reason {
                    self.reasons += 1;
                    self.text(&format!("{} in {:?} reason", a.name, rd.harness), why);
                }
            }
        }
    }

    fn assert_clean(&self) {
        assert!(
            self.bad.is_empty(),
            "{} problems:\n{}",
            self.bad.len(),
            self.bad.join("\n")
        );
    }
}

/// An MCP server the scan found blocked: its reason is the scan's sentence
/// (`scan/claude.rs`, checked with the scan's English), and switching
/// refuses it with that sentence alone.
fn blocked_by_scan(a: &Asset) -> bool {
    matches!(
        a.origin,
        Origin::Mcp {
            blocked: Some(_),
            ..
        }
    )
}

fn plan(
    paths: &Paths,
    r: &AssetsResponse,
    id: &str,
    on: bool,
    only: Option<HarnessId>,
) -> Result<Plan, PlanError> {
    toggle::plan_toggle(
        paths,
        r,
        &Request {
            asset_id: id.to_string(),
            enabled: on,
            harnesses: only.map(|h| vec![h]),
        },
    )
}

/// Plans every asset, for each harness that reads it and for all of them,
/// on and off.
fn walk(paths: &Paths, report: &mut Report) -> Vec<Plan> {
    let r = scan::scan(paths);
    report.readers(&r);
    let mut plans = Vec::new();
    for a in r.assets.iter().filter(|a| !blocked_by_scan(a)) {
        let mut only: Vec<Option<HarnessId>> = a.readers.iter().map(|x| Some(x.harness)).collect();
        only.push(None);
        for h in only {
            for on in [true, false] {
                let res = plan(paths, &r, &a.id, on, h);
                report.result(&format!("{:?} {} {h:?} {on}", a.kind, a.name), &res);
                if let Ok(p) = res {
                    plans.push(p);
                }
            }
        }
    }
    plans
}

/// The title is the subject's, and its Japanese is the one acm always wrote.
fn check_title(p: &Plan) {
    let Some(Subject::Toggle(s)) = &p.subject else {
        panic!("a switch without its subject: {:?}", p.title);
    };
    let ja_who: Vec<&str> = s.harnesses.iter().map(|h| h.name()).collect();
    let (ja_verb, en_verb) = if s.enabled {
        ("有効にする", "Enable")
    } else {
        ("無効にする", "Disable")
    };
    assert_eq!(
        p.title.ja(),
        format!("「{}」を {} で{ja_verb}", s.asset_name, ja_who.join("・"))
    );
    assert_eq!(
        p.title.en(),
        format!("{en_verb} “{}” in {}", s.asset_name, ja_who.join(", "))
    );
}

// ---- the variants -----------------------------------------------------------------

/// The index of each variant (no wildcard: a new variant fails here).
fn plan_index(e: &PlanError) -> usize {
    match e {
        PlanError::NotFound => 0,
        PlanError::Nothing(_) => 1,
        PlanError::Refused(_) => 2,
        PlanError::Write(_) => 3,
    }
}

fn edit_index(e: &EditError) -> usize {
    match e {
        EditError::Parse => 0,
        EditError::NotFound(_) => 1,
        EditError::NotObject(_) => 2,
        EditError::NotArray(_) => 3,
        EditError::Duplicate(_) => 4,
    }
}

fn find_id(r: &AssetsResponse, kind: Kind, name: &str) -> String {
    r.assets
        .iter()
        .find(|a| a.kind == kind && a.name == name)
        .unwrap_or_else(|| panic!("{kind:?} {name}"))
        .id
        .clone()
}

/// Every `PlanError`, each made the way acm makes it.
#[test]
fn every_plan_error_has_english() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let mut samples = vec![plan(&fx.paths, &r, "no-such-asset", true, None).unwrap_err()];
    // Already in the requested state.
    let nothing = r.assets.iter().find_map(|a| {
        let h = a
            .readers
            .iter()
            .find(|x| x.switchable && x.enabled == Some(true))?;
        match plan(&fx.paths, &r, &a.id, true, Some(h.harness)) {
            Err(e @ PlanError::Nothing(_)) => Some(e),
            _ => None,
        }
    });
    samples.extend(nothing);
    // Strata: refused.
    let strata = r.assets.iter().find_map(|a| {
        let h = a.readers.iter().find(|x| x.harness == HarnessId::Strata)?;
        let on = h.enabled != Some(true);
        match plan(&fx.paths, &r, &a.id, on, Some(h.harness)) {
            Err(e @ PlanError::Refused(_)) => Some(e),
            _ => None,
        }
    });
    samples.extend(strata);
    // A file acm cannot read: a write error.
    let file = fx.paths.copilot_settings();
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("\u{feff}{text}")).unwrap();
    let r2 = scan::scan(&fx.paths);
    samples.push(
        plan(
            &fx.paths,
            &r2,
            &find_id(&r2, Kind::Skill, "cop-only"),
            false,
            None,
        )
        .unwrap_err(),
    );

    let seen: BTreeSet<usize> = samples.iter().map(plan_index).collect();
    assert_eq!(seen, (0..4).collect(), "{samples:?}");
    let mut report = Report::default();
    for e in &samples {
        report.problem(&format!("{e:?}"), &e.problem());
    }
    report.assert_clean();
    let en: Vec<String> = samples
        .iter()
        .map(|e| e.problem().message().en().to_string())
        .collect();
    assert_eq!(en[0], "acm cannot find this asset. Reload the list.");
    assert_eq!(en[1], "Already enabled.");
    assert!(
        en[2].starts_with("acm cannot switch Strata yet"),
        "{}",
        en[2]
    );
    assert!(
        en[3].starts_with("Could not read ~/.copilot/settings.json (it cannot be read as JSON"),
        "{}",
        en[3]
    );
    // `Display` stays Japanese.
    assert_eq!(samples[1].to_string(), "すでに有効です。");
}

/// Every `EditError`, made by the editor itself, and the name of a path.
#[test]
fn every_edit_error_has_english() {
    let k = Seg::key;
    let mut samples = vec![Doc::parse("{").unwrap_err()];
    samples.push(Doc::parse("{}").unwrap().value_at(&[k("x")]).unwrap_err());
    let mut d = Doc::parse(r#"{"a":1}"#).unwrap();
    samples.push(d.set(&[k("a")], "x", &json!(3)).unwrap_err());
    samples.push(d.push(&[k("a")], &json!(3)).unwrap_err());
    let mut d = Doc::parse(r#"{"a":1,"a":2}"#).unwrap();
    samples.push(d.set(&[], "a", &json!(3)).unwrap_err());
    let mut top = Doc::parse("[1]").unwrap();
    samples.push(top.set(&[], "x", &json!(3)).unwrap_err());

    let seen: BTreeSet<usize> = samples.iter().map(edit_index).collect();
    assert_eq!(seen, (0..5).collect(), "{samples:?}");
    let mut report = Report::default();
    for e in &samples {
        report.text(&format!("{e:?}"), &e.text());
        assert_eq!(e.to_string(), e.text().ja(), "Display is the Japanese");
    }
    report.assert_clean();
    assert_eq!(samples[1].text().en(), "x was not found");
    assert_eq!(samples[3].text().en(), "a is not an array");
    assert_eq!(samples[4].text().en(), "a appears more than once");
    assert_eq!(samples[5].text().en(), "(top level) is not an object");
    assert_eq!(
        samples[5].to_string(),
        "(最上位) がオブジェクトではありません"
    );

    let label = path_label(&[k("a"), Seg::Index(2), k("b")]);
    assert_eq!((label.ja(), label.en()), ("a[2].b", "a[2].b"));
    let label = path_label(&[]);
    assert_eq!((label.ja(), label.en()), ("(最上位)", "(top level)"));
}

// ---- the fixture -------------------------------------------------------------------

/// Every plan of the fixture as it is, then after switching everything off
/// (the moved items, the ledger), has its English.
#[test]
fn every_plan_of_the_fixture_has_english() {
    let fx = fixture::build();
    let mut report = Report::default();
    let plans = walk(&fx.paths, &mut report);
    for p in &plans {
        check_title(p);
    }
    let seen_before = (
        report.titles,
        report.notes,
        report.skipped,
        report.summaries,
    );

    // Everything off, one asset at a time (what moves items aside and
    // writes the ledger), then the walk again (what puts them back).
    let ids: Vec<String> = scan::scan(&fx.paths)
        .assets
        .iter()
        .map(|a| a.id.clone())
        .collect();
    let mut applied = 0;
    for id in ids {
        let r = scan::scan(&fx.paths);
        if let Ok(p) = plan(&fx.paths, &r, &id, false, None)
            && p.commands.is_empty()
        {
            engine::apply(&fx.paths, &p, &Hooks::default())
                .unwrap_or_else(|e| panic!("apply {}: {e}", p.title.ja()));
            applied += 1;
        }
    }
    assert!(applied > 5, "{applied} applied");
    let plans = walk(&fx.paths, &mut report);
    for p in &plans {
        check_title(p);
    }
    report.assert_clean();

    // The walk saw each kind of sentence.
    assert!(seen_before.0 > 20, "titles {seen_before:?}");
    assert!(seen_before.1 > 0 && seen_before.2 > 0, "{seen_before:?}");
    assert!(
        report.summaries > seen_before.3,
        "the moved items have summaries"
    );
    assert!(report.reasons > 5, "{} reasons", report.reasons);
    for code in ["not_switchable", "nothing_to_do"] {
        assert!(report.codes.contains(code), "{code}: {:?}", report.codes);
    }
    // The ledger's summary counts in English (one entry or more).
    let ledger: Vec<&Text> = plans
        .iter()
        .flat_map(|p| p.changes.iter())
        .filter_map(|c| c.summary.as_ref())
        .filter(|s| s.ja().starts_with("台帳を更新します"))
        .collect();
    assert!(!ledger.is_empty(), "a plan updates the ledger");
    for s in ledger {
        let n: String = s.ja().chars().filter(char::is_ascii_digit).collect();
        let want = if n == "1" {
            "Updates the ledger (1 entry recorded)".to_string()
        } else {
            format!("Updates the ledger ({n} entries recorded)")
        };
        assert_eq!(s.en(), want, "{s:?}");
    }
}

/// A note of a value acm replaces, word for word.
#[test]
fn a_note_reads_in_english() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let id = find_id(&r, Kind::Skill, "real-skill");
    let p = plan(&fx.paths, &r, &id, false, Some(HarnessId::Claude)).unwrap();
    assert!(
        p.notes.iter().any(|n| n.en()
            == "In Claude Code, skillOverrides has “name-only” for “real-skill”. Disabling replaces it with “off”; enabling it again leaves the default (on)"),
        "{:?}",
        p.notes
    );
    assert_eq!(p.title.en(), "Disable “real-skill” in Claude Code");
}

/// Plugins switched by the official CLIs (stand-ins on a test `PATH`): the
/// note says who switches it and that the result is checked.
#[test]
fn plugin_plans_through_the_cli_have_english() {
    let fx = fixture::build();
    let stub = fx.home.join("stub-bin");
    let path = cli_stub::install(&stub);
    let paths = fx.paths.clone().with_cli_path(path);
    let mut report = Report::default();
    let plans = walk(&paths, &mut report);
    report.assert_clean();
    let cli: Vec<&Plan> = plans.iter().filter(|p| !p.commands.is_empty()).collect();
    assert!(!cli.is_empty(), "a plan runs a CLI");
    for p in cli {
        check_title(p);
        let h = p.commands[0].harness;
        let want = format!(
            "The official {} CLI switches it. acm does not write the settings file itself; it checks the result after the run",
            h.name()
        );
        assert!(p.notes.iter().any(|n| n.en() == want), "{:?}", p.notes);
        // The screen already says that it runs without a shell and that a
        // failed run is not undone: the note does not repeat it.
        for n in &p.notes {
            for word in ["shell", "undo", "backup", "Backups"] {
                assert!(!n.en().contains(word), "{n:?}");
            }
        }
    }
    // A reader acm refuses for a moved settings folder reads in English too
    // (only scanned and planned: no CLI runs).
    let moved = paths.clone().with_cli_moved("CLAUDE_CONFIG_DIR");
    let r = scan::scan(&moved);
    let mut report = Report::default();
    report.readers(&r);
    report.assert_clean();
    let why: Vec<&Text> = r
        .assets
        .iter()
        .flat_map(|a| a.readers.iter())
        .filter_map(|x| x.reason.as_ref())
        .filter(|w| w.en().contains("CLAUDE_CONFIG_DIR"))
        .collect();
    assert!(!why.is_empty(), "a reader names the variable");
    assert!(
        why[0]
            .en()
            .starts_with("The environment variable CLAUDE_CONFIG_DIR is set"),
        "{:?}",
        why[0]
    );
}

/// A write error inside a plan keeps its structure (not one sentence).
#[test]
fn a_write_error_keeps_its_lines() {
    let e = PlanError::from(WriteError::Stale("~/a".into()));
    let p = e.problem();
    assert_eq!(p.lines.len(), 1);
    assert!(p.state.is_some());
    assert_eq!(
        p.message().en(),
        "~/a changed after the plan was made. Check again."
    );
}
