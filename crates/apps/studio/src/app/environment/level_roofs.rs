//! How many places of the level stay dry under its roofs when something falls
//! (docs/apps/studio/weather.md, "How it works"): what a build of the level
//! as it is saved finds, counted on a thread of its own.

#[cfg(feature = "native")]
use std::hash::{DefaultHasher, Hash, Hasher};

#[cfg(feature = "native")]
use super::level_docs::Of;
use crate::App;

/// The dry places of the open level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dry {
    Counting,
    /// How many a map is given.
    Places(usize),
    /// They could not be counted, and why.
    Unknown(String),
}

impl Dry {
    /// As the pane's row has it.
    pub fn said(&self) -> String {
        match self {
            Dry::Counting => "Counting".to_owned(),
            Dry::Places(1) => "1 place".to_owned(),
            Dry::Places(n) => format!("{n} places"),
            Dry::Unknown(why) => why.clone(),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The browser has no thread to count them on.
    #[cfg(not(feature = "native"))]
    pub fn sky_dry(&mut self) -> Option<Dry> {
        None
    }

    /// The dry places of the level under its weather. None with nothing that
    /// falls.
    #[cfg(feature = "native")]
    pub fn sky_dry(&mut self) -> Option<Dry> {
        let sky = self.level_sky()?;
        ::workspace::falling(sky).0?;
        let also = sky.weather.dry.clone();
        let source = self.session.source()?.clone();
        let mut hash = DefaultHasher::new();
        serde_json::to_string(&also).ok()?.hash(&mut hash);
        let of = Of { rev: [hash.finish(), self.session.world_rev()], fine: true };
        let roofs = &mut self.pairing.environment.own.roofs;
        roofs.poll();
        if roofs.wants(of) {
            roofs.start(of, move || {
                let mut map = source.open().map_err(|e| e.to_string())?;
                ::workspace::dry_places(&mut map, &also)
            });
        }
        if roofs.busy() {
            crate::perf::keep_drawing("the dry places are counted");
        }
        Some(match (&roofs.failed, roofs.made) {
            (Some(why), _) => Dry::Unknown(why.clone()),
            (None, Some(n)) => Dry::Places(n),
            (None, None) => Dry::Counting,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_is_said_and_none_is_made_up() {
        assert_eq!(Dry::Counting.said(), "Counting");
        assert_eq!(Dry::Places(1).said(), "1 place");
        assert_eq!(Dry::Places(14).said(), "14 places");
    }
}
