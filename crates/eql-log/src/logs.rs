use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const DEFAULT_LOG_DIR: &str =
    r"C:\Users\Public\Daybreak Game Company\Installed Games\EverQuest Legends\Logs";

/// `eqlog_<character>_<server>.txt` split into character and server.
fn character_and_server(path: &Path) -> Option<(String, String)> {
    let raw = path.file_name()?.to_str()?;
    // Unix Path::file_name keeps `\`, so a Windows log path is one component.
    let name = raw.rsplit('\\').next()?;
    let rest = name.strip_prefix("eqlog_")?;
    let stem = rest.strip_suffix(".txt")?;
    let (character, server) = stem.split_once('_')?;
    if character.is_empty() || server.is_empty() {
        None
    } else {
        Some((character.to_string(), server.to_string()))
    }
}

pub fn character_from_path(path: &Path) -> Option<String> {
    character_and_server(path).map(|(character, _)| character)
}

/// One character's log in the log folder. Each character the game logs in as writes its own file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogFile {
    pub path: PathBuf,
    pub character: String,
    pub server: String,
    pub modified: SystemTime,
}

/// Every character log in `dir`, last written first. Other files in the folder (`dbg.txt`, …) are left out.
pub fn list_logs(dir: &Path) -> Vec<LogFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut logs: Vec<LogFile> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            let (character, server) = character_and_server(&path)?;
            // Not entry.metadata(): on Windows that is the folder's copy, which can lag behind a file the game holds open.
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            Some(LogFile { path, character, server, modified })
        })
        .collect();
    logs.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    logs
}

pub fn newest_log(dir: &Path) -> Option<PathBuf> {
    list_logs(dir).into_iter().next().map(|log| log.path)
}

/// Same file in the same folder. Windows file names ignore case.
fn same_name(a: &Path, b: &Path) -> bool {
    match (a.file_name().and_then(|n| n.to_str()), b.file_name().and_then(|n| n.to_str())) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

/// The character log to follow instead of `current`: the newest one in the same folder,
/// when it was written after `current` (or `current` is gone). `None` keeps `current`.
pub fn newer_log(current: &Path) -> Option<PathBuf> {
    let dir = current.parent()?;
    let newest = list_logs(dir).into_iter().next()?;
    if same_name(&newest.path, current) {
        return None;
    }
    match fs::metadata(current).and_then(|meta| meta.modified()) {
        Ok(modified) if newest.modified <= modified => None,
        _ => Some(newest.path),
    }
}

#[test]
fn default_dir_and_character_come_from_the_filename() {
    assert_eq!(
        DEFAULT_LOG_DIR,
        r"C:\Users\Public\Daybreak Game Company\Installed Games\EverQuest Legends\Logs"
    );
    let ken = character_from_path(std::path::Path::new(r"C:\Logs\eqlog_Brakka_legends.txt")).unwrap();
    assert_eq!(ken, "Brakka");
    assert!(character_from_path(std::path::Path::new("notes.txt")).is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eql-logs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_at(dir: &Path, name: &str, secs: u64) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, "x\n").unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs)).unwrap();
        path
    }

    #[test]
    fn list_logs_keeps_character_logs_newest_first() {
        let dir = temp_dir("list");
        write_at(&dir, "eqlog_Rowan_freeport.txt", 10);
        write_at(&dir, "eqlog_Tamsin_freeport.txt", 20);
        write_at(&dir, "dbg.txt", 30);
        write_at(&dir, "Sky.txt", 40);
        let logs = list_logs(&dir);
        let names: Vec<(&str, &str)> = logs.iter().map(|l| (l.character.as_str(), l.server.as_str())).collect();
        assert_eq!(names, vec![("Tamsin", "freeport"), ("Rowan", "freeport")]);
        assert_eq!(newest_log(&dir).unwrap(), dir.join("eqlog_Tamsin_freeport.txt"));
        assert!(list_logs(&dir.join("missing")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn newer_log_moves_to_the_character_written_last() {
        let dir = temp_dir("newer");
        let rowan = write_at(&dir, "eqlog_Rowan_freeport.txt", 10);
        let tamsin = write_at(&dir, "eqlog_Tamsin_freeport.txt", 20);
        write_at(&dir, "dbg.txt", 30);
        // Logged out of Rowan, now on Tamsin.
        assert_eq!(newer_log(&rowan), Some(tamsin.clone()));
        assert_eq!(newer_log(&tamsin), None);
        // Back on Rowan.
        write_at(&dir, "eqlog_Rowan_freeport.txt", 40);
        assert_eq!(newer_log(&tamsin), Some(rowan.clone()));
        assert_eq!(newer_log(&rowan), None);
        // A log that was deleted gives way to whatever is there.
        assert_eq!(newer_log(&dir.join("eqlog_Gone_freeport.txt")), Some(rowan));
        let _ = fs::remove_dir_all(&dir);
    }
}
