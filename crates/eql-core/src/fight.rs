use std::collections::{BTreeMap, BTreeSet};

use crate::name::{canonical_name, player_shaped, same_name};
use crate::parse::{
    charm_spell, mote_rank_index, parse_message, possessive_owner, possessive_pet, summon_spell, Category, Group, Raw,
    SUMMON_ARM_SECS,
};
use crate::time::{split_header, LogStamp};

#[derive(Clone, Debug, Default)]
pub struct Named {
    pub amount: u64,
    pub hits: u64,
}

/// Damage by category, with hit counts and named abilities. Used for a person and for each pet.
#[derive(Clone, Debug, Default)]
pub struct Breakdown {
    pub melee: u64,
    pub bow: u64,
    pub spell: u64,
    pub dot: u64,
    pub ds: u64,
    pub hits: u64,
    pub melee_hits: u64,
    pub bow_hits: u64,
    pub spell_hits: u64,
    pub dot_hits: u64,
    pub ds_hits: u64,
    pub melee_names: BTreeMap<String, Named>,
    pub spell_names: BTreeMap<String, Named>,
    pub dot_names: BTreeMap<String, Named>,
    pub ds_names: BTreeMap<String, Named>,
}

impl Breakdown {
    pub fn total(&self) -> u64 {
        self.melee + self.bow + self.spell + self.dot + self.ds
    }

    fn add(&mut self, category: Category, amount: u64, ability: Option<String>) {
        self.hits += 1;
        let (sum, hits, names) = match category {
            Category::Melee => (&mut self.melee, &mut self.melee_hits, Some(&mut self.melee_names)),
            // Bow lines carry no ability name.
            Category::Bow => (&mut self.bow, &mut self.bow_hits, None),
            Category::Spell => (&mut self.spell, &mut self.spell_hits, Some(&mut self.spell_names)),
            Category::Dot => (&mut self.dot, &mut self.dot_hits, Some(&mut self.dot_names)),
            Category::Ds => (&mut self.ds, &mut self.ds_hits, Some(&mut self.ds_names)),
        };
        *sum += amount;
        *hits += 1;
        if let (Some(names), Some(name)) = (names, ability) {
            add_named(names, name, amount);
        }
    }

    fn merge(&mut self, other: &Breakdown) {
        self.melee += other.melee;
        self.bow += other.bow;
        self.spell += other.spell;
        self.dot += other.dot;
        self.ds += other.ds;
        self.hits += other.hits;
        self.melee_hits += other.melee_hits;
        self.bow_hits += other.bow_hits;
        self.spell_hits += other.spell_hits;
        self.dot_hits += other.dot_hits;
        self.ds_hits += other.ds_hits;
        add_map(&mut self.melee_names, &other.melee_names);
        add_map(&mut self.spell_names, &other.spell_names);
        add_map(&mut self.dot_names, &other.dot_names);
        add_map(&mut self.ds_names, &other.ds_names);
    }
}

#[derive(Clone, Debug)]
pub struct Pet {
    /// As the log prints it, so `Mirel`s warder` still has its owner.
    pub name: String,
    pub damage: Breakdown,
}

#[derive(Clone, Debug)]
pub struct Actor {
    pub name: String,
    pub own: Breakdown,
    /// By lowercase pet name. Two pets with the same name are one: the log cannot tell them apart.
    pub pets: BTreeMap<String, Pet>,
}

impl Actor {
    fn new(name: String) -> Self {
        Self { name, own: Breakdown::default(), pets: BTreeMap::new() }
    }

    pub fn personal(&self) -> u64 {
        self.own.total()
    }

    pub fn total(&self) -> u64 {
        self.own.total() + self.pets.values().map(|pet| pet.damage.total()).sum::<u64>()
    }

    pub fn hits(&self) -> u64 {
        self.own.hits + self.pets.values().map(|pet| pet.damage.hits).sum::<u64>()
    }

    /// A pet's name without this owner in it: `warder` for `Mirel`s warder`.
    pub fn pet_label(&self, pet: &Pet) -> String {
        match possessive_pet(&pet.name) {
            Some((owner, short)) if owner.eq_ignore_ascii_case(&self.name) => short,
            _ => pet.name.clone(),
        }
    }

    fn pet_mut(&mut self, name: &str) -> &mut Breakdown {
        let pet = self.pets.entry(name.to_ascii_lowercase());
        &mut pet.or_insert_with(|| Pet { name: name.to_string(), damage: Breakdown::default() }).damage
    }

    fn merge_pets(&mut self, other: &Actor) {
        for pet in other.pets.values() {
            self.pet_mut(&pet.name).merge(&pet.damage);
        }
    }
}

#[derive(Clone, Debug)]
pub struct StoredHeal {
    pub line_id: u64,
    pub healer: String,
    pub healer_key: String,
    pub target: String,
    pub spell: String,
    pub amount: u64,
    pub overheal: u64,
    pub stamp: LogStamp,
}

#[derive(Clone, Debug)]
pub struct StoredTaken {
    pub line_id: u64,
    pub victim: String,
    pub victim_key: String,
    pub attacker: String,
    pub category: Category,
    pub amount: u64,
    pub stamp: LogStamp,
}

#[derive(Clone, Debug)]
pub struct MaxHit {
    pub amount: u64,
    pub category: Category,
    pub ability: Option<String>,
    pub stamp: LogStamp,
    pub target: String,
}

#[derive(Clone, Debug)]
pub struct Fight {
    pub id: u64,
    pub target: String,
    pub target_key: String,
    pub opened: LogStamp,
    pub closed: Option<LogStamp>,
    pub last_damage: LogStamp,
    /// Your own spell begun while this fight was still live. Holds the close back, adds no duration.
    last_cast: Option<LogStamp>,
    pub actors: BTreeMap<String, Actor>,
    pub heals: Vec<StoredHeal>,
    pub taken: Vec<StoredTaken>,
    pub max_hit: Option<MaxHit>,
    /// Zone name when this fight opened. A new instance appends ` #id`. Empty before the first zone line.
    pub zone: String,
    /// The log's character when this fight opened. 你 in this fight is this name, even after a log switch.
    pub character: String,
    struck: BTreeMap<String, MobHurt>,
}

#[derive(Clone, Debug)]
struct MobHurt {
    name: String,
    amount: u64,
}

impl Fight {
    /// Combat length stops at the last hit or swing. `latest` is unused.
    /// The line that notices the 8 second gap still seals the fight, but that gap is not duration.
    pub fn end(&self, _latest: Option<LogStamp>) -> LogStamp {
        self.last_damage
    }

    pub fn seconds(&self, latest: Option<LogStamp>) -> u64 {
        self.end(latest).saturating_secs_after(self.opened).max(1)
    }

    pub fn mob_count(&self) -> u64 {
        self.struck.len() as u64
    }

    pub fn mobs(&self) -> Vec<(String, String, u64)> {
        self.struck
            .iter()
            .map(|(key, mob)| (key.clone(), mob.name.clone(), mob.amount))
            .collect()
    }

    fn contains(&self, stamp: LogStamp) -> bool {
        if stamp < self.opened {
            return false;
        }
        match self.closed {
            Some(end) => stamp <= end,
            None => true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Combined {
    pub seconds: u64,
    pub actors: BTreeMap<String, Actor>,
    pub heals: Vec<StoredHeal>,
    pub taken: Vec<StoredTaken>,
    pub max_hit: Option<MaxHit>,
    /// Max hit per character (lowercase) of the selected fights.
    pub max_hits: BTreeMap<String, MaxHit>,
    /// Characters of the selected fights. Each of them is 你 in the combined rows.
    pub characters: Vec<String>,
}

impl Combined {
    pub fn is_you(&self, name: &str) -> bool {
        self.characters.iter().any(|character| character.eq_ignore_ascii_case(name))
    }
}

/// Own charm cast, waiting for the next landing.
///
/// 12 log-seconds. Allure of the Wild landed at 7s (wiki cast 9s). There is no per-spell cast table.
#[derive(Clone, Debug)]
struct CharmArm {
    spell: String,
    at: LogStamp,
}

const CHARM_ARM_SECS: u64 = 12;

/// Log-seconds without a hit or swing from your side before a fight seals.
/// Short on purpose: a split fight can be selected together, a welded one cannot be pulled apart.
pub const QUIET_SECS: u64 = 4;

/// Own combat-pet summon, waiting for the pet's name.
///
/// A later cast does not cancel this. Augment Death is cast on the pet before its name appears.
/// Fizzle or interrupt of this spell does. `SUMMON_ARM_SECS` is the window.
#[derive(Clone, Debug)]
struct SummonArm {
    spell: String,
    at: LogStamp,
}

#[derive(Clone, Debug, Default)]
struct ZoneVisit {
    completed: u64,
    last_left: Option<LogStamp>,
    /// Spell points looted while this zone key was current, every visit this session.
    mote_points: u64,
    mote_counts: [u64; 10],
    fragment_counts: [u64; 10],
    /// Characters who entered this zone key. Same-named zones of different characters share the visit.
    characters: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct Session {
    character: String,
    fights: Vec<Fight>,
    next_id: u64,
    line_seq: u64,
    /// Pet key to owner display name. You own the folded ones.
    pets: BTreeMap<String, String>,
    latest: Option<LogStamp>,
    grouped: bool,
    members: BTreeSet<String>,
    pending_invite: Option<String>,
    /// Player-shaped names you or your pet have already hit. They stay mobs for the rest of the session.
    engaged: BTreeSet<String>,
    zone: Option<String>,
    /// Printed `You have entered` text. `zone` may append ` #id` for the list.
    zone_label: Option<String>,
    zone_at: Option<LogStamp>,
    /// Completed stays. A new instance is its own key. The open visit is added when read.
    zone_stays: BTreeMap<String, ZoneVisit>,
    /// Own `creating instance` id, consumed by the next zone entry.
    pending_instance: Option<u64>,
    /// Spell points looted since the current zone entry. Major is 16. Stacks are already multiplied.
    mote_points: u64,
    /// Counts for `parse::MOTE_RANKS`, same visit as `mote_points`.
    mote_counts: [u64; 10],
    /// Fragment stacks for `parse::MOTE_RANKS`. Points already sit in `mote_points` at twice the rank.
    fragment_counts: [u64; 10],
    charm_arm: Option<CharmArm>,
    summon_arm: Option<SummonArm>,
    /// Where each character's log was left (lowercase name), kept across log switches.
    seen: BTreeMap<String, Seen>,
    /// Set by a switch back to a character: its lines up to here are already counted.
    counted: Option<Seen>,
    /// Fights from earlier logs. They are sealed: no later line adds to them or rebinds their pets.
    kept: usize,
}

/// A character's log as it was left: the last line read and the open visit's loot by then.
#[derive(Clone, Copy, Debug)]
struct Seen {
    at: LogStamp,
    mote_points: u64,
    mote_counts: [u64; 10],
    fragment_counts: [u64; 10],
}

impl Session {
    pub fn new(character: &str) -> Self {
        Self {
            character: character.to_string(),
            fights: Vec::new(),
            next_id: 0,
            line_seq: 0,
            pets: BTreeMap::new(),
            latest: None,
            grouped: false,
            members: BTreeSet::new(),
            pending_invite: None,
            engaged: BTreeSet::new(),
            zone: None,
            zone_label: None,
            zone_at: None,
            zone_stays: BTreeMap::new(),
            pending_instance: None,
            mote_points: 0,
            mote_counts: [0; 10],
            fragment_counts: [0; 10],
            charm_arm: None,
            summon_arm: None,
            seen: BTreeMap::new(),
            counted: None,
            kept: 0,
        }
    }

    /// Follow another character's log. Fights, zone stays and zone loot stay; the
    /// per-log state (zone, group, pets, current visit) starts over for `name`.
    pub fn switch_character(&mut self, name: &str) {
        if let Some(latest) = self.latest {
            self.close_visit(latest);
            let left = Seen {
                at: latest,
                mote_points: self.mote_points,
                mote_counts: self.mote_counts,
                fragment_counts: self.fragment_counts,
            };
            let key = self.character.to_ascii_lowercase();
            if self.seen.get(&key).is_none_or(|old| old.at <= latest) {
                self.seen.insert(key, left);
            }
        }
        for fight in self.fights.iter_mut().filter(|fight| fight.closed.is_none()) {
            fight.closed = Some(self.latest.unwrap_or(fight.last_damage));
        }
        let mut next = Session::new(name);
        next.fights = std::mem::take(&mut self.fights);
        next.kept = next.fights.len();
        next.next_id = self.next_id;
        next.line_seq = self.line_seq;
        next.zone_stays = std::mem::take(&mut self.zone_stays);
        next.counted = self.seen.get(&name.to_ascii_lowercase()).copied();
        next.seen = std::mem::take(&mut self.seen);
        *self = next;
    }

    /// More than one character has a fight or a zone entry.
    pub fn several_characters(&self) -> bool {
        let mut names = self
            .fights
            .iter()
            .map(|fight| fight.character.as_str())
            .chain(self.zone_stays.values().flat_map(|visit| visit.characters.iter().map(String::as_str)));
        let Some(first) = names.next() else {
            return false;
        };
        names.any(|name| name != first)
    }

    /// Characters who entered this zone key, sorted.
    pub fn zone_characters(&self, name: &str) -> Vec<String> {
        self.zone_stays
            .get(name)
            .map(|visit| visit.characters.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn mote_points(&self) -> u64 {
        self.mote_points
    }

    pub fn mote_counts(&self) -> [u64; 10] {
        self.mote_counts
    }

    pub fn fragment_counts(&self) -> [u64; 10] {
        self.fragment_counts
    }

    pub fn mote_count(&self, rank: &str) -> u64 {
        mote_rank_index(rank).map(|index| self.mote_counts[index]).unwrap_or(0)
    }

    pub fn fragment_count(&self, rank: &str) -> u64 {
        mote_rank_index(rank).map(|index| self.fragment_counts[index]).unwrap_or(0)
    }

    /// Startup scan restores the visit totals after the zone line has cleared them.
    /// The same points stay on that zone's map total.
    pub fn restore_visit(&mut self, points: u64, counts: [u64; 10], fragments: [u64; 10]) {
        self.mote_points = points;
        self.mote_counts = counts;
        self.fragment_counts = fragments;
        let Some(name) = self.zone.clone() else {
            return;
        };
        // Back on a character in the same visit: only loot since it was left is new.
        let counted = self.counted.filter(|_| self.visit_counted());
        let (base_points, base_counts, base_fragments) =
            counted.map(|left| (left.mote_points, left.mote_counts, left.fragment_counts)).unwrap_or_default();
        let visit = self.zone_stays.entry(name).or_default();
        visit.mote_points = visit.mote_points.saturating_add(points.saturating_sub(base_points));
        for index in 0..10 {
            visit.mote_counts[index] =
                visit.mote_counts[index].saturating_add(counts[index].saturating_sub(base_counts[index]));
            visit.fragment_counts[index] = visit.fragment_counts[index]
                .saturating_add(fragments[index].saturating_sub(base_fragments[index]));
        }
    }

    /// Spell points and rank counts looted in this zone key this session.
    pub fn zone_motes(&self, name: &str) -> (u64, [u64; 10], [u64; 10]) {
        match self.zone_stays.get(name) {
            Some(visit) => (visit.mote_points, visit.mote_counts, visit.fragment_counts),
            None => (0, [0; 10], [0; 10]),
        }
    }

    pub fn zone(&self) -> Option<&str> {
        self.zone.as_deref()
    }

    /// Printed zone line, without an instance id. The status button shows this.
    pub fn zone_label(&self) -> Option<&str> {
        self.zone_label.as_deref()
    }

    pub fn zone_at(&self) -> Option<LogStamp> {
        self.zone_at
    }

    /// Printed zone name, seconds stayed this session, and when that zone was last left.
    /// The open visit is included. Its `last_left` is absent.
    pub fn zone_stays(&self) -> Vec<(String, u64, Option<LogStamp>)> {
        self.zone_stays
            .iter()
            .map(|(name, visit)| {
                let mut seconds = visit.completed;
                let mut last_left = visit.last_left;
                if self.zone.as_deref() == Some(name.as_str()) {
                    if let (Some(at), Some(latest)) = (self.zone_at, self.latest) {
                        seconds = seconds.saturating_add(latest.saturating_secs_after(at));
                    }
                    last_left = None;
                }
                (name.clone(), seconds, last_left)
            })
            .collect()
    }

    fn note_instance(&mut self, player: &str, id: u64) {
        if canonical_name(player, &self.character).eq_ignore_ascii_case(&self.character) {
            self.pending_instance = Some(id);
        }
    }

    /// Add the open visit's time up to `until` to its zone total.
    fn close_visit(&mut self, until: LogStamp) {
        if let (Some(zone), Some(at)) = (self.zone.clone(), self.zone_at) {
            let visit = self.zone_stays.entry(zone).or_default();
            visit.completed = visit.completed.saturating_add(until.saturating_secs_after(at));
            visit.last_left = Some(until);
        }
    }

    /// The open visit started before the character's log was left, so its loot until then is already on the zone total.
    fn visit_counted(&self) -> bool {
        matches!((self.zone_at, self.counted), (Some(at), Some(left)) if at <= left.at)
    }

    fn note_zone(&mut self, stamp: LogStamp, name: String) {
        self.zone_label = Some(name.clone());
        let name = match self.pending_instance.take() {
            Some(id) => format!("{name} #{id}"),
            None => name,
        };
        self.close_visit(stamp);
        // Back on a character: the stay up to its last read line is already in the total.
        let counted = self.counted.map(|left| left.at).filter(|until| stamp <= *until);
        self.zone = Some(name.clone());
        self.zone_at = Some(counted.unwrap_or(stamp));
        let characters = &mut self.zone_stays.entry(name).or_default().characters;
        if !characters.contains(&self.character) {
            characters.insert(self.character.clone());
        }
    }

    /// Move the session clock forward. Startup uses this for the last line in the scan window.
    pub fn note_seen(&mut self, stamp: LogStamp) {
        if self.latest.is_none_or(|latest| stamp > latest) {
            self.latest = Some(stamp);
        }
    }

    pub fn character(&self) -> &str {
        &self.character
    }

    pub fn fights(&self) -> &[Fight] {
        &self.fights
    }

    pub fn latest(&self) -> Option<LogStamp> {
        self.latest
    }

    pub fn note_master(&mut self, pet: &str) {
        let owner = self.character.clone();
        self.bind_pet(pet, &owner);
    }

    /// Bind a pet to its owner. What this pet already earned on its own moves to its row under the owner.
    fn bind_pet(&mut self, pet: &str, owner: &str) {
        let pet_name = canonical_name(pet, &self.character);
        let owner_name = canonical_name(owner, &self.character);
        if pet_name.is_empty() || owner_name.is_empty() || pet_name.eq_ignore_ascii_case(&owner_name) {
            return;
        }
        let pet_key = pet_name.to_ascii_lowercase();
        let owner_key = owner_name.to_ascii_lowercase();
        self.pets.insert(pet_key.clone(), owner_name.clone());
        for fight in &mut self.fights[self.kept..] {
            if let Some(alone) = fight.actors.remove(&pet_key) {
                let slot = fight
                    .actors
                    .entry(owner_key.clone())
                    .or_insert_with(|| Actor::new(owner_name.clone()));
                if alone.own.hits > 0 {
                    slot.pet_mut(&alone.name).merge(&alone.own);
                }
                slot.merge_pets(&alone);
            }
            for heal in fight.heals.iter_mut().filter(|heal| heal.healer_key == pet_key) {
                heal.healer = owner_name.clone();
                heal.healer_key = owner_key.clone();
            }
        }
    }

    /// Owner of a known pet. A name like `Mirel`s warder` carries its owner.
    fn owner_of(&self, name: &str) -> Option<String> {
        let name = canonical_name(name, &self.character);
        if let Some(owner) = self.pets.get(&name.to_ascii_lowercase()) {
            return Some(owner.clone());
        }
        possessive_owner(&name).map(|owner| canonical_name(&owner, &self.character))
    }

    fn note_cast(&mut self, stamp: LogStamp, spell: &str) {
        if charm_spell(spell) {
            self.charm_arm = Some(CharmArm { spell: spell.to_string(), at: stamp });
        } else {
            self.charm_arm = None;
        }
        if summon_spell(spell) {
            self.summon_arm = Some(SummonArm { spell: spell.to_string(), at: stamp });
        }
    }

    fn note_cast_fail(&mut self, spell: &str) {
        if self.charm_arm.as_ref().is_some_and(|arm| arm.spell.eq_ignore_ascii_case(spell)) {
            self.charm_arm = None;
        }
        if self.summon_arm.as_ref().is_some_and(|arm| arm.spell.eq_ignore_ascii_case(spell)) {
            self.summon_arm = None;
        }
    }

    fn note_charm_land(&mut self, stamp: LogStamp, target: &str) {
        let Some(arm) = &self.charm_arm else {
            return;
        };
        if stamp < arm.at || stamp.saturating_secs_after(arm.at) > CHARM_ARM_SECS {
            return;
        }
        let name = canonical_name(target, &self.character);
        if name.is_empty() || name.eq_ignore_ascii_case(&self.character) {
            return;
        }
        self.note_master(&name);
        self.charm_arm = None;
    }

    /// Bind the first eligible proper name while a combat-pet summon is armed.
    /// A rejected name does not spend the window.
    fn claim_summoned(&mut self, stamp: LogStamp, raw_name: &str) {
        let Some(arm) = &self.summon_arm else {
            return;
        };
        if stamp < arm.at || stamp.saturating_secs_after(arm.at) > SUMMON_ARM_SECS {
            return;
        }
        let name = canonical_name(raw_name, &self.character);
        if name.is_empty() || name.eq_ignore_ascii_case(&self.character) || !player_shaped(&name) {
            return;
        }
        let key = name.to_ascii_lowercase();
        if self.grouped && self.members.contains(&key) {
            return;
        }
        if self.engaged.contains(&key) || self.owner_of(&name).is_some() {
            return;
        }
        self.note_master(&name);
        self.summon_arm = None;
    }

    fn is_folded(&self, name: &str) -> bool {
        self.owner_of(name).is_some_and(|owner| owner.eq_ignore_ascii_case(&self.character))
    }

    pub(crate) fn charm_off(&mut self, pet: Option<String>) {
        match pet {
            Some(name) => {
                let key = canonical_name(&name, &self.character).to_ascii_lowercase();
                self.pets.remove(&key);
            }
            None => {
                let character = self.character.clone();
                let mine: Vec<String> = self
                    .pets
                    .iter()
                    .filter(|(_, owner)| owner.eq_ignore_ascii_case(&character))
                    .map(|(key, _)| key.clone())
                    .collect();
                if let [only] = mine.as_slice() {
                    self.pets.remove(only);
                }
            }
        }
    }

    pub fn push_line(&mut self, line: &str) {
        let Some((stamp, msg)) = split_header(line) else {
            return;
        };
        self.latest = Some(stamp);
        self.line_seq += 1;
        let line_id = self.line_seq;
        let raw = parse_message(msg);
        let keeps: Vec<bool> = self
            .fights
            .iter()
            .map(|fight| {
                fight.closed.is_none() && raw.as_ref().is_some_and(|raw| self.keeps_fight(fight, raw))
            })
            .collect();
        for (fight, keeps) in self.fights.iter_mut().zip(keeps) {
            if fight.closed.is_some() {
                continue;
            }
            if keeps {
                fight.last_damage = stamp;
                continue;
            }
            let live = stamp.saturating_secs_after(fight.last_damage) < QUIET_SECS;
            if live && matches!(raw, Some(Raw::CastBegin { .. })) {
                fight.last_cast = Some(stamp);
                continue;
            }
            let casting = fight
                .last_cast
                .is_some_and(|at| stamp.saturating_secs_after(at) < QUIET_SECS);
            if !live && !casting {
                fight.closed = Some(stamp);
            }
        }
        if let Some(raw) = raw {
            self.apply(stamp, line_id, raw);
        }
    }

    fn apply(&mut self, stamp: LogStamp, line_id: u64, raw: Raw) {
        match raw {
            Raw::Master { pet } => self.note_master(&pet),
            Raw::Owner { pet, owner } => self.bind_pet(&pet, &owner),
            Raw::CharmOff { pet } => self.charm_off(pet),
            Raw::CastBegin { spell } => self.note_cast(stamp, &spell),
            Raw::CastFail { spell } => self.note_cast_fail(&spell),
            Raw::CharmLand { target } => self.note_charm_land(stamp, &target),
            Raw::Group(event) => self.note_group(event),
            Raw::Zone { name } => {
                self.note_zone(stamp, name);
                self.mote_points = 0;
                self.mote_counts = [0; 10];
                self.fragment_counts = [0; 10];
            }
            Raw::Instance { player, id } => self.note_instance(&player, id),
            Raw::Loot { count, points, mote, fragment, .. } => {
                self.add_loot(count, points, mote.as_deref(), fragment)
            }
            Raw::Slain { target } => self.charm_off(Some(target)),
            Raw::Attempt { attacker, .. } => self.claim_summoned(stamp, &attacker),
            Raw::Heal {
                healer,
                target,
                amount,
                overheal,
                spell,
            } => {
                self.add_heal(stamp, line_id, &healer, &target, amount, overheal, &spell);
            }
            Raw::Damage {
                attacker,
                target,
                amount,
                category,
                ability,
            } => {
                self.add_damage(
                    stamp,
                    line_id,
                    &attacker,
                    &target,
                    amount,
                    category,
                    ability,
                );
            }
        }
    }

    fn add_loot(&mut self, count: u64, points: u64, mote: Option<&str>, fragment: bool) {
        let Some(rank) = mote else {
            return;
        };
        self.mote_points += points;
        let index = mote_rank_index(rank);
        if let Some(index) = index {
            if fragment {
                self.fragment_counts[index] += count;
            } else {
                self.mote_counts[index] += count;
            }
        }
        self.note_zone_loot(count, points, index, fragment);
    }

    fn note_zone_loot(&mut self, count: u64, points: u64, index: Option<usize>, fragment: bool) {
        let Some(name) = self.zone.clone() else {
            return;
        };
        let visit = self.zone_stays.entry(name).or_default();
        visit.mote_points = visit.mote_points.saturating_add(points);
        let Some(index) = index else {
            return;
        };
        let slot = if fragment {
            &mut visit.fragment_counts[index]
        } else {
            &mut visit.mote_counts[index]
        };
        *slot = slot.saturating_add(count);
    }

    fn note_group(&mut self, event: Group) {
        match event {
            Group::Invite { name } => {
                self.pending_invite = Some(canonical_name(&name, &self.character));
            }
            Group::Agree { name } => {
                self.grouped = true;
                self.add_member(&name);
            }
            Group::Joined => {
                self.grouped = true;
                if let Some(name) = self.pending_invite.take() {
                    self.add_member(&name);
                }
            }
            Group::Member { name } => {
                self.grouped = true;
                self.add_member(&name);
            }
            Group::Leave { name } => {
                let key = canonical_name(&name, &self.character).to_ascii_lowercase();
                self.members.remove(&key);
            }
            Group::Ended => {
                self.grouped = false;
                self.members.clear();
                self.pending_invite = None;
            }
        }
    }

    fn add_member(&mut self, name: &str) {
        let display = canonical_name(name, &self.character);
        if !display.is_empty() {
            self.members.insert(display.to_ascii_lowercase());
        }
    }

    fn is_friendly(&self, name: &str) -> bool {
        if name.eq_ignore_ascii_case(&self.character) {
            return true;
        }
        if self.grouped {
            self.members.contains(&name.to_ascii_lowercase())
        } else {
            player_shaped(name)
        }
    }

    fn is_member(&self, name: &str) -> bool {
        self.grouped && self.members.contains(&name.to_ascii_lowercase())
    }

    /// You, a group member, or a pet bound to either. Only these open a fight or keep its clock.
    /// Anyone else nearby is counted while the fight is open, on a mob already in it.
    fn our_side(&self, name: &str) -> bool {
        let name = canonical_name(name, &self.character);
        let who = self.owner_of(&name).unwrap_or(name);
        who.eq_ignore_ascii_case(&self.character) || self.is_member(&who)
    }

    fn keeps_fight(&self, fight: &Fight, raw: &Raw) -> bool {
        match raw {
            Raw::Damage { attacker, target, .. } => {
                if same_name(attacker, target, &self.character) {
                    return false;
                }
                let attacker_name = canonical_name(attacker, &self.character);
                let target_name = canonical_name(target, &self.character);
                if self.our_side(&attacker_name) {
                    return self.will_credit(raw);
                }
                // A mob from this fight still hitting you, your group, or a pet.
                self.our_side(&target_name)
                    && fight.struck.contains_key(&attacker_name.to_ascii_lowercase())
            }
            Raw::Attempt { attacker, target } => {
                let attacker_name = canonical_name(attacker, &self.character);
                let target_name = canonical_name(target, &self.character);
                if attacker_name.eq_ignore_ascii_case(&self.character)
                    || self.is_folded(&attacker_name)
                {
                    return true;
                }
                // A charmed NPC shares its name with the mobs still up. Another
                // person's miss on that name is the pet, and does not keep this fight.
                if self.is_folded(&target_name) && !player_shaped(&target_name) {
                    return false;
                }
                if fight.struck.contains_key(&target_name.to_ascii_lowercase()) {
                    return self.our_side(&attacker_name);
                }
                // Dodge, block, and Divine Aura from a mob already in this fight stay.
                // A different name swinging at you does not stretch the previous fight.
                self.our_side(&target_name)
                    && fight.struck.contains_key(&attacker_name.to_ascii_lowercase())
            }
            _ => false,
        }
    }

    fn will_credit(&self, raw: &Raw) -> bool {
        self.damage_credit_names(raw)
            .is_some_and(|(attacker_name, _)| self.player_damage_source(&attacker_name))
    }

    /// You, a pet with a known owner, a group member, or a player-shaped name you have not
    /// already marked as a mob. Lady Vox and a priest of Nagafen are none of these.
    fn player_damage_source(&self, attacker: &str) -> bool {
        if attacker.eq_ignore_ascii_case(&self.character) || self.owner_of(attacker).is_some() {
            return true;
        }
        if self.is_member(attacker) {
            return true;
        }
        player_shaped(attacker) && !self.engaged.contains(&attacker.to_ascii_lowercase())
    }

    fn damage_credit_names(&self, raw: &Raw) -> Option<(String, String)> {
        let Raw::Damage { attacker, target, .. } = raw else {
            return None;
        };
        if same_name(attacker, target, &self.character) {
            return None;
        }
        let attacker_name = canonical_name(attacker, &self.character);
        let target_name = canonical_name(target, &self.character);
        if enemy_pet(&target_name) || !self.counts_as_mob(&attacker_name, &target_name) {
            return None;
        }
        if enemy_pet(&attacker_name) && self.owner_of(&attacker_name).is_none() {
            return None;
        }
        Some((attacker_name, target_name))
    }

    /// Ungrouped player-shaped names start as allies. Once you or your pet hit one, it is a mob.
    fn counts_as_mob(&self, attacker: &str, target: &str) -> bool {
        if target.eq_ignore_ascii_case(&self.character) {
            return false;
        }
        if self.is_folded(target) {
            // A charmed NPC uses the same name as the ones still fighting you.
            // Your own hit on that name stays combat. Anyone else hitting it is the pet.
            return !player_shaped(target) && attacker.eq_ignore_ascii_case(&self.character);
        }
        if self.owner_of(target).is_some() {
            return false;
        }
        if !self.is_friendly(target) {
            return true;
        }
        if self.grouped || !player_shaped(target) {
            return false;
        }
        let key = target.to_ascii_lowercase();
        self.engaged.contains(&key)
            || attacker.eq_ignore_ascii_case(&self.character)
            || self.is_folded(attacker)
    }

    fn add_damage(
        &mut self,
        stamp: LogStamp,
        line_id: u64,
        attacker: &str,
        target: &str,
        amount: u64,
        category: Category,
        ability: Option<String>,
    ) {
        if same_name(attacker, target, &self.character) {
            return;
        }
        let attacker_name = canonical_name(attacker, &self.character);
        let target_name = canonical_name(target, &self.character);
        self.claim_summoned(stamp, &attacker_name);
        if enemy_pet(&target_name) {
            return;
        }
        if !self.counts_as_mob(&attacker_name, &target_name) {
            self.add_taken(stamp, line_id, &target_name, &attacker_name, category, amount);
            return;
        }
        let owner = self.owner_of(&attacker_name);
        if enemy_pet(&attacker_name) && owner.is_none() {
            return;
        }
        if !self.player_damage_source(&attacker_name) {
            return;
        }
        let target_key = target_name.to_ascii_lowercase();
        let ours = self.our_side(&attacker_name);
        let index = if ours {
            match self.ensure_open(&target_name, stamp) {
                Some(index) => index,
                None => return,
            }
        } else {
            // Someone else nearby: only on a mob this fight already has, and it does not move the clock.
            match self.fights.iter().rposition(|fight| fight.closed.is_none()) {
                Some(index) if self.fights[index].struck.contains_key(&target_key) => index,
                _ => return,
            }
        };
        if ours && player_shaped(&target_name) {
            self.engaged.insert(target_key);
        }
        let is_pet = owner.is_some();
        let credit_name = owner.unwrap_or_else(|| attacker_name.clone());
        let fight = &mut self.fights[index];
        if ours {
            fight.last_damage = stamp;
        }
        credit_target(fight, &target_name, amount);
        if !is_pet && attacker_name.eq_ignore_ascii_case(&self.character) {
            consider_max(fight, amount, category, ability.clone(), stamp, &target_name);
        }
        let key = credit_name.to_ascii_lowercase();
        let actor = fight.actors.entry(key).or_insert_with(|| Actor::new(credit_name));
        if is_pet {
            actor.pet_mut(&attacker_name).add(category, amount, ability);
        } else {
            actor.own.add(category, amount, ability);
        }
    }

    fn add_taken(
        &mut self,
        stamp: LogStamp,
        line_id: u64,
        victim: &str,
        attacker: &str,
        category: Category,
        amount: u64,
    ) {
        let victim_key = victim.to_ascii_lowercase();
        for fight in &mut self.fights[self.kept..] {
            if fight.contains(stamp) {
                fight.taken.push(StoredTaken {
                    line_id,
                    victim: victim.to_string(),
                    victim_key: victim_key.clone(),
                    attacker: attacker.to_string(),
                    category,
                    amount,
                    stamp,
                });
            }
        }
    }

    fn add_heal(
        &mut self,
        stamp: LogStamp,
        line_id: u64,
        healer: &str,
        target: &str,
        amount: u64,
        overheal: u64,
        spell: &str,
    ) {
        let healer_name = canonical_name(healer, &self.character);
        if healer_name.eq_ignore_ascii_case(&self.character) {
            self.claim_summoned(stamp, target);
        }
        let owner = self.owner_of(&healer_name);
        if !player_shaped(&healer_name) && owner.is_none() {
            return;
        }
        let credit = owner.unwrap_or(healer_name);
        let key = credit.to_ascii_lowercase();
        let target_name = canonical_name(target, &self.character);
        for fight in &mut self.fights[self.kept..] {
            if fight.contains(stamp) {
                fight.heals.push(StoredHeal {
                    line_id,
                    healer: credit.clone(),
                    healer_key: key.clone(),
                    target: target_name.clone(),
                    spell: spell.to_string(),
                    amount,
                    overheal,
                    stamp,
                });
            }
        }
    }

    fn ensure_open(&mut self, target_name: &str, stamp: LogStamp) -> Option<usize> {
        let key = target_name.to_ascii_lowercase();
        if let Some(index) = self.fights.iter().rposition(|fight| fight.closed.is_none()) {
            return Some(index);
        }
        self.next_id += 1;
        self.fights.push(Fight {
            id: self.next_id,
            target: target_name.to_string(),
            target_key: key,
            opened: stamp,
            closed: None,
            last_damage: stamp,
            last_cast: None,
            actors: BTreeMap::new(),
            heals: Vec::new(),
            taken: Vec::new(),
            max_hit: None,
            zone: self.zone.clone().unwrap_or_default(),
            character: self.character.clone(),
            struck: BTreeMap::new(),
        });
        Some(self.fights.len() - 1)
    }

    pub fn combine(&self, ids: &[u64]) -> Combined {
        let selected: Vec<&Fight> = self
            .fights
            .iter()
            .filter(|fight| ids.contains(&fight.id))
            .collect();
        if selected.is_empty() {
            return Combined {
                seconds: 1,
                actors: BTreeMap::new(),
                heals: Vec::new(),
                taken: Vec::new(),
                max_hit: None,
                max_hits: BTreeMap::new(),
                characters: Vec::new(),
            };
        }
        // Fights never overlap, so the sum drops the quiet gaps between them.
        let seconds = selected.iter().map(|fight| fight.seconds(None)).sum::<u64>();
        let mut actors: BTreeMap<String, Actor> = BTreeMap::new();
        let mut heals: BTreeMap<u64, StoredHeal> = BTreeMap::new();
        let mut taken: BTreeMap<u64, StoredTaken> = BTreeMap::new();
        let mut max_hit: Option<MaxHit> = None;
        let mut max_hits: BTreeMap<String, Option<MaxHit>> = BTreeMap::new();
        let mut characters: BTreeSet<&str> = BTreeSet::new();
        for fight in selected {
            characters.insert(&fight.character);
            for (key, actor) in &fight.actors {
                let slot = actors
                    .entry(key.clone())
                    .or_insert_with(|| Actor::new(actor.name.clone()));
                slot.own.merge(&actor.own);
                slot.merge_pets(actor);
            }
            for heal in &fight.heals {
                heals.entry(heal.line_id).or_insert_with(|| heal.clone());
            }
            for row in &fight.taken {
                taken.entry(row.line_id).or_insert_with(|| row.clone());
            }
            if let Some(hit) = &fight.max_hit {
                keep_better(&mut max_hit, hit);
                let mine = max_hits.entry(fight.character.to_ascii_lowercase()).or_insert(None);
                keep_better(mine, hit);
            }
        }
        Combined {
            seconds: seconds.max(1),
            actors,
            heals: heals.into_values().collect(),
            taken: taken.into_values().collect(),
            max_hit,
            max_hits: max_hits.into_iter().filter_map(|(key, hit)| Some((key, hit?))).collect(),
            characters: characters.into_iter().map(str::to_owned).collect(),
        }
    }
}

/// Bigger hit wins; a tie goes to the later one.
fn keep_better(best: &mut Option<MaxHit>, hit: &MaxHit) {
    let replace = best
        .as_ref()
        .is_none_or(|old| hit.amount > old.amount || (hit.amount == old.amount && hit.stamp > old.stamp));
    if replace {
        *best = Some(hit.clone());
    }
}

fn credit_target(fight: &mut Fight, target_name: &str, amount: u64) {
    let key = target_name.to_ascii_lowercase();
    let total = {
        let slot = fight.struck.entry(key.clone()).or_insert_with(|| MobHurt {
            name: target_name.to_string(),
            amount: 0,
        });
        slot.amount += amount;
        slot.amount
    };
    let current = fight
        .struck
        .get(&fight.target_key)
        .map(|mob| mob.amount)
        .unwrap_or(0);
    if total > current {
        fight.target = target_name.to_string();
        fight.target_key = key;
    }
}

fn consider_max(
    fight: &mut Fight,
    amount: u64,
    category: Category,
    ability: Option<String>,
    stamp: LogStamp,
    target: &str,
) {
    let replace = match &fight.max_hit {
        None => true,
        Some(hit) => amount > hit.amount || (amount == hit.amount && stamp > hit.stamp),
    };
    if replace {
        fight.max_hit = Some(MaxHit {
            amount,
            category,
            ability,
            stamp,
            target: target.to_string(),
        });
    }
}

fn add_named(map: &mut BTreeMap<String, Named>, name: String, amount: u64) {
    let slot = map.entry(name).or_default();
    slot.amount += amount;
    slot.hits += 1;
}

fn enemy_pet(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(" pet")
}

fn add_map(into: &mut BTreeMap<String, Named>, other: &BTreeMap<String, Named>) {
    for (key, value) in other {
        let slot = into.entry(key.clone()).or_default();
        slot.amount += value.amount;
        slot.hits += value.hits;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Category;

    fn line(sec: u8, msg: &str) -> String {
        format!("[Mon Oct 26 00:00:{sec:02} 2026] {msg}")
    }

    #[test]
    fn motes_sum_in_major_units_until_the_next_zone() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You have entered The Plane of Hate."));
        session.push_line(&line(
            1,
            "You looted a Mote of Major Potential from a spite golem's corpse and stored it in your currency",
        ));
        session.push_line(&line(
            2,
            "You looted a Mote of Greater Potential from a kiraikuei's corpse and stored it in your currency",
        ));
        session.push_line(&line(
            3,
            "You looted a Mote of Potential from Cazic-Thule's corpse and stored it in your currency",
        ));
        session.push_line(&line(
            4,
            "You looted a Mote of Infinitesimal Potential from a bat's corpse and stored it in your currency",
        ));
        assert_eq!(session.mote_points(), 16 + 32 + 8 + 1);
        assert_eq!(session.mote_count("Major"), 1);
        assert_eq!(session.mote_count("Greater"), 1);
        assert_eq!(session.mote_count("Potential"), 1);
        assert_eq!(session.mote_count("Infinitesimal"), 1);
        assert!(session.fights().is_empty());
        session.push_line(&line(
            4,
            "You looted 10 Mote of Major Potential from Reward Chest and stored it in your currency",
        ));
        session.push_line(&line(
            4,
            "You looted 2 Crystallized Sulfur from a bat's corpse and stored it in your tradeskill depot",
        ));
        assert_eq!(session.mote_points(), 16 + 32 + 8 + 1 + 160);
        assert_eq!(session.mote_count("Major"), 11);
        session.push_line(&line(5, "You have entered The Plane of Hate."));
        assert_eq!(session.mote_points(), 0);
        assert_eq!(session.mote_count("Major"), 0);
    }

    #[test]
    fn a_fragment_scores_twice_and_stays_off_the_mote_count() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You have entered The Plane of Hate."));
        session.push_line(&line(
            1,
            "You looted a Mote of Major Potential from a spite golem's corpse and stored it in your currency",
        ));
        session.push_line(&line(
            2,
            "You looted a Fragment of Major Potential from Master Yael's corpse and stored it in your currency",
        ));
        session.push_line(&line(
            3,
            "You looted 4 Fragment of Major Potential from Reward Chest and stored it in your currency",
        ));
        session.push_line(&line(
            4,
            "You looted a Fragment of Potential from a bat's corpse and stored it in your currency",
        ));
        session.push_line(&line(
            5,
            "You looted a Fragment of Infinitesimal Potential from Eye of Veeshan's corpse and stored it in your currency",
        ));
        assert_eq!(session.mote_points(), 16 + 32 + 128 + 16 + 2);
        assert_eq!(session.mote_count("Major"), 1);
        assert_eq!(session.fragment_count("Major"), 5);
        assert_eq!(session.fragment_count("Potential"), 1);
        assert_eq!(session.fragment_count("Infinitesimal"), 1);
        assert!(session.fights().is_empty());
        session.push_line(&line(6, "You have entered The Plane of Hate."));
        assert_eq!(session.mote_points(), 0);
        assert_eq!(session.mote_count("Major"), 0);
        assert_eq!(session.fragment_count("Major"), 0);
    }

    fn at(total: u64, msg: &str) -> String {
        let min = total / 60;
        let sec = total % 60;
        format!("[Mon Oct 26 00:{min:02}:{sec:02} 2026] {msg}")
    }

    #[test]
    fn a_summon_binds_the_first_proper_name_in_the_window() {
        let mut healed = Session::new("Rowan");
        healed.push_line(&at(0, "You begin casting Malignant Dead."));
        healed.push_line(&at(9, "You healed Zartik for 104 hit points by Skin like Steel."));
        healed.push_line(&at(10, "Zartik hits a bat for 20 points of damage."));
        healed.push_line(&at(11, "Xarantik hits a bat for 9 points of damage."));
        assert_eq!(actor_total(&healed, 0, "Rowan"), 20);
        assert_eq!(actor_total(&healed, 0, "Zartik"), 0);
        assert_eq!(actor_total(&healed, 0, "Xarantik"), 9);

        let mut swing = Session::new("Rowan");
        swing.push_line(&at(0, "You begin casting Malignant Dead."));
        swing.push_line(&at(20, "Xarantik slashes a bat for 20 points of damage."));
        assert_eq!(actor_total(&swing, 0, "Rowan"), 20);
        assert_eq!(actor_total(&swing, 0, "Xarantik"), 0);

        let mut missed = Session::new("Rowan");
        missed.push_line(&at(0, "You begin casting Summon Dead."));
        missed.push_line(&at(10, "Xarantik tries to hit a bat, but misses!"));
        missed.push_line(&at(11, "Xarantik hits a bat for 15 points of damage."));
        missed.push_line(&at(12, "Zartik hits a bat for 9 points of damage."));
        assert_eq!(actor_total(&missed, 0, "Rowan"), 15);
        assert_eq!(actor_total(&missed, 0, "Zartik"), 9);

        let mut late = Session::new("Rowan");
        late.push_line(&at(0, "You begin casting Invoke Death VIII."));
        late.push_line(&at(20, "You begin casting Wolf Form V."));
        late.push_line(&at(180, "You healed Zonantik for 113 hit points by Skin like Steel."));
        late.push_line(&at(264, "Zonantik slashes Amygdalan warrior for 157 points of damage."));
        assert_eq!(actor_total(&late, 0, "Rowan"), 157);
        assert_eq!(actor_total(&late, 0, "Zonantik"), 0);

        let mut inside = Session::new("Rowan");
        inside.push_line(&at(0, "You begin casting Malignant Dead."));
        inside.push_line(&at(600, "Jonann hits a bat for 4 points of damage."));
        assert_eq!(actor_total(&inside, 0, "Rowan"), 4);

        let mut outside = Session::new("Rowan");
        outside.push_line(&at(0, "You begin casting Malignant Dead."));
        outside.push_line(&at(601, "You hit a bat for 1 point of damage."));
        outside.push_line(&at(601, "Jonann hits a bat for 4 points of damage."));
        assert_eq!(actor_total(&outside, 0, "Rowan"), 1);
        assert_eq!(actor_total(&outside, 0, "Jonann"), 4);
    }

    #[test]
    fn a_summon_window_stays_through_the_next_spell_and_skips_the_wrong_names() {
        let mut augment = Session::new("Rowan");
        augment.push_line(&at(0, "You begin casting Malignant Dead."));
        augment.push_line(&at(16, "You begin casting Augment Death."));
        augment.push_line(&at(17, "Gobn hits a bat for 11 points of damage."));
        assert_eq!(actor_total(&augment, 0, "Rowan"), 11);

        let mut horse = Session::new("Rowan");
        horse.push_line(&at(0, "You begin casting Summon Horse."));
        horse.push_line(&at(5, "You hit a bat for 1 point of damage."));
        horse.push_line(&at(5, "Xarantik hits a bat for 20 points of damage."));
        assert_eq!(actor_total(&horse, 0, "Rowan"), 1);
        assert_eq!(actor_total(&horse, 0, "Xarantik"), 20);

        let mut fizzle = Session::new("Rowan");
        fizzle.push_line(&at(0, "You begin casting Malignant Dead."));
        fizzle.push_line(&at(2, "Your Malignant Dead spell fizzles."));
        fizzle.push_line(&at(5, "You hit a bat for 1 point of damage."));
        fizzle.push_line(&at(5, "Zartik hits a bat for 20 points of damage."));
        assert_eq!(actor_total(&fizzle, 0, "Rowan"), 1);
        assert_eq!(actor_total(&fizzle, 0, "Zartik"), 20);

        let mut grouped = Session::new("Rowan");
        grouped.push_line(&at(0, "You have joined the group."));
        grouped.push_line(&at(1, "Brakka has joined the group."));
        grouped.push_line(&at(2, "You begin casting Malignant Dead."));
        grouped.push_line(&at(5, "Brakka hits a bat for 12 points of damage."));
        grouped.push_line(&at(6, "Zartik hits a bat for 20 points of damage."));
        assert_eq!(actor_total(&grouped, 0, "Brakka"), 12);
        assert_eq!(actor_total(&grouped, 0, "Rowan"), 20);
        assert_eq!(actor_total(&grouped, 0, "Zartik"), 0);

        let mut other_heal = Session::new("Rowan");
        other_heal.push_line(&at(0, "You begin casting Malignant Dead."));
        other_heal.push_line(&at(3, "Brakka healed Rowan for 10 hit points by Complete Heal."));
        other_heal.push_line(&at(4, "Zartik hits a bat for 20 points of damage."));
        assert_eq!(actor_total(&other_heal, 0, "Rowan"), 20);
        assert_eq!(actor_total(&other_heal, 0, "Brakka"), 0);

        let mut npc = Session::new("Rowan");
        npc.push_line(&at(0, "a ghoul ritualist animates an undead servant."));
        npc.push_line(&at(1, "You have been summoned!"));
        npc.push_line(&at(2, "You hit a bat for 1 point of damage."));
        npc.push_line(&at(2, "Zartik hits a bat for 20 points of damage."));
        assert_eq!(actor_total(&npc, 0, "Rowan"), 1);
        assert_eq!(actor_total(&npc, 0, "Zartik"), 20);

        let mut old_pet = Session::new("Rowan");
        old_pet.push_line(&at(0, "Gonn says, 'Following you, Master.'"));
        old_pet.push_line(&at(1, "You begin casting Malignant Dead."));
        old_pet.push_line(&at(2, "Gonn hits a bat for 4 points of damage."));
        old_pet.push_line(&at(3, "Zartik hits a bat for 9 points of damage."));
        assert_eq!(actor_total(&old_pet, 0, "Rowan"), 13);
        assert_eq!(actor_total(&old_pet, 0, "Zartik"), 0);
    }

    #[test]
    fn a_pet_say_binds_until_that_name_dies() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "An abhorrent says, 'Sorry, Master... calming down.'"));
        session.push_line(&line(1, "An abhorrent hits a bat for 15 points of damage."));
        assert_eq!(actor_total(&session, 0, "Rowan"), 15);
        session.push_line(&line(2, "An abhorrent died."));
        session.push_line(&line(3, "An abhorrent hits a bat for 9 points of damage."));
        assert_eq!(actor_total(&session, 0, "Rowan"), 15);
        assert_eq!(actor_total(&session, 0, "An abhorrent"), 0);

        let mut wake = Session::new("Rowan");
        wake.push_line(&line(0, "Gonn told you, 'I am unable to wake Bzzazzt, Master.'"));
        wake.push_line(&line(1, "Gonn hits a bat for 8 points of damage."));
        assert_eq!(actor_total(&wake, 0, "Rowan"), 8);

        let mut player = Session::new("Rowan");
        player.push_line(&line(0, "Xonekn says, 'As you wish, oh great one.'"));
        player.push_line(&line(1, "You hit a bat for 1 point of damage."));
        player.push_line(&line(1, "Xonekn hits a bat for 8 points of damage."));
        assert_eq!(actor_total(&player, 0, "Rowan"), 1);
        assert_eq!(actor_total(&player, 0, "Xonekn"), 8);
    }

    #[test]
    fn an_unknown_name_counts_alone_until_it_turns_out_to_be_your_pet() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You hit a bat for 10 points of damage."));
        session.push_line(&line(1, "Gonn hits a bat for 30 points of damage."));
        session.push_line(&line(1, "Gonn healed Rowan for 5 hit points by Mend."));
        assert_eq!(actor_total(&session, 0, "Gonn"), 30);
        assert_eq!(actor_total(&session, 0, "Rowan"), 10);
        session.push_line(&line(2, "Gonn says, 'Following you, Master.'"));
        assert_eq!(actor_total(&session, 0, "Gonn"), 0);
        assert_eq!(actor_total(&session, 0, "Rowan"), 40);
        assert_eq!(session.fights()[0].actors.get("rowan").unwrap().pets["gonn"].damage.melee, 30);
        assert_eq!(heal_of(&session, 0, "Rowan"), (5, 0));
        assert_eq!(heal_of(&session, 0, "Gonn"), (0, 0));
    }

    #[test]
    fn my_leader_is_folds_a_group_pet_into_its_owner() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Mirel has joined the group."));
        session.push_line(&line(1, "You hit a bat for 10 points of damage."));
        session.push_line(&line(2, "Xabober hits a bat for 25 points of damage."));
        session.push_line(&line(3, "Mirel slashes a bat for 5 points of damage."));
        assert_eq!(actor_total(&session, 0, "Xabober"), 25);
        session.push_line(&line(4, "Xabober says, 'My leader is Mirel.'"));
        session.push_line(&line(5, "Xabober hits a bat for 15 points of damage."));
        assert_eq!(actor_total(&session, 0, "Xabober"), 0);
        let mirel = session.fights()[0].actors.get("mirel").unwrap();
        assert_eq!((mirel.personal(), mirel.pets["xabober"].damage.total()), (5, 40));
        // A group member's pet keeps the clock like the member does.
        assert_eq!(session.fights()[0].last_damage.sec, 5);
    }

    #[test]
    fn a_possessive_pet_name_belongs_to_its_owner() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Mirel has joined the group."));
        session.push_line(&line(1, "Mirel`s warder bites a bat for 20 points of damage."));
        session.push_line(&line(2, "Rowan`s pet hits a bat for 7 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].actors.get("mirel").unwrap().pets["mirel`s warder"].damage.melee, 20);
        assert_eq!(session.fights()[0].actors.get("rowan").unwrap().pets["rowan`s pet"].damage.melee, 7);
        assert!(session.fights()[0].actors.get("mirel`s warder").is_none());
    }

    #[test]
    fn a_fight_keeps_the_zone_it_opened_in() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You have entered The Plane of Hate."));
        session.push_line(&line(1, "Rowan hits a bat for 10 points of damage."));
        session.push_line(&line(10, "You have entered The Plane of Sky."));
        session.push_line(&line(11, "Rowan hits a rat for 30 points of damage."));
        assert_eq!(session.fights().len(), 2);
        assert_eq!(session.fights()[0].zone, "The Plane of Hate");
        assert_eq!(session.fights()[1].zone, "The Plane of Sky");
        session.push_line(&line(20, "You have entered The Plane of Hate."));
        session.push_line(&line(21, "Rowan hits a wolf for 5 points of damage."));
        assert_eq!(session.fights()[2].zone, "The Plane of Hate");
    }

    #[test]
    fn player_opens_a_fight_and_an_npc_does_not() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a goblin hits a bat for 10 points of damage."));
        assert!(session.fights().is_empty());
        session.push_line(&line(1, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(2, "a goblin hits a bat for 4 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "a bat");
        assert_eq!(actor_total(&session, 0, "a goblin"), 0);
        assert_eq!(actor_total(&session, 0, "Brakka"), 10);
        assert_eq!(fight_total(&session, 0), 10);
        // A mob hitting a mob is not your side and does not keep the fight.
        assert_eq!(session.fights()[0].last_damage.sec, 1);
    }

    #[test]
    fn same_name_line_is_dropped() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a goblin hits a goblin for 10 points of damage."));
        session.push_line(&line(1, "A goblin hits a goblin for 9 points of damage."));
        assert!(session.fights().is_empty());
        session.push_line(&line(2, "Brakka hits a goblin for 10 points of damage."));
        session.push_line(&line(3, "a goblin hits a goblin for 8 points of damage."));
        assert_eq!(fight_total(&session, 0), 10);
    }

    #[test]
    fn same_spelling_ignores_case_and_joins_one_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits A bat for 10 points of damage."));
        session.push_line(&line(1, "Odessa hits a bat for 5 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "A bat");
        assert_eq!(fight_total(&session, 0), 15);
    }

    #[test]
    fn slain_does_not_close_and_quiet_starts_a_new_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(3, "You have slain a bat!"));
        assert!(session.fights()[0].closed.is_none());
        session.push_line(&line(4, "Brakka hits a rat for 40 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "a rat");
        assert_eq!(fight_total(&session, 0), 50);
        session.push_line(&line(12, "You say, 'now'"));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 12);
        session.push_line(&line(13, "Brakka hits a bat for 7 points of damage."));
        assert_eq!(session.fights().len(), 2);
        assert_eq!(session.fights()[1].target, "a bat");
        assert!(session.fights()[1].closed.is_none());
    }

    #[test]
    fn a_hit_at_eight_seconds_on_another_mob_stays_one_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(8, "Brakka hits a rat for 6 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(session.fights()[0].target, "a bat");
        assert_eq!(fight_total(&session, 0), 16);
    }

    #[test]
    fn equal_targets_keep_the_first_name() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "Brakka hits a rat for 10 points of damage."));
        assert_eq!(session.fights()[0].target, "a bat");
        session.push_line(&line(2, "Brakka hits a rat for 1 points of damage."));
        assert_eq!(session.fights()[0].target, "a rat");
    }

    #[test]
    fn a_whiff_while_you_are_still_fighting_does_not_split_the_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(8, "You try to shoot a bat, but miss!"));
        session.push_line(&line(16, "A bat tries to punch YOU, but YOU dodge!"));
        session.push_line(&line(24, "A bat tries to punch YOU, but YOU are INVULNERABLE!"));
        session.push_line(&line(32, "You try to kick a bat, but a bat's magical skin absorbs the blow!"));
        assert_eq!(session.fights().len(), 1);
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(fight_total(&session, 0), 10);
        assert_eq!(session.fights()[0].last_damage.sec, 32);
        session.push_line(&line(40, "You say, 'now'"));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 40);
        session.push_line(&line(41, "Brakka hits a bat for 4 points of damage."));
        assert_eq!(session.fights().len(), 2);
    }

    #[test]
    fn a_miss_on_another_mob_does_not_keep_this_fight_open() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(8, "Lissa tries to slash a rat, but misses!"));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 8);
        assert_eq!(fight_total(&session, 0), 10);
    }

    #[test]
    fn a_group_miss_against_the_mob_already_in_this_fight_keeps_it() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Lissa has joined the group."));
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(8, "Lissa tries to slash a bat, but a bat dodges!"));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(fight_total(&session, 0), 10);
        assert_eq!(session.fights()[0].last_damage.sec, 8);
    }

    #[test]
    fn a_stranger_on_the_same_mob_name_does_not_keep_the_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(2, "Lissa hits a bat for 7 points of damage."));
        session.push_line(&line(3, "Lissa tries to slash a bat, but a bat dodges!"));
        assert_eq!(fight_total(&session, 0), 17);
        assert_eq!(session.fights()[0].last_damage.sec, 0);
        session.push_line(&line(5, "Lissa hits a bat for 7 points of damage."));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 5);
        assert_eq!(fight_total(&session, 0), 17);
        assert_eq!(session.fights().len(), 1);
    }

    #[test]
    fn a_stranger_neither_opens_a_fight_nor_joins_on_another_mob() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Lissa hits a rat for 7 points of damage."));
        assert!(session.fights().is_empty());
        session.push_line(&line(1, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(2, "Lissa hits a rat for 7 points of damage."));
        assert_eq!(fight_total(&session, 0), 10);
        assert_eq!(actor_total(&session, 0, "Lissa"), 0);
    }

    #[test]
    fn a_mob_still_hitting_you_keeps_the_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(6, "A bat bites YOU for 4 points of damage."));
        session.push_line(&line(12, "A bat bites YOU for 4 points of damage."));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(session.fights()[0].last_damage.sec, 12);
        session.push_line(&line(13, "A rat bites YOU for 4 points of damage."));
        session.push_line(&line(20, "A rat bites YOU for 4 points of damage."));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 20);
    }

    #[test]
    fn a_miss_does_not_open_a_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "You try to shoot a bat, but miss!"));
        session.push_line(&line(1, "A bat tries to punch YOU, but YOU are INVULNERABLE!"));
        assert!(session.fights().is_empty());
    }

    #[test]
    fn four_quiet_seconds_close_on_the_later_line_and_a_hit_extends() {
        assert_eq!(QUIET_SECS, 4);
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(3, "You say, 'hi'"));
        assert!(session.fights()[0].closed.is_none());
        session.push_line(&line(4, "Brakka hits a bat for 6 points of damage."));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(fight_total(&session, 0), 16);
        session.push_line(&line(8, "You say, 'now'"));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 8);
        assert_eq!(session.fights().len(), 1);
    }

    #[test]
    fn your_cast_while_fighting_holds_the_close_but_adds_no_time() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(3, "You begin casting Ice Comet."));
        session.push_line(&line(5, "a bat tries to hit Lissa, but misses!"));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(session.fights()[0].last_damage.sec, 0);
        session.push_line(&line(6, "You hit a bat for 300 points of cold damage by Ice Comet."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(fight_total(&session, 0), 310);
        assert_eq!(session.fights()[0].seconds(None), 6);

        // A buff after the fight is over does not hold anything.
        let mut after = Session::new("Brakka");
        after.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        after.push_line(&line(5, "You begin casting Spirit of Wolf."));
        assert_eq!(after.fights()[0].closed.unwrap().sec, 5);

        // A cast only holds once. A chain of buffs does not keep the fight alive.
        let mut chain = Session::new("Brakka");
        chain.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        chain.push_line(&line(3, "You begin casting Spirit of Wolf."));
        chain.push_line(&line(6, "You begin casting Shield of Words."));
        chain.push_line(&line(7, "You say, 'done'"));
        assert_eq!(chain.fights()[0].closed.unwrap().sec, 7);
    }

    #[test]
    fn no_later_line_leaves_the_fight_open() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(session.fights()[0].seconds(session.latest()), 1);
    }

    #[test]
    fn open_fight_seconds_stop_at_the_last_hit() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 9 points of damage."));
        session.push_line(&line(3, "You say, 'still'"));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(session.fights()[0].seconds(session.latest()), 1);
    }

    #[test]
    fn the_quiet_gap_before_close_is_not_duration() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(3, "Brakka hits a bat for 5 points of damage."));
        session.push_line(&line(20, "You say, 'now'"));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 20);
        assert_eq!(session.fights()[0].last_damage.sec, 3);
        assert_eq!(session.fights()[0].seconds(session.latest()), 3);
    }

    #[test]
    fn your_death_does_not_close_the_mob() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(2, "You have been slain by a bat!"));
        assert!(session.fights()[0].closed.is_none());
    }

    #[test]
    fn a_hit_on_you_does_not_open_a_fight_named_after_you() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "A goblin hits YOU for 8 points of damage."));
        assert!(session.fights().is_empty());
    }

    #[test]
    fn a_hit_on_an_enemy_pet_does_not_open_a_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(
            0,
            "Kentik cleaves a sarcophagus sentry pet for 76 points of damage.",
        ));
        session.push_line(&line(
            0,
            "A sarcophagus sentry pet is pierced by YOUR thorns for 30 points of non-melee damage.",
        ));
        assert!(session.fights().is_empty());
        session.push_line(&line(
            1,
            "You shoot a sarcophagus sentry for 10 points of damage.",
        ));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "a sarcophagus sentry");
    }

    #[test]
    fn an_enemy_pet_does_not_get_a_damage_row() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(
            0,
            "You shoot a sarcophagus sentry for 10 points of damage.",
        ));
        session.push_line(&line(
            1,
            "A sarcophagus sentry pet bashes a sarcophagus sentry for 40 points of damage.",
        ));
        session.push_line(&line(
            1,
            "A sarcophagus sentry pet bashes YOU for 13 points of damage.",
        ));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(actor_total(&session, 0, "A sarcophagus sentry pet"), 0);
        assert_eq!(taken_sum(&session, 0), 13);
        assert_eq!(actor_total(&session, 0, "Brakka"), 10);
    }

    #[test]
    fn your_pet_whose_name_ends_in_pet_still_folds() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a wolf pet told you, 'Attacking a bat Master.'"));
        session.push_line(&line(1, "a wolf pet hits a bat for 15 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "a bat");
        assert_eq!(actor_total(&session, 0, "Brakka"), 15);
        assert!(session.fights()[0].actors.get("a wolf pet").is_none());
        assert_eq!(session.fights()[0].actors.get("brakka").unwrap().pets["a wolf pet"].damage.melee, 15);
    }

    #[test]
    fn master_folds_damage_and_heals_until_charm_ends() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        session.push_line(&line(1, "a wolf hits a bat for 15 points of damage."));
        session.push_line(&line(1, "a wolf healed You for 5 (9) hit points by Heal."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(actor_total(&session, 0, "Brakka"), 15);
        assert!(session.fights()[0].actors.get("a wolf").is_none());
        assert_eq!(session.fights()[0].actors.get("brakka").unwrap().pets["a wolf"].damage.melee, 15);
        assert_eq!(heal_of(&session, 0, "Brakka"), (5, 4));
        session.push_line(&line(2, "Your charm spell on a wolf wears off."));
        session.push_line(&line(3, "a wolf hits a bat for 6 points of damage."));
        session.push_line(&line(3, "a wolf healed You for 2 hit points by Heal."));
        assert_eq!(actor_total(&session, 0, "Brakka"), 15);
        assert_eq!(actor_total(&session, 0, "a wolf"), 0);
        assert_eq!(heal_of(&session, 0, "Brakka"), (5, 4));
        assert_eq!(heal_of(&session, 0, "a wolf"), (0, 0));
    }

    #[test]
    fn unnamed_charm_end_stops_only_a_single_folded_name() {
        let mut one = Session::new("Brakka");
        one.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        one.push_line(&line(0, "Brakka hits a bat for 1 points of damage."));
        one.push_line(&line(1, "Your charm spell wears off."));
        one.push_line(&line(2, "a wolf hits a bat for 6 points of damage."));
        assert_eq!(actor_total(&one, 0, "a wolf"), 0);
        assert_eq!(actor_total(&one, 0, "Brakka"), 1);

        let mut two = Session::new("Brakka");
        two.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        two.push_line(&line(0, "a bear told you, 'Attacking a bat Master.'"));
        two.push_line(&line(1, "Your charm spell has worn off."));
        two.push_line(&line(2, "a wolf hits a bat for 6 points of damage."));
        two.push_line(&line(2, "a bear hits a bat for 7 points of damage."));
        assert_eq!(actor_total(&two, 0, "Brakka"), 13);
    }

    #[test]
    fn npc_healer_is_ignored_unless_it_is_your_pet() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "a cleric healed Brakka for 30 hit points by Heal."));
        assert!(session.fights()[0].heals.is_empty());
        session.push_line(&line(1, "Odessa healed Brakka for 8 (10) hit points by Heal."));
        assert_eq!(heal_of(&session, 0, "Odessa"), (8, 2));
    }

    #[test]
    fn heal_does_not_extend_and_counts_on_the_closing_line() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(8, "Brakka healed Brakka for 5 hit points by Heal."));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 8);
        assert_eq!(session.fights()[0].last_damage.sec, 0);
        assert_eq!(heal_of(&session, 0, "Brakka"), (5, 0));
        assert_eq!(session.fights()[0].heals[0].target, "Brakka");
    }

    #[test]
    fn an_ally_hit_counts_on_the_open_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "A goblin hits Odessa for 40 points of damage."));
        session.push_line(&line(1, "A goblin hits YOU for 8 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "a bat");
        assert_eq!(taken_of(&session, 0, "Odessa"), 40);
        assert_eq!(taken_of(&session, 0, "Brakka"), 8);
    }

    #[test]
    fn taken_is_only_damage_on_you() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "A goblin hits YOU for 8 points of damage."));
        session.push_line(&line(1, "A goblin hits Brakka for 3 points of damage."));
        session.push_line(&line(1, "A goblin hits a wolf for 20 points of damage."));
        session.push_line(&line(1, "You are burned by YOUR flames for 10 points of non-melee damage."));
        assert_eq!(taken_sum(&session, 0), 11);
        assert_eq!(session.fights().len(), 1);
    }

    #[test]
    fn max_hit_is_your_later_tie_and_ignores_the_pet() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        session.push_line(&line(1, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(2, "a wolf hits a bat for 99 points of damage."));
        session.push_line(&line(3, "Brakka shoots a bat for 10 points of damage."));
        let max = session.fights()[0].max_hit.as_ref().unwrap();
        assert_eq!(max.amount, 10);
        assert_eq!(max.category, Category::Bow);
        assert_eq!(max.stamp.sec, 3);
        assert_eq!(max.target, "a bat");
    }

    #[test]
    fn combine_counts_a_shared_line_once_and_skips_the_gap() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(10, "You have slain a bat!"));
        session.push_line(&line(5, "Brakka hits a rat for 10 points of damage."));
        session.push_line(&line(15, "A rat has been slain by Brakka!"));
        session.push_line(&line(6, "Odessa healed Brakka for 4 (7) hit points by Heal."));
        session.push_line(&line(6, "A goblin hits YOU for 8 points of damage."));
        let ids: Vec<u64> = session.fights().iter().map(|fight| fight.id).collect();
        let combined = session.combine(&ids);
        // Two one-hit fights. The gap between them is not combat time.
        assert_eq!(combined.seconds, 2);
        let heal = combined.heals.iter().map(|row| row.amount).sum::<u64>();
        assert_eq!(heal, 4);
        let taken = combined.taken.iter().map(|row| row.amount).sum::<u64>();
        assert_eq!(taken, 8);

        let mut gapped = Session::new("Brakka");
        gapped.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        gapped.push_line(&line(8, "You say, 'gap'"));
        gapped.push_line(&line(9, "Odessa healed Brakka for 9 hit points by Heal."));
        gapped.push_line(&line(9, "A goblin hits YOU for 8 points of damage."));
        gapped.push_line(&line(12, "Brakka hits a rat for 10 points of damage."));
        let ids: Vec<u64> = gapped.fights().iter().map(|fight| fight.id).collect();
        let combined = gapped.combine(&ids);
        assert!(combined.heals.is_empty());
        assert!(combined.taken.is_empty());
        assert_eq!(combined.seconds, 2);
        assert_eq!(combined.actors.values().map(Actor::total).sum::<u64>(), 20);
    }

    #[test]
    fn combine_max_hit_keeps_the_later_tie_and_names_the_mob() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "You have slain a bat!"));
        session.push_line(&line(3, "Brakka shoots a rat for 10 points of damage."));
        session.push_line(&line(4, "You have slain a rat!"));
        let ids: Vec<u64> = session.fights().iter().map(|fight| fight.id).collect();
        let max = session.combine(&ids).max_hit.unwrap();
        assert_eq!(max.amount, 10);
        assert_eq!(max.category, Category::Bow);
        assert_eq!(max.target, "a rat");
        assert_eq!(max.stamp.sec, 3);
    }

    #[test]
    fn a_grouped_named_boss_is_a_mob_and_a_teammate_is_not() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Lissa invites you to join a group."));
        session.push_line(&line(0, "You notify Lissa that you agree to join the group."));
        session.push_line(&line(0, "You have joined the group."));
        session.push_line(&line(0, "Mirel has joined the group."));
        session.push_line(&line(0, "Corvin is now the leader of your group."));
        session.push_line(&line(1, "Terror hits a toad for 50 points of damage."));
        assert!(session.fights().is_empty());
        session.push_line(&line(1, "Rowan shoots Cazic-Thule for 100 points of damage."));
        session.push_line(&line(1, "Mirel slashes Cazic-Thule for 40 points of damage."));
        session.push_line(&line(1, "Lissa frenzies on Cazic-Thule for 30 points of damage."));
        session.push_line(&line(2, "Cazic-Thule kicks Mirel for 80 points of damage."));
        session.push_line(&line(2, "Cazic-Thule kicks Corvin for 9 points of damage."));
        session.push_line(&line(2, "Cazic-Thule kicks a toad for 15 points of damage."));
        session.push_line(&line(2, "Rowan shoots a toad for 5 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "Cazic-Thule");
        assert_eq!(actor_total(&session, 0, "Rowan"), 105);
        assert_eq!(actor_total(&session, 0, "Mirel"), 40);
        assert_eq!(actor_total(&session, 0, "Lissa"), 30);
        assert_eq!(actor_total(&session, 0, "Cazic-Thule"), 0);
        assert_eq!(taken_of(&session, 0, "Mirel"), 80);
        assert_eq!(taken_of(&session, 0, "Corvin"), 9);
        assert_eq!(taken_of(&session, 0, "Rowan"), 0);
    }

    #[test]
    fn leaving_the_group_still_counts_a_named_mob_you_hit() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You have joined the group."));
        session.push_line(&line(1, "Rowan hits Terror for 10 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "Terror");
        session.push_line(&line(1, "You have left the group."));
        session.push_line(&line(9, "You say, 'out'"));
        session.push_line(&line(10, "Rowan hits Terror for 10 points of damage."));
        assert_eq!(session.fights().len(), 2);
        assert_eq!(session.fights()[1].target, "Terror");
    }

    #[test]
    fn an_invite_alone_does_not_make_a_teammate() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Lissa invites you to join a group."));
        session.push_line(&line(1, "Rowan hits Terror for 10 points of damage."));
        session.push_line(&line(1, "A goblin hits Lissa for 40 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "Terror");
        assert_eq!(fight_total(&session, 0), 10);
        assert_eq!(taken_of(&session, 0, "Lissa"), 40);
    }

    #[test]
    fn ungrouped_single_word_mobs_count_after_you_or_your_pet_hit_them() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Gonn told you, 'Attacking Bzzazzt Master.'"));
        session.push_line(&line(0, "You shoot Bzzazzt for 14 points of damage."));
        session.push_line(&line(1, "Gonn slashes Bzzazzt for 75 points of damage."));
        session.push_line(&line(1, "Bzzazzt stings Gonn for 210 points of damage."));
        session.push_line(&line(1, "Bzzazzt stings YOU for 8 points of damage."));
        session.push_line(&line(1, "Garartik shoots Bzzazzt for 20 points of damage."));
        session.push_line(&line(2, "You shoot Bazzzazzt for 19 points of damage."));
        session.push_line(&line(2, "You shoot Bzzzt for 18 points of damage."));
        session.push_line(&line(3, "You shoot Bazzt Zzzt for 200 points of damage."));
        session.push_line(&line(3, "A goblin hits Odessa for 7 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "Bazzt Zzzt");
        assert_eq!(session.fights()[0].mob_count(), 4);
        let mobs = session.fights()[0].mobs();
        let mut named: Vec<(&str, u64)> = mobs.iter().map(|(_, name, amount)| (name.as_str(), *amount)).collect();
        named.sort();
        assert_eq!(
            named,
            [
                ("Bazzt Zzzt", 200),
                ("Bazzzazzt", 19),
                ("Bzzazzt", 109),
                ("Bzzzt", 18),
            ]
        );
        assert_eq!(actor_total(&session, 0, "Rowan"), 14 + 75 + 19 + 18 + 200);
        assert_eq!(actor_total(&session, 0, "Garartik"), 20);
        assert_eq!(taken_of(&session, 0, "Rowan"), 8);
        assert_eq!(taken_of(&session, 0, "Odessa"), 7);
        assert!(session.fights()[0].mobs().iter().all(|(_, name, _)| name != "Gonn" && name != "Odessa"));
    }

    #[test]
    fn your_shot_on_a_charmed_npc_name_keeps_the_fight() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Rowan shoots a goblin for 10 points of damage."));
        session.push_line(&line(
            1,
            "A knight of innoruuk told you, 'Attacking a goblin Master.'",
        ));
        session.push_line(&line(
            8,
            "Rowan shoots a knight of innoruuk for 40 points of damage.",
        ));
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(session.fights()[0].last_damage.sec, 8);
        assert_eq!(session.fights()[0].mob_count(), 2);
        assert_eq!(fight_total(&session, 0), 50);
        session.push_line(&line(
            9,
            "A sage hits a knight of innoruuk for 100 points of damage.",
        ));
        assert_eq!(fight_total(&session, 0), 50);
        assert_eq!(session.fights()[0].mob_count(), 2);
        assert_eq!(session.fights()[0].last_damage.sec, 8);
        session.push_line(&line(
            16,
            "A sage tries to hit a knight of innoruuk, but misses!",
        ));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 16);
        assert_eq!(session.fights()[0].last_damage.sec, 8);
    }

    #[test]
    fn a_different_mobs_miss_on_you_does_not_keep_the_fight() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(
            0,
            "Rowan shoots a knight of innoruuk for 10 points of damage.",
        ));
        session.push_line(&line(
            8,
            "A champion of innoruuk tries to punch YOU, but misses!",
        ));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 8);
        assert_eq!(session.fights()[0].last_damage.sec, 0);
        session.push_line(&line(
            9,
            "Rowan shoots a champion of innoruuk for 40 points of damage.",
        ));
        assert_eq!(session.fights().len(), 2);
        assert!(session.fights()[1].closed.is_none());
        assert_eq!(session.fights()[1].target, "a champion of innoruuk");
    }

    #[test]
    fn allure_wearing_off_stops_the_charmed_npc() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(
            0,
            "A champion of innoruuk told you, 'Attacking a knight of innoruuk Master.'",
        ));
        session.push_line(&line(
            1,
            "A champion of innoruuk hits a knight of innoruuk for 30 points of damage.",
        ));
        assert_eq!(actor_total(&session, 0, "Rowan"), 30);
        session.push_line(&line(
            2,
            "Your Allure V spell has worn off of a champion of innoruuk.",
        ));
        session.push_line(&line(
            3,
            "A champion of innoruuk hits a knight of innoruuk for 80 points of damage.",
        ));
        assert_eq!(actor_total(&session, 0, "Rowan"), 30);
        assert_eq!(actor_total(&session, 0, "A champion of innoruuk"), 0);
        session.push_line(&line(
            11,
            "A champion of innoruuk tries to punch YOU, but misses!",
        ));
        assert_eq!(session.fights()[0].closed.unwrap().sec, 11);
        // The freed NPC hitting another mob is not your side. The clock stays at your pet's last hit.
        assert_eq!(session.fights()[0].last_damage.sec, 1);
    }

    #[test]
    fn slaying_the_charmed_npc_stops_folding_that_name() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(
            0,
            "A knight of innoruuk told you, 'Attacking a goblin Master.'",
        ));
        session.push_line(&line(
            0,
            "A knight of innoruuk hits a goblin for 10 points of damage.",
        ));
        session.push_line(&line(1, "You have slain a knight of innoruuk!"));
        session.push_line(&line(
            2,
            "A knight of innoruuk hits a goblin for 40 points of damage.",
        ));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(actor_total(&session, 0, "Rowan"), 10);
        assert_eq!(actor_total(&session, 0, "A knight of innoruuk"), 0);
    }

    #[test]
    fn own_charm_cast_binds_the_next_landing_until_it_wears_off() {
        let mut enchanter = Session::new("Rowan");
        enchanter.push_line(&line(0, "You begin casting Allure X."));
        enchanter.push_line(&line(3, "an elite dragoon has been charmed."));
        enchanter.push_line(&line(4, "an elite dragoon hits a bat for 10 points of damage."));
        assert_eq!(actor_total(&enchanter, 0, "Rowan"), 10);
        assert_eq!(actor_total(&enchanter, 0, "an elite dragoon"), 0);
        enchanter.push_line(&line(5, "Your Allure X spell has worn off of an elite dragoon."));
        enchanter.push_line(&line(6, "an elite dragoon hits a bat for 40 points of damage."));
        assert_eq!(actor_total(&enchanter, 0, "Rowan"), 10);
        assert_eq!(actor_total(&enchanter, 0, "an elite dragoon"), 0);

        let mut druid = Session::new("Rowan");
        druid.push_line(&line(0, "You begin casting Allure of the Wild."));
        druid.push_line(&line(7, "a stonesnake blinks."));
        druid.push_line(&line(8, "a stonesnake hits a bat for 15 points of damage."));
        assert_eq!(actor_total(&druid, 0, "Rowan"), 15);
        druid.push_line(&line(9, "Your Allure of the Wild spell has worn off of a stonesnake."));
        druid.push_line(&line(10, "a stonesnake hits a bat for 9 points of damage."));
        assert_eq!(actor_total(&druid, 0, "Rowan"), 15);
        assert_eq!(actor_total(&druid, 0, "a stonesnake"), 0);
    }

    #[test]
    fn a_second_or_late_landing_stays_someone_elses() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You begin casting Allure X."));
        session.push_line(&line(3, "an elite dragoon has been charmed."));
        session.push_line(&line(4, "a stonesnake blinks."));
        session.push_line(&line(5, "an elite dragoon hits a bat for 10 points of damage."));
        session.push_line(&line(5, "a stonesnake hits a bat for 7 points of damage."));
        assert_eq!(actor_total(&session, 0, "Rowan"), 10);
        assert_eq!(fight_total(&session, 0), 10);

        let mut late = Session::new("Rowan");
        late.push_line(&line(0, "You begin casting Allure of the Wild."));
        late.push_line(&line(13, "a stonesnake blinks."));
        late.push_line(&line(14, "a stonesnake hits a bat for 15 points of damage."));
        assert!(late.fights().is_empty());

        let mut edge = Session::new("Rowan");
        edge.push_line(&line(0, "You begin casting Allure of the Wild."));
        edge.push_line(&line(12, "a stonesnake blinks."));
        edge.push_line(&line(12, "a stonesnake hits a bat for 15 points of damage."));
        assert_eq!(actor_total(&edge, 0, "Rowan"), 15);
    }

    #[test]
    fn fizzle_interrupt_and_another_cast_drop_the_charm_arm() {
        let mut fizzle = Session::new("Rowan");
        fizzle.push_line(&line(0, "You begin casting Allure of the Wild."));
        fizzle.push_line(&line(1, "Your Allure of the Wild spell fizzles!"));
        fizzle.push_line(&line(2, "a stonesnake blinks."));
        fizzle.push_line(&line(3, "a stonesnake hits a bat for 15 points of damage."));
        assert!(fizzle.fights().is_empty());

        let mut interrupted = Session::new("Rowan");
        interrupted.push_line(&line(0, "You begin casting Allure X."));
        interrupted.push_line(&line(1, "Your Allure X spell is interrupted."));
        interrupted.push_line(&line(2, "an elite dragoon has been charmed."));
        interrupted.push_line(&line(3, "an elite dragoon hits a bat for 10 points of damage."));
        assert!(interrupted.fights().is_empty());

        let mut other = Session::new("Rowan");
        other.push_line(&line(0, "You begin casting Allure of the Wild."));
        other.push_line(&line(2, "You begin casting Complete Heal."));
        other.push_line(&line(3, "a stonesnake blinks."));
        other.push_line(&line(4, "a stonesnake hits a bat for 15 points of damage."));
        assert!(other.fights().is_empty());

        let mut stranger = Session::new("Rowan");
        stranger.push_line(&line(0, "Odessa begins casting Allure of the Wild."));
        stranger.push_line(&line(3, "a stonesnake blinks."));
        stranger.push_line(&line(4, "a stonesnake hits a bat for 15 points of damage."));
        assert!(stranger.fights().is_empty());

        let mut kept = Session::new("Rowan");
        kept.push_line(&line(0, "You begin casting Allure of the Wild."));
        kept.push_line(&line(1, "Your Complete Heal spell fizzles!"));
        kept.push_line(&line(2, "a stonesnake blinks."));
        kept.push_line(&line(3, "a stonesnake hits a bat for 15 points of damage."));
        assert_eq!(actor_total(&kept, 0, "Rowan"), 15);
    }

    #[test]
    fn a_non_charm_wear_off_keeps_the_pet() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You begin casting Allure of the Wild."));
        session.push_line(&line(2, "a stonesnake blinks."));
        for (sec, msg) in [
            (3, "Your Mesmerization spell has worn off of a stonesnake."),
            (5, "Your Harmony of Nature spell has worn off of a stonesnake."),
            (7, "Your Scorching Arrow spell has worn off of a stonesnake."),
            (8, "Your Allure of Death spell has worn off of a stonesnake."),
        ] {
            session.push_line(&line(sec, msg));
            session.push_line(&line(sec, "a stonesnake hits a bat for 15 points of damage."));
        }
        assert_eq!(actor_total(&session, 0, "Rowan"), 60);
        session.push_line(&line(9, "Your Allure of the Wild spell has worn off of a stonesnake."));
        session.push_line(&line(10, "a stonesnake hits a bat for 9 points of damage."));
        assert_eq!(actor_total(&session, 0, "Rowan"), 60);
    }

    #[test]
    fn dominate_undead_moans_and_a_second_window_keeps_both() {
        let mut necro = Session::new("Rowan");
        necro.push_line(&line(0, "You begin casting Dominate Undead."));
        necro.push_line(&line(3, "a skeleton moans."));
        necro.push_line(&line(4, "a skeleton hits a bat for 11 points of damage."));
        assert_eq!(actor_total(&necro, 0, "Rowan"), 11);
        assert_eq!(actor_total(&necro, 0, "a skeleton"), 0);

        let mut both = Session::new("Rowan");
        both.push_line(&line(0, "You begin casting Allure X."));
        both.push_line(&line(3, "an elite dragoon has been charmed."));
        both.push_line(&line(4, "You begin casting Dominate Undead."));
        both.push_line(&line(6, "a skeleton moans."));
        both.push_line(&line(7, "an elite dragoon hits a bat for 10 points of damage."));
        both.push_line(&line(7, "a skeleton hits a bat for 7 points of damage."));
        assert_eq!(actor_total(&both, 0, "Rowan"), 17);

        let mut early = Session::new("Rowan");
        early.push_line(&line(0, "a stonesnake blinks."));
        early.push_line(&line(1, "You begin casting Allure of the Wild."));
        early.push_line(&line(2, "a stonesnake blinks."));
        early.push_line(&line(3, "a stonesnake hits a bat for 15 points of damage."));
        assert_eq!(actor_total(&early, 0, "Rowan"), 15);

        let mut death = Session::new("Rowan");
        death.push_line(&line(0, "You begin casting Allure of Death."));
        death.push_line(&line(2, "a skeleton moans."));
        death.push_line(&line(3, "a skeleton hits a bat for 11 points of damage."));
        assert!(death.fights().is_empty());
    }

    #[test]
    fn a_hyphenated_name_is_a_mob_before_you_group() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Rowan shoots Cazic-Thule for 100 points of damage."));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "Cazic-Thule");
        assert_eq!(actor_total(&session, 0, "Rowan"), 100);
    }

    #[test]
    fn vox_and_the_priest_stay_off_the_damage_list_when_hit_first() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "Lady Vox hits YOU for 400 points of damage."));
        session.push_line(&line(
            0,
            "Lady Vox is burned by YOUR flames for 20 points of non-melee damage.",
        ));
        session.push_line(&line(
            1,
            "Lady Vox hits a priest of Nagafen for 200 points of damage.",
        ));
        session.push_line(&line(
            1,
            "a priest of Nagafen hits Lady Vox for 50 points of damage.",
        ));
        session.push_line(&line(1, "a priest of Nagafen hits YOU for 80 points of damage."));
        session.push_line(&line(
            2,
            "a priest of Nagafen told you, 'Attacking Lady Vox Master.'",
        ));
        session.push_line(&line(3, "You hit Lady Vox for 100 points of damage."));
        session.push_line(&line(
            4,
            "a priest of Nagafen hits Lady Vox for 40 points of damage.",
        ));
        session.push_line(&line(
            5,
            "Lady Vox hits a priest of Nagafen for 90 points of damage.",
        ));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].target, "Lady Vox");
        assert_eq!(session.fights()[0].mob_count(), 1);
        assert_eq!(actor_total(&session, 0, "Rowan"), 160);
        assert_eq!(session.fights()[0].actors.get("rowan").unwrap().own.ds, 20);
        assert_eq!(session.fights()[0].actors.get("rowan").unwrap().pets["a priest of nagafen"].damage.melee, 40);
        assert_eq!(actor_total(&session, 0, "Lady Vox"), 0);
        assert_eq!(actor_total(&session, 0, "a priest of Nagafen"), 0);
        assert_eq!(taken_of(&session, 0, "Rowan"), 80);
        assert_eq!(taken_of(&session, 0, "a priest of Nagafen"), 90);
        // Lady Vox is still hitting your pet, so the fight is still on.
        assert_eq!(session.fights()[0].last_damage.sec, 5);
    }

    #[test]
    fn same_map_entry_restarts_the_zone_clock_and_opens_no_fight() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "You have entered The Plane of Sky."));
        assert_eq!(session.fights().len(), 1);
        assert!(session.fights()[0].closed.is_none());
        assert_eq!(fight_total(&session, 0), 10);
        assert_eq!(session.zone(), Some("The Plane of Sky"));
        assert_eq!(session.zone_at().unwrap().sec, 1);
        session.push_line(&line(12, "You have entered The Plane of Sky."));
        assert_eq!(session.zone(), Some("The Plane of Sky"));
        assert_eq!(session.zone_at().unwrap().sec, 12);
        assert!(session.fights()[0].closed.is_some());
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.latest().unwrap().sec, 12);
    }

    #[test]
    fn a_new_instance_splits_the_stay_from_the_same_printed_zone() {
        let mut session = Session::new("Rowan");
        session.push_line(&at(0, "You have entered The Plane of Fear 3 (Fused)."));
        session.push_line(&at(100, "You have entered The Plane of Fear."));
        session.push_line(&at(110, "Player Rowan creating instance The Plane of Fear 3876."));
        assert_eq!(session.zone(), Some("The Plane of Fear"));
        assert_eq!(session.zone_label(), Some("The Plane of Fear"));
        session.push_line(&at(111, "Player Rowan creating instance The Plane of Fear 3880."));
        session.push_line(&at(130, "You have entered The Plane of Fear 3 (Fused)."));
        session.push_line(&at(160, "Rowan hits a scareling for 15 points of damage."));
        assert_eq!(session.zone_label(), Some("The Plane of Fear 3 (Fused)"));
        assert_eq!(session.zone(), Some("The Plane of Fear 3 (Fused) #3880"));
        assert_eq!(session.fights().len(), 1);
        assert_eq!(session.fights()[0].zone, "The Plane of Fear 3 (Fused) #3880");
        let stay = |name: &str| {
            session
                .zone_stays()
                .into_iter()
                .find(|(n, _, _)| n == name)
                .map(|(_, secs, _)| secs)
        };
        assert_eq!(stay("The Plane of Fear 3 (Fused) #3880"), Some(30));
        assert_eq!(stay("The Plane of Fear 3 (Fused)"), Some(100));
        assert_eq!(stay("The Plane of Fear"), Some(30));

        let mut other = Session::new("Rowan");
        other.push_line(&at(0, "Player Brakka creating instance The Plane of Fear 9999."));
        other.push_line(&at(1, "You have entered The Plane of Fear 3 (Fused)."));
        assert_eq!(other.zone(), Some("The Plane of Fear 3 (Fused)"));
        assert_eq!(other.zone_label(), Some("The Plane of Fear 3 (Fused)"));
    }

    fn actor_total(session: &Session, index: usize, name: &str) -> u64 {
        session.fights()[index]
            .actors
            .get(&name.to_ascii_lowercase())
            .map(Actor::total)
            .unwrap_or(0)
    }

    fn fight_total(session: &Session, index: usize) -> u64 {
        session.fights()[index].actors.values().map(Actor::total).sum()
    }

    fn heal_of(session: &Session, index: usize, name: &str) -> (u64, u64) {
        let key = name.to_ascii_lowercase();
        session.fights()[index]
            .heals
            .iter()
            .filter(|heal| heal.healer_key == key)
            .fold((0, 0), |acc, heal| (acc.0 + heal.amount, acc.1 + heal.overheal))
    }

    fn taken_sum(session: &Session, index: usize) -> u64 {
        session.fights()[index].taken.iter().map(|row| row.amount).sum()
    }

    fn taken_of(session: &Session, index: usize, name: &str) -> u64 {
        let key = name.to_ascii_lowercase();
        session.fights()[index]
            .taken
            .iter()
            .filter(|row| row.victim_key == key)
            .map(|row| row.amount)
            .sum()
    }
}
