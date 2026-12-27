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
}

/// The switch belongs to the range even while the open level is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TryOptions {
    pub place: Place,
    pub effects: bool,
}

impl Default for TryOptions {
    fn default() -> Self {
        Self { place: Place::Range, effects: true }
    }
}

impl TryOptions {
    pub fn ini(self) -> String {
        format!("{SECTION}\nPlace={}\nEffects={}\n\n", self.place.id(), self.effects)
    }

    pub fn from_ini(ini: &str) -> Self {
        let mut options = Self::default();
        let mut section = false;
        for line in ini.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line == SECTION;
            } else if section && let Some(place) = line.strip_prefix("Place=") {
                options.place = Place::parse(place).unwrap_or_default();
            } else if section && let Some(value) = line.strip_prefix("Effects=") {
                options.effects = value.parse().unwrap_or(true);
            }
        }
        options
    }

    /// Sample accessibility on the UI thread, before the build moves to a worker.
    pub(super) fn for_trial(self, reduced: bool) -> Effects {
        match (self.place, self.effects, reduced) {
            (Place::Level, ..) | (_, false, _) => Effects::Off,
            (_, true, true) => Effects::Glow,
            (_, true, false) => Effects::Full,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Effects {
    #[default]
    Off,
    Glow,
    Full,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_round_trips_in_its_own_section() {
        for place in Place::ALL {
            for effects in [false, true] {
                let options = TryOptions { place, effects };
                let ini = format!("[Studio][Preview]\nEffects=false\nPlace=level\n\n{}", options.ini());
                assert_eq!(TryOptions::from_ini(&ini), options);
            }
        }
        let level = TryOptions::from_ini("[Studio][TryIt]\nPlace=Level\n");
        assert_eq!(level, TryOptions { place: Place::Level, effects: true });
        assert_eq!(level.for_trial(false), Effects::Off);
        assert_eq!(level.for_trial(true), Effects::Off);
        assert_eq!(TryOptions::default().for_trial(false), Effects::Full);
        assert_eq!(TryOptions::default().for_trial(true), Effects::Glow);
        assert_eq!(TryOptions { effects: false, ..Default::default() }.for_trial(true), Effects::Off);
    }

    #[test]
    fn missing_or_unknown_place_defaults_to_the_range() {
        for ini in [
            "",
            "[Studio][Preview]\nPlace=level\n",
            "[Studio][TryIt]\n[Studio][Preview]\nPlace=level\n",
            "[Studio][TryIt]\nPlace=elsewhere\n",
        ] {
            assert_eq!(TryOptions::from_ini(ini), TryOptions::default());
        }
    }
}
