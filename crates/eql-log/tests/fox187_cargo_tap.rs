// FOX-187 AC4: `.fox/cargo-tap` turns `cargo test` output into TAP with counts and ticket tags.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const MIXED: &str = "\
   Compiling eql-core v0.1.0 (/repo/crates/eql-core)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 1.23s
     Running unittests src/lib.rs (target/debug/deps/eql_core-0123456789abcdef)

running 2 tests
test parse::tests::reads_a_hit ... ok
test parse::tests::waits_for_windows ... ignored, only on Windows

test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/fox42_toggle.rs (target/debug/deps/fox42_toggle-0123456789abcdef)

running 4 tests
test toggle_persists_fox42_ac1 ... ok
test columns_and_widths_fox42_ac2_fox7_ac13 ... ok
test toggle_resets_fox42_ac3 ... FAILED
test reload_keeps_fox42_ac4 ... ignored

failures:

---- toggle_resets_fox42_ac3 stdout ----
thread 'toggle_resets_fox42_ac3' panicked at crates/eql-core/tests/fox42_toggle.rs:9:5:
the toggle stayed on


failures:
    toggle_resets_fox42_ac3

test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s

error: test failed, to rerun pass `-p eql-core --test fox42_toggle`
";

const ALL_PASS: &str = "\
     Running tests/fox42_toggle.rs (target/debug/deps/fox42_toggle-0123456789abcdef)

running 1 test
test toggle_persists_fox42_ac1 ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";

/// Feeds `input` to cargo-tap. Returns its stdout and exit code.
fn cargo_tap(input: &str) -> (String, Option<i32>) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.fox/cargo-tap");
    let mut child = Command::new(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("cannot run {}: {err}", script.display()));
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr, "", "cargo-tap must not crash");
    (String::from_utf8(out.stdout).unwrap(), out.status.code())
}

/// The `[FOX-N ACM]` tags in a line, in order.
fn tags(line: &str) -> Vec<&str> {
    line.match_indices("[FOX-").map(|(at, _)| &line[at..=at + line[at..].find(']').unwrap()]).collect()
}

#[test]
fn counts_tags_and_exit_code_fox187_ac4() {
    let (tap, code) = cargo_tap(MIXED);
    let lines: Vec<&str> = tap.lines().collect();
    for count in ["1..6", "# pass 3", "# fail 1", "# skipped 2"] {
        assert_eq!(lines.iter().filter(|line| **line == count).count(), 1, "one line {count:?} in:\n{tap}");
    }

    // (part of the function name, how its line starts, skipped, tags)
    let cases: [(&str, &str, bool, &[&str]); 6] = [
        ("reads_a_hit", "ok 1 ", false, &[]),
        ("waits_for_windows", "ok 2 ", true, &[]),
        ("toggle_persists", "ok 3 ", false, &["[FOX-42 AC1]"]),
        ("columns_and_widths", "ok 4 ", false, &["[FOX-42 AC2]", "[FOX-7 AC13]"]),
        ("toggle_resets", "not ok 5 ", false, &["[FOX-42 AC3]"]),
        ("reload_keeps", "ok 6 ", true, &["[FOX-42 AC4]"]),
    ];
    let results: Vec<&str> =
        lines.iter().copied().filter(|line| line.starts_with("ok ") || line.starts_with("not ok ")).collect();
    assert_eq!(results.len(), cases.len(), "one result line per test in:\n{tap}");
    for (line, (name, start, skipped, want)) in results.iter().zip(cases) {
        assert!(line.starts_with(start) && line.contains(name), "{line:?} should be {start:?} for {name}");
        assert_eq!(line.contains("# SKIP"), skipped, "skip mark of {line:?}");
        assert_eq!(tags(line), want, "tags of {line:?}");
    }

    assert!(matches!(code, Some(code) if code != 0), "a failed test gives a nonzero exit code, got {code:?}");
    assert_eq!(cargo_tap(ALL_PASS).1, Some(0), "nonzero comes from the failure, not from every run");
}
