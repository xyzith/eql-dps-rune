//! FOX-221: each pet has its own lines in the damage table, named after the pet.
//! The numbers are worked out by hand from the log lines, rounded down.

mod common;

use common::*;

const MELEE: &str = "近戰";
const WARDER: &str = "warder 近戰";
const JONN: &str = "Jonn 近戰";

fn line(name: &str, numbers: [u64; 5]) -> DamageLine {
    (name.to_string(), numbers)
}

fn hit(sec: u32, who: &str, verb: &str, mob: &str, amount: u32) -> String {
    at(sec, &format!("{who} {verb} {mob} for {amount} points of damage."))
}

/// Writes the log of one fight and shows Rowan in it.
fn fighting(bench: &Bench, log: &[String]) -> Rt {
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    bench.append("Rowan", log);
    let id = mirror.read(1)[0];
    wait_fight(&mut rt, id);
    click(&mut rt, &format!("fight-{id}"));
    assert_text(&rt, "person-name", "Rowan");
    rt
}

/// The table has these groups of lines and nothing else. The lines of a group are drawn one right
/// below the other; the groups can come in any order.
#[track_caller]
fn assert_groups(rt: &Rt, groups: &[&[DamageLine]], when: &str) {
    let drawn = damage_lines(rt);
    for group in groups {
        let found = drawn.windows(group.len()).any(|lines| lines == *group);
        assert!(found, "{when}: the table should have {group:?} together, it shows {drawn:?}");
    }
    let count: usize = groups.iter().map(|group| group.len()).sum();
    assert_eq!(drawn.len(), count, "{when}: lines besides {groups:?} in {drawn:?}");
}

#[test]
fn two_pets_have_their_own_rows_fox221_ac1() {
    let bench = Bench::new();
    // 10 seconds. You 770, the warder 397, Jonn 333: 1500 together.
    let rt = fighting(
        &bench,
        &[
            at(9, "Jonn told you, 'Attacking a bat Master.'"),
            hit(10, "You", "slash", "a bat", 400),
            hit(10, "Rowan`s warder", "bites", "a bat", 130),
            hit(11, "Jonn", "slashes", "a bat", 90),
            hit(13, "Rowan`s warder", "bites", "a bat", 171),
            hit(15, "Jonn", "slashes", "a bat", 75),
            hit(16, "Rowan`s warder", "bites", "a bat", 96),
            hit(17, "Jonn", "slashes", "a bat", 60),
            hit(18, "Jonn", "slashes", "a bat", 108),
            hit(20, "You", "slash", "a bat", 370),
        ],
    );
    assert_eq!(keys(&rt, "damage-"), ["Rowan"], "the pets are not people");
    assert_number(&rt, "lists-total", 1500);
    assert_number(&rt, "damage-Rowan", 150);

    assert_groups(
        &rt,
        &[
            &[line(MELEE, [77, 51, 2, 385, 770])],
            &[line(WARDER, [39, 26, 3, 132, 397])],
            &[line(JONN, [33, 22, 4, 83, 333])],
        ],
        "with two pets",
    );
}

#[test]
fn a_click_opens_both_pets_but_not_you_fox221_ac2() {
    let bench = Bench::new();
    // 8 seconds. You 400, the warder 355, Jonn 333: 1088 together.
    let mut rt = fighting(
        &bench,
        &[
            at(9, "Jonn told you, 'Attacking a bat Master.'"),
            hit(10, "You", "slash", "a bat", 300),
            hit(11, "Rowan`s warder", "bites", "a bat", 90),
            hit(12, "Jonn", "slashes", "a bat", 120),
            hit(13, "Rowan`s warder", "bites", "a bat", 75),
            hit(14, "Rowan`s warder", "kicks", "a bat", 190),
            hit(15, "Jonn", "slashes", "a bat", 88),
            hit(16, "Jonn", "slashes", "a bat", 64),
            hit(16, "Jonn", "kicks", "a bat", 37),
            hit(17, "Jonn", "kicks", "a bat", 24),
            hit(18, "You", "kick", "a bat", 100),
        ],
    );
    assert_number(&rt, "lists-total", 1088);
    let you = [line(MELEE, [50, 36, 2, 200, 400])];
    let warder = [
        line(WARDER, [44, 32, 3, 118, 355]),
        line("Kick", [23, 17, 1, 190, 190]),
        line("普攻", [20, 15, 2, 82, 165]),
    ];
    let jonn = [
        line(JONN, [41, 30, 5, 66, 333]),
        line("普攻", [34, 25, 3, 90, 272]),
        line("Kick", [7, 5, 2, 30, 61]),
    ];
    assert_groups(&rt, &[&you, &warder[..1], &jonn[..1]], "before the click");

    click_category(&mut rt, JONN);
    assert_groups(&rt, &[&you, &warder, &jonn], "after a click on Jonn");
    click_category(&mut rt, WARDER);
    assert_groups(&rt, &[&you, &warder[..1], &jonn[..1]], "after a click on the warder");

    // Saved without a pet's name: a summoned pet has a new one every time.
    click_category(&mut rt, WARDER);
    pass(&mut rt, 3);
    let look = bench.setting("look.json");
    assert!(look.contains("寵物 近戰") && !look.contains("warder") && !look.contains("Jonn"), "look.json: {look}");
}

#[test]
fn damage_from_before_the_master_is_known_goes_to_that_pet_fox221_ac3() {
    let bench = Bench::new();
    // 8 seconds. You 763, the warder 397, Jonn 245.
    let mut rt = fighting(
        &bench,
        &[
            hit(10, "You", "slash", "a bat", 500),
            hit(11, "Rowan`s warder", "bites", "a bat", 130),
            hit(12, "Jonn", "slashes", "a bat", 90),
            hit(13, "Rowan`s warder", "bites", "a bat", 171),
            hit(14, "Jonn", "slashes", "a bat", 155),
            hit(15, "Rowan`s warder", "bites", "a bat", 96),
            hit(18, "You", "slash", "a bat", 263),
        ],
    );
    assert_eq!(keys(&rt, "damage-"), ["Jonn", "Rowan"], "fixture: Jonn is on his own");
    assert_number(&rt, "damage-Jonn", 30);
    assert_number(&rt, "damage-Rowan", 145);
    let numbers: Vec<[u64; 5]> = damage_lines(&rt).into_iter().map(|line| line.1).collect();
    assert_eq!(numbers, [[95, 65, 2, 381, 763], [49, 34, 3, 132, 397]], "fixture: you and the warder");

    bench.append("Rowan", &[at(19, "Jonn told you, 'Attacking a bat Master.'")]);
    wait_until(&mut rt, "Jonn to leave the damage list", |rt| !shown(rt, "damage-Jonn"));
    apart(&mut rt);
    assert_number(&rt, "damage-Rowan", 175);
    // Only the warder's share moves, because your total now has Jonn in it.
    assert_groups(
        &rt,
        &[
            &[line(MELEE, [95, 54, 2, 381, 763])],
            &[line(WARDER, [49, 28, 3, 132, 397])],
            &[line(JONN, [30, 17, 2, 122, 245])],
        ],
        "after Jonn named his master",
    );
}

#[test]
fn two_fights_join_pets_of_the_same_name_only_fox221_ac4() {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    // 5 seconds, then 7. You 600, the warder 181 + 179, Jonn 211, Gobtik 143: 1314 together.
    bench.append(
        "Rowan",
        &[
            at(9, "Jonn told you, 'Attacking a bat Master.'"),
            hit(10, "You", "slash", "a bat", 200),
            hit(11, "Rowan`s warder", "bites", "a bat", 100),
            hit(12, "Jonn", "slashes", "a bat", 61),
            hit(13, "Jonn", "slashes", "a bat", 150),
            hit(14, "Rowan`s warder", "bites", "a bat", 81),
            hit(15, "You", "slash", "a bat", 90),
            at(15, "You have slain a bat!"),
            at(22, "You say, 'next'."),
            at(39, "Gobtik told you, 'Attacking a wolf Master.'"),
            hit(40, "You", "slash", "a wolf", 310),
            hit(42, "Rowan`s warder", "bites", "a wolf", 120),
            hit(43, "Gobtik", "slashes", "a wolf", 77),
            hit(45, "Gobtik", "slashes", "a wolf", 66),
            hit(47, "Rowan`s warder", "bites", "a wolf", 59),
        ],
    );
    let ids = mirror.read(2);
    wait_fight(&mut rt, ids[1]);
    click(&mut rt, &format!("fight-{}", ids[0]));
    click_with(&mut rt, &format!("fight-{}", ids[1]), ctrl());
    assert_text(&rt, "lists-title", "合併 2 場");
    assert_text(&rt, "person-name", "Rowan");
    assert_eq!(keys(&rt, "damage-"), ["Rowan"], "the pets are not people");
    assert_number(&rt, "lists-total", 1314);
    assert_number(&rt, "damage-Rowan", 109);

    assert_groups(
        &rt,
        &[
            &[line(MELEE, [50, 45, 3, 200, 600])],
            &[line(WARDER, [30, 27, 4, 90, 360])],
            &[line(JONN, [17, 16, 2, 105, 211])],
            &[line("Gobtik 近戰", [11, 10, 2, 71, 143])],
        ],
        "with both fights picked",
    );
}

#[test]
fn the_pets_of_someone_else_are_apart_too_fox221_ac5() {
    let bench = Bench::new();
    // 6 seconds. Mirel 309, her warder 197, Zebobab 187 + 130: 823 together.
    let mut rt = fighting(
        &bench,
        &[
            at(9, "Zebobab says, 'My leader is Mirel.'"),
            hit(10, "You", "slash", "a bat", 700),
            hit(11, "Mirel", "slashes", "a bat", 210),
            hit(11, "Mirel`s warder", "bites", "a bat", 64),
            hit(12, "Mirel`s warder", "bites", "a bat", 83),
            hit(12, "Zebobab", "slashes", "a bat", 140),
            hit(13, "Rowan`s warder", "bites", "a bat", 555),
            hit(14, "Mirel", "slashes", "a bat", 99),
            hit(14, "Zebobab", "slashes", "a bat", 47),
            hit(15, "Mirel`s warder", "bites", "a bat", 50),
            at(15, "Zebobab hit a bat for 130 points of cold damage by Frost Bite."),
            hit(16, "You", "slash", "a bat", 200),
        ],
    );
    click(&mut rt, "damage-Mirel");
    assert_text(&rt, "person-name", "Mirel");
    assert_eq!(keys(&rt, "damage-"), ["Mirel", "Rowan"], "the pets are not people");
    assert_number(&rt, "damage-Mirel", 137);

    assert_groups(
        &rt,
        &[
            &[line(MELEE, [51, 37, 2, 154, 309])],
            &[line(WARDER, [32, 23, 3, 65, 197])],
            &[line("Zebobab 近戰", [31, 22, 2, 93, 187])],
            &[line("Zebobab 法術", [21, 15, 1, 130, 130])],
        ],
        "with Mirel picked",
    );
}

/// The width of each drawn text `shown` in the damage table, once Rowan's two pets fought.
fn widths(bench: &Bench, shown: &str) -> Vec<f32> {
    let rt = fighting(
        bench,
        &[
            at(9, "a priest of nagafen told you, 'Attacking a bat Master.'"),
            hit(10, "Rowan`s warder", "bites", "a bat", 83),
            hit(10, "a priest of nagafen", "kicks", "a bat", 47),
            at(11, "a priest of nagafen hit a bat for 41 points of cold damage by Frost Bite."),
        ],
    );
    let texts = inside(&rt, "person-skills").into_iter().filter(|e| e.text.as_deref() == Some(shown));
    texts.map(|e| e.visible[2]).collect()
}

/// With the chat column on, the person column is at its narrowest default.
#[test]
fn names_fit_next_to_the_chat_fox221_ac1() {
    let both = |shown: &str| {
        let bench = Bench::new();
        std::fs::write(bench.config.join("chat-engine.txt"), "url=http://127.0.0.1:9\nmodel=none\n").unwrap();
        (widths(&Bench::new(), shown), widths(&bench, shown))
    };
    let (wide, narrow) = both("名字");
    assert!(narrow[0] < wide[0], "fixture: the chat takes room from the names");
    for (shown, count) in [("warder", 1), (MELEE, 2), ("法術", 1)] {
        let (wide, narrow) = both(shown);
        assert_eq!((wide.len(), narrow.len()), (count, count), "{shown} is drawn");
        for (wide, narrow) in wide.iter().zip(&narrow) {
            assert!((wide - narrow).abs() < 0.1, "{shown} is cut: {narrow} of {wide}");
        }
    }
}
