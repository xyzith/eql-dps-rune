//! FOX-257: an update waits for `eql-dps.exe` while another program has it open, and says so when
//! it stays open.

#[allow(dead_code)]
mod common;

use std::fs;
use std::time::Duration;

use common::{fakes, Lab};

/// The old app installed and running, and the new one ready to be built. Gives the app's pid.
fn old_app_running(lab: &Lab) -> u32 {
    lab.set_app(&fakes().old_app);
    lab.rebuild_ok("-BuildOnly");
    lab.setup("/CHAT=0");
    assert!(installed_exe(lab) == fakes().old_app, "the first install is not the old app");
    lab.set_app(&fakes().new_app);
    lab.start_app()
}

fn installed_exe(lab: &Lab) -> Vec<u8> {
    fs::read(lab.install_dir().join("eql-dps.exe")).expect("the installed app")
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox257_exe_in_use.rs in a normal WSL terminal, outside the sandbox")]
fn an_exe_in_use_for_3_seconds_does_not_fail_the_update_fox257_ac1() {
    let lab = Lab::new();
    let app = old_app_running(&lab);

    let (out, took) = lab.rebuild_with_exe_in_use(app, Some(Duration::from_secs(3)));

    assert!(out.ok, "the update failed; the installer ended {took:?} after it closed the app:\n{}", out.text);
    assert!(installed_exe(&lab) == fakes().new_app, "the installed exe is not the new one");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox257_exe_in_use.rs in a normal WSL terminal, outside the sandbox")]
fn an_exe_in_use_all_the_time_fails_the_update_after_10_seconds_and_says_why_fox257_ac2() {
    let lab = Lab::new();
    let app = old_app_running(&lab);

    let (out, took) = lab.rebuild_with_exe_in_use(app, None);

    assert!(installed_exe(&lab) == fakes().old_app, "the old exe changed");
    assert!(!out.ok, "the update must fail:\n{}", out.text);
    // PowerShell breaks long error lines anywhere.
    let text: String = out.text.split_whitespace().collect();
    assert!(text.contains("安裝失敗"), "it is not the install that failed:\n{}", out.text);
    // Together, so that one missing does not hide the other.
    let mut wrong = Vec::new();
    if !(Duration::from_secs(8)..=Duration::from_secs(20)).contains(&took) {
        wrong.push(format!("the installer tried for {took:?}, not about 10 seconds"));
    }
    if !text.contains("寫不進eql-dps.exe") {
        wrong.push("the output does not say 寫不進 eql-dps.exe".to_string());
    }
    assert!(wrong.is_empty(), "{wrong:#?}\n{}", out.text);
}
