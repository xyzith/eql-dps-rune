//! Draws `State`. Nothing here computes game numbers.

mod chat;
mod fights;
mod lists;
mod map;
mod parts;
mod person;
mod status;

use rune::{col, el, row, Cursor, Cx, Drag, El, Phase, ResizeEdge, Tx};
use rune_kit::Kit;

use crate::columns::{Col, SPLITTER};
use crate::state::State;

/// A hand moves the mouse this far within a click.
const CLICK_SLOP: f32 = 4.0;
/// How far in from the window's edge a press resizes it. Corners reach further along both edges.
const EDGE: f32 = 5.0;
const CORNER: f32 = 10.0;

pub fn window(state: &State, cx: &mut Cx<State>) -> El {
    // First: every size read from `cx` below is in the zoomed view's points.
    cx.zoom(state.look.scale());
    let k = Kit::neutral(true);
    let maximized = cx.is_maximized();
    // Dropdowns and drawer, drawn over everything else.
    let mut layer = Vec::new();
    let status = status::bar(state, &k, maximized, &mut layer);
    let columns = columns(state, &k, cx.window_width(), &mut layer);
    map::drawer(state, &k, cx, &mut layer);
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(k.c.bg_base.alpha(state.look.background()))
        .child(status)
        .child(columns)
        .children(layer);
    // A maximized window has no edge to drag.
    if !maximized {
        root = root.children(resize_strips());
    }
    parts::outline(&mut root);
    root
}

/// The window has no frame to resize it by: strips along its edges, over everything else.
fn resize_strips() -> [El; 8] {
    let strip = |name: &str, edge: ResizeEdge| el().key(format!("resize-{name}")).window_resize(edge);
    let (at, inset) = (Some(0.0), Some(CORNER));
    [
        strip("n", ResizeEdge::North).pin(inset, at, inset, None).h(EDGE),
        strip("s", ResizeEdge::South).pin(inset, None, inset, at).h(EDGE),
        strip("w", ResizeEdge::West).pin(at, inset, None, inset).w(EDGE),
        strip("e", ResizeEdge::East).pin(None, inset, at, inset).w(EDGE),
        strip("nw", ResizeEdge::NorthWest).pin(at, at, None, None).size(CORNER, CORNER),
        strip("ne", ResizeEdge::NorthEast).pin(None, at, at, None).size(CORNER, CORNER),
        strip("sw", ResizeEdge::SouthWest).pin(at, None, None, at).size(CORNER, CORNER),
        strip("se", ResizeEdge::SouthEast).pin(None, None, at, at).size(CORNER, CORNER),
    ]
}

fn columns(state: &State, k: &Kit, window: f32, layer: &mut Vec<El>) -> El {
    // Keeps the scroll bars at the right and the bottom clear of the strips that resize the window.
    let window = window - EDGE;
    let mut body = row().w_full().grow(1.0).min_h(0.0).pr(EDGE).pb(EDGE);
    let mut left = None;
    for (col, width) in state.look.column_widths(window) {
        if let Some(left) = left {
            body = body.child(splitter(k, left, col, window));
        }
        let content = match col {
            Col::Fights => fights::column(state, k),
            Col::Lists => lists::column(state, k),
            Col::Person => person::column(state, k, width),
            Col::Chat => chat::column(state, k, &mut *layer),
        };
        body = body.child(content.key(format!("col-{}", col.id())).w(width).h_full().clip_x());
        left = Some(col);
    }
    body
}

/// Drag to move the edge between two columns, double-click for the default widths.
fn splitter(k: &Kit, left: Col, right: Col, window: f32) -> El {
    el().key(format!("split-{}-{}", left.id(), right.id()))
        .w(SPLITTER)
        .h_full()
        .center()
        .cursor(Cursor::ResizeColumn)
        .hover_fill(k.c.hover)
        .help("拖曳調整寬度，雙擊恢復預設")
        .child(el().w(1.0).h_full().fill(k.c.border_muted))
        .on_drag(move |state: &mut State, drag: &mut Drag, tx: &mut Tx| {
            tx.instant();
            let look = &mut state.look;
            match drag.phase {
                // Kept for the whole gesture: the travel counts from here.
                Phase::Down => {
                    let start = look.column_widths(window).into_iter().find(|(col, _)| *col == left);
                    drag.data = start.map_or(0.0, |(_, width)| width);
                }
                Phase::Up if drag.cancelled() => look.resize_column(left, right, drag.data, window),
                Phase::Up if drag.clicks == 2 && drag.dx.abs() <= CLICK_SLOP => state.restore_columns(),
                Phase::Move | Phase::Up => {
                    if drag.dx != 0.0 {
                        look.resize_column(left, right, drag.data + drag.dx, window);
                    }
                    if drag.phase == Phase::Up {
                        state.save_look();
                    }
                }
            }
        })
}
