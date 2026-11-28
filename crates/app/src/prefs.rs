//! `~/.acm/prefs.json`: what the screen remembers between runs (the
//! language, the kind tab, the sort orders and whether the single-key
//! shortcuts work).
//!
//! ```json
//! {"version":1,"lang":"en","kind":"mcp","sort":"name","marketKind":"plugin","marketSort":{"plugin":"installs","mcp":"name"},"shortcuts":false}
//! ```
//!
//! Every value is one of a fixed set ([`Prefs`]): no free text, so a value
//! is safe to put into the page and holds no secret. Reading is lenient:
//! a missing, broken or oversized file gives the defaults, and a value
//! that does not fit is dropped on its own. Keys this version does not
//! know are kept ([`PrefsFile::extra`]) so they are written back as they
//! were (a newer acm may have added them). Reading never creates a folder.
//!
//! The screen changes them with `PATCH /api/prefs` ([`parse_patch`],
//! [`Prefs::apply`], [`save`]). Changes are strict where reading is
//! lenient: a key or a value this version does not know refuses the whole
//! change. Only the typed preferences ever go to the screen (the API and
//! the page's `<meta name="acm-prefs">`); [`PrefsFile::extra`] stays in the
//! file.

use acm_core::fsutil;
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::text::Lang;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Largest `prefs.json` that is read.
pub const MAX_PREFS_BYTES: u64 = 64 * 1024;

/// Largest body of `PATCH /api/prefs`.
pub const MAX_PATCH_BYTES: usize = 4 * 1024;

/// `version` of the file.
pub const VERSION: u32 = 1;

/// The kind tab of the asset list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    Skill,
    Mcp,
    Agent,
    Command,
    Plugin,
}

/// The sort order of the asset list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListSort {
    Updated,
    State,
    Name,
}

/// The kind tab of Browse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarketKind {
    Mcp,
    Plugin,
    Skill,
}

/// Sort orders Browse offers for MCP servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpSort {
    Name,
    Updated,
}

/// Sort orders Browse offers for plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSort {
    Name,
    Updated,
    Installs,
}

/// Sort orders Browse offers for skills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillSort {
    Name,
}

/// Browse's sort order, per kind (each kind offers its own orders).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketSorts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillSort>,
}

/// What was saved; `None` is "not saved" (the screen's default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ListKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<ListSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market_kind: Option<MarketKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market_sort: Option<MarketSorts>,
    /// Whether the single-key shortcuts (`/`, the digits, `R`) work; not
    /// saved is on. The way to turn them off (WCAG 2.1.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<bool>,
}

/// The file: the preferences and the keys this version does not know.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrefsFile {
    pub prefs: Prefs,
    /// Unknown keys, written back as they are. Never sent to the screen.
    pub extra: Map<String, Value>,
}

/// Reads `~/.acm/prefs.json` (see the module docs). Creates nothing.
pub fn load(paths: &Paths) -> PrefsFile {
    match SafeFs::new(paths).read_all(&paths.prefs_json(), MAX_PREFS_BYTES) {
        Ok(bytes) => parse(&bytes),
        Err(_) => PrefsFile::default(),
    }
}

/// The preferences in `bytes` (a JSON object; anything else is empty).
pub fn parse(bytes: &[u8]) -> PrefsFile {
    let Ok(Value::Object(mut m)) = serde_json::from_slice::<Value>(bytes) else {
        return PrefsFile::default();
    };
    m.shift_remove("version");
    let prefs = Prefs {
        lang: take(&mut m, "lang"),
        kind: take(&mut m, "kind"),
        sort: take(&mut m, "sort"),
        market_kind: take(&mut m, "marketKind"),
        market_sort: m.shift_remove("marketSort").and_then(market_sorts),
        shortcuts: take(&mut m, "shortcuts"),
    };
    PrefsFile { prefs, extra: m }
}

/// The value at `key`, taken out of `m`; `None` when it does not fit.
fn take<T: DeserializeOwned>(m: &mut Map<String, Value>, key: &str) -> Option<T> {
    m.shift_remove(key)
        .and_then(|v| serde_json::from_value(v).ok())
}

/// Each kind's order on its own: an order the kind does not offer is
/// dropped, the others stay.
fn market_sorts(v: Value) -> Option<MarketSorts> {
    let Value::Object(mut m) = v else {
        return None;
    };
    let s = MarketSorts {
        mcp: take(&mut m, "mcp"),
        plugin: take(&mut m, "plugin"),
        skill: take(&mut m, "skill"),
    };
    (s != MarketSorts::default()).then_some(s)
}

impl PrefsFile {
    /// The file's contents: `version`, the preferences, then the unknown
    /// keys as they were (in their order).
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("version".into(), VERSION.into());
        if let Ok(Value::Object(p)) = serde_json::to_value(self.prefs) {
            m.extend(p);
        }
        for (k, v) in &self.extra {
            m.entry(k.clone()).or_insert_with(|| v.clone());
        }
        Value::Object(m)
    }
}

/// Writes `~/.acm/prefs.json` ([`PrefsFile::to_json`]), creating `~/.acm`
/// when it is missing. A reader sees the old file or the new one, never
/// half of it ([`fsutil::write_atomic`]).
pub fn save(paths: &Paths, f: &PrefsFile) -> std::io::Result<()> {
    paths.ensure_state_dir()?;
    let bytes = serde_json::to_vec(&f.to_json()).map_err(std::io::Error::other)?;
    fsutil::write_atomic(&paths.prefs_json(), &bytes)
}

/// What a change does to one key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Change<T> {
    /// The key was not sent: it stays as it is.
    #[default]
    Keep,
    /// `null`: the key is removed (back to the screen's default).
    Remove,
    /// A new value.
    Set(T),
}

impl<T> Change<T> {
    fn apply_to(self, slot: &mut Option<T>) {
        match self {
            Change::Keep => {}
            Change::Remove => *slot = None,
            Change::Set(v) => *slot = Some(v),
        }
    }
}

/// Browse's sort orders in a change, kind by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SortsPatch {
    pub mcp: Change<McpSort>,
    pub plugin: Change<PluginSort>,
    pub skill: Change<SkillSort>,
}

/// A change the screen sends (`PATCH /api/prefs`). Keys that were not
/// sent stay as they are, so two tabs that change different keys do not
/// undo each other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Patch {
    pub lang: Change<Lang>,
    pub kind: Change<ListKind>,
    pub sort: Change<ListSort>,
    pub market_kind: Change<MarketKind>,
    /// [`Change::Set`] merges kind by kind; [`Change::Remove`] drops every
    /// kind's order.
    pub market_sort: Change<SortsPatch>,
    pub shortcuts: Change<bool>,
}

/// The change in `v` (a JSON object of known keys; `null` removes a key).
/// `None` when anything in it is unknown or does not fit: another key, a
/// value outside the key's set (`shortcuts` takes `true` or `false` only),
/// an order the kind does not offer (a skill's `installs`), or not an
/// object.
pub fn parse_patch(v: &Value) -> Option<Patch> {
    let mut p = Patch::default();
    for (k, v) in v.as_object()? {
        match k.as_str() {
            "lang" => p.lang = change(v)?,
            "kind" => p.kind = change(v)?,
            "sort" => p.sort = change(v)?,
            "marketKind" => p.market_kind = change(v)?,
            "marketSort" => {
                p.market_sort = match v {
                    Value::Null => Change::Remove,
                    Value::Object(m) => Change::Set(sorts_patch(m)?),
                    _ => return None,
                }
            }
            "shortcuts" => p.shortcuts = change(v)?,
            _ => return None,
        }
    }
    Some(p)
}

fn change<T: DeserializeOwned>(v: &Value) -> Option<Change<T>> {
    if v.is_null() {
        return Some(Change::Remove);
    }
    serde_json::from_value(v.clone()).ok().map(Change::Set)
}

fn sorts_patch(m: &Map<String, Value>) -> Option<SortsPatch> {
    let mut s = SortsPatch::default();
    for (k, v) in m {
        match k.as_str() {
            "mcp" => s.mcp = change(v)?,
            "plugin" => s.plugin = change(v)?,
            "skill" => s.skill = change(v)?,
            _ => return None,
        }
    }
    Some(s)
}

impl Prefs {
    /// These preferences with `p` applied.
    pub fn apply(&mut self, p: &Patch) {
        p.lang.apply_to(&mut self.lang);
        p.kind.apply_to(&mut self.kind);
        p.sort.apply_to(&mut self.sort);
        p.market_kind.apply_to(&mut self.market_kind);
        p.shortcuts.apply_to(&mut self.shortcuts);
        match p.market_sort {
            Change::Keep => {}
            Change::Remove => self.market_sort = None,
            Change::Set(s) => {
                let mut m = self.market_sort.unwrap_or_default();
                s.mcp.apply_to(&mut m.mcp);
                s.plugin.apply_to(&mut m.plugin);
                s.skill.apply_to(&mut m.skill);
                self.market_sort = (m != MarketSorts::default()).then_some(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_the_defaults_and_creates_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path().join("home"));
        assert_eq!(load(&paths), PrefsFile::default());
        assert!(!tmp.path().join("home").exists());
    }

    #[test]
    fn saved_values_are_read() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        std::fs::write(
            paths.prefs_json(),
            r#"{"version":1,"lang":"en","kind":"mcp","sort":"name","marketKind":"plugin","marketSort":{"plugin":"installs","mcp":"name"},"shortcuts":false}"#,
        )
        .unwrap();
        let f = load(&paths);
        assert_eq!(
            f.prefs,
            Prefs {
                lang: Some(Lang::En),
                kind: Some(ListKind::Mcp),
                sort: Some(ListSort::Name),
                market_kind: Some(MarketKind::Plugin),
                market_sort: Some(MarketSorts {
                    mcp: Some(McpSort::Name),
                    plugin: Some(PluginSort::Installs),
                    skill: None,
                }),
                shortcuts: Some(false),
            }
        );
        assert!(f.extra.is_empty());
        // Saved keys only, in the file's names.
        assert_eq!(
            serde_json::to_value(f.prefs).unwrap(),
            serde_json::json!({"lang":"en","kind":"mcp","sort":"name","marketKind":"plugin","marketSort":{"mcp":"name","plugin":"installs"},"shortcuts":false})
        );
    }

    #[test]
    fn values_that_do_not_fit_are_dropped_one_by_one() {
        let f = parse(
            br#"{"lang":"<script>","kind":"skill","sort":7,"marketKind":"tools","marketSort":{"skill":"installs","mcp":"updated"},"shortcuts":"off"}"#,
        );
        assert_eq!(
            f.prefs,
            Prefs {
                kind: Some(ListKind::Skill),
                market_sort: Some(MarketSorts {
                    mcp: Some(McpSort::Updated),
                    ..MarketSorts::default()
                }),
                ..Prefs::default()
            }
        );
        assert!(f.extra.is_empty());
        let f = parse(br#"{"marketSort":{"skill":"installs"}}"#);
        assert_eq!(f.prefs.market_sort, None);
        for bad in [r#""false""#, "0", "null", "[]"] {
            let f = parse(format!(r#"{{"shortcuts":{bad}}}"#).as_bytes());
            assert_eq!(f.prefs.shortcuts, None, "{bad}");
        }
        assert_eq!(parse(br#"{"shortcuts":true}"#).prefs.shortcuts, Some(true));
    }

    #[test]
    fn unknown_keys_are_kept_in_order() {
        let f = parse(br#"{"version":1,"zeta":[1],"lang":"ja","alpha":{"x":true}}"#);
        assert_eq!(f.prefs.lang, Some(Lang::Ja));
        let keys: Vec<&String> = f.extra.keys().collect();
        assert_eq!(keys, ["zeta", "alpha"]);
        assert_eq!(f.extra["alpha"], serde_json::json!({"x": true}));
    }

    #[test]
    fn broken_or_oversized_files_are_the_defaults() {
        for bad in [&b"{oops"[..], b"[]", b"\"en\"", b"", b"null"] {
            assert_eq!(parse(bad), PrefsFile::default(), "{bad:?}");
        }
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        let mut big = br#"{"lang":"en","pad":""#.to_vec();
        big.resize(MAX_PREFS_BYTES as usize + 1, b'x');
        big.extend_from_slice(b"\"}");
        std::fs::write(paths.prefs_json(), &big).unwrap();
        assert_eq!(load(&paths), PrefsFile::default());
    }

    fn patched(prefs: Prefs, change: Value) -> Prefs {
        let mut p = prefs;
        p.apply(&parse_patch(&change).expect("a valid change"));
        p
    }

    #[test]
    fn a_change_sets_and_removes_only_the_keys_sent() {
        let saved = parse(
            br#"{"lang":"en","kind":"mcp","sort":"name","marketSort":{"plugin":"installs","mcp":"name"}}"#,
        )
        .prefs;
        let p = patched(saved, serde_json::json!({"kind": "plugin", "sort": null}));
        assert_eq!(p.lang, Some(Lang::En));
        assert_eq!(p.kind, Some(ListKind::Plugin));
        assert_eq!(p.sort, None);
        assert_eq!(p.market_sort, saved.market_sort);
        // Nothing sent, nothing changed.
        assert_eq!(patched(saved, serde_json::json!({})), saved);
        // The shortcuts: off, on, then back to not saved.
        let p = patched(saved, serde_json::json!({"shortcuts": false}));
        assert_eq!(p.shortcuts, Some(false));
        assert_eq!(p.lang, Some(Lang::En));
        let p = patched(p, serde_json::json!({"shortcuts": true}));
        assert_eq!(p.shortcuts, Some(true));
        assert_eq!(
            patched(p, serde_json::json!({"shortcuts": null})).shortcuts,
            None
        );
    }

    #[test]
    fn browse_orders_are_merged_kind_by_kind() {
        let saved = parse(br#"{"marketSort":{"plugin":"installs","mcp":"name"}}"#).prefs;
        let p = patched(
            saved,
            serde_json::json!({"marketSort": {"skill": "name", "mcp": null}}),
        );
        assert_eq!(
            p.market_sort,
            Some(MarketSorts {
                mcp: None,
                plugin: Some(PluginSort::Installs),
                skill: Some(SkillSort::Name),
            })
        );
        // Removing the last kind's order removes the key.
        let p = patched(
            p,
            serde_json::json!({"marketSort": {"plugin": null, "skill": null}}),
        );
        assert_eq!(p.market_sort, None);
        let p = patched(saved, serde_json::json!({"marketSort": null}));
        assert_eq!(p.market_sort, None);
    }

    #[test]
    fn a_change_that_does_not_fit_is_refused_whole() {
        for bad in [
            serde_json::json!({"theme": "dark"}),
            serde_json::json!({"version": 1}),
            serde_json::json!({"lang": "fr"}),
            serde_json::json!({"lang": "<script>"}),
            serde_json::json!({"kind": "skill", "sort": "size"}),
            serde_json::json!({"sort": 1}),
            serde_json::json!({"marketKind": "agent"}),
            serde_json::json!({"marketSort": {"skill": "installs"}}),
            serde_json::json!({"marketSort": {"mcp": "installs"}}),
            serde_json::json!({"marketSort": {"agent": "name"}}),
            serde_json::json!({"marketSort": "name"}),
            serde_json::json!({"shortcuts": "off"}),
            serde_json::json!({"shortcuts": 0}),
            serde_json::json!({"shortcuts": [true]}),
            serde_json::json!(["lang"]),
            serde_json::json!("en"),
            serde_json::json!(null),
        ] {
            assert_eq!(parse_patch(&bad), None, "{bad}");
        }
    }

    #[test]
    fn the_file_keeps_unknown_keys_after_the_preferences() {
        let mut f = parse(br#"{"zeta":[1],"lang":"ja","version":1,"alpha":{"x":true}}"#);
        f.prefs
            .apply(&parse_patch(&serde_json::json!({"lang": "en"})).unwrap());
        let v = f.to_json();
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["version", "lang", "zeta", "alpha"]);
        assert_eq!(v["lang"], "en");
        assert_eq!(v["alpha"], serde_json::json!({"x": true}));
        // What is written reads back the same.
        assert_eq!(parse(&serde_json::to_vec(&v).unwrap()), f);
    }

    #[test]
    fn saving_creates_the_folder_and_leaves_no_temporary_file() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path().join("home"));
        let mut f = PrefsFile::default();
        f.prefs.lang = Some(Lang::En);
        save(&paths, &f).unwrap();
        assert_eq!(load(&paths), f);
        let names: Vec<String> = std::fs::read_dir(paths.state_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["prefs.json"]);
        assert_eq!(
            std::fs::read_to_string(paths.prefs_json()).unwrap(),
            r#"{"version":1,"lang":"en"}"#
        );
    }
}
