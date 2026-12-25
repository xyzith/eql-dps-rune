// FOX-151: a character whose name contains "of" (Rofellos) must still count as a healer.

use std::io::Write;
use std::path::PathBuf;

use eql_core::meter::Meter;
use eql_core::snapshot::UiSnap;

fn log_path(character: &str, tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "fox151-{tag}-{}/eqlog_{character}_freeport.txt",
        std::process::id()
    ))
}

/// Opens a log holding `before` (the startup window), then appends `fight` and polls,
/// the way the app follows new lines.
fn load(path: &PathBuf, before: &[&str], fight: &[&str]) -> Meter {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut text = String::new();
    for line in before {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(path, text).unwrap();
    let mut meter = Meter::empty();
    meter.open_path(path.clone()).unwrap();
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    for line in fight {
        writeln!(file, "{line}").unwrap();
    }
    drop(file);
    meter.poll(0);
    meter
}

fn all_ids(snap: &UiSnap) -> Vec<u64> {
    snap.fights.iter().map(|fight| fight.id).collect()
}

fn cleanup(path: &PathBuf) {
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn rofellos_self_heals_count_fox151_ac1() {
    let path = log_path("Rofellos", "ac1");
    let meter = load(
        &path,
        &[],
        &[
            "[Sat Dec 19 10:25:01 2026] You slash Drusella Sathir for 120 points of damage.",
            "[Sat Dec 19 10:25:02 2026] You healed Rofellos for 6 hit points by Blessing of the Lord Commander.",
            "[Sat Dec 19 10:25:03 2026] You slash Drusella Sathir for 95 points of damage.",
            "[Sat Dec 19 10:25:04 2026] You healed Rofellos over time for 305 hit points by Sacred Echo.",
            "[Sat Dec 19 10:25:05 2026] You slash Drusella Sathir for 110 points of damage.",
            "[Sat Dec 19 10:25:06 2026] You healed Rofellos over time for 212 hit points by Celestial Healing.",
            "[Sat Dec 19 10:25:07 2026] You slash Drusella Sathir for 101 points of damage.",
        ],
    );
    let snap = meter.ui(&[], None);
    assert_eq!(snap.character, "Rofellos");
    assert_eq!(snap.fights.len(), 1, "one fight: {:?}", snap.fights);
    assert_eq!(snap.fights[0].name, "Drusella Sathir");
    let ids = all_ids(&snap);

    let detail = meter.ui(&ids, Some("Rofellos")).detail.unwrap();
    let row = detail
        .heal_rows
        .iter()
        .find(|row| row.name == "Rofellos")
        .unwrap_or_else(|| panic!("Rofellos missing from the healing column: {:?}", detail.heal_rows));
    assert_eq!(row.amount, 6 + 305 + 212);

    let person = detail.person.expect("personal view for Rofellos");
    let mut spells: Vec<&str> = person.heals.iter().map(|heal| heal.spell.as_str()).collect();
    spells.sort();
    assert_eq!(
        spells,
        vec!["Blessing of the Lord Commander", "Celestial Healing", "Sacred Echo"],
        "personal heals: {:?}",
        person.heals
    );
    cleanup(&path);
}

#[test]
fn grouped_rofellos_heal_counts_fox151_ac2() {
    let path = log_path("Tamsin", "ac2");
    let meter = load(
        &path,
        &[
            "[Sat Dec 19 10:24:00 2026] You have joined the group.",
            "[Sat Dec 19 10:24:01 2026] Rofellos has joined the group.",
        ],
        &[
            "[Sat Dec 19 10:25:01 2026] You slash Drusella Sathir for 120 points of damage.",
            "[Sat Dec 19 10:25:02 2026] Rofellos slashes Drusella Sathir for 140 points of damage.",
            "[Sat Dec 19 10:25:03 2026] Drusella Sathir hits YOU for 250 points of damage.",
            "[Sat Dec 19 10:25:04 2026] Rofellos healed Tamsin for 300 hit points by Healing.",
            "[Sat Dec 19 10:25:05 2026] You slash Drusella Sathir for 95 points of damage.",
            "[Sat Dec 19 10:25:06 2026] Rofellos slashes Drusella Sathir for 130 points of damage.",
        ],
    );
    let snap = meter.ui(&[], None);
    assert_eq!(snap.character, "Tamsin");
    assert_eq!(snap.fights.len(), 1, "one fight: {:?}", snap.fights);
    let ids = all_ids(&snap);

    let detail = meter.ui(&ids, None).detail.unwrap();
    let row = detail
        .heal_rows
        .iter()
        .find(|row| row.name == "Rofellos")
        .unwrap_or_else(|| panic!("Rofellos missing from the healing column: {:?}", detail.heal_rows));
    assert_eq!(row.amount, 300);
    cleanup(&path);
}
