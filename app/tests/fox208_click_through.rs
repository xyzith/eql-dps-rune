//! FOX-208: click-through and the tray menu. There is no tray without a desktop, so these ask
//! `eql_dps::tray` what the menu shows and tell it what was chosen.

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::*;
use rune::{Shell, TrayItem};

const COLUMNS: [&str; 3] = ["col-fights", "col-lists", "col-person"];
/// Every control of the status bar that goes away while clicks pass through.
const CONTROLS: [&str; 9] = [
    "toggle-fights",
    "toggle-lists",
    "toggle-person",
    "on-top",
    "log-select-trigger",
    "open-log",
    "click-through",
    "minimize",
    "close",
];

fn menu(rt: &Rt) -> Vec<TrayItem> {
    eql_dps::tray::menu(&rt.state)
}

/// The tray's 穿透: ticked or not.
#[track_caller]
fn ticked(rt: &Rt) -> bool {
    let menu = menu(rt);
    let found = menu.iter().find_map(|item| match item {
        TrayItem::Check { id, label, enabled, checked } if id == "click-through" => {
            assert_eq!(label, "穿透");
            assert!(*enabled, "it can be chosen");
            Some(*checked)
        }
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no 穿透 with a tick in the tray: {menu:?}"))
}

fn pick(rt: &mut Rt, id: &str) {
    rt.update(|state, tx| eql_dps::tray::pick(state, tx, id));
    for _ in 0..4 {
        rt.frame(0.2);
    }
    rt.settle_all();
    rt.frame(0.0);
}

/// The status bar's controls on screen; the opacity slider is found by its role.
fn controls(rt: &Rt) -> Vec<&'static str> {
    let mut found: Vec<&str> = CONTROLS.into_iter().filter(|key| shown(rt, key)).collect();
    let slider = find_node(&rt.accessibility_json(), &|node| {
        node.get("role").and_then(|role| role.as_str()) == Some("slider")
    });
    if slider.is_some() || shown(rt, "opacity") {
        found.push("opacity");
    }
    found
}

#[track_caller]
fn assert_all_controls(rt: &Rt) {
    let mut all = CONTROLS.to_vec();
    all.push("opacity");
    assert_eq!(controls(rt), all);
}

fn ready(rt: &mut Rt) {
    wait_until(rt, "the three columns", |rt| COLUMNS.iter().all(|key| shown(rt, key)));
    rt.settle_all();
    rt.frame(0.0);
}

fn checked(rt: &Rt, key: &str) -> bool {
    has_state(&a11y(rt, key).unwrap_or_else(|| panic!("no {key}")), "checked")
}

/// Every file in the config folder with what is in it.
fn config(bench: &Bench) -> BTreeMap<String, String> {
    let files = fs::read_dir(&bench.config).unwrap().map(|entry| entry.unwrap().path());
    files
        .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), fs::read_to_string(&path).unwrap()))
        .collect()
}

#[test]
fn the_button_turns_it_on_and_the_tray_shows_it_fox208_ac3() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    assert!(!ticked(&rt), "off when the app starts");
    assert_text(&rt, "click-through", "穿透");

    click(&mut rt, "click-through");
    assert!(ticked(&rt), "the tray's 穿透 is ticked");
    assert_eq!(controls(&rt), Vec::<&str>::new(), "and it is on in the window");
}

#[test]
fn the_tray_turns_it_off_and_the_controls_work_again_fox208_ac4() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    click(&mut rt, "click-through");
    assert!(ticked(&rt));

    pick(&mut rt, "click-through");
    assert!(!ticked(&rt));
    assert_all_controls(&rt);

    click(&mut rt, "toggle-person");
    assert!(!shown(&rt, "col-person"), "the column's button works");
    click(&mut rt, "toggle-person");
    assert!(shown(&rt, "col-person"));
    let on_top = checked(&rt, "on-top");
    click(&mut rt, "on-top");
    assert_eq!(checked(&rt, "on-top"), !on_top, "最上層 works");
    click(&mut rt, "click-through");
    assert!(ticked(&rt), "and so does 穿透 itself");
}

#[test]
fn the_tray_can_turn_it_on_too_fox208_ac3_fox208_ac4() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    pick(&mut rt, "click-through");
    assert!(ticked(&rt));
    assert_eq!(controls(&rt), Vec::<&str>::new());
    pick(&mut rt, "click-through");
    assert!(!ticked(&rt));
    assert_all_controls(&rt);
}

/// 結束 is the only way to end the app while clicks pass through.
#[test]
fn the_tray_can_end_the_app_while_it_is_on_fox208_ac4() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    click(&mut rt, "click-through");
    let quit = menu(&rt).into_iter().any(
        |item| matches!(item, TrayItem::Action { id, label, enabled } if id == "quit" && label == "結束" && enabled),
    );
    assert!(quit, "結束 is in the tray: {:?}", menu(&rt));

    rt.update(|state, tx| eql_dps::tray::pick(state, tx, "quit"));
    rt.frame(0.0);
    // `Quit` would skip `on_close`, which stops the translation server.
    assert_eq!(rt.take_shell_request(), Some(Shell::Close));
    rt.request_close();
    assert!(rt.window_closed());
}

#[test]
fn only_the_controls_go_away_fox208_ac7() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &fight(10, "Alpha", 1000));
    bench.append("Rowan", &fight(30, "Beta", 2468));
    let ids = mirror.read(2);
    for id in &ids {
        wait_fight(&mut rt, *id);
    }
    click(&mut rt, &format!("fight-{}", ids[1]));
    // Past the few seconds a fight is marked as going on, so nothing but the clock changes.
    pass(&mut rt, 6);
    ready(&mut rt);
    assert_all_controls(&rt);
    let before = COLUMNS.map(|key| text(&rt, key));
    // The list of fights shows damage per second, over 4 seconds.
    for ((key, words), number) in COLUMNS.iter().zip(&before).zip([617, 2468, 2468]) {
        assert!(has_number(words, number), "{key} shows {number}: {words:?}");
    }

    click(&mut rt, "click-through");
    pass(&mut rt, 2);
    assert_eq!(controls(&rt), Vec::<&str>::new(), "every control is gone");
    assert_eq!(COLUMNS.map(|key| text(&rt, key)), before, "the columns say the same");
    assert_text(&rt, "status-character", "Rowan");
    assert_text(&rt, "map-button", HATE);
    let stay = text(&rt, "map-button");
    let time = stay.split(|c: char| !c.is_ascii_digit() && c != ':').any(|part| part.split(':').count() == 3);
    assert!(time, "the time spent there: {stay:?}");

    // The numbers keep up with the log.
    bench.append("Rowan", &fight(60, "Gamma", 3600));
    let ids = mirror.read(3);
    wait_fight(&mut rt, ids[2]);
    assert_number(&rt, &format!("fight-{}", ids[2]), 900);
}

#[test]
fn it_is_off_after_a_restart_and_not_written_down_fox208_ac9() {
    let bench = Bench::new();
    let (mut rt, _) = bench.following_rowan(HATE);
    ready(&mut rt);
    // Make the app write its settings, so there is something to compare.
    click(&mut rt, "toggle-lists");
    click(&mut rt, "toggle-lists");
    click(&mut rt, "on-top");
    pass(&mut rt, 3);
    let before = config(&bench);
    assert!(before.contains_key("look.json") && before.contains_key("always-on-top.txt"), "{before:?}");

    click(&mut rt, "click-through");
    assert!(ticked(&rt));
    pass(&mut rt, 3);
    rt.request_close();
    drop(rt);
    assert_eq!(config(&bench), before, "turning it on writes nothing");

    let mut rt = bench.open();
    ready(&mut rt);
    assert!(!ticked(&rt), "off again");
    assert_all_controls(&rt);
}
