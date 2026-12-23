//! The picked fights: how long, how much, and everyone in them.

use rune::{col, row, text, Color, El};
use rune_kit::Kit;

use super::parts::{self, clock, label, list_row, number, scroller, title, PAD};
use crate::state::State;

pub fn column(state: &State, k: &Kit) -> El {
    let snap = &state.snap;
    let hint = "點左邊一場";
    let Some(detail) = &snap.detail else {
        return col().child(title(k, None, hint).key("lists-title").px(PAD).py(8.0));
    };
    let mut picked = snap.fights.iter().filter(|fight| state.picks.ids.contains(&fight.id));
    let name = match (picked.next(), picked.count()) {
        (Some(fight), 0) => Some(fight.name.clone()),
        (Some(_), more) => Some(format!("合併 {} 場", more + 1)),
        (None, _) => None,
    };
    let header = col()
        .w_full()
        .px(PAD)
        .py(8.0)
        .gap(2.0)
        .child(title(k, name.as_deref(), hint).key("lists-title"))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(12.0)
                .child(stat(k, "時間", number(k, clock(detail.seconds), k.c.text_base).key("lists-time")))
                .child(stat(k, "總傷害", number(k, detail.total_damage, parts::you()).key("lists-total"))),
        );

    let person = |kind: &str, name: &str, value: u64, is_you: bool, tone: Color| {
        let who = name.to_string();
        let picked = state.picks.person.as_deref() == Some(name);
        let ink = if is_you { parts::you() } else { k.c.text_base };
        list_row(k, format!("{kind}-{name}"), picked)
            .child(text(name).font(k.ty.text_small).color(ink).grow(1.0).shrink().truncate())
            .child(number(k, value, tone))
            .on_press(move |state: &mut State| state.click_person(&who))
    };
    let damage = detail.damage_rows.iter().map(|who| person("damage", &who.name, who.dps, who.is_you, parts::damage()));
    let heals = detail.heal_rows.iter().map(|who| person("heal", &who.name, who.amount, who.is_you, parts::heal()));
    let taken = detail.taken_rows.iter().map(|who| person("taken", &who.name, who.amount, who.is_you, parts::taken()));
    let enemies = detail.enemies.iter().map(|enemy| {
        row()
            .key(format!("enemy-{}", enemy.name))
            .w_full()
            .min_h(24.0)
            .px(6.0)
            .gap(8.0)
            .center_y()
            .child(text(enemy.name.as_str()).font(k.ty.text_small).color(k.c.text_base).grow(1.0).shrink().truncate())
            .child(number(k, enemy.damage, k.c.text_base))
    });
    let body = col()
        .gap(12.0)
        .child(section(k, "傷害", "DPS", parts::damage(), damage))
        .child(section(k, "治療", "實際量", parts::heal(), heals))
        .child(section(k, "承傷", "", parts::taken(), taken))
        .child(section(k, "敵人", "傷害", k.c.text_base, enemies));
    col().child(header).child(scroller(k, "lists-scroll", body))
}

fn stat(k: &Kit, name: &str, value: El) -> El {
    row().gap(6.0).items_baseline().child(label(k, name)).child(value)
}

fn section(k: &Kit, name: &str, unit: &str, tone: Color, rows: impl Iterator<Item = El>) -> El {
    let header = row()
        .w_full()
        .px(6.0)
        .justify_between()
        .items_baseline()
        .child(text(name).font(k.ty.text_xsmall_medium).color(tone))
        .child(label(k, unit));
    col().w_full().gap(1.0).child(header).children(rows)
}
