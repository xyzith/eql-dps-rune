use std::path::{Path, PathBuf};

use crate::tail::Tail;

/// Something that reads the log. The hub reads the file once and hands every line to every plugin,
/// so one window's poll never swallows lines another window needs.
pub trait LogPlugin {
    /// A log was opened. `window` is the complete lines of the last `SCAN_BYTES`, oldest first.
    /// They are history: later lines arrive through `lines`.
    fn open(&mut self, path: &Path, window: &[String]);
    fn lines(&mut self, lines: &[String]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    Missing,
    Following,
    Stopped,
    AutoClearStopped,
}

impl Follow {
    pub fn label(self) -> &'static str {
        match self {
            Follow::Missing => "找不到 log",
            Follow::Following => "跟著新行",
            Follow::Stopped => "已停下",
            Follow::AutoClearStopped => "已停止自動清：截完後檔案立刻又超過上限，中間沒有新句子",
        }
    }
}

/// No new bytes for this long and the status says the log stopped.
pub const STOPPED_AFTER_MS: u64 = 8_000;

pub struct Hub {
    tail: Option<Tail>,
    log_path: String,
    follow: Follow,
    last_growth_ms: Option<u64>,
    anchor: bool,
    auto_clear: bool,
}

impl Default for Hub {
    fn default() -> Self {
        Self::empty()
    }
}

impl Hub {
    pub fn empty() -> Self {
        Self { tail: None, log_path: String::new(), follow: Follow::Missing, last_growth_ms: None, anchor: false, auto_clear: false }
    }

    /// Whether a log past `CLEAR_BYTES` is emptied once the game writes to it. Off unless the
    /// user asks for it; kept for later logs.
    pub fn set_auto_clear(&mut self, on: bool) {
        self.auto_clear = on;
        if let Some(tail) = &mut self.tail {
            tail.set_auto_clear(on);
        }
    }

    pub fn log_path(&self) -> &str {
        &self.log_path
    }

    pub fn follow(&self) -> Follow {
        self.follow
    }

    /// Scans the window of `path` and hands it to every plugin. A missing file still tells the plugins,
    /// with an empty window, so they can reset.
    pub fn open_path(&mut self, path: PathBuf, plugins: &mut [&mut dyn LogPlugin]) -> std::io::Result<()> {
        self.log_path = path.display().to_string();
        if !path.exists() {
            for plugin in plugins.iter_mut() {
                plugin.open(&path, &[]);
            }
            self.tail = None;
            self.follow = Follow::Missing;
            return Ok(());
        }
        let mut tail = Tail::open(path.clone());
        tail.set_auto_clear(self.auto_clear);
        let window = tail.scan_window()?;
        for plugin in plugins.iter_mut() {
            plugin.open(&path, &window);
        }
        self.open_tail(tail);
        Ok(())
    }

    /// Follows an already scanned tail. Tests use it to pick small limits.
    pub fn open_tail(&mut self, tail: Tail) {
        self.tail = Some(tail);
        self.follow = Follow::Following;
        self.anchor = true;
    }

    pub fn poll(&mut self, now_ms: u64, plugins: &mut [&mut dyn LogPlugin]) {
        if self.anchor {
            self.last_growth_ms = Some(now_ms);
            self.anchor = false;
            self.follow = Follow::Following;
        }
        let Some(tail) = self.tail.as_mut() else {
            self.follow = Follow::Missing;
            return;
        };
        let outcome = match tail.poll() {
            Ok(outcome) => outcome,
            Err(_) => {
                self.follow = Follow::Missing;
                return;
            }
        };
        if !outcome.exists {
            self.follow = Follow::Missing;
            return;
        }
        if !outcome.lines.is_empty() {
            for plugin in plugins.iter_mut() {
                plugin.lines(&outcome.lines);
            }
        }
        if outcome.auto_clear_stopped {
            self.follow = Follow::AutoClearStopped;
            return;
        }
        if outcome.grew {
            self.last_growth_ms = Some(now_ms);
            self.follow = Follow::Following;
        } else if self.last_growth_ms.is_some_and(|start| now_ms.saturating_sub(start) >= STOPPED_AFTER_MS) {
            self.follow = Follow::Stopped;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[derive(Default)]
    struct Seen {
        opened: Vec<String>,
        lines: Vec<String>,
    }

    impl LogPlugin for Seen {
        fn open(&mut self, _path: &Path, window: &[String]) {
            self.opened = window.to_vec();
            self.lines.clear();
        }
        fn lines(&mut self, lines: &[String]) {
            self.lines.extend_from_slice(lines);
        }
    }

    #[test]
    fn every_plugin_sees_the_window_and_every_new_line_once() {
        let path = std::env::temp_dir().join(format!("eql-log-hub-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "[Mon Oct 26 00:00:00 2026] old\n").unwrap();
        let (mut a, mut b) = (Seen::default(), Seen::default());
        let mut hub = Hub::empty();
        hub.open_path(path.clone(), &mut [&mut a, &mut b]).unwrap();
        assert_eq!(a.opened, vec!["[Mon Oct 26 00:00:00 2026] old".to_string()]);
        assert_eq!(b.opened, a.opened);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:01 2026] new").unwrap();
        drop(file);
        hub.poll(0, &mut [&mut a, &mut b]);
        hub.poll(500, &mut [&mut a, &mut b]);
        assert_eq!(a.lines, vec!["[Mon Oct 26 00:00:01 2026] new".to_string()]);
        assert_eq!(b.lines, a.lines);
        assert_eq!(hub.follow(), Follow::Following);
        hub.poll(500 + STOPPED_AFTER_MS, &mut [&mut a, &mut b]);
        assert_eq!(hub.follow(), Follow::Stopped);
        assert_eq!(hub.follow().label(), "已停下");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_big_log_is_emptied_only_when_asked_also_the_next_one() {
        let big = |name: &str| {
            let path = std::env::temp_dir().join(format!("eqlog_{name}_{}.txt", std::process::id()));
            std::fs::File::create(&path).unwrap().set_len(crate::tail::CLEAR_BYTES + 1).unwrap();
            path
        };
        let len = |path: &Path| std::fs::metadata(path).unwrap().len();
        let new_line = |path: &Path| writeln!(std::fs::OpenOptions::new().append(true).open(path).unwrap()).unwrap();
        let (first, second) = (big("big-1"), big("big-2"));
        let mut hub = Hub::empty();
        hub.open_path(first.clone(), &mut []).unwrap();
        hub.poll(0, &mut []);
        assert_eq!(len(&first), crate::tail::CLEAR_BYTES + 1);
        hub.set_auto_clear(true);
        new_line(&first);
        hub.poll(1000, &mut []);
        assert_eq!(len(&first), 0);
        hub.open_path(second.clone(), &mut []).unwrap();
        new_line(&second);
        hub.poll(2000, &mut []);
        assert_eq!(len(&second), 0);
        let _ = (std::fs::remove_file(&first), std::fs::remove_file(&second));
    }

    #[test]
    fn missing_log_still_resets_the_plugins() {
        let path = std::env::temp_dir().join(format!("eql-log-hub-absent-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut seen = Seen { opened: vec!["stale".into()], lines: vec!["stale".into()] };
        let mut hub = Hub::empty();
        hub.open_path(path, &mut [&mut seen]).unwrap();
        hub.poll(0, &mut [&mut seen]);
        assert!(seen.opened.is_empty() && seen.lines.is_empty());
        assert_eq!(hub.follow().label(), "找不到 log");
    }
}
