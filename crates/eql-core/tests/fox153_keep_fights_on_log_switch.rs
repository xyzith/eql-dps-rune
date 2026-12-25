// FOX-153: switching to another character's log keeps the fights, zone stays and motes
// already counted for the first character.

use std::io::Write;
use std::path::PathBuf;

use eql_core::meter::Meter;
use eql_core::snapshot::{FightItem, UiSnap, ZoneStat};

const HATE: &str = "The Plane of Hate";
const SKY: &str = "The Plane of Sky";
const FEAR: &str = "The Plane of Fear";

/// A folder of character logs and one meter following one of them at a time.
struct Logs {
    dir: PathBuf,
    meter: Meter,
    ms: u64,
}

impl Logs {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fox153-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir, meter: Meter::empty(), ms: 0 }
    }

    fn path(&self, character: &str) -> PathBuf {
        self.dir.join(format!("eqlog_{character}_freeport.txt"))
    }

    /// Write lines into a character's log without the meter reading them yet.
    fn write(&self, character: &str, lines: &[String]) {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(character))
            .unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
    }

    /// Switch to a character's log, the way auto-follow, the log picker and 「自動」 do.
    fn open(&mut self, character: &str) {
        let path = self.path(character);
        if !path.exists() {
            std::fs::write(&path, "").unwrap();
        }
        self.meter.open_path(path).unwrap();
        self.poll();
    }

    /// Append new lines to the character's log and let the meter read them.
    fn play(&mut self, character: &str, lines: &[String]) {
        self.write(character, lines);
        self.poll();
    }

    fn poll(&mut self) {
        self.ms += 1000;
        self.meter.poll(self.ms);
    }

    fn ui(&self) -> UiSnap {
        self.meter.ui(&[], None)
    }
}

impl Drop for Logs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A log line at `sec` seconds past a fixed start.
fn at(sec: u32, text: &str) -> String {
    let min = sec / 60;
    let s = sec % 60;
    format!("[Sat Dec 19 10:{min:02}:{s:02} 2026] {text}")
}

fn zone<'a>(snap: &'a UiSnap, name: &str) -> &'a ZoneStat {
    snap.zones
        .iter()
        .find(|zone| zone.name == name)
        .unwrap_or_else(|| panic!("zone {name} missing from the map drawer: {:?}", snap.zones))
}

/// What the page lists after clicking a zone in the map drawer.
fn fights_in<'a>(snap: &'a UiSnap, zone: &str) -> Vec<&'a FightItem> {
    snap.fights.iter().filter(|fight| fight.zone == zone).collect()
}

fn fight<'a>(snap: &'a UiSnap, target: &str) -> &'a FightItem {
    snap.fights
        .iter()
        .find(|fight| fight.name == target)
        .unwrap_or_else(|| panic!("fight on {target} missing: {:?}", snap.fights))
}

/// (target, your_dps, damage_taken (damage the mobs took), zone) of each fight, sorted, for before/after comparison.
fn summary(fights: &[&FightItem]) -> Vec<(String, u64, u64, String)> {
    let mut rows: Vec<_> = fights
        .iter()
        .map(|fight| (fight.name.clone(), fight.your_dps, fight.damage_taken, fight.zone.clone()))
        .collect();
    rows.sort();
    rows
}

/// (name, damage, is_you) of each damage row of one fight.
fn damage_rows(meter: &Meter, id: u64) -> Vec<(String, u64, bool)> {
    meter
        .ui(&[id], None)
        .detail
        .expect("fight detail")
        .damage_rows
        .iter()
        .map(|row| (row.name.clone(), row.damage, row.is_you))
        .collect()
}

/// Rowan enters The Plane of Hate, has two fights there (with a pet in the first),
/// loots a Major mote and stays 40 seconds.
fn rowan_in_hate(logs: &mut Logs) {
    logs.open("Rowan");
    logs.play(
        "Rowan",
        &[
            at(0, &format!("You have entered {HATE}.")),
            at(1, "a wolf told you, 'Attacking a bat Master.'"),
            at(1, "You slash a bat for 10 points of damage."),
            at(2, "a wolf hits a bat for 15 points of damage."),
            at(2, "a bat hits YOU for 7 points of damage."),
            at(3, "Rowan hits a bat for 20 points of damage."),
            at(3, "You have slain a bat!"),
            at(10, "You say, 'next'."),
            at(20, "You slash a rat for 40 points of damage."),
            at(21, "a rat hits YOU for 5 points of damage."),
            at(22, "You slash a rat for 30 points of damage."),
            at(22, "You have slain a rat!"),
            at(23, "You looted a Mote of Major Potential from a rat's corpse and stored it in your currency"),
            at(40, "You say, 'camp'."),
        ],
    );
}

/// Tamsin's log starts in `zone` at 60 s, and the meter switches to it.
fn tamsin_enters(logs: &mut Logs, zone: &str) {
    logs.write("Tamsin", &[at(60, &format!("You have entered {zone}."))]);
    logs.open("Tamsin");
}

/// Tamsin kills a golem with two 50-point slashes, then stays until 80 s.
fn tamsin_kills_a_golem(logs: &mut Logs) {
    logs.play(
        "Tamsin",
        &[
            at(61, "You slash a golem for 50 points of damage."),
            at(62, "You slash a golem for 50 points of damage."),
            at(63, "You have slain a golem!"),
            at(80, "You say, 'done'."),
        ],
    );
}

/// (rank name, count) of each mote rank of a zone.
fn ranks(zone: &ZoneStat) -> Vec<(String, u64)> {
    zone.mote_ranks.iter().map(|rank| (rank.name.clone(), rank.count)).collect()
}

#[test]
fn both_zones_listed_with_their_character_fox153_ac1() {
    let mut logs = Logs::new("ac1");
    rowan_in_hate(&mut logs);
    let before = logs.ui();
    assert_eq!(before.character, "Rowan");
    assert_eq!(fights_in(&before, HATE).len(), 2, "fights: {:?}", before.fights);
    assert!(
        zone(&before, HATE).characters.is_empty(),
        "one character only: no names on the row, like today"
    );

    tamsin_enters(&mut logs, SKY);
    tamsin_kills_a_golem(&mut logs);

    let after = logs.ui();
    assert_eq!(after.character, "Tamsin");
    assert_eq!(after.zones.len(), 2, "zones: {:?}", after.zones);
    assert_eq!(zone(&after, HATE).characters, vec!["Rowan".to_string()]);
    assert_eq!(zone(&after, SKY).characters, vec!["Tamsin".to_string()]);
}

#[test]
fn old_zone_lists_the_same_fights_after_the_switch_fox153_ac2() {
    let mut logs = Logs::new("ac2");
    rowan_in_hate(&mut logs);
    let before = logs.ui();
    let before_hate = summary(&fights_in(&before, HATE));
    assert_eq!(before_hate.len(), 2, "fights: {:?}", before.fights);
    let bat = fight(&before, "a bat");
    let rat = fight(&before, "a rat");
    assert_eq!(bat.damage_taken, 45);
    assert_eq!(rat.damage_taken, 70);
    let bat_rows = damage_rows(&logs.meter, bat.id);
    let rat_rows = damage_rows(&logs.meter, rat.id);
    assert_eq!(bat_rows, vec![("Rowan".to_string(), 45, true)]);
    assert_eq!(rat_rows, vec![("Rowan".to_string(), 70, true)]);

    tamsin_enters(&mut logs, SKY);

    let after = logs.ui();
    assert_eq!(after.character, "Tamsin");
    let after_hate = fights_in(&after, HATE);
    assert_eq!(summary(&after_hate), before_hate, "Rowan's Hate fights changed after the switch");
    let bat = fight(&after, "a bat");
    let rat = fight(&after, "a rat");
    assert_eq!(bat.damage_taken, 45);
    assert_eq!(rat.damage_taken, 70);
    assert_eq!(damage_rows(&logs.meter, bat.id), bat_rows);
    assert_eq!(damage_rows(&logs.meter, rat.id), rat_rows);
}

#[test]
fn new_fight_is_the_new_character_and_old_stays_the_old_fox153_ac3() {
    let mut logs = Logs::new("ac3");
    rowan_in_hate(&mut logs);

    tamsin_enters(&mut logs, SKY);
    logs.play(
        "Tamsin",
        &[
            at(61, "You slash a golem for 50 points of damage."),
            at(62, "a golem hits YOU for 9 points of damage."),
            at(62, "Tamsin hits a golem for 30 points of damage."),
            at(63, "You have slain a golem!"),
            at(80, "You say, 'done'."),
        ],
    );

    let snap = logs.ui();
    let sky = fights_in(&snap, SKY);
    assert_eq!(sky.len(), 1, "fights: {:?}", snap.fights);
    let golem = sky[0];
    assert_eq!(golem.name, "a golem");
    assert_eq!(golem.damage_taken, 80);
    assert_eq!(damage_rows(&logs.meter, golem.id), vec![("Tamsin".to_string(), 80, true)]);

    // Rowan's fight keeps Rowan as 你, with the wolf folded into Rowan's row.
    let bat = fight(&snap, "a bat");
    assert_eq!(bat.zone, HATE);
    assert_eq!(bat.damage_taken, 45);
    assert_eq!(damage_rows(&logs.meter, bat.id), vec![("Rowan".to_string(), 45, true)]);
    let detail = logs.meter.ui(&[bat.id], None).detail.unwrap();
    assert!(
        detail.damage_rows.iter().all(|row| row.name != "a wolf" && row.name != "Tamsin"),
        "rows: {:?}",
        detail.damage_rows
    );
}

#[test]
fn old_zone_keeps_its_stay_and_motes_fox153_ac4() {
    let mut logs = Logs::new("ac4");
    rowan_in_hate(&mut logs);
    let before = logs.ui();
    let hate = zone(&before, HATE);
    assert_eq!(hate.stay, 40);
    assert_eq!(hate.mote_points, 16);
    let before_ranks = ranks(hate);
    assert!(!before_ranks.is_empty());

    tamsin_enters(&mut logs, SKY);
    logs.play(
        "Tamsin",
        &[
            at(61, "You slash a golem for 50 points of damage."),
            at(63, "You have slain a golem!"),
            at(200, "You say, 'done'."),
        ],
    );

    let after = logs.ui();
    let hate = zone(&after, HATE);
    assert_eq!(hate.stay, 40, "Rowan's stay in Hate must not keep growing on Tamsin's clock");
    assert_eq!(hate.mote_points, 16);
    assert_eq!(ranks(hate), before_ranks);
    assert_eq!(zone(&after, SKY).mote_points, 0);
}

#[test]
fn shared_zone_is_one_row_with_both_characters_summed_fox153_ac5() {
    let mut logs = Logs::new("ac5");
    rowan_in_hate(&mut logs); // Rowan: 40 s, 16 points (Major) in Hate, fights on a bat and a rat.

    tamsin_enters(&mut logs, HATE);
    logs.play(
        "Tamsin",
        &[
            at(61, "You slash a golem for 50 points of damage."),
            at(62, "You slash a golem for 50 points of damage."),
            at(63, "You have slain a golem!"),
            at(65, "You looted a Mote of Greater Potential from a golem's corpse and stored it in your currency"),
            at(80, "You say, 'done'."),
        ],
    );

    let snap = logs.ui();
    let rows: Vec<&ZoneStat> = snap.zones.iter().filter(|zone| zone.name == HATE).collect();
    assert_eq!(rows.len(), 1, "one row for Hate: {:?}", snap.zones);
    let hate = rows[0];
    assert_eq!(hate.characters, vec!["Rowan".to_string(), "Tamsin".to_string()]);
    assert_eq!(hate.stay, 40 + 20);
    assert_eq!(hate.mote_points, 16 + 32);

    let mut targets: Vec<&str> = fights_in(&snap, HATE).iter().map(|fight| fight.name.as_str()).collect();
    targets.sort();
    assert_eq!(targets, ["a bat", "a golem", "a rat"]);
}

#[test]
fn back_to_the_first_character_adds_its_new_fight_fox153_ac6() {
    let mut logs = Logs::new("ac6");
    rowan_in_hate(&mut logs);

    tamsin_enters(&mut logs, SKY);
    tamsin_kills_a_golem(&mut logs);
    let tamsin_snap = logs.ui();
    let golem_before = summary(&[fight(&tamsin_snap, "a golem")]);
    let hate_before = summary(&fights_in(&tamsin_snap, HATE));

    logs.write("Rowan", &[at(100, &format!("You have entered {FEAR}."))]);
    logs.open("Rowan");
    logs.play(
        "Rowan",
        &[
            at(101, "You slash a spider for 25 points of damage."),
            at(102, "a spider hits YOU for 3 points of damage."),
            at(102, "Rowan hits a spider for 35 points of damage."),
            at(103, "You have slain a spider!"),
            at(120, "You say, 'back'."),
        ],
    );

    let snap = logs.ui();
    assert_eq!(snap.character, "Rowan");
    assert_eq!(snap.fights.len(), 4, "bat, rat, golem, spider: {:?}", snap.fights);
    let spider = fight(&snap, "a spider");
    assert_eq!(spider.zone, FEAR);
    assert_eq!(spider.damage_taken, 60);
    assert_eq!(damage_rows(&logs.meter, spider.id), vec![("Rowan".to_string(), 60, true)]);

    assert_eq!(summary(&[fight(&snap, "a golem")]), golem_before);
    assert_eq!(summary(&fights_in(&snap, HATE)), hate_before);
    let golem = fight(&snap, "a golem");
    assert_eq!(damage_rows(&logs.meter, golem.id), vec![("Tamsin".to_string(), 100, true)]);

    assert_eq!(zone(&snap, FEAR).characters, vec!["Rowan".to_string()]);
    assert_eq!(zone(&snap, SKY).characters, vec!["Tamsin".to_string()]);
    assert_eq!(zone(&snap, HATE).characters, vec!["Rowan".to_string()]);
}

#[test]
fn switching_back_without_a_new_zone_line_counts_nothing_twice() {
    let mut logs = Logs::new("reopen");
    logs.write(
        "Rowan",
        &[
            at(0, &format!("You have entered {HATE}.")),
            at(5, "You looted a Mote of Major Potential from a golem's corpse and stored it in your currency"),
            at(30, "You say, 'camp'."),
        ],
    );
    logs.write("Tamsin", &[at(60, &format!("You have entered {SKY}."))]);
    logs.open("Rowan");
    logs.play("Rowan", &[at(31, "You slash a bat for 10 points of damage.")]);
    assert!(logs.ui().fights[0].open);
    logs.open("Tamsin");
    logs.play("Tamsin", &[at(61, "You slash a bat for 10 points of damage.")]);
    let snap = logs.ui();
    assert_eq!(snap.fights.len(), 2);
    assert!(fights_in(&snap, HATE).iter().all(|fight| !fight.open));
    logs.open("Rowan");
    let back = logs.ui();
    assert_eq!(back.character, "Rowan");
    assert_eq!(back.zone, HATE);
    assert_eq!(back.mote_points, 16);
    let hate = zone(&back, HATE);
    assert_eq!(hate.stay, 31);
    assert_eq!(hate.mote_points, 16);
    assert_eq!(hate.characters, vec!["Rowan".to_string()]);
    for fight in &back.fights {
        assert!(damage_rows(&logs.meter, fight.id).iter().all(|row| row.2), "fight {fight:?}");
    }
}

#[test]
fn switching_back_adds_the_loot_from_while_away() {
    let mut logs = Logs::new("away");
    logs.write("Rowan", &[at(0, &format!("You have entered {HATE}."))]);
    logs.open("Rowan");
    logs.play(
        "Rowan",
        &[
            at(1, "You slash a bat for 10 points of damage."),
            at(5, "You looted a Mote of Major Potential from a golem's corpse and stored it in your currency"),
        ],
    );
    logs.write("Tamsin", &[at(30, &format!("You have entered {SKY}."))]);
    logs.open("Tamsin");
    // Rowan kept playing in the same visit while Tamsin's log was shown.
    logs.write(
        "Rowan",
        &[at(40, "You looted a Mote of Major Potential from a golem's corpse and stored it in your currency")],
    );
    logs.open("Rowan");
    let back = logs.ui();
    assert_eq!(back.mote_points, 32);
    assert_eq!(zone(&back, HATE).mote_points, 32);
    assert_eq!(zone(&back, HATE).stay, 40);
}

#[test]
fn a_later_log_with_overlapping_times_leaves_old_fights_alone() {
    let mut logs = Logs::new("overlap");
    logs.write("Rowan", &[at(0, &format!("You have entered {HATE}."))]);
    logs.open("Rowan");
    logs.play("Rowan", &[at(1, "You slash a bat for 10 points of damage."), at(9, "You slash a bat for 10 points of damage.")]);
    logs.write("Tamsin", &[at(2, &format!("You have entered {SKY}."))]);
    logs.open("Tamsin");
    logs.play("Tamsin", &[at(5, "a rat hits YOU for 7 points of damage.")]);
    let snap = logs.ui();
    let bat = fight(&snap, "a bat");
    let detail = logs.meter.ui(&[bat.id], None).detail.unwrap();
    assert!(detail.taken_rows.is_empty(), "rows: {:?}", detail.taken_rows);
}

#[test]
fn a_merged_pick_shows_each_characters_own_max_hit() {
    let mut logs = Logs::new("maxhit");
    logs.write("Rowan", &[at(0, &format!("You have entered {HATE}."))]);
    logs.open("Rowan");
    logs.play("Rowan", &[at(1, "You slash a bat for 900 points of damage.")]);
    logs.write("Tamsin", &[at(30, &format!("You have entered {HATE}."))]);
    logs.open("Tamsin");
    logs.play("Tamsin", &[at(31, "You slash a rat for 300 points of damage."), at(50, "You say, 'done'.")]);
    let snap = logs.ui();
    let ids: Vec<u64> = snap.fights.iter().map(|fight| fight.id).collect();
    let tamsin = logs.meter.ui(&ids, Some("Tamsin")).detail.unwrap().person.unwrap();
    assert_eq!(tamsin.max_hit.unwrap().amount, 300);
    let rowan = logs.meter.ui(&ids, Some("Rowan")).detail.unwrap().person.unwrap();
    assert_eq!(rowan.max_hit.unwrap().amount, 900);
}
