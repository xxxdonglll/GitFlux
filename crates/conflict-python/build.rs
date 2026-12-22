use std::{env, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=runtime.ps1");
    println!("cargo:rerun-if-env-changed=GITFLUX_RUNTIME_CACHE");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    assert_eq!(env::var("CARGO_CFG_TARGET_ARCH").unwrap(), "x86_64");
    let status = Command::new("powershell.exe")
        .env_remove("PSModulePath")
        .args(["-NoProfile", "-NonInteractive", "-File", "runtime.ps1"])
        .arg(env::var_os("OUT_DIR").unwrap())
        .status()
        .expect("PowerShell is required to prepare the bundled interpreter");
    assert!(status.success(), "Cannot prepare verified Python runtime");
}
