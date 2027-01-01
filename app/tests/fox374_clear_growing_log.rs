//! FOX-374: with auto-clear on, only a character log the game is writing to is emptied.

mod common;

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use common::*;

const LIMIT: u64 = 50 << 20;
const SWITCH: &str = "clear-log";

fn size(log: &Path) -> u64 {
    fs::metadata(log).unwrap().len()
}

/// Appends whole lines and returns how many bytes that was.
fn write(log: &Path, lines: &[String]) -> u64 {
    let text: String = lines.iter().map(|line| format!("{line}\r\n")).collect();
    let mut file = OpenOptions::new().create(true).append(true).open(log).unwrap();
    file.write_all(text.as_bytes()).unwrap();
    text.len() as u64
}

/// A log larger than 50 MB (without using the disk) that ends in whole lines, standing in Hate.
fn big_log(log: &Path) -> u64 {
    let file = OpenOptions::new().create(true).append(true).open(log).unwrap();
    file.set_len(LIMIT + (10 << 20)).unwrap();
    drop(file);
    write(log, &[String::new(), enter(0, HATE)]);
    size(log)
}

/// What an earlier run with the switch on left behind.
fn switched_on_before(bench: &Bench) {
    fs::write(bench.config.join("clear-log.txt"), "1").unwrap();
}

fn assert_switch_is_on(rt: &Rt) {
    let node = a11y(rt, SWITCH).unwrap_or_else(|| panic!("no {SWITCH} switch on screen"));
    assert!(has_state(&node, "checked"), "fixture: the switch is on");
}

fn lists_fight_with(rt: &Rt, mob: &str) -> bool {
    listed_fights(rt).iter().any(|id| text(rt, &format!("fight-{id}")).contains(mob))
}

fn pick_log(rt: &mut Rt, character: &str) {
    click(rt, "log-select-trigger");
    click(rt, &format!("log-select-option-eqlog_{character}_freeport.txt"));
    wait_text(rt, "status-path", &format!("eqlog_{character}_freeport.txt"));
}

/// Opening a log lists only the fights written from then on, so the backup gets its fight while the
/// app follows it with the switch off. After that nothing is written to it.
#[test]
fn a_backup_is_left_alone_fox374_ac1() {
    let bench = Bench::new();
    let backup = bench.log("Tamsin");
    big_log(&backup);
    bench.append("Rowan", &[enter(0, HATE)]);
    bench.written("Rowan", -600);
    bench.remember("Tamsin");
    let mut rt = bench.open();
    wait_text(&mut rt, "status-path", "eqlog_Tamsin_freeport.txt");
    write(&backup, &fight(20, "a bat", 400));
    wait_until(&mut rt, "the backup's fight", |rt| lists_fight_with(rt, "a bat"));
    let before = size(&backup);

    pick_log(&mut rt, "Rowan");
    click(&mut rt, SWITCH);
    assert_switch_is_on(&rt);
    pass(&mut rt, 5);
    assert_eq!(size(&backup), before, "fixture: untouched while another log is open");

    pick_log(&mut rt, "Tamsin");
    pass(&mut rt, 60);
    assert_eq!(size(&backup), before, "the backup's size after opening it and reading on");
    assert!(lists_fight_with(&rt, "a bat"), "the backup's fight is listed");
}

#[test]
fn a_text_file_that_is_no_character_log_is_never_emptied_fox374_ac3() {
    let bench = Bench::new();
    let notes = bench.logs.join("notes.txt");
    let before = big_log(&notes);
    fs::write(bench.config.join("log-path.txt"), notes.to_str().unwrap()).unwrap();
    switched_on_before(&bench);
    let mut rt = bench.open();
    wait_text(&mut rt, "status-path", "notes.txt");
    assert_switch_is_on(&rt);

    let added = write(&notes, &[enter(20, FEAR)]);
    wait_text(&mut rt, "map-button", FEAR);
    pass(&mut rt, 20);
    assert_eq!(size(&notes), before + added, "the file's size after a new line was read");
}
