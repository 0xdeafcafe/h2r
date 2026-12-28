//! What stands where the words of a screen or a HUD do while it is looked at
//! outside the game: its words in one language, each text in whichever of
//! them is longest, the English drawn out as far as a translation may be, or
//! the string IDs themselves (docs/apps/studio/design/hud-ui.md, "Words").

use crate::localization::Language;

/// How much longer than the English [`stretched`] makes a text, in tenths.
const STRETCH: usize = 14;

/// Which words are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    /// Those of one language, and the English where it has none.
    In(Language),
    /// Each text in the language it is longest in.
    Longest,
    /// The English, drawn out by [`stretched`].
    Stretched,
    /// The names of the strings.
    Ids,
}

impl Default for Say {
    fn default() -> Self {
        Self::In(Language::English)
    }
}

impl Say {
    /// The language it is of, when it is one.
    pub fn language(self) -> Option<Language> {
        match self {
            Self::In(language) => Some(language),
            _ => None,
        }
    }

    /// The words of a string that `of` has in each language and `name` the
    /// name of. A string with no words anywhere has none, but for its name.
    pub fn words(self, of: &dyn Fn(Language) -> Option<String>, name: &dyn Fn() -> Option<String>) -> Option<String> {
        let english = || of(Language::English);
        match self {
            Self::In(language) => of(language).or_else(english),
            Self::Longest => {
                let mut longest: Option<String> = None;
                for words in Language::ALL.into_iter().filter_map(of) {
                    if longest.as_ref().is_none_or(|l| across(&words) > across(l)) {
                        longest = Some(words);
                    }
                }
                longest
            }
            Self::Stretched => english().map(|words| stretched(&words)),
            Self::Ids => name(),
        }
    }
}

/// Whether a character is as wide as two of the others.
fn is_wide(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x11ff | 0x2e80..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xff60)
}

/// About how wide `words` is, its widest line counted.
pub fn across(words: &str) -> usize {
    let line = |line: &str| line.chars().map(|c| 1 + usize::from(is_wide(c))).sum();
    words.split(['\r', '\n']).map(line).max().unwrap_or(0)
}

/// `words` drawn out to the length a translation may have, in letters every
/// font has: its vowels are said again until it is long enough. Icons and
/// what the game puts in stay as they are.
pub fn stretched(words: &str) -> String {
    let vowel = |c: char| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u');
    let vowels = words.chars().filter(|c| vowel(*c)).count();
    let letters = words.chars().filter(|c| c.is_alphabetic()).count();
    if letters == 0 {
        return words.to_owned();
    }
    let more = (letters * STRETCH).div_ceil(10) - letters;
    if vowels == 0 {
        return format!("{words}{}", "e".repeat(more));
    }
    let mut out = String::with_capacity(words.len() + more);
    let mut seen = 0;
    for c in words.chars() {
        out.push(c);
        if vowel(c) {
            // The nth vowel has its share, so that they come to `more`.
            let share = (seen + 1) * more / vowels - seen * more / vowels;
            out.extend(std::iter::repeat_n(c.to_ascii_lowercase(), share));
            seen += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(language: Language) -> Option<String> {
        match language {
            Language::English => Some("Start Game".to_owned()),
            Language::German => Some("Spiel jetzt starten".to_owned()),
            Language::Japanese => Some("\u{958b}\u{59cb}".to_owned()),
            _ => None,
        }
    }

    fn said(say: Say) -> Option<String> {
        say.words(&table, &|| Some("start_game".to_owned()))
    }

    #[test]
    fn each_way_has_its_own_words() {
        assert_eq!(said(Say::default()).as_deref(), Some("Start Game"));
        assert_eq!(said(Say::In(Language::German)).as_deref(), Some("Spiel jetzt starten"));
        assert_eq!(said(Say::In(Language::French)).as_deref(), Some("Start Game"), "it has none of its own");
        assert_eq!(said(Say::Longest).as_deref(), Some("Spiel jetzt starten"));
        assert_eq!(said(Say::Ids).as_deref(), Some("start_game"));
    }

    #[test]
    fn a_stretched_text_is_longer_by_as_much_every_time() {
        for (words, long) in [("Start Game", 14), ("Settings", 12), ("OK", 3)] {
            let out = stretched(words);
            assert_eq!(out.chars().count(), long, "{out}");
        }
        assert_eq!(stretched("5:00 \u{e100}"), "5:00 \u{e100}", "there is nothing to draw out");
        assert_eq!(across("ab\r\nabc"), 3);
        assert_eq!(across("\u{958b}\u{59cb}"), 4);
    }
}
