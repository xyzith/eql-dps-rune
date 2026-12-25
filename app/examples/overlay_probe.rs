//! The real window for installer/tests/fox208_overlay.rs to measure on Windows, worked through the
//! tray's own code. Never touches the user's settings: both folders come from the command line.
//!
//! `overlay_probe <config folder> <log folder> <command file>`. Each line added to the command
//! file is the id of a tray item to choose.
// No console: it would be a second window of this process.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let mut path = || {
        let given = args.next().expect("overlay_probe <config folder> <log folder> <command file>");
        std::path::absolute(PathBuf::from(given)).expect("a path")
    };
    let options = eql_dps::Options { config_dir: path(), log_dir: path() };
    let commands = path();
    let app = eql_dps::app_with(options);
    let handle = app.handle();
    std::thread::spawn(move || {
        let mut done = 0;
        loop {
            let text = std::fs::read_to_string(&commands).unwrap_or_default();
            // A line without its end is still being written.
            let whole = text.rfind('\n').map_or("", |end| &text[..end]);
            for id in whole.lines().skip(done).map(|line| line.trim().to_string()) {
                done += 1;
                handle.update(move |state, tx| eql_dps::tray::pick(state, tx, &id));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    app.run();
}
