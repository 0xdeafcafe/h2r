//! What of Halo 2's disc goes to a device, and in which order: the one list
//! of it (docs/apps/device-play/device-play.md, "What the game waits for").
//!
//! ```text
//! START ─> the game starts ─> shared ─> multiplayer maps, one at a time
//!          ─> single_player_shared ─> the campaign's maps, in its order
//!          ─> what else there is ─> the long films
//! ```

/// What the game needs to get to its menu: its program, the menu, the type
/// and the first film. About 135 MB. Everything else follows while it runs.
pub const START: &[&str] = &[
    "default.xbe",
    "maps/mainmenu.map",
    "maps/fonts/",
    "media/",
    "bink/intro_60.bik",
];

/// What the maps of a kind have in common, without which none of them opens.
const SHARED: &str = "shared";
const SOLO: &str = "single_player_shared";

/// The campaign's maps, in the order it plays them.
const CAMPAIGN: &[&str] = &[
    "00a_introduction",
    "01a_tutorial",
    "01b_spacestation",
    "03a_oldmombasa",
    "03b_newmombasa",
    "04a_gasgiant",
    "04b_floodlab",
    "05a_deltaapproach",
    "05b_deltatowers",
    "06a_sentinelwalls",
    "06b_floodzone",
    "07a_highcharity",
    "08a_deltacliffs",
    "07b_forerunnership",
    "08b_deltacontrol",
];

/// The films that only an idle menu and the end of the campaign show.
const FILMS: &str = "bink/";

/// When a file of the disc goes: the earlier ones first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Turn {
    /// The game does not start before it is there.
    Start,
    Shared,
    Multiplayer,
    Solo,
    /// Its place in the campaign.
    Campaign(usize),
    Rest,
    Film,
}

/// The name of the map that `path` is, as the game asks for it.
pub fn map(path: &str) -> Option<String> {
    let path = path.trim_start_matches('/').to_ascii_lowercase();
    let name = path.strip_prefix("maps/")?.strip_suffix(".map")?;
    (!name.contains('/')).then(|| name.to_owned())
}

/// The map `name` in words: `Burial Mounds`.
pub fn title(name: &str) -> String {
    let words = name.split('_').map(|word| {
        let (first, rest) = word.split_at_checked(1).unwrap_or((word, ""));
        first.to_uppercase() + rest
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The path of the map `name` on the disc.
pub fn path(name: &str) -> String {
    format!("maps/{name}.map")
}

pub fn turn(path: &str) -> Turn {
    if xiso::subset_matches(path, false, START) {
        return Turn::Start;
    }
    let Some(map) = map(path) else {
        let film = xiso::subset_matches(path, false, &[FILMS]);
        return if film { Turn::Film } else { Turn::Rest };
    };
    if map == SHARED {
        return Turn::Shared;
    }
    if map == SOLO {
        return Turn::Solo;
    }
    match CAMPAIGN.iter().position(|m| *m == map) {
        Some(at) => Turn::Campaign(at),
        None => Turn::Multiplayer,
    }
}

/// What has to be there with the map `name`: itself, after the file its kind
/// has in common. The campaign's maps use both of those.
pub fn needs(name: &str) -> Vec<String> {
    let name = name.to_ascii_lowercase();
    let mut out = match turn(&path(&name)) {
        Turn::Multiplayer => vec![path(SHARED)],
        Turn::Campaign(_) => vec![path(SHARED), path(SOLO)],
        _ => Vec::new(),
    };
    out.push(path(&name));
    out
}

/// Whether a person picks `name` as a level: not the menu, nor what levels
/// have in common.
pub fn is_level(name: &str) -> bool {
    matches!(turn(&path(name)), Turn::Multiplayer | Turn::Campaign(_))
}

/// Puts `paths` in the order they go. Those with the same turn go by name.
pub fn arrange(paths: &mut [String]) {
    paths.sort_by_cached_key(|p| (turn(p), p.to_ascii_lowercase()));
}

/// The one of `left`, which is arranged, that goes next. What the person
/// picked in the game goes before the rest, the last pick first.
pub fn next<'a>(left: &'a [String], picked: &[String]) -> Option<&'a String> {
    let there = |want: &String| left.iter().find(|p| p.eq_ignore_ascii_case(want));
    let first = picked.iter().rev().flat_map(|name| needs(name));
    first
        .collect::<Vec<_>>()
        .iter()
        .find_map(there)
        .or_else(|| left.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_is_named_in_words() {
        assert_eq!(title("lockout"), "Lockout");
        assert_eq!(title("burial_mounds"), "Burial Mounds");
        assert_eq!(title("_a"), " A");
    }

    fn arranged(paths: &[&str]) -> Vec<String> {
        let mut paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        arrange(&mut paths);
        paths
    }

    #[test]
    fn the_start_goes_first_and_the_long_films_last() {
        let all = arranged(&[
            "bink/credits_60.bik",
            "bink/attract_60.bik",
            "maps/07b_forerunnership.map",
            "dashupdate.xbe",
            "maps/single_player_shared.map",
            "maps/zanzibar.map",
            "maps/08a_deltacliffs.map",
            "maps/Ascension.map",
            "maps/shared.map",
            "maps/fonts/font_table.txt",
            "bink/intro_60.bik",
            "maps/mainmenu.map",
            "maps/00a_introduction.map",
            "default.xbe",
        ]);
        assert_eq!(
            all,
            [
                "bink/intro_60.bik",
                "default.xbe",
                "maps/fonts/font_table.txt",
                "maps/mainmenu.map",
                "maps/shared.map",
                "maps/Ascension.map",
                "maps/zanzibar.map",
                "maps/single_player_shared.map",
                "maps/00a_introduction.map",
                "maps/08a_deltacliffs.map",
                "maps/07b_forerunnership.map",
                "dashupdate.xbe",
                "bink/attract_60.bik",
                "bink/credits_60.bik",
            ]
        );
        let starts = all.iter().filter(|p| turn(p) == Turn::Start);
        assert_eq!(starts.count(), 4);
    }

    #[test]
    fn a_map_brings_what_its_kind_has_in_common() {
        assert_eq!(needs("Lockout"), ["maps/shared.map", "maps/lockout.map"]);
        assert_eq!(
            needs("03a_oldmombasa"),
            [
                "maps/shared.map",
                "maps/single_player_shared.map",
                "maps/03a_oldmombasa.map"
            ]
        );
        assert_eq!(needs("mainmenu"), ["maps/mainmenu.map"]);
        assert!(is_level("lockout") && is_level("00a_introduction"));
        assert!(!is_level("shared") && !is_level("mainmenu"));
    }

    #[test]
    fn what_was_picked_goes_before_the_rest() {
        let left = arranged(&[
            "maps/shared.map",
            "maps/ascension.map",
            "maps/lockout.map",
            "maps/single_player_shared.map",
            "maps/03a_oldmombasa.map",
        ]);
        let next = |left: &[String], picked: &[&str]| {
            let picked: Vec<String> = picked.iter().map(|p| (*p).to_owned()).collect();
            next(left, &picked).cloned().unwrap_or_default()
        };
        assert_eq!(next(&left, &[]), "maps/shared.map");
        assert_eq!(next(&left[1..], &["lockout"]), "maps/lockout.map");
        assert_eq!(
            next(&left[1..], &["lockout", "03a_oldmombasa"]),
            "maps/single_player_shared.map",
            "the last pick, with what it needs"
        );
        assert_eq!(
            next(&left[1..], &["zanzibar"]),
            "maps/ascension.map",
            "it is there"
        );
        assert_eq!(next(&[], &["zanzibar"]), "");
    }
}
