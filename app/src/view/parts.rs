//! Pieces the columns share.

use rune::{col, row, text, Color, El, ScrollSpec};
use rune_kit::{Kit, ScrollBar};

pub const PAD: f32 = 10.0;

pub fn damage() -> Color {
    Color::srgb(0xe07a6a)
}

pub fn heal() -> Color {
    Color::srgb(0x7dbe8a)
}

pub fn taken() -> Color {
    Color::srgb(0xe0a15a)
}

/// Your own row, and numbers to notice.
pub fn you() -> Color {
    Color::srgb(0xf0d7a4)
}

/// The colour of a damage category, by the name core gives it.
pub fn category(name: &str, k: &Kit) -> Color {
    match name {
        "近戰" => Color::srgb(0xd4a574),
        "弓" => Color::srgb(0x8eb4d4),
        "法術" => Color::srgb(0xc4b0e0),
        "DoT" => Color::srgb(0xe08a8a),
        "傷害盾" => Color::srgb(0x7ec8c3),
        _ => k.c.text_base,
    }
}

/// `h:mm:ss`
pub fn clock(seconds: u64) -> String {
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// Spell points as Mote: sixteenths, without trailing zeros.
pub fn mote(points: u64) -> String {
    let text = format!("{}.{:04}", points / 16, points % 16 * 625);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A fight's or person's name line, or the hint shown before one is picked.
pub fn title(k: &Kit, name: Option<&str>, hint: &str) -> El {
    let color = if name.is_some() { k.c.text_base } else { k.c.text_muted };
    text(name.unwrap_or(hint)).font(k.ty.body_medium).color(color).truncate()
}

pub fn label(k: &Kit, words: impl Into<String>) -> El {
    text(words.into()).font(k.ty.text_xsmall).color(k.c.text_muted)
}

/// Digits of equal width, so columns of numbers line up and do not jitter.
pub fn number(k: &Kit, value: impl ToString, color: Color) -> El {
    text(value.to_string()).font(k.ty.text_xsmall_medium).color(color).font_features([(*b"tnum", 1)])
}

/// One pressable line of a list.
pub fn list_row(k: &Kit, key: String, selected: bool) -> El {
    let row = row()
        .key(key)
        .role("listitem")
        .focus_selected(selected)
        .w_full()
        .min_h(24.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(k.radius.sm)
        .hover(k.c.hover);
    if selected {
        row.fill(k.c.pressed)
    } else {
        row
    }
}

/// The part of a column that scrolls.
pub fn scroller(k: &Kit, key: &str, content: El) -> El {
    scroller_with(k, key, ScrollSpec::default(), content)
}

pub fn scroller_with(k: &Kit, key: &str, spec: ScrollSpec, content: El) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(spec)
        .child(content.w_full().px(PAD - 6.0).pb(PAD))
        .scroll_bar(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mote_is_exact_and_short() {
        assert_eq!(mote(0), "0");
        assert_eq!(mote(1), "0.0625");
        assert_eq!(mote(24), "1.5");
        assert_eq!(mote(160), "10");
        assert_eq!(mote(175), "10.9375");
    }

    #[test]
    fn clock_has_hours_without_padding() {
        assert_eq!(clock(83), "0:01:23");
        assert_eq!(clock(36_061), "10:01:01");
    }
}
