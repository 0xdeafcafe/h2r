//! A building has one style: its pieces come from one level, or from
//! levels built by the same hands.

/// One style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Style {
    /// What a document stores.
    pub key: String,
    /// What the window shows.
    pub name: String,
    /// The disc maps its pieces come from.
    pub levels: Vec<String>,
    /// Words in a material's path that mark another builder's work in the
    /// same level: a piece mostly made of one is not of this style.
    pub without: Vec<String>,
}

/// A style with a name: key, name, levels, and words to leave out.
type Named = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const NAMED: &[Named] = &[
    (
        // The mossy stone and metal temples of Delta Halo. No other level uses
        // their materials for more than a few faces.
        "delta-stone",
        "Delta stone",
        &["05a_deltaapproach", "05b_deltatowers"],
        &["covenant", "human", "industrial"],
    ),
    (
        // The grey Forerunner halls of three multiplayer levels, each a whole
        // building with nothing cut off.
        "forerunner-halls",
        "Forerunner halls",
        &["lockout", "ascension", "beavercreek"],
        &[],
    ),
];

impl Style {
    pub fn new(key: &str, name: &str, levels: &[&str], without: &[&str]) -> Style {
        let owned = |words: &[&str]| words.iter().map(|w| w.to_string()).collect();
        Style {
            key: key.to_string(),
            name: name.to_string(),
            levels: owned(levels),
            without: owned(without),
        }
    }

    pub fn named(key: &str) -> Option<Style> {
        let (key, name, levels, without) = NAMED.iter().find(|row| row.0 == key)?;
        Some(Style::new(key, name, levels, without))
    }

    /// The style `level` belongs to: a named one, else the level's own with
    /// all of its materials.
    pub fn of_level(level: &str) -> Style {
        NAMED
            .iter()
            .find(|row| row.2.contains(&level))
            .and_then(|row| Style::named(row.0))
            .unwrap_or_else(|| Style::new(level, level, &[level], &[]))
    }

    pub fn has_level(&self, level: &str) -> bool {
        self.levels.iter().any(|l| l == level)
    }

    /// Whether a piece mostly made of `material` is of this style.
    pub fn has_material(&self, material: &str) -> bool {
        let name = material.to_ascii_lowercase();
        !self.without.iter().any(|w| name.contains(w.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_are_found_by_key_and_keep_other_builders_out() {
        let delta = Style::named("delta-stone").unwrap();
        assert!(delta.has_level("05a_deltaapproach") && !delta.has_level("07a_highcharity"));
        assert!(delta.has_material(r"shaders\deltatemple\stone_walls"));
        assert!(!delta.has_material(r"shaders\Covenant\panel"));
        assert_eq!(Style::named("boxes"), None);
        assert_eq!(Style::of_level("05a_deltaapproach"), delta);
        assert_eq!(Style::of_level("05b_deltatowers"), delta);
        assert_eq!(Style::of_level("zanzibar").levels, ["zanzibar"]);
    }
}
