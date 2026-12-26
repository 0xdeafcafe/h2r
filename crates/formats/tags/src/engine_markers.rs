//! The model markers the game's own code asks for by name.

/// The marker names Halo 2's engine looks up by string IDs written in its
/// code, each through the marker lookup `0x000b8d30` (E, every use of the
/// string ID in the XBE; `docs/games/h1/objects/models-animation.md`, "Marker names"):
/// `left_hand` is where a thrown grenade leaves the hand (`0x000e7730`);
/// the others' call sites are listed there.
pub const ENGINE_MARKERS: &[&str] = &[
    "body",
    "bumper",
    "drop",
    "drop_left",
    "drop_right",
    "flashlight",
    "fp_body_cam",
    "ground_point",
    "head",
    "hover_thrusters",
    "left_hand",
    "melee",
    "primary_trigger",
];
