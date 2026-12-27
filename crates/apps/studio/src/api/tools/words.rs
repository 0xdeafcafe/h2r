//! Finding by plain words: which words of a question count, what else they
//! may be called here, and how well a text answers them.

/// Words of a question that say nothing about what is asked for.
const FILLERS: &[&str] = &[
    "a", "an", "and", "any", "are", "at", "be", "by", "can", "do", "does", "for", "from", "get", "give", "has", "have", "how", "i", "in", "is",
    "it", "its", "make", "me", "much", "my", "of", "on", "or", "set", "so", "some", "that", "the", "there", "this", "to", "too", "want", "what",
    "when", "where", "which", "with", "you", "change", "find", "show", "please",
];

/// What people call a thing, and the words the tags' fields and Studio's
/// methods use for it. The first list is any form of the asked word.
const MEANS: &[(&[&str], &[&str])] = &[
    (&["heavy", "heavier", "weight", "weigh", "weighs", "light", "lighter"], &["mass", "density"]),
    (&["fast", "faster", "slow", "slower", "quick", "quicker"], &["speed", "velocity", "acceleration"]),
    (&["strong", "stronger", "weak", "weaker", "tough", "tougher"], &["damage", "vitality", "health", "shield"]),
    (&["health", "hp", "hitpoints"], &["vitality", "health"]),
    (&["warm", "warmer", "cold", "colder", "evening", "dusk", "dawn", "daylight"], &["sky", "sun", "light", "colour", "environment"]),
    (&["color", "colors", "colour", "colours", "tint"], &["color", "colour", "tint"]),
    (&["bright", "brighter", "dark", "darker", "glow"], &["intensity", "brightness", "power", "light"]),
    (&["big", "bigger", "large", "larger", "small", "smaller", "size"], &["scale", "radius", "size"]),
    (&["ammo", "bullets", "clip", "magazine"], &["rounds", "magazine"]),
    (&["shoot", "shoots", "fire", "firing"], &["rounds per second", "firing", "projectile"]),
    (&["loud", "louder", "quiet", "quieter", "volume"], &["gain", "volume"]),
    (&["enemy", "enemies", "squad", "squads"], &["squad", "encounter", "actor"]),
    (&["appear", "appears", "spawn", "spawns", "respawn"], &["spawn", "respawn", "starting"]),
    (&["text", "words", "caption", "translation", "translate"], &["string", "text"]),
    (&["picture", "texture", "image"], &["bitmap", "picture"]),
    (&["model", "mesh", "shape"], &["model", "geometry"]),
    (&["bounce", "bouncy", "slippery", "grip"], &["friction", "restitution", "elasticity"]),
    (&["jump", "jumps", "higher"], &["jump", "height", "velocity"]),
    (&["fog", "mist", "haze"], &["fog", "mist", "atmosphere"]),
    (&["vehicle", "car", "jeep"], &["vehicle", "warthog"]),
    (&["undo", "revert"], &["undo", "revert"]),
];

/// The words of `query` that count, in small letters.
pub(crate) fn asked(query: &str) -> Vec<String> {
    let words = query.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(str::to_lowercase);
    let words: Vec<String> = words.collect();
    let kept: Vec<String> = words.iter().filter(|w| !FILLERS.contains(&w.as_str())).cloned().collect();
    // A question of fillers alone is asked as it is.
    if kept.is_empty() { words } else { kept }
}

/// `word`, then what else it may be called here.
pub(crate) fn meanings(word: &str) -> Vec<String> {
    let mut all = vec![word.to_owned()];
    if let Some(one) = word.strip_suffix('s').filter(|one| one.len() > 2 && !one.ends_with('s')) {
        all.push(one.to_owned());
    }
    for (forms, means) in MEANS {
        if forms.contains(&word) {
            all.extend(means.iter().map(|&m| m.to_owned()));
        }
    }
    let mut seen = Vec::new();
    all.retain(|w| !seen.contains(w) && {
        seen.push(w.clone());
        true
    });
    all
}

/// How well `name`, then `text`, answer the words: 0 for not at all. A word
/// itself counts more than another name for it, and the name more than the
/// text.
pub(crate) fn score(words: &[String], name: &str, text: &str) -> u32 {
    if words.is_empty() {
        return 0;
    }
    let (name, text) = (name.to_lowercase(), text.to_lowercase());
    let mut total = 0;
    let mut hit = 0;
    for word in words {
        let best = meanings(word)
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let by = if i == 0 { 3 } else { 2 };
                if has_word(&name, w) {
                    4 * by
                } else if name.contains(w.as_str()) {
                    3 * by
                } else if has_word(&text, w) {
                    by
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0);
        total += best;
        hit += u32::from(best > 0);
    }
    // One that answers every word goes before one that answers some well.
    if hit as usize == words.len() { total + 100 } else { total }
}

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        edge(text[..at].chars().next_back()) && edge(text[at + word.len()..].chars().next())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_its_words_that_count() {
        assert_eq!(asked("How heavy is the Warthog?"), ["heavy", "warthog"]);
        assert_eq!(asked("what is it"), ["what", "is", "it"]);
        assert!(asked("  ").is_empty());
    }

    #[test]
    fn a_plain_word_finds_what_the_field_is_called() {
        assert!(meanings("heavier").contains(&"mass".to_owned()));
        assert_eq!(meanings("squads")[..2], ["squads".to_owned(), "squad".to_owned()]);
        let heavy = asked("how heavy");
        assert!(score(&heavy, "mass", "") > 0);
        assert_eq!(score(&heavy, "seats", "who sits where"), 0);
    }

    #[test]
    fn the_name_and_every_word_go_first() {
        let words = asked("sky colour");
        let all = score(&words, "sky.set", "Set the colour of the sky");
        assert!(all > score(&words, "sky.get", "Read it"));
        assert!(score(&asked("sun"), "sun", "") > score(&asked("sun"), "other", "the sun"));
        assert_eq!(score(&asked("sun"), "sunken", "unsung"), 109);
    }
}
