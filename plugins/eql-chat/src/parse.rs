use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Guild,
    Group,
}

impl Channel {
    /// The slash command that speaks on this channel in game.
    pub fn command(self) -> &'static str {
        match self {
            Channel::Guild => "/gu",
            Channel::Group => "/g",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatLine {
    pub channel: Channel,
    pub speaker: String,
    pub text: String,
    pub mine: bool,
}

/// `<name><middle>'<text>'`. Every chat shape the plugin knows is in this table.
const OTHERS: [(&str, Channel); 2] = [(" tells the guild, '", Channel::Guild), (" tells the group, '", Channel::Group)];
const MINE: [(&str, Channel); 2] = [("You say to your guild, '", Channel::Guild), ("You tell your party, '", Channel::Group)];

/// Parses the message part of a line (after the `[...] ` header).
pub fn parse_chat(message: &str) -> Option<ChatLine> {
    for (prefix, channel) in MINE {
        if let Some(rest) = message.strip_prefix(prefix) {
            return Some(ChatLine { channel, speaker: "You".into(), text: quoted(rest)?, mine: true });
        }
    }
    for (middle, channel) in OTHERS {
        let Some(at) = message.find(middle) else {
            continue;
        };
        let speaker = &message[..at];
        if speaker.is_empty() || !speaker.chars().all(|ch| ch.is_ascii_alphabetic() || ch == '`') {
            continue;
        }
        let text = quoted(&message[at + middle.len()..])?;
        return Some(ChatLine { channel, speaker: speaker.to_string(), text, mine: false });
    }
    None
}

/// The text runs to the last `'`. Apostrophes inside it stay. The log writes `%` as `PCT;`.
fn quoted(rest: &str) -> Option<String> {
    let end = rest.rfind('\'')?;
    let text = rest[..end].trim().replace("PCT;", "%");
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guild_and_group_from_others() {
        let line = parse_chat("Mirel tells the guild, 'anyone up for PoH? we're at the zone in'").unwrap();
        assert_eq!(line.channel, Channel::Guild);
        assert_eq!(line.speaker, "Mirel");
        assert_eq!(line.text, "anyone up for PoH? we're at the zone in");
        assert!(!line.mine);
        let line = parse_chat("Odessa tells the group, 'inc 2'").unwrap();
        assert_eq!(line.channel, Channel::Group);
        assert_eq!(line.text, "inc 2");
    }

    #[test]
    fn guild_lines_with_odd_text() {
        let line = parse_chat("Pipwick tells the guild, 'about 12....50PCT; done'").unwrap();
        assert_eq!(line.text, "about 12....50% done");
        let line = parse_chat("Pipwick tells the guild, 'the new cloak drops in the tower, and it's on par with the old one (SK epic)'").unwrap();
        assert!(line.text.ends_with("(SK epic)") && line.text.contains("it's on par"));
        let line = parse_chat("You say to your guild, 'thx'").unwrap();
        assert!(line.mine && line.text == "thx");
    }

    #[test]
    fn your_own_lines_are_marked_mine() {
        let line = parse_chat("You say to your guild, 'brb'").unwrap();
        assert!(line.mine && line.channel == Channel::Guild && line.speaker == "You");
        let line = parse_chat("You tell your party, 'pulling'").unwrap();
        assert!(line.mine && line.channel == Channel::Group);
    }

    #[test]
    fn other_channels_and_combat_are_not_chat() {
        assert!(parse_chat("Grumble tells General:1, 'LFM 1 Puller for D4 PoH Motes PST'").is_none());
        assert!(parse_chat("You say, 'hello'").is_none());
        assert!(parse_chat("Brakka hits a bat for 10 points of damage.").is_none());
        assert!(parse_chat("a wolf told you, 'Attacking a bat Master.'").is_none());
        assert!(parse_chat("a gnoll tells the guild, 'fake'").is_none());
        assert!(parse_chat("Mirel tells the guild, ''").is_none());
    }

    #[test]
    fn channel_commands() {
        assert_eq!(Channel::Guild.command(), "/gu");
        assert_eq!(Channel::Group.command(), "/g");
    }
}
