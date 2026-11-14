// No console window in release builds; logs go to ~/.acm/acm.log instead.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    match acm_app::main_entry(std::env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("acm: {e}");
            ExitCode::FAILURE
        }
    }
}
