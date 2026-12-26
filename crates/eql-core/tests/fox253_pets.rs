//! FOX-253: a pet is yours when it says so, not because it attacked after a summon.

use std::io::Write as _;
use std::path::PathBuf;

use eql_core::meter::Meter;
use eql_core::snapshot::Detail;

/// Rowan's log in a temp folder, followed the way the app does. Removed when it ends.
struct Log {
    dir: PathBuf,
    meter: Meter,
    now_ms: u64,
}

fn at(sec: u32, text: &str) -> String {
    format!("[Sat Dec 19 10:{:02}:{:02} 2026] {text}", sec / 60, sec % 60)
}

fn text(lines: &[(u32, &str)]) -> String {
    lines.iter().map(|(sec, line)| at(*sec, line) + "\r\n").collect()
}

impl Log {
    /// Opens a log that already holds `before`.
    fn open(tag: &str, before: &[(u32, &str)]) -> Log {
        let dir = std::env::temp_dir().join(format!("eql-fox253-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("eqlog_Rowan_freeport.txt");
        std::fs::write(&path, text(before)).unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path).unwrap();
        Log { dir, meter, now_ms: 0 }
    }

    fn append(&mut self, lines: &[(u32, &str)]) {
        let path = self.dir.join("eqlog_Rowan_freeport.txt");
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(text(lines).as_bytes()).unwrap();
        self.now_ms += 1000;
        self.meter.poll(self.now_ms);
    }

    /// The one fight, with `person` picked.
    fn fight(&self, person: &str) -> Detail {
        let ids: Vec<u64> = self.meter.ui(&[], None).fights.iter().map(|fight| fight.id).collect();
        assert_eq!(ids.len(), 1, "one fight");
        self.meter.ui(&ids, Some(person)).detail.expect("the fight's detail")
    }

    /// Everyone in the damage list, by name.
    fn damage(&self) -> Vec<(String, u64)> {
        let rows = self.fight("Rowan").damage_rows;
        let mut all: Vec<_> = rows.into_iter().map(|row| (row.name, row.damage)).collect();
        all.sort();
        all
    }

    fn pets(&self, person: &str) -> Vec<String> {
        self.fight(person).person.expect("the person's view").pets.into_iter().map(|pet| pet.name).collect()
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rows(want: &[(&str, u64)]) -> Vec<(String, u64)> {
    want.iter().map(|(name, damage)| (name.to_string(), *damage)).collect()
}

#[test]
fn only_the_pet_that_speaks_is_yours_after_a_summon_fox253_ac3() {
    let mut log = Log::open("ac3", &[]);
    log.append(&[
        (0, "You begin casting Malignant Dead."),
        (10, "You slash a bat for 100 points of damage."),
        (11, "Xarantik slashes a bat for 500 points of damage."),
        (12, "Zartik hits a bat for 20 points of damage."),
    ]);
    assert_eq!(log.damage(), rows(&[("Rowan", 100), ("Xarantik", 500), ("Zartik", 20)]), "nobody has spoken yet");
    assert_eq!(log.pets("Rowan"), [""; 0]);

    log.append(&[
        (13, "Zartik told you, 'Attacking a bat Master.'"),
        (14, "Zartik hits a bat for 30 points of damage."),
        (15, "Xarantik slashes a bat for 50 points of damage."),
    ]);
    assert_eq!(log.damage(), rows(&[("Rowan", 150), ("Xarantik", 550)]), "Zartik's whole fight is yours");
    assert_eq!(log.pets("Rowan"), ["Zartik"]);
}

#[test]
fn a_miss_or_your_heal_makes_nobody_your_pet_fox253_ac3() {
    for (tag, first) in [
        ("miss", "Xarantik tries to hit a bat, but misses!"),
        ("heal", "You healed Xarantik for 40 hit points by Skin like Steel."),
    ] {
        let mut log = Log::open(tag, &[]);
        log.append(&[
            (0, "You begin casting Summon Dead."),
            (10, "You slash a bat for 100 points of damage."),
            (11, first),
            (12, "Xarantik slashes a bat for 500 points of damage."),
        ]);
        assert_eq!(log.damage(), rows(&[("Rowan", 100), ("Xarantik", 500)]), "after a {tag}");
    }
}

#[test]
fn your_charmed_mob_is_yours_fox253_ac4() {
    let mut log = Log::open("charm", &[]);
    log.append(&[
        (0, "You begin casting Allure of the Wild."),
        (3, "a stonesnake has been charmed."),
        (10, "You slash a bat for 100 points of damage."),
        (11, "a stonesnake hits a bat for 15 points of damage."),
    ]);
    assert_eq!(log.damage(), rows(&[("Rowan", 115)]));
    assert_eq!(log.pets("Rowan"), ["a stonesnake"]);
}

#[test]
fn a_pet_named_after_its_owner_is_the_owners_fox253_ac4() {
    let mut log = Log::open("warder", &[]);
    log.append(&[
        (10, "You slash a bat for 100 points of damage."),
        (11, "Mirel slashes a bat for 40 points of damage."),
        (12, "Mirel`s warder bites a bat for 25 points of damage."),
        (13, "Rowan`s warder bites a bat for 5 points of damage."),
    ]);
    assert_eq!(log.damage(), rows(&[("Mirel", 65), ("Rowan", 105)]));
    assert_eq!(log.pets("Mirel"), ["warder"]);
    assert_eq!(log.pets("Rowan"), ["warder"]);
}

#[test]
fn a_summon_before_the_app_opened_makes_nobody_your_pet_fox253_ac5() {
    let mut log = Log::open(
        "ac5",
        &[
            (0, "You begin casting Malignant Dead."),
            (5, "Xarantik slashes a rat for 70 points of damage."),
            (6, "Xarantik slashes a rat for 80 points of damage."),
        ],
    );
    log.append(&[
        (60, "You slash a bat for 100 points of damage."),
        (61, "Xarantik slashes a bat for 500 points of damage."),
    ]);
    assert_eq!(log.damage(), rows(&[("Rowan", 100), ("Xarantik", 500)]));
    assert_eq!(log.pets("Rowan"), [""; 0]);
}

#[test]
fn a_summon_just_before_the_app_opened_makes_nobody_your_pet_fox253_ac5() {
    let mut log = Log::open("ac5-late", &[(0, "You begin casting Malignant Dead.")]);
    log.append(&[
        (10, "You slash a bat for 100 points of damage."),
        (11, "Xarantik slashes a bat for 500 points of damage."),
    ]);
    assert_eq!(log.damage(), rows(&[("Rowan", 100), ("Xarantik", 500)]));
}
