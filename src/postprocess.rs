//! Lightweight text cleanup: strip whisper's non-speech annotations and known
//! silence hallucinations, drop filler words, apply user replacements.
//! No LLM, no allocations beyond the string.

use crate::config::TextConfig;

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

pub fn clean(raw: &str, text_cfg: &TextConfig) -> String {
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

    // Hesitations go before the name fix so "hi, um, Graham" still becomes "hi, Grim".
    if text_cfg.remove_fillers {
        text = strip_fillers(&text, &text_cfg.fillers);
        if text.is_empty() {
            return String::new();
        }
    }

    text = fix_grim_name(&text);
    for (from, to) in &text_cfg.replacements {
        if !from.is_empty() {
            text = text.replace(from.as_str(), to.as_str());
        }
    }
    text.trim().to_string()
}

// ------------------------------ filler words ------------------------------

/// Hesitation sounds removed by default. Matched as whole words, ignoring case
/// and surrounding punctuation.
const FILLERS: &[&str] = &[
    "um", "umm", "ummm", "ummmm", "uhm", "uh", "uhh", "uhhh", "uhhhh", "er", "erm",
    "hmm", "hmmm", "hmmmm", "hm", "mm", "mmm", "ah", "ahh", "aah", "ahhh",
    // Devanagari hesitations: um, uh, hmmm, ah
    "\u{909}\u{92e}",
    "\u{909}\u{939}",
    "\u{939}\u{92e}\u{94d}\u{92e}",
    "\u{905}\u{939}",
];

/// Splits a word into (leading punctuation, core, trailing punctuation).
fn split_word(word: &str) -> (&str, &str, &str) {
    let start = word
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(i, _)| i)
        .unwrap_or(word.len());
    let end = word
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(start);
    (&word[..start], &word[start..end], &word[end..])
}

fn is_filler(core: &str, extra: &[String]) -> bool {
    if core.is_empty() {
        return false;
    }
    let lower = core.to_lowercase();
    FILLERS.contains(&lower.as_str())
        || extra
            .iter()
            .any(|f| !f.trim().is_empty() && f.trim().to_lowercase() == lower)
}

fn is_number(word: &str) -> bool {
    let (_, core, _) = split_word(word);
    !core.is_empty() && core.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',')
}

/// Removes hesitation sounds and the punctuation that only existed because of
/// them: "I, um, think so." becomes "I think so.", "Hmm." becomes "".
fn strip_fillers(text: &str, extra: &[String]) -> String {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    let mut kept: Vec<String> = Vec::with_capacity(words.len());
    let mut dropped_leading = false;
    for (i, word) in words.iter().enumerate() {
        let (_, core, post) = split_word(word);
        // "10 mm" is a unit, not a hesitation.
        let after_number = kept.last().map(|w| is_number(w)).unwrap_or(false);
        if !is_filler(core, extra) || after_number {
            kept.push((*word).to_string());
            continue;
        }
        if kept.is_empty() {
            dropped_leading = true;
        }
        // Keep a sentence ending the filler carried ("I think, hmm. What next?").
        if let Some(prev) = kept.last_mut() {
            if let Some(t) = post.chars().find(|c| matches!(c, '.' | '?' | '!')) {
                if prev.ends_with(',') {
                    prev.pop();
                    prev.push(t);
                } else if !matches!(prev.chars().last(), Some('.' | '?' | '!')) {
                    prev.push(t);
                }
            }
        }
        // "I, um, think" -> "I think": the comma before the filler was the pause.
        let next_lower = words[i + 1..]
            .iter()
            .find(|w| !w.is_empty())
            .map(|w| {
                split_word(w)
                    .1
                    .chars()
                    .next()
                    .map(|c| c.is_lowercase())
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if next_lower {
            if let Some(prev) = kept.last_mut() {
                if prev.ends_with(',') {
                    prev.pop();
                }
            }
        }
    }
    let mut out = kept.join(" ");
    // A leading hesitation took the sentence's capital with it: "um, hello" -> "Hello".
    if dropped_leading {
        if let Some(first) = out.chars().next() {
            if first.is_lowercase() {
                let upper: String = first.to_uppercase().collect();
                out = upper + &out[first.len_utf8()..];
            }
        }
    }
    out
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

    fn cfg(reps: &[(&str, &str)]) -> TextConfig {
        TextConfig {
            replacements: reps
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            ..TextConfig::default()
        }
    }

    #[test]
    fn strips_annotations() {
        assert_eq!(clean("[BLANK_AUDIO] hello (soft music) world", &cfg(&[])), "hello world");
        assert_eq!(clean("*sigh* let's go", &cfg(&[])), "let's go");
    }

    #[test]
    fn drops_hallucinations() {
        assert_eq!(clean("Thank you.", &cfg(&[])), "");
        assert_eq!(clean("...", &cfg(&[])), "");
    }

    #[test]
    fn keeps_normal_text() {
        assert_eq!(clean("  hello   world  ", &cfg(&[])), "hello world");
        assert_eq!(
            clean("\u{92e}\u{948}\u{902} \u{920}\u{940}\u{915} \u{939}\u{942}\u{901}", &cfg(&[])),
            "\u{92e}\u{948}\u{902} \u{920}\u{940}\u{915} \u{939}\u{942}\u{901}"
        );
    }

    #[test]
    fn applies_replacements() {
        assert_eq!(clean("i use grin daily", &cfg(&[("grin", "Grim")])), "i use Grim daily");
    }

    #[test]
    fn keeps_the_name_grim() {
        // exact variants, any case
        assert_eq!(clean("hello grim", &cfg(&[])), "hello Grim");
        assert_eq!(clean("Hello Grimm!", &cfg(&[])), "Hello Grim!");
        // near miss right after a greeting
        assert_eq!(clean("hi Graham, how are you", &cfg(&[])), "hi Grim, how are you");
        assert_eq!(clean("hey gram", &cfg(&[])), "hey Grim");
        // Devanagari rendering of the name
        assert_eq!(
            clean("\u{939}\u{93e}\u{92f} \u{917}\u{94d}\u{930}\u{93f}\u{92e}", &cfg(&[])),
            "\u{939}\u{93e}\u{92f} Grim"
        );
        // but Graham is left alone when it is not a name after a greeting
        assert_eq!(clean("send it to Graham", &cfg(&[])), "send it to Graham");
        assert_eq!(clean("a big grin", &cfg(&[])), "a big grin");
    }

    #[test]
    fn removes_filler_words() {
        let c = cfg(&[]);
        assert_eq!(clean("Um, hello there.", &c), "Hello there.");
        assert_eq!(clean("I, um, think so.", &c), "I think so.");
        assert_eq!(clean("Hmm.", &c), "");
        assert_eq!(clean("Ahh, that feels good.", &c), "That feels good.");
        assert_eq!(clean("so uh maybe we go", &c), "so maybe we go");
        assert_eq!(clean("hmm hmm hmm", &c), "");
        // a number in front makes it a unit, not a hesitation
        assert_eq!(clean("10 mm wrench", &c), "10 mm wrench");
    }

    #[test]
    fn filler_removal_keeps_sentence_flow() {
        let c = cfg(&[]);
        assert_eq!(clean("I think, hmm. What next?", &c), "I think. What next?");
        // fillers are removed before the name fix, so the near miss still lands
        assert_eq!(clean("hi, um, Graham", &c), "hi, Grim");
    }

    #[test]
    fn filler_removal_is_configurable() {
        let off = TextConfig {
            remove_fillers: false,
            ..TextConfig::default()
        };
        assert_eq!(clean("um, hello", &off), "um, hello");
        let extra = TextConfig {
            fillers: vec!["basically".into()],
            ..TextConfig::default()
        };
        assert_eq!(clean("it is basically done", &extra), "it is done");
    }
}
