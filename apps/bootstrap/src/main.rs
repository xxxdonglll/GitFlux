#![cfg_attr(windows, windows_subsystem = "windows")]
fn main() {
    #[cfg(windows)]
    if let Err(e) = update_windows::setup::run() {
        if !std::env::args_os().any(|s| s == "--silent") {
            update_windows::setup::error(&i18n::fmt!(gitflux_operation_failed, e));
        }
        std::process::exit(1)
    }
}
