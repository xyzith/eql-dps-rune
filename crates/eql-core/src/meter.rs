use std::path::{Path, PathBuf};

use crate::fight::Session;
use crate::hub::{Follow, Hub, LogPlugin};
use crate::logs::{character_from_path, newest_log, DEFAULT_LOG_DIR};
use crate::scan::scan_notes;
use crate::snapshot::{view, UiSnap};
use crate::tail::Tail;

/// The fight side of the log, as a hub plugin.
pub struct Dps {
    session: Session,
}

impl Dps {
    pub fn new() -> Self {
        Self { session: Session::new("You") }
    }

    pub fn set_character(&mut self, name: &str) {
        self.session.switch_character(name);
    }

    pub fn note_master(&mut self, pet: &str) {
        self.session.note_master(pet);
    }

    pub fn session(&self) -> &Session {
        &self.session
    }
}

impl Default for Dps {
    fn default() -> Self {
        Self::new()
    }
}

impl LogPlugin for Dps {
    fn open(&mut self, path: &Path, window: &[String]) {
        if let Some(name) = character_from_path(path) {
            self.set_character(&name);
        }
        let notes = scan_notes(window);
        for line in notes.group {
            self.session.push_line(&line);
        }
        for line in notes.pet_lines {
            self.session.push_line(&line);
        }
        for line in notes.instance_lines {
            self.session.push_line(&line);
        }
        if let Some(line) = notes.zone_line {
            self.session.push_line(&line);
        }
        for line in notes.pending_instance_lines {
            self.session.push_line(&line);
        }
        self.session.restore_visit(notes.mote_points, notes.mote_counts, notes.fragment_counts);
        if let Some(stamp) = notes.last_stamp {
            self.session.note_seen(stamp);
        }
    }

    fn lines(&mut self, lines: &[String]) {
        for line in lines {
            self.session.push_line(line);
        }
    }
}

/// The hub plus the fight plugin. Other plugins ride along through the `_with` calls.
pub struct Meter {
    hub: Hub,
    dps: Dps,
}

impl Meter {
    pub fn empty() -> Self {
        Self { hub: Hub::empty(), dps: Dps::new() }
    }

    pub fn new() -> Self {
        let mut meter = Self::empty();
        if let Some(path) = newest_log(Path::new(DEFAULT_LOG_DIR)) {
            let _ = meter.open_path(path);
        }
        meter
    }

    pub fn set_character(&mut self, name: &str) {
        self.dps.set_character(name);
    }

    pub fn note_master(&mut self, pet: &str) {
        self.dps.note_master(pet);
    }

    /// See `Hub::set_auto_clear`.
    pub fn set_auto_clear(&mut self, on: bool) {
        self.hub.set_auto_clear(on);
    }

    pub fn open_tail(&mut self, tail: Tail) {
        self.hub.open_tail(tail);
    }

    pub fn open_path(&mut self, path: PathBuf) -> std::io::Result<()> {
        self.open_path_with(path, &mut [])
    }

    pub fn open_path_with(&mut self, path: PathBuf, others: &mut [&mut dyn LogPlugin]) -> std::io::Result<()> {
        let mut plugins: Vec<&mut dyn LogPlugin> = Vec::with_capacity(others.len() + 1);
        plugins.push(&mut self.dps);
        for other in others.iter_mut() {
            plugins.push(&mut **other);
        }
        self.hub.open_path(path, &mut plugins)
    }

    pub fn poll(&mut self, now_ms: u64) {
        self.poll_with(now_ms, &mut [])
    }

    pub fn poll_with(&mut self, now_ms: u64, others: &mut [&mut dyn LogPlugin]) {
        let mut plugins: Vec<&mut dyn LogPlugin> = Vec::with_capacity(others.len() + 1);
        plugins.push(&mut self.dps);
        for other in others.iter_mut() {
            plugins.push(&mut **other);
        }
        self.hub.poll(now_ms, &mut plugins)
    }

    pub fn log_path(&self) -> &str {
        self.hub.log_path()
    }

    pub fn follow(&self) -> Follow {
        self.hub.follow()
    }

    pub fn ui(&self, ids: &[u64], person: Option<&str>) -> UiSnap {
        let mut snap = view(self.dps.session(), ids, person);
        snap.log_path = self.hub.log_path().to_string();
        snap.status = self.hub.follow().label().to_string();
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan_masters;
    use crate::tail::{Tail, SCAN_BYTES};

    #[test]
    fn a_rider_plugin_gets_the_window_and_the_same_new_lines() {
        #[derive(Default)]
        struct Rider {
            window: usize,
            lines: Vec<String>,
        }
        impl LogPlugin for Rider {
            fn open(&mut self, _path: &Path, window: &[String]) {
                self.window = window.len();
            }
            fn lines(&mut self, lines: &[String]) {
                self.lines.extend_from_slice(lines);
            }
        }
        let path = std::env::temp_dir().join(format!("eqlog_Rowan_rider-{}.txt", std::process::id()));
        std::fs::write(&path, "[Mon Oct 26 00:00:00 2026] Mirel tells the guild, 'hi'\n").unwrap();
        let mut meter = Meter::empty();
        let mut rider = Rider::default();
        meter.open_path_with(path.clone(), &mut [&mut rider]).unwrap();
        assert_eq!(rider.window, 1);
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:01 2026] Rowan hits a bat for 10 points of damage.").unwrap();
        drop(file);
        meter.poll_with(0, &mut [&mut rider]);
        assert_eq!(rider.lines.len(), 1);
        assert_eq!(meter.ui(&[], None).fights[0].your_dps, 10);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_log_has_an_empty_list() {
        let mut meter = Meter::empty();
        let path = std::env::temp_dir().join(format!("eql-dps-absent-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        meter.open_path(path).unwrap();
        meter.poll(0);
        let snap = meter.ui(&[], None);
        assert_eq!(snap.status, "找不到 log");
        assert!(snap.fights.is_empty());
    }

    #[test]
    fn startup_scan_folds_the_pet_and_keeps_old_lines_out() {
        let path = std::env::temp_dir().join(format!("eql-dps-meter-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] a wolf told you, 'Attacking a bat Master.'\n[Mon Oct 26 00:00:01 2026] a wolf hits a bat for 15 points of damage.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        meter.poll(0);
        assert!(meter.ui(&[], None).fights.is_empty());
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:02 2026] a wolf hits a bat for 15 points of damage.").unwrap();
        meter.poll(1000);
        let snap = meter.ui(&[], None);
        assert_eq!(snap.status, "跟著新行");
        assert_eq!(snap.character, "You");
        assert_eq!(snap.fights.len(), 1);
        assert_eq!(snap.fights[0].your_dps, 15);
        meter.poll(1000 + 8000);
        let idle = meter.ui(&[], None);
        assert_eq!(idle.status, "已停下");
        assert_eq!(idle.fights.len(), 1);
        assert!(idle.fights[0].open);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_drops_a_charm_that_already_wore_off() {
        let path = std::env::temp_dir().join(format!("eql-dps-allure-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] a champion told you, 'Attacking a bat Master.'\n[Mon Oct 26 00:00:01 2026] Your Allure V spell has worn off of a champion.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.set_character("Rowan");
        meter.open_path(path.clone()).unwrap();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:02 2026] Rowan hits a bat for 10 points of damage.").unwrap();
        writeln!(file, "[Mon Oct 26 00:00:02 2026] a champion hits a bat for 40 points of damage.").unwrap();
        drop(file);
        meter.poll(0);
        let snap = meter.ui(&[], None);
        assert_eq!(snap.fights.len(), 1);
        assert_eq!(snap.fights[0].your_dps, 10);
        assert_eq!(snap.fights[0].damage_taken, 10);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn scan_keeps_the_group_and_a_named_mob_counts() {
        let path = std::env::temp_dir().join(format!("eqlog_Rowan_scan-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] You have joined the group.\n[Mon Oct 26 00:00:01 2026] Mirel has joined the group.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:02 2026] Rowan hits Terror for 10 points of damage.").unwrap();
        writeln!(file, "[Mon Oct 26 00:00:02 2026] Terror hits Mirel for 4 points of damage.").unwrap();
        drop(file);
        meter.poll(0);
        let snap = meter.ui(&[], None);
        assert_eq!(snap.character, "Rowan");
        assert_eq!(snap.fights.len(), 1);
        assert_eq!(snap.fights[0].name, "Terror");
        assert_eq!(snap.fights[0].your_dps, 10);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_continues_the_zone_clock() {
        let path = std::env::temp_dir().join(format!("eql-dps-zone-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] You have entered East Freeport.\n[Mon Oct 26 00:00:10 2026] You have entered The Plane of Sky.\n[Mon Oct 26 00:00:40 2026] Brakka hits a bat for 10 points of damage.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        let snap = meter.ui(&[], None);
        assert!(snap.fights.is_empty());
        assert_eq!(snap.zone, "The Plane of Sky");
        assert_eq!(snap.log_now - snap.zone_at, 30);
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:01:00 2026] You say, 'ready'.").unwrap();
        drop(file);
        meter.poll(1000);
        let later = meter.ui(&[], None);
        assert_eq!(later.zone, "The Plane of Sky");
        assert_eq!(later.log_now - later.zone_at, 50);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:01:05 2026] You have entered The Plane of Sky.").unwrap();
        drop(file);
        meter.poll(2000);
        let again = meter.ui(&[], None);
        assert_eq!(again.zone, "The Plane of Sky");
        assert_eq!(again.log_now - again.zone_at, 0);
        assert!(again.fights.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_labels_the_current_instance() {
        let path = std::env::temp_dir().join(format!("eqlog_Rowan_instance-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] You have entered The Plane of Fear.\n\
             [Mon Oct 26 00:00:10 2026] Player Rowan creating instance The Plane of Fear 3876.\n\
             [Mon Oct 26 00:00:20 2026] You have entered The Plane of Fear 3 (Fused).\n\
             [Mon Oct 26 00:00:40 2026] You say, 'in'.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        let snap = meter.ui(&[], None);
        assert!(snap.fights.is_empty());
        assert_eq!(snap.zone, "The Plane of Fear 3 (Fused) #3876");
        assert_eq!(snap.zone_label, "The Plane of Fear 3 (Fused)");
        assert_eq!(snap.log_now - snap.zone_at, 20);
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:50 2026] Rowan hits a scareling for 15 points of damage.").unwrap();
        drop(file);
        meter.poll(1000);
        let later = meter.ui(&[], None);
        assert_eq!(later.fights.len(), 1);
        assert_eq!(later.fights[0].zone, "The Plane of Fear 3 (Fused) #3876");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_sums_motes_after_the_last_zone() {
        let path = std::env::temp_dir().join(format!("eql-dps-mote-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] You have entered East Freeport.\n\
             [Mon Oct 26 00:00:01 2026] You looted a Mote of Infinite Potential from a bat's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:02 2026] You looted 2 Crystallized Sulfur from a crate.\n\
             [Mon Oct 26 00:00:10 2026] You have entered The Plane of Hate.\n\
             [Mon Oct 26 00:00:20 2026] You looted a Mote of Major Potential from a spite golem's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:21 2026] You looted a Mote of Lesser Potential from a kiraikuei's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:22 2026] You looted 10 Mote of Major Potential from a golem's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:23 2026] You looted 2 Crystallized Sulfur from a barrel.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        let snap = meter.ui(&[], None);
        assert_eq!(snap.zone, "The Plane of Hate");
        assert_eq!(snap.mote_points, 16 + 4 + 160);
        assert_eq!(rank_count(&snap, "Major"), 11);
        assert_eq!(rank_count(&snap, "Lesser"), 1);
        assert_eq!(rank_count(&snap, "Infinite"), 0);
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:30 2026] You looted a Mote of Greater Potential from an abhorrent's corpse and stored it in your currency").unwrap();
        writeln!(
            file,
            "[Mon Oct 26 00:00:31 2026] You hit a spite golem for 12 points of damage."
        )
        .unwrap();
        drop(file);
        meter.poll(1000);
        let farmed = meter.ui(&[], None);
        assert_eq!(farmed.mote_points, 16 + 4 + 160 + 32);
        assert_eq!(farmed.zones.len(), 1);
        assert_eq!(farmed.zones[0].name, "The Plane of Hate");
        assert_eq!(farmed.zones[0].mote_points, 16 + 4 + 160 + 32);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:40 2026] You have entered The Plane of Hate.").unwrap();
        drop(file);
        meter.poll(2000);
        let cleared = meter.ui(&[], None);
        assert_eq!(cleared.mote_points, 0);
        assert!(cleared.mote_ranks.is_empty());
        assert_eq!(cleared.zones[0].mote_points, 16 + 4 + 160 + 32);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_counts_fragments_after_the_last_zone() {
        let path = std::env::temp_dir().join(format!("eql-dps-fragment-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] You have entered East Freeport.\n\
             [Mon Oct 26 00:00:01 2026] You looted a Fragment of Infinite Potential from a bat's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:10 2026] You have entered The Plane of Hate.\n\
             [Mon Oct 26 00:00:20 2026] You looted a Fragment of Major Potential from Master Yael's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:21 2026] You looted a Mote of Major Potential from a spite golem's corpse and stored it in your currency\n\
             [Mon Oct 26 00:00:22 2026] You looted 4 Fragment of Major Potential from Reward Chest and stored it in your currency\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        let snap = meter.ui(&[], None);
        assert_eq!(snap.mote_points, 32 + 16 + 128);
        assert_eq!(rank_count(&snap, "Major"), 1);
        assert_eq!(fragment_rank_count(&snap, "Major"), 5);
        assert_eq!(fragment_rank_count(&snap, "Infinite"), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_leaves_a_summoned_pet_alone_until_it_speaks() {
        let path = std::env::temp_dir().join(format!("eqlog_Rowan_summon-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] You begin casting Malignant Dead.\n\
             [Mon Oct 26 00:00:20 2026] Xarantik hits a bat for 40 points of damage.\n",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        assert!(meter.ui(&[], None).fights.is_empty());
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:21 2026] Xarantik hits a bat for 15 points of damage.").unwrap();
        meter.poll(1000);
        assert!(meter.ui(&[], None).fights.is_empty());
        writeln!(file, "[Mon Oct 26 00:00:22 2026] Xarantik told you, 'Attacking a bat Master.'").unwrap();
        writeln!(file, "[Mon Oct 26 00:00:23 2026] Xarantik hits a bat for 15 points of damage.").unwrap();
        drop(file);
        meter.poll(2000);
        let snap = meter.ui(&[], None);
        assert_eq!(snap.character, "Rowan");
        assert_eq!(snap.fights.len(), 1);
        assert_eq!(snap.fights[0].your_dps, 15);
        assert_eq!(snap.fights[0].damage_taken, 15);
        let _ = std::fs::remove_file(&path);
    }

    fn rank_count(snap: &crate::snapshot::UiSnap, name: &str) -> u64 {
        snap.mote_ranks.iter().find(|rank| rank.name == name).map(|rank| rank.count).unwrap_or(0)
    }

    fn fragment_rank_count(snap: &crate::snapshot::UiSnap, name: &str) -> u64 {
        snap.fragment_ranks
            .iter()
            .find(|rank| rank.name == name)
            .map(|rank| rank.count)
            .unwrap_or(0)
    }

    #[test]
    fn named_log_sets_the_character() {
        let path = std::env::temp_dir().join(format!("eqlog_Brakka_legends-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "").unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        meter.poll(0);
        assert_eq!(meter.ui(&[], None).character, "Brakka");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn truncate_keeps_the_fight_and_a_repeat_without_a_line_stops() {
        let path = std::env::temp_dir().join(format!("eql-dps-keep-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Mon Oct 26 00:00:00 2026] a wolf told you, 'Attacking a bat Master.'\n",
        )
        .unwrap();
        let mut tail = Tail::with_limits(path.clone(), 40, SCAN_BYTES);
        tail.set_auto_clear(true);
        let masters = scan_masters(&mut tail).unwrap();
        let mut meter = Meter::empty();
        meter.set_character("Brakka");
        for pet in &masters {
            meter.note_master(pet);
        }
        meter.open_tail(tail);
        use std::io::Write;
        {
            let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(file, "[Mon Oct 26 00:00:01 2026] Brakka hits a bat for 10 points of damage.").unwrap();
            file.write_all(&vec![b'a'; 80]).unwrap();
        }
        meter.poll(0);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        assert_eq!(meter.ui(&[], None).fights.len(), 1);
        {
            let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(file, "[Mon Oct 26 00:00:03 2026] a wolf hits a bat for 4 points of damage.").unwrap();
        }
        meter.poll(1000);
        let ids = vec![meter.ui(&[], None).fights[0].id];
        let detail = meter.ui(&ids, None).detail.unwrap();
        assert_eq!(detail.damage_rows[0].damage, 14);
        {
            let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            file.write_all(&vec![b'b'; 80]).unwrap();
        }
        meter.poll(2000);
        assert_eq!(
            meter.ui(&[], None).status,
            "已停止自動清：截完後檔案立刻又超過上限，中間沒有新句子"
        );
        assert_eq!(meter.ui(&[], None).fights.len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_folds_a_charm_that_landed_before_launch() {
        let path = std::env::temp_dir().join(format!("eql-dps-charm-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "\
[Mon Oct 26 00:00:00 2026] You begin casting Allure of the Wild.
[Mon Oct 26 00:00:07 2026] a stonesnake blinks.
",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:08 2026] a stonesnake hits a bat for 15 points of damage.").unwrap();
        drop(file);
        meter.poll(1000);
        let snap = meter.ui(&[], None);
        assert_eq!(snap.fights.len(), 1);
        let detail = meter.ui(&[snap.fights[0].id], None).detail.unwrap();
        assert_eq!(detail.damage_rows[0].damage, 15);
        assert!(detail.damage_rows[0].is_you);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_scan_drops_a_charm_landing_that_already_wore_off() {
        let path = std::env::temp_dir().join(format!("eql-dps-charm-off-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "\
[Mon Oct 26 00:00:00 2026] You begin casting Allure of the Wild.
[Mon Oct 26 00:00:07 2026] a stonesnake blinks.
[Mon Oct 26 00:00:14 2026] Your Allure of the Wild spell has worn off of a stonesnake.
",
        )
        .unwrap();
        let mut meter = Meter::empty();
        meter.open_path(path.clone()).unwrap();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[Mon Oct 26 00:00:15 2026] a stonesnake hits a bat for 15 points of damage.").unwrap();
        drop(file);
        meter.poll(1000);
        assert!(meter.ui(&[], None).fights.is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
