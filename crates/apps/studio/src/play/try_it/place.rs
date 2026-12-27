//! Where a tag is tried in Studio's own game.

const SECTION: &str = "[Studio][TryIt]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Range,
    Level,
}

impl Place {
    pub const ALL: [Self; 2] = [Self::Range, Self::Level];

    pub fn id(self) -> &'static str {
        match self {
            Self::Range => "range",
            Self::Level => "level",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|place| place.id().eq_ignore_ascii_case(id))
    }

    pub fn ini(self) -> String {
        format!("{SECTION}\nPlace={}\n\n", self.id())
    }

    pub fn from_ini(ini: &str) -> Self {
        let mut section = false;
        for line in ini.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line == SECTION;
            } else if section && let Some(place) = line.strip_prefix("Place=") {
                return Self::parse(place).unwrap_or_default();
            }
        }
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_round_trips_in_its_own_section() {
        for place in Place::ALL {
            let ini = format!("[Studio][Preview]\nBackdrop=grid\nPlace=level\n\n{}", place.ini());
            assert_eq!(Place::from_ini(&ini), place);
        }
        assert_eq!(Place::Range.id(), "range");
        assert_eq!(Place::Level.ini(), "[Studio][TryIt]\nPlace=level\n\n");
        assert_eq!(Place::from_ini("[Studio][TryIt]\nPlace=Level\n"), Place::Level);
    }

    #[test]
    fn missing_or_unknown_place_defaults_to_the_range() {
        for ini in [
            "",
            "[Studio][Preview]\nPlace=level\n",
            "[Studio][TryIt]\n[Studio][Preview]\nPlace=level\n",
            "[Studio][TryIt]\nPlace=elsewhere\n",
        ] {
            assert_eq!(Place::from_ini(ini), Place::Range);
        }
    }
}
