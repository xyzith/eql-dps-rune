// FOX-187 AC1: the moved eql-core reads a log the way eql-dps 1276eb3 did.
//
// Every number in `expected()` is output of eql-dps at commit 1276eb3, not of hand arithmetic:
// its tree was unpacked with `git archive 1276eb3`, this file and the fixture were put in its
// crates/eql-core/tests, and the values printed by `read_fixture()` were copied here. They were
// then checked against the fixture's lines by hand. If this test fails, the rules changed: do not
// refresh the numbers from this repo's output.

use std::io::Write;
use std::path::{Path, PathBuf};

use eql_core::meter::Meter;

const LOG: &str = include_str!("fixtures/eqlog_Brindle_testserver.txt");
/// Lines already in the file when it is opened: zone, group, and an old fight.
const BEFORE_OPEN: usize = 6;

#[derive(Debug, PartialEq)]
struct Fight {
    name: String,
    zone: String,
    seconds: u64,
    open: bool,
    enemies: u64,
    total_damage: u64,
    /// (person, damage with pets, hits)
    damage: Vec<(String, u64, u64)>,
    /// (healer, healed, overheal)
    heals: Vec<(String, u64, u64)>,
}

fn rows(rows: &[(&str, u64, u64)]) -> Vec<(String, u64, u64)> {
    rows.iter().map(|(name, a, b)| (name.to_string(), *a, *b)).collect()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("fox187-ac1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// Opens the log, lets it grow in two writes that split a line, and polls, as the app does.
/// Returns the character and the fights, oldest first.
fn read_fixture() -> (String, Vec<Fight>) {
    let split = LOG.split_inclusive('\n').take(BEFORE_OPEN).map(str::len).sum();
    let (before, after) = LOG.split_at(split);
    let (first, second) = after.split_at(after.find("Corvane slashes Lady Vexira").unwrap());

    let dir = TempDir::new();
    let path = dir.0.join("eqlog_Brindle_testserver.txt");
    std::fs::write(&path, before).unwrap();
    let mut meter = Meter::empty();
    meter.open_path(path.clone()).unwrap();
    meter.poll(1000);
    append(&path, first);
    meter.poll(2000);
    append(&path, second);
    meter.poll(3000);

    let snap = meter.ui(&[], None);
    let mut items = snap.fights;
    items.sort_by_key(|fight| fight.id);
    let fights = items
        .into_iter()
        .map(|item| {
            let detail = meter.ui(&[item.id], None).detail.expect("fight detail");
            Fight {
                name: item.name,
                zone: item.zone,
                seconds: item.seconds,
                open: item.open,
                enemies: item.enemy_count,
                total_damage: detail.total_damage,
                damage: detail.damage_rows.into_iter().map(|row| (row.name, row.damage, row.hits)).collect(),
                heals: detail.heal_rows.into_iter().map(|row| (row.name, row.amount, row.overheal)).collect(),
            }
        })
        .collect();
    (snap.character, fights)
}

fn expected() -> Vec<Fight> {
    vec![
        Fight {
            name: "a frost giant scout".into(),
            zone: "The Frozen Vale".into(),
            seconds: 8,
            open: false,
            enemies: 1,
            total_damage: 787,
            damage: rows(&[("Corvane", 398, 2), ("Brindle", 293, 6), ("Dunstan", 51, 1), ("Mirel", 45, 2)]),
            // Mirel's 500 at 10:00:20 is in: the line that notices the quiet gap still belongs to the fight.
            heals: rows(&[("Mirel", 600, 60), ("Brindle", 25, 0)]),
        },
        Fight {
            name: "Lady Vexira".into(),
            zone: "The Frozen Vale".into(),
            seconds: 7,
            open: false,
            enemies: 2,
            total_damage: 542,
            damage: rows(&[("Mirel", 205, 1), ("Brindle", 197, 3), ("Corvane", 140, 1)]),
            heals: rows(&[("Mirel", 180, 70), ("Corvane", 35, 0)]),
        },
        Fight {
            name: "a hollow knight".into(),
            zone: "The Hollow Keep".into(),
            seconds: 2,
            open: true,
            enemies: 1,
            total_damage: 333,
            damage: rows(&[("Brindle", 256, 1), ("Corvane", 77, 1)]),
            heals: rows(&[("Corvane", 90, 0), ("Brindle", 15, 5)]),
        },
    ]
}

#[test]
fn fights_damage_and_heals_equal_eql_dps_1276eb3_fox187_ac1() {
    let (character, fights) = read_fixture();
    assert_eq!(character, "Brindle");
    let expected = expected();
    assert_eq!(fights.len(), expected.len(), "number of fights: {fights:#?}");
    for (index, (got, want)) in fights.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "fight {index}");
    }
}
