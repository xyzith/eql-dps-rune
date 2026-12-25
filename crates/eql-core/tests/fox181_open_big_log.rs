// FOX-181: opening a big log (the last 8MB are scanned) is fast, and parsing gives the same results.

use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use eql_core::meter::Meter;
use eql_core::parse::{parse_message, Raw};
use eql_core::tail::SCAN_BYTES;
use eql_core::time::split_header;

/// Just under `SCAN_BYTES`, so the whole 8MB log (zone line included) is the scan window.
const LOG_BYTES: usize = SCAN_BYTES as usize - 16 * 1024;
const CHARACTER: &str = "Rowan";
const ZONE: &str = "The Plane of Hate";
const MOBS: [&str; 5] = ["a gnoll scout", "a decaying skeleton", "an orc pawn", "a fire beetle", "a large rat"];

/// Deterministic numbers for hit amounts.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, lo: u64, hi: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        lo + (self.0 >> 33) % (hi - lo + 1)
    }
}

/// `[Tue Dec 22 10:00:00 2026]` plus `sec` seconds.
fn stamp(sec: u64) -> String {
    const DAYS: [&str; 7] = ["Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "Mon"];
    let total = 10 * 3600 + sec;
    let day = total / 86_400;
    let rest = total % 86_400;
    assert!(22 + day <= 31, "log runs past December");
    format!(
        "[{} Dec {} {:02}:{:02}:{:02} 2026]",
        DAYS[(day % 7) as usize],
        22 + day,
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// One fight's message lines, with their offset in seconds from the fight's start.
fn fight_messages(mob: &str, rng: &mut Lcg) -> Vec<(u64, String)> {
    let mut lines = vec![(0, format!("You slash {mob} for {} points of damage.", rng.next(20, 90)))];
    for s in 1..=10u64 {
        lines.push((s, format!("Brakka slashes {mob} for {} points of damage.", rng.next(30, 120))));
        lines.push((s, format!("{mob} hits YOU for {} points of damage.", rng.next(5, 40))));
        match s % 5 {
            0 => {
                lines.push((s, format!("Odessa hits {mob} for {} points of fire damage by Burst of Flame.", rng.next(100, 400))));
                lines.push((s, format!("You try to slash {mob}, but miss!")));
            }
            1 => {
                lines.push((s, format!("{mob} has taken {} damage from your Snare.", rng.next(5, 25))));
                lines.push((s, format!("Brakka healed You for {} hit points by Light Healing.", rng.next(50, 150))));
            }
            2 => {
                lines.push((s, format!("{mob} has taken {} damage from Snare by Odessa.", rng.next(5, 25))));
                lines.push((s, format!("{mob} tries to hit YOU, but YOU dodge!")));
            }
            3 => {
                lines.push((s, format!("You kick {mob} for {} points of damage.", rng.next(10, 50))));
                let amount = rng.next(10, 40);
                lines.push((s, format!("Odessa healed Brakka over time for {amount} ({}) hit points by Regeneration.", amount + rng.next(0, 20))));
            }
            _ => {
                lines.push((s, format!("{mob} is pierced by YOUR thorns for {} points of non-melee damage.", rng.next(5, 30))));
                lines.push((s, "You say, 'hold aggro'".to_string()));
            }
        }
        lines.push((s, format!("You slash {mob} for {} points of damage.", rng.next(20, 90))));
    }
    lines.push((11, format!("You have slain {mob}!")));
    lines
}

/// A generated log: its text and each fight's full lines (header included).
struct Log {
    text: String,
    fights: Vec<(String, Vec<String>)>,
}

/// Group and zone lines, then fights 40 s apart (a say between them closes each), until `bytes` long.
fn build_log(bytes: usize) -> Log {
    let mut rng = Lcg(181);
    let mut text = String::with_capacity(bytes + 4096);
    let push = |text: &mut String, line: &str| {
        text.push_str(line);
        text.push('\n');
    };
    push(&mut text, &format!("{} You have entered {ZONE}.", stamp(0)));
    push(&mut text, &format!("{} Brakka has joined the group.", stamp(1)));
    push(&mut text, &format!("{} Odessa has joined the group.", stamp(1)));
    let mut fights = Vec::new();
    let mut start = 10u64;
    while text.len() < bytes {
        let mob = MOBS[fights.len() % MOBS.len()];
        let mut lines = Vec::new();
        for (offset, msg) in fight_messages(mob, &mut rng) {
            let line = format!("{} {msg}", stamp(start + offset));
            push(&mut text, &line);
            lines.push(line);
        }
        push(&mut text, &format!("{} Brakka says, 'next one'", stamp(start + 25)));
        fights.push((mob.to_string(), lines));
        start += 40;
    }
    Log { text, fights }
}

fn temp_log(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fox181-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("eqlog_{CHARACTER}_freeport.txt"));
    (dir, path)
}

fn write_all(path: &Path, text: &str, append: bool) {
    let file = std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(path).unwrap();
    let mut out = BufWriter::new(file);
    out.write_all(text.as_bytes()).unwrap();
    out.flush().unwrap();
}

/// Runs `work` in a thread and fails the test if it is not done within `limit`.
fn within<T: Send + 'static>(limit: Duration, what: &str, work: impl FnOnce() -> T + Send + 'static) -> (T, Duration) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let started = Instant::now();
        let out = work();
        let _ = tx.send((out, started.elapsed()));
    });
    match rx.recv_timeout(limit) {
        Ok(done) => done,
        Err(_) => panic!("{what} took longer than {}s", limit.as_secs()),
    }
}

#[test]
fn opens_8mb_log_within_15s_fox181_ac1() {
    let (dir, path) = temp_log("ac1");
    let log = build_log(LOG_BYTES);
    assert!(log.text.len() as u64 <= SCAN_BYTES && log.text.len() > 8_000_000);
    write_all(&path, &log.text, false);

    let open = path.clone();
    let (zone, took) = within(Duration::from_secs(15), "open+poll", move || {
        let mut meter = Meter::empty();
        meter.open_path(open).unwrap();
        meter.poll(1000);
        meter.ui(&[], None).zone
    });
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("fox181 ac1: open+poll of {} bytes took {took:?}", log.text.len());
    assert_eq!(zone, ZONE, "the scan of the window still finds the zone");
}

/// Per fight: (damage per name, heals per healer, damage the mob took), from `parse_message` line by line.
type Totals = (BTreeMap<String, u64>, BTreeMap<String, u64>, u64);

fn expected(fight: &[String]) -> Totals {
    let you = |name: &str| if name.eq_ignore_ascii_case("you") { CHARACTER.to_string() } else { name.to_string() };
    let (mut damage, mut heals, mut taken) = (BTreeMap::new(), BTreeMap::new(), 0);
    for line in fight {
        let (_, msg) = split_header(line).expect("generated header parses");
        match parse_message(msg) {
            Some(Raw::Damage { attacker, target, amount, .. }) if !target.eq_ignore_ascii_case("you") => {
                *damage.entry(you(&attacker)).or_insert(0) += amount;
                taken += amount;
            }
            Some(Raw::Heal { healer, amount, .. }) => *heals.entry(you(&healer)).or_insert(0) += amount,
            _ => {}
        }
    }
    (damage, heals, taken)
}

#[test]
fn fights_damage_and_heals_match_parse_message_fox181_ac2() {
    let (dir, path) = temp_log("ac2");
    let log = build_log(LOG_BYTES);
    // Open an empty log, then let the poll read every line through the session.
    write_all(&path, "", false);
    let open = path.clone();
    let text = log.text.clone();
    let (got, took) = within(Duration::from_secs(600), "open+poll", move || {
        let mut meter = Meter::empty();
        meter.open_path(open.clone()).unwrap();
        meter.poll(1000);
        write_all(&open, &text, true);
        meter.poll(2000);
        let snap = meter.ui(&[], None);
        let mut fights: Vec<_> = snap.fights.clone();
        fights.sort_by_key(|fight| fight.id);
        fights
            .iter()
            .map(|fight| {
                let detail = meter.ui(&[fight.id], None).detail.expect("fight detail");
                let damage = detail.damage_rows.iter().map(|row| (row.name.clone(), row.damage)).collect();
                let heals = detail.heal_rows.iter().map(|row| (row.name.clone(), row.amount)).collect();
                (fight.name.clone(), (damage, heals, fight.damage_taken))
            })
            .collect::<Vec<(String, Totals)>>()
    });
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("fox181 ac2: open+poll of {} bytes ({} fights) took {took:?}", log.text.len(), log.fights.len());

    let want: Vec<(String, Totals)> = log.fights.iter().map(|(mob, lines)| (mob.clone(), expected(lines))).collect();
    assert!(want.len() > 100, "the log has many fights: {}", want.len());
    let (_, (damage, heals, _)) = &want[0];
    assert_eq!(damage.keys().collect::<Vec<_>>(), ["Brakka", "Odessa", CHARACTER], "every attacker parses");
    assert_eq!(heals.keys().collect::<Vec<_>>(), ["Brakka", "Odessa"], "every healer parses");
    assert_eq!(got.len(), want.len(), "one fight per mob slain");
    for (index, (got, want)) in got.iter().zip(&want).enumerate() {
        assert_eq!(got, want, "fight {index}: (mob, (damage per name, heals per healer, damage taken))");
    }
}
