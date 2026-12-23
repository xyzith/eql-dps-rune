use std::collections::BTreeSet;

use crate::name::player_shaped;
use crate::parse::{mote_rank_index, parse_message, summon_spell, Group, Raw, SUMMON_ARM_SECS};
use crate::tail::Tail;
use crate::time::{split_header, LogStamp};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PetEvent {
    Master(String),
    Off(Option<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanNotes {
    pub pets: Vec<String>,
    pub events: Vec<PetEvent>,
    /// Master, charm, summon, and slain lines, in order, with headers.
    /// A summoned pet's name is a synthesized heal at the naming line, so the old hit is not replayed.
    pub pet_lines: Vec<String>,
    pub group: Vec<String>,
    pub zone_line: Option<String>,
    /// Create lines after the previous zone and before `zone_line`. Replayed first so that enter takes the id.
    pub instance_lines: Vec<String>,
    /// Create lines after `zone_line`, still waiting for the next enter.
    pub pending_instance_lines: Vec<String>,
    pub last_stamp: Option<LogStamp>,
    /// Spell points from mote loot after the last zone line in the scan window.
    pub mote_points: u64,
    /// `parse::MOTE_RANKS` counts after the last zone line.
    pub mote_counts: [u64; 10],
    /// Fragment stacks after the last zone line. Points are already in `mote_points`.
    pub fragment_counts: [u64; 10],
}

/// Scans the tail window and returns what the session needs replayed before following new lines.
pub fn scan_tail(tail: &mut Tail) -> std::io::Result<ScanNotes> {
    Ok(scan_notes(&tail.scan_window()?))
}

pub fn scan_masters(tail: &mut Tail) -> std::io::Result<Vec<String>> {
    Ok(scan_tail(tail)?.pets)
}

pub fn scan_notes(lines: &[String]) -> ScanNotes {
    let mut pets = Vec::new();
    let mut events = Vec::new();
    let mut pet_lines = Vec::new();
    let mut group = Vec::new();
    let mut zone_line = None;
    let mut instance_lines = Vec::new();
    let mut pending_instance_lines = Vec::new();
    let mut last_stamp = None;
    let mut mote_points = 0u64;
    let mut mote_counts = [0u64; 10];
    let mut fragment_counts = [0u64; 10];
    let mut summon_arm: Option<(String, LogStamp)> = None;
    let mut folded: BTreeSet<String> = BTreeSet::new();
    let mut engaged: BTreeSet<String> = BTreeSet::new();
    let mut grouped = false;
    let mut members: BTreeSet<String> = BTreeSet::new();
    for line in lines {
        let line = line.as_str();
        let Some((stamp, msg)) = split_header(line) else {
            continue;
        };
        last_stamp = Some(stamp);
        match parse_message(msg) {
            Some(Raw::Master { pet }) => {
                pets.push(pet.clone());
                folded.insert(pet.to_ascii_lowercase());
                events.push(PetEvent::Master(pet));
                pet_lines.push(line.to_string());
            }
            Some(Raw::Owner { .. }) => pet_lines.push(line.to_string()),
            Some(Raw::CharmOff { pet }) => {
                match &pet {
                    Some(name) => {
                        folded.remove(&name.to_ascii_lowercase());
                    }
                    None if folded.len() == 1 => folded.clear(),
                    None => {}
                }
                events.push(PetEvent::Off(pet));
                pet_lines.push(line.to_string());
            }
            Some(Raw::Slain { target }) => {
                folded.remove(&target.to_ascii_lowercase());
                events.push(PetEvent::Off(Some(target)));
                pet_lines.push(line.to_string());
            }
            Some(Raw::CastBegin { spell }) => {
                if summon_spell(&spell) {
                    summon_arm = Some((spell, stamp));
                }
                pet_lines.push(line.to_string());
            }
            Some(Raw::CastFail { spell }) => {
                if summon_arm.as_ref().is_some_and(|(armed, _)| armed.eq_ignore_ascii_case(&spell)) {
                    summon_arm = None;
                }
                pet_lines.push(line.to_string());
            }
            Some(Raw::CharmLand { target }) => {
                folded.insert(target.to_ascii_lowercase());
                pet_lines.push(line.to_string());
            }
            Some(Raw::Group(event)) => {
                note_scan_group(&mut grouped, &mut members, &event);
                group.push(line.to_string());
            }
            Some(Raw::Zone { .. }) => {
                zone_line = Some(line.to_string());
                instance_lines = std::mem::take(&mut pending_instance_lines);
                mote_points = 0;
                mote_counts = [0; 10];
                fragment_counts = [0; 10];
            }
            Some(Raw::Instance { .. }) => {
                pending_instance_lines.push(line.to_string());
            }
            Some(Raw::Loot { count, points, mote, fragment, .. }) => {
                mote_points += points;
                if let Some(rank) = mote {
                    if let Some(index) = mote_rank_index(&rank) {
                        if fragment {
                            fragment_counts[index] += count;
                        } else {
                            mote_counts[index] += count;
                        }
                    }
                }
            }
            Some(Raw::Heal { healer, target, .. }) => {
                if healer.eq_ignore_ascii_case("you") {
                    note_summon_candidate(
                        &mut summon_arm,
                        &mut folded,
                        &engaged,
                        grouped,
                        &members,
                        stamp,
                        &target,
                        line,
                        &mut pet_lines,
                    );
                }
            }
            Some(Raw::Damage { attacker, target, .. }) => {
                note_summon_candidate(
                    &mut summon_arm,
                    &mut folded,
                    &engaged,
                    grouped,
                    &members,
                    stamp,
                    &attacker,
                    line,
                    &mut pet_lines,
                );
                note_scan_engaged(&folded, &mut engaged, &attacker, &target);
            }
            Some(Raw::Attempt { attacker, .. }) => {
                note_summon_candidate(
                    &mut summon_arm,
                    &mut folded,
                    &engaged,
                    grouped,
                    &members,
                    stamp,
                    &attacker,
                    line,
                    &mut pet_lines,
                );
            }
            _ => {}
        }
    }
    ScanNotes {
        pets,
        events,
        pet_lines,
        group,
        zone_line,
        instance_lines,
        pending_instance_lines,
        last_stamp,
        mote_points,
        mote_counts,
        fragment_counts,
    }
}

fn note_scan_group(grouped: &mut bool, members: &mut BTreeSet<String>, event: &Group) {
    match event {
        Group::Invite { .. } => {}
        Group::Agree { name } | Group::Member { name } => {
            *grouped = true;
            members.insert(name.to_ascii_lowercase());
        }
        Group::Joined => *grouped = true,
        Group::Leave { name } => {
            members.remove(&name.to_ascii_lowercase());
        }
        Group::Ended => {
            *grouped = false;
            members.clear();
        }
    }
}

fn note_scan_engaged(folded: &BTreeSet<String>, engaged: &mut BTreeSet<String>, attacker: &str, target: &str) {
    let you = attacker.eq_ignore_ascii_case("you");
    if !you && !folded.contains(&attacker.to_ascii_lowercase()) {
        return;
    }
    let target_name = target.trim().trim_end_matches(['.', '!', ',']);
    if target_name.is_empty() || target_name.eq_ignore_ascii_case("you") || !player_shaped(target_name) {
        return;
    }
    engaged.insert(target_name.to_ascii_lowercase());
}

/// The naming line is not replayed. A one-point heal at its header spends the summon window on startup.
fn note_summon_candidate(
    arm: &mut Option<(String, LogStamp)>,
    folded: &mut BTreeSet<String>,
    engaged: &BTreeSet<String>,
    grouped: bool,
    members: &BTreeSet<String>,
    stamp: LogStamp,
    raw_name: &str,
    line: &str,
    pet_lines: &mut Vec<String>,
) {
    let Some((_, at)) = arm.as_ref() else {
        return;
    };
    if stamp < *at || stamp.saturating_secs_after(*at) > SUMMON_ARM_SECS {
        return;
    }
    let name = raw_name.trim().trim_end_matches(['.', '!', ',']);
    if name.is_empty() || name.eq_ignore_ascii_case("you") || !player_shaped(name) {
        return;
    }
    let key = name.to_ascii_lowercase();
    if (grouped && members.contains(&key)) || engaged.contains(&key) || folded.contains(&key) {
        return;
    }
    let Some(split) = line.find("] ") else {
        return;
    };
    let header = &line[..=split + 1];
    pet_lines.push(format!("{header}You healed {name} for 1 hit points by Skin like Steel."));
    folded.insert(key);
    *arm = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("eql-scan-{name}-{}", std::process::id()));
        path
    }

    #[test]
    fn scan_masters_reads_only_the_tail_window() {
        let path = temp_path("scan");
        let _ = std::fs::remove_file(&path);
        let old = b"[Mon Oct 26 00:00:00 2026] oldwolf told you, 'Attacking a bat Master.'\n";
        let pad = vec![b'x'; 40];
        let new = b"\n[Mon Oct 26 00:00:01 2026] newwolf told you, 'Attacking a bat Master.'\n";
        let charm = b"[Mon Oct 26 00:00:02 2026] Your charm spell on newwolf wears off.\n";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(old);
        bytes.extend_from_slice(&pad);
        bytes.extend_from_slice(new);
        bytes.extend_from_slice(charm);
        std::fs::write(&path, &bytes).unwrap();
        let window = (new.len() + charm.len() + 5) as u64;
        let mut tail = Tail::with_limits(path.clone(), 50, window);
        let names = scan_masters(&mut tail).unwrap();
        assert_eq!(names, vec!["newwolf".to_string()]);
        let polled = tail.poll().unwrap();
        assert!(polled.lines.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn trailing_half_line_waits_until_poll_completes_the_master() {
        let path = temp_path("half");
        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::File::create(&path).unwrap();
        write!(file, "[Mon Oct 26 00:00:00 2026] wolf told you, 'Attacking a bat Mas").unwrap();
        let mut tail = Tail::open(path.clone());
        let names = scan_masters(&mut tail).unwrap();
        assert!(names.is_empty());
        write!(file, "ter.'\n").unwrap();
        let polled = tail.poll().unwrap();
        assert_eq!(polled.lines.len(), 1);
        assert!(polled.lines[0].contains("Attacking a bat Master"));
        assert_ne!(polled.lines[0].as_str(), "ter.'");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn newline_aligned_window_keeps_the_first_master() {
        let path = temp_path("aligned");
        let _ = std::fs::remove_file(&path);
        let noise = b"noise\n";
        let master = b"[Mon Oct 26 00:00:00 2026] edgewolf told you, 'Attacking a bat Master.'\n";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(noise);
        bytes.extend_from_slice(master);
        std::fs::write(&path, &bytes).unwrap();
        let mut tail = Tail::with_limits(path.clone(), 50, master.len() as u64);
        let names = scan_masters(&mut tail).unwrap();
        assert_eq!(names, vec!["edgewolf".to_string()]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn scan_keeps_the_last_zone_and_the_last_stamp() {
        let path = temp_path("zone");
        let _ = std::fs::remove_file(&path);
        let old = b"[Mon Oct 26 00:00:00 2026] You have entered East Freeport.\n";
        let pad = vec![b'x'; 40];
        let entered = b"\n[Mon Oct 26 00:00:10 2026] You have entered The Plane of Sky.\n";
        let later = b"[Mon Oct 26 00:00:40 2026] Brakka hits a bat for 10 points of damage.\n";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(old);
        bytes.extend_from_slice(&pad);
        bytes.extend_from_slice(entered);
        bytes.extend_from_slice(later);
        std::fs::write(&path, &bytes).unwrap();
        let window = (entered.len() + later.len() + 5) as u64;
        let mut tail = Tail::with_limits(path.clone(), 50, window);
        let notes = scan_tail(&mut tail).unwrap();
        let zone_line = notes.zone_line.expect("zone");
        assert!(zone_line.contains("The Plane of Sky"));
        assert!(!zone_line.contains("East Freeport"));
        assert_eq!(notes.last_stamp.unwrap().sec, 40);
        assert!(notes.instance_lines.is_empty());
        assert!(notes.pending_instance_lines.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn scan_keeps_the_create_that_belongs_to_the_last_zone() {
        let path = temp_path("instance");
        let _ = std::fs::remove_file(&path);
        let body = "\
[Mon Oct 26 00:00:00 2026] You have entered The Plane of Fear.
[Mon Oct 26 00:00:10 2026] Player Rowan creating instance The Plane of Fear 3830.
[Mon Oct 26 00:00:20 2026] You have entered The Plane of Fear 3 (Fused).
[Mon Oct 26 00:01:00 2026] You have entered The Plane of Fear.
[Mon Oct 26 00:01:10 2026] Player Rowan creating instance The Plane of Fear 3876.
[Mon Oct 26 00:01:20 2026] You have entered The Plane of Fear 3 (Fused).
[Mon Oct 26 00:01:40 2026] Brakka hits a bat for 10 points of damage.
";
        std::fs::write(&path, body).unwrap();
        let mut tail = Tail::open(path.clone());
        let notes = scan_tail(&mut tail).unwrap();
        let zone_line = notes.zone_line.expect("zone");
        assert!(zone_line.contains("The Plane of Fear 3 (Fused)"));
        assert_eq!(notes.instance_lines.len(), 1);
        assert!(notes.instance_lines[0].contains("3876"));
        assert!(!notes.instance_lines[0].contains("3830"));
        assert!(notes.pending_instance_lines.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn scan_keeps_a_create_that_has_not_entered_yet() {
        let path = temp_path("instance-pending");
        let _ = std::fs::remove_file(&path);
        let body = "\
[Mon Oct 26 00:00:00 2026] You have entered The Plane of Fear 3 (Fused).
[Mon Oct 26 00:01:00 2026] You have entered The Plane of Fear.
[Mon Oct 26 00:01:10 2026] Player Rowan creating instance The Plane of Fear 3876.
";
        std::fs::write(&path, body).unwrap();
        let mut tail = Tail::open(path.clone());
        let notes = scan_tail(&mut tail).unwrap();
        assert!(notes.zone_line.unwrap().contains("You have entered The Plane of Fear."));
        assert!(notes.instance_lines.is_empty());
        assert_eq!(notes.pending_instance_lines.len(), 1);
        assert!(notes.pending_instance_lines[0].contains("3876"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn scan_keeps_charm_lines_in_order_with_their_headers() {
        let path = temp_path("charm");
        let _ = std::fs::remove_file(&path);
        let body = "\
[Mon Oct 26 00:00:00 2026] You begin casting Allure of the Wild.
[Mon Oct 26 00:00:07 2026] a stonesnake blinks.
[Mon Oct 26 00:00:14 2026] Your Allure of the Wild spell has worn off of a stonesnake.
[Mon Oct 26 00:00:15 2026] You have slain a stonesnake!
";
        std::fs::write(&path, body).unwrap();
        let mut tail = Tail::open(path.clone());
        let notes = scan_tail(&mut tail).unwrap();
        assert_eq!(notes.pet_lines.len(), 4);
        assert!(notes.pet_lines[0].contains("You begin casting Allure of the Wild."));
        assert!(notes.pet_lines[1].contains("a stonesnake blinks."));
        assert!(notes.pet_lines[2].contains("worn off of a stonesnake"));
        assert!(notes.pet_lines[3].contains("You have slain a stonesnake"));
        assert!(notes.events.iter().any(|event| matches!(event, PetEvent::Off(Some(name)) if name == "a stonesnake")));
        let _ = std::fs::remove_file(&path);
    }
}
