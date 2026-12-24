//! NH-213: the categories of the damage table open and close one by one, and start closed.
//! eql-core says what the numbers should be.

mod common;

use common::*;
use eql_core::snapshot::PersonView;

const MELEE: &str = "近戰";
const BOW: &str = "弓";
const SPELL: &str = "法術";
const PET_MELEE: &str = "寵物 近戰";
const PET_SPELL: &str = "寵物 法術";

/// A name, then DPS, share, hits, average and total.
type Line = (String, [u64; 5]);

struct Drawn {
    line: Line,
    /// Where the name is.
    name_at: [f32; 4],
}

/// An open fight: melee, bow and two spells from Rowan, melee and a spell from Mirel.
fn brawl(sec: u32, mob: &str) -> Vec<String> {
    let line = |plus: u32, text: &str| at(sec + plus, &text.replace("MOB", mob));
    vec![
        line(0, "You slash MOB for 110 points of damage."),
        line(1, "You slash MOB for 95 points of damage."),
        line(1, "You kick MOB for 37 points of damage."),
        line(2, "You shoot MOB for 64 points of damage."),
        line(2, "You hit MOB for 310 points of cold damage by Ice Comet."),
        line(3, "You hit MOB for 53 points of fire damage by Starfire."),
        line(3, "Mirel slashes MOB for 71 points of damage."),
        line(3, "Mirel kicks MOB for 29 points of damage."),
        line(4, "Mirel hit MOB for 147 points of fire damage by Burst of Flame."),
    ]
}

fn row(id: u64) -> String {
    format!("fight-{id}")
}

/// Follows the log with one open brawl in it, and shows Rowan.
fn brawling(bench: &Bench) -> (Rt, Mirror, u64) {
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &brawl(10, "a bat"));
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);
    click(&mut rt, &row(id));
    assert_text(&rt, "person-name", "Rowan");
    (rt, mirror, id)
}

fn person(mirror: &Mirror, id: u64, name: &str) -> PersonView {
    mirror.ui(&[id], Some(name)).detail.unwrap().person.unwrap()
}

/// The lines of the damage table as drawn, top to bottom. A line ends in five numbers; an arrow
/// next to the name is left out of it.
fn table(rt: &Rt) -> Vec<Drawn> {
    let mut cells: Vec<([f32; 4], String)> = inside(rt, "person-skills")
        .into_iter()
        .filter(|e| e.visible[2] > 0.0 && e.visible[3] > 0.0)
        .filter_map(|e| Some((e.rect, e.text?.trim().to_string())))
        .collect();
    let middle = |rect: [f32; 4]| rect[1] + rect[3] / 2.0;
    cells.sort_by(|a, b| middle(a.0).total_cmp(&middle(b.0)));
    let mut lines: Vec<Vec<([f32; 4], String)>> = Vec::new();
    for cell in cells {
        match lines.last_mut() {
            Some(line) if middle(cell.0) - middle(line[0].0) < 5.0 => line.push(cell),
            _ => lines.push(vec![cell]),
        }
    }
    lines
        .into_iter()
        .filter_map(|mut line| {
            line.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
            let numbers = line.split_off(line.len().checked_sub(5)?);
            let numbers: Vec<u64> =
                numbers.iter().filter_map(|(_, text)| text.trim_end_matches('%').parse().ok()).collect();
            line.retain(|(_, text)| text.contains(char::is_alphanumeric));
            let name_at = line.first()?.0;
            let words: Vec<&str> =
                line.iter().map(|(_, text)| text.trim_matches(|c: char| !c.is_alphanumeric())).collect();
            Some(Drawn { line: (words.join(" "), numbers.try_into().ok()?), name_at })
        })
        .collect()
}

/// What the table should have with only the `open` categories showing their details.
fn expected(person: &PersonView, open: &[&str]) -> Vec<Line> {
    let own = person.categories.iter().map(|cat| (cat.name.clone(), cat));
    let pet = person.pet.iter().flatten().map(|cat| (format!("寵物 {}", cat.name), cat));
    let mut lines = Vec::new();
    for (name, cat) in own.chain(pet).filter(|(_, cat)| cat.total > 0) {
        let details = open.contains(&name.as_str());
        lines.push((name, [cat.dps, cat.share, cat.hits, cat.average, cat.total]));
        if details {
            assert!(!cat.abilities.is_empty(), "fixture: details to show");
            lines.extend(cat.abilities.iter().map(|a| (a.name.clone(), [a.dps, a.share, a.hits, a.average, a.amount])));
        }
    }
    lines
}

fn drawn(rt: &Rt) -> Vec<Line> {
    table(rt).into_iter().map(|drawn| drawn.line).collect()
}

#[track_caller]
fn assert_open(rt: &Rt, person: &PersonView, open: &[&str], when: &str) {
    assert_eq!(drawn(rt), expected(person, open), "{when}: {} with only {open:?} open", person.name);
}

/// Clicks the category where its name is.
#[track_caller]
fn click_category(rt: &mut Rt, name: &str) {
    let found = table(rt).into_iter().find(|drawn| drawn.line.0 == name);
    let [x, y, w, h] = found.unwrap_or_else(|| panic!("no {name} line in {:?}", drawn(rt))).name_at;
    let (x, y) = (x + (w / 2.0).min(8.0), y + h / 2.0);
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    apart(rt);
}

#[test]
fn only_the_categories_show_at_first_nh213_ac1() {
    let bench = Bench::new();
    let (rt, mirror, id) = brawling(&bench);
    let rowan = person(&mirror, id, "Rowan");
    let names: Vec<String> = expected(&rowan, &[]).into_iter().map(|line| line.0).collect();
    assert_eq!(names, [MELEE, BOW, SPELL], "fixture");

    assert_open(&rt, &rowan, &[], "nothing was ever opened");
    let shown = text(&rt, "person-skills");
    for detail in ["普攻", "Kick", "Ice Comet", "Starfire"] {
        assert!(!shown.contains(detail), "{detail} should be hidden, the table shows {shown:?}");
    }
}

#[test]
fn a_click_shows_the_details_and_another_hides_them_nh213_ac2() {
    let bench = Bench::new();
    let (mut rt, mirror, id) = brawling(&bench);
    let rowan = person(&mirror, id, "Rowan");
    let melee: Vec<Line> = expected(&rowan, &[MELEE]).into_iter().take(3).collect();
    let totals: Vec<(&str, u64)> = melee.iter().map(|(name, numbers)| (name.as_str(), numbers[4])).collect();
    assert_eq!(totals, [(MELEE, 242), ("普攻", 205), ("Kick", 37)], "fixture");
    assert_open(&rt, &rowan, &[], "before the click");

    click_category(&mut rt, MELEE);
    assert_open(&rt, &rowan, &[MELEE], "after a click");
    click_category(&mut rt, MELEE);
    assert_open(&rt, &rowan, &[], "after a second click");
}

#[test]
fn a_category_without_details_does_nothing_nh213_ac2() {
    let bench = Bench::new();
    let (mut rt, mirror, id) = brawling(&bench);
    let rowan = person(&mirror, id, "Rowan");
    let bow = rowan.categories.iter().find(|cat| cat.name == BOW).unwrap();
    assert!(bow.total == 64 && bow.abilities.is_empty(), "fixture");

    click_category(&mut rt, BOW);
    assert_open(&rt, &rowan, &[], "after a click on the bow");
    click_category(&mut rt, SPELL);
    click_category(&mut rt, BOW);
    assert_open(&rt, &rowan, &[SPELL], "after a click on the bow with the spells open");
}

#[test]
fn the_pet_opens_apart_from_you_nh213_ac3() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &[at(9, "a wolf told you, 'Attacking a bat Master.'")]);
    bench.append("Rowan", &brawl(10, "a bat"));
    bench.append(
        "Rowan",
        &[
            at(14, "a wolf bites a bat for 83 points of damage."),
            at(14, "a wolf kicks a bat for 19 points of damage."),
            at(14, "a wolf hit a bat for 41 points of cold damage by Frost Bite."),
        ],
    );
    let id = mirror.read(1)[0];
    let rowan = person(&mirror, id, "Rowan");
    let names: Vec<String> = expected(&rowan, &[]).into_iter().map(|line| line.0).collect();
    assert_eq!(names, [MELEE, BOW, SPELL, PET_MELEE, PET_SPELL], "fixture");
    wait_fight(&mut rt, id);
    click(&mut rt, &row(id));
    assert_open(&rt, &rowan, &[], "before the click");

    click_category(&mut rt, PET_MELEE);
    assert_open(&rt, &rowan, &[PET_MELEE], "after a click on the pet's melee");
    click_category(&mut rt, MELEE);
    assert_open(&rt, &rowan, &[MELEE, PET_MELEE], "after a click on your melee too");
    click_category(&mut rt, PET_MELEE);
    assert_open(&rt, &rowan, &[MELEE], "after a second click on the pet's melee");
}

#[test]
fn another_person_keeps_it_open_nh213_ac4() {
    let bench = Bench::new();
    let (mut rt, mirror, id) = brawling(&bench);
    click_category(&mut rt, MELEE);
    assert_open(&rt, &person(&mirror, id, "Rowan"), &[MELEE], "after a click");

    for name in ["Mirel", "Rowan"] {
        click(&mut rt, &format!("damage-{name}"));
        assert_text(&rt, "person-name", name);
        assert_open(&rt, &person(&mirror, id, name), &[MELEE], "after picking a person");
    }
}

#[test]
fn another_fight_keeps_it_open_nh213_ac4() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", &brawl(10, "a bat"));
    // The last line ends the fight.
    bench.append("Rowan", &[at(14, "You have slain a bat!"), at(20, "You say, 'next'.")]);
    bench.append("Rowan", &[at(30, "You bash a wolf for 23 points of damage.")]);
    bench.append("Rowan", &brawl(31, "a wolf"));
    let ids = mirror.read(2);
    wait_fight(&mut rt, ids[1]);
    click(&mut rt, &row(ids[1]));
    click_category(&mut rt, MELEE);
    assert_open(&rt, &person(&mirror, ids[1], "Rowan"), &[MELEE], "after a click");

    click(&mut rt, &row(ids[0]));
    assert_text(&rt, "lists-title", "a bat");
    assert_open(&rt, &person(&mirror, ids[0], "Rowan"), &[MELEE], "in another fight");
}

#[test]
fn new_damage_keeps_it_open_nh213_ac4() {
    let bench = Bench::new();
    let (mut rt, mut mirror, id) = brawling(&bench);
    click_category(&mut rt, MELEE);
    let before = person(&mirror, id, "Rowan");
    assert_open(&rt, &before, &[MELEE], "after a click");
    pass(&mut rt, 3);
    assert_open(&rt, &before, &[MELEE], "after updates with nothing new");

    // The DoT is a category that was not there before.
    bench.append(
        "Rowan",
        &[
            at(15, "You kick a bat for 58 points of damage."),
            at(15, "You hit a bat for 76 points of fire damage by Starfire."),
            at(16, "a bat has taken 13 damage from your Snare."),
        ],
    );
    assert_eq!(mirror.read(1), [id]);
    let after = expected(&person(&mirror, id, "Rowan"), &[MELEE]);
    assert_eq!(after.len(), expected(&before, &[MELEE]).len() + 1, "fixture: one more category");
    wait_until(&mut rt, "the new damage", |rt| text(rt, "person-skills").contains("DoT"));
    apart(&mut rt);
    assert_open(&rt, &person(&mirror, id, "Rowan"), &[MELEE], "after new damage");
}

#[test]
fn a_restart_keeps_it_open_nh213_ac5() {
    let bench = Bench::new();
    let (mut rt, mirror, id) = brawling(&bench);
    click_category(&mut rt, MELEE);
    assert_open(&rt, &person(&mirror, id, "Rowan"), &[MELEE], "after a click");

    pass(&mut rt, 3);
    drop(rt);
    let mut mirror = Mirror::new(&bench.log("Rowan"));
    let mut rt = bench.open();
    wait_text(&mut rt, "status-path", "eqlog_Rowan_freeport.txt");
    // The new app starts at the end of the log, so it needs a fight of its own.
    bench.append("Rowan", &brawl(60, "a wolf"));
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);
    click(&mut rt, &row(id));
    assert_open(&rt, &person(&mirror, id, "Rowan"), &[MELEE], "after a restart");
}
