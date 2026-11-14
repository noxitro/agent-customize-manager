//! User-visible notices for release builds, which have no console window.
//!
//! Used when the browser cannot be opened (the URL is shown so it can be copied)
//! and when acm fails to start. Text shown here is never written to the log when
//! it carries a launch code.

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
pub fn browser_failed_text(url: &str) -> String {
    format!(
        "ブラウザを開けませんでした。次の URL をブラウザで開いてください(Ctrl+C でこの内容をコピーできます)。\n\n{url}"
    )
}

/// Text of the notice shown when acm could not start.
pub fn start_failed_text(error: &str) -> String {
    format!("acm を起動できませんでした。\n\n{error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_carry_the_details() {
        assert!(browser_failed_text("http://127.0.0.1:1/?code=ab").ends_with("?code=ab"));
        assert!(start_failed_text("理由").contains("理由"));
    }

    /// Debug builds (and so `cargo test`) never show a dialog.
    #[cfg(debug_assertions)]
    #[test]
    fn disabled_in_debug_builds() {
        const { assert!(!ENABLED) };
    }
}
