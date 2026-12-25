//! FOX-188: picking fights, people and zones. eql-core says what the numbers should be.

mod common;

use common::*;
use eql_core::snapshot::Detail;

fn row(id: u64) -> String {
    format!("fight-{id}")
}

/// A fight with everything in it: skills, spells, heals and damage taken, for Rowan and Mirel.
fn busy_fight(sec: u32, mob: &str) -> Vec<String> {
    let line = |plus: u32, text: &str| at(sec + plus, &text.replace("MOB", mob));
    vec![
        line(0, "You slash MOB for 110 points of damage."),
        line(1, "You kick MOB for 37 points of damage."),
        line(1, "Mirel hits MOB for 63 points of damage."),
        line(2, "You hit MOB for 310 points of cold damage by Ice Comet."),
        line(2, "MOB hits YOU for 71 points of damage."),
        line(2, "MOB hits Mirel for 29 points of damage."),
        line(3, "You healed Mirel for 25 (40) hit points by Salve."),
        line(3, "Mirel healed Rowan for 44 (100) hit points by Light Healing."),
        line(4, "You slash MOB for 90 points of damage."),
        line(4, "You have slain MOB!"),
        line(10, "You say, 'next'."),
    ]
}

/// The lists column shows exactly this.
fn assert_lists(rt: &Rt, detail: &Detail) {
    assert_text(rt, "lists-time", &clock(detail.seconds));
    assert_number(rt, "lists-total", detail.total_damage);
    let damage = detail.damage_rows.iter().map(|row| (row.name.clone(), row.dps)).collect();
    let heals = detail.heal_rows.iter().map(|row| (row.name.clone(), row.amount)).collect();
    let taken = detail.taken_rows.iter().map(|row| (row.name.clone(), row.amount)).collect();
    let enemies = detail.enemies.iter().map(|row| (row.name.clone(), row.damage)).collect();
    let lists: [(&str, Vec<(String, u64)>); 4] =
        [("damage-", damage), ("heal-", heals), ("taken-", taken), ("enemy-", enemies)];
    for (prefix, rows) in lists {
        let mut names: Vec<String> = rows.iter().map(|(name, _)| name.clone()).collect();
        names.sort();
        assert_eq!(keys(rt, prefix), names, "rows {prefix}*");
        for (name, number) in rows {
            assert_text(rt, &format!("{prefix}{name}"), &name);
            assert_number(rt, &format!("{prefix}{name}"), number);
        }
    }
}

#[test]
fn ctrl_click_merges_two_fights_fox188_ac3() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &busy_fight(10, "a bat"));
    bench.append("Rowan", &fight(30, "a wolf", 1000));
    bench.append("Rowan", &fight(50, "a rat", 200));
    let ids = mirror.read(3);
    wait_fight(&mut rt, ids[2]);

    click(&mut rt, &row(ids[0]));
    assert_text(&rt, "lists-title", "a bat");
    assert_eq!(selected_fights(&rt), [ids[0]]);
    assert_lists(&rt, &mirror.ui(&[ids[0]], Some("Rowan")).detail.unwrap());

    click_with(&mut rt, &row(ids[2]), ctrl());
    assert_text(&rt, "lists-title", "合併 2 場");
    assert_eq!(selected_fights(&rt), [ids[0], ids[2]]);
    assert_lists(&rt, &mirror.ui(&[ids[0], ids[2]], Some("Rowan")).detail.unwrap());
}

#[test]
fn shift_click_takes_the_listed_fights_between_fox188_ac4() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &fight(10, "a bat", 100));
    bench.append("Rowan", &fight(30, "a rat", 200));
    // Happens in between, but is not listed: it is in another zone.
    bench.append("Rowan", &[enter(50, FEAR)]);
    bench.append("Rowan", &fight(60, "a ghoul", 5000));
    bench.append("Rowan", &[enter(80, HATE)]);
    bench.append("Rowan", &fight(90, "a wolf", 400));
    bench.append("Rowan", &fight(110, "a snake", 800));
    bench.append("Rowan", &fight(130, "a spider", 1600));
    let ids = mirror.read(6);
    wait_fight(&mut rt, ids[5]);
    assert_eq!(listed_fights(&rt), [ids[0], ids[1], ids[3], ids[4], ids[5]]);

    click(&mut rt, &row(ids[1]));
    click_with(&mut rt, &row(ids[4]), shift());
    let between = [ids[1], ids[3], ids[4]];
    assert_eq!(selected_fights(&rt), between);
    assert_text(&rt, "lists-title", "合併 3 場");
    assert_lists(&rt, &mirror.ui(&between, Some("Rowan")).detail.unwrap());
}

#[test]
fn clicking_a_person_fills_the_person_column_fox188_ac5() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &busy_fight(10, "a bat"));
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);
    click(&mut rt, &row(id));

    for name in ["Mirel", "Rowan"] {
        let person = mirror.ui(&[id], Some(name)).detail.unwrap().person.unwrap();
        assert!(!person.categories.is_empty() && !person.heals.is_empty() && !person.taken_by.is_empty(), "fixture");
        click(&mut rt, &format!("damage-{name}"));
        assert_text(&rt, "person-name", name);
        for category in person.categories.iter().filter(|category| category.total > 0) {
            // Its details start hidden, and once opened stay so for the next person.
            let key = format!("category-{}", category.name);
            if a11y(&rt, &key).is_some_and(|node| has_state(&node, "collapsed")) {
                click(&mut rt, &key);
            }
            assert_text(&rt, "person-skills", &category.name);
            assert_number(&rt, "person-skills", category.total);
            for ability in &category.abilities {
                assert_text(&rt, "person-skills", &ability.name);
                for number in [ability.dps, ability.share, ability.hits, ability.average, ability.amount] {
                    assert_number(&rt, "person-skills", number);
                }
            }
        }
        for heal in &person.heals {
            assert_text(&rt, "person-heals", &heal.spell);
            assert_number(&rt, "person-heals", heal.amount);
            assert_number(&rt, "person-heals", heal.overheal);
        }
        for taken in &person.taken_by {
            assert_text(&rt, "person-taken", &taken.attacker);
            assert_number(&rt, "person-taken", taken.amount);
        }
    }

    // Only you have a biggest hit: the log does not give everyone's.
    assert_number(&rt, "person-max", 310);
    assert_text(&rt, "person-max", "Ice Comet");
    assert_text(&rt, "person-max", "a bat");
}

#[test]
fn a_new_fight_takes_over_the_view_fox188_ac6() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &busy_fight(10, "a bat"));
    bench.append("Rowan", &fight(30, "a wolf", 1000));
    let ids = mirror.read(2);
    wait_fight(&mut rt, ids[1]);
    click(&mut rt, &row(ids[0]));
    click(&mut rt, "damage-Mirel");
    assert_text(&rt, "lists-title", "a bat");
    assert_text(&rt, "person-name", "Mirel");
    // Updates without a new fight leave the view alone.
    pass(&mut rt, 3);
    assert_eq!(selected_fights(&rt), [ids[0]]);
    assert_text(&rt, "person-name", "Mirel");

    bench.append("Rowan", &fight(50, "a rat", 200));
    let newest = mirror.read(3)[2];
    wait_fight(&mut rt, newest);
    assert_eq!(selected_fights(&rt), [newest]);
    assert_text(&rt, "lists-title", "a rat");
    assert_text(&rt, "person-name", "Rowan");
    assert_lists(&rt, &mirror.ui(&[newest], Some("Rowan")).detail.unwrap());
}

#[test]
fn map_drawer_filters_by_zone_fox188_ac9() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(FEAR);
    let greater = "You looted a Mote of Greater Potential from a ghoul's corpse and stored it in your currency";
    bench.append("Rowan", &fight(10, "a ghoul", 100));
    bench.append("Rowan", &[at(21, greater), at(22, greater), at(23, greater), enter(83, HATE)]);
    bench.append("Rowan", &fight(90, "a bat", 200));
    bench.append("Rowan", &fight(110, "a rat", 400));
    let major = "You looted a Mote of Major Potential from a rat's corpse and stored it in your currency";
    bench.append("Rowan", &[at(121, major)]);
    let ids = mirror.read(3);
    wait_fight(&mut rt, ids[2]);

    let zones = mirror.ui(&[], None).zones;
    let zone = |name: &str| zones.iter().position(|zone| zone.name == name).expect("fixture: zone");
    let (fear, hate) = (zone(FEAR), zone(HATE));
    assert_eq!((zones[fear].mote_points / 16, zones[hate].mote_points / 16), (6, 1), "fixture");
    assert_eq!(zones[fear].stay, 83, "fixture");
    assert_eq!(listed_fights(&rt), ids[1..]);
    wait_until(&mut rt, "the Mote of the current zone", |rt| has_number(&text(rt, "mote-total"), 1));
    assert!(!has_number(&text(&rt, "mote-total"), 6));

    assert!(!shown(&rt, "map-drawer"));
    click(&mut rt, "map-button");
    wait_until(&mut rt, "the map drawer", |rt| shown(rt, "map-drawer"));
    let (fear, hate) = (format!("zone-{fear}"), format!("zone-{hate}"));
    assert_text(&rt, &fear, FEAR);
    assert_text(&rt, &fear, &clock(83));
    assert_number(&rt, &fear, 6);
    assert_text(&rt, &hate, HATE);
    // You are still there, so its time may have moved on.
    let stay = text(&rt, &hate);
    assert!(stay.contains("0:0"), "{hate} should show how long you stayed, it shows {stay:?}");

    click(&mut rt, &fear);
    assert_eq!(listed_fights(&rt), ids[..1]);
    assert_number(&rt, "mote-total", 6);
}
