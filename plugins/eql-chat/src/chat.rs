use std::collections::VecDeque;
use std::path::Path;

use eql_log::hub::LogPlugin;
use eql_log::time::split_header;
use serde::Serialize;

use crate::parse::{parse_chat, Channel};
use crate::translate::{needs_model, Cache, Context, Direction};

/// Rows kept for the window.
pub const KEEP: usize = 200;
/// At most this many chat lines from the startup window come back as history.
pub const HISTORY: usize = 30;
/// History older than this is left out.
pub const HISTORY_SECS: u64 = 15 * 60;
/// Earlier lines on the same channel sent along as context.
pub const CONTEXT_LINES: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Waiting,
    Working,
    Done(String),
    Failed(String),
    /// Your own line, or one that reads the same untranslated.
    Skipped,
}

struct Row {
    id: u64,
    at: u64,
    channel: Channel,
    speaker: String,
    text: String,
    mine: bool,
    history: bool,
    state: State,
}

struct Outgoing {
    seq: u64,
    channel: Channel,
    text: String,
    state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Row(u64),
    Outgoing(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub target: Target,
    pub text: String,
    pub direction: Direction,
    pub context: Context,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatRow {
    pub id: u64,
    /// Unix seconds from the line header.
    pub at: u64,
    pub channel: Channel,
    pub speaker: String,
    pub text: String,
    pub mine: bool,
    pub history: bool,
    /// `waiting`, `working`, `done`, `failed`, `skipped`.
    pub state: &'static str,
    pub translated: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct OutSnap {
    pub seq: u64,
    pub channel: Channel,
    pub text: String,
    pub state: &'static str,
    pub translated: Option<String>,
    /// What to paste into the game: the channel command and the English line.
    pub paste: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ChatSnap {
    pub rows: Vec<ChatRow>,
    pub outgoing: Option<OutSnap>,
    pub engine: String,
    pub waiting: usize,
}

pub struct Chat {
    rows: VecDeque<Row>,
    next_id: u64,
    outgoing: Option<Outgoing>,
    next_seq: u64,
    cache: Cache,
    engine: String,
}

impl Default for Chat {
    fn default() -> Self {
        Self::new()
    }
}

fn state_name(state: &State) -> &'static str {
    match state {
        State::Waiting => "waiting",
        State::Working => "working",
        State::Done(_) => "done",
        State::Failed(_) => "failed",
        State::Skipped => "skipped",
    }
}

fn state_parts(state: &State) -> (Option<String>, Option<String>) {
    match state {
        State::Done(text) => (Some(text.clone()), None),
        State::Failed(err) => (None, Some(err.clone())),
        _ => (None, None),
    }
}

impl Chat {
    pub fn new() -> Self {
        Self {
            rows: VecDeque::new(),
            next_id: 1,
            outgoing: None,
            next_seq: 1,
            cache: Cache::new(500),
            engine: String::new(),
        }
    }

    pub fn set_engine_status(&mut self, status: &str) {
        self.engine = status.to_string();
    }

    fn push(&mut self, line: &str, history: bool) {
        let Some((stamp, message)) = split_header(line) else {
            return;
        };
        let Some(chat) = parse_chat(message) else {
            return;
        };
        let state = if chat.mine || !needs_model(&chat.text, Direction::ToChinese) {
            State::Skipped
        } else if let Some(hit) = self.cache.get(Direction::ToChinese, &chat.text) {
            State::Done(hit.clone())
        } else {
            State::Waiting
        };
        self.rows.push_back(Row {
            id: self.next_id,
            at: stamp.unix(),
            channel: chat.channel,
            speaker: chat.speaker,
            text: chat.text,
            mine: chat.mine,
            history,
            state,
        });
        self.next_id += 1;
        while self.rows.len() > KEEP {
            self.rows.pop_front();
        }
    }

    /// Translate a failed row again.
    pub fn request(&mut self, id: u64) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            if matches!(row.state, State::Failed(_)) {
                row.state = State::Waiting;
            }
        }
    }

    /// Chinese the user typed, to be turned into English for `channel`. Replaces an earlier one.
    pub fn compose(&mut self, channel: Channel, text: &str) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        let text = text.trim().to_string();
        let state = if !needs_model(&text, Direction::ToEnglish) {
            State::Done(text.clone())
        } else if let Some(hit) = self.cache.get(Direction::ToEnglish, &text) {
            State::Done(hit.clone())
        } else {
            State::Waiting
        };
        self.outgoing = Some(Outgoing { seq, channel, text, state });
        seq
    }

    /// Up to `CONTEXT_LINES` rows on `channel` before position `end`, oldest first, as `Name: text`.
    fn recent(&self, channel: Channel, end: usize) -> Vec<String> {
        let mut lines: Vec<String> = self
            .rows
            .iter()
            .take(end)
            .rev()
            .filter(|row| row.channel == channel)
            .take(CONTEXT_LINES)
            .map(|row| format!("{}: {}", row.speaker, row.text))
            .collect();
        lines.reverse();
        lines
    }

    /// The next thing to translate. What you typed goes first; then incoming lines, oldest first.
    pub fn next_job(&mut self) -> Option<Job> {
        if let Some((seq, channel, text)) = self
            .outgoing
            .as_ref()
            .filter(|out| out.state == State::Waiting)
            .map(|out| (out.seq, out.channel, out.text.clone()))
        {
            let recent = self.recent(channel, self.rows.len());
            if let Some(out) = self.outgoing.as_mut() {
                out.state = State::Working;
            }
            let context = Context { channel: channel_key(channel), speaker: "You".into(), recent };
            return Some(Job { target: Target::Outgoing(seq), text, direction: Direction::ToEnglish, context });
        }
        let index = self.rows.iter().position(|row| row.state == State::Waiting)?;
        let recent = self.recent(self.rows[index].channel, index);
        let row = &mut self.rows[index];
        row.state = State::Working;
        let context = Context { channel: channel_key(row.channel), speaker: row.speaker.clone(), recent };
        Some(Job { target: Target::Row(row.id), text: row.text.clone(), direction: Direction::ToChinese, context })
    }

    pub fn finish(&mut self, job: &Job, result: Result<String, String>) {
        if let Ok(text) = &result {
            self.cache.put(job.direction, &job.text, text);
        }
        let state = match result {
            Ok(text) => State::Done(text),
            Err(err) => State::Failed(err),
        };
        match job.target {
            Target::Outgoing(seq) => {
                if let Some(out) = self.outgoing.as_mut().filter(|out| out.seq == seq) {
                    out.state = state;
                }
            }
            Target::Row(id) => {
                // The same text may be waiting on other rows. Fill those from this answer too.
                for row in self.rows.iter_mut() {
                    let same = row.id == id || (row.state == State::Waiting && row.text == job.text);
                    if same && matches!(row.state, State::Working | State::Waiting) {
                        row.state = state.clone();
                    }
                }
            }
        }
    }

    pub fn snapshot(&self) -> ChatSnap {
        let rows = self
            .rows
            .iter()
            .map(|row| {
                let (translated, error) = state_parts(&row.state);
                ChatRow {
                    id: row.id,
                    at: row.at,
                    channel: row.channel,
                    speaker: row.speaker.clone(),
                    text: row.text.clone(),
                    mine: row.mine,
                    history: row.history,
                    state: state_name(&row.state),
                    translated,
                    error,
                }
            })
            .collect();
        let outgoing = self.outgoing.as_ref().map(|out| {
            let (translated, error) = state_parts(&out.state);
            OutSnap {
                seq: out.seq,
                channel: out.channel,
                text: out.text.clone(),
                state: state_name(&out.state),
                paste: translated.as_ref().map(|line| format!("{} {}", out.channel.command(), line)),
                translated,
                error,
            }
        });
        let waiting = self.rows.iter().filter(|row| matches!(row.state, State::Waiting | State::Working)).count();
        ChatSnap { rows, outgoing, engine: self.engine.clone(), waiting }
    }
}

fn channel_key(channel: Channel) -> &'static str {
    match channel {
        Channel::Guild => "guild",
        Channel::Group => "group",
    }
}

impl Chat {
    /// Loads history from the startup window. `file_age_secs` is how long ago the log was last written,
    /// so a line's age is that plus how far it sits before the window's last line. Old lines are left out.
    pub fn open_window(&mut self, window: &[String], file_age_secs: u64) {
        self.rows.clear();
        let Some(last) = window.iter().rev().find_map(|line| split_header(line).map(|(stamp, _)| stamp)) else {
            return;
        };
        let fresh: Vec<&String> = window
            .iter()
            .filter(|line| {
                split_header(line).is_some_and(|(stamp, msg)| {
                    parse_chat(msg).is_some() && last.saturating_secs_after(stamp) + file_age_secs <= HISTORY_SECS
                })
            })
            .collect();
        let start = fresh.len().saturating_sub(HISTORY);
        for line in &fresh[start..] {
            self.push(line, true);
        }
    }
}

fn file_age_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| std::time::SystemTime::now().duration_since(modified).ok())
        .map(|age| age.as_secs())
        .unwrap_or(0)
}

impl LogPlugin for Chat {
    fn open(&mut self, path: &Path, window: &[String]) {
        let age = file_age_secs(path);
        self.open_window(window, age);
    }

    fn lines(&mut self, lines: &[String]) {
        for line in lines {
            self.push(line, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(sec: u8, msg: &str) -> String {
        format!("[Mon Oct 26 00:00:{sec:02} 2026] {msg}")
    }

    fn stamp(min: u8, sec: u8, msg: &str) -> String {
        format!("[Mon Oct 26 00:{min:02}:{sec:02} 2026] {msg}")
    }

    #[test]
    fn history_drops_old_lines_and_is_translated_without_a_click() {
        let mut chat = Chat::new();
        let window = vec![
            stamp(0, 0, "Mirel tells the guild, 'way too old'"),
            stamp(20, 0, "Mirel tells the guild, 'anyone up for PoH'"),
            stamp(25, 0, "Brakka hits a bat for 10 points of damage."),
        ];
        // The last line is at 00:25 and the file was written 2 minutes ago:
        // 00:20 is 7 minutes old and stays, 00:00 is 27 minutes old and goes.
        chat.open_window(&window, 120);
        let snap = chat.snapshot();
        assert_eq!(snap.rows.len(), 1);
        assert_eq!(snap.rows[0].text, "anyone up for PoH");
        assert!(snap.rows[0].history);
        assert_eq!(snap.rows[0].state, "waiting");
        assert_eq!(chat.next_job().unwrap().text, "anyone up for PoH");
        // A log nobody wrote to for an hour brings back nothing.
        chat.open_window(&window, 3600);
        assert!(chat.snapshot().rows.is_empty());
    }

    #[test]
    fn history_keeps_only_the_last_lines() {
        let mut chat = Chat::new();
        let window: Vec<String> = (0..40).map(|i| line(i, &format!("You say to your guild, 'n{i}'"))).collect();
        chat.open_window(&window, 0);
        let snap = chat.snapshot();
        assert_eq!(snap.rows.len(), HISTORY);
        assert_eq!(snap.rows[0].text, "n10");
    }

    #[test]
    fn a_job_carries_the_channel_speaker_and_earlier_lines_of_that_channel() {
        let mut chat = Chat::new();
        chat.lines(&[
            line(1, "Mirel tells the guild, 'one'"),
            line(2, "Odessa tells the group, 'pulling'"),
            line(3, "You say to your guild, 'two'"),
            line(4, "Mirel tells the guild, 'three'"),
            line(5, "Mirel tells the guild, 'four'"),
            line(6, "Rowan tells the guild, 'where is everyone'"),
        ]);
        let jobs: Vec<Job> = std::iter::from_fn(|| chat.next_job()).collect();
        let last = jobs.iter().find(|job| job.text == "where is everyone").unwrap();
        assert_eq!(last.context.channel, "guild");
        assert_eq!(last.context.speaker, "Rowan");
        assert_eq!(last.context.recent, vec!["Mirel: one", "You: two", "Mirel: three", "Mirel: four"]);
        let pull = jobs.iter().find(|job| job.text == "pulling").unwrap();
        assert_eq!(pull.context.channel, "group");
        assert!(pull.context.recent.is_empty());
        chat.compose(Channel::Group, "我好了");
        let out = chat.next_job().unwrap();
        assert_eq!(out.context.recent, vec!["Odessa: pulling"]);
    }

    #[test]
    fn new_lines_queue_oldest_first_and_a_failed_one_can_be_retried() {
        let mut chat = Chat::new();
        chat.lines(&[
            line(50, "Odessa tells the group, 'inc two from the left'"),
            line(51, "You tell your party, 'ok'"),
            line(52, "Mirel tells the guild, 'anyone selling bone chips'"),
        ]);
        let first = chat.next_job().unwrap();
        assert_eq!(first.text, "inc two from the left");
        assert_eq!(first.direction, Direction::ToChinese);
        let second = chat.next_job().unwrap();
        assert_eq!(second.text, "anyone selling bone chips");
        assert!(chat.next_job().is_none());
        chat.finish(&second, Ok("有人賣 bone chips 嗎".into()));
        chat.finish(&first, Err("連不上".into()));
        let snap = chat.snapshot();
        assert_eq!(snap.rows[0].state, "failed");
        assert_eq!(snap.rows[0].error.as_deref(), Some("連不上"));
        assert_eq!(snap.rows[1].state, "skipped");
        assert!(snap.rows[1].mine);
        assert_eq!(snap.rows[2].translated.as_deref(), Some("有人賣 bone chips 嗎"));
        assert_eq!(snap.waiting, 0);
        chat.request(snap.rows[0].id);
        assert_eq!(chat.next_job().unwrap().text, "inc two from the left");
    }

    #[test]
    fn a_repeated_line_comes_from_the_cache() {
        let mut chat = Chat::new();
        chat.lines(&[line(1, "Mirel tells the guild, 'good job all'")]);
        let job = chat.next_job().unwrap();
        chat.lines(&[line(2, "Odessa tells the guild, 'good job all'")]);
        chat.finish(&job, Ok("大家辛苦了".into()));
        assert!(chat.next_job().is_none());
        chat.lines(&[line(3, "Rowan tells the guild, 'good job all'")]);
        assert!(chat.next_job().is_none());
        let snap = chat.snapshot();
        assert!(snap.rows.iter().all(|row| row.translated.as_deref() == Some("大家辛苦了")));
    }

    #[test]
    fn what_you_type_goes_first_and_comes_back_with_the_command() {
        let mut chat = Chat::new();
        chat.lines(&[line(1, "Mirel tells the guild, 'where are you'")]);
        let seq = chat.compose(Channel::Guild, " 我在門口等 ");
        let job = chat.next_job().unwrap();
        assert_eq!(job.target, Target::Outgoing(seq));
        assert_eq!(job.direction, Direction::ToEnglish);
        assert_eq!(job.text, "我在門口等");
        chat.finish(&job, Ok("waiting at the door".into()));
        let out = chat.snapshot().outgoing.unwrap();
        assert_eq!(out.paste.as_deref(), Some("/gu waiting at the door"));
        let newer = chat.compose(Channel::Group, "我在門口等");
        let out = chat.snapshot().outgoing.unwrap();
        assert_eq!((out.seq, out.state), (newer, "done"));
        assert_eq!(out.paste.as_deref(), Some("/g waiting at the door"));
        chat.finish(&job, Ok("stale".into()));
        assert_eq!(chat.snapshot().outgoing.unwrap().translated.as_deref(), Some("waiting at the door"));
    }

    #[test]
    fn keeps_the_last_rows_only() {
        let mut chat = Chat::new();
        let lines: Vec<String> = (0..(KEEP + 5)).map(|i| line((i % 60) as u8, &format!("You say to your guild, 'n{i}'"))).collect();
        chat.lines(&lines);
        let snap = chat.snapshot();
        assert_eq!(snap.rows.len(), KEEP);
        assert_eq!(snap.rows[0].text, "n5");
    }
}
