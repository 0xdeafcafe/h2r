//! Who made a thing, from the words in a tag path: a material's, or the
//! thing's own.

use serde::{Deserialize, Serialize};
use structure_pack::Style;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    Nature,
    Human,
    Covenant,
    Forerunner,
    Flood,
}

impl Look {
    pub const ALL: [Look; 5] = [
        Look::Nature,
        Look::Human,
        Look::Covenant,
        Look::Forerunner,
        Look::Flood,
    ];

    pub fn of_name(name: &str) -> Option<Look> {
        Look::ALL.into_iter().find(|l| l.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Look::Nature => "nature",
            Look::Human => "human",
            Look::Covenant => "covenant",
            Look::Forerunner => "forerunner",
            Look::Flood => "flood",
        }
    }
}

impl From<Style> for Look {
    fn from(style: Style) -> Look {
        match style {
            Style::Human => Look::Human,
            Style::Covenant => Look::Covenant,
            Style::Forerunner => Look::Forerunner,
            Style::Flood => Look::Flood,
        }
    }
}

/// Folders that say it outright.
const FOLDERS: &[(&str, Look)] = &[
    ("human", Look::Human),
    ("urban", Look::Human),
    ("covenant", Look::Covenant),
    ("forerunner", Look::Forerunner),
    ("flood", Look::Flood),
];

/// Words in a name. A word ends at a `_` or a digit unless it ends in `*`.
/// The first that fits counts, so a longer one goes before a shorter one.
const NAMES: &[(&str, Look)] = &[
    ("flood", Look::Flood),
    ("floodcombat*", Look::Flood),
    ("floodcarrier", Look::Flood),
    ("gravemind", Look::Flood),
    ("sentinel", Look::Forerunner),
    ("forerunner", Look::Forerunner),
    ("cov", Look::Covenant),
    ("covenant", Look::Covenant),
    ("banshee", Look::Covenant),
    ("ghost", Look::Covenant),
    ("wraith", Look::Covenant),
    ("spectre", Look::Covenant),
    ("phantom", Look::Covenant),
    ("creep", Look::Covenant),
    ("seraph", Look::Covenant),
    ("scarab", Look::Covenant),
    ("c_turret", Look::Covenant),
    ("gravity_throne", Look::Covenant),
    ("gravity_hammer", Look::Covenant),
    ("plasma_rifle", Look::Covenant),
    ("plasma_pistol", Look::Covenant),
    ("plasma_cannon", Look::Covenant),
    ("plasma_grenade", Look::Covenant),
    ("plasma_turret", Look::Covenant),
    ("needler", Look::Covenant),
    ("carbine", Look::Covenant),
    ("beam_rifle", Look::Covenant),
    ("energy_blade", Look::Covenant),
    ("flak_cannon", Look::Covenant),
    ("pike", Look::Covenant),
    ("brute", Look::Covenant),
    ("elite", Look::Covenant),
    ("grunt", Look::Covenant),
    ("jackal", Look::Covenant),
    ("prophet", Look::Covenant),
    ("heretic", Look::Covenant),
    ("human", Look::Human),
    ("civilian", Look::Human),
    ("urban", Look::Human),
    ("warthog", Look::Human),
    ("scorpion", Look::Human),
    ("pelican", Look::Human),
    ("longsword", Look::Human),
    ("insertion_pod", Look::Human),
    ("uberchassis", Look::Human),
    ("h_turret", Look::Human),
    ("h_semi", Look::Human),
    ("marine", Look::Human),
    ("masterchief", Look::Human),
    ("battle_rifle", Look::Human),
    ("br_ammo", Look::Human),
    ("assault_rifle*", Look::Human),
    ("smg", Look::Human),
    ("shotgun", Look::Human),
    ("sniper_rifle", Look::Human),
    ("rocket_launcher", Look::Human),
    ("magnum", Look::Human),
    ("pistol_ammo", Look::Human),
    ("frag_grenade", Look::Human),
    ("health_pack", Look::Human),
    ("concrete", Look::Human),
];

/// Folders named after a level or a part of one, by who built it.
const LEVELS: &[(&str, Look)] = &[
    ("earthcity", Look::Human),
    ("oldmombasa", Look::Human),
    ("spacestation", Look::Human),
    ("zanzibar", Look::Human),
    ("headlong", Look::Human),
    ("cyclotron", Look::Human),
    ("marathon", Look::Human),
    ("foundation", Look::Human),
    ("highcharity", Look::Covenant),
    ("midship", Look::Covenant),
    ("burial_mounds", Look::Covenant),
    ("alphagasgiant", Look::Forerunner),
    ("deltatemple", Look::Forerunner),
    ("deltacontrolroom", Look::Forerunner),
    ("deltacliffs", Look::Forerunner),
    ("sentinelhq", Look::Forerunner),
    ("ascension", Look::Forerunner),
    ("beavercreek", Look::Forerunner),
    ("coagulation", Look::Forerunner),
    ("colossus", Look::Forerunner),
    ("lockout", Look::Forerunner),
    ("waterworks", Look::Forerunner),
];

/// Whether one part of a path has `word`, which starts at the part's start
/// or after a `_`.
pub(crate) fn says(part: &str, word: &str) -> bool {
    let (word, open) = match word.strip_suffix('*') {
        Some(w) => (w, true),
        None => (word, false),
    };
    part.match_indices(word).any(|(at, _)| {
        let starts = at == 0 || part.as_bytes()[at - 1] == b'_';
        let next = part[at + word.len()..].chars().next();
        starts && (open || next.is_none_or(|c| c == '_' || c.is_ascii_digit()))
    })
}

/// Lower case, with one kind of slash.
pub(crate) fn lower(path: &str) -> String {
    path.to_ascii_lowercase().replace('/', "\\")
}

/// Who made what `path` names: a folder that says so, then a word in a name
/// from the last part back, then the level it was made for.
pub fn maker(path: &str) -> Option<Look> {
    let path = lower(path);
    let parts: Vec<&str> = path.split('\\').collect();
    let folders = &parts[..parts.len().saturating_sub(1)];
    let folder = folders
        .iter()
        .find_map(|p| FOLDERS.iter().find(|(w, _)| p == w));
    let name = || {
        parts
            .iter()
            .rev()
            .find_map(|p| NAMES.iter().find(|(w, _)| says(p, w)))
    };
    let level = || {
        folders
            .iter()
            .find_map(|p| LEVELS.iter().find(|(w, _)| p == w))
    };
    folder.or_else(name).or_else(level).map(|(_, look)| *look)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_whole_unless_it_is_marked_open() {
        assert!(says("cov_crate", "cov"));
        assert!(says("old_cov2", "cov"));
        assert!(!says("wall_cover_large", "cov"));
        assert!(!says("discovery", "cov"));
        assert!(says("floodcombat_arm", "floodcombat*"));
        assert!(!says("cov_floodlight", "flood"));
    }

    #[test]
    fn a_folder_comes_before_a_name_and_a_name_before_a_level() {
        for (path, want) in [
            (r"props\human\military\plasma_rifle", Some(Look::Human)),
            (r"props\zanzibar\cov_crate\cov_crate", Some(Look::Covenant)),
            (r"props\zanzibar\hinge\hinge", Some(Look::Human)),
            (r"props/covenant/military/floodlight", Some(Look::Covenant)),
            (r"props\flag\flag", None),
            // The last part is the thing's name, never its folder.
            (r"props\human", Some(Look::Human)),
            (r"props\lockout", None),
        ] {
            assert_eq!(maker(path), want, "{path}");
        }
    }
}
