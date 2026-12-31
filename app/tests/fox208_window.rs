//! FOX-208: a window without a frame: moving, resizing and closing it, and a background that can go
//! all the way to clear.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::*;
use rune::{PaintCommand, ResizeEdge, Shell, TitlebarAction};

/// The window `Bench::open` makes, in the points of the view at its default 120%.
const SIZE: (f32, f32) = (1100.0, 720.0);
/// Everything in the status bar that does something when pressed.
const PRESSABLE: [&str; 12] = [
    "map-button",
    "toggle-fights",
    "toggle-lists",
    "toggle-person",
    "on-top",
    "opacity",
    "log-select-trigger",
    "open-log",
    "click-through",
    "minimize",
    "maximize",
    "close",
];

fn settle(rt: &mut Rt) {
    rt.settle_all();
    rt.frame(0.0);
}

fn ready(rt: &mut Rt) {
    wait_until(rt, "the window", |rt| shown(rt, "status") && shown(rt, "col-person"));
    settle(rt);
}

/// Presses at `(x, y)`, moves 10px, and says what that asked of the window. Nothing gets clicked:
/// the pointer is let go far from where it was pressed.
fn press_and_move(rt: &mut Rt, x: f32, y: f32) -> (Option<TitlebarAction>, Option<ResizeEdge>) {
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.pointer_down(x, y);
    let mut moved = rt.take_titlebar_action();
    let resized = rt.take_resize_action();
    rt.pointer_move(x + 10.0, y);
    moved = moved.or(rt.take_titlebar_action());
    let resized = resized.or(rt.take_resize_action());
    rt.pointer_move(SIZE.0 / 2.0, SIZE.1 - 60.0);
    rt.pointer_up(SIZE.0 / 2.0, SIZE.1 - 60.0);
    // Long enough that the next press is not a double click.
    for _ in 0..4 {
        rt.frame(0.2);
    }
    settle(rt);
    (moved, resized)
}

/// Points of the status bar with no text and no control on or near them, away from the window's edges.
fn blank_points(rt: &Rt) -> Vec<(f32, f32)> {
    let all = rt.elements();
    let status = all.iter().position(|e| !e.exiting && e.key.as_deref() == Some("status")).expect("a status bar");
    let inside = |mut i: usize| loop {
        match all[i].parent {
            Some(parent) if parent == status => return true,
            Some(parent) => i = parent,
            None => return false,
        }
    };
    let taken: Vec<[f32; 4]> = (0..all.len())
        .filter(|&i| inside(i) && (all[i].text.is_some() || all[i].focusable || all[i].key.is_some()))
        .map(|i| all[i].rect)
        .collect();
    let [left, top, w, h] = all[status].rect;
    let mut points = Vec::new();
    let mut y = top + 1.0;
    while y < top + h - 1.0 {
        let mut x = left + 20.0;
        while x < left + w - 20.0 {
            let near = |r: &[f32; 4]| {
                x > r[0] - 15.0 && x < r[0] + r[2] + 15.0 && y > r[1] - 4.0 && y < r[1] + r[3] + 4.0
            };
            if y >= 12.0 && !taken.iter().any(near) {
                points.push((x, y));
            }
            x += 10.0;
        }
        y += 3.0;
    }
    points
}

#[test]
fn a_press_on_a_blank_part_of_the_status_bar_moves_the_window_fox208_ac5() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    let points = blank_points(&rt);
    assert!(!points.is_empty(), "the status bar has a blank part");
    for &(x, y) in points.iter().step_by((points.len() / 12).max(1)) {
        let asked = press_and_move(&mut rt, x, y);
        assert_eq!(asked, (Some(TitlebarAction::Drag), None), "pressed at {x},{y}");
    }
}

#[test]
fn a_press_on_a_status_bar_control_does_not_move_the_window_fox208_ac5() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    let blank = blank_points(&rt);
    let (x, y) = blank[blank.len() / 2];
    assert_eq!(press_and_move(&mut rt, x, y).0, Some(TitlebarAction::Drag), "the bar itself moves the window");
    for key in PRESSABLE {
        assert!(shown(&rt, key), "{key} is in the status bar");
        let [x, y, w, h] = rect(&rt, key);
        let asked = press_and_move(&mut rt, x + w / 2.0, y + h / 2.0);
        assert_eq!(asked, (None, None), "pressed {key}");
    }
}

#[test]
fn a_press_on_an_edge_or_corner_resizes_that_way_fox208_ac5() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    let (w, h) = SIZE;
    let (near, right, bottom) = (2.0, w - 2.0, h - 2.0);
    let places = [
        (w / 2.0, near, ResizeEdge::North),
        (w / 2.0, bottom, ResizeEdge::South),
        (near, h / 2.0, ResizeEdge::West),
        (right, h / 2.0, ResizeEdge::East),
        (near, near, ResizeEdge::NorthWest),
        (right, near, ResizeEdge::NorthEast),
        (near, bottom, ResizeEdge::SouthWest),
        (right, bottom, ResizeEdge::SouthEast),
    ];
    for (x, y, edge) in places {
        let asked = press_and_move(&mut rt, x, y);
        assert_eq!(asked, (None, Some(edge)), "pressed at {x},{y}");
    }
}

/// A translation server for the app to start and, when it closes, to stop. Returns its pid file.
fn chat_server(bench: &Bench) -> PathBuf {
    let dir = bench.empty_dir();
    let (server, pid) = (dir.join("server.sh"), dir.join("pid"));
    let script = format!("#!/bin/sh\necho $$ > {0}.new && mv {0}.new {0}\nexec sleep 60\n", pid.display());
    fs::write(&server, script).unwrap();
    fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let config = format!("server={}\ngguf=none.gguf\nport={port}\n", server.display());
    fs::write(bench.config.join("chat-engine.txt"), config).unwrap();
    pid
}

#[test]
fn the_close_button_ends_the_app_like_the_title_bar_did_fox208_ac6() {
    let bench = Bench::new();
    let pid_file = chat_server(&bench);
    let mut rt = bench.open();
    ready(&mut rt);
    wait_until(&mut rt, "the translation server", |_| pid_file.exists());
    let process = Path::new("/proc").join(fs::read_to_string(&pid_file).unwrap().trim());
    assert!(process.exists());

    let [x, _, w, _] = rect(&rt, "close");
    for key in PRESSABLE.into_iter().filter(|key| *key != "close") {
        let other = rect(&rt, key);
        assert!(x >= other[0] + other[2], "close is right of {key}");
    }
    assert!(x + w <= SIZE.0);

    click(&mut rt, "close");
    // `Quit` would end the app without running `on_close`; the title bar's X never did that.
    assert_eq!(rt.take_shell_request(), Some(Shell::Close));
    // What the desktop does with that request, as for the title bar's X.
    rt.request_close();
    assert!(rt.window_closed());
    assert!(!process.exists(), "closing stopped the translation server");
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

#[track_caller]
fn assert_clear(rt: &Rt) {
    let (value, alpha) = opacity(rt).expect("a slider and a background");
    assert_eq!(value, 0.0, "the slider's lowest");
    assert!(alpha.abs() < 0.001, "the background is clear, its alpha is {alpha}");
    assert_text(rt, "status", "0%");
}

/// How solid each text is drawn, and every group that fades what is in it.
fn drawn(rt: &mut Rt) -> (Vec<(String, f32)>, Vec<f32>) {
    let commands = rt.frame_snapshot(0.0).snapshot.commands;
    let (mut texts, mut fades) = (Vec::new(), Vec::new());
    for command in &commands {
        match command {
            PaintCommand::Text(run) => texts.push((run.display.to_string(), run.color.a)),
            PaintCommand::PushOpacityGroup(alpha) if *alpha < 1.0 => fades.push(*alpha),
            _ => {}
        }
    }
    (texts, fades)
}

#[track_caller]
fn assert_text_is_solid(rt: &mut Rt) {
    let (texts, fades) = drawn(rt);
    for want in [HATE, "Rowan", "Alpha", "1000"] {
        let alphas: Vec<f32> = texts.iter().filter(|(words, _)| words.contains(want)).map(|(_, a)| *a).collect();
        assert!(!alphas.is_empty(), "{want} is drawn; drawn: {texts:?}");
        assert!(alphas.iter().all(|a| *a == 1.0), "{want} is solid: {alphas:?}");
    }
    assert!(fades.is_empty(), "nothing is faded as a group: {fades:?}");
    for e in rt.elements().iter().filter(|e| !e.exiting && e.text.is_some()) {
        assert_eq!((e.opacity, e.layer_opacity), (1.0, 1.0), "{:?} is not faded", e.text);
    }
}

#[test]
fn the_background_goes_clear_and_the_text_stays_solid_fox208_ac8() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &fight(10, "Alpha", 1000));
    let ids = mirror.read(1);
    wait_fight(&mut rt, ids[0]);
    settle(&mut rt);
    assert_text_is_solid(&mut rt);

    // A click focuses the slider wherever it lands; the arrows then set the value.
    click(&mut rt, "opacity");
    for _ in 0..101 {
        rt.key(rune::Key::Left.into());
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert_clear(&rt);
    assert_text_is_solid(&mut rt);

    pass(&mut rt, 3);
    drop(rt);
    let mut rt = bench.open();
    wait_text(&mut rt, "status-path", "eqlog_Rowan_freeport.txt");
    // The fights of the last run are not kept: show one again.
    bench.append("Rowan", &fight(60, "Alpha", 1000));
    wait_until(&mut rt, "a fight", |rt| !listed_fights(rt).is_empty());
    settle(&mut rt);
    assert_clear(&rt);
    assert_text_is_solid(&mut rt);
    pass(&mut rt, 3);
    assert_clear(&rt);
}

#[test]
fn the_right_and_bottom_edges_leave_the_scroll_bars_alone_fox208_ac5() {
    let bench = Bench::new();
    let mut rt = bench.open();
    ready(&mut rt);
    let [x, _, w, _] = rect(&rt, "col-person");
    let strip = rect(&rt, "resize-e")[0];
    assert!(x + w <= strip, "the last column ends at {}, the strip starts at {strip}", x + w);
    let strip = rect(&rt, "resize-s")[1];
    for col in ["col-fights", "col-lists", "col-person"] {
        let [_, y, _, h] = rect(&rt, col);
        assert!(y + h <= strip, "{col} ends at {}, the strip starts at {strip}", y + h);
    }
}
