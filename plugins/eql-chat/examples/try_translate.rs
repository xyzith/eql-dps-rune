//! Runs chat lines through the real plugin against a local server, to judge a model or a prompt.
//! `cargo run -p eql-chat --example try_translate -- [http://127.0.0.1:8765]`
//! Lines are read from stdin as `[header] message` log lines; without stdin a built-in sample is used.
use std::io::{IsTerminal, Read};
use std::time::Instant;

use eql_chat::chat::Chat;
use eql_chat::engine::{Config, Local};
use eql_chat::parse::Channel;
use eql_chat::translate::translate;
use eql_log::hub::LogPlugin;

const SAMPLE: &str = "\
[Mon Oct 26 20:00:01 2026] Mirel tells the guild, 'anyone up for PoH? we're at the zone in'
[Mon Oct 26 20:00:05 2026] Odessa tells the guild, 'omw, need 5 min'
[Mon Oct 26 20:00:09 2026] Mirel tells the guild, 'names up in the back, PH was just killed'
[Mon Oct 26 20:01:00 2026] Odessa tells the group, 'inc 2 from the left, mez the caster'
[Mon Oct 26 20:01:04 2026] Rowan tells the group, 'OOM, medding'
[Mon Oct 26 20:01:10 2026] Odessa tells the group, 'brb getting water'
[Mon Oct 26 20:02:00 2026] Rowan tells the group, 'ty for the rez'
[Mon Oct 26 20:02:30 2026] Grumble tells the guild, 'LFG 65 cleric, can CH, PST'
";

fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| "http://127.0.0.1:8765".into());
    let engine = Local::new(Config::Remote { url, model: String::new() });
    let mut input = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    let text = if input.trim().is_empty() { SAMPLE.to_string() } else { input };
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut chat = Chat::new();
    chat.lines(&lines);
    chat.compose(Channel::Group, "我沒魔了，等我一下");
    while let Some(job) = chat.next_job() {
        let started = Instant::now();
        let result = translate(&engine, &job.text, job.direction, &job.context);
        let secs = started.elapsed().as_secs_f32();
        match &result {
            Ok(out) => println!("{secs:4.1}s  {}  =>  {out}", job.text),
            Err(err) => println!("{secs:4.1}s  {}  !!  {err}", job.text),
        }
        chat.finish(&job, result);
    }
}
