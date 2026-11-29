//! The environment and the folder of started commands (P5): what git gets
//! for the real home (acm's environment less what would point it at
//! another repository or settings, or loosen it) and for a fake home (an
//! emptied one), the `-c` settings of every git command, the folder a
//! command starts in, and the end of the output kept for the CLIs.
//!
//! Some checks change this test process's own environment (a fake profile
//! and variables a calling session could have set), so every test here
//! runs under one lock. Nothing reads the real profile: `HOME` and
//! `USERPROFILE` point at a temporary folder first, git gets a temporary
//! global settings file and no system settings, and its repository is a
//! new one in that folder.

mod cli_stub;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use acm_core::cli::{self, ChildEnv, LaunchSpec, RunLimits, RunOutput};
use acm_core::paths::{GIT_ENV_REMOVED, GitPhase, Paths};

static LOCK: Mutex<()> = Mutex::new(());

/// The temporary profile the process environment points at (under
/// cargo's folder for test files, made anew for each run).
struct Profile {
    root: PathBuf,
}

static PROFILE: OnceLock<Profile> = OnceLock::new();

/// Variables a calling session may have set, which git must not get.
const INJECTED: &[(&str, &str)] = &[
    ("GIT_DIR", "C:/elsewhere/.git"),
    ("GIT_WORK_TREE", "C:/elsewhere"),
    ("GIT_CONFIG_PARAMETERS", "'acm.param'='yes'"),
    ("GIT_CONFIG_COUNT", "1"),
    ("GIT_CONFIG_KEY_0", "acm.injected"),
    ("GIT_CONFIG_VALUE_0", "yes"),
    ("GIT_TRACE", "1"),
    ("GIT_TRACE2_EVENT", "C:/elsewhere/trace.json"),
    ("GIT_ASKPASS", "C:/elsewhere/askpass.exe"),
    ("SSH_ASKPASS", "C:/elsewhere/askpass.exe"),
    ("GIT_ALLOW_PROTOCOL", "ext:file"),
    ("GIT_SSL_NO_VERIFY", "1"),
    ("GIT_CURL_VERBOSE", "1"),
    ("MSYS_NO_PATHCONV", "1"),
    ("MSYS2_ARG_CONV_EXCL", "*"),
    ("GIT_EXEC_PATH", "C:/elsewhere/libexec"),
    ("GIT_CEILING_DIRECTORIES", "C:/elsewhere"),
];

/// The person's own settings, which git keeps.
const KEPT: &[&str] = &[
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_SSH_COMMAND",
];

/// Takes the lock; the first time, points the process environment at a
/// temporary profile and adds [`INJECTED`].
fn setup() -> (MutexGuard<'static, ()>, &'static Profile) {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = PROFILE.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli_env-profile");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let global = root.join("global.gitconfig");
        std::fs::write(&global, "[acm]\n\tprobe = kept\n").unwrap();
        // SAFETY: every test of this binary holds `LOCK`, so no other
        // thread reads the environment while it changes.
        unsafe {
            std::env::set_var("HOME", &root);
            std::env::set_var("USERPROFILE", &root);
            std::env::set_var("GIT_CONFIG_GLOBAL", &global);
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
            std::env::set_var("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
            for (k, v) in INJECTED {
                std::env::set_var(k, v);
            }
        }
        Profile { root }
    });
    (guard, p)
}

/// A table for the real home (acm's environment is inherited), at the
/// temporary profile.
fn real(p: &Profile) -> Paths {
    let paths = Paths::resolve_with(None, || Some(p.root.clone())).unwrap();
    assert!(!paths.isolated());
    paths
}

fn node() -> LaunchSpec {
    let exe = cli_stub::node_dir().join("node.exe");
    LaunchSpec {
        program: exe.clone(),
        args: Vec::new(),
        found: exe,
    }
}

/// Runs `node -e <code>` with `env`.
fn node_run(code: &str, env: &ChildEnv, limits: RunLimits) -> RunOutput {
    let search = cli::SearchEnv {
        path: std::env::join_paths([cli_stub::node_dir()]).unwrap(),
        pathext: ".EXE".into(),
    };
    cli::run_spec(
        "node",
        &node(),
        &["-e".to_string(), code.to_string()],
        &search,
        env,
        limits,
    )
    .unwrap()
}

/// The variables `names` as a child started with `env` sees them.
fn child_vars(env: &ChildEnv, names: &[&str]) -> serde_json::Value {
    let code = format!(
        "const n={};const o={{}};for(const k of n)o[k]=process.env[k]??null;process.stdout.write(JSON.stringify(o))",
        serde_json::to_string(names).unwrap()
    );
    let out = node_run(&code, env, RunLimits::default());
    assert_eq!(out.code, Some(0), "{out:?}");
    serde_json::from_str(&out.stdout).unwrap()
}

// ---- the lists -----------------------------------------------------------------------

#[test]
fn what_git_never_gets() {
    let (_g, p) = setup();
    let env = real(p).git_env(GitPhase::Read);
    assert!(!env.clear);
    for (k, _) in INJECTED {
        assert!(env.removes(OsStr::new(k)), "{k}");
        // Windows compares names without case.
        assert!(env.removes(OsStr::new(&k.to_ascii_lowercase())), "{k}");
    }
    for k in [
        "GIT_CONFIG_KEY_12",
        "GIT_CONFIG_VALUE_3",
        "GIT_TRACE_PACKET",
        "GIT_TRACE2_PERF",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG",
        "GIT_ASK_YESNO",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    ] {
        assert!(env.removes(OsStr::new(k)), "{k}");
    }
    for k in KEPT.iter().chain(&[
        "GIT_CONFIG_SYSTEM",
        "GIT_SSH",
        "PATH",
        "HOME",
        "GIT_TERMINAL_PROMPT",
    ]) {
        assert!(!env.removes(OsStr::new(k)), "{k}");
    }
    for k in GIT_ENV_REMOVED {
        assert!(env.remove.iter().any(|r| r == k), "{k}");
    }
}

#[test]
fn what_git_is_given() {
    let (_g, p) = setup();
    let get = |env: &ChildEnv, k: &str| {
        env.vars
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.to_string_lossy().into_owned())
    };
    for paths in [real(p), Paths::from_home(&p.root)] {
        let read = paths.git_env(GitPhase::Read);
        let write = paths.git_env(GitPhase::Write);
        for env in [&read, &write] {
            assert_eq!(get(env, "GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
            assert_eq!(get(env, "GCM_INTERACTIVE").as_deref(), Some("never"));
            assert_eq!(get(env, "SSH_ASKPASS_REQUIRE").as_deref(), Some("never"));
            assert_eq!(get(env, "LC_ALL").as_deref(), Some("C"));
            // No object fetched from a partial clone's remote on its own.
            assert_eq!(get(env, "GIT_NO_LAZY_FETCH").as_deref(), Some("1"));
            assert_eq!(env.cwd, None);
        }
        assert_eq!(get(&read, "GIT_OPTIONAL_LOCKS").as_deref(), Some("0"));
        assert_eq!(get(&write, "GIT_OPTIONAL_LOCKS"), None);
    }
    // A fake home: emptied, its own HOME, no system settings, its own
    // global settings file.
    let fake = Paths::from_home(&p.root);
    let env = fake.git_env(GitPhase::Read);
    assert!(env.clear);
    assert_eq!(get(&env, "GIT_CONFIG_NOSYSTEM").as_deref(), Some("1"));
    assert_eq!(
        get(&env, "GIT_CONFIG_GLOBAL").map(PathBuf::from),
        Some(p.root.join(".gitconfig"))
    );
    assert_eq!(get(&env, "HOME").map(PathBuf::from), Some(p.root.clone()));
    assert_eq!(
        get(&env, "USERPROFILE").map(PathBuf::from),
        Some(p.root.clone())
    );
    // A fake home given in the `\\?\` form: git gets it without the prefix
    // (it does not read its settings under one).
    let verbatim = PathBuf::from(format!(r"\\?\{}", p.root.display()));
    let env = Paths::from_home(&verbatim).git_env(GitPhase::Read);
    for var in [
        "HOME",
        "USERPROFILE",
        "GIT_CONFIG_GLOBAL",
        "XDG_CONFIG_HOME",
    ] {
        let v = get(&env, var).unwrap();
        assert!(!v.starts_with(r"\\?\"), "{var}: {v}");
    }
    assert_eq!(get(&env, "HOME").map(PathBuf::from), Some(p.root.clone()));
}

#[test]
fn every_git_command_gets_the_safe_settings() {
    let (_g, p) = setup();
    let hooks = p.root.join("no-hooks");
    let args = cli::git_args(&p.root, &hooks, &["status", "--porcelain=v2"]).unwrap();
    assert_eq!(args[0], "-C");
    assert_eq!(Path::new(&args[1]), p.root);
    assert_eq!(&args[args.len() - 2..], ["status", "--porcelain=v2"]);
    // Hooks only in acm's own folder, given with its drive (W-2): never
    // `/dev/null`, which Git for Windows reads on the current drive.
    let hooks_off = format!("core.hooksPath={}", hooks.display());
    assert!(!args.iter().any(|a| a.contains("/dev/null")), "{args:?}");
    let verbatim = PathBuf::from(format!(r"\\?\{}", hooks.display()));
    assert_eq!(cli::git_hooks_off(&verbatim), hooks_off);
    for want in [
        "core.fsmonitor=false",
        hooks_off.as_str(),
        "credential.interactive=false",
        "http.lowSpeedLimit=1000",
        "http.lowSpeedTime=20",
        "maintenance.auto=false",
        "gc.auto=0",
        "protocol.ext.allow=never",
        "core.askPass=",
        "submodule.recurse=false",
        "fetch.writeCommitGraph=false",
    ] {
        let i = args
            .iter()
            .position(|a| a == want)
            .unwrap_or_else(|| panic!("{want} missing: {args:?}"));
        assert_eq!(args[i - 1], "-c", "{want}");
    }
}

// ---- started commands ------------------------------------------------------------------

/// For the real home a child gets acm's environment less what is removed;
/// what it is given wins; a fake home starts from nothing.
#[test]
fn a_child_sees_what_the_environment_says() {
    let (_g, p) = setup();
    let mut names: Vec<&str> = INJECTED.iter().map(|(k, _)| *k).collect();
    names.extend(KEPT);
    names.extend([
        "GIT_TERMINAL_PROMPT",
        "GIT_OPTIONAL_LOCKS",
        "HOME",
        "SystemRoot",
    ]);
    let got = child_vars(&real(p).git_env(GitPhase::Read), &names);
    for (k, _) in INJECTED {
        assert_eq!(got[k], serde_json::Value::Null, "{k} reached the child");
    }
    for k in KEPT {
        assert!(got[k].is_string(), "{k} did not reach the child");
    }
    assert_eq!(got["GIT_TERMINAL_PROMPT"], "0");
    assert_eq!(got["GIT_OPTIONAL_LOCKS"], "0");
    assert_eq!(
        got["HOME"].as_str().map(PathBuf::from),
        Some(p.root.clone())
    );
    // A fake home: nothing of the process's environment but the basics.
    let got = child_vars(&Paths::from_home(&p.root).git_env(GitPhase::Write), &names);
    for k in KEPT {
        if *k == "GIT_CONFIG_GLOBAL" || *k == "GIT_CONFIG_NOSYSTEM" {
            continue;
        }
        assert_eq!(got[k], serde_json::Value::Null, "{k}");
    }
    assert_eq!(
        got["GIT_CONFIG_GLOBAL"].as_str().map(PathBuf::from),
        Some(p.root.join(".gitconfig"))
    );
    assert!(got["SystemRoot"].is_string());
    // An empty `ChildEnv` passes everything on, as before.
    let got = child_vars(&ChildEnv::default(), &["GIT_DIR"]);
    assert!(got["GIT_DIR"].is_string());
}

#[test]
fn a_command_starts_in_its_folder() {
    let (_g, p) = setup();
    let dir = p.root.join("run");
    std::fs::create_dir_all(&dir).unwrap();
    let env = ChildEnv {
        cwd: Some(dir.clone()),
        ..ChildEnv::default()
    };
    let out = node_run(
        "process.stdout.write(process.cwd())",
        &env,
        RunLimits::default(),
    );
    assert_eq!(
        std::fs::canonicalize(out.stdout.trim()).unwrap(),
        std::fs::canonicalize(&dir).unwrap()
    );
}

/// The end of a long output is kept when asked (an answer printed last).
#[test]
fn the_end_of_the_output_can_be_kept() {
    let (_g, _p) = setup();
    let code = "process.stdout.write('x'.repeat(200000)+'END')";
    let limits = RunLimits {
        max_output: 4096,
        keep_tail: true,
        ..RunLimits::default()
    };
    let out = node_run(code, &ChildEnv::default(), limits);
    assert!(out.truncated);
    assert_eq!(out.stdout.len(), 4096);
    assert!(out.stdout.ends_with("xEND"), "{}", &out.stdout[4000..]);
    let head = node_run(
        code,
        &ChildEnv::default(),
        RunLimits {
            max_output: 4096,
            ..RunLimits::default()
        },
    );
    assert!(head.truncated && !head.stdout.contains("END"));
}

// ---- git itself ------------------------------------------------------------------------

/// With the real git: what a session added does not reach it, the
/// person's global settings do, and the safe settings win. Skipped when
/// git is not on `PATH`.
#[test]
fn git_gets_the_safe_settings_and_not_what_a_session_added() {
    let (_g, p) = setup();
    let paths = real(p);
    let search = paths.cli_search();
    let Ok(spec) = cli::resolve_in("git", &search) else {
        eprintln!("git が見つからないため飛ばします");
        return;
    };
    let repo = p.root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let run = |rest: &[&str]| {
        let args = cli::git_args(&repo, &p.root.join("no-hooks"), rest).unwrap();
        cli::run_spec(
            "git",
            &spec,
            &args,
            &search,
            &paths.git_env(GitPhase::Write),
            RunLimits::default(),
        )
        .unwrap()
    };
    // A repository of its own, so that git looks no further up.
    let out = run(&["init", "-q"]);
    assert_eq!(out.code, Some(0), "{out:?}");
    let get = |key: &str| {
        let out = run(&["config", "--get", key]);
        (out.code, out.stdout.trim().to_string())
    };
    assert_eq!(
        get("acm.injected").0,
        Some(1),
        "GIT_CONFIG_KEY_0 reached git"
    );
    assert_eq!(
        get("acm.param").0,
        Some(1),
        "GIT_CONFIG_PARAMETERS reached git"
    );
    assert_eq!(get("acm.probe"), (Some(0), "kept".to_string()));
    assert_eq!(
        get("core.hooksPath"),
        (
            Some(0),
            p.root.join("no-hooks").to_string_lossy().into_owned()
        )
    );
    assert_eq!(get("protocol.ext.allow"), (Some(0), "never".to_string()));
    assert_eq!(get("core.askPass"), (Some(0), String::new()));
}
