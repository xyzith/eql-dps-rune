//! FOX-190: `rebuild.ps1` and the installer, run for real on Windows under a throwaway product
//! name. Only the app, llama.cpp and `cargo` are fakes.

mod common;

use std::fs;
use std::time::Duration;

use common::{fakes, llama, tree, wait_until, Lab};

/// The installed app is the new one, and `llama\` is exactly this version (`None`: no llama).
fn assert_installed(lab: &Lab, llama_version: Option<u32>) {
    let dir = lab.install_dir();
    let exe = fs::read(dir.join("eql-dps.exe")).expect("the installed app");
    assert!(exe == fakes().new_app, "the installed exe is not the new one");
    assert!(dir.join("uninstall.exe").is_file(), "no uninstaller");
    assert!(lab.shortcut().is_file(), "no start menu shortcut");
    assert!(lab.uninstall_key().is_some(), "no uninstall entry");
    assert_eq!(tree(&dir.join("llama")), llama_version.map(llama).unwrap_or_default(), "the llama folder");
}

/// The app from before is closed, and one started from the install folder runs instead.
fn assert_restarted(lab: &Lab, old_pid: u32) {
    wait_until("the new app to run instead of the old one", Duration::from_secs(20), || {
        let pids = lab.app_pids();
        pids.len() == 1 && pids[0] != old_pid
    });
}

/// Builds and installs the old app with llama.cpp 1, then points the next build at the new app
/// with llama.cpp 2.
fn install_then_prepare_update(lab: &Lab, chat: &str) {
    lab.set_app(&fakes().old_app);
    lab.rebuild_ok("-BuildOnly");
    lab.setup(chat);
    let exe = fs::read(lab.install_dir().join("eql-dps.exe")).expect("the installed app");
    assert!(exe == fakes().old_app, "the first install is not the old app");
    let expected = if chat == "/CHAT=1" { llama(1) } else { Default::default() };
    assert_eq!(tree(&lab.install_dir().join("llama")), expected, "the first install's llama folder");
    lab.set_app(&fakes().new_app);
    lab.set_llama(2);
}

fn assert_stopped_on_hash(lab: &Lab, args: &str) {
    let out = lab.rebuild(args);
    let text = out.text.to_lowercase();
    assert!(!out.ok, "a wrong sha256 must fail:\n{}", out.text);
    assert!(text.contains("sha256") || text.contains("hash"), "the message does not name the hash:\n{}", out.text);
    assert!(lab.setups().is_empty(), "an installer is there: {:?}", lab.setups());
    assert!(tree(&lab.unpacked_llama()).is_empty(), "llama.cpp was unpacked");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn wrong_sha256_stops_before_packing_and_installing_fox190_ac1() {
    let lab = Lab::new();
    lab.break_llama_hash();
    assert_stopped_on_hash(&lab, "");
    assert!(!lab.install_dir().exists(), "it was installed");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn wrong_sha256_leaves_no_installer_from_an_earlier_build_fox190_ac1() {
    let lab = Lab::new();
    lab.rebuild_ok("-BuildOnly");
    assert_eq!(lab.setups().len(), 1);
    assert_eq!(tree(&lab.unpacked_llama()), llama(1));

    lab.break_llama_hash();
    assert_stopped_on_hash(&lab, "-BuildOnly");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn rebuild_updates_and_keeps_chat_model_and_settings_fox190_ac2() {
    let lab = Lab::new();
    install_then_prepare_update(&lab, "/CHAT=1");
    let data = lab.seed_data();
    let old_pid = lab.start_app();

    lab.rebuild_ok("");

    assert_restarted(&lab, old_pid);
    assert_installed(&lab, Some(2));
    assert_eq!(lab.data(), data);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn silent_setup_keeps_chat_model_and_settings_fox190_ac2() {
    let lab = Lab::new();
    install_then_prepare_update(&lab, "/CHAT=1");
    let data = lab.seed_data();
    lab.rebuild_ok("-BuildOnly");

    lab.setup("");

    assert_installed(&lab, Some(2));
    assert_eq!(lab.data(), data);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn update_without_chat_stays_without_llama_server_fox190_ac3() {
    let lab = Lab::new();
    install_then_prepare_update(&lab, "/CHAT=0");
    // A model alone must not bring chat back.
    let data = lab.seed_data();

    lab.rebuild_ok("");

    assert_installed(&lab, None);
    assert_eq!(lab.data(), data);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn build_only_leaves_the_running_app_and_its_install_alone_fox190_ac4() {
    let lab = Lab::new();
    lab.fake_tauri_install();
    let pid = lab.start_app();
    let (files, entry) = (tree(&lab.install_dir()), lab.uninstall_key());

    lab.rebuild_ok("-BuildOnly");

    assert_eq!(lab.setups().len(), 1, "one installer: {:?}", lab.setups());
    assert_eq!(tree(&lab.unpacked_llama()), llama(1));
    assert!(lab.cargo_args().contains("--release"), "cargo got: {}", lab.cargo_args());
    lab.check_app_running(pid).unwrap_or_else(|e| panic!("{e}"));
    assert!(tree(&lab.install_dir()) == files, "the install folder changed");
    assert_eq!(lab.uninstall_key(), entry);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn replaces_the_tauri_version_and_keeps_its_data_fox190_ac5() {
    let lab = Lab::new();
    lab.fake_tauri_install();
    assert!(lab.tauri_key().is_some());
    let data = lab.seed_data();
    let old_pid = lab.start_app();

    lab.rebuild_ok("");

    assert_restarted(&lab, old_pid);
    // `llama(0)` is the old version's: its own file is gone too.
    assert_installed(&lab, Some(1));
    let uninstaller = fs::read(lab.install_dir().join("uninstall.exe")).unwrap();
    assert!(uninstaller != fakes().noop, "the old uninstaller is still there");
    let entry = lab.uninstall_key().unwrap();
    let command = entry.get("UninstallString").expect("UninstallString");
    assert!(command.contains(&common::win(&lab.install_dir().join("uninstall.exe"))), "UninstallString: {command}");
    assert_eq!(lab.tauri_key(), None, "Tauri's key is left");
    assert_eq!(lab.data(), data);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn a_llama_file_in_use_fails_the_update_and_keeps_chat_fox190_ac2() {
    let lab = Lab::new();
    install_then_prepare_update(&lab, "/CHAT=1");
    let installed = || tree(&lab.install_dir().join("llama"));
    let file = llama(1).into_keys().find(|name| name != "llama-server.exe").unwrap();

    for args in ["", "-Chat off"] {
        let out = lab.rebuild_with_open_file(&format!("llama/{file}"), args);
        assert!(!out.ok && out.text.contains("setup.exe"), "the install must fail ({args}):\n{}", out.text);
        assert_eq!(installed(), llama(1), "{args}");
    }

    lab.rebuild_ok("");
    assert_installed(&lab, Some(2));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn a_llama_file_open_for_a_moment_does_not_fail_the_update_fox190_ac2() {
    let lab = Lab::new();
    install_then_prepare_update(&lab, "/CHAT=1");

    let out = lab.rebuild_with_briefly_open_file("llama/llama-server.exe", "");

    assert!(out.ok, "{}", out.text);
    assert_installed(&lab, Some(2));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn chat_can_be_turned_off_without_losing_the_model() {
    let lab = Lab::new();
    lab.rebuild_ok("-Chat on");
    assert_installed(&lab, Some(1));
    let data = lab.seed_data();

    lab.rebuild_ok("-Chat off");

    assert_installed(&lab, None);
    assert_eq!(lab.data(), data);
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox190_installer.rs in a normal WSL terminal, outside the sandbox")]
fn uninstall_deletes_settings_and_models_only_when_told() {
    let lab = Lab::new();
    lab.rebuild_ok("-BuildOnly");
    lab.setup("/CHAT=1");
    let data = lab.seed_data();

    lab.uninstall_and_wait("");
    assert_eq!(lab.uninstall_key(), None);
    assert!(!lab.shortcut().exists(), "the shortcut is left");
    let left: Vec<_> = tree(&lab.install_dir()).into_keys().filter(|f| f != "uninstall.exe").collect();
    assert!(left.is_empty(), "left in the install folder: {left:?}");
    assert_eq!(lab.data(), data);

    lab.setup("/CHAT=1");
    assert_eq!(lab.data(), data);
    lab.uninstall("/DATA=1");
    wait_until("the program and both data folders to go", Duration::from_secs(30), || {
        !lab.install_dir().exists() && !lab.settings_dir().exists() && !lab.data_dir().exists()
    });
    assert_eq!(lab.uninstall_key(), None);
}
