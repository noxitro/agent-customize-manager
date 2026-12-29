//! Fake HOME used by the scan tests (core) and the API tests (app).
//!
//! The tree is built in a temp dir at test time. Every value that must never be
//! serialised contains `SECRET` (or is the fake e-mail), so tests can search the
//! output for [`SECRETS`]. File times are pinned so the snapshot is stable.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use acm_core::paths::Paths;

/// Values that must never appear in any output.
pub const SECRETS: &[&str] = &["SECRET", "someone@example.com", "secret-dir", "PASS"];

/// 2026-01-01T00:00:00Z
pub const FIXED_TIME_SECS: u64 = 1_767_225_600;

pub struct Fixture {
    pub _tmp: tempfile::TempDir,
    pub home: PathBuf,
    pub paths: Paths,
}

pub fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn skill_md(name: &str, description: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n\nBody of {name}.\n")
}

/// Sets every file's mtime under `dir` (links are not followed into).
fn pin_times(dir: &Path) {
    let t = UNIX_EPOCH + Duration::from_secs(FIXED_TIME_SECS);
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let ft = fs::symlink_metadata(entry.path()).unwrap().file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            pin_times(&entry.path());
        } else {
            let f = fs::OpenOptions::new()
                .write(true)
                .open(entry.path())
                .unwrap();
            f.set_modified(t).unwrap();
        }
    }
}

pub fn fixed_time() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(FIXED_TIME_SECS)
}

/// `path` with its real names, without the `\\?\` prefix.
fn long_path(path: &Path) -> PathBuf {
    let real = fs::canonicalize(path).unwrap();
    let text = real.to_str().unwrap();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

/// Builds the full fixture.
pub fn build() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    // The scan answers with real paths, so the fake home must be one too: the
    // temp folder can be given in its short form (`RUNNER~1`).
    let home = long_path(tmp.path()).join("home");
    let h = |rel: &str| home.join(rel);

    // ---- shared folder ----
    write(
        &h(".agents/skills/linked-skill/SKILL.md"),
        &skill_md("linked-skill", "Shared skill reached through junctions"),
    );
    write(
        &h(".agents/skills/shared-only/SKILL.md"),
        &skill_md("shared-only", "Only in the shared folder"),
    );
    // Skills the skills tool installed in other ways (P5): at the top of
    // their repository, from a local folder, under another name, as a
    // copy, with a `.env.example`, and an entry without `sourceType`.
    for (name, desc) in [
        ("root-skill", "At the top of its repository"),
        ("local-skill", "Installed from a local folder"),
        ("aliased-skill", "Installed under another name"),
        ("copied-skill", "Installed as a copy"),
        ("env-skill", "Ships an example environment file"),
        ("untyped-skill", "Its lock entry has no sourceType"),
    ] {
        write(
            &h(&format!(".agents/skills/{name}/SKILL.md")),
            &skill_md(name, desc),
        );
    }
    write(
        &h(".agents/skills/env-skill/.env.example"),
        "TOKEN=EXAMPLE-SECRET\n",
    );
    // The lock file as the skills tool writes it: two spaces, no newline at
    // the end, keys acm does not know (kept as they are when it writes).
    write(
        &h(".agents/.skill-lock.json"),
        r#"{
  "version": 3,
  "skills": {
    "linked-skill": {
      "source": "owner/repo",
      "sourceType": "github",
      "sourceUrl": "https://github.com/owner/repo.git",
      "ref": "main",
      "skillPath": "skills/linked-skill/SKILL.md",
      "skillFolderHash": "0123456789abcdef0123456789abcdef01234567",
      "commit": "89abcdef0123456789abcdef0123456789abcdef",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-03T04:05:06.000Z",
      "futureKey": {"kept": true}
    },
    "root-skill": {
      "source": "owner/root",
      "sourceType": "github",
      "sourceUrl": "https://github.com/owner/root.git",
      "skillPath": "SKILL.md",
      "skillFolderHash": "1111111111111111111111111111111111111111",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-01T00:00:00.000Z"
    },
    "local-skill": {
      "source": "./skills/local-skill",
      "sourceType": "local",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-01T00:00:00.000Z"
    },
    "aliased-skill": {
      "source": "owner/repo",
      "sourceType": "github",
      "sourceUrl": "https://github.com/owner/repo.git",
      "skillName": "original-name",
      "skillPath": "skills/original-name/SKILL.md",
      "skillFolderHash": "2222222222222222222222222222222222222222",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-01T00:00:00.000Z"
    },
    "copied-skill": {
      "source": "owner/repo",
      "sourceType": "github",
      "sourceUrl": "https://github.com/owner/repo.git",
      "skillPath": "skills/copied-skill/SKILL.md",
      "skillFolderHash": "3333333333333333333333333333333333333333",
      "installMode": "copy",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-01T00:00:00.000Z"
    },
    "env-skill": {
      "source": "owner/repo",
      "sourceType": "github",
      "sourceUrl": "https://github.com/owner/repo.git",
      "skillPath": "skills/env-skill/SKILL.md",
      "skillFolderHash": "4444444444444444444444444444444444444444",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-01T00:00:00.000Z"
    },
    "untyped-skill": {
      "source": "owner/untyped",
      "skillPath": "skills/untyped-skill/SKILL.md",
      "skillFolderHash": "5555555555555555555555555555555555555555",
      "installedAt": "2026-02-01T00:00:00.000Z",
      "updatedAt": "2026-02-01T00:00:00.000Z"
    }
  },
  "dismissed": {"findSkillsPrompt": true},
  "lastSelectedAgents": ["claude-code"]
}"#,
    );

    // ---- Claude Code ----
    write(
        &h(".claude/skills/real-skill/SKILL.md"),
        &skill_md("real-skill", "A real folder in Claude's skills"),
    );
    write(
        &h(".claude/skills/no-frontmatter/SKILL.md"),
        "# No frontmatter\n\nJust text.\n",
    );
    write(
        &h(".claude/skills/bad-yaml/SKILL.md"),
        "---\nname: bad-yaml\ndescription: Use when: things\n  broken: [\n---\nbody\n",
    );
    write(
        &h(".claude/skills/off-skill/SKILL.md"),
        &skill_md("off-skill", "Turned off in Claude and Copilot"),
    );
    write(
        &h(".claude/skills/claude-off/SKILL.md"),
        &skill_md("claude-off", "Turned off in Claude only"),
    );
    write(
        &h(".claude/skills/not-a-skill/README.md"),
        "no SKILL.md here\n",
    );
    write(
        &h(".claude/agents/helper.md"),
        "---\nname: helper\ndescription: Helps with things\nmodel: opus\n---\nYou help.\n",
    );
    write(&h(".claude/agents/notes.txt"), "not an agent\n");
    write(
        &h(".claude/commands/top.md"),
        "---\ndescription: Top-level command\n---\nDo it.\n",
    );
    write(
        &h(".claude/commands/sub/nested.md"),
        "---\ndescription: \"Nested: command\"\n---\nNested.\n",
    );
    write(
        &h(".claude/settings.json"),
        r#"{"enabledPlugins":{"demo@market":true},"skillOverrides":{"off-skill":"off","claude-off":"off","real-skill":"name-only"},"enabledMcpjsonServers":["settings-approved"],"env":{"SOME_TOKEN":"settings-SECRET-value"}}"#,
    );
    write(
        &h(".claude/.credentials.json"),
        r#"{"token":"CRED-SECRET"}"#,
    );
    let install = h(".claude/plugins/cache/market/demo/1.0.0");
    write(
        &install.join(".claude-plugin/plugin.json"),
        r#"{"name":"demo","description":"Demo plugin from its manifest","version":"1.0.0"}"#,
    );
    write(
        &install.join("skills/plugin-skill/SKILL.md"),
        &skill_md("plugin-skill", "Skill shipped in the demo plugin"),
    );
    let install2 = h(".claude/plugins/cache/market/nodesc/2.0.0");
    fs::create_dir_all(&install2).unwrap();
    // The local copy of the marketplace: the demo plugin is at 1.1.0 there
    // (its manifest says so; the entry has a version too).
    write(
        &h(".claude/plugins/marketplaces/market/.claude-plugin/marketplace.json"),
        r#"{"name":"market","plugins":[{"name":"nodesc","description":"Described by the marketplace","source":"./plugins/nodesc"},{"name":"demo","description":"Demo plugin in the marketplace","source":"./plugins/demo","version":"1.1.0"}]}"#,
    );
    write(
        &h(".claude/plugins/marketplaces/market/plugins/demo/.claude-plugin/plugin.json"),
        r#"{"name":"demo","description":"Demo plugin from its manifest","version":"1.1.0"}"#,
    );
    let installed = serde_json::json!({
        "version": 2,
        "plugins": {
            "demo@market": [{
                "scope": "user",
                "installPath": install,
                "version": "1.0.0",
                "gitCommitSha": "fedcba9876543210fedcba9876543210fedcba98",
                "installedAt": "2026-01-02T03:04:05.000Z",
                "lastUpdated": "2026-01-02T03:04:05.000Z"
            }],
            "nodesc@market": [{
                "scope": "user",
                "installPath": install2,
                "version": "2.0.0",
                "installedAt": "2026-01-05T00:00:00.000Z",
                "lastUpdated": "2026-01-06T00:00:00.000Z"
            }]
        }
    });
    write(
        &h(".claude/plugins/installed_plugins.json"),
        &serde_json::to_string_pretty(&installed).unwrap(),
    );
    let markets = serde_json::json!({
        "market": {
            "source": {"source": "github", "repo": "owner/market"},
            "installLocation": h(".claude/plugins/marketplaces/market"),
            "lastUpdated": "2026-01-01T00:00:00.000Z"
        }
    });
    write(
        &h(".claude/plugins/known_marketplaces.json"),
        &serde_json::to_string(&markets).unwrap(),
    );

    // ~/.claude.json with account data, user MCP and a project.
    let project = h("proj");
    let project_key = project.to_string_lossy().replace('\\', "/");
    let claude_json = serde_json::json!({
        "numStartups": 3,
        "userID": "ACCOUNT-SECRET-ID",
        "oauthAccount": {"emailAddress": "someone@example.com", "accountUuid": "UUID-SECRET"},
        "mcpServers": {
            "user-srv": {
                "type": "stdio",
                "command": "C:\\tools\\secret-dir\\srv.exe",
                "args": ["--token", "ARG-SECRET"],
                "env": {"API_KEY": "ENV-SECRET", "OTHER": "ENV2-SECRET"}
            }
        },
        "projects": {
            project_key: {
                "allowedTools": [],
                "lastSessionId": "SESSION-SECRET",
                "mcpServers": {
                    "local-http": {
                        "type": "http",
                        "url": "https://user:PASS@mcp.example.com/x?key=QUERY-SECRET#frag-SECRET",
                        "headers": {"Authorization": "Bearer HEADER-SECRET"}
                    },
                    "local-off": {"command": "npx", "args": ["-y", "pkg-SECRET"]}
                },
                "disabledMcpServers": ["local-off"],
                "enabledMcpjsonServers": ["proj-sse"],
                "disabledMcpjsonServers": ["rejected"]
            },
            "relative/ignored": {"mcpServers": {"ignored": {"command": "x"}}}
        }
    });
    write(
        &h(".claude.json"),
        &serde_json::to_string_pretty(&claude_json).unwrap(),
    );
    write(
        &project.join(".mcp.json"),
        r#"{"mcpServers":{"proj-sse":{"type":"sse","url":"http://localhost:1234/sse?token=QUERY2-SECRET"},"rejected":{"command":"npx","args":["-y","pkg2-SECRET"]},"pending":{"command":"uvx","args":["pending-SECRET"]},"settings-approved":{"command":"node"}}}"#,
    );
    write(&project.join(".env"), "TOKEN=DOTENV-SECRET\n");

    // ---- Copilot ----
    write(
        &h(".copilot/skills/cop-only/SKILL.md"),
        &skill_md("cop-only", "Copilot's own skill"),
    );
    write(
        &h(".copilot/agents/cop-agent.agent.md"),
        "---\ndescription: Copilot agent\n---\nAgent.\n",
    );
    write(&h(".copilot/agents/README.md"), "not an agent\n");
    write(
        &h(".copilot/mcp-config.json"),
        r#"{"mcpServers":{"cop-srv":{"type":"local","command":"python","args":["ARG3-SECRET"],"env":{"TOKEN":"ENV3-SECRET"},"tools":["*"]}}}"#,
    );
    write(
        &h(".copilot/settings.json"),
        r#"{"model":"x","enabledPlugins":{"cplug@cmarket":false},"disabledSkills":["off-skill"]}"#,
    );
    write(&h(".copilot/config.json"), r#"{"auth":"CONFIG-SECRET"}"#);
    write(
        &h(".copilot/installed-plugins/cmarket/cplug/plugin.json"),
        r#"{"name":"cplug","description":"Copilot plugin","version":"0.1.0"}"#,
    );
    write(
        &h(".copilot/installed-plugins/_direct/dplug/.github/plugin/plugin.json"),
        r#"{"name":"dplug","description":"Directly installed plugin"}"#,
    );

    // ---- VS Code (APPDATA derived from the fake home) ----
    write(
        &h("AppData/Roaming/Code/User/mcp.json"),
        "{\n  // user servers\n  \"servers\": {\n    \"vs-http\": {\"type\": \"http\", \"url\": \"https://api.example.com/mcp?code=QUERY4-SECRET\", \"headers\": {\"X-Key\": \"HEADER4-SECRET\"},},\n  },\n  \"inputs\": [],\n}\n",
    );

    // ---- OpenCode (~/.config/opencode) ----
    // V1 file (JSONC: comments, trailing commas) loaded after the V2 one.
    write(
        &h(".config/opencode/opencode.jsonc"),
        r#"{
  // global config
  "$schema": "https://opencode.ai/config.json",
  "permission": {
    "*": "allow",
    "skill": {
      "*": "allow",
      "real-skill": "deny", /* hidden from OpenCode only */
      "synced-skill": "deny",
    },
  },
  "mcp": {
    "oc-local": {
      "type": "local",
      "command": ["C:\\tools\\secret-dir\\oc-srv.exe", "--token", "OC-ARG-SECRET"],
      "environment": {"OC_KEY": "OC-ENV-SECRET"},
      "enabled": true,
    },
    "oc-remote": {
      "type": "remote",
      "url": "https://oc.example.com/mcp?apikey=OC-QUERY-SECRET",
      "headers": {"Authorization": "Bearer OC-HEADER-SECRET"},
      "oauth": {"clientSecret": "OC-OAUTH-SECRET"},
    },
    "oc-off": {"type": "local", "command": ["npx", "-y", "oc-pkg-SECRET"], "enabled": false},
  },
  "agent": {"oc-agent-off": {"disable": true}},
  "plugin": ["oc-npm-plugin@1.2.3"],
  "provider": {"x": {"options": {"apiKey": "OC-PROVIDER-SECRET"}}},
}
"#,
    );
    // V2 file: `mcp.servers` and `disabled`.
    write(
        &h(".config/opencode/opencode.json"),
        r#"{"mcp":{"servers":{"oc-v2":{"type":"remote","url":"https://v2.example.com/mcp","headers":{"X-Key":"OC2-HEADER-SECRET"},"disabled":true}}}}"#,
    );
    write(
        &h(".config/opencode/agent/oc-agent.md"),
        "---\ndescription: OpenCode agent\nmode: subagent\n---\nAgent.\n",
    );
    write(
        &h(".config/opencode/agent/team/oc-nested-agent.md"),
        "---\ndescription: Nested OpenCode agent\n---\nAgent.\n",
    );
    write(
        &h(".config/opencode/agents/oc-agent-off.md"),
        "---\ndescription: Switched off in the config\n---\nAgent.\n",
    );
    write(
        &h(".config/opencode/mode/oc-mode.md"),
        "---\ndescription: Primary agent switched off in its frontmatter\ndisable: true\n---\nMode.\n",
    );
    write(
        &h(".config/opencode/command/oc-cmd.md"),
        "---\ndescription: OpenCode command\n---\nDo it.\n",
    );
    write(
        &h(".config/opencode/commands/oc-cmd2.md"),
        "---\ndescription: OpenCode command (plural folder)\n---\nDo it.\n",
    );
    write(
        &h(".config/opencode/skills/oc-skill/SKILL.md"),
        &skill_md("oc-skill", "OpenCode's own skill"),
    );
    write(
        &h(".config/opencode/skill/group/oc-grouped/SKILL.md"),
        &skill_md("oc-grouped", "Grouped one level down"),
    );
    write(
        &h(".config/opencode/plugin/oc-plugin.ts"),
        "export const P = async () => ({})\n",
    );
    write(&h(".config/opencode/plugin/README.md"), "not a plugin\n");
    // A nested skill that Claude Code does not list but OpenCode does.
    write(
        &h(".claude/skills/synced/0123-abcd/synced-skill/SKILL.md"),
        &skill_md("synced-skill", "Synced skill found by OpenCode only"),
    );

    // ---- Codex (~/.codex) ----
    write(
        &h(".codex/config.toml"),
        r#"# Codex settings of the fake home
model = "x"

# A stdio server
[mcp_servers.cx-stdio]
command = "npx" # the launcher
args = ["-y", "cx-pkg-SECRET"]
env = { CX_KEY = "CX-ENV-SECRET" }
env_vars = ["CX_FORWARD"]

[mcp_servers.cx-http]
url = "https://user:CX-PASS-SECRET@cx.example.com/mcp?token=CX-QUERY-SECRET"
bearer_token_env_var = "CX_TOKEN_SECRET_VAR"
http_headers = { "X-Api-Key" = "CX-HEADER-SECRET" }

[mcp_servers.cx-http.oauth]
client_secret = "CX-OAUTH-SECRET"

[mcp_servers.cx-off]
command = 'C:\tools\secret-dir\cx-off.exe'
enabled = false

[plugins."cx-plugin@cx-market"]
enabled = true

[plugins."cx-plugin-off@cx-market"]
enabled = false

[marketplaces.cx-market]
source_type = "git"
source = "https://github.com/owner/cx-market"

[[skills.config]]
name = "cx-skill-off"
enabled = false

# end of file
"#,
    );
    write(
        &h(".codex/skills/cx-skill/SKILL.md"),
        &skill_md("cx-skill", "Codex's own skill"),
    );
    write(
        &h(".codex/skills/cx-skill-off/SKILL.md"),
        &skill_md("cx-skill-off", "Switched off in config.toml"),
    );
    write(
        &h(".codex/skills/.system/sys-skill/SKILL.md"),
        &skill_md("sys-skill", "Bundled with Codex (hidden folder)"),
    );
    write(
        &h(".codex/prompts/cx-prompt.md"),
        "---\ndescription: Codex custom prompt\nargument-hint: FILE=<path>\n---\nReview $FILE.\n",
    );
    write(
        &h(".codex/prompts/sub/deeper.md"),
        "not read: top level only\n",
    );
    write(
        &h(".codex/agents/cx-agent.toml"),
        "name = \"cx-agent\"\ndescription = \"Codex custom agent\"\ndeveloper_instructions = \"Review.\"\n\n[mcp_servers.inner]\ncommand = \"node\"\nenv = { K = \"CX-AGENT-SECRET\" }\n",
    );
    let cx_plugin = h(".codex/plugins/cache/cx-market/cx-plugin/1.0.0");
    write(
        &cx_plugin.join(".codex-plugin/plugin.json"),
        r#"{"name":"cx-plugin","version":"1.0.0","description":"Codex plugin from its manifest"}"#,
    );
    write(
        &cx_plugin.join("skills/cx-plugin-skill/SKILL.md"),
        &skill_md("cx-plugin-skill", "Skill shipped in a Codex plugin"),
    );
    write(
        &h(".codex/plugins/cache/cx-market/cx-plugin-off/2.0.0/.codex-plugin/plugin.json"),
        r#"{"name":"cx-plugin-off","description":"Switched-off Codex plugin"}"#,
    );
    write(
        &h(".codex/plugins/cache/cx-remote/cx-orphan/0.1.0/.codex-plugin/plugin.json"),
        r#"{"name":"cx-orphan","description":"Cached but not in config.toml"}"#,
    );

    // ---- Strata (~/.dsh and ~/.strata) ----
    write(
        &h(".dsh/skills/dsh-skill/SKILL.md"),
        &skill_md("dsh-skill", "DeepSeek Harness skill"),
    );
    write(
        &h(".dsh/.credentials.yaml"),
        "version: 1\nkey: DSH-CRED-SECRET\n",
    );
    write(
        &h(".strata/data/skills/st-created/SKILL.md"),
        &skill_md("st-created", "Written in Strata's Skills page"),
    );
    write(
        &h(".strata/data/agent/home/skills/st-agent-skill/SKILL.md"),
        &skill_md("st-agent-skill", "In the DSH_HOME the app gives its agent"),
    );
    write(
        &h(".strata/data/agent/home/.credentials.yaml"),
        "version: 1\nkey: ST-CRED-SECRET\n",
    );
    write(
        &h(".strata/data/state.json"),
        r#"{"version":1,"serving":{"apiKey":"ST-APIKEY-SECRET"},
"agentTools":{"search":{"provider":"exa","key":"ST-SEARCH-SECRET"},"custom":[
{"id":"st_http","name":"st-http","about":"Strata web tool server","kind":"server","enabled":true,"address":"https://st.example.com/mcp?k=ST-QUERY-SECRET","args":[]},
{"id":"st_prog","name":"st-prog","about":"Strata program tool server","kind":"server","enabled":false,"address":"C:\\Program Files\\secret-dir\\st-srv.exe","args":["--key","ST-ARG-SECRET"]},
{"id":"st_instr","name":"st-instr","about":"Instructions","kind":"instructions","instructions":"ST-INSTR-SECRET"}]},
"skillPreferences":{"my-st-created":{"enabled":false}}}"#,
    );

    // Credentials of other harnesses (never read).
    write(
        &h(".codex/auth.json"),
        r#"{"OPENAI_API_KEY":"CODEX-SECRET"}"#,
    );
    write(
        &h(".local/share/opencode/auth.json"),
        r#"{"x":{"key":"OC-AUTH-SECRET"}}"#,
    );

    pin_times(&home);

    // ---- links (junctions need no privilege) ----
    junction::create(
        h(".agents/skills/linked-skill"),
        h(".claude/skills/linked-skill"),
    )
    .unwrap();
    junction::create(
        h(".agents/skills/linked-skill"),
        h(".copilot/skills/linked-skill"),
    )
    .unwrap();
    // A junction whose target is gone.
    let gone = tmp.path().join("gone");
    fs::create_dir_all(&gone).unwrap();
    junction::create(&gone, h(".claude/skills/broken-link")).unwrap();
    fs::remove_dir(&gone).unwrap();

    // No external CLI is found unless a test puts one on this path.
    let paths = Paths::from_home(&home).with_cli_path("");
    Fixture {
        _tmp: tmp,
        home,
        paths,
    }
}
