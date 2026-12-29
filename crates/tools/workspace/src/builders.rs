//! The builder registry: the closed list of what turns a package's source
//! into tags (docs/apps/studio/studio-redesign.md, "The model"). A package names
//! a builder by an item's `kind`; it cannot add one.
use std::collections::BTreeMap;

use content::package::{Item, Kind};

use crate::build::{Cx, Failure};

/// Bumped when a builder's output for the same source changes, so that
/// every cached build is stale ([`crate::cache_key`]). Bumped too when a
/// builder takes a source it failed on: a level keeps which packages were off
/// for it, and why.
pub const BUILDERS_VERSION: u32 = 19;

/// One item to build: the manifest's entry, its source file's bytes
/// (empty for an item with no source) and the package's files by path, for a
/// builder whose source names another (a model's atlas).
pub struct Job<'a> {
    pub item: &'a Item,
    pub source: &'a [u8],
    pub files: &'a BTreeMap<String, Vec<u8>>,
}

/// A builder: what it does to a build, and the checks that need no map.
pub struct Builder {
    pub kind: Kind,
    /// What `h2 package check` calls it.
    pub name: &'static str,
    /// Changes the map in `cx`.
    pub apply: fn(&mut Cx<'_>, &Job<'_>) -> Result<(), Failure>,
    /// Refuses a source that cannot build, with no map to build it on.
    pub check: fn(&Job<'_>) -> Result<(), Failure>,
}

static REGISTRY: &[Builder] = &[
    Builder {
        kind: Kind::Tag,
        name: "tag",
        apply: crate::tagitem::apply,
        check: crate::tagitem::check,
    },
    Builder {
        kind: Kind::Edits,
        name: "edits",
        apply: crate::edit::apply,
        check: crate::edit::check,
    },
    Builder {
        kind: Kind::Bitmap,
        name: "bitmap",
        apply: crate::bitmap::apply,
        check: crate::bitmap::check,
    },
    Builder {
        kind: Kind::BitmapImages,
        name: "bitmap-images",
        apply: crate::bitmap_images::apply,
        check: crate::bitmap_images::check,
    },
    Builder {
        kind: Kind::Model,
        name: "model",
        apply: crate::model::apply,
        check: crate::model::check,
    },
    Builder {
        kind: Kind::Animation,
        name: "animation",
        apply: crate::animation::apply,
        check: crate::animation::check,
    },
    Builder {
        kind: Kind::Sound,
        name: "sound",
        apply: crate::sound::apply,
        check: crate::sound::check,
    },
    Builder {
        kind: Kind::Data,
        name: "data",
        apply: crate::sound::data_apply,
        check: crate::sound::data_check,
    },
    Builder {
        kind: Kind::Hud,
        name: "hud",
        apply: crate::hud::apply,
        check: crate::hud::check,
    },
    Builder {
        kind: Kind::Screens,
        name: "screens",
        apply: crate::screens::apply,
        check: crate::screens::check,
    },
    Builder {
        kind: Kind::ScreenEdits,
        name: "screen-edits",
        apply: crate::screens::apply_edits,
        check: crate::screens::check_edits,
    },
    Builder {
        kind: Kind::Skin,
        name: "skin",
        apply: crate::skins::apply,
        check: crate::skins::check,
    },
    Builder {
        kind: Kind::Settings,
        name: "settings",
        apply: crate::screens::apply_settings,
        check: crate::screens::check_settings,
    },
    Builder {
        kind: Kind::Rules,
        name: "rules",
        apply: crate::modes::apply_rules,
        check: crate::modes::check_rules,
    },
    Builder {
        kind: Kind::Variant,
        name: "variant",
        apply: crate::modes::apply_variant,
        check: crate::modes::check_variant,
    },
    Builder {
        kind: Kind::Playlist,
        name: "playlist",
        apply: crate::modes::apply_playlist,
        check: crate::modes::check_playlist,
    },
    Builder {
        kind: Kind::MapVariant,
        name: "map-variant",
        apply: crate::map_variants::apply,
        check: crate::map_variants::check,
    },
    Builder {
        kind: Kind::Map,
        name: "map",
        apply: crate::maps::apply,
        check: crate::maps::check,
    },
    Builder {
        kind: Kind::MapPatch,
        name: "map-patch",
        apply: crate::maps::patch_apply,
        check: crate::maps::patch_check,
    },
    Builder {
        kind: Kind::Convert,
        name: "convert",
        apply: crate::convert::apply,
        check: crate::convert::check,
    },
    Builder {
        kind: Kind::Kit,
        name: "kit",
        apply: crate::kits::apply,
        check: crate::kits::check,
    },
    Builder {
        kind: Kind::TagDelta,
        name: "tag-delta",
        apply: crate::delta::apply,
        check: crate::delta::check,
    },
    Builder {
        kind: Kind::Primitives,
        name: "primitives",
        apply: crate::primitives::apply,
        check: crate::primitives::check,
    },
    Builder {
        kind: Kind::VrGrip,
        name: "vr-grip",
        apply: crate::vr_grip::apply,
        check: crate::vr_grip::check,
    },
    Builder {
        kind: Kind::VrTuning,
        name: "vr-tuning",
        apply: crate::vr_tuning::apply,
        check: crate::vr_tuning::check,
    },
    Builder {
        kind: Kind::SkyLight,
        name: "sky-light",
        apply: crate::sky_light::apply,
        check: crate::sky_light::check,
    },
    Builder {
        kind: Kind::MaterialLook,
        name: "material-look",
        apply: crate::material_look::apply,
        check: crate::material_look::check,
    },
    Builder {
        kind: Kind::Material,
        name: "material",
        apply: crate::material::apply,
        check: crate::material::check,
    },
    Builder {
        kind: Kind::Sandbox,
        name: "sandbox",
        apply: crate::sandbox::apply,
        check: crate::sandbox::check,
    },
    Builder {
        kind: Kind::Card,
        name: "card",
        apply: crate::card::apply,
        check: crate::card::check,
    },
    Builder {
        kind: Kind::Strings,
        name: "strings",
        apply: crate::strings::apply,
        check: crate::strings::check,
    },
    Builder {
        kind: Kind::Lightmap,
        name: "lightmap",
        apply: crate::lightmap::apply,
        check: crate::lightmap::check,
    },
    Builder {
        kind: Kind::Water,
        name: "water",
        apply: crate::water::apply,
        check: crate::water::check,
    },
    Builder {
        kind: Kind::SkyPreset,
        name: "sky-preset",
        apply: crate::sky_preset::apply,
        check: crate::sky_preset::check,
    },
    Builder {
        kind: Kind::Cinematic,
        name: "cinematic",
        apply: crate::cinematic::apply,
        check: crate::cinematic::check,
    },
    Builder {
        kind: Kind::Level,
        name: "level",
        apply: crate::level_item::apply,
        check: crate::level_item::check,
    },
    Builder {
        kind: Kind::Plants,
        name: "plants",
        apply: crate::plants_item::apply,
        check: crate::plants_item::check,
    },
    Builder {
        kind: Kind::Fog,
        name: "fog",
        apply: crate::fog_item::apply,
        check: crate::fog_item::check,
    },
    Builder {
        kind: Kind::Creatures,
        name: "creatures",
        apply: crate::creatures_item::apply,
        check: crate::creatures_item::check,
    },
    Builder {
        kind: Kind::Colours,
        name: "colours",
        apply: crate::colours::apply,
        check: crate::colours::check,
    },
    Builder {
        kind: Kind::Skybox,
        name: "skybox",
        apply: crate::skybox_item::apply,
        check: crate::skybox_item::check,
    },
    Builder {
        kind: Kind::Links,
        name: "links",
        apply: crate::game_links::apply,
        check: crate::game_links::check,
    },
];

/// Every builder this build has, one per kind of "Contents". `data` changes
/// no map: a game feature reads the file.
pub fn registry() -> &'static [Builder] {
    REGISTRY
}

/// The builder for `kind`.
pub fn builder(kind: Kind) -> Option<&'static Builder> {
    REGISTRY.iter().find(|b| b.kind == kind)
}

/// Whether an item of this `kind` overrides an asset whole under
/// `replaces` (docs/tools/workspace/asset-store.md, "Mods and packages"): a `tag`
/// item does. The manifest lets `model`, `bitmap`, `sound` and `animation`
/// items carry one too, and the build refuses them by name: their builders
/// write their tags through the map.
pub fn overrides_whole(kind: Kind) -> bool {
    kind == Kind::Tag
}

/// Whether `item` changes the map it is built on. A `hud` or `data` item
/// does not, nor does a `map-variant` item (the game builds the variant's
/// map when a lobby picks it, [`crate::map_variants`]), nor does a `map` or `map-patch` item (it builds a map package
/// at prepare, [`crate::maps`], and changes no other map), nor a `convert`
/// item (its converter writes under the data root at prepare,
/// [`crate::convert`]), nor does a `kit`
/// item (the game runs it on its files, [`crate::kits`]), nor does a `sound` item with no `tag`: the game compiles a
/// HUD's records at install and plays or reads the others from the package,
/// so a package of nothing else leaves every map as it was and the rewrite
/// serves none of them anew. A `sound` item with a `tag` writes a `snd!`
/// and rows of the map's gestalt.
pub fn changes_map(item: &Item) -> bool {
    match item.kind {
        Kind::Hud
        | Kind::Data
        | Kind::Rules
        | Kind::Variant
        | Kind::Playlist
        | Kind::MapVariant
        | Kind::Map
        | Kind::MapPatch
        | Kind::Convert
        | Kind::Primitives
        | Kind::VrGrip
        | Kind::VrTuning
        | Kind::SkyLight
        | Kind::MaterialLook
        | Kind::Material
        | Kind::Sandbox
        | Kind::Card
        | Kind::Lightmap
        | Kind::Water
        | Kind::SkyPreset
        | Kind::Links
        | Kind::Kit => false,
        Kind::Sound => item.tag.as_deref().is_some_and(|t| !t.is_empty()),
        _ => true,
    }
}
