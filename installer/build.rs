//! Sets `cfg(windows_reachable)` when this is WSL and it can call Windows. The tests are ignored
//! elsewhere, so `cargo test --workspace` still passes there and shows them as skipped.
//!
//! Also passes the powershell.exe it looked for to the tests, as `EQL_POWERSHELL`, so that they call the same one.
//!
//! Only a missing powershell.exe or a missing channel skips them. A call that fails fails its test.

use std::env;
use std::path::Path;

const POWERSHELL: &str = "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";
/// The sockets WSL starts Windows programs through. The ticket sandbox has powershell.exe but not these.
const CHANNEL: &str = "/run/WSL";

fn main() {
    // A file that never exists makes cargo run this each time. Watching the channel would not do: it
    // is older than the last build, so cargo would not notice that it is back.
    println!("cargo::rerun-if-changed=no-such-file");
    println!("cargo::rustc-check-cfg=cfg(windows_reachable)");
    // fox375_sandbox_skip.rs sets these two to paths of its own.
    let powershell = env::var("EQL_TEST_POWERSHELL").unwrap_or_else(|_| POWERSHELL.into());
    let channel = env::var("EQL_TEST_WSL_CHANNEL").unwrap_or_else(|_| CHANNEL.into());
    println!("cargo::rustc-env=EQL_POWERSHELL={powershell}");
    if Path::new(&powershell).exists() && Path::new(&channel).exists() {
        println!("cargo::rustc-cfg=windows_reachable");
    }
}
