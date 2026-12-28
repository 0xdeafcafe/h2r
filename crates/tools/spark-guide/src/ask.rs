//! Which ready-made walk a question is about, by its words.

use crate::lines::{WALKS, Walk};

/// Words that say nothing of what is asked.
const SMALL: &str = " how do does i a an the to my can you me in on of it is with what where for and make get want please some this that one ";

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).filter(|w| !w.is_empty() && !SMALL.contains(&format!(" {w} "))).collect()
}

/// `warthogs` asks for a `warthog`, and `raising` for `raise`.
fn same(a: &str, b: &str) -> bool {
    let stem = |w: &str| {
        let w = w.strip_suffix("ing").or_else(|| w.strip_suffix("es")).or_else(|| w.strip_suffix('s')).unwrap_or(w);
        w.strip_suffix('e').unwrap_or(w).to_owned()
    };
    a == b || (a.len() > 3 && b.len() > 3 && stem(a) == stem(b))
}

/// The walk that answers `question`. None when no word of it is one's, or
/// two fit as well.
pub fn walk(question: &str) -> Option<&'static Walk> {
    let asked = words(question);
    let mut best: Vec<(usize, &'static Walk)> = WALKS.iter().map(|walk| {
        let has = |text: &str, w: &String| words(text).iter().any(|own| same(own, w));
        // A word of the title counts for more than one it is also asked with.
        (asked.iter().map(|w| if has(walk.title, w) { 3 } else { usize::from(has(walk.asked, w)) * 2 }).sum(), walk)
    }).filter(|(n, _)| *n > 0).collect();
    best.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    match best[..] {
        [] => None,
        [(a, _), (b, _), ..] if a == b => None,
        [(_, walk), ..] => Some(walk),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_find_a_walk_with_their_own_words() {
        for (asked, id) in [
            ("How do I put a warthog down?", "vehicle"), ("make a hill", "hill"), ("raising the terrain", "hill"),
            ("start a new level", "new-level"), ("make the battle rifle stronger", "damage"), ("change a weapon's damage", "damage"),
            ("add some grunts", "squad"), ("play on my iPhone", "device"), ("I want a cutscene", "cinematic"),
            ("record a sound", "sound"), ("how can I publish it", "publish"), ("paint grass", "paint"), ("make it sunset", "sky"),
            ("Play my level", "play"),
        ] {
            assert_eq!(walk(asked).map(|w| w.id), Some(id), "{asked}");
        }
    }

    #[test]
    fn what_he_has_no_walk_for_he_does_not_guess() {
        for asked in ["", "how do I", "why is the moon round", "undo"] {
            assert_eq!(walk(asked).map(|w| w.id), None, "{asked}");
        }
    }
}
