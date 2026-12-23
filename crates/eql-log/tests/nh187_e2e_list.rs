// NH-187 AC3: `.navihub/test-e2e --list` prints every e2e test file and runs none of them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const THIS_FILE: &str = "crates/eql-log/tests/nh187_e2e_list.rs";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// A home whose `cargo` only leaves a marker. The script reads `$HOME/.cargo/env`, so the stub
/// is reached both through that file and through PATH.
struct StubHome(PathBuf);

impl StubHome {
    fn new() -> Self {
        let home = std::env::temp_dir().join(format!("nh187-ac3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let bin = home.join(".cargo/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(home.join(".cargo/env"), "export PATH=\"$HOME/.cargo/bin:$PATH\"\n").unwrap();
        // Written by a shell, not by this process: a file this process had open for writing can
        // fail to execute with ETXTBSY.
        let made = Command::new("sh")
            .arg("-c")
            .arg(r#"printf '#!/bin/sh\necho "$@" >> "$HOME/cargo-was-run"\nexit 1\n' > "$1" && chmod 755 "$1""#)
            .arg("sh")
            .arg(bin.join("cargo"))
            .status()
            .unwrap();
        assert!(made.success());
        Self(home)
    }

    fn cargo_was_run(&self) -> bool {
        self.0.join("cargo-was-run").exists()
    }

    fn test_e2e(&self, arg: &str) -> Output {
        let script = repo_root().join(".navihub/test-e2e");
        let path = format!("{}:{}", self.0.join(".cargo/bin").display(), std::env::var("PATH").unwrap());
        Command::new(&script)
            .arg(arg)
            .current_dir(repo_root())
            .env("HOME", &self.0)
            .env("PATH", path)
            .output()
            .unwrap_or_else(|err| panic!("cannot run {}: {err}", script.display()))
    }
}

impl Drop for StubHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The `.rs` files directly in `<package>/tests`, relative to the repo root.
fn tests_of(root: &Path, package: &str, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(root.join(package).join("tests")) else {
        return;
    };
    for entry in entries {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".rs") {
            found.push(format!("{package}/tests/{name}"));
        }
    }
}

fn e2e_files_on_disk() -> Vec<String> {
    let root = repo_root();
    let mut found = Vec::new();
    tests_of(&root, "app", &mut found);
    tests_of(&root, "installer", &mut found);
    for group in ["crates", "plugins"] {
        for entry in std::fs::read_dir(root.join(group)).into_iter().flatten() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            tests_of(&root, &format!("{group}/{name}"), &mut found);
        }
    }
    found.sort();
    found
}

#[test]
fn list_prints_every_e2e_file_and_runs_nothing_nh187_ac3() {
    let home = StubHome::new();
    let out = home.test_e2e("--list");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");

    let stdout = String::from_utf8(out.stdout).unwrap();
    let mut listed: Vec<&str> = stdout.lines().collect();
    listed.sort();
    assert_eq!(listed, e2e_files_on_disk(), "one line per e2e file on disk");
    assert!(listed.contains(&THIS_FILE), "a crate's test file is listed: {listed:?}");
    assert!(listed.iter().any(|file| file.starts_with("app/tests/")), "the app's test files are listed: {listed:?}");
    assert!(!home.cargo_was_run(), "--list must not run cargo");

    // The marker means something only if a real run would have left it.
    home.test_e2e(THIS_FILE);
    assert!(home.cargo_was_run(), "running a file goes through the stub cargo");
}
