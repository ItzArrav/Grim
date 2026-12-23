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

    text = fix_grim_name(&text);
    for (from, to) in replacements {
        if !from.is_empty() {
            text = text.replace(from.as_str(), to.as_str());
        }
    }
    text.trim().to_string()
}

// ----------------------------- the product name -----------------------------

/// Greetings after which a name is expected ("hi Graham" is really "hi Grim").
const GREETINGS: &[&str] = &[
    "hi",
    "hello",
    "hey",
    "hai",
    "yo",
    "hola",
    "namaste",
    "namaskar",
    // Devanagari greetings, in case the clip was detected as Hindi
    "\u{939}\u{93e}\u{92f}",  // \u{939}\u{93e}\u{92f}
    "\u{939}\u{947}\u{932}\u{94b}", // \u{939}\u{947}\u{932}\u{94b}
    "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}", // \u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}
];

/// Spellings whisper produces for "Grim" that are always the product name.
const GRIM_EXACT: &[&str] = &["grim", "grimm", "grym"];

/// Devanagari renderings of "Grim" ( /  / ).
const GRIM_DEVANAGARI: &[&str] = &[
    "\u{917}\u{94d}\u{930}\u{93f}\u{92e}",
    "\u{917}\u{94d}\u{930}\u{940}\u{92e}",
    "\u{917}\u{943}\u{92e}",
];

/// Levenshtein distance, capped for short words.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Keeps the product name "Grim" intact whatever whisper heard:
/// exact variants (grimm, grym, grin, Devanagari) always become Grim, and a word that is
/// close to "grim" right after a greeting does too ("hi Graham" -> "hi Grim").
fn fix_grim_name(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_greeting = false;
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if word.is_empty() {
            continue;
        }
        // split the core from leading/trailing punctuation
        let start = word
            .char_indices()
            .find(|(_, c)| c.is_alphanumeric())
            .map(|(i, _)| i)
            .unwrap_or(0);
        let end = word
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_alphanumeric())
            .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(word.len());
        let (pre, core, post) = (&word[..start], &word[start..end], &word[end..]);
        let lower = core.to_lowercase();

        let is_greeting = GREETINGS.contains(&lower.as_str());
        let exact = GRIM_EXACT.contains(&lower.as_str()) || GRIM_DEVANAGARI.contains(&core);
        let near_after_greeting = prev_greeting
            && core.is_ascii()
            && core.chars().count() <= 8
            && distance(&lower, "grim") <= 3;

        if exact || near_after_greeting {
            out.push_str(pre);
            out.push_str("Grim");
            out.push_str(post);
        } else {
            out.push_str(word);
        }
        prev_greeting = is_greeting;
    }
    out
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

    #[test]
    fn keeps_the_name_grim() {
        // exact variants, any case
        assert_eq!(clean("hello grim", &[]), "hello Grim");
        assert_eq!(clean("Hello Grimm!", &[]), "Hello Grim!");
        // near miss right after a greeting
        assert_eq!(clean("hi Graham, how are you", &[]), "hi Grim, how are you");
        assert_eq!(clean("hey gram", &[]), "hey Grim");
        // Devanagari rendering of the name
        assert_eq!(
            clean("\u{939}\u{93e}\u{92f} \u{917}\u{94d}\u{930}\u{93f}\u{92e}", &[]),
            "\u{939}\u{93e}\u{92f} Grim"
        );
        // but Graham is left alone when it is not a name after a greeting
        assert_eq!(clean("send it to Graham", &[]), "send it to Graham");
        assert_eq!(clean("a big grin", &[]), "a big grin");
    }
}
