//! FOX-242: a lab's cleanup closes the fake apps it knows by pid, also when Windows does not give
//! the path of their exe, and leaves another program that has such a pid alone.

#[allow(dead_code)]
mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use common::{ps, wait_until, HiddenPath, Lab};

fn is_running(pid: u32) -> bool {
    ps(&format!("[bool](Get-Process -Id {pid} -ErrorAction SilentlyContinue)")) == "True"
}

/// Drops the lab while the path of its app, `pid`, stays hidden, and checks what that leaves.
fn assert_cleanup_closes_hidden_app(lab: Lab, pid: u32) {
    let dirs = lab.dirs();
    // Ends the app and removes the lab's things whatever the test finds. Locals drop in reverse
    // order: the path can be read again, then a second cleanup finds the app by it.
    let _again = lab.same_identity();
    let _hidden = HiddenPath::new(pid);

    let cleanup = catch_unwind(AssertUnwindSafe(|| drop(lab)));

    let message = cleanup.err().map(|e| *e.downcast::<String>().expect("a panic message"));
    let running = is_running(pid);
    let left: Vec<_> = dirs.iter().filter(|d| d.exists()).collect();
    assert!(
        message.is_none() && !running && left.is_empty(),
        "app {pid} still running: {running}; folders left: {left:?}; the cleanup said: {message:?}"
    );
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox242_cleanup_by_pid.rs in a normal WSL terminal, outside the sandbox")]
fn cleanup_closes_a_started_app_whose_path_is_unreadable_fox242_ac1() {
    let lab = Lab::new();
    lab.fake_tauri_install();
    let pid = lab.start_app();

    assert_cleanup_closes_hidden_app(lab, pid);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox242_cleanup_by_pid.rs in a normal WSL terminal, outside the sandbox")]
fn cleanup_leaves_an_eql_dps_from_another_folder_alone_fox242_ac2() {
    let other = Lab::new();
    other.fake_tauri_install();
    let pid = other.start_app();
    let lab = Lab::new();
    lab.remember_pid(pid);

    drop(lab);

    assert_eq!(other.check_app_running(pid), Ok(()));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox242_cleanup_by_pid.rs in a normal WSL terminal, outside the sandbox")]
fn cleanup_closes_a_restarted_app_whose_path_is_unreadable_fox242_ac3() {
    let lab = Lab::new();
    // Installs the app and opens it; only `app_pids` tells the lab its pid.
    lab.rebuild_ok("");
    let mut pids = Vec::new();
    wait_until("the app that rebuild.ps1 opens", Duration::from_secs(20), || {
        pids = lab.app_pids();
        pids.len() == 1
    });

    assert_cleanup_closes_hidden_app(lab, pids[0]);
}
