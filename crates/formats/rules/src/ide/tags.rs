//! The tag paths a string may be completed with where the script wants a
//! `tag`, `weapon`, `sound` or `music`.

use std::sync::OnceLock;

/// The tags a client knows of: what `complete_with` offers inside a string
/// literal at a `tag`, `weapon`, `sound` or `music` place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagCatalog {
    /// Weapon tag paths; the detail is the list's short name when the path
    /// is one of `weapons::LIST`.
    pub weapons: Vec<String>,
    /// Object tag paths with their group fourcc (`"vehi"`, `"weap"`,
    /// `"eqip"`).
    pub objects: Vec<(String, String)>,
    /// Sound tag paths.
    pub sounds: Vec<String>,
    /// Looping sound tag paths, which `music` plays.
    pub music: Vec<String>,
}

impl TagCatalog {
    /// The weapons a host gives (`weapons::LIST`) and the retail
    /// multiplayer vehicles and grenades; no sounds or music.
    pub fn stock() -> TagCatalog {
        const OBJECTS: &[(&str, &str)] = &[
            ("objects/vehicles/warthog/warthog", "vehi"),
            ("objects/vehicles/ghost/ghost", "vehi"),
            ("objects/vehicles/banshee/banshee", "vehi"),
            ("objects/vehicles/scorpion/scorpion", "vehi"),
            ("objects/vehicles/wraith/wraith", "vehi"),
            ("objects/vehicles/brute_chopper/brute_chopper", "vehi"),
            ("objects/weapons/grenade/frag_grenade/frag_grenade", "eqip"),
            ("objects/weapons/grenade/plasma_grenade/plasma_grenade", "eqip"),
        ];
        TagCatalog {
            weapons: crate::weapons::LIST.iter().map(|w| w.path.to_string()).collect(),
            objects: OBJECTS.iter().map(|(p, g)| (p.to_string(), g.to_string())).collect(),
            sounds: Vec::new(),
            music: Vec::new(),
        }
    }
}

pub(crate) fn stock() -> &'static TagCatalog {
    static STOCK: OnceLock<TagCatalog> = OnceLock::new();
    STOCK.get_or_init(TagCatalog::stock)
}
