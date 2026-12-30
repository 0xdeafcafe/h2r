//! The scenario editor's state and commands without any UI: the open map,
//! its edit history, the selection, the camera, the markers, viewport
//! drags and gizmo gestures, packages. `h2studio`'s scenario tool
//! (`crates/apps/studio`) drives a [`Session`].
use crate::edit::{Command, History, Tried};
use crate::geometry::{self, Bounds, Camera, Marker, Ray, Tri, Vec3};
use crate::layers::{LayerId, Layers};
use crate::layout::{BlockKind, Role};
use crate::package::{self, PackageForm, SavedPackage};
use crate::save::MapSource;
use crate::save_job::{SaveJob, SaveTo, Saved};
use crate::scenario::{Changes, GeometryChanges, Scenario, Value};
use crate::scenario::object_ids::ObjectIds;
use crate::scene::Scene;
use crate::volumes::{VolumeKind, Volumes};
use crate::{Error, Result};
use map::TagId;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

mod area;
mod collision;
mod bsp;
mod flocks;
mod fog;
mod ground;
mod halves;
mod level;
mod multi;
mod names;
mod nav;
mod plants;
mod opening;
pub use opening::OpeningPoses;
mod props;
mod put_back;
mod read;
mod slide;
pub(crate) mod stood;
mod volume_edit;
pub use area::AreaFrom;
pub use halves::{Across, HalfCopy, Halved};
pub use level::LevelWrites;
pub use multi::FieldEdit;
pub use props::{CARRIED, GROUND_LIFT, yaw_towards};
pub use slide::{SlideHit, SlideOffsets, SlideOpts, ray_marker_box};
pub use read::{
    MapDetail, ReadDetails, ReadMap, ReadOptions, ReadStage, SUPERSEDED, SharedLevel, package_source, read_map, read_map_offering,
};
pub use volume_edit::NEW_VOLUME_SIZE;

/// What a save had of the level itself, the tag editor's edits left out.
#[derive(Default)]
struct SavedLevel {
    /// What is placed, and what the tools but the Modeling one changed.
    placed: Changes,
    geometry: GeometryChanges,
}

impl SavedLevel {
    fn of(scenario: &Scenario) -> Self {
        Self { placed: scenario.placed_changes(), geometry: scenario.geometry_changes().clone() }
    }
}

/// An open map.
struct Doc {
    source: MapSource,
    source_checksum: u32,
    cache_name: String,
    scenario_path: String,
    /// The map's name (`maps\\<name>.map`), the base a package names.
    name: String,
    /// The package directory this state came from or was last saved to.
    package: Option<String>,
    scenario: Scenario,
    history: History,
    /// Changes at the last save (or the source's, empty), for `is_dirty`.
    saved: Changes,
    /// The same without the tag editor's, for `is_level_dirty`.
    saved_level: SavedLevel,
    /// The plants at the last save to a package: no map file has them.
    saved_plants: content::plants_doc::Plants,
    /// The fog at the last save to a package, as the plants.
    saved_fog: content::fog_doc::LevelFog,
    /// The plants the package's document had when the map opened.
    opened_plants: content::plants_doc::Plants,
    /// The flocks at the last save to a package, as the plants.
    saved_flocks: Vec<content::creatures_doc::Flock>,
    /// The newest step at the last save ([`Session::unsaved_steps`]).
    saved_step: Option<u64>,
    world: Arc<Vec<Tri>>,
    max_clusters: Option<usize>,
    opening_point: Option<usize>,
    /// How many BSP sections failed to load.
    world_failed: usize,
    picker_geometry: Option<geometry::LitWorld>,
    /// The water the map came with, or why it did not read
    /// ([`crate::water`]).
    water: std::result::Result<crate::water::LevelWater, String>,
    /// The structure BSPs' collision surfaces, classified against the
    /// drawn triangles ([`crate::collision_view`]).
    collision: Option<Arc<crate::collision_view::LevelCollision>>,
    /// The placed object tags' collision, read once per tag when the map
    /// opens or a placement first places it ([`crate::object_collision`]).
    objects: crate::object_collision::ObjectCollisions,
    /// The boxes of the object tags first placed since, which the scene has no
    /// model of: of their collision, or as [`Session::know_box`] was told.
    boxes: std::collections::HashMap<TagId, Bounds>,
    /// The structure BSPs' own pathfinding data ([`crate::nav_view`]).
    pathfinding: Arc<crate::nav_view::LevelPathfinding>,
    /// The pathfinding of AI ground built over this map, shown in its
    /// place ([`Session::set_ground_pathfinding`]).
    ground_pathfinding: Option<Arc<crate::nav_view::LevelPathfinding>>,
    /// The bots' nav mesh and spots, when the editor has given them
    /// ([`Session::set_bot_nav`]); they go with the map.
    bot_nav: Option<Arc<crate::nav_view::BotNav>>,
    /// The textured BSP and the placed objects' models, when the map's art
    /// could be read.
    scene: Option<Arc<Scene>>,
    /// The native renderer's art: each BSP's world (decoded textures and
    /// lightmap pages, our bake), the placed objects' models and why any BSP
    /// did not load. Not read when the map opens: the first caller that
    /// draws it reads it ([`Doc::native_art`]), so a Studio whose World is
    /// the game's picture holds none of it.
    #[cfg(feature = "native-preview")]
    native: std::sync::OnceLock<NativeArt>,
    /// What [`Doc::native_art`] reads the native art with.
    #[cfg(feature = "native-preview")]
    native_plan: NativePlan,
    /// A new map (no disc base). A saved package carries the unedited
    /// source as its first layer, read from memory or the store.
    derived: bool,
    /// Imports keep shipped lighting unless saved as a separate Studio package.
    imported: bool,
    /// The map's tag memory as opened: its limit and its `+0x1c`; none for
    /// a cache type with no known limit.
    tag_memory: Option<(u32, u32)>,
    /// The type of the map's cache, which its limits go by.
    cache_type: map::CacheType,
    /// What a build adds to the map's file, as a number that stands for it
    /// ([`Session::set_added`]), and as it was at the last save.
    added: u64,
    saved_added: u64,
}

/// What [`Session::try_out`] set aside, for [`Session::take_back`].
pub struct TryOut {
    history: Tried,
    selection: Vec<(BlockKind, usize)>,
    volume: Option<usize>,
}

/// The native renderer's art for an open map ([`Doc::native`]).
#[cfg(feature = "native-preview")]
#[derive(Clone, Default)]
struct NativeArt {
    loads: Arc<Vec<crate::native_view::NativeLoad>>,
    errors: Vec<(usize, String)>,
    /// Every palette entry's and every placement's own tag.
    models: Arc<crate::native_view::NativeModels>,
}

/// What reads a [`NativeArt`]: whether the session builds art at all, the
/// source executable's palette and where our bakes are.
#[cfg(feature = "native-preview")]
struct NativePlan {
    build: bool,
    palette: Option<crate::native_view::ScenePalette>,
    bakes: Option<BakeRoots>,
}

#[cfg(feature = "native-preview")]
impl Doc {
    fn is_custom(&self) -> bool {
        self.package.is_some() || (self.derived && !self.imported)
    }

    fn lighting_origin(&self) -> level_light::relight::MapOrigin {
        use level_light::relight::MapOrigin;
        if self.is_custom() {
            MapOrigin::Custom
        } else {
            MapOrigin::Shipped
        }
    }

    /// The native art, read on the first call: each BSP's world, its bake as
    /// the game's loader takes it, and the placed objects' models.
    fn native_art(&self) -> &NativeArt {
        self.native.get_or_init(|| {
            if !self.native_plan.build {
                return NativeArt::default();
            }
            let mut map = match self.source.open() {
                Ok(map) => map,
                Err(e) => {
                    return NativeArt {
                        errors: vec![(0, format!("reading the map: {e}"))],
                        ..NativeArt::default()
                    };
                }
            };
            let mut files = crate::scene::resource_files(&self.source);
            let (mut loads, errors) = crate::native_view::read_all_with_palette(
                &mut map,
                &mut files,
                self.native_plan.palette.as_ref(),
            );
            if let Some(roots) = &self.native_plan.bakes {
                for load in &mut loads {
                    load.retake_bake(&mut map, self.lighting_origin(), roots);
                }
            }
            let markers = geometry::markers(&self.scenario);
            let models = crate::native_view::NativeModels::read(
                &mut map,
                &mut files,
                placed_objects(&self.scenario, &markers),
            );
            NativeArt {
                loads: Arc::new(loads),
                errors,
                models: Arc::new(models),
            }
        })
    }
}

/// A map shown read-only: triangles and markers with no scenario to edit
/// (a Halo 1 map, read through `h1_map`).
#[derive(Clone, Debug, Default)]
pub struct Reference {
    pub name: String,
    pub world: Vec<Tri>,
    pub markers: Vec<Marker>,
    /// Its art, when the caller built one ([`crate::scene::reference_scene`]).
    pub scene: Option<Arc<Scene>>,
}

/// Scenes kept for maps opened before (reopening one reuses its art). A
/// few levels are tens of MB each.
const SCENE_CACHE: usize = 4;

/// Which cached scene a map opened from `source` may reuse. A map held in
/// memory (a package resolved over its base) keeps its base's path and
/// region, so its bytes are part of the key: a package can change any
/// tag (a modded map's own scenery, shaders, sky and BSP), and must not be
/// drawn with its base's art.
pub fn scene_key(source: &MapSource, name: &str, cache_key: &str) -> String {
    use std::hash::{Hash, Hasher};
    if let Some(hash) = source.store_hash() {
        return format!("{:?}|{:?}|{name}|{cache_key}|store:{hash}", source.path, source.region);
    }
    let bytes = source.bytes.as_ref().map_or(String::new(), |b| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        b.hash(&mut h);
        format!("|{:016x}+{}", h.finish(), b.len())
    });
    format!(
        "{:?}|{:?}|{name}|{cache_key}{bytes}",
        source.path, source.region
    )
}

/// A drag of the selected placement on a plane (a viewport's
/// primary-button drag).
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub key: u64,
    /// Plane the pointer moves on, and the grab offset from the placement.
    pub plane_point: Vec3,
    pub plane_normal: Vec3,
    pub offset: Vec3,
    pub vertical: bool,
}

/// Why the editor refuses to grow a block when the map has no tag memory
/// left for it (docs/tools/scenario-edit/scenario-editor.md §6, "Tag
/// memory"): the engine's room for this map type is spent.
pub const GROWTH_REFUSAL: &str = "the map is out of tag memory: this block can't get bigger until \
     something else in the map gets smaller (docs/tools/scenario-edit/scenario-editor.md §6)";

/// Why the editor refuses to grow a block while the owner has turned
/// growing off (Edit > Allow growing full blocks).
pub const GROWTH_OFF: &str = "growing full blocks is turned off: turn on Edit > Allow growing \
     full blocks to add past what the map had";

/// Why a script table may not outgrow the map's while growth is off.
pub const SCRIPT_GROWTH_REFUSAL: &str = "a script table is longer than the map's, and growing \
     full blocks is turned off: turn on Edit > Allow growing full blocks to do it";

/// Why a scenario data reference may not grow past the room its source
/// had while growth is off.
pub const DATA_GROWTH_REFUSAL: &str = "the data is longer than it was in the source, and growing \
     full blocks is turned off: turn on Edit > Allow growing full blocks to do it";

/// The map's tag memory: what the engine reserves for its metadata
/// (`+0x1c` of the header) against what the map and the edits now use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagMemory {
    /// The most `+0x1c` may be for this map type on our runtime's arena
    /// (`map::writer::max_metadata_size`, which follows the arena's growth,
    /// `map::arena::GROWTH`).
    pub limit: u32,
    /// `+0x1c` of the map as opened.
    pub source: u32,
    /// What the edits append to the metadata, page-rounded.
    pub appended: u32,
}
impl TagMemory {
    /// Bytes still free: negative when the edits are past the limit.
    pub fn room(&self) -> i64 {
        i64::from(self.limit) - i64::from(self.source) - i64::from(self.appended)
    }
}

/// Where the game's world load finds our bakes ([`Session::bake_roots`]).
#[cfg(feature = "native-preview")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakeRoots {
    /// The checkout: the lightmap recipe's built-in layer.
    pub checkout: std::path::PathBuf,
    /// The runtime data root: `<data>/lightmaps` holds the bundles.
    pub data: std::path::PathBuf,
}

/// The editor state over one map.
pub struct Session {
    doc: Option<Doc>,
    current_bsp: Option<usize>,
    /// The read-only map shown when no map is open for editing.
    reference: Option<Reference>,
    disc_maps: Vec<(String, MapSource)>,
    /// The source executable's default device palette for native material passes.
    #[cfg(feature = "native-preview")]
    pub scene_palette: Option<crate::native_view::ScenePalette>,
    /// The source executable's object stream formats
    /// (`native_render::object_streams::STREAM_FORMATS`), which the sky
    /// model's lit programs read.
    #[cfg(feature = "native-preview")]
    pub stream_formats: Option<native_render::object_streams::StreamFormats>,
    /// The source executable's sky constants
    /// (`scene_extract::layout::sky_rows::SkyConstants`), or why they did
    /// not read.
    #[cfg(feature = "native-preview")]
    pub sky_constants: std::result::Result<scene_extract::layout::sky_rows::SkyConstants, String>,
    /// The source executable's object input defaults
    /// (`scene_extract::layout::object_lighting::defaults_from_image`),
    /// which the placed objects' lit programs fall back on; `None` when
    /// they do not read.
    #[cfg(feature = "native-preview")]
    pub object_defaults: Option<scene_extract::layout::object_lighting::Defaults>,
    /// Where the game's loader finds our bakes: the checkout (the recipe
    /// stack's built-in layer) and the data root (`<data>/lightmaps`). The
    /// native worlds take their BSPs' bakes from it as the game does
    /// ([`crate::native_view::NativeLoad::take_bake`]); `None`: no bake,
    /// the no-bake path.
    #[cfg(feature = "native-preview")]
    pub bake_roots: Option<BakeRoots>,
    /// Bumped when a native world's bake changed ([`Self::retake_bakes`]):
    /// the viewport uploads the worlds again.
    #[cfg(feature = "native-preview")]
    bake_rev: u64,
    status: String,
    selected: Option<(BlockKind, usize)>,
    /// The rest of a multi-selection ([`multi`]), beside [`Self::selected`].
    extra: Vec<(BlockKind, usize)>,
    /// The selected trigger volume, by index. Selecting a placement clears
    /// it and selecting one clears the placements.
    volume: Option<usize>,
    /// The selected level collision surface, by index into
    /// [`crate::collision_view::LevelCollision::surfaces`]. Cleared as the
    /// volume is.
    surface: Option<usize>,
    /// The selected pathfinding sector, bot polygon, bot link or spot.
    /// Cleared as the surface is.
    nav: Option<crate::nav_view::NavPick>,
    /// The ready-made structures that stand in the level ([`stood`]).
    stood: Vec<stood::Stood>,
    /// The number of the one selected. Cleared as the volume is.
    stood_selected: Option<u32>,
    /// The others that are selected with it.
    stood_also: Vec<u32>,
    camera: Camera,
    markers: Vec<Marker>,
    /// Bumped whenever the markers or the selection change, so a viewport
    /// knows to rebuild its marker buffer.
    markers_rev: u64,
    placement_rev: u64,
    /// Bumped whenever a map is opened, so a viewport re-uploads the world.
    world_rev: u64,
    drag: Option<Drag>,
    /// The merge key of the gizmo gesture in progress, if any.
    gesture: Option<u64>,
    next_key: u64,
    /// Why nothing is edited for now ([`Self::hold`]).
    held: Option<&'static str>,
    /// What numbers the undo steps ([`Self::share_steps`]).
    steps: Arc<AtomicU64>,
    /// Whether adding may grow a block past its source size (appending it
    /// to the map's metadata). Off: the engine's headroom for more tag
    /// memory is not established (docs/tools/scenario-edit/scenario-editor.md §6).
    allow_growth: bool,
    /// The runtime data root; packages live in `<data>/maps`.
    data_root: PathBuf,
    /// The last package saved or opened.
    last_package: Option<(String, content::MapId)>,
    /// Built scenes by map (path, region, name), newest last.
    scenes: Vec<(String, Arc<Scene>)>,
    /// Whether opening a map builds its [`Scene`] (textures and models).
    pub build_scenes: bool,
    /// Retain the textured structure of multi-BSP levels for one picker draw.
    pub keep_picker_geometry: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            doc: None,
            current_bsp: None,
            reference: None,
            disc_maps: Vec::new(),
            #[cfg(feature = "native-preview")]
            scene_palette: None,
            #[cfg(feature = "native-preview")]
            stream_formats: None,
            #[cfg(feature = "native-preview")]
            sky_constants: Err("no source executable was read".into()),
            #[cfg(feature = "native-preview")]
            object_defaults: None,
            #[cfg(feature = "native-preview")]
            bake_roots: None,
            #[cfg(feature = "native-preview")]
            bake_rev: 0,
            status: "Open a .map file, or a disc image to pick a map from it.".into(),
            selected: None,
            extra: Vec::new(),
            volume: None,
            surface: None,
            nav: None,
            stood: Vec::new(),
            stood_selected: None,
            stood_also: Vec::new(),
            camera: Camera::default(),
            markers: Vec::new(),
            markers_rev: 0,
            placement_rev: 0,
            world_rev: 0,
            drag: None,
            gesture: None,
            next_key: 1,
            held: None,
            steps: Arc::default(),
            allow_growth: true,
            data_root: content::store::default_data_root(),
            last_package: None,
            scenes: Vec::new(),
            build_scenes: true,
            keep_picker_geometry: false,
        }
    }

    /// The status line: what the last action did or why it failed.
    pub fn status(&self) -> &str {
        &self.status
    }
    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

    /// Where packages are saved and listed: `<root>/maps`. Defaults to
    /// the runtime's default data root (`h2 play` without `--data`).
    pub fn set_data_root(&mut self, root: impl Into<PathBuf>) {
        self.data_root = root.into();
    }

    /// The data folder, where an import writes a level's light and water.
    pub fn data_root(&self) -> &Path {
        &self.data_root
    }
    pub fn maps_dir(&self) -> PathBuf {
        content::store::maps_dir(&self.data_root)
    }
    /// Whether a map is open.
    pub fn is_open(&self) -> bool {
        self.doc.is_some()
    }
    /// The open map's name, as a package's base names it.
    pub fn map_name(&self) -> Option<&str> {
        self.doc.as_ref().map(|d| d.name.as_str())
    }
    /// The package the open state came from or was last saved to.
    pub fn package_dir(&self) -> Option<&str> {
        self.doc.as_ref()?.package.as_deref()
    }
    /// The last package saved or opened, and its `MapId`.
    pub fn last_package(&self) -> Option<&(String, content::MapId)> {
        self.last_package.as_ref()
    }
    /// The maps of the disc listed by [`Self::open_disc`].
    pub fn disc_maps(&self) -> &[(String, MapSource)] {
        &self.disc_maps
    }

    /// Save the current state as a map package under [`Self::maps_dir`]:
    /// one patch from the base (the disc's map) to now, the manifest and
    /// the image. Saving to the package that was opened (or last saved)
    /// replaces its layer; another existing directory is refused.
    pub fn save_package(&mut self, form: &PackageForm) -> Result<SavedPackage> {
        let maps = self.maps_dir();
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        let saved = package::save_package(
            &maps,
            &doc.name,
            &doc.source,
            &doc.scenario,
            form,
            doc.package.as_deref(),
            doc.derived,
        )?;
        let changes = doc.scenario.changes();
        doc.history.seal();
        self.record_package_save(&saved, &form.dir, form.activate, changes);
        Ok(saved)
    }

    /// Rewrite the open package's map patch and keep its other contents.
    pub fn rewrite_package(&mut self) -> Result<SavedPackage> {
        let job = self.package_save()?;
        let saved = job.write()?;
        self.landed(&job, &saved);
        match saved {
            Saved::Package(saved) => Ok(saved),
            Saved::File(_) => unreachable!("a package save writes a package"),
        }
    }

    /// [`Self::rewrite_package`] of the map as it is now, to write on any
    /// thread.
    pub fn package_save(&mut self) -> Result<SaveJob> {
        let maps = self.maps_dir();
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        let dir = doc.package.clone().ok_or(Error::Save("no package is open"))?;
        let to = SaveTo::Package { maps, dir, map: doc.name.clone(), derived: doc.derived };
        self.save_job(to)
    }

    /// [`Self::save_as`] of the map as it is now, to write on any thread.
    pub fn file_save(&mut self, path: impl Into<PathBuf>) -> Result<SaveJob> {
        self.save_job(SaveTo::File(path.into()))
    }

    fn save_job(&mut self, to: SaveTo) -> Result<SaveJob> {
        let rev = self.world_rev;
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        // An edit made while it is written is a step of its own.
        doc.history.seal();
        Ok(SaveJob {
            rev,
            source: doc.source.clone(),
            scenario: doc.scenario.clone(),
            mouths: Vec::new(),
            finish: None,
            plants: false,
            added: doc.added,
            to,
        })
    }

    /// Whether `job` is of the map open now.
    pub fn is_of_open_map(&self, job: &SaveJob) -> bool {
        self.doc.is_some() && self.world_rev == job.rev
    }

    /// Count what `job` wrote as saved: the edits since stay unsaved.
    /// `false`, and nothing counted, when another map is open by now.
    pub fn landed(&mut self, job: &SaveJob, saved: &Saved) -> bool {
        if !self.is_of_open_map(job) {
            return false;
        }
        let changes = job.scenario.changes();
        match (&job.to, saved) {
            (SaveTo::Package { dir, .. }, Saved::Package(saved)) => {
                self.record_package_save(saved, dir, false, changes);
            }
            (SaveTo::File(path), saved) => {
                if let Some(doc) = self.doc.as_mut() {
                    doc.saved = changes;
                }
                self.status = format!("saved {} ({} bytes)", path.display(), saved.bytes());
            }
            (SaveTo::Package { .. }, Saved::File(_)) => unreachable!("a package save writes a package"),
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.saved_level = SavedLevel::of(&job.scenario);
            doc.saved_step = doc.history.step_serial();
            doc.saved_added = job.added;
            if job.plants {
                doc.saved_plants = job.scenario.plants().clone();
            }
        }
        true
    }

    fn record_package_save(&mut self, saved: &SavedPackage, dir: &str, activate: bool, changes: Changes) {
        let doc = self.doc.as_mut().expect("a package save needs an open map");
        doc.saved = changes;
        doc.saved_level = SavedLevel::of(&doc.scenario);
        doc.saved_step = doc.history.step_serial();
        doc.package = Some(dir.to_owned());
        self.last_package = Some((dir.to_owned(), saved.id));
        self.status = format!(
            "saved package {} ({} {} bytes{}), MapId {}",
            saved.dir.display(),
            saved.format.extension().to_ascii_uppercase(),
            saved.patch_len,
            if activate { ", active" } else { "" },
            saved.id
        );
    }

    /// The packages for the open map under [`Self::maps_dir`].
    pub fn packages(&self) -> Vec<content::Package> {
        match self.map_name() {
            Some(name) => package::packages_for(&self.maps_dir(), name),
            None => Vec::new(),
        }
    }

    /// Open package `dir` for the open map: resolve it over the map's base
    /// and make the result the current, unedited state. Refused over
    /// unsaved edits, as switching maps is.
    pub fn open_package(&mut self, dir: &str) -> Result<content::MapId> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        if self.is_dirty() {
            return Err(Error::Refused(
                "the open map has unsaved edits: save or undo them first",
            ));
        }
        let (name, base) = (doc.name.clone(), doc.source.base());
        let (source, p) = package::open_package(&self.maps_dir(), dir, &base)?;
        if !p.manifest.base.map.eq_ignore_ascii_case(&name) {
            return Err(Error::Package(format!(
                "{dir} is a package for {}, not {name}",
                p.manifest.base.map
            )));
        }
        self.open_named(source, &name)?;
        if let Some(doc) = self.doc.as_mut() {
            doc.package = Some(dir.to_owned());
        }
        self.last_package = Some((dir.to_owned(), p.id));
        self.status = format!(
            "opened package {dir} ({}), MapId {}",
            p.manifest.package.name, p.id
        );
        Ok(p.id)
    }

    /// The package form's starting values: the opened package's, else a
    /// new one.
    pub fn form_defaults(&self) -> PackageForm {
        let name = self.map_name().unwrap_or("map").to_owned();
        let opened = self.package_dir().and_then(|dir| {
            let m = self
                .packages()
                .into_iter()
                .find(|p| p.dir_name() == dir)?
                .manifest;
            Some(PackageForm {
                name: m.package.name,
                author: m.package.author.unwrap_or_default(),
                description: m.package.description.unwrap_or_default(),
                image: None,
                dir: dir.to_owned(),
                activate: false,
                tool: m.package.tool,
                space: m.package.space,
            })
        });
        opened.unwrap_or_else(|| PackageForm {
            name: format!("{name} edit"),
            dir: PackageForm::default_dir(&name, "edit"),
            ..PackageForm::default()
        })
    }

    /// Open a map, named by its file name (or its name on the disc). The
    /// source is only read; edits stay in memory until saved.
    pub fn open(&mut self, source: MapSource) -> Result<()> {
        let name = self
            .disc_maps
            .iter()
            .find(|(_, s)| *s == source)
            .map(|(n, _)| n.clone())
            .or_else(|| {
                (source.region.is_none())
                    .then(|| source.path.file_stem()?.to_str().map(str::to_owned))
                    .flatten()
            })
            .unwrap_or_else(|| "map".into());
        self.open_named(source, &name)
    }

    /// Open a map whose name (`maps\\<name>.map`) is `name`: read its
    /// scenario and its structure BSP (with the shared caches next to it).
    pub fn open_named(&mut self, source: MapSource, name: &str) -> Result<()> {
        self.open_keyed(source, name, "")
    }

    /// Open a new map (a package with no disc base) from memory or the
    /// store. Its location is only where the shared
    /// caches are found. `package` is the package directory it came from,
    /// which a save then replaces; `None` saves as a new package.
    pub fn open_derived(
        &mut self,
        source: MapSource,
        name: &str,
        package: Option<String>,
        cache_key: &str,
    ) -> Result<()> {
        if source.bytes.is_none() && !source.is_store() {
            return Err(Error::Save("a new map needs its bytes or a store image"));
        }
        self.open_keyed(source, name, cache_key)?;
        if let Some(doc) = self.doc.as_mut() {
            doc.derived = true;
            doc.package = package;
        }
        Ok(())
    }

    /// Whether the open map is lit by our own bakes: a new map or a
    /// package's, and never a shipped level.
    #[cfg(feature = "native-preview")]
    pub fn is_custom(&self) -> bool {
        self.doc.as_ref().is_some_and(Doc::is_custom)
    }

    /// Whether the open map is a new map (no disc base).
    pub fn is_derived(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.derived)
    }

    /// Whether the open map is a level the tag store serves, opened through
    /// the import (not a new map, whatever its package state).
    pub fn is_store_import(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.imported && d.source.is_store())
    }

    /// Show a map read-only (closing any open map).
    pub fn open_reference(&mut self, reference: Reference) {
        self.doc = None;
        self.selected = None;
        self.volume = None;
        self.surface = None;
        self.nav = None;
        self.stood.clear();
        self.stood_selected = None;
        self.drag = None;
        self.gesture = None;
        self.camera = Camera::frame(&frame_bounds(&reference.world, &reference.markers));
        let art = reference.scene.as_ref().map_or(String::new(), |s| {
            format!(
                ", {} of {} shaders textured, {} lightmap pages",
                s.stats.textured, s.stats.shaders, s.stats.lightmap_pages
            )
        });
        self.status = format!(
            "{} triangles, {} placements{art} (read only)",
            reference.world.len(),
            reference.markers.len()
        );
        self.reference = Some(reference);
        self.current_bsp = None;
        self.world_rev += 1;
        self.refresh_markers();
    }

    /// The map shown read-only, if any.
    pub fn reference(&self) -> Option<&Reference> {
        self.reference.as_ref()
    }

    fn open_keyed(&mut self, source: MapSource, name: &str, cache_key: &str) -> Result<()> {
        let read = read_map(source, name, cache_key, &self.read_options(), &mut |_| true)?;
        self.install(read);
        Ok(())
    }

    /// Close the open map, dropping unsaved edits.
    pub fn close(&mut self) {
        self.doc = None;
        self.reference = None;
        self.selected = None;
        self.volume = None;
        self.surface = None;
        self.nav = None;
        self.stood.clear();
        self.stood_selected = None;
        self.drag = None;
        self.gesture = None;
        self.current_bsp = None;
        self.world_rev += 1;
        self.refresh_markers();
    }

    /// List the maps on a disc image, for a map picker.
    pub fn open_disc(&mut self, iso: &Path) -> Result<()> {
        self.disc_maps = MapSource::disc_maps(iso)?;
        self.status = format!("{} maps on the disc", self.disc_maps.len());
        Ok(())
    }

    pub fn scenario(&self) -> Option<&Scenario> {
        self.doc.as_ref().map(|d| &d.scenario)
    }
    /// Cache-header checksum of the loaded bytes, stable across edits in memory.
    pub fn source_checksum(&self) -> Option<u32> {
        self.doc.as_ref().map(|d| d.source_checksum)
    }

    /// The internal map name reported by the game and the cache's scenario path.
    /// A renamed file or a package can have a different document name.
    pub fn source_identity(&self) -> Option<(&str, &str)> {
        let doc = self.doc.as_ref()?;
        Some((&doc.cache_name, &doc.scenario_path))
    }

    /// Largest room count, read with the structure without a second
    /// pass over the level's geometry targets.
    pub fn max_clusters(&self) -> Option<usize> {
        self.doc.as_ref()?.max_clusters
    }

    /// The open map's source.
    pub fn source(&self) -> Option<&MapSource> {
        self.doc.as_ref().map(|d| &d.source)
    }
    /// Give the open map a level to hit, for tests of tools that act
    /// where the cursor meets the level: the invented map has no BSP.
    #[doc(hidden)]
    pub fn set_world_for_tests(&mut self, tris: Vec<Tri>) {
        if let Some(d) = self.doc.as_mut() {
            d.world = Arc::new(tris);
        }
    }

    /// Drop the open map's textured scene so the viewport draws its grey
    /// world (what [`Self::set_world_for_tests`] sets): with a scene the
    /// scene's own world is drawn and the grey one is not.
    #[doc(hidden)]
    pub fn clear_scene_for_tests(&mut self) {
        if let Some(d) = self.doc.as_mut() {
            d.scene = None;
        }
    }

    /// Give the open map a scene of the test's own (a sky model's parts for
    /// the 3D sky's survey, `app::sky3d`).
    #[doc(hidden)]
    pub fn set_scene_for_tests(&mut self, scene: Scene) {
        if let Some(d) = self.doc.as_mut() {
            d.scene = Some(Arc::new(scene));
        }
    }

    /// Give the open map water it came with: the invented map has none.
    #[doc(hidden)]
    pub fn set_water_for_tests(&mut self, water: std::result::Result<crate::water::LevelWater, String>) {
        if let Some(d) = self.doc.as_mut() {
            d.water = water;
            self.world_rev += 1;
        }
    }

    /// The structure BSP's triangles, and how many sections failed to load.
    pub fn world(&self) -> (&[Tri], usize) {
        match (&self.doc, &self.reference) {
            (Some(d), _) => (&d.world, d.world_failed),
            (None, Some(r)) => (&r.world, 0),
            (None, None) => (&[], 0),
        }
    }
    /// The water the open map came with, or why it did not read. Water the
    /// editor lays is not in it.
    pub fn water(&self) -> std::result::Result<Option<&crate::water::LevelWater>, &str> {
        self.doc.as_ref().map(|d| d.water.as_ref()).transpose().map_err(String::as_str)
    }
    /// The open map's textured world and object models, if built.
    pub fn scene(&self) -> Option<&Arc<Scene>> {
        match (&self.doc, &self.reference) {
            (Some(d), _) => d.scene.as_ref(),
            (None, Some(r)) => r.scene.as_ref(),
            (None, None) => None,
        }
    }

    /// The open map's BSPs for the native renderer (none for a reference
    /// map, or when scenes are not built), shared with the viewport. The
    /// first call reads them; [`Self::native_loaded`] asks without.
    #[cfg(feature = "native-preview")]
    pub fn native_world(&self) -> Option<&Arc<Vec<crate::native_view::NativeLoad>>> {
        self.doc.as_ref().map(|d| &d.native_art().loads)
    }

    /// Whether the native art (worlds with their textures, lightmap pages
    /// and bake, and the objects' models) is in memory. A map open reads
    /// none; the first draw of the level does.
    #[cfg(feature = "native-preview")]
    pub fn native_loaded(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.native.get().is_some())
    }

    /// Takes each loaded native world's bake again from [`Self::bake_roots`]
    /// (a background bake wrote a bundle): the Game mode
    /// binds the new one at the next upload. Returns how many BSPs'
    /// bakes changed; with any, [`Self::bake_rev`] moves on. With no native
    /// art read, nothing is held to retake: the first read takes the bake
    /// from the roots as they stand.
    #[cfg(feature = "native-preview")]
    pub fn retake_bakes(&mut self) -> std::result::Result<usize, String> {
        let roots = self.bake_roots.clone().ok_or("no bake roots")?;
        let Some(doc) = self.doc.as_mut() else { return Ok(0) };
        doc.native_plan.bakes = Some(roots.clone());
        if doc.native.get().is_none() {
            return Ok(0);
        }
        let mut level = doc.source.open().map_err(|e| format!("reading the map: {e}"))?;
        let mut changed = 0;
        let origin = doc.lighting_origin();
        if let Some(art) = doc.native.get_mut() {
            for load in Arc::make_mut(&mut art.loads).iter_mut() {
                if load.retake_bake(&mut level, origin, &roots) {
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.bake_rev += 1;
        }
        Ok(changed)
    }

    /// Moves on when a native world's bake changes ([`Self::retake_bakes`]).
    #[cfg(feature = "native-preview")]
    pub fn bake_rev(&self) -> u64 {
        self.bake_rev
    }

    /// The BSPs whose native world did not load, by index, and why (reads
    /// the native art when it is not read yet).
    #[cfg(feature = "native-preview")]
    pub fn native_errors(&self) -> &[(usize, String)] {
        self.doc.as_ref().map_or(&[], |d| d.native_art().errors.as_slice())
    }

    /// The placed objects' models for the native renderer, shared with
    /// the viewport (none for a reference map, or when scenes are not
    /// built). The first call reads them with the native worlds.
    #[cfg(feature = "native-preview")]
    pub fn native_models(&self) -> Option<&Arc<crate::native_view::NativeModels>> {
        self.doc.as_ref().map(|d| &d.native_art().models)
    }

    /// Every object tag the map's palettes and placements name, repeats
    /// among them: the ones [`Self::native_models`] reads.
    pub fn placed_object_tags(&self) -> Vec<TagId> {
        let Some(doc) = &self.doc else { return Vec::new() };
        placed_objects(&doc.scenario, &geometry::markers(&doc.scenario))
    }

    /// Whether a placement has a drawable model in this map (the scene's:
    /// asking never reads the native art).
    pub fn has_placement_model(&self, marker: &Marker) -> bool {
        self.scene().is_some_and(|s| s.model_of(marker).is_some()) || self.late_box(marker).is_some()
    }

    /// The box of an object that was first placed after the map opened.
    pub fn late_box(&self, marker: &Marker) -> Option<Bounds> {
        self.doc.as_ref()?.boxes.get(&marker.object?).copied()
    }

    /// Says how large the object tag `object` is, one the map lacks.
    pub fn know_box(&mut self, object: TagId, local: Bounds) {
        if let Some(doc) = &mut self.doc
            && doc.boxes.insert(object, local) != Some(local)
        {
            self.markers_rev += 1;
        }
    }

    /// Changes when another map (or none) is opened.
    pub fn world_rev(&self) -> u64 {
        self.world_rev
    }
    /// A marker per placement with a position, in block order.
    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }
    /// Changes whenever [`Self::markers`] or the selection change.
    pub fn markers_rev(&self) -> u64 {
        self.markers_rev
    }
    /// Revision of the authored placement data (including edits and undo).
    /// Selection alone leaves the cached placement forms valid.
    pub fn placement_rev(&self) -> u64 {
        self.placement_rev
    }
    /// Revision of the open map's writes a renderer reads
    /// ([`Scenario::art_rev`]): from 0 when a map opens.
    pub fn art_rev(&self) -> u64 {
        self.doc.as_ref().map_or(0, |d| d.scenario.art_rev())
    }

    fn refresh_markers(&mut self) {
        self.placement_rev += 1;
        self.markers = match (&self.doc, &self.reference) {
            (Some(d), _) => geometry::markers(&d.scenario),
            (None, Some(r)) => r.markers.clone(),
            (None, None) => Vec::new(),
        };
        self.read_new_objects();
        #[cfg(feature = "native-preview")]
        self.read_new_models();
        self.markers_rev += 1;
    }

    /// Read the collision of object tags the markers place that were not
    /// placed when the map opened (a placement switched to another palette
    /// entry, an item reference set to another tag). Each tag is read
    /// once; nothing is read once the map's tag metadata has failed.
    fn read_new_objects(&mut self) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        if doc.objects.error.is_some() {
            return;
        }
        let new: Vec<TagId> = self
            .markers
            .iter()
            .filter_map(|m| m.object)
            .filter(|&o| doc.objects.of(o).is_none())
            .collect();
        if new.is_empty() {
            return;
        }
        match doc.source.open() {
            Ok(mut map) => {
                doc.objects.add(&mut map, new.iter().copied());
                for object in new {
                    if let Some(local) = doc.objects.of(object).and_then(|c| c.bounds()) {
                        doc.boxes.entry(object).or_insert(local);
                    }
                }
            }
            Err(e) => doc.objects.error = Some(format!("reading new objects: {e}")),
        }
    }

    /// Read the native models of object tags the markers place that were
    /// not read when the map opened, the same way
    /// [`Self::read_new_objects`] reads their collision. Only a map whose
    /// native art is read reads them; the viewport sees a new
    /// [`Self::native_models`] and uploads it.
    #[cfg(feature = "native-preview")]
    fn read_new_models(&mut self) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        // Models are read with the native art: nothing to add before it.
        let Some(art) = doc.native.get_mut() else {
            return;
        };
        if art.loads.is_empty() {
            return;
        }
        let unread: Vec<TagId> = self
            .markers
            .iter()
            .filter_map(|m| m.object)
            .filter(|&o| o != TagId::NULL && !art.models.has_read(o))
            .collect();
        if unread.is_empty() {
            return;
        }
        let mut files = crate::scene::resource_files(&doc.source);
        let models = std::sync::Arc::make_mut(&mut art.models);
        match doc.source.open() {
            Ok(mut map) => models.add(&mut map, &mut files, unread),
            Err(e) => models
                .errors
                .push((TagId::NULL, format!("reading new models: {e}"))),
        }
    }

    pub fn opening_point(&self) -> Option<usize> {
        self.doc.as_ref()?.opening_point
    }

    pub fn camera(&self) -> &Camera {
        &self.camera
    }
    pub fn camera_mut(&mut self) -> &mut Camera {
        &mut self.camera
    }
    /// Frame the whole map (world and placements).
    pub fn frame_all(&mut self) {
        let world = self.world().0;
        self.camera = Camera::frame_fill(&frame_bounds(world, &self.markers), FRAME_ASPECT, FRAME_FILL);
    }
    /// The bounds **Frame all** frames (the play space, see [`play_bounds`]).
    pub fn play_bounds(&self) -> Bounds {
        play_bounds(self.world().0, &self.markers)
    }
    /// The bounds opening a level frames (the play space its placements
    /// mark, see [`opening_bounds`]).
    pub fn opening_bounds(&self) -> Bounds {
        opening_bounds(self.world().0, &self.markers)
    }
    /// Frame the play space ([`opening_bounds`]) from open air. A low
    /// three-quarter view gives way to a view across the level when the
    /// structure hides its placements ([`Camera::frame_play_clear`]).
    pub fn frame_play(&mut self, aspect: f32) {
        self.camera = Camera::frame_play_clear(&self.opening_bounds(), aspect, self.world().0, &opening_points(&self.markers));
    }
    /// Point the camera at the selected placement.
    pub fn focus_selected(&mut self) {
        if let Some(sel) = self.selected
            && let Some(m) = self.markers.iter().find(|m| (m.block, m.index) == sel)
        {
            self.camera.target = m.position;
            // The exact pose a level opens at would hold the eye where it was.
            if self.camera.exact.take().is_some() {
                self.camera.distance = self.camera.distance.max(4.0);
            }
        }
    }

    pub fn selected(&self) -> Option<(BlockKind, usize)> {
        self.selected
    }
    pub fn select(&mut self, selection: Option<(BlockKind, usize)>) {
        self.extra.clear();
        self.volume = None;
        self.surface = None;
        self.nav = None;
        self.stood_selected = None;
        if selection != self.selected
            && let Some(doc) = self.doc.as_mut()
        {
            doc.history.seal();
        }
        self.selected = selection;
        self.markers_rev += 1;
    }

    /// The open map's trigger volumes.
    pub fn volumes(&self) -> Option<&Volumes> {
        self.scenario().map(|s| &s.volumes)
    }

    /// The selected trigger volume's index.
    pub fn selected_volume(&self) -> Option<usize> {
        self.volume
            .filter(|&i| self.volumes().is_some_and(|v| i < v.triggers.len()))
    }

    /// Select a trigger volume (clearing the placements), or none.
    pub fn select_volume(&mut self, index: Option<usize>) {
        self.select(None);
        self.volume = index;
        self.markers_rev += 1;
    }

    /// The nearest visible world-space trigger volume a camera ray enters.
    pub fn pick_volume(&self, ray: &Ray, layers: &Layers) -> Option<usize> {
        self.pick_filtered_volume(ray, layers, |_| true)
    }

    /// Intersect only boxes represented in the projected view. Distant
    /// dots and clusters are picked at their screen positions instead.
    pub fn pick_filtered_volume(
        &self,
        ray: &Ray,
        layers: &Layers,
        accepts: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        self.pick_filtered_volume_t(ray, layers, accepts).map(|(_, i)| i)
    }

    /// As [`Self::pick_filtered_volume`], with how far along the ray it is entered.
    pub fn pick_filtered_volume_t(
        &self,
        ray: &Ray,
        layers: &Layers,
        accepts: impl Fn(usize) -> bool,
    ) -> Option<(f32, usize)> {
        let shown = |kind: VolumeKind| layers.visible(LayerId::Volume(kind));
        self.volumes()?.pick_filtered(ray, shown, accepts)
    }

    /// The placement under a camera ray, if any.
    pub fn pick(&self, ray: &Ray) -> Option<(BlockKind, usize)> {
        match self.scene() {
            Some(s) => s.pick(&self.markers, ray),
            None => geometry::pick(&self.markers, ray),
        }
    }

    /// The visible placement under a camera ray in an unpaired viewport.
    pub fn pick_visible(&self, ray: &Ray, layers: &Layers) -> Option<(BlockKind, usize)> {
        self.pick_visible_linked(ray, layers, &BTreeSet::new())
    }

    /// As [`Self::pick_visible`], with the authoring glyphs of placements
    /// represented by live objects.
    pub fn pick_visible_linked(
        &self,
        ray: &Ray,
        layers: &Layers,
        linked: &BTreeSet<(BlockKind, usize)>,
    ) -> Option<(BlockKind, usize)> {
        self.pick_filtered_linked(ray, layers, linked, |_, _| true)
    }

    /// Keep mesh picks on their geometry. Suppress the old glyph hit sphere
    /// for rows represented by projected dots or counted clusters.
    pub fn pick_filtered_linked(
        &self,
        ray: &Ray,
        layers: &Layers,
        linked: &BTreeSet<(BlockKind, usize)>,
        glyph_visible: impl Fn(BlockKind, usize) -> bool,
    ) -> Option<(BlockKind, usize)> {
        self.pick_filtered_linked_t(ray, layers, linked, glyph_visible).map(|(_, b, i)| (b, i))
    }

    /// As [`Self::pick_filtered_linked`], with how far along the ray the
    /// hit is, to test it against what stands in front of it.
    pub fn pick_filtered_linked_t(
        &self,
        ray: &Ray,
        layers: &Layers,
        linked: &BTreeSet<(BlockKind, usize)>,
        glyph_visible: impl Fn(BlockKind, usize) -> bool,
    ) -> Option<(f32, BlockKind, usize)> {
        if let Some(scene) = self.scene() {
            return scene.pick_visible(&self.markers, ray, layers, &self.selection(), linked, glyph_visible);
        }
        if !layers.visible(LayerId::Markers) {
            return None;
        }
        let markers = self.markers.iter()
            .filter(|m| layers.placement(m.block) && glyph_visible(m.block, m.index));
        geometry::pick_glyph(markers, ray)
    }

    /// Edits since the last save (undoing back to the saved state clears it).
    pub fn is_dirty(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|d| {
                d.added != d.saved_added
                    || *d.scenario.plants() != d.saved_plants
                    || *d.scenario.fog() != d.saved_fog
                    || d.scenario.flocks() != d.saved_flocks
                    || d.scenario.changes() != d.saved
            })
    }

    /// [`Self::is_dirty`] of what is placed on the level and what the other
    /// tools changed: the tag editor's edits are not counted, for a document
    /// that saves those by themselves.
    pub fn is_level_dirty(&self) -> bool {
        self.is_geometry_dirty() || self.is_placed_dirty()
    }

    /// [`Self::is_level_dirty`] without the Modeling tool's edits.
    pub fn is_placed_dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| {
            *d.scenario.plants() != d.saved_plants
                || *d.scenario.fog() != d.saved_fog
                || d.scenario.flocks() != d.saved_flocks
                || d.scenario.placed_changes() != d.saved_level.placed
        })
    }

    /// [`Self::is_level_dirty`] of the Modeling tool's edits alone.
    pub fn is_geometry_dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| *d.scenario.geometry_changes() != d.saved_level.geometry)
    }

    /// Count what is placed on the level as saved. The Modeling tool's edits
    /// are saved by themselves ([`Self::mark_geometry_saved`]), and so are
    /// the tag editor's.
    pub fn mark_placed_saved(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.saved_level.placed = doc.scenario.placed_changes();
            doc.saved_step = doc.history.step_serial();
            doc.saved_plants = doc.scenario.plants().clone();
            doc.saved_fog = doc.scenario.fog().clone();
            doc.saved_flocks = doc.scenario.flocks().to_vec();
            doc.saved_added = doc.added;
            doc.history.seal();
        }
    }

    /// A package has the Modeling tool's edits as `saved` was: those since
    /// stay unsaved.
    pub fn mark_geometry_saved(&mut self, saved: GeometryChanges) {
        if let Some(doc) = self.doc.as_mut() {
            doc.saved_level.geometry = saved;
        }
    }

    /// [`Scenario::edits_beyond_lines`] of the open map; none with no map.
    pub fn edits_beyond_lines(&self) -> Vec<&'static str> {
        self.doc
            .as_ref()
            .map(|d| d.scenario.edits_beyond_lines())
            .unwrap_or_default()
    }

    /// Count the edits as they are as saved without writing the map: the
    /// caller wrote every one elsewhere (an edit target's lines and map
    /// patch). The undo history stays.
    pub fn mark_saved(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.saved = doc.scenario.changes();
            doc.saved_level = SavedLevel::of(&doc.scenario);
            doc.saved_step = doc.history.step_serial();
            doc.saved_plants = doc.scenario.plants().clone();
            doc.saved_fog = doc.scenario.fog().clone();
            doc.saved_flocks = doc.scenario.flocks().to_vec();
            doc.saved_added = doc.added;
            doc.history.seal();
        }
    }


    /// Write the edited map to `path`: the source with the changed fields
    /// patched and the checksum repaired. Never overwrites the source.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<u64> {
        let job = self.file_save(path.as_ref())?;
        let saved = job.write()?;
        self.landed(&job, &saved);
        Ok(saved.bytes())
    }

    /// Apply an edit as one undo step (or merged into the last, by its
    /// merge key).
    pub fn apply(&mut self, command: Command) -> Result<()> {
        self.apply_command(command, false)
    }

    /// The package supplies the saved structure assignments along with
    /// its rows, even when the editor has not classified the floors yet.
    pub fn apply_saved_rows(&mut self, command: Command) -> Result<()> {
        self.apply_command(command, true)
    }

    fn apply_command(&mut self, mut command: Command, saved: bool) -> Result<()> {
        if let Some(why) = self.held {
            return Err(Error::Refused(why));
        }
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        command.ops = doc.scenario.with_flag_rules(command.ops);
        if let Some(level) = &doc.collision {
            bsp::place(&doc.scenario, level, self.current_bsp, &mut command);
        } else if !saved && bsp::needs_location(&doc.scenario, &command) {
            return Err(Error::Refused("The level's collision is still being read"));
        }
        let can_grow = command.ops.iter().any(crate::edit::Op::can_grow);
        doc.history.share_steps(&self.steps);
        doc.history.apply(&mut doc.scenario, command)?;
        // Only an op that adds can need room; a drag's sets never do.
        if can_grow && self.out_of_room() {
            let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
            doc.history.undo(&mut doc.scenario)?;
            self.refresh_markers();
            return Err(Error::Refused(GROWTH_REFUSAL));
        }
        self.refresh_markers();
        Ok(())
    }

    /// Refuse every edit, undo and redo with `why`, until this is given
    /// `None`: the map is being built again from its saved copy, and an edit
    /// made meanwhile would be in neither.
    pub fn hold(&mut self, why: Option<&'static str>) {
        self.held = why;
    }

    /// Say what a build adds to the map's file when it is saved: `key`
    /// stands for all of it, 0 for nothing. A map whose file lacks some of it
    /// has unsaved changes.
    pub fn set_added(&mut self, key: u64) {
        if let Some(doc) = &mut self.doc {
            doc.added = key;
        }
    }

    /// The type of the open map's cache.
    pub fn cache_type(&self) -> Option<map::CacheType> {
        self.doc.as_ref().map(|d| d.cache_type)
    }

    /// The map's tag memory and what the edits so far append to it: the
    /// headroom growing a block comes out of. `None` for a map of a cache
    /// type with no known limit (the save still checks the writer's).
    pub fn tag_memory(&self) -> Option<TagMemory> {
        let doc = self.doc.as_ref()?;
        let (limit, source) = doc.tag_memory?;
        Some(TagMemory { limit, source, appended: doc.scenario.changes().appended_bytes() })
    }
    /// Bytes of tag memory still free for growing blocks.
    pub fn growth_room(&self) -> Option<i64> {
        self.tag_memory().map(|m| m.room())
    }
    fn out_of_room(&self) -> bool {
        self.growth_room().is_some_and(|r| r < 0)
    }
    /// Why a block of `len` elements, whose source held `capacity`, may
    /// not be written: growing is turned off, or the map has no room for
    /// the copy. `elem` is an element's size in bytes. `None` when it fits
    /// in place or in the headroom.
    pub fn block_growth_refusal(&self, len: usize, capacity: usize, elem: usize) -> Option<&'static str> {
        if len <= capacity {
            return None;
        }
        if !self.allow_growth {
            return Some(GROWTH_OFF);
        }
        // A block already past its source is already counted once: it
        // needs one more element. A block that is not needs a whole copy.
        let need = if len > capacity + 1 { elem } else { len * elem } + 16;
        self.growth_room().filter(|room| *room < need as i64).map(|_| GROWTH_REFUSAL)
    }
    /// [`Self::block_growth_refusal`] for `kind` holding `len` elements.
    pub fn kind_growth_refusal(&self, kind: BlockKind, len: usize) -> Option<&'static str> {
        let b = self.scenario()?.block(kind);
        self.block_growth_refusal(len, b.capacity(), b.entry(0).map_or(0x100, <[u8]>::len))
    }
    /// Number the undo steps on `steps`, which the map's other documents
    /// number theirs on: whoever holds them can undo in one order
    /// ([`Self::step_serial`]).
    pub fn share_steps(&mut self, steps: Arc<AtomicU64>) {
        self.steps = steps;
    }
    /// The counter the steps are numbered on, for a document to number its
    /// own in the same order.
    pub fn step_clock(&self) -> Arc<AtomicU64> {
        self.steps.clone()
    }
    /// Why [`Self::undo`] (else [`Self::redo`]) is not taken, when a
    /// compiled script holds what it would take or move
    /// ([`crate::edit::History::step_refusal`]).
    pub fn step_refusal(&self, undo: bool) -> Option<String> {
        let doc = self.doc.as_ref()?;
        doc.history.step_refusal(&doc.scenario, undo)
    }
    /// The number of the step [`Self::undo`] takes.
    pub fn step_serial(&self) -> Option<u64> {
        self.doc.as_ref()?.history.step_serial()
    }
    /// The number of the step [`Self::redo`] takes.
    pub fn redo_serial(&self) -> Option<u64> {
        self.doc.as_ref()?.history.redo_serial()
    }
    /// The number and the label of each step [`Self::undo`] (`undo`), or
    /// [`Self::redo`], takes, the next one first, while `made` is the number
    /// of the newest step of the documents that number theirs with this one's
    /// ([`crate::edit::History::steps`]).
    pub fn steps(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, &str)> {
        self.doc.iter().flat_map(move |doc| doc.history.steps(undo, made))
    }
    /// The steps made since the last save, the newest first.
    pub fn unsaved_steps(&self) -> impl Iterator<Item = (u64, &str)> {
        let saved = self.doc.as_ref().and_then(|doc| doc.saved_step).unwrap_or(0);
        self.steps(true, 0).take_while(move |(serial, _)| *serial > saved)
    }
    pub fn undo(&mut self) -> bool {
        self.step(true)
    }
    pub fn redo(&mut self) -> bool {
        self.step(false)
    }
    fn step(&mut self, undo: bool) -> bool {
        let Some(doc) = self.doc.as_mut().filter(|_| self.held.is_none()) else {
            return false;
        };
        self.drag = None;
        self.gesture = None;
        let r = if undo {
            doc.history.undo(&mut doc.scenario)
        } else {
            doc.history.redo(&mut doc.scenario)
        };
        // An undone add or remove can leave the selection past the end.
        if let Some((kind, i)) = self.selected
            && i >= doc.scenario.block(kind).len()
        {
            self.selected = None;
        }
        if self
            .volume
            .is_some_and(|i| i >= doc.scenario.volumes.triggers.len())
        {
            self.volume = None;
        }
        self.refresh_markers();
        if !undo && matches!(r, Ok(Some(_))) && self.out_of_room() {
            // A redo that no longer fits (other growth since) is undone again.
            if let Some(doc) = self.doc.as_mut() {
                let _ = doc.history.undo(&mut doc.scenario);
            }
            self.refresh_markers();
            self.status = GROWTH_REFUSAL.to_owned();
            return false;
        }
        match r {
            Ok(Some(label)) => {
                self.status = format!("{} {label}", if undo { "undid" } else { "redid" });
                true
            }
            Ok(None) => false,
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }
    pub fn can_undo(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.history.can_undo())
    }
    pub fn can_redo(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.history.can_redo())
    }
    /// Edits from here on may be taken back whole ([`Self::take_back`]):
    /// a dry run of them. `None` with no map open.
    pub fn try_out(&mut self) -> Option<TryOut> {
        let (selection, volume) = (self.selection(), self.volume);
        let history = self.doc.as_mut()?.history.try_out();
        Some(TryOut { history, selection, volume })
    }

    /// Take back every edit since `tried` as if none had been made: Undo,
    /// Redo and what was selected are as they were.
    pub fn take_back(&mut self, tried: TryOut) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.history.take_back(&mut doc.scenario, tried.history)?;
        self.drag = None;
        self.gesture = None;
        self.select_many(tried.selection);
        self.volume = tried.volume;
        self.refresh_markers();
        Ok(())
    }

    /// End the current merge run: the next edit is a new undo step.
    pub fn seal(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.history.seal();
        }
    }

    /// Replace the patches to tags other than the scenario (the tag
    /// editor's field edits): every changed run as `(ordinary metadata
    /// address, bytes)`. They save with the scenario's edits (map file and
    /// package alike) and count toward [`Self::is_dirty`].
    pub fn set_tag_patches(&mut self, patches: Vec<(u32, Vec<u8>)>) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_tag_patches(patches)
    }

    /// Replace the tag editor's BSP region patches, which save with the
    /// other tag edits and count toward [`Self::is_dirty`].
    pub fn set_bsp_patches(&mut self, patches: Vec<crate::BspPatch>) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_bsp_patches(patches);
        Ok(())
    }

    /// `changes` and none of the scenario's other edits, for a writer that
    /// has the map's bytes and makes a patch of them
    /// (`save::carry::edited`).
    pub fn carry_geometry(&self, changes: crate::GeometryChanges) -> Result<Vec<u8>> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        crate::save::carry::carry_geometry(&doc.scenario, changes)
    }

    /// Replace the Modeling tool's writes (see
    /// [`Scenario::set_geometry_changes`]), which save with the map and
    /// count toward [`Self::is_dirty`].
    pub fn set_geometry_changes(&mut self, changes: crate::GeometryChanges) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_geometry_changes(changes)
    }

    /// Replace the Textures tool's writes (see
    /// [`Scenario::set_bitmap_changes`]), which save with the map and
    /// count toward [`Self::is_dirty`].
    pub fn set_bitmap_changes(&mut self, changes: crate::GeometryChanges) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_bitmap_changes(changes)
    }

    /// Replace the Sound window's writes (see
    /// [`Scenario::set_sound_changes`]), which save with the map and count
    /// toward [`Self::is_dirty`].
    pub fn set_sound_changes(&mut self, changes: crate::GeometryChanges) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_sound_changes(changes)
    }

    /// Replace the string IDs the tag editor adds (see
    /// [`Scenario::set_tag_strings`]).
    pub fn set_tag_strings(&mut self, strings: Vec<String>) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_tag_strings(strings);
        Ok(())
    }

    /// The open scenario's campaign encounters ([`crate::encounters`]).
    pub fn encounters(&self) -> Option<&crate::encounters::EncounterState> {
        self.doc.as_ref().map(|d| d.scenario.encounters())
    }

    /// Resolve a character tag on this map and append it once. Existing
    /// indices stay stable, including when the same edit is replayed.
    pub fn add_encounter_character(&mut self, tag: &str, merge: Option<u64>) -> Result<usize> {
        let scenario = self.scenario().ok_or(Error::Save("no map is open"))?;
        let mut matches = scenario.tags.iter().filter(|(_, t)| {
            t.group.0 == *b"char" && t.name.as_deref() == Some(tag)
        });
        let Some((&id, info)) = matches.next() else {
            return Err(Error::Value("tag", "no character with this path on the open map"));
        };
        if matches.next().is_some() {
            return Err(Error::Value("tag", "ambiguous character path on the open map"));
        }
        let reference = crate::TagRef { group: info.group, id };
        self.edit_encounters("Add character to palette", merge, |e, _| {
            if let Some(i) = e.characters.iter().position(|&r| r == reference) {
                return Ok(i);
            }
            let index = e.characters.len();
            if i16::try_from(index).is_err() {
                return Err(Error::Refused("the character palette is full"));
            }
            e.characters.push(reference);
            Ok(index)
        })
    }

    /// Edit the encounters as one undo step (or merged into the last with
    /// the same `merge` key: one drag). `edit` changes a copy; an edit
    /// that changes nothing is no step. Refused while the blocks do not
    /// read, when it would take off what the map's scripts and orders
    /// name ([`crate::encounters::EncounterState::check`]), and when it
    /// needs room the source blocks lack while growth is off.
    pub fn edit_encounters<T>(
        &mut self,
        label: &str,
        merge: Option<u64>,
        edit: impl FnOnce(&mut crate::encounters::Encounters, crate::encounters::Limits) -> Result<T>,
    ) -> Result<T> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        let state = doc.scenario.encounters();
        if let Some(why) = &state.error {
            return Err(Error::Declined(format!("the encounters do not read: {why}")));
        }
        let limits = crate::encounters::Limits {
            characters: state.now.characters.len(),
            weapons: doc.scenario.block(BlockKind::Weapons).palette.len(),
        };
        let mut next = state.now.clone();
        let out = edit(&mut next, limits)?;
        let level = doc.collision.as_ref().ok_or(Error::Refused("The level's collision is still being read"))?;
        bsp::encounters(&state.now, &mut next, level, self.pathfinding(), self.current_bsp)?;
        if next == state.now {
            return Ok(out);
        }
        state.check(&next)?;
        if !self.allow_growth && state.grows(&next) && !state.grows(&state.now) {
            return Err(Error::Refused(GROWTH_OFF));
        }
        self.apply(Command {
            label: label.to_owned(),
            ops: vec![crate::edit::Op::Encounters(Box::new(next))],
            merge,
        })?;
        Ok(out)
    }

    /// Replace the tag editor's grown blocks (see
    /// [`Scenario::set_tag_grown`]); refused while growth is off.
    pub fn set_tag_grown(&mut self, grown: Vec<crate::TagGrown>) -> Result<()> {
        if !grown.is_empty() && !self.allow_growth {
            return Err(Error::Refused(GROWTH_OFF));
        }
        let trees = self.scenario().map(|s| s.tag_trees().to_vec()).unwrap_or_default();
        self.put_tag_blocks(grown, trees)
    }

    /// Replace the tag editor's grown blocks that hold blocks (see
    /// [`Scenario::set_tag_trees`]); refused while growth is off. With no
    /// room for them the ones before stay.
    pub fn set_tag_trees(&mut self, trees: Vec<crate::TreeGrown>) -> Result<()> {
        if !trees.is_empty() && !self.allow_growth {
            return Err(Error::Refused(GROWTH_OFF));
        }
        let grown = self.scenario().map(|s| s.tag_grown().to_vec()).unwrap_or_default();
        self.put_tag_blocks(grown, trees)
    }

    /// Replace both of the tag editor's sets of grown blocks at once (see
    /// [`Scenario::set_tag_blocks`]), so a block can move from one to the
    /// other; refused while growth is off. With no room both stay as they
    /// were.
    pub fn set_tag_blocks(
        &mut self,
        grown: Vec<crate::TagGrown>,
        trees: Vec<crate::TreeGrown>,
    ) -> Result<()> {
        if !(grown.is_empty() && trees.is_empty()) && !self.allow_growth {
            return Err(Error::Refused(GROWTH_OFF));
        }
        self.put_tag_blocks(grown, trees)
    }
    fn put_tag_blocks(
        &mut self,
        grown: Vec<crate::TagGrown>,
        trees: Vec<crate::TreeGrown>,
    ) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        let before = (doc.scenario.tag_grown().to_vec(), doc.scenario.tag_trees().to_vec());
        doc.scenario.set_tag_blocks(grown, trees)?;
        if self.out_of_room() {
            if let Some(doc) = self.doc.as_mut() {
                let _ = doc.scenario.set_tag_blocks(before.0, before.1);
            }
            return Err(Error::Refused(GROWTH_REFUSAL));
        }
        Ok(())
    }

    /// Replace the recordings block's writes (see
    /// [`Scenario::set_recording_changes`]), which save with the map and
    /// count toward [`Self::is_dirty`]. A stream that grows past what the
    /// level has already is refused while growth is off.
    pub fn set_recording_changes(
        &mut self,
        patches: Vec<(u32, Vec<u8>)>,
        grown: Vec<crate::TagGrown>,
    ) -> Result<()> {
        let allow = self.allow_growth;
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        // A recording that went from before a grown one moves its place.
        let held = doc.scenario.recording_changes().1;
        let grows = |g: &crate::TagGrown| {
            let mut held = held.iter().chain(&doc.saved.tag_grown);
            !held.any(|h| h.bytes == g.bytes || (h.root == g.root && h.count >= g.count))
        };
        if !allow && grown.iter().any(grows) {
            return Err(Error::Refused(GROWTH_OFF));
        }
        let (old_patches, old_grown) = {
            let (p, g) = doc.scenario.recording_changes();
            (p.to_vec(), g.to_vec())
        };
        doc.scenario.set_recording_changes(patches, grown)?;
        if self.out_of_room() {
            if let Some(doc) = self.doc.as_mut() {
                let _ = doc.scenario.set_recording_changes(old_patches, old_grown);
            }
            return Err(Error::Refused(GROWTH_REFUSAL));
        }
        Ok(())
    }

    /// Replace the cutscene blocks' writes (see
    /// [`Scenario::set_cinematic_changes`]), which save with the map and
    /// count toward [`Self::is_dirty`].
    pub fn set_cinematic_changes(&mut self, patches: Vec<(u32, Vec<u8>)>) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.set_cinematic_changes(patches)
    }

    /// Replace the script tables' writes (see
    /// [`Scenario::set_script_changes`]), which save with the map and
    /// count toward [`Self::is_dirty`]. A table that grows past what the
    /// level has already is refused while growth is off.
    pub fn set_script_changes(
        &mut self,
        patches: Vec<(u32, Vec<u8>)>,
        grown: Vec<crate::TagGrown>,
    ) -> Result<()> {
        let allow = self.allow_growth;
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        let held = doc.scenario.script_changes().1;
        let grows = |g: &crate::TagGrown| {
            let mut held = held.iter().chain(&doc.saved.tag_grown);
            !held.any(|h| h.root == g.root && h.count >= g.count)
        };
        if !allow && grown.iter().any(grows) {
            return Err(Error::Refused(SCRIPT_GROWTH_REFUSAL));
        }
        let (old_patches, old_grown) = {
            let (p, g) = doc.scenario.script_changes();
            (p.to_vec(), g.to_vec())
        };
        doc.scenario.set_script_changes(patches, grown)?;
        if self.out_of_room() {
            if let Some(doc) = self.doc.as_mut() {
                let _ = doc.scenario.set_script_changes(old_patches, old_grown);
            }
            return Err(Error::Refused(GROWTH_REFUSAL));
        }
        Ok(())
    }

    /// Why the scenario's data reference at `pair` (the virtual address of
    /// its `(size, address)` pair) may not be given `len` bytes, if it may
    /// not: [`Scenario::data_pair_refusal`]'s reasons, and
    /// [`DATA_GROWTH_REFUSAL`] for one that needs new room while growth is
    /// off.
    pub fn data_refusal(&self, pair: u32, len: u32) -> Option<&'static str> {
        let Some(s) = self.scenario() else {
            return Some("no map is open");
        };
        if let Some(why) = s.data_pair_refusal(pair) {
            return Some(why);
        }
        (!self.allow_growth && s.data_grows(pair, len)).then_some(DATA_GROWTH_REFUSAL)
    }

    /// Give the scenario's data reference at `pair` the payload `bytes`,
    /// of any length, as one undo step: the session's form of the tag
    /// editor's `TagDoc::resize_data` (docs/apps/studio/rich-editors.md, "Data
    /// that changes length"). The save writes it in place or appends it
    /// ([`Scenario::changes`]).
    pub fn resize_data(&mut self, pair: u32, bytes: Vec<u8>, label: &str) -> Result<()> {
        let len = u32::try_from(bytes.len()).map_err(|_| Error::Refused("the data is too long"))?;
        if let Some(why) = self.data_refusal(pair, len) {
            return Err(Error::Refused(why));
        }
        if self.scenario().and_then(|s| s.data(pair)).as_deref() == Some(bytes.as_slice()) {
            return Ok(());
        }
        self.apply(Command::resize_data(pair, bytes, label))
    }

    /// Let adding grow a block past its source size. Off by default; see
    /// [`GROWTH_REFUSAL`].
    pub fn set_allow_growth(&mut self, allow: bool) {
        self.allow_growth = allow;
    }
    pub fn allow_growth(&self) -> bool {
        self.allow_growth
    }

    /// Why entry removal is refused for a block, if it is.
    pub fn remove_refusal(&self, kind: BlockKind) -> Option<&'static str> {
        self.scenario()?.remove_refusal(kind)
    }

    /// Why adding to a block is refused, if it is.
    pub fn add_refusal(&self, kind: BlockKind) -> Option<&'static str> {
        let s = self.scenario()?;
        if let Some(why) = s.add_refusal(kind) {
            return Some(why);
        }
        if self.scenario()?.block(kind).len() < self.scenario()?.block(kind).capacity() {
            return None;
        }
        let len = self.scenario()?.block(kind).len() + 1;
        self.kind_growth_refusal(kind, len)
    }

    /// Why nothing can be placed from `slot`, if nothing can: the
    /// block's own rule ([`Self::add_refusal`]), then, for a tag its
    /// palette does not list yet, the palette's growth.
    pub fn palette_slot_refusal(&self, slot: &crate::PaletteSlot) -> Option<&'static str> {
        self.add_refusal(slot.kind).or_else(|| self.palette_growth_refusal(slot))
    }

    /// Why `slot`'s palette entry cannot be added, if it needs adding and
    /// cannot be: a palette that outgrows the source is written whole at
    /// the end of the tag memory, as any block is.
    pub fn palette_growth_refusal(&self, slot: &crate::PaletteSlot) -> Option<&'static str> {
        slot.add?;
        let b = self.scenario()?.block(slot.kind);
        let stride = b.def.palette.as_ref()?.stride as usize;
        self.block_growth_refusal(b.palette.len() + 1, b.palette_capacity(), stride)
    }

    /// Remove an entry (the block's last entry takes its slot), as one undo
    /// step. The selection moves to the entry now in that slot, if any.
    pub fn remove_entry(&mut self, kind: BlockKind, index: usize) -> Result<()> {
        if let Some(why) = self.remove_refusal(kind) {
            return Err(Error::Refused(why));
        }
        self.apply(Command::remove(kind, index))?;
        let len = self.scenario().map_or(0, |s| s.block(kind).len());
        self.select((index < len).then_some((kind, index)));
        Ok(())
    }

    /// Add an entry as one undo step: a copy of entry `like`, or a zeroed
    /// entry with the palette's first item, placed at the camera focus.
    /// Selects and returns the new entry's index.
    pub fn add_entry(&mut self, kind: BlockKind, like: Option<usize>) -> Result<usize> {
        if let Some(why) = self.add_refusal(kind) {
            return Err(Error::Refused(why));
        }
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let mut entry = s.new_entry(kind, like, Some(self.camera.target))?;
        if like.is_some() {
            Self::identify_copy(kind, &mut entry, &mut s.object_ids())?;
        }
        let index = s.block(kind).len();
        let mut command = Command::add(kind, entry);
        if let Some(i) = like {
            command.label = format!("duplicate {kind:?} {i}");
        }
        self.apply(command)?;
        self.select(Some((kind, index)));
        Ok(index)
    }

    fn identify_copy(kind: BlockKind, entry: &mut [u8], ids: &mut ObjectIds) -> Result<()> {
        let block = crate::layout::block(kind);
        if block.object_type.is_some() {
            ids.give(entry)?;
        }
        if let Some(field) = block.field("name index") {
            let at = field.offset as usize;
            entry[at..at + 2].copy_from_slice(&(-1i16).to_le_bytes());
        }
        Ok(())
    }

    /// [`Session::add_entry`] for an object placement as a copy of element
    /// `like`, which keeps its tail (unique id, bsp and pathfinding
    /// policies) but not its scenario object name: the copy's name index
    /// is -1, so two placements never share a name.
    pub fn add_unnamed_copy(&mut self, kind: BlockKind, like: usize) -> Result<usize> {
        if let Some(why) = self.add_refusal(kind) {
            return Err(Error::Refused(why));
        }
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let mut entry = s.new_entry(kind, Some(like), Some(self.camera.target))?;
        if let Some(f) = crate::layout::block(kind).field("name index") {
            let o = f.offset as usize;
            entry[o..o + 2].copy_from_slice(&(-1i16).to_le_bytes());
        }
        let index = s.block(kind).len();
        let mut command = Command::add(kind, entry);
        command.label = format!("duplicate {kind:?} {like}");
        self.apply(command)?;
        self.select(Some((kind, index)));
        Ok(index)
    }

    /// A fresh merge key: edits made with it merge into one undo step.
    pub fn new_key(&mut self) -> u64 {
        let key = self.next_key;
        self.next_key += 1;
        key
    }

    fn position_field(kind: BlockKind) -> Option<&'static str> {
        crate::layout::block(kind)
            .role(Role::Position)
            .map(|f| f.name)
    }

    /// Start dragging the selected placement on a plane through it:
    /// horizontal, or (`vertical`) facing the camera. False when nothing
    /// draggable is selected.
    pub fn begin_drag(&mut self, ray: &Ray, vertical: bool) -> bool {
        self.drag = self.start_drag(ray, vertical);
        self.drag.is_some()
    }

    fn start_drag(&mut self, ray: &Ray, vertical: bool) -> Option<Drag> {
        let (kind, index) = self.selected?;
        let field = Self::position_field(kind)?;
        let pos = self.scenario()?.get(kind, index, field).ok()?.as_vec3()?;
        let normal = if vertical {
            let f = self.camera.forward();
            geometry::normalize([f[0], f[1], 0.0])
        } else {
            [0.0, 0.0, 1.0]
        };
        let hit = ray.plane(pos, normal)?;
        Some(Drag {
            key: self.new_key(),
            plane_point: pos,
            plane_normal: normal,
            offset: geometry::sub(pos, hit),
            vertical,
        })
    }

    /// Whether a plane drag is in progress.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Move the dragged placement to where `ray` meets the drag plane.
    pub fn drag_to(&mut self, ray: &Ray) {
        let (Some(drag), Some((kind, index))) = (self.drag, self.selected) else {
            return;
        };
        let Some(field) = Self::position_field(kind) else {
            return;
        };
        let Some(hit) = ray.plane(drag.plane_point, drag.plane_normal) else {
            return;
        };
        let Some(Value::Vec3(old)) = self.scenario().and_then(|s| s.get(kind, index, field).ok())
        else {
            return;
        };
        let target = geometry::add(hit, drag.offset);
        let new = if drag.vertical {
            [old[0], old[1], target[2]]
        } else {
            [target[0], target[1], old[2]]
        };
        if new != old {
            let cmd = Command::set(kind, index, field, Value::Vec3(new)).merging(drag.key);
            if let Err(e) = self.apply(cmd) {
                self.status = e.to_string();
            }
        }
    }

    /// End a plane drag: the whole drag is one undo step.
    pub fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            self.seal();
        }
    }

    /// The selected placement's transform: position and, when its block
    /// has one, its rotation as yaw/pitch/roll (a facing-only block gives
    /// `[yaw, 0, 0]`).
    pub fn selected_transform(&self) -> Option<Transform> {
        if let Some(s) = self.selected_stood() {
            return Some(Transform {
                position: s.position,
                rotation: Some(RotationField::Facing(s.yaw)),
            });
        }
        let (kind, index) = self.selected?;
        let s = self.scenario()?;
        let def = crate::layout::block(kind);
        let position = s
            .get(kind, index, def.role(Role::Position)?.name)
            .ok()?
            .as_vec3()?;
        let rotation = match (def.role(Role::Rotation), def.role(Role::Facing)) {
            (Some(r), _) => Some(RotationField::Ypr(
                s.get(kind, index, r.name).ok()?.as_vec3()?,
            )),
            (None, Some(f)) => Some(RotationField::Facing(
                s.get(kind, index, f.name).ok()?.as_f32()?,
            )),
            _ => None,
        };
        Some(Transform { position, rotation })
    }

    /// Start a gizmo gesture: every [`Self::gesture_set`] until
    /// [`Self::end_gesture`] is one undo step.
    pub fn begin_gesture(&mut self) {
        if self.gesture.is_none() {
            self.gesture = Some(self.new_key());
        }
    }
    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Set the selected placement's position and (if it has one) rotation
    /// within the current gesture (one is begun if needed). Only fields
    /// that changed are written.
    pub fn gesture_set(&mut self, position: Vec3, ypr: Vec3) -> Result<()> {
        self.begin_gesture();
        if self.selected_stood().is_some() {
            self.move_stood(position, ypr[0]);
            return Ok(());
        }
        let key = self.gesture.expect("just begun");
        let (kind, index) = self.selected.ok_or(Error::Save("nothing is selected"))?;
        let before = self
            .selected_transform()
            .ok_or(Error::Save("the selection has no position"))?;
        let def = crate::layout::block(kind);
        let mut cmd = Command {
            label: "move".into(),
            ops: Vec::new(),
            merge: Some(key),
        };
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
        if position != before.position && finite(&position) {
            let f = def.role(Role::Position).expect("has a position");
            cmd.ops
                .push(set_op(kind, index, f.name, Value::Vec3(position)));
        }
        match (
            before.rotation,
            def.role(Role::Rotation),
            def.role(Role::Facing),
        ) {
            (Some(RotationField::Ypr(old)), Some(f), _) if !close3(old, ypr) && finite(&ypr) => {
                cmd.label = "rotate".into();
                cmd.ops.push(set_op(kind, index, f.name, Value::Vec3(ypr)));
            }
            (Some(RotationField::Facing(old)), None, Some(f))
                if (old - ypr[0]).abs() > 1e-5 && ypr[0].is_finite() =>
            {
                cmd.label = "rotate".into();
                cmd.ops
                    .push(set_op(kind, index, f.name, Value::Float(ypr[0])));
            }
            _ => {}
        }
        if cmd.ops.is_empty() {
            return Ok(());
        }
        // The rest of a multi-selection moves and turns with it.
        let moved = if cmd.ops.iter().any(|o| is_role(o, def, Role::Position)) {
            geometry::sub(position, before.position)
        } else {
            [0.0; 3]
        };
        let turned = if cmd.label == "rotate" {
            geometry::sub(ypr, before.ypr())
        } else {
            [0.0; 3]
        };
        cmd.ops.extend(self.ride_along(moved, turned));
        self.apply(cmd)
    }

    /// End a gizmo gesture (the mouse was released).
    pub fn end_gesture(&mut self) {
        if self.gesture.take().is_some() {
            self.seal();
        }
    }
}

/// A placement's rotation field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RotationField {
    /// Yaw, pitch, roll in radians.
    Ypr(Vec3),
    /// Yaw only, in radians.
    Facing(f32),
}

/// A placement's position and rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Option<RotationField>,
}

impl Transform {
    /// Yaw, pitch, roll (zero when the block has no rotation).
    pub fn ypr(&self) -> Vec3 {
        match self.rotation {
            Some(RotationField::Ypr(v)) => v,
            Some(RotationField::Facing(y)) => [y, 0.0, 0.0],
            None => [0.0; 3],
        }
    }
    /// A column-major model matrix (axes from [`geometry::rotation`], then
    /// the position), as ImGuizmo takes it.
    pub fn matrix(&self) -> [f32; 16] {
        let [f, l, u] = geometry::rotation(self.ypr());
        let p = self.position;
        [
            f[0], f[1], f[2], 0.0, l[0], l[1], l[2], 0.0, u[0], u[1], u[2], 0.0, p[0], p[1], p[2],
            1.0,
        ]
    }
}

/// The object tags a map can show: every palette entry, so a placement
/// switched to another entry has its model too, each placement's own
/// reference, and every creature, which a flock is of and no palette lists.
pub(crate) fn placed_objects(scenario: &Scenario, markers: &[Marker]) -> Vec<TagId> {
    scenario
        .blocks
        .iter()
        .flat_map(|b| b.palette.iter().map(|r| r.id))
        .chain(markers.iter().filter_map(|m| m.object))
        .chain(scenario.creature_tags())
        .filter(|id| *id != TagId::NULL)
        .collect()
}

fn set_op(kind: BlockKind, index: usize, field: &'static str, value: Value) -> crate::edit::Op {
    crate::edit::Op::Set(crate::edit::SetField {
        block: kind,
        index,
        field,
        value,
    })
}

/// Whether `op` sets the field with `role` of a block laid out as `def`.
fn is_role(op: &crate::edit::Op, def: &crate::layout::BlockDef, role: Role) -> bool {
    matches!(op, crate::edit::Op::Set(s) if def.role(role).is_some_and(|f| f.name == s.field))
}

fn close3(a: Vec3, b: Vec3) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-5)
}

/// What "frame the map" frames: the whole structure when the level has
/// one; else, with no structure, the placements when there are a few (trimmed
/// of outliers, [`trimmed_bounds`], and padded a little), or a lone
/// placement's surroundings.
pub(crate) fn frame_bounds(world: &[Tri], markers: &[Marker]) -> Bounds {
    let mut bounds = Bounds::EMPTY;
    for t in world {
        t.p.iter().for_each(|&p| bounds.add(p));
    }
    if !bounds.is_empty() {
        return bounds;
    }
    if markers.len() >= 4 {
        let points: Vec<Vec3> = markers.iter().map(|m| m.position).collect();
        let mut bounds = trimmed_bounds(&points, FRAME_TRIM);
        bounds.add(geometry::sub(bounds.min, [FRAME_PAD; 3]));
        bounds.add(geometry::add(bounds.max, [FRAME_PAD; 3]));
        return bounds;
    }
    // Few placements: their own bounds, padded so a lone one is not a point.
    markers.iter().for_each(|m| bounds.add(m.position));
    if !bounds.is_empty() {
        bounds.add(geometry::sub(bounds.min, [FRAME_PAD; 3]));
        bounds.add(geometry::add(bounds.max, [FRAME_PAD; 3]));
        for k in 0..2 {
            let short = FRAME_MIN - (bounds.max[k] - bounds.min[k]);
            if short > 0.0 {
                bounds.min[k] -= short * 0.5;
                bounds.max[k] += short * 0.5;
            }
        }
    }
    bounds
}

/// What **Frame all** frames: the play space. With a world and 4 or more
/// placements, the trimmed placements' box (padded) when the world's longer
/// horizontal extent is over twice that box's (backdrop geometry far past the
/// play space), its z range taken from the world triangles inside its XY;
/// else [`frame_bounds`].
pub(crate) fn play_bounds(world: &[Tri], markers: &[Marker]) -> Bounds {
    play_space(world, markers, 2.0, 0.0)
}

/// What opening a level frames: the play space its placements mark. With
/// [`OPEN_MIN_PLACEMENTS`] or more [`opening_points`], their box without
/// the [`FRAME_TRIM`] fraction at each end of each axis (a few far
/// outliers), padded [`FRAME_PAD`] across and [`OPEN_PAD_Z`] up and down:
/// the rock, sky and backdrop structure around a level do not widen it.
/// With fewer, the structure's bounds, its vertices trimmed of the
/// [`OPEN_WORLD_TRIM`] fraction at each end of each axis.
pub(crate) fn opening_bounds(world: &[Tri], markers: &[Marker]) -> Bounds {
    let points = opening_points(markers);
    if points.len() >= OPEN_MIN_PLACEMENTS {
        let mut b = trimmed_bounds(&points, FRAME_TRIM);
        b.min = geometry::sub(b.min, [FRAME_PAD, FRAME_PAD, OPEN_PAD_Z]);
        b.max = geometry::add(b.max, [FRAME_PAD, FRAME_PAD, OPEN_PAD_Z]);
        return b;
    }
    // Fewer than 4 placements: `play_space` takes the trimmed structure
    // and never compares widths.
    play_space(world, markers, 1.0, OPEN_WORLD_TRIM)
}

/// The placements that mark where a level is played, as a player sees
/// it: its starting locations, netgame flags and netgame equipment when
/// it has [`OPEN_MIN_PLACEMENTS`] of them, else every placement.
pub(crate) fn opening_points(markers: &[Marker]) -> Vec<geometry::Vec3> {
    let play: Vec<_> = markers
        .iter()
        .filter(|m| {
            matches!(
                m.block,
                BlockKind::StartingLocations | BlockKind::NetgameFlags | BlockKind::NetgameEquipment
            )
        })
        .map(|m| m.position)
        .collect();
    if play.len() >= OPEN_MIN_PLACEMENTS {
        return play;
    }
    markers.iter().map(|m| m.position).collect()
}

/// The play space: the structure's bounds (its vertices trimmed by
/// `world_trim` at each end of each axis), or, with 4 or more placements
/// and the structure over `wider` times as wide as their trimmed, padded
/// box, that box with the structure's height inside it; with no structure,
/// [`frame_bounds`].
fn play_space(world: &[Tri], markers: &[Marker], wider: f32, world_trim: f32) -> Bounds {
    let mut all = frame_bounds(world, markers);
    if !world.is_empty() && world_trim > 0.0 {
        let points: Vec<Vec3> = world.iter().flat_map(|t| t.p).collect();
        all = trimmed_bounds(&points, world_trim);
    }
    if world.is_empty() || markers.len() < 4 {
        return all;
    }
    let points: Vec<Vec3> = markers.iter().map(|m| m.position).collect();
    let mut play = trimmed_bounds(&points, FRAME_TRIM);
    play.min = geometry::sub(play.min, [FRAME_PAD; 3]);
    play.max = geometry::add(play.max, [FRAME_PAD; 3]);
    let long = |b: &Bounds| (b.max[0] - b.min[0]).max(b.max[1] - b.min[1]);
    if long(&all) <= wider * long(&play) {
        return all;
    }
    let mut out = Bounds::EMPTY;
    for t in world {
        let inside = t.p.iter().any(|p| {
            (0..2).all(|k| p[k] >= play.min[k] && p[k] <= play.max[k])
        });
        if inside {
            t.p.iter().for_each(|&p| out.add(p));
        }
    }
    if out.is_empty() {
        return play;
    }
    // The height stays within the (trimmed) structure's and the
    // placements': a sky triangle reaching into the box does not stretch it.
    out.min[2] = out.min[2].max(all.min[2].min(play.min[2]));
    out.max[2] = out.max[2].min(all.max[2].max(play.max[2]));
    for k in 0..2 {
        out.min[k] = out.min[k].max(play.min[k]);
        out.max[k] = out.max[k].min(play.max[k]);
    }
    out
}

/// Bounds of `points` without the `trim` fraction at each end of each
/// axis (at least one point is kept).
pub fn trimmed_bounds(points: &[Vec3], trim: f32) -> Bounds {
    let mut b = Bounds::EMPTY;
    if points.is_empty() {
        return b;
    }
    let n = points.len();
    let cut = ((n as f32 * trim).floor() as usize).min((n - 1) / 2);
    for k in 0..3 {
        let mut v: Vec<f32> = points.iter().map(|p| p[k]).collect();
        v.sort_by(f32::total_cmp);
        b.min[k] = v[cut];
        b.max[k] = v[n - 1 - cut];
    }
    b
}

/// The fraction of placements at each end of each axis that framing drops.
const FRAME_TRIM: f32 = 0.04;

/// Units around the placements that framing keeps in view.
const FRAME_PAD: f32 = 4.0;
/// The aspect [`Session::frame_all`] fits for (the picture's shape is not
/// known to the session), and the share of the picture the level fills.
pub const FRAME_ASPECT: f32 = 1.4;
const FRAME_FILL: f32 = 0.8;
/// The least a level with no structure is framed at, per ground axis.
const FRAME_MIN: f32 = 12.0;
/// The fraction of the structure's vertices at each end of each axis
/// opening a level leaves out when it has too few placements
/// ([`opening_bounds`]).
const OPEN_WORLD_TRIM: f32 = 0.01;
/// The fewest placements opening a level frames, rather than the
/// structure ([`opening_bounds`]).
const OPEN_MIN_PLACEMENTS: usize = 4;
/// Units above and below the placements opening a level keeps in view:
/// they sit at the players' feet.
const OPEN_PAD_Z: f32 = 1.0;
