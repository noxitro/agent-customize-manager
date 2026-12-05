//! Matching listings with what is installed.
//!
//! "Installed" is only claimed on an exact match:
//! - plugins: `name@marketplace` in the harness's own record (Claude Code's
//!   `installed_plugins.json`, Copilot's `installed-plugins/<marketplace>/<name>`,
//!   Codex's `[plugins."name@marketplace"]` or its plugin cache);
//! - skills: an entry of `~/.agents/.skill-lock.json` with the same
//!   `owner/repo` and `SKILL.md` path;
//! - MCP: a configured remote URL equal to a registry remote (scheme, host and
//!   path; the query is never compared, it is masked in the scan anyway).
//!
//! A listing whose name merely equals an installed asset's name is marked
//! [`Installed::SameName`], which the UI words as a weak hint.
//!
//! [`counts`] counts the installed plugins of each marketplace (stage M),
//! from the same records.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::Value;

use super::model::{Installed, InstalledCount};
use crate::model::{AssetsResponse, HarnessId, Kind};
use crate::paths::Paths;
use crate::safefs::SafeFs;
use crate::scan::util::Display;
use crate::update::plugins::{copilot_directory_markets, read_settings};

const MAX_JSON_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Index {
    /// `name@marketplace`, lower-cased, per harness.
    plugins: HashMap<HarnessId, HashSet<String>>,
    /// Installed plugin names, lower-cased, per harness.
    plugin_names: HashMap<HarnessId, HashSet<String>>,
    /// (`owner/repo`, `path/SKILL.md`), lower-cased.
    skill_sources: HashSet<(String, String)>,
    skill_names: HashSet<String>,
    mcp_urls: HashSet<String>,
    mcp_names: HashSet<String>,
}

/// Comparable form of an MCP URL: no query / fragment (also the masked
/// `?…`), lower-case scheme and host, no trailing slash.
pub fn url_key(url: &str) -> Option<String> {
    let base = url.split(['?', '#']).next()?.trim();
    let (scheme, rest) = base.split_once("://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if host.is_empty() {
        return None;
    }
    Some(format!(
        "{}://{}{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase(),
        path.trim_end_matches('/')
    ))
}

fn read_json(fs: &SafeFs, path: &Path) -> Option<Value> {
    let bytes = fs.read_all(path, MAX_JSON_BYTES).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Names of the sub-folders of `dir` (missing folder: none).
fn subdirs(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// `(plugin, marketplace)`, lower-cased, of every plugin switched on in
/// `enabledPlugins` of the settings value `settings`.
pub(super) fn copilot_enabled(settings: Option<&Value>) -> Vec<(String, String)> {
    settings
        .and_then(|v| v.get("enabledPlugins"))
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, on)| on.as_bool() == Some(true))
        .filter_map(|(key, _)| name_and_market(key))
        .collect()
}

/// `name@marketplace` (split at the last `@`), lower-cased.
fn name_and_market(key: &str) -> Option<(String, String)> {
    let (name, market) = key.rsplit_once('@')?;
    Some((name.to_lowercase(), market.to_lowercase()))
}

/// The plugins installed from each marketplace, by harness and lower-case
/// marketplace name:
///
/// - Claude Code: the records of `installed_plugins.json`, by scope (one
///   without a scope counts as the user's);
/// - Copilot: the folders of `installed-plugins/<marketplace>/` (not
///   `_direct`), with the plugins of folder marketplaces switched on in its
///   `settings.json` (it runs those where they are); all the user's;
/// - Codex: `[plugins."name@marketplace"]` of `config.toml` and its plugin
///   cache; all the user's.
pub fn counts(paths: &Paths, fs: &SafeFs) -> HashMap<(HarnessId, String), InstalledCount> {
    let mut out: HashMap<(HarnessId, String), InstalledCount> = HashMap::new();

    if let Some(v) = read_json(fs, &paths.claude_installed_plugins())
        && let Some(plugins) = v.get("plugins").and_then(Value::as_object)
    {
        let mut seen = HashSet::new();
        for (key, entries) in plugins {
            let Some((name, market)) = name_and_market(key) else {
                continue;
            };
            let c = out.entry((HarnessId::Claude, market.clone())).or_default();
            if seen.insert((name, market)) {
                c.plugins += 1;
            }
            for e in entries.as_array().into_iter().flatten() {
                match e.get("scope").and_then(Value::as_str) {
                    Some("project") => c.project += 1,
                    Some("local") => c.local += 1,
                    _ => c.user += 1,
                }
            }
        }
    }

    // (harness, marketplace, plugin) of the user's, each counted once.
    let mut user: HashSet<(HarnessId, String, String)> = HashSet::new();

    let root = paths.copilot_installed_plugins();
    for m in subdirs(&root) {
        if m.starts_with('_') || m.starts_with('.') {
            continue;
        }
        for n in subdirs(&root.join(&m)) {
            user.insert((HarnessId::Copilot, m.to_lowercase(), n.to_lowercase()));
        }
    }
    let display = Display::new(paths.home());
    if let Ok(Some(v)) = read_settings(fs, &display, &paths.copilot_settings()) {
        let folders: HashSet<String> = v
            .get("extraKnownMarketplaces")
            .map(copilot_directory_markets)
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.to_lowercase())
            .collect();
        for (n, m) in copilot_enabled(Some(&v)) {
            if folders.contains(&m) {
                user.insert((HarnessId::Copilot, m, n));
            }
        }
    }

    if let Ok(bytes) = fs.read_all(&paths.codex_config(), MAX_JSON_BYTES)
        && let Ok(text) = std::str::from_utf8(&bytes)
        && let Ok(v) = toml::from_str::<toml::Table>(text.trim_start_matches('\u{feff}'))
        && let Some(p) = v.get("plugins").and_then(toml::Value::as_table)
    {
        user.extend(
            p.keys()
                .filter_map(|k| name_and_market(k))
                .map(|(n, m)| (HarnessId::Codex, m, n)),
        );
    }
    let cache = paths.codex_plugin_cache();
    for m in subdirs(&cache) {
        for n in subdirs(&cache.join(&m)) {
            user.insert((HarnessId::Codex, m.to_lowercase(), n.to_lowercase()));
        }
    }

    for (h, m, _) in user {
        let c = out.entry((h, m)).or_default();
        c.plugins += 1;
        c.user += 1;
    }
    out
}

impl Index {
    /// Builds the index from the harness records and the scan result.
    pub fn build(paths: &Paths, fs: &SafeFs, scan: &AssetsResponse) -> Self {
        let mut ix = Index::default();

        // Claude Code: keys of installed_plugins.json are `name@marketplace`.
        if let Some(v) = read_json(fs, &paths.claude_installed_plugins())
            && let Some(p) = v.get("plugins").and_then(Value::as_object)
        {
            let set = ix.plugins.entry(HarnessId::Claude).or_default();
            set.extend(p.keys().map(|k| k.to_lowercase()));
        }

        // Copilot: installed-plugins/<marketplace>/<name>/
        let root = paths.copilot_installed_plugins();
        for m in subdirs(&root) {
            if m.starts_with('_') || m.starts_with('.') {
                continue;
            }
            for n in subdirs(&root.join(&m)) {
                ix.plugins
                    .entry(HarnessId::Copilot)
                    .or_default()
                    .insert(format!("{n}@{m}").to_lowercase());
            }
        }

        // Codex: [plugins."name@marketplace"] and plugins/cache/<m>/<name>/
        if let Ok(bytes) = fs.read_all(&paths.codex_config(), MAX_JSON_BYTES)
            && let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(v) = toml::from_str::<toml::Table>(text)
            && let Some(p) = v.get("plugins").and_then(toml::Value::as_table)
        {
            ix.plugins
                .entry(HarnessId::Codex)
                .or_default()
                .extend(p.keys().map(|k| k.to_lowercase()));
        }
        let cache = paths.codex_plugin_cache();
        for m in subdirs(&cache) {
            for n in subdirs(&cache.join(&m)) {
                ix.plugins
                    .entry(HarnessId::Codex)
                    .or_default()
                    .insert(format!("{n}@{m}").to_lowercase());
            }
        }

        // Skills installed from a repository.
        if let Some(v) = read_json(fs, &paths.skill_lock())
            && let Some(s) = v.get("skills").and_then(Value::as_object)
        {
            for e in s.values() {
                let get = |k: &str| e.get(k).and_then(Value::as_str);
                let repo = get("source")
                    .filter(|r| super::text::is_owner_repo(r))
                    .map(str::to_string)
                    .or_else(|| get("sourceUrl").and_then(super::text::github_repo_of));
                if let (Some(repo), Some(path)) = (repo, get("skillPath")) {
                    ix.skill_sources.insert((
                        repo.to_lowercase(),
                        path.trim_start_matches('/').to_lowercase(),
                    ));
                }
            }
        }

        for a in &scan.assets {
            let name = a.name.to_lowercase();
            match a.kind {
                Kind::Skill => {
                    ix.skill_names.insert(name);
                }
                Kind::Plugin => {
                    for r in &a.readers {
                        ix.plugin_names
                            .entry(r.harness)
                            .or_default()
                            .insert(name.clone());
                    }
                }
                Kind::Mcp => {
                    if let Some(k) = a
                        .mcp
                        .as_ref()
                        .and_then(|m| m.url.as_deref())
                        .and_then(url_key)
                    {
                        ix.mcp_urls.insert(k);
                    }
                    ix.mcp_names.insert(name);
                }
                _ => {}
            }
        }
        ix
    }

    pub fn plugin(&self, h: HarnessId, name: &str, marketplace: &str) -> Installed {
        let key = format!("{name}@{marketplace}").to_lowercase();
        if self.plugins.get(&h).is_some_and(|s| s.contains(&key)) {
            Installed::Yes
        } else if self
            .plugin_names
            .get(&h)
            .is_some_and(|s| s.contains(&name.to_lowercase()))
        {
            Installed::SameName
        } else {
            Installed::No
        }
    }

    pub fn skill(&self, repo: &str, path: &str, name: &str) -> Installed {
        let key = (
            repo.to_lowercase(),
            path.trim_start_matches('/').to_lowercase(),
        );
        if self.skill_sources.contains(&key) {
            Installed::Yes
        } else if self.skill_names.contains(&name.to_lowercase()) {
            Installed::SameName
        } else {
            Installed::No
        }
    }

    /// `names`: the registry name's last segment and the title.
    pub fn mcp(&self, remote_urls: &[&str], names: &[&str]) -> Installed {
        if remote_urls
            .iter()
            .filter_map(|u| url_key(u))
            .any(|k| self.mcp_urls.contains(&k))
        {
            Installed::Yes
        } else if names
            .iter()
            .any(|n| !n.is_empty() && self.mcp_names.contains(&n.to_lowercase()))
        {
            Installed::SameName
        } else {
            Installed::No
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_keys() {
        assert_eq!(
            url_key("HTTPS://Api.Example.com/mcp/?…").as_deref(),
            Some("https://api.example.com/mcp")
        );
        assert_eq!(
            url_key("https://api.example.com/mcp?x=1").as_deref(),
            Some("https://api.example.com/mcp")
        );
        assert_eq!(url_key("not a url"), None);
        assert_eq!(url_key("https:///x"), None);
    }
}
