//! Sentences in both languages of the screen (Japanese and English).
//!
//! Every sentence acm shows is a [`Text`] that carries both languages; the
//! screen picks one (`{"ja": "…", "en": "…"}` on the wire), so nothing on
//! the server (caches, plans waiting for approval, backups) depends on the
//! language. A sentence is written once, where it is made, with [`text!`](crate::text!):
//!
//! ```
//! use acm_core::text;
//! let p = "~/.claude/settings.json";
//! let t = text!("{p} を読めませんでした", "Could not read {p}", p = p);
//! assert_eq!(t.ja(), "~/.claude/settings.json を読めませんでした");
//! assert_eq!(t.en(), "Could not read ~/.claude/settings.json");
//! ```
//!
//! The rules (`docs/PLAN.md`):
//!
//! 1. Arguments are always passed as `name = value`. A nested sentence is
//!    passed as a [`Text`] (each language gets its own); a path is passed
//!    as the `~` form string, never as a `Path`.
//! 2. No fragments of grammar are combined: each case gets its own complete
//!    sentence (a `match`), and English plurals get their own [`text!`](crate::text!).
//! 3. Punctuation follows the Japanese: a Japanese sentence ending in `。`
//!    gets an English one ending in `.`; one without (most reasons and
//!    notes) gets none. The lines of a [`Problem`] are complete sentences.
//! 4. Quotes belong to the template (`「{name}」` / `“{name}”`), lists are
//!    joined with [`list`], and the screen's button names are never written
//!    in a sentence. The English uses the curly quotes and apostrophe
//!    (`“ ” ’`), as the screen's dictionary does.
//! 5. Logs stay in Japanese: a [`Text`] goes to a log as `t.ja()`.
//! 6. Dates and times are not part of a sentence (no `{date}` or
//!    `{time}`): they travel as ISO 8601 fields and the screen writes them
//!    in its own language and time zone. A command for the person to run
//!    is not a [`Text`] (it is not translated; see [`update::manual`]).
//!
//! Glossary (the English follows the UI's own dictionary):
//!
//! | 日本語 | English |
//! |---|---|
//! | 有効にする / 無効にする | Enable / Disable (titles) |
//! | 有効 / 無効 | enabled / disabled |
//! | 切り替え / 切り替えられません | switch / acm cannot switch it |
//! | 計画 | plan |
//! | 計画を作り直してください | Check again. |
//! | 適用 | apply |
//! | バックアップ | backup |
//! | 戻す | restore |
//! | 退避 / 退避先 | move (acm moves it to `~/.acm/disabled/`) / acm storage |
//! | 台帳 | ledger |
//! | ハーネス | harness |
//! | 伏せ字 | hidden (values hidden) |
//! | 掲載元 | source |
//! | 認証情報の可能性があるため | it may hold credentials |
//! | 書き換えません / 読みません | acm does not rewrite it / acm does not read it |
//! | 見つかりません | was not found |
//! | 形式が正しくありません | is not valid {kind} |
//! | 更新する | Update (titles) |
//! | 更新を確認 | check for updates |
//! | 更新あり / 最新 | outdated / up to date |
//! | 更新元 / 更新元不明 | update source / unknown source |
//! | 取得元 / 上流 | source / the source (where a skill is fetched from) |
//! | 確認できませんでした | could not check |
//! | acm では確かめません | acm does not check it |
//! | acm では確かめられません / acm では更新できません | acm cannot check it / acm cannot update it |
//! | 手元の版 / 新しい版 / 違う版 | installed version / newer version / a different version |
//! | 手元の写し(marketplace の) | the local copy (of the marketplace) |
//! | 問い合わせます | acm asks … / git asks … |
//! | 許可リスト | allow list |
//! | 作業ツリー | working tree |
//! | 未コミットの変更 | uncommitted changes |
//! | 早送り | fast-forward |
//! | 回数の上限 | rate limit |
//! | 手で実行するコマンド | command to run yourself |
//! | marketplace の管理 / marketplace を管理 | manage marketplaces |
//! | 追加する / 削除する | Add / Remove (titles) |
//! | 取得元(marketplace の) | from (the list’s column) / source (the input, the CLIs’ word) |
//! | 既定 / 組み込み / 自動更新 | default / built in / auto-update |
//! | まだ取得していません | not fetched yet |
//! | acm からは取得できません | acm cannot fetch it |
//! | 写しだけ(登録は不明) | copy only (registration unknown) |
//! | 外れるプラグイン / 残るプラグイン | plugins that will be uninstalled / plugins that stay |
//! | 宣言(設定の) | declaration |
//! | 逆の操作 | the opposite operation |
//!
//! The sentences of the updates are in [`update`], those of managing
//! marketplaces in [`crate::market::manage::words`].
//!
//! What does not compile (on purpose):
//!
//! An English template is required:
//!
//! ```compile_fail
//! let _ = acm_core::text!("日本語だけ");
//! ```
//!
//! The English template may not hold Japanese:
//!
//! ```compile_fail
//! let _ = acm_core::text!("日本語", "日本語");
//! ```
//!
//! Every argument is named; variables are not captured implicitly:
//!
//! ```compile_fail
//! let x = 1;
//! let _ = acm_core::text!("{x} と {y}", "{x} and {y}", y = 2);
//! ```
//!
//! Both templates use every argument:
//!
//! ```compile_fail
//! let _ = acm_core::text!("{n} 件", "Done", n = 3);
//! ```
//!
//! A path is not an argument (show it in the `~` form first):
//!
//! ```compile_fail
//! let _ = acm_core::text!("{p}", "{p}", p = std::path::Path::new("a"));
//! ```
//!
//! A string is not a [`Text`] (its English would be missing):
//!
//! ```compile_fail
//! let _: acm_core::text::Text = "日本語だけ".into();
//! ```
//!
//! ```compile_fail
//! let _: acm_core::text::Text = String::from("日本語だけ").into();
//! ```
//!
//! A [`Text`] has no `Display`, so it cannot be formatted in one language
//! by accident:
//!
//! ```compile_fail
//! let t = acm_core::text!("あ", "a");
//! let _ = format!("{t}");
//! ```

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::model::HarnessId;

pub mod common;
pub mod update;

/// A sentence in Japanese and English. It has no `Display` on purpose:
/// pick a language with [`Text::ja`], [`Text::en`] or [`Text::pick`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Text {
    ja: String,
    en: String,
}

/// A language of the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Ja,
    En,
}

impl Lang {
    /// `"ja"` or `"en"` only.
    pub fn parse(s: &str) -> Option<Lang> {
        match s {
            "ja" => Some(Lang::Ja),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    /// The first tag of an `Accept-Language` value: `ja` (or `ja-…`) is
    /// Japanese, anything else English.
    pub fn from_accept_language(v: &str) -> Lang {
        let first = v
            .split(',')
            .next()
            .and_then(|t| t.split(';').next())
            .unwrap_or("")
            .trim();
        let ja = first.eq_ignore_ascii_case("ja")
            || first
                .get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case("ja-"));
        if ja { Lang::Ja } else { Lang::En }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Lang::Ja => "ja",
            Lang::En => "en",
        }
    }
}

/// Sentence ends after which [`Text::sentences`] adds nothing.
const JA_ENDS: [char; 5] = ['。', '！', '？', '!', '?'];
/// The same for English. The Japanese ends are there too, for the text
/// taken as it is in both languages ([`Text::verbatim`]: an old backup
/// title that cannot be read).
const EN_ENDS: [char; 7] = ['.', '!', '?', ':', '。', '！', '？'];

impl Text {
    pub fn ja(&self) -> &str {
        &self.ja
    }

    pub fn en(&self) -> &str {
        &self.en
    }

    pub fn pick(&self, l: Lang) -> &str {
        match l {
            Lang::Ja => &self.ja,
            Lang::En => &self.en,
        }
    }

    /// `true` when both languages are empty.
    pub fn is_empty(&self) -> bool {
        self.ja.is_empty() && self.en.is_empty()
    }

    /// Joins sentences: Japanese without a separator, English with one
    /// space. A part without an end gets one (`。` / `.`); empty parts are
    /// left out.
    pub fn sentences<'a>(parts: impl IntoIterator<Item = &'a Text>) -> Text {
        let mut out = Text::default();
        for p in parts {
            if !p.ja.is_empty() {
                out.ja.push_str(&p.ja);
                if !p.ja.ends_with(JA_ENDS) {
                    out.ja.push('。');
                }
            }
            if !p.en.is_empty() {
                if !out.en.is_empty() {
                    out.en.push(' ');
                }
                out.en.push_str(&p.en);
                if !p.en.ends_with(EN_ENDS) {
                    out.en.push('.');
                }
            }
        }
        out
    }

    /// This sentence with its end (`。` / `.`) when it has none.
    pub fn as_sentence(&self) -> Text {
        Text::sentences([self])
    }

    /// `self` followed by `next` without adding an end: Japanese without a
    /// separator, English with one space (a label after the sentences).
    pub fn then(&self, next: &Text) -> Text {
        let mut en = self.en.clone();
        if !en.is_empty() && !next.en.is_empty() {
            en.push(' ');
        }
        en.push_str(&next.en);
        Text {
            ja: format!("{}{}", self.ja, next.ja),
            en,
        }
    }

    /// The same string in both languages: only for text acm does not
    /// translate (another program's words, an old backup title that cannot
    /// be read). The source scan (`tests/i18n_lint.rs`) refuses it outside
    /// `text/` and `write/subject.rs`.
    pub fn verbatim(s: impl Into<String>) -> Text {
        let s = s.into();
        Text {
            en: s.clone(),
            ja: s,
        }
    }

    /// Used by [`text!`](crate::text!) only.
    #[doc(hidden)]
    pub fn __new(ja: String, en: String) -> Text {
        Text { ja, en }
    }
}

/// A value that can be put into a [`text!`](crate::text!) template, per language.
///
/// Paths are left out on purpose (`Path`, `PathBuf`, `OsStr`): show them in
/// the `~` form ([`crate::scan::util::Display::path`]) or masked
/// ([`crate::scan::util::mask_user_dirs`]) first.
pub trait Localize {
    fn localize(&self, l: Lang) -> Cow<'_, str>;
}

impl Localize for Text {
    fn localize(&self, l: Lang) -> Cow<'_, str> {
        Cow::Borrowed(self.pick(l))
    }
}

impl Localize for str {
    fn localize(&self, _: Lang) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Localize for String {
    fn localize(&self, _: Lang) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl Localize for Cow<'_, str> {
    fn localize(&self, _: Lang) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

macro_rules! localize_number {
    ($($t:ty),+) => {$(
        impl Localize for $t {
            fn localize(&self, _: Lang) -> Cow<'_, str> {
                Cow::Owned(self.to_string())
            }
        }
    )+};
}

localize_number!(u8, u16, u32, u64, usize, i32, i64);

/// The product name (the same in both languages).
impl Localize for HarnessId {
    fn localize(&self, _: Lang) -> Cow<'_, str> {
        Cow::Borrowed(self.name())
    }
}

impl<T: Localize + ?Sized> Localize for &T {
    fn localize(&self, l: Lang) -> Cow<'_, str> {
        (**self).localize(l)
    }
}

/// How [`list`] joins its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sep {
    /// `、` / `, `
    Comma,
    /// `・` / `, ` (names of harnesses or programs)
    Dot,
}

/// The items joined in each language.
pub fn list<T: Localize>(items: &[T], sep: Sep) -> Text {
    let (ja_sep, en_sep) = match sep {
        Sep::Comma => ("、", ", "),
        Sep::Dot => ("・", ", "),
    };
    let join = |l: Lang, s: &str| {
        items
            .iter()
            .map(|i| i.localize(l).into_owned())
            .collect::<Vec<_>>()
            .join(s)
    };
    Text::__new(join(Lang::Ja, ja_sep), join(Lang::En, en_sep))
}

/// `true` when `s` holds a Japanese character (see [`is_plain`]).
pub fn has_japanese(s: &str) -> bool {
    !is_plain(s)
}

/// `true` when `s` holds none of: Japanese punctuation and kana
/// (U+3000–30FF), CJK ideographs (U+3400–4DBF, U+4E00–9FFF) and full-width
/// forms (U+FF00–FFEF). `•`, `…`, `×` and the curly quotes are fine.
pub const fn is_plain(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            i += 1;
        } else if c >= 0xF0 {
            // Four bytes: outside the ranges above.
            i += 4;
        } else if c >= 0xE0 {
            if i + 2 >= b.len() {
                return true;
            }
            let cp = ((c as u32 & 0x0F) << 12)
                | ((b[i + 1] as u32 & 0x3F) << 6)
                | (b[i + 2] as u32 & 0x3F);
            if matches!(
                cp,
                0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF
            ) {
                return false;
            }
            i += 3;
        } else {
            i += 2;
        }
    }
    true
}

/// A sentence in both languages from templates (see the module docs).
///
/// `text!("ja", "en")` or `text!("ja {a}", "en {a}", a = value, …)`. The
/// values implement [`Localize`]; each is evaluated once.
#[macro_export]
macro_rules! text {
    ($ja:literal, $en:literal $(,)?) => {{
        const _: () = ::core::assert!(
            $crate::text::is_plain($en),
            "text!: 英語の文に日本語の文字があります"
        );
        $crate::text::Text::__new(
            ::std::string::String::from($ja),
            ::std::string::String::from($en),
        )
    }};
    ($ja:literal, $en:literal, $($name:ident = $val:expr),+ $(,)?) => {{
        const _: () = ::core::assert!(
            $crate::text::is_plain($en),
            "text!: 英語の文に日本語の文字があります"
        );
        // Every value is evaluated before any is used (`a = b, b = a` stays
        // right); the references keep temporaries alive.
        let ($($name,)+) = ($(&$val,)+);
        $crate::text::Text::__new(
            ::std::format!(
                ::core::concat!($ja)
                $(, $name = $crate::text::Localize::localize($name, $crate::text::Lang::Ja))+
            ),
            ::std::format!(
                ::core::concat!($en)
                $(, $name = $crate::text::Localize::localize($name, $crate::text::Lang::En))+
            ),
        )
    }};
}

/// What went wrong, as the screen shows it: one sentence per line (the
/// first in bold), what acm did about it, the paths it left, where the
/// backup is and what an external CLI printed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Problem {
    /// What happened, one complete sentence each.
    pub lines: Vec<Text>,
    /// What acm did about it (put everything back, nothing, ...).
    pub state: Option<Text>,
    /// Paths acm did not put back (`~` form).
    pub left: Vec<String>,
    /// Where the copies from before the write are.
    pub backup: Option<BackupAt>,
    /// An external CLI's output, summarised (not translated).
    pub cli_output: Option<String>,
    /// The files the problem is about (`~` form or paths in a source), for
    /// a list of their own on the screen (P5: the files of an update acm
    /// refuses, uncommitted changes).
    pub paths: Vec<String>,
    /// acm does not ask again before this time (ISO 8601; the screen
    /// writes it in its own time zone): a rate limit.
    pub retry_at: Option<String>,
    /// The plugins an external CLI named as why it refused (stage M:
    /// Copilot's `market_has_plugins`; names, never translated). The
    /// sentence of [`Problem::lines`] names them too.
    pub plugins: Vec<String>,
    /// A command for the person to run (never translated).
    pub manual: Option<String>,
}

/// The backup folder of a failed write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupAt {
    /// `~` form.
    pub dir: String,
    /// The sentence that names it.
    pub text: Text,
}

impl Problem {
    /// A problem of one sentence (its end added when it has none).
    pub fn line(t: Text) -> Self {
        Problem {
            lines: vec![t.as_sentence()],
            ..Problem::default()
        }
    }

    /// The whole message: the lines, the files concerned, the state, the
    /// paths left and the backup as sentences, then the CLI's output after
    /// a label.
    pub fn message(&self) -> Text {
        let mut parts: Vec<Text> = self.lines.clone();
        if !self.paths.is_empty() {
            parts.push(text!(
                "該当するファイル: {paths}。",
                "The files concerned: {paths}.",
                paths = list(&self.paths, Sep::Comma),
            ));
        }
        parts.extend(self.state.clone());
        if !self.left.is_empty() {
            parts.push(text!(
                "元に戻していないパス: {left}。",
                "Paths acm did not put back: {left}.",
                left = list(&self.left, Sep::Comma),
            ));
        }
        parts.extend(self.backup.as_ref().map(|b| b.text.clone()));
        let m = Text::sentences(&parts);
        match &self.cli_output {
            Some(o) => m.then(&text!("CLI の出力: {o}", "CLI output: {o}", o = o)),
            None => m,
        }
    }
}

/// An error the screen shows: its code (`"stale"`, ...) and its problem.
pub trait Describe {
    fn code(&self) -> &'static str;
    fn problem(&self) -> Problem;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_filled_per_language() {
        let t = text!("{n} 件の「{name}」", "{n} of “{name}”", n = 3, name = "x");
        assert_eq!(t.ja(), "3 件の「x」");
        assert_eq!(t.en(), "3 of “x”");
        let t = text!("ただの文", "Just a sentence");
        assert_eq!((t.ja(), t.en()), ("ただの文", "Just a sentence"));
        // Without arguments the braces are plain text.
        assert_eq!(text!("{a}", "{a}").en(), "{a}");
        assert_eq!(t.pick(Lang::En), "Just a sentence");
        assert_eq!(t.pick(Lang::Ja), "ただの文");
    }

    #[test]
    fn nested_text_follows_the_language() {
        let inner = text!("内側", "inside");
        let t = text!("外の{inner}", "outer {inner}", inner = inner);
        assert_eq!((t.ja(), t.en()), ("外の内側", "outer inside"));
        // Every value is evaluated first: a swap stays a swap.
        let (a, b) = ("1", "2");
        let t = text!("{a}{b}", "{a}{b}", a = b, b = a);
        assert_eq!(t.ja(), "21");
        // Numbers, harnesses and references.
        let t = text!(
            "{c} {h} {r}",
            "{c} {h} {r}",
            c = -1i32,
            h = HarnessId::Claude,
            r = &String::from("s"),
        );
        assert_eq!(t.en(), "-1 Claude Code s");
    }

    #[test]
    fn lists_use_each_languages_separator() {
        let items = ["a", "b", "c"];
        let t = list(&items, Sep::Comma);
        assert_eq!((t.ja(), t.en()), ("a、b、c", "a, b, c"));
        let t = list(&[HarnessId::Claude, HarnessId::Copilot], Sep::Dot);
        assert_eq!(
            (t.ja(), t.en()),
            ("Claude Code・Copilot", "Claude Code, Copilot")
        );
        let t = list(&[text!("一", "one"), text!("二", "two")], Sep::Dot);
        assert_eq!((t.ja(), t.en()), ("一・二", "one, two"));
        let empty: [&str; 0] = [];
        assert!(list(&empty, Sep::Comma).is_empty());
    }

    #[test]
    fn sentences_end_once() {
        let parts = [
            text!("一つ目", "First"),
            text!("二つ目。", "Second."),
            text!("三つ目?", "Third?"),
            Text::default(),
            text!("四つ目", "Fourth:"),
        ];
        let t = Text::sentences(&parts);
        assert_eq!(t.ja(), "一つ目。二つ目。三つ目?四つ目。");
        assert_eq!(t.en(), "First. Second. Third? Fourth:");
        assert!(Text::sentences(&[]).is_empty());
        // Text taken as it is (Japanese in both) does not get a second end.
        let t = Text::sentences(&[Text::verbatim("古い題名。"), Text::verbatim("古い題名")]);
        assert_eq!(t.en(), "古い題名。 古い題名.");
    }

    #[test]
    fn then_adds_no_end() {
        let t = text!("文。", "Sentence.").then(&text!("ラベル: x", "Label: x"));
        assert_eq!((t.ja(), t.en()), ("文。ラベル: x", "Sentence. Label: x"));
        let t = Text::default().then(&text!("ラベル", "Label"));
        assert_eq!(t.en(), "Label");
    }

    #[test]
    fn plain_means_no_japanese() {
        for s in ["あ", "ア", "漢", "。", "「", "\u{FF01}", "\u{3000}", "a「b"] {
            assert!(!is_plain(s), "{s:?}");
            assert!(has_japanese(s), "{s:?}");
        }
        for s in ["", "abc", "• … × “ ”", "é ü ß", "😀", "~/.acm/backups"] {
            assert!(is_plain(s), "{s:?}");
            assert!(!has_japanese(s), "{s:?}");
        }
        const PLAIN: bool = is_plain("const");
        const { assert!(PLAIN) };
    }

    #[test]
    fn text_serialises_as_both_languages() {
        let t = text!("あ", "a");
        assert_eq!(
            serde_json::to_value(&t).unwrap(),
            serde_json::json!({"ja": "あ", "en": "a"})
        );
        let back: Text = serde_json::from_str(r#"{"ja":"あ","en":"a"}"#).unwrap();
        assert_eq!(back, t);
        assert_eq!(serde_json::to_value(Lang::En).unwrap(), "en");
    }

    #[test]
    fn languages_parse() {
        assert_eq!(Lang::parse("ja"), Some(Lang::Ja));
        assert_eq!(Lang::parse("en"), Some(Lang::En));
        for bad in ["", "JA", "fr", "en-US", "<script>"] {
            assert_eq!(Lang::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Lang::from_accept_language("ja,en;q=0.8"), Lang::Ja);
        assert_eq!(Lang::from_accept_language("ja-JP"), Lang::Ja);
        assert_eq!(Lang::from_accept_language(" JA-jp;q=1"), Lang::Ja);
        assert_eq!(Lang::from_accept_language("en-US,ja;q=0.9"), Lang::En);
        assert_eq!(Lang::from_accept_language("jav"), Lang::En);
        assert_eq!(Lang::from_accept_language(""), Lang::En);
        assert_eq!(Lang::Ja.as_str(), "ja");
        assert_eq!(Lang::default(), Lang::Ja);
    }

    #[test]
    fn a_problem_reads_as_one_message() {
        let p = Problem {
            lines: vec![text!("書けませんでした", "Could not write")],
            state: Some(text!("元に戻しました。", "acm put everything back.")),
            left: vec!["~/a".into(), "~/b".into()],
            backup: Some(BackupAt {
                dir: "~/.acm/backups/x".into(),
                text: text!(
                    "写しは {d} にあります",
                    "The copies are in {d}",
                    d = "~/.acm/backups/x"
                ),
            }),
            cli_output: Some("done".into()),
            ..Problem::default()
        };
        let m = p.message();
        assert_eq!(
            m.ja(),
            "書けませんでした。元に戻しました。元に戻していないパス: ~/a、~/b。写しは ~/.acm/backups/x にあります。CLI の出力: done"
        );
        assert_eq!(
            m.en(),
            "Could not write. acm put everything back. Paths acm did not put back: ~/a, ~/b. The copies are in ~/.acm/backups/x. CLI output: done"
        );
        let one = Problem::line(text!("一文", "One"));
        assert_eq!(one.message().ja(), "一文。");
        assert!(one.state.is_none() && one.left.is_empty() && one.backup.is_none());
    }
}
