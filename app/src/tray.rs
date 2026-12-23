//! The icon next to the Windows clock. It is the only way to turn click-through off again: the
//! window itself no longer gets any clicks then.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rune::{AppHandle, Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, WindowHandle};

use crate::state::State;

const CLICK_THROUGH: &str = "click-through";
const QUIT: &str = "quit";
/// The icon is a square of this many pixels.
const ICON: u32 = 32;

/// Whether clicks go through the window to the game, with the window and the tray that follow it.
/// Always off when the app starts.
#[derive(Clone, Default)]
pub struct ClickThrough(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    on: bool,
    window: Option<WindowHandle>,
    tray: Option<Tray>,
    /// There is no tray icon to turn it off with, so it must not be turned on.
    no_way_back: bool,
}

impl ClickThrough {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_on(&self) -> bool {
        self.inner().on
    }

    pub fn is_available(&self) -> bool {
        self.inner().has_way_back()
    }

    /// Runs for each window made.
    pub fn attach(&self, window: &WindowHandle) {
        let mut inner = self.inner();
        inner.window = Some(window.clone());
        let on = inner.on;
        inner.set(on);
    }

    /// Puts the icon in the tray, once.
    pub fn show_tray(&self, app: &AppHandle<State>) {
        let mut inner = self.inner();
        if inner.tray.is_some() {
            return;
        }
        match new_tray(app.clone(), inner.on) {
            Ok(tray) => inner.tray = Some(tray),
            Err(error) => {
                eprintln!("no tray icon, so no click-through: {error}");
                inner.no_way_back = true;
                inner.set(false);
            }
        }
    }

    pub fn toggle(&self) {
        let mut inner = self.inner();
        let on = !inner.on && inner.has_way_back();
        inner.set(on);
    }
}

impl Inner {
    /// Windows makes the tray even while Explorer is not there to show it, and shows it later.
    fn has_way_back(&self) -> bool {
        !self.no_way_back && self.tray.as_ref().is_none_or(|tray| tray.host_shown() != Some(false))
    }

    fn set(&mut self, on: bool) {
        if let Some(Err(error)) = self.window.as_ref().map(|window| window.set_click_through(on)) {
            // The window stays as it was, and so do the button and the tray.
            eprintln!("click-through: {error}");
            return;
        }
        self.on = on;
        if let Some(tray) = &self.tray {
            tray.set_menu(items(on));
        }
    }
}

fn new_tray(app: AppHandle<State>, on: bool) -> Result<Tray, TrayError> {
    let spec = TraySpec::new("dev.eql.dps", crate::TITLE, icon())
        .tooltip(crate::TITLE)
        .menu(items(on))
        .menu_on_primary_click(true);
    Tray::new(spec, move |event| {
        // Runs on the tray's own thread.
        if let TrayEvent::Menu(id) = event {
            app.update(move |state, tx| pick(state, tx, &id));
        }
    })
}

fn items(on: bool) -> Vec<TrayItem> {
    vec![TrayItem::check(CLICK_THROUGH, "穿透", on), TrayItem::Separator, TrayItem::action(QUIT, "結束")]
}

/// The tray's menu as it is now.
pub fn menu(state: &State) -> Vec<TrayItem> {
    items(state.click_through.is_on())
}

/// What choosing the item with this id does.
pub fn pick(state: &mut State, tx: &mut Tx, id: &str) {
    match id {
        CLICK_THROUGH => state.toggle_click_through(),
        // Not `quit`: that skips `on_close`, which stops the translation server.
        QUIT => tx.close_window(),
        _ => {}
    }
}

/// Three bars of a damage chart on a dark tile. A stand-in until the app has an icon (NH-202).
fn icon() -> TrayIcon {
    const TILE: [u8; 4] = [0x1c, 0x1c, 0x20, 0xff];
    const BAR: [u8; 4] = [0xf2, 0xb8, 0x4b, 0xff];
    /// Top row and length of each bar.
    const BARS: [(u32, u32); 3] = [(6, 22), (14, 15), (22, 9)];
    let pixels = (0..ICON * ICON).flat_map(|i| {
        let (x, y) = (i % ICON, i / ICON);
        let bar = BARS.iter().any(|&(top, long)| (top..top + 5).contains(&y) && (5..5 + long).contains(&x));
        if bar { BAR } else { TILE }
    });
    TrayIcon::rgba(ICON, ICON, pixels.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_off_without_a_tray_to_turn_it_off_with() {
        let click_through = ClickThrough::default();
        click_through.toggle();
        assert!(click_through.is_on());
        let mut inner = click_through.inner();
        inner.no_way_back = true;
        inner.set(false);
        drop(inner);
        click_through.toggle();
        assert!(!click_through.is_on());
        assert!(!click_through.is_available());
    }
}
