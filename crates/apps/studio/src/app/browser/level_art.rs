//! The open level's own surfaces for its picture in the browser
//! (docs/apps/studio-web/viewport-desk.md, "The level's art"): each
//! structure with its lightmap pages, then its base maps, a part a frame
//! while the World is on show. The picture of them is a sketch
//! (`scenario_edit::native_view::sketch`): it needs none of the game's
//! programs. Then the materials take their parts of it over, a few of them at
//! a time (`native_view::materials`).
//!
//! ```text
//!  structures ─> pages ─> picture 1: grey, lit ─> base maps, small ─> picture 2
//!                                                 └─> as large as fit ─> picture 3
//!  picture 3 ─> a structure's materials ─> decode some ─> their programs ─> in its place
//!                                             ^── the next ones ──┘
//! ```
//!
//! The page's memory does not grow, so each of the three has a share of it.
//! Pages and base maps that do not fit theirs are read smaller; a level
//! whose structures do not fit is left as its shape in grey, and says so. What
//! does not fit of the materials stays a sketch.
//!
//! What is painted on the level's pictures is laid over the disc's as they are
//! read, so when a stroke ends the art is read again with it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::mem::take;
use std::sync::Arc;

use level_objects::ShadowGround;
use level_objects::ground::draws_built;
use map::TagId;
use native_render::gpu::Image;
use native_render::load;
use native_render::stage_images::SharedDecodes;
use native_render::world::LightmapKey;
use scenario_edit::native_view::materials::{Need, Parts, decode};
use scenario_edit::native_view::{LevelLights, NativeLoad};
use scenario_edit::native_view::sketch::{Shape, bytes_within, image_within, side_that_fits};

use super::App;
use super::art_reads::{Got, READING, is_reading};
use super::model_view::Painting;
use crate::viewport::edit_picture::{Art, Surface};

/// The most the structures' vertices and indices take. There are three of
/// them for a moment while a picture is uploaded.
const SHAPES: usize = 48 << 20;
/// The most the lightmap pages take, and the base maps.
const PAGES: usize = 48 << 20;
const PICTURES: usize = 64 << 20;

/// The most that is kept of the level for the light of what stands in it: its
/// floors, their lightmap pages and their smallest base maps.
const FLOORS: usize = 64 << 20;
/// The most that is kept of it for their shadows to fall on.
const GROUND: usize = 32 << 20;

/// The structures of a level whose materials are read take no more than this:
/// while they are, there is one of them again with all its vertices have.
const DRESSED_SHAPES: usize = 32 << 20;
/// The most the materials' images take on the device.
const MATERIALS: u64 = 128 << 20;
/// The most of them that is decoded at once, and how many materials.
const GROUP: usize = 32 << 20;
const GROUP_COUNT: usize = 24;

/// How wide a page or a base map may be, the widest that fits first.
const PAGE_SIDES: [u32; 4] = [1024, 512, 256, 128];
const PICTURE_SIDES: [u32; 4] = [1024, 512, 256, 128];
/// How wide the first base maps are.
const SMALL: u32 = 64;

/// What one run decodes of them: its bytes, and how many at most.
const RUN: usize = 4 << 20;
const RUN_COUNT: usize = 32;

/// Where the reading is.
enum Step {
    Structures,
    /// The headers of the base maps, which say how large they are.
    Headers,
    Pages,
    /// The base maps, no wider than this.
    Pictures(u32),
    /// The materials of the structure of this number.
    Materials(usize),
}

/// The materials of one structure, on their way into the picture.
struct Dressing {
    /// Those that are not drawn yet, some at a time, the next ones last.
    left: Vec<Vec<Need>>,
    /// The bitmaps of the next ones, once they are decoded.
    stages: Option<Arc<SharedDecodes>>,
    /// What of the structure the others draw.
    parts: Parts,
}

struct Reading {
    step: Step,
    /// What is painted on the level's pictures.
    painting: Painting,
    /// The level is on show, and is read again because of the paint: what is
    /// there stays until all the base maps are in.
    again: bool,
    /// The structures; the one whose materials are read is the first.
    shapes: Vec<Shape>,
    surface: Arc<[Surface; 2]>,
    /// The pages that are not read, each of the structure at that place, and
    /// how large it is decoded.
    pages: Vec<(usize, LightmapKey, usize)>,
    page_side: u32,
    /// How large the pages are, all of them.
    page_bytes: usize,
    headers: HashMap<TagId, tags::Image>,
    /// The base maps that are not read in this step.
    left: Vec<TagId>,
    images: HashMap<TagId, Image>,
    dressing: Option<Dressing>,
    /// The device samples blocks as they are.
    takes_blocks: bool,
    /// What the materials take on it.
    bytes: u64,
    /// Why some of them are not in the picture, for the log.
    left_out: Vec<String>,
    refused: BTreeMap<String, usize>,
}

impl Reading {
    fn new(painting: Painting, again: bool) -> Self {
        Self {
            step: Step::Structures,
            painting,
            again,
            shapes: Vec::new(),
            surface: Arc::default(),
            pages: Vec::new(),
            page_side: 0,
            page_bytes: 0,
            headers: HashMap::new(),
            left: Vec::new(),
            images: HashMap::new(),
            dressing: None,
            takes_blocks: false,
            bytes: 0,
            left_out: Vec::new(),
            refused: BTreeMap::new(),
        }
    }
}

/// What is kept of the level for the objects that stand in it.
#[derive(Default)]
pub(super) struct Floors {
    /// What lights them, or nothing where it takes too much.
    pub(super) lights: LevelLights,
    /// What their shadows fall on, or none where it takes too much.
    pub(super) ground: Option<ShadowGround>,
}

enum Work {
    Reading(Box<Reading>),
    /// All there is of it is in the picture.
    Done,
    /// Why it is not.
    Not(String),
}

/// How far the open level's art is.
#[derive(Default)]
pub(super) struct LevelArt {
    /// The level it is of: its number, and the session's count of what it
    /// opened.
    of: (u64, u64),
    work: Option<Work>,
    /// What was painted on its pictures when they were read
    /// ([`App::painted_now`]).
    painted: Vec<(TagId, u64)>,
    /// What its objects need of it, until they take it.
    floors: Option<Floors>,
}

/// How many of `sizes` one run decodes.
fn run_of(sizes: impl Iterator<Item = usize>) -> usize {
    let mut sum = 0;
    let fits = sizes.take(RUN_COUNT).take_while(|size| {
        sum += size;
        sum <= RUN
    });
    fits.count().max(1)
}

/// What a step came to.
enum Came {
    /// There is more to read.
    More,
    /// A picture can be made of what there is.
    Picture,
    /// The same, and it is the last.
    Last,
    /// Some materials are drawn, and there may be more.
    Dressed(Box<[NativeLoad; 2]>),
    /// There is nothing more to read.
    Done,
}

/// `needs`, as they come, in runs that `size` each bitmap fits in memory by;
/// the first run last.
fn groups(needs: Vec<Need>, mut size: impl FnMut(TagId) -> usize) -> Vec<Vec<Need>> {
    let mut out: Vec<Vec<Need>> = Vec::new();
    let mut run = Vec::new();
    // What the run decodes.
    let mut held: HashMap<TagId, usize> = HashMap::new();
    for need in needs {
        let mut with = held.clone();
        for &bitmap in &need.bitmaps {
            with.entry(bitmap).or_insert_with(|| size(bitmap));
        }
        if !run.is_empty() && (run.len() == GROUP_COUNT || with.values().sum::<usize>() > GROUP) {
            out.push(take(&mut run));
            with.retain(|bitmap, _| need.bitmaps.contains(bitmap));
        }
        held = with;
        run.push(need);
    }
    out.push(run);
    out.retain(|run| !run.is_empty());
    out.reverse();
    out
}

impl Reading {
    fn step(&mut self, app: &App) -> Got<Came> {
        // A place is another level's when the level is.
        let place = |kind: &'static str, n: usize| (kind, app.level << 24 | n as u64);
        let disc = app.disc();
        let painting = &self.painting;
        match self.step {
            Step::Structures => {
                let index = self.shapes.len();
                let (count, shape) = disc.read(place("level art structure", index), || {
                    let (mut map, mut files) = app.shown_map()?.with_painting(painting.clone()).open_native()?;
                    let count = load::scenario_bsps(&mut map).map_err(|e| e.to_string())?.len();
                    if count == 0 {
                        return Err("it has no structure".to_owned());
                    }
                    Ok((count, Shape::plain(&mut map, &mut files, index)?))
                })?;
                self.shapes.push(shape);
                let bytes: usize = self.shapes.iter().map(Shape::bytes).sum();
                if bytes > SHAPES {
                    return Err("the level is too large for a page. h2studio shows it".to_owned());
                }
                if self.shapes.len() < count {
                    return Ok(Came::More);
                }
                self.lay_out_pages();
                self.step = Step::Headers;
                Ok(Came::More)
            }
            Step::Headers => {
                let bitmaps: BTreeSet<u32> = self.shapes.iter().flat_map(Shape::base_bitmaps).map(|id| id.0).collect();
                self.headers = disc.read(place("level art headers", 0), || {
                    let (mut map, _) = app.shown_map()?.with_painting(painting.clone()).open_native()?;
                    let header = |id: u32| Some((TagId(id), tags::Image::read(&mut map, TagId(id), 0).ok()?));
                    Ok(bitmaps.into_iter().filter_map(header).collect())
                })?;
                self.step = Step::Pages;
                Ok(Came::More)
            }
            Step::Pages => {
                let run = run_of(self.pages.iter().rev().map(|(_, _, size)| *size)).min(self.pages.len());
                let first = self.pages.len() - run;
                let read = disc.read(place("level art pages", first), || {
                    let mut files = app.shown_map()?.with_painting(painting.clone()).painted_files()?;
                    let page = |(shape, key, _): &(usize, LightmapKey, usize)| {
                        Some((*shape, *key, self.shapes[*shape].page_within(&mut files, *key, self.page_side)?))
                    };
                    Ok(self.pages[first..].iter().filter_map(page).collect::<Vec<_>>())
                })?;
                self.pages.truncate(first);
                for (shape, key, page) in read {
                    self.shapes[shape].light(key, page);
                }
                if !self.pages.is_empty() {
                    return Ok(Came::More);
                }
                if self.again && !self.headers.is_empty() {
                    self.start_pictures(side_that_fits(self.headers.values(), &PICTURE_SIDES, PICTURES));
                    return Ok(Came::More);
                }
                self.start_pictures(SMALL);
                Ok(if self.headers.is_empty() { Came::Last } else { Came::Picture })
            }
            Step::Pictures(side) => {
                let size = |id: &TagId| self.headers.get(id).map_or(0, |header| bytes_within(header, side));
                let run = run_of(self.left.iter().rev().map(size)).min(self.left.len());
                let first = self.left.len() - run;
                let read = disc.read(place("level art pictures", (side as usize) << 13 | first), || {
                    let mut files = app.shown_map()?.with_painting(painting.clone()).painted_files()?;
                    let picture = |id: &TagId| Some((*id, image_within(self.headers.get(id)?, &mut files, side)?));
                    Ok(self.left[first..].iter().filter_map(picture).collect::<Vec<_>>())
                })?;
                self.left.truncate(first);
                self.images.extend(read);
                if !self.left.is_empty() {
                    return Ok(Came::More);
                }
                if side != SMALL {
                    self.step = Step::Materials(0);
                    return Ok(Came::Picture);
                }
                self.start_pictures(side_that_fits(self.headers.values(), &PICTURE_SIDES, PICTURES));
                Ok(Came::Picture)
            }
            Step::Materials(index) => self.dress(app, index),
        }
    }

    /// A step of the materials of structure `index`, the first of those that
    /// are left.
    fn dress(&mut self, app: &App, index: usize) -> Got<Came> {
        // Their animations are evaluated by the game's own tables.
        if !app.tables_in() {
            return Err(READING.to_owned());
        }
        if index == 0 && self.dressing.is_none() && self.shapes.iter().map(Shape::bytes).sum::<usize>() > DRESSED_SHAPES {
            self.left_out.push("The level is too large for the page to draw its materials. h2studio draws them".to_owned());
            return Ok(Came::Done);
        }
        let Some(shape) = self.shapes.first() else { return Ok(Came::Done) };
        let place = |kind: &'static str, n: usize| (kind, app.level << 24 | (index << 12 | n) as u64);
        let disc = app.disc();
        let painting = &self.painting;
        let Some(dressing) = &mut self.dressing else {
            let (whole, left) = disc.read(place("level materials", 0), || {
                let (mut map, mut files) = app.shown_map()?.with_painting(painting.clone()).open_native()?;
                let whole = Shape::whole(&mut map, &mut files, shape)?;
                let needs = whole.needs(&mut map);
                // As pixels, and as the blocks they came in.
                let size = |id| tags::Image::read(&mut map, id, 0).map_or(0, |image| bytes_within(&image, u32::MAX) * 5 / 4);
                Ok((whole, groups(needs, size)))
            })?;
            self.shapes[0] = whole;
            self.dressing = Some(Dressing { left, stages: None, parts: Parts::new() });
            return Ok(Came::More);
        };
        let Some(next) = dressing.left.last() else {
            self.shapes.remove(0);
            self.dressing = None;
            self.step = Step::Materials(index + 1);
            return Ok(Came::More);
        };
        let palette = app.session.scene_palette.as_ref();
        let n = dressing.left.len();
        let Some(stages) = dressing.stages.take() else {
            let bitmaps: BTreeSet<u32> = next.iter().flat_map(|need| &need.bitmaps).map(|id| id.0).collect();
            let bitmaps: Vec<TagId> = bitmaps.into_iter().map(TagId).collect();
            let stages = disc.read(place("level material pictures", n), || {
                let (mut map, mut files) = app.shown_map()?.with_painting(painting.clone()).open_native()?;
                Ok(decode(&mut map, &mut files, &bitmaps, palette))
            });
            match stages {
                Ok(stages) => dressing.stages = Some(stages),
                Err(why) if is_reading(&why) => return Err(why),
                Err(why) => {
                    self.left_out.push(format!("{} of the level's materials are not drawn: {why}", next.len()));
                    dressing.left.pop();
                }
            }
            return Ok(Came::More);
        };
        let materials: HashSet<u16> = next.iter().map(|need| need.material).collect();
        // A run that lacks bytes decodes what is not there into `stages`: it
        // goes with the run, and the bitmaps are decoded again.
        let read = disc.read(place("level material programs", n), || {
            let (mut map, mut files) = app.shown_map()?.with_painting(painting.clone()).open_native()?;
            Ok(shape.dressed(&mut map, &mut files, &materials, palette, stages, &self.images))
        });
        let (load, parts) = match read {
            Ok(read) => read,
            Err(why) if is_reading(&why) => return Err(why),
            Err(why) => {
                self.left_out.push(format!("{} of the level's materials are not drawn: {why}", next.len()));
                dressing.left.pop();
                return Ok(Came::More);
            }
        };
        self.bytes += load.image_bytes(self.takes_blocks);
        if self.bytes > MATERIALS {
            self.left_out.push("The page keeps 128 MiB of materials, and the level has more. The rest is drawn by its base maps".to_owned());
            return Ok(Came::Done);
        }
        for (why, n) in load.refusals() {
            *self.refused.entry(why).or_default() += n;
        }
        dressing.parts.extend(parts);
        dressing.left.pop();
        let rest = shape.undressed(&self.images, &dressing.parts);
        Ok(Came::Dressed(Box::new([rest, load])))
    }

    /// What there is to read of the pages, and how wide they can be.
    fn lay_out_pages(&mut self) {
        let of = |(n, shape): (usize, &Shape)| -> Vec<(usize, LightmapKey, tags::Image)> {
            shape.page_images().into_iter().map(|(key, image)| (n, key, image.clone())).collect()
        };
        let pages: Vec<_> = self.shapes.iter().enumerate().flat_map(of).collect();
        self.page_side = side_that_fits(pages.iter().map(|(_, _, image)| image), &PAGE_SIDES, PAGES);
        self.pages = pages.into_iter().map(|(n, key, image)| (n, key, bytes_within(&image, self.page_side))).collect();
        self.page_bytes = self.pages.iter().map(|(_, _, size)| size).sum();
        let mut surface: [Surface; 2] = Default::default();
        for shape in &self.shapes {
            let bsp = shape.bsp();
            for (all, own) in surface.iter_mut().zip(shape.surface(&draws_built)) {
                all.extend(own.into_iter().map(|(owner, tris)| ((bsp, owner), tris)));
            }
        }
        self.surface = Arc::new(surface);
    }

    fn start_pictures(&mut self, side: u32) {
        self.left = self.headers.keys().copied().collect();
        self.left.sort_unstable_by_key(|id| id.0);
        self.step = Step::Pictures(side);
    }

    fn picture(&self) -> Vec<NativeLoad> {
        self.shapes.iter().map(|shape| shape.plain_sketch(&self.images)).collect()
    }

    fn art(&self, loads: Vec<NativeLoad>) -> Art {
        Art::Level { loads, surface: Arc::clone(&self.surface) }
    }

    /// What the objects need of `loads`, as far as it fits.
    fn floors(&self, loads: &[NativeLoad]) -> Floors {
        let bytes = self.page_bytes + self.shapes.iter().map(Shape::bytes).sum::<usize>();
        let worlds = || loads.iter().map(NativeLoad::world);
        // A place and a normal a vertex, and the triangles.
        let ground: usize = worlds().map(|w| w.vertices.len() * 24 + w.indices.len() * 4).sum();
        Floors {
            lights: if bytes > FLOORS { LevelLights::default() } else { LevelLights::of(loads) },
            ground: (ground <= GROUND).then(|| ShadowGround::of(worlds())),
        }
    }
}

/// Whether `art`, all of it read, is to be read again for what is `painted`
/// on its pictures.
fn paint_shows(art: &LevelArt, painted: &[(TagId, u64)], painting: bool) -> bool {
    matches!(art.work, Some(Work::Done)) && !painting && art.painted != painted
}

impl App {
    /// As much of the level's art as a frame has room for, and the picture to
    /// draw of it when there is a new one. Called in the frames that draw the
    /// level.
    pub(crate) fn read_level_art(&mut self, ctx: Option<&gfx::GfxContext>) -> Option<Art> {
        let of = (self.level, self.session.world_rev());
        let painted = self.painted_now();
        let another = self.level_art.of != of || self.level_art.work.is_none();
        if another {
            self.level_art = LevelArt { of, ..Default::default() };
        }
        // A stroke shows once it ends, and once what is read is in.
        let repainted = paint_shows(&self.level_art, &painted, self.is_painting());
        if another || repainted {
            let painting = self.all_painting();
            self.level_art.work = Some(Work::Reading(Box::new(Reading::new(painting, repainted))));
            self.level_art.painted = painted;
        }
        let mut reading = match take(&mut self.level_art.work) {
            Some(Work::Reading(reading)) => reading,
            other => {
                self.level_art.work = other;
                return None;
            }
        };
        reading.takes_blocks = ctx.is_some_and(|ctx| ctx.device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC));
        let (work, art) = match reading.step(self) {
            Ok(Came::More) => (Work::Reading(reading), None),
            Ok(Came::Picture) => {
                let loads = reading.picture();
                // The first picture has no colours yet.
                if !reading.again && matches!(reading.step, Step::Pictures(side) if side != SMALL) {
                    self.level_art.floors = Some(reading.floors(&loads));
                }
                let art = reading.art(loads);
                (Work::Reading(reading), Some(art))
            }
            Ok(Came::Last) => {
                let loads = reading.picture();
                if !reading.again {
                    self.level_art.floors = Some(reading.floors(&loads));
                }
                (Work::Done, Some(reading.art(loads)))
            }
            Ok(Came::Dressed(loads)) => (Work::Reading(reading), Some(Art::Dressed(loads))),
            // What is left out was said when it was read first.
            Ok(Came::Done) if reading.again => (Work::Done, None),
            Ok(Came::Done) => {
                reading.left_out.iter().for_each(|why| self.info(why.clone()));
                if let Some((why, _)) = reading.refused.first_key_value() {
                    let passes: usize = reading.refused.values().sum();
                    self.info(format!("{passes} passes of the level's materials are not drawn. One is because of {why}"));
                }
                (Work::Done, None)
            }
            Err(why) if is_reading(&why) => (Work::Reading(reading), None),
            // The picture there is stays.
            Err(why) if reading.again => {
                self.error(format!("The World does not show the paint: {why}"));
                (Work::Done, None)
            }
            Err(why) => {
                self.error(format!("The level is shown in grey: {why}"));
                (Work::Not(why), None)
            }
        };
        if matches!(work, Work::Reading(_)) {
            crate::perf::keep_drawing("the level's art");
        }
        self.level_art.work = Some(work);
        art
    }

    /// Whether the level's floors are read, as a read that waits for them takes
    /// it.
    pub(super) fn level_floors_in(&self) -> Got<()> {
        match &self.level_art.work {
            _ if self.level_art.floors.is_some() => Ok(()),
            Some(Work::Not(why)) => Err(why.clone()),
            _ => Err(READING.to_owned()),
        }
    }

    pub(super) fn take_level_floors(&mut self) -> Floors {
        self.level_art.floors.take().unwrap_or_default()
    }

    /// Whether all there is of the level's art is in the picture.
    pub(super) fn level_art_read(&self) -> bool {
        matches!(self.level_art.work, Some(Work::Done))
    }

    /// Why the level's plain colours cannot be shown, when they cannot.
    pub(crate) fn level_art_off(&self) -> Option<String> {
        if !self.session.is_open() {
            return Some("Open a level first".to_owned());
        }
        match &self.level_art.work {
            Some(Work::Done) => None,
            Some(Work::Not(why)) => Some(format!("The level is shown in grey: {why}")),
            Some(Work::Reading(reading)) if reading.again || matches!(reading.step, Step::Pictures(_) | Step::Materials(_)) => None,
            _ => Some("The level's surfaces are being read from the disc".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stroke is shown when it ends, once, and so is its undo; a level that
    /// is still being read, or that has no art, is not read again.
    #[test]
    fn the_level_is_read_again_for_paint_that_ended() {
        let stroke = [(TagId(7), 1)];
        let mut art = LevelArt { work: Some(Work::Done), ..Default::default() };
        assert!(!paint_shows(&art, &[], false));
        assert!(!paint_shows(&art, &stroke, true));
        assert!(paint_shows(&art, &stroke, false));
        art.painted = stroke.to_vec();
        assert!(!paint_shows(&art, &stroke, false));
        assert!(paint_shows(&art, &[], false));
        art.work = Some(Work::Not(String::new()));
        assert!(!paint_shows(&art, &[], false));
        art.work = Some(Work::Reading(Box::new(Reading::new(Painting::default(), true))));
        assert!(!paint_shows(&art, &[], false));
    }

    /// The first materials go first, and a run holds each bitmap once and no
    /// more than fits.
    #[test]
    fn materials_are_read_in_runs_that_fit() {
        let need = |material, bitmaps: &[u32]| Need {
            material,
            see_through: false,
            drawn: 3,
            bitmaps: bitmaps.iter().copied().map(TagId).collect(),
        };
        let needs = vec![need(4, &[1, 2]), need(2, &[2]), need(7, &[3]), need(1, &[1])];
        let runs = groups(needs, |_| GROUP / 2);
        let names: Vec<Vec<u16>> = runs.iter().map(|run| run.iter().map(|need| need.material).collect()).collect();
        assert_eq!(names, [vec![7, 1], vec![4, 2]]);
        assert_eq!(groups((0..30).map(|m| need(m, &[])).collect(), |_| 0).len(), 2);
        assert!(groups(Vec::new(), |_| 0).is_empty());
    }
}
