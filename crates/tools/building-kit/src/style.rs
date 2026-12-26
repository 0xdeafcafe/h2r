//! A building has one style: its pieces come from one level, or from
//! levels built by the same hands.

/// One style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Style {
    /// What a document stores.
    pub key: &'static str,
    /// What the window shows.
    pub name: &'static str,
    /// The disc maps its pieces come from.
    pub levels: &'static [&'static str],
    /// Words in a material's path that mark another builder's work in the
    /// same level: a piece mostly made of one is not of this style.
    pub without: &'static [&'static str],
}

/// The mossy stone temples of Delta Halo.
pub const DELTA_STONE: Style = Style {
    key: "delta-stone",
    name: "Delta stone",
    levels: &["05a_deltaapproach"],
    without: &["covenant", "human", "industrial", "tech"],
};

/// Every style.
pub const STYLES: &[Style] = &[DELTA_STONE];

impl Style {
    pub fn named(key: &str) -> Option<&'static Style> {
        STYLES.iter().find(|s| s.key == key)
    }

    pub fn has_level(&self, level: &str) -> bool {
        self.levels.contains(&level)
    }

    /// Whether a piece mostly made of `material` is of this style.
    pub fn has_material(&self, material: &str) -> bool {
        let name = material.to_ascii_lowercase();
        !self.without.iter().any(|w| name.contains(w))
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
    }
}
