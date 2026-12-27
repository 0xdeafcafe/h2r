//! Saved campaign settings. Solo and cooperative play use the same bounds.

pub const LEGENDARY: i32 = 3;

#[derive(Clone, Copy)]
pub struct Difficulty {
    pub level: i32,
    pub below_minimum: bool,
}

pub fn difficulty(requested: i32) -> Difficulty {
    Difficulty {
        level: requested.clamp(0, LEGENDARY),
        below_minimum: requested < 0,
    }
}

/// A nonnegative request first selects Legendary, then commits the
/// requested level if it fits. The two stores are observable separately.
pub struct DifficultyChange {
    pub initial: Difficulty,
    pub replacement: Option<i32>,
    pub dirty: bool,
}

pub fn change_difficulty(requested: i32) -> DifficultyChange {
    let bounded = difficulty(requested);
    DifficultyChange {
        initial: Difficulty {
            level: if bounded.below_minimum {
                bounded.level
            } else {
                LEGENDARY
            },
            below_minimum: bounded.below_minimum,
        },
        replacement: (bounded.level == requested).then_some(requested),
        dirty: true,
    }
}

/// Nonzero defaults in a freshly cleared set of preferences.
pub struct Defaults {
    pub selection: i32,
    pub saved_slots: [i32; 2],
    pub difficulty: i32,
    pub dirty: bool,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            selection: 8,
            saved_slots: [-1; 2],
            difficulty: 1,
            dirty: true,
        }
    }
}
