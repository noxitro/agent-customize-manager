//! The stand-in CLIs' marketplace commands (`cli_stub/stub.js`, stage M):
//! what they write is what acm's readers read, they are started as acm
//! starts the real ones, and they record how.

mod cli_stub;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use acm_core::cli::{self, RunLimits, RunOutput};
use acm_core::market::catalogs;
use acm_core::market::model::{Marketplace, MarketplaceLayer};
use acm_core::model::HarnessId;
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    stub: PathBuf,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let stub = root.join("stub-bin");
    let path = cli_stub::install(&stub);
    let paths = Paths::from_home(&root).with_cli_path(path);
    fs::create_dir_all(paths.run_dir()).unwrap();
    Home {
        _tmp: tmp,
        root,
        paths,
        stub,
    }
}

impl Home {
    /// A stand-in started as acm starts a marketplace command.
    fn run(&self, program: &str, args: &[&str]) -> RunOutput {
        let mut env = self.paths.market_cli_env(program);
        env.cwd = Some(self.paths.run_dir());
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        cli::run(
            program,
            &args,
            &self.paths.cli_search(),
            &env,
            RunLimits {
                keep_tail: true,
                ..RunLimits::default()
            },
        )
        .unwrap()
    }

    fn ok(&self, program: &str, args: &[&str]) -> String {
        let out = self.run(program, args);
        assert_eq!(out.code, Some(0), "{program} {args:?}: {out:?}");
        out.stdout
    }

    fn rows(&self, harness: HarnessId) -> Vec<Marketplace> {
        catalogs::read(&self.paths, &SafeFs::new(&self.paths), harness).into_rows()
    }

    fn row(&self, harness: HarnessId, name: &str) -> Option<Marketplace> {
        self.rows(harness).into_iter().find(|r| r.name == name)
    }

    fn last_run(&self) -> Value {
        let log = self.stub.join("node_modules/stub/runs.log");
        let text = fs::read_to_string(log).unwrap();
        serde_json::from_str(text.lines().last().unwrap()).unwrap()
    }

    /// A folder marketplace `name` with the manifest at `manifest`.
    fn folder(&self, name: &str, manifest: &str) -> String {
        let dir = self.root.join("sources").join(name);
        write(
            &dir.join(manifest),
            &format!(r#"{{"name":"{name}","owner":{{"name":"x"}},"plugins":[]}}"#),
        );
        dir.to_string_lossy().into_owned()
    }
}

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn last_line(stdout: &str) -> Value {
    json(stdout.lines().rev().find(|l| !l.trim().is_empty()).unwrap())
}

#[test]
fn claude_adds_and_removes_as_the_real_one_records_it() {
    let h = home();
    let dir = h.folder("tools", ".claude-plugin/marketplace.json");
    let add = [
        "plugin",
        "marketplace",
        "add",
        "--scope",
        "user",
        "--json",
        "--",
        &dir,
    ];
    let answer = last_line(&h.ok("claude", &add));
    assert_eq!(answer["command"], "marketplace-add");
    assert_eq!(answer["outcome"], "ok");
    assert_eq!(answer["marketplace"], "tools");
    let row = h.row(HarnessId::Claude, "tools").unwrap();
    assert_eq!(row.layer, MarketplaceLayer::User);

    h.ok(
        "claude",
        &[
            "plugin",
            "marketplace",
            "add",
            "--scope",
            "user",
            "--json",
            "--",
            "acme/gh-tools",
        ],
    );
    let clone = h.paths.claude_dir().join("plugins/marketplaces/gh-tools");
    assert!(clone.join(".claude-plugin/marketplace.json").is_file());
    assert!(h.row(HarnessId::Claude, "gh-tools").is_some());

    // The plugin records of a removed marketplace go with it.
    write(
        &h.paths.claude_dir().join("plugins/installed_plugins.json"),
        r#"{"version":2,"plugins":{"a@tools":[{"scope":"user"}],"b@other":[{"scope":"user"}]}}"#,
    );
    let answer = last_line(&h.ok(
        "claude",
        &["plugin", "marketplace", "remove", "--json", "--", "tools"],
    ));
    assert_eq!(answer["command"], "marketplace-remove");
    assert!(h.row(HarnessId::Claude, "tools").is_none());
    let installed = fs::read_to_string(h.paths.claude_dir().join("plugins/installed_plugins.json"));
    let installed = json(&installed.unwrap());
    assert!(installed["plugins"].get("a@tools").is_none());
    assert!(installed["plugins"].get("b@other").is_some());

    let out = h.run(
        "claude",
        &["plugin", "marketplace", "remove", "--json", "--", "tools"],
    );
    assert_eq!(out.code, Some(1), "{out:?}");
    assert_eq!(last_line(&out.stdout)["failureCode"], "not_configured");
    let out = h.run(
        "claude",
        &[
            "plugin",
            "marketplace",
            "add",
            "--scope",
            "user",
            "--json",
            "--",
            "acme/perm-repo",
        ],
    );
    assert_eq!(last_line(&out.stdout)["failureCode"], "error_permission");
    assert!(out.stdout.contains("SECRET"), "for the masking tests");
    let flood = h.ok(
        "claude",
        &[
            "plugin",
            "marketplace",
            "add",
            "--scope",
            "user",
            "--json",
            "--",
            "acme/flood-repo",
        ],
    );
    assert_eq!(last_line(&flood)["outcome"], "ok");
}

/// Copilot rewrites its settings whole (comments gone), refuses to remove a
/// marketplace with installed plugins without `--force`, and lists what only
/// its record has.
#[test]
fn copilot_rewrites_settings_and_refuses_a_remove_with_plugins() {
    let h = home();
    let settings = h.paths.copilot_settings();
    write(&settings, "{\r\n  // mine\r\n  \"model\": \"x\",\r\n}\r\n");
    let dir = h.folder("tools", "marketplace.json");
    h.ok("copilot", &["plugin", "marketplace", "add", &dir]);
    let text = fs::read_to_string(&settings).unwrap();
    assert!(!text.contains("//") && !text.contains('\r'), "{text}");
    assert_eq!(json(&text)["model"], "x");
    assert!(h.row(HarnessId::Copilot, "tools").is_some());

    write(
        &h.paths
            .copilot_installed_plugins()
            .join("tools/alpha/plugin.json"),
        r#"{"name":"alpha","version":"1.0.0"}"#,
    );
    let out = h.run("copilot", &["plugin", "marketplace", "remove", "tools"]);
    assert_eq!(out.code, Some(1), "{out:?}");
    assert!(
        out.stderr
            .contains("Installed plugins from this marketplace: alpha"),
        "{out:?}"
    );
    let plugins = json(&h.ok("copilot", &["plugin", "list", "--json"]));
    assert!(
        plugins
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["marketplace"] == "tools" && p["source"] == "installed"),
        "{plugins}"
    );
    h.ok(
        "copilot",
        &["plugin", "marketplace", "remove", "--force", "tools"],
    );
    assert!(h.row(HarnessId::Copilot, "tools").is_none());
    assert!(!h.paths.copilot_installed_plugins().join("tools").exists());

    // Recorded only where acm does not read: the settings stay as they are.
    let before = fs::read(&settings).unwrap();
    let team = h.folder("team-tools", "marketplace.json");
    h.ok("copilot", &["plugin", "marketplace", "add", &team]);
    assert_eq!(fs::read(&settings).unwrap(), before);
    let list = json(&h.ok("copilot", &["plugin", "marketplace", "list", "--json"]));
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert_eq!(names, ["team-tools", "awesome-copilot"]);

    // A remote one is cached with its record.
    h.ok(
        "copilot",
        &["plugin", "marketplace", "add", "acme/gh-tools"],
    );
    assert!(
        h.paths
            .copilot_marketplaces()
            .join("freshness.json")
            .is_file()
    );
    assert!(h.row(HarnessId::Copilot, "gh-tools").is_some());

    // `cleanup`: any command also takes the directory marketplaces' copies.
    let clean = h.folder("cleanup-tools", "marketplace.json");
    h.ok("copilot", &["plugin", "marketplace", "add", &clean]);
    let copy = h.paths.copilot_installed_plugins().join("cleanup-tools/p");
    write(&copy.join("plugin.json"), r#"{"name":"p"}"#);
    h.ok("copilot", &["plugin", "marketplace", "list", "--json"]);
    assert!(!copy.exists());
    h.ok(
        "copilot",
        &["plugin", "marketplace", "remove", "cleanup-tools"],
    );

    // `oldjson`: words where JSON is asked.
    let old = h.folder("oldjson-tools", "marketplace.json");
    h.ok("copilot", &["plugin", "marketplace", "add", &old]);
    let words = h.ok("copilot", &["plugin", "marketplace", "list", "--json"]);
    assert!(serde_json::from_str::<Value>(&words).is_err(), "{words}");
}

/// Codex writes its config with LF and without a BOM, keeping comments.
#[test]
fn codex_writes_config_toml_with_lf_and_no_bom() {
    let h = home();
    let config = h.paths.codex_config();
    write(&config, "\u{feff}# mine\r\nmodel = \"x\"\r\n");
    let dir = h.folder("tools", ".agents/plugins/marketplace.json");
    let answer = json(&h.ok("codex", &["plugin", "marketplace", "add", &dir, "--json"]));
    assert_eq!(answer["marketplaceName"], "tools");
    assert_eq!(answer["alreadyAdded"], false);
    let text = fs::read_to_string(&config).unwrap();
    assert!(
        !text.starts_with('\u{feff}') && !text.contains('\r'),
        "{text}"
    );
    assert!(
        text.contains("# mine") && text.contains(r"source = '\\?\"),
        "{text}"
    );
    assert!(h.row(HarnessId::Codex, "tools").is_some());
    let again = json(&h.ok("codex", &["plugin", "marketplace", "add", &dir, "--json"]));
    assert_eq!(again["alreadyAdded"], true);

    h.ok(
        "codex",
        &[
            "plugin",
            "marketplace",
            "add",
            "acme/gh-tools",
            "--ref",
            "v1",
            "--json",
        ],
    );
    let text = fs::read_to_string(&config).unwrap();
    assert!(
        text.contains("source = 'https://github.com/acme/gh-tools.git'"),
        "{text}"
    );
    assert!(
        h.paths
            .codex_installed_marketplaces()
            .join("gh-tools")
            .is_dir()
    );

    for name in ["tools", "gh-tools"] {
        h.ok(
            "codex",
            &["plugin", "marketplace", "remove", name, "--json"],
        );
        assert!(h.row(HarnessId::Codex, name).is_none());
    }
    assert!(
        !h.paths
            .codex_installed_marketplaces()
            .join("gh-tools")
            .exists()
    );
    let text = fs::read_to_string(&config).unwrap();
    assert!(
        text.contains("# mine") && text.contains("model = \"x\""),
        "{text}"
    );
    let out = h.run(
        "codex",
        &["plugin", "marketplace", "remove", "tools", "--json"],
    );
    assert_eq!(out.code, Some(1), "{out:?}");
    assert!(out.stderr.starts_with("Error: "), "{out:?}");
}

/// A stand-in records the folder it started in and the variables the
/// marketplace commands get: git never prompts, nothing it must not get,
/// and no `gh` on the `PATH` of a fake home.
#[test]
fn a_stand_in_records_how_it_was_started() {
    let h = home();
    for program in ["claude", "copilot", "codex"] {
        h.run(program, &["plugin", "marketplace", "list", "--json"]);
        let run = h.last_run();
        assert_eq!(run["cli"], program);
        assert_eq!(
            fs::canonicalize(run["cwd"].as_str().unwrap()).unwrap(),
            fs::canonicalize(h.paths.run_dir()).unwrap()
        );
        let env = &run["env"];
        assert_eq!(env["GIT_TERMINAL_PROMPT"], "0");
        assert_eq!(env["GCM_INTERACTIVE"], "never");
        assert_eq!(env["SSH_ASKPASS_REQUIRE"], "never");
        assert_eq!(env["GIT_CONFIG_NOSYSTEM"], "1");
        assert!(env["GIT_CEILING_DIRECTORIES"].is_string());
        let telemetry = if program == "claude" {
            "1".into()
        } else {
            Value::Null
        };
        assert_eq!(env["DISABLE_TELEMETRY"], telemetry);
        assert_eq!(run["gh"], false);
        assert_eq!(run["gitVars"], serde_json::json!([]));
    }
}
