//! The files in the config folder. The two `.txt` files are the ones the old EQL DPS wrote, so an
//! existing install carries over. Nothing about fights or chat goes in here.

use std::path::{Path, PathBuf};
use std::{env, fs};

use serde::{Deserialize, Serialize};

use crate::columns::Columns;

const FOLDER: &str = "dev.eql.dps";
const LOG_PATH: &str = "log-path.txt";
const ON_TOP: &str = "always-on-top.txt";
const LOOK: &str = "look.json";

pub const OPACITY_MIN: u8 = 15;
pub const OPACITY_MAX: u8 = 100;
const OPACITY_DEFAULT: u8 = 82;

/// How the window looks on this machine: `look.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Percent, background only.
    pub opacity: u8,
    pub columns: Columns,
}

impl Default for Look {
    fn default() -> Self {
        Self { opacity: OPACITY_DEFAULT, columns: Columns::default() }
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
        let set = |name: &str| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        set("APPDATA")
            .or_else(|| set("XDG_CONFIG_HOME"))
            .or_else(|| set("HOME").map(|home| home.join(".config")))
            .map(|base| base.join(FOLDER))
            .unwrap_or_default()
    }

    fn read(&self, file: &str) -> Option<String> {
        if self.dir.as_os_str().is_empty() {
            return None;
        }
        fs::read_to_string(self.dir.join(file)).ok()
    }

    fn write(&self, file: &str, text: &str) {
        if self.dir.as_os_str().is_empty() {
            return;
        }
        let _ = fs::create_dir_all(&self.dir);
        let _ = fs::write(self.dir.join(file), text);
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

    pub fn look(&self) -> Look {
        let mut look: Look = self.read(LOOK).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        look.opacity = look.opacity.clamp(OPACITY_MIN, OPACITY_MAX);
        look.columns.repair();
        look
    }

    pub fn save_look(&self, look: &Look) {
        if let Ok(text) = serde_json::to_string_pretty(look) {
            self.write(LOOK, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::columns::Column;

    fn temp(name: &str) -> Settings {
        let dir = env::temp_dir().join(format!("eql-dps-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Settings::new(dir)
    }

    #[test]
    fn a_missing_folder_reads_as_defaults_and_is_made_on_write() {
        let settings = temp("missing");
        assert_eq!(settings.log_path(), None);
        assert!(settings.on_top());
        assert_eq!(settings.look(), Look::default());
        settings.save_on_top(false);
        assert!(!settings.on_top());
        settings.save_log_path(Path::new("/logs/eqlog_Rowan_freeport.txt"));
        assert_eq!(settings.log_path(), Some(PathBuf::from("/logs/eqlog_Rowan_freeport.txt")));
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn a_look_file_with_bad_values_is_repaired() {
        let settings = temp("bad-look");
        settings.write(LOOK, r#"{"opacity": 3, "columns": {"fights": {"on": false, "weight": -4}, "lists": {"on": false}, "person": {"on": false}}}"#);
        let look = settings.look();
        assert_eq!(look.opacity, OPACITY_MIN);
        assert_eq!(look.columns, Columns { fights: Column { on: false, weight: 18.0 }, ..look.columns.clone() });
        assert_eq!(look.columns.shown().len(), 1);
        settings.write(LOOK, "{\"opacity\": ");
        assert_eq!(settings.look(), Look::default());
        let _ = fs::remove_dir_all(&settings.dir);
    }

    #[test]
    fn without_a_folder_nothing_is_kept() {
        let settings = Settings::new(PathBuf::new());
        settings.save_on_top(false);
        assert!(settings.on_top());
    }
}
