// FOX-187 AC2: the app starts on a Linux without a display and its first frame draws the window: with no
// log to read, it says so.

use std::process::Command;

use rune::Env;

const TEST: &str = "first_frame_says_there_is_no_log_without_a_display_fox187_ac2";
const CHILD: &str = "FOX187_WITHOUT_DISPLAY";

#[test]
fn first_frame_says_there_is_no_log_without_a_display_fox187_ac2() {
    if std::env::var_os(CHILD).is_some() {
        return first_frame_says_there_is_no_log();
    }
    // The app's own settings folder, not the one of whoever runs the tests.
    let config = std::env::temp_dir().join(format!("eql-dps-fox187-{}", std::process::id()));
    // Run this same test again in a process that has no display, whatever this machine has.
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture"])
        .env(CHILD, "1")
        .env("APPDATA", &config)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&config);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{}\n{stdout}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn first_frame_says_there_is_no_log() {
    let mut rt = eql_dps::app().headless_runtime((960.0, 600.0), Env::default());
    rt.frame(0.0);
    let tree = rt.accessibility_json();
    // The root is the window, named after its title; only what is drawn inside it counts.
    let children = tree.get("children").and_then(|children| children.as_array()).unwrap_or_default();
    let inside: Vec<String> = children.iter().map(|child| child.to_string()).collect();
    assert!(inside.iter().any(|child| child.contains("找不到 log")), "the window does not say so: {tree}");
}
