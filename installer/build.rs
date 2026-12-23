//! Sets `cfg(windows_reachable)` when this is WSL on Windows. The tests are ignored elsewhere, so
//! `cargo test --workspace` still passes there and shows them as skipped.

const POWERSHELL: &str = "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";

fn main() {
    println!("cargo::rerun-if-changed={POWERSHELL}");
    println!("cargo::rustc-check-cfg=cfg(windows_reachable)");
    if std::path::Path::new(POWERSHELL).exists() {
        println!("cargo::rustc-cfg=windows_reachable");
    }
}
