//! Lightweight text cleanup: strip whisper's non-speech annotations and known
//! silence hallucinations, apply user replacements. No LLM, no allocations beyond the string.

/// Whole-utterance hallucinations whisper produces on silence or noise.
const HALLUCINATIONS: &[&str] = &[
    "thank you.",
    "thank you",
    "thanks for watching!",
    "thanks for watching.",
    "thanks for watching",
    "please subscribe",
    "bye.",
    "bye",
    "you",
    ".",
    "...",
    "okay.",
    "okay",
];

pub fn clean(raw: &str, replacements: &[(String, String)]) -> String {
    // Remove [bracketed], (parenthesized) and *starred* non-speech annotations.
    let mut stripped = String::with_capacity(raw.len());
    let mut depth_square = 0usize;
    let mut depth_round = 0usize;
    let mut in_star = false;
    for ch in raw.chars() {
        match ch {
            '[' => depth_square += 1,
            ']' if depth_square > 0 => depth_square -= 1,
            '(' | '\u{ff08}' => depth_round += 1,
            ')' | '\u{ff09}' if depth_round > 0 => depth_round -= 1,
            '*' => in_star = !in_star,
            _ if depth_square == 0 && depth_round == 0 && !in_star => stripped.push(ch),
            _ => {}
        }
    }

    // Collapse all whitespace runs into single spaces.
    let mut collapsed = String::with_capacity(stripped.len());
    for word in stripped.split_whitespace() {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(word);
    }

    let mut text = collapsed.trim().to_string();

    // Drop pure-punctuation output and known hallucinations.
    let lower = text.to_ascii_lowercase();
    if !text.chars().any(|c| c.is_alphanumeric()) || HALLUCINATIONS.contains(&lower.as_str()) {
        return String::new();
    }

    for (from, to) in replacements {
        if !from.is_empty() {
            text = text.replace(from.as_str(), to.as_str());
        }
    }
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_annotations() {
        assert_eq!(clean("[BLANK_AUDIO] hello (soft music) world", &[]), "hello world");
        assert_eq!(clean("*sigh* let's go", &[]), "let's go");
    }

    #[test]
    fn drops_hallucinations() {
        assert_eq!(clean("Thank you.", &[]), "");
        assert_eq!(clean("...", &[]), "");
    }

    #[test]
    fn keeps_normal_text() {
        assert_eq!(clean("  hello   world  ", &[]), "hello world");
        assert_eq!(clean("\u{92e}\u{948}\u{902} \u{920}\u{940}\u{915} \u{939}\u{942}\u{901}", &[]), "\u{92e}\u{948}\u{902} \u{920}\u{940}\u{915} \u{939}\u{942}\u{901}");
    }

    #[test]
    fn applies_replacements() {
        let reps = vec![("grin".to_string(), "Grim".to_string())];
        assert_eq!(clean("i use grin daily", &reps), "i use Grim daily");
    }
}
