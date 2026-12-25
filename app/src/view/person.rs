//! One person in the picked fights: biggest hit, skills, heals and damage taken.

use std::f32::consts::FRAC_PI_2;

use eql_core::snapshot::{CatView, MaxHitView, PersonView};
use rune::{col, icon, row, text, Color, El};
use rune_kit::{Collapsible, ControlSize, Kit, ScrollBar};

use super::parts::{self, category, label, number, title, PAD};
use crate::state::{Section, State};

/// Numbers of the skill table, after the name: DPS, share, hits, average, total.
const NUMBERS: [(&str, f32); 5] = [("DPS", 50.0), ("%", 38.0), ("次數", 40.0), ("平均", 42.0), ("總傷害", 62.0)];
/// Narrower than this the table scrolls sideways instead of squeezing the names away.
const MIN_CONTENT: f32 = 340.0 + ARROW;
/// Width of the arrow before a category's name. A category without one keeps the room, so names line up.
const ARROW: f32 = 12.0;

pub fn column(state: &State, k: &Kit, width: f32) -> El {
    let person = state.snap.detail.as_ref().and_then(|detail| detail.person.as_ref());
    let name = title(k, person.map(|person| person.name.as_str()), "點中間一個人").key("person-name").px(PAD).py(8.0);
    let Some(person) = person else { return col().child(name) };
    let mut body = col().w(MIN_CONTENT.max(width)).px(PAD).pb(PAD).gap(10.0);
    if let Some(hit) = &person.max_hit {
        body = body.child(biggest_hit(k, hit));
    }
    body = body.child(skills(state, k, person)).child(heals(state, k, person)).child(taken(state, k, person));
    col().child(name).child(
        col().key("person-scroll").w_full().grow(1.0).min_h(0.0).scroll_xy().child(body).scroll_bars_xy(k),
    )
}

fn biggest_hit(k: &Kit, hit: &MaxHitView) -> El {
    let what = if hit.ability.is_empty() { hit.category.clone() } else { format!("{} {}", hit.category, hit.ability) };
    col()
        .key("person-max")
        .w_full()
        .child(label(k, "最大一擊"))
        .child(
            row()
                .gap(8.0)
                .items_baseline()
                .child(number(k, hit.amount, parts::you()).font(k.ty.body_medium))
                .child(text(what).font(k.ty.text_small).color(category(&hit.category, k)).shrink().truncate()),
        )
        .child(label(k, format!("對 {}", hit.mob)))
}

fn section(state: &State, k: &Kit, which: Section, name: &str, total: u64, tone: Color, content: El) -> El {
    let shown = name.to_string();
    Collapsible::new(name, !state.is_folded(which))
        .control_size(ControlSize::Small)
        .title_with(move |font, _| text(shown).font(font).color(tone))
        .trailing(number(k, total, tone))
        .child(content)
        .on_toggle(move |state: &mut State| state.fold(which))
        .build(k)
}

fn skills(state: &State, k: &Kit, person: &PersonView) -> El {
    let rows: Vec<El> = person
        .categories
        .iter()
        .flat_map(|cat| category_rows(state, k, cat, None))
        .chain(person.pets.iter().flat_map(|pet| {
            pet.categories.iter().flat_map(|cat| category_rows(state, k, cat, Some(&pet.name)))
        }))
        .collect();
    let content = if rows.is_empty() {
        label(k, "沒有")
    } else {
        let header = NUMBERS.iter().fold(row().w_full().gap(4.0).child(label(k, "名字").grow(1.0)), |line, (name, width)| {
            line.child(row().w(*width).justify_end().child(label(k, *name)))
        });
        col().w_full().gap(2.0).child(header).children(rows)
    };
    section(state, k, Section::Damage, "傷害", person.damage, parts::damage(), content).key("person-skills")
}

/// A category of the person or of one `pet`, with its abilities below when it is open. Nothing when
/// it was not used.
fn category_rows(state: &State, k: &Kit, cat: &CatView, pet: Option<&str>) -> Vec<El> {
    if cat.total == 0 && cat.abilities.is_empty() {
        return Vec::new();
    }
    let tone = category(&cat.name, k);
    let (name, group) = match pet {
        // A summoned pet has a new name each time, so all pets open together.
        Some(pet) => (format!("{pet} {}", cat.name), format!("寵物 {}", cat.name)),
        None => (cat.name.clone(), cat.name.clone()),
    };
    let open = state.is_category_open(&group);
    let foldable = !cat.abilities.is_empty();
    let turn = if open { FRAC_PI_2 } else { 0.0 };
    let arrow = foldable.then(|| icon(k.glyph.triangle_right, ARROW).color(tone).icon_rotation(turn));
    let word = |shown: &str| text(shown).font(k.ty.text_xsmall_medium).color(tone);
    // A long pet name is cut, never the category after it.
    let pet = pet.map(|pet| word(pet).shrink().truncate());
    let title = row()
        .center_y()
        .child(row().w(ARROW).children(arrow))
        .child(row().gap(3.0).min_w(0.0).shrink().children(pet).child(word(&cat.name)));
    let head = skill_row(k, title, tone, [cat.dps, cat.share, cat.hits, cat.average, cat.total]);
    if !foldable {
        return vec![head];
    }
    let head = head
        .key(format!("category-{name}"))
        .role("button")
        .expanded(open)
        .radius(k.radius.sm)
        .hover(k.c.hover)
        .on_press(move |state: &mut State| state.toggle_category(&group));
    let mut rows = vec![head];
    if open {
        rows.extend(cat.abilities.iter().map(|ability| {
            let name = text(ability.name.as_str()).font(k.ty.text_xsmall).color(tone).pl(ARROW + 10.0).truncate();
            skill_row(k, name, k.c.text_base, [ability.dps, ability.share, ability.hits, ability.average, ability.amount])
        }));
    }
    rows
}

fn skill_row(k: &Kit, name: El, ink: Color, values: [u64; 5]) -> El {
    let line = row().w_full().gap(4.0).center_y().child(name.grow(1.0).shrink());
    NUMBERS.iter().zip(values).fold(line, |line, ((title, width), value)| {
        let shown = if *title == "%" { format!("{value}%") } else { value.to_string() };
        line.child(row().w(*width).justify_end().child(number(k, shown, ink)))
    })
}

fn heals(state: &State, k: &Kit, person: &PersonView) -> El {
    let total = person.heals.iter().map(|heal| heal.amount).sum();
    let rows = person.heals.iter().map(|heal| {
        line(k, &heal.spell, k.c.text_base, "")
            .child(number(k, heal.amount, parts::heal()))
            .child(label(k, "過量"))
            .child(number(k, heal.overheal, k.c.text_muted))
    });
    section(state, k, Section::Heals, "治療", total, parts::heal(), lines(k, rows.collect())).key("person-heals")
}

fn taken(state: &State, k: &Kit, person: &PersonView) -> El {
    let total = person.taken_by.iter().map(|taken| taken.amount).sum();
    let rows = person.taken_by.iter().map(|taken| {
        let tone = category(&taken.category, k);
        line(k, &taken.attacker, tone, &taken.category).child(number(k, taken.amount, tone))
    });
    section(state, k, Section::Taken, "承傷", total, parts::taken(), lines(k, rows.collect())).key("person-taken")
}

fn line(k: &Kit, name: &str, ink: Color, note: &str) -> El {
    let line = row()
        .w_full()
        .gap(8.0)
        .items_baseline()
        .child(text(name).font(k.ty.text_xsmall).color(ink).shrink().truncate());
    let line = if note.is_empty() { line } else { line.child(label(k, note)) };
    line.child(row().grow(1.0))
}

fn lines(k: &Kit, rows: Vec<El>) -> El {
    if rows.is_empty() {
        label(k, "沒有")
    } else {
        col().w_full().gap(2.0).children(rows)
    }
}
