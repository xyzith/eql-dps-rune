//! What the window shows and what the user can do to it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eql_chat::parse::Channel;
use eql_core::logs::character_from_path;
use eql_core::meter::Meter;
use eql_core::snapshot::{FightItem, UiSnap, ZoneStat};
use rune::{FileDialogOptions, FileDialogResult, Mods, TextEdit, Tx, Waker, WindowHandle};
use rune_kit::{DrawerState, SelectState};

use crate::chat::ChatPane;
use crate::columns::Col;
use crate::picks::{Click, Picks};
use crate::reader::{Logs, Reader};
use crate::settings::{Look, Settings, ZOOM_MAX, ZOOM_MIN};
use crate::tray::ClickThrough;

/// Seconds between two updates.
const UPDATE_EVERY: f64 = 1.0;
/// Seconds without a hit after which an open fight stops being marked as going on.
const LIVE_FOR: f64 = 4.0;
/// Seconds a refused file is mentioned in the status bar.
const REFUSED_FOR: f64 = 8.0;
/// The dropdown's id for following whichever log is written.
pub const AUTO: &str = "auto";

/// Always-on-top, and the window it applies to once there is one.
#[derive(Clone)]
pub struct OnTop(Arc<Mutex<Pin>>);

struct Pin {
    on: bool,
    window: Option<WindowHandle>,
}

impl OnTop {
    pub fn new(on: bool) -> Self {
        Self(Arc::new(Mutex::new(Pin { on, window: None })))
    }

    fn pin(&self) -> MutexGuard<'_, Pin> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_on(&self) -> bool {
        self.pin().on
    }

    /// Runs for each window made, which may be after the user changed the setting.
    pub fn attach(&self, window: &WindowHandle) {
        let mut pin = self.pin();
        window.set_always_on_top(pin.on);
        pin.window = Some(window.clone());
    }

    fn set(&self, on: bool) {
        let mut pin = self.pin();
        pin.on = on;
        if let Some(window) = &pin.window {
            window.set_always_on_top(on);
        }
    }
}

/// The sections of the person column. Each folds on its own.
#[derive(Clone, Copy)]
pub enum Section {
    Damage,
    Heals,
    Taken,
}

pub struct State {
    settings: Settings,
    reader: Reader,
    pub look: Look,
    pub on_top: OnTop,
    pub click_through: ClickThrough,
    /// Whether a log past 50 MB is emptied. Off by default.
    pub clear_log: bool,
    pub snap: UiSnap,
    pub logs: Logs,
    pub picks: Picks,
    pub drawer: DrawerState,
    pub log_select: SelectState,
    /// `None` when there is no translation server to use: no column, no chat parsing.
    pub chat: Option<ChatPane>,
    pub channel_select: SelectState,
    /// What is being typed for the game's chat.
    pub say: TextEdit,
    folded: [bool; 3],
    /// When the user last chose a file that is not a character log.
    refused_at: Option<f64>,
    /// The window's clock in seconds.
    clock: f64,
    next_update: f64,
    /// `Reader::done` as of the last refresh.
    seen: u64,
    /// The meter was busy, or has news, since the last refresh.
    stale: bool,
    /// Open fights: the log time of their last hit, and the window's clock when that was first seen.
    hits: HashMap<u64, (u64, f64)>,
    /// `(log_now, zone_at)` and the window's clock when that was first seen.
    zone_seen: ((u64, u64), f64),
}

impl State {
    pub fn new(settings: Settings, log_dir: PathBuf, on_top: OnTop, click_through: ClickThrough) -> Self {
        let chat = ChatPane::start(&settings);
        Self {
            reader: Reader::start(settings.clone(), log_dir, chat.as_ref().map(ChatPane::log)),
            look: settings.look(chat.is_some()),
            clear_log: settings.clear_log(),
            settings,
            on_top,
            click_through,
            snap: Meter::empty().ui(&[], None),
            logs: Logs { files: Vec::new(), auto: true },
            picks: Picks::default(),
            drawer: DrawerState::new(),
            log_select: SelectState::default(),
            chat,
            channel_select: SelectState::default(),
            say: TextEdit::default(),
            folded: [false; 3],
            refused_at: None,
            clock: 0.0,
            next_update: 0.0,
            seen: 0,
            stale: true,
            hits: HashMap::new(),
            zone_seen: ((0, 0), 0.0),
        }
    }

    pub fn setup(&mut self, waker: Waker) {
        if let Some(chat) = &self.chat {
            chat.set_waker(waker.clone());
        }
        self.reader.set_waker(waker);
    }

    /// The window closed. Not called when Windows only asks to shut down: that can still be refused.
    pub fn stop(&mut self) {
        if let Some(chat) = &self.chat {
            chat.stop();
        }
    }

    /// Runs at the start of every frame. Asks for new lines once per second and shows what came in.
    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        self.clock = clock;
        let mut changed = false;
        if clock >= self.next_update {
            self.next_update = clock + UPDATE_EVERY;
            self.reader.tick(self.now_ms());
            // The clocks on screen move even when the log does not.
            changed = true;
        }
        tx.wake_at(self.next_update);
        let done = self.reader.done();
        if done != self.seen {
            self.seen = done;
            self.stale = true;
            if let Some(chat) = &mut self.chat {
                chat.mark_stale();
            }
        }
        if self.stale {
            changed |= self.refresh();
        }
        if let Some(chat) = &mut self.chat {
            changed |= chat.refresh();
        }
        changed
    }

    /// Whether the first look at the log is on screen.
    pub fn has_read(&self) -> bool {
        self.seen > 0 && !self.stale
    }

    fn now_ms(&self) -> u64 {
        (self.clock * 1000.0) as u64
    }

    /// Takes the numbers for the current picks. While the reader is busy the old ones stay, and the
    /// frame after it finishes tries again.
    fn refresh(&mut self) -> bool {
        let Some(meter) = self.reader.try_meter() else {
            self.stale = true;
            return false;
        };
        let mut snap = meter.ui(&self.picks.ids, self.picks.person.as_deref());
        let moved = snap.log_path != self.snap.log_path;
        if moved {
            self.picks.reset();
        }
        if self.picks.follow_newest(&snap) || moved {
            snap = meter.ui(&self.picks.ids, self.picks.person.as_deref());
        }
        // Fights from before a change of character: show who you were then.
        if self.picks.person.as_ref() == Some(&snap.character) {
            if let Some(name) = other_you(&snap) {
                self.picks.person = Some(name);
                snap = meter.ui(&self.picks.ids, self.picks.person.as_deref());
            }
        }
        drop(meter);
        self.stale = false;
        self.logs = self.reader.logs();
        self.note_times(&snap);
        self.snap = snap;
        true
    }

    fn note_times(&mut self, snap: &UiSnap) {
        let clock = self.clock;
        self.hits.retain(|id, _| snap.fights.iter().any(|fight| fight.open && fight.id == *id));
        for fight in snap.fights.iter().filter(|fight| fight.open) {
            let hit = self.hits.entry(fight.id).or_insert((fight.combat_at, clock));
            if hit.0 != fight.combat_at {
                *hit = (fight.combat_at, clock);
            }
        }
        let zone = (snap.log_now, snap.zone_at);
        if self.zone_seen.0 != zone {
            self.zone_seen = (zone, clock);
        }
    }

    /// Whether someone hit something in this fight just now. The log closes a fight later than that.
    pub fn is_live(&self, fight: &FightItem) -> bool {
        fight.open && self.hits.get(&fight.id).is_some_and(|(_, seen)| self.clock - seen < LIVE_FOR)
    }

    /// Seconds since the log's last line, as far as this window knows.
    fn since_last_line(&self) -> u64 {
        (self.clock - self.zone_seen.1).max(0.0) as u64
    }

    /// Time in the current zone. `None` before a zone line was read.
    pub fn zone_time(&self) -> Option<u64> {
        let snap = &self.snap;
        (!snap.zone.is_empty() && snap.zone_at != 0)
            .then(|| snap.log_now.saturating_sub(snap.zone_at) + self.since_last_line())
    }

    pub fn stay(&self, zone: &ZoneStat) -> u64 {
        let here = zone.name == self.snap.zone && self.snap.zone_at != 0;
        zone.stay + if here { self.since_last_line() } else { 0 }
    }

    pub fn shown_zone(&self) -> &str {
        self.picks.shown_zone(&self.snap)
    }

    /// Fights of the shown zone, in core's order.
    pub fn listed_fights(&self) -> impl Iterator<Item = &FightItem> {
        self.snap.fights.iter().filter(|fight| fight.zone == self.shown_zone())
    }

    pub fn click_fight(&mut self, id: u64, mods: Mods) {
        let click = match mods {
            Mods { shift: true, .. } => Click::Range,
            Mods { ctrl: true, .. } | Mods { cmd: true, .. } => Click::Toggle,
            _ => Click::Only,
        };
        let listed: Vec<u64> = self.listed_fights().map(|fight| fight.id).collect();
        self.picks.click_fight(id, click, &listed, &self.snap.character);
        self.refresh();
    }

    pub fn click_person(&mut self, name: &str) {
        self.picks.person = Some(name.to_string());
        self.refresh();
    }

    pub fn click_zone(&mut self, name: &str) {
        self.picks.pick_zone(name, &self.snap.zone);
    }

    /// The dropdown's id for the log being followed.
    pub fn log_choice(&self) -> String {
        if self.logs.auto {
            AUTO.to_string()
        } else {
            file_name(&self.snap.log_path).to_string()
        }
    }

    pub fn choose_log(&mut self, id: &str) {
        if id == AUTO {
            self.picks.reset();
            self.reader.auto(self.now_ms());
        } else if let Some(file) = self.logs.files.iter().find(|file| file_name(&file.path.to_string_lossy()) == id) {
            self.pin_log(file.path.clone());
        } else if file_name(&self.snap.log_path) == id {
            self.pin_log(PathBuf::from(&self.snap.log_path));
        }
    }

    fn pin_log(&mut self, path: PathBuf) {
        self.refused_at = None;
        self.picks.reset();
        self.reader.pin(path, self.now_ms());
    }

    pub fn ask_for_log(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions::new().filter("log", &["txt"]);
        tx.open_file(options, |state: &mut State, answer: FileDialogResult, _: &mut Tx| {
            if let Ok(Some(path)) = answer {
                state.choose_file(path);
            }
        });
    }

    /// Takes only the game's own logs: the reader empties a log that grew too big, so any other text
    /// file must never get there.
    fn choose_file(&mut self, path: PathBuf) {
        if character_from_path(&path).is_some() {
            self.pin_log(path);
        } else {
            self.refused_at = Some(self.clock);
        }
    }

    pub fn status(&self) -> &str {
        match self.refused_at {
            Some(at) if self.clock - at < REFUSED_FOR => "不是角色 log，檔名要像 eqlog_角色_伺服器.txt",
            _ => &self.snap.status,
        }
    }

    pub fn retry_line(&mut self, id: u64) {
        if let Some(chat) = &mut self.chat {
            chat.retry(id);
        }
    }

    pub fn choose_channel(&mut self, channel: Channel) {
        if let Some(chat) = &mut self.chat {
            chat.channel = channel;
        }
    }

    /// Asks for the English of what was typed.
    pub fn send_say(&mut self) {
        let words = self.say.text.trim();
        if words.is_empty() {
            return;
        }
        if let Some(chat) = &mut self.chat {
            chat.compose(words);
            self.say.clear();
        }
    }

    /// The only place that writes to the clipboard.
    pub fn copy_english(&mut self, tx: &mut Tx) {
        let Some(line) = self.chat.as_ref().and_then(ChatPane::paste) else { return };
        tx.copy_then(line, |state: &mut State, result, _: &mut Tx| {
            if let Some(chat) = &mut state.chat {
                chat.copied = Some(result.is_ok());
            }
        });
    }

    pub fn toggle_column(&mut self, col: Col) {
        self.look.columns.toggle(col);
        self.save_look();
    }

    pub fn restore_columns(&mut self) {
        self.look.columns.restore_weights();
        self.save_look();
    }

    pub fn set_opacity(&mut self, percent: f32) {
        self.look.opacity = percent.round() as u8;
    }

    pub fn set_zoom(&mut self, percent: u8) {
        self.look.zoom = percent.clamp(ZOOM_MIN, ZOOM_MAX);
        self.save_look();
    }

    pub fn save_look(&self) {
        self.settings.save_look(&self.look);
    }

    pub fn toggle_on_top(&mut self) {
        let on = !self.on_top.is_on();
        self.on_top.set(on);
        self.settings.save_on_top(on);
    }

    pub fn toggle_clear_log(&mut self) {
        self.clear_log = !self.clear_log;
        self.settings.save_clear_log(self.clear_log);
        self.reader.clear_log(self.clear_log, self.now_ms());
    }

    /// Closes what lies over the columns too: no click could close it once they pass through.
    pub fn toggle_click_through(&mut self) {
        self.click_through.toggle();
        if self.click_through.is_on() {
            self.log_select = SelectState::default();
            self.channel_select = SelectState::default();
            if self.drawer.is_open() {
                let _ = self.drawer.toggle();
            }
        }
    }

    pub fn is_folded(&self, section: Section) -> bool {
        self.folded[section as usize]
    }

    pub fn fold(&mut self, section: Section) {
        self.folded[section as usize] ^= true;
    }

    /// `category` is `近戰` for a person's own, `寵物 近戰` for that of every pet.
    pub fn is_category_open(&self, category: &str) -> bool {
        self.look.open_categories.contains(category)
    }

    /// For every person and fight, and kept for the next start.
    pub fn toggle_category(&mut self, category: &str) {
        if !self.look.open_categories.remove(category) {
            self.look.open_categories.insert(category.to_string());
        }
        self.save_look();
    }
}

/// Who you were in the picked fights, when that is not the character of the current log.
fn other_you(snap: &UiSnap) -> Option<String> {
    let detail = snap.detail.as_ref()?;
    let damage = detail.damage_rows.iter().map(|row| (&row.name, row.is_you));
    let heals = detail.heal_rows.iter().map(|row| (&row.name, row.is_you));
    let taken = detail.taken_rows.iter().map(|row| (&row.name, row.is_you));
    let mut yours = damage.chain(heals).chain(taken).filter(|(_, is_you)| *is_you).map(|(name, _)| name);
    let first = yours.next()?;
    let current = &snap.character;
    (first != current && !yours.any(|name| name == current)).then(|| first.clone())
}

/// The last part of a path. Also splits at `\`, which `Path` does not do on Linux.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_character_logs_are_taken_from_the_dialog() {
        let mut state = State::new(Settings::new(PathBuf::new()), PathBuf::new(), OnTop::new(true), ClickThrough::default());
        state.choose_file(PathBuf::from("/tmp/notes.txt"));
        assert!(state.status().starts_with("不是角色 log"));
        state.clock += REFUSED_FOR;
        assert_eq!(state.status(), "找不到 log");
        state.choose_file(PathBuf::from("/tmp/notes.txt"));
        state.choose_file(PathBuf::from("/nowhere/eqlog_Rowan_freeport.txt"));
        assert_eq!(state.status(), "找不到 log");
    }
}
