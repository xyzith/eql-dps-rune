//! FOX-257: the installer's tests run only in `.fox/test-e2e`, one at a time. A stub `cargo`
//! records how the scripts call it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const INSTALLER: &str = "eql-installer";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// One call of the stub `cargo`.
#[derive(Debug)]
struct Call {
    /// `RUST_TEST_THREADS` as cargo got it; empty when not set.
    threads_env: String,
    /// The arguments for cargo, before `--`.
    cargo: Vec<String>,
    /// The arguments for the test program, after `--`.
    tests: Vec<String>,
}

impl Call {
    fn parse(line: &str) -> Call {
        let mut fields = line.split('\t').map(String::from);
        let threads_env = fields.next().unwrap();
        let mut cargo: Vec<String> = fields.collect();
        let tests = match cargo.iter().position(|arg| arg == "--") {
            Some(at) => cargo.split_off(at).split_off(1),
            None => Vec::new(),
        };
        Call { threads_env, cargo, tests }
    }

    /// The package and name of each test file it runs.
    fn suites(&self) -> Vec<(String, String)> {
        let mut packages = values(&self.cargo, "-p");
        packages.extend(values(&self.cargo, "--package"));
        let [package] = &packages[..] else { panic!("not one package: {self:?}") };
        values(&self.cargo, "--test").into_iter().map(|name| (package.clone(), name)).collect()
    }

    fn one_at_a_time(&self) -> bool {
        values(&self.tests, "--test-threads") == ["1"]
    }

    fn limited(&self) -> bool {
        !self.threads_env.is_empty() || self.cargo.iter().chain(&self.tests).any(|arg| arg.contains("test-threads"))
    }
}

/// The values of an option, given as `--name value` or `--name=value`.
fn values(args: &[String], name: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, arg) in args.iter().enumerate() {
        if arg == name {
            found.extend(args.get(at + 1).cloned());
        } else if let Some(value) = arg.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
            found.push(value.to_string());
        }
    }
    found
}

/// Runs a script of `.fox` with a `cargo` that writes its calls down and reports one passed test.
/// Each test gives its own `tag`: they run at the same time.
fn calls_of(script: &str, tag: &str) -> Vec<Call> {
    struct Home(PathBuf);
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let home = Home(std::env::temp_dir().join(format!("fox257-{tag}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    let bin = home.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    // Written by a shell, not by this process: a file this process had open for writing can fail to
    // execute with ETXTBSY.
    let stub = r#"#!/bin/sh
{ printf '%s' "${RUST_TEST_THREADS-}"; [ $# -eq 0 ] || printf '\t%s' "$@"; echo; } >> "$HOME/calls"
echo 'test stub ... ok'
"#;
    let made = Command::new("sh")
        .args(["-c", r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(bin.join("cargo"))
        .arg(stub)
        .status()
        .unwrap();
    assert!(made.success());

    let out = Command::new(repo_root().join(".fox").join(script))
        .current_dir(repo_root())
        .env("HOME", &home.0)
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()))
        .env_remove("RUST_TEST_THREADS")
        .output()
        .unwrap_or_else(|e| panic!("cannot run {script}: {e}"));
    assert!(out.status.success(), "{script} failed: {out:?}");
    let calls = std::fs::read_to_string(home.0.join("calls")).expect("the script never ran cargo");
    calls.lines().map(Call::parse).collect()
}

/// The package and name of each e2e test file on disk.
fn suites_on_disk() -> BTreeSet<(String, String)> {
    let root = repo_root();
    let mut dirs = vec![root.join("app"), root.join("installer")];
    for group in ["crates", "plugins"] {
        dirs.extend(std::fs::read_dir(root.join(group)).unwrap().map(|entry| entry.unwrap().path()));
    }
    let mut found = BTreeSet::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir.join("tests")) else { continue };
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        let name = manifest.lines().find_map(|line| line.strip_prefix("name = ")).expect("a package name");
        for file in entries.map(|entry| entry.unwrap().path()) {
            if file.extension().is_some_and(|e| e == "rs") {
                let stem = file.file_stem().unwrap().to_str().unwrap().to_string();
                found.insert((name.trim_matches('"').to_string(), stem));
            }
        }
    }
    found
}

#[test]
fn unit_runs_the_workspace_without_the_installer_fox257_ac3() {
    let calls = calls_of("test-unit", "ac3");

    let [call] = &calls[..] else { panic!("not one cargo call: {calls:?}") };
    assert_eq!(call.cargo[0], "test", "{call:?}");
    assert!(call.cargo.iter().any(|arg| arg == "--workspace"), "not the whole workspace: {call:?}");
    assert_eq!(values(&call.cargo, "--exclude"), [INSTALLER], "the excluded packages: {call:?}");
}

#[test]
fn e2e_runs_each_installer_file_one_test_at_a_time_fox257_ac4() {
    let calls = calls_of("test-e2e", "ac4");

    let run: BTreeSet<_> = calls.iter().flat_map(Call::suites).collect();
    let on_disk = suites_on_disk();
    assert!(on_disk.iter().any(|(package, _)| package == INSTALLER), "no installer tests on disk: {on_disk:?}");
    assert_eq!(run, on_disk, "the files run and the files on disk");

    let (installer, others): (Vec<_>, Vec<_>) =
        calls.iter().partition(|call| call.suites().iter().any(|(package, _)| package == INSTALLER));
    let limited: Vec<_> = others.into_iter().filter(|call| call.limited()).collect();
    assert!(limited.is_empty(), "other suites are limited too: {limited:#?}");
    let parallel: Vec<_> =
        installer.into_iter().filter(|call| !call.one_at_a_time()).flat_map(Call::suites).map(|(_, name)| name).collect();
    assert!(parallel.is_empty(), "installer files run without --test-threads=1: {parallel:#?}");
}
