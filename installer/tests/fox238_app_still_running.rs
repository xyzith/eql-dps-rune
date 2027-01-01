//! FOX-238: "the app is still running" holds while other tests install and clean up, and says why
//! when it does not.

#[allow(dead_code)]
mod common;

use std::thread;

use common::{fakes, ps, q, win, Lab};

/// Unlike any pid, and not a code Windows or `Stop-Process` gives.
const EXIT_CODE: u32 = 987_654_321;
const ENDED: &str = "行程已結束";

/// Build, install, update over a running app, clean up: what the FOX-190 tests do.
fn install_update_and_clean_up() {
    let lab = Lab::with_app(&fakes().old_app);
    lab.rebuild_ok("-BuildOnly");
    lab.setup("/CHAT=1");
    lab.start_app();
    lab.set_app(&fakes().new_app);
    lab.set_llama(2);
    lab.rebuild_ok("");
}

/// Ends the lab's own app, and only that process, with `EXIT_CODE`.
fn end_app(lab: &Lab, pid: u32) {
    let exe = q(&win(&lab.install_dir().join("eql-dps.exe")));
    ps(&format!(
        "$p = Get-CimInstance Win32_Process -Filter 'ProcessId = {pid}'; \
         if ($p.ExecutablePath -ne {exe}) {{ throw 'not the app of this lab' }}; \
         $r = Invoke-CimMethod -InputObject $p -MethodName Terminate -Arguments @{{ Reason = [uint32]{EXIT_CODE} }}; \
         if ($r.ReturnValue -ne 0) {{ throw ('Terminate: ' + $r.ReturnValue) }}; \
         Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue; \
         if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ throw 'the app did not end' }}"
    ));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox238_app_still_running.rs in a normal WSL terminal, outside the sandbox")]
fn build_only_keeps_the_app_running_beside_other_installs_fox238_ac1() {
    let lab = Lab::new();
    lab.fake_tauri_install();
    let pid = lab.start_app();

    thread::scope(|scope| {
        let others: Vec<_> = (0..4).map(|_| scope.spawn(install_update_and_clean_up)).collect();
        // Again until the others are done, so it meets each of their steps.
        while !others.iter().all(|other| other.is_finished()) {
            lab.rebuild_ok("-BuildOnly");
            assert_eq!(lab.check_app_running(pid), Ok(()));
        }
        // Once more, after their last clean-up.
        assert_eq!(lab.check_app_running(pid), Ok(()));
    });
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox238_app_still_running.rs in a normal WSL terminal, outside the sandbox")]
fn an_ended_app_fails_the_check_with_its_exit_code_fox238_ac2() {
    let lab = Lab::new();
    lab.fake_tauri_install();
    let pid = lab.start_app();
    end_app(&lab, pid);

    let message = lab.check_app_running(pid).expect_err("the check passed");

    assert!(message.contains(ENDED), "it does not say that the process has ended: {message}");
    assert!(message.contains(&EXIT_CODE.to_string()), "no exit code {EXIT_CODE}: {message}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox238_app_still_running.rs in a normal WSL terminal, outside the sandbox")]
fn a_live_app_missing_from_the_list_is_not_called_ended_fox238_ac2() {
    let (lab, other) = (Lab::new(), Lab::new());
    other.fake_tauri_install();
    // Alive, but not this lab's app: it runs from the other's folder.
    let pid = other.start_app();

    let message = lab.check_app_running(pid).expect_err("the check passed");

    assert_eq!(other.check_app_running(pid), Ok(()));
    assert!(!message.contains(ENDED), "it calls a live process ended: {message}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox238_app_still_running.rs in a normal WSL terminal, outside the sandbox")]
fn an_installer_that_lost_its_folder_closes_no_app_fox238_ac1() {
    let (lab, other) = (Lab::new(), Lab::new());
    other.fake_tauri_install();
    let pid = other.start_app();

    lab.lose_install_dir_in_stop_app();
    lab.rebuild_ok("-BuildOnly");
    lab.setup("");

    assert_eq!(other.check_app_running(pid), Ok(()));
}
