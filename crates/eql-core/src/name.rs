pub fn player_shaped(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    if first == "a" || first == "an" || first == "the" {
        return false;
    }
    !(trimmed.contains(' ') || trimmed.contains('-'))
}

pub fn canonical_name(raw: &str, character: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['.', '!', ',']);
    if trimmed.eq_ignore_ascii_case("you") || trimmed.eq_ignore_ascii_case("your") {
        character.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn same_name(a: &str, b: &str, character: &str) -> bool {
    canonical_name(a, character).eq_ignore_ascii_case(&canonical_name(b, character))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_shape_follows_the_spec_words() {
        assert!(player_shaped("Brakka"));
        assert!(player_shaped("Andrew"));
        assert!(player_shaped("Senna"));
        assert!(player_shaped("You"));
        assert!(!player_shaped("a goblin"));
        assert!(!player_shaped("an orc"));
        assert!(!player_shaped("the dragon"));
        assert!(!player_shaped("Priest of Discord"));
        assert!(player_shaped("Geoffrey"));
        assert!(!player_shaped("Cazic-Thule"));
        assert!(player_shaped("Lissa"));
        assert!(!player_shaped(""));
    }

    #[test]
    fn you_and_your_become_the_character() {
        assert_eq!(canonical_name("You", "Brakka"), "Brakka");
        assert_eq!(canonical_name("YOUR", "Brakka"), "Brakka");
        assert_eq!(canonical_name("a goblin.", "Brakka"), "a goblin");
        assert!(same_name("A goblin", "a goblin", "Brakka"));
        assert!(same_name("You", "Brakka", "Brakka"));
        assert!(!same_name("a goblin", "a bat", "Brakka"));
    }
}
