//! Guild and group chat: the translation over the original, and a line to translate for the game.

use eql_chat::chat::ChatRow;
use eql_chat::parse::Channel;
use rune::{col, row, text, Color, El, ScrollSpec, Tx};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Select, SelectOption, TextInput};

use super::parts::{self, label, number, scroller_with, PAD};
use crate::chat::{ChatPane, READY};
use crate::state::State;

/// Rows from before the app started.
const HISTORY_OPACITY: f32 = 0.7;
const CHANNELS: [Channel; 2] = [Channel::Guild, Channel::Group];

fn channel_id(channel: Channel) -> &'static str {
    match channel {
        Channel::Guild => "guild",
        Channel::Group => "group",
    }
}

fn channel_name(channel: Channel) -> &'static str {
    match channel {
        Channel::Guild => "公會",
        Channel::Group => "隊伍",
    }
}

fn channel_color(channel: Channel) -> Color {
    match channel {
        Channel::Guild => parts::heal(),
        Channel::Group => Color::srgb(0x8eb4d4),
    }
}

/// `hh:mm` of a log line. Its header was read as UTC, so this is the game's clock.
fn time(at: u64) -> String {
    format!("{:02}:{:02}", at / 3600 % 24, at / 60 % 60)
}

pub fn column(state: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(chat) = &state.chat else { return col() };
    let rows = &chat.snap.rows;
    let content = if rows.is_empty() {
        col().child(label(k, "還沒有公會或隊伍的對話").px(6.0).py(4.0))
    } else {
        col().children(rows.iter().map(|line| chat_row(k, line)))
    };
    col()
        .child(engine(k, chat))
        .child(scroller_with(k, "chat-scroll", ScrollSpec::stick_bottom(), content))
        .child(compose(state, k, chat, layer))
}

/// How the engine is doing, and how many lines wait for it.
fn engine(k: &Kit, chat: &ChatPane) -> El {
    let status = chat.snap.engine.as_str();
    let ready = status.starts_with(READY);
    let ink = if ready { k.c.text_base } else { k.c.text_muted };
    let shown = if status.is_empty() { "…" } else { status };
    let words = text(shown).key("chat-engine").font(k.ty.text_xsmall).color(ink).grow(1.0).shrink();
    // What is wrong and what to do about it is shown in full.
    let words = if ready { words.truncate().help_when_truncated(shown) } else { words.wrap() };
    let line = row().w_full().px(PAD).py(8.0).gap(8.0).items_baseline().child(words);
    match chat.snap.waiting {
        0 => line,
        waiting => line.child(number(k, format!("排隊 {waiting}"), parts::taken()).key("chat-queue")),
    }
}

fn chat_row(k: &Kit, line: &ChatRow) -> El {
    let key = format!("chat-row-{}", line.id);
    let who = if line.mine { parts::you() } else { k.c.text_base };
    let meta = row()
        .w_full()
        .gap(6.0)
        .items_baseline()
        .child(number(k, time(line.at), k.c.text_muted))
        .child(text(channel_name(line.channel)).font(k.ty.text_xsmall).color(channel_color(line.channel)))
        .child(
            text(line.speaker.as_str())
                .key(format!("{key}-speaker"))
                .font(k.ty.text_xsmall_medium)
                .color(who)
                .shrink()
                .truncate(),
        );
    let small = |words: &str, ink: Color| text(words).font(k.ty.text_xsmall).color(ink).wrap();
    let mut content = col().w_full().gap(2.0).child(meta);
    if let Some(translated) = &line.translated {
        content = content.child(
            text(translated.as_str())
                .key(format!("{key}-translated"))
                .w_full()
                .font(k.ty.text_small)
                .color(k.c.text_base)
                .wrap(),
        );
    }
    // Your own lines, and ones that need no translation, have only this.
    let ink = if line.state == "skipped" { k.c.text_base } else { k.c.text_muted };
    content = content.child(small(&line.text, ink).key(format!("{key}-text")).w_full());
    content = match (line.state, &line.error) {
        ("waiting", _) => content.child(label(k, "排隊中")),
        ("working", _) => content.child(label(k, "翻譯中…")),
        (_, Some(error)) => content.child(failure(k, line.id, &key, small(error, parts::taken()))),
        _ => content,
    };
    let content = content
        .key(key)
        .role("listitem")
        .px(6.0)
        .py(4.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted);
    if line.history {
        content.opacity(HISTORY_OPACITY)
    } else {
        content
    }
}

fn failure(k: &Kit, id: u64, key: &str, error: El) -> El {
    let retry = Button::new("重試")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(move |state: &mut State| state.retry_line(id))
        .build(k)
        .key(format!("{key}-retry"));
    row().w_full().gap(6.0).center_y().child(error.shrink()).child(retry)
}

fn compose(state: &State, k: &Kit, chat: &ChatPane, layer: &mut Vec<El>) -> El {
    let options = CHANNELS.map(|channel| SelectOption::new(channel_id(channel), channel_name(channel)));
    let channel = Select::options("chat-channel", options)
        .current(Some(channel_id(chat.channel)))
        .help("要貼到哪個頻道")
        .open_state(&state.channel_select, |state: &mut State| &mut state.channel_select)
        .on_choose(|state: &mut State, id, _| {
            if let Some(channel) = CHANNELS.into_iter().find(|&channel| channel_id(channel) == id) {
                state.choose_channel(channel);
            }
        })
        .build(k, layer);
    let bare = state.click_through.is_on();
    let mut say = TextInput::new(&state.say)
        .label("要翻成英文的話")
        .width(None)
        .on_edit(|state: &mut State| &mut state.say)
        .on_submit(|state: &mut State, _: &mut Tx| state.send_say());
    if bare {
        say = say.plain();
    }
    let mut say = say.build(k).key("chat-say");
    // First inside the input's own row: over the fill, under the caret.
    if let (Some(line), Some(hint)) = (say.children.first_mut(), hint(state, k)) {
        line.children.insert(0, hint);
    }
    let send = button("翻譯", bare)
        .control_size(ControlSize::Regular)
        .on_press(State::send_say)
        .build(k)
        .key("chat-send");
    col()
        .w_full()
        .px(PAD)
        .py(8.0)
        .gap(6.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
        .child(
            row().w_full().gap(6.0).center_y().child(channel).child(row().grow(1.0).shrink().child(say)).child(send),
        )
        .child(result(k, chat, bare))
}

/// The hint in the empty input. Rune does not outline an input's own placeholder, so this is a
/// text of its own, where the kit draws the placeholder.
fn hint(state: &State, k: &Kit) -> Option<El> {
    // The kit's padding inside an input.
    const INSET: f32 = 8.0;
    let empty = state.say.text.is_empty() && state.say.preedit().is_none();
    let words = text("打中文，按 Enter 翻成英文").font(k.ty.ui_compact).color(k.field_placeholder_color());
    let edge = Some(0.0);
    empty.then(|| row().key("hint").pin(edge, edge, edge, edge).pl(INSET).center_y().inert().child(words))
}

/// A button of this column; `bare` while clicks pass through it.
fn button(words: &str, bare: bool) -> Button {
    let button = Button::new(words);
    if bare {
        button.skin_with(parts::bare)
    } else {
        button
    }
}

/// The English line, and the button that copies it. Nothing else puts it on the clipboard.
fn result(k: &Kit, chat: &ChatPane, bare: bool) -> El {
    let line = row().w_full().min_h(24.0).gap(6.0).center_y();
    let Some(out) = &chat.snap.outgoing else { return line };
    let (words, ink) = match (&out.paste, &out.error) {
        (Some(paste), _) => (paste.clone(), k.c.text_base),
        (None, Some(error)) => (format!("翻不出來：{error}"), k.c.text_base),
        (None, None) => ("翻譯中…".to_string(), k.c.text_muted),
    };
    let mut line =
        line.child(text(words).key("chat-result").font(k.ty.text_small).color(ink).grow(1.0).shrink().wrap());
    if out.paste.is_some() {
        line = line.child(
            button("複製", bare)
                .control_size(ControlSize::Small)
                .on_press(|state: &mut State, tx: &mut Tx| state.copy_english(tx))
                .build(k)
                .key("chat-copy"),
        );
    }
    match chat.copied {
        Some(true) => line.child(text("已複製，貼進遊戲").key("chat-copied").font(k.ty.text_xsmall).color(parts::heal())),
        Some(false) => line.child(text("複製失敗").key("chat-copied").font(k.ty.text_xsmall).color(parts::taken())),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_the_clock_of_the_log_line() {
        assert_eq!(time(0), "00:00");
        assert_eq!(time(86_400 + 13 * 3600 + 5 * 60 + 59), "13:05");
    }
}
