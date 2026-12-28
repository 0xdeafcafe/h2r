//! What stands in a level besides its structure, by the game's own stages:
//! the sky model and the placed objects with their lights
//! (`level_objects::host`, docs/apps/studio/level-view.md, "The sky and the
//! objects"). Each is a layer of the frame's scene, loaded by the reader.
//!
//! ```text
//!  the map, the executable's tables ─> Sky::load, Lit::load ─> SceneLayer
//!  the open document's placements ───> Lit::place ──────────────┘
//! ```
//!
//! The browser's Studio draws by the same layers, made of the files it has
//! open ([`Sky::of`]). It reads the objects one after another (`HostLoader`)
//! and gives each to the layer as it comes ([`Lit::take`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::host::{
    FloorTexels, HostLight, HostLoader, HostObjects, HostPlacement, HostSky, HostStage, SkyConstants,
    floor_light,
};
use level_objects::plants::PlantConstants;
use level_objects::{Seams, ShadowGround};
use map::{MapReader, TagId};
use native_render::decal_material::OFFSET_CONSTANT_ADDRESS;
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
use native_render::object_streams::StreamFormats;
use native_render::stage_images::StagePalettes;
use native_render::{FrameOp, Stage};
use scenario_edit::geometry::Marker;
use scenario_edit::native_view::{self, LevelLights, ScenePalette};
use scenario_edit::render::lock;
use scenario_edit::{MapSource, object_collision, scene};
use tags::object::Context;
use timeline::host_clock::Instant;

use crate::carried::{self, Carried, Named};

/// An open map, and the files its raw pointers select.
pub type Files = (map::NativeMap, assets::ResourceFiles);

/// A layer the reader loaded, or why it did not load.
pub type Part<T> = Result<Arc<Mutex<T>>, String>;

/// The colour of a light and the way toward it.
pub type Light = ([f32; 3], [f32; 3]);

/// What the executable says of the objects and the sky.
#[derive(Clone)]
pub struct Tables {
    pub palettes: StagePalettes,
    pub formats: Option<StreamFormats>,
    pub defaults: Option<frame_scene::Defaults>,
    constants: Result<SkyConstants, String>,
    /// The screen fog's constants.
    pub fog: Result<Arc<scene_extract::fog_screen::Image>, String>,
    /// How far a decal is lifted off its surface
    /// (`decal_material::OFFSET_CONSTANT_ADDRESS`).
    pub decal_offset: Result<u32, String>,
    /// The constants a decorator is drawn with.
    pub plants: Result<PlantConstants, String>,
}

impl Tables {
    /// The tables of `xbe`, whose bytes are `file`.
    pub fn read(file: &[u8], xbe: &xbe::Xbe<'_>, palette: Option<&ScenePalette>) -> Self {
        let offset = xbe
            .bytes_at(OFFSET_CONSTANT_ADDRESS, 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .map_err(|e| format!("the executable: {e}"));
        Self {
            palettes: ScenePalette::stage_palettes(palette),
            formats: native_view::stream_formats(xbe),
            defaults: native_view::object_defaults(xbe),
            constants: native_view::sky_constants(xbe),
            fog: scene_extract::fog_screen::Image::read(file).map(Arc::new),
            decal_offset: offset,
            plants: PlantConstants::read(|va, len| xbe.bytes_at(va, len).ok().map(<[u8]>::to_vec)),
        }
    }

    /// Opens `files` to load objects from, one after another.
    pub fn loader(&self, (map, files): Files) -> Result<HostLoader, String> {
        HostLoader::open(
            map,
            files,
            self.palettes.clone(),
            self.formats.clone(),
            Seams::ALONE,
        )
    }

    /// Without the executable, `why`: the sky does not load, and the
    /// objects draw what needs none of its tables.
    pub fn missing(why: &str) -> Self {
        Self {
            palettes: ScenePalette::stage_palettes(None),
            formats: None,
            defaults: None,
            constants: Err(format!("the executable: {why}")),
            fog: Err(format!("the executable: {why}")),
            decal_offset: Err(format!("the executable: {why}")),
            plants: Err(format!("the executable: {why}")),
        }
    }
}

/// The device and formats the stages' pipelines are made for.
pub fn target(device: &wgpu::Device) -> level_objects::Target {
    (device.clone(), COLOUR_FORMAT, DEPTH_FORMAT)
}

pub fn open(source: &MapSource) -> Result<map::NativeMap, String> {
    source
        .open_with(|r| Box::new(r) as Box<dyn MapReader>)
        .map_err(|e| e.to_string())
}

/// `source`, opened for one layer.
pub fn files(source: &MapSource) -> Result<Files, String> {
    Ok((open(source)?, scene::resource_files(source)))
}

/// What the placed objects of a level are made of.
#[derive(Default)]
pub struct Wanted {
    /// Each object tag's definition (a collection's first entry), or none
    /// when it does not resolve.
    definitions: HashMap<TagId, Option<TagId>>,
    /// What each definition carries.
    named: Named,
    /// Every definition to load, those that are carried too.
    pub all: Vec<TagId>,
}

impl Wanted {
    /// The object tags `placed` of the map whose tags are `catalog`.
    pub fn of(catalog: &Context, placed: &[TagId]) -> Self {
        let mut definitions = HashMap::new();
        for &tag in placed {
            definitions.entry(tag).or_insert_with(|| {
                object_collision::resolve(catalog, tag)
                    .ok()
                    .map(|(definition, _)| definition)
            });
        }
        let mut all: Vec<TagId> = definitions.values().flatten().copied().collect();
        all.sort_unstable_by_key(|tag| tag.0);
        all.dedup();
        let named = carried::named(catalog, &mut all);
        Self {
            definitions,
            named,
            all,
        }
    }

    /// The definition `object` stands for; none when it does not resolve.
    pub fn definition(&self, object: TagId) -> Option<TagId> {
        self.definitions.get(&object).copied().flatten()
    }
}

/// The scenario's first sky model, behind the level.
pub struct Sky {
    sky: HostSky,
    device: wgpu::Device,
    defaults: Option<frame_scene::Defaults>,
    /// The materials' clock's zero.
    started: Instant,
    /// The materials' clock, in place of the time since then ([`Self::at`]).
    clock: Option<f64>,
    /// Why the last frame drew no sky.
    error: Option<String>,
    /// The last frame drew none because a program was still compiling.
    compiling: bool,
}

impl Sky {
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        tables: &Tables,
    ) -> Result<Self, String> {
        Self::of(ctx, files(source)?, tables)
    }

    /// The sky of the open map `map`, whose raw pointers select `files`.
    pub fn of(
        ctx: &gfx::GfxContext,
        (mut map, files): Files,
        tables: &Tables,
    ) -> Result<Self, String> {
        let constants = tables.constants.clone()?;
        let sky = *scene::scenario_skies(&mut map)
            .first()
            .ok_or("the scenario names no sky")?;
        let sky = HostSky::load(
            map,
            files,
            tables.palettes.clone(),
            tables.formats.clone(),
            sky,
            constants,
            &ctx.device,
            &ctx.queue,
            Seams::ALONE,
        )?;
        Ok(Self {
            sky,
            device: ctx.device.clone(),
            defaults: tables.defaults,
            started: Instant::now(),
            clock: None,
            error: None,
            compiling: false,
        })
    }

    /// Draws the materials as they are at `seconds`, for a picture of a moment
    /// and not of now. None goes by the time since it was loaded.
    pub fn at(&mut self, seconds: Option<f64>) {
        self.clock = seconds;
    }

    fn time(&self) -> f64 {
        self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64())
    }

    /// The last frame waited for a program: a later one draws the sky.
    pub fn is_compiling(&self) -> bool {
        self.compiling
    }

    /// What of the sky is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let error = self.error.iter().map(|why| format!("sky model: {why}"));
        self.sky.gaps().iter().cloned().chain(error).collect()
    }
}

impl SceneLayer for Sky {
    fn name(&self) -> &'static str {
        "sky"
    }

    fn build(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        camera: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        let inputs = frame_scene::LayerInputs {
            time: Some(self.time()),
            defaults: self.defaults,
            ..Default::default()
        };
        let stage = self
            .sky
            .stage(scene, camera.position, inputs, target(&self.device));
        self.error = None;
        self.compiling = matches!(stage, Ok(HostStage::Warming));
        match stage {
            Ok(HostStage::Draw(stages)) => stages
                .into_iter()
                .map(|stage| (Slot::AfterLights, stage))
                .collect(),
            Ok(HostStage::Nothing | HostStage::Warming) => Vec::new(),
            Err(why) => {
                self.error = Some(why);
                Vec::new()
            }
        }
    }
}

/// The placed objects with their lights, casting into the sun's shadows:
/// their depth layer, main layer, emblems and glass.
pub struct Lit {
    objects: HostObjects,
    /// Each object tag's definition (a collection's first entry), or none
    /// when it does not resolve.
    definitions: HashMap<TagId, Option<TagId>>,
    carried: Carried,
    /// The carried objects that have no place on their carrier.
    unplaced: Vec<String>,
    lights: LevelLights,
    /// The sky's sun, for what stands over no lightmapped floor.
    sun: Option<Light>,
    placements: Vec<HostPlacement>,
    bsps: native_view::PlacementBsps,
    visible: Vec<HostPlacement>,
    device: wgpu::Device,
    defaults: Option<frame_scene::Defaults>,
    started: Instant,
    /// The materials' clock, in place of the time since then ([`Self::at`]).
    clock: Option<f64>,
    last: Staged,
}

/// How the last frame of a layer of objects went.
#[derive(Debug, Default)]
pub(crate) struct Staged {
    /// Why it drew no object.
    pub(crate) error: Option<String>,
    /// The parts it left out, each named.
    pub(crate) left_out: Vec<String>,
    /// Every program of it was compiled.
    pub(crate) whole: bool,
    /// It left something out for a program still compiling.
    pub(crate) compiling: bool,
}

impl Staged {
    /// The ops that draw `placements` of `objects` in the open view of
    /// `scene`, at `time` of the materials' clock.
    pub(crate) fn draw(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        (objects, placements): (&HostObjects, &[HostPlacement]),
        defaults: Option<frame_scene::Defaults>,
        time: f64,
        device: &wgpu::Device,
    ) -> Vec<(Slot, FrameOp)> {
        match objects.stage_sorted(scene, placements, defaults, Some(time), target(device)) {
            Ok(mut drawn) => {
                *self = Self {
                    error: None,
                    left_out: drawn.placed.take_lines(),
                    whole: !drawn.warming,
                    compiling: drawn.warming,
                };
                drawn.into_ops()
            }
            Err(why) => {
                self.error = Some(why);
                (self.whole, self.compiling) = (false, false);
                Vec::new()
            }
        }
    }
}

/// The stages among `ops`, for [`SceneLayer::build`].
pub(crate) fn stages(ops: Vec<(Slot, FrameOp)>) -> Vec<(Slot, Box<dyn Stage>)> {
    ops.into_iter()
        .filter_map(|(slot, op)| match op {
            FrameOp::Stage { stage, .. } => Some((slot, stage)),
            _ => None,
        })
        .collect()
}

impl Lit {
    /// The object tags `placed` of the map, lit by `lights` and `sun`.
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        tables: &Tables,
        placed: &[TagId],
        lights: LevelLights,
        sun: Option<Light>,
    ) -> Result<Self, String> {
        let mut map = open(source)?;
        let catalog = Context::read(&mut map).map_err(|e| e.to_string())?;
        let wanted = Wanted::of(&catalog, placed);
        let again = || files(source);
        let objects = HostObjects::load_ahead(
            &again,
            tables.palettes.clone(),
            tables.formats.clone(),
            &wanted.all,
            &ctx.device,
            &ctx.queue,
            Seams::ALONE,
        )?;
        let mut lit = Self::over(&ctx.device, objects, tables, lights, sun);
        lit.wants(&catalog, &wanted);
        Ok(lit)
    }

    /// The layer of `objects`, lit by `lights` and `sun`. It draws none
    /// until it knows what is placed ([`Self::take`], [`Self::place`]).
    pub fn over(
        device: &wgpu::Device,
        objects: HostObjects,
        tables: &Tables,
        lights: LevelLights,
        sun: Option<Light>,
    ) -> Self {
        Self {
            objects,
            definitions: HashMap::new(),
            carried: Carried::default(),
            unplaced: Vec::new(),
            lights,
            sun,
            placements: Vec::new(),
            bsps: native_view::PlacementBsps::default(),
            visible: Vec::new(),
            device: device.clone(),
            defaults: tables.defaults,
            started: Instant::now(),
            clock: None,
            last: Staged::default(),
        }
    }

    /// Draws the materials as they are at `seconds`, for a picture of a moment
    /// and not of now. None goes by the time since it was loaded.
    pub fn at(&mut self, seconds: Option<f64>) {
        self.clock = seconds;
    }

    fn time(&self) -> f64 {
        self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64())
    }

    /// Takes `objects`, more of what is `wanted` than it had. What is placed
    /// is to be put there again ([`Self::place`]).
    pub fn take(&mut self, objects: HostObjects, catalog: &Context, wanted: &Wanted) {
        self.objects = objects;
        self.wants(catalog, wanted);
    }

    fn wants(&mut self, catalog: &Context, wanted: &Wanted) {
        let skeleton = |definition| self.objects.skeleton_of(definition);
        let (carried, unplaced) = Carried::on_markers(catalog, &wanted.named, skeleton);
        self.definitions = wanted.definitions.clone();
        self.carried = carried;
        self.unplaced = unplaced;
    }

    /// Builds the programs `definition` is drawn with at its first place, so
    /// that no frame waits for them. How many draws there are.
    pub fn build(&self, definition: TagId) -> Result<usize, String> {
        let Some(placed) = self.placements.iter().find(|p| p.definition == definition) else {
            return Ok(0);
        };
        let time = Some(self.time());
        self.objects
            .build_pipelines(placed, self.defaults, time, target(&self.device))
    }

    /// Whether `definition` needs nothing to stand in for it: it is loaded,
    /// or it has no model to draw.
    pub fn has(&self, definition: TagId) -> bool {
        self.objects.sphere_of(definition).is_some()
            || self.objects.drawless.contains(&definition.0)
    }

    /// Puts the objects where `markers` have them, each lit where it stands.
    /// What one carries is lit as it is.
    pub fn place(&mut self, markers: &[Marker]) {
        self.bsps = native_view::PlacementBsps::default();
        self.visible.clear();
        let mut placements = Vec::with_capacity(markers.len());
        for marker in markers {
            let tag = marker.object.and_then(|tag| self.definitions.get(&tag));
            let Some(definition) = tag.copied().flatten() else {
                continue;
            };
            let at = native_view::placement_matrix(marker);
            let light = self.light(definition, &at);
            let whole = std::iter::once((definition, at)).chain(self.carried.of(definition, &at));
            for (definition, placement) in whole {
                // Include whatever the marker carries in its own BSP.
                self.bsps.push(marker.position);
                placements.push(HostPlacement {
                    key: placements.len() as u32 + 1,
                    definition,
                    placement,
                    light,
                    nodes: None,
                    colours: self.objects.change_colours(definition),
                });
            }
        }
        self.placements = placements;
    }

    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(
        &mut self,
        bsps: &[usize],
        collision: Option<&scenario_edit::collision_view::LevelCollision>,
    ) {
        self.bsps.show_bsps(bsps, collision);
        self.visible.clear();
        if !self.bsps.all() {
            self.visible.extend(
                self.placements
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.bsps.visible(*i))
                    .map(|(_, p)| p.clone()),
            );
        }
    }

    /// The game's light for an object there, from the floor under it; the
    /// sky's sun with no floor.
    fn light(&self, definition: TagId, at: &frame_scene::NodeMatrix) -> Option<HostLight> {
        self.light_of(&self.objects, definition, at)
    }

    /// [`Self::light`] for a definition of `objects`, another layer's.
    pub fn light_of(
        &self,
        objects: &HostObjects,
        definition: TagId,
        at: &frame_scene::NodeMatrix,
    ) -> Option<HostLight> {
        let middle = objects.light_point(definition, at);
        match self.lights.sample(middle.unwrap_or(at.position)) {
            Some(floor) => {
                let (page, base, way) = (floor.page, floor.base, floor.way);
                let floor = FloorTexels { page, base, way };
                Some(objects.light_over(definition, &floor))
            }
            None => floor_light(None, self.sun).map(HostLight::from),
        }
    }

    /// The executable's defaults, for a layer beside this one.
    pub fn defaults(&self) -> Option<frame_scene::Defaults> {
        self.defaults
    }

    /// Gives `objects`, another layer's, the level these objects' shadows
    /// fall on.
    pub fn lend_ground(&self, objects: &mut HostObjects) {
        objects.stand_with(&self.objects);
    }

    /// Gives the objects the level their shadows fall on.
    pub fn stand_on(&mut self, ground: ShadowGround) {
        self.objects.stand_on(ground);
    }

    /// The last frame drew every object, so nothing need stand in for them.
    pub fn is_whole(&self) -> bool {
        self.last.whole
    }

    /// The last frame waited for a program: a later one draws more.
    pub fn is_compiling(&self) -> bool {
        self.last.compiling
    }

    /// What of the objects is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let mut gaps: Vec<String> = self
            .objects
            .gaps()
            .iter()
            .chain(&self.unplaced)
            .chain(&self.last.error)
            .map(|gap| format!("objects: {gap}"))
            .collect();
        gaps.extend(by_reason(&self.last.left_out));
        let unlit = self.placements.iter().filter(|p| p.light.is_none()).count();
        if unlit > 0 {
            gaps.push(format!(
                "object lighting: {unlit} placements have no lightmapped floor or sky sun"
            ));
        }
        gaps
    }
}

impl SceneLayer for Lit {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn build(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        camera: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        stages(self.build_ops(scene, camera))
    }

    fn build_ops(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        _: &RenderCamera,
    ) -> Vec<(Slot, FrameOp)> {
        let time = self.time();
        let placements = if self.bsps.all() {
            &self.placements
        } else {
            &self.visible
        };
        let drawn = (&self.objects, placements.as_slice());
        self.last.draw(scene, drawn, self.defaults, time, &self.device)
    }
}

/// What was left out of the objects, a line for each reason with one part it
/// holds for. `left_out` names the part, then `: ` and why.
pub(crate) fn by_reason(left_out: &[String]) -> Vec<String> {
    let mut reasons: Vec<(&str, &String, usize)> = Vec::new();
    for line in left_out {
        let why = line.split_once(": ").map_or(line.as_str(), |(_, why)| why);
        match reasons.iter_mut().find(|(known, ..)| *known == why) {
            Some((.., count)) => *count += 1,
            None => reasons.push((why, line, 1)),
        }
    }
    let line = |(_, first, count): (&str, &String, usize)| match count {
        1 => format!("objects: {first}"),
        _ => format!("objects: {first} ({count} left out for this)"),
    };
    reasons.into_iter().map(line).collect()
}

/// The gaps of a loaded layer, or why it did not load.
pub fn gaps<T>(part: &Part<T>, what: &str, of: impl Fn(&T) -> Vec<String>) -> Vec<String> {
    match part {
        Ok(layer) => of(&*lock(layer)),
        Err(why) => vec![format!("{what}: {why}")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every reason is told, and not the first part's alone.
    #[test]
    fn what_is_left_out_is_told_by_its_reason() {
        let left_out = [
            "model 0x1 section 2 part 3 pass 0 (layer 15): no scalar",
            "model 0x1 section 2: its rows (none)",
            "model 0x5 section 0 part 1 pass 0 (layer 15): no scalar",
        ]
        .map(str::to_owned);
        assert_eq!(
            by_reason(&left_out),
            [
                "objects: model 0x1 section 2 part 3 pass 0 (layer 15): no scalar (2 left out for this)",
                "objects: model 0x1 section 2: its rows (none)",
            ]
        );
        assert!(by_reason(&[]).is_empty());
    }
}
