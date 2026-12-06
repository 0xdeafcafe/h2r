//! The render front-end entries that a profile without the native stages
//! never reaches (docs/recompiler/emit/lift-pruning.md, "The replaced list").
//!
//! The native stages (`native_hud`, `native_post`, `native_targets`,
//! `native_flare_query`, ...) replace each of the entries below in the GPU
//! profile, with no guest body behind them. The headless host and any
//! profile with `film::RenderHooks` below `Gpu` install none of those
//! hooks, so the lift kept every one of these entries: one image serves all
//! the profiles, and an entry is left out only when each of them replaces
//! it ([`hooks::replaced_in_every`]).
//!
//! They are still replaced there. Every caller is a pass of the frame step
//! (`RENDER_FRAME`, replaced whole in every profile, with its four views and
//! the present replaced in the host by `sim_bridge::sim_frame`), and the
//! frame step draws no guest pass. This feature says so with
//! [`hooks::Builder::replaces_guest_at`], which places no hook: a call that
//! does reach one of them stops by name (`Event::Pruned`), where it would
//! otherwise have run a body that draws through a device that does not
//! exist.
//!
//! What is not here, because the profile runs its guest body or Rust calls
//! it: the loading screen's entries (`CampaignLoading` is not installed on a
//! host, whose tick runs the widget), and every point the sim or the
//! rasterizer module declares with `calls_guest`.
//! `render_bridge::render_unreached::tests` keeps the list free of those.

use hooks::points::{self, Point};
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};

pub const ID: &str = "render-entries-unreached";

/// The front-end entries replaced by a native stage in the GPU profile and
/// called only from the frame step: the UI draws (`native_hud`), the pass
/// setups, the target and clear cuts, the flare and screen-effect
/// passes, the transparent and decal entries, and the scene-list seams.
pub const ENTRIES: &[&Point] = &[
    // The UI draws: strings, quads, rectangles, outlines, the modal blur.
    &points::STRING_DRAW,
    &points::SCREEN_QUADS_BEGIN,
    &points::SCREEN_QUAD,
    &points::SCREEN_STATE_RESET,
    &points::SCREEN_RECTS_BEGIN,
    &points::SCREEN_RECT,
    &points::UI_MODAL_BLUR,
    &points::UI_OVERLAY_RECT_DRAW,
    &points::UI_WIDGET_OUTLINE,
    // The pass setups and the target and clear cuts.
    &points::DEPTH_RANGE_PUSH,
    &points::LIGHT_RESTORE_TARGET,
    &points::SCENE_CLEAR_PRELUDE,
    &points::SCENE_TARGET_SELECT,
    &points::SCENE_CLEAR,
    &points::VERTEX_PROGRAM_LOAD,
    &points::VERTEX_PROGRAM_COMMIT,
    &points::PIXEL_COMBINER_SET,
    &points::STAGE_TEXTURES_COMMIT,
    &points::STAGE_TEXTURES_REBIND,
    // The screen effect, the water end, the flares.
    &points::SCREEN_EFFECT,
    &points::WATER_TEARDOWN,
    &points::FLARE_GLOW,
    &points::VISIBILITY_WALK,
    &points::VISIBILITY_READ,
    &points::LIGHT_VOLUME_SPRITES,
    // The transparent and decal draws.
    &points::TRANSPARENT_GEOMETRY,
    &points::DECAL_DECORATOR_DRAW,
    // The scene-list seams (`native_scene_lists`), function entries only.
    &points::SCENE_CLUSTER_GATHER,
    &points::SCENE_OBJECT_ORDER,
    &points::SCENE_GEOMETRY_GATHER,
    &points::OBJECT_RENDER_SETUP,
    &points::VISIBLE_LIGHT_LIST,
    &points::LIGHT_GEOMETRY_FLAGS,
    &points::LIGHT_EXTRA_CASTER,
    &points::TRANSPARENT_EFFECT_ENTRY,
    &points::TRANSPARENT_POLYGON_ENTRY,
];

/// The guest's scene-pass list builders, which no profile reaches: the
/// frame step builds the world, object and transparent lists in Rust
/// (`scene_step`, `native_layers`, `native_objects`, `native_scene_lists`,
/// `one_frame::late`) and never calls the guest's scene passes. They are the
/// pass sequence, the light passes and the scene-item gather, the layer draw
/// with its entry loop and builder, and the standard geometry item's build
/// callback. A call that does arrive stops by name (`Event::Pruned`); there
/// is no path back to these bodies. The present's back-buffer blit
/// `RENDER_PRESENT_BLIT` (the disc-error picture) is here too: its only
/// caller is the present, which Rust makes in every profile and whose
/// picture `render_frame::publish` places natively.
///
/// Left out: the entries that keep an exposed interior site or a hook of
/// their own (`RENDER_GAME_VIEW`, `SCENE_TRANSPARENTS`, `LAYER_END`).
pub const LIST_BUILDERS: &[&Point] = &[
    &points::RENDER_SCENE_PASSES,
    &points::RENDER_LIGHT_PASSES,
    &points::SCENE_ITEMS,
    &points::LAYER_DRAW,
    &points::LAYER_ENTRIES,
    &points::LAYER_BUILD,
    &points::WORLD_GEOMETRY_BUILD,
    &points::RENDER_PRESENT_BLIT,
    // The second fog's fan setups: the frame step draws the fans itself
    // (`native_fog_fans`) and the fan walk 0x00025dc0 is pruned.
    &points::FOG_LAYERS_SETUP,
    &points::FOG_LAYERS_COMPOSITE_SETUP,
    &points::FOG_COMPOSITE_SETUP,
];

/// The entries whose points the GPU stages define themselves: the particle
/// and contrail material setups and the particle walk.
#[cfg(feature = "native-render")]
pub const STAGE_ENTRIES: &[&Point] = &[
    &crate::effect_materials::PARTICLE_SETUP,
    &crate::effect_materials::CONTRAIL_MATERIAL,
    &crate::native_particle_walk::WALK,
];

/// The feature: [`ENTRIES`] declared replaced, for a profile that installs
/// no native stage. Registered where the GPU stages are not.
pub struct RenderEntriesUnreached;

impl Feature for RenderEntriesUnreached {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The render front-end entries a profile with no native stage never reaches")
            .doc("docs/recompiler/emit/lift-pruning.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(SnapshotPolicy::Stateless);
        for point in ENTRIES {
            b.replaces_guest_at(point.base, point.name);
        }
        #[cfg(feature = "native-render")]
        for point in STAGE_ENTRIES {
            b.replaces_guest_at(point.base, point.name);
        }
        Ok(())
    }
}

pub const LIST_BUILDERS_ID: &str = "render-list-builders-gone";

/// The feature: [`LIST_BUILDERS`] declared replaced, in every profile.
pub struct RenderListBuildersGone;

impl Feature for RenderListBuildersGone {
    fn manifest(&self) -> Manifest {
        Manifest::new(LIST_BUILDERS_ID, "The guest scene-pass list builders the Rust frame never calls")
            .doc("docs/recompiler/emit/lift-pruning.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(SnapshotPolicy::Stateless);
        for point in LIST_BUILDERS {
            b.replaces_guest_at(point.base, point.name);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two lists name different entries, each once.
    #[test]
    fn the_list_builders_are_listed_once_and_apart_from_the_front_end_entries() {
        let entries: std::collections::BTreeSet<u32> = ENTRIES.iter().map(|p| p.base).collect();
        let mut seen = std::collections::BTreeSet::new();
        for point in LIST_BUILDERS {
            assert!(!entries.contains(&point.base), "{} is in both lists", point.name);
            assert!(seen.insert(point.base), "{} is listed twice", point.name);
        }
    }

    #[test]
    fn no_entry_is_listed_twice() {
        let mut seen = std::collections::BTreeSet::new();
        for point in ENTRIES {
            assert!(seen.insert(point.base), "{} is listed twice", point.name);
        }
    }

    /// The loading screen's points keep their guest bodies on a host.
    #[test]
    fn the_loading_screen_is_not_declared() {
        let loading = [
            points::UI_LOADING_START.base,
            points::UI_LOADING_CLOSE.base,
            points::UI_LOADING_DRAW.base,
        ];
        for point in ENTRIES {
            assert!(!loading.contains(&point.base), "{} is a loading entry", point.name);
        }
    }

    /// Nothing the rasterizer, display or frame wait calls into the guest
    /// for is declared replaced: a Rust call into a left-out body stops.
    #[test]
    fn no_entry_is_a_guest_call_of_the_shared_render_modules() {
        let calls: Vec<u32> = crate::GUEST_CALL_LISTS.iter().flat_map(|(_, list)| list.iter().copied()).collect();
        for point in ENTRIES {
            assert!(!calls.contains(&point.base), "{} is a declared guest call", point.name);
        }
    }
}
