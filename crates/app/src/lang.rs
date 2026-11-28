//! The language of what acm says before (or without) the screen: the
//! message boxes and stderr of a launch.
//!
//! It is decided once, at the start, in this order:
//!
//! 1. `ACM_LANG` (`ja` or `en`, in any case; anything else is ignored);
//! 2. the language saved by the screen (`~/.acm/prefs.json`);
//! 3. the Windows display language (Japanese or not);
//! 4. Japanese.
//!
//! The server does not use it: the screen picks its own language, and the
//! pages without a session use the saved one (`server.rs`).

use acm_core::paths::Paths;
use acm_core::text::Lang;

use crate::prefs;

/// Forces the language of a launch (`ja` or `en`; tests and development).
pub const ACM_LANG_ENV: &str = "ACM_LANG";

/// The language of this launch (see the module docs). `paths` is `None`
/// when no home was found; nothing is created either way.
pub fn startup_lang(paths: Option<&Paths>) -> Lang {
    let forced = std::env::var(ACM_LANG_ENV).ok();
    decide(
        forced.as_deref(),
        || paths.and_then(|p| prefs::load(p).prefs.lang),
        os_ui_lang,
    )
}

/// The order of [`startup_lang`], with each source as a value or a
/// function (a later source is not asked when an earlier one answers).
fn decide(
    forced: Option<&str>,
    saved: impl FnOnce() -> Option<Lang>,
    os: impl FnOnce() -> Option<Lang>,
) -> Lang {
    forced
        .and_then(|v| Lang::parse(&v.trim().to_ascii_lowercase()))
        .or_else(saved)
        .or_else(os)
        .unwrap_or_default()
}

/// The Windows display language of the user.
#[cfg(windows)]
fn os_ui_lang() -> Option<Lang> {
    // SAFETY: no arguments; it only returns the user's UI language id.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    Some(lang_of_langid(id))
}

/// Other systems: not looked at (acm is built for Windows).
#[cfg(not(windows))]
fn os_ui_lang() -> Option<Lang> {
    None
}

/// Japanese when the primary language of a Windows `LANGID` (its low 10
/// bits) is `LANG_JAPANESE` (0x11), English otherwise.
#[cfg_attr(not(windows), allow(dead_code))]
fn lang_of_langid(id: u16) -> Lang {
    const PRIMARY_MASK: u16 = 0x3ff;
    const LANG_JAPANESE: u16 = 0x11;
    if id & PRIMARY_MASK == LANG_JAPANESE {
        Lang::Ja
    } else {
        Lang::En
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never() -> Option<Lang> {
        panic!("a later source must not be asked")
    }

    #[test]
    fn acm_lang_comes_first() {
        assert_eq!(decide(Some("en"), never, never), Lang::En);
        assert_eq!(decide(Some("ja"), never, never), Lang::Ja);
        assert_eq!(decide(Some(" EN "), never, never), Lang::En);
    }

    #[test]
    fn then_the_saved_language_then_the_os() {
        assert_eq!(decide(None, || Some(Lang::En), never), Lang::En);
        // A value of ACM_LANG that is not a language is ignored.
        assert_eq!(decide(Some("fr"), || Some(Lang::En), never), Lang::En);
        assert_eq!(decide(Some(""), || None, || Some(Lang::En)), Lang::En);
        assert_eq!(decide(None, || None, || Some(Lang::Ja)), Lang::Ja);
    }

    #[test]
    fn japanese_when_nothing_answers() {
        assert_eq!(decide(None, || None, || None), Lang::Ja);
    }

    #[test]
    fn the_saved_language_is_read_from_the_home() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        std::fs::write(paths.prefs_json(), br#"{"version":1,"lang":"en"}"#).unwrap();
        let saved = || prefs::load(&paths).prefs.lang;
        assert_eq!(decide(None, saved, never), Lang::En);
    }

    #[test]
    fn a_missing_home_creates_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let paths = Paths::from_home(&home);
        let saved = || prefs::load(&paths).prefs.lang;
        assert_eq!(decide(None, saved, || Some(Lang::En)), Lang::En);
        assert!(!home.exists());
    }

    #[test]
    fn langid_primary_language() {
        assert_eq!(lang_of_langid(0x0411), Lang::Ja); // ja-JP
        assert_eq!(lang_of_langid(0x0011), Lang::Ja); // ja (neutral)
        assert_eq!(lang_of_langid(0x0409), Lang::En); // en-US
        assert_eq!(lang_of_langid(0x0809), Lang::En); // en-GB
        assert_eq!(lang_of_langid(0x0804), Lang::En); // zh-CN
        assert_eq!(lang_of_langid(0x0000), Lang::En);
    }
}
