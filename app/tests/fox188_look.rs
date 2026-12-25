//! FOX-188: columns, opacity and always-on-top, and that they survive a restart.

mod common;

use common::*;

const COLUMNS: [&str; 3] = ["col-fights", "col-lists", "col-person"];
const MIN: f32 = 140.0;

fn widths(rt: &Rt) -> [f32; 3] {
    COLUMNS.map(|key| rect(rt, key)[2])
}

#[track_caller]
fn assert_near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() <= 1.5, "{what}: {got}, expected about {want}");
}

/// Three columns at 18 / 24 / 32. The window is 1100 of the view's points wide at the default 120%.
#[track_caller]
fn assert_default_widths(rt: &Rt) {
    let [fights, lists, person] = widths(rt);
    let all = fights + lists + person;
    assert!(all > 900.0, "the columns fill the window, they take {all}");
    for (width, weight) in [(fights, 18.0), (lists, 24.0), (person, 32.0)] {
        let share = width / all;
        assert!((share - weight / 74.0).abs() < 0.015, "18 / 24 / 32 by default: {fights} {lists} {person}");
    }
}

fn ready(rt: &mut Rt) {
    wait_until(rt, "the three columns", |rt| COLUMNS.iter().all(|key| shown(rt, key)));
    settle(rt);
}

fn settle(rt: &mut Rt) {
    rt.settle_all();
    rt.frame(0.0);
}

fn drag(rt: &mut Rt, key: &str, dx: f32) {
    settle(rt);
    let [x, y, w, h] = rect(rt, key);
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    for step in 1..=8 {
        rt.pointer_move(x + dx * step as f32 / 8.0, y);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + dx, y);
    // Also keeps two drags from being a double click.
    for _ in 0..4 {
        rt.frame(0.2);
    }
    settle(rt);
}

/// Closes the app and starts it again on the same settings.
fn reopen(bench: &Bench, mut rt: Rt) -> Rt {
    pass(&mut rt, 3);
    drop(rt);
    bench.open()
}

#[test]
fn splitter_moves_only_its_neighbours_and_is_kept_fox188_ac10() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    let before = widths(&rt);

    drag(&mut rt, "split-fights-lists", 60.0);
    let after = widths(&rt);
    assert_near(after[0], before[0] + 60.0, "fights follows the pointer");
    assert_near(after[1], before[1] - 60.0, "lists gives the room");
    assert_near(after[2], before[2], "person stays");

    drag(&mut rt, "split-lists-person", 2000.0);
    let far = widths(&rt);
    assert_near(far[0], after[0], "fights stays");
    assert_near(far[2], MIN, "person stops at the minimum");
    assert!(far[2] >= MIN - 0.5);
    assert_near(far[1] + far[2], after[1] + after[2], "lists takes the rest");

    drag(&mut rt, "split-fights-lists", -2000.0);
    let far = widths(&rt);
    assert_near(far[0], MIN, "fights stops at the minimum");
    assert!(far[0] >= MIN - 0.5);
    assert_near(far[2], MIN, "person stays");

    drag(&mut rt, "split-lists-person", -300.0);
    drag(&mut rt, "split-fights-lists", 50.0);
    click(&mut rt, "toggle-person");
    assert!(!shown(&rt, "col-person"));
    assert!(!shown(&rt, "split-lists-person"));
    let two = [rect(&rt, "col-fights")[2], rect(&rt, "col-lists")[2]];
    assert!(two[0] / two[1] < 0.7, "the widths differ from the defaults: {two:?}");

    let mut rt = reopen(&bench, rt);
    wait_until(&mut rt, "the columns", |rt| shown(rt, "col-fights") && shown(rt, "col-lists"));
    settle(&mut rt);
    assert!(!shown(&rt, "col-person"), "person is still closed");
    assert_near(rect(&rt, "col-fights")[2], two[0], "fights after a restart");
    assert_near(rect(&rt, "col-lists")[2], two[1], "lists after a restart");
}

#[test]
fn double_click_on_a_splitter_restores_widths_fox188_ac10() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    assert_default_widths(&rt);
    drag(&mut rt, "split-fights-lists", 80.0);
    drag(&mut rt, "split-lists-person", -60.0);

    let [x, y, w, h] = rect(&rt, "split-fights-lists");
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    // A hand is never quite still: the second click slips by a pixel.
    for slip in [0.0, 1.0] {
        rt.pointer_down(x, y);
        rt.frame(0.02);
        rt.pointer_move(x + slip, y);
        rt.pointer_up(x + slip, y);
        rt.frame(0.02);
    }
    settle(&mut rt);
    assert_default_widths(&rt);
}

#[test]
fn the_last_column_stays_fox188_ac11() {
    for last in 0..3 {
        let bench = Bench::new();
        let mut rt = bench.open();
        ready(&mut rt);
        let toggle = |i: usize| COLUMNS[i].replace("col-", "toggle-");
        for other in (0..3).filter(|&i| i != last) {
            click(&mut rt, &toggle(other));
            assert!(!shown(&rt, COLUMNS[other]), "{} closes", COLUMNS[other]);
        }
        click(&mut rt, &toggle(last));
        assert!(shown(&rt, COLUMNS[last]), "{} is the only one left", COLUMNS[last]);
        assert!(rect(&rt, COLUMNS[last])[2] > 900.0, "and fills the window");
    }
}

/// The slider's value as a screen reader gets it, and the alpha of the window's background.
fn opacity(rt: &Rt) -> Option<(f64, f32)> {
    let slider = find_node(&rt.accessibility_json(), &|node| {
        node.get("role").and_then(|role| role.as_str()) == Some("slider")
    })?;
    let value = slider.get("range")?.as_array()?.first()?.as_f64()?;
    let root = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("root"))?;
    Some((value, root.fill.a))
}

fn wait_opacity(rt: &mut Rt, percent: f64) {
    wait_until(rt, &format!("opacity {percent}%"), |rt| {
        opacity(rt).is_some_and(|(value, alpha)| {
            value == percent && (f64::from(alpha) - percent / 100.0).abs() < 0.01
        })
    });
}

fn on_top(rt: &Rt) -> Option<bool> {
    let node = a11y(rt, "on-top")?;
    if has_state(&node, "checked") {
        return Some(true);
    }
    has_state(&node, "unchecked").then_some(false)
}

fn press(rt: &mut Rt, key: rune::Key, times: usize) {
    for _ in 0..times {
        rt.key(key.clone().into());
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn opacity_and_on_top_are_kept_fox188_ac12() {
    let bench = Bench::new();
    let mut rt = bench.open();
    wait_opacity(&mut rt, 82.0);
    assert_eq!(on_top(&rt), Some(true), "on top by default");

    // A click focuses the slider wherever it lands; the arrows then set the value.
    click(&mut rt, "opacity");
    press(&mut rt, rune::Key::Left, 101);
    wait_opacity(&mut rt, 0.0);
    press(&mut rt, rune::Key::Right, 40);
    wait_opacity(&mut rt, 40.0);
    click(&mut rt, "on-top");
    assert_eq!(on_top(&rt), Some(false));

    let mut rt = reopen(&bench, rt);
    wait_opacity(&mut rt, 40.0);
    assert_eq!(on_top(&rt), Some(false), "still off after a restart");
    assert_eq!(bench.setting("always-on-top.txt"), "0");
}

#[test]
fn broken_look_file_means_defaults_fox188_ac12() {
    let bench = Bench::new();
    std::fs::write(bench.config.join("look.json"), "{\"opacity\": ").unwrap();
    let mut rt = bench.open();
    wait_opacity(&mut rt, 82.0);
    ready(&mut rt);
    assert_default_widths(&rt);
}
