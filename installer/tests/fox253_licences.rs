//! FOX-253: the licence texts are installed with the program and removed with it.

#[allow(dead_code)]
mod common;

use common::{llama, tree, Lab, Tree};

const MIT: &str = "Permission is hereby granted, free of charge";
/// Whose text, and what is in it.
const TEXTS: [(&str, &[&str]); 4] = [
    ("this project's licence", &["xyzith", MIT]),
    ("Rune's licence", &["Copyright (c) 2026 Anomaly", MIT]),
    ("Rune's third-party notices", &["Rune incorporates the third-party assets", "Chromium"]),
    ("llama.cpp's licence", &["The ggml authors", MIT]),
];

/// The installed files that have this text, leaving out what came in the llama.cpp download.
fn files_with(installed: &Tree, words: &[&str]) -> Vec<String> {
    let downloaded: Vec<String> = llama(1).into_keys().map(|name| format!("llama/{name}")).collect();
    let has = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes).split_whitespace().collect::<Vec<_>>().join(" ");
        words.iter().all(|word| text.contains(word))
    };
    installed.iter().filter(|(name, bytes)| !downloaded.contains(name) && has(bytes)).map(|(name, _)| name.clone()).collect()
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox253_licences.rs in a normal WSL terminal, outside the sandbox")]
fn licences_come_and_go_with_the_program_fox253_ac12() {
    let lab = Lab::new();
    lab.rebuild_ok("-BuildOnly");
    lab.setup("/CHAT=1");
    let installed = tree(&lab.install_dir());
    assert!(installed.contains_key("llama/llama-server.exe"), "chat is installed: {:?}", installed.keys());

    let missing: Vec<&str> =
        TEXTS.iter().filter(|(_, words)| files_with(&installed, words).is_empty()).map(|(whose, _)| *whose).collect();
    assert_eq!(missing, [""; 0], "not in the install folder, which has {:?}", installed.keys());

    assert_eq!(lab.uninstall_to_end(""), 0, "the uninstaller's exit code");
    let left: Vec<String> = tree(&lab.install_dir()).into_keys().collect();
    assert_eq!(left, [""; 0], "left after the uninstall");
    assert!(!lab.install_dir().exists(), "the install folder is gone");
}
