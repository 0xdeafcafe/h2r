//! What the World's lists say of a thing of the palettes: its icon and its
//! tip.

use level_palettes::{Entry, Palette, Place as Spot, Source};

use crate::ui::kit::icon::Icon;

/// Each palette's icon.
pub(super) fn icon(palette: Palette) -> Icon {
    match palette {
        Palette::Rocks => Icon::Rock,
        Palette::Plants | Palette::Cover => Icon::Scenery,
        Palette::Animals => Icon::Creature,
        Palette::Vehicles => Icon::Vehicle,
        Palette::Weapons => Icon::Weapon,
        Palette::Lights => Icon::Light,
        Palette::Game => Icon::Flag,
        Palette::Decals => Icon::Decal,
        Palette::Human | Palette::Covenant | Palette::Forerunner | Palette::Flood | Palette::Wreckage => Icon::Crate,
    }
}

/// The icon of `entry`'s palette.
pub(super) fn icon_of(entry: &Entry) -> Icon {
    match entry.place {
        Spot::Palette(palette) => icon(palette),
        _ => Icon::Crate,
    }
}

/// What a tip says of `entry`: its tag, or what a level's own thing is, how
/// large it is and the maps it is in.
pub(super) fn does(entry: &Entry) -> String {
    let path = match &entry.source {
        Source::Tag { path, .. } => path.as_str(),
        Source::Level(_) => entry.why.as_str(),
    };
    let size = entry.extents.map_or_else(String::new, |[x, y, z]| format!(" {x:.1} \u{d7} {y:.1} \u{d7} {z:.1} units."));
    format!("{path}.{size} In {}", entry.maps.join(", "))
}
