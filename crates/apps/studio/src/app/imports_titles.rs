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
    ("005_intro", "Arrival"),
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

/// The disc's, then those that were downloaded: a loose map's file does not
/// say what the menu calls it.
const H3_MULTIPLAYER: &Table = &[
    ("chill", "Narrows"),
    ("construct", "Construct"),
    ("cyberdyne", "The Pit"),
    ("deadlock", "High Ground"),
    ("guardian", "Guardian"),
    ("isolation", "Isolation"),
    ("riverworld", "Valhalla"),
    ("salvation", "Epitaph"),
    ("shrine", "Sandtrap"),
    ("snowbound", "Snowbound"),
    ("zanzibar", "Last Resort"),
    ("armory", "Rat's Nest"),
    ("bunkerworld", "Standoff"),
    ("chillout", "Cold Storage"),
    ("descent", "Assembly"),
    ("docks", "Longshore"),
    ("fortress", "Citadel"),
    ("ghosttown", "Ghost Town"),
    ("lockout", "Blackout"),
    ("midship", "Heretic"),
    ("sandbox", "Sandbox"),
    ("sidewinder", "Avalanche"),
    ("spacecamp", "Orbital"),
    ("warehouse", "Foundry"),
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

/// Whether the map file `stem` is no level, but a menu or shared resources.
pub fn no_level(stem: &str) -> bool {
    find(OTHER, &stem.to_ascii_lowercase()).is_some()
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

/// The game's name of `stem`, for a map that shipped with it or was
/// downloaded for it.
pub fn known(game: Game, stem: &str) -> Option<&'static str> {
    let stem = stem.to_ascii_lowercase();
    let (campaign, multiplayer) = tables(game);
    find(OTHER, &stem).or_else(|| find(campaign, &stem)).or_else(|| find(multiplayer, &stem))
}

/// The mission that is in the container `stem` of Campaign Evolved
/// (`pakchunk230-windows` is B30): by Halo's name of it, or by its number
/// for one Halo has not. Two of them are numbered as no mission of Halo is:
/// A15 is made from A10, and C45 from C40.
pub fn evolved_title(stem: &str) -> Option<String> {
    let number = stem.to_ascii_lowercase();
    let number = number.strip_prefix("pakchunk")?.strip_suffix("-windows")?;
    let &[act @ b'1'..=b'5', ten, one] = number.as_bytes() else { return None };
    let mission = format!("{}{}{}", char::from(act - b'1' + b'a'), char::from(ten), char::from(one));
    let was = match mission.as_str() {
        "a15" => "a10",
        "c45" => "c40",
        same => same,
    };
    Some(find(H1_CAMPAIGN, was).map_or_else(|| mission.to_uppercase(), str::to_owned))
}

/// The game's name of `stem`, else the stem prettified (`dark_forest` is
/// `Dark forest`; a Halo 3 mission's number is dropped).
pub fn title_of(game: Game, stem: &str) -> String {
    let stem = stem.to_ascii_lowercase();
    if let Some(t) = known(game, &stem) {
        return t.to_owned();
    }
    pretty(if game == Game::Halo3 && h3_mission_stem(&stem) { &stem[4..] } else { &stem })
}

/// A file name as words: `dark_forest` is `Dark forest`.
fn pretty(stem: &str) -> String {
    let spaced = stem.replace('_', " ");
    let mut chars = spaced.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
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
    fn downloaded_maps_have_their_games_names_too() {
        for (stem, title) in [("warehouse", "Foundry"), ("armory", "Rat's Nest"), ("Midship", "Heretic"), ("sandbox", "Sandbox"), ("salvation", "Epitaph")] {
            assert_eq!(known(Game::Halo3, stem), Some(title));
        }
        // The same file name is another map in another game.
        assert_eq!((known(Game::Halo1, "chillout"), known(Game::Halo3, "chillout")), (Some("Chill Out"), Some("Cold Storage")));
        assert_eq!(known(Game::Halo1, "my_map"), None);
    }

    #[test]
    fn a_container_of_campaign_evolved_is_named_by_its_mission() {
        for (stem, title) in [("pakchunk230-windows", "The Silent Cartographer"), ("pakchunk115-Windows", "Pillar of Autumn"), ("pakchunk345-windows", "Two Betrayals"), ("pakchunk510-windows", "E10")] {
            assert_eq!(evolved_title(stem).as_deref(), Some(title), "{stem}");
        }
        for stem in ["pakchunk0-windows", "pakchunk1230-windows", "global", "e10"] {
            assert_eq!(evolved_title(stem), None, "{stem}");
        }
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
        assert!(no_level("UI") && no_level("shared") && !no_level("my_map"), "Other holds levels too");
    }
}
