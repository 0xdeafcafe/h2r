//! The Disc tree and Quick Open use the same filters and ranking.

pub struct Query {
    terms: Vec<String>,
    groups: Vec<String>,
    maps: Vec<String>,
    /// The names of the fields a search of values keeps to.
    fields: Vec<String>,
    any: bool,
}

impl Query {
    pub fn parse(text: &str, any: bool) -> Self {
        let mut query = Self {
            terms: Vec::new(),
            groups: Vec::new(),
            maps: Vec::new(),
            fields: Vec::new(),
            any,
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
        query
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
        let name = name.to_lowercase();
        let path = path.to_lowercase().replace('/', "\\");
        let group = group.to_lowercase();
        let mut total = 0i32;
        let mut found = false;
        for term in &self.terms {
            let score = fuzzy(term, &name)
                .map(|s| s + 80)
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
