//! The Disc tree and Quick Open use the same filters and ranking.
use std::borrow::Cow;

pub struct Query {
    terms: Vec<String>,
    groups: Vec<String>,
    maps: Vec<String>,
    /// The names of the fields a search of values keeps to.
    fields: Vec<String>,
    any: bool,
    /// The letters a tag must have to be found ([`letters`]).
    letters: u64,
}

/// Which letters `text` has, a bit for each. A tag without all of a word's
/// is not found by it, and every map's tags run to hundreds of thousands,
/// so a list keeps this beside each and most are passed over unread.
pub fn letters(text: &str) -> u64 {
    if !text.is_ascii() {
        // Another case of one may be an ASCII letter: leave it to the read.
        return u64::MAX;
    }
    text.bytes().fold(0, |bits, b| {
        bits | 1 << match b.to_ascii_lowercase() {
            c @ b'a'..=b'z' => c - b'a',
            c @ b'0'..=b'9' => 26 + c - b'0',
            b'_' => 36,
            b'\\' | b'/' => 37,
            _ => 38,
        }
    })
}

/// `text` in lower case with one kind of slash, as most names are already.
fn plain(text: &str) -> Cow<'_, str> {
    if text.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase() && b != b'/') {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.to_lowercase().replace('/', "\\"))
    }
}

/// Whether `word` is one of the words of `name`: `rifle` of `battle_rifle`.
fn has_word(word: &str, name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric()).any(|part| part == word)
}

impl Query {
    pub fn parse(text: &str, any: bool) -> Self {
        let mut query = Self {
            terms: Vec::new(),
            groups: Vec::new(),
            maps: Vec::new(),
            fields: Vec::new(),
            any,
            letters: 0,
        };
        for word in text.split_whitespace() {
            let word = word.to_lowercase();
            if let Some(group) = word.strip_prefix("group:") {
                if !group.is_empty() {
                    query.groups.push(group.to_owned());
                }
            } else if let Some(map) = word.strip_prefix("in:") {
                if !map.is_empty() {
                    query.maps.push(map.to_owned());
                }
            } else if let Some(field) = word.strip_prefix("field:") {
                if !field.is_empty() {
                    query.fields.push(field.to_owned());
                }
            } else {
                query.terms.push(word);
            }
        }
        if !any {
            // A letter outside ASCII is looked for by reading.
            query.letters = query.terms.iter().filter(|term| term.is_ascii()).fold(0, |bits, term| bits | letters(term));
        }
        query
    }

    /// Whether a tag of these [`letters`] can be found at all.
    pub fn may_find(&self, letters: u64) -> bool {
        self.letters & !letters == 0
    }

    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    /// Whether it asks for fields by name, so that no words are needed.
    pub fn names_fields(&self) -> bool {
        !self.fields.is_empty()
    }

    pub fn includes_field(&self, name: &str) -> bool {
        self.fields.is_empty() || self.fields.iter().any(|field| field.eq_ignore_ascii_case(name))
    }

    pub fn includes_map(&self, map: &str) -> bool {
        self.maps.is_empty() || {
            let map = map.to_lowercase();
            self.maps.iter().any(|filter| map.contains(filter))
        }
    }

    pub fn includes(&self, map: &str, group: &str) -> bool {
        self.includes_map(map)
            && (self.groups.is_empty()
                || self
                    .groups
                    .iter()
                    .any(|filter| group.eq_ignore_ascii_case(filter)))
    }

    /// Exact and contiguous names rank above path fragments and initialisms.
    /// A filter always applies, including when matching any of the free terms.
    pub fn score(&self, name: &str, path: &str, group: &str, map: &str) -> Option<i32> {
        if !self.includes(map, group) {
            return None;
        }
        if self.terms.is_empty() {
            return Some(0);
        }
        let (name, path, group) = (plain(name), plain(path), plain(group));
        let mut total = 0i32;
        let mut found = false;
        for term in &self.terms {
            // A whole word of the name finds it as well as its start does.
            let score = fuzzy(term, &name)
                .map(|s| 80 + if s < 400 && has_word(term, &name) { 400 } else { s })
                .max(fuzzy(term, &path))
                .max(fuzzy(term, &group));
            match score {
                Some(s) => {
                    total = total.saturating_add(s);
                    found = true;
                }
                None if !self.any => return None,
                None => {}
            }
        }
        found.then_some(total)
    }
}

/// Characters must appear in order. Start-of-word and adjacent characters
/// make abbreviations such as "brfl" find "battle_rifle".
fn fuzzy(needle: &str, hay: &str) -> Option<i32> {
    if hay == needle {
        return Some(500);
    }
    if hay.starts_with(needle) {
        return Some(400);
    }
    if hay.contains(needle) {
        return Some(300);
    }
    let mut wanted = needle
        .chars()
        .map(|c| if c == '/' { '\\' } else { c })
        .peekable();
    let mut boundary = true;
    let mut adjacent = false;
    let mut bonus = 0;
    for c in hay.chars() {
        if wanted.peek() == Some(&c) {
            wanted.next();
            bonus += if boundary {
                6
            } else if adjacent {
                3
            } else {
                0
            };
            if wanted.peek().is_none() {
                return Some(100 + bonus.min(90));
            }
            adjacent = true;
        } else {
            adjacent = false;
        }
        boundary = !c.is_alphanumeric();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_leaf_matches_and_finds_paths_groups_and_abbreviations() {
        let rifle = Query::parse("rifle", false);
        let score = |s: &str, p: &str| rifle.score(s, p, "weap", "lockout").unwrap();
        assert!(score("Rifle", "Rifle") > score("Battle Rifle", "Battle Rifle"));
        assert!(score("Battle Rifle", "Battle Rifle") > score("Barrel", "weapons/rifle/barrel"));
        let q = Query::parse("BRfl group:WeAp IN:Lock", false);
        assert!(q.score("Battle Rifle", "", "weap", "lockout").is_some());
        assert!(q.score("Battle Rifle", "", "itmc", "lockout").is_none());
        assert!(
            q.score("Battle Rifle", "", "weap", "burial_mounds")
                .is_none()
        );
        assert!(
            Query::parse("wP", false)
                .score("", "", "weap", "")
                .is_some()
        );
        assert!(
            Query::parse("fb", false)
                .score("brief", "", "", "")
                .is_none()
        );
    }

    #[test]
    fn a_whole_word_of_a_name_finds_it_as_well_as_its_start() {
        let q = Query::parse("rifle", false);
        let score = |name: &str| q.score(name, "", "", "").unwrap();
        assert_eq!(score("battle_rifle"), score("rifle_melee"));
        assert!(score("rifle") > score("battle_rifle"));
        assert!(score("battle_rifle") > score("trifles"));
    }

    #[test]
    fn a_tag_passed_over_by_its_letters_is_never_one_that_is_found() {
        let tags = ["battle_rifle", "Objects/Weapons\\Rifle", "FX 2", "caf\u{e9}", "\u{212a}elvin"];
        for words in ["rifle", "brfl", "BRFL", "s/w", "2", "fx 2", "caf\u{e9}", "kelvin", "zz"] {
            let q = Query::parse(words, false);
            for tag in tags {
                assert!(q.may_find(letters(tag)) || q.score(tag, tag, "", "").is_none(), "{words} in {tag}");
            }
        }
        assert!(!Query::parse("warthog", false).may_find(letters("battle_rifle")));
        assert!(Query::parse("warthog rifle", true).may_find(letters("battle_rifle")), "any of the words may be the one");
    }

    #[test]
    fn filters_apply_to_any_as_well_as_all_words() {
        let matches = |words: &str, any| {
            Query::parse(words, any)
                .score("Rifle", "objects/rifle", "weap", "zanzibar")
                .is_some()
        };
        assert!(matches("rifle plasma group:weap", true));
        assert!(!matches("rifle plasma group:weap", false));
        assert!(!matches("rifle plasma group:scnr", true));
        assert!(matches("in:zanz group:scnr group:weap", false));
        assert!(matches("   ", false));
    }
}
