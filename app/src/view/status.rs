//! The bar at the top: where you are, which log is followed, and the window's own controls.

use rune::{col, row, text, El, Tx};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Select, SelectOption, Slider};

use super::parts::{self, clock, label, number, PAD};
use crate::settings::{OPACITY_MAX, OPACITY_MIN, ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP};
use crate::state::{file_name, State, AUTO};

pub fn bar(state: &State, k: &Kit, maximized: bool, layer: &mut Vec<El>) -> El {
    // Clicks that pass through the window cannot press a control, so none are shown.
    let controls = (!state.click_through.is_on()).then(|| (controls(state, k, layer), window_buttons(k, maximized)));
    let (controls, window_buttons) = controls.unzip();
    row()
        .key("status")
        .w_full()
        .items_start()
        .px(PAD)
        .py(8.0)
        .gap(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
        // There is no title bar: the blank parts move the window. Only that, no zoom on a double
        // press: the maximize button is for that.
        .window_drag_only()
        .child(col().grow(1.0).min_w(0.0).gap(6.0).child(following(state, k)).children(controls))
        .children(window_buttons)
}

/// What a title bar would have at its right end. `maximized` is what the system says the window is.
fn window_buttons(k: &Kit, maximized: bool) -> El {
    let button = |sign: &str, name: &str| {
        Button::new(sign).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).help(name)
    };
    let (sign, name) = if maximized { ("❐", "還原") } else { ("□", "最大化") };
    row()
        .gap(4.0)
        .child(button("—", "縮到最小").on_press(|_: &mut State, tx: &mut Tx| tx.minimize()).build(k).label("縮到最小").key("minimize"))
        .child(button(sign, name).on_press(|_: &mut State, tx: &mut Tx| tx.toggle_maximized()).build(k).label(name).key("maximize"))
        .child(button("✕", "關閉").on_press(|_: &mut State, tx: &mut Tx| tx.close_window()).build(k).label("關閉").key("close"))
}

fn following(state: &State, k: &Kit) -> El {
    let snap = &state.snap;
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(map_button(state, k))
        .child(text(snap.character.as_str()).key("status-character").font(k.ty.text_small_medium).color(parts::you()))
        .child(
            label(k, snap.log_path.as_str())
                .key("status-path")
                .grow(1.0)
                .shrink()
                .truncate_middle()
                .help_when_truncated(snap.log_path.as_str()),
        )
        // Beside the log it empties. Hidden with the other controls while clicks pass through.
        .children((!state.click_through.is_on()).then(|| clear_log(state, k)))
        .child(text(state.status()).key("status-follow").font(k.ty.text_xsmall).color(k.c.text_base))
}

fn clear_log(state: &State, k: &Kit) -> El {
    toggle(k, "自動清 log", state.clear_log)
        .help("只清遊戲正在寫的 log：超過 50 MB 時，遊戲一寫新的一行就整個清空，舊紀錄救不回來")
        .on_press(State::toggle_clear_log)
        .build(k)
        .key("clear-log")
}

fn map_button(state: &State, k: &Kit) -> El {
    let snap = &state.snap;
    let words = match state.zone_time() {
        Some(seconds) => {
            let name = if snap.zone_label.is_empty() { &snap.zone } else { &snap.zone_label };
            format!("{name}　{}", clock(seconds))
        }
        None => "地圖".to_string(),
    };
    let opacity = state.look.background();
    let bare = state.click_through.is_on();
    Button::new(words)
        .skin_with(move |skin| if bare { parts::bare(skin) } else { parts::faded(skin, opacity) })
        .control_size(ControlSize::Regular)
        .expanded(state.drawer.is_open())
        .help("去過的地圖")
        .on_press(|state: &mut State| {
            let _ = state.drawer.toggle();
        })
        .build(k)
        .key("map-button")
}

fn controls(state: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let columns = state.look.columns.available().map(|column| {
        toggle(k, column.title(), state.look.columns.is_on(column))
            .help("顯示或隱藏欄位")
            .on_press(move |state: &mut State| state.toggle_column(column))
            .build(k)
            .key(format!("toggle-{}", column.id()))
    });
    let on_top = toggle(k, "最上層", state.on_top.is_on())
        .help("視窗保持在其他視窗上面")
        .on_press(State::toggle_on_top)
        .build(k)
        .key("on-top");
    let click_through = toggle(k, "穿透", state.click_through.is_on())
        .disabled(!state.click_through.is_available())
        .help("滑鼠穿透到遊戲，要關掉時按系統匣的圖示")
        .on_press(State::toggle_click_through)
        .build(k)
        .key("click-through");
    row()
        .w_full()
        .flex_wrap()
        .gap(12.0)
        .center_y()
        .child(zoom(state, k))
        .child(row().gap(4.0).children(columns))
        .child(row().gap(4.0).child(on_top).child(click_through))
        .child(opacity(state, k))
        .child(row().grow(1.0))
        .child(log_select(state, k, layer))
        .child(
            Button::new("選 log")
                .control_size(ControlSize::Regular)
                .on_press(|state: &mut State, tx: &mut Tx| state.ask_for_log(tx))
                .build(k)
                .key("open-log"),
        )
}

/// A button for something that is on or off. All of them look alike.
fn toggle(k: &Kit, words: &str, on: bool) -> Button {
    let k = k.clone();
    Button::new(words)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .pressed(on)
        .skin_with(move |skin| parts::switched(skin, on, &k))
}

/// The widths of the size controls in window points, room enough at 200%. They stay the same on
/// screen at every size: otherwise the percentage slides under a pointer that rests on A+, and the
/// next press resets the size.
const STEP_WIDTH: f32 = 64.0;
const PERCENT_WIDTH: f32 = 104.0;

/// At the left end, where the buttons move least under the pointer as everything grows.
fn zoom(state: &State, k: &Kit) -> El {
    let percent = state.look.zoom;
    let scale = state.look.scale();
    let button = |sign: &str, name: &str, to: u8| {
        Button::new(sign)
            .control_size(ControlSize::Regular)
            .help(name)
            .on_press(move |state: &mut State| state.set_zoom(to))
    };
    let step = |sign: &str, name: &str, to: u8, at_end: bool| {
        button(sign, name, to).disabled(at_end).build(k).label(name).w(STEP_WIDTH / scale)
    };
    let reset = format!("回到 {ZOOM_DEFAULT}%");
    let reset = button(&format!("{percent}%"), &reset, ZOOM_DEFAULT).variant(ButtonVariant::Ghost).build(k);
    row()
        .gap(4.0)
        .center_y()
        .child(step("A−", "縮小畫面", percent - ZOOM_STEP, percent <= ZOOM_MIN).key("zoom-out"))
        .child(reset.w(PERCENT_WIDTH / scale).key("zoom-reset"))
        .child(step("A+", "放大畫面", percent + ZOOM_STEP, percent >= ZOOM_MAX).key("zoom-in"))
}

fn opacity(state: &State, k: &Kit) -> El {
    let percent = state.look.opacity;
    let slider = Slider::new("opacity", f32::from(percent))
        .range(f32::from(OPACITY_MIN)..=f32::from(OPACITY_MAX))
        .step(1.0)
        .keyboard_step(1.0)
        .label("背景不透明度")
        .hide_label()
        .value_text(format!("{percent}%"))
        .width(110.0)
        .control_size(ControlSize::Small)
        .on_change(|state: &mut State, percent, done| {
            state.set_opacity(percent);
            if done {
                state.save_look();
            }
        })
        .build(k);
    row().gap(8.0).center_y().help("背景不透明度").child(label(k, "不透明度")).child(slider).child(
        number(k, format!("{percent}%"), k.c.text_base).w(34.0),
    )
}

/// 自動 follows whichever log the game writes; picking one stays on it.
fn log_select(state: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let current = file_name(&state.snap.log_path);
    let files = &state.logs.files;
    let name = |file: &eql_core::logs::LogFile| file_name(&file.path.to_string_lossy()).to_string();
    let listed = files.iter().find(|file| name(file) == current);
    let auto = match listed.map_or(current, |file| file.character.as_str()) {
        "" => "自動".to_string(),
        followed => format!("自動 · {followed}"),
    };
    let mut options = vec![SelectOption::new(AUTO, auto)];
    options.extend(files.iter().map(|file| SelectOption::new(name(file), format!("{} · {}", file.character, file.server))));
    if listed.is_none() && !current.is_empty() {
        options.push(SelectOption::new(current, current));
    }
    Select::options("log-select", options)
        .current(Some(&state.log_choice()))
        .help("角色 log：自動會跟著最後在寫的角色")
        .open_state(&state.log_select, |state: &mut State| &mut state.log_select)
        .on_choose(|state: &mut State, id, _| state.choose_log(id))
        .build(k, layer)
}
