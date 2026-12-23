//! What the user picked: fights, person and zone, and how a new fight or another log changes it.

use eql_core::snapshot::UiSnap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Only,
    /// Ctrl: add, or take out.
    Toggle,
    /// Shift: everything listed from the last clicked fight to this one.
    Range,
}

#[derive(Debug, Default)]
pub struct Picks {
    pub ids: Vec<u64>,
    pub person: Option<String>,
    /// A zone picked in the map drawer. `None` follows the current zone.
    zone: Option<String>,
    /// The newest fight the view has jumped to.
    jumped: Option<u64>,
    anchor: Option<u64>,
}

impl Picks {
    /// Another log: old fights and people mean nothing there.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Goes to the newest fight once, when it first appears. Returns whether anything changed.
    pub fn follow_newest(&mut self, snap: &UiSnap) -> bool {
        let Some(newest) = snap.fights.iter().map(|fight| fight.id).max() else { return false };
        if self.jumped == Some(newest) {
            return false;
        }
        // A merge that holds the live fight keeps growing. Anything else follows the new fight.
        let growing = self.ids.len() > 1 && self.jumped.is_some_and(|id| self.ids.contains(&id));
        if !growing {
            self.ids.clear();
        }
        self.ids.push(newest);
        self.jumped = Some(newest);
        self.person = Some(snap.character.clone());
        self.zone = None;
        true
    }

    /// `listed` is what the fights column shows, in its order.
    pub fn click_fight(&mut self, id: u64, click: Click, listed: &[u64], character: &str) {
        let place = |id: u64| listed.iter().position(|&other| other == id);
        match (click, self.anchor.and_then(place), place(id)) {
            (Click::Range, Some(from), Some(to)) => self.ids = listed[from.min(to)..=from.max(to)].to_vec(),
            (Click::Toggle, ..) => {
                self.anchor = Some(id);
                if !self.ids.contains(&id) {
                    self.ids.push(id);
                } else if self.ids.len() > 1 {
                    self.ids.retain(|&other| other != id);
                }
            }
            _ => {
                self.anchor = Some(id);
                self.ids = vec![id];
            }
        }
        self.person = Some(character.to_string());
    }

    pub fn pick_zone(&mut self, name: &str, current: &str) {
        self.zone = (name != current).then(|| name.to_string());
    }

    /// The zone whose fights and Mote are shown.
    pub fn shown_zone<'a>(&'a self, snap: &'a UiSnap) -> &'a str {
        self.zone.as_deref().unwrap_or(&snap.zone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eql_core::snapshot::FightItem;

    fn snap(ids: &[u64]) -> UiSnap {
        let mut snap = eql_core::meter::Meter::empty().ui(&[], None);
        snap.character = "Rowan".into();
        snap.fights = ids
            .iter()
            .map(|&id| FightItem {
                id,
                name: "a bat".into(),
                seconds: 1,
                your_dps: 1,
                open: false,
                damage_taken: 1,
                enemy_count: 1,
                combat_at: 0,
                zone: String::new(),
            })
            .collect();
        snap
    }

    #[test]
    fn a_new_fight_takes_over_once() {
        let mut picks = Picks::default();
        assert!(!picks.follow_newest(&snap(&[])));
        assert!(picks.follow_newest(&snap(&[2, 1])));
        assert_eq!(picks.ids, [2]);
        picks.pick_zone("Hate", "Fear");
        picks.click_fight(1, Click::Only, &[2, 1], "Rowan");
        picks.person = Some("Mirel".into());
        assert!(!picks.follow_newest(&snap(&[2, 1])));
        assert_eq!(picks.ids, [1]);
        assert!(picks.follow_newest(&snap(&[3, 2, 1])));
        assert_eq!(picks.ids, [3]);
        assert_eq!(picks.person.as_deref(), Some("Rowan"));
        assert_eq!(picks.zone, None);
    }

    #[test]
    fn a_merge_grows_only_when_it_holds_the_live_fight() {
        let mut picks = Picks::default();
        picks.follow_newest(&snap(&[3, 2, 1]));
        picks.click_fight(1, Click::Toggle, &[3, 2, 1], "Rowan");
        picks.follow_newest(&snap(&[4, 3, 2, 1]));
        assert_eq!(picks.ids, [3, 1, 4]);
        picks.click_fight(4, Click::Toggle, &[4, 3, 2, 1], "Rowan");
        picks.follow_newest(&snap(&[5, 4, 3, 2, 1]));
        assert_eq!(picks.ids, [5]);
    }

    #[test]
    fn ctrl_never_empties_the_pick() {
        let mut picks = Picks::default();
        picks.click_fight(1, Click::Toggle, &[2, 1], "Rowan");
        picks.click_fight(1, Click::Toggle, &[2, 1], "Rowan");
        assert_eq!(picks.ids, [1]);
    }

    #[test]
    fn shift_takes_the_listed_range_from_the_last_plain_click() {
        let listed = [9, 5, 3, 1];
        let mut picks = Picks::default();
        // Nothing clicked yet: just this one.
        picks.click_fight(5, Click::Range, &listed, "Rowan");
        assert_eq!(picks.ids, [5]);
        picks.click_fight(1, Click::Range, &listed, "Rowan");
        assert_eq!(picks.ids, [5, 3, 1]);
        // The start stays, so a second shift click measures from the same fight.
        picks.click_fight(9, Click::Range, &listed, "Rowan");
        assert_eq!(picks.ids, [9, 5]);
        // The start is not listed any more: just this one.
        picks.click_fight(3, Click::Range, &[9, 3], "Rowan");
        assert_eq!(picks.ids, [3]);
    }

    #[test]
    fn picking_the_current_zone_follows_it_again() {
        let mut picks = Picks::default();
        let mut snap = snap(&[]);
        snap.zone = "Hate".into();
        picks.pick_zone("Fear", &snap.zone);
        assert_eq!(picks.shown_zone(&snap), "Fear");
        picks.pick_zone("Hate", &snap.zone);
        snap.zone = "Sky".into();
        assert_eq!(picks.shown_zone(&snap), "Sky");
    }
}
