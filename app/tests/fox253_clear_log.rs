//! FOX-253: the log is only emptied when the user turned that on.

mod common;

use std::fs::OpenOptions;

use common::*;

const LIMIT: u64 = 50 << 20;
const SWITCH: &str = "clear-log";

fn size(bench: &Bench) -> u64 {
    std::fs::metadata(bench.log("Rowan")).unwrap().len()
}

/// Makes Rowan's log larger than 50 MB (without using the disk), ending in whole lines.
fn grow(bench: &Bench, sec: u32) -> u64 {
    let file = OpenOptions::new().create(true).append(true).open(bench.log("Rowan")).unwrap();
    file.set_len(LIMIT + (10 << 20)).unwrap();
    drop(file);
    bench.append("Rowan", &[String::new(), enter(sec, HATE)]);
    size(bench)
}

fn open(bench: &Bench) -> Rt {
    let mut rt = bench.open();
    wait_text(&mut rt, "status-path", "eqlog_Rowan_freeport.txt");
    rt
}

fn is_on(rt: &Rt) -> bool {
    let node = a11y(rt, SWITCH).unwrap_or_else(|| panic!("no {SWITCH} switch on screen"));
    let on = has_state(&node, "checked");
    assert!(on || has_state(&node, "unchecked"), "{SWITCH} says neither on nor off");
    on
}

/// New lines still arrive: a fight written now is listed.
fn follows(rt: &mut Rt, bench: &Bench, sec: u32, mob: &str) {
    bench.append("Rowan", &fight(sec, mob, 400));
    wait_until(rt, &format!("the fight with {mob}"), |rt| {
        listed_fights(rt).iter().any(|id| text(rt, &format!("fight-{id}")).contains(mob))
    });
}

#[test]
fn a_big_log_is_left_alone_by_default_fox253_ac1() {
    let bench = Bench::new();
    let before = grow(&bench, 0);
    bench.remember("Rowan");
    let mut rt = open(&bench);
    pass(&mut rt, 20);
    assert_eq!(size(&bench), before, "the log's size after opening it");

    follows(&mut rt, &bench, 20, "a bat");
    let after = size(&bench);
    assert!(after > before, "only the new lines were added: {before} -> {after}");
    pass(&mut rt, 20);
    assert_eq!(size(&bench), after, "the log's size after reading on");
    assert!(!is_on(&rt), "the switch is off");
}

#[test]
fn the_switch_empties_the_log_and_is_remembered_fox253_ac2() {
    let bench = Bench::new();
    let before = grow(&bench, 0);
    bench.remember("Rowan");
    let mut rt = open(&bench);
    pass(&mut rt, 10);
    assert_eq!(size(&bench), before, "not emptied before the switch is on");
    assert!(!is_on(&rt), "off at first");

    click(&mut rt, SWITCH);
    assert!(is_on(&rt), "on after a click");
    bench.append("Rowan", &[at(10, "You say, 'here'.")]);
    wait_until(&mut rt, "the log to be emptied", |_| size(&bench) == 0);
    follows(&mut rt, &bench, 20, "a bat");

    drop(rt);
    let mut rt = open(&bench);
    assert!(is_on(&rt), "still on after a restart");
    grow(&bench, 60);
    wait_until(&mut rt, "the log to be emptied after a restart", |_| size(&bench) == 0);

    click(&mut rt, SWITCH);
    assert!(!is_on(&rt), "off after another click");
    let big = grow(&bench, 90);
    pass(&mut rt, 20);
    assert_eq!(size(&bench), big, "not emptied once the switch is off");

    drop(rt);
    let mut rt = open(&bench);
    pass(&mut rt, 20);
    assert!(!is_on(&rt), "still off after a restart");
    assert_eq!(size(&bench), big, "not emptied after a restart with the switch off");
}
