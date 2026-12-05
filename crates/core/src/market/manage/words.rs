//! The sentences of the marketplaces' rows, plans and results (stage M), in
//! both languages. Names, sources and the CLIs' output are never translated:
//! they come in as arguments, masked first (paths in the `~` form, URLs
//! through [`crate::scan::mcp::mask_url`]). No sentence names a button, and
//! none holds a date or a time.
//!
//! - top level: why acm does nothing at all (its own checks and refusals);
//! - [`input`]: why a source typed for an addition is refused
//!   ([`super::source`]);
//! - [`row`]: what a row says about itself, and why it cannot be removed;
//! - [`reason`]: why acm cannot add or remove at all, or not this one;
//! - [`plan`]: the confirmation screen (how the source is read, what the CLI
//!   is expected to rewrite, what it connects to, the cautions);
//! - [`result`]: what a run that succeeded says;
//! - [`fail`]: why a run did not succeed;
//! - [`manual`]: commands for the person to run (not translated, for
//!   PowerShell).

use crate::market::model::MarketSourceKind;
use crate::market::text::line;
use crate::model::HarnessId;
use crate::scan::mcp::mask_urls_in;
use crate::scan::util::mask_user_dirs;
use crate::text;
use crate::text::{Sep, Text};

use super::MarketAction;

/// Characters of a name or a path kept in a sentence.
const MAX_NAME: usize = 200;

/// A name or a path, on one short line.
fn one(s: &str) -> String {
    line(s, MAX_NAME)
}

/// A message a CLI printed, as it may be shown: addresses masked, other
/// user folders hidden, one short line. (The caller replaces the home with
/// `~` before.)
fn printed(s: &str) -> String {
    line(&mask_user_dirs(&mask_urls_in(s)), 400)
}

/// Names joined for a sentence, each on one short line.
fn names(all: &[String]) -> Text {
    let all: Vec<String> = all.iter().map(|n| one(n)).collect();
    text::list(&all, Sep::Comma)
}

/// What the skeletons answer until their unit is in.
pub fn not_yet() -> Text {
    text!(
        "marketplace のこの操作には、acm はまだ対応していません",
        "acm does not support this marketplace operation yet"
    )
}

/// Why acm does not restore the backup of a marketplace's command.
pub fn not_restorable(action: MarketAction) -> Text {
    match action {
        MarketAction::Add | MarketAction::Remove => text!(
            "公式の CLI で追加・削除した marketplace は、acm では戻せません(CLI が写しを作ったり消したりし、プラグインの記録も変えるため)",
            "acm cannot restore a marketplace added or removed by the official CLI (the CLI creates or deletes copies and changes plugin records)"
        ),
        MarketAction::List => text!(
            "公式の CLI に marketplace の一覧を問い合わせたときの記録は、acm では戻せません(CLI が写しを片付けることがあるため)",
            "acm cannot restore what happened when the official CLI was asked for its list of marketplaces (the CLI may clear copies)"
        ),
    }
}

/// A command acm did not make for a marketplace (its harness, its CLI or
/// its folder is not the one acm uses).
pub fn not_a_market_command() -> Text {
    text!(
        "acm が作った marketplace のコマンドではないため、実行しません",
        "acm does not run it because it is not a marketplace command acm made"
    )
}

/// A harness whose marketplaces acm does not manage.
pub fn not_a_market_harness(harness: HarnessId) -> Text {
    text!(
        "{harness} の marketplace は、acm では扱いません",
        "acm does not manage the marketplaces of {harness}",
        harness = harness,
    )
}

/// Only Copilot is asked for its own list.
pub fn list_copilot_only() -> Text {
    text!(
        "marketplace の一覧を問い合わせるのは Copilot だけです",
        "acm asks only Copilot for its list of marketplaces"
    )
}

/// The environment variable `var` moves what the CLI `program` writes
/// away from where acm reads.
pub fn cli_moved(var: &str, program: &str) -> Text {
    text!(
        "環境変数 {var} が設定されていて、CLI({program})が書く場所と acm が読む場所が食い違うため、marketplace の操作に CLI を起動しません",
        "acm does not start the CLI ({program}) for marketplaces because the environment variable {var} is set, so the CLI writes somewhere other than where acm reads",
        var = var,
        program = program,
    )
}

/// Why a source typed for an addition is refused. None of these quotes the
/// URL typed: it may hold a credential.
pub mod input {
    use super::*;

    pub fn empty() -> Text {
        text!("取得元を入力してください", "Enter a source")
    }

    pub fn too_long(max: usize) -> Text {
        text!(
            "取得元は {max} 文字までです",
            "A source can be at most {max} characters long",
            max = max,
        )
    }

    pub fn control() -> Text {
        text!(
            "制御文字や見えない文字を含む取得元は受け付けません",
            "acm does not accept a source with control or invisible characters"
        )
    }

    pub fn leading_dash() -> Text {
        text!(
            "- で始まる取得元は受け付けません(CLI の引数と読まれるため)",
            "acm does not accept a source that starts with - (the CLI would read it as an option)"
        )
    }

    pub fn verbatim() -> Text {
        text!(
            r"\\?\ や \\.\ で始まるパスは受け付けません(ドライブ名からのパスで指定してください)",
            r"acm does not accept a path starting with \\?\ or \\.\ (give the path from its drive letter)"
        )
    }

    pub fn network() -> Text {
        text!(
            "ネットワーク上の場所は受け付けません(切断中に待たされるおそれがあるため)",
            "acm does not accept a location on the network (acm could hang while it is disconnected)"
        )
    }

    pub fn not_fixed_drive() -> Text {
        text!(
            "固定ドライブではない場所(取り外しできるドライブや光学ドライブなど)は受け付けません",
            "acm does not accept a location outside a fixed drive (a removable or optical drive, for example)"
        )
    }

    pub fn tilde() -> Text {
        text!(
            "~ で始まるパスは受け付けません(ドライブ名からの絶対パスで指定してください)",
            "acm does not accept a path that starts with ~ (give the full path from its drive letter)"
        )
    }

    pub fn file_url() -> Text {
        text!(
            "file:// の URL は受け付けません",
            "acm does not accept a file:// URL"
        )
    }

    pub fn http_url() -> Text {
        text!(
            "http:// の URL は受け付けません(https の URL を指定してください)",
            "acm does not accept an http:// URL (give an https URL)"
        )
    }

    pub fn ssh() -> Text {
        text!(
            "ssh の形の取得元は受け付けません(窓の無い実行で、ホスト鍵の確認やパスフレーズで止まるおそれがあるため)",
            "acm does not accept an ssh source (a run without a window could stop at a host key check or a passphrase)"
        )
    }

    pub fn other_scheme() -> Text {
        text!(
            "URL は https だけを受け付けます",
            "acm accepts https URLs only"
        )
    }

    pub fn relative() -> Text {
        text!(
            "相対パスは受け付けません(ドライブ名からの絶対パスで指定してください)",
            "acm does not accept a relative path (give the full path from its drive letter)"
        )
    }

    pub fn unknown_form() -> Text {
        text!(
            "取得元の形が分かりません(owner/repo、https の URL、この PC の絶対パスのどれかで指定してください)",
            "acm cannot tell what this source is (give owner/repo, an https URL, or the full path on this PC)"
        )
    }

    /// `owner/repo#ref` or `owner/repo@ref` typed as the source.
    pub fn ref_in_source() -> Text {
        text!(
            "ブランチやタグは、取得元に付けずに別の欄で指定してください",
            "Give the branch or tag in its own field, not as part of the source"
        )
    }

    pub fn url_credentials() -> Text {
        text!(
            "ユーザー情報やクエリを含む URL は受け付けません(認証情報が含まれることがあるため)",
            "acm does not accept a URL with user information or a query (it may hold credentials)"
        )
    }

    pub fn url_fragment() -> Text {
        text!(
            "# を含む URL は受け付けません(ブランチやタグは別の欄で指定してください)",
            "acm does not accept a URL with # (give a branch or tag in its own field)"
        )
    }

    /// A host or a port that is not letters, digits, dots and hyphens, a
    /// space or a backslash in the URL.
    pub fn url_form() -> Text {
        text!(
            "URL の形が正しくありません(ホスト名は英数字・点・ハイフン、ポートは数字だけで、空白と \\ は使えません)",
            "The URL is not valid (a host name takes letters, digits, dots and hyphens, a port takes digits, and spaces and \\ are not allowed)"
        )
    }

    pub fn url_dots() -> Text {
        text!(
            "パスに .. を含む URL は受け付けません",
            "acm does not accept a URL with .. in its path"
        )
    }

    pub fn path_dots() -> Text {
        text!(
            ".. を含むパスは受け付けません",
            "acm does not accept a path with .. in it"
        )
    }

    /// `#` in a local path (the CLIs may read what follows as a ref).
    pub fn path_hash() -> Text {
        text!(
            "# を含むパスは受け付けません(CLI がブランチやタグの指定と読むおそれがあるため)",
            "acm does not accept a path with # (the CLI could read it as a branch or tag)"
        )
    }

    pub fn path_missing(p: &str) -> Text {
        text!("{p} が見つかりません", "{p} was not found", p = one(p))
    }

    /// A file given where the harness takes a folder only.
    pub fn folder_only(harness: HarnessId) -> Text {
        text!(
            "{harness} にはフォルダーを指定してください(ファイルを受け付けるのは Claude Code だけです)",
            "Give {harness} a folder (only Claude Code takes a file)",
            harness = harness,
        )
    }

    /// Claude Code: a file that is not `*.json`.
    pub fn not_json_file() -> Text {
        text!(
            "ファイルを指定するときは、marketplace.json の形の .json ファイルにしてください",
            "A file given as a source must be a .json file in the marketplace.json form"
        )
    }

    pub fn manifest_missing() -> Text {
        text!(
            "このフォルダーに marketplace.json が見つかりません",
            "No marketplace.json was found in this folder"
        )
    }

    pub fn manifest_no_name(p: &str) -> Text {
        text!("{p} に name がありません", "{p} has no name", p = one(p))
    }

    pub fn manifest_no_plugins(p: &str) -> Text {
        text!(
            "{p} に plugins の一覧がありません",
            "{p} has no list of plugins",
            p = one(p),
        )
    }

    /// A name acm does not pass to the CLI.
    pub fn name_invalid(harness: HarnessId, name: &str) -> Text {
        let name = one(name);
        match harness {
            HarnessId::Codex => text!(
                "名前「{name}」は使えません(Codex の marketplace の名前は、英数字で始まる、英数字・下線・ハイフンの 64 文字まで)",
                "The name “{name}” cannot be used (a Codex marketplace name starts with a letter or digit and takes letters, digits, underscores and hyphens, 64 characters at most)",
                name = name,
            ),
            _ => text!(
                "名前「{name}」は使えません(marketplace の名前は、英数字で始まる、英数字・点・下線・ハイフンの 64 文字までで、.. は使えません)",
                "The name “{name}” cannot be used (a marketplace name starts with a letter or digit and takes letters, digits, dots, underscores and hyphens, 64 characters at most, without ..)",
                name = name,
            ),
        }
    }

    pub fn reserved(name: &str) -> Text {
        text!(
            "名前「{name}」は予約されているため、追加できません",
            "The name “{name}” is reserved, so it cannot be added",
            name = one(name),
        )
    }

    pub fn exists(name: &str) -> Text {
        text!(
            "「{name}」はすでに登録されています",
            "“{name}” is already registered",
            name = one(name),
        )
    }

    pub fn ref_invalid() -> Text {
        text!(
            "ブランチかタグの名前が正しくありません(英数字と . _ / - の 100 文字までで、- や / で始まらず、.. と // を含まず、/ や .lock で終わらないもの)",
            "The branch or tag name is not valid (letters, digits and . _ / -, 100 characters at most, not starting with - or /, without .. or //, not ending with / or .lock)"
        )
    }

    /// The form of source takes no branch or tag with this CLI.
    pub fn ref_not_taken(harness: HarnessId) -> Text {
        match harness {
            HarnessId::Copilot => text!(
                "Copilot でブランチやタグを指定できるのは、owner/repo の取得元だけです",
                "Copilot takes a branch or tag only for an owner/repo source"
            ),
            _ => text!(
                "{harness} でブランチやタグを指定できるのは、git の取得元(owner/repo か git の URL)だけです",
                "{harness} takes a branch or tag only for a git source (owner/repo or a git URL)",
                harness = harness,
            ),
        }
    }
}

/// What a row of a marketplace says about itself, and why acm does not
/// remove it. Paths are given in the `~` form.
pub mod row {
    use super::*;

    /// Claude Code: declared in `settings.json` and not fetched (a message).
    pub fn declared_only() -> Text {
        text!(
            "設定で宣言されているだけで、Claude Code はまだ取得していません。サインインが要るか、つながらない可能性があります",
            "It is only declared in the settings and Claude Code has not fetched it yet. It may need you to sign in, or it may be unreachable"
        )
    }

    /// Why a declaration only cannot be removed (the row's message says
    /// that it is one).
    pub fn declared_only_reason() -> Text {
        text!(
            "取得していないため、CLI では削除できません",
            "It has not been fetched, so the CLI cannot remove it"
        )
    }

    /// Where to take a declaration out by hand.
    pub fn declared_only_by_hand(file: &str, name: &str) -> Text {
        text!(
            "手で外すときは、{file} の extraKnownMarketplaces.{name} を削除します",
            "To remove it by hand, delete extraKnownMarketplaces.{name} from {file}",
            file = one(file),
            name = one(name),
        )
    }

    /// Claude Code's built-in directory: why acm does not remove it.
    pub fn built_in() -> Text {
        text!(
            "Claude Code に組み込みの marketplace のため、acm では削除しません",
            "It is built into Claude Code, so acm does not remove it"
        )
    }

    /// Marketplaces synced from claude.ai (a note of the harness).
    pub fn claudeai_synced() -> Text {
        text!(
            "claude.ai から同期した marketplace があります。acm はまだ読みません(ファイルの形を確かめていないため)",
            "There are marketplaces synced from claude.ai. acm does not read them yet (it has not checked the form of the file)"
        )
    }

    /// Two entries whose names differ only in case share one row id.
    pub fn same_name_other_case() -> Text {
        text!(
            "大文字と小文字だけが違う名前がほかにあるため、acm では削除しません",
            "acm does not remove it because another name differs from it only in letter case"
        )
    }

    /// A recorded name acm does not pass to a CLI.
    pub fn name_not_passable() -> Text {
        text!(
            "名前に CLI へ渡せない文字があるか、長すぎるため、acm では削除しません",
            "acm does not remove it because its name is too long or has characters acm does not pass to the CLI"
        )
    }

    /// Copilot's default marketplace.
    pub fn copilot_default() -> Text {
        text!(
            "Copilot の既定の marketplace は削除できません",
            "Copilot’s default marketplace cannot be removed"
        )
    }

    /// Copilot: a copy in its cache, registration unknown (why it is not
    /// removed).
    pub fn copy_only() -> Text {
        text!(
            "写しはありますが、登録されているかは分かりません(acm は config.json を読みません)",
            "There is a copy, but acm cannot tell whether it is registered (acm does not read config.json)"
        )
    }

    /// Copilot: only its CLI's list names it (a message).
    pub fn cli_only() -> Text {
        text!(
            "古い登録(config.json)か、組織・Team の marketplace です",
            "It is an older registration (config.json), or a marketplace of your organization or team"
        )
    }

    /// Copilot: a registration its CLI's list does not name.
    pub fn not_listed_by_copilot() -> Text {
        text!(
            "Copilot の一覧に出ません",
            "It does not appear in Copilot’s list"
        )
    }

    /// Copilot: an `npm` entry (measured: all of settings.json's are dropped).
    pub fn copilot_npm(name: &str) -> Text {
        text!(
            "Copilot が受け付けない種類の項目(「{name}」)があります。このままだと、Copilot は settings.json で足した marketplace をすべて読みません",
            "There is an entry of a kind Copilot does not accept (“{name}”). As it is, Copilot reads none of the marketplaces added in settings.json",
            name = one(name),
        )
    }

    /// Another kind acm has not tried (said behind the marketplace's name).
    pub fn copilot_unknown_kind() -> Text {
        text!(
            "この種類の marketplace は読めません(Copilot が受け付けるか、acm は確かめていません)",
            "acm cannot read this kind of marketplace (it has not checked whether Copilot accepts it)"
        )
    }

    /// An entry of a kind acm does not handle.
    pub fn unsupported_by_hand(file: &str, name: &str) -> Text {
        text!(
            "acm の扱わない種類のため、削除しません。外すときは {file} の extraKnownMarketplaces.{name} を手で削除します",
            "acm does not remove a kind it does not handle. To remove it, delete extraKnownMarketplaces.{name} from {file} by hand",
            file = one(file),
            name = one(name),
        )
    }

    /// acm's fetch without a sign-in was answered 404 or 403 (Copilot may
    /// still fetch it with a sign-in).
    pub fn inaccessible(harness: HarnessId) -> Text {
        match harness {
            HarnessId::Copilot => text!(
                "acm からは取得できませんでした。非公開か、存在しない可能性があります。Copilot はサインインしていれば取得できることがあります",
                "acm could not fetch it. It may be private or may not exist. Copilot may be able to fetch it if you are signed in"
            ),
            _ => text!(
                "acm からは取得できませんでした。非公開か、存在しない可能性があります",
                "acm could not fetch it. It may be private or may not exist"
            ),
        }
    }

    /// Codex's curated default.
    pub fn codex_default() -> Text {
        text!(
            "Codex が自分で同期する既定の marketplace のため、削除できません",
            "It is the default marketplace Codex syncs itself, so it cannot be removed"
        )
    }

    /// Codex's personal marketplace.
    pub fn codex_personal() -> Text {
        text!(
            "config.toml に登録されていない個人の marketplace のため、CLI では削除できません",
            "It is your personal marketplace, not registered in config.toml, so the CLI cannot remove it"
        )
    }

    /// `HOME` is set and is not acm's `~`: Codex looks there.
    pub fn codex_home_differs(home: &str) -> Text {
        text!(
            "環境変数 HOME が設定されているため、Codex が読む個人の marketplace は {home} の下です(acm の ~ とは別の場所)",
            "Because the environment variable HOME is set, Codex reads the personal marketplace under {home} (not under acm’s ~)",
            home = one(home),
        )
    }

    /// A file of a copy reached through a link inside it.
    pub fn link_on_the_way(p: &str) -> Text {
        text!(
            "{p} は読みません(写しの中のリンクを通るため)",
            "acm does not read {p} (it is reached through a link inside the copy)",
            p = one(p),
        )
    }
}

/// Why acm cannot add or remove marketplaces of a harness, or not remove a
/// particular one.
pub mod reason {
    use super::*;

    /// The CLI was not found (`cli` is its product name).
    pub fn cli_missing(cli: &str) -> Text {
        text!(
            "{cli} の CLI が見つからないため、acm からは追加も削除もできません",
            "acm cannot add or remove marketplaces because the {cli} CLI was not found",
            cli = one(cli),
        )
    }

    /// Codex has no CLI on `PATH`, for a row acm could otherwise remove.
    pub fn cli_missing_codex() -> Text {
        text!(
            "codex の CLI が見つからないため、acm からは追加も削除もできません。codex が PATH にあれば、手で打つコマンドで削除できます",
            "acm cannot add or remove marketplaces because the codex CLI was not found. With codex on PATH, you can remove it with the command to run yourself"
        )
    }

    /// A settings file acm needs for the decision cannot be read.
    pub fn settings_unreadable() -> Text {
        text!(
            "設定のファイルを読めないため、acm では削除しません",
            "acm does not remove it because it cannot read a settings file"
        )
    }

    /// Claude Code's `settings.json` cannot be read.
    pub fn claude_settings_unreadable() -> Text {
        text!(
            "Claude Code の設定(settings.json)を読めないため、acm では削除しません",
            "acm does not remove it because it cannot read the Claude Code settings (settings.json)"
        )
    }

    /// Claude Code's record of installed plugins cannot be read.
    pub fn claude_installed_unreadable() -> Text {
        text!(
            "導入の記録(installed_plugins.json)を読めないため、acm では削除しません",
            "acm does not remove it because it cannot read the record of installed plugins (installed_plugins.json)"
        )
    }

    /// Goes with Codex's commands for the person (acm uses the `codex` on
    /// `PATH` only).
    /// An addition asked for while there is no codex.
    pub fn codex_cli_missing_add() -> Text {
        text!(
            "codex の CLI が見つからないため、acm からは追加できません。codex が PATH にあれば、ターミナルで codex plugin marketplace add を使って追加できます",
            "acm cannot add it because the codex CLI was not found. With codex on PATH, you can add it from a terminal with codex plugin marketplace add"
        )
    }

    pub fn codex_on_path() -> Text {
        text!(
            "acm は PATH にある codex だけを使います。codex が PATH にあれば、次のコマンドで追加や削除ができます",
            "acm uses only the codex found on PATH. With codex on PATH, the following command adds or removes it"
        )
    }

    /// A settings file that is not strict (acm could not check the result);
    /// `format` is `JSON` or `TOML`.
    pub fn not_strict(p: &str, format: &str) -> Text {
        text!(
            "{p} を厳密な {format} として読めないため、acm は結果を確かめられません",
            "acm cannot check the result because {p} is not strict {format}",
            p = one(p),
            format = format,
        )
    }

    /// Claude Code: installations of a project or local scope would go.
    pub fn project_installs() -> Text {
        text!(
            "プロジェクトかローカルの範囲で入れたプラグインがあるため、acm では削除しません(CLI はそれらの記録も消します)",
            "acm does not remove it because some of its plugins are installed in a project or local scope (the CLI would remove those records too)"
        )
    }

    /// Goes with the command for the person of [`project_installs`].
    pub fn project_folder_warning() -> Text {
        text!(
            "プロジェクトのフォルダーの中で打つと、そのプロジェクトの設定も消えます",
            "Run inside a project’s folder, the command also removes that project’s settings"
        )
    }

    /// Copilot: a row only its list has, and the list was not asked for in
    /// the last 10 minutes.
    pub fn cli_only_not_asked() -> Text {
        text!(
            "Copilot に問い合わせてから 10 分以内でないと、削除できません",
            "It can be removed only within 10 minutes of asking Copilot for its list"
        )
    }

    /// Copilot: a row only its list has, with plugins installed from it.
    pub fn cli_only_has_plugins() -> Text {
        text!(
            "この marketplace から入れたプラグインがあるため、acm では削除しません",
            "acm does not remove it because plugins are installed from it"
        )
    }

    /// Copilot: a row only its list has, under a name Claude Code's files
    /// use.
    pub fn cli_only_claude_name() -> Text {
        text!(
            "Claude Code に同じ名前の marketplace があるため、acm では削除しません(Copilot の一覧に Claude Code の宣言が出ている可能性があります)",
            "acm does not remove it because Claude Code has a marketplace of the same name (Copilot’s list may be showing what Claude Code declares)"
        )
    }

    /// The row asked for is not in today's list.
    pub fn not_found() -> Text {
        text!(
            "この marketplace は今の一覧にありません。計画を作り直してください",
            "This marketplace is not in the list now. Check again"
        )
    }
}

/// The confirmation screen of a marketplace's plan. Paths are given in the
/// `~` form.
pub mod plan {
    use super::*;

    // ---- how acm reads the source -----------------------------------------------

    pub fn source_read(kind: MarketSourceKind) -> Text {
        match kind {
            MarketSourceKind::Github => text!(
                "GitHub のリポジトリ(owner/repo)として読みます",
                "Read as a GitHub repository (owner/repo)"
            ),
            MarketSourceKind::Git => text!("git の URL として読みます", "Read as a git URL"),
            MarketSourceKind::Url => text!(
                "marketplace.json の URL として読みます",
                "Read as the URL of a marketplace.json"
            ),
            MarketSourceKind::Directory => text!(
                "この PC のフォルダーとして読みます",
                "Read as a folder on this PC"
            ),
            MarketSourceKind::File => text!(
                "この PC の marketplace.json の形のファイルとして読みます",
                "Read as a file on this PC in the marketplace.json form"
            ),
            MarketSourceKind::BuiltIn => {
                text!("ハーネスに組み込みのものです", "Built into the harness")
            }
            MarketSourceKind::Claudeai => {
                text!("claude.ai から同期したものです", "Synced from claude.ai")
            }
            MarketSourceKind::Unknown => {
                text!("acm の扱わない種類です", "A kind acm does not handle")
            }
        }
    }

    // ---- what the CLI is expected to rewrite (all predictions) --------------------

    /// `~/.claude/plugins/known_marketplaces.json` gains the entry; `name`
    /// is not known before the run for a remote source.
    pub fn claude_known_added(name: Option<&str>) -> Text {
        match name {
            Some(name) => text!(
                "{name} の記録(取得元・写しの場所・最終取得)が足されます",
                "A record of {name} is added (its source, where its copy is and when it was fetched)",
                name = one(name),
            ),
            None => text!(
                "追加した marketplace の記録(取得元・写しの場所・最終取得)が足されます",
                "A record of the added marketplace is added (its source, where its copy is and when it was fetched)"
            ),
        }
    }

    pub fn claude_settings_added(name: Option<&str>) -> Text {
        match name {
            Some(name) => text!(
                "extraKnownMarketplaces.{name}.source が足されます。キーの順序が変わることがあります",
                "extraKnownMarketplaces.{name}.source is added. The order of the keys may change",
                name = one(name),
            ),
            None => text!(
                "extraKnownMarketplaces に項目が足されます。キーの順序が変わることがあります",
                "An entry is added to extraKnownMarketplaces. The order of the keys may change"
            ),
        }
    }

    pub fn claude_clone() -> Text {
        text!(
            "marketplace の浅い clone を作ります",
            "A shallow clone of the marketplace is made"
        )
    }

    pub fn claude_download() -> Text {
        text!(
            "取得した marketplace.json を保存します",
            "The marketplace.json it fetches is saved"
        )
    }

    /// `~/.claude.json` and its backups.
    pub fn claude_state() -> Text {
        text!(
            "Claude Code が自分の状態を書くことがあります(acm は写さず、確かめません)",
            "Claude Code may write its own state (acm does not copy or check it)"
        )
    }

    pub fn claude_known_removed(name: &str) -> Text {
        text!(
            "{name} の記録を消します",
            "The record of {name} is removed",
            name = one(name),
        )
    }

    pub fn claude_settings_removed(name: &str) -> Text {
        text!(
            "extraKnownMarketplaces.{name} と、enabledPlugins の {name} のプラグインの項目を消します",
            "extraKnownMarketplaces.{name} and the enabledPlugins entries of its plugins are removed",
            name = one(name),
        )
    }

    /// Saved options of the plugins (`pluginConfigs` of `settings.json`).
    pub fn claude_options_removed(name: &str) -> Text {
        text!(
            "{name} のプラグインの保存した選択肢(pluginConfigs)が消えることがあります",
            "The saved options (pluginConfigs) of the plugins of {name} may be deleted",
            name = one(name),
        )
    }

    pub fn claude_installed_removed(name: &str) -> Text {
        text!(
            "{name} から入れたプラグインの記録を消します",
            "The records of the plugins installed from {name} are removed",
            name = one(name),
        )
    }

    pub fn copy_removed() -> Text {
        text!(
            "marketplace の写しを消します",
            "The copy of the marketplace is deleted"
        )
    }

    /// Copilot writes the whole file anew.
    pub fn copilot_settings_added(name: Option<&str>) -> Text {
        match name {
            Some(name) => text!(
                "extraKnownMarketplaces.{name}.source が足されます。Copilot はファイル全体を書き直します(字下げ・キーの順序・改行コードが変わります)",
                "extraKnownMarketplaces.{name}.source is added. Copilot rewrites the whole file (indentation, key order and line endings change)",
                name = one(name),
            ),
            None => text!(
                "extraKnownMarketplaces に項目が足されます。Copilot はファイル全体を書き直します(字下げ・キーの順序・改行コードが変わります)",
                "An entry is added to extraKnownMarketplaces. Copilot rewrites the whole file (indentation, key order and line endings change)"
            ),
        }
    }

    pub fn copilot_settings_removed(name: &str) -> Text {
        text!(
            "extraKnownMarketplaces.{name} を消し、ファイル全体を書き直します",
            "extraKnownMarketplaces.{name} is removed and the whole file is rewritten",
            name = one(name),
        )
    }

    /// With `--force`.
    pub fn copilot_settings_forced(name: &str) -> Text {
        text!(
            "extraKnownMarketplaces.{name} と、enabledPlugins の {name} のプラグインの項目を消し、ファイル全体を書き直します",
            "extraKnownMarketplaces.{name} and the enabledPlugins entries of its plugins are removed and the whole file is rewritten",
            name = one(name),
        )
    }

    /// `%LOCALAPPDATA%/copilot/marketplaces/<key>/`, its lock and
    /// `freshness.json`.
    pub fn copilot_clone() -> Text {
        text!(
            "取得元が手元に無ければ clone し、freshness.json に記録します",
            "A source that is not on this PC is cloned, and freshness.json records it"
        )
    }

    pub fn copilot_plugins_removed(name: &str) -> Text {
        text!(
            "{name} から入れたプラグインの写しを消します",
            "The copies of the plugins installed from {name} are deleted",
            name = one(name),
        )
    }

    /// `~/.copilot/config.json`, which acm never reads.
    pub fn copilot_config() -> Text {
        text!(
            "Copilot が書き換えることがあります(acm は読まないので、差分を出せません)",
            "Copilot may rewrite it (acm does not read it, so it shows no diff)"
        )
    }

    pub fn codex_config_added(name: Option<&str>) -> Text {
        match name {
            Some(name) => text!(
                "[marketplaces.{name}] に source_type と source が足されます。コメントと値は残りますが、改行コードは LF になり、BOM は消えます(一時ファイルを使わずに書きます)",
                "[marketplaces.{name}] gains source_type and source. Comments and values stay, but line endings become LF and a BOM is dropped (written without a temporary file)",
                name = one(name),
            ),
            None => text!(
                "[marketplaces] に項目が足されます。コメントと値は残りますが、改行コードは LF になり、BOM は消えます(一時ファイルを使わずに書きます)",
                "An entry is added to [marketplaces]. Comments and values stay, but line endings become LF and a BOM is dropped (written without a temporary file)"
            ),
        }
    }

    pub fn codex_config_removed(name: &str) -> Text {
        text!(
            "[marketplaces.{name}] を消します。コメントと値は残りますが、改行コードは LF になり、BOM は消えます",
            "[marketplaces.{name}] is removed. Comments and values stay, but line endings become LF and a BOM is dropped",
            name = one(name),
        )
    }

    /// `~/.codex/.tmp/marketplaces/<name>/` of a git source.
    pub fn codex_clone() -> Text {
        text!(
            "git の取得元は、完全な clone を作ります",
            "A git source is cloned in full"
        )
    }

    /// The helper programs Codex links on `PATH` when it starts.
    pub fn codex_helpers() -> Text {
        text!(
            "Codex が起動のたびに補助のプログラム(PATH aliases)を作ることがあります",
            "Codex may create helper programs (PATH aliases) each time it starts"
        )
    }

    // ---- what the CLI connects to ------------------------------------------------

    /// Claude Code, a GitHub source.
    pub fn net_claude_github() -> Text {
        text!(
            "marketplace を HTTPS か SSH(22 番。プロキシの設定は効きません)で clone することがあります",
            "May clone the marketplace over HTTPS or SSH (port 22, where proxy settings do not apply)"
        )
    }

    /// Claude Code, a git or `marketplace.json` URL.
    pub fn net_claude_fetch() -> Text {
        text!(
            "marketplace を取得することがあります",
            "May fetch the marketplace"
        )
    }

    /// Copilot runs `gh auth token` before anything.
    pub fn net_copilot_gh() -> Text {
        text!(
            "Copilot が gh auth token を実行し、サインインのトークンを受け取ることがあります",
            "Copilot may run gh auth token to get your sign-in token"
        )
    }

    pub fn net_copilot_clone() -> Text {
        text!(
            "marketplace を clone することがあります。非公開なら、保存済みの資格情報が使われることがあります",
            "May clone the marketplace. For a private one, saved credentials may be used"
        )
    }

    /// `api.github.com`, when signed in.
    pub fn net_copilot_api() -> Text {
        text!(
            "サインインしていれば、Copilot が問い合わせることがあります",
            "Copilot may query it when you are signed in"
        )
    }

    /// Codex, a git source.
    pub fn net_codex_clone() -> Text {
        text!(
            "git の認証ヘルパーを使って clone することがあります",
            "May clone with your git credential helpers"
        )
    }

    /// Codex, a folder or a removal (not measured when signed in).
    pub fn net_codex_maybe() -> Text {
        text!(
            "サインインしていると、Codex が設定を問い合わせることがあります(acm は確かめていません)",
            "When you are signed in, Codex may ask for its settings (acm has not checked)"
        )
    }

    // ---- cautions -----------------------------------------------------------------

    /// Claude Code's default marketplace is removed.
    pub fn claude_official_removal() -> Text {
        text!(
            "Claude Code の既定の marketplace です。そのプラグインがすべて外れます",
            "It is Claude Code’s default marketplace. All of its plugins are uninstalled"
        )
    }

    pub fn claude_may_add_again() -> Text {
        text!(
            "対話のセッションを開くと Claude Code が足し直すことがあります",
            "Claude Code may add it again when you open an interactive session"
        )
    }

    /// The git copy of a removed marketplace (`p` is its folder).
    pub fn git_copy_goes(p: &str) -> Text {
        text!(
            "git の写し({p})が消えます",
            "The git copy ({p}) is deleted",
            p = one(p),
        )
    }

    /// A directory or file source is not touched.
    pub fn source_folder_stays(p: &str) -> Text {
        text!(
            "元のフォルダー({p})には触れません",
            "The original folder ({p}) is not touched",
            p = one(p),
        )
    }

    pub fn old_cache_goes() -> Text {
        text!(
            "古い版のキャッシュは 14 日後に消えます",
            "Caches of older versions are deleted after 14 days"
        )
    }

    pub fn saved_options_may_go() -> Text {
        text!(
            "プラグインの保存した選択肢・秘密情報・データも消えることがあります",
            "The plugins’ saved options, secrets and data may be deleted too"
        )
    }

    /// Other projects' settings still name the marketplace.
    pub fn other_projects(n: u32) -> Text {
        match n {
            1 => text!(
                "ほかのプロジェクトの設定 {n} 件に、この marketplace の宣言が残ります。そのプロジェクトで Claude Code を開くと、足し直されることがあります",
                "The settings of {n} other project keep declaring this marketplace. Opening Claude Code in that project may add it again",
                n = n,
            ),
            _ => text!(
                "ほかのプロジェクトの設定 {n} 件に、この marketplace の宣言が残ります。そのプロジェクトで Claude Code を開くと、足し直されることがあります",
                "The settings of {n} other projects keep declaring this marketplace. Opening Claude Code in one of them may add it again",
                n = n,
            ),
        }
    }

    /// Copilot's `--force` also drops records acm never reads.
    pub fn copilot_force_config() -> Text {
        text!(
            "Copilot は config.json(acm は読みません)の記録も消します。acm はこのファイルを写さないので、元に戻せません",
            "Copilot also removes records from config.json (which acm does not read). acm does not copy this file, so they cannot be restored"
        )
    }

    /// Codex keeps the plugins of a removed marketplace.
    pub fn codex_plugins_stay() -> Text {
        text!(
            "Codex はこの marketplace から入れたプラグインを外さず、無効にもしません。config.toml の記録とキャッシュが残ります",
            "Codex does not uninstall or disable the plugins installed from this marketplace. Their records in config.toml and their caches stay"
        )
    }

    pub fn codex_folder_stays() -> Text {
        text!(
            "marketplace のフォルダーは消えません",
            "The marketplace’s folder is not deleted"
        )
    }

    /// acm cannot tell whether Copilot can read a private marketplace.
    pub fn copilot_private_unknown() -> Text {
        text!(
            "Copilot が非公開の marketplace を読めるかは、acm には分かりません(トークンを読まないため)",
            "acm cannot tell whether Copilot can read a private marketplace (acm does not read your tokens)"
        )
    }

    /// The backup of a marketplace's command: copies only, no restore.
    pub fn no_restore() -> Text {
        text!(
            "acm では戻せません。戻すには逆の操作を使います",
            "acm cannot restore this. To go back, use the opposite operation"
        )
    }

    /// A removal acm cannot reverse: the recorded source does not pass its
    /// input check. `kept`: the copied file that holds the record (`None`:
    /// no file acm copies holds it).
    pub fn cannot_add_back(kept: Option<&str>) -> Text {
        let said = text!(
            "記録された取得元を acm の入力の検査が受け付けないため、acm からは追加し直せません。戻すときのために、削除の前に取得元を控えてください",
            "acm cannot add it again because its input check does not accept the recorded source. Note the source down before removing it, to put it back"
        );
        match kept {
            Some(p) => {
                let at = text!(
                    "元の記録は、バックアップに写す {p} にもあります",
                    "The record is also in {p}, which is copied to the backup",
                    p = one(p),
                );
                Text::sentences([&said, &at])
            }
            None => said,
        }
    }

    /// Next to adding a removed marketplace again.
    pub fn removed_plugins_stay_removed() -> Text {
        text!(
            "外れたプラグインは戻りません",
            "The uninstalled plugins do not come back"
        )
    }
}

/// What a run that succeeded says. Paths are given in the `~` form.
pub mod result {
    use super::*;

    /// `plugins` is `None` when it cannot be counted.
    pub fn added(name: &str, plugins: Option<u32>) -> Text {
        let name = one(name);
        match plugins {
            Some(1) => text!(
                "marketplace「{name}」を追加しました(プラグイン {n} 件)",
                "Added the marketplace “{name}” ({n} plugin)",
                name = name,
                n = 1u32,
            ),
            Some(n) => text!(
                "marketplace「{name}」を追加しました(プラグイン {n} 件)",
                "Added the marketplace “{name}” ({n} plugins)",
                name = name,
                n = n,
            ),
            None => text!(
                "marketplace「{name}」を追加しました",
                "Added the marketplace “{name}”",
                name = name,
            ),
        }
    }

    pub fn already_added() -> Text {
        text!(
            "すでに登録されていました。何も変わっていません",
            "It was already registered. Nothing changed"
        )
    }

    /// A marketplace Claude Code had without a declaration, asked for again
    /// and declared now.
    pub fn declaration_added(name: &str) -> Text {
        text!(
            "設定(settings.json)の extraKnownMarketplaces に「{name}」の宣言が足されました",
            "A declaration of “{name}” was added to extraKnownMarketplaces in the settings (settings.json)",
            name = one(name),
        )
    }

    /// Claude Code's "already on disk" with another source than the record.
    pub fn source_changed() -> Text {
        text!("取得元が変わりました", "Its source changed")
    }

    pub fn removed(name: &str) -> Text {
        text!(
            "marketplace「{name}」を削除しました",
            "Removed the marketplace “{name}”",
            name = one(name),
        )
    }

    /// Copilot answered its list.
    pub fn listed(n: u32) -> Text {
        match n {
            1 => text!(
                "Copilot の一覧を受け取りました(marketplace {n} 件)",
                "Got Copilot’s list ({n} marketplace)",
                n = n,
            ),
            _ => text!(
                "Copilot の一覧を受け取りました(marketplace {n} 件)",
                "Got Copilot’s list ({n} marketplaces)",
                n = n,
            ),
        }
    }

    /// Copilot's addition left nothing acm reads, and its list names it.
    pub fn copilot_recorded_in_config() -> Text {
        text!(
            "Copilot は acm の読まない config.json に記録しました",
            "Copilot recorded it in config.json, which acm does not read"
        )
    }

    /// Copilot added other entries besides the one asked for.
    pub fn other_entries_added(p: &str, all: &[String]) -> Text {
        text!(
            "Copilot は {p} にほかの項目も足しました: {list}",
            "Copilot also added other entries to {p}: {list}",
            p = one(p),
            list = names(all),
        )
    }

    /// A copy the CLI was expected to delete is still there.
    pub fn copy_left(p: &str) -> Text {
        text!(
            "{p} が残っています(ほかのプログラムが開いているおそれがあります)",
            "{p} is still there (another program may have it open)",
            p = one(p),
        )
    }

    /// Where the file as it was before was copied (comments lost).
    pub fn original_kept(p: &str, backup: &str) -> Text {
        text!(
            "{p} の元の写しは {backup} にあります",
            "The original of {p} is kept in {backup}",
            p = one(p),
            backup = one(backup),
        )
    }
}

/// Why a marketplace's command did not succeed. Paths are given in the `~`
/// form; a CLI's own words come in as arguments and are masked here.
pub mod fail {
    use super::*;

    /// Claude Code's `failureCode` (`message` is its own, untranslated).
    pub fn claude(code: Option<&str>, message: &str) -> Text {
        match code {
            Some("invalid_source") => text!(
                "取得元の形を Claude Code が受け付けませんでした",
                "Claude Code did not accept the form of the source"
            ),
            Some("not_configured") => text!(
                "Claude Code に、この marketplace は登録されていません",
                "This marketplace is not registered in Claude Code"
            ),
            Some("error_permission") => text!(
                "取得できませんでした。非公開か、存在しないか、つながりません(Claude Code はこの 3 つを区別しません)。非公開なら、git のサインイン(gh auth login など)を確かめてください",
                "Could not fetch it: it is private, does not exist, or cannot be reached (Claude Code does not tell these apart). If it is private, check your sign-in for git (for example, gh auth login)"
            ),
            _ => text!(
                "Claude Code が失敗を返しました: {message}",
                "Claude Code reported a failure: {message}",
                message = printed(message),
            ),
        }
    }

    /// Codex printed a failure of its own (`message` is its own,
    /// untranslated).
    pub fn codex(message: &str) -> Text {
        text!(
            "Codex が失敗を返しました: {message}",
            "Codex reported a failure: {message}",
            message = printed(message),
        )
    }

    /// A file acm checks could not be read after Codex ran.
    pub fn codex_unreadable_after(p: &str) -> Text {
        text!(
            "codex の実行後に {p} を読めませんでした",
            "Could not read {p} after running codex",
            p = one(p),
        )
    }

    /// The fetch may have failed for lack of a sign-in (no window is shown).
    pub fn sign_in_hint() -> Text {
        text!(
            "非公開の marketplace なら、ターミナルで gh auth login などでサインインしてから、もう一度試してください",
            "If the marketplace is private, sign in from a terminal (for example, gh auth login) and try again"
        )
    }

    /// Copilot's addition ended well but nothing names the marketplace.
    pub fn not_added(prog: &str) -> Text {
        text!(
            "{prog} は成功と答えましたが、marketplace は登録されていません",
            "{prog} reported success, but the marketplace is not registered",
            prog = one(prog),
        )
    }

    /// New entries, none or several of which match the source.
    pub fn which_was_added(p: &str) -> Text {
        text!(
            "{p} に足された項目のうち、どれが追加した marketplace か分かりません",
            "acm cannot tell which of the entries added to {p} is the marketplace asked for",
            p = one(p),
        )
    }

    pub fn name_differs(want: &str, got: &str) -> Text {
        text!(
            "追加された marketplace の名前「{got}」が、手元で読んだ名前「{want}」と違います",
            "The added marketplace is named “{got}”, not “{want}” as read on this PC",
            got = one(got),
            want = one(want),
        )
    }

    pub fn source_differs(p: &str, name: &str) -> Text {
        text!(
            "{p} の {name} の取得元が、指定したものと違います",
            "The source of {name} in {p} is not the one given",
            p = one(p),
            name = one(name),
        )
    }

    /// The record the CLI should have written is not there.
    pub fn not_recorded(p: &str, name: &str) -> Text {
        text!(
            "{p} に {name} の記録がありません",
            "{p} has no record of {name}",
            p = one(p),
            name = one(name),
        )
    }

    /// The record the CLI should have removed is still there.
    pub fn still_recorded(p: &str, name: &str) -> Text {
        text!(
            "{p} に {name} の記録が残っています",
            "{p} still has a record of {name}",
            p = one(p),
            name = one(name),
        )
    }

    /// Other values of the file changed.
    pub fn other_values_changed(p: &str) -> Text {
        text!(
            "{p} のほかの値も変わりました",
            "Other values in {p} changed too",
            p = one(p),
        )
    }

    /// Codex: no manifest in the copy it says it installed.
    pub fn no_manifest(p: &str) -> Text {
        text!(
            "{p} に marketplace.json が見つかりません",
            "No marketplace.json was found in {p}",
            p = one(p),
        )
    }

    /// Codex: the copy of a removed git marketplace is still there.
    pub fn copy_not_removed(p: &str) -> Text {
        text!("{p} が消えていません", "{p} was not deleted", p = one(p))
    }

    /// Copilot refused to remove a marketplace with plugins. Their names
    /// come as a list of their own ([`crate::write::engine::PluginsRefusal`]),
    /// not in the sentence.
    pub fn has_plugins() -> Text {
        text!(
            "Copilot は、導入済みのプラグインがある marketplace を外しませんでした",
            "Copilot did not remove the marketplace because plugins are installed from it"
        )
    }

    /// Copilot counts other installed plugins than the confirmation listed
    /// (nothing was removed).
    pub fn plugins_changed() -> Text {
        text!(
            "Copilot が数える導入済みのプラグインが、確認した一覧と違うため、削除していません。計画を作り直してください",
            "Nothing was removed because the plugins Copilot counts as installed differ from the list you confirmed. Check again"
        )
    }

    /// Copilot's list still names a marketplace it was told to remove.
    pub fn still_listed(name: &str) -> Text {
        text!(
            "Copilot の一覧に「{name}」が残っています",
            "Copilot’s list still has “{name}”",
            name = one(name),
        )
    }

    /// Copilot's list did not answer in JSON.
    pub fn list_unreadable() -> Text {
        text!(
            "Copilot の答えを読めませんでした(1.0.85 より前の版は JSON で答えません)",
            "Could not read Copilot’s answer (versions before 1.0.85 do not answer in JSON)"
        )
    }

    /// A stopped CLI may leave these behind (a time limit).
    pub fn may_be_left(all: &[String]) -> Text {
        text!(
            "途中で止めたため、次のものが残ることがあります: {list}",
            "The CLI was stopped partway, so these may be left: {list}",
            list = names(all),
        )
    }
}

/// Commands for the person to run. Not translated, and written for
/// PowerShell: names and sources are passed as one argument each
/// ([`crate::text::update::manual::arg`]). A command that also edits the
/// settings of the project it is run in first moves to `$HOME\.acm\run`
/// (made when it is missing; nothing runs when the move fails).
pub mod manual {
    use crate::text::update::manual::arg;

    fn in_run_folder(command: &str) -> String {
        format!(
            r"New-Item -ItemType Directory -Force $HOME\.acm\run | Out-Null; Push-Location $HOME\.acm\run -ErrorAction Stop; {command}; Pop-Location"
        )
    }

    pub fn claude_remove(name: &str) -> String {
        in_run_folder(&format!(
            "claude plugin marketplace remove -- {}",
            arg(name)
        ))
    }

    /// Switches Claude Code's built-in directory off.
    pub fn claude_directory_off() -> String {
        in_run_folder("claude plugin marketplace remove anthropic-plugin-directory")
    }

    /// Switches Claude Code's built-in directory on again.
    pub fn claude_directory_on() -> String {
        "claude plugin marketplace add anthropic-plugin-directory".to_string()
    }

    pub fn copilot_remove_force(name: &str) -> String {
        format!("copilot plugin marketplace remove --force {}", arg(name))
    }

    /// The addition with the source left to fill in, for a CLI acm cannot
    /// use (`program` is `claude`, `copilot` or `codex`).
    pub fn add_template(program: &str) -> String {
        format!("{program} plugin marketplace add <source>")
    }

    /// `source` as the CLI takes it ([`crate::market::manage::source`]).
    pub fn codex_add(source: &str, git_ref: Option<&str>) -> String {
        let mut command = format!("codex plugin marketplace add {}", arg(source));
        if let Some(r) = git_ref {
            command.push_str(" --ref ");
            command.push_str(&arg(r));
        }
        command
    }

    pub fn codex_remove(name: &str) -> String {
        format!("codex plugin marketplace remove {}", arg(name))
    }
}
