//! The sentences of `acm_core::cli` and `acm_core::paths` in English: every
//! variant of `ResolveError`, `UnsupportedReason`, `RunError` and
//! `PathsError` has both languages, and no absolute path or user folder
//! name reaches the screen.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use acm_core::cli::{self, ResolveError, RunError, SearchEnv, UnsupportedReason};
use acm_core::paths::{Paths, PathsError};
use acm_core::text::{Text, has_japanese};

/// A home that does not exist (nothing is read from it).
const HOME: &str = r"C:\Users\someone";

fn paths() -> Paths {
    Paths::from_home(PathBuf::from(HOME))
}

/// Both languages are there, the English has no Japanese and is not the
/// Japanese.
fn check(t: &Text, what: &str) {
    assert!(!t.ja().is_empty(), "{what}: no Japanese: {t:?}");
    assert!(!t.en().is_empty(), "{what}: no English: {t:?}");
    assert!(has_japanese(t.ja()), "{what}: {t:?}");
    assert!(
        !has_japanese(t.en()),
        "{what}: Japanese in the English: {t:?}"
    );
    assert_ne!(t.ja(), t.en(), "{what}");
}

/// The user folder names of the samples.
fn names_a_user(s: &str) -> bool {
    ["someone", r"Users\other", "Users/other"]
        .iter()
        .any(|n| s.contains(n))
}

/// No absolute path of the home and no user folder name, in either language.
fn no_absolute_paths(t: &Text, what: &str) {
    for s in [t.ja(), t.en()] {
        assert!(!names_a_user(s), "{what}: {s}");
        assert!(!s.contains(r"C:\"), "{what}: {s}");
        assert!(!s.contains("C:/Users"), "{what}: {s}");
    }
}

const REASONS: [UnsupportedReason; 15] = {
    use UnsupportedReason::*;
    [
        FileType,
        ShimUnreadable,
        ShimTooLarge,
        ShimNotUtf8,
        ShimLocation,
        TargetPath,
        TargetMissing,
        TargetNotExe,
        NotAShim,
        Mismatch,
        NoTarget,
        NotRelative,
        Expansion,
        NotNode,
        ExtraArgs,
    ]
};

/// No wildcard: a new reason fails to compile here until it is listed.
fn reason_index(r: UnsupportedReason) -> usize {
    use UnsupportedReason::*;
    match r {
        FileType => 0,
        ShimUnreadable => 1,
        ShimTooLarge => 2,
        ShimNotUtf8 => 3,
        ShimLocation => 4,
        TargetPath => 5,
        TargetMissing => 6,
        TargetNotExe => 7,
        NotAShim => 8,
        Mismatch => 9,
        NoTarget => 10,
        NotRelative => 11,
        Expansion => 12,
        NotNode => 13,
        ExtraArgs => 14,
    }
}

fn resolve_index(e: &ResolveError) -> usize {
    match e {
        ResolveError::NotAllowed(_) => 0,
        ResolveError::NotFound(_) => 1,
        ResolveError::Unsupported { .. } => 2,
        ResolveError::NodeNotFound { .. } => 3,
    }
}

fn run_index(e: &RunError) -> usize {
    match e {
        RunError::Resolve(_) => 0,
        RunError::Spawn(_) => 1,
        RunError::Job(_) => 2,
        RunError::Timeout(..) => 3,
    }
}

fn paths_index(e: &PathsError) -> usize {
    match e {
        PathsError::NoHome => 0,
    }
}

/// Every `ResolveError`, with paths under the home, outside it in another
/// user's folder, and elsewhere.
fn resolve_samples() -> Vec<ResolveError> {
    let under_home = Path::new(HOME).join(r"AppData\Roaming\npm\claude.cmd");
    let other_user = PathBuf::from(r"D:\Users\other\bin\gh.cmd");
    let mut v = vec![
        ResolveError::NotAllowed("powershell".into()),
        ResolveError::NotFound("codex".into()),
        ResolveError::NodeNotFound {
            shim: under_home.clone(),
        },
        ResolveError::NodeNotFound {
            shim: other_user.clone(),
        },
    ];
    for (i, r) in REASONS.into_iter().enumerate() {
        let path = if i % 2 == 0 {
            under_home.clone()
        } else {
            other_user.clone()
        };
        v.push(ResolveError::Unsupported { path, reason: r });
    }
    v
}

fn run_samples() -> Vec<RunError> {
    vec![
        RunError::Resolve(ResolveError::NotFound("claude".into())),
        RunError::Spawn("claude".into()),
        RunError::Job("copilot".into()),
        RunError::Timeout("claude".into(), 1),
        RunError::Timeout("claude".into(), 90),
    ]
}

#[test]
fn every_variant_has_english() {
    let paths = paths();

    let seen: BTreeSet<usize> = REASONS.into_iter().map(reason_index).collect();
    assert_eq!(seen, (0..15).collect());
    for r in REASONS {
        check(&r.text(), &format!("{r:?}"));
    }

    let samples = resolve_samples();
    let seen: BTreeSet<usize> = samples.iter().map(resolve_index).collect();
    assert_eq!(seen, (0..4).collect());
    for e in &samples {
        let t = e.text(&paths);
        check(&t, &format!("{e:?}"));
        no_absolute_paths(&t, &format!("{e:?}"));
        // Display: the Japanese, masked.
        let d = e.to_string();
        assert!(has_japanese(&d) && !names_a_user(&d), "{d}");
    }

    let samples = run_samples();
    let seen: BTreeSet<usize> = samples.iter().map(run_index).collect();
    assert_eq!(seen, (0..4).collect());
    for e in &samples {
        let t = e.text(&paths);
        check(&t, &format!("{e:?}"));
        no_absolute_paths(&t, &format!("{e:?}"));
        assert!(has_japanese(&e.to_string()), "{e:?}");
    }

    let samples = [PathsError::NoHome];
    let seen: BTreeSet<usize> = samples.iter().map(paths_index).collect();
    assert_eq!(seen, (0..1).collect());
    for e in &samples {
        check(&e.text(), &format!("{e:?}"));
        assert_eq!(e.to_string(), e.text().ja());
    }
}

/// The screen shows `~` for the home and `<user>` for another user's folder.
#[test]
fn paths_are_shown_from_the_home() {
    let paths = paths();
    let e = ResolveError::Unsupported {
        path: Path::new(HOME).join(r"AppData\Roaming\npm\claude.cmd"),
        reason: UnsupportedReason::TargetMissing,
    };
    let t = e.text(&paths);
    assert_eq!(
        t.ja(),
        "~/AppData/Roaming/npm/claude.cmd の起動方法を解釈できません: シムの参照先が見つかりません"
    );
    assert_eq!(
        t.en(),
        "acm cannot tell how to start ~/AppData/Roaming/npm/claude.cmd: the file the shim points to was not found"
    );
    // Logs and tests: the path as it is, the user folder masked.
    assert_eq!(
        e.to_string(),
        r"C:\Users\<user>\AppData\Roaming\npm\claude.cmd の起動方法を解釈できません: シムの参照先が見つかりません"
    );

    let e = ResolveError::NodeNotFound {
        shim: PathBuf::from(r"D:\Users\other\bin\gh.cmd"),
    };
    let t = e.text(&paths);
    assert_eq!(
        t.ja(),
        "node.exe が見つかりません(シム: D:/Users/<user>/bin/gh.cmd)"
    );
    assert_eq!(
        t.en(),
        "node.exe was not found (shim: D:/Users/<user>/bin/gh.cmd)"
    );
    // A run error passes the paths on.
    let t = RunError::Resolve(e).text(&paths);
    assert_eq!(
        t.en(),
        "node.exe was not found (shim: D:/Users/<user>/bin/gh.cmd)"
    );
}

/// The Japanese is the wording used before the English was added.
#[test]
fn japanese_is_unchanged() {
    let paths = paths();
    assert_eq!(
        ResolveError::NotFound("codex".into()).text(&paths).ja(),
        "CLI が見つかりません: codex"
    );
    assert_eq!(
        ResolveError::NotAllowed("powershell".into()).to_string(),
        "許可されていないコマンドです: powershell"
    );
    assert_eq!(
        RunError::Spawn("claude".into()).to_string(),
        "claude を起動できませんでした"
    );
    assert_eq!(
        RunError::Job("claude".into()).to_string(),
        "claude を止める仕組み(ジョブオブジェクト)に入れられなかったため、実行しませんでした"
    );
    assert_eq!(
        RunError::Timeout("claude".into(), 90).to_string(),
        "claude が 90 秒以内に終わらなかったため、止めました"
    );
    assert_eq!(
        PathsError::NoHome.to_string(),
        "ホームディレクトリが見つかりません(ACM_HOME も未設定です)"
    );
}

#[test]
fn english_plurals_are_their_own_sentences() {
    let paths = paths();
    assert_eq!(
        RunError::Timeout("claude".into(), 1).text(&paths).en(),
        "claude did not finish within 1 second, so acm stopped it"
    );
    assert_eq!(
        RunError::Timeout("claude".into(), 90).text(&paths).en(),
        "claude did not finish within 90 seconds, so acm stopped it"
    );
    assert_eq!(
        RunError::Timeout("claude".into(), 1).text(&paths).ja(),
        "claude が 1 秒以内に終わらなかったため、止めました"
    );
}

/// A resolution that fails for real carries the parser's reason.
#[test]
fn a_plain_batch_file_is_not_a_shim() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("gh.bat"), "@echo off\r\necho hi\r\n").unwrap();
    let env = SearchEnv {
        path: std::env::join_paths([&bin]).unwrap(),
        pathext: ".EXE;.BAT;.CMD".into(),
    };
    let e = cli::resolve_in("gh", &env).unwrap_err();
    assert_eq!(
        e,
        ResolveError::Unsupported {
            path: bin.join("gh.bat"),
            reason: UnsupportedReason::NotAShim,
        }
    );
    let t = e.text(&Paths::from_home(tmp.path()));
    assert_eq!(
        t.en(),
        "acm cannot tell how to start ~/bin/gh.bat: it is not recognized as an npm shim"
    );
    assert_eq!(
        t.ja(),
        "~/bin/gh.bat の起動方法を解釈できません: npm のシムとして認識できません"
    );
}
