//! Lightweight text cleanup: strip whisper's non-speech annotations and known
//! silence hallucinations, drop filler words, apply user replacements.
//! No LLM, no allocations beyond the string.

use std::time::Duration;

use crate::config::TextConfig;
use crate::foreground::AppProfile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandAction {
    None,
    SendNow,
    SendAfter(Duration),
    UndoLast,
    SelectAll,
    Copy,
    Cut,
    Paste,
    StartMeeting,
    StopMeeting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommand {
    pub text: String,
    pub action: CommandAction,
}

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
    text = collapse_word_loops(&text);
    text = normalize_links(&text);
    text = dedup_repeated_clauses(&text);
    if text_cfg.voice_commands {
        text = apply_inline_edits(&text);
        text = format_spoken_lists(&text);
    }
    if !text_cfg.snippets.is_empty() {
        text = expand_snippets(&text, &text_cfg.snippets);
    }
    for (from, to) in &text_cfg.replacements {
        let f = from.trim();
        if !f.is_empty() {
            text = replace_case_insensitive(&text, f, to);
        }
    }
    text.trim().to_string()
}

fn replace_case_insensitive(text: &str, from: &str, to: &str) -> String {
    if !from.is_ascii() {
        return text.replace(from, to);
    }
    let hay = text.as_bytes();
    let needle = from.as_bytes();
    let n = needle.len();
    if n == 0 || hay.len() < n {
        return text.to_string();
    }
    let starts_word = needle[0].is_ascii_alphanumeric();
    let ends_word = needle[n - 1].is_ascii_alphanumeric();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i + n <= hay.len() {
        let matches = text.is_char_boundary(i)
            && text.is_char_boundary(i + n)
            && hay[i..i + n].eq_ignore_ascii_case(needle)
            && (!starts_word || i == 0 || !is_word(hay[i - 1]))
            && (!ends_word || i + n == hay.len() || !is_word(hay[i + n]));
        if matches {
            out.push_str(to);
            i += n;
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    if i < text.len() {
        out.push_str(&text[i..]);
    }
    out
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

/// Collapses whisper's trailing hallucination loops (3+ consecutive identical 1..=6 word
/// phrases like "Enter. Enter. Enter." or "Send in one minute. Send in one minute. ...") down to one.
fn collapse_word_loops(text: &str) -> String {
    let mut words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    for phrase_len in 1..=6 {
        if words.len() < phrase_len * 3 {
            continue;
        }
        let mut out: Vec<&str> = Vec::with_capacity(words.len());
        let mut i = 0;
        while i < words.len() {
            if i + phrase_len * 3 <= words.len() {
                let pat: Vec<String> = words[i..i + phrase_len]
                    .iter()
                    .map(|w| split_word(w).1.to_lowercase())
                    .collect();
                if pat.iter().all(|c| !c.is_empty()) {
                    let mut j = i + phrase_len;
                    while j + phrase_len <= words.len()
                        && words[j..j + phrase_len]
                            .iter()
                            .enumerate()
                            .all(|(k, w)| split_word(w).1.to_lowercase() == pat[k])
                    {
                        j += phrase_len;
                    }
                    if j - i >= phrase_len * 3 {
                        out.extend_from_slice(&words[i..i + phrase_len]);
                        i = j;
                        continue;
                    }
                }
            }
            out.push(words[i]);
            i += 1;
        }
        words = out;
    }
    words.join(" ")
}

// ------------------------------- spoken links -------------------------------

const TLDS: &[&str] = &[
    "com", "org", "net", "io", "dev", "ai", "app", "co", "in", "edu", "gov", "me", "gg", "tv",
    "xyz", "uk", "us", "ca", "de", "fr", "jp", "au", "tech", "cloud", "store", "online", "site",
    "info", "biz",
];

fn is_domain_label(core: &str) -> bool {
    !core.is_empty()
        && core
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn is_tld(core: &str) -> bool {
    TLDS.contains(&core.to_ascii_lowercase().as_str())
}

fn is_dotted_domain_token(s: &str) -> Option<(String, &str)> {
    let (pre, core, post) = split_word(s);
    if !pre.is_empty() || core.is_empty() || !core.contains('.') {
        return None;
    }
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() < 2 || !parts.iter().all(|p| is_domain_label(p)) {
        return None;
    }
    let valid_tld = is_tld(parts.last().unwrap())
        || (parts.len() >= 3
            && matches!(parts[parts.len() - 2].to_ascii_lowercase().as_str(), "co" | "com" | "org" | "ac" | "gov")
            && parts.last().unwrap().len() == 2);
    valid_tld.then(|| (core.to_ascii_lowercase(), post))
}

/// Converts spoken URLs/domains like "GitHub, dot com" -> "github.com",
/// "docs dot github dot com slash en" -> "docs.github.com/en",
/// "https colon slash slash github dot com" -> "https://github.com",
/// and cleans already-dotted domains like "Google.com." -> "google.com".
fn normalize_links(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return text.to_string();
    }
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        // Optional scheme: "http(s) colon slash slash <next>"
        let mut scheme_prefix = String::new();
        let mut cur = i;
        if cur + 4 < words.len() {
            let w0 = split_word(words[cur]).1.to_ascii_lowercase();
            let w1 = split_word(words[cur + 1]).1.to_ascii_lowercase();
            let w2 = split_word(words[cur + 2]).1.to_ascii_lowercase();
            let w3 = split_word(words[cur + 3]).1.to_ascii_lowercase();
            if matches!(w0.as_str(), "http" | "https")
                && w1 == "colon"
                && w2 == "slash"
                && w3 == "slash"
            {
                scheme_prefix = format!("{w0}://");
                cur += 4;
            }
        }

        // Check "<label> (dot <label> | .<label>)+ " ending at a known TLD (or ".co.<cc>").
        let (pre0, core0, _) = split_word(words[cur]);
        if is_domain_label(core0) && cur + 1 < words.len() {
            let mut labels: Vec<String> = vec![core0.to_ascii_lowercase()];
            let mut j = cur + 1;
            let mut last_post = "";
            while j < words.len() {
                let (p_j, c_j, post_j) = split_word(words[j]);
                if p_j == "." && is_domain_label(c_j) {
                    labels.push(c_j.to_ascii_lowercase());
                    last_post = post_j;
                    j += 1;
                    continue;
                }
                if j + 1 < words.len() && p_j.is_empty() && c_j.eq_ignore_ascii_case("dot") {
                    let (nxt_pre, nxt_core, nxt_post) = split_word(words[j + 1]);
                    if nxt_pre.is_empty() && is_domain_label(nxt_core) {
                        labels.push(nxt_core.to_ascii_lowercase());
                        last_post = nxt_post;
                        j += 2;
                        continue;
                    }
                }
                break;
            }

            let valid_tld = labels.len() >= 2
                && (is_tld(labels.last().unwrap())
                    || (labels.len() >= 3
                        && matches!(labels[labels.len() - 2].as_str(), "co" | "com" | "org" | "ac" | "gov")
                        && labels.last().unwrap().len() == 2));

            if valid_tld {
                let mut url = format!("{pre0}{scheme_prefix}{}", labels.join("."));
                // Optional trailing port: "colon 8080"
                if j + 1 < words.len()
                    && last_post.is_empty()
                    && split_word(words[j]).1.eq_ignore_ascii_case("colon")
                {
                    let (_, port_core, port_post) = split_word(words[j + 1]);
                    if !port_core.is_empty() && port_core.chars().all(|c| c.is_ascii_digit()) {
                        url.push(':');
                        url.push_str(port_core);
                        last_post = port_post;
                        j += 2;
                    }
                }
                // Optional path segments immediately after the domain: "slash foo slash bar"
                while j + 1 < words.len()
                    && last_post.is_empty()
                    && split_word(words[j]).1.eq_ignore_ascii_case("slash")
                {
                    let (_, seg_core, seg_post) = split_word(words[j + 1]);
                    if !is_domain_label(seg_core) {
                        break;
                    }
                    url.push('/');
                    url.push_str(&seg_core.to_ascii_lowercase());
                    last_post = seg_post;
                    j += 2;
                }
                url.push_str(last_post);
                out.push(url);
                i = j;
                continue;
            }
        }

        // Already-dotted domain (e.g. "YouTube.com," or "Google.com.") -> lowercase domain.
        if let Some((dom, post)) = is_dotted_domain_token(words[cur]) {
            let mut url = format!("{scheme_prefix}{dom}");
            let mut j = cur + 1;
            let mut last_post = post;
            while j + 1 < words.len()
                && last_post.is_empty()
                && split_word(words[j]).1.eq_ignore_ascii_case("slash")
            {
                let (_, seg_core, seg_post) = split_word(words[j + 1]);
                if !is_domain_label(seg_core) {
                    break;
                }
                url.push('/');
                url.push_str(&seg_core.to_ascii_lowercase());
                last_post = seg_post;
                j += 2;
            }
            url.push_str(last_post);
            out.push(url);
            i = j;
            continue;
        }

        // "localhost colon 3000"
        if cur + 2 < words.len() {
            let (pre0, core0, _) = split_word(words[cur]);
            let (_, c1, _) = split_word(words[cur + 1]);
            let (_, port, port_post) = split_word(words[cur + 2]);
            if core0.eq_ignore_ascii_case("localhost")
                && c1.eq_ignore_ascii_case("colon")
                && !port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
            {
                out.push(format!("{pre0}localhost:{port}{port_post}"));
                i = cur + 3;
                continue;
            }
        }

        out.push(words[i].to_string());
        i += 1;
    }

    // If the entire utterance is just one URL/domain, drop Whisper's trailing sentence period
    // ("Google.com." -> "google.com") so browser address bars receive a clean URL.
    if out.len() == 1 && is_dotted_domain_token(&out[0]).is_some() && out[0].ends_with('.') {
        out[0].pop();
    }
    out.join(" ")
}

fn split_clauses(text: &str) -> Vec<&str> {
    let mut clauses = Vec::new();
    let mut start = 0usize;
    for (i, ch) in text.char_indices() {
        if matches!(ch, '.' | '!' | '?') {
            // Keep dots inside domains/numbers like "youtube.com" or "0.2.0" together.
            let next_char = text[i + ch.len_utf8()..].chars().next();
            let boundary = match next_char {
                None => true,
                Some(c) if c.is_whitespace() => true,
                _ => false,
            };
            if boundary {
                let end = i + ch.len_utf8();
                let slice = text[start..end].trim();
                if !slice.is_empty() {
                    clauses.push(slice);
                }
                start = end;
            }
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        clauses.push(tail);
    }
    clauses
}

fn clause_words(clause: &str) -> Vec<String> {
    clause
        .split_whitespace()
        .map(|w| split_word(w).1.to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Collapses repeated clauses and trailing Whisper echoes
/// (e.g. "YouTube.com, enter. YouTube.com" -> "YouTube.com, enter.")
/// before `parse_command` runs so trailing commands land at the very end.
fn dedup_repeated_clauses(text: &str) -> String {
    let clauses = split_clauses(text);
    if clauses.len() < 2 {
        return text.to_string();
    }
    let mut kept: Vec<&str> = Vec::with_capacity(clauses.len());
    let mut kept_words: Vec<Vec<String>> = Vec::with_capacity(clauses.len());
    for (idx, &clause) in clauses.iter().enumerate() {
        let cw = clause_words(clause);
        if cw.is_empty() {
            continue;
        }
        // Drop consecutive identical clauses ("Hello. Hello." -> "Hello.").
        if let Some(prev) = kept_words.last() {
            if *prev == cw {
                continue;
            }
        }
        // Drop a short trailing echo at the very end that repeats an earlier clause or its
        // opening prefix (e.g. "youtube.com, enter. youtube.com" -> "youtube.com, enter.").
        let is_last = idx + 1 == clauses.len();
        if is_last && cw.len() <= 3 {
            let echoes_prev = kept_words.iter().rev().take(2).any(|prev| {
                prev.len() >= cw.len() && prev[..cw.len()] == cw[..]
            });
            if echoes_prev {
                continue;
            }
        }
        kept.push(clause);
        kept_words.push(cw);
    }
    let mut joined = kept.join(" ");
    // Re-apply single-URL trailing-period cleanup if dedup collapsed down to one URL clause.
    if !joined.contains(' ') && is_dotted_domain_token(&joined).is_some() && joined.ends_with('.') {
        joined.pop();
    }
    joined
}

/// Applies inline formatting cues ("new line", "new paragraph") and mid-sentence
/// "scratch that" self-corrections.
fn apply_inline_edits(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() < 2 {
        return text.to_string();
    }
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let c0 = split_word(words[i]).1.to_ascii_lowercase();
        let c1 = words
            .get(i + 1)
            .map(|w| split_word(w).1.to_ascii_lowercase())
            .unwrap_or_default();

        // Mid-sentence self-corrections ("scratch that", "wait no", "actually no", "or rather", "no wait")
        // drop the immediately preceding phrase back to the nearest comma/period (or <= 4 words).
        let is_correction = matches!(
            (c0.as_str(), c1.as_str()),
            ("scratch", "that")
                | ("wait", "no")
                | ("actually", "no")
                | ("or", "rather")
                | ("no", "wait")
        );
        if is_correction && !out.is_empty() && i + 2 < words.len() {
            // Estimate replacement phrase length up to the next punctuation boundary (1..=4 words).
            let mut repl_len = 0usize;
            for w in &words[i + 2..] {
                repl_len += 1;
                if matches!(w.chars().last(), Some(',' | ';' | '.' | '!' | '?')) || repl_len >= 4 {
                    break;
                }
            }
            let max_drop = repl_len.clamp(1, 4);
            let mut dropped = 0usize;
            while let Some(prev) = out.last() {
                if prev == "\n"
                    || prev == "\n\n"
                    || matches!(prev.chars().last(), Some('.' | '!' | '?'))
                {
                    break;
                }
                let had_comma = prev.ends_with(',') || prev.ends_with(';');
                if had_comma && dropped > 0 {
                    break;
                }
                if dropped >= max_drop {
                    break;
                }
                out.pop();
                dropped += 1;
            }
            i += 2;
            continue;
        }

        if matches!(c0.as_str(), "new" | "next") && matches!(c1.as_str(), "line" | "paragraph") {
            let nl = if c1 == "paragraph" { "\n\n" } else { "\n" };
            if let Some(prev) = out.last_mut() {
                if prev.ends_with(',') {
                    prev.pop();
                }
            }
            out.push(nl.to_string());
            i += 2;
            continue;
        }

        out.push(words[i].to_string());
        i += 1;
    }

    let mut res = String::with_capacity(text.len());
    let mut at_line_start = true;
    for tok in out {
        if tok == "\n" || tok == "\n\n" {
            res.push_str(&tok);
            at_line_start = true;
        } else {
            if !at_line_start {
                res.push(' ');
            }
            res.push_str(&tok);
            at_line_start = false;
        }
    }
    res.trim().to_string()
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) if c.is_ascii_lowercase() => {
            let mut out = String::with_capacity(s.len());
            out.push(c.to_ascii_uppercase());
            out.push_str(chars.as_str());
            out
        }
        Some(_) => s.to_string(),
    }
}

fn at_clause_boundary(tokens: &[&str], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = tokens[idx - 1];
    if prev == "\n" || prev == "\n\n" || prev.ends_with('\n') {
        return true;
    }
    let prev_core = split_word(prev).1.to_ascii_lowercase();
    if matches!(
        prev_core.as_str(),
        "the" | "a" | "an" | "my" | "our" | "your" | "his" | "her" | "their" | "this" | "that" | "in" | "on" | "at" | "for"
    ) {
        return false;
    }
    matches!(prev.chars().last(), Some(',' | ';' | '.' | '!' | '?' | ':'))
        || matches!(prev_core.as_str(), "and" | "then")
}

fn ordinal_word(core: &str) -> Option<usize> {
    match core {
        "first" => Some(1),
        "second" => Some(2),
        "third" => Some(3),
        "fourth" => Some(4),
        "fifth" => Some(5),
        "sixth" => Some(6),
        "seventh" => Some(7),
        "eighth" => Some(8),
        "ninth" => Some(9),
        _ => None,
    }
}

fn small_num_word(core: &str) -> Option<usize> {
    match core {
        "1" | "one" => Some(1),
        "2" | "two" => Some(2),
        "3" | "three" => Some(3),
        "4" | "four" => Some(4),
        "5" | "five" => Some(5),
        "6" | "six" => Some(6),
        "7" | "seven" => Some(7),
        "8" | "eight" => Some(8),
        "9" | "nine" => Some(9),
        _ => None,
    }
}

/// Converts spoken sequential cues ("first ... second ... third ...", "number one ... number two ...",
/// or repeated "bullet ... bullet ...") into formatted multi-line lists when 2+ items match.
fn format_spoken_lists(text: &str) -> String {
    if text.trim().is_empty() {
        return text.to_string();
    }
    let raw_tokens: Vec<&str> = text.split(' ').filter(|t| !t.is_empty()).collect();
    if raw_tokens.len() < 4 {
        return text.to_string();
    }

    #[derive(Clone, Copy)]
    enum ListKind {
        Numbered(usize),
        Bullet,
    }
    struct Hit {
        start: usize,
        end: usize,
        kind: ListKind,
    }

    // Try 1: "number one ... number two ..." / "point one ... point two ..."
    let mut num_hits: Vec<Hit> = Vec::new();
    let mut expected = 1usize;
    let mut i = 0usize;
    while i + 1 < raw_tokens.len() {
        if at_clause_boundary(&raw_tokens, i) {
            let c0 = split_word(raw_tokens[i]).1.to_ascii_lowercase();
            let c1 = split_word(raw_tokens[i + 1]).1.to_ascii_lowercase();
            if matches!(c0.as_str(), "number" | "point") && small_num_word(&c1) == Some(expected) {
                num_hits.push(Hit {
                    start: i,
                    end: i + 2,
                    kind: ListKind::Numbered(expected),
                });
                expected += 1;
                i += 2;
                continue;
            }
        }
        i += 1;
    }

    // Try 2: "first ... second ... third ..."
    let mut ord_hits: Vec<Hit> = Vec::new();
    if num_hits.len() < 2 {
        let mut exp_ord = 1usize;
        for (idx, tok) in raw_tokens.iter().enumerate() {
            if !at_clause_boundary(&raw_tokens, idx) {
                continue;
            }
            let c = split_word(tok).1.to_ascii_lowercase();
            if ordinal_word(&c) == Some(exp_ord) {
                let next_core = raw_tokens
                    .get(idx + 1)
                    .map(|t| split_word(t).1.to_ascii_lowercase())
                    .unwrap_or_default();
                if exp_ord == 1 && next_core == "of" {
                    continue;
                }
                ord_hits.push(Hit {
                    start: idx,
                    end: idx + 1,
                    kind: ListKind::Numbered(exp_ord),
                });
                exp_ord += 1;
            }
        }
    }

    // Try 3: "bullet [point]? ... bullet [point]? ..."
    let mut bullet_hits: Vec<Hit> = Vec::new();
    if num_hits.len() < 2 && ord_hits.len() < 2 {
        let mut j = 0usize;
        while j < raw_tokens.len() {
            if at_clause_boundary(&raw_tokens, j) {
                let c0 = split_word(raw_tokens[j]).1.to_ascii_lowercase();
                if c0 == "bullet" {
                    let c1 = raw_tokens
                        .get(j + 1)
                        .map(|t| split_word(t).1.to_ascii_lowercase())
                        .unwrap_or_default();
                    let end = if c1 == "point" { j + 2 } else { j + 1 };
                    bullet_hits.push(Hit {
                        start: j,
                        end,
                        kind: ListKind::Bullet,
                    });
                    j = end;
                    continue;
                }
            }
            j += 1;
        }
    }

    let hits = if num_hits.len() >= 2 {
        num_hits
    } else if ord_hits.len() >= 2 {
        ord_hits
    } else if bullet_hits.len() >= 2 {
        bullet_hits
    } else {
        return text.to_string();
    };

    for w in 0..hits.len() {
        let next_start = hits.get(w + 1).map(|h| h.start).unwrap_or(raw_tokens.len());
        if hits[w].end >= next_start {
            return text.to_string();
        }
    }

    let mut out = String::with_capacity(text.len() + hits.len() * 4);
    let intro_end = hits[0].start;
    if intro_end > 0 {
        let mut intro = raw_tokens[..intro_end].join(" ");
        while intro.ends_with(',') || intro.ends_with(' ') {
            intro.pop();
        }
        if !intro.is_empty() {
            out.push_str(&intro);
            if !intro.ends_with(':') && !intro.ends_with('.') && !intro.ends_with('\n') {
                out.push(':');
            }
            out.push('\n');
        }
    }

    for (k, hit) in hits.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        let body_end = hits.get(k + 1).map(|h| h.start).unwrap_or(raw_tokens.len());
        let mut body = raw_tokens[hit.end..body_end].join(" ");
        if k + 1 < hits.len() {
            let trimmed = body.trim_end();
            let stripped = trimmed
                .strip_suffix(',')
                .or_else(|| trimmed.strip_suffix(';'))
                .unwrap_or(trimmed);
            body = stripped.trim().to_string();
        } else {
            body = body.trim().to_string();
        }
        match hit.kind {
            ListKind::Numbered(n) => {
                out.push_str(&format!("{n}. {}", capitalize_first(&body)));
            }
            ListKind::Bullet => {
                out.push_str(&format!("- {}", capitalize_first(&body)));
            }
        }
    }
    out
}

/// Detects spoken AI rewrite/selection instructions ("rewrite formally", "make this concise",
/// "translate this to Spanish", "write a thank-you note...", etc.) for Command Mode & AI polish.
///
/// When `body` is empty and `Some(inst)` is returned, the caller should apply `inst` to any
/// currently highlighted selection in the active window.
pub fn parse_ai_instruction(text: &str) -> (Option<String>, String) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return (None, String::new());
    }
    let spans = word_spans(trimmed);
    let cores: Vec<String> = spans
        .iter()
        .map(|&(a, b)| split_word(&trimmed[a..b]).1.to_ascii_lowercase())
        .collect();
    let refs: Vec<&str> = cores.iter().map(|s| s.as_str()).collect();

    let patterns: &[(&[&str], &'static str)] = &[
        (&["rewrite", "formally"], "Rewrite formally and professionally"),
        (&["make", "this", "formal"], "Rewrite formally and professionally"),
        (&["make", "it", "formal"], "Rewrite formally and professionally"),
        (&["rewrite", "casually"], "Rewrite in a friendly, casual tone"),
        (&["make", "this", "casual"], "Rewrite in a friendly, casual tone"),
        (&["make", "it", "casual"], "Rewrite in a friendly, casual tone"),
        (&["make", "this", "concise"], "Make this concise and direct"),
        (&["make", "it", "concise"], "Make this concise and direct"),
        (&["make", "this", "shorter"], "Make this concise and direct"),
        (&["shorten", "this"], "Make this concise and direct"),
        (
            &["make", "this", "a", "bullet", "list"],
            "Format this as clean Markdown bullet points",
        ),
        (
            &["turn", "this", "into", "bullets"],
            "Format this as clean Markdown bullet points",
        ),
        (
            &["turn", "this", "into", "bullet", "points"],
            "Format this as clean Markdown bullet points",
        ),
        (&["summarize", "this"], "Summarize concisely while keeping key points"),
        (&["summarize", "that"], "Summarize concisely while keeping key points"),
        (
            &["fix", "grammar"],
            "Fix grammar, spelling, and punctuation while keeping the author's meaning",
        ),
        (
            &["fix", "this"],
            "Fix grammar, spelling, and punctuation while keeping the author's meaning",
        ),
        (
            &["polish", "this"],
            "Polish grammar and flow while preserving the author's voice",
        ),
        (
            &["clean", "this", "up"],
            "Clean up grammar, flow, and clarity while preserving the meaning",
        ),
        (
            &["expand", "this"],
            "Expand this clearly with helpful detail while preserving intent",
        ),
        (
            &["make", "this", "longer"],
            "Expand this clearly with helpful detail while preserving intent",
        ),
    ];

    for (pat, inst) in patterns {
        if refs.len() >= pat.len() && &refs[..pat.len()] == *pat {
            if refs.len() == pat.len() {
                return (Some((*inst).to_string()), String::new());
            }
            let cut = spans[pat.len()].0;
            let body = trimmed[cut..].trim_start_matches(|c: char| matches!(c, ',' | ':' | ';' | '.' | ' '));
            return (Some((*inst).to_string()), body.trim().to_string());
        }
    }

    // Standalone translate commands over highlighted text: "translate [this]? [to|into] <Lang>"
    for prefix in [
        &["translate", "this", "to"][..],
        &["translate", "this", "into"][..],
        &["translate", "to"][..],
        &["translate", "into"][..],
    ] {
        if refs.len() > prefix.len()
            && refs.len() <= prefix.len() + 2
            && &refs[..prefix.len()] == prefix
        {
            let (a, _) = spans[prefix.len()];
            let lang = trimmed[a..].trim_end_matches(['.', '!', '?']).trim();
            if !lang.is_empty() {
                return (
                    Some(format!("Translate cleanly into {lang} while preserving formatting")),
                    String::new(),
                );
            }
        }
    }

    // Generative writing prompts: "Write a short thank-you note...", "Draft an email..."
    let compose_prefixes: &[&[&str]] = &[
        &["write", "a"],
        &["write", "an"],
        &["draft", "a"],
        &["draft", "an"],
        &["compose", "a"],
        &["compose", "an"],
        &["reply", "saying"],
    ];
    for pat in compose_prefixes {
        if refs.len() > pat.len() + 1 && &refs[..pat.len()] == *pat {
            return (
                Some("Write the requested ready-to-paste text cleanly without preambles or quotes".into()),
                trimmed.to_string(),
            );
        }
    }

    (None, trimmed.to_string())
}

fn url_encode_query(q: &str) -> String {
    let mut out = String::with_capacity(q.len() * 2);
    for b in q.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Detects spoken web search commands ("search google for ...", "perplexity ...", "search for ...").
/// Returns `(target_url, display_label)`.
pub fn parse_web_query(text: &str) -> Option<(String, &'static str)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let spans = word_spans(trimmed);
    let cores: Vec<String> = spans
        .iter()
        .map(|&(a, b)| split_word(&trimmed[a..b]).1.to_ascii_lowercase())
        .collect();
    let refs: Vec<&str> = cores.iter().map(|s| s.as_str()).collect();

    let rules: &[(&[&str], &str, &'static str)] = &[
        (
            &["search", "perplexity", "for"],
            "https://www.perplexity.ai/search?q=",
            "Perplexity",
        ),
        (
            &["ask", "perplexity"],
            "https://www.perplexity.ai/search?q=",
            "Perplexity",
        ),
        (
            &["perplexity"],
            "https://www.perplexity.ai/search?q=",
            "Perplexity",
        ),
        (
            &["search", "google", "for"],
            "https://www.google.com/search?q=",
            "Google",
        ),
        (&["google"], "https://www.google.com/search?q=", "Google"),
        (&["search", "for"], "https://www.google.com/search?q=", "Google"),
        (&["web", "search"], "https://www.google.com/search?q=", "Google"),
    ];

    for (pat, base, label) in rules {
        if refs.len() > pat.len() && &refs[..pat.len()] == *pat {
            let cut = spans[pat.len()].0;
            let q = trimmed[cut..]
                .trim_start_matches(|c: char| matches!(c, ',' | ':' | ' '))
                .trim_end_matches(['.', '!', '?'])
                .trim();
            if q.chars().count() >= 2 {
                return Some((format!("{base}{}", url_encode_query(q)), *label));
            }
        }
    }
    None
}

/// Finds a configured per-app, per-site, or per-profile style rule (`site` beats `app`, which beats `profile`).
pub fn find_style(
    app: &str,
    site: Option<&str>,
    profile: crate::foreground::AppProfile,
    styles: &[(String, String)],
) -> Option<String> {
    if styles.is_empty() {
        return None;
    }
    if let Some(site_name) = site {
        let site_l = site_name.trim().to_ascii_lowercase();
        for (target, rule) in styles {
            let t = target.trim().to_ascii_lowercase();
            let r = rule.trim();
            if !t.is_empty() && !r.is_empty() && t == site_l {
                return Some(r.to_string());
            }
        }
    }
    let app_l = app.trim().to_ascii_lowercase();
    let prof_l = match profile {
        crate::foreground::AppProfile::Chat => "chat",
        crate::foreground::AppProfile::Terminal => "terminal",
        crate::foreground::AppProfile::Code => "code",
        crate::foreground::AppProfile::Browser => "browser",
        crate::foreground::AppProfile::Document => "document",
    };
    for (target, rule) in styles {
        let t = target.trim().to_ascii_lowercase();
        let r = rule.trim();
        if !t.is_empty() && !r.is_empty() && t == app_l {
            return Some(r.to_string());
        }
    }
    for (target, rule) in styles {
        let t = target.trim().to_ascii_lowercase();
        let r = rule.trim();
        if !t.is_empty() && !r.is_empty() && t == prof_l {
            return Some(r.to_string());
        }
    }
    None
}

/// Applies deterministic local style rules ("lowercase", "uppercase", "no period", "casual",
/// "bullets") when a per-app style rule matches.
pub fn apply_local_style(text: &str, style: &str) -> String {
    let mut out = text.trim().to_string();
    if out.is_empty() {
        return out;
    }
    let lower_rule = style.to_ascii_lowercase();
    if lower_rule.contains("lowercase") {
        // Keep URLs intact if the whole string is not just prose, otherwise lowercase words.
        out = out
            .split(' ')
            .map(|w| {
                let lw = w.to_ascii_lowercase();
                if lw.starts_with("http://") || lw.starts_with("https://") {
                    w.to_string()
                } else {
                    lw
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
    } else if lower_rule.contains("uppercase") {
        out = out.to_uppercase();
    }
    if lower_rule.contains("no period")
        || lower_rule.contains("no punctuation")
        || lower_rule.contains("casual")
    {
        if out.ends_with('.') && !out.ends_with("..") {
            out.pop();
        }
    }
    if lower_rule.contains("bullet") && !out.contains("\n- ") && out.contains(". ") {
        let parts: Vec<String> = out
            .split(". ")
            .map(|s| s.trim().trim_end_matches('.'))
            .filter(|s| !s.is_empty())
            .map(|s| format!("- {}", capitalize_first(s)))
            .collect();
        if parts.len() >= 2 {
            out = parts.join("\n");
        }
    }
    out
}

/// Expands spoken snippet triggers case-insensitively on word boundaries.
fn expand_snippets(text: &str, snippets: &[(String, String)]) -> String {
    let mut current = text.to_string();
    for (trigger, expansion) in snippets {
        let trig_words: Vec<String> = trigger
            .split_whitespace()
            .map(|w| split_word(w).1.to_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        if trig_words.is_empty() || expansion.trim().is_empty() {
            continue;
        }
        let lines: Vec<&str> = current.split('\n').collect();
        let mut new_lines = Vec::with_capacity(lines.len());
        for line in lines {
            let words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
            let mut out: Vec<String> = Vec::with_capacity(words.len());
            let mut i = 0;
            while i < words.len() {
                if i + trig_words.len() <= words.len()
                    && words[i..i + trig_words.len()]
                        .iter()
                        .enumerate()
                        .all(|(k, w)| split_word(w).1.to_lowercase() == trig_words[k])
                {
                    let (pre, _, _) = split_word(words[i]);
                    let (_, _, post) = split_word(words[i + trig_words.len() - 1]);
                    out.push(format!("{pre}{}{post}", expansion.trim()));
                    i += trig_words.len();
                } else {
                    out.push(words[i].to_string());
                    i += 1;
                }
            }
            new_lines.push(out.join(" "));
        }
        current = new_lines.join("\n");
    }
    current
}

/// Adapts trailing punctuation to the target app (Terminal commands & single-line Chat
/// messages skip the stiff trailing period; multi-sentence prose and Docs keep it).
pub fn apply_context(text: &str, profile: AppProfile) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains('\n') {
        return trimmed.to_string();
    }
    match profile {
        AppProfile::Terminal => {
            if trimmed.ends_with('.') && !trimmed.ends_with("..") {
                let without = &trimmed[..trimmed.len() - 1];
                if !without.contains(". ") {
                    return without.to_string();
                }
            }
            trimmed.to_string()
        }
        AppProfile::Chat | AppProfile::Browser => {
            if trimmed.ends_with('.')
                && !trimmed.ends_with("..")
                && trimmed.split_whitespace().count() <= 12
            {
                let without = &trimmed[..trimmed.len() - 1];
                if !without.contains(". ") {
                    return without.to_string();
                }
            }
            trimmed.to_string()
        }
        AppProfile::Code | AppProfile::Document => trimmed.to_string(),
    }
}

// ----------------------------- voice commands ------------------------------

fn unit_seconds(word: &str) -> Option<u64> {
    match word {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(1),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(60),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600),
        _ => None,
    }
}

fn number_word(word: &str) -> Option<u64> {
    match word {
        "a" | "an" | "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        "ten" => Some(10),
        "eleven" => Some(11),
        "twelve" => Some(12),
        "thirteen" => Some(13),
        "fourteen" => Some(14),
        "fifteen" => Some(15),
        "sixteen" => Some(16),
        "seventeen" => Some(17),
        "eighteen" => Some(18),
        "nineteen" => Some(19),
        "twenty" => Some(20),
        "thirty" => Some(30),
        "forty" | "fourty" => Some(40),
        "fifty" => Some(50),
        "sixty" => Some(60),
        "seventy" => Some(70),
        "eighty" => Some(80),
        "ninety" => Some(90),
        _ => None,
    }
}

fn parse_number_tokens(tokens: &[&str]) -> Option<(u64, usize)> {
    let last = *tokens.last()?;
    if let Ok(n) = last.parse::<u64>() {
        return (n > 0).then_some((n, 1));
    }
    if let Some((a, b)) = last.split_once('-') {
        if let (Some(tens), Some(ones)) = (number_word(a), number_word(b)) {
            if tens >= 20 && tens % 10 == 0 && (1..=9).contains(&ones) {
                return Some((tens + ones, 1));
            }
        }
    }
    if tokens.len() >= 2 {
        let prev = tokens[tokens.len() - 2];
        if let (Some(tens), Some(ones)) = (number_word(prev), number_word(last)) {
            if tens >= 20 && tens % 10 == 0 && (1..=9).contains(&ones) {
                return Some((tens + ones, 2));
            }
        }
    }
    number_word(last).map(|n| (n, 1))
}

fn word_spans(s: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (i, ch) in s.char_indices() {
        if ch.is_whitespace() {
            if let Some(st) = start.take() {
                spans.push((st, i));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(st) = start {
        spans.push((st, s.len()));
    }
    spans
}

fn trim_cmd_prefix(prefix: &str) -> String {
    let mut s = prefix.trim_end();
    loop {
        let trimmed = s.trim_end_matches(|c: char| matches!(c, ',' | ';' | ':' | '-') || c.is_whitespace());
        if trimmed.len() == s.len() {
            return trimmed.to_string();
        }
        s = trimmed;
    }
}

fn match_delayed_tail(core_refs: &[&str]) -> Option<(usize, Duration)> {
    let n = core_refs.len();
    if n < 3 {
        return None;
    }
    let mult = unit_seconds(core_refs[n - 1])?;
    let before_unit = &core_refs[..n - 1];
    let (secs, num_used) = if mult == 60
        && before_unit.len() >= 2
        && before_unit[before_unit.len() - 2] == "half"
        && matches!(before_unit[before_unit.len() - 1], "a" | "an")
    {
        (30, 2)
    } else if mult == 60 && before_unit.last() == Some(&"half") {
        (30, 1)
    } else {
        let (val, used) = parse_number_tokens(before_unit)?;
        (val.saturating_mul(mult), used)
    };
    if !(1..=3600).contains(&secs) || n <= 1 + num_used {
        return None;
    }
    let before_num_idx = n - 1 - num_used - 1;
    // Allow optional "after" / "in" connector (whisper sometimes drops "in", e.g. "send one minute").
    let after_verb_end = if matches!(core_refs[before_num_idx], "after" | "in") {
        if before_num_idx == 0 {
            return None;
        }
        before_num_idx
    } else {
        before_num_idx + 1
    };
    let verb_start = if after_verb_end >= 2
        && matches!(core_refs[after_verb_end - 2], "press" | "hit")
        && matches!(core_refs[after_verb_end - 1], "enter" | "inter" | "return")
    {
        Some(after_verb_end - 2)
    } else if after_verb_end >= 2
        && core_refs[after_verb_end - 2] == "send"
        && matches!(core_refs[after_verb_end - 1], "it" | "that" | "this")
    {
        Some(after_verb_end - 2)
    } else if after_verb_end >= 1
        && matches!(core_refs[after_verb_end - 1], "send" | "sent" | "enter" | "inter")
    {
        Some(after_verb_end - 1)
    } else {
        None
    }?;
    Some((verb_start, Duration::from_secs(secs)))
}

/// Detects trailing dictation commands like "enter", "send", or "send after 30 seconds".
pub fn parse_command(text: &str) -> ParsedCommand {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return ParsedCommand {
            text: String::new(),
            action: CommandAction::None,
        };
    }

    let spans = word_spans(trimmed);
    let cores: Vec<String> = spans
        .iter()
        .map(|&(a, b)| split_word(&trimmed[a..b]).1.to_lowercase())
        .collect();
    let core_refs: Vec<&str> = cores.iter().map(|s| s.as_str()).collect();
    let n = core_refs.len();

    let trimmed_cmd = match core_refs.as_slice() {
        ["hey", "grim", rest @ ..] | ["grim", rest @ ..] => rest,
        other => other,
    };

    // 0) Standalone edit/selection/send commands (only when the utterance IS the command).
    let standalone_action = match trimmed_cmd {
        ["undo"] | ["undo", "that"] | ["delete", "that"] | ["scratch", "that"] => {
            Some(CommandAction::UndoLast)
        }
        ["select", "all"] => Some(CommandAction::SelectAll),
        ["copy", "that"] | ["copy", "all"] => Some(CommandAction::Copy),
        ["cut", "that"] => Some(CommandAction::Cut),
        ["paste", "that"] => Some(CommandAction::Paste),
        ["enter"]
        | ["inter"]
        | ["ender"]
        | ["return"]
        | ["press", "enter"]
        | ["hit", "enter"]
        | ["press", "inter"]
        | ["hit", "inter"]
        | ["press", "return"]
        | ["hit", "return"]
        | ["and", "enter"]
        | ["send"]
        | ["sent"]
        | ["sin"]
        | ["cent"]
        | ["submit"]
        | ["send", "it"]
        | ["send", "that"]
        | ["send", "this"]
        | ["send", "now"]
        | ["send", "message"]
        | ["send", "enter"]
        | ["enter", "send"]
        | ["go", "send"] => Some(CommandAction::SendNow),
        _ => None,
    };
    if let Some(action) = standalone_action {
        return ParsedCommand {
            text: String::new(),
            action,
        };
    }

    let meeting_action = match trimmed_cmd {
        ["meeting", "is", "on"]
        | ["the", "meeting", "is", "on"]
        | ["meetings", "on"]
        | ["meeting's", "on"]
        | ["meeting", "on"]
        | ["meeting", "started"]
        | ["turn", "on", "meeting"]
        | ["turn", "on", "meeting", "notes"]
        | ["start", "meeting"]
        | ["start", "the", "meeting"]
        | ["start", "a", "meeting"]
        | ["start", "meetings"]
        | ["start", "meeting", "notes"]
        | ["start", "recording"]
        | ["start", "recording", "meeting"]
        | ["start", "recording", "the", "meeting"]
        | ["record", "meeting"]
        | ["record", "the", "meeting"]
        | ["record", "this", "meeting"]
        | ["record", "call"]
        | ["record", "the", "call"]
        | ["record", "meeting", "notes"]
        | ["take", "meeting", "notes"] => Some(CommandAction::StartMeeting),
        ["meeting", "is", "over"]
        | ["the", "meeting", "is", "over"]
        | ["meetings", "over"]
        | ["meeting's", "over"]
        | ["meeting", "over"]
        | ["meeting", "ended"]
        | ["meeting", "is", "off"]
        | ["meeting", "off"]
        | ["stop", "meeting"]
        | ["stop", "the", "meeting"]
        | ["stop", "meetings"]
        | ["stop", "meeting", "notes"]
        | ["stop", "recording", "meeting"]
        | ["stop", "recording", "the", "meeting"]
        | ["end", "meeting"]
        | ["end", "the", "meeting"]
        | ["finish", "meeting"]
        | ["save", "meeting"]
        | ["save", "meeting", "notes"]
        | ["close", "meeting"] => Some(CommandAction::StopMeeting),
        _ => None,
    };
    if let Some(action) = meeting_action {
        return ParsedCommand {
            text: String::new(),
            action,
        };
    }

    // 1) Delayed send: "... [send [it|that|this]|enter|press enter|hit enter] [after|in]? <duration>"
    if let Some((mut cut_idx, dur)) = match_delayed_tail(&core_refs) {
        while let Some((prev_cut, prev_dur)) = match_delayed_tail(&core_refs[..cut_idx]) {
            if prev_dur != dur {
                break;
            }
            cut_idx = prev_cut;
        }
        let cut_byte = spans[cut_idx].0;
        let mut prefix = trim_cmd_prefix(&trimmed[..cut_byte]);
        if !prefix.contains(' ') && is_dotted_domain_token(&prefix).is_some() && prefix.ends_with('.') {
            prefix.pop();
        }
        return ParsedCommand {
            text: prefix,
            action: CommandAction::SendAfter(dur),
        };
    }

    // 2) Immediate send: "... [press enter | hit enter | press return | send it | send that | send now | enter | send]"
    const ENTER_DEV: &str = "\u{90f}\u{902}\u{91f}\u{930}";
    const SEND_DEV: &str = "\u{938}\u{947}\u{902}\u{921}";
    let is_enter_word = |w: &str| matches!(w, "enter" | "inter" | "ender" | ENTER_DEV);
    let is_send_word = |w: &str| matches!(w, "send" | SEND_DEV);

    let mut idx = n;
    loop {
        if idx >= 2
            && matches!(core_refs[idx - 2], "press" | "hit")
            && (is_enter_word(core_refs[idx - 1]) || core_refs[idx - 1] == "return")
        {
            idx -= 2;
        } else if idx >= 2
            && is_send_word(core_refs[idx - 2])
            && matches!(core_refs[idx - 1], "it" | "that" | "this" | "now" | "message")
        {
            idx -= 2;
        } else if idx >= 1 && (is_enter_word(core_refs[idx - 1]) || is_send_word(core_refs[idx - 1])) {
            idx -= 1;
        } else {
            break;
        }
    }

    if idx < n {
        let cut_byte = spans[idx].0;
        let mut prefix = trim_cmd_prefix(&trimmed[..cut_byte]);
        if !prefix.contains(' ') && is_dotted_domain_token(&prefix).is_some() && prefix.ends_with('.') {
            prefix.pop();
        }
        return ParsedCommand {
            text: prefix,
            action: CommandAction::SendNow,
        };
    }

    ParsedCommand {
        text: trimmed.to_string(),
        action: CommandAction::None,
    }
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
        assert_eq!(
            clean(
                "Technical rule said hello.",
                &cfg(&[("technical rule", "Technical Guruji")])
            ),
            "Technical Guruji said hello."
        );
        // Word boundaries prevent matching "grin" inside "grinning".
        assert_eq!(clean("keep grinning", &cfg(&[("grin", "Grim")])), "keep grinning");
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

    #[test]
    fn parses_immediate_voice_commands() {
        assert_eq!(
            parse_command("Hello Grim enter"),
            ParsedCommand {
                text: "Hello Grim".into(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            parse_command("Hello Grim, press enter."),
            ParsedCommand {
                text: "Hello Grim".into(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            parse_command("How are you? Send."),
            ParsedCommand {
                text: "How are you?".into(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            parse_command("Enter."),
            ParsedCommand {
                text: String::new(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            parse_command("He's inter."),
            ParsedCommand {
                text: "He's".into(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            parse_command("Hello \u{90f}\u{902}\u{91f}\u{930}"),
            ParsedCommand {
                text: "Hello".into(),
                action: CommandAction::SendNow,
            }
        );
        let cleaned = clean(
            "This text is written by Grim. Enter. Enter. Enter. Enter. Enter.",
            &cfg(&[]),
        );
        assert_eq!(cleaned, "This text is written by Grim. Enter.");
        assert_eq!(
            parse_command(&cleaned),
            ParsedCommand {
                text: "This text is written by Grim.".into(),
                action: CommandAction::SendNow,
            }
        );
        // 2x emphasis is preserved outside commands, 3+ loops collapse
        assert_eq!(clean("no no", &cfg(&[])), "no no");
        assert_eq!(clean("Don. Don. Don. Don.", &cfg(&[])), "Don.");
    }

    #[test]
    fn normalizes_spoken_links() {
        let c = cfg(&[]);
        assert_eq!(clean("GitHub, dot com", &c), "github.com");
        assert_eq!(clean("YouTube, .com", &c), "youtube.com");
        assert_eq!(clean("Google.com.", &c), "google.com");
        assert_eq!(clean("open YouTube, dot com.", &c), "open youtube.com.");
        assert_eq!(
            clean("YouTube.com slash feed", &c),
            "youtube.com/feed"
        );
        assert_eq!(
            clean("docs dot github dot com slash en", &c),
            "docs.github.com/en"
        );
        assert_eq!(
            clean("https colon slash slash github dot com", &c),
            "https://github.com"
        );
        assert_eq!(clean("google dot co dot in", &c), "google.co.in");
        assert_eq!(clean("localhost colon 3000", &c), "localhost:3000");
        // non-TLD "dot" in normal prose stays untouched
        assert_eq!(clean("put a dot on the page", &c), "put a dot on the page");
        // link + command works end-to-end
        let cleaned = clean("GitHub, dot com, enter.", &c);
        assert_eq!(
            parse_command(&cleaned),
            ParsedCommand {
                text: "github.com".into(),
                action: CommandAction::SendNow,
            }
        );
        let cleaned_yt = clean("YouTube.com, enter.", &c);
        assert_eq!(
            parse_command(&cleaned_yt),
            ParsedCommand {
                text: "youtube.com".into(),
                action: CommandAction::SendNow,
            }
        );
        // Trailing echo after command is deduplicated before command parsing
        let echoed_yt = clean("YouTube.com, enter. YouTube.com", &c);
        assert_eq!(echoed_yt, "youtube.com, enter.");
        assert_eq!(
            parse_command(&echoed_yt),
            ParsedCommand {
                text: "youtube.com".into(),
                action: CommandAction::SendNow,
            }
        );
        let echoed_split = clean("YouTube.com. Enter. YouTube.com", &c);
        assert_eq!(
            parse_command(&echoed_split),
            ParsedCommand {
                text: "youtube.com".into(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            clean("I checked GitHub. GitHub is down.", &c),
            "I checked GitHub. GitHub is down."
        );
    }

    #[test]
    fn parses_edit_and_context_features() {
        let c = cfg(&[]);
        assert_eq!(clean("Line one new line line two", &c), "Line one\nline two");
        assert_eq!(
            clean("Para one new paragraph para two", &c),
            "Para one\n\npara two"
        );
        assert_eq!(
            clean("Meet Monday, scratch that, Tuesday", &c),
            "Meet Tuesday"
        );
        assert_eq!(
            clean("Meet at 4 PM, wait no, 3 PM", &c),
            "Meet at 3 PM"
        );
        assert_eq!(
            clean("We ship Friday, actually no, Monday", &c),
            "We ship Monday"
        );
        let with_snip = TextConfig {
            snippets: vec![
                ("my email".into(), "arrav@example.com".into()),
                ("my github".into(), "https://github.com/ItzArrav".into()),
            ],
            ..TextConfig::default()
        };
        assert_eq!(
            clean("Send it to my email.", &with_snip),
            "Send it to arrav@example.com."
        );
        assert_eq!(clean("Check my GitHub", &with_snip), "Check https://github.com/ItzArrav");
        assert_eq!(
            parse_command("undo that."),
            ParsedCommand {
                text: String::new(),
                action: CommandAction::UndoLast,
            }
        );
        assert_eq!(
            parse_command("select all"),
            ParsedCommand {
                text: String::new(),
                action: CommandAction::SelectAll,
            }
        );
        assert_eq!(apply_context("git status.", AppProfile::Terminal), "git status");
        assert_eq!(apply_context("On my way.", AppProfile::Chat), "On my way");
        assert_eq!(
            apply_context("First line. Second line.", AppProfile::Chat),
            "First line. Second line."
        );
        assert_eq!(apply_context("On my way.", AppProfile::Document), "On my way.");
    }

    #[test]
    fn parses_delayed_voice_commands() {
        assert_eq!(
            parse_command("Hi bro send after 30 seconds."),
            ParsedCommand {
                text: "Hi bro".into(),
                action: CommandAction::SendAfter(Duration::from_secs(30)),
            }
        );
        assert_eq!(
            parse_command("See you soon, send in two minutes"),
            ParsedCommand {
                text: "See you soon".into(),
                action: CommandAction::SendAfter(Duration::from_secs(120)),
            }
        );
        assert_eq!(
            parse_command("Check in, send after twenty five seconds"),
            ParsedCommand {
                text: "Check in".into(),
                action: CommandAction::SendAfter(Duration::from_secs(25)),
            }
        );
        assert_eq!(
            parse_command("Ping them enter after half a minute."),
            ParsedCommand {
                text: "Ping them".into(),
                action: CommandAction::SendAfter(Duration::from_secs(30)),
            }
        );
        assert_eq!(
            parse_command("Scheduled test. Send one minute."),
            ParsedCommand {
                text: "Scheduled test.".into(),
                action: CommandAction::SendAfter(Duration::from_secs(60)),
            }
        );
        let looped = clean(
            "Hello there. Send in one minute. Send in one minute. Send in one minute. Send in one minute.",
            &cfg(&[]),
        );
        assert_eq!(
            parse_command(&looped),
            ParsedCommand {
                text: "Hello there.".into(),
                action: CommandAction::SendAfter(Duration::from_secs(60)),
            }
        );
    }

    #[test]
    fn leaves_non_command_sentences_alone() {
        assert_eq!(
            parse_command("Please enter your password"),
            ParsedCommand {
                text: "Please enter your password".into(),
                action: CommandAction::None,
            }
        );
        assert_eq!(
            parse_command("Send it to Graham"),
            ParsedCommand {
                text: "Send it to Graham".into(),
                action: CommandAction::None,
            }
        );
    }

    #[test]
    fn expands_inline_corrections_and_spoken_lists() {
        assert_eq!(
            clean("Meet at five or rather six.", &cfg(&[])),
            "Meet at six."
        );
        assert_eq!(
            clean("Tell John no wait Mike.", &cfg(&[])),
            "Tell Mike."
        );
        assert_eq!(
            clean(
                "Today's plan, first check email, second review the PR, third ship.",
                &cfg(&[]),
            ),
            "Today's plan:\n1. Check email\n2. Review the PR\n3. Ship."
        );
        assert_eq!(
            clean("Number one test locally, number two push the tag.", &cfg(&[])),
            "1. Test locally\n2. Push the tag."
        );
        assert_eq!(
            clean("Bullet point milk, bullet point eggs, bullet point bread", &cfg(&[])),
            "- Milk\n- Eggs\n- Bread"
        );
        let prose = "My first car was red, and my second car was blue.";
        assert_eq!(clean(prose, &cfg(&[])), prose);
    }

    #[test]
    fn parses_ai_rewrite_prefixes() {
        let (inst, body) = parse_ai_instruction("Rewrite formally: hey can we move the call to 3?");
        assert_eq!(inst.as_deref(), Some("Rewrite formally and professionally"));
        assert_eq!(body, "hey can we move the call to 3?");

        let (inst, body) = parse_ai_instruction("Make this a bullet list: milk eggs and bread");
        assert_eq!(inst.as_deref(), Some("Format this as clean Markdown bullet points"));
        assert_eq!(body, "milk eggs and bread");

        let (inst, body) = parse_ai_instruction("Make this concise.");
        assert_eq!(inst.as_deref(), Some("Make this concise and direct"));
        assert!(body.is_empty());

        let (inst, body) = parse_ai_instruction("Translate to Hindi.");
        assert_eq!(
            inst.as_deref(),
            Some("Translate cleanly into Hindi while preserving formatting")
        );
        assert!(body.is_empty());

        let (inst, body) = parse_ai_instruction("Regular dictation without prefix");
        assert_eq!(inst, None);
        assert_eq!(body, "Regular dictation without prefix");
    }

    #[test]
    fn parses_web_queries_and_per_app_styles() {
        let (url, label) = parse_web_query("Search Perplexity for rust vulkan shaders.").unwrap();
        assert_eq!(label, "Perplexity");
        assert_eq!(
            url,
            "https://www.perplexity.ai/search?q=rust+vulkan+shaders"
        );

        let (url, label) = parse_web_query("Google whisper v3 turbo").unwrap();
        assert_eq!(label, "Google");
        assert_eq!(url, "https://www.google.com/search?q=whisper+v3+turbo");

        let styles = vec![
            ("Chat".into(), "lowercase, casual".into()),
            ("Discord".into(), "lowercase, no period".into()),
            ("Gmail".into(), "formal email".into()),
        ];
        let matched = find_style("Discord", None, crate::foreground::AppProfile::Chat, &styles).unwrap();
        assert_eq!(matched, "lowercase, no period");
        assert_eq!(apply_local_style("Hey Team.", &matched), "hey team");
        let site_matched = find_style(
            "Chrome",
            Some("Gmail"),
            crate::foreground::AppProfile::Browser,
            &styles,
        )
        .unwrap();
        assert_eq!(site_matched, "formal email");
    }

    #[test]
    fn parses_meeting_voice_triggers() {
        let on1 = parse_command("Meeting is on.");
        assert_eq!(on1.action, CommandAction::StartMeeting);
        assert_eq!(on1.text, "");

        let on2 = parse_command("Grim, start the meeting.");
        assert_eq!(on2.action, CommandAction::StartMeeting);

        let on3 = parse_command("Record this meeting");
        assert_eq!(on3.action, CommandAction::StartMeeting);

        let off = parse_command("Meeting is over.");
        assert_eq!(off.action, CommandAction::StopMeeting);

        assert_eq!(parse_command("Sin.").action, CommandAction::SendNow);
        assert_eq!(parse_command("Inter.").action, CommandAction::SendNow);
        assert_eq!(
            parse_command("Hello bro send enter."),
            ParsedCommand {
                text: "Hello bro".into(),
                action: CommandAction::SendNow,
            }
        );
        assert_eq!(
            parse_command("Hi team send it after 30 seconds."),
            ParsedCommand {
                text: "Hi team".into(),
                action: CommandAction::SendAfter(Duration::from_secs(30)),
            }
        );
    }
}
