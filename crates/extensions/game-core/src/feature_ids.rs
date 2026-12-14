//! The ids of the features that other features order their hooks around
//! (docs/dev/crate-structure.md, "The `game` split"). The owners define
//! their `FEATURE` from these, and the features that run after them name the
//! id here, not the owner's module.

/// Halo 1 help and objectives (`h1_hud_text`).
pub const H1_HUD_TEXT: &str = "h1-hud-text";

/// Local Forge monitor and Objects tool (`forge_glue`);
/// `H2_FEATURES=-forge` turns it off.
pub const FORGE: &str = "forge";

/// Superbounce's Pogo Stick (`pogo_mode`); `H2_FEATURES=-pogo` turns it off.
pub const POGO: &str = "pogo";

/// The headset's middle-finger gesture (`middle_finger`, in `game-vr`);
/// `H2_FEATURES=-middle-finger` turns it off. Its tick hook re-enters the
/// tick, so the tick hooks that should run in the tick it runs order after
/// it.
pub const MIDDLE_FINGER: &str = "middle-finger";

/// Rules scripts (`rules::feature`, in `game-rules`).
pub const RULES: &str = "rules";
