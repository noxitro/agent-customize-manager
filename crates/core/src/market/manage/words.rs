//! The sentences of the marketplaces' plans and results (stage M), in both
//! languages. Names, sources and the CLIs' output are never translated:
//! they come in as arguments, masked first. No sentence names a button.
//!
//! The foundation (unit MF) has the few its checks and refusals need; the
//! rest (rows, plans, results, the CLIs' failure codes) is unit MD's.

use crate::model::HarnessId;
use crate::text::Text;

use super::MarketAction;

/// What the skeletons answer until their unit is in.
pub fn not_yet() -> Text {
    crate::text!(
        "marketplace のこの操作には、acm はまだ対応していません",
        "acm does not support this marketplace operation yet"
    )
}

/// Why acm does not restore the backup of a marketplace's command.
pub fn not_restorable(action: MarketAction) -> Text {
    match action {
        MarketAction::Add | MarketAction::Remove => crate::text!(
            "公式の CLI で追加・削除した marketplace は、acm では戻せません(CLI が写しを作ったり消したりし、プラグインの記録も変えるため)",
            "acm cannot restore a marketplace added or removed by the official CLI (the CLI creates or deletes copies and changes plugin records)"
        ),
        MarketAction::List => crate::text!(
            "公式の CLI に marketplace の一覧を問い合わせたときの記録は、acm では戻せません(CLI が写しを片付けることがあるため)",
            "acm cannot restore what happened when the official CLI was asked for its list of marketplaces (the CLI may clear copies)"
        ),
    }
}

/// A command acm did not make for a marketplace (its harness, its CLI or
/// its folder is not the one acm uses).
pub fn not_a_market_command() -> Text {
    crate::text!(
        "acm が作った marketplace のコマンドではないため、実行しません",
        "acm does not run it because it is not a marketplace command acm made"
    )
}

/// A harness whose marketplaces acm does not manage.
pub fn not_a_market_harness(harness: HarnessId) -> Text {
    crate::text!(
        "{harness} の marketplace は、acm では扱いません",
        "acm does not manage the marketplaces of {harness}",
        harness = harness,
    )
}

/// Only Copilot is asked for its own list.
pub fn list_copilot_only() -> Text {
    crate::text!(
        "marketplace の一覧を問い合わせるのは Copilot だけです",
        "acm asks only Copilot for its list of marketplaces"
    )
}

/// The environment variable `var` moves what the CLI `program` writes
/// away from where acm reads.
pub fn cli_moved(var: &str, program: &str) -> Text {
    crate::text!(
        "環境変数 {var} が設定されていて、CLI({program})が書く場所と acm が読む場所が食い違うため、marketplace の操作に CLI を起動しません",
        "acm does not start the CLI ({program}) for marketplaces because the environment variable {var} is set, so the CLI writes somewhere other than where acm reads",
        var = var,
        program = program,
    )
}
