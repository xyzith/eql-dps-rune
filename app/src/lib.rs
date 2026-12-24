//! The EQL DPS window. `app()` is what `main` runs; tests build the same app with `app_with` and
//! drive it without a window.

#![forbid(unsafe_code)]

mod chat;
mod columns;
mod picks;
mod reader;
mod settings;
mod state;
pub mod tray;
mod view;

use std::path::PathBuf;
use std::time::Duration;

use eql_core::logs::DEFAULT_LOG_DIR;
use rune::{App, AppSpec, WindowOptions};

use crate::settings::Settings;
pub use crate::state::State;

const TITLE: &str = "EQL DPS";
/// Logical points, whatever the zoom: shows as much at the default 120% as 1100x720 does at 100%.
const SIZE: (f32, f32) = (1320.0, 864.0);
const MIN_SIZE: (f32, f32) = (480.0, 320.0);
/// Traditional Chinese first: left to itself, Windows picks the font of its display language.
const SANS: &str = r#"Inter, "Microsoft JhengHei UI", "Noto Sans CJK TC""#;

/// Where the app keeps its settings and looks for logs. Tests point both at a temp folder.
pub struct Options {
    pub config_dir: PathBuf,
    pub log_dir: PathBuf,
}

pub fn app() -> App<State> {
    app_with(Options { config_dir: Settings::default_dir(), log_dir: PathBuf::from(DEFAULT_LOG_DIR) })
}

pub fn app_with(options: Options) -> App<State> {
    let settings = Settings::new(options.config_dir);
    let on_top = state::OnTop::new(settings.on_top());
    let pin = on_top.clone();
    let click_through = tray::ClickThrough::default();
    let (pass, icon) = (click_through.clone(), click_through.clone());
    let mut window = WindowOptions::default();
    window.always_on_top = on_top.is_on();
    // Transparent and borderless together: Windows then draws no border, shadow or round corners.
    window.borderless = true;
    let mut spec = AppSpec::without_init(TITLE, SIZE, view::window);
    spec.min_size = Some(MIN_SIZE);
    spec.families = (SANS, spec.families.1);
    spec.setup = Some(State::setup);
    spec.poll = Some(State::poll);
    let app = App::new(spec)
        .window_options(window)
        // The background's own alpha is what the opacity slider sets.
        .transparent(true)
        .on_window(move |window| {
            pin.attach(window);
            pass.attach(window);
        })
        .init(move || State::new(settings, options.log_dir, on_top, click_through))
        .on_close(|state, _| state.stop())
        // A screenshot (`--snap --settle`) waits for the log.
        .settle_ready(Duration::from_secs(10), State::has_read)
        // Rune writes compiled pipelines to disk by default; this app keeps nothing there.
        .pipeline_cache(false);
    let handle = app.handle();
    app.on_ready(move |_| icon.show_tray(&handle))
}
