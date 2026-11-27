//! `~/.acm/prefs.json`: what the screen remembers between runs (the
//! language, the kind tab and the sort orders).
//!
//! ```json
//! {"version":1,"lang":"en","kind":"mcp","sort":"name","marketKind":"plugin","marketSort":{"plugin":"installs","mcp":"name"}}
//! ```
//!
//! Every value is one of a fixed set ([`Prefs`]): no free text, so a value
//! is safe to put into the page and holds no secret. Reading is lenient:
//! a missing, broken or oversized file gives the defaults, and a value
//! that does not fit is dropped on its own. Keys this version does not
//! know are kept ([`PrefsFile::extra`]) so they are written back as they
//! were (a newer acm may have added them). Reading never creates a folder.

use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::text::Lang;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Largest `prefs.json` that is read.
pub const MAX_PREFS_BYTES: u64 = 64 * 1024;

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
            r#"{"version":1,"lang":"en","kind":"mcp","sort":"name","marketKind":"plugin","marketSort":{"plugin":"installs","mcp":"name"}}"#,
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
            }
        );
        assert!(f.extra.is_empty());
        // Saved keys only, in the file's names.
        assert_eq!(
            serde_json::to_value(f.prefs).unwrap(),
            serde_json::json!({"lang":"en","kind":"mcp","sort":"name","marketKind":"plugin","marketSort":{"mcp":"name","plugin":"installs"}})
        );
    }

    #[test]
    fn values_that_do_not_fit_are_dropped_one_by_one() {
        let f = parse(
            br#"{"lang":"<script>","kind":"skill","sort":7,"marketKind":"tools","marketSort":{"skill":"installs","mcp":"updated"}}"#,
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
}
