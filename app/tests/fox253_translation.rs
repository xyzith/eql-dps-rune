//! FOX-253: starting the translation server: a taken port, a server that never starts, a broken model.
//!
//! Tests that need the bundled server run again as a child process: this executable, linked into a
//! temp folder next to a fake `llama/llama-server`. The child has its own network namespace, with
//! nothing in it but a loopback of its own. So port 8765 is free there whatever runs on this
//! machine, and nothing can be downloaded.
#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use eql_chat::model::QWEN;
use serde_json::json;

/// Set in the child: its temp folder.
const ROOT: &str = "FOX253_ROOT";
/// Set in the fake llama-server: the arguments it was started with.
const SERVER_ARGS: &str = "FOX253_SERVER_ARGS";
const TAKEN_PORT: u16 = 8765;
const WORDS: &str = "anyone want to join us tonight?";
const TRANSLATED: &str = "今晚有人要一起來嗎？";
const FROM_THE_OTHER_PROGRAM: &str = "這是別的程式的回答";
/// Unoptimised, hashing the 4.7 GB takes about 90 seconds on a PC and minutes on a Raspberry Pi.
const HASH_LIMIT: Duration = Duration::from_secs(15 * 60);

/// Runs `test` in the child process described above. In the child it gives the temp folder; in the
/// parent it gives `None` once the child has passed.
fn in_a_world_of_its_own(test: &str) -> Option<PathBuf> {
    if let Ok(args) = std::env::var(SERVER_ARGS) {
        play_llama_server(&args);
    }
    if let Some(root) = std::env::var_os(ROOT) {
        return Some(root.into());
    }
    let bench = Bench::new();
    let root = bench.empty_dir();
    let exe = root.join("app");
    let me = std::env::current_exe().unwrap();
    if fs::hard_link(&me, &exe).is_err() {
        fs::copy(&me, &exe).unwrap();
    }
    fs::create_dir(root.join("llama")).unwrap();
    script(
        &root.join("llama/llama-server"),
        &format!(
            "echo \"$*\" >> \"${ROOT}/started\"\n\
             {SERVER_ARGS}=\"$*\" exec \"${ROOT}/app\" --exact {test} --nocapture"
        ),
    );
    let out = Command::new("unshare")
        .args(["-rn", "sh", "-c", "ip link set lo up && exec \"$0\" --exact \"$1\" --nocapture"])
        .arg(&exe)
        .arg(test)
        .env(ROOT, &root)
        .env("HOME", &root)
        .env("XDG_DATA_HOME", root.join("data"))
        .env_remove("LOCALAPPDATA")
        .output()
        .expect("unshare");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // Marked, so that .fox/cargo-tap does not take the child's result lines for the parent's.
    let text = text.lines().map(|line| format!("child| {line}\n")).collect::<String>();
    assert!(out.status.success(), "in the child process:\n{text}");
    assert!(text.contains("1 passed"), "the child ran no test:\n{text}");
    None
}

fn script(file: &Path, body: &str) {
    fs::write(file, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

/// One line per start of the fake server: its arguments.
fn starts(file: &Path) -> Vec<String> {
    fs::read_to_string(file).unwrap_or_default().lines().map(str::to_string).collect()
}

fn argument(args: &str, name: &str) -> Option<String> {
    let mut words = args.split(' ');
    words.find(|word| *word == name)?;
    words.next().map(str::to_string)
}

/// The model file, or its unfinished download: the right size, all zeros.
fn fake_model(root: &Path, name: &str) -> PathBuf {
    let dir = root.join("data/dev.eql.dps/models");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    fs::File::create(&file).unwrap().set_len(QWEN.size).unwrap();
    file
}

type Requests = Arc<Mutex<Vec<String>>>;

/// Answers `/health` with 200 and every line with `answer`. Gives what it was asked.
fn serve(port: u16, answer: &'static str) -> Requests {
    let requests = Requests::default();
    let seen = requests.clone();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = reply(stream, answer, &seen);
        }
    });
    requests
}

fn reply(mut stream: TcpStream, answer: &str, seen: &Requests) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? <= 2 {
            break;
        }
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    seen.lock().unwrap().push(format!("{}{}", request, String::from_utf8_lossy(&body)));
    let body = json!({"choices": [{"message": {"role": "assistant", "content": answer}}]}).to_string();
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// The fake llama-server's process. The app kills it; it also ends by itself.
fn play_llama_server(args: &str) -> ! {
    let port = argument(args, "--port").expect("--port").parse().unwrap();
    serve(port, TRANSLATED);
    std::thread::sleep(Duration::from_secs(120));
    std::process::exit(0)
}

fn status(rt: &Rt) -> String {
    text(rt, "chat-engine")
}

/// Runs the app in real time until `done`, or fails after `limit`.
fn run_until(rt: &mut Rt, what: &str, limit: Duration, mut done: impl FnMut(&Rt) -> bool) {
    let start = Instant::now();
    while !done(rt) {
        assert!(start.elapsed() < limit, "waited {limit:?} for {what}; the chat column says: {}", status(rt));
        rt.frame(0.05);
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs the app for `time` and gives every status the chat column showed.
fn statuses_during(rt: &mut Rt, time: Duration) -> Vec<String> {
    let start = Instant::now();
    let mut seen = vec![status(rt)];
    while start.elapsed() < time {
        rt.frame(0.05);
        std::thread::sleep(Duration::from_millis(50));
        let now = status(rt);
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    seen
}

/// Opens the app with the bundled server and waits for one line of guild chat to be translated.
fn translate_a_line(root: &Path) -> (Bench, Rt) {
    fake_model(root, QWEN.file);
    let bench = Bench::new();
    let (mut rt, _) = bench.following_rowan(HATE);
    bench.append("Rowan", &[at(5, &format!("Tamsin tells the guild, '{WORDS}'"))]);
    run_until(&mut rt, "a translation", Duration::from_secs(40), |rt| {
        !text(rt, "chat-row-1-translated").is_empty()
    });
    (bench, rt)
}

#[test]
fn a_taken_port_moves_the_bundled_server_fox253_ac9() {
    let Some(root) = in_a_world_of_its_own("a_taken_port_moves_the_bundled_server_fox253_ac9") else { return };
    let other_program = serve(TAKEN_PORT, FROM_THE_OTHER_PROGRAM);
    let (_bench, rt) = translate_a_line(&root);

    let asked = other_program.lock().unwrap().clone();
    let chat: Vec<_> = asked.iter().filter(|request| request.starts_with("POST") || request.contains(WORDS)).collect();
    assert!(chat.is_empty(), "chat went to the program on {TAKEN_PORT}: {chat:?}");
    assert_text(&rt, "chat-row-1-translated", TRANSLATED);
    let started = starts(&root.join("started"));
    assert_eq!(started.len(), 1, "started once: {started:?}");
    let port = argument(&started[0], "--port").expect("--port");
    assert_ne!(port, TAKEN_PORT.to_string(), "{started:?}");
    assert!(!started[0].split(' ').any(|word| word == "-ngl"), "no -ngl in: {}", started[0]);
}

#[test]
fn the_bundled_server_picks_its_own_gpu_layers_fox253_ac9() {
    let Some(root) = in_a_world_of_its_own("the_bundled_server_picks_its_own_gpu_layers_fox253_ac9") else { return };
    let (_bench, rt) = translate_a_line(&root);

    assert_text(&rt, "chat-row-1-translated", TRANSLATED);
    let started = starts(&root.join("started"));
    assert_eq!(started.len(), 1, "started once: {started:?}");
    assert_eq!(argument(&started[0], "--port"), Some(TAKEN_PORT.to_string()), "the usual port when it is free");
    assert!(!started[0].split(' ').any(|word| word == "-ngl"), "no -ngl in: {}", started[0]);
}

#[test]
fn a_server_that_never_starts_is_given_up_fox253_ac10() {
    let bench = Bench::new();
    let dir = bench.empty_dir();
    let (server, started) = (dir.join("broken-server"), dir.join("started"));
    script(&server, &format!("echo \"$*\" >> '{}'\nexit 1", started.display()));
    // Free now, and nobody else is likely to take it during the test.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let configure = |model: &str| {
        let gguf = dir.join(model);
        fs::write(&gguf, "").unwrap();
        let text = format!("server={}\ngguf={}\nport={port}\n", server.display(), gguf.display());
        fs::write(bench.config.join("chat-engine.txt"), text).unwrap();
    };
    configure("first.gguf");
    let (mut rt, _) = bench.following_rowan(HATE);

    run_until(&mut rt, "3 starts", Duration::from_secs(45), |_| starts(&started).len() >= 3);
    // Longer than the 10 seconds between two tries.
    let shown = statuses_during(&mut rt, Duration::from_secs(16));
    assert_eq!(starts(&started).len(), 3, "starts after 3 failures in a row; the chat column said {shown:?}");
    let last = status(&rt);
    assert!(last.contains("停止") && last.contains("重試"), "it says that it stopped trying: {last}");

    configure("second.gguf");
    run_until(&mut rt, "a start after the config changed", Duration::from_secs(20), |_| starts(&started).len() > 3);
    assert!(starts(&started)[3].contains("second.gguf"), "with the new config: {:?}", starts(&started));
}

#[test]
fn a_broken_model_is_not_downloaded_again_fox253_ac11() {
    let Some(root) = in_a_world_of_its_own("a_broken_model_is_not_downloaded_again_fox253_ac11") else { return };
    // All of it is there, so only the hash is left to check.
    let part = fake_model(&root, &format!("{}.part", QWEN.file));
    let bench = Bench::new();
    let (mut rt, _) = bench.following_rowan(HATE);

    run_until(&mut rt, "the hash to be checked", HASH_LIMIT, |rt| status(rt).contains("hash"));
    assert!(!part.exists(), "the bad file is deleted");
    let reason = status(&rt);
    assert!(reason.contains("刪"), "it says so: {reason}");

    // Longer than the 10 seconds between two tries. A download would show here: it fails at once.
    let shown = statuses_during(&mut rt, Duration::from_secs(16));
    assert!(shown.iter().all(|status| status.contains("hash")), "it went on to something else: {shown:?}");
    assert_eq!(fs::read_dir(part.parent().unwrap()).unwrap().count(), 0, "no new model file");
    assert_eq!(starts(&root.join("started")), [""; 0], "and no server without a model");
}
