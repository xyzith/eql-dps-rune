//! The drawer with every zone visited: how long, how much Mote, and who went there.

use rune::{col, row, text, Cx, El, SwipeEdge};
use rune_kit::{Drawer, Kit};

use super::parts::{self, clock, label, list_row, mote, number};
use crate::state::State;

const WIDTH: f32 = 340.0;
const STAY: f32 = 60.0;
const MOTE: f32 = 60.0;

pub fn drawer(state: &State, k: &Kit, cx: &Cx<State>, layer: &mut Vec<El>) {
    let header = row()
        .w_full()
        .px(6.0)
        .gap(8.0)
        .child(label(k, "地圖").grow(1.0))
        .child(row().w(STAY).justify_end().child(label(k, "停留")))
        .child(row().w(MOTE).justify_end().child(label(k, "Mote")));
    let zones = (0..state.snap.zones.len()).map(|n| zone_row(state, k, n));
    Drawer::new("map", &state.drawer)
        .bind(|state: &mut State| &mut state.drawer)
        .edge(SwipeEdge::Left)
        .width(WIDTH)
        .title("地圖")
        .close_button(true)
        .close_label("關閉")
        .child(col().key("map-drawer").w_full().gap(2.0).child(header).children(zones))
        .build(k, cx, layer);
}

fn zone_row(state: &State, k: &Kit, n: usize) -> El {
    let zone = &state.snap.zones[n];
    let name = zone.name.clone();
    let here = zone.name == state.snap.zone;
    let shown_name = if zone.name.is_empty() { "還沒進區" } else { &zone.name };
    let color = if here { parts::you() } else { k.c.text_base };
    let mut place = col().grow(1.0).shrink().child(text(shown_name).font(k.ty.text_small).color(color).wrap());
    if !zone.characters.is_empty() {
        place = place.child(label(k, zone.characters.join("、")).wrap());
    }
    list_row(k, format!("zone-{n}"), zone.name == state.shown_zone())
        .py(4.0)
        .child(place)
        .child(row().w(STAY).justify_end().child(number(k, clock(state.stay(zone)), color)))
        .child(row().w(MOTE).justify_end().child(number(k, mote(zone.mote_points), color)))
        .on_press(move |state: &mut State| state.click_zone(&name))
}
