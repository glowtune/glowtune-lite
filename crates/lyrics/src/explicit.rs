//! "Hide explicit words" for lyrics drawn natively: the same lists and rules
//! as `app/src/lib/clean.ts` (keep them in step). Keeps the first letter so
//! lines still read: "f***", "s***".
//!
//!   ROOTS  match as word starts with any ending: "fuck" → fucking, fucked…
//!   WORDS  match only as whole words (plus a plural "s"): "ass" but not "class"

const ROOTS: &[&str] = &[
    "fuck",
    "motherfuck",
    "fck",
    "fuk",
    "shit",
    "bitch",
    "bullshit",
    "cunt",
    "nigg",
    "dickhead",
    "pussy",
    "asshole",
    "bastard",
    "whore",
    "slut",
    "faggot",
    "retard",
    "cock",
    "jackass",
    // Punjabi / Hindi (romanized)
    "bhenchod",
    "behenchod",
    "bhanchod",
    "madarchod",
    "maderchod",
    "chutiya",
    "chutiye",
    "chootiya",
    "bhosdi",
    "bhosad",
    "gaand",
    "gandu",
    "lund",
    "lauda",
    "lavda",
    "randi",
    "harami",
    "kamina",
    "kanjar",
    "kutti",
    "teri maa",
    "pencho",
    "penchod",
];
const WORDS: &[&str] = &[
    "ass", "dick", "hoe", "tits", "twat", "prick", "mc", "bc", "fu", "wtf", "stfu",
];

fn letter_or_number(c: char) -> bool {
    c.is_alphanumeric()
}

/// Length (in chars) of `word` at `at`, ignoring case, or None.
fn starts_with(chars: &[char], at: usize, word: &str) -> Option<usize> {
    let mut i = at;
    for w in word.chars() {
        let c = *chars.get(i)?;
        if !c.to_lowercase().eq(w.to_lowercase()) {
            return None;
        }
        i += 1;
    }
    Some(i - at)
}

/// The JS regex: the first alternative that matches at `at` wins.
fn match_at(chars: &[char], at: usize) -> Option<usize> {
    for root in ROOTS {
        if let Some(n) = starts_with(chars, at, root) {
            let mut end = at + n;
            while chars.get(end).is_some_and(|c| c.is_alphabetic()) {
                end += 1;
            }
            return Some(end - at);
        }
    }
    let free = |i: usize| chars.get(i).is_none_or(|c| !letter_or_number(*c));
    for word in WORDS {
        if let Some(n) = starts_with(chars, at, word) {
            let end = at + n;
            // `s?` is greedy, then backs off.
            if chars.get(end).is_some_and(|c| c.eq_ignore_ascii_case(&'s')) && free(end + 1) {
                return Some(n + 1);
            }
            if free(end) {
                return Some(n);
            }
        }
    }
    None
}

/// The line with explicit words masked.
pub fn clean(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let starts_word = i == 0 || !letter_or_number(chars[i - 1]);
        if starts_word && let Some(n) = match_at(&chars, i) {
            out.push(chars[i]);
            for &c in &chars[i + 1..i + n] {
                out.push(if c == ' ' { ' ' } else { '*' });
            }
            i += n;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn masks_like_the_page() {
        assert_eq!(clean("Fucking hell"), "F****** hell");
        assert_eq!(clean("class assume ass asses"), "class assume a** asses");
        assert_eq!(clean("my tits, wtf!"), "my t***, w**!");
        assert_eq!(clean("teri maa di"), "t*** *** di");
        assert_eq!(clean("bullshit"), "b*******");
        assert_eq!(clean("ਤੇਰੇ ਬਿਨਾ"), "ਤੇਰੇ ਬਿਨਾ");
        assert_eq!(clean("asshole"), "a******");
    }
}
