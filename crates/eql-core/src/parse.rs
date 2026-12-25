/// Compiles the pattern once per call site and hands out the same `Regex`.
/// A cloned `Regex` starts with an empty cache pool, so each match would
/// allocate its search cache again (FOX-181).
macro_rules! regex_of {
    ($pattern:expr $(,)?) => {{
        static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        RE.get_or_init(|| regex::Regex::new($pattern).expect("damage pattern"))
    }};
}

/// Like `regex_of!`, for a list of patterns tried in order.
macro_rules! regexes_of {
    ([$($pattern:expr),+ $(,)?]) => {{
        static RE: std::sync::OnceLock<Vec<regex::Regex>> = std::sync::OnceLock::new();
        RE.get_or_init(|| vec![$(regex::Regex::new($pattern).expect("damage pattern")),+])
    }};
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Melee,
    Bow,
    Spell,
    Dot,
    Ds,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Melee => "近戰",
            Category::Bow => "弓",
            Category::Spell => "法術",
            Category::Dot => "DoT",
            Category::Ds => "傷害盾",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Raw {
    Damage {
        attacker: String,
        target: String,
        amount: u64,
        category: Category,
        ability: Option<String>,
    },
    Heal {
        healer: String,
        target: String,
        amount: u64,
        overheal: u64,
        spell: String,
    },
    Master {
        pet: String,
    },
    /// `<pet> says, 'My leader is <owner>.'` The answer to `/pet leader`.
    Owner {
        pet: String,
        owner: String,
    },
    CharmOff {
        pet: Option<String>,
    },
    /// `You begin casting|singing <spell>.` Whether it arms a charm is decided later.
    CastBegin {
        spell: String,
    },
    /// Fizzle or interrupt of the spell just begun.
    CastFail {
        spell: String,
    },
    /// `has been charmed`, `blinks`, or `moans`. The line does not name a caster.
    CharmLand {
        target: String,
    },
    Slain {
        target: String,
    },
    /// A swing that did not land. It carries no amount.
    Attempt {
        attacker: String,
        target: String,
    },
    Group(Group),
    Zone {
        name: String,
    },
    /// `Player <name> creating instance <zone> <id>.` The next zone entry may take the id.
    Instance {
        player: String,
        id: u64,
    },
    /// One of your own loot lines. `a`/`an` is 1. A leading number is the stack.
    /// `points` is spell-point weight for a currency mote, already multiplied by `count`.
    Loot {
        name: String,
        count: u64,
        points: u64,
        mote: Option<String>,
        /// Currency fragment of the same rank. `points` is already twice that rank's spell points.
        fragment: bool,
    },
}

pub const MOTE_RANKS: [&str; 10] = [
    "Infinitesimal",
    "Minor",
    "Lesser",
    "Potential",
    "Major",
    "Greater",
    "Superior",
    "Grand",
    "Ascendant",
    "Infinite",
];

pub fn mote_rank_index(name: &str) -> Option<usize> {
    MOTE_RANKS.iter().position(|rank| rank.eq_ignore_ascii_case(name))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Group {
    Invite { name: String },
    Agree { name: String },
    Joined,
    Member { name: String },
    Leave { name: String },
    Ended,
}

const VERBS: &str = "backstabs|backstab|slashes|slash|pierces|pierce|crushes|crush|tiger claws|tiger claw|claws|claw|bites|bite|stings|sting|dragon punches|dragon punch|punches|punch|gores|gore|mauls|maul|rends|rend|smashes|smash|eagle strikes|eagle strike|strikes|strike|slices|slice|gouges|gouge|burns|burn|smites|smite|reaves|reave|flying kicks|flying kick|round kicks|round kick|kicks|kick|bashes|bash|frenzies on|frenzy on|frenzies|frenzy|slams|slam|cleaves|cleave|tail rakes|tail rake|shoots|shoot|hits|hit";

pub fn parse_message(message: &str) -> Option<Raw> {
    let message = message.trim();
    let raw = any_message(message)?;
    match &raw {
        // `You hit yourself for 120 points of unresistable damage by Cannibalization I.` Converting health
        // to mana (Cannibalize, Vampiric Embrace, …) is not a hit on an enemy.
        Raw::Damage { target, .. } | Raw::Attempt { target, .. } if reflexive(target) => None,
        _ => Some(raw),
    }
}

fn reflexive(target: &str) -> bool {
    ["yourself", "himself", "herself", "itself", "themselves"].iter().any(|word| target.eq_ignore_ascii_case(word))
}

fn any_message(message: &str) -> Option<Raw> {
    master(message)
        .or_else(|| group(message))
        .or_else(|| zone(message))
        .or_else(|| instance(message))
        .or_else(|| loot(message))
        .or_else(|| cast(message))
        .or_else(|| charm(message))
        .or_else(|| slain(message))
        .or_else(|| heal(message))
        .or_else(|| spell(message))
        .or_else(|| dot(message))
        .or_else(|| ds(message))
        .or_else(|| melee(message))
        .or_else(|| attempt(message))
}

fn master(message: &str) -> Option<Raw> {
    if let Some(caps) =
        regex_of!(r"(?i)^(?P<pet>.+?) told you, 'Attacking (?P<target>.+?) Master\.'\s*$")
            .captures(message)
    {
        return Some(Raw::Master { pet: text(&caps["pet"]) });
    }
    if let Some(caps) =
        regex_of!(r"(?i)^(?P<pet>.+?) told you, 'I am unable to wake .+?, Master\.'\s*$")
            .captures(message)
    {
        return Some(Raw::Master { pet: text(&caps["pet"]) });
    }
    if let Some(caps) =
        regex_of!(r"(?i)^(?P<pet>.+?) says, 'My leader is (?P<owner>.+?)[.!]?'\s*$").captures(message)
    {
        let pet = text(&caps["pet"]);
        let owner = text(&caps["owner"]);
        if pet.is_empty() || owner.is_empty() || pet.eq_ignore_ascii_case("you") {
            return None;
        }
        return Some(Raw::Owner { pet, owner });
    }
    pet_say(message)
}

/// `Mirel`s warder`, `Mirel's pet`, `Mirel`s familiar`. The owner is in the name.
pub fn possessive_owner(name: &str) -> Option<String> {
    possessive_pet(name).map(|(owner, _)| owner)
}

/// `Mirel`s warder` is `("Mirel", "warder")`.
pub fn possessive_pet(name: &str) -> Option<(String, String)> {
    let caps = regex_of!(r"(?i)^(?P<owner>[a-z]+)[`']s (?P<pet>pet|warder|familiar)$").captures(name.trim())?;
    let owner = caps["owner"].to_string();
    crate::name::player_shaped(&owner).then(|| (owner, caps["pet"].to_string()))
}

/// Exact sentences a pet addresses to you. Players also say `As you wish, oh great one.`, so that one stays out.
fn pet_say(message: &str) -> Option<Raw> {
    let caps = regex_of!(r"(?i)^(?P<pet>.+?) says, '(?P<line>.+)'\s*$").captures(message)?;
    let line = caps["line"].trim();
    const PET_SAYS: &[&str] = &[
        "Sorry, Master... calming down.",
        "Now holding, Master.  I will not start attacks until ordered.",
        "Now holding, Master.  I will not start new attacks until ordered.",
        "I beg forgiveness, Master.  That is not a legal target.",
        "Following you, Master.",
        "Now regrouping, master.",
    ];
    if !PET_SAYS.iter().any(|known| line.eq_ignore_ascii_case(known)) {
        return None;
    }
    let pet = text(&caps["pet"]);
    if pet.is_empty() || pet.eq_ignore_ascii_case("you") {
        return None;
    }
    Some(Raw::Master { pet })
}

fn loot(message: &str) -> Option<Raw> {
    let caps = regex_of!(
        r"(?i)^(?:--\s*)?You (?:have )?looted (?P<count>an|a|\d+) (?P<item>.+?) from \s*.+",
    )
    .captures(message)?;
    let count = match caps["count"].to_ascii_lowercase().as_str() {
        "a" | "an" => 1,
        digits => digits.parse::<u64>().ok()?,
    };
    if count == 0 {
        return None;
    }
    let name = text(&caps["item"]);
    if name.is_empty() {
        return None;
    }
    let currency = message.to_ascii_lowercase().contains("stored it in your currency");
    let (points, mote, fragment) = currency
        .then(|| mote_on(&name))
        .flatten()
        .map(|(rank, each, fragment)| {
            (u64::from(each).saturating_mul(count), Some(rank.to_string()), fragment)
        })
        .unwrap_or((0, None, false));
    Some(Raw::Loot { name, count, points, mote, fragment })
}

fn mote_on(name: &str) -> Option<(&'static str, u16, bool)> {
    let caps = regex_of!(
        r"(?i)^(?P<kind>Mote|Fragment) of (?:(?P<grade>Infinitesimal|Minor|Lesser|Major|Greater|Superior|Grand|Ascendant|Infinite) )?Potential$",
    )
    .captures(name)?;
    let grade = caps.name("grade").map(|value| value.as_str()).unwrap_or("");
    let mut each = mote_spell_points(grade)?;
    let rank = if grade.is_empty() {
        "Potential"
    } else {
        MOTE_RANKS.iter().find(|rank| rank.eq_ignore_ascii_case(grade))?
    };
    let fragment = caps["kind"].eq_ignore_ascii_case("Fragment");
    // Same rank, twice the spell points, until per-rank fragment tables exist.
    if fragment {
        each = each.saturating_mul(2);
    }
    Some((rank, each, fragment))
}

/// Spell points from the wiki Mote Guide. Major is 16, which the meter treats as 1.
fn mote_spell_points(grade: &str) -> Option<u16> {
    Some(match grade.to_ascii_lowercase().as_str() {
        "" => 8,
        "infinitesimal" => 1,
        "minor" => 2,
        "lesser" => 4,
        "major" => 16,
        "greater" => 32,
        "superior" => 64,
        "grand" => 128,
        "ascendant" => 256,
        "infinite" => 512,
        _ => return None,
    })
}

fn cast(message: &str) -> Option<Raw> {
    if let Some(caps) =
        regex_of!(r"(?i)^You begin (?:casting|singing) (?P<spell>.+?)[.!]?\s*$").captures(message)
    {
        let spell = text(&caps["spell"]);
        if spell.is_empty() {
            return None;
        }
        return Some(Raw::CastBegin { spell });
    }
    let failed = regexes_of!([
        r"(?i)^Your (?P<spell>.+?) spell fizzles[.!]?\s*$",
        r"(?i)^Your (?P<spell>.+?) spell is interrupted[.!]?\s*$",
    ]);
    for re in failed {
        if let Some(caps) = re.captures(message) {
            let spell = text(&caps["spell"]);
            if spell.is_empty() {
                return None;
            }
            return Some(Raw::CastFail { spell });
        }
    }
    None
}

fn charm(message: &str) -> Option<Raw> {
    let named = regexes_of!([
        r"(?i)^Your charm spell on (?P<pet>.+?) (?:wears off|has worn off)[.!]?\s*$",
        r"(?i)^Your charm spell has worn off of (?P<pet>.+?)[.!]?\s*$",
        r"(?i)^Your Allure(?: [IVX]+)? spell has worn off of (?P<pet>.+?)[.!]?\s*$",
        r"(?i)^(?P<pet>.+?) (?:is|are) no longer charmed[.!]?\s*$",
    ]);
    for re in named {
        if let Some(caps) = re.captures(message) {
            return Some(Raw::CharmOff { pet: Some(text(&caps["pet"])) });
        }
    }
    let bare = regex_of!(r"(?i)^Your charm spell (?:wears off|has worn off)[.!]?\s*$");
    if bare.is_match(message) {
        return Some(Raw::CharmOff { pet: None });
    }
    if let Some(caps) =
        regex_of!(r"(?i)^Your (?P<spell>.+?) spell has worn off of (?P<pet>.+?)[.!]?\s*$")
            .captures(message)
    {
        if charm_spell(&caps["spell"]) {
            return Some(Raw::CharmOff { pet: Some(text(&caps["pet"])) });
        }
        return None;
    }
    charm_land(message)
}

fn charm_land(message: &str) -> Option<Raw> {
    let patterns = regexes_of!([
        r"(?i)^(?P<target>.+?) has been charmed[.!]?\s*$",
        r"(?i)^(?P<target>.+?) blinks[.!]?\s*$",
        r"(?i)^(?P<target>.+?) moans[.!]?\s*$",
    ]);
    for re in patterns {
        if let Some(caps) = re.captures(message) {
            let target = text(&caps["target"]);
            if target.is_empty() || target.eq_ignore_ascii_case("you") {
                return None;
            }
            return Some(Raw::CharmLand { target });
        }
    }
    None
}

/// Charm roster from everquest-companion `stems.rs`.
/// `charm` does not match `Charm of …`. `allure` does not match `Allure of Death`.
pub fn charm_spell(name: &str) -> bool {
    if charm_plain().is_match(name) {
        return true;
    }
    if charm_word()
        .find_iter(name)
        .any(|hit| !starts_with_ci(&name[hit.end()..], " of "))
    {
        return true;
    }
    allure_word()
        .find_iter(name)
        .any(|hit| !starts_with_ci(&name[hit.end()..], " of death"))
}

fn charm_plain() -> &'static regex::Regex {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)beguile|alluring whispers|cajol|dictate|besiege|agacerie|beckon|command of druzzil|dominate|thrall of bones|enslave death|befriend animal|call of karana|tunare.s request|solon.s ((bewitching )?bravura|song of the sirens)",
        )
        .expect("charm roster")
    })
}

fn charm_word() -> &'static regex::Regex {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)(?-u:\b)charm(?-u:\b)").expect("charm word"))
}

fn allure_word() -> &'static regex::Regex {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)(?-u:\b)allure(?-u:\b)").expect("allure word"))
}

fn starts_with_ci(text: &str, lower: &str) -> bool {
    text.len() >= lower.len() && text.as_bytes()[..lower.len()].eq_ignore_ascii_case(lower.as_bytes())
}

/// How long a combat-pet summon stays open, in log-header seconds.
/// The pet can stay unnamed until a buff or the first swing. Invoke Death VIII's name
/// showed up on a Skin like Steel heal 180s later, and the first swing was 264s later.
pub const SUMMON_ARM_SECS: u64 = 600;

/// Combat-pet summons. Exact stem after a trailing `Rk. II`, `+N`, or roman token.
/// `Summon Dead` is a pet. `Summon Horse` and the other item or transport summons are not.
pub fn summon_spell(name: &str) -> bool {
    let stem = summon_stem(name);
    if SUMMON_EXACT.iter().any(|spell| stem.eq_ignore_ascii_case(spell)) {
        return true;
    }
    mage_elemental(&stem)
}

const SUMMON_EXACT: &[&str] = &[
    "Cavorting Bones",
    "Leering Corpse",
    "Bone Walk",
    "Convoke Shadow",
    "Restless Bones",
    "Animate Dead",
    "Haunting Corpse",
    "Summon Dead",
    "Invoke Shadow",
    "Malignant Dead",
    "Cackling Bones",
    "Invoke Death",
    "Pendril's Animation",
    "Juli's Animation",
    "Mircyl's Animation",
    "Kilan's Animation",
    "Shalee's Animation",
    "Sisna's Animation",
    "Sagar's Animation",
    "Uleen's Animation",
    "Boltran's Animation",
    "Aanya's Animation",
    "Yegoreff's Animation",
    "Kintaz's Animation",
    "Wild Spirit",
    "Tame Spirit",
    "Spirit of Sharik",
    "Spirit of Khaliz",
    "Spirit of Keshuval",
    "Spirit of Herikol",
    "Spirit of Yekan",
    "Spirit of Kashek",
    "Companion Spirit",
    "Vigilant Spirit",
    "Guardian Spirit",
    "Frenzied Spirit",
    "Spirit of Bih`li",
    "Spirit of Bih'li",
];

fn mage_elemental(stem: &str) -> bool {
    const ELEMENTS: &[&str] = &["earth", "water", "fire", "air"];
    const HEADS: &[&str] = &[
        "elementalkin: ",
        "elementaling: ",
        "elemental: ",
        "minor summoning: ",
        "lesser summoning: ",
        "greater summoning: ",
        "summoning: ",
        "minor conjuration: ",
        "lesser conjuration: ",
        "greater conjuration: ",
        "conjuration: ",
    ];
    let lower = stem.to_ascii_lowercase();
    if HEADS.iter().any(|head| {
        lower.strip_prefix(head).is_some_and(|rest| ELEMENTS.contains(&rest))
    }) {
        return true;
    }
    matches!(
        lower.as_str(),
        "minor summoning" | "lesser summoning" | "greater summoning" | "summoning" | "monster summoning"
    )
}

fn summon_stem(name: &str) -> String {
    let mut stem = name.trim().to_string();
    loop {
        let next = strip_summon_suffix(&stem);
        if next == stem {
            break;
        }
        stem = next;
    }
    stem
}

fn strip_summon_suffix(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if let Some(index) = lower.rfind(" rk.") {
        let tail = lower[index + 4..].trim();
        if !tail.is_empty() && tail.bytes().all(|byte| matches!(byte, b'i' | b'v' | b'x')) {
            return name[..index].trim_end().to_string();
        }
    }
    if let Some(index) = name.rfind(" +") {
        let tail = &name[index + 2..];
        if !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()) {
            return name[..index].trim_end().to_string();
        }
    }
    if let Some(index) = name.rfind(' ') {
        let token = name[index + 1..].to_ascii_lowercase();
        if matches!(
            token.as_str(),
            "i" | "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x" | "xi" | "xii"
        ) {
            return name[..index].trim_end().to_string();
        }
    }
    name.to_string()
}

fn zone(message: &str) -> Option<Raw> {
    let re = regex_of!(r"(?i)^You have entered (?P<zone>.+)[.!]\s*$");
    let caps = re.captures(message)?;
    let name = text(&caps["zone"]);
    if name.is_empty() || name.to_ascii_lowercase().starts_with("an area where") {
        return None;
    }
    Some(Raw::Zone { name })
}

/// The id is the last integer. Difficulty is not on this line; the next enter has it.
fn instance(message: &str) -> Option<Raw> {
    let caps = regex_of!(r"(?i)^Player (?P<player>.+?) creating instance .+ (?P<id>\d+)[.!]?\s*$")
        .captures(message)?;
    let player = text(&caps["player"]);
    let id = caps["id"].parse().ok()?;
    if player.is_empty() {
        return None;
    }
    Some(Raw::Instance { player, id })
}

fn group(message: &str) -> Option<Raw> {
    if regex_of!(r"(?i)^You have joined the group[.!]?\s*$").is_match(message) {
        return Some(Raw::Group(Group::Joined));
    }
    if regex_of!(r"(?i)^(?:You have left the group|You have been removed from the group|(?:Your|The) group has been disbanded)[.!]?\s*$").is_match(message) {
        return Some(Raw::Group(Group::Ended));
    }
    if let Some(caps) = regex_of!(r"(?i)^You notify (?P<name>.+?) that you agree to join the group[.!]?\s*$").captures(message) {
        return Some(Raw::Group(Group::Agree { name: text(&caps["name"]) }));
    }
    if let Some(caps) = regex_of!(r"(?i)^(?P<name>.+?) invites you to join a group[.!]?\s*$").captures(message) {
        return Some(Raw::Group(Group::Invite { name: text(&caps["name"]) }));
    }
    if let Some(caps) = regex_of!(r"(?i)^(?P<name>.+?) has joined the group[.!]?\s*$").captures(message) {
        return Some(Raw::Group(Group::Member { name: text(&caps["name"]) }));
    }
    if let Some(caps) = regex_of!(r"(?i)^(?P<name>.+?) is now the leader of your group[.!]?\s*$").captures(message) {
        return Some(Raw::Group(Group::Member { name: text(&caps["name"]) }));
    }
    if let Some(caps) = regex_of!(r"(?i)^(?P<name>.+?) has left the group[.!]?\s*$").captures(message) {
        return Some(Raw::Group(Group::Leave { name: text(&caps["name"]) }));
    }
    None
}

fn slain(message: &str) -> Option<Raw> {
    if let Some(caps) = regex_of!(r"(?i)^You have slain (?P<target>.+?)[.!]?\s*$").captures(message) {
        return Some(Raw::Slain { target: text(&caps["target"]) });
    }
    if let Some(caps) =
        regex_of!(r"(?i)^(?P<target>.+?) has been slain by (?P<who>.+?)[.!]?\s*$").captures(message)
    {
        let target = text(&caps["target"]);
        if target.eq_ignore_ascii_case("you") {
            return None;
        }
        return Some(Raw::Slain { target });
    }
    if let Some(caps) = regex_of!(r"(?i)^(?P<target>.+?) died[.!]?\s*$").captures(message) {
        let target = text(&caps["target"]);
        if target.is_empty() || target.eq_ignore_ascii_case("you") {
            return None;
        }
        return Some(Raw::Slain { target });
    }
    None
}

fn heal(message: &str) -> Option<Raw> {
    let re = regex_of!(r"(?i)^(?P<healer>.+?) healed (?P<target>.+?)(?: over time)? for (?P<amount>\d+)(?: \((?P<full>\d+)\))? hit points by (?P<spell>.+?)(?:[.!](?:\s*\([^)]*\))?)?\s*$");
    let caps = re.captures(message)?;
    let amount: u64 = caps["amount"].parse().ok()?;
    let full = match caps.name("full") {
        Some(value) => value.as_str().parse().unwrap_or(amount),
        None => amount,
    };
    Some(Raw::Heal {
        healer: text(&caps["healer"]),
        target: text(&caps["target"]),
        amount,
        overheal: full.saturating_sub(amount),
        spell: text(&caps["spell"]),
    })
}

fn spell(message: &str) -> Option<Raw> {
    let re = regex_of!(&format!(
        r"(?i)^(?P<attacker>.+?) (?P<verb>{VERBS}) (?P<target>.+?) for (?P<amount>\d+) points? of (?:[A-Za-z-]+ )?damage by (?P<spell>.+?)(?: \([^)]*\))?(?:[.!](?:\s*\([^)]*\))?)?\s*$"
    ));
    let caps = re.captures(message)?;
    Some(Raw::Damage {
        attacker: text(&caps["attacker"]),
        target: text(&caps["target"]),
        amount: caps["amount"].parse().ok()?,
        category: Category::Spell,
        ability: Some(text(&caps["spell"])),
    })
}

fn dot(message: &str) -> Option<Raw> {
    let yours = regex_of!(r"(?i)^(?P<target>.+?) has taken (?P<amount>\d+) damage from your (?P<spell>.+?)(?:[.!](?:\s*\([^)]*\))?)?\s*$");
    if let Some(caps) = yours.captures(message) {
        return Some(Raw::Damage {
            attacker: "You".to_string(),
            target: text(&caps["target"]),
            amount: caps["amount"].parse().ok()?,
            category: Category::Dot,
            ability: Some(text(&caps["spell"])),
        });
    }
    let by = regex_of!(r"(?i)^(?P<target>.+?) has taken (?P<amount>\d+) damage from (?P<spell>.+?) by (?P<attacker>.+?)(?:[.!](?:\s*\([^)]*\))?)?\s*$");
    let caps = by.captures(message)?;
    Some(Raw::Damage {
        attacker: text(&caps["attacker"]),
        target: text(&caps["target"]),
        amount: caps["amount"].parse().ok()?,
        category: Category::Dot,
        ability: Some(text(&caps["spell"])),
    })
}

fn ds(message: &str) -> Option<Raw> {
    let yours = regex_of!(r"(?i)^(?P<target>.+?) (?:is|are) [A-Za-z]+ by YOUR (?P<effect>.+?) for (?P<amount>\d+) points? of non-melee damage(?: \([^)]*\))?(?:[.!](?:\s*\([^)]*\))?)?\s*$");
    if let Some(caps) = yours.captures(message) {
        return Some(Raw::Damage {
            attacker: "You".to_string(),
            target: text(&caps["target"]),
            amount: caps["amount"].parse().ok()?,
            category: Category::Ds,
            ability: Some(text(&caps["effect"])),
        });
    }
    let owned = regex_of!(r"(?i)^(?P<target>.+?) (?:is|are) [A-Za-z]+ by (?P<attacker>.+?)['`]s (?P<effect>.+?) for (?P<amount>\d+) points? of non-melee damage(?: \([^)]*\))?(?:[.!](?:\s*\([^)]*\))?)?\s*$");
    let caps = owned.captures(message)?;
    Some(Raw::Damage {
        attacker: text(&caps["attacker"]),
        target: text(&caps["target"]),
        amount: caps["amount"].parse().ok()?,
        category: Category::Ds,
        ability: Some(text(&caps["effect"])),
    })
}

fn melee(message: &str) -> Option<Raw> {
    let re = regex_of!(&format!(
        r"(?i)^(?P<attacker>.+?) (?P<verb>{VERBS}) (?P<target>.+?) for (?P<amount>\d+) points? of damage(?: \((?P<paren>[^)]*)\))?(?:[.!](?:\s*\((?P<tail>[^)]*)\))?)?\s*$"
    ));
    let caps = re.captures(message)?;
    let verb = caps["verb"].to_ascii_lowercase();
    let category = if verb == "shoot" || verb == "shoots" {
        Category::Bow
    } else {
        Category::Melee
    };
    let riposte = [&caps.name("paren"), &caps.name("tail")].into_iter().flatten().any(|note| {
        note.as_str().to_ascii_lowercase().contains("riposte")
    });
    let ability = if category == Category::Melee && riposte {
        Some("反擊".to_string())
    } else {
        melee_skill(&verb).map(str::to_string)
    };
    Some(Raw::Damage {
        attacker: text(&caps["attacker"]),
        target: text(&caps["target"]),
        amount: caps["amount"].parse().ok()?,
        category,
        ability,
    })
}

fn attempt(message: &str) -> Option<Raw> {
    let you = regex_of!(&format!(
        r"(?i)^You try to (?:{VERBS}) (?P<target>.+?), but .+$"
    ));
    if let Some(caps) = you.captures(message) {
        return Some(Raw::Attempt {
            attacker: "You".to_string(),
            target: text(&caps["target"]),
        });
    }
    let other = regex_of!(&format!(
        r"(?i)^(?P<attacker>.+?) tries to (?:{VERBS}) (?P<target>.+?), but .+$"
    ));
    let caps = other.captures(message)?;
    Some(Raw::Attempt {
        attacker: text(&caps["attacker"]),
        target: text(&caps["target"]),
    })
}

fn melee_skill(verb: &str) -> Option<&'static str> {
    match verb {
        "kick" | "kicks" => Some("Kick"),
        "bash" | "bashes" => Some("Bash"),
        "cleave" | "cleaves" => Some("Cleave"),
        "frenzy" | "frenzies" | "frenzy on" | "frenzies on" => Some("Frenzy"),
        "backstab" | "backstabs" => Some("Backstab"),
        "slam" | "slams" => Some("Slam"),
        "smite" | "smites" => Some("Smite"),
        "reave" | "reaves" => Some("Reave"),
        "flying kick" | "flying kicks" => Some("Flying Kick"),
        "round kick" | "round kicks" => Some("Round Kick"),
        "dragon punch" | "dragon punches" => Some("Dragon Punch"),
        "eagle strike" | "eagle strikes" => Some("Eagle Strike"),
        "strike" | "strikes" => Some("Strike"),
        "tiger claw" | "tiger claws" => Some("Tiger Claw"),
        "tail rake" | "tail rakes" => Some("Tail Rake"),
        _ => None,
    }
}

fn text(value: &str) -> String {
    value.trim().trim_end_matches(['.', '!', ',']).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn my_leader_is_names_the_owner() {
        let raw = parse_message("Xabober says, 'My leader is Mirel.'").unwrap();
        assert_eq!(raw, Raw::Owner { pet: "Xabober".into(), owner: "Mirel".into() });
        assert_eq!(possessive_owner("Mirel`s warder").as_deref(), Some("Mirel"));
        assert_eq!(possessive_owner("Mirel's pet").as_deref(), Some("Mirel"));
        assert_eq!(possessive_owner("a sarcophagus sentry pet"), None);
        assert_eq!(possessive_owner("Lord Bob`s pet"), None);
    }

    #[test]
    fn shoot_is_bow_and_other_verbs_are_melee() {
        let bow = parse_message("You shoot a bat for 40 points of damage.").unwrap();
        assert!(matches!(bow, Raw::Damage { category: Category::Bow, amount: 40, .. }));
        let shoots = parse_message("Odessa shoots a bat for 3 point of damage.").unwrap();
        assert!(matches!(shoots, Raw::Damage { category: Category::Bow, amount: 3, .. }));
        let slash = parse_message("Brakka slashes a bat for 12 points of damage.").unwrap();
        assert!(matches!(slash, Raw::Damage { category: Category::Melee, amount: 12, ability: None, .. }));
    }

    #[test]
    fn hitting_yourself_is_not_damage() {
        for line in [
            "You hit yourself for 120 points of unresistable damage by Cannibalization I.",
            "You hit yourself for 340 points of unresistable damage by Cannibalize V.",
            "You hit yourself for 50 points of magic damage by Vampiric Embrace V.",
            "You hit yourself for 15 points of unresistable damage by Improved Ranger Gate.",
            "Durnok hits himself for 120 points of unresistable damage by Cannibalize V.",
        ] {
            assert_eq!(parse_message(line), None, "{line}");
        }
        assert!(parse_message("You hit a bat for 50 points of fire damage by Burst of Flame.").is_some());
    }

    #[test]
    fn spell_dot_and_shield_keep_names() {
        let spell = parse_message("You hit a bat for 50 points of fire damage by Burst of Flame.").unwrap();
        match spell {
            Raw::Damage { category: Category::Spell, amount: 50, ability: Some(name), .. } => {
                assert_eq!(name, "Burst of Flame");
            }
            other => panic!("{other:?}"),
        }
        let dot = parse_message("a bat has taken 12 damage from your Snare.").unwrap();
        match dot {
            Raw::Damage { category: Category::Dot, amount: 12, attacker, ability: Some(name), .. } => {
                assert_eq!(attacker, "You");
                assert_eq!(name, "Snare");
            }
            other => panic!("{other:?}"),
        }
        let dot_by = parse_message("a bat has taken 9 damage from Snare by Odessa.").unwrap();
        match dot_by {
            Raw::Damage { category: Category::Dot, attacker, ability: Some(name), .. } => {
                assert_eq!(attacker, "Odessa");
                assert_eq!(name, "Snare");
            }
            other => panic!("{other:?}"),
        }
        let ds = parse_message("a bat is pierced by YOUR thorns for 24 points of non-melee damage.").unwrap();
        match ds {
            Raw::Damage { category: Category::Ds, amount: 24, attacker, ability: Some(name), .. } => {
                assert_eq!(attacker, "You");
                assert_eq!(name, "thorns");
            }
            other => panic!("{other:?}"),
        }
        let ds_own = parse_message("a bat is burned by Hestra's flames for 18 points of non-melee damage.").unwrap();
        match ds_own {
            Raw::Damage { category: Category::Ds, attacker, ability: Some(name), .. } => {
                assert_eq!(attacker, "Hestra");
                assert_eq!(name, "flames");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn misses_are_swings_without_damage() {
        let miss = parse_message("You try to shoot a bat, but miss!").unwrap();
        match miss {
            Raw::Attempt { attacker, target } => {
                assert_eq!(attacker, "You");
                assert_eq!(target, "a bat");
            }
            other => panic!("{other:?}"),
        }
        let dodge = parse_message("Grandmaster R`tal tries to punch YOU, but YOU dodge!").unwrap();
        match dodge {
            Raw::Attempt { attacker, target } => {
                assert_eq!(attacker, "Grandmaster R`tal");
                assert_eq!(target, "YOU");
            }
            other => panic!("{other:?}"),
        }
        let aura = parse_message("Grandmaster R`tal tries to punch YOU, but YOU are INVULNERABLE! (Riposte)").unwrap();
        assert!(matches!(aura, Raw::Attempt { target, .. } if target == "YOU"));
        let frenzy = parse_message("You try to frenzy on Grandmaster R`tal, but Grandmaster R`tal dodges!").unwrap();
        match frenzy {
            Raw::Attempt { attacker, target } => {
                assert_eq!(attacker, "You");
                assert_eq!(target, "Grandmaster R`tal");
            }
            other => panic!("{other:?}"),
        }
        let absorb = parse_message("You try to kick a sarcophagus sentry, but a sarcophagus sentry's magical skin absorbs the blow! (Riposte)").unwrap();
        assert!(matches!(absorb, Raw::Attempt { target, .. } if target == "a sarcophagus sentry"));
        assert!(parse_message("You say, 'hello'").is_none());
        assert!(parse_message("You can't attack while invulnerable!").is_none());
    }

    #[test]
    fn heal_splits_amount_and_overheal() {
        let heal = parse_message("Brakka healed You over time for 10 (25) hit points by Regeneration.").unwrap();
        match heal {
            Raw::Heal { healer, target, amount, overheal, spell } => {
                assert_eq!(healer, "Brakka");
                assert_eq!(target, "You");
                assert_eq!(amount, 10);
                assert_eq!(overheal, 15);
                assert_eq!(spell, "Regeneration");
            }
            other => panic!("{other:?}"),
        }
        let plain = parse_message("Brakka healed a bat for 8 hit points by Heal.").unwrap();
        assert!(matches!(plain, Raw::Heal { amount: 8, overheal: 0, .. }));
    }

    #[test]
    fn master_charm_and_slain() {
        let master = parse_message("a wolf told you, 'Attacking a bat Master.'").unwrap();
        assert!(matches!(master, Raw::Master { pet } if pet == "a wolf"));
        assert!(matches!(
            parse_message("Your charm spell on a wolf wears off.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a wolf"
        ));
        assert!(matches!(
            parse_message("Your charm spell on a wolf has worn off!").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a wolf"
        ));
        assert!(matches!(
            parse_message("Your charm spell has worn off of a wolf.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a wolf"
        ));
        assert!(matches!(
            parse_message("a wolf is no longer charmed.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a wolf"
        ));
        assert!(matches!(
            parse_message("a wolf are no longer charmed.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a wolf"
        ));
        assert!(matches!(
            parse_message("Your charm spell wears off.").unwrap(),
            Raw::CharmOff { pet: None }
        ));
        assert!(matches!(
            parse_message("Your charm spell has worn off.").unwrap(),
            Raw::CharmOff { pet: None }
        ));
        assert!(matches!(
            parse_message("Your Allure V spell has worn off of a Champion of Innoruuk.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a Champion of Innoruuk"
        ));
        assert!(matches!(
            parse_message("You have slain a bat!").unwrap(),
            Raw::Slain { target } if target == "a bat"
        ));
        assert!(matches!(
            parse_message("A bat has been slain by Odessa!").unwrap(),
            Raw::Slain { target } if target == "A bat"
        ));
        assert!(parse_message("You have been slain by a bat!").is_none());
    }

    #[test]
    fn charm_cast_landing_and_wear_off() {
        match parse_message("You begin casting Allure of the Wild.").unwrap() {
            Raw::CastBegin { spell } => assert_eq!(spell, "Allure of the Wild"),
            other => panic!("{other:?}"),
        }
        match parse_message("You begin singing Solon's Song of the Sirens.").unwrap() {
            Raw::CastBegin { spell } => assert_eq!(spell, "Solon's Song of the Sirens"),
            other => panic!("{other:?}"),
        }
        assert!(parse_message("Odessa begins casting Allure X.").is_none());
        match parse_message("Your Allure of the Wild spell fizzles!").unwrap() {
            Raw::CastFail { spell } => assert_eq!(spell, "Allure of the Wild"),
            other => panic!("{other:?}"),
        }
        match parse_message("Your Allure X spell is interrupted.").unwrap() {
            Raw::CastFail { spell } => assert_eq!(spell, "Allure X"),
            other => panic!("{other:?}"),
        }
        match parse_message("a stonesnake blinks.").unwrap() {
            Raw::CharmLand { target } => assert_eq!(target, "a stonesnake"),
            other => panic!("{other:?}"),
        }
        match parse_message("an elite dragoon has been charmed.").unwrap() {
            Raw::CharmLand { target } => assert_eq!(target, "an elite dragoon"),
            other => panic!("{other:?}"),
        }
        match parse_message("a skeleton moans.").unwrap() {
            Raw::CharmLand { target } => assert_eq!(target, "a skeleton"),
            other => panic!("{other:?}"),
        }
        assert!(parse_message("You blinks.").is_none());
        assert!(matches!(
            parse_message("Your Allure of the Wild spell has worn off of a stonesnake.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "a stonesnake"
        ));
        assert!(matches!(
            parse_message("Your Allure X spell has worn off of an elite dragoon.").unwrap(),
            Raw::CharmOff { pet: Some(pet) } if pet == "an elite dragoon"
        ));
        assert!(parse_message("Your Mesmerization spell has worn off of a stonesnake.").is_none());
        assert!(parse_message("Your Harmony of Nature spell has worn off of Bzzazzt.").is_none());
        assert!(parse_message("Your Scorching Arrow spell has worn off of Bzzazzt.").is_none());
        assert!(parse_message("Your Allure of Death spell has worn off of a skeleton.").is_none());
    }

    #[test]
    fn charm_roster_keeps_charms_and_drops_the_two_lookalikes() {
        assert!(charm_spell("Charm"));
        assert!(charm_spell("Charm Animals"));
        assert!(charm_spell("Dragon Charm"));
        assert!(!charm_spell("Naki's Charm of Pernicity"));
        assert!(charm_spell("Allure"));
        assert!(charm_spell("Allure X"));
        assert!(charm_spell("Allure of the Wild"));
        assert!(charm_spell("Allure of the Wild Rk. II"));
        assert!(!charm_spell("Allure of Death"));
        assert!(!charm_spell("Allure of Death Rk. II"));
        assert!(charm_spell("Dominate Undead"));
        assert!(charm_spell("Befriend Animal"));
        assert!(charm_spell("Beguile Animals"));
        assert!(charm_spell("Tunare's Request"));
        assert!(charm_spell("Tunare`s Request"));
        assert!(charm_spell("Solon's Song of the Sirens"));
        assert!(!charm_spell("Mesmerization"));
        assert!(!charm_spell("Harmony of Nature"));
        assert!(!charm_spell("Scorching Arrow"));
        assert!(!charm_spell("Complete Heal"));
    }

    #[test]
    fn summon_roster_is_combat_pets_only() {
        assert!(summon_spell("Malignant Dead"));
        assert!(summon_spell("Malignant Dead Rk. II"));
        assert!(summon_spell("malignant dead rk. ii"));
        assert!(summon_spell("Summon Dead"));
        assert!(summon_spell("Invoke Death VIII"));
        assert!(summon_spell("Summoning: Earth"));
        assert!(summon_spell("Greater Summoning: Water Rk. II"));
        assert!(summon_spell("Pendril's Animation"));
        assert!(summon_spell("Spirit of Bih`li"));
        assert!(!summon_spell("Summon Horse"));
        assert!(!summon_spell("Summon Corpse"));
        assert!(!summon_spell("Summon Drink"));
        assert!(!summon_spell("Summon Food"));
        assert!(!summon_spell("Summon Bandages"));
        assert!(!summon_spell("Summon Remains"));
        assert!(!summon_spell("Call of the Hero"));
        assert!(!summon_spell("Tiny Companion"));
        assert!(!summon_spell("Spirit of Wolf"));
        assert!(!summon_spell("Spirit of the Howler"));
        assert!(!summon_spell("Augment Death"));
    }

    #[test]
    fn mote_loot_uses_spell_points_and_major_is_sixteen() {
        let loot = |grade: &str| {
            let name = if grade.is_empty() {
                "a Mote of Potential".to_string()
            } else {
                format!("a Mote of {grade} Potential")
            };
            parse_message(&format!(
                "You looted {name} from Innoruuk, the Prince of Hate's corpse and stored it in your currency"
            ))
            .unwrap()
        };
        assert!(matches!(loot(""), Raw::Loot { points: 8, count: 1, mote: Some(rank), .. } if rank == "Potential"));
        assert!(matches!(loot("Infinitesimal"), Raw::Loot { points: 1, count: 1, .. }));
        assert!(matches!(loot("Minor"), Raw::Loot { points: 2, count: 1, .. }));
        assert!(matches!(loot("Lesser"), Raw::Loot { points: 4, count: 1, .. }));
        assert!(matches!(loot("Major"), Raw::Loot { points: 16, count: 1, mote: Some(rank), .. } if rank == "Major"));
        assert!(matches!(loot("Greater"), Raw::Loot { points: 32, count: 1, .. }));
        assert!(matches!(loot("Superior"), Raw::Loot { points: 64, count: 1, .. }));
        assert!(matches!(loot("Grand"), Raw::Loot { points: 128, count: 1, .. }));
        assert!(matches!(loot("Ascendant"), Raw::Loot { points: 256, count: 1, .. }));
        assert!(matches!(loot("Infinite"), Raw::Loot { points: 512, count: 1, .. }));
        assert!(parse_message(
            "Grumble tells General:1, 'LFM 1 Puller for D4 PoH Motes PST'"
        )
        .is_none());
    }

    #[test]
    fn fragment_loot_is_twice_the_same_rank() {
        match parse_message(
            "You looted a Fragment of Major Potential from Master Yael's corpse and stored it in your currency",
        )
        .unwrap()
        {
            Raw::Loot { name, count, points, mote, fragment } => {
                assert_eq!(name, "Fragment of Major Potential");
                assert_eq!(count, 1);
                assert_eq!(points, 32);
                assert_eq!(mote.as_deref(), Some("Major"));
                assert!(fragment);
            }
            other => panic!("{other:?}"),
        }
        match parse_message(
            "You looted 4 Fragment of Major Potential from Reward Chest and stored it in your currency",
        )
        .unwrap()
        {
            Raw::Loot { count, points, mote, .. } => {
                assert_eq!(count, 4);
                assert_eq!(points, 128);
                assert_eq!(mote.as_deref(), Some("Major"));
            }
            other => panic!("{other:?}"),
        }
        match parse_message(
            "You looted a Fragment of Potential from a bat's corpse and stored it in your currency",
        )
        .unwrap()
        {
            Raw::Loot { points, mote, .. } => {
                assert_eq!(points, 16);
                assert_eq!(mote.as_deref(), Some("Potential"));
            }
            other => panic!("{other:?}"),
        }
        match parse_message(
            "You looted a Fragment of Infinitesimal Potential from Eye of Veeshan's corpse and stored it in your currency",
        )
        .unwrap()
        {
            Raw::Loot { points, mote, .. } => {
                assert_eq!(points, 2);
                assert_eq!(mote.as_deref(), Some("Infinitesimal"));
            }
            other => panic!("{other:?}"),
        }
        match parse_message(
            "You looted a Mote of Major Potential from a spite golem's corpse and stored it in your currency",
        )
        .unwrap()
        {
            Raw::Loot { points: 16, mote: Some(rank), .. } => assert_eq!(rank, "Major"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn self_loot_counts_a_stack_and_ignores_someone_else() {
        match parse_message("You looted 10 Mote of Major Potential from Reward Chest and stored it in your currency").unwrap() {
            Raw::Loot { name, count, points, mote, fragment } => {
                assert_eq!(name, "Mote of Major Potential");
                assert_eq!(count, 10);
                assert_eq!(points, 160);
                assert_eq!(mote.as_deref(), Some("Major"));
                assert!(!fragment);
            }
            other => panic!("{other:?}"),
        }
        match parse_message("You looted 2 Crystallized Sulfur from Cleric of Innoruuk's corpse and stored it in your tradeskill depot").unwrap() {
            Raw::Loot { name, count, points, mote, fragment } => {
                assert_eq!(name, "Crystallized Sulfur");
                assert_eq!(count, 2);
                assert_eq!(points, 0);
                assert!(mote.is_none());
                assert!(!fragment);
            }
            other => panic!("{other:?}"),
        }
        match parse_message("You looted a Staff of the Earthcrafter +3 from Cazic-Thule's corpse and sold it for 35 platinum, 7 gold, 1 silver and 4 copper.").unwrap() {
            Raw::Loot { name, count, points, .. } => {
                assert_eq!(name, "Staff of the Earthcrafter +3");
                assert_eq!(count, 1);
                assert_eq!(points, 0);
            }
            other => panic!("{other:?}"),
        }
        match parse_message("--You have looted an Engineer's Ring +4 from Innoruuk, the Prince of Hate's corpse.--").unwrap() {
            Raw::Loot { name, count, .. } => {
                assert_eq!(name, "Engineer's Ring +4");
                assert_eq!(count, 1);
            }
            other => panic!("{other:?}"),
        }
        match parse_message("You looted a Shield of Rainbow Hues +3 from Cazic-Thule's corpse to create a Shield of Rainbow Hues +4").unwrap() {
            Raw::Loot { name, count, .. } => {
                assert_eq!(name, "Shield of Rainbow Hues +3");
                assert_eq!(count, 1);
            }
            other => panic!("{other:?}"),
        }
        match parse_message("You looted a Gold Ring +4 from a skeletal monk's corpse and stored it in your Dragon Hoard").unwrap() {
            Raw::Loot { name, .. } => assert_eq!(name, "Gold Ring +4"),
            other => panic!("{other:?}"),
        }
        assert!(parse_message("You have been summoned!").is_none());
        assert!(parse_message("Odessa has looted a Snake Scales.").is_none());
    }

    #[test]
    fn pet_says_and_a_killerless_death_name_the_pet() {
        assert!(matches!(
            parse_message("An abhorrent says, 'Sorry, Master... calming down.'").unwrap(),
            Raw::Master { pet } if pet == "An abhorrent"
        ));
        assert!(matches!(
            parse_message("An abhorrent says, 'Now holding, Master.  I will not start attacks until ordered.'").unwrap(),
            Raw::Master { pet } if pet == "An abhorrent"
        ));
        assert!(matches!(
            parse_message("An abhorrent says, 'Now holding, Master.  I will not start new attacks until ordered.'").unwrap(),
            Raw::Master { pet } if pet == "An abhorrent"
        ));
        assert!(matches!(
            parse_message("Gonn told you, 'I am unable to wake Bzzazzt, Master.'").unwrap(),
            Raw::Master { pet } if pet == "Gonn"
        ));
        assert!(matches!(
            parse_message("A Pickclaw Fleshburner died.").unwrap(),
            Raw::Slain { target } if target == "A Pickclaw Fleshburner"
        ));
        assert!(parse_message("You died.").is_none());
        assert!(parse_message("Xonekn says, 'As you wish, oh great one.'").is_none());
        assert!(parse_message("High Priest M`kari says, 'None shall defile the realm of our master!'").is_none());
        assert!(parse_message("Taunting attackers as normal, Master.").is_none());
        assert!(parse_message("You have been summoned!").is_none());
    }

    #[test]
    fn group_sentences_name_who_joined_and_who_left() {
        assert!(matches!(
            parse_message("Lissa invites you to join a group.").unwrap(),
            Raw::Group(Group::Invite { name }) if name == "Lissa"
        ));
        assert!(matches!(
            parse_message("You notify Lissa that you agree to join the group.").unwrap(),
            Raw::Group(Group::Agree { name }) if name == "Lissa"
        ));
        assert!(matches!(
            parse_message("You have joined the group.").unwrap(),
            Raw::Group(Group::Joined)
        ));
        assert!(matches!(
            parse_message("Quillon has joined the group.").unwrap(),
            Raw::Group(Group::Member { name }) if name == "Quillon"
        ));
        assert!(matches!(
            parse_message("Corvin is now the leader of your group.").unwrap(),
            Raw::Group(Group::Member { name }) if name == "Corvin"
        ));
        assert!(matches!(
            parse_message("Mirel has left the group.").unwrap(),
            Raw::Group(Group::Leave { name }) if name == "Mirel"
        ));
        assert!(matches!(
            parse_message("You have left the group.").unwrap(),
            Raw::Group(Group::Ended)
        ));
        assert!(matches!(
            parse_message("Your group has been disbanded.").unwrap(),
            Raw::Group(Group::Ended)
        ));
    }

    #[test]
    fn bow_critical_after_period_counts() {
        let bow = parse_message("You shoot a bat for 40 points of damage. (Critical)").unwrap();
        match bow {
            Raw::Damage {
                category: Category::Bow,
                amount: 40,
                target,
                ability: None,
                ..
            } => assert_eq!(target, "a bat"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn melee_critical_after_period_counts() {
        let melee = parse_message("Odessa crushes a goblin for 220 points of damage. (Critical)").unwrap();
        match melee {
            Raw::Damage {
                category: Category::Melee,
                amount: 220,
                target,
                ability: None,
                ..
            } => assert_eq!(target, "a goblin"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn damage_shield_critical_after_period_keeps_effect_name() {
        let ds = parse_message(
            "a bat is pierced by YOUR thorns for 24 points of non-melee damage. (Critical)",
        )
        .unwrap();
        match ds {
            Raw::Damage {
                category: Category::Ds,
                amount: 24,
                attacker,
                ability: Some(name),
                ..
            } => {
                assert_eq!(attacker, "You");
                assert_eq!(name, "thorns");
            }
            other => panic!("{other:?}"),
        }
        let owned = parse_message(
            "a bat is burned by Hestra's flames for 18 points of non-melee damage. (Critical)",
        )
        .unwrap();
        match owned {
            Raw::Damage {
                category: Category::Ds,
                amount: 18,
                attacker,
                ability: Some(name),
                ..
            } => {
                assert_eq!(attacker, "Hestra");
                assert_eq!(name, "flames");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn spell_critical_after_period_keeps_ability() {
        let spell = parse_message(
            "You hit a bat for 20 points of fire damage by Smiting Strike. (Critical)",
        )
        .unwrap();
        match spell {
            Raw::Damage {
                category: Category::Spell,
                amount: 20,
                ability: Some(name),
                ..
            } => assert_eq!(name, "Smiting Strike"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn dot_critical_after_period_keeps_spell_and_attacker() {
        let dot = parse_message("a bat has taken 9 damage from Snare by Brakka. (Critical)").unwrap();
        match dot {
            Raw::Damage {
                category: Category::Dot,
                amount: 9,
                attacker,
                ability: Some(name),
                ..
            } => {
                assert_eq!(name, "Snare");
                assert_eq!(attacker, "Brakka");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn your_dot_critical_after_period_keeps_spell() {
        let yours = parse_message("a bat has taken 12 damage from your Snare. (Critical)").unwrap();
        match yours {
            Raw::Damage {
                category: Category::Dot,
                amount: 12,
                attacker,
                ability: Some(name),
                ..
            } => {
                assert_eq!(attacker, "You");
                assert_eq!(name, "Snare");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn heal_critical_after_period_keeps_spell() {
        let heal = parse_message(
            "Brakka healed You over time for 10 (25) hit points by Regeneration. (Critical)",
        )
        .unwrap();
        match heal {
            Raw::Heal { amount, overheal, spell, .. } => {
                assert_eq!(amount, 10);
                assert_eq!(overheal, 15);
                assert_eq!(spell, "Regeneration");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn frenzy_on_is_melee_and_the_target_is_the_mob() {
        let hit = parse_message("You frenzy on a wan ghoul knight for 43 points of damage.").unwrap();
        match hit {
            Raw::Damage {
                category: Category::Melee,
                amount: 43,
                target,
                ability: Some(name),
                ..
            } => {
                assert_eq!(target, "a wan ghoul knight");
                assert_eq!(name, "Frenzy");
            }
            other => panic!("{other:?}"),
        }
        let third = parse_message("Lissa frenzies on Cazic-Thule for 447 points of damage. (Critical)").unwrap();
        match third {
            Raw::Damage {
                category: Category::Melee,
                amount: 447,
                target,
                ability: Some(name),
                ..
            } => {
                assert_eq!(target, "Cazic-Thule");
                assert_eq!(name, "Frenzy");
            }
            other => panic!("{other:?}"),
        }
        let bare = parse_message("You frenzy a bat for 11 points of damage.").unwrap();
        match bare {
            Raw::Damage {
                category: Category::Melee,
                amount: 11,
                target,
                ability: Some(name),
                ..
            } => {
                assert_eq!(target, "a bat");
                assert_eq!(name, "Frenzy");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn combat_skill_verbs_keep_a_name_and_weapon_swings_do_not() {
        let cases = [
            ("You kick a bat for 8 points of damage.", "Kick"),
            ("Odessa kicks a bat for 8 points of damage.", "Kick"),
            ("You bash a bat for 9 points of damage.", "Bash"),
            ("You cleave a bat for 21 points of damage.", "Cleave"),
            ("You frenzy on a bat for 43 points of damage.", "Frenzy"),
            ("Odessa frenzies a bat for 15 points of damage.", "Frenzy"),
            ("You backstab a bat for 80 points of damage.", "Backstab"),
            ("You slam a bat for 7 points of damage.", "Slam"),
            ("You smite a bat for 18 points of damage.", "Smite"),
            ("You reave a bat for 16 points of damage.", "Reave"),
            ("You flying kick a bat for 50 points of damage.", "Flying Kick"),
            ("Brakka flying kicks a bat for 50 points of damage.", "Flying Kick"),
            ("You round kick a bat for 12 points of damage.", "Round Kick"),
            ("You dragon punch a bat for 30 points of damage.", "Dragon Punch"),
            ("You eagle strike a bat for 22 points of damage.", "Eagle Strike"),
            ("Brakka eagle strikes a bat for 22 points of damage.", "Eagle Strike"),
            ("You strike a bat for 14 points of damage.", "Strike"),
            ("Brakka strikes a bat for 14 points of damage.", "Strike"),
            ("You strike a bat for 40 points of damage. (Critical)", "Strike"),
            ("You tiger claw a bat for 14 points of damage.", "Tiger Claw"),
            ("You tail rake a bat for 28 points of damage.", "Tail Rake"),
        ];
        for (message, skill) in cases {
            match parse_message(message) {
                Some(Raw::Damage {
                    category: Category::Melee,
                    ability: Some(name),
                    ..
                }) => assert_eq!(name, skill, "{message}"),
                other => panic!("{message} -> {other:?}"),
            }
        }
        let plain = parse_message("You slash a bat for 12 points of damage.").unwrap();
        assert!(matches!(plain, Raw::Damage { ability: None, .. }));
        let rampage = parse_message("You slash a bat for 12 points of damage. (Rampage)").unwrap();
        assert!(matches!(rampage, Raw::Damage { category: Category::Melee, ability: None, .. }));
    }

    #[test]
    fn a_riposte_tag_names_the_melee_hit() {
        let hit = parse_message("You slash a sarcophagus sentry for 33 points of damage. (Riposte)").unwrap();
        match hit {
            Raw::Damage { category: Category::Melee, amount: 33, ability: Some(name), .. } => {
                assert_eq!(name, "反擊");
            }
            other => panic!("{other:?}"),
        }
        let crit = parse_message("You slash a bat for 137 points of damage. (Riposte Critical)").unwrap();
        assert!(matches!(crit, Raw::Damage { ability: Some(name), .. } if name == "反擊"));
        let before = parse_message("You slash a bat for 20 points of damage (Riposte).").unwrap();
        assert!(matches!(before, Raw::Damage { ability: Some(name), .. } if name == "反擊"));
        let kick = parse_message("You kick a bat for 8 points of damage. (Riposte)").unwrap();
        assert!(matches!(kick, Raw::Damage { ability: Some(name), .. } if name == "反擊"));
    }

    #[test]
    fn parenthetical_before_the_period_stays_outside_the_name() {
        let spell = parse_message(
            "You hit a bat for 20 points of fire damage by Smiting Strike (Critical).",
        )
        .unwrap();
        match spell {
            Raw::Damage {
                category: Category::Spell,
                ability: Some(name),
                ..
            } => assert_eq!(name, "Smiting Strike"),
            other => panic!("{other:?}"),
        }
        let bow = parse_message("You shoot a bat for 40 points of damage (Critical).").unwrap();
        match bow {
            Raw::Damage {
                category: Category::Bow,
                amount: 40,
                target,
                ability: None,
                ..
            } => assert_eq!(target, "a bat"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn zone_entry_keeps_the_map_name() {
        let sky = parse_message("You have entered The Plane of Sky.").unwrap();
        assert!(matches!(sky, Raw::Zone { name } if name == "The Plane of Sky"));
        let refined = parse_message("You have entered The Plane of Fear 4 (Refined).").unwrap();
        assert!(matches!(refined, Raw::Zone { name } if name == "The Plane of Fear 4 (Refined)"));
        assert!(parse_message("You have entered an area where levitation effects do not function.").is_none());
        assert!(parse_message("LOADING, PLEASE WAIT...").is_none());
    }

    #[test]
    fn creating_an_instance_keeps_the_player_and_the_id() {
        let made = parse_message("Player Rowan creating instance The Plane of Fear 3876.").unwrap();
        assert!(matches!(made, Raw::Instance { player, id } if player == "Rowan" && id == 3876));
        let ruins = parse_message("Player Rowan creating instance The Ruins of Old Paineel 3402.").unwrap();
        assert!(matches!(ruins, Raw::Instance { player, id } if player == "Rowan" && id == 3402));
        assert!(parse_message("The Plane of Fear is now available to you.").is_none());
    }
}
