//! How much of what it perceives an actor may act on.

/// The awareness from which an actor knows everything it perceives.
pub const FULL_AWARENESS: i16 = 3;
/// The update level from which a less aware actor knows some of it.
pub const PARTIAL_UPDATE_LEVEL: i16 = 4;

/// Each value is the row of the awareness rate table the actor reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerceptionKnowledge {
    Least = 0,
    Partial = 1,
    Full = 2,
}

/// The two levels of an actor, each read only when it is needed.
pub trait PerceptionLevels {
    type Error;

    fn awareness(&mut self) -> Result<i16, Self::Error>;
    fn update_level(&mut self) -> Result<i16, Self::Error>;
}

/// Awareness comes first. The update level only matters below it.
pub fn perception_knowledge<L: PerceptionLevels>(
    levels: &mut L,
) -> Result<PerceptionKnowledge, L::Error> {
    Ok(if levels.awareness()? >= FULL_AWARENESS {
        PerceptionKnowledge::Full
    } else if levels.update_level()? >= PARTIAL_UPDATE_LEVEL {
        PerceptionKnowledge::Partial
    } else {
        PerceptionKnowledge::Least
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Levels(i16, Option<i16>);

    impl PerceptionLevels for Levels {
        type Error = &'static str;

        fn awareness(&mut self) -> Result<i16, Self::Error> {
            Ok(self.0)
        }

        fn update_level(&mut self) -> Result<i16, Self::Error> {
            self.1.ok_or("unread")
        }
    }

    #[test]
    fn awareness_wins_and_leaves_the_update_level_unread() {
        use PerceptionKnowledge::{Full, Least, Partial};
        for (awareness, update, expected) in [
            (3, None, Ok(Full)),
            (i16::MAX, None, Ok(Full)),
            (2, None, Err("unread")),
            (2, Some(4), Ok(Partial)),
            (i16::MIN, Some(i16::MAX), Ok(Partial)),
            (0, Some(3), Ok(Least)),
            (0, Some(-1), Ok(Least)),
        ] {
            assert_eq!(
                perception_knowledge(&mut Levels(awareness, update)),
                expected
            );
        }
    }
}
