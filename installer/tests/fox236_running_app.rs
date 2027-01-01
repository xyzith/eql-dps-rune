//! FOX-236: whether a fake app still runs is told by its pid, also when Windows does not give the
//! path of its exe.

#[allow(dead_code)]
mod common;

use std::time::Duration;

use common::{fakes, ps, wait_until, HiddenPath, Lab, APP_LIFE, PS_LIMIT, REBUILD_LIMIT, START_LIMIT};

const ENDED: &str = "行程已結束";

/// A lab with the fake app running from the install folder. Gives its pid.
fn lab_with_running_app() -> (Lab, u32) {
    let lab = Lab::new();
    lab.fake_tauri_install();
    let pid = lab.start_app();
    (lab, pid)
}

fn kill(pid: u32) {
    ps(&format!("Stop-Process -Id {pid} -Force"));
    wait_until("the app to end", Duration::from_secs(20), || {
        ps(&format!("[bool](Get-Process -Id {pid} -ErrorAction SilentlyContinue)")) == "False"
    });
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox236_running_app.rs in a normal WSL terminal, outside the sandbox")]
fn an_app_whose_path_is_unreadable_at_first_is_running_fox236_ac1() {
    let (lab, pid) = lab_with_running_app();
    let hidden = HiddenPath::new(pid);

    let result = std::thread::scope(|s| {
        s.spawn(|| {
            // Long enough for the check's first look to come before it.
            std::thread::sleep(Duration::from_secs(4));
            hidden.show();
        });
        lab.check_app_running(pid)
    });

    assert_eq!(result, Ok(()));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox236_running_app.rs in a normal WSL terminal, outside the sandbox")]
fn an_app_whose_path_stays_unreadable_is_running_fox236_ac1() {
    let (lab, pid) = lab_with_running_app();
    let _hidden = HiddenPath::new(pid);

    assert_eq!(lab.check_app_running(pid), Ok(()));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox236_running_app.rs in a normal WSL terminal, outside the sandbox")]
fn a_closed_app_is_reported_as_ended_fox236_ac2() {
    let (lab, pid) = lab_with_running_app();
    kill(pid);

    let error = lab.check_app_running(pid).expect_err("the app was closed");

    assert!(error.contains(ENDED), "the message does not say {ENDED}: {error}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox236_running_app.rs in a normal WSL terminal, outside the sandbox")]
fn a_new_app_from_the_same_folder_is_not_the_old_one_fox236_ac2() {
    let (lab, old_pid) = lab_with_running_app();
    kill(old_pid);
    let new_pid = lab.start_app();
    assert_ne!(new_pid, old_pid, "Windows gave the same pid again");

    let error = lab.check_app_running(old_pid).expect_err("the old app was closed");

    assert!(error.contains(ENDED), "the message does not say {ENDED}: {error}");
    assert_eq!(lab.check_app_running(new_pid), Ok(()));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox236_running_app.rs in a normal WSL terminal, outside the sandbox")]
fn the_fake_app_outlives_the_longest_test_fox236_ac3() {
    // The built apps really sleep for APP_LIFE: `ldc.i4 <ms>; call` in their code.
    let mut sleep = vec![0x20];
    sleep.extend(i32::try_from(APP_LIFE.as_millis()).unwrap().to_le_bytes());
    sleep.push(0x28);
    for exe in [&fakes().old_app, &fakes().new_app] {
        assert!(exe.windows(sleep.len()).any(|w| w == sleep), "a fake app does not sleep for {APP_LIFE:?}");
    }

    // The longest test from the start of the app is
    // `replaces_the_tauri_version_and_keeps_its_data_fox190_ac5`. A wait can end one `ps` after its
    // limit, because its last look may begin just before that.
    let start_app = PS_LIMIT + START_LIMIT + PS_LIMIT;
    let assert_restarted = Duration::from_secs(20) + PS_LIMIT;
    // `uninstall_key` in `assert_installed` and in the test, then `tauri_key`.
    let registry = 3 * PS_LIMIT;
    let longest = start_app + REBUILD_LIMIT + assert_restarted + registry;

    assert!(APP_LIFE > longest, "the fake app ends after {APP_LIFE:?}, a test may take {longest:?}");
}
