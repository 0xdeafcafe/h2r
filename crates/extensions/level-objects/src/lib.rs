//! A level's placed objects and its sky model drawn by the renderer with
//! no game: the models read from the map, their programs and textures
//! uploaded, and the stages that draw them
//! (docs/engine/native-render/objects/native-objects-host.md,
//! docs/engine/native-render/objects/native-objects-sky-host.md).
//!
//! ```text
//!  the running game                      no game (Studio, level-view)
//!  game-render: the guest's records      the open document's placements
//!        \                                /
//!         v                              v
//!       level-objects: read (loading) -> upload (models) -> plan -> stages
//!                      host::{HostObjects, HostSky}, sky, far, layers, pass
//! ```
//!
//! [`ground`] is the height sheet's part of the same: how a live patch is
//! meshed, blended and given its pictures, and a holder that draws a sheet
//! with no game. [`decals`] is the decals' part of a draw for both, and
//! builds the ones a level places itself. [`plants`] is the same for its
//! decorators, and draws those a person is laying too.
//!
//! What a process answers differently (the loaded maps, the built light,
//! the display's projection) comes in as [`Seams`]: the game gives its own
//! (`game_render::native_objects_glue::SEAMS`), a process with no game
//! takes [`Seams::ALONE`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use frame_scene::{FrameScene, InstanceKey, PartFlags, View, ViewSlot};
use h1_render::objects::H1Objects;
use h3_render::world::H3Look;
use map::{NativeMap, TagId};
use native_render::gpu::Image;
use native_render::light_gpu::StaticLightTexture;
use native_render::load;
use native_render::look;
use native_render::object_lighting::ShaderValues;
use native_render::object_nodes::{Compression, decompression_rows};
use native_render::object_program_gpu::{
    EngineStages, LitBuild, LitMaterial, LitModelInput, LitObjects, LitSection, OVERRIDE_LAYERS, OVERRIDE_MATERIAL, PlannedDraw, Texaccum,
    lit_listed, lit_model, lit_overrides, lit_subparts, override_sections, uniform,
};
use native_render::object_state::EntryStates;
use native_render::object_streams::{self, StreamData, StreamFormats};
use native_render::program::ViewInputs;
use native_render::stage_images::{LayeredImages, MapStageSource, StageDecoder, StageImages, StagePalettes};
use native_render::sun_casters::Cutout;
use scene_extract::layout::object_walk::Part as WalkPart;
use tags::model::RenderModelGeometry;

mod casters;
pub mod decals;
pub mod far;
pub mod gap;
pub mod ground;
pub mod hologram;
pub mod hologram_material;
pub mod host;
pub mod layers;
mod loading;
mod models;
pub mod object_light;
pub mod particle_templates;
mod pass;
pub mod plan;
pub mod plants;
pub mod rasterizer_textures;
mod read_ahead;
mod seams;
pub mod sky;
mod states;

pub use casters::*;
pub use layers::{LayerModels, view_token};
pub use loading::*;
pub use models::*;
pub use pass::*;
pub use read_ahead::{Reopen, merge_used_palettes};
pub use seams::*;
pub use states::*;

/// The device and the colour and depth formats a stage's pipelines are
/// made for.
pub type Target = (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat);

/// Whether `H2_NATIVE_VERBOSE=1`: the per-definition and per-material load
/// lines print (`hooks::native_verbose`, which the game reads). Read once.
fn native_verbose() -> bool {
    static VERBOSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERBOSE.get_or_init(|| std::env::var("H2_NATIVE_VERBOSE").as_deref() == Ok("1"))
}
