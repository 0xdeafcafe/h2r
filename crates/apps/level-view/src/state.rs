//! What the clients asked for and what the draw loop says back: the only
//! state the socket's threads and the draw loop share. A newer value takes
//! the place of an older one that was not drawn yet.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use agent_proto::{RpcError, code};
use agent_proto_render::{CaptureReply, ViewParams, ViewRequest};
use level_objects::ground::{ROCK_CORNER, Rock, Sheet, Stands, StoodShape};
use level_objects::plants::{Built, Given};
use level_packs::water_authored::Doc;
use level_picture::dress::{Dome, Dressing};
use scenario_edit::BlockKind;
use scenario_edit::geometry::Marker;
use scenario_edit::native_view::sketch::View;
use level_mist::Shown;
use sky_edit::Veils;
use tags::decorators::Plant;

use crate::bodies::Moment;
use crate::wire::{
    AirParams, BODIES_OVER, BodiesParams, BspPicture, DressParams, Eye, EyesParams, GROUND_AT_ONCE,
    GroundParams, GroundRock, ImageParams, LevelLook, OpenParams, PLANT_BYTES, Pixels, PlaceParams, STAND_BYTES, StandParams,
    PlantsParams, ROCK_BYTES, State, Status, WaterParams,
};

/// The picture's size before a client gives one.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 720);

/// How long an upload waits for the frame before it, at the most.
const GIVES_WAY: Duration = Duration::from_millis(34);

/// The lens of a pose that names none, horizontal degrees across 4:3.
pub const DEFAULT_FOV: f32 = 70.0;

/// A camera as `render.view` gives it: radians, and the lens in horizontal
/// degrees across 4:3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

impl Pose {
    pub fn forward(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        [cy * cp, sy * cp, sp]
    }
}

/// The largest side of a `level.image`, the renderer's own limit.
const MAX_IMAGE: u32 = 8192;

/// A bitmap's image 0 as a client paints it.
#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    fn read(pixels: &Pixels) -> Result<Self, String> {
        let Pixels {
            width,
            height,
            file,
        } = pixels;
        if ![width, height].iter().all(|s| (1..=MAX_IMAGE).contains(*s)) {
            return Err(format!("an image of {width}x{height}"));
        }
        let rgba = std::fs::read(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        let want = *width as usize * *height as usize * 4;
        if rgba.len() != want {
            return Err(format!(
                "{} has {} bytes, and {width}x{height} pixels are {want}",
                file.display(),
                rgba.len()
            ));
        }
        Ok(Self {
            width: *width,
            height: *height,
            rgba,
        })
    }
}

/// The most corners of a ground's rock: far over what its caves have.
const MOST_ROCK: u64 = 3 << 20;

/// The rock in the file `given` names.
fn rock(given: &GroundRock) -> Result<Rock, String> {
    let file = &given.file;
    let said = |e: std::io::Error| format!("reading {}: {e}", file.display());
    let size = std::fs::metadata(file).map_err(said)?.len();
    let whole = 3 * ROCK_BYTES as u64;
    if size % whole != 0 || size / ROCK_BYTES as u64 > MOST_ROCK {
        return Err(format!(
            "{} has {size} bytes, and a triangle of rock is {whole}",
            file.display()
        ));
    }
    let bytes = std::fs::read(file).map_err(said)?;
    let corners: Vec<[f32; ROCK_CORNER]> = bytes
        .chunks_exact(ROCK_BYTES)
        .map(|b| {
            std::array::from_fn(|k| {
                f32::from_le_bytes([b[k * 4], b[k * 4 + 1], b[k * 4 + 2], b[k * 4 + 3]])
            })
        })
        .collect();
    if !corners.iter().flatten().all(|v| v.is_finite()) {
        return Err(format!("{} has a corner that is not finite", file.display()));
    }
    Ok(Rock { material: given.material.clone(), corners })
}

/// The corners in the file of a structure that stands.
fn corners(file: &Path) -> Result<Vec<[f32; 3]>, String> {
    let said = |e: std::io::Error| format!("reading {}: {e}", file.display());
    let size = std::fs::metadata(file).map_err(said)?.len();
    let whole = 3 * STAND_BYTES as u64;
    if size % whole != 0 || size / STAND_BYTES as u64 > MOST_ROCK {
        return Err(format!("{} has {size} bytes, and a triangle is {whole}", file.display()));
    }
    let bytes = std::fs::read(file).map_err(said)?;
    let corners: Vec<[f32; 3]> = bytes
        .chunks_exact(STAND_BYTES)
        .map(|b| std::array::from_fn(|k| f32::from_le_bytes([b[k * 4], b[k * 4 + 1], b[k * 4 + 2], b[k * 4 + 3]])))
        .collect();
    if !corners.iter().flatten().all(|v| v.is_finite()) {
        return Err(format!("{} has a corner that is not finite", file.display()));
    }
    Ok(corners)
}

/// The most plants of one set in a call: over what a level's cells hold.
const MOST_PLANTS: u64 = 1 << 20;

/// The plants in `file`.
fn plants(file: &Path) -> Result<Vec<Plant>, String> {
    let said = |e: std::io::Error| format!("reading {}: {e}", file.display());
    let size = std::fs::metadata(file).map_err(said)?.len();
    if size % PLANT_BYTES as u64 != 0 || size / PLANT_BYTES as u64 > MOST_PLANTS {
        return Err(format!(
            "{} has {size} bytes, and a plant is {PLANT_BYTES}",
            file.display()
        ));
    }
    let bytes = std::fs::read(file).map_err(said)?;
    bytes
        .chunks_exact(PLANT_BYTES)
        .enumerate()
        .map(|(i, b)| {
            let v: [f32; PLANT_BYTES / 4] = std::array::from_fn(|k| {
                f32::from_le_bytes([b[k * 4], b[k * 4 + 1], b[k * 4 + 2], b[k * 4 + 3]])
            });
            if !v.iter().all(|v| v.is_finite()) {
                return Err(format!("plant {i} of {} is not finite", file.display()));
            }
            let [x, y, z, up_x, up_y, up_z, turn, size, tint] = v;
            Ok(Plant {
                position: [x, y, z],
                up: [up_x, up_y, up_z],
                turn,
                size,
                tint,
                class: None,
                variant: None,
                // Only a build puts a plant in a cluster.
                cluster: 0,
                lit: None,
            })
        })
        .collect()
}

/// What the JSON in `file` says.
fn read_json<T: serde::de::DeserializeOwned>(file: &Path) -> Result<T, String> {
    let text = std::fs::read(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))
}

fn dressing(params: &DressParams) -> Result<Dressing, String> {
    let water = params.water.as_deref().map(read_json).transpose()?;
    let weather = params.weather.as_deref().map(read_json).transpose()?;
    let sky = params.sky.as_ref().map(Image::read).transpose()?;
    let dressing = Dressing {
        sky: sky.map(|Image { width, height, rgba }| Dome { width, height, rgba }),
        water: water.unwrap_or_default(),
        weather,
    };
    dressing.check()?;
    Ok(dressing)
}

/// The newest value of each thing asked for.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub serial: u64,
    /// The open that began this level: `serial`, or an earlier one when the
    /// opens since kept its picture (`OpenParams::keep`).
    pub base: u64,
    pub open: Option<OpenParams>,
    pub look: LevelLook,
    /// The placements of the level, once a client gave them.
    pub placements: Option<Arc<Vec<Marker>>>,
    /// What a run of the simulation has in it at this moment.
    pub bodies: Option<Arc<Moment>>,
    /// The level's bitmaps being painted, by tag.
    pub images: Arc<BTreeMap<u32, Arc<Image>>>,
    /// What the map wears over its own picture.
    pub dressing: Option<Arc<Dressing>>,
    /// The air and the mist over it.
    pub air: Option<Arc<Veils>>,
    /// Its mists as volumes.
    pub mist: Option<Arc<Shown>>,
    /// The styles and the shores of the level's own water, by its ID, and
    /// nothing else of a document.
    pub water: Arc<Doc>,
    /// The height sheet under the level, for a level that has one.
    pub ground: Option<Arc<Sheet>>,
    /// The rock beside it.
    pub rock: Option<Arc<Rock>>,
    /// The structures that stand on it and are not in its map, by the names
    /// of their shapes.
    pub stood: Arc<Vec<(String, Stands)>>,
    /// The plants laid on the level.
    pub plants: Arc<Given>,
    /// Those the level may have been built with, which it does not draw of
    /// its own.
    pub built: Arc<Built>,
    /// None draws from the level's opening camera.
    pub pose: Option<Pose>,
    /// The lenses it is seen through in place of the camera, left first.
    pub eyes: Vec<Eye>,
    pub size: (u32, u32),
    /// Moves on with each change to any of the above.
    pub rev: u64,
}

/// A `render.capture` waiting for its picture.
pub type Capture = mpsc::Sender<Result<CaptureReply, RpcError>>;

/// A separate camera and reply for each offscreen picture. A level can
/// reopen under the same name while the picture is queued or being drawn.
pub struct BspRequest {
    serial: u64,
    picture: BspPicture,
    reply: mpsc::Sender<Result<Vec<u8>, RpcError>>,
}

impl BspRequest {
    pub fn picture(&self) -> &BspPicture {
        &self.picture
    }

    pub fn answer(self, shared: &Shared, draw: impl FnOnce(&BspPicture) -> Result<Vec<u8>, String>) {
        let current = || {
            shared.is_current(self.serial).then_some(()).ok_or_else(|| {
                RpcError::new(code::UNAVAILABLE, "a newer level took its place")
            })
        };
        let result = current().and_then(|()| {
            let pixels = draw(&self.picture);
            current()?;
            pixels.map_err(|why| RpcError::new(code::UNAVAILABLE, why))
        });
        let _ = self.reply.send(result);
    }
}

struct Inner {
    wanted: Wanted,
    /// What `level.place` and `level.life` last gave, which
    /// `wanted.placements` is both of. No creatures are drawn before the
    /// level has its placements.
    placed: Option<Vec<Marker>>,
    life: Vec<Marker>,
    /// The blocks the run of `wanted.bodies` moves: their placements are not
    /// drawn beside it.
    hides: BTreeSet<BlockKind>,
    captures: Vec<Capture>,
    bsp_requests: VecDeque<BspRequest>,
    status: Status,
    /// When the open level was asked for.
    opened: Instant,
    /// Set by anything the loop must look at that is not in `wanted`.
    poked: bool,
    /// `level.spare` was asked for.
    spare: bool,
    /// Where the frame on show is seen from, when that is not `wanted.pose`.
    seen_from: Option<Pose>,
    /// How many frames whoever draws the level here has shown, once it draws
    /// more than the level ([`Shared::framed`]).
    frames: Option<u64>,
    end: bool,
}

/// The state shared by the threads.
pub struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                wanted: Wanted {
                    serial: 0,
                    base: 0,
                    open: None,
                    look: LevelLook::default(),
                    placements: None,
                    bodies: None,
                    images: Arc::default(),
                    dressing: None,
                    air: None,
                    mist: None,
                    ground: None,
                    water: Arc::default(),
                    rock: None,
                    stood: Arc::default(),
                    plants: Arc::default(),
                    built: Arc::default(),
                    pose: None,
                    eyes: Vec::new(),
                    size: DEFAULT_SIZE,
                    rev: 0,
                },
                placed: None,
                life: Vec::new(),
                hides: BTreeSet::new(),
                captures: Vec::new(),
                bsp_requests: VecDeque::new(),
                status: Status {
                    size: [DEFAULT_SIZE.0, DEFAULT_SIZE.1],
                    ..Status::default()
                },
                opened: Instant::now(),
                poked: false,
                spare: false,
                seen_from: None,
                frames: None,
                end: false,
            }),
            changed: Condvar::new(),
        }
    }
}

impl Inner {
    /// The placements and the creatures as one list, newly made: the draw
    /// loop goes by which list it is.
    fn lay(&mut self) {
        let (life, hides) = (&self.life, &self.hides);
        let both = |own: &Vec<Marker>| {
            let stands = own.iter().filter(|m| !hides.contains(&m.block));
            Arc::new(stands.chain(life).copied().collect())
        };
        self.wanted.placements = self.placed.as_ref().map(both);
        self.wanted.rev += 1;
    }

    /// Refuses `params` of an open that is not the level's.
    fn is_of(&self, serial: u64, what: &str) -> Result<(), RpcError> {
        if serial == self.wanted.serial {
            return Ok(());
        }
        Err(invalid(format!(
            "the {what} are of open {serial}, and open {} is the level",
            self.wanted.serial
        )))
    }
}

/// The markers `params` gives.
fn markers(params: &PlaceParams) -> Result<Vec<Marker>, RpcError> {
    let read = params.placements.iter().map(|p| p.marker());
    read.collect::<Result<_, _>>().map_err(invalid)
}

/// What woke the draw loop.
pub struct Woken {
    pub wanted: Wanted,
    pub captures: Vec<Capture>,
    pub bsp_request: Option<BspRequest>,
    pub end: bool,
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change<T>(&self, with: impl FnOnce(&mut Inner) -> T) -> T {
        let out = {
            let mut inner = self.lock();
            let out = with(&mut inner);
            inner.wanted.rev += 1;
            out
        };
        self.changed.notify_all();
        out
    }

    /// `level.open`: this level in place of any other. Its placements and
    /// its camera are its own until a client gives them. With `keep` it is
    /// the open level read again, and everything given for it stays.
    pub fn open(&self, params: OpenParams) -> Result<u64, RpcError> {
        if params.name.is_empty() {
            return Err(invalid("name is empty"));
        }
        let mut inner = self.lock();
        let Inner {
            wanted: w,
            status,
            placed,
            life,
            hides,
            ..
        } = &mut *inner;
        if params.keep {
            if w.open.as_ref().is_none_or(|open| open.name != params.name) {
                return Err(invalid(format!(
                    "{} is not the open level: open it without keep",
                    params.name
                )));
            }
            w.serial += 1;
            status.serial = w.serial;
            (status.state, status.reading) = (State::Opening, true);
            (status.stage, status.why) = (None, None);
        } else {
            w.serial += 1;
            w.base = w.serial;
            w.placements = None;
            *placed = None;
            life.clear();
            hides.clear();
            w.bodies = None;
            w.images = Arc::default();
            (w.dressing, w.air, w.mist) = (None, None, None);
            (w.ground, w.rock) = (None, None);
            w.water = Arc::default();
            w.stood = Arc::default();
            w.plants = Arc::default();
            w.built = Arc::default();
            w.pose = None;
            w.eyes = Vec::new();
            *status = Status {
                serial: w.serial,
                name: Some(params.name.clone()),
                state: State::Opening,
                reading: true,
                size: [w.size.0, w.size.1],
                ..Status::default()
            };
        }
        w.open = Some(params);
        w.rev += 1;
        let serial = w.serial;
        inner.opened = Instant::now();
        inner.seen_from = None;
        drop(inner);
        self.changed.notify_all();
        Ok(serial)
    }

    pub fn look(&self, look: LevelLook) -> Result<(), RpcError> {
        look.check().map_err(invalid)?;
        self.change(|inner| inner.wanted.look = look);
        Ok(())
    }

    /// `level.image`: refused, as the placements are, for another open.
    pub fn image(&self, params: &ImageParams) -> Result<(), RpcError> {
        let image = params
            .pixels
            .as_ref()
            .map(Image::read)
            .transpose()
            .map_err(invalid)?;
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the image is of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        let images = Arc::make_mut(&mut inner.wanted.images);
        match image {
            Some(image) => images.insert(params.tag, Arc::new(image)),
            None => images.remove(&params.tag),
        };
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(())
    }

    /// `level.dress`: refused, as the placements are, for another open.
    pub fn dress(&self, params: &DressParams) -> Result<(), RpcError> {
        let dressing = dressing(params).map_err(invalid)?;
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the dressing is of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        inner.wanted.dressing = (!dressing.is_empty()).then(|| Arc::new(dressing));
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(())
    }

    /// `level.air`: refused, as the placements are, for another open.
    pub fn air(&self, params: AirParams) -> Result<(), RpcError> {
        params.air.as_ref().map_or(Ok(()), Veils::check).map_err(invalid)?;
        if let Some(why) = params.mist.as_ref().and_then(Shown::problem) {
            return Err(invalid(format!("the mist: {why}")));
        }
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the air is of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        inner.wanted.air = params.air.map(Arc::new);
        inner.wanted.mist = params.mist.map(Arc::new);
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(())
    }

    /// `level.water`: refused, as the placements are, for another open.
    pub fn water(&self, params: WaterParams) -> Result<(), RpcError> {
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the water is of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        let doc = Doc { styles: params.styles, shores: params.shores, ..Doc::default() };
        doc.check().map_err(invalid)?;
        inner.wanted.water = Arc::new(doc);
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(())
    }

    /// `level.ground`: refused, as the placements are, for another open.
    /// Returns how many blocks the ground has here.
    pub fn ground(&self, params: &GroundParams) -> Result<usize, RpcError> {
        if params.blocks.len() > GROUND_AT_ONCE {
            return Err(invalid(format!(
                "{} blocks in one call: {GROUND_AT_ONCE} at most",
                params.blocks.len()
            )));
        }
        let blocks = params
            .blocks
            .iter()
            .map(|one| crate::ground::block(&params.materials, one))
            .collect::<Result<Vec<_>, _>>()
            .map_err(invalid)?;
        let beside = params.rock.as_ref().map(rock).transpose().map_err(invalid)?;
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the ground is of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        let mut sheet = Sheet::clone(&inner.wanted.ground.take().unwrap_or_default());
        sheet.extend(blocks.into_iter().map(|b| (b.grid.at, Arc::new(b))));
        let has: BTreeSet<[i32; 2]> = params.cells.iter().copied().collect();
        sheet.retain(|at, _| has.contains(at));
        let count = sheet.len();
        inner.wanted.ground = (count > 0).then(|| Arc::new(sheet));
        inner.wanted.rock = beside.map(Arc::new);
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `level.stand`: refused, as the placements are, for another open.
    /// Returns how many stand here.
    pub fn stand(&self, params: &StandParams) -> Result<usize, RpcError> {
        if !params.pieces.iter().all(|p| p.at.iter().chain([&p.yaw]).all(|v| v.is_finite())) {
            return Err(invalid("a structure's place is not finite"));
        }
        let mut shapes: BTreeMap<&str, Arc<StoodShape>> = BTreeMap::new();
        for piece in &params.pieces {
            if let Some(file) = &piece.file {
                shapes.insert(&piece.shape, Arc::new(StoodShape::new(&corners(file).map_err(invalid)?)));
            }
        }
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the structures are of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        let had = Arc::clone(&inner.wanted.stood);
        for (name, s) in had.iter() {
            shapes.entry(name).or_insert_with(|| Arc::clone(&s.shape));
        }
        let stood = params.pieces.iter().map(|p| {
            let shape = shapes.get(&*p.shape).ok_or_else(|| format!("no call gave the shape {}", p.shape))?;
            Ok((p.shape.clone(), Stands { shape: Arc::clone(shape), at: p.at, yaw: p.yaw }))
        });
        let stood = stood.collect::<Result<Vec<_>, String>>().map_err(invalid)?;
        let count = stood.len();
        inner.wanted.stood = Arc::new(stood);
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `level.plants`: refused, as the placements are, for another open.
    /// Returns how many plants are laid here.
    pub fn plants(&self, params: &PlantsParams) -> Result<usize, RpcError> {
        let sets = params
            .sets
            .iter()
            .map(|set| {
                if set.held && set.built {
                    return Err(format!(
                        "the plants of {} are of a stroke, and no map was built with them",
                        set.tag
                    ));
                }
                Ok((set, set.file.as_deref().map(plants).transpose()?))
            })
            .collect::<Result<Vec<_>, String>>()
            .map_err(invalid)?;
        let mut inner = self.lock();
        if params.serial != inner.wanted.serial {
            return Err(invalid(format!(
                "the plants are of open {}, and open {} is the level",
                params.serial, inner.wanted.serial
            )));
        }
        let wanted = &mut inner.wanted;
        let laid = Arc::make_mut(&mut wanted.plants);
        for (set, plants) in sets {
            let plants = plants.filter(|p| !p.is_empty()).map(Arc::new);
            if set.built {
                let built = Arc::make_mut(&mut wanted.built);
                match plants {
                    Some(plants) => built.insert(set.tag.clone(), plants),
                    None => built.remove(&set.tag),
                };
                continue;
            }
            let key = (set.tag.clone(), set.held);
            match plants {
                Some(plants) => laid.insert(key, plants),
                None => laid.remove(&key),
            };
        }
        let count = laid.values().map(|p| p.len()).sum();
        inner.wanted.rev += 1;
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `level.place`: refused for a level that is not the open one, whose
    /// blocks are another map's.
    pub fn place(&self, params: PlaceParams) -> Result<usize, RpcError> {
        let markers = markers(&params)?;
        let count = markers.len();
        let mut inner = self.lock();
        inner.is_of(params.serial, "placements")?;
        inner.placed = Some(markers);
        inner.lay();
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `level.life`: the creatures, in place of the ones before. Refused, as
    /// the placements are, for another open.
    pub fn life(&self, params: &PlaceParams) -> Result<usize, RpcError> {
        let markers = markers(params)?;
        let count = markers.len();
        let mut inner = self.lock();
        inner.is_of(params.serial, "creatures")?;
        inner.life = markers;
        inner.lay();
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `level.bodies`: the run's moment, in place of the one before. Refused,
    /// as the placements are, for another open.
    pub fn bodies(&self, params: BodiesParams) -> Result<usize, RpcError> {
        let block = |name: &String| BlockKind::from_name(name).ok_or_else(|| invalid(format!("no placement block is named {name}")));
        let hides = params.hides.iter().map(block).collect::<Result<BTreeSet<_>, _>>()?;
        for b in &params.bodies {
            if !b.at.iter().chain(b.nodes.iter().flatten()).all(|v| v.is_finite()) {
                return Err(invalid(format!("body {}: its place is not finite", b.id)));
            }
        }
        let count = params.bodies.len();
        let mut inner = self.lock();
        inner.is_of(params.serial, "bodies")?;
        let moment = Moment { over: Duration::from_millis(params.over_ms.min(BODIES_OVER).into()), bodies: params.bodies };
        inner.wanted.bodies = (count > 0 || !hides.is_empty()).then(|| Arc::new(moment));
        if inner.hides != hides {
            // The placements are laid anew only when others are drawn.
            inner.hides = hides;
            inner.lay();
        } else {
            inner.wanted.rev += 1;
        }
        drop(inner);
        self.changed.notify_all();
        Ok(count)
    }

    /// `render.view`: a pose, or the level's opening camera again. A pose
    /// with no lens keeps the last one's.
    pub fn view(&self, params: &ViewParams) -> Result<(), RpcError> {
        let request = params.check().map_err(invalid)?;
        self.change(|inner| {
            inner.wanted.pose = match request {
                ViewRequest::Reset => None,
                ViewRequest::Pose {
                    eye,
                    yaw,
                    pitch,
                    fov,
                } => {
                    let fov = fov
                        .or(inner.wanted.pose.map(|p| p.fov))
                        .unwrap_or(DEFAULT_FOV);
                    Some(Pose {
                        eye,
                        yaw,
                        pitch,
                        fov,
                    })
                }
            };
        });
        Ok(())
    }

    /// `level.eyes`: two eyes, one, or the camera again.
    pub fn eyes(&self, params: EyesParams) -> Result<(), RpcError> {
        if params.eyes.len() > 2 {
            return Err(invalid(format!("{} eyes: a headset has two", params.eyes.len())));
        }
        if let Some((n, why)) = params.eyes.iter().enumerate().find_map(|(n, e)| Some((n, e.problem()?))) {
            return Err(invalid(format!("eye {n} has {why}")));
        }
        self.change(|inner| inner.wanted.eyes = params.eyes);
        Ok(())
    }

    pub fn resize(&self, size: (u32, u32)) {
        self.change(|inner| {
            inner.wanted.size = size;
            inner.status.size = [size.0, size.1];
        });
    }

    /// `render.capture`: answered by the draw loop once the picture has
    /// settled.
    pub fn capture(&self) -> Result<mpsc::Receiver<Result<CaptureReply, RpcError>>, RpcError> {
        let (tx, rx) = mpsc::channel();
        {
            let mut inner = self.lock();
            match inner.status.state {
                State::Empty => return Err(RpcError::new(code::UNAVAILABLE, "no level is open")),
                State::Failed => {
                    let why = inner.status.why.clone().unwrap_or_default();
                    return Err(RpcError::new(
                        code::UNAVAILABLE,
                        format!("the level did not open: {why}"),
                    ));
                }
                State::Opening | State::Ready => inner.captures.push(tx),
            }
        }
        self.changed.notify_all();
        Ok(rx)
    }

    /// Ask for one offscreen picture without changing the live view or
    /// scheduling a new live frame. Never cache a sketch or a failed reload.
    pub fn bsp_picture(
        &self,
        picture: BspPicture,
    ) -> Result<mpsc::Receiver<Result<Vec<u8>, RpcError>>, RpcError> {
        picture.check().map_err(invalid)?;
        let (reply, rx) = mpsc::channel();
        let mut inner = self.lock();
        if inner.end {
            return Err(RpcError::new(code::SHUTDOWN, "level-view is closing"));
        }
        let status = &inner.status;
        if status.name.as_deref() != Some(picture.name.as_str())
            || status.state != State::Ready
            || status.reading
            || status.shown != Some(status.serial)
            || status.whole_ms.is_none()
        {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "the requested level is not ready",
            ));
        }
        let serial = status.serial;
        inner.bsp_requests.push_back(BspRequest {
            serial,
            picture,
            reply,
        });
        drop(inner);
        self.changed.notify_all();
        Ok(rx)
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    /// Where the client looks from, once it said.
    pub fn view_from(&self) -> Option<View> {
        let inner = self.lock();
        inner.seen_from.or(inner.wanted.pose).map(|pose| View {
            eye: pose.eye,
            forward: pose.forward(),
        })
    }

    /// The newest of everything, without a wait.
    pub fn wanted(&self) -> Wanted {
        self.lock().wanted.clone()
    }

    /// A single structure's picture that somebody waits for.
    pub fn take_bsp(&self) -> Option<BspRequest> {
        self.lock().bsp_requests.pop_front()
    }

    /// Whoever draws the level here begins another frame of its own, with the
    /// level in it as it is from `pose`. The readers put what is seen from
    /// there first, and leave the frame time for what they upload
    /// ([`Shared::give_way`]).
    pub fn framed(&self, pose: Option<Pose>) {
        {
            let mut inner = self.lock();
            inner.seen_from = pose;
            inner.frames = Some(inner.frames.unwrap_or(0) + 1);
        }
        self.changed.notify_all();
    }

    /// A reader has uploaded something: the next upload waits for the frame
    /// after this one, or until [`GIVES_WAY`] when none comes. In a process
    /// that draws the level alone nothing waits.
    pub fn give_way(&self) {
        let until = Instant::now() + GIVES_WAY;
        let mut inner = self.lock();
        let Some(from) = inner.frames else { return };
        while inner.frames == Some(from) && !inner.end {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            inner = self.changed.wait_timeout(inner, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// How long ago the open level was asked for.
    pub fn opening_for(&self) -> Duration {
        self.lock().opened.elapsed()
    }

    /// The draw loop's word on open `serial`, dropped when a newer open
    /// took its place.
    pub fn say(&self, serial: u64, with: impl FnOnce(&mut Status)) {
        let mut inner = self.lock();
        if inner.status.serial == serial {
            with(&mut inner.status);
        }
    }

    /// Whether open `serial` is still the one wanted.
    pub fn is_current(&self, serial: u64) -> bool {
        self.lock().wanted.serial == serial
    }

    /// Wakes the draw loop: a picture opened or a level finished reading.
    pub fn poke(&self) {
        self.lock().poked = true;
        self.changed.notify_all();
    }

    /// `level.spare`.
    pub fn spare(&self) {
        let mut inner = self.lock();
        (inner.spare, inner.poked) = (true, true);
        drop(inner);
        self.changed.notify_all();
    }

    /// Whether `level.spare` was asked for since the last time.
    pub fn take_spare(&self) -> bool {
        std::mem::take(&mut self.lock().spare)
    }

    /// Ends the draw loop.
    pub fn end(&self) {
        let mut inner = self.lock();
        inner.end = true;
        inner.bsp_requests.clear();
        drop(inner);
        self.changed.notify_all();
    }

    /// The draw loop's wait: until something past `rev` is wanted, a
    /// capture or a poke comes, or `until`.
    pub fn wait(&self, rev: u64, until: Option<Instant>) -> Woken {
        let mut inner = self.lock();
        loop {
            let left = until.map(|t| t.saturating_duration_since(Instant::now()));
            if inner.end
                || inner.poked
                || inner.wanted.rev != rev
                || !inner.captures.is_empty()
                || !inner.bsp_requests.is_empty()
                || left == Some(Duration::ZERO)
            {
                inner.poked = false;
                return Woken {
                    wanted: inner.wanted.clone(),
                    captures: std::mem::take(&mut inner.captures),
                    bsp_request: inner.bsp_requests.pop_front(),
                    end: inner.end,
                };
            }
            inner = match left {
                Some(left) => {
                    self.changed
                        .wait_timeout(inner, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
                None => self.changed.wait(inner).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::GroundBlock;
    use level_packs::water_authored::Shore;

    fn open(name: &str) -> OpenParams {
        OpenParams {
            name: name.into(),
            map: "x.map".into(),
            region: None,
            store: None,
            shared: None,
            discs: Vec::new(),
            bakes: None,
            data: None,
            custom: false,
            objects: Vec::new(),
            keep: false,
        }
    }

    fn picture(bsp: usize) -> BspPicture {
        BspPicture {
            name: "first".into(),
            bsp,
            eye: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            overhead: None,
        }
    }

    fn ready(shared: &Shared) {
        let serial = shared.open(open("first")).unwrap();
        shared.say(serial, |s| {
            s.state = State::Ready;
            s.shown = Some(serial);
            s.reading = false;
            s.whole_ms = Some(25);
        });
    }

    #[test]
    fn bsp_picture_needs_the_whole_named_level() {
        let s = Shared::default();
        let serial = s.open(open("first")).unwrap();
        assert_eq!(s.bsp_picture(picture(0)).unwrap_err().code, code::UNAVAILABLE);
        s.say(serial, |status| {
            status.state = State::Ready;
            status.shown = Some(serial);
            status.reading = false;
        });
        assert!(s.bsp_picture(picture(0)).is_err(), "only a sketch");
        s.say(serial, |status| status.whole_ms = Some(20));
        let mut wrong = picture(0);
        wrong.name = "other".into();
        assert!(s.bsp_picture(wrong).is_err());
        let mut bad = picture(0);
        bad.eye[0] = f32::NAN;
        assert_eq!(s.bsp_picture(bad).unwrap_err().code, code::INVALID_PARAMS);
    }

    #[test]
    fn bsp_picture_takes_one_per_wake_and_leaves_the_live_view_alone() {
        let s = Shared::default();
        ready(&s);
        let before = s.wait(0, None).wanted;
        let first = s.bsp_picture(picture(2)).unwrap();
        let second = s.bsp_picture(picture(3)).unwrap();
        for (index, rx) in [(2, first), (3, second)] {
            let wake = s.wait(before.rev, Some(Instant::now()));
            assert_eq!(wake.wanted.rev, before.rev);
            assert_eq!(wake.wanted.pose, before.pose);
            assert_eq!(wake.wanted.size, before.size);
            assert!(wake.captures.is_empty());
            wake.bsp_request.unwrap().answer(&s, |request| {
                assert_eq!(*request, picture(index));
                Ok(vec![index as u8])
            });
            assert_eq!(rx.try_recv().unwrap().unwrap(), [index as u8]);
        }
        assert!(s.wait(before.rev, Some(Instant::now())).bsp_request.is_none());
    }

    #[test]
    fn bsp_picture_rejects_reopens_during_or_before_draw() {
        let s = Shared::default();
        ready(&s);
        let drawing = s.bsp_picture(picture(0)).unwrap();
        let queued = s.bsp_picture(picture(1)).unwrap();
        s.wait(0, None).bsp_request.unwrap().answer(&s, |_| {
            ready(&s);
            Ok(vec![255])
        });
        s.wait(0, None).bsp_request.unwrap().answer(&s, |_| panic!("stale"));
        for rx in [drawing, queued] {
            assert_eq!(rx.try_recv().unwrap().unwrap_err().code, code::UNAVAILABLE);
        }
    }

    #[test]
    fn a_spare_that_was_asked_for_is_taken_once() {
        let s = Shared::default();
        assert!(!s.take_spare());
        s.spare();
        assert!(s.take_spare() && !s.take_spare());
    }

    #[test]
    fn a_headsets_eyes_are_looked_through_until_there_are_none() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let eye = |x| Eye { at: [x, 0.0, 1.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], lens: [-1.2, 0.9, 1.0, -1.1] };
        s.eyes(EyesParams { eyes: vec![eye(0.0), eye(0.02)] }).unwrap();
        assert_eq!(s.wait(0, None).wanted.eyes.len(), 2);
        for bad in [
            vec![eye(0.0); 3],
            vec![Eye { lens: [0.5, 0.5, 1.0, -1.0], ..eye(0.0) }],
            vec![Eye { up: [2.0, 0.0, 0.0], ..eye(0.0) }],
            vec![Eye { at: [f32::NAN, 0.0, 0.0], ..eye(0.0) }],
        ] {
            assert!(s.eyes(EyesParams { eyes: bad }).is_err());
        }
        assert_eq!(s.wait(0, None).wanted.eyes.len(), 2, "a refused call changes nothing");
        s.open(OpenParams { keep: true, ..open("first") }).unwrap();
        assert_eq!(s.wait(0, None).wanted.eyes.len(), 2);
        s.eyes(EyesParams::default()).unwrap();
        assert!(s.wait(0, None).wanted.eyes.is_empty());
        s.eyes(EyesParams { eyes: vec![eye(0.0)] }).unwrap();
        s.open(open("second")).unwrap();
        assert!(s.wait(0, None).wanted.eyes.is_empty(), "another level is not looked at from there");
    }

    /// The open level's edited copy keeps all that was given for it, and
    /// only its own.
    #[test]
    fn a_level_read_again_keeps_its_camera_placements_and_images() {
        let s = Shared::default();
        let again = |name| OpenParams {
            keep: true,
            ..open(name)
        };
        assert!(s.open(again("first")).is_err(), "no level is open");
        s.open(open("first")).unwrap();
        s.view(&ViewParams {
            eye: Some([1.0; 3]),
            yaw: Some(0.0),
            pitch: Some(0.0),
            fov: Some(60.0),
            reset: false,
        })
        .unwrap();
        s.place(PlaceParams {
            serial: 1,
            placements: Vec::new(),
        })
        .unwrap();
        let file =
            std::env::temp_dir().join(format!("level-view-image-{}.rgba", std::process::id()));
        std::fs::write(&file, [7; 8]).unwrap();
        let image = |serial, width, file: Option<&std::path::Path>| ImageParams {
            serial,
            tag: 9,
            pixels: file.map(|file| Pixels {
                width,
                height: 1,
                file: file.to_owned(),
            }),
        };
        assert!(s.image(&image(1, 3, Some(&file))).is_err(), "12 bytes");
        assert!(s.image(&image(1, 0, Some(&file))).is_err());
        s.image(&image(1, 2, Some(&file))).unwrap();
        std::fs::remove_file(&file).unwrap();
        s.say(1, |st| {
            st.state = State::Ready;
            st.frames = 4;
        });

        assert!(s.open(again("second")).is_err(), "another level's name");
        assert_eq!(s.open(again("first")), Ok(2));
        let w = s.wait(0, None).wanted;
        assert_eq!((w.serial, w.base), (2, 1));
        assert!(w.pose.is_some() && w.placements.is_some());
        assert_eq!(w.images[&9].rgba, [7; 8]);
        let st = s.status();
        assert_eq!((st.serial, st.state, st.frames), (2, State::Opening, 4));
        assert!(s.image(&image(1, 2, None)).is_err(), "of the open before");
        s.image(&image(2, 2, None)).unwrap();
        assert!(s.wait(0, None).wanted.images.is_empty());

        assert_eq!(s.open(open("first")), Ok(3));
        let w = s.wait(0, None).wanted;
        assert_eq!((w.base, w.pose, w.placements.is_none()), (3, None, true));
    }

    /// A stroke in hand is beside what is laid, and both stay with the
    /// level until another opens.
    #[test]
    fn a_levels_plants_come_a_set_at_a_time() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let file =
            std::env::temp_dir().join(format!("level-view-plants-{}.f32", std::process::id()));
        let row = |x: f32| [x, 2.0, 3.0, 0.0, 0.0, 1.0, 0.5, 0.25, 0.75];
        let write = |rows: &[[f32; 9]]| {
            let bytes: Vec<u8> = rows
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            std::fs::write(&file, bytes).unwrap();
        };
        let set = |serial, tag: &str, held, there: bool| PlantsParams {
            serial,
            sets: vec![crate::wire::PlantSet {
                tag: tag.into(),
                held,
                built: false,
                file: there.then(|| file.clone()),
            }],
        };
        write(&[row(1.0), row(4.0)]);
        assert_eq!(s.plants(&set(1, "reeds", false, true)), Ok(2));
        write(&[row(9.0)]);
        assert_eq!(s.plants(&set(1, "reeds", true, true)), Ok(3));
        let laid = s.wait(0, None).wanted.plants;
        let first = laid[&("reeds".to_owned(), false)][0];
        assert_eq!(
            (first.position, first.up),
            ([1.0, 2.0, 3.0], [0.0, 0.0, 1.0])
        );
        assert_eq!((first.turn, first.size, first.tint), (0.5, 0.25, 0.75));
        assert_eq!(laid[&("reeds".to_owned(), true)][0].position[0], 9.0);

        // The stroke ends; the other lists are the ones they were.
        assert_eq!(s.plants(&set(1, "reeds", true, false)), Ok(2));
        let after = s.wait(0, None).wanted.plants;
        let key = ("reeds".to_owned(), false);
        assert!(after.len() == 1 && Arc::ptr_eq(&laid[&key], &after[&key]));

        // What the document opened with is not laid, and is a list by itself.
        let mut built = set(1, "reeds", false, true);
        built.sets[0].built = true;
        assert_eq!(s.plants(&built), Ok(2), "as many are laid as before");
        let had = s.wait(0, None).wanted;
        assert_eq!(had.built["reeds"][0].position[0], 9.0);
        assert_eq!(had.plants, after);
        built.sets[0].held = true;
        assert!(s.plants(&built).is_err(), "no map was built with a stroke");

        write(&[row(f32::NAN)]);
        assert!(s.plants(&set(1, "reeds", false, true)).is_err());
        std::fs::write(&file, [0; 35]).unwrap();
        assert!(s.plants(&set(1, "reeds", false, true)).is_err());
        assert!(s.plants(&set(7, "reeds", false, false)).is_err());
        std::fs::remove_file(&file).unwrap();
        assert!(s.plants(&set(1, "reeds", false, true)).is_err(), "no file");
        assert_eq!(
            s.wait(0, None).wanted.plants,
            after,
            "refused, nothing changes"
        );

        s.open(OpenParams {
            keep: true,
            ..open("first")
        })
        .unwrap();
        let kept = s.wait(0, None).wanted;
        assert_eq!((kept.plants.len(), kept.built.len()), (1, 1));
        s.open(open("second")).unwrap();
        let other = s.wait(0, None).wanted;
        assert!(other.plants.is_empty() && other.built.is_empty());
    }

    /// The sky's picture and the water come as files, whole or not at all.
    #[test]
    fn a_level_wears_what_it_is_given_until_another_opens() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let dir = std::env::temp_dir();
        let own = |what: &str| dir.join(format!("level-view-dress-{}.{what}", std::process::id()));
        let (sky, water) = (own("rgba"), own("json"));
        std::fs::write(&sky, [9; 8]).unwrap();
        let pool = |corner| {
            format!(
                r#"[{{"colour":[0.1,0.2,0.3],"clarity":2,"ripples":0.5,"shine":0.02,"corners":[[0,0,1,2,0]],"triangles":[[0,0,{corner}]]}}]"#
            )
        };
        let params = |serial, height| DressParams {
            serial,
            sky: Some(Pixels {
                width: 2,
                height,
                file: sky.clone(),
            }),
            water: Some(water.clone()),
            weather: None,
        };
        std::fs::write(&water, pool(1)).unwrap();
        assert!(
            s.dress(&params(1, 1)).is_err(),
            "a corner that is not there"
        );
        std::fs::write(&water, pool(0)).unwrap();
        assert!(s.dress(&params(1, 2)).is_err(), "a square sky");
        assert!(s.dress(&params(2, 1)).is_err(), "another open");
        s.dress(&params(1, 1)).unwrap();
        let worn = s.wait(0, None).wanted.dressing.unwrap();
        assert_eq!((worn.sky.as_ref().unwrap().width, worn.water.len()), (2, 1));
        std::fs::remove_file(&sky).unwrap();
        std::fs::remove_file(&water).unwrap();

        s.open(OpenParams {
            keep: true,
            ..open("first")
        })
        .unwrap();
        assert!(
            s.wait(0, None).wanted.dressing.is_some(),
            "its edited copy wears it too"
        );
        s.dress(&DressParams {
            serial: 2,
            ..Default::default()
        })
        .unwrap();
        assert!(s.wait(0, None).wanted.dressing.is_none());
    }

    #[test]
    fn a_level_has_the_air_it_is_given_until_another_opens() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let mist = sky_edit::Plane::over(0.0);
        let air = |serial| AirParams {
            serial,
            air: Some(Veils { mists: vec![mist.veil()], ..Veils::default() }),
            mist: Some(Shown { fog: Default::default(), hour: 9.0 }),
        };
        assert!(s.air(air(2)).is_err(), "another open");
        s.air(air(1)).unwrap();
        assert_eq!(s.wait(0, None).wanted.air.unwrap().mists.len(), 1);
        assert_eq!(s.wait(0, None).wanted.mist.unwrap().hour, 9.0);
        let unread = Shown { fog: Default::default(), hour: f32::INFINITY };
        assert!(s.air(AirParams { mist: Some(unread), ..air(1) }).is_err());
        s.open(OpenParams { keep: true, ..open("first") }).unwrap();
        assert!(s.wait(0, None).wanted.air.is_some(), "its edited copy has it too");
        s.air(AirParams { serial: 2, air: None, mist: None }).unwrap();
        let wanted = s.wait(0, None).wanted;
        assert!(wanted.air.is_none() && wanted.mist.is_none());
    }

    #[test]
    fn a_level_has_the_water_styles_it_is_given_until_another_opens() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let params = |serial, style: &str| WaterParams {
            serial,
            styles: BTreeMap::from([("bsp:0000002a:0".to_owned(), style.to_owned())]),
            shores: BTreeMap::from([("bsp:0000002a:0".to_owned(), Shore { foam: 0.25, ..Shore::default() })]),
        };
        assert!(s.water(params(2, "halo1")).is_err(), "another open");
        s.water(params(1, "halo1")).unwrap();
        s.water(params(1, "halo3")).unwrap();
        s.open(OpenParams { keep: true, ..open("first") }).unwrap();
        let wanted = s.wait(0, None).wanted;
        assert_eq!(wanted.water.styles["bsp:0000002a:0"], "halo3", "its edited copy has them too");
        assert_eq!(wanted.water.shores["bsp:0000002a:0"].foam, 0.25);
        let mut wrong = params(1, "halo3");
        wrong.shores.values_mut().for_each(|shore| shore.foam = 7.0);
        assert!(s.water(wrong).is_err(), "more foam than there is");
        s.open(open("second")).unwrap();
        assert!(s.wait(0, None).wanted.water.styles.is_empty());
    }

    /// A stroke sends the blocks it changed, and a block that is gone goes by
    /// not being named.
    #[test]
    fn a_ground_grows_by_the_blocks_it_is_sent_and_ends_with_its_level() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let block = |x: i32, z0| GroundBlock {
            at: [x, 0],
            z0,
            heights: agent_proto::hot::encode_base64(&[0; 65 * 65 * 2]),
            holes: None,
            weights: None,
        };
        let params = |serial, blocks: &[GroundBlock], cells: &[i32]| GroundParams {
            serial,
            materials: vec!["dev".into()],
            blocks: blocks.to_vec(),
            cells: cells.iter().map(|x| [*x, 0]).collect(),
            rock: None,
            stood: Arc::default(),
        };
        assert!(s.ground(&params(2, &[], &[])).is_err(), "another open");
        let many: Vec<_> = (0..17).map(|x| block(x, 0)).collect();
        assert!(s.ground(&params(1, &many, &[0])).is_err(), "too many");
        let two = [block(0, 0), block(1, 0)];
        assert_eq!(s.ground(&params(1, &two, &[0, 1, 2])), Ok(2));
        let first = s.wait(0, None).wanted.ground.unwrap();
        assert_eq!(s.ground(&params(1, &[block(1, 512)], &[0, 1, 2])), Ok(2));
        let next = s.wait(0, None).wanted.ground.unwrap();
        assert!(Arc::ptr_eq(&first[&[0, 0]], &next[&[0, 0]]));
        assert_eq!(next[&[1, 0]].grid.z(0, 0), 1.0);
        assert_eq!(s.ground(&params(1, &[], &[1])), Ok(1));

        s.open(OpenParams {
            keep: true,
            ..open("first")
        })
        .unwrap();
        let ground = || s.wait(0, None).wanted.ground;
        assert!(ground().is_some(), "its edited copy lies on it too");
        assert_eq!(s.ground(&params(2, &[], &[])), Ok(0));
        assert!(ground().is_none());
        s.ground(&params(2, &two, &[0, 1])).unwrap();
        s.open(open("second")).unwrap();
        assert!(ground().is_none());
    }

    /// The rock of a cave comes as a file, whole or not at all, and goes
    /// with the first call that names none.
    #[test]
    fn the_rock_beside_a_ground_comes_as_a_file() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let file = std::env::temp_dir().join(format!("level-view-rock-{}.f32", std::process::id()));
        let with = |rock| GroundParams { serial: 1, cells: vec![[0, 0]], rock, ..Default::default() };
        let den = || Some(GroundRock { material: "dev".into(), file: file.clone() });
        let bytes = |corners: usize, v: f32| v.to_le_bytes().repeat(corners * ROCK_CORNER);
        for bad in [bytes(2, 1.0), bytes(3, f32::NAN)] {
            std::fs::write(&file, bad).unwrap();
            assert!(s.ground(&with(den())).is_err());
        }
        std::fs::write(&file, bytes(3, 1.0)).unwrap();
        s.ground(&with(den())).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(s.wait(0, None).wanted.rock.unwrap().corners.len(), 3);
        s.ground(&with(None)).unwrap();
        assert!(s.wait(0, None).wanted.rock.is_none());
    }

    #[test]
    fn a_newer_open_replaces_the_one_before_with_its_camera_and_placements() {
        let s = Shared::default();
        assert_eq!(s.open(open("first")), Ok(1));
        s.view(&ViewParams {
            eye: Some([1.0; 3]),
            yaw: Some(0.0),
            pitch: Some(0.0),
            fov: Some(60.0),
            reset: false,
        })
        .unwrap();
        s.place(PlaceParams {
            serial: 1,
            placements: Vec::new(),
        })
        .unwrap();
        assert_eq!(s.open(open("second")), Ok(2));
        let w = s.wait(0, None).wanted;
        assert_eq!((w.serial, w.pose, w.placements.is_none()), (2, None, true));
        assert_eq!(w.open.unwrap().name, "second");
        assert!(
            s.place(PlaceParams {
                serial: 1,
                placements: Vec::new()
            })
            .is_err(),
            "the first level's placements are refused"
        );
        // The first read's word comes late and is dropped.
        s.say(1, |st| st.state = State::Failed);
        assert_eq!(s.status().state, State::Opening);
        assert!(s.is_current(2) && !s.is_current(1));
    }

    #[test]
    fn creatures_are_drawn_beside_the_placements() {
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let some = |block: &str, xs: &[f32]| PlaceParams {
            serial: 1,
            placements: xs
                .iter()
                .enumerate()
                .map(|(index, x)| super::super::wire::Placement {
                    block: block.into(),
                    index,
                    position: [*x, 0.0, 0.0],
                    axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                    scale: 1.0,
                    object: 7,
                })
                .collect(),
        };
        let scenery = scenario_edit::BlockKind::Scenery.name();
        let creatures = scenario_edit::BlockKind::Creatures.name();
        let at = || {
            let placed = s.wait(0, None).wanted.placements;
            placed.map(|p| p.iter().map(|m| m.position[0]).collect::<Vec<_>>())
        };
        assert_eq!(s.life(&some(creatures, &[5.0])), Ok(1));
        assert_eq!(
            at(),
            None,
            "the map's own placements stand until others are given"
        );
        s.place(some(scenery, &[1.0, 2.0])).unwrap();
        assert_eq!(at(), Some(vec![1.0, 2.0, 5.0]));
        s.life(&some(creatures, &[6.0, 7.0])).unwrap();
        assert_eq!(at(), Some(vec![1.0, 2.0, 6.0, 7.0]));
        s.place(some(scenery, &[1.0])).unwrap();
        assert_eq!(at(), Some(vec![1.0, 6.0, 7.0]));
        let late = PlaceParams {
            serial: 9,
            ..some(creatures, &[])
        };
        assert!(s.life(&late).is_err(), "of an open that is not the level's");
        s.open(open("second")).unwrap();
        assert_eq!(at(), None);
    }

    #[test]
    fn a_run_stands_in_for_the_placements_it_moves() {
        use super::super::wire::{Body, Placement};
        let s = Shared::default();
        s.open(open("first")).unwrap();
        let (scenery, vehicles) = (BlockKind::Scenery.name(), BlockKind::Vehicles.name());
        let placed = |block: &str| Placement {
            block: block.into(),
            index: 0,
            position: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 1.0,
            object: 7,
        };
        s.place(PlaceParams { serial: 1, placements: vec![placed(scenery), placed(vehicles)] }).unwrap();
        let laid = || s.wait(0, None).wanted.placements.unwrap();
        let run = |hides: &[&str], x: f32| BodiesParams {
            serial: 1,
            over_ms: 60_000,
            hides: hides.iter().map(|h| (*h).to_owned()).collect(),
            bodies: vec![Body { id: 1, object: 7, at: [x; 13], nodes: Vec::new(), colours: None }],
        };
        assert_eq!(s.bodies(run(&[vehicles], 1.0)), Ok(1));
        let first = laid();
        assert_eq!(first.iter().map(|m| m.block).collect::<Vec<_>>(), [BlockKind::Scenery]);
        s.bodies(run(&[vehicles], 2.0)).unwrap();
        assert!(Arc::ptr_eq(&first, &laid()), "nothing of the placements changed");
        let moment = s.wait(0, None).wanted.bodies.unwrap();
        assert_eq!((moment.bodies[0].at[0], moment.over), (2.0, Duration::from_secs(1)));
        assert!(s.bodies(run(&["nothing"], 1.0)).is_err());
        assert!(s.bodies(run(&[], f32::NAN)).is_err());
        assert!(s.bodies(BodiesParams { serial: 9, ..BodiesParams::default() }).is_err());
        s.bodies(BodiesParams { serial: 1, ..BodiesParams::default() }).unwrap();
        assert_eq!(laid().len(), 2, "the level is its placements again");
        assert!(s.wait(0, None).wanted.bodies.is_none());
        s.bodies(run(&[vehicles], 1.0)).unwrap();
        s.open(open("second")).unwrap();
        assert!(s.wait(0, None).wanted.bodies.is_none());
    }

    #[test]
    fn a_pose_with_no_lens_keeps_the_last_one() {
        let s = Shared::default();
        let pose = |fov| ViewParams {
            eye: Some([0.0; 3]),
            yaw: Some(1.0),
            pitch: Some(0.5),
            fov,
            reset: false,
        };
        s.view(&pose(None)).unwrap();
        assert_eq!(s.wait(0, None).wanted.pose.unwrap().fov, DEFAULT_FOV);
        s.view(&pose(Some(40.0))).unwrap();
        s.view(&pose(None)).unwrap();
        assert_eq!(s.wait(0, None).wanted.pose.unwrap().fov, 40.0);
        s.view(&ViewParams {
            reset: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.wait(0, None).wanted.pose, None);
        assert!(s.view(&ViewParams::default()).is_err());
    }

    #[test]
    fn the_wait_ends_at_its_deadline_and_on_each_kind_of_change() {
        let s = Shared::default();
        let woken = s.wait(0, Some(Instant::now()));
        assert_eq!(woken.wanted.rev, 0);
        s.resize((640, 480));
        assert_eq!(s.wait(0, None).wanted.size, (640, 480));
        s.poke();
        assert!(!s.wait(1, None).end);
        s.end();
        assert!(s.wait(1, None).end);
    }

    /// The readers' uploads take turns with the frames of a caller that has
    /// some, and it waits for none of them.
    #[test]
    fn an_upload_gives_way_to_a_frame() {
        let s = Arc::new(Shared::default());
        let alone = Instant::now();
        s.give_way();
        assert!(alone.elapsed() < GIVES_WAY / 2, "a process that draws the level alone");
        let from = Pose { eye: [1.0, 2.0, 3.0], yaw: 0.0, pitch: 0.0, fov: 70.0 };
        s.framed(Some(from));
        assert_eq!(s.view_from().unwrap().eye, from.eye);
        assert_eq!(s.wanted().rev, 0, "a camera that moves asks for nothing");
        let (own, started) = (Arc::clone(&s), Instant::now());
        let reader = std::thread::spawn(move || {
            own.give_way();
            started.elapsed()
        });
        assert!(reader.join().unwrap() >= GIVES_WAY, "no frame came");
    }

    #[test]
    fn a_capture_with_no_level_is_refused() {
        let s = Shared::default();
        assert_eq!(s.capture().unwrap_err().code, code::UNAVAILABLE);
        s.open(open("a")).unwrap();
        let answer = s.capture().unwrap();
        assert_eq!(s.wait(1, None).captures.len(), 1);
        assert!(answer.recv().is_err(), "the loop dropped it");
    }

    #[test]
    fn a_look_that_cannot_be_drawn_leaves_the_last_one() {
        let s = Shared::default();
        let look = |sun_scale| LevelLook {
            sun_scale,
            ..Default::default()
        };
        s.look(look(2.0)).unwrap();
        assert!(s.look(look(f32::NAN)).is_err());
        assert_eq!(s.wait(0, None).wanted.look.sun_scale, 2.0);
    }
}
