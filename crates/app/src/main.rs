// No console window in release builds; logs go to ~/.acm/acm.log instead.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;

use std::process::ExitCode;

fn main() -> ExitCode {
    // Debug builds on a fake home only (the e2e tests): the updates of the
    // lock-file skills may ask a local stand-in for GitHub. A release build
    // has no such switch and never reads the variable.
    #[cfg(debug_assertions)]
    acm_app::server::use_test_github(
        std::env::var_os(acm_core::paths::ACM_HOME_ENV),
        std::env::var_os(acm_app::server::TEST_GITHUB_ENV),
    );
    match acm_app::main_entry(std::env::args().skip(1), desktop::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // In the language of the launch (`acm_app::lang`).
            eprintln!("acm: {e}");
            // Release builds have no console: show the failure to the user.
            if acm_app::notify::ENABLED {
                acm_app::notify::message_box(
                    "acm",
                    &acm_app::notify::start_failed_text(
                        &e.error.text(),
                        e.error.detail().as_deref(),
                        e.lang,
                    ),
                    true,
                );
            }
            ExitCode::FAILURE
        }
    }
}
