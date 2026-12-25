//! FOX-211: "+N" after a fight's name counts the enemies besides the one named.

mod common;

use common::*;

/// One closed fight against all of `mobs`, the first one taking the most damage, so it names the fight.
/// Returns what its row shows, after checking that eql-core counts `mobs.len()` enemies.
fn row_of_fight_with(mobs: &[&str]) -> String {
    let bench = Bench::new();
    let (mut rt, mut mirror) = bench.following_rowan(HATE);
    let mut lines = Vec::new();
    for (i, mob) in mobs.iter().enumerate() {
        lines.push(at(10, &format!("You slash {mob} for {} points of damage.", 400 - 100 * i)));
    }
    lines.extend(mobs.iter().map(|mob| at(14, &format!("You have slain {mob}!"))));
    lines.push(at(20, "You say, 'next'."));
    bench.append("Rowan", &lines);

    let id = mirror.read(1)[0];
    assert_eq!(mirror.ui(&[], None).fights[0].enemy_count, mobs.len() as u64, "fixture: enemies in the fight");
    wait_fight(&mut rt, id);
    text(&rt, &format!("fight-{id}"))
}

/// The row has the name, and exactly these "+N" labels.
fn assert_row(row: &str, name: &str, labels: &[&str]) {
    assert!(row.contains(name), "the row should show {name:?}, it shows {row:?}");
    let shown: Vec<&str> = row.split_whitespace().filter(|word| word.starts_with('+')).collect();
    assert_eq!(shown, labels, "\"+N\" in the row {row:?}");
}

#[test]
fn two_enemies_show_plus_one_fox211_ac1() {
    assert_row(&row_of_fight_with(&["a bat", "a rat"]), "a bat", &["+1"]);
}

#[test]
fn three_enemies_show_plus_two_fox211_ac2() {
    assert_row(&row_of_fight_with(&["a bat", "a rat", "a wolf"]), "a bat", &["+2"]);
}

#[test]
fn one_enemy_shows_only_its_name_fox211_ac3() {
    assert_row(&row_of_fight_with(&["a bat"]), "a bat", &[]);
}
