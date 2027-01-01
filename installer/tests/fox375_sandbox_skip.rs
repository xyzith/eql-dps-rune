//! FOX-375: in the ticket sandbox the tests that need Windows are skipped, and say how to run them
//! outside it. Anywhere WSL's channel to Windows exists they run, and a failed call is a failure.
//!
//! Runs `.fox/test-e2e` on fox208_overlay.rs with a fake channel and a fake powershell.exe, so these
//! tests need no Windows and give the same result inside and outside the sandbox.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const COMMAND: &str = ".fox/test-e2e installer/tests/fox208_overlay.rs";

/// One machine: its build output, its powershell.exe, and a channel that can come and go.
/// Starts in the sandbox: powershell.exe is there, the channel is not. Dropping it removes it all.
struct Place(PathBuf);

/// What one run of `COMMAND` gave.
struct Run {
    ok: bool,
    tap: String,
    /// How often this run called powershell.exe.
    calls: usize,
}

impl Place {
    fn sandbox(name: &str) -> Place {
        let place = Place(Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fox375-{name}-{}", std::process::id())));
        // The channel is as old as the machine's start, long before any build. Moving it keeps that time.
        fs::create_dir_all(place.0.join("channel-away")).unwrap();
        let boot = SystemTime::now() - Duration::from_secs(24 * 60 * 60);
        File::open(place.0.join("channel-away")).unwrap().set_modified(boot).unwrap();

        let powershell = place.0.join("powershell.exe");
        fs::write(&powershell, "#!/bin/sh\necho called >> \"$0.calls\"\nexit 1\n").unwrap();
        fs::set_permissions(&powershell, fs::Permissions::from_mode(0o755)).unwrap();
        place
    }

    fn leave_sandbox(&self) {
        fs::rename(self.0.join("channel-away"), self.0.join("channel")).unwrap();
    }

    fn enter_sandbox(&self) {
        fs::rename(self.0.join("channel"), self.0.join("channel-away")).unwrap();
    }

    fn calls(&self) -> usize {
        fs::read_to_string(self.0.join("powershell.exe.calls")).unwrap_or_default().lines().count()
    }

    fn run(&self) -> Run {
        let before = self.calls();
        let (script, file) = COMMAND.split_once(' ').unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let out = Command::new(root.join(script))
            .arg(file)
            .current_dir(root)
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .env("EQL_TEST_WSL_CHANNEL", self.0.join("channel"))
            .env("EQL_TEST_POWERSHELL", self.0.join("powershell.exe"))
            .output()
            .unwrap();
        // Marked, so that a failure that prints this is not read as results of this file's own.
        let tap = String::from_utf8_lossy(&out.stdout).lines().map(|line| format!("| {line}\n")).collect();
        Run { ok: out.status.success(), tap, calls: self.calls() - before }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Run {
    /// The result line of each test; both tests of the file must be there.
    fn results(&self) -> Vec<&str> {
        let lines: Vec<&str> =
            self.tap.lines().filter(|line| line.starts_with("| ok ") || line.starts_with("| not ok ")).collect();
        for tag in ["[FOX-208 AC1]", "[FOX-208 AC2]"] {
            assert!(lines.iter().any(|line| line.contains(tag)), "no result for {tag}:\n{}", self.tap);
        }
        lines
    }

    #[track_caller]
    fn assert_skipped(&self) {
        for line in self.results() {
            assert!(line.starts_with("| ok ") && line.contains("# SKIP"), "not skipped: {line}\n{}", self.tap);
        }
        assert!(self.ok, "the script succeeds:\n{}", self.tap);
        assert_eq!(self.calls, 0, "a skipped test does not call Windows");
    }

    #[track_caller]
    fn assert_called_and_failed(&self) {
        for line in self.results() {
            assert!(line.starts_with("| not ok "), "did not fail: {line}\n{}", self.tap);
        }
        assert!(!self.ok, "the script fails:\n{}", self.tap);
        assert!(self.calls > 0, "the tests never called EQL_TEST_POWERSHELL:\n{}", self.tap);
    }
}

#[test]
fn skips_say_why_and_leaving_the_sandbox_runs_the_tests_fox375_ac1_fox375_ac2_fox375_ac4() {
    let place = Place::sandbox("leave");
    let run = place.run();
    run.assert_skipped();
    for line in run.results() {
        let reason = line.split_once("# SKIP").map_or("", |(_, reason)| reason);
        for part in ["WSL", "outside the sandbox", COMMAND] {
            assert!(reason.contains(part), "the skip reason lacks {part:?}: {line}");
        }
    }
    place.leave_sandbox();
    place.run().assert_called_and_failed();
}

#[test]
fn a_failed_call_is_a_failure_and_entering_the_sandbox_skips_fox375_ac3_fox375_ac4() {
    let place = Place::sandbox("enter");
    place.leave_sandbox();
    place.run().assert_called_and_failed();
    place.enter_sandbox();
    place.run().assert_skipped();
}
