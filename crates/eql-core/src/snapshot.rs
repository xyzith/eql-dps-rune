use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use crate::fight::{Actor, Breakdown, Named, Pet, Session};
use crate::parse::{Category, MOTE_RANKS};
use crate::time::LogStamp;

#[derive(Clone, Debug, Serialize)]
pub struct UiSnap {
    pub character: String,
    pub fights: Vec<FightItem>,
    pub detail: Option<Detail>,
    pub log_path: String,
    pub status: String,
    pub focus_id: Option<u64>,
    pub zone: String,
    /// Printed `You have entered` text for the status button. `zone` may append ` #id`.
    pub zone_label: String,
    pub zone_at: u64,
    pub log_now: u64,
    /// Spell points since the current zone entry. Divide by 16 for Major-equivalents.
    pub mote_points: u64,
    /// Ranks with a non-zero pickup count this visit, in rank order.
    pub mote_ranks: Vec<MoteRank>,
    /// Fragment stacks this visit, same rank order. Not mixed into `mote_ranks`.
    pub fragment_ranks: Vec<MoteRank>,
    /// The current zone first, then the others that have a fight this session.
    pub zones: Vec<ZoneStat>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FightItem {
    pub id: u64,
    pub name: String,
    pub seconds: u64,
    pub your_dps: u64,
    pub open: bool,
    pub damage_taken: u64,
    pub enemy_count: u64,
    /// Log time of the last hit or swing that kept this fight open.
    pub combat_at: u64,
    /// Zone name stamped when the fight opened. Empty when no zone line had been seen.
    pub zone: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ZoneStat {
    pub name: String,
    /// Seconds in this printed zone since the meter opened, including the open visit.
    pub stay: u64,
    /// Spell points looted in this zone this session, every visit. Divide by 16 for the score.
    pub mote_points: u64,
    /// Ranks picked up in this zone. Not cleared when the same zone is entered again.
    pub mote_ranks: Vec<MoteRank>,
    pub fragment_ranks: Vec<MoteRank>,
    /// Characters who entered this zone, sorted. Empty while only one character has been seen.
    pub characters: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MoteRank {
    pub name: String,
    pub count: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Detail {
    pub seconds: u64,
    pub total_damage: u64,
    pub total_dps: u64,
    pub max_hit: Option<MaxHitView>,
    pub taken: u64,
    pub taken_dps: u64,
    pub damage_rows: Vec<DamageRow>,
    pub heal_rows: Vec<HealRow>,
    pub taken_rows: Vec<TakenRow>,
    pub enemies: Vec<EnemyRow>,
    pub person: Option<PersonView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EnemyRow {
    pub name: String,
    pub damage: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DamageRow {
    pub name: String,
    pub damage: u64,
    pub dps: u64,
    pub share: u64,
    pub hits: u64,
    pub is_you: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct HealRow {
    pub name: String,
    pub amount: u64,
    pub overheal: u64,
    pub is_you: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct TakenRow {
    pub name: String,
    pub amount: u64,
    pub is_you: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MaxHitView {
    pub amount: u64,
    pub category: String,
    pub ability: String,
    pub mob: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PersonView {
    pub name: String,
    /// Their own and their pets', as in the damage list.
    pub damage: u64,
    pub categories: Vec<CatView>,
    pub heals: Vec<SpellHeal>,
    /// Each pet that did damage, the biggest total first.
    pub pets: Vec<PetView>,
    pub max_hit: Option<MaxHitView>,
    pub taken_by: Vec<TakenView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PetView {
    /// `warder` for `Mirel`s warder` of Mirel.
    pub name: String,
    pub categories: Vec<CatView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CatView {
    pub name: String,
    pub total: u64,
    pub hits: u64,
    pub dps: u64,
    pub share: u64,
    pub average: u64,
    pub abilities: Vec<Ability>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Ability {
    pub name: String,
    pub amount: u64,
    pub hits: u64,
    pub dps: u64,
    pub share: u64,
    pub average: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SpellHeal {
    pub spell: String,
    pub amount: u64,
    pub overheal: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TakenView {
    pub attacker: String,
    pub category: String,
    pub amount: u64,
}

fn damage_taken(fight: &crate::fight::Fight) -> u64 {
    fight.actors.values().map(Actor::total).sum()
}

pub fn view(session: &Session, ids: &[u64], person: Option<&str>) -> UiSnap {
    let latest = session.latest();
    let mut ordered: Vec<&crate::fight::Fight> = session.fights().iter().collect();
    let open_count = ordered.iter().filter(|fight| fight.closed.is_none()).count();
    if open_count >= 2 {
        ordered.sort_by(|a, b| match (a.closed.is_none(), b.closed.is_none()) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => damage_taken(b).cmp(&damage_taken(a)).then(b.id.cmp(&a.id)),
            (false, false) => b.id.cmp(&a.id),
        });
    } else {
        ordered.reverse();
    }
    let focus_id = ordered
        .iter()
        .filter(|fight| fight.closed.is_none())
        .max_by(|a, b| damage_taken(a).cmp(&damage_taken(b)).then(a.id.cmp(&b.id)))
        .map(|fight| fight.id);
    let fights = ordered
        .into_iter()
        .map(|fight| {
            let seconds = fight.seconds(latest);
            let yours = fight
                .actors
                .get(&fight.character.to_ascii_lowercase())
                .map(Actor::total)
                .unwrap_or(0);
            FightItem {
                id: fight.id,
                name: fight.target.clone(),
                seconds,
                your_dps: yours / seconds,
                open: fight.closed.is_none(),
                damage_taken: damage_taken(fight),
                enemy_count: fight.mob_count(),
                combat_at: fight.last_damage.unix(),
                zone: fight.zone.clone(),
            }
        })
        .collect();
    let detail = if ids.is_empty() {
        None
    } else {
        Some(detail_of(session, ids, person))
    };
    UiSnap {
        character: session.character().to_string(),
        fights,
        detail,
        log_path: String::new(),
        status: String::new(),
        focus_id,
        zone: session.zone().unwrap_or("").to_string(),
        zone_label: session.zone_label().unwrap_or("").to_string(),
        zone_at: session.zone_at().map(LogStamp::unix).unwrap_or(0),
        log_now: session.latest().map(LogStamp::unix).unwrap_or(0),
        mote_points: session.mote_points(),
        mote_ranks: ranks_of(session.mote_counts()),
        fragment_ranks: ranks_of(session.fragment_counts()),
        zones: zones_of(session),
    }
}

fn ranks_of(counts: [u64; 10]) -> Vec<MoteRank> {
    MOTE_RANKS
        .iter()
        .enumerate()
        .filter_map(|(index, name)| {
            let count = counts[index];
            (count > 0).then(|| MoteRank { name: (*name).to_string(), count })
        })
        .collect()
}

fn zones_of(session: &Session) -> Vec<ZoneStat> {
    let fought: BTreeSet<&str> = session.fights().iter().map(|fight| fight.zone.as_str()).collect();
    let current = session.zone().unwrap_or("");
    let several = session.several_characters();
    let mut rows = session.zone_stays();
    rows.retain(|(name, _, _)| name == current || fought.contains(name.as_str()));
    rows.sort_by(|a, b| {
        let a_here = a.0 == current;
        let b_here = b.0 == current;
        b_here
            .cmp(&a_here)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    rows.into_iter()
        .map(|(name, stay, _)| {
            let (mote_points, counts, fragments) = session.zone_motes(&name);
            let characters = if several { session.zone_characters(&name) } else { Vec::new() };
            ZoneStat {
                name,
                stay,
                mote_points,
                mote_ranks: ranks_of(counts),
                fragment_ranks: ranks_of(fragments),
                characters,
            }
        })
        .collect()
}

fn detail_of(session: &Session, ids: &[u64], person: Option<&str>) -> Detail {
    let combined = session.combine(ids);
    let total = combined.actors.values().map(Actor::total).sum::<u64>();
    let seconds = combined.seconds;
    let mut damage_rows: Vec<DamageRow> = combined
        .actors
        .values()
        .map(|actor| DamageRow {
            name: actor.name.clone(),
            damage: actor.total(),
            dps: actor.total() / seconds,
            share: share(actor.total(), total),
            hits: actor.hits(),
            is_you: combined.is_you(&actor.name),
        })
        .collect();
    damage_rows.sort_by(|a, b| b.damage.cmp(&a.damage).then_with(|| a.name.cmp(&b.name)));
    let mut heal_map: BTreeMap<String, HealRow> = BTreeMap::new();
    for heal in &combined.heals {
        let row = heal_map.entry(heal.healer_key.clone()).or_insert_with(|| HealRow {
            name: heal.healer.clone(),
            amount: 0,
            overheal: 0,
            is_you: combined.is_you(&heal.healer),
        });
        row.amount += heal.amount;
        row.overheal += heal.overheal;
    }
    let mut heal_rows: Vec<HealRow> = heal_map.into_values().collect();
    heal_rows.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.name.cmp(&b.name)));
    let mut taken_map: BTreeMap<String, TakenRow> = BTreeMap::new();
    for row in &combined.taken {
        let entry = taken_map.entry(row.victim_key.clone()).or_insert_with(|| TakenRow {
            name: row.victim.clone(),
            amount: 0,
            is_you: combined.is_you(&row.victim),
        });
        entry.amount += row.amount;
    }
    let mut taken_rows: Vec<TakenRow> = taken_map.into_values().collect();
    taken_rows.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.name.cmp(&b.name)));
    let taken = taken_rows.iter().filter(|row| row.is_you).map(|row| row.amount).sum::<u64>();
    let person_view = person.map(|name| person_of(&combined, name));
    Detail {
        seconds,
        total_damage: total,
        total_dps: total / seconds,
        max_hit: combined.max_hit.as_ref().map(|hit| MaxHitView {
            amount: hit.amount,
            category: hit.category.label().to_string(),
            ability: hit.ability.clone().unwrap_or_default(),
            mob: hit.target.clone(),
        }),
        taken,
        taken_dps: taken / seconds,
        damage_rows,
        heal_rows,
        taken_rows,
        enemies: enemies_of(session, ids),
        person: person_view,
    }
}

fn enemies_of(session: &Session, ids: &[u64]) -> Vec<EnemyRow> {
    let mut map: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for fight in session.fights().iter().filter(|fight| ids.contains(&fight.id)) {
        for (key, name, amount) in fight.mobs() {
            let slot = map.entry(key).or_insert((name, 0));
            slot.1 += amount;
        }
    }
    let mut rows: Vec<EnemyRow> = map
        .into_values()
        .map(|(name, damage)| EnemyRow { name, damage })
        .collect();
    rows.sort_by(|a, b| b.damage.cmp(&a.damage).then_with(|| a.name.cmp(&b.name)));
    rows
}

fn person_of(combined: &crate::fight::Combined, name: &str) -> PersonView {
    let actor = combined.actors.values().find(|actor| actor.name.eq_ignore_ascii_case(name));
    let share_of = actor.map(Actor::total).unwrap_or(0);
    let seconds = combined.seconds;
    let categories = match actor {
        Some(actor) => cats(&actor.own, seconds, share_of),
        None => cats(&Breakdown::default(), seconds, share_of),
    };
    let mut heals: BTreeMap<String, SpellHeal> = BTreeMap::new();
    let healer_key = name.to_ascii_lowercase();
    for heal in combined.heals.iter().filter(|heal| heal.healer_key == healer_key) {
        let row = heals.entry(heal.spell.clone()).or_insert_with(|| SpellHeal {
            spell: heal.spell.clone(),
            amount: 0,
            overheal: 0,
        });
        row.amount += heal.amount;
        row.overheal += heal.overheal;
    }
    let mut heal_list: Vec<SpellHeal> = heals.into_values().collect();
    heal_list.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.spell.cmp(&b.spell)));
    let is_you = combined.is_you(name);
    let pets = actor.map(|actor| pets_of(actor, seconds, share_of)).unwrap_or_default();
    let mut taken_map: BTreeMap<(String, String), u64> = BTreeMap::new();
    for row in combined.taken.iter().filter(|row| row.victim_key == healer_key) {
        *taken_map.entry((row.attacker.clone(), row.category.label().to_string())).or_insert(0) += row.amount;
    }
    let mut taken_by: Vec<TakenView> = taken_map
        .into_iter()
        .map(|((attacker, category), amount)| TakenView { attacker, category, amount })
        .collect();
    taken_by.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.attacker.cmp(&b.attacker)));
    PersonView {
        name: name.to_string(),
        damage: share_of,
        categories,
        heals: heal_list,
        pets,
        // Each 你 gets the max hit of their own fights in the selection.
        max_hit: combined.max_hits.get(&healer_key).filter(|_| is_you).map(|hit| MaxHitView {
            amount: hit.amount,
            category: hit.category.label().to_string(),
            ability: hit.ability.clone().unwrap_or_default(),
            mob: hit.target.clone(),
        }),
        taken_by,
    }
}

fn pets_of(actor: &Actor, seconds: u64, share_of: u64) -> Vec<PetView> {
    let mut pets: Vec<&Pet> = actor.pets.values().collect();
    pets.sort_by(|a, b| b.damage.total().cmp(&a.damage.total()).then_with(|| a.name.cmp(&b.name)));
    pets.into_iter()
        .map(|pet| PetView { name: actor.pet_label(pet), categories: cats(&pet.damage, seconds, share_of) })
        .collect()
}

fn cats(part: &Breakdown, seconds: u64, share_of: u64) -> Vec<CatView> {
    let Breakdown { melee, bow, spell, dot, ds, melee_hits, bow_hits, spell_hits, dot_hits, ds_hits, .. } = *part;
    let (melee_names, spells, dots, shields) = (&part.melee_names, &part.spell_names, &part.dot_names, &part.ds_names);
    vec![
        cat(Category::Melee.label(), melee, melee_hits, melee_lines(melee, melee_hits, melee_names, seconds, share_of), seconds, share_of),
        cat(Category::Bow.label(), bow, bow_hits, Vec::new(), seconds, share_of),
        cat(Category::Spell.label(), spell, spell_hits, abilities_of(spells, seconds, share_of), seconds, share_of),
        cat(Category::Dot.label(), dot, dot_hits, abilities_of(dots, seconds, share_of), seconds, share_of),
        cat(Category::Ds.label(), ds, ds_hits, abilities_of(shields, seconds, share_of), seconds, share_of),
    ]
}

fn cat(name: &str, total: u64, hits: u64, abilities: Vec<Ability>, seconds: u64, share_of: u64) -> CatView {
    let (dps, share, average) = rates(total, hits, seconds, share_of);
    CatView { name: name.to_string(), total, hits, dps, share, average, abilities }
}

fn melee_lines(total: u64, total_hits: u64, names: &BTreeMap<String, Named>, seconds: u64, share_of: u64) -> Vec<Ability> {
    let mut rows = abilities_of(names, seconds, share_of);
    let named = rows.iter().map(|row| row.amount).sum::<u64>();
    let named_hits = rows.iter().map(|row| row.hits).sum::<u64>();
    let plain = total.saturating_sub(named);
    let plain_hits = total_hits.saturating_sub(named_hits);
    if plain > 0 {
        rows.push(ability("普攻", plain, plain_hits, seconds, share_of));
    }
    rows.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.name.cmp(&b.name)));
    rows
}

fn abilities_of(map: &BTreeMap<String, Named>, seconds: u64, share_of: u64) -> Vec<Ability> {
    let mut rows: Vec<Ability> = map
        .iter()
        .map(|(name, row)| ability(name, row.amount, row.hits, seconds, share_of))
        .collect();
    rows.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.name.cmp(&b.name)));
    rows
}

fn ability(name: &str, amount: u64, hits: u64, seconds: u64, share_of: u64) -> Ability {
    let (dps, share, average) = rates(amount, hits, seconds, share_of);
    Ability { name: name.to_string(), amount, hits, dps, share, average }
}

fn rates(amount: u64, hits: u64, seconds: u64, share_of: u64) -> (u64, u64, u64) {
    let dps = amount / seconds.max(1);
    let share = share(amount, share_of);
    let average = if hits == 0 { 0 } else { amount / hits };
    (dps, share, average)
}

fn share(damage: u64, total: u64) -> u64 {
    if total == 0 { 0 } else { damage * 100 / total }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fight::Session;

    fn line(sec: u8, msg: &str) -> String {
        format!("[Mon Oct 26 00:00:{sec:02} 2026] {msg}")
    }

    fn rank_count(ranks: &[MoteRank], name: &str) -> u64 {
        ranks.iter().find(|rank| rank.name == name).map(|rank| rank.count).unwrap_or(0)
    }

    #[test]
    fn the_same_printed_zone_adds_stays_and_a_left_zone_with_no_fight_is_left_out() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You have entered The Plane of Hate."));
        session.push_line(&line(1, "Rowan hits a bat for 10 points of damage."));
        session.push_line(&line(10, "You have entered The Plane of Sky."));
        session.push_line(&line(11, "Rowan hits a rat for 40 points of damage."));
        session.push_line(&line(20, "You have entered The Plane of Hate."));
        session.push_line(&line(21, "Rowan hits a wolf for 6 points of damage."));
        session.push_line(&line(30, "You have entered The Arena."));
        session.push_line(&line(35, "You say, 'here'."));
        session.push_line(&line(40, "You have entered East Freeport."));
        let snap = view(&session, &[], None);
        assert_eq!(snap.zones.len(), 3);
        assert_eq!(snap.zones[0].name, "East Freeport", "the current zone, without a fight");
        assert_eq!(snap.zones[1].name, "The Plane of Hate");
        assert_eq!(snap.zones[1].stay, 20);
        assert_eq!(snap.zones[2].name, "The Plane of Sky");
        assert_eq!(snap.zones[2].stay, 10);
        assert_eq!(snap.fights.iter().filter(|fight| fight.zone == "The Plane of Hate").count(), 2);
        assert!(snap.fights.iter().all(|fight| fight.zone != "The Arena"));
    }

    #[test]
    fn each_fought_zone_keeps_its_motes_and_a_left_zone_with_no_fight_is_left_out() {
        let mut session = Session::new("Rowan");
        session.push_line(&line(0, "You have entered East Freeport."));
        session.push_line(&line(1, "Rowan hits a rat for 4 points of damage."));
        session.push_line(&line(10, "You have entered The Plane of Hate."));
        session.push_line(&line(
            11,
            "You looted a Mote of Major Potential from a spite golem's corpse and stored it in your currency",
        ));
        session.push_line(&line(12, "Rowan hits a bat for 10 points of damage."));
        session.push_line(&line(
            13,
            "You looted a Fragment of Major Potential from a bat's corpse and stored it in your currency",
        ));
        session.push_line(&line(20, "You have entered The Plane of Sky."));
        session.push_line(&line(
            21,
            "You looted a Mote of Greater Potential from a rat's corpse and stored it in your currency",
        ));
        session.push_line(&line(22, "You say, 'no fight'."));
        session.push_line(&line(30, "You have entered The Plane of Hate."));
        session.push_line(&line(
            31,
            "You looted a Mote of Major Potential from a wolf's corpse and stored it in your currency",
        ));
        session.push_line(&line(32, "Rowan hits a wolf for 6 points of damage."));
        session.push_line(&line(40, "You have entered The Arena."));
        let snap = view(&session, &[], None);
        assert_eq!(snap.mote_points, 0);
        assert!(snap.mote_ranks.is_empty());
        assert_eq!(snap.zones.len(), 3);
        assert_eq!(snap.zones[0].name, "The Arena", "the current zone, without a fight");
        assert_eq!(snap.zones[1].name, "The Plane of Hate");
        assert_eq!(snap.zones[1].mote_points, 16 + 32 + 16);
        assert_eq!(rank_count(&snap.zones[1].mote_ranks, "Major"), 2);
        assert_eq!(rank_count(&snap.zones[1].fragment_ranks, "Major"), 1);
        assert!(snap.zones[1].mote_ranks.iter().all(|rank| rank.name != "Greater"));
        assert_eq!(snap.zones[2].name, "East Freeport");
        assert_eq!(snap.zones[2].mote_points, 0);
        assert!(snap.zones[2].mote_ranks.is_empty());
        assert!(snap.zones.iter().all(|zone| zone.name != "The Plane of Sky"));
    }

    #[test]
    fn three_layers_mark_you_and_hide_the_folded_pet() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(0, "Brakka shoots a bat for 30 points of damage."));
        session.push_line(&line(0, "a wolf hits a bat for 10 points of damage."));
        session.push_line(&line(0, "Odessa hits a bat for 10 points of damage."));
        session.push_line(&line(0, "You hit a bat for 20 points of fire damage by Burst of Flame."));
        session.push_line(&line(1, "Odessa healed Brakka for 8 (11) hit points by Heal."));
        session.push_line(&line(1, "Brakka healed Odessa for 4 hit points by Heal."));
        session.push_line(&line(1, "A goblin hits YOU for 9 points of damage."));
        session.push_line(&line(2, "You have slain a bat!"));
        let id = session.fights()[0].id;
        let list = view(&session, &[], None);
        assert_eq!(list.fights.len(), 1);
        assert_eq!(list.fights[0].your_dps, 70);
        assert!(list.fights[0].open);
        assert!(list.detail.is_none());

        let layer2 = view(&session, &[id], None);
        let detail = layer2.detail.unwrap();
        assert_eq!(detail.seconds, 1);
        assert_eq!(detail.total_damage, 80);
        assert_eq!(detail.total_dps, 80);
        assert_eq!(detail.taken, 9);
        assert_eq!(detail.taken_dps, 9);
        let max = detail.max_hit.unwrap();
        assert_eq!(max.amount, 30);
        assert_eq!(max.category, "弓");
        assert_eq!(max.mob, "a bat");
        let names: Vec<&str> = detail.damage_rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Brakka", "Odessa"]);
        assert!(detail.damage_rows[0].is_you);
        assert_eq!(detail.damage_rows[0].damage, 70);
        assert_eq!(detail.damage_rows[0].hits, 4);
        assert_eq!(detail.damage_rows[0].share, 87);
        assert_eq!(detail.heal_rows[0].name, "Odessa");
        assert_eq!(detail.heal_rows[0].amount, 8);
        assert_eq!(detail.heal_rows[0].overheal, 3);

        let layer3 = view(&session, &[id], Some("Brakka"));
        let person = layer3.detail.unwrap().person.unwrap();
        assert_eq!(person.categories[0].name, "近戰");
        assert_eq!(person.categories[0].total, 10);
        assert_eq!(person.categories[1].name, "弓");
        assert_eq!(person.categories[1].total, 30);
        assert_eq!(person.categories[2].name, "法術");
        assert_eq!(person.categories[2].abilities[0].name, "Burst of Flame");
        let pet = &person.pets[0].categories;
        assert_eq!(pet[0].total, 10);
        assert_eq!(person.max_hit.unwrap().amount, 30);
        assert_eq!(person.taken_by[0].attacker, "A goblin");
        assert_eq!(person.taken_by[0].amount, 9);
        assert!(person.heals.iter().any(|heal| heal.spell == "Heal" && heal.amount == 4));
    }

    #[test]
    fn melee_lists_plain_swings_and_named_skills() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        session.push_line(&line(0, "Brakka slashes a bat for 10 points of damage."));
        session.push_line(&line(0, "Brakka kicks a bat for 8 points of damage."));
        session.push_line(&line(0, "Brakka bashes a bat for 4 points of damage."));
        session.push_line(&line(0, "Brakka slashes a bat for 12 points of damage. (Rampage)"));
        session.push_line(&line(0, "a wolf kicks a bat for 6 points of damage."));
        session.push_line(&line(0, "a wolf hits a bat for 3 points of damage."));
        session.push_line(&line(1, "You have slain a bat!"));
        let id = session.fights()[0].id;
        let detail = view(&session, &[id], Some("Brakka")).detail.unwrap();
        assert_eq!(detail.damage_rows[0].damage, 43);
        let person = detail.person.unwrap();
        let melee = &person.categories[0];
        assert_eq!(melee.name, "近戰");
        assert_eq!(melee.total, 34);
        let lines: Vec<(&str, u64)> = melee.abilities.iter().map(|row| (row.name.as_str(), row.amount)).collect();
        assert_eq!(lines, [("普攻", 22), ("Kick", 8), ("Bash", 4)]);
        let pet = &person.pets[0].categories;
        assert_eq!(pet[0].total, 9);
        let pet_lines: Vec<(&str, u64)> = pet[0].abilities.iter().map(|row| (row.name.as_str(), row.amount)).collect();
        assert_eq!(pet_lines, [("Kick", 6), ("普攻", 3)]);
    }

    #[test]
    fn a_riposte_is_its_own_line_and_the_rest_stays_plain() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka slashes a bat for 10 points of damage."));
        session.push_line(&line(0, "Brakka slashes a bat for 33 points of damage. (Riposte)"));
        session.push_line(&line(0, "Brakka slashes a bat for 54 points of damage. (Riposte Critical)"));
        session.push_line(&line(0, "Brakka kicks a bat for 8 points of damage."));
        session.push_line(&line(1, "You have slain a bat!"));
        let id = session.fights()[0].id;
        let melee = &view(&session, &[id], Some("Brakka")).detail.unwrap().person.unwrap().categories[0];
        assert_eq!(melee.total, 105);
        let lines: Vec<(&str, u64)> = melee.abilities.iter().map(|row| (row.name.as_str(), row.amount)).collect();
        assert_eq!(lines, [("反擊", 87), ("普攻", 10), ("Kick", 8)]);
    }

    #[test]
    fn skill_rows_carry_dps_share_hits_and_average() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka slashes a bat for 20 points of damage."));
        session.push_line(&line(0, "Brakka slashes a bat for 10 points of damage."));
        session.push_line(&line(0, "Brakka kicks a bat for 10 points of damage."));
        session.push_line(&line(0, "Brakka tries to slash a bat, but misses!"));
        session.push_line(&line(0, "Brakka shoots a bat for 40 points of damage."));
        session.push_line(&line(0, "You hit a bat for 100 points of fire damage by Starfire."));
        session.push_line(&line(0, "You hit a bat for 50 points of fire damage by Starfire."));
        session.push_line(&line(0, "You hit a bat for 30 points of fire damage by Blast."));
        session.push_line(&line(0, "a bat has taken 8 damage from your Snare."));
        session.push_line(&line(0, "a bat has taken 4 damage from your Snare."));
        session.push_line(&line(0, "a bat is burned by YOUR Shield of Spikes for 6 points of non-melee damage."));
        session.push_line(&line(10, "Brakka hits a bat for 10 points of damage."));
        let id = session.fights()[0].id;
        let person = view(&session, &[id], Some("Brakka")).detail.unwrap().person.unwrap();
        let melee = person.categories.iter().find(|cat| cat.name == "近戰").unwrap();
        assert_eq!((melee.total, melee.hits, melee.dps, melee.share, melee.average), (50, 4, 5, 17, 12));
        let lines: Vec<(&str, u64, u64, u64, u64, u64)> = melee
            .abilities
            .iter()
            .map(|row| (row.name.as_str(), row.amount, row.hits, row.dps, row.share, row.average))
            .collect();
        assert_eq!(lines, [("普攻", 40, 3, 4, 13, 13), ("Kick", 10, 1, 1, 3, 10)]);
        let bow = person.categories.iter().find(|cat| cat.name == "弓").unwrap();
        assert!(bow.abilities.is_empty());
        assert_eq!((bow.total, bow.hits, bow.dps, bow.share, bow.average), (40, 1, 4, 13, 40));
        let spell = person.categories.iter().find(|cat| cat.name == "法術").unwrap();
        assert_eq!((spell.total, spell.hits, spell.dps, spell.share, spell.average), (180, 3, 18, 62, 60));
        let spells: Vec<(&str, u64, u64, u64, u64, u64)> = spell
            .abilities
            .iter()
            .map(|row| (row.name.as_str(), row.amount, row.hits, row.dps, row.share, row.average))
            .collect();
        assert_eq!(spells, [("Starfire", 150, 2, 15, 52, 75), ("Blast", 30, 1, 3, 10, 30)]);
        let dot = person.categories.iter().find(|cat| cat.name == "DoT").unwrap();
        assert_eq!((dot.total, dot.hits, dot.dps, dot.share, dot.average), (12, 2, 1, 4, 6));
        assert_eq!(dot.abilities[0].name, "Snare");
        assert_eq!(dot.abilities[0].hits, 2);
        let ds = person.categories.iter().find(|cat| cat.name == "傷害盾").unwrap();
        assert_eq!((ds.total, ds.hits, ds.dps, ds.share, ds.average), (6, 1, 0, 2, 6));
        assert_eq!(ds.abilities[0].name, "Shield of Spikes");
        assert_eq!(ds.abilities[0].hits, 1);
    }

    #[test]
    fn pet_hits_stay_on_the_pet_and_share_uses_both() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "a wolf told you, 'Attacking a bat Master.'"));
        session.push_line(&line(0, "Brakka hits a bat for 80 points of damage."));
        session.push_line(&line(0, "a wolf kicks a bat for 20 points of damage."));
        let id = session.fights()[0].id;
        let person = view(&session, &[id], Some("Brakka")).detail.unwrap().person.unwrap();
        let melee = &person.categories[0];
        assert_eq!((melee.total, melee.hits, melee.share, melee.dps, melee.average), (80, 1, 80, 80, 80));
        let pet = &person.pets[0].categories[0];
        assert_eq!((pet.total, pet.hits, pet.share, pet.average), (20, 1, 20, 20));
        assert_eq!(pet.abilities[0].name, "Kick");
        assert_eq!((pet.abilities[0].amount, pet.abilities[0].hits, pet.abilities[0].share, pet.abilities[0].average), (20, 1, 20, 20));
    }

    #[test]
    fn pets_are_apart_named_without_their_owner_and_biggest_first() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Jonn told you, 'Attacking a bat Master.'"));
        session.push_line(&line(0, "Mirel`s warder told you, 'Attacking a bat Master.'"));
        session.push_line(&line(0, "Jonn hits a bat for 20 points of damage."));
        session.push_line(&line(0, "Brakka`s warder bites a bat for 50 points of damage."));
        session.push_line(&line(0, "Mirel`s warder bites a bat for 30 points of damage."));
        let id = session.fights()[0].id;
        let detail = view(&session, &[id], Some("Brakka")).detail.unwrap();
        assert_eq!((detail.damage_rows[0].damage, detail.damage_rows[0].hits), (100, 3));
        let person = detail.person.unwrap();
        let pets: Vec<(&str, u64)> = person.pets.iter().map(|pet| (pet.name.as_str(), pet.categories[0].total)).collect();
        // A pet named after someone else keeps its whole name.
        assert_eq!(pets, [("warder", 50), ("Mirel`s warder", 30), ("Jonn", 20)]);
    }

    #[test]
    fn combined_fights_add_skill_hits() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "You hit a bat for 10 points of fire damage by Starfire."));
        session.push_line(&line(8, "You say, 'next'"));
        session.push_line(&line(9, "You hit a rat for 30 points of fire damage by Starfire."));
        let ids: Vec<u64> = session.fights().iter().map(|fight| fight.id).collect();
        assert_eq!(ids.len(), 2);
        let person = view(&session, &ids, Some("Brakka")).detail.unwrap().person.unwrap();
        let spell = person.categories.iter().find(|cat| cat.name == "法術").unwrap();
        // Two one-second fights. The quiet gap between them is not counted.
        assert_eq!((spell.total, spell.hits, spell.dps, spell.average), (40, 2, 20, 20));
        assert_eq!(spell.abilities[0].name, "Starfire");
        assert_eq!((spell.abilities[0].amount, spell.abilities[0].hits, spell.abilities[0].dps, spell.abilities[0].average), (40, 2, 20, 20));
    }

    #[test]
    fn a_healer_who_never_hit_still_lists_the_spell() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "Senna healed Brakka for 8 (11) hit points by Complete Heal."));
        session.push_line(&line(2, "You have slain a bat!"));
        let id = session.fights()[0].id;
        let detail = view(&session, &[id], Some("Senna")).detail.unwrap();
        let names: Vec<&str> = detail.damage_rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Brakka"]);
        let person = detail.person.unwrap();
        assert_eq!(person.categories.len(), 5);
        assert!(person.categories.iter().all(|cat| cat.total == 0));
        assert_eq!(person.heals.len(), 1);
        assert_eq!(person.heals[0].spell, "Complete Heal");
        assert_eq!(person.heals[0].amount, 8);
        assert_eq!(person.heals[0].overheal, 3);
    }

    #[test]
    fn ally_taken_is_its_own_row() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(1, "A goblin hits Odessa for 40 points of damage."));
        session.push_line(&line(1, "A goblin hits YOU for 8 points of damage."));
        let id = session.fights()[0].id;
        let detail = view(&session, &[id], Some("Odessa")).detail.unwrap();
        assert_eq!(detail.taken, 8);
        assert_eq!(detail.taken_rows[0].name, "Odessa");
        assert_eq!(detail.taken_rows[0].amount, 40);
        assert!(!detail.taken_rows[0].is_you);
        assert_eq!(detail.taken_rows[1].name, "Brakka");
        assert!(detail.taken_rows[1].is_you);
        let person = detail.person.unwrap();
        assert_eq!(person.taken_by[0].attacker, "A goblin");
        assert_eq!(person.taken_by[0].category, "近戰");
        assert_eq!(person.taken_by[0].amount, 40);
        assert!(person.max_hit.is_none());
    }

    #[test]
    fn one_open_fight_is_named_for_the_target_that_took_more() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 50 points of damage."));
        session.push_line(&line(1, "Brakka hits a rat for 10 points of damage."));
        let list = view(&session, &[], None);
        assert_eq!(list.fights.len(), 1);
        assert_eq!(list.fights[0].name, "a bat");
        assert_eq!(list.fights[0].enemy_count, 2);
        assert_eq!(list.fights[0].damage_taken, 60);
        let detail = view(&session, &[list.fights[0].id], None).detail.unwrap();
        let enemies: Vec<(&str, u64)> = detail.enemies.iter().map(|row| (row.name.as_str(), row.damage)).collect();
        assert_eq!(enemies, [("a bat", 50), ("a rat", 10)]);
        assert!(list.fights[0].open);
        assert_eq!(list.focus_id, Some(list.fights[0].id));
    }

    #[test]
    fn newest_fight_is_listed_first() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 10 points of damage."));
        session.push_line(&line(8, "You say, 'next'"));
        session.push_line(&line(9, "Brakka hits a rat for 10 points of damage."));
        let list = view(&session, &[], None);
        assert_eq!(list.fights[0].name, "a rat");
        assert_eq!(list.fights[1].name, "a bat");
        assert!(list.fights[0].open);
        assert!(!list.fights[1].open);
        assert_eq!(list.focus_id, Some(list.fights[0].id));
    }

    #[test]
    fn focus_is_absent_when_every_fight_is_closed() {
        let mut session = Session::new("Brakka");
        session.push_line(&line(0, "Brakka hits a bat for 50 points of damage."));
        session.push_line(&line(8, "You say, 'done'"));
        let list = view(&session, &[], None);
        assert_eq!(list.focus_id, None);
        assert!(!list.fights[0].open);
    }
}
