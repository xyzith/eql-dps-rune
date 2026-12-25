//! FOX-212: one size for everything in the window, set from the status bar and kept.
//!
//! Units: with `Cx::zoom`, `rt.find`, `elements()` rects and pointer input are all in the view's own
//! points, which get larger with the zoom. A label that grows from 12 to 13 pixels keeps the same
//! `rect`. So everything measured here is turned into window points (`on_window`), and text is
//! measured from the glyphs sent to the GPU (`instances()`, in device pixels; the scale is 1 here).

mod common;

use common::*;
use rune::render::Kind;
use rune::ElementInfo;
use serde_json::Value;

const SMALLER: &str = "A\u{2212}";
const LARGER: &str = "A+";
const COLUMNS: [&str; 3] = ["col-fights", "col-lists", "col-person"];
/// Long names, so that a pixel of rounding is little of their width.
const WHO: &str = "Bartholomewson";
const MOB: &str = "an enormous plains wanderer";

fn open(bench: &Bench) -> Rt {
    let mut rt = bench.open();
    wait_until(&mut rt, "the window", |rt| shown(rt, "status") && COLUMNS.iter().all(|key| shown(rt, key)));
    settle(&mut rt);
    rt
}

fn reopen(bench: &Bench, mut rt: Rt) -> Rt {
    pass(&mut rt, 3);
    drop(rt);
    open(bench)
}

fn settle(rt: &mut Rt) {
    rt.settle_all();
    rt.frame(0.0);
}

/// View points as window points.
fn on_window(rt: &Rt, rect: [f32; 4]) -> [f32; 4] {
    rect.map(|v| v * rt.zoom())
}

/// `[x, y, w, h]` of the element in window points.
fn place(rt: &Rt, key: &str) -> [f32; 4] {
    on_window(rt, rect(rt, key))
}

fn pointer_move(rt: &mut Rt, x: f32, y: f32) {
    let k = rt.zoom();
    rt.pointer_move(x / k, y / k);
}

fn pointer_down(rt: &mut Rt, x: f32, y: f32) {
    let k = rt.zoom();
    rt.pointer_down(x / k, y / k);
}

fn pointer_up(rt: &mut Rt, x: f32, y: f32) {
    let k = rt.zoom();
    rt.pointer_up(x / k, y / k);
}

fn centre([x, y, w, h]: [f32; 4]) -> (f32, f32) {
    (x + w / 2.0, y + h / 2.0)
}

/// The text of a size control in the status bar. `disabled` on it covers the button around it.
#[track_caller]
fn control(rt: &Rt, words: &str) -> ElementInfo {
    let found = inside(rt, "status").into_iter().find(|e| e.text.as_deref().map(str::trim) == Some(words));
    found.unwrap_or_else(|| panic!("no {words:?} in the status bar, it shows {:?}", text(rt, "status")))
}

/// The percentage between the two buttons; the opacity has one too, elsewhere.
#[track_caller]
fn percentage(rt: &Rt) -> ElementInfo {
    let (left, right) = (control(rt, SMALLER).rect, control(rt, LARGER).rect);
    let between = |e: &ElementInfo| {
        let (x, y) = centre(e.rect);
        x > left[0] + left[2] && x < right[0] && y > left[1] - 4.0 && y < left[1] + left[3] + 4.0
    };
    let percent = |e: &ElementInfo| e.text.as_deref().is_some_and(|text| text.trim().ends_with('%'));
    let found = inside(rt, "status").into_iter().find(|e| percent(e) && between(e));
    found.unwrap_or_else(|| panic!("no percentage between {SMALLER} and {LARGER}: {:?}", text(rt, "status")))
}

#[track_caller]
fn assert_size(rt: &Rt, percent: u32) {
    let shown = percentage(rt).text.unwrap_or_default();
    assert_eq!(shown.trim(), format!("{percent}%"), "the size in the status bar");
}

/// A real click in the middle of it, whether it is enabled or not.
fn press(rt: &mut Rt, target: ElementInfo) {
    let (x, y) = centre(target.rect);
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    // Off the button, so that no tooltip covers the text that is measured.
    pointer_move(rt, WINDOW.0 / 2.0, WINDOW.1 - 40.0);
    apart(rt);
}

#[track_caller]
fn step(rt: &mut Rt, words: &str, times: usize) {
    for _ in 0..times {
        let button = control(rt, words);
        press(rt, button);
    }
}

/// Width in window pixels of the glyphs painted for `words` inside the element.
#[track_caller]
fn painted_width(rt: &Rt, key: &str, words: &str) -> f32 {
    let found = inside(rt, key).into_iter().find(|e| e.text.as_deref().is_some_and(|text| text.contains(words)));
    let found = found.unwrap_or_else(|| panic!("{key} should show {words:?}, it shows {:?}", text(rt, key)));
    assert!(!found.text_cut, "fixture: {words:?} in {key} fits");
    let [x, y, w, h] = on_window(rt, found.rect);
    let glyphs = rt.instances().iter().filter(|i| i.kind() == Some(Kind::Glyph)).map(|i| i.rect).filter(|glyph| {
        let (cx, cy) = centre(*glyph);
        cx >= x && cx <= x + w && cy >= y && cy <= y + h
    });
    let (left, right) = glyphs.fold((f32::MAX, f32::MIN), |(l, r), g| (l.min(g[0]), r.max(g[0] + g[2])));
    assert!(right > left, "{words:?} in {key} is painted");
    right - left
}

/// One long text of the status bar and of each column.
const TEXTS: [(&str, &str); 4] = [("status", WHO), ("col-fights", MOB), ("lists-title", MOB), ("person-name", WHO)];

#[track_caller]
fn text_widths(rt: &Rt) -> [f32; 4] {
    TEXTS.map(|(key, words)| painted_width(rt, key, words))
}

#[track_caller]
fn assert_grown(before: [f32; 4], after: [f32; 4], ratio: f32) {
    for (i, (key, words)) in TEXTS.into_iter().enumerate() {
        let got = after[i] / before[i];
        let slack = 0.01 + 1.5 / before[i];
        assert!((got - ratio).abs() <= slack, "{words:?} in {key} is {got:.3} times as wide, expected {ratio:.3}");
    }
}

/// A fight with its person picked, so that all three columns have text.
fn with_a_fight(bench: &Bench) -> Rt {
    bench.append(WHO, &[enter(0, HATE)]);
    bench.remember(WHO);
    let mut mirror = Mirror::new(&bench.log(WHO));
    let mut rt = open(bench);
    wait_text(&mut rt, "status-character", WHO);
    bench.append(WHO, &fight(10, MOB, 400));
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);
    click(&mut rt, &format!("fight-{id}"));
    wait_until(&mut rt, "the damage", |rt| !keys(rt, "damage-").is_empty());
    let you = keys(&rt, "damage-").remove(0);
    if !text(&rt, "person-name").contains(WHO) {
        click(&mut rt, &format!("damage-{you}"));
    }
    wait_text(&mut rt, "person-name", WHO);
    settle(&mut rt);
    rt
}

fn look(bench: &Bench) -> Value {
    serde_json::from_str(&bench.setting("look.json")).expect("look.json")
}

#[test]
fn the_first_start_is_at_120_percent_fox212_ac1() {
    let bench = Bench::new();
    let mut rt = with_a_fight(&bench);
    // Pixels per em of a fight's name: the kit's own size, times 1.2.
    let name = inside(&rt, "col-fights").into_iter().find(|e| e.text.as_deref() == Some(MOB)).expect("the fight");
    let plain = rune_kit::Kit::neutral(true).ty.text_small.size;
    let drawn = name.text_style.expect("a text style").size * rt.zoom();
    assert!((drawn - plain * 1.2).abs() < 0.05, "a fight's name is drawn at {drawn}px, expected {}px", plain * 1.2);
    assert_size(&rt, 120);

    let at_120 = text_widths(&rt);
    step(&mut rt, SMALLER, 2);
    assert_size(&rt, 100);
    assert_grown(text_widths(&rt), at_120, 1.2);
}

#[test]
fn a_look_file_without_a_size_means_120_percent_fox212_ac1() {
    let bench = Bench::new();
    // As the version before this one wrote it.
    let old = r#"{"opacity":40,"columns":{"fights":{"on":true,"weight":18.0},"lists":{"on":true,"weight":24.0},"person":{"on":true,"weight":32.0},"chat":{"on":true,"weight":26.0}}}"#;
    std::fs::write(bench.config.join("look.json"), old).unwrap();
    let rt = open(&bench);
    assert_text(&rt, "status", "40%");
    assert_size(&rt, 120);
    assert!((rt.zoom() - 1.2).abs() < 0.001, "drawn at {}", rt.zoom());
}

#[test]
fn one_press_on_larger_grows_all_text_alike_fox212_ac2() {
    let bench = Bench::new();
    let mut rt = with_a_fight(&bench);
    assert_size(&rt, 120);
    let before = text_widths(&rt);
    let button = place(&rt, "open-log");
    step(&mut rt, LARGER, 1);
    assert_size(&rt, 130);
    assert_grown(before, text_widths(&rt), 13.0 / 12.0);
    // The controls grow with their text.
    let grown = place(&rt, "open-log");
    for side in [2, 3] {
        let want = button[side] * 13.0 / 12.0;
        assert!((grown[side] - want).abs() <= 1.5, "選 log was {button:?}, is {grown:?}");
    }
}

/// Presses again and again on the same spot of the screen, as one does without looking.
fn hammered(words: &str, start: u32, other: &str) -> Vec<f32> {
    let bench = Bench::new();
    let mut rt = open(&bench);
    step(&mut rt, other, (start.abs_diff(120) / 10) as usize);
    assert_size(&rt, start);
    let others = text(&rt, "status").replace(&format!("{start}%"), "");
    let (x, y) = centre(on_window(&rt, control(&rt, words).rect));
    let mut sizes = vec![rt.zoom()];
    for _ in 0..12 {
        pointer_move(&mut rt, x, y);
        rt.frame(0.0);
        pointer_down(&mut rt, x, y);
        rt.frame(1.0 / 60.0);
        pointer_up(&mut rt, x, y);
        apart(&mut rt);
        sizes.push(rt.zoom());
    }
    let percent = format!("{}%", (rt.zoom() * 100.0).round());
    assert_eq!(text(&rt, "status").replace(&percent, ""), others, "nothing else was pressed");
    assert!(COLUMNS.iter().all(|key| shown(&rt, key)), "no column was hidden");
    sizes
}

#[test]
fn presses_on_one_spot_of_larger_never_reset_the_size_fox212_ac2() {
    for start in [120, 80] {
        let sizes = hammered(LARGER, start, SMALLER);
        assert!(sizes.windows(2).all(|two| two[1] >= two[0]), "from {start}%: {sizes:?}");
        assert!(sizes[3] > sizes[2] && sizes[2] > sizes[1], "the first presses all count: {sizes:?}");
    }
}

#[test]
fn presses_on_one_spot_of_smaller_never_reset_the_size_fox212_ac2() {
    let sizes = hammered(SMALLER, 200, LARGER);
    assert!(sizes.windows(2).all(|two| two[1] <= two[0]), "from 200%: {sizes:?}");
    assert!(sizes[3] < sizes[2] && sizes[2] < sizes[1], "the first presses all count: {sizes:?}");
}

#[test]
fn the_size_is_kept_when_the_app_is_opened_again_fox212_ac3() {
    let bench = Bench::new();
    let mut rt = open(&bench);
    for (words, times, percent) in [(LARGER, 3, 150), (SMALLER, 6, 90)] {
        step(&mut rt, words, times);
        assert_size(&rt, percent);
        let before = painted_width(&rt, "status", "不透明度");
        rt = reopen(&bench, rt);
        assert_size(&rt, percent);
        let after = painted_width(&rt, "status", "不透明度");
        assert!((after - before).abs() <= 1.0, "at {percent}% text was {before}px wide, after a restart {after}px");
    }
}

#[test]
fn a_press_on_the_percentage_goes_back_to_120_fox212_ac4() {
    let bench = Bench::new();
    let mut rt = with_a_fight(&bench);
    let before = text_widths(&rt);
    for (words, times, percent) in [(LARGER, 3, 150), (SMALLER, 3, 90)] {
        step(&mut rt, words, times);
        assert_size(&rt, percent);
        let middle = percentage(&rt);
        press(&mut rt, middle);
        assert_size(&rt, 120);
        assert_grown(before, text_widths(&rt), 1.0);
    }
    let rt = reopen(&bench, rt);
    assert_size(&rt, 120);
}

/// Steps from 120% to `end`, then presses the button that has nowhere left to go.
fn stops_at(words: &str, other: &str, sizes: &[u32]) {
    let bench = Bench::new();
    let mut rt = open(&bench);
    for &percent in sizes {
        assert!(!control(&rt, words).disabled, "{words} can be pressed before {percent}%");
        step(&mut rt, words, 1);
        assert_size(&rt, percent);
    }
    let end = *sizes.last().unwrap();
    assert!(control(&rt, words).disabled, "{words} is disabled at {end}%");
    assert!(!control(&rt, other).disabled, "{other} still works at {end}%");
    let before = painted_width(&rt, "status", "不透明度");
    step(&mut rt, words, 2);
    assert_size(&rt, end);
    assert_eq!(painted_width(&rt, "status", "不透明度"), before, "the text stays as it is at {end}%");

    let mut rt = reopen(&bench, rt);
    assert_size(&rt, end);
    assert!(control(&rt, words).disabled, "{words} is still disabled after a restart");
    step(&mut rt, other, 1);
    assert_size(&rt, if words == LARGER { end - 10 } else { end + 10 });
    assert!(!control(&rt, words).disabled, "{words} works again");
}

#[test]
fn larger_stops_at_200_percent_fox212_ac5() {
    stops_at(LARGER, SMALLER, &[130, 140, 150, 160, 170, 180, 190, 200]);
}

#[test]
fn smaller_stops_at_80_percent_fox212_ac5() {
    stops_at(SMALLER, LARGER, &[110, 100, 90, 80]);
}

#[test]
fn a_saved_size_out_of_range_becomes_the_nearest_end_fox212_ac5() {
    let bench = Bench::new();
    let mut rt = open(&bench);
    step(&mut rt, LARGER, 1);
    pass(&mut rt, 2);
    let before = look(&bench);
    step(&mut rt, LARGER, 1);
    pass(&mut rt, 2);
    drop(rt);
    let saved = look(&bench);
    // Whatever the size is called: it is the one value that changed.
    let changed: Vec<&String> =
        saved.as_object().unwrap().iter().filter(|(name, value)| before.get(name.as_str()) != Some(*value)).map(|(name, _)| name).collect();
    let [name] = changed[..] else { panic!("one value of look.json is the size, these changed: {changed:?}") };
    // Too large and too small, as a percentage or as a factor.
    let (large, small) = if saved[name].is_u64() { (Value::from(201), Value::from(1)) } else { (900.0.into(), 0.01.into()) };
    for (value, percent, stuck) in [(large, 200, LARGER), (small, 80, SMALLER)] {
        let mut broken = saved.clone();
        broken[name] = value;
        std::fs::write(bench.config.join("look.json"), broken.to_string()).unwrap();
        let rt = open(&bench);
        assert_size(&rt, percent);
        assert!(control(&rt, stuck).disabled, "{stuck} is disabled at {percent}%");
    }
}

/// Left edge and width of each column in window points.
fn columns(rt: &Rt) -> [[f32; 2]; 3] {
    COLUMNS.map(|key| {
        let [x, _, w, _] = place(rt, key);
        [x, w]
    })
}

#[test]
fn columns_keep_their_shares_and_fill_the_window_at_150_percent_fox212_ac6() {
    let bench = Bench::new();
    let mut rt = open(&bench);
    let shares = |rt: &Rt| {
        let widths = columns(rt).map(|[_, w]| w);
        let all: f32 = widths.iter().sum();
        widths.map(|w| w / all)
    };
    let before = shares(&rt);
    for (share, weight) in before.into_iter().zip([18.0, 24.0, 32.0]) {
        assert!((share - weight / 74.0).abs() < 0.015, "the default shares: {before:?}");
    }
    step(&mut rt, LARGER, 3);
    assert_size(&rt, 150);
    pass(&mut rt, 2);

    assert_eq!(rt.window_viewport(), WINDOW, "the window keeps its size");
    let root = place(&rt, "root");
    assert!((root[2] - WINDOW.0).abs() < 1.0 && (root[3] - WINDOW.1).abs() < 1.0, "the view fills it: {root:?}");
    let after = shares(&rt);
    for (was, is) in before.into_iter().zip(after) {
        assert!((was - is).abs() < 0.01, "shares were {before:?}, are {after:?}");
    }
    let [first, _, last] = columns(&rt);
    let right = last[0] + last[1];
    assert!(first[0].abs() < 1.0, "the first column starts at {}", first[0]);
    // The strip that resizes the window is right of the last column.
    assert!(right <= WINDOW.0 + 0.5 && right > WINDOW.0 - 12.0, "the last column ends at {right}");
}

#[test]
fn a_splitter_follows_the_pointer_at_150_percent_fox212_ac7() {
    let bench = Bench::new();
    let mut rt = open(&bench);
    step(&mut rt, LARGER, 3);
    assert_size(&rt, 150);
    let near = |got: f32, want: f32, what: &str| assert!((got - want).abs() <= 2.0, "{what}: {got}, expected about {want}");

    for travel in [90.0, -60.0] {
        let before = columns(&rt);
        let (x, y) = centre(place(&rt, "split-fights-lists"));
        pointer_move(&mut rt, x, y);
        rt.frame(0.0);
        pointer_down(&mut rt, x, y);
        rt.frame(1.0 / 60.0);
        for part in 1..=6 {
            let to = x + travel * part as f32 / 6.0;
            pointer_move(&mut rt, to, y);
            rt.frame(1.0 / 60.0);
            near(centre(place(&rt, "split-fights-lists")).0, to, "the splitter under the pointer");
        }
        pointer_up(&mut rt, x + travel, y);
        apart(&mut rt);
        let after = columns(&rt);
        near(after[0][1], before[0][1] + travel, "the fights' width");
        near(after[1][1], before[1][1] - travel, "the lists' width");
        near(after[2][0], before[2][0], "the person column's left edge");
        near(after[2][1], before[2][1], "the person column's width");
    }
    assert_size(&rt, 150);
}

#[test]
fn the_window_opens_at_1320_by_864_fox212_ac8() {
    let bench = Bench::new();
    let options = eql_dps::Options { config_dir: bench.config.clone(), log_dir: bench.logs.clone() };
    let app = eql_dps::app_with(options);
    assert_eq!(app.spec.size, WINDOW, "the size asked for, in logical points");
}
