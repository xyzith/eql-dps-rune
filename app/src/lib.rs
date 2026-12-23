//! The EQL DPS window. `app()` is what `main` runs and what tests drive without a window.

#![forbid(unsafe_code)]

use rune::tok::{self, type_};
use rune::{col, text, App, AppSpec, Cx, El};

const TITLE: &str = "EQL DPS";
const SIZE: (f32, f32) = (960.0, 600.0);

#[derive(Default)]
pub struct State;

pub fn app() -> App<State> {
    App::new(AppSpec::new(TITLE, SIZE, State::default, view))
        // Rune keeps compiled GPU pipelines on disk by default; this app writes no files.
        .pipeline_cache(false)
}

fn view(_: &State, cx: &mut Cx<State>) -> El {
    let theme = tok::theme(cx.system_dark());
    col()
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .fill(theme.bg)
        .child(text(TITLE).font(type_::TITLE).color(theme.text))
        .child(text("還沒接上 log").font(type_::BODY).color(theme.text_secondary))
}
