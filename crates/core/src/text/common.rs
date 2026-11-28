//! Sentences used in more than one area (the scan, the marketplace, the
//! writes), written once. Paths are given in the `~` form.

use crate::text;
use crate::text::Text;

/// A file that could not be read.
pub fn read_failed(p: &str) -> Text {
    text!("{p} を読めませんでした", "Could not read {p}", p = p)
}

/// A file on the deny-list (it may hold credentials).
pub fn read_denied(p: &str) -> Text {
    text!(
        "{p} は読みません(認証情報の可能性があるため)",
        "acm does not read {p} (it may hold credentials)",
        p = p,
    )
}

/// A file over the size limit.
pub fn read_too_large(p: &str) -> Text {
    text!(
        "{p} を読めませんでした(ファイルが大きすぎます)",
        "Could not read {p} (the file is too large)",
        p = p,
    )
}

/// A file that does not parse; `kind` is `"JSON"` or `"JSONC"`.
pub fn invalid_json(p: &str, kind: &str) -> Text {
    text!(
        "{p} を読めませんでした({kind} の形式が正しくありません)",
        "Could not read {p} (it is not valid {kind})",
        p = p,
        kind = kind,
    )
}

/// A TOML file that does not parse.
pub fn invalid_toml(p: &str) -> Text {
    text!(
        "{p} を読めませんでした(TOML の形式が正しくありません)",
        "Could not read {p} (it is not valid TOML)",
        p = p,
    )
}

/// A folder that could not be listed.
pub fn dir_unreadable(p: &str) -> Text {
    text!(
        "{p} を読めませんでした",
        "Could not read the folder {p}",
        p = p
    )
}

/// A link whose target is missing.
pub fn link_broken(p: &str) -> Text {
    text!(
        "{p} のリンク先が見つかりません",
        "The target of the link {p} was not found",
        p = p,
    )
}

/// An MCP server entry that is not shaped like one.
pub fn mcp_shape(config: &str, name: &str) -> Text {
    text!(
        "{config} の MCP サーバー「{name}」の設定が想定と違う形式です",
        "The MCP server “{name}” in {config} is not set up in a form acm knows",
        config = config,
        name = name,
    )
}

/// `~/.acm/disabled/ledger.json` does not parse.
pub fn ledger_invalid() -> Text {
    text!(
        "~/.acm/disabled/ledger.json の形式が正しくありません",
        "~/.acm/disabled/ledger.json is not valid"
    )
}

/// `~/.acm/disabled/ledger.json` could not be read.
pub fn ledger_unreadable() -> Text {
    text!(
        "~/.acm/disabled/ledger.json を読めませんでした",
        "Could not read ~/.acm/disabled/ledger.json"
    )
}

/// A fetched response could not be saved under `~/.acm/cache`.
pub fn cache_save_failed() -> Text {
    text!(
        "取得した内容をキャッシュに保存できませんでした",
        "Could not save what was fetched to the cache"
    )
}

/// A backup that is not there (restoring it, or planning to).
pub fn backup_not_found() -> Text {
    text!(
        "このバックアップは見つかりません",
        "This backup was not found"
    )
}

/// A marketplace without its `marketplace.json`; `p` names the marketplace.
pub fn marketplace_json_missing(p: &str) -> Text {
    text!(
        "{p}: marketplace.json が見つかりません",
        "{p}: marketplace.json was not found",
        p = p,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Japanese is the wording used before the English was added.
    #[test]
    fn japanese_is_unchanged() {
        let p = "~/x.json";
        assert_eq!(read_failed(p).ja(), "~/x.json を読めませんでした");
        assert_eq!(
            read_denied(p).ja(),
            "~/x.json は読みません(認証情報の可能性があるため)"
        );
        assert_eq!(
            read_too_large(p).ja(),
            "~/x.json を読めませんでした(ファイルが大きすぎます)"
        );
        assert_eq!(
            invalid_json(p, "JSONC").ja(),
            "~/x.json を読めませんでした(JSONC の形式が正しくありません)"
        );
        assert_eq!(
            invalid_toml(p).ja(),
            "~/x.json を読めませんでした(TOML の形式が正しくありません)"
        );
        assert_eq!(dir_unreadable(p).ja(), "~/x.json を読めませんでした");
        assert_eq!(link_broken(p).ja(), "~/x.json のリンク先が見つかりません");
        assert_eq!(
            mcp_shape(p, "s").ja(),
            "~/x.json の MCP サーバー「s」の設定が想定と違う形式です"
        );
        assert_eq!(
            marketplace_json_missing("m").ja(),
            "m: marketplace.json が見つかりません"
        );
        assert_eq!(backup_not_found().ja(), "このバックアップは見つかりません");
    }

    #[test]
    fn every_sentence_has_english() {
        let all = [
            read_failed("p"),
            read_denied("p"),
            read_too_large("p"),
            invalid_json("p", "JSON"),
            invalid_toml("p"),
            dir_unreadable("p"),
            link_broken("p"),
            mcp_shape("p", "n"),
            ledger_invalid(),
            ledger_unreadable(),
            cache_save_failed(),
            backup_not_found(),
            marketplace_json_missing("p"),
        ];
        for t in &all {
            assert!(!t.ja().is_empty() && !t.en().is_empty(), "{t:?}");
            assert!(crate::text::has_japanese(t.ja()), "{t:?}");
            assert!(!crate::text::has_japanese(t.en()), "{t:?}");
        }
    }
}
