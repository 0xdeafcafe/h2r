//! What the Firefight kit carries, in the order it lets go of it
//! (`firefight_kit::retail`). An editor lists a squad's classes by it.

/// What an entry of the keep order is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The authored Elite (palette row 0).
    Elite,
    /// A class the kit takes from a map of the disc.
    Class,
    /// A vehicle a squad arrives in (the Phantom, the Pelican, the pod):
    /// the kit's own, not a class, but it costs tag headroom as one.
    Vehicle,
}

/// Everything the kit may spend headroom on, in keep order: the last is
/// the first cut. A set names the classes it needs, and a kit that cut one
/// refuses the set by name (`crate::Refusal::CutClass`). The Flood and
/// human classes and the vehicles come before the Covenant table, which is
/// cut first; the vehicles are cut before the first Flood class.
pub const KEEP_ORDER: [(&str, Keep); 13] = [
    ("elite", Keep::Elite),
    ("flood_combat_human", Keep::Class),
    ("marine", Keep::Class),
    ("pod", Keep::Vehicle),
    ("phantom", Keep::Vehicle),
    ("pelican", Keep::Vehicle),
    ("flood_combat_elite", Keep::Class),
    ("flood_carrier", Keep::Class),
    ("grunt", Keep::Class),
    ("jackal", Keep::Class),
    ("drone", Keep::Class),
    ("brute", Keep::Class),
    ("hunter", Keep::Class),
];
