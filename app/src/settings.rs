//! The files in the config folder. The two `.txt` files are the ones the old EQL DPS wrote, so an
//! existing install carries over. Nothing about fights or chat goes in here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs};

use serde::{Deserialize, Deserializer, Serialize};

use crate::columns::{Col, Columns, MIN_WIDTH};

const FOLDER: &str = "dev.eql.dps";
const LOG_PATH: &str = "log-path.txt";
const ON_TOP: &str = "always-on-top.txt";
const CLEAR_LOG: &str = "clear-log.txt";
const LOOK: &str = "look.json";
/// Under the local (not roaming) app data folder: the translation model is several GB.
const MODELS: &str = "models";

pub const OPACITY_MIN: u8 = 0;
pub const OPACITY_MAX: u8 = 100;
const OPACITY_DEFAULT: u8 = 82;

pub const ZOOM_MIN: u8 = 80;
pub const ZOOM_MAX: u8 = 200;
pub const ZOOM_DEFAULT: u8 = 120;
/// What one press of a zoom button adds or takes off.
pub const ZOOM_STEP: u8 = 10;

/// How the window looks on this machine: `look.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Percent, background only.
    pub opacity: u8,
    /// Percent, everything in the window.
    #[serde(deserialize_with = "any_number")]
    pub zoom: u8,
    pub columns: Columns,
    /// Damage categories of the person column that show their details: `近戰`, or `寵物 近戰` for every pet.
    pub open_categories: BTreeSet<String>,
}

/// Any number, so that one too large for the field does not reset the rest of the file. It becomes
/// the nearest the field can hold.
fn any_number<'de, D: Deserializer<'de>>(from: D) -> Result<u8, D::Error> {
    Ok(f64::deserialize(from)?.round() as u8)
}

impl Default for Look {
    fn default() -> Self {
        Self { opacity: OPACITY_DEFAULT, zoom: ZOOM_DEFAULT, columns: Columns::default(), open_categories: BTreeSet::new() }
    }
}

impl Look {
    /// Alpha of the window's background.
    pub fn background(&self) -> f32 {
        f32::from(self.opacity) / 100.0
    }

    /// How many times its plain size everything is drawn.
    pub fn scale(&self) -> f32 {
        f32::from(self.zoom) / 100.0
    }

    /// The narrowest a column gets, in the zoomed view's points. On screen it is the same at every
    /// zoom, so changing the zoom leaves the columns' shares alone.
    fn min_column(&self) -> f32 {
        MIN_WIDTH * f32::from(ZOOM_DEFAULT) / f32::from(self.zoom)
    }

    /// `Columns::widths` at this zoom; `window` is in the zoomed view's points.
    pub fn column_widths(&self, window: f32) -> Vec<(Col, f32)> {
        self.columns.widths(window, self.min_column())
    }

    /// `Columns::resize` at this zoom; `width` and `window` are in the zoomed view's points.
    pub fn resize_column(&mut self, left: Col, right: Col, width: f32, window: f32) {
        let min = self.min_column();
        self.columns.resize(left, right, width, window, min);
    }
}

/// Reads and writes one config folder. Write errors are ignored: the app works without its settings.
#[derive(Clone)]
pub struct Settings {
    dir: PathBuf,
}

impl Settings {
    /// An empty `dir` keeps nothing.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `%APPDATA%\dev.eql.dps`, or the XDG folder on Linux.
    pub fn default_dir() -> PathBuf {
        app_folder("APPDATA", "XDG_CONFIG_HOME", ".config").unwrap_or_default()
    }

    /// `None` when nothing is kept.
    pub fn dir(&self) -> Option<&Path> {
        (!self.dir.as_os_str().is_empty()).then_some(self.dir.as_path())
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.dir()?.join(file)).ok()
    }

    fn write(&self, file: &str, text: &str) {
        let Some(dir) = self.dir() else { return };
        let _ = fs::create_dir_all(dir);
        let _ = fs::write(dir.join(file), text);
    }

    pub fn log_path(&self) -> Option<PathBuf> {
        let text = self.read(LOG_PATH)?;
        let path = text.trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    pub fn save_log_path(&self, path: &Path) {
        self.write(LOG_PATH, &path.to_string_lossy());
    }

    pub fn on_top(&self) -> bool {
        self.read(ON_TOP).is_none_or(|text| text.trim() != "0")
    }

    pub fn save_on_top(&self, on: bool) {
        self.write(ON_TOP, if on { "1" } else { "0" });
    }

    /// Whether a log past 50 MB is emptied. Only an explicit `1` turns it on: what it deletes is gone.
    pub fn clear_log(&self) -> bool {
        self.read(CLEAR_LOG).is_some_and(|text| text.trim() == "1")
    }

    pub fn save_clear_log(&self, on: bool) {
        self.write(CLEAR_LOG, if on { "1" } else { "0" });
    }

    /// `has_chat`: whether this window has a chat column.
    pub fn look(&self, has_chat: bool) -> Look {
        let mut look: Look = self.read(LOOK).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        look.opacity = look.opacity.clamp(OPACITY_MIN, OPACITY_MAX);
        look.zoom = look.zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        look.columns.has_chat = has_chat;
        look.columns.repair();
        look
    }

    pub fn save_look(&self, look: &Look) {
        if let Ok(text) = serde_json::to_string_pretty(look) {
            self.write(LOOK, &text);
        }
    }
}

/// Where the bundled translation model is kept: `%LOCALAPPDATA%\dev.eql.dps\models`, or the XDG
/// folder on Linux.
pub fn models_dir() -> Option<PathBuf> {
    app_folder("LOCALAPPDATA", "XDG_DATA_HOME", ".local/share").map(|dir| dir.join(MODELS))
}

/// This app's folder in the first of these that is set: a Windows variable, an XDG one, or a folder
/// under home.
fn app_folder(windows: &str, xdg: &str, under_home: &str) -> Option<PathBuf> {
    let set = |name: &str| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    set(windows)
        .or_else(|| set(xdg))
        .or_else(|| set("HOME").map(|home| home.join(under_home)))
        .map(|base| base.join(FOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::columns::{Col, Column};

    fn temp(name: &str) -> Settings {
        let dir = env::temp_dir().join(format!("eql-dps-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Settings::new(dir)
    }

    /// The uninstaller deletes the app data in the folder `bundle.json` names.
    #[test]
    fn the_installer_names_the_same_folder() {
        let bundle: serde_json::Value = serde_json::from_str(include_str!("../../installer/bundle.json")).unwrap();
        assert_eq!(bundle["id"], FOLDER);
    }

    #[test]
    fn a_missing_folder_reads_as_defaults_and_is_made_on_write() {
        let settings = temp("missing");
        assert_eq!(settings.log_path(), None);
        assert!(settings.on_top());
        assert_eq!(settings.look(false), Look::default());
        settings.save_on_top(false);
        assert!(!settings.on_top());
        assert!(!settings.clear_log());
        settings.save_clear_log(true);
        assert!(settings.clear_log());
        settings.save_log_path(Path::new("/logs/eqlog_Rowan_freeport.txt"));
        assert_eq!(settings.log_path(), Some(PathBuf::from("/logs/eqlog_Rowan_freeport.txt")));
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn a_look_file_with_bad_values_is_repaired() {
        let settings = temp("bad-look");
        settings.write(LOOK, r#"{"opacity": 130, "columns": {"fights": {"on": false, "weight": -4}, "lists": {"on": false}, "person": {"on": false}}}"#);
        let look = settings.look(false);
        assert_eq!(look.opacity, OPACITY_MAX);
        assert_eq!(look.columns, Columns { fights: Column { on: false, weight: 18.0 }, ..look.columns.clone() });
        assert_eq!(look.columns.shown().len(), 1);
        settings.write(LOOK, "{\"opacity\": ");
        assert_eq!(settings.look(false), Look::default());
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn a_saved_zoom_out_of_range_is_clamped_and_the_rest_is_kept() {
        let settings = temp("zoom");
        for (saved, zoom) in [("300", ZOOM_MAX), ("-5", ZOOM_MIN), ("1e9", ZOOM_MAX), ("90", 90)] {
            settings.write(LOOK, &format!(r#"{{"opacity": 40, "zoom": {saved}}}"#));
            let look = settings.look(false);
            assert_eq!((look.zoom, look.opacity), (zoom, 40), "{saved}");
        }
        settings.write(LOOK, r#"{"opacity": 40}"#);
        assert_eq!(settings.look(false).zoom, ZOOM_DEFAULT);
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn open_categories_are_kept_and_a_file_without_them_has_none() {
        let settings = temp("categories");
        let look = Look { open_categories: ["近戰", "寵物 法術"].map(String::from).into(), ..Look::default() };
        settings.save_look(&look);
        assert_eq!(settings.look(false), look);
        settings.write(LOOK, r#"{"opacity": 40}"#);
        assert!(settings.look(false).open_categories.is_empty());
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn the_zoom_leaves_the_shares_alone_even_at_the_minimum() {
        let mut look = Look::default();
        look.columns.fights.weight = 1.0;
        let shares = |look: &Look| {
            let gaps = 2.0 * crate::columns::SPLITTER;
            let widths = look.column_widths(1300.0 / look.scale() + gaps);
            widths.into_iter().map(|(_, width)| (width * look.scale()).round()).collect::<Vec<_>>()
        };
        let before = shares(&look);
        for zoom in [ZOOM_MIN, ZOOM_MAX] {
            look.zoom = zoom;
            assert_eq!(shares(&look), before, "{zoom}%");
        }
    }

    #[test]
    fn a_window_with_only_chat_falls_back_when_there_is_no_chat() {
        let settings = temp("only-chat");
        let off = r#"{"on": false}"#;
        settings.write(LOOK, &format!(r#"{{"columns": {{"fights": {off}, "lists": {off}, "person": {off}}}}}"#));
        assert_eq!(settings.look(true).columns.shown(), [Col::Chat]);
        assert_eq!(settings.look(false).columns.shown(), [Col::Lists]);
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn without_a_folder_nothing_is_kept() {
        let settings = Settings::new(PathBuf::new());
        settings.save_on_top(false);
        assert!(settings.on_top());
    }
}
