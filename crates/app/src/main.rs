// No console window in release builds; logs go to ~/.acm/acm.log instead.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    match acm_app::main_entry(std::env::args().skip(1)) {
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
