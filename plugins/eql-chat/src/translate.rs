use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Game chat into Taiwan Traditional Chinese.
    ToChinese,
    /// What the user typed into English game chat.
    ToEnglish,
}

/// One reply from a chat model. `shots` are earlier user/assistant turns that show the style.
/// The real engine talks to a local llama-server; tests use a fake.
pub trait Engine: Send + Sync {
    fn complete(&self, system: &str, shots: &[(&str, &str)], user: &str) -> Result<String, String>;
}

/// Terms the Chinese reply leaves exactly as typed. The user reads them fine.
pub const KEEP_TERMS: &str = "inc, pull, puller, add, adds, mez, root, snare, slow, rez, CH, OOM, med, medding, AE, AoE, DoT, \
buff, rebuff, aggro, tank, MT, camp, named, names, PH, spawn, LFG, LFM, PST, brb, afk, ty, thx, np, gj, omw, grats, gratz, \
ding, zone in, CR, corpse run, bind, port, KS, mob, loot, and zone short names like PoH, PoS, PoF";

/// Only so the model reads the line right. Written in English: in Chinese the model copies them into the reply.
pub const MEANINGS: &str = "inc = monsters coming at the group; mez = crowd-control sleep on a monster; root = hold in place; \
snare = slow its run; slow = lower its attack speed; rez = resurrect; CH = Complete Heal (a cleric heal); OOM = out of mana; \
med = sit to regain mana; named / names = a rare boss monster with a proper name, not a player (\"names up\" = the named spawned); \
PH = placeholder, the common monster whose spawn can become the named; add = an extra monster joining the fight; \
LFG = looking for group; LFM = looking for more players; PST = send me a tell; brb = be right back; omw = on my way; \
ding = leveled up; CR = corpse run, going back for your corpse; KS = kill steal; port = teleport; bind = respawn point";

/// Class names stay in English as well.
pub const CLASSES: &str = "warrior, cleric, paladin, ranger, shadowknight, SK, druid, monk, bard, rogue, shaman, \
necromancer, necro, wizard, wiz, magician, mage, enchanter, chanter, beastlord, BST";

/// Style examples sent as earlier turns. None of them is a line the tests or the sample translate.
pub const SHOTS_TO_CHINESE: [(&str, &str); 6] = [
    ("inc 3, root the runner", "inc 三隻，root 那隻會跑的"),
    ("LFM tank for the named camp, PST", "LFM 缺坦，要守 named，PST"),
    ("OOM, need a med break", "OOM 了，讓我 med 一下"),
    ("named is up, cleric get ready to CH the tank", "named 出來了，cleric 準備給坦 CH"),
    ("omw, 2 min", "omw，兩分鐘"),
    ("grats on the ding! afk 5 for dinner", "恭喜 ding！afk 五分鐘去吃晚餐"),
];

pub const SHOTS_TO_ENGLISH: [(&str, &str); 4] = [
    ("怪來了，三隻", "inc 3"),
    ("我沒魔了，等我一下", "OOM, need a sec"),
    ("謝謝你幫我復活", "ty for the rez"),
    ("我在路上，五分鐘到", "omw, 5 min"),
];

/// What the model is told about one line: where it was said, by whom, and what came just before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    /// `guild` or `group`.
    pub channel: &'static str,
    pub speaker: String,
    /// Earlier lines on the same channel, oldest first, as `Name: text`.
    pub recent: Vec<String>,
}

fn channel_words(channel: &str) -> &'static str {
    if channel == "group" {
        "group (party) chat"
    } else {
        "guild chat"
    }
}

pub fn system_prompt(direction: Direction, context: &Context) -> String {
    let channel = channel_words(context.channel);
    let mut prompt = match direction {
        Direction::ToChinese => format!(
            "You translate EverQuest {channel} lines into Taiwan Traditional Chinese (台灣繁體中文, 正體字, never 簡體字).\n\
             Players are gamers who read English game slang fine. Leave every game term, abbreviation, class, player name, \
             monster name, zone name and number exactly as typed, in English. Translate only the ordinary words around them \
             into natural, casual Taiwanese Chinese.\n\
             Game terms to leave as typed: {KEEP_TERMS}.\n\
             Classes to leave as typed: {CLASSES}.\n\
             Meanings, only so you understand the line (never write these meanings in your reply): {MEANINGS}.\n"
        ),
        Direction::ToEnglish => format!(
            "You turn the user's Chinese into one short, casual English line for EverQuest {channel}.\n\
             Write it the way players type: brief, lowercase is fine, use common game shorthand where a player would.\n\
             Keep player names, item names, spell names, zone names and numbers exactly as written.\n\
             Shorthand players use: {MEANINGS}.\n"
        ),
    };
    if direction == Direction::ToChinese && !context.speaker.is_empty() {
        prompt.push_str(&format!("The line was said by {}.\n", context.speaker));
    }
    if !context.recent.is_empty() {
        prompt.push_str("Recent lines on this channel, oldest first. They are context only; do not translate them:\n");
        for line in &context.recent {
            prompt.push_str(line);
            prompt.push('\n');
        }
    }
    prompt.push_str(match direction {
        Direction::ToChinese => "Reply with the translated line only.",
        Direction::ToEnglish => "Reply with the English line only.",
    });
    prompt
}

pub fn shots(direction: Direction) -> &'static [(&'static str, &'static str)] {
    match direction {
        Direction::ToChinese => &SHOTS_TO_CHINESE,
        Direction::ToEnglish => &SHOTS_TO_ENGLISH,
    }
}

/// Simplified characters the model still slips in now and then, with their Traditional form.
/// Only characters that are never correct Traditional text.
const SIMPLIFIED: &str = "刚剛来來这這个個们們说說没沒为為么麼还還会會对對过過时時间間问問题題见見让讓给給开開关關头頭点點\
边邊长長发發现現经經样樣动動话話从從东東车車门門马馬杀殺战戰队隊级級装裝备備试試谢謝请請帮幫处處难難应應该該\
买買卖賣钱錢错錯坏壞热熱气氣术術宝寶务務线線网網号號区區实實体體欢歡够夠吗嗎击擊伤傷疗療尸屍讯訊远遠进進\
选選种種业業场場亲親这這";

pub fn to_traditional(text: &str) -> String {
    let table: Vec<char> = SIMPLIFIED.chars().collect();
    text.chars()
        .map(|ch| table.chunks(2).find(|pair| pair[0] == ch).map(|pair| pair[1]).unwrap_or(ch))
        .collect()
}

fn is_cjk(ch: char) -> bool {
    matches!(ch, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// Text that is only names, numbers, and shorthand reads the same in Chinese. The model is not asked.
pub fn needs_model(text: &str, direction: Direction) -> bool {
    match direction {
        Direction::ToChinese => text.chars().filter(|ch| ch.is_ascii_alphabetic()).count() >= 2,
        Direction::ToEnglish => text.chars().any(is_cjk),
    }
}

/// Small models sometimes answer in the source language, wrap the line in quotes, or add a label.
pub fn clean_reply(reply: &str, direction: Direction) -> Option<String> {
    let line = reply.trim().lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut line = line;
    for label in ["Translation:", "翻譯：", "譯文：", "English:"] {
        if let Some(rest) = line.strip_prefix(label) {
            line = rest.trim();
        }
    }
    let line = line.trim_matches(|ch| matches!(ch, '"' | '\'' | '「' | '」' | '“' | '”')).trim();
    if line.is_empty() {
        return None;
    }
    let ok = match direction {
        Direction::ToChinese => line.chars().any(is_cjk),
        Direction::ToEnglish => !line.chars().any(is_cjk),
    };
    if !ok {
        return None;
    }
    Some(match direction {
        Direction::ToChinese => to_traditional(line),
        Direction::ToEnglish => line.to_string(),
    })
}

/// Asks once, and once more if the first reply is in the wrong language.
/// A line made only of game terms (`OOM, medding`) may honestly come back unchanged; then the original stands.
pub fn translate(engine: &dyn Engine, text: &str, direction: Direction, context: &Context) -> Result<String, String> {
    if !needs_model(text, direction) {
        return Ok(text.to_string());
    }
    let system = system_prompt(direction, context);
    let mut echoed = false;
    for _ in 0..2 {
        let reply = engine.complete(&system, shots(direction), text)?;
        if let Some(line) = clean_reply(&reply, direction) {
            return Ok(line);
        }
        echoed |= direction == Direction::ToChinese && reply.trim().eq_ignore_ascii_case(text.trim());
    }
    if echoed {
        return Ok(text.to_string());
    }
    Err("模型沒有給出譯文".into())
}

/// Recent translations, so a repeated `inc` or `ty` is not asked twice.
pub struct Cache {
    cap: usize,
    order: VecDeque<(Direction, String)>,
    map: HashMap<(Direction, String), String>,
}

impl Cache {
    pub fn new(cap: usize) -> Self {
        Self { cap, order: VecDeque::new(), map: HashMap::new() }
    }

    pub fn get(&self, direction: Direction, text: &str) -> Option<&String> {
        self.map.get(&(direction, text.to_string()))
    }

    pub fn put(&mut self, direction: Direction, text: &str, translated: &str) {
        let key = (direction, text.to_string());
        if self.map.insert(key.clone(), translated.to_string()).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Answers from a script, then repeats the last answer. Records what it was asked.
    pub struct Scripted {
        pub replies: Mutex<VecDeque<Result<String, String>>>,
        pub asked: Mutex<Vec<(String, String)>>,
    }

    impl Scripted {
        pub fn new(replies: &[Result<&str, &str>]) -> Self {
            Self {
                replies: Mutex::new(
                    replies.iter().map(|r| r.map(str::to_string).map_err(str::to_string)).collect(),
                ),
                asked: Mutex::new(Vec::new()),
            }
        }
    }

    impl Engine for Scripted {
        fn complete(&self, system: &str, _shots: &[(&str, &str)], user: &str) -> Result<String, String> {
            self.asked.lock().unwrap().push((system.to_string(), user.to_string()));
            let mut replies = self.replies.lock().unwrap();
            if replies.len() > 1 {
                replies.pop_front().unwrap()
            } else {
                replies.front().cloned().unwrap_or_else(|| Err("no reply".into()))
            }
        }
    }

    pub fn ctx() -> Context {
        Context { channel: "guild", speaker: String::new(), recent: Vec::new() }
    }

    #[test]
    fn the_prompt_names_the_game_the_channel_the_speaker_and_the_recent_lines() {
        let context = Context {
            channel: "group",
            speaker: "Odessa".into(),
            recent: vec!["Mirel: pulling now".into(), "You: ok".into()],
        };
        let prompt = system_prompt(Direction::ToChinese, &context);
        assert!(prompt.contains("EverQuest group (party) chat"));
        assert!(prompt.contains("said by Odessa"));
        assert!(prompt.contains("never 簡體字"));
        assert!(prompt.contains("Game terms to leave as typed: inc,"));
        assert!(prompt.contains("cleric"));
        assert!(prompt.contains("named / names = a rare boss monster"));
        assert!(prompt.contains("never write these meanings"));
        let mirel = prompt.find("Mirel: pulling now").unwrap();
        assert!(mirel < prompt.find("You: ok").unwrap());
        assert!(prompt.contains("do not translate them"));
        let bare = system_prompt(Direction::ToEnglish, &ctx());
        assert!(bare.contains("EverQuest guild chat"));
        assert!(!bare.contains("Recent lines"));
        assert!(!bare.contains("said by"));
    }

    #[test]
    fn style_shots_never_overlap_the_sample_lines() {
        for (line, _) in SHOTS_TO_CHINESE {
            assert!(!line.contains("mez the caster") && !line.contains("ty for the rez"), "{line}");
        }
        assert!(SHOTS_TO_CHINESE.iter().all(|(_, zh)| zh.chars().any(is_cjk)));
        assert!(SHOTS_TO_ENGLISH.iter().all(|(_, en)| !en.chars().any(is_cjk)));
    }

    #[test]
    fn simplified_characters_are_turned_traditional() {
        assert_eq!(to_traditional("PH 刚剛被殺了，马上回来"), "PH 剛剛被殺了，馬上回來");
        assert_eq!(clean_reply("names 刚出来", Direction::ToChinese).unwrap(), "names 剛出來");
        assert_eq!(SIMPLIFIED.chars().count() % 2, 0);
    }

    #[test]
    fn a_line_of_only_terms_may_come_back_as_is() {
        let engine = Scripted::new(&[Ok("OOM, medding")]);
        assert_eq!(translate(&engine, "OOM, medding", Direction::ToChinese, &ctx()).unwrap(), "OOM, medding");
    }

    #[test]
    fn a_reply_in_the_wrong_language_is_asked_again() {
        let engine = Scripted::new(&[Ok("anyone up for PoH?"), Ok("「有人要去 PoH 嗎？」")]);
        let out = translate(&engine, "anyone up for PoH?", Direction::ToChinese, &ctx()).unwrap();
        assert_eq!(out, "有人要去 PoH 嗎？");
        assert_eq!(engine.asked.lock().unwrap().len(), 2);
    }

    #[test]
    fn two_wrong_replies_fail() {
        let engine = Scripted::new(&[Ok("still english")]);
        assert!(translate(&engine, "anyone up?", Direction::ToChinese, &ctx()).is_err());
    }

    #[test]
    fn numbers_and_names_skip_the_model() {
        let engine = Scripted::new(&[Err("should not be asked")]);
        assert_eq!(translate(&engine, "2", Direction::ToChinese, &ctx()).unwrap(), "2");
        assert_eq!(translate(&engine, "ok", Direction::ToEnglish, &ctx()).unwrap(), "ok");
        assert!(engine.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn to_english_rejects_chinese_and_strips_labels() {
        assert_eq!(clean_reply("English: brb, getting water", Direction::ToEnglish).unwrap(), "brb, getting water");
        assert!(clean_reply("我馬上回來", Direction::ToEnglish).is_none());
        assert_eq!(clean_reply("\n翻譯：我馬上回來\n(note)", Direction::ToChinese).unwrap(), "我馬上回來");
    }

    #[test]
    fn engine_errors_pass_through() {
        let engine = Scripted::new(&[Err("連不上")]);
        assert_eq!(translate(&engine, "hello there", Direction::ToChinese, &ctx()).unwrap_err(), "連不上");
    }

    #[test]
    fn cache_forgets_the_oldest() {
        let mut cache = Cache::new(2);
        cache.put(Direction::ToChinese, "a", "甲");
        cache.put(Direction::ToChinese, "b", "乙");
        cache.put(Direction::ToChinese, "c", "丙");
        assert!(cache.get(Direction::ToChinese, "a").is_none());
        assert_eq!(cache.get(Direction::ToChinese, "c").unwrap(), "丙");
        assert!(cache.get(Direction::ToEnglish, "c").is_none());
    }
}
