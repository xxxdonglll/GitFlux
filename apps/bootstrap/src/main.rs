#![cfg_attr(windows, windows_subsystem = "windows")]
fn main() {
    #[cfg(windows)]
    if let Err(e) = update_windows::setup::run() {
        if !std::env::args_os().any(|s| s == "--silent") {
            update_windows::setup::error(&format!("GitFlux 操作失败\n\n{e:#}"));
        }
        std::process::exit(1)
    }
}
