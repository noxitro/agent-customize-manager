//! What a restore switches back (P4b): the plan lists, per asset and
//! harness, the state now and the state after the restore, as the scan
//! would read them.

mod fixture;

use acm_core::model::{HarnessId, Kind};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::write::engine::{self, Effect, Hooks, Plan};
use acm_core::write::toggle::{self, Request};

fn toggle_ok(paths: &Paths, kind: Kind, name: &str, on: bool) -> Plan {
    let r = scan::scan(paths);
    let a = r
        .assets
        .iter()
        .find(|a| a.kind == kind && a.name == name)
        .unwrap();
    let p = toggle::plan_toggle(
        paths,
        &r,
        &Request {
            asset_id: a.id.clone(),
            enabled: on,
            harnesses: None,
        },
    )
    .unwrap();
    engine::apply(paths, &p, &Hooks::default()).unwrap();
    p
}

fn summary(effects: &[Effect]) -> Vec<(String, HarnessId, Option<bool>, Option<bool>)> {
    let mut v: Vec<_> = effects
        .iter()
        .map(|e| {
            (
                e.asset.as_ref().unwrap().name.clone(),
                e.harness,
                e.before,
                e.after,
            )
        })
        .collect();
    v.sort();
    v
}

#[test]
fn restoring_a_switch_lists_what_comes_back() {
    let fx = fixture::build();
    let p = toggle_ok(&fx.paths, Kind::Skill, "linked-skill", false);
    let r = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(
        summary(&r.effects),
        [
            (
                "linked-skill".to_string(),
                HarnessId::Claude,
                Some(false),
                Some(true)
            ),
            (
                "linked-skill".to_string(),
                HarnessId::Copilot,
                Some(false),
                Some(true)
            ),
            (
                "linked-skill".to_string(),
                HarnessId::Opencode,
                Some(false),
                Some(true)
            ),
            (
                "linked-skill".to_string(),
                HarnessId::Codex,
                Some(false),
                Some(true)
            ),
        ]
    );
    let e = &r.effects[0];
    assert_eq!(e.asset.as_ref().unwrap().kind, Kind::Skill);
}

#[test]
fn restoring_a_moved_item_lists_it_as_back_on() {
    let fx = fixture::build();
    let p = toggle_ok(&fx.paths, Kind::Agent, "cop-agent", false);
    let r = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(
        summary(&r.effects),
        [(
            "cop-agent".to_string(),
            HarnessId::Copilot,
            Some(false),
            Some(true)
        )]
    );
    let p = toggle_ok(&fx.paths, Kind::Mcp, "user-srv", false);
    let r = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(
        summary(&r.effects),
        [(
            "user-srv".to_string(),
            HarnessId::Claude,
            Some(false),
            Some(true)
        )]
    );
}

/// Moved aside, put back by a restore, then that restore undone: the item
/// is on now and goes back aside (off), listed under its own name.
#[test]
fn undoing_the_restore_of_a_moved_item_lists_it_as_off() {
    let fx = fixture::build();
    for (kind, name, harness) in [
        (Kind::Agent, "cop-agent", HarnessId::Copilot),
        (Kind::Mcp, "user-srv", HarnessId::Claude),
    ] {
        let p = toggle_ok(&fx.paths, kind, name, false);
        let back = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
        engine::apply(&fx.paths, &back, &Hooks::default()).unwrap();
        let again = engine::plan_restore(&fx.paths, &back.backup_id).unwrap();
        assert_eq!(
            summary(&again.effects),
            [(name.to_string(), harness, Some(true), Some(false))],
            "{name}"
        );
        // And the effect is about the asset that is listed now.
        let now = scan::scan(&fx.paths);
        let id = &now
            .assets
            .iter()
            .find(|a| a.kind == kind && a.name == name)
            .unwrap()
            .id;
        assert_eq!(&again.effects[0].asset.as_ref().unwrap().id, id);
        // Applying it moves the item aside again.
        engine::apply(&fx.paths, &again, &Hooks::default()).unwrap();
        let after = scan::scan(&fx.paths);
        let a = after
            .assets
            .iter()
            .find(|a| a.kind == kind && a.name == name)
            .unwrap();
        assert!(a.stashed, "{name}");
    }
}

/// Restoring the backup of a restore switches it off again.
#[test]
fn restoring_a_restore_lists_the_other_way() {
    let fx = fixture::build();
    let p = toggle_ok(&fx.paths, Kind::Skill, "bad-yaml", false);
    let back = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
    engine::apply(&fx.paths, &back, &Hooks::default()).unwrap();
    let again = engine::plan_restore(&fx.paths, &back.backup_id).unwrap();
    assert_eq!(
        summary(&again.effects),
        [
            (
                "bad-yaml".to_string(),
                HarnessId::Claude,
                Some(true),
                Some(false)
            ),
            (
                "bad-yaml".to_string(),
                HarnessId::Copilot,
                Some(true),
                Some(false)
            ),
            (
                "bad-yaml".to_string(),
                HarnessId::Opencode,
                Some(true),
                Some(false)
            ),
        ]
    );
}
