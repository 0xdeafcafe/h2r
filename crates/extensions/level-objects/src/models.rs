//! The uploaded models of a map and what the walk checks a part against.

use super::*;

/// One distinct render-model tag, shared by its object definitions.
pub struct CpuModel {
    pub lit: LitModelInput,
    pub normalization: Option<Arc<StaticLightTexture>>,
    /// The parts whose material is a Halo 1 group, for the family's object
    /// pass (`h1_render::objects`).
    pub h1: Vec<h1_render::objects::PartInput>,
    /// The parts whose material is a stored Halo 3 shader, for its
    /// family's object pass (`h3_render::objects`).
    pub h3: Vec<h3_render::objects::PartInput>,
}

#[derive(Clone, Copy)]
pub struct PartRange {
    pub geometry_class: u16,
    pub node_influences: u8,
    pub first: u16,
    pub count: u16,
    pub triangle_list: bool,
    /// The part's first subpart and subpart count, which a record choosing
    /// subparts names (`frame_scene::Subparts`).
    pub first_subpart: u16,
    pub subpart_count: u16,
}

impl PartRange {
    pub fn matches(self, part: &WalkPart) -> bool {
        self.geometry_class == part.geometry_class
            && self.node_influences == part.node_influences
            && self.first == part.first_index
            && self.count == part.index_count
            && self.triangle_list == part.triangle_list
            && part.subparts.as_ref().is_none_or(|s| s.first == self.first_subpart && s.count == self.subpart_count)
    }
}

/// A drawn part's layers as a model view takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewPart {
    pub part: usize,
    /// The shader tag of its layer-3 program, when it has one.
    pub layer3: Option<u32>,
    /// Its shader tag and layer-15 passes (level 0), when it has any.
    pub sorted: Option<(u32, u8)>,
}

/// What a model view draws of one section: each drawn part in each layer
/// it has, as retail's record walk makes an item of it (a part's layer
/// word holds both bits for a part with a layer 3 and a layer 15). A
/// section's parts need not all be in one layer: a helmet's opaque parts
/// and its transparent visor are one section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewSection {
    /// (part, shader tag) drawn through layer 3's object programs.
    pub layer3: Vec<(u8, u32)>,
    /// (part, shader tag, passes) drawn through the sorted layer's.
    pub sorted: Vec<(u8, u32, u8)>,
    /// Drawn parts with neither, which no layer of the model view's
    /// object stage draws.
    pub neither: Vec<usize>,
}

impl ViewSection {
    pub fn of(parts: &[ViewPart]) -> Self {
        let mut section = Self::default();
        for p in parts {
            let Ok(index) = u8::try_from(p.part) else {
                section.neither.push(p.part);
                continue;
            };
            if p.layer3.is_none() && p.sorted.is_none() {
                section.neither.push(p.part);
            }
            if let Some(shader) = p.layer3 {
                section.layer3.push((index, shader));
            }
            if let Some((shader, passes)) = p.sorted {
                section.sorted.push((index, shader, passes));
            }
        }
        section
    }

    pub fn is_empty(&self) -> bool {
        self.layer3.is_empty() && self.sorted.is_empty()
    }
}

pub struct ModelCoverage {
    pub hologram: hologram::Geometry,
    pub display_parts: HashMap<u16, Vec<(u8, u32)>>,
    /// Per section, what a model view draws of it: the parts with a
    /// layer-3 program and the parts with a layer-15 pass, each part in
    /// every layer it has (`model_view::plan`, [`ViewSection`]).
    pub view_sections: HashMap<u16, ViewSection>,
    /// What each drawn part with neither layer (`ViewSection::neither`) is
    /// made of, by (section, part): its material, shader, template, part
    /// kind and the layers its material has passes in, or why its material
    /// did not load. What names a part no object stage draws.
    pub unlayered: HashMap<(u16, usize), String>,
    /// Per section, each drawn part (by index) and the shader its items
    /// name: its layer-3 part's, else its material's. What a host plans
    /// the layers besides 3 and 15 from (`host::HostObjects::stage_sorted`).
    pub part_shaders: HashMap<u16, Vec<(u8, u32)>>,
    /// Whether each drawn part (section, part) is a triangle list; a
    /// strip otherwise. one_frame's layer items take their topology from
    /// it (`native_objects_glue/frame.rs`).
    pub triangle_lists: HashMap<(u16, u8), bool>,
    pub node_maps: Vec<Vec<u8>>,
    /// Each section's parts in disc order: what one_frame's record walk
    /// makes the parts' items from (`native_scene_lists::frame_models`),
    /// since it never fills the guest's geometry cache.
    pub section_parts: Vec<engine::render::light_gather::first_person_items::SectionParts>,
    pub nodes: usize,
    pub assets: Arc<GpuAssets>,
    pub all_parts: bool,
    pub ranges: HashMap<(u16, u8), PartRange>,
    /// Whether a material of the model is a Halo 1 model reflection
    /// (`cinematic_pass::is_model_reflection`): the cinematic's tint
    /// draws it from a variant ([`Tinted`]).
    pub reflective: bool,
    /// The model's PRT stream, which layer 5's draws of a shader without
    /// flag bit 0 add (`frame.rs`, `plan.rs`): `None` for a model without a
    /// PRT block, the cause when its raw block did not read.
    pub prt: Option<Result<Arc<tags::model::PrtGeometry>, String>>,
}

/// The Halo 1 cinematic's model reflection tint on the resident models.
/// Each reflective render model has a variant in the draw set, built from
/// its materials resolved over the tint (`load_model_tinted`) on a worker
/// ([`Glue::refresh_tint`]); a draw takes the variant while the script's
/// tint is the one it was built for ([`Tinted::drawn`]) and the authored
/// model otherwise. The variants leave the draw set when the script
/// clears the tint.
#[derive(Default)]
pub struct Tinted {
    /// The tint (as bits) the variants in `keys` were built for.
    pub built: Option<[u32; 4]>,
    /// The tint a worker is building for.
    pub building: Option<[u32; 4]>,
    /// Per reflective render model, its variant's index in the draw set.
    pub keys: HashMap<TagId, u32>,
}

impl Tinted {
    /// What a draw of `model` takes under `tint`: its variant when built
    /// for exactly that tint, else `model`.
    pub fn drawn(&self, model: u32, tint: Option<[f32; 4]>) -> u32 {
        match tint {
            Some(tint) if self.built == Some(tint.map(f32::to_bits)) => {
                self.keys.get(&TagId(model)).copied().unwrap_or(model)
            }
            _ => model,
        }
    }
}

/// A draw-set index for the variant of `model` that `taken` does not use.
pub fn variant_key(model: TagId, taken: impl Fn(u32) -> bool) -> u32 {
    let mut key = model.0.rotate_left(16) ^ 0x5eed_c0de;
    while taken(key) {
        key = key.wrapping_add(1);
    }
    key
}

#[derive(Default)]
pub struct Models {
    pub marker_variants: HashMap<u32, Vec<tags::object::RegionChoice>>,
    /// Shared by the load's two publications, so a tint built against the
    /// first stays in force for the second.
    pub tinted: Arc<Mutex<Tinted>>,
    pub skies: Arc<HashMap<TagId, Result<Vec<sky::Section>, String>>>,
    /// The render models of the Halo 1 skies, drawn after the
    /// atmosphere's fog ([`sky::unfogged_model_ids`]).
    pub unfogged_skies: HashSet<TagId>,
    /// The far models the 3D sky preset stands in the sky's painted
    /// parts' place (`far.rs`), freed with the map.
    pub far: Vec<far::FarModel>,
    /// What takes the models at their last release: the game destroys them
    /// on its retire worker. `None` drops them where they are released.
    pub retire: Option<Box<dyn FnOnce(&mut Models) + Send + Sync>>,
    /// The process's answers for the draw ([`Seams`]).
    pub seams: Seams,
    pub sun_models: Option<native_render::sun_casters::SharedModels>,
    /// The draw set, shared by the load's two publications: the loader keeps
    /// uploading into the one the first published ([`Loaded`]).
    pub lit: Arc<Mutex<Option<LitObjects>>>,
    /// The parts whose material is a Halo 1 group, drawn by the family's
    /// object pass (`h1_render::objects`, `frame.rs`).
    pub h1: h1_render::objects::Shared,
    /// The parts whose material is a stored Halo 3 shader, drawn by its
    /// family's object pass (`h3_render::objects`, `frame.rs`).
    pub h3: h3_render::objects::Shared,
    /// Definition index to render-model datum, shared across definitions.
    pub index: HashMap<u16, u32>,
    /// The Dev view model, selected by the live scene records.
    pub dev_models: HashMap<u16, u32>,
    /// Per render model, what the walk checks a part against; a live
    /// edit's refresh replaces a model's (`native_objects_glue::refresh_models`).
    pub coverage: Arc<RwLock<HashMap<TagId, ModelCoverage>>>,
    pub palettes: StagePalettes,
    /// A game claimed the level for live cubes (`Opened::live_cubes`).
    pub live_cubes: bool,
}

impl Models {
    pub fn supports_model(&self, definition: u32, model: u32) -> bool {
        let definition = definition as u16;
        self.index.get(&definition) == Some(&model)
            || self.dev_models.get(&definition) == Some(&model)
    }
}

impl Drop for Models {
    fn drop(&mut self) {
        if let Some(retire) = self.retire.take() {
            retire(self);
        }
    }
}

impl Models {
    /// The draw-set index a draw of render model `model` takes under the
    /// cinematic's reflection `tint` ([`Tinted::drawn`]).
    pub fn drawn_model(&self, model: u32, tint: Option<[f32; 4]>) -> u32 {
        self.tinted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drawn(model, tint)
    }
}

impl LayerModels for Models {
    fn lit(&self) -> &Mutex<Option<LitObjects>> {
        &self.lit
    }

    fn projection_factor(&self) -> f32 {
        (self.seams.projection_factor)()
    }
}

/// Every implementation named by a material needs its uploaded geometry
/// and program. Record indices outside the native mask cannot be covered.
pub fn implementation_mask(indices: impl IntoIterator<Item = usize>) -> Option<u8> {
    let mut mask = 0u8;
    for index in indices {
        if index >= u8::BITS as usize { return None; }
        mask |= 1 << index;
    }
    (mask != 0).then_some(mask)
}

pub const PENDING: u8 = 0;

pub const RESIDENT: u8 = 1;

pub const FAILED: u8 = 2;

/// One immutable set of model-local GPU buffers and material bindings.
/// The loader publishes it once, after validating the uploaded programs.
#[derive(Default)]
pub struct GpuAssets(AtomicU8);

impl GpuAssets {
    /// [`PENDING`], [`RESIDENT`] or [`FAILED`].
    pub fn state(&self) -> u8 { self.0.load(Ordering::Acquire) }

    pub fn uploaded(&self) -> bool { self.state() == RESIDENT }

    pub fn finish(&self, ok: bool) {
        self.0.store(if ok { RESIDENT } else { FAILED }, Ordering::Release);
    }
}
