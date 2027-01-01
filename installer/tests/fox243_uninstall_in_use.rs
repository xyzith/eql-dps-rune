//! FOX-243: the uninstaller stops when it cannot delete the program, and can be run again.

#[allow(dead_code)]
mod common;

use std::time::Duration;

use common::{llama, tree, Data, Lab};

/// What the uninstaller returns when it stops.
const ABORTED: i32 = 2;
const NOTHING: [&str; 0] = [];

/// The app and chat installed, with settings and a model.
fn installed() -> (Lab, Data) {
    let lab = Lab::new();
    lab.rebuild_ok("-BuildOnly");
    lab.setup("/CHAT=1");
    let data = lab.seed_data();
    assert_eq!(missing(&lab, &data), NOTHING, "missing after the install");
    (lab, data)
}

/// Which parts of the install, the settings and the models are not there any more.
fn missing(lab: &Lab, data: &Data) -> Vec<&'static str> {
    let dir = lab.install_dir();
    let now = lab.data();
    let parts = [
        ("eql-dps.exe", dir.join("eql-dps.exe").is_file()),
        ("uninstall.exe", dir.join("uninstall.exe").is_file()),
        ("the llama folder", tree(&dir.join("llama")) == llama(1)),
        ("the start menu shortcut", lab.shortcut().is_file()),
        ("the uninstall key", lab.uninstall_key().is_some()),
        ("the settings", now.settings == data.settings),
        ("the models", now.local == data.local),
    ];
    parts.into_iter().filter(|(_, there)| !there).map(|(name, _)| name).collect()
}

/// Which parts of the program an uninstall left behind.
fn left(lab: &Lab) -> Vec<&'static str> {
    let parts = [
        ("the install folder", lab.install_dir().exists()),
        ("eql-dps.exe", lab.install_dir().join("eql-dps.exe").exists()),
        ("the start menu shortcut", lab.shortcut().exists()),
        ("the uninstall key", lab.uninstall_key().is_some()),
    ];
    parts.into_iter().filter(|(_, there)| *there).map(|(name, _)| name).collect()
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox243_uninstall_in_use.rs in a normal WSL terminal, outside the sandbox")]
fn an_exe_in_use_stops_the_uninstall_and_keeps_everything_fox243_ac1() {
    let (lab, data) = installed();

    let (code, open_to_the_end) = lab.uninstall_with_open_file("/DATA=1", "eql-dps.exe", None);

    assert_eq!(missing(&lab, &data), NOTHING, "missing after an uninstall that could not delete eql-dps.exe");
    assert!(open_to_the_end, "eql-dps.exe was closed before the uninstaller ended");
    assert_eq!(code, ABORTED, "the exit code");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox243_uninstall_in_use.rs in a normal WSL terminal, outside the sandbox")]
fn a_stopped_uninstall_can_be_run_again_fox243_ac2() {
    let (lab, data) = installed();
    lab.uninstall_with_open_file("/DATA=1", "eql-dps.exe", None);
    assert_eq!(missing(&lab, &data), NOTHING, "missing after the first uninstall, so it cannot be run again");

    let code = lab.uninstall_to_end("/DATA=1");

    assert_eq!(left(&lab), NOTHING, "left after the second uninstall");
    assert_eq!(code, 0, "the exit code");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox243_uninstall_in_use.rs in a normal WSL terminal, outside the sandbox")]
fn an_exe_in_use_for_3_seconds_is_waited_for_fox243_ac3() {
    let (lab, _) = installed();

    let (code, open_to_the_end) = lab.uninstall_with_open_file("", "eql-dps.exe", Some(Duration::from_secs(3)));

    assert_eq!(left(&lab), NOTHING, "left after an uninstall with eql-dps.exe in use for 3 seconds");
    assert!(!open_to_the_end, "the uninstaller ended before eql-dps.exe was closed");
    assert_eq!(code, 0, "the exit code");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox243_uninstall_in_use.rs in a normal WSL terminal, outside the sandbox")]
fn a_llama_file_in_use_stops_the_uninstall_until_it_is_closed_fox243_ac4() {
    let (lab, data) = installed();

    let (code, open_to_the_end) = lab.uninstall_with_open_file("/DATA=1", "llama/ggml-1.dll", None);

    // The app and other llama files may be gone.
    let mut missing = missing(&lab, &data);
    missing.retain(|part| ["uninstall.exe", "the uninstall key", "the settings", "the models"].contains(part));
    assert_eq!(missing, NOTHING, "missing after an uninstall that could not delete a llama file");
    assert!(open_to_the_end, "the llama file was closed before the uninstaller ended");

    let second = lab.uninstall_to_end("/DATA=1");

    assert_eq!(left(&lab), NOTHING, "left after the second uninstall");
    assert_eq!((code, second), (ABORTED, 0), "the exit codes");
}
