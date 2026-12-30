//! The view's debug mode (`render.mode`; docs/apps/studio/inspect.md,
//! "Views"): the one picture of the frame drawn as geometry, normals,
//! depth, overdraw or lightmap, instead of lit.
//!
//! A mode is a private view override like a pass switch: it is read where
//! the world's and the objects' fixed passes write their frame uniform
//! (`gpu::write_frame`, `model_gpu::GpuModels::prepare`), and it changes
//! nothing the sim reads. In a debug mode the world draws its fixed pass
//! for every batch (the batches' material programs stand aside), clears
//! the colour before its first pass when the mode counts into it
//! ([`DebugMode::clears`]), and the fixed shaders (`world.wgsl`,
//! `models.wgsl`) branch on [`DebugMode::code`] in the frame uniform's
//! `depth.w`.

#[cfg(feature = "gpu")]
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use serde_json::{Value, json};

/// The projection a mode belongs to (Studio's `Preview | Lighting & art |
/// Full`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    Preview,
    LightingArt,
    Full,
}

impl Projection {
    pub fn name(self) -> &'static str {
        match self {
            Projection::Preview => "preview",
            Projection::LightingArt => "lighting_art",
            Projection::Full => "full",
        }
    }
}

/// One way to draw the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum DebugMode {
    /// The game as it draws it.
    #[default]
    Lit = 0,
    Wireframe,
    Normals,
    Depth,
    Overdraw,
    Lightmap,
    LightmapDensity,
    /// Drawn as [`DebugMode::Lightmap`]: the seam lines are Studio's
    /// findings, drawn over it as world lines.
    LightmapSeams,
    Lights,
    /// The world and the objects in their base colour, unlit: no lightmap,
    /// no sun, no material program (Studio's Flat view).
    Flat,
}

impl DebugMode {
    pub const ALL: [DebugMode; 10] = [
        DebugMode::Lit,
        DebugMode::Wireframe,
        DebugMode::Normals,
        DebugMode::Depth,
        DebugMode::Overdraw,
        DebugMode::Lightmap,
        DebugMode::LightmapDensity,
        DebugMode::LightmapSeams,
        DebugMode::Lights,
        DebugMode::Flat,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DebugMode::Lit => "lit",
            DebugMode::Wireframe => "wireframe",
            DebugMode::Normals => "normals",
            DebugMode::Depth => "depth",
            DebugMode::Overdraw => "overdraw",
            DebugMode::Lightmap => "lightmap",
            DebugMode::LightmapDensity => "lightmap_density",
            DebugMode::LightmapSeams => "lightmap_seams",
            DebugMode::Lights => "lights",
            DebugMode::Flat => "flat",
        }
    }

    pub fn parse(name: &str) -> Option<DebugMode> {
        DebugMode::ALL.into_iter().find(|m| m.name() == name)
    }

    pub fn projection(self) -> Projection {
        match self {
            DebugMode::Lit => Projection::Full,
            DebugMode::Wireframe | DebugMode::Normals | DebugMode::Depth | DebugMode::Overdraw => Projection::Preview,
            DebugMode::Lightmap | DebugMode::LightmapDensity | DebugMode::LightmapSeams | DebugMode::Lights | DebugMode::Flat => {
                Projection::LightingArt
            }
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            DebugMode::Lit => "the game as it draws it",
            DebugMode::Wireframe => "every drawn triangle's edges over a dimmed frame",
            DebugMode::Normals => "the shaded normal as a colour",
            DebugMode::Depth => "the view's depth, linear, near is bright",
            DebugMode::Overdraw => "how many times each pixel was written (red is count / 16)",
            DebugMode::Lightmap => "the lightmap alone, no base map",
            DebugMode::LightmapDensity => "lightmap texels a world unit as a colour ramp",
            DebugMode::LightmapSeams => "the lightmap, under Studio's seam lines",
            DebugMode::Lights => "how many dynamic lights touched each pixel",
            DebugMode::Flat => "the base colour alone, unlit",
        }
    }

    /// Why the game cannot draw the mode (set refuses it), if so.
    pub fn refusal(self) -> Option<&'static str> {
        match self {
            DebugMode::Lights => Some("the light probe's scratch target is not summed into a view yet"),
            _ => None,
        }
    }

    /// The code the fixed shaders branch on (`frame.depth.w`): 0 lit,
    /// 1 wireframe, 2 normals, 3 depth, 4 overdraw, 5 lightmap, 6 density,
    /// 7 flat.
    pub fn code(self) -> f32 {
        match self {
            DebugMode::Lit | DebugMode::Lights => 0.0,
            DebugMode::Wireframe => 1.0,
            DebugMode::Normals => 2.0,
            DebugMode::Depth => 3.0,
            DebugMode::Overdraw => 4.0,
            DebugMode::Lightmap | DebugMode::LightmapSeams => 5.0,
            DebugMode::LightmapDensity => 6.0,
            DebugMode::Flat => 7.0,
        }
    }

    /// Whether the world's fixed pass stands in for the batches' material
    /// programs.
    pub fn replaces_programs(self) -> bool {
        self.code() != 0.0
    }

    /// Whether the world's first pass clears the colour before it draws:
    /// the count must start from nothing.
    pub fn clears(self) -> bool {
        self == DebugMode::Overdraw
    }

    fn from_u8(v: u8) -> DebugMode {
        DebugMode::ALL.get(usize::from(v)).copied().unwrap_or_default()
    }
}

/// `source` (`world.wgsl`, `models.wgsl`) with each pixel's place in its
/// triangle from the GPU, where `device` gives it. Without it the wireframe
/// takes a corner from the vertex's index, which fills most triangles of a
/// mesh whose triangles share vertices.
#[cfg(feature = "gpu")]
pub(crate) fn exact_edges<'a>(device: &wgpu::Device, source: &'a str) -> Cow<'a, str> {
    if device.features().contains(wgpu::Features::SHADER_BARYCENTRICS) {
        Cow::Owned(from_the_gpu(source))
    } else {
        Cow::Borrowed(source)
    }
}

#[cfg(any(feature = "gpu", test))]
fn from_the_gpu(source: &str) -> String {
    source
        .replacen("fn fs_main(v: V", "fn fs_main(v: V, @builtin(barycentric) place: vec3<f32>", 1)
        .replacen("    at_corners = v.bary;", "    at_corners = place;", 1)
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// The mode the next frame draws.
pub fn current() -> DebugMode {
    DebugMode::from_u8(MODE.load(Ordering::Relaxed))
}

/// Draws the next frames in `mode`.
pub fn set(mode: DebugMode) {
    MODE.store(mode as u8, Ordering::Relaxed);
    if mode.replaces_programs() {
        MAPS_WANTED.store(true, Ordering::Relaxed);
    }
}

/// A debug view was asked for in this process: from then on a world is
/// built with the fixed pass's base maps and lightmap pages
/// (`GpuWorld::with_programs_and_debug_maps`), which a game that never
/// asks does not pay for.
static MAPS_WANTED: AtomicBool = AtomicBool::new(false);
/// The world drawn now has those maps (`GpuWorld::has_debug_maps`).
static WORLD_MAPS: AtomicBool = AtomicBool::new(false);
/// A load for the maps was asked and the world built since has not said.
static RELOAD_ASKED: AtomicBool = AtomicBool::new(false);

/// Whether the world being built should bind the debug views' maps.
pub fn maps_wanted() -> bool {
    MAPS_WANTED.load(Ordering::Relaxed)
}

/// The world that last prepared a draw draws the debug view's fixed pass
/// (`GpuWorld::draws_debug_view`, which notes it): the world published and
/// drawn, not the one last built. A producer announces its maps
/// ([`world_has_maps`]) before its replacement is published, and until it is
/// the older world still draws its programs.
static WORLD_DRAWN_WITH_MAPS: AtomicBool = AtomicBool::new(false);

/// The world now drawing says whether it draws the debug view's fixed pass
/// in this mode (`GpuWorld::draws_debug_view`).
pub fn note_world_drawn(draws_debug_view: bool) {
    WORLD_DRAWN_WITH_MAPS.store(draws_debug_view, Ordering::Relaxed);
}

/// Whether the world draws a debug view now: the mode replaces the
/// programs and the world that draws has the maps for it
/// ([`note_world_drawn`]; not the world last built, which may not be the
/// published one yet). Its structure then draws in layer 3 alone
/// (`GpuWorld::write_debug_frame`); the other layers' structure passes stand
/// aside, and only while this holds, so a world that still draws its
/// programs keeps its layers through a reload.
pub fn world_debug_view() -> bool {
    current().replaces_programs() && WORLD_DRAWN_WITH_MAPS.load(Ordering::Relaxed)
}

/// Whether the frames show the mode asked for. The first debug view of a
/// session loads the world again with its maps, and until that world draws
/// the frames are still the lit ones.
pub fn drawn() -> bool {
    !current().replaces_programs() || world_debug_view()
}

/// Whether the objects draw a flat grey now: a world debug view
/// ([`world_debug_view`]) in `lightmap`, `lightmap_seams`,
/// `lightmap_density` or `flat`. Objects have no lightmap, and their base
/// map is a program stage the fixed view cannot reach, so `flat` draws
/// them grey too. The other modes leave them as they are.
pub fn objects_grey() -> bool {
    world_debug_view()
        && matches!(
            current(),
            DebugMode::Lightmap | DebugMode::LightmapSeams | DebugMode::LightmapDensity | DebugMode::Flat
        )
}

/// The world now drawn says whether it has the debug views' maps.
pub fn world_has_maps(has: bool) {
    WORLD_MAPS.store(has, Ordering::Relaxed);
    RELOAD_ASKED.store(false, Ordering::Relaxed);
}

/// After a mode is set: true once when the mode draws the fixed pass and
/// the world drawn now was built without its maps, so the caller loads
/// the world again (the game's `render.mode`). False again until that
/// world says ([`world_has_maps`]).
pub fn take_world_reload() -> bool {
    current().replaces_programs()
        && !WORLD_MAPS.load(Ordering::Relaxed)
        && !RELOAD_ASKED.swap(true, Ordering::Relaxed)
}

/// The list `render.mode` answers: every mode with its projection, what it
/// shows and, for one the game cannot draw, why.
pub fn modes_json() -> Value {
    DebugMode::ALL
        .iter()
        .map(|m| {
            let mut o = json!({"name": m.name(), "projection": m.projection().name(), "about": m.about()});
            if let Some(why) = m.refusal() {
                o["why"] = json!(why);
            }
            o
        })
        .collect()
}

fn answer() -> Value {
    let m = current();
    json!({"mode": m.name(), "drawn": drawn(), "projection": m.projection().name(), "modes": modes_json()})
}

/// `render.mode`: no `name` lists; `{name}` sets; `{name: null}` or
/// `{name: "lit"}` resets. An unknown or undrawable mode is refused by
/// name and changes nothing.
pub fn mode_call(params: &Value) -> Result<Value, String> {
    if let Some(name) = params.get("name") {
        let mode = match name {
            Value::Null => DebugMode::Lit,
            Value::String(s) => DebugMode::parse(s).ok_or_else(|| {
                let names: Vec<_> = DebugMode::ALL.iter().map(|m| m.name()).collect();
                format!("no mode {s:?}; the modes are {}", names.join(", "))
            })?,
            _ => return Err("name is a mode name or null".into()),
        };
        if let Some(why) = mode.refusal() {
            return Err(format!("{} is not drawn: {why}", mode.name()));
        }
        set(mode);
    }
    Ok(answer())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_debug_view_wants_the_maps_and_asks_one_reload_until_the_world_has_them() {
        world_has_maps(false);
        set(DebugMode::Lit);
        assert!(!take_world_reload(), "the lit view draws the programs");
        set(DebugMode::Lightmap);
        assert!(maps_wanted());
        assert!(take_world_reload());
        assert!(!take_world_reload(), "asked once while the load runs");
        world_has_maps(true);
        set(DebugMode::LightmapDensity);
        assert!(!take_world_reload(), "the world drawn has them");
        // The other layers follow the world that draws, not the one built:
        // a replacement that has announced its maps while the older world
        // still draws its programs leaves the layers whole.
        note_world_drawn(false);
        assert!(!world_debug_view(), "the published world has no maps yet");
        assert_eq!(answer()["drawn"], false, "the frames are still lit");
        assert!(!objects_grey());
        note_world_drawn(true);
        assert!(world_debug_view(), "the published world draws the fixed pass");
        assert!(objects_grey());
        assert_eq!(answer()["drawn"], true);
        set(DebugMode::Lit);
        assert!(!world_debug_view(), "the lit view drops nothing");
        assert_eq!(answer()["drawn"], true);
        note_world_drawn(false);
    }

    #[test]
    fn every_mode_is_named_once_and_lit_is_full() {
        for m in DebugMode::ALL {
            assert_eq!(DebugMode::parse(m.name()), Some(m));
        }
        assert_eq!(DebugMode::Lit.projection(), Projection::Full);
        assert_eq!(DebugMode::ALL.iter().filter(|m| m.projection() == Projection::Preview).count(), 4);
        assert_eq!(DebugMode::ALL.iter().filter(|m| m.projection() == Projection::LightingArt).count(), 5);
    }

    #[test]
    fn mode_call_lists_sets_resets_and_refuses_by_name() {
        let listed = mode_call(&json!({})).unwrap();
        assert_eq!(listed["modes"].as_array().unwrap().len(), 10);
        assert_eq!(mode_call(&json!({"name": "normals"})).unwrap()["mode"], "normals");
        assert_eq!(current(), DebugMode::Normals);
        assert!(mode_call(&json!({"name": "nope"})).unwrap_err().contains("no mode"));
        assert!(mode_call(&json!({"name": "lights"})).unwrap_err().contains("not drawn"));
        assert_eq!(current(), DebugMode::Normals, "a refusal changes nothing");
        assert_eq!(mode_call(&json!({"name": null})).unwrap()["mode"], "lit");
        assert_eq!(current(), DebugMode::Lit);
    }

    #[test]
    fn both_fixed_shaders_can_take_a_pixel_s_place_from_the_gpu() {
        for source in [include_str!("world.wgsl"), include_str!("models.wgsl")] {
            let exact = from_the_gpu(source);
            assert_eq!(exact.matches("@builtin(barycentric) place").count(), 1);
            assert_eq!(exact.matches("at_corners = place;").count(), 1);
            assert!(!exact.contains("at_corners = v.bary;"));
        }
    }
}
