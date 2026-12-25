//! FOX-189: the chat column, with a fake translation server on this machine.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::{json, Value};

const FIGHT_COLUMNS: [&str; 3] = ["fights", "lists", "person"];
/// What the fake server knows: the line it is asked about, and its answer.
const ANSWERS: [(&str, &str); 4] = [
    ("anyone want to join us tonight?", "今晚有人要一起來嗎？"),
    ("good job everyone", "大家辛苦了"),
    ("我馬上回來", "be right back"),
    ("晚安各位", "good night all"),
];
const JOIN: &str = ANSWERS[0].0;
const JOIN_ZH: &str = ANSWERS[0].1;
const GOOD_JOB: &str = ANSWERS[1].0;
const GOOD_JOB_ZH: &str = ANSWERS[1].1;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Answer,
    Fail,
    /// Takes the request and says nothing until the mode changes.
    Hang,
}

struct Shared {
    /// The mode, and every line asked about so far.
    state: Mutex<(Mode, Vec<String>)>,
    changed: Condvar,
}

/// A stand-in for llama-server on a free port.
struct FakeServer {
    port: u16,
    shared: Arc<Shared>,
}

impl FakeServer {
    fn start(mode: Mode) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared { state: Mutex::new((mode, Vec::new())), changed: Condvar::new() });
        let served = shared.clone();
        // Lives until the test process ends.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = served.clone();
                std::thread::spawn(move || serve(stream, &shared));
            }
        });
        FakeServer { port, shared }
    }

    fn set(&self, mode: Mode) {
        self.shared.state.lock().unwrap().0 = mode;
        self.shared.changed.notify_all();
    }

    fn was_asked(&self, line: &str) -> bool {
        self.shared.state.lock().unwrap().1.iter().any(|asked| asked == line)
    }

    /// Points the app at this server.
    fn configure(&self, bench: &Bench) {
        let text = format!("url=http://127.0.0.1:{}\nmodel=fake-model\n", self.port);
        std::fs::write(bench.config.join("chat-engine.txt"), text).unwrap();
    }
}

impl Drop for FakeServer {
    /// Lets go of a request that still hangs, so the app's thread can end.
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.0 = Mode::Fail;
        }
        self.shared.changed.notify_all();
    }
}

fn serve(mut stream: TcpStream, shared: &Shared) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    let mut length = 0;
    if reader.read_line(&mut request).is_err() {
        return;
    }
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let (status, reply) = if request.starts_with("POST /v1/chat/completions ") {
        complete(&body, shared)
    } else {
        ("404 Not Found", "no such page".to_string())
    };
    // The app may have hung up already.
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

fn complete(body: &[u8], shared: &Shared) -> (&'static str, String) {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let line = body["messages"].as_array().and_then(|all| all.last()).and_then(|last| last["content"].as_str());
    let line = line.unwrap_or_default().to_string();
    let mut state = shared.state.lock().unwrap();
    state.1.push(line.clone());
    while state.0 == Mode::Hang {
        state = shared.changed.wait(state).unwrap();
    }
    let answer = ANSWERS.iter().find(|(asked, _)| *asked == line);
    match (state.0, answer) {
        (Mode::Answer, Some((_, answer))) => {
            ("200 OK", json!({"choices": [{"message": {"role": "assistant", "content": answer}}]}).to_string())
        }
        _ => ("500 Internal Server Error", "model crashed".to_string()),
    }
}

fn guild(sec: u32, who: &str, words: &str) -> String {
    at(sec, &format!("{who} tells the guild, '{words}'"))
}

/// Everything written on screen.
fn screen_text(rt: &Rt) -> String {
    let texts: Vec<String> = rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect();
    texts.join(" ")
}

/// Types into the field. The keys arrive as an input method commits them.
fn say(rt: &mut Rt, words: &str) {
    click(rt, "chat-say");
    rt.key(rune::Key::Text(words.into()).into());
    rt.frame(1.0 / 60.0);
}

fn choose_channel(rt: &mut Rt, name: &str) {
    click(rt, "chat-channel-trigger");
    wait_until(rt, "the channel list to open", |rt| shown(rt, "chat-channel-content"));
    let options = keys(rt, "chat-channel-option-");
    let option = options.into_iter().map(|id| format!("chat-channel-option-{id}")).find(|key| text(rt, key).contains(name));
    click(rt, &option.unwrap_or_else(|| panic!("no channel {name}")));
    wait_until(rt, "the channel list to close", |rt| !shown(rt, "chat-channel-content"));
    assert_text(rt, "chat-channel-trigger", name);
}

fn clipboard(clip: &rune::clipboard::MemoryClipboard) -> String {
    clip.text().map(|text| text.to_string()).unwrap_or_default()
}

#[test]
fn without_a_translation_server_there_is_no_chat_fox189_ac1() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &[guild(5, "Mirel", JOIN)]);
    bench.append("Rowan", &fight(10, "a bat", 100));
    let id = mirror.read(1)[0];
    // The fight is after the guild line, so that line has been read too.
    wait_fight(&mut rt, id);
    pass(&mut rt, 3);

    for column in FIGHT_COLUMNS {
        assert!(shown(&rt, &format!("col-{column}")), "col-{column} is there");
        assert!(shown(&rt, &format!("toggle-{column}")), "toggle-{column} is there");
    }
    assert!(!shown(&rt, "col-chat"), "no chat column");
    assert!(!shown(&rt, "toggle-chat"), "no toggle for it");
    assert_eq!(keys(&rt, "chat-"), Vec::<String>::new());
    let screen = screen_text(&rt);
    assert!(!screen.contains("聊天") && !screen.contains(JOIN), "nothing about chat on screen: {screen}");
}

#[test]
fn a_guild_line_shows_its_translation_above_the_original_fox189_ac2() {
    let server = FakeServer::start(Mode::Answer);
    let bench = Bench::new();
    server.configure(&bench);
    let (mut rt, _) = bench.following_rowan(HATE);
    wait_until(&mut rt, "the chat column", |rt| shown(rt, "col-chat"));
    wait_text(&mut rt, "chat-engine", "翻譯就緒");
    assert!(rect(&rt, "col-chat")[0] > rect(&rt, "col-person")[0], "chat is the last column");

    bench.append("Rowan", &[guild(5, "Mirel", JOIN)]);
    wait_text(&mut rt, "chat-row-1-translated", JOIN_ZH);
    assert_text(&rt, "chat-row-1-speaker", "Mirel");
    assert_text(&rt, "chat-row-1-text", JOIN);
    assert_text(&rt, "chat-row-1", "公會");
    assert_text(&rt, "chat-row-1", "10:00");
    let [_, top, _, height] = rect(&rt, "chat-row-1-translated");
    let below = rect(&rt, "chat-row-1-text")[1];
    assert!(height > 0.0 && top + height <= below + 1.0, "translation at {top} + {height}, original at {below}");

    // The next line goes under it.
    bench.append("Rowan", &[at(8, &format!("Odessa tells the group, '{GOOD_JOB}'"))]);
    wait_text(&mut rt, "chat-row-2-translated", GOOD_JOB_ZH);
    assert_text(&rt, "chat-row-2-speaker", "Odessa");
    assert_text(&rt, "chat-row-2", "隊伍");
    assert!(rect(&rt, "chat-row-2")[1] > rect(&rt, "chat-row-1")[1], "newer lines are lower");

    click(&mut rt, "toggle-chat");
    assert!(!shown(&rt, "col-chat"), "its toggle hides it");
}

#[test]
fn retry_translates_the_line_that_failed_fox189_ac3() {
    let server = FakeServer::start(Mode::Fail);
    let bench = Bench::new();
    server.configure(&bench);
    let (mut rt, _) = bench.following_rowan(HATE);
    bench.append("Rowan", &[guild(5, "Mirel", JOIN), guild(6, "Odessa", GOOD_JOB)]);
    for row in 1..=2 {
        wait_text(&mut rt, &format!("chat-row-{row}-retry"), "重試");
        assert!(!shown(&rt, &format!("chat-row-{row}-translated")), "row {row} has no translation");
    }
    assert_text(&rt, "chat-row-1-text", JOIN);

    server.set(Mode::Answer);
    pass(&mut rt, 3);
    assert!(shown(&rt, "chat-row-1-retry"), "it waits for the click");
    click(&mut rt, "chat-row-1-retry");
    wait_text(&mut rt, "chat-row-1-translated", JOIN_ZH);
    assert_text(&rt, "chat-row-1-text", JOIN);
    assert!(!shown(&rt, "chat-row-1-retry"), "nothing left to retry");
    assert!(shown(&rt, "chat-row-2-retry"), "only the clicked line was tried again");
}

#[test]
fn group_line_is_copied_only_by_the_button_fox189_ac4() {
    let server = FakeServer::start(Mode::Answer);
    let bench = Bench::new();
    server.configure(&bench);
    let (mut rt, _) = bench.following_rowan(HATE);
    let clip = rune::clipboard::memory();
    clip.set_text("from before");
    rt.use_clipboard(&clip);

    choose_channel(&mut rt, "隊伍");
    say(&mut rt, "我馬上回來");
    rt.key(rune::Key::Enter.into());
    wait_text(&mut rt, "chat-result", "/g be right back");
    wait_until(&mut rt, "the copy button", |rt| shown(rt, "chat-copy"));
    pass(&mut rt, 3);
    assert_eq!(clipboard(&clip), "from before", "nothing is copied by itself");

    assert_text(&rt, "chat-copy", "複製");
    click(&mut rt, "chat-copy");
    assert_eq!(clipboard(&clip), "/g be right back");
}

#[test]
fn guild_is_the_first_channel_and_the_button_submits_fox189_ac4() {
    let server = FakeServer::start(Mode::Answer);
    let bench = Bench::new();
    server.configure(&bench);
    let (mut rt, _) = bench.following_rowan(HATE);
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);

    wait_text(&mut rt, "chat-channel-trigger", "公會");
    say(&mut rt, "晚安各位");
    click(&mut rt, "chat-send");
    wait_text(&mut rt, "chat-result", "/gu good night all");
    assert_eq!(clipboard(&clip), "");
    click(&mut rt, "chat-copy");
    assert_eq!(clipboard(&clip), "/gu good night all");
}

/// Waits until the three fight columns show what eql-core says about the fight, and returns
/// your DPS, the total damage and your slash damage.
fn wait_columns(rt: &mut Rt, mirror: &Mirror, id: u64) -> [u64; 3] {
    let ui = mirror.ui(&[id], Some("Rowan"));
    let dps = ui.fights.iter().find(|fight| fight.id == id).unwrap().your_dps;
    let detail = ui.detail.unwrap();
    let total = detail.total_damage;
    let slash = detail.person.unwrap().categories.iter().map(|category| category.total).max().unwrap();
    let start = Instant::now();
    loop {
        let numbers = [(format!("fight-{id}"), dps), ("lists-total".into(), total), ("person-skills".into(), slash)];
        if numbers.iter().all(|(key, number)| has_number(&text(rt, key), *number)) {
            return [dps, total, slash];
        }
        assert!(start.elapsed() < Duration::from_secs(4), "the columns should show {numbers:?}: {}", screen_text(rt));
        let frame = Instant::now();
        rt.frame(0.5);
        assert!(frame.elapsed() < Duration::from_secs(1), "a frame took {:?}", frame.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn fights_keep_updating_while_the_server_hangs_fox189_ac5() {
    let server = FakeServer::start(Mode::Hang);
    let bench = Bench::new();
    server.configure(&bench);
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &[guild(5, "Mirel", JOIN)]);
    wait_until(&mut rt, "the server to be asked", |_| server.was_asked(JOIN));
    wait_text(&mut rt, "chat-row-1-text", JOIN);

    bench.append("Rowan", &[at(10, "You slash a bat for 40 points of damage.")]);
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);
    let before = wait_columns(&mut rt, &mirror, id);
    bench.append("Rowan", &[at(12, "You slash a bat for 960 points of damage.")]);
    assert_eq!(mirror.read(1), [id], "fixture: still the same fight");
    let after = wait_columns(&mut rt, &mirror, id);
    for (column, (before, after)) in FIGHT_COLUMNS.iter().zip(before.iter().zip(after)) {
        assert_ne!(*before, after, "the number in {column} changes");
    }

    // And a new fight takes over all three.
    bench.append("Rowan", &[at(20, "You say, 'next'.")]);
    bench.append("Rowan", &fight(30, "a rat", 3000));
    let newest = mirror.read(2)[1];
    wait_fight(&mut rt, newest);
    wait_columns(&mut rt, &mirror, newest);
    assert_text(&rt, "lists-title", "a rat");
    assert!(!shown(&rt, "chat-row-1-translated"), "the server has still not answered");

    server.set(Mode::Answer);
    wait_text(&mut rt, "chat-row-1-translated", JOIN_ZH);
}
