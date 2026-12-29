//! What a process with the game answers for the objects' load and draw,
//! and one without it does not.

use std::path::PathBuf;
use std::sync::RwLock;

use engine::render::light_gather::first_person_items::SectionParts;
use native_render::load;
use tags::model::RenderModelGeometry;
use tags::shader::ShaderPostprocess;

/// A map opened for a load, with its raw resource files.
pub type OpenedMap = (map::NativeMap, assets::ResourceFiles);

/// Where the player's data lives in a process with no game.
static DATA: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Has a process with no game look under `data` for what an import wrote
/// there ([`Seams::ALONE`]).
pub fn set_data_root(data: PathBuf) {
    *DATA.write().unwrap_or_else(|e| e.into_inner()) = Some(data);
}

/// The process's side of the load and the draw, handed to each load
/// ([`crate::opened`]) and kept with the models it makes.
#[derive(Clone, Copy)]
pub struct Seams {
    /// Where the player's data lives, for the Halo 3 parts' texture packs.
    pub data_root: fn() -> Option<PathBuf>,
    /// Whether a shader is a Halo 1 cinematic's model reflection.
    pub is_model_reflection: fn(&ShaderPostprocess) -> bool,
    /// Gives a model reflection shader a tint; whether it is one.
    pub tint_model_reflection: fn(&mut ShaderPostprocess, [f32; 4]) -> bool,
    /// Another map than the one being loaded, `None` while it resolves.
    pub ready_map: fn(&str) -> Result<Option<OpenedMap>, load::Error>,
    /// A model's sections as the guest's record walk makes items of them;
    /// nothing else reads them.
    pub section_parts: fn(&RenderModelGeometry, &dyn Fn(u16) -> bool) -> Vec<SectionParts>,
    /// Whether the light in force was fitted to the scene.
    pub fitted_scene: fn() -> bool,
    /// The display's projection factor, the lens the objects draw by.
    pub projection_factor: fn() -> f32,
}

impl Seams {
    /// A process with no game.
    pub const ALONE: Seams = Seams {
        data_root: || DATA.read().unwrap_or_else(|e| e.into_inner()).clone(),
        is_model_reflection: |_| false,
        tint_model_reflection: |_, _| false,
        ready_map: |_| Ok(None),
        section_parts: |_, _| Vec::new(),
        fitted_scene: || false,
        projection_factor: || native_render::stage::drawing_projection_factor().unwrap_or(1.0),
    };
}

impl Default for Seams {
    fn default() -> Self {
        Self::ALONE
    }
}
