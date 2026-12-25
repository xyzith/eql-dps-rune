//! FOX-210: what is painted for text and buttons over the game, read from the glyphs and rects sent to the GPU.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

use common::*;
use rune::render::{Instance, Kind};
use rune::{Color, PaintCommand, PaintTextRun};
use serde_json::{json, Value};

const JOIN: &str = "anyone want to join us tonight?";
const JOIN_ZH: &str = "今晚有人要一起來嗎？";
/// The fake server has no answer for this one, so its row offers a retry.
const UNKNOWN: &str = "good job everyone";
const BRB_ZH: &str = "我馬上回來";
const BRB: &str = "be right back";
const PLACEHOLDER: &str = "打中文";
/// Alpha from which a rect can be seen.
const VISIBLE: f32 = 0.004;

/// A stand-in for llama-server on a free port. Lives until the test process ends.
fn fake_server(bench: &Bench) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || listener.incoming().flatten().for_each(|stream| drop(serve(stream))));
    std::fs::write(bench.config.join("chat-engine.txt"), format!("url=http://127.0.0.1:{port}\nmodel=fake-model\n")).unwrap();
}

fn serve(mut stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        if header.trim().is_empty() {
            break;
        }
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let asked = body["messages"].as_array().and_then(|all| all.last()).and_then(|last| last["content"].as_str());
    let (status, reply) = match asked {
        Some(JOIN) => ("200 OK", answer(JOIN_ZH)),
        Some(BRB_ZH) => ("200 OK", answer(BRB)),
        _ => ("500 Internal Server Error", "model crashed".to_string()),
    };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len())
}

fn answer(words: &str) -> String {
    json!({"choices": [{"message": {"role": "assistant", "content": words}}]}).to_string()
}

fn guild(sec: u32, who: &str, words: &str) -> String {
    at(sec, &format!("{who} tells the guild, '{words}'"))
}

/// Chat with a translated line, a failed one, and an English line ready to copy.
fn chatting(bench: &Bench) -> Rt {
    fake_server(bench);
    let (mut rt, _) = bench.following_rowan(HATE);
    wait_text(&mut rt, "chat-engine", "翻譯就緒");
    bench.append("Rowan", &[guild(5, "Mirel", JOIN), guild(6, "Tamsin", UNKNOWN)]);
    wait_text(&mut rt, "col-chat", JOIN_ZH);
    wait_text(&mut rt, "col-chat", "重試");
    say(&mut rt, BRB_ZH);
    click(&mut rt, "chat-send");
    wait_text(&mut rt, "chat-result", BRB);
    wait_until(&mut rt, "the copy button", |rt| shown(rt, "chat-copy"));
    rest(&mut rt);
    rt
}

fn say(rt: &mut Rt, words: &str) {
    click(rt, "chat-say");
    rt.key(rune::Key::Text(words.into()).into());
    rt.frame(1.0 / 60.0);
}

/// Takes the pointer off every control and lets hover and tooltips fade.
fn rest(rt: &mut Rt) {
    let [x, y, w, h] = rect(rt, "col-lists");
    rt.pointer_move(x + w / 2.0, y + h - 4.0);
    pass(rt, 2);
    rt.settle_all();
    rt.frame(0.0);
}

/// What a click on the tray does.
fn pick_click_through(rt: &mut Rt) {
    rt.update(|state, tx| eql_dps::tray::pick(state, tx, "click-through"));
    rest(rt);
}

fn set_opacity(rt: &mut Rt, percent: i32) {
    let shown = |rt: &Rt| {
        let slider = a11y(rt, "opacity").expect("the opacity slider");
        slider.get("range").and_then(|range| range.as_array()).unwrap()[0].as_f64().unwrap().round() as i32
    };
    // To the left end first, with a real drag.
    if percent == 0 {
        rt.settle_all();
        rt.frame(0.0);
        let [x, y, w, h] = rect(rt, "opacity");
        let y = y + h / 2.0;
        rt.pointer_move(x + w / 2.0, y);
        rt.pointer_down(x + w / 2.0, y);
        for step in 1..=8 {
            rt.pointer_move(x + w / 2.0 - (w / 2.0 + 20.0) * step as f32 / 8.0, y);
            rt.frame(1.0 / 60.0);
        }
        rt.pointer_up(x - 20.0, y);
        rt.frame(0.2);
    }
    for _ in shown(rt)..percent {
        rt.key(rune::Key::Right.into());
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(shown(rt), percent, "the slider");
    rest(rt);
}

/// One piece of text on screen and the glyphs painted for it.
struct Painted {
    /// Keys of its element and everything around it.
    keys: Vec<String>,
    run: PaintTextRun,
    words: String,
    /// Weakest alpha of its glyphs, in the colour of the text.
    ink: f32,
    /// Every glyph has a larger black one behind it.
    outlined: bool,
}

fn centre([x, y, w, h]: [f32; 4]) -> (f32, f32) {
    (x + w / 2.0, y + h / 2.0)
}

/// Alpha of a glyph in this colour, at whatever opacity.
fn ink_alpha(glyph: &Instance, color: Color) -> Option<f32> {
    let want = color.premul_srgb(1.0);
    let scale = glyph.fill[3] / want[3];
    let same = (0..3).all(|c| (glyph.fill[c] - want[c] * scale).abs() < 0.02);
    (scale > 0.3 && same).then_some(glyph.fill[3])
}

/// A black glyph around `ink`. How thick is up to the owner; it only has to stick out.
fn outlines(behind: &Instance, ink: &Instance) -> bool {
    let ([bx, by, bw, bh], [x, y, w, h]) = (behind.rect, ink.rect);
    let slack = 0.75;
    behind.kind() == Some(Kind::Glyph)
        && behind.fill[..3].iter().all(|c| *c < 0.02)
        && behind.fill[3] >= 0.5 * ink.fill[3]
        && bx <= x + slack
        && by <= y + slack
        && bx + bw >= x + w - slack
        && by + bh >= y + h - slack
        && bw + bh > w + h
}

/// All text painted in this frame. Text scrolled out of view has no glyphs and is left out.
fn painted(rt: &mut Rt) -> Vec<Painted> {
    let snapshot = rt.frame_snapshot(0.0).snapshot;
    // The snapshot leaves no instances behind; this paints the same frame again.
    rt.frame(0.0);
    let elements = rt.elements();
    let instances = rt.instances();
    // Text is placed in the zoomed view's points, glyphs in the window's.
    let k = rt.zoom();
    let mut all = Vec::new();
    for command in &snapshot.commands {
        let PaintCommand::Text(run) = command else { continue };
        let words = run.display[run.bytes.clone()].trim().to_string();
        if words.is_empty() {
            continue;
        }
        let [x, base] = run.baseline_origin.map(|v| v * k);
        let right = run.clusters.iter().map(|c| x + (c.x + c.advance) * k).fold(x, f32::max);
        let size = run.style.size * k;
        let glyphs: Vec<(usize, f32)> = instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.kind() == Some(Kind::Glyph))
            .filter(|(_, i)| {
                let (cx, cy) = centre(i.rect);
                cx >= x - 1.0 && cx <= right + 1.0 && cy >= base - size * 1.1 && cy <= base + size * 0.4
            })
            .filter_map(|(at, i)| Some((at, ink_alpha(i, run.color)?)))
            .collect();
        if glyphs.is_empty() {
            continue;
        }
        let outlined = glyphs.iter().all(|&(at, _)| instances[..at].iter().any(|b| outlines(b, &instances[at])));
        let mut keys = Vec::new();
        let mut next = run.element_index;
        while let Some(i) = next {
            keys.extend(elements[i].key.as_deref().map(str::to_string));
            next = elements[i].parent;
        }
        let ink = glyphs.iter().map(|g| g.1).fold(1.0, f32::min);
        all.push(Painted { keys, run: run.clone(), words, ink, outlined });
    }
    all
}

fn within<'a>(all: &'a [Painted], key: &str) -> Vec<&'a Painted> {
    all.iter().filter(|p| p.keys.iter().any(|k| k == key)).collect()
}

/// The text painted inside the element.
fn words(all: &[Painted], key: &str) -> String {
    within(all, key).iter().map(|p| p.words.as_str()).collect::<Vec<_>>().join(" ")
}

#[track_caller]
fn assert_painted(all: &[Painted], key: &str, want: &str) {
    let got = words(all, key);
    // One line may be painted in several pieces, cut at a change of font.
    let squeeze = |text: &str| text.split_whitespace().collect::<String>();
    assert!(squeeze(&got).contains(&squeeze(want)), "{key} should paint {want:?}, it paints {got:?}");
}

#[track_caller]
fn assert_color(all: &[Painted], key: &str, want: &str, color: Color) {
    let found = within(all, key);
    let one = found.iter().find(|p| p.words.contains(want));
    let one = one.unwrap_or_else(|| panic!("{key} should paint {want:?}, it paints {:?}", words(all, key)));
    let (got, want_rgba) = (one.run.color.premul_srgb(1.0), color.premul_srgb(1.0));
    let same = got.iter().zip(want_rgba).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(same, "{want:?} in {key} changed colour: {got:?}, was {want_rgba:?}");
}

#[track_caller]
fn assert_outlined(all: &[Painted], keys: &[&str]) {
    let inside: Vec<&Painted> = keys.iter().flat_map(|key| within(all, key)).collect();
    let bare: Vec<&str> = inside.iter().filter(|p| !p.outlined).map(|p| p.words.as_str()).collect();
    assert!(bare.is_empty(), "{} of {} texts have no black outline: {bare:?}", bare.len(), inside.len());
}

/// Fill, border and shadow painted for the element itself.
#[derive(Clone, PartialEq)]
struct Ground {
    kind: Kind,
    fill: [f32; 4],
    border: [f32; 4],
    border_width: f32,
}

impl std::fmt::Debug for Ground {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?} {:.2?} border {:.2?} x{}", self.kind, self.fill, self.border, self.border_width)
    }
}

/// Rects about as large as the element: not what is inside it, nor what it stands on.
fn grounds(rt: &Rt, key: &str) -> Vec<Ground> {
    let [x, y, w, h] = rect(rt, key).map(|v| v * rt.zoom());
    let grown = 4.0;
    let fits = |[ix, iy, iw, ih]: [f32; 4]| {
        ix >= x - grown
            && iy >= y - grown
            && ix + iw <= x + w + grown
            && iy + ih <= y + h + grown
            && iw * ih >= 0.8 * w * h
    };
    rt.instances()
        .iter()
        .filter(|i| i.kind() != Some(Kind::Glyph) && fits(i.rect))
        .filter(|i| i.fill[3] > VISIBLE || (i.border[3] > VISIBLE && i.params[0] > 0.0))
        .map(|i| Ground { kind: i.kind().unwrap(), fill: i.fill, border: i.border, border_width: i.params[0] })
        .collect()
}

fn fill_alpha(rt: &Rt, key: &str) -> f32 {
    let rects = grounds(rt, key).into_iter().filter(|g| g.kind != Kind::Shadow);
    rects.map(|g| g.fill[3]).fold(0.0, f32::max)
}

#[test]
fn text_of_the_status_bar_and_columns_is_outlined_in_black_fox210_ac1() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &fight(10, "a bat", 100));
    bench.append("Rowan", &[at(21, "A rat bites YOU for 12 points of damage.")]);
    bench.append("Rowan", &fight(22, "a rat", 400));
    let id = mirror.read(2)[1];
    wait_fight(&mut rt, id);
    click(&mut rt, &format!("fight-{id}"));
    let you = keys(&rt, "damage-");
    click(&mut rt, &format!("damage-{}", you.first().expect("someone did damage")));
    wait_until(&mut rt, "the person", |rt| shown(rt, "person-skills"));
    rest(&mut rt);

    let all = painted(&mut rt);
    let k = rune_kit::Kit::neutral(true);
    let (damage, heal, taken) = (Color::srgb(0xe07a6a), Color::srgb(0x7dbe8a), Color::srgb(0xe0a15a));
    let gold = Color::srgb(0xf0d7a4);
    for (key, words, color) in [
        ("map-button", "Plane of Hate", k.c.text_base),
        ("status-character", "Rowan", gold),
        ("status-path", "eqlog", k.c.text_muted),
        ("status", "不透明度", k.c.text_muted),
        ("open-log", "log", k.c.text_base),
        ("col-fights", "場次", k.c.text_muted),
        ("mote-total", "0", gold),
        ("col-fights", "a bat", k.c.text_base),
        ("lists-title", "a rat", k.c.text_base),
        ("lists-total", "400", gold),
        ("col-lists", "總傷害", k.c.text_muted),
        ("person-skills", "傷害", damage),
        ("person-skills", "平均", k.c.text_muted),
        ("person-heals", "治療", heal),
        ("person-taken", "承傷", taken),
        ("person-max", "最大一擊", k.c.text_muted),
    ] {
        assert_color(&all, key, words, color);
    }
    for (key, words) in [
        ("toggle-fights", ""),
        ("status-follow", ""),
        ("on-top", "最上層"),
        ("click-through", "穿透"),
        ("log-select-trigger", "Rowan"),
        ("minimize", "—"),
        ("close", "✕"),
    ] {
        assert!(!within(&all, key).is_empty(), "{key} paints text");
        assert_painted(&all, key, words);
    }
    assert_outlined(&all, &["status", "col-fights", "col-lists", "col-person"]);
}

#[test]
fn text_of_the_chat_column_is_outlined_in_black_fox210_ac2() {
    let bench = Bench::new();
    let mut rt = chatting(&bench);

    let all = painted(&mut rt);
    for (key, words) in [
        ("chat-engine", "翻譯就緒"),
        ("col-chat", "Mirel"),
        ("col-chat", JOIN),
        ("col-chat", JOIN_ZH),
        ("col-chat", "重試"),
        ("chat-channel-trigger", "公會"),
        ("chat-send", "翻譯"),
        ("chat-result", BRB),
        ("chat-copy", "複製"),
    ] {
        assert_painted(&all, key, words);
    }
    assert_outlined(&all, &["col-chat"]);
}

#[test]
fn text_of_the_chat_input_is_outlined_in_black_fox210_ac2() {
    let bench = Bench::new();
    fake_server(&bench);
    let (mut rt, _) = bench.following_rowan(HATE);
    wait_text(&mut rt, "chat-engine", "翻譯就緒");
    rest(&mut rt);
    let hint = painted(&mut rt);
    // The hint may be an element of its own, so it is looked for in the whole column.
    assert_painted(&hint, "col-chat", PLACEHOLDER);

    say(&mut rt, "晚安各位");
    rest(&mut rt);
    let typed = painted(&mut rt);
    assert_painted(&typed, "chat-say", "晚安各位");

    let bare = |all: &[Painted]| within(all, "col-chat").iter().any(|p| !p.outlined);
    assert_eq!((bare(&hint), bare(&typed)), (false, false), "text without a black outline, as (hint, typed)");
}

#[test]
fn at_zero_opacity_the_map_button_is_only_text_and_still_opens_fox210_ac3() {
    let bench = Bench::new();
    let (mut rt, _) = bench.following_rowan(HATE);
    set_opacity(&mut rt, 0);

    let all = painted(&mut rt);
    assert_painted(&all, "map-button", HATE);
    assert_painted(&all, "map-button", "0:00:0");
    for piece in within(&all, "map-button") {
        assert!(piece.ink > 0.99, "{:?} stays opaque, its alpha is {}", piece.words, piece.ink);
    }
    assert_eq!(grounds(&rt, "map-button"), [], "no fill and no border");

    click(&mut rt, "map-button");
    wait_until(&mut rt, "the map drawer", |rt| shown(rt, "map-drawer"));
}

#[test]
fn the_map_button_fill_grows_with_the_opacity_fox210_ac4() {
    let bench = Bench::new();
    let (mut rt, _) = bench.following_rowan(HATE);
    let alphas = [0, 20, 50, 80, 100].map(|percent| {
        set_opacity(&mut rt, percent);
        fill_alpha(&rt, "map-button")
    });
    assert!(alphas.windows(2).all(|two| two[1] > two[0] + 0.01), "at 0, 20, 50, 80, 100%: {alphas:?}");
}

#[test]
fn click_through_leaves_only_the_text_of_the_controls_fox210_ac5() {
    let bench = Bench::new();
    let mut rt = chatting(&bench);
    click(&mut rt, "click-through");
    wait_until(&mut rt, "click-through to be on", |rt| !shown(rt, "opacity"));
    rest(&mut rt);

    let all = painted(&mut rt);
    for (key, words) in [
        ("map-button", HATE),
        ("chat-channel-trigger", "公會"),
        ("chat-send", "翻譯"),
        ("chat-copy", "複製"),
        ("col-chat", PLACEHOLDER),
    ] {
        assert_painted(&all, key, words);
    }
    let left: Vec<(&str, Vec<Ground>)> =
        ["map-button", "chat-channel-trigger", "chat-say", "chat-send", "chat-copy"]
            .map(|key| (key, grounds(&rt, key)))
            .into_iter()
            .filter(|(_, grounds)| !grounds.is_empty())
            .collect();
    assert!(left.is_empty(), "still a fill or border: {left:?}");
}

#[test]
fn turning_click_through_off_brings_the_chat_controls_back_fox210_ac6() {
    let bench = Bench::new();
    let mut rt = chatting(&bench);
    let look = |rt: &Rt| ["chat-channel-trigger", "chat-say", "chat-send", "chat-copy"].map(|key| (key, grounds(rt, key)));
    let before = look(&rt);
    // The dropdown has no fill or border until it is hovered or open.
    for (key, grounds) in &before[1..] {
        assert!(!grounds.is_empty(), "{key} has a fill or border to begin with");
    }

    pick_click_through(&mut rt);
    assert!(!shown(&rt, "opacity"), "click-through is on");
    for (key, grounds) in look(&rt) {
        assert_eq!(grounds, [], "{key} has none while clicks pass through");
    }

    pick_click_through(&mut rt);
    assert!(shown(&rt, "opacity"), "click-through is off");
    assert_eq!(look(&rt), before);
}
