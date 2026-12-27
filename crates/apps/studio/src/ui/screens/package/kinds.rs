//! What the items of a package are, in words, and their icons.

use crate::ui::kit::icon::Icon;

/// What an item is: the group it is shown in, the words under its name and
/// the icon it has with no picture.
pub(super) struct Is {
    pub group: &'static str,
    pub words: &'static str,
    pub icon: Icon,
}

/// The groups, in the page's order.
pub(super) const GROUPS: [&str; 8] =
    ["Levels", "Models and animation", "Pictures and materials", "Sounds", "Tags", "Menus and HUD", "Game types", "Other"];

pub(super) fn is(kind: &str) -> Is {
    let (group, words, icon) = match kind {
        "map" => (0, "Level", Icon::Level),
        "map-patch" => (0, "Changes to a level", Icon::Level),
        "map-variant" => (0, "Forge map", Icon::Level),
        "convert" => (0, "Converted level", Icon::Level),
        "level" => (0, "What is placed", Icon::Level),
        "plants" => (0, "Plants", Icon::Scenery),
        "creatures" => (0, "Creatures", Icon::Creature),
        "fog" => (0, "Air and mist", Icon::Fog),
        "colours" => (0, "A level's colours", Icon::Colour),
        "skybox" => (0, "Sky of its own", Icon::Sky),
        "lightmap" => (0, "Baked light", Icon::Sun),
        "sky-light" => (0, "Light and air", Icon::Sun),
        "sky-preset" => (0, "Sky", Icon::Sky),
        "water" => (0, "Water", Icon::Water),
        "card" => (0, "Menu picture's camera", Icon::Camera),
        "cinematic" => (0, "Cinematic", Icon::Film),
        "model" => (1, "Model", Icon::Mesh),
        "animation" => (1, "Animation", Icon::Bone),
        "bitmap" => (2, "Picture", Icon::Picture),
        "bitmap-images" => (2, "Pictures", Icon::Picture),
        "material" => (2, "Material", Icon::Material),
        "material-look" => (2, "How materials look", Icon::Material),
        "sound" => (3, "Sound", Icon::Sound),
        "tag" => (4, "New tag", Icon::New),
        "edits" => (4, "Changed values", Icon::Settings),
        "tag-delta" => (4, "Changed tag", Icon::Settings),
        "sandbox" => (4, "Which tags a game uses", Icon::List),
        "screens" => (5, "Menu screen", Icon::Layers),
        "screen-edits" => (5, "Changes to a menu", Icon::Layers),
        "links" => (5, "Where the game's buttons go", Icon::Path),
        "skin" => (5, "How a list looks", Icon::List),
        "settings" => (5, "Settings page", Icon::Settings),
        "hud" => (5, "HUD", Icon::Target),
        "strings" => (5, "Words", Icon::Text),
        "primitives" => (5, "Menu part", Icon::Layers),
        "rules" => (6, "Game type script", Icon::Rules),
        "variant" => (6, "Game variant", Icon::Rules),
        "playlist" => (6, "Playlist", Icon::Playlist),
        "vr-grip" => (7, "How a weapon is held in VR", Icon::Headset),
        "vr-tuning" => (7, "VR numbers", Icon::Headset),
        "kit" => (7, "Kit", Icon::Package),
        "data" => (7, "File", Icon::Bytes),
        _ => (7, "Something newer than this Studio", Icon::Help),
    };
    Is { group: GROUPS[group], words, icon }
}

/// What an item of `kind` is, in words, and its icon.
pub(in crate::ui::screens) fn words_of(kind: &str) -> (&'static str, Icon) {
    let is = is(kind);
    (is.words, is.icon)
}
