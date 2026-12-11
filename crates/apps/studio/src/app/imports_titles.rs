//! Titles and groups of the maps the Imports view lists
//! (docs/apps/studio/imports.md, "Titles and groups"): the game's own name
//! of a map instead of its file stem, and whether it is a campaign mission,
//! a multiplayer map or one of the files that are neither (the menus and the
//! shared resources). A static table of the shipped maps; a stem it does not
//! know reads as its prettified stem, and its group from the store's level
//! entry when there is one.
use h1_store::key::Game;

/// Where a map is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Campaign,
    Multiplayer,
    /// The menus and the shared resources: files that are not a level.
    Other,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Campaign, Group::Multiplayer, Group::Other];

    pub fn id(self) -> &'static str {
        match self {
            Group::Campaign => "campaign",
            Group::Multiplayer => "multiplayer",
            Group::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Group::Campaign => "Campaign",
            Group::Multiplayer => "Multiplayer",
            Group::Other => "Other",
        }
    }
}

type Table = [(&'static str, &'static str)];

/// Halo 1 campaign missions (Xbox, PC and Custom Edition share them).
const H1_CAMPAIGN: &Table = &[
    ("a10", "Pillar of Autumn"),
    ("a30", "Halo"),
    ("a50", "Truth and Reconciliation"),
    ("b30", "The Silent Cartographer"),
    ("b40", "Assault on the Control Room"),
    ("c10", "343 Guilty Spark"),
    ("c20", "The Library"),
    ("c40", "Two Betrayals"),
    ("d20", "Keyes"),
    ("d40", "The Maw"),
];

const H1_MULTIPLAYER: &Table = &[
    ("beavercreek", "Battle Creek"),
    ("bloodgulch", "Blood Gulch"),
    ("boardingaction", "Boarding Action"),
    ("carousel", "Derelict"),
    ("chillout", "Chill Out"),
    ("damnation", "Damnation"),
    ("dangercanyon", "Danger Canyon"),
    ("deathisland", "Death Island"),
    ("gephyrophobia", "Gephyrophobia"),
    ("hangemhigh", "Hang 'Em High"),
    ("icefields", "Ice Fields"),
    ("infinity", "Infinity"),
    ("longest", "Longest"),
    ("prisoner", "Prisoner"),
    ("putput", "Chiron TL-34"),
    ("ratrace", "Rat Race"),
    ("sidewinder", "Sidewinder"),
    ("timberland", "Timberland"),
    ("wizard", "Wizard"),
];

const H3_CAMPAIGN: &Table = &[
    ("005_intro", "Introduction"),
    ("010_jungle", "Sierra 117"),
    ("020_base", "Crow's Nest"),
    ("030_outskirts", "Tsavo Highway"),
    ("040_voi", "The Storm"),
    ("050_floodvoi", "Floodgate"),
    ("070_waste", "The Ark"),
    ("100_citadel", "The Covenant"),
    ("110_hc", "Cortana"),
    ("120_halo", "Halo"),
    ("130_epilogue", "Epilogue"),
];

const H3_MULTIPLAYER: &Table = &[
    ("chill", "Narrows"),
    ("construct", "Construct"),
    ("cyberdyne", "The Pit"),
    ("deadlock", "High Ground"),
    ("guardian", "Guardian"),
    ("isolation", "Isolation"),
    ("riverworld", "Valhalla"),
    ("shrine", "Sandtrap"),
    ("snowbound", "Snowbound"),
    ("zanzibar", "Last Resort"),
];

/// The files that are no level: the menus and the shared resources.
const OTHER: &Table = &[
    ("ui", "Menus and interface"),
    ("mainmenu", "Main menu"),
    ("campaign", "Campaign shared resources"),
    ("shared", "Shared resources"),
    ("single_player_shared", "Campaign shared resources"),
    ("bitmaps", "Shared bitmaps"),
    ("sounds", "Shared sounds"),
];

fn find(table: &Table, stem: &str) -> Option<&'static str> {
    table.iter().find(|(s, _)| *s == stem).map(|(_, t)| *t)
}

fn tables(game: Game) -> (&'static Table, &'static Table) {
    match game {
        Game::Halo3 => (H3_CAMPAIGN, H3_MULTIPLAYER),
        _ => (H1_CAMPAIGN, H1_MULTIPLAYER),
    }
}

/// A shipped Halo 1 mission's stem: a letter a to d and two digits.
fn h1_mission_stem(stem: &str) -> bool {
    let b = stem.as_bytes();
    b.len() == 3 && (b'a'..=b'd').contains(&b[0]) && b[1].is_ascii_digit() && b[2].is_ascii_digit()
}

/// A Halo 3 mission's stem: three digits, an underscore and a name.
fn h3_mission_stem(stem: &str) -> bool {
    let b = stem.as_bytes();
    b.len() > 4 && b[..3].iter().all(u8::is_ascii_digit) && b[3] == b'_'
}

/// The group of `stem`: the table, else the store's level `kind`
/// (`campaign` or `multiplayer`), else the stem's shape, else Other.
pub fn group_of(game: Game, stem: &str, kind: Option<&str>) -> Group {
    let stem = stem.to_ascii_lowercase();
    if find(OTHER, &stem).is_some() {
        return Group::Other;
    }
    let (campaign, multiplayer) = tables(game);
    if find(campaign, &stem).is_some() {
        return Group::Campaign;
    }
    if find(multiplayer, &stem).is_some() {
        return Group::Multiplayer;
    }
    match kind {
        Some("campaign") => return Group::Campaign,
        Some("multiplayer") => return Group::Multiplayer,
        _ => {}
    }
    let mission = if game == Game::Halo3 { h3_mission_stem(&stem) } else { h1_mission_stem(&stem) };
    if mission { Group::Campaign } else { Group::Other }
}

/// The game's name of `stem`, else the stem prettified (`dark_forest` is
/// `Dark forest`; a Halo 3 mission's number is dropped).
pub fn title_of(game: Game, stem: &str) -> String {
    let stem = stem.to_ascii_lowercase();
    let (campaign, multiplayer) = tables(game);
    if let Some(t) = find(OTHER, &stem).or_else(|| find(campaign, &stem)).or_else(|| find(multiplayer, &stem)) {
        return t.to_owned();
    }
    let bare = if game == Game::Halo3 && h3_mission_stem(&stem) { &stem[4..] } else { stem.as_str() };
    let spaced = bare.replace('_', " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => stem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_maps_have_their_games_names() {
        assert_eq!(title_of(Game::Halo1, "b30"), "The Silent Cartographer");
        assert_eq!(title_of(Game::Halo1, "bloodgulch"), "Blood Gulch");
        assert_eq!(title_of(Game::Halo3, "guardian"), "Guardian");
        assert_eq!(title_of(Game::Halo3, "010_jungle"), "Sierra 117");
    }

    #[test]
    fn an_unknown_stem_is_prettified() {
        assert_eq!(title_of(Game::Halo1, "dark_forest"), "Dark forest");
        assert_eq!(title_of(Game::Halo3, "150_new_level"), "New level");
    }

    #[test]
    fn maps_fall_into_campaign_multiplayer_or_other() {
        assert_eq!(group_of(Game::Halo1, "a10", None), Group::Campaign);
        assert_eq!(group_of(Game::Halo1, "bloodgulch", None), Group::Multiplayer);
        assert_eq!(group_of(Game::Halo3, "005_intro", None), Group::Campaign);
        assert_eq!(group_of(Game::Halo3, "chill", None), Group::Multiplayer);
        for stem in ["ui", "mainmenu", "campaign"] {
            assert_eq!(group_of(Game::Halo3, stem, Some("multiplayer")), Group::Other, "{stem}");
        }
        // Not in the table: the store's kind decides, else the stem's shape, else Other.
        assert_eq!(group_of(Game::Halo1, "my_map", Some("multiplayer")), Group::Multiplayer);
        assert_eq!(group_of(Game::Halo1, "a99", None), Group::Campaign);
        assert_eq!(group_of(Game::Halo1, "my_map", None), Group::Other);
    }
}
