//! FOX-253: when llama-server cannot start for want of a DLL, the chat column says what to install.
//! Builds app/examples/chat_probe.rs with Windows' cargo: the exit code exists only there.
//!
//! Safety: runs only its own exe and a fake llama-server, from its own folder, on a free port.

#[allow(dead_code)]
mod common;

use std::fs;
use std::net::TcpListener;
use std::time::Duration;

use common::{build_on_windows, fake_exe, ps, q, wait_until, win, RunFolder};

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox253_missing_dll.rs in a normal WSL terminal, outside the sandbox")]
fn a_missing_dll_names_the_package_to_install_fox253_ac8() {
    let probe = build_on_windows("--example chat_probe", "", "examples/chat_probe.exe").unwrap_or_else(|e| panic!("{e}"));
    let folder = RunFolder::new("eql-dps-fox253-run-");
    for dir in ["config", "Logs", "data"] {
        fs::create_dir_all(folder.0.join(dir)).unwrap();
    }
    // Named like the app, so that `RunFolder` ends it if the test does not.
    let exe = folder.0.join("eql-dps.exe");
    fs::write(&exe, probe).unwrap();
    // STATUS_DLL_NOT_FOUND, as Windows ends a program whose DLL is missing. A program that really
    // misses one could open a message box on the desktop.
    let server = folder.0.join("fake-server.exe");
    fake_exe(&server, "Broken", "int Main() { return unchecked((int)0xC0000135); }");
    let model = folder.0.join("fake.gguf");
    fs::write(&model, "").unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    fs::write(
        folder.0.join("config/chat-engine.txt"),
        format!("server={}\r\ngguf={}\r\nport={port}\r\n", win(&server), win(&model)),
    )
    .unwrap();

    ps(&format!(
        "$env:LOCALAPPDATA = {}; $null = Start-Process -PassThru -WindowStyle Hidden -FilePath {} -WorkingDirectory {} \
         -ArgumentList 'config','Logs','status.txt'",
        q(&win(&folder.0.join("data"))),
        q(&win(&exe)),
        q(&win(&folder.0)),
    ));
    let status = || fs::read_to_string(folder.0.join("status.txt")).unwrap_or_default();
    wait_until("the chat column to say why the translation is off", Duration::from_secs(25), || {
        status().contains("翻譯沒開") || status().contains("Redistributable")
    });

    let said = status();
    assert!(said.contains("Microsoft Visual C++ Redistributable"), "the package's name: {said}");
    assert!(said.contains("x64"), "which of them: {said}");
}
