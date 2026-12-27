//! The open level's own surfaces for its picture in the browser
//! (docs/apps/studio-web/viewport-desk.md, "The level's art"): each
//! structure with its lightmap pages, then its base maps, a part a frame
//! while the World is on show. The picture of them is a sketch
//! (`scenario_edit::native_view::sketch`): it needs none of the game's
//! programs.
//!
//! ```text
//!  structures ─> pages ─> picture 1: grey, lit ─> base maps, small ─> picture 2
//!                                                 └─> as large as fit ─> picture 3
//! ```
//!
//! The page's memory does not grow, so each of the three has a share of it.
//! Pages and base maps that do not fit theirs are read smaller; a level
//! whose structures do not fit is left as its shape in grey, and says so.

use std::collections::{BTreeSet, HashMap};
use std::mem::take;
use std::sync::Arc;

use map::TagId;
use native_render::gpu::Image;
use native_render::load;
use native_render::world::LightmapKey;
use scenario_edit::native_view::LevelLights;
use scenario_edit::native_view::sketch::{Shape, bytes_within, image_within, side_that_fits};

use super::App;
use super::art_reads::{Got, READING, is_reading};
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
}

struct Reading {
    step: Step,
    shapes: Vec<Shape>,
    surface: Arc<Surface>,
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
}

impl Reading {
    fn new() -> Self {
        Self {
            step: Step::Structures,
            shapes: Vec::new(),
            surface: Arc::default(),
            pages: Vec::new(),
            page_side: 0,
            page_bytes: 0,
            headers: HashMap::new(),
            left: Vec::new(),
            images: HashMap::new(),
        }
    }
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
    /// What lights its objects, until they take it.
    floors: Option<LevelLights>,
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
}

impl Reading {
    fn step(&mut self, app: &App) -> Got<Came> {
        // A place is another level's when the level is.
        let place = |kind: &'static str, n: usize| (kind, app.level << 24 | n as u64);
        let disc = app.disc();
        match self.step {
            Step::Structures => {
                let index = self.shapes.len();
                let (count, shape) = disc.read(place("level art structure", index), || {
                    let (mut map, mut files) = app.shown_map()?.open_native()?;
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
                    let (mut map, _) = app.shown_map()?.open_native()?;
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
                    let mut files = app.shown_raw_files()?;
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
                self.start_pictures(SMALL);
                Ok(if self.headers.is_empty() { Came::Last } else { Came::Picture })
            }
            Step::Pictures(side) => {
                let size = |id: &TagId| self.headers.get(id).map_or(0, |header| bytes_within(header, side));
                let run = run_of(self.left.iter().rev().map(size)).min(self.left.len());
                let first = self.left.len() - run;
                let read = disc.read(place("level art pictures", (side as usize) << 13 | first), || {
                    let mut files = app.shown_raw_files()?;
                    let picture = |id: &TagId| Some((*id, image_within(self.headers.get(id)?, &mut files, side)?));
                    Ok(self.left[first..].iter().filter_map(picture).collect::<Vec<_>>())
                })?;
                self.left.truncate(first);
                self.images.extend(read);
                if !self.left.is_empty() {
                    return Ok(Came::More);
                }
                if side != SMALL {
                    return Ok(Came::Last);
                }
                self.start_pictures(side_that_fits(self.headers.values(), &PICTURE_SIDES, PICTURES));
                Ok(Came::Picture)
            }
        }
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
        let parts = |shape: &Shape| {
            let bsp = shape.bsp();
            shape.surface().into_iter().map(move |(owner, tris)| ((bsp, owner), tris)).collect::<Vec<_>>()
        };
        self.surface = Arc::new(self.shapes.iter().flat_map(parts).collect());
    }

    fn start_pictures(&mut self, side: u32) {
        self.left = self.headers.keys().copied().collect();
        self.left.sort_unstable_by_key(|id| id.0);
        self.step = Step::Pictures(side);
    }

    fn picture(&self) -> Art {
        let loads = self.shapes.iter().map(|shape| shape.plain_sketch(&self.images)).collect();
        Art { loads, surface: Arc::clone(&self.surface) }
    }

    /// The floors of `art`, or none when they take too much.
    fn floors(&self, art: &Art) -> LevelLights {
        let bytes = self.page_bytes + self.shapes.iter().map(Shape::bytes).sum::<usize>();
        if bytes > FLOORS { LevelLights::default() } else { LevelLights::of(&art.loads) }
    }
}

impl App {
    /// As much of the level's art as a frame has room for, and the picture to
    /// draw of it when there is a new one. Called in the frames that draw the
    /// level.
    pub(crate) fn read_level_art(&mut self) -> Option<Art> {
        let of = (self.level, self.session.world_rev());
        if self.level_art.of != of || self.level_art.work.is_none() {
            self.level_art = LevelArt { of, work: Some(Work::Reading(Box::new(Reading::new()))), floors: None };
        }
        let mut reading = match take(&mut self.level_art.work) {
            Some(Work::Reading(reading)) => reading,
            other => {
                self.level_art.work = other;
                return None;
            }
        };
        let (work, art) = match reading.step(self) {
            Ok(Came::More) => (Work::Reading(reading), None),
            Ok(Came::Picture) => {
                let art = reading.picture();
                // The first picture has no colours yet.
                if !matches!(reading.step, Step::Pictures(SMALL)) {
                    self.level_art.floors = Some(reading.floors(&art));
                }
                (Work::Reading(reading), Some(art))
            }
            Ok(Came::Last) => {
                let art = reading.picture();
                if reading.headers.is_empty() {
                    self.level_art.floors = Some(reading.floors(&art));
                }
                (Work::Done, Some(art))
            }
            Err(why) if is_reading(&why) => (Work::Reading(reading), None),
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

    pub(super) fn take_level_floors(&mut self) -> LevelLights {
        self.level_art.floors.take().unwrap_or_default()
    }

    /// Why the level's plain colours cannot be shown, when they cannot.
    pub(crate) fn level_art_off(&self) -> Option<String> {
        if !self.session.is_open() {
            return Some("Open a level first".to_owned());
        }
        match &self.level_art.work {
            Some(Work::Done) => None,
            Some(Work::Not(why)) => Some(format!("The level is shown in grey: {why}")),
            Some(Work::Reading(reading)) if matches!(reading.step, Step::Pictures(_)) => None,
            _ => Some("The level's surfaces are being read from the disc".to_owned()),
        }
    }
}
