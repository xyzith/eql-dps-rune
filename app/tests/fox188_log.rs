//! FOX-188: which log the app follows, and what the status bar says about it.

mod common;

use common::*;

#[test]
fn remembered_log_shows_status_and_current_zone_fights_fox188_ac1() {
    let bench = Bench::new();
    bench.append("Rowan", &[enter(0, FEAR)]);
    bench.remember("Rowan");
    let mut mirror = Mirror::new(&bench.log("Rowan"));
    // The default folder is empty: only the remembered path can lead to the log.
    let mut rt = bench.open_with(&bench.empty_dir());

    wait_text(&mut rt, "status-character", "Rowan");
    wait_text(&mut rt, "status-path", bench.log("Rowan").to_str().unwrap());

    bench.append("Rowan", &fight(10, "a bat", 100));
    bench.append("Rowan", &[enter(30, HATE)]);
    bench.append("Rowan", &fight(40, "a rat", 200));
    bench.append("Rowan", &fight(60, "a wolf", 450));
    let ids = mirror.read(3);
    wait_fight(&mut rt, ids[2]);
    assert_text(&rt, "status-follow", "跟著新行");

    assert_eq!(listed_fights(&rt), ids[1..], "only fights of the current zone are listed");
    for item in mirror.ui(&[], None).fights.iter().filter(|item| ids[1..].contains(&item.id)) {
        let row = format!("fight-{}", item.id);
        assert!(item.your_dps > 0, "fixture");
        assert_text(&rt, &row, &item.name);
        assert_number(&rt, &row, item.your_dps);
    }

    wait_text(&mut rt, "status-follow", "已停下");
}

#[test]
fn no_log_anywhere_fox188_ac2() {
    let bench = Bench::new();
    let mut rt = bench.open();
    wait_text(&mut rt, "status-follow", "找不到 log");
    pass(&mut rt, 10);
    assert_text(&rt, "status-follow", "找不到 log");
    assert!(listed_fights(&rt).is_empty());
}

#[test]
fn remembered_log_and_folder_are_gone_fox188_ac2() {
    let bench = Bench::new();
    bench.remember("Rowan");
    std::fs::remove_dir(&bench.logs).unwrap();
    let mut rt = bench.open();
    wait_text(&mut rt, "status-follow", "找不到 log");
    pass(&mut rt, 10);
    assert_text(&rt, "status-follow", "找不到 log");
}

#[test]
fn follows_the_character_who_writes_next_fox188_ac7() {
    let bench = Bench::new();
    bench.append("Tamsin", &[enter(0, HATE)]);
    bench.written("Tamsin", -600);
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &fight(10, "a bat", 100));
    let first = mirror.read(1)[0];
    wait_fight(&mut rt, first);

    // Rowan's log has just moved, so a newer one does not take over yet.
    bench.append("Tamsin", &[at(30, "You say, 'here'.")]);
    bench.written("Tamsin", 2);
    pass(&mut rt, 3);
    assert_text(&rt, "status-character", "Rowan");

    wait_text(&mut rt, "status-character", "Tamsin");
    wait_text(&mut rt, "status-path", "eqlog_Tamsin_freeport.txt");
    assert_eq!(listed_fights(&rt), [first], "Rowan's fight is still listed");
    let path = bench.log("Tamsin");
    wait_until(&mut rt, "log-path.txt to hold the new path", |_| {
        bench.setting("log-path.txt") == path.to_str().unwrap()
    });

    bench.append("Tamsin", &fight(60, "a rat", 200));
    wait_until(&mut rt, "Tamsin's fight next to Rowan's", |rt| {
        let listed = listed_fights(rt);
        listed.len() == 2 && listed.contains(&first)
    });
}

#[test]
fn picking_a_log_stops_auto_until_auto_is_picked_fox188_ac8() {
    let bench = Bench::new();
    bench.append("Tamsin", &[enter(0, HATE)]);
    bench.written("Tamsin", -600);
    let (mut rt, _) = bench.following_rowan(HATE);

    click(&mut rt, "log-select-trigger");
    wait_until(&mut rt, "the log list to open", |rt| shown(rt, "log-select-content"));
    assert_text(&rt, "log-select-option-auto", "自動");
    assert_text(&rt, "log-select-option-eqlog_Rowan_freeport.txt", "Rowan");
    assert_text(&rt, "log-select-option-eqlog_Tamsin_freeport.txt", "Tamsin");
    click(&mut rt, "log-select-option-eqlog_Tamsin_freeport.txt");
    wait_text(&mut rt, "status-character", "Tamsin");

    // Tamsin's log stands still and Rowan's is newer: auto would switch.
    bench.append("Rowan", &[at(30, "You say, 'here'.")]);
    bench.written("Rowan", 2);
    pass(&mut rt, 30);
    assert_text(&rt, "status-character", "Tamsin");

    click(&mut rt, "log-select-trigger");
    click(&mut rt, "log-select-option-auto");
    wait_text(&mut rt, "status-character", "Rowan");
}

#[test]
fn a_log_written_after_the_start_is_picked_up_fox188_ac2() {
    let bench = Bench::new();
    let mut rt = bench.open();
    wait_text(&mut rt, "status-follow", "找不到 log");
    bench.append("Rowan", &[enter(0, HATE)]);
    wait_text(&mut rt, "status-character", "Rowan");
    wait_text(&mut rt, "status-follow", "跟著新行");
}

#[test]
fn a_remembered_log_that_comes_back_is_picked_up_fox188_ac1() {
    let bench = Bench::new();
    bench.remember("Rowan");
    let mut rt = bench.open_with(&bench.empty_dir());
    wait_text(&mut rt, "status-follow", "找不到 log");
    bench.append("Rowan", &[enter(0, HATE)]);
    wait_text(&mut rt, "status-follow", "跟著新行");
    wait_text(&mut rt, "map-button", HATE);
}

#[test]
fn a_remembered_log_that_is_gone_gives_way_to_the_default_folder_fox188_ac1() {
    let bench = Bench::new();
    bench.append("Rowan", &[enter(0, HATE)]);
    std::fs::write(bench.config.join("log-path.txt"), "/nowhere/eqlog_Tamsin_freeport.txt").unwrap();
    let mut rt = bench.open();
    wait_text(&mut rt, "status-character", "Rowan");
}

#[test]
fn picking_the_current_log_keeps_the_fight_going_fox188_ac8() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &[at(10, "You slash a bat for 40 points of damage.")]);
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);

    click(&mut rt, "log-select-trigger");
    // Written after the last read: must not be lost.
    bench.append("Rowan", &[at(12, "You slash a bat for 60 points of damage.")]);
    click(&mut rt, "log-select-option-eqlog_Rowan_freeport.txt");
    bench.append("Rowan", &[at(14, "You slash a bat for 100 points of damage.")]);
    wait_until(&mut rt, "all 200 damage in one fight", |rt| has_number(&text(rt, "lists-total"), 200));
    assert_eq!(listed_fights(&rt), [id]);
}

#[test]
fn a_fight_of_the_character_before_shows_that_character_fox188_ac7() {
    let bench = Bench::new();
    bench.append("Tamsin", &[enter(0, HATE)]);
    bench.written("Tamsin", -600);
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &fight(10, "a bat", 100));
    let first = mirror.read(1)[0];
    wait_fight(&mut rt, first);

    click(&mut rt, "log-select-trigger");
    click(&mut rt, "log-select-option-eqlog_Tamsin_freeport.txt");
    wait_text(&mut rt, "status-character", "Tamsin");
    // Still on Rowan's fight after the change, and again when it is clicked.
    wait_text(&mut rt, "person-name", "Rowan");
    click(&mut rt, &format!("fight-{first}"));
    assert_text(&rt, "person-name", "Rowan");
    assert_number(&rt, "person-skills", 100);
}
