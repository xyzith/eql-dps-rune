use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use crate::logs::character_from_path;

pub const SCAN_BYTES: u64 = 8 * 1024 * 1024;
pub const CLEAR_BYTES: u64 = 50 * 1024 * 1024;

pub struct Tail {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    clear_at: u64,
    scan_bytes: u64,
    auto_clear_enabled: bool,
    armed_runaway: bool,
    auto_clear_stopped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollOutcome {
    pub exists: bool,
    pub lines: Vec<String>,
    pub grew: bool,
    pub auto_clear_stopped: bool,
}

impl Tail {
    pub fn open(path: PathBuf) -> Self {
        Self::with_limits(path, CLEAR_BYTES, SCAN_BYTES)
    }

    /// Whether `poll` empties the file once it is past the limit and a new line came in. No effect
    /// on a file that is not a character log.
    pub fn set_auto_clear(&mut self, on: bool) {
        self.auto_clear_enabled = on && character_from_path(&self.path).is_some();
        self.auto_clear_stopped = false;
        self.armed_runaway = false;
    }

    /// Never empties the file unless `set_auto_clear` turns that on: the log is the player's own record.
    pub fn with_limits(path: PathBuf, clear_at: u64, scan_bytes: u64) -> Self {
        Self {
            path,
            offset: 0,
            partial: Vec::new(),
            clear_at,
            scan_bytes,
            auto_clear_enabled: false,
            armed_runaway: false,
            auto_clear_stopped: false,
        }
    }

    /// Complete lines in the last `scan_bytes`, without `\r`. Later polls start at the end of the file.
    /// A window that starts mid-line drops that first piece; a trailing half line waits for `poll`.
    pub fn scan_window(&mut self) -> std::io::Result<Vec<String>> {
        let meta = match std::fs::metadata(&self.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let len = meta.len();
        let start = len.saturating_sub(self.scan_bytes);
        let mut file = File::open(&self.path)?;
        let read_at = if start > 0 { start - 1 } else { 0 };
        file.seek(SeekFrom::Start(read_at))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        self.offset = len;

        let (line_aligned, window) = if start > 0 {
            match bytes.split_first() {
                Some((prev, rest)) => (*prev == b'\n', rest),
                None => (false, &bytes[..]),
            }
        } else {
            (false, &bytes[..])
        };
        if start > 0 && !window.contains(&b'\n') {
            self.partial.clear();
            return Ok(Vec::new());
        }

        let mut body = window;
        if start > 0 && !line_aligned {
            if let Some(index) = body.iter().position(|byte| *byte == b'\n') {
                body = &body[index + 1..];
            }
        }
        let Some(last_nl) = body.iter().rposition(|byte| *byte == b'\n') else {
            self.partial = body.to_vec();
            return Ok(Vec::new());
        };
        self.partial = body[last_nl + 1..].to_vec();
        let text = latin1(&body[..last_nl]);
        if text.is_empty() {
            return Ok(Vec::new());
        }
        Ok(text.split('\n').map(|line| line.trim_end_matches('\r').to_string()).collect())
    }

    pub fn poll(&mut self) -> std::io::Result<PollOutcome> {
        let meta = match std::fs::metadata(&self.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(PollOutcome { exists: false, lines: Vec::new(), grew: false, auto_clear_stopped: false });
            }
            Err(err) => return Err(err),
        };
        let len = meta.len();
        if len < self.offset {
            self.offset = len;
            self.partial.clear();
            return Ok(PollOutcome { exists: true, lines: Vec::new(), grew: false, auto_clear_stopped: self.auto_clear_stopped });
        }
        let mut grew = false;
        if len > self.offset {
            let mut file = File::open(&self.path)?;
            file.seek(SeekFrom::Start(self.offset))?;
            let mut buf = vec![0u8; (len - self.offset) as usize];
            file.read_exact(&mut buf)?;
            self.partial.extend_from_slice(&buf);
            self.offset = len;
            grew = true;
        }
        let mut lines = Vec::new();
        while let Some(index) = self.partial.iter().position(|byte| *byte == b'\n') {
            let mut raw: Vec<u8> = self.partial.drain(..=index).collect();
            raw.pop();
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            lines.push(latin1(&raw));
        }
        if !lines.is_empty() {
            self.armed_runaway = false;
        }
        self.maybe_truncate(len, !lines.is_empty())?;
        Ok(PollOutcome {
            exists: true,
            lines,
            grew,
            auto_clear_stopped: self.auto_clear_stopped,
        })
    }

    fn maybe_truncate(&mut self, len: u64, complete_line: bool) -> std::io::Result<()> {
        if !(self.auto_clear_enabled && len > self.clear_at) {
            return Ok(());
        }
        // Nothing new: this may be a backup, which the game no longer writes to.
        if !complete_line {
            if self.armed_runaway {
                self.auto_clear_enabled = false;
                self.auto_clear_stopped = true;
            }
            return Ok(());
        }
        let file = OpenOptions::new().write(true).open(&self.path)?;
        file.set_len(0)?;
        self.offset = 0;
        self.partial.clear();
        self.armed_runaway = true;
        Ok(())
    }
}

pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("eql-log-{name}-{}", std::process::id()));
        path
    }

    /// Named like a character log, the only kind that may be emptied.
    fn temp_log(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("eqlog_{name}_{}.txt", std::process::id()))
    }

    #[test]
    fn scan_bytes_is_eight_mebibytes() {
        assert_eq!(SCAN_BYTES, 8 * 1024 * 1024);
    }

    #[test]
    fn clear_bytes_is_fifty_mebibytes() {
        assert_eq!(CLEAR_BYTES, 50 * 1024 * 1024);
    }

    #[test]
    fn partial_line_waits_for_newline_and_shrink_jumps_to_the_new_end() {
        let path = temp_path("partial");
        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::File::create(&path).unwrap();
        write!(file, "[Mon Oct 26 00:00:00 2026] Brakka hits a bat").unwrap();
        let mut tail = Tail::open(path.clone());
        let first = tail.poll().unwrap();
        assert!(first.exists);
        assert!(first.lines.is_empty());
        write!(file, " for 10 points of damage.\n").unwrap();
        let second = tail.poll().unwrap();
        assert_eq!(second.lines.len(), 1);
        assert!(second.grew);
        drop(file);
        let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(0).unwrap();
        let shrunk = tail.poll().unwrap();
        assert!(shrunk.lines.is_empty());
        write!(file, "[Mon Oct 26 00:00:01 2026] Odessa hits a bat for 2 points of damage.\n").unwrap();
        let after = tail.poll().unwrap();
        assert_eq!(after.lines.len(), 1);
        assert!(after.lines[0].contains("Odessa"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        let mut tail = Tail::open(path);
        assert!(tail.scan_window().unwrap().is_empty());
        let polled = tail.poll().unwrap();
        assert!(!polled.exists);
        assert!(polled.lines.is_empty());
    }

    #[test]
    fn window_drops_the_cut_first_line_and_poll_starts_at_the_end() {
        let path = temp_path("window");
        let _ = std::fs::remove_file(&path);
        let old = b"[Mon Oct 26 00:00:00 2026] old line\r\n";
        let pad = vec![b'x'; 40];
        let new = b"\n[Mon Oct 26 00:00:01 2026] new line\r\n";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(old);
        bytes.extend_from_slice(&pad);
        bytes.extend_from_slice(new);
        std::fs::write(&path, &bytes).unwrap();
        let mut tail = Tail::with_limits(path.clone(), 500, (new.len() + 5) as u64);
        let lines = tail.scan_window().unwrap();
        assert_eq!(lines, vec!["[Mon Oct 26 00:00:01 2026] new line".to_string()]);
        assert!(tail.poll().unwrap().lines.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn newline_aligned_window_keeps_its_first_line() {
        let path = temp_path("aligned");
        let _ = std::fs::remove_file(&path);
        let line = b"[Mon Oct 26 00:00:00 2026] edge line\n";
        let mut bytes = b"noise\n".to_vec();
        bytes.extend_from_slice(line);
        std::fs::write(&path, &bytes).unwrap();
        let mut tail = Tail::with_limits(path.clone(), 500, line.len() as u64);
        assert_eq!(tail.scan_window().unwrap(), vec!["[Mon Oct 26 00:00:00 2026] edge line".to_string()]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn trailing_half_line_waits_for_poll() {
        let path = temp_path("half");
        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::File::create(&path).unwrap();
        write!(file, "[Mon Oct 26 00:00:00 2026] wolf told you, 'Attacking a bat Mas").unwrap();
        let mut tail = Tail::open(path.clone());
        assert!(tail.scan_window().unwrap().is_empty());
        write!(file, "ter.'\n").unwrap();
        let polled = tail.poll().unwrap();
        assert_eq!(polled.lines.len(), 1);
        assert!(polled.lines[0].contains("Attacking a bat Master"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn over_the_limit_truncates_and_a_repeat_without_a_line_stops() {
        let path = temp_log("clear");
        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:00 2026] Brakka hits a bat for 1 points of damage.").unwrap();
        file.write_all(&vec![b'a'; 80]).unwrap();
        let mut tail = Tail::with_limits(path.clone(), 40, 20);
        tail.set_auto_clear(true);
        let polled = tail.poll().unwrap();
        assert_eq!(polled.lines.len(), 1);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        assert!(!polled.auto_clear_stopped);
        drop(file);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&vec![b'b'; 80]).unwrap();
        let again = tail.poll().unwrap();
        assert!(again.lines.is_empty());
        assert!(again.auto_clear_stopped);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 80);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn past_fifty_mebibytes_only_a_tail_told_to_clear_truncates() {
        let path = temp_log("fifty");
        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:00 2026] Brakka hits a bat for 1 points of damage.").unwrap();
        file.write_all(&vec![0u8; CLEAR_BYTES as usize + 1]).unwrap();
        let len = std::fs::metadata(&path).unwrap().len();
        let mut tail = Tail::open(path.clone());
        let polled = tail.poll().unwrap();
        assert_eq!(polled.lines.len(), 1);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        tail.set_auto_clear(true);
        tail.poll().unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len, "no new line yet");
        writeln!(file).unwrap();
        tail.poll().unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        let _ = std::fs::remove_file(&path);
    }
}
