//! Read a level without touching a session, then install the shape and
//! camera. Interactive callers take the continuation before installation
//! and deliver collision and art as they finish (docs/apps/studio/loading.md).
//! Inline callers run the same steps before returning.
use std::sync::Arc;
use std::time::Duration;

use timeline::host_clock::Instant;

use super::{
    Doc, FRAME_ASPECT, SCENE_CACHE, Session, OpeningPoses, placed_objects, scene_key,
};
use crate::edit::History;
use crate::geometry::{self, Camera};
use crate::save::{MapSource, PreviewSnapshot};
use crate::scenario::{Changes, Scenario};
use crate::scene::{Scene, SceneBuilder};
use crate::{Error, Result};

/// What [`read_map`] needs from the session, copied out of it so the read
/// can run on another thread ([`Session::read_options`]).
#[derive(Clone)]
pub struct ReadOptions {
    /// Picture aspect to use when fitting an automatic opening view.
    pub opening_aspect: f32,
    /// Hand collision and art back as a continuation for the window or browser.
    pub defer_details: bool,
    /// Whether the read builds the map's [`Scene`] (sky, atmosphere, object
    /// models) and lets the native world load when something draws it.
    pub build_scenes: bool,
    keep_picker_geometry: bool,
    #[cfg(feature = "native-preview")]
    pub palette: Option<crate::native_view::ScenePalette>,
    /// Where the native worlds take their bakes from ([`Session::bake_roots`]).
    #[cfg(feature = "native-preview")]
    pub bakes: Option<super::BakeRoots>,
    /// The scenes kept for maps opened before (shared, not copied), so a
    /// map opened again reuses its art.
    scenes: Vec<(String, Arc<Scene>)>,
}

/// One stage of [`read_map`], in order, for a progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStage {
    Scenario,
    Structure,
    Pathfinding,
    Objects,
    Collision,
    Art,
}

impl ReadStage {
    /// How many stages a read has.
    pub const COUNT: usize = 6;

    /// Its place in the read, from 0.
    pub fn index(self) -> usize {
        self as usize
    }

    /// What the stage reads, as a progress line says it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Scenario => "the scenario",
            Self::Structure => "the structure",
            Self::Collision => "the collision",
            Self::Pathfinding => "the pathfinding",
            Self::Objects => "the objects' collision",
            Self::Art => "the sky and models",
        }
    }
}

/// Why a read stopped before it finished: a newer one took its place.
pub const SUPERSEDED: &str = "a newer open took this one's place";

/// A map read by [`read_map`], waiting for [`Session::install`].
pub struct ReadMap {
    doc: Doc,
    details: Option<Box<ReadDetails>>,
    camera: Camera,
    fitted_aspect: Option<f32>,
    status: String,
    /// The scene built for the cache, under its key (none when the scene
    /// came from the cache, or no scene was built).
    new_scene: Option<(String, Arc<Scene>)>,
    /// What each part of the read took, in order.
    times: Vec<(&'static str, Duration)>,
}

// A read crosses to the UI thread, with the options it was given.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<ReadMap>();
    send::<ReadOptions>();
};

impl ReadMap {
    /// Take before installation when ReadOptions::defer_details is set.
    pub fn take_details(&mut self) -> Option<Box<ReadDetails>> {
        self.details.take()
    }

    /// The aspect the worker framed the level for. An authored pose
    /// stays fixed at every aspect and has no automatic fit.
    pub fn fitted_aspect(&self) -> Option<f32> {
        self.fitted_aspect
    }

    /// The map's name, as a package's base names it.
    pub fn name(&self) -> &str {
        &self.doc.name
    }

    /// What each part of the read took, for the log: `the scenario 31 ms, …`.
    pub fn times(&self) -> String {
        let each = self.times.iter().map(|(what, took)| format!("{what} {} ms", took.as_millis()));
        each.collect::<Vec<_>>().join(", ")
    }
}

/// Read the map `name` from `source` (its scenario, its structure BSP with
/// the shared caches next to it, and its art when `options` builds scenes)
/// without touching a session. `progress` is told each stage as it starts;
/// it answers false to stop the read, which then fails with
/// [`SUPERSEDED`].
pub fn read_map(
    source: MapSource,
    name: &str,
    cache_key: &str,
    options: &ReadOptions,
    progress: &mut dyn FnMut(ReadStage) -> bool,
) -> Result<ReadMap> {
    read_map_offering(source, name, cache_key, options, progress, None)
}

/// [`read_map`], offering `snapshot` the level's [`PreviewSnapshot`]
/// (with the saved areas loaded) and its source as soon as the scenario
/// reads, before the structure: what a preview copy of the unedited level
/// writes, so the copy can run beside the rest of the read
/// (docs/apps/studio/loading.md, "The play copy").
pub fn read_map_offering(
    source: MapSource,
    name: &str,
    cache_key: &str,
    options: &ReadOptions,
    progress: &mut dyn FnMut(ReadStage) -> bool,
    snapshot: Option<&mut dyn FnMut(&MapSource, PreviewSnapshot)>,
) -> Result<ReadMap> {
    let mut began: Vec<(&'static str, Instant)> = Vec::new();
    let mut stage = |s: ReadStage| {
        began.push((s.label(), Instant::now()));
        if progress(s) {
            Ok(())
        } else {
            Err(Error::Refused(SUPERSEDED))
        }
    };
    stage(ReadStage::Scenario)?;
    let mut map = source.open()?;
    let mut scenario = Scenario::read(&mut map)?;
    // The areas the map was saved with (`game_markers::record`): not
    // edits. A record that does not read leaves the map without them,
    // and the status says so.
    let area_note = match source.areas() {
        Ok(rows) => match scenario.load_areas(&rows) {
            0 => String::new(),
            lost => format!(", {lost} saved areas found no flag"),
        },
        Err(e) => format!(", the saved areas were not read: {e}"),
    };
    if let Some(offer) = snapshot {
        offer(&source, PreviewSnapshot::new(&scenario));
    }
    stage(ReadStage::Structure)?;
    let mut raw = geometry::RawFiles::open(&source)?;
    let (lit, leaves) = geometry::world_parts_for_open(&mut map, &mut raw).unwrap_or_default();
    let world_failed = lit.failed;
    let world = geometry::opaque_triangles(&lit.parts);
    let indexed = Instant::now();
    let mut index = crate::collision_view::RenderIndex::new(&world, leaves);
    let index_time = indexed.elapsed();
    let water = crate::water::read(&mut map, &lit).map_err(|e| e.to_string());
    stage(ReadStage::Pathfinding)?;
    let pathfinding = crate::nav_view::LevelPathfinding::read(&mut map).unwrap_or_default();
    let markers = geometry::markers(&scenario);
    stage(ReadStage::Objects)?;
    let objects = crate::object_collision::ObjectCollisions::read(
        &mut map,
        markers.iter().filter_map(|m| m.object),
    );
    let key = options.build_scenes.then(|| scene_key(&source, name, cache_key));
    let scene = key.as_ref().and_then(|key| options.scenes.iter()
        .find(|(k, _)| k == key).map(|(_, hit)| hit.clone()));
    let art = key.filter(|_| scene.is_none()).map(|key| Art {
        key, source: source.clone(), raw, bsps: lit.bsps.clone(), objects: placed_objects(&scenario, &markers),
    });
    began.push(("the opening camera", Instant::now()));
    let poses = OpeningPoses::of(&scenario, &markers, map.header().cache_type == map::CacheType::Multiplayer);
    let camera = poses.choose(&mut index, &world, &markers, Some(&pathfinding), options.opening_aspect);
    let opening_point = camera.exact.and_then(|_| scenario.camera_poses().take(4)
        .position(|(eye, angles)| Camera::at(eye, angles) == Some(camera)));
    let fitted_aspect = (world.is_empty() && camera.exact.is_none()).then_some(options.opening_aspect);
    let ends = began.iter().skip(1).map(|(_, at)| *at).chain([Instant::now()]);
    let mut times: Vec<_> = began.iter().zip(ends).map(|((what, at), end)| (*what, end.duration_since(*at))).collect();
    let structure = ReadStage::Structure.index();
    times[structure].1 = times[structure].1.saturating_sub(index_time);
    times.insert(structure + 1, ("the structure index", index_time));
    let art_note = scene.as_ref().map_or_else(String::new, |s| scene_note(s));
    let status = format!(
        "{} triangles{}, {} placements{art_note}{area_note}",
        world.len(),
        if world_failed > 0 {
            format!(" ({world_failed} sections not loaded)")
        } else {
            String::new()
        },
        markers.len()
    );
    let tag_memory = map::writer::max_metadata_size(map.header().cache_type)
        .ok()
        .map(|limit| (limit, map.header().meta_size));
    // The collision read takes the glass. The picker, when kept, takes the rest whole.
    let see_through = lit.parts.iter().filter(|part| part.transparent).cloned().collect();
    let doc = Doc {
        tag_memory,
        cache_type: map.header().cache_type,
        added: 0,
        saved_added: 0,
        source_checksum: map.header().checksum,
        cache_name: map.header().name.clone(),
        scenario_path: map.header().scenario_path.clone(),
        source,
        name: name.to_owned(),
        package: None,
        saved_flocks: scenario.flocks().to_vec(),
        scenario,
        history: History::default(),
        saved: Changes::default(),
        saved_level: Default::default(),
        saved_step: None,
        saved_plants: Default::default(),
        saved_fog: Default::default(),
        opened_plants: Default::default(),
        world: Arc::new(world),
        max_clusters: lit.max_clusters,
        opening_point,
        world_failed,
        picker_geometry: (options.keep_picker_geometry && lit.bsps.len() > 1).then_some(lit),
        water,
        collision: None,
        objects,
        boxes: Default::default(),
        pathfinding: Arc::new(pathfinding),
        ground_pathfinding: None,
        bot_nav: None,
        scene,
        // The native world, its objects' models and its bake are read when
        // something draws them (`Doc::native_art`), not when the map opens.
        #[cfg(feature = "native-preview")]
        native: Default::default(),
        #[cfg(feature = "native-preview")]
        native_plan: super::NativePlan {
            build: options.build_scenes,
            palette: options.palette.clone(),
            bakes: options.bakes.clone(),
        },
        derived: false,
        imported: false,
    };
    let mut details = Box::new(ReadDetails {
        map,
        collision: Some(crate::collision_view::CollisionRead::new(
            index, doc.world.clone(), see_through, doc.scenario.structure_bsps().unwrap_or_default(),
        )),
        art,
        times: times.clone(),
    });
    let mut read = ReadMap { doc, camera, fitted_aspect, status, new_scene: None, times, details: None };
    if options.defer_details {
        read.details = Some(details);
    } else {
        while let Some(stage) = details.stage() {
            if details.times.last().is_none_or(|(last, _)| *last != stage.label()) && !progress(stage) {
                return Err(Error::Refused(SUPERSEDED));
            }
            if let Some(detail) = details.step(&|| false) {
                read.new_scene = detail.apply(&mut read.doc);
            }
        }
        if let Some((_, scene)) = &read.new_scene {
            read.status.push_str(&scene_note(scene));
        }
        read.times = details.times;
    }
    Ok(read)
}

fn scene_note(s: &Scene) -> String {
    format!("{}{}, {} of {} objects modelled", s.unlit_note(), s.sky_note(), s.stats.modelled, s.stats.objects)
}

struct Art {
    key: String,
    source: MapSource,
    raw: geometry::RawFiles<crate::save::MapReader>,
    bsps: Vec<geometry::BspLit>,
    objects: Vec<map::TagId>,
}

/// Kept on the reader's thread, or advanced once per frame in a browser.
/// No session references, no second read of the scenario or structure.
pub struct ReadDetails {
    map: map::Map<crate::save::MapReader>,
    collision: Option<crate::collision_view::CollisionRead>,
    art: Option<Art>,
    times: Vec<(&'static str, Duration)>,
}

pub enum MapDetail {
    Collision(crate::collision_view::LevelCollision),
    Scene(String, Arc<Scene>),
}

impl MapDetail {
    fn apply(self, doc: &mut Doc) -> Option<(String, Arc<Scene>)> {
        match self {
            Self::Collision(level) => {
                doc.collision = Some(Arc::new(level));
                None
            }
            Self::Scene(key, scene) => {
                doc.scene = Some(scene.clone());
                Some((key, scene))
            }
        }
    }
}

impl ReadDetails {
    /// Check the document's moved first camera against the same geometry
    /// and remaining ray allowance before handing the read to a worker.
    pub fn restore_opening(&mut self, session: &mut Session) {
        if session.cache_type() != Some(map::CacheType::Multiplayer) { return; }
        let Some((at, angles)) = session.scenario().and_then(|s| s.moved_camera(0)) else { return };
        let began = Instant::now();
        if let Some(camera) = Camera::at(at, angles)
            && self.collision.as_mut().is_some_and(|read| read.accepts_camera(camera))
        {
            *session.camera_mut() = camera;
            if let Some(doc) = session.doc.as_mut() { doc.opening_point = Some(0); }
        } else if let Some(doc) = session.doc.as_mut() && doc.opening_point == Some(0) {
            doc.opening_point = None;
        }
        if let Some((_, time)) = self.times.last_mut() { *time += began.elapsed(); }
    }

    pub fn stage(&self) -> Option<ReadStage> {
        if self.collision.is_some() { Some(ReadStage::Collision) }
        else { self.art.as_ref().map(|_| ReadStage::Art) }
    }

    pub fn times(&self) -> String {
        self.times.iter().map(|(what, took)| format!("{what} {} ms", took.as_millis())).collect::<Vec<_>>().join(", ")
    }

    /// One BSP or batch of collision surfaces. Only desktop requests
    /// scene art here. Its builder checks cancellation between models.
    pub fn step(&mut self, cancelled: &dyn Fn() -> bool) -> Option<MapDetail> {
        let stage = self.stage()?;
        let started = Instant::now();
        let result = if let Some(read) = self.collision.as_mut() {
            let ready = read.step(&mut self.map);
            if ready.is_some() { self.collision = None; }
            ready.map(MapDetail::Collision)
        } else {
            let mut art = self.art.take()?;
            let mut b = SceneBuilder::new(&mut self.map, &mut art.raw, crate::scene::resource_files(&art.source));
            b.lighting(&art.bsps);
            b.sky();
            b.atmosphere();
            b.objects(art.objects.into_iter().take_while(|_| !cancelled()));
            if cancelled() { return None; }
            Some(MapDetail::Scene(art.key, Arc::new(b.finish())))
        };
        let took = started.elapsed();
        if let Some((last, time)) = self.times.last_mut() && *last == stage.label() {
            *time += took;
        } else {
            self.times.push((stage.label(), took));
        }
        result
    }
}

/// The open level's polygons, held in common with the session: another thread
/// can read them for as long as it likes, and none is copied.
#[derive(Clone, Default)]
pub struct SharedLevel {
    /// The structure's triangles ([`Session::world`]).
    pub world: Arc<Vec<geometry::Tri>>,
    pub collision: Option<Arc<crate::collision_view::LevelCollision>>,
    /// What [`Session::pathfinding`] gives.
    pub pathfinding: Option<Arc<crate::nav_view::LevelPathfinding>>,
}

impl Session {
    /// The open map's polygons, for another thread.
    pub fn share_level(&self) -> SharedLevel {
        let Some(doc) = self.doc.as_ref() else { return SharedLevel::default() };
        SharedLevel {
            world: doc.world.clone(),
            collision: doc.collision.clone(),
            pathfinding: Some(doc.ground_pathfinding.as_ref().unwrap_or(&doc.pathfinding).clone()),
        }
    }

    /// Meshes for fitting a structure that has no recorded floor.
    pub fn picker_geometry(&self) -> Option<&geometry::LitWorld> {
        self.doc.as_ref()?.picker_geometry.as_ref()
    }

    /// Transfer the meshes already read for picking, without rereading the level.
    pub fn take_picker_geometry(&mut self) -> Option<geometry::LitWorld> {
        self.doc.as_mut()?.picker_geometry.take()
    }

    /// Keep edits, camera, selection and world revision intact. Only the
    /// overlay inputs that use collision or model bounds change.
    pub fn install_detail(&mut self, world: u64, detail: MapDetail) {
        if self.world_rev != world { return; }
        let Some(doc) = self.doc.as_mut() else { return };
        if let Some(entry) = detail.apply(doc) {
            self.cache_scene(entry);
            self.placement_rev += 1;
        }
        self.markers_rev += 1;
    }

    fn cache_scene(&mut self, entry: (String, Arc<Scene>)) {
        self.scenes.retain(|(k, _)| *k != entry.0);
        self.scenes.push(entry);
        if self.scenes.len() > SCENE_CACHE {
            self.scenes.remove(0);
        }
    }

    /// What [`read_map`] needs from this session, to read a map on
    /// another thread.
    pub fn read_options(&self) -> ReadOptions {
        ReadOptions {
            opening_aspect: FRAME_ASPECT,
            defer_details: false,
            build_scenes: self.build_scenes,
            keep_picker_geometry: self.keep_picker_geometry,
            #[cfg(feature = "native-preview")]
            palette: self.scene_palette.clone(),
            #[cfg(feature = "native-preview")]
            bakes: self.bake_roots.clone(),
            scenes: self.scenes.clone(),
        }
    }

    /// Make a map [`read_map`] read the open map, closing the one open.
    /// Its scene joins the cache of scenes for maps opened again.
    pub fn install(&mut self, read: ReadMap) {
        let ReadMap {
            doc,
            camera,
            fitted_aspect: _,
            status,
            new_scene,
            times: _,
            details: _,
        } = read;
        if let Some(hit) = doc.scene.as_ref() {
            // Newest last: a hit moves to the end, a new scene joins it.
            if let Some(i) = self.scenes.iter().position(|(_, s)| Arc::ptr_eq(s, hit)) {
                let kept = self.scenes.remove(i);
                self.scenes.push(kept);
            }
        }
        if let Some(entry) = new_scene {
            self.cache_scene(entry);
        }
        self.camera = camera;
        self.status = status;
        self.doc = Some(doc);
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

    /// [`Session::install`] for a map another session calls custom
    /// ([`Session::is_custom`]), read from that session's file: it is lit
    /// by our bakes. It is only drawn: a save would not know its base.
    pub fn install_custom(&mut self, read: ReadMap) {
        self.install(read);
        if let Some(doc) = self.doc.as_mut() {
            doc.derived = true;
        }
    }

    /// Make a map read for a package (`package` its directory, `id` its
    /// `MapId`, `label` its name) the open map, as
    /// [`Session::open_package`] leaves it.
    pub fn install_package(
        &mut self,
        read: ReadMap,
        package: &str,
        id: content::MapId,
        label: &str,
    ) {
        self.install(read);
        if let Some(doc) = self.doc.as_mut() {
            doc.package = Some(package.to_owned());
        }
        self.last_package = Some((package.to_owned(), id));
        self.status = format!("opened package {package} ({label}), MapId {id}");
    }

    /// A store level or a converted package variant keeps game lighting
    /// and saves as a new package.
    pub fn install_import(&mut self, mut read: ReadMap) -> Result<()> {
        read.doc.imported = true;
        self.install_derived(read, None)
    }

    /// Make a level with no disc base the open map, as
    /// [`Session::open_derived`] leaves it.
    pub fn install_derived(&mut self, read: ReadMap, package: Option<String>) -> Result<()> {
        if read.doc.source.bytes.is_none() && !read.doc.source.is_store() {
            return Err(Error::Save("a new map needs its bytes or a store image"));
        }
        self.install(read);
        if let Some(doc) = self.doc.as_mut() {
            doc.derived = true;
            doc.package = package;
        }
        Ok(())
    }
}

/// The source package `dir` under `maps` reads as, resolved over `base`
/// (the disc's copy of the map `name`), as [`Session::open_package`]
/// resolves it: refused for a package of another map. Returns the
/// resolved source, the package's `MapId` and its name. Blocking: it reads
/// and applies the package's patch.
pub fn package_source(
    maps: &std::path::Path,
    dir: &str,
    name: &str,
    base: &MapSource,
) -> Result<(MapSource, content::MapId, String)> {
    let (source, p) = crate::package::open_package(maps, dir, base)?;
    if !p.manifest.base.map.eq_ignore_ascii_case(name) {
        return Err(Error::Package(format!(
            "{dir} is a package for {}, not {name}",
            p.manifest.base.map
        )));
    }
    Ok((source, p.id, p.manifest.package.name))
}
