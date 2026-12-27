//! What the original Xbox gets of each kind of thing a project can have.
use content::package::{Item, Kind};
use map::FourCC;

use super::Fate::{self, LeftOut, Turned};

/// What becomes of `item` and why; `None` for one that is built into the
/// map as Halo 2's own tags, which the map itself is looked at for.
pub(super) fn of_item(item: &Item) -> Option<(Fate, &'static str)> {
    if item.kind == Kind::Sound {
        // One with no tag is heard through the package.
        return item.tag.as_deref().unwrap_or_default().is_empty().then_some((LeftOut, SOUND));
    }
    of_kind(item.kind)
}

const SOUND: &str = "no tag of the map plays it: only this build finds it in the package";

/// [`of_item`] by the kind alone. A new kind has to say here what it is on
/// the original.
pub fn of_kind(kind: Kind) -> Option<(Fate, &'static str)> {
    Some(match kind {
        Kind::Tag
        | Kind::Edits
        | Kind::TagDelta
        | Kind::Model
        | Kind::Bitmap
        | Kind::BitmapImages
        | Kind::Animation
        | Kind::Sound
        | Kind::Strings
        | Kind::Screens
        | Kind::ScreenEdits
        | Kind::Skin
        | Kind::Map
        | Kind::MapPatch
        | Kind::Level
        | Kind::Plants
        | Kind::Fog
        | Kind::Creatures
        | Kind::Colours
        | Kind::Skybox
        | Kind::Cinematic
        // What these two make is a tag or a map of its own.
        | Kind::Convert
        | Kind::Kit => return None,
        Kind::SkyLight => (Turned, "the light baked into the level is what lights it"),
        Kind::Lightmap => (Turned, "the light baked into the level is drawn as the original draws it, coarser"),
        Kind::MaterialLook => (LeftOut, "materials look as their own tags have them"),
        Kind::Material => (LeftOut, "it is drawn by this build only"),
        Kind::Water => (LeftOut, "the original has only the water that is part of a level's own surfaces"),
        Kind::SkyPreset => (LeftOut, "the level has the sky of its own tags"),
        Kind::Rules => (LeftOut, "the original has no rules scripts: it plays the game types on its disc"),
        Kind::Variant => (LeftOut, "the original keeps game types in a player's profile, not in a map"),
        Kind::Playlist => (LeftOut, "a playlist is this build's"),
        Kind::MapVariant => (LeftOut, "the original has no Forge: place the things in the map itself"),
        Kind::Hud => (LeftOut, "the original draws the HUD on its disc"),
        Kind::Primitives => (LeftOut, "it is drawn by this build only"),
        Kind::Settings => (LeftOut, "a settings page is this build's"),
        Kind::Links => (LeftOut, "the buttons of the menus on its disc go where they always went"),
        Kind::Sandbox => (LeftOut, "the original plays with Halo 2's own weapons, vehicles and players"),
        Kind::Card => (LeftOut, "the original has no picture of a map it did not come with"),
        Kind::VrGrip | Kind::VrTuning => (LeftOut, "the original is not played in VR"),
        Kind::Data => (LeftOut, "it is a file for this build"),
    })
}

/// What a tag of a group the original lacks is, and what comes of it.
pub fn of_group(group: FourCC) -> (Fate, &'static str) {
    match &group.0 {
        b"clds" => {
            (LeftOut, "clouds with depth are this build's: the clouds painted in the level's own sky are what shows")
        }
        b"wrld" => (LeftOut, "the time of day stands still, at the hour the level's light was baked for"),
        b"wgeo" => (
            Fate::Stops,
            "the level has more geometry than the original's level format can hold: split it, or bring it in with fewer triangles",
        ),
        b"rmsh" | b"pixl" => (LeftOut, "Halo 3's own way to draw it: the Halo 2 shader beside it is what draws it"),
        _ => (
            LeftOut,
            "a record of another Halo's that only this build reads: Halo 2's own way is what the original has",
        ),
    }
}

/// What the words past the end of a tag of `group` are: Halo 1's or
/// Halo 3's own numbers for it.
pub(super) fn of_area(group: FourCC) -> &'static str {
    match &group.0 {
        b"bipd" => "how it walks, jumps and falls in the Halo it is from: the original moves it as Halo 2 does",
        b"vehi" => "how it drives in the Halo it is from: the original drives it as Halo 2 does",
        b"weap" | b"proj" | b"jpt!" => {
            "how it fires and hurts in the Halo it is from: the original has Halo 2's part of it"
        }
        b"matg" => "how players of another Halo move and what they throw: the original has Halo 2's",
        _ => "what the Halo it is from says of it: the original has Halo 2's part of it",
    }
}
