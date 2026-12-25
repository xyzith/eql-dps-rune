//! Shared by the fox188_*.rs files: a temp config and log folder, and a headless app to drive.
#![allow(dead_code)]

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use eql_core::meter::Meter;
use eql_core::snapshot::UiSnap;

pub type Rt = rune::Runtime<eql_dps::State>;

pub const HATE: &str = "The Plane of Hate";
pub const FEAR: &str = "The Plane of Fear";
/// Real time a wait may take before it fails.
const PATIENCE: Duration = Duration::from_secs(4);

/// The window `Bench::open` makes, in logical points.
pub const WINDOW: (f32, f32) = (1320.0, 864.0);

/// One log line, `sec` seconds after 10:00.
pub fn at(sec: u32, text: &str) -> String {
    format!("[Sat Dec 19 10:{:02}:{:02} 2026] {text}", sec / 60, sec % 60)
}

pub fn enter(sec: u32, zone: &str) -> String {
    at(sec, &format!("You have entered {zone}."))
}

/// A closed fight: `you` damage over 5 seconds, then a line 5 quiet seconds later that ends it.
/// Takes 10 seconds, so start the next one at least 11 later.
pub fn fight(sec: u32, mob: &str, you: u32) -> Vec<String> {
    vec![
        at(sec, &format!("You slash {mob} for {} points of damage.", you / 4)),
        at(sec + 4, &format!("You slash {mob} for {} points of damage.", you - you / 4)),
        at(sec + 4, &format!("You have slain {mob}!")),
        at(sec + 10, "You say, 'next'."),
    ]
}

/// Temp folders for one test, removed when it ends.
pub struct Bench {
    root: PathBuf,
    pub config: PathBuf,
    pub logs: PathBuf,
}

impl Bench {
    pub fn new() -> Bench {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("eql-dps-fox188-{}-{nanos}-{n}", std::process::id()));
        let bench = Bench { config: root.join("config"), logs: root.join("Logs"), root };
        fs::create_dir_all(&bench.config).unwrap();
        fs::create_dir_all(&bench.logs).unwrap();
        bench
    }

    /// A folder with no log in it.
    pub fn empty_dir(&self) -> PathBuf {
        let dir = self.root.join("empty");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn log(&self, character: &str) -> PathBuf {
        self.logs.join(format!("eqlog_{character}_freeport.txt"))
    }

    pub fn append<S: AsRef<str>>(&self, character: &str, lines: &[S]) {
        let mut file = OpenOptions::new().create(true).append(true).open(self.log(character)).unwrap();
        let text: String = lines.iter().map(|line| format!("{}\r\n", line.as_ref())).collect();
        file.write_all(text.as_bytes()).unwrap();
    }

    /// Moves the log's write time by `secs` from now.
    pub fn written(&self, character: &str, secs: i64) {
        let now = SystemTime::now();
        let shift = Duration::from_secs(secs.unsigned_abs());
        let when = if secs < 0 { now - shift } else { now + shift };
        File::options().append(true).open(self.log(character)).unwrap().set_modified(when).unwrap();
    }

    /// What an earlier run left behind: the log it was following.
    pub fn remember(&self, character: &str) {
        fs::write(self.config.join("log-path.txt"), self.log(character).to_str().unwrap()).unwrap();
    }

    pub fn setting(&self, file: &str) -> String {
        fs::read_to_string(self.config.join(file)).unwrap_or_default().trim().to_string()
    }

    pub fn open(&self) -> Rt {
        self.open_with(&self.logs)
    }

    pub fn open_with(&self, log_dir: &Path) -> Rt {
        let options = eql_dps::Options { config_dir: self.config.clone(), log_dir: log_dir.to_path_buf() };
        let mut rt = eql_dps::app_with(options).headless_runtime(WINDOW, rune::Env::default());
        rt.frame(0.0);
        rt
    }

    /// Rowan's log, standing in `zone`, open in the app and in a `Meter` that should agree with it.
    pub fn following_rowan(&self, zone: &str) -> (Rt, Mirror) {
        self.append("Rowan", &[enter(0, zone)]);
        self.remember("Rowan");
        let mirror = Mirror::new(&self.log("Rowan"));
        let mut rt = self.open();
        wait_text(&mut rt, "status-path", "eqlog_Rowan_freeport.txt");
        (rt, mirror)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// eql-core reading the same log from the same moment as the app: the numbers to expect.
pub struct Mirror {
    meter: Meter,
    now_ms: u64,
}

impl Mirror {
    pub fn new(log: &Path) -> Mirror {
        let mut meter = Meter::empty();
        meter.open_path(log.to_path_buf()).unwrap();
        Mirror { meter, now_ms: 0 }
    }

    /// Reads what was appended and returns the fight ids, oldest first.
    pub fn read(&mut self, expected_fights: usize) -> Vec<u64> {
        for _ in 0..3 {
            self.now_ms += 1000;
            self.meter.poll(self.now_ms);
        }
        let mut ids: Vec<u64> = self.ui(&[], None).fights.iter().map(|fight| fight.id).collect();
        ids.sort_unstable();
        assert_eq!(ids.len(), expected_fights, "fixture: eql-core should see this many fights");
        ids
    }

    pub fn ui(&self, ids: &[u64], person: Option<&str>) -> UiSnap {
        self.meter.ui(ids, person)
    }
}

/// Steps the app until `cond` holds. The log is read on another thread, so this also waits a little.
pub fn wait_until(rt: &mut Rt, what: &str, mut cond: impl FnMut(&Rt) -> bool) {
    let start = Instant::now();
    loop {
        if cond(rt) {
            return;
        }
        assert!(start.elapsed() < PATIENCE, "timed out waiting for {what}; on screen: {}", screen(rt));
        rt.frame(0.5);
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn wait_text(rt: &mut Rt, key: &str, want: &str) {
    wait_until(rt, &format!("{key} to show {want:?}"), |rt| text(rt, key).contains(want));
}

pub fn wait_fight(rt: &mut Rt, id: u64) {
    wait_until(rt, &format!("the row of fight {id}"), |rt| shown(rt, &format!("fight-{id}")));
}

/// Lets `secs` virtual seconds pass, one update each.
pub fn pass(rt: &mut Rt, secs: u32) {
    for _ in 0..secs {
        rt.frame(1.0);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn screen(rt: &Rt) -> String {
    let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    texts.join(" | ")
}

pub fn shown(rt: &Rt, key: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

/// Keys on screen that start with `prefix`, without it, sorted.
pub fn keys(rt: &Rt, prefix: &str) -> Vec<String> {
    let mut found: Vec<String> = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key.as_deref()?.strip_prefix(prefix).map(str::to_string))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Ids of the fights listed, oldest first.
pub fn listed_fights(rt: &Rt) -> Vec<u64> {
    let mut ids: Vec<u64> = keys(rt, "fight-").iter().filter_map(|id| id.parse().ok()).collect();
    ids.sort_unstable();
    ids
}

/// Everything on screen inside the element, itself included.
pub fn inside(rt: &Rt, key: &str) -> Vec<rune::ElementInfo> {
    let all = rt.elements();
    let under = |mut i: usize| loop {
        if all[i].exiting {
            return false;
        }
        if all[i].key.as_deref() == Some(key) {
            return true;
        }
        match all[i].parent {
            Some(parent) => i = parent,
            None => return false,
        }
    };
    (0..all.len()).filter(|&i| under(i)).map(|i| all[i].clone()).collect()
}

/// Everything written inside the element, joined with spaces. Empty when it is not on screen.
pub fn text(rt: &Rt, key: &str) -> String {
    let texts: Vec<String> = inside(rt, key).into_iter().filter_map(|e| e.text).collect();
    texts.join(" ")
}

/// Whether the text has this number on its own: 12 is not in "120" or "1:12".
pub fn has_number(text: &str, number: u64) -> bool {
    let number = number.to_string();
    text.replace(',', "")
        .split(|c: char| !c.is_ascii_digit() && c != ':' && c != '.')
        .any(|part| part.trim_matches(['.', ':']) == number)
}

pub fn assert_number(rt: &Rt, key: &str, number: u64) {
    let text = text(rt, key);
    assert!(has_number(&text, number), "{key} should show {number}, it shows {text:?}");
}

pub fn assert_text(rt: &Rt, key: &str, want: &str) {
    let text = text(rt, key);
    assert!(text.contains(want), "{key} should show {want:?}, it shows {text:?}");
}

/// `h:mm:ss`
pub fn clock(secs: u64) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

pub fn selected(rt: &Rt, key: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key) && e.item_selected)
        || a11y(rt, key).is_some_and(|node| has_state(&node, "selected"))
}

pub fn selected_fights(rt: &Rt) -> Vec<u64> {
    listed_fights(rt).into_iter().filter(|id| selected(rt, &format!("fight-{id}"))).collect()
}

/// `[x, y, w, h]`
pub fn rect(rt: &Rt, key: &str) -> [f32; 4] {
    let found = rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key));
    found.unwrap_or_else(|| panic!("{key} is not on screen; on screen: {}", screen(rt))).rect
}

pub fn a11y(rt: &Rt, key: &str) -> Option<rune::rune_json::Value> {
    find_node(&rt.accessibility_json(), &|node| node.get("key").and_then(|k| k.as_str()) == Some(key))
}

pub fn has_state(node: &rune::rune_json::Value, state: &str) -> bool {
    let states = node.get("states").and_then(|s| s.as_array()).unwrap_or_default();
    states.iter().any(|s| s.as_str() == Some(state))
}

pub fn find_node(
    node: &rune::rune_json::Value,
    want: &dyn Fn(&rune::rune_json::Value) -> bool,
) -> Option<rune::rune_json::Value> {
    if want(node) {
        return Some(node.clone());
    }
    let children = node.get("children").and_then(|c| c.as_array()).unwrap_or_default();
    children.iter().find_map(|child| find_node(child, want))
}

pub fn click(rt: &mut Rt, key: &str) {
    wait_until(rt, &format!("{key} to click"), |rt| shown(rt, key));
    rt.click(key);
    apart(rt);
}

/// Clicks with Ctrl or Shift held.
pub fn click_with(rt: &mut Rt, key: &str, mods: rune::Mods) {
    wait_until(rt, &format!("{key} to click"), |rt| shown(rt, key));
    rt.settle_all();
    rt.frame(0.0);
    let [x, y, w, h] = rect(rt, key);
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.physical_input(rune::PhysicalInput::Modifiers(mods));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.physical_input(rune::PhysicalInput::Modifiers(rune::Mods::NONE));
    apart(rt);
}

pub fn ctrl() -> rune::Mods {
    // Off macOS a real Ctrl press sets `cmd` too.
    rune::Mods { ctrl: true, cmd: true, ..Default::default() }
}

pub fn shift() -> rune::Mods {
    rune::Mods { shift: true, ..Default::default() }
}

/// Long enough that the next click is not a double click, and animations land.
pub fn apart(rt: &mut Rt) {
    for _ in 0..4 {
        rt.frame(0.2);
    }
    rt.settle_all();
    rt.frame(0.0);
}

/// A line of the damage table: a name, then DPS, share, hits, average and total.
pub type DamageLine = (String, [u64; 5]);

pub struct DrawnLine {
    pub line: DamageLine,
    /// Where the name is.
    pub name_at: [f32; 4],
}

/// The lines of the damage table as drawn, top to bottom. A line ends in five numbers; an arrow
/// next to the name is left out of it.
pub fn damage_table(rt: &Rt) -> Vec<DrawnLine> {
    let mut cells: Vec<([f32; 4], String)> = inside(rt, "person-skills")
        .into_iter()
        .filter(|e| e.visible[2] > 0.0 && e.visible[3] > 0.0)
        .filter_map(|e| Some((e.rect, e.text?.trim().to_string())))
        .collect();
    let middle = |rect: [f32; 4]| rect[1] + rect[3] / 2.0;
    cells.sort_by(|a, b| middle(a.0).total_cmp(&middle(b.0)));
    let mut lines: Vec<Vec<([f32; 4], String)>> = Vec::new();
    for cell in cells {
        match lines.last_mut() {
            Some(line) if middle(cell.0) - middle(line[0].0) < 5.0 => line.push(cell),
            _ => lines.push(vec![cell]),
        }
    }
    lines
        .into_iter()
        .filter_map(|mut line| {
            line.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
            let numbers = line.split_off(line.len().checked_sub(5)?);
            let numbers: Vec<u64> =
                numbers.iter().filter_map(|(_, text)| text.trim_end_matches('%').parse().ok()).collect();
            line.retain(|(_, text)| text.contains(char::is_alphanumeric));
            let name_at = line.first()?.0;
            let words: Vec<&str> =
                line.iter().map(|(_, text)| text.trim_matches(|c: char| !c.is_alphanumeric())).collect();
            Some(DrawnLine { line: (words.join(" "), numbers.try_into().ok()?), name_at })
        })
        .collect()
}

pub fn damage_lines(rt: &Rt) -> Vec<DamageLine> {
    damage_table(rt).into_iter().map(|drawn| drawn.line).collect()
}

/// Clicks a category of the damage table where its name is.
#[track_caller]
pub fn click_category(rt: &mut Rt, name: &str) {
    let found = damage_table(rt).into_iter().find(|drawn| drawn.line.0 == name);
    let [x, y, w, h] = found.unwrap_or_else(|| panic!("no {name} line in {:?}", damage_lines(rt))).name_at;
    let (x, y) = (x + (w / 2.0).min(8.0), y + h / 2.0);
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    apart(rt);
}
