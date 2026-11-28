//! User-visible notices for release builds, which have no console window.
//!
//! Used when the browser cannot be opened (the URL is shown so it can be copied)
//! and when acm fails to start. Text shown here is never written to the log when
//! it carries a launch code. It is in the language of the launch
//! ([`crate::lang::startup_lang`]).

use acm_core::text;
use acm_core::text::{Lang, Text};

/// Whether notices are shown at all: release builds only. Debug builds have a
/// console, and tests must never block on a dialog.
pub const ENABLED: bool = cfg!(not(debug_assertions));

/// Shows a message box and waits until it is closed.
#[cfg(windows)]
pub fn message_box(title: &str, text: &str, error: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (text, title) = (wide(text), wide(title));
    let icon = if error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the
    // call; a null owner window is allowed.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | icon | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
pub fn message_box(_title: &str, _text: &str, _error: bool) {}

/// Text of the notice shown when the browser could not be opened.
pub fn browser_failed_text(url: &str, lang: Lang) -> String {
    text!(
        "ブラウザを開けませんでした。次の URL をブラウザで開いてください(Ctrl+C でこの内容をコピーできます)。\n\n{url}",
        "Could not open the browser. Open this URL in a browser (Ctrl+C copies this message).\n\n{url}",
        url = url,
    )
    .pick(lang)
    .to_owned()
}

/// Text of the notice shown when acm could not start: `error` is the
/// headline ([`crate::StartError::text`]) and `detail` what the OS said
/// about it, in the OS's language.
pub fn start_failed_text(error: &Text, detail: Option<&str>, lang: Lang) -> String {
    let t = match detail {
        Some(d) => text!(
            "acm を起動できませんでした。\n\n{error}\n\n詳細: {d}",
            "acm could not start.\n\n{error}\n\nDetails: {d}",
            error = error,
            d = d,
        ),
        None => text!(
            "acm を起動できませんでした。\n\n{error}",
            "acm could not start.\n\n{error}",
            error = error,
        ),
    };
    t.pick(lang).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::start_samples;
    use crate::{ArgError, StartError};
    use acm_core::text::has_japanese;

    #[test]
    fn texts_carry_the_details() {
        let url = "http://127.0.0.1:1/?code=ab";
        for lang in [Lang::Ja, Lang::En] {
            assert!(browser_failed_text(url, lang).ends_with(&format!("\n\n{url}")));
        }
        assert!(browser_failed_text(url, Lang::Ja).starts_with("ブラウザを開けませんでした。"));
        let error = StartError::Args(ArgError::Unknown("--bogus".into())).text();
        let ja = start_failed_text(&error, None, Lang::Ja);
        assert_eq!(
            ja,
            format!("acm を起動できませんでした。\n\n{}", error.ja())
        );
        let ja = start_failed_text(&error, Some("os says no"), Lang::Ja);
        assert!(ja.ends_with("\n\n詳細: os says no"), "{ja}");
    }

    /// What a release build shows, in English (instead of looking at the
    /// message box): every start error, with and without the OS's words.
    #[test]
    fn the_notices_in_english_hold_no_japanese() {
        let url = "http://127.0.0.1:1/?code=ab";
        let b = browser_failed_text(url, Lang::En);
        assert!(b.starts_with("Could not open the browser."), "{b}");
        assert!(!has_japanese(&b), "{b}");
        for e in start_samples() {
            // A missing home's sentence is `PathsError`'s own (see
            // `every_start_error_has_english`).
            if matches!(e, StartError::NoHome(_)) {
                continue;
            }
            let detail = e.detail();
            let s = start_failed_text(&e.text(), detail.as_deref(), Lang::En);
            assert!(s.starts_with("acm could not start.\n\n"), "{s}");
            assert!(s.contains(e.text().en()), "{s}");
            if let Some(d) = &detail {
                assert!(s.ends_with(&format!("\n\nDetails: {d}")), "{s}");
            }
            assert!(!has_japanese(&s), "{e:?}: {s}");
        }
    }

    /// Debug builds (and so `cargo test`) never show a dialog.
    #[cfg(debug_assertions)]
    #[test]
    fn disabled_in_debug_builds() {
        const { assert!(!ENABLED) };
    }
}
