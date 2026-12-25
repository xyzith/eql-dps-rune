//! The icon next to the Windows clock. It is the only way to turn click-through off again: the
//! window itself no longer gets any clicks then.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rune::{AppHandle, Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, WindowHandle};

use crate::state::State;

const CLICK_THROUGH: &str = "click-through";
const QUIT: &str = "quit";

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

/// The app icon, `assets/icon.ico`, in each of its bitmap sizes: Windows takes the one closest to
/// what the tray draws at the display's scale (16, 20, 24, 28 or 32 px from 100% to 200%).
pub fn icon() -> TrayIcon {
    let mut images = bitmaps(include_bytes!("../assets/icon.ico"));
    let (size, rgba) = images.next().expect("assets/icon.ico has bitmaps");
    images.fold(TrayIcon::rgba(size, size, rgba), |icon, (size, rgba)| icon.with_rgba(size, size, rgba))
}

/// Each square 32-bit bitmap in an `.ico` as straight RGBA rows, top down. `make-ico.py` writes
/// these up to 128 px; the PNG images are left out.
fn bitmaps(ico: &[u8]) -> impl Iterator<Item = (u32, Vec<u8>)> + '_ {
    let u16_at = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap());
    (0..usize::from(u16_at(4))).filter_map(move |i| {
        let entry = 6 + 16 * i;
        let (len, offset) = (u32_at(entry + 8) as usize, u32_at(entry + 12) as usize);
        let image = &ico[offset..offset + len];
        // A bitmap starts with its 40-byte header; its height counts the mask below the colours.
        if u32_at(offset) != 40 || u16_at(offset + 14) != 32 {
            return None;
        }
        let size = u32_at(offset + 4);
        let row = size as usize * 4;
        let colours = &image[40..40 + row * size as usize];
        // Rows go bottom up, in BGRA.
        let rgba = colours.chunks_exact(row).rev().flat_map(|row| row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        Some((size, rgba.collect()))
    })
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

    #[test]
    fn takes_every_bitmap_of_the_app_icon_top_row_first() {
        let images: Vec<_> = bitmaps(include_bytes!("../assets/icon.ico")).collect();
        let sizes: Vec<_> = images.iter().map(|(size, _)| *size).collect();
        assert_eq!(sizes, [16, 20, 24, 28, 32, 40, 48, 64, 128]);
        // Rows top down: the alpha matches icon.png's, which it would not upside down.
        let (size, rgba) = &images[sizes.len() - 1];
        let png = TrayIcon::from_png_resized(include_bytes!("../assets/icon.png"), *size).unwrap();
        let png = png.bitmaps().next().unwrap().rgba;
        let diff = rgba.iter().zip(png).skip(3).step_by(4).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>();
        assert!(diff / f64::from(size * size) < 8.0, "{}", diff / f64::from(size * size));
    }
}
