//! The bar at the top: where you are, which log is followed, and the window's own controls.

use rune::{col, row, text, El, Tx};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Kit, Select, SelectOption, Slider};

use super::parts::{self, clock, label, number, PAD};
use crate::columns::Col;
use crate::settings::{OPACITY_MAX, OPACITY_MIN};
use crate::state::{file_name, State, AUTO};

pub fn bar(state: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    col()
        .key("status")
        .w_full()
        .px(PAD)
        .py(8.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
        .child(following(state, k))
        .child(controls(state, k, layer))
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
        .child(text(state.status()).key("status-follow").font(k.ty.text_xsmall).color(k.c.text_base))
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
    Button::new(words)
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
    let toggles = Col::ALL.map(|column| {
        Button::new(column.title())
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .pressed(state.look.columns.is_on(column))
            .help("顯示或隱藏欄位")
            .on_press(move |state: &mut State| state.toggle_column(column))
            .build(k)
            .key(format!("toggle-{}", column.id()))
    });
    row()
        .w_full()
        .flex_wrap()
        .gap(12.0)
        .center_y()
        .child(row().gap(4.0).children(toggles))
        .child(
            Checkbox::new(state.on_top.is_on())
                .label("最上層")
                .on_toggle(State::toggle_on_top)
                .build(k)
                .key("on-top"),
        )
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
