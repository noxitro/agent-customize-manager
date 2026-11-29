//! What a plan (and the backup it leaves) is about, kept as a structure so
//! its title can be written in any language when it is shown.
//!
//! `manifest.json` keeps both: `subject` (this) and `title` (the Japanese
//! title, which older versions of acm require). Reading is lenient: a
//! `subject` that does not fit is ignored, and a backup written before
//! `subject` existed gets one from its title when the title has one of the
//! two shapes acm wrote ([`Subject::from_legacy_title`]).
//!
//! A restore of a restore does not nest its title: it counts (`depth`)
//! from the innermost switch (`バックアップから戻す(×2): …`).
//!
//! An update (P5) has a subject of its own ([`UpdateSubject`]) with what a
//! restore needs to undo it. Older versions of acm do not know it: they
//! read such a backup by its Japanese title. The restore of an update keeps
//! the update in `update_base` and writes its Japanese title as
//! `legacy_title` too, which is what older versions show.
//!
//! A marketplace's command (stage M) has one too ([`MarketSubject`]); acm
//! does not restore its backup, and older versions read it by its title.

use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};

use crate::market::manage::{MarketAction, Readd};
use crate::market::model::MarketSourceKind;
use crate::model::{HarnessId, UpdateMethod};
use crate::text::{self, Sep, Text};

/// A switch: an asset turned on or off in some harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleSubject {
    pub asset_name: String,
    pub harnesses: Vec<HarnessId>,
    pub enabled: bool,
}

/// The lock file's values an update changed (`skills.<key>`), as they were
/// before it, so that a restore puts back those values only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockUndo {
    /// The lock file.
    pub file: PathBuf,
    /// The key under `skills`, in its own case.
    pub key: String,
    pub skill_folder_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// `commit`, which the update removed (when there was one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The key right before `commit` in the entry (to put it back in its
    /// place); `None` when `commit` came first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_after: Option<String>,
    /// The entry's text as it was in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// What a git update moved (`git merge --ff-only`), for its undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitUndo {
    pub toplevel: PathBuf,
    pub git_dir: PathBuf,
    pub branch: String,
    pub remote: String,
    /// The remote's host only.
    pub host: String,
    /// The commit before the update, and the one after.
    pub from: String,
    pub to: String,
}

/// An update of one asset (P5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSubject {
    pub asset_name: String,
    pub method: UpdateMethod,
    /// The version before and after (7-digit hashes or versions).
    pub from: String,
    pub to: String,
    /// Where it came from (`owner/repo`, a host, `name@marketplace`).
    #[serde(default)]
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<LockUndo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitUndo>,
    /// Folders the update made (deepest last).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_dirs: Vec<PathBuf>,
    /// The folders the update was allowed to make folders in
    /// (`Plan::dir_roots`); a restore declares them again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dir_roots: Vec<PathBuf>,
    /// The ids of the assets the update changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<String>,
}

impl UpdateSubject {
    pub fn title(&self) -> Text {
        match self.method {
            UpdateMethod::Git => crate::text!(
                "「{name}」のリポジトリを git で更新する",
                "Update the repository of “{name}” with git",
                name = self.asset_name,
            ),
            _ => crate::text!(
                "「{name}」を更新する",
                "Update “{name}”",
                name = self.asset_name,
            ),
        }
    }
}

/// A marketplace added, removed, or a list asked for, by a harness's
/// official CLI (stage M). acm does not restore its backup; older versions
/// of acm do not know it, read the backup by its Japanese title and find
/// nothing to restore (no entries).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketSubject {
    pub harness: HarnessId,
    pub action: MarketAction,
    /// Not known before the run for a remote source. Never translated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The source's kind (none for a list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<MarketSourceKind>,
    /// The source for the person: the URL masked, a path in the `~` form
    /// with user folder names hidden. Never translated.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_shown: String,
    /// A removal: how to add it again, only from a source that passed the
    /// input check ([`Readd`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readd: Option<Readd>,
    /// Copilot's `--force`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
    /// The plugins the removal takes along (`name@marketplace`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
}

impl MarketSubject {
    pub fn title(&self) -> Text {
        let harness = self.harness;
        match (self.action, &self.name) {
            (MarketAction::Add, Some(name)) => crate::text!(
                "{harness} に marketplace「{name}」を追加する",
                "Add the marketplace “{name}” to {harness}",
                harness = harness,
                name = name,
            ),
            (MarketAction::Add, None) => crate::text!(
                "{harness} に marketplace({source})を追加する",
                "Add a marketplace ({source}) to {harness}",
                harness = harness,
                source = self.source_shown,
            ),
            (MarketAction::Remove, Some(name)) if self.force => crate::text!(
                "{harness} から marketplace「{name}」をプラグインごと削除する",
                "Remove the marketplace “{name}” and its plugins from {harness}",
                harness = harness,
                name = name,
            ),
            (MarketAction::Remove, Some(name)) => crate::text!(
                "{harness} から marketplace「{name}」を削除する",
                "Remove the marketplace “{name}” from {harness}",
                harness = harness,
                name = name,
            ),
            (MarketAction::Remove, None) => crate::text!(
                "{harness} から marketplace を削除する",
                "Remove a marketplace from {harness}",
                harness = harness,
            ),
            (MarketAction::List, _) => crate::text!(
                "{harness} に marketplace の一覧を問い合わせる",
                "Ask {harness} for its list of marketplaces",
                harness = harness,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Subject {
    Toggle(ToggleSubject),
    #[serde(rename_all = "camelCase")]
    Restore {
        /// The backup that is put back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of_id: Option<String>,
        /// The innermost switch, when it is known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<ToggleSubject>,
        /// How many restores deep (1 or more).
        #[serde(default = "one")]
        depth: u32,
        /// The title of what is put back, when `base` is not known (and,
        /// for older versions of acm, the Japanese title of `update_base`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        legacy_title: Option<String>,
        /// The innermost update, when what is put back is one (P5).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update_base: Option<UpdateSubject>,
    },
    /// An update (P5).
    Update(UpdateSubject),
    /// A marketplace's command (stage M).
    Market(MarketSubject),
}

fn one() -> u32 {
    1
}

/// `バックアップから戻す: `: the start of a restore's title.
const RESTORE_PREFIX: &str = "バックアップから戻す: "; // i18n-allow: 古い題名を読む
/// `バックアップから戻す(×n): `: the same, `n` restores deep.
const RESTORE_COUNT_START: &str = "バックアップから戻す(×"; // i18n-allow: 古い題名を読む
const RESTORE_COUNT_END: &str = "): ";
const ON_SUFFIX: &str = " で有効にする"; // i18n-allow: 古い題名を読む
const OFF_SUFFIX: &str = " で無効にする"; // i18n-allow: 古い題名を読む

impl ToggleSubject {
    pub fn title(&self) -> Text {
        let who = text::list(&self.harnesses, Sep::Dot);
        if self.enabled {
            crate::text!(
                "「{name}」を {who} で有効にする",
                "Enable “{name}” in {who}",
                name = self.asset_name,
                who = who,
            )
        } else {
            crate::text!(
                "「{name}」を {who} で無効にする",
                "Disable “{name}” in {who}",
                name = self.asset_name,
                who = who,
            )
        }
    }

    /// `「{name}」を {who} で{有効|無効}にする`, the title acm wrote for a
    /// switch (with the harnesses' names, joined with `・`).
    fn from_legacy_title(t: &str) -> Option<ToggleSubject> {
        let (rest, enabled) = if let Some(r) = t.strip_suffix(ON_SUFFIX) {
            (r, true)
        } else {
            (t.strip_suffix(OFF_SUFFIX)?, false)
        };
        // From the right: a name may hold `」を ` itself.
        let (left, who) = rest.rsplit_once("」を ")?; // i18n-allow: 古い題名を読む
        let name = left.strip_prefix('「')?; // i18n-allow: 古い題名を読む
        if name.is_empty() {
            return None;
        }
        let harnesses = who
            .split('・') // i18n-allow: 古い題名を読む
            .map(|w| HarnessId::ALL.into_iter().find(|h| h.name() == w))
            .collect::<Option<Vec<_>>>()?;
        Some(ToggleSubject {
            asset_name: name.to_string(),
            harnesses,
            enabled,
        })
    }
}

impl Subject {
    /// The title in both languages.
    pub fn title(&self) -> Text {
        match self {
            Subject::Toggle(t) => t.title(),
            Subject::Update(u) => u.title(),
            Subject::Market(m) => m.title(),
            Subject::Restore {
                base,
                depth,
                legacy_title,
                update_base,
                ..
            } => {
                let inner = match (base, update_base, legacy_title) {
                    (Some(b), _, _) => b.title(),
                    // The undo of a git update has a title of its own.
                    (None, Some(u), _) if u.method == UpdateMethod::Git && *depth <= 1 => {
                        return crate::text!(
                            "「{name}」の git の更新を取り消す",
                            "Undo the git update of “{name}”",
                            name = u.asset_name,
                        );
                    }
                    (None, Some(u), _) => u.title(),
                    // The old title is shown as it was written.
                    (None, None, Some(t)) => Text::verbatim(t.as_str()),
                    (None, None, None) => {
                        return crate::text!("バックアップから戻す", "Restore from backup");
                    }
                };
                if *depth <= 1 {
                    crate::text!(
                        "バックアップから戻す: {inner}",
                        "Restore from backup: {inner}",
                        inner = inner,
                    )
                } else {
                    crate::text!(
                        "バックアップから戻す(×{depth}): {inner}",
                        "Restore from backup (×{depth}): {inner}",
                        depth = *depth,
                        inner = inner,
                    )
                }
            }
        }
    }

    /// The subject of a plan that restores backup `of_id`, made from that
    /// backup's subject (or, when it has none, its title `src_title`).
    pub fn restore_of(of_id: &str, src: Option<&Subject>, src_title: &str) -> Subject {
        let of_id = Some(of_id.to_string());
        match src {
            Some(Subject::Toggle(t)) => Subject::Restore {
                of_id,
                base: Some(t.clone()),
                depth: 1,
                legacy_title: None,
                update_base: None,
            },
            // Older versions read `legacy_title` (they skip `updateBase`).
            Some(Subject::Update(u)) => Subject::Restore {
                of_id,
                base: None,
                depth: 1,
                legacy_title: Some(u.title().ja().to_string()),
                update_base: Some(u.clone()),
            },
            Some(Subject::Restore {
                base,
                depth,
                legacy_title,
                update_base,
                ..
            }) => Subject::Restore {
                of_id,
                base: base.clone(),
                depth: (*depth).max(1).saturating_add(1),
                legacy_title: legacy_title.clone(),
                update_base: update_base.clone(),
            },
            // acm does not restore a marketplace's backup (its plan is
            // refused before); its title, as for an unknown subject.
            Some(Subject::Market(m)) => Subject::Restore {
                of_id,
                base: None,
                depth: 1,
                legacy_title: Some(m.title().ja().to_string()),
                update_base: None,
            },
            None => Subject::Restore {
                of_id,
                base: None,
                depth: 1,
                legacy_title: Some(src_title.to_string()),
                update_base: None,
            },
        }
    }

    /// A subject from a title written before subjects were kept. `None`
    /// when the title has neither shape (it is then shown as it is).
    ///
    /// 1. `バックアップから戻す: ` (or `バックアップから戻す(×n): `) is taken
    ///    off the front as often as it is there, adding 1 (or `n`) to the
    ///    depth each time;
    /// 2. what is left must be a switch's title (see
    ///    `ToggleSubject::from_legacy_title`), with harness names acm knows.
    ///
    /// A restore whose inner title is not a switch's keeps that title as it
    /// is (`legacy_title`), so the restore of it does not nest.
    pub fn from_legacy_title(t: &str) -> Option<Subject> {
        let mut rest = t;
        let mut depth: u32 = 0;
        loop {
            if let Some(r) = rest.strip_prefix(RESTORE_PREFIX) {
                rest = r;
                depth = depth.saturating_add(1);
                continue;
            }
            if let Some(r) = rest.strip_prefix(RESTORE_COUNT_START)
                && let Some((n, r)) = r.split_once(RESTORE_COUNT_END)
                && !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && let Ok(n) = n.parse::<u32>()
                && n >= 1
            {
                rest = r;
                depth = depth.saturating_add(n);
                continue;
            }
            break;
        }
        let base = ToggleSubject::from_legacy_title(rest);
        if depth == 0 {
            return base.map(Subject::Toggle);
        }
        Some(Subject::Restore {
            of_id: None,
            legacy_title: base.is_none().then(|| rest.to_string()),
            base,
            depth,
            update_base: None,
        })
    }
}

/// `deserialize_with` for `manifest.json`'s `subject`: a value that is not
/// a subject this version knows (another `type`, a broken one) is `None`,
/// so the backup still shows up in the list.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Subject>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

/// The title of a backup: from its subject, else from its stored title
/// when that has a known shape, else the stored title as it is.
pub fn title_for(subject: Option<&Subject>, stored_title: &str) -> Text {
    if let Some(s) = subject {
        return s.title();
    }
    match Subject::from_legacy_title(stored_title) {
        Some(s) => s.title(),
        None => Text::verbatim(stored_title),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toggle(name: &str, harnesses: &[HarnessId], enabled: bool) -> ToggleSubject {
        ToggleSubject {
            asset_name: name.into(),
            harnesses: harnesses.to_vec(),
            enabled,
        }
    }

    fn restore(base: Option<ToggleSubject>, depth: u32, legacy: Option<&str>) -> Subject {
        Subject::Restore {
            of_id: None,
            base,
            depth,
            legacy_title: legacy.map(str::to_string),
            update_base: None,
        }
    }

    fn update(name: &str, method: UpdateMethod) -> UpdateSubject {
        UpdateSubject {
            asset_name: name.into(),
            method,
            from: "1111111".into(),
            to: "2222222".into(),
            origin: "owner/repo".into(),
            lock: None,
            git: None,
            created_dirs: Vec::new(),
            dir_roots: vec![PathBuf::from("C:/h/.agents/skills/x")],
            assets: Vec::new(),
        }
    }

    #[test]
    fn update_titles_in_both_languages() {
        let lock = Subject::Update(update("pdf", UpdateMethod::SkillLock));
        assert_eq!(lock.title().ja(), "「pdf」を更新する");
        assert_eq!(lock.title().en(), "Update “pdf”");
        let plugin = Subject::Update(update("p", UpdateMethod::ClaudePlugin));
        assert_eq!(plugin.title().en(), "Update “p”");
        let git = Subject::Update(update("g", UpdateMethod::Git));
        assert_eq!(git.title().ja(), "「g」のリポジトリを git で更新する");
        assert_eq!(git.title().en(), "Update the repository of “g” with git");
        // Restores of updates: counted, the git one undoes.
        let r = Subject::restore_of("id1", Some(&lock), "ignored");
        assert_eq!(r.title().ja(), "バックアップから戻す: 「pdf」を更新する");
        assert_eq!(r.title().en(), "Restore from backup: Update “pdf”");
        let rr = Subject::restore_of("id2", Some(&r), "ignored");
        assert_eq!(
            rr.title().ja(),
            "バックアップから戻す(×2): 「pdf」を更新する"
        );
        assert_eq!(rr.title().en(), "Restore from backup (×2): Update “pdf”");
        let Subject::Restore { update_base, .. } = &rr else {
            panic!("{rr:?}");
        };
        assert_eq!(
            update_base.as_ref().map(|u| u.asset_name.as_str()),
            Some("pdf")
        );
        let undo = Subject::restore_of("id3", Some(&git), "ignored");
        assert_eq!(undo.title().ja(), "「g」の git の更新を取り消す");
        assert_eq!(undo.title().en(), "Undo the git update of “g”");
        // For older versions, the restore carries the Japanese title.
        let Subject::Restore { legacy_title, .. } = &undo else {
            panic!("{undo:?}");
        };
        assert_eq!(
            legacy_title.as_deref(),
            Some("「g」のリポジトリを git で更新する")
        );
        // Update titles are not read back from text (every update has a
        // subject).
        assert_eq!(Subject::from_legacy_title(lock.title().ja()), None);
    }

    fn market(action: MarketAction, name: Option<&str>, force: bool) -> MarketSubject {
        MarketSubject {
            harness: HarnessId::Claude,
            action,
            name: name.map(str::to_string),
            source_kind: Some(MarketSourceKind::Github),
            source_shown: "owner/repo".into(),
            readd: None,
            force,
            removed: Vec::new(),
        }
    }

    /// The titles of a marketplace's command (stage M), in both languages.
    #[test]
    fn market_titles_in_both_languages() {
        let t = |s: MarketSubject| {
            let t = Subject::Market(s).title();
            (t.ja().to_string(), t.en().to_string())
        };
        assert_eq!(
            t(market(MarketAction::Add, Some("tools"), false)),
            (
                "Claude Code に marketplace「tools」を追加する".into(),
                "Add the marketplace “tools” to Claude Code".into()
            )
        );
        assert_eq!(
            t(market(MarketAction::Add, None, false)),
            (
                "Claude Code に marketplace(owner/repo)を追加する".into(),
                "Add a marketplace (owner/repo) to Claude Code".into()
            )
        );
        assert_eq!(
            t(market(MarketAction::Remove, Some("tools"), false)).1,
            "Remove the marketplace “tools” from Claude Code"
        );
        let mut force = market(MarketAction::Remove, Some("tools"), true);
        force.harness = HarnessId::Copilot;
        assert_eq!(
            t(force),
            (
                "Copilot から marketplace「tools」をプラグインごと削除する".into(),
                "Remove the marketplace “tools” and its plugins from Copilot".into()
            )
        );
        let mut list = market(MarketAction::List, None, false);
        list.harness = HarnessId::Copilot;
        assert_eq!(t(list).1, "Ask Copilot for its list of marketplaces");
        // Not read back from a title: every marketplace's backup has its
        // subject; a restore of one keeps its Japanese title only.
        let s = Subject::Market(market(MarketAction::Remove, Some("tools"), false));
        assert_eq!(Subject::from_legacy_title(s.title().ja()), None);
        let r = Subject::restore_of("id1", Some(&s), "ignored");
        assert_eq!(
            r.title().ja(),
            "バックアップから戻す: Claude Code から marketplace「tools」を削除する"
        );
    }

    #[test]
    fn market_subjects_serialise() {
        let mut s = market(MarketAction::Remove, Some("tools"), true);
        s.removed = vec!["p@tools".into()];
        let v = serde_json::to_value(Subject::Market(s.clone())).unwrap();
        assert_eq!(v["type"], "market");
        assert_eq!(v["harness"], "claude");
        assert_eq!(v["action"], "remove");
        assert_eq!(v["sourceKind"], "github");
        assert_eq!(v["sourceShown"], "owner/repo");
        assert_eq!(v["force"], true);
        assert_eq!(v["removed"], serde_json::json!(["p@tools"]));
        assert!(v.get("readd").is_none(), "{v}");
        let back: Subject = serde_json::from_value(v).unwrap();
        assert_eq!(back, Subject::Market(s));
        // A list: no source, no name.
        let v = serde_json::to_value(Subject::Market(MarketSubject {
            source_kind: None,
            source_shown: String::new(),
            ..market(MarketAction::List, None, false)
        }))
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "market", "harness": "claude", "action": "list"})
        );
    }

    #[test]
    fn update_subjects_serialise() {
        let mut u = update("pdf", UpdateMethod::SkillLock);
        u.lock = Some(LockUndo {
            file: PathBuf::from("C:/h/.agents/.skill-lock.json"),
            key: "pdf".into(),
            skill_folder_hash: "a".repeat(40),
            updated_at: Some("2026-01-01T00:00:00.000Z".into()),
            commit: None,
            commit_after: None,
            entry: None,
        });
        let s = Subject::Update(u);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["type"], "update");
        assert_eq!(v["method"], "skillLock");
        assert_eq!(v["assetName"], "pdf");
        assert_eq!(v["lock"]["skillFolderHash"], "a".repeat(40));
        assert!(v.get("git").is_none() && v.get("createdDirs").is_none());
        let back: Subject = serde_json::from_value(v).unwrap();
        assert_eq!(back, s);
        let r = Subject::restore_of("20261127-101500-1a2b3c", Some(&s), "");
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["type"], "restore");
        assert_eq!(v["updateBase"]["method"], "skillLock");
        assert_eq!(v["legacyTitle"], "「pdf」を更新する");
        assert_eq!(serde_json::from_value::<Subject>(v).unwrap(), r);
    }

    /// Titles as acm wrote them (the two shapes have not changed since the
    /// switches came in), and what they are read as.
    #[test]
    fn legacy_titles_are_read() {
        use HarnessId::*;
        let x_off = toggle("x", &[Codex], false);
        let cases: Vec<(&str, Option<Subject>)> = vec![
            (
                "「e2e-skill」を Claude Code で無効にする",
                Some(Subject::Toggle(toggle("e2e-skill", &[Claude], false))),
            ),
            (
                "「a」を b」を Copilot・OpenCode で有効にする",
                Some(Subject::Toggle(toggle(
                    "a」を b",
                    &[Copilot, Opencode],
                    true,
                ))),
            ),
            (
                "バックアップから戻す: 「x」を Codex で無効にする",
                Some(restore(Some(x_off.clone()), 1, None)),
            ),
            (
                "バックアップから戻す: バックアップから戻す: 「x」を Codex で無効にする",
                Some(restore(Some(x_off.clone()), 2, None)),
            ),
            // The count of a restore title adds its own depth.
            (
                "バックアップから戻す(×2): 「x」を Codex で無効にする",
                Some(restore(Some(x_off.clone()), 2, None)),
            ),
            (
                "バックアップから戻す: バックアップから戻す(×3): 「x」を Codex で無効にする",
                Some(restore(Some(x_off.clone()), 4, None)),
            ),
            // A restore of something that is not a switch keeps its title.
            (
                "バックアップから戻す: 何か",
                Some(restore(None, 1, Some("何か"))),
            ),
            (
                "バックアップから戻す: バックアップから戻す: 何か",
                Some(restore(None, 2, Some("何か"))),
            ),
            ("「x」を Claude Code・Foo で無効にする", None),
            ("「x」をClaude Code で無効にする", None),
            ("「x」を Claude Code で消す", None),
            ("x」を Claude Code で無効にする", None),
            ("「」を Claude Code で無効にする", None),
            ("何か", None),
            ("", None),
        ];
        for (title, want) in cases {
            assert_eq!(Subject::from_legacy_title(title), want, "{title}");
        }
    }

    #[test]
    fn titles_in_both_languages() {
        use HarnessId::*;
        let t = Subject::Toggle(toggle("e2e-skill", &[Claude, Copilot], false)).title();
        assert_eq!(t.ja(), "「e2e-skill」を Claude Code・Copilot で無効にする");
        assert_eq!(t.en(), "Disable “e2e-skill” in Claude Code, Copilot");
        let on = toggle("p", &[Codex], true);
        assert_eq!(
            Subject::Toggle(on.clone()).title().en(),
            "Enable “p” in Codex"
        );
        let t = restore(Some(on.clone()), 1, None).title();
        assert_eq!(t.ja(), "バックアップから戻す: 「p」を Codex で有効にする");
        assert_eq!(t.en(), "Restore from backup: Enable “p” in Codex");
        let t = restore(Some(on), 2, None).title();
        assert_eq!(
            t.ja(),
            "バックアップから戻す(×2): 「p」を Codex で有効にする"
        );
        assert_eq!(t.en(), "Restore from backup (×2): Enable “p” in Codex");
        let t = restore(None, 1, Some("何か")).title();
        assert_eq!(t.ja(), "バックアップから戻す: 何か");
        assert_eq!(t.en(), "Restore from backup: 何か");
        let t = restore(None, 3, Some("何か")).title();
        assert_eq!(t.ja(), "バックアップから戻す(×3): 何か");
    }

    /// Every title acm writes reads back as the same subject.
    #[test]
    fn written_titles_read_back() {
        use HarnessId::*;
        let base = toggle("a」を b", &[Claude, Opencode, Strata], true);
        for s in [
            Subject::Toggle(base.clone()),
            restore(Some(base.clone()), 1, None),
            restore(Some(base.clone()), 5, None),
            restore(None, 1, Some("何か")),
            restore(None, 2, Some("何か")),
        ] {
            assert_eq!(Subject::from_legacy_title(s.title().ja()), Some(s.clone()));
        }
    }

    #[test]
    fn restores_count_instead_of_nesting() {
        use HarnessId::*;
        let base = toggle("x", &[Claude], false);
        let first = Subject::restore_of("id1", Some(&Subject::Toggle(base.clone())), "ignored");
        assert_eq!(
            first,
            Subject::Restore {
                of_id: Some("id1".into()),
                base: Some(base.clone()),
                depth: 1,
                legacy_title: None,
                update_base: None,
            }
        );
        let second = Subject::restore_of("id2", Some(&first), "ignored");
        assert_eq!(
            second.title().ja(),
            "バックアップから戻す(×2): 「x」を Claude Code で無効にする"
        );
        let unknown = Subject::restore_of("id3", None, "何か");
        assert_eq!(unknown.title().ja(), "バックアップから戻す: 何か");
        let again = Subject::restore_of("id4", Some(&unknown), "ignored");
        assert_eq!(again.title().ja(), "バックアップから戻す(×2): 何か");
    }

    #[test]
    fn serialised_shape() {
        use HarnessId::*;
        let s = Subject::Toggle(toggle("x", &[Claude, Codex], false));
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"type": "toggle", "assetName": "x", "harnesses": ["claude", "codex"], "enabled": false})
        );
        let r = Subject::restore_of("20261127-101500-1a2b3c", Some(&s), "");
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["type"], "restore");
        assert_eq!(v["ofId"], "20261127-101500-1a2b3c");
        assert_eq!(v["depth"], 1);
        assert_eq!(v["base"]["assetName"], "x");
        assert!(v.get("legacyTitle").is_none());
        let back: Subject = serde_json::from_value(v).unwrap();
        assert_eq!(back, r);
        // `depth` defaults to 1.
        let r: Subject =
            serde_json::from_value(serde_json::json!({"type": "restore", "legacyTitle": "t"}))
                .unwrap();
        assert_eq!(r, restore(None, 1, Some("t")));
    }

    #[derive(Debug, Deserialize)]
    struct Holder {
        #[serde(default, deserialize_with = "lenient")]
        subject: Option<Subject>,
    }

    #[test]
    fn unknown_subjects_are_ignored() {
        let read = |j: &str| serde_json::from_str::<Holder>(j).unwrap().subject;
        assert_eq!(read("{}"), None);
        assert_eq!(read(r#"{"subject": null}"#), None);
        assert_eq!(read(r#"{"subject": {"type": "future", "x": 1}}"#), None);
        assert_eq!(read(r#"{"subject": {"type": "toggle"}}"#), None);
        assert_eq!(read(r#"{"subject": "text"}"#), None);
        assert_eq!(
            read(
                r#"{"subject": {"type": "toggle", "assetName": "x", "harnesses": ["claude"], "enabled": true}}"#
            ),
            Some(Subject::Toggle(toggle("x", &[HarnessId::Claude], true)))
        );
    }

    #[test]
    fn title_for_falls_back_in_order() {
        let s = Subject::Toggle(toggle("x", &[HarnessId::Codex], true));
        assert_eq!(title_for(Some(&s), "stored").en(), "Enable “x” in Codex");
        assert_eq!(
            title_for(None, "「x」を Codex で有効にする").en(),
            "Enable “x” in Codex"
        );
        let t = title_for(None, "手で書いた題名");
        assert_eq!((t.ja(), t.en()), ("手で書いた題名", "手で書いた題名"));
    }
}
