//! Fights of the shown zone, under its Mote.

use eql_core::snapshot::{FightItem, MoteRank};
use rune::{col, row, text, El, Tx};
use rune_kit::Kit;

use super::parts::{self, label, list_row, mote, number, scroller, PAD};
use crate::state::State;

pub fn column(state: &State, k: &Kit) -> El {
    let rows = state.listed_fights().map(|fight| fight_row(state, k, fight));
    let header = row()
        .w_full()
        .px(6.0)
        .justify_between()
        .child(label(k, "場次"))
        .child(label(k, "你的 DPS"));
    col()
        .child(mote_line(state, k))
        .child(scroller(k, "fights-scroll", col().gap(1.0).child(header).children(rows)))
}

/// Mote of the shown zone; the ranks it is made of are in the tooltip.
fn mote_line(state: &State, k: &Kit) -> El {
    let snap = &state.snap;
    let shown = state.shown_zone();
    let (points, ranks, fragments): (u64, &[MoteRank], &[MoteRank]) = if shown == snap.zone {
        (snap.mote_points, &snap.mote_ranks, &snap.fragment_ranks)
    } else {
        snap.zones
            .iter()
            .find(|zone| zone.name == shown)
            .map_or((0, &[], &[]), |zone| (zone.mote_points, &zone.mote_ranks, &zone.fragment_ranks))
    };
    let line = row()
        .w_full()
        .px(PAD)
        .py(8.0)
        .gap(8.0)
        .items_baseline()
        .child(label(k, "Mote"))
        .child(number(k, mote(points), parts::you()).key("mote-total").font(k.ty.body_medium));
    let mut tips = ranks
        .iter()
        .map(|rank| format!("{} × {}", rank.name, rank.count))
        .chain(fragments.iter().map(|rank| format!("{} fragment × {}", rank.name, rank.count)));
    match tips.next() {
        Some(first) => tips.fold(line.help(first), |line, tip| line.help_row(tip)),
        None => line,
    }
}

fn fight_row(state: &State, k: &Kit, fight: &FightItem) -> El {
    let id = fight.id;
    let live = state.is_live(fight);
    let color = if live { parts::you() } else { k.c.text_base };
    let mut line = list_row(k, format!("fight-{id}"), state.picks.ids.contains(&id))
        .help("Ctrl 點：加選或取消　Shift 點：選一段")
        .child(text(fight.name.as_str()).font(k.ty.text_small).color(color).shrink().truncate());
    if fight.enemy_count > 1 {
        line = line.child(label(k, format!("+{}", fight.enemy_count - 1)));
    }
    if live {
        line = line.child(text("進行中").font(k.ty.text_xsmall).color(parts::you()));
    }
    line.child(row().grow(1.0))
        .child(number(k, fight.your_dps, color))
        .on_press(move |state: &mut State, tx: &mut Tx| state.click_fight(id, tx.mods()))
}
