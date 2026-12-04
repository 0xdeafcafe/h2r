//! The names a new map's package and a campaign's folder use on disk, shared by
//! the game (`new_maps`, `campaign_cards`) and the commands that write them.

/// The Halo 2 title ID: the title data directory new maps install under.
pub const HALO2_TITLE: u32 = 0x4D53_0064;
/// Which package a directory holds: `source`, `map_id`, `map`.
pub const NEW_MAP_MARKER: &str = "h2recomp-map.toml";
/// Where a campaign's cards are, under its folder.
pub const CARDS_DIR: &str = "cards";
