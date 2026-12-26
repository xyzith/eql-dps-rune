//! The app without a window, for installer/tests/fox253_missing_dll.rs to run on Windows.
//!
//! `chat_probe <config folder> <log folder> <output file>` writes each new text of the chat
//! column's status to the output file, one per line, and ends after 30 seconds.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [config_dir, log_dir, output] = args.try_into().expect("chat_probe <config folder> <log folder> <output file>");
    let mut output = std::fs::File::create(output).expect("the output file");
    let options = eql_dps::Options { config_dir, log_dir };
    let mut rt = eql_dps::app_with(options).headless_runtime((1320.0, 864.0), rune::Env::default());
    let start = Instant::now();
    let mut last = String::new();
    while start.elapsed() < Duration::from_secs(30) {
        rt.frame(0.05);
        let status = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("chat-engine"));
        let text = status.and_then(|e| e.text).unwrap_or_default();
        if text != last {
            writeln!(output, "{text}").expect("write the status");
            last = text;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
