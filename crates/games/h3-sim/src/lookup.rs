//! The marker lookup at object creation (docs/rewrites/h3-bipeds.md,
//! "Which objects"): a biped definition whose tag is in Halo 3's format
//! (`bipd·h3`, `sim_tags::formats`) carries Halo 3's data.

use sim_tags::formats::TagFormat;

/// Whether a definition in `format` has Halo 3's data.
pub fn has_data(format: TagFormat) -> bool {
    format == TagFormat::Halo3
}

/// Whether the definition `datum` of the loaded map has Halo 3's data
/// (the map's format table).
pub fn marked(datum: u32) -> bool {
    has_data(sim_tags::formats::of(datum))
}
