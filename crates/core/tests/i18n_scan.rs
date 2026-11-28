//! The scan's sentences in English: the fixture, broken in many ways, is
//! scanned and every sentence of `harnesses[].errors`, `assets[].warnings`,
//! `errors[]` and of the MCP servers acm does not switch (`blocked`) has its
//! English.

mod fixture;

use std::fs;

use acm_core::model::{AssetsResponse, Origin};
use acm_core::scan;
use acm_core::text::{Text, has_japanese};

/// The sentences of a scan that this test checks, with where they are.
fn sentences(r: &AssetsResponse) -> Vec<(String, Text)> {
    let mut out = Vec::new();
    for h in &r.harnesses {
        for e in &h.errors {
            out.push((format!("harnesses[{}].errors", h.id.as_str()), e.clone()));
        }
    }
    for e in &r.errors {
        out.push(("errors".to_string(), e.clone()));
    }
    for a in &r.assets {
        for w in &a.warnings {
            out.push((format!("assets[{}].warnings", a.name), w.clone()));
        }
        if let Origin::Mcp {
            blocked: Some(b), ..
        } = &a.origin
        {
            out.push((format!("assets[{}].blocked", a.name), b.clone()));
        }
    }
    out
}

/// Changes made to the fake home before it is scanned.
type Breaker = Box<dyn Fn(&std::path::Path)>;

/// Ways to break the fixture; each is scanned on its own fresh copy.
fn scenarios() -> Vec<(&'static str, Breaker)> {
    let w = |home: &std::path::Path, rel: &str, text: &str| fixture::write(&home.join(rel), text);
    vec![
        ("fixture as it is", Box::new(|_| {})),
        (
            "unexpected shapes and broken plugin files",
            Box::new(move |h| {
                w(h, ".copilot/mcp-config.json", r#"{"mcpServers":[]}"#);
                w(
                    h,
                    "AppData/Roaming/Code/User/mcp.json",
                    r#"{"servers":"nope"}"#,
                );
                w(
                    h,
                    "proj/.mcp.json",
                    r#"{"mcpServers":{"proj-sse":{"type":"sse","url":"http://localhost:1/sse"},"rejected":{"command":"npx"},"pending":{"command":"uvx"},"bad":"x"}}"#,
                );
                w(
                    h,
                    ".claude/plugins/cache/market/demo/1.0.0/.claude-plugin/plugin.json",
                    "{ nope",
                );
                w(
                    h,
                    ".claude/plugins/marketplaces/market/.claude-plugin/marketplace.json",
                    "[",
                );
                let installed =
                    fs::read_to_string(h.join(".claude/plugins/installed_plugins.json"))
                        .unwrap()
                        .replacen(
                            "\"plugins\": {",
                            "\"plugins\": {\n    \"nopath@market\": [{\"scope\": \"user\"}],",
                            1,
                        );
                w(h, ".claude/plugins/installed_plugins.json", &installed);
                // `.mcp.json` servers switched off by the user and the project settings.
                let settings = fs::read_to_string(h.join(".claude/settings.json"))
                    .unwrap()
                    .replacen('{', r#"{"disabledMcpjsonServers":["pending"],"#, 1);
                w(h, ".claude/settings.json", &settings);
                w(
                    h,
                    "proj/.claude/settings.local.json",
                    r#"{"disabledMcpjsonServers":["proj-sse"]}"#,
                );
                // Codex plugins: no `@`, separators, nothing in the cache.
                let cfg = fs::read_to_string(h.join(".codex/config.toml")).unwrap();
                w(
                    h,
                    ".codex/config.toml",
                    &format!(
                        "{cfg}\n[plugins.'no-at']\nenabled = true\n\n[plugins.'X@..']\nenabled = true\n\n[plugins.'ghost@nowhere']\nenabled = true\n"
                    ),
                );
                w(h, ".codex/agents/bad.toml", "[broken");
                w(
                    h,
                    ".config/opencode/opencode.jsonc",
                    r#"{"mcp": {"no-type": {"enabled": true}}, "plugin": [1]}"#,
                );
                w(
                    h,
                    ".config/opencode/opencode.json",
                    r#"{"mcp": [], "plugin": "x"}"#,
                );
                w(
                    h,
                    ".strata/data/state.json",
                    r#"{"agentTools": {"custom": [{"kind": "server"}]}}"#,
                );
                w(h, ".acm/disabled/ledger.json", "{");
                // A credential file reached as an agent.
                fs::hard_link(
                    h.join(".claude/.credentials.json"),
                    h.join(".claude/agents/hard.md"),
                )
                .unwrap();
            }),
        ),
        (
            "broken syntax",
            Box::new(move |h| {
                w(h, ".copilot/mcp-config.json", "{ broken");
                w(h, ".codex/config.toml", "[mcp_servers.x\n");
                w(
                    h,
                    ".config/opencode/opencode.jsonc",
                    "{\n  // x\n  \"mcp\": {\n",
                );
            }),
        ),
        (
            "other shapes",
            Box::new(move |h| {
                w(h, ".codex/config.toml", "mcp_servers = 3\nplugins = []\n");
                w(
                    h,
                    ".strata/data/state.json",
                    r#"{"agentTools": {"custom": {"x": 1}}}"#,
                );
                w(
                    h,
                    ".claude/plugins/installed_plugins.json",
                    r#"{"plugins": []}"#,
                );
                // A plugin root that cannot be listed (it is a file).
                fs::remove_dir_all(h.join(".copilot/installed-plugins")).unwrap();
                w(h, ".copilot/installed-plugins", "not a folder");
            }),
        ),
        (
            "a SKILL.md linking out of its folder",
            Box::new(move |h| {
                let outside = h.join("notes/elsewhere.md");
                fixture::write(&outside, "---\ndescription: x\n---\n");
                let dir = h.join(".claude/skills/outlink");
                fs::create_dir_all(&dir).unwrap();
                // Needs the symlink privilege; without it the case is left out.
                let _ = std::os::windows::fs::symlink_file(&outside, dir.join("SKILL.md"));
            }),
        ),
    ]
}

#[test]
fn scan_sentences_have_their_english() {
    let mut seen_ja: Vec<String> = Vec::new();
    for (name, break_it) in scenarios() {
        let fx = fixture::build();
        break_it(&fx.home);
        let r = scan::scan(&fx.paths);
        for (at, t) in sentences(&r) {
            let what = format!("{name}: {at}: {t:?}");
            assert!(!t.ja().is_empty() && !t.en().is_empty(), "{what}");
            assert!(!has_japanese(t.en()), "Japanese in the English: {what}");
            if has_japanese(t.ja()) {
                assert_ne!(t.ja(), t.en(), "no English: {what}");
            }
            seen_ja.push(t.ja().to_string());
        }
    }
    // The scenarios reach the sentences they are meant to.
    for want in [
        "の mcpServers を読めませんでした(形式が想定と違います)",
        "の servers を読めませんでした(形式が想定と違います)",
        "の MCP サーバー「bad」の設定が想定と違う形式です",
        "plugin.json を読めませんでした(JSON の形式が正しくありません)",
        "marketplace.json を読めませんでした(JSON の形式が正しくありません)",
        "「nopath@market」に installPath がありません",
        "ユーザーの設定(",
        "プロジェクトの設定(",
        "旧形式の記録(disabledMcpjsonServers)",
        "plugins「no-at」は「名前@marketplace」の形ではありません",
        "区切り文字",
        "プラグインのファイル(キャッシュ)が見つかりません",
        "に記録がないため、有効かどうか分かりません",
        "bad.toml を読めませんでした(TOML の形式が正しくありません)",
        "の plugin に文字列でない項目があります",
        "の MCP サーバー「no-type」の設定が想定と違う形式です",
        "の mcp を読めませんでした(形式が想定と違います)",
        "の plugin を読めませんでした(形式が想定と違います)",
        "に名前のないツールサーバーがあります",
        "ledger.json の形式が正しくありません",
        "は読みません(認証情報の可能性があるため)",
        "mcp-config.json を読めませんでした(JSON の形式が正しくありません)",
        "config.toml を読めませんでした(TOML の形式が正しくありません)",
        "opencode.jsonc を読めませんでした(JSONC の形式が正しくありません)",
        "の mcp_servers を読めませんでした(形式が想定と違います)",
        "の plugins を読めませんでした(形式が想定と違います)",
        "の agentTools.custom を読めませんでした(形式が想定と違います)",
        "installed_plugins.json を読めませんでした(形式が想定と違います)",
        "~/.copilot/installed-plugins を読めませんでした",
        "のリンク先が見つかりません",
        "に frontmatter がありません",
        "の frontmatter を解釈できませんでした(YAML の形式が正しくありません)",
    ] {
        assert!(
            seen_ja.iter().any(|s| s.contains(want)),
            "not reached: {want}\n{seen_ja:#?}"
        );
    }
}

/// A few sentences in English, word for word.
#[test]
fn english_examples() {
    let fx = fixture::build();
    fixture::write(
        &fx.home.join(".copilot/mcp-config.json"),
        r#"{"mcpServers":[]}"#,
    );
    let r = scan::scan(&fx.paths);
    let en: Vec<&str> = r
        .harnesses
        .iter()
        .flat_map(|h| h.errors.iter().map(Text::en))
        .collect();
    for want in [
        "The target of the link ~/.claude/skills/broken-link was not found",
        "Could not read mcpServers in ~/.copilot/mcp-config.json (it is not in the expected form)",
    ] {
        assert!(en.contains(&want), "{want}: {en:?}");
    }
    let warnings: Vec<&str> = r
        .assets
        .iter()
        .flat_map(|a| a.warnings.iter().map(Text::en))
        .collect();
    for want in [
        "SKILL.md has no frontmatter",
        "Could not read the frontmatter of SKILL.md (it is not valid YAML)",
        "~/.codex/config.toml has no record of it, so acm cannot tell whether it is enabled",
    ] {
        assert!(warnings.contains(&want), "{want}: {warnings:?}");
    }
}
