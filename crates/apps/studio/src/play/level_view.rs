//! The open level as ick draws it for all editing
//! (docs/apps/studio/level-view.md): by itself, in the frame that shows it
//! ([`own`]), or by a renderer that was built again, in a process of its own.
//! What Studio wants of either is the same ([`Wanted`]). A thread makes the
//! calls that read or write a file, so none of them holds the window, and
//! keeps what was answered ([`Said`]).

mod calls;
pub(crate) mod compare;
pub(crate) mod bsp_cache;
mod edits;
mod ground;
mod own;
mod pace;
mod plants;
mod stood;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use agent_proto::{Client, Endpoint};
use ::level_view::desk::Seen;
use ::level_view::state::{Pose as SeenFrom, Shared};
use ::level_view::wire::{
    self, AirParams, Bakes, BodiesParams, DressParams, Eye, ImageAt, ImageParams, LevelLook, OpenParams, Pixels, PlaceParams, Placement, State, Status, StoreAt,
};
use level_packs::water_authored::Doc as WaterDoc;
use scenario_edit::MapSource;
use scenario_edit::geometry::Camera;

use serde_json::{Value, json};


use self::calls::{Calls, Here, Socket};
use self::compare::Comparison;
use self::edits::{Edits, Painting};
use self::ground::Laid;
use self::own::Own;
use super::bodies::{Key, Now, hides};
use super::camera::{DEFAULT_ASPECT, Pose};
use super::launch::{self, OwnedChild};
use super::pair::{GameStart, Request};
use super::picture::Picture;
use super::playtest::Waiting;
use super::warm::PlayState;
use super::{MapMatch, Play};
use crate::app::App;
use crate::app::level_fog::Haze;
use crate::app::rebuild::Part;
use crate::viewport::worn::Worn;

/// How long the process has to open its socket.
const CONNECT_FOR: Duration = Duration::from_secs(20);
const CONNECT_EVERY: Duration = Duration::from_millis(25);
/// How long one call may take: the process answers without drawing.
const CALL: Duration = Duration::from_secs(5);
/// How often the process says where it is, while it works and at rest.
const ASK_BUSY: Duration = Duration::from_millis(100);
const ASK_REST: Duration = Duration::from_millis(500);
/// How long the thread sleeps with nothing to do for a renderer that is not
/// asked.
const ASK_NEVER: Duration = Duration::from_secs(60);
/// How long after the World last had the picture's place it still draws it.
const PLACED_FOR: Duration = Duration::from_millis(250);
/// A new pane size is sent once it has held this long.
const SIZE_SETTLE: Duration = Duration::from_millis(150);
/// Before a process that ended is started again.
const BACKOFF: Duration = Duration::from_secs(1);
/// Ends in a row before it is left alone until another level opens. One
/// that ran [`STEADY`] owes them all again.
const MAX_ENDS: u32 = 3;
const STEADY: Duration = Duration::from_secs(60);

/// Where the shared maps of `source` are, for a file of its level written
/// elsewhere (`scenario_edit::geometry::shared_sources`).
fn shared_of(source: &MapSource) -> PathBuf {
    match (&source.shared, source.region) {
        (Some(shared), _) => shared.clone(),
        (None, Some(_)) => source.path.clone(),
        (None, None) => source.path.parent().unwrap_or(Path::new("")).to_owned(),
    }
}

/// A level to open, and its bytes when only Studio's memory has them.
#[derive(Debug)]
struct Job {
    params: OpenParams,
    bytes: Option<Arc<[u8]>>,
    /// The numbers in the file of the tags the level's own map lacks, by those
    /// it places them by ([`Said::numbers`]).
    numbers: BTreeMap<u32, u32>,
}

impl Job {
    fn of(app: &App) -> Option<Self> {
        let source = app.session.source()?;
        let store = source.store_name().zip(source.store_hash()).map(|(map, hash)| StoreAt {
            root: content::store::tags_root(&app.data_root()),
            map: map.to_owned(),
            hash: hash.to_owned(),
            image: source.store_image().map(|i| ImageAt { skeleton: i.skeleton.clone(), extents: i.extents.clone() }),
        });
        let bytes = source.bytes.clone();
        // The shared maps are looked for beside the map. The file written
        // for bytes in memory has none beside it, so their place is named.
        let shared = if bytes.is_some() { Some(shared_of(source)) } else { source.shared.clone() };
        Some(Self {
            params: OpenParams {
                name: app.session.map_name()?.to_owned(),
                map: source.path.clone(),
                region: source.region.filter(|_| bytes.is_none()),
                store,
                shared,
                discs: app.halo2_sources(),
                bakes: app.bake_roots().map(|r| Bakes { checkout: r.checkout, data: r.data }),
                data: Some(app.data_root()),
                custom: app.session.is_custom(),
                objects: Vec::new(),
                keep: false,
            },
            bytes,
            numbers: BTreeMap::new(),
        })
    }

    /// The params, with the bytes of a level in memory written to a new
    /// file in `dir`: the last one may still be open in the process.
    fn ready(self, dir: &Path, world: u64) -> Result<OpenParams, String> {
        let Self { mut params, bytes, .. } = self;
        if let Some(bytes) = bytes {
            let map = dir.join(format!("{world}.map"));
            std::fs::write(&map, &bytes[..]).map_err(|e| format!("writing {}: {e}", map.display()))?;
            params.map = map;
        }
        Ok(params)
    }
}

/// Where the open level is read from, for a view of it in this process. One
/// that only Studio's memory has is written to `dir`. None with none open.
pub(crate) fn open_params(app: &App, dir: &Path) -> Option<Result<OpenParams, String>> {
    let job = Job::of(app)?;
    Some(job.ready(dir, app.session.world_rev()))
}

/// What Studio wants of the process and has not sent, the newest of each.
#[derive(Default)]
struct Wanted {
    open: Option<(u64, Job)>,
    look: Option<LevelLook>,
    size: Option<[u32; 2]>,
    /// The placements of the level that opened at this `world_rev`.
    place: Option<(u64, Vec<Placement>)>,
    /// The creatures that go about that level.
    life: Option<(u64, Vec<Placement>)>,
    /// What a run of the simulation has in that level; its serial is set
    /// when it is sent.
    bodies: Option<(u64, BodiesParams)>,
    /// The open level's bitmaps being painted, by tag; none lets one go.
    images: BTreeMap<u32, Option<Painting>>,
    /// What the level that opened at this `world_rev` wears.
    dress: Option<(u64, Worn)>,
    /// The air and mist of the level that opened at this `world_rev`; none
    /// for its own.
    air: Option<(u64, Haze)>,
    /// The styles and shores of the own water of the level that opened at this
    /// `world_rev`, by the water's ID, and nothing else of a document.
    water: Option<(u64, WaterDoc)>,
    /// The height sheet of the level that opened at this `world_rev`.
    ground: Option<(u64, Laid)>,
    /// The plants laid on the level that opened at this `world_rev`.
    plants: Option<(u64, plants::Laid)>,
    /// The structures that stand on that level and are not in its map.
    stood: Option<(u64, stood::Stood)>,
    pose: Option<Value>,
    /// The lenses it is drawn through, or none for the camera.
    eyes: Option<Vec<Eye>>,
    /// What it keeps only to be quick again is to go.
    spare: bool,
    closed: bool,
    /// The thread is at the calls for what it last took.
    busy: bool,
}

impl Wanted {
    fn any(&self) -> bool {
        self.tells() || self.pose.is_some()
    }

    /// Something other than a camera on the move, which the picture itself
    /// answers.
    fn tells(&self) -> bool {
        self.open.is_some()
            || self.look.is_some()
            || self.size.is_some()
            || self.place.is_some()
            || self.life.is_some()
            || self.bodies.is_some()
            || self.dress.is_some()
            || self.air.is_some()
            || self.water.is_some()
            || self.ground.is_some()
            || self.plants.is_some()
            || self.stood.is_some()
            || self.eyes.is_some()
            || !self.images.is_empty()
            || self.spare
    }

    /// Takes in `newer`. An open leaves nothing of the level before it,
    /// and the open level's edited copy leaves all of it.
    fn merge(&mut self, mut newer: Wanted) {
        if let Some(open) = newer.open {
            if !open.1.params.keep {
                (self.place, self.life, self.dress, self.air) = (None, None, None, None);
                (self.ground, self.plants, self.pose, self.bodies) = (None, None, None, None);
                self.water = None;
                self.stood = None;
                self.eyes = None;
                self.images.clear();
            }
            self.open = Some(open);
        }
        self.images.append(&mut newer.images);
        self.look = newer.look.or(self.look.take());
        self.size = newer.size.or(self.size.take());
        self.place = newer.place.or(self.place.take());
        self.life = newer.life.or(self.life.take());
        self.bodies = newer.bodies.or(self.bodies.take());
        self.dress = newer.dress.or(self.dress.take());
        self.air = newer.air.or(self.air.take());
        self.water = newer.water.or(self.water.take());
        self.ground = match (self.ground.take(), newer.ground) {
            (Some((on, mut waits)), Some((world, laid))) if on == world => {
                waits.merge(laid);
                Some((world, waits))
            }
            (waits, laid) => laid.or(waits),
        };
        self.plants = match (self.plants.take(), newer.plants) {
            (Some((on, mut waits)), Some((world, laid))) if on == world => {
                waits.merge(laid);
                Some((world, waits))
            }
            (waits, laid) => laid.or(waits),
        };
        self.stood = newer.stood.or(self.stood.take());
        self.pose = newer.pose.or(self.pose.take());
        self.eyes = newer.eyes.or(self.eyes.take());
        self.spare |= newer.spare;
    }
}

/// The serials of a level's opens: its first, and its newest edited copy's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Opens {
    first: u64,
    last: u64,
}

/// What the process has said.
#[derive(Clone, Debug, Default)]
struct Said {
    connected: bool,
    /// Studio's `world_rev` of the level asked for, and its opens or why
    /// it was refused.
    opened: Option<(u64, Result<Opens, String>)>,
    /// The numbers the renderer's file has for the tags the level's own map
    /// lacks, by those the level places them by.
    numbers: BTreeMap<u32, u32>,
    /// The level's edited copies answered, and why the last was refused.
    copies: u64,
    copy: Option<String>,
    status: Status,
    /// The last call it refused.
    refused: Option<String>,
    /// The conversation is over, and why.
    ended: Option<String>,
}

impl Said {
    /// The object `tag` as the renderer's file numbers it.
    fn number(&self, tag: u32) -> u32 {
        self.numbers.get(&tag).copied().unwrap_or(tag)
    }

    fn placed(&self, placements: Vec<Placement>) -> Vec<Placement> {
        placements.into_iter().map(|p| Placement { object: self.number(p.object), ..p }).collect()
    }
}

#[derive(Default)]
struct Control {
    wanted: Mutex<Wanted>,
    changed: Condvar,
    said: Mutex<Said>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Control {
    /// Hands `wanted` to the thread. With the renderer in this process
    /// (`here`) what takes no time is done at once, and in the frame it was
    /// asked for, unless something asked for before it is still on its way.
    fn put(&self, mut wanted: Wanted, here: Option<&Arc<Shared>>) {
        let mut waits = lock(&self.wanted);
        if let Some(shared) = here
            && wanted.open.is_none()
            && !waits.any()
            && !waits.busy
        {
            let on = match &self.said().opened {
                Some((world, Ok(opens))) => Some((*world, opens.last)),
                _ => None,
            };
            // A renderer in this process is never gone.
            if on.is_some() {
                let _ = lay(&mut Here(Arc::clone(shared)), self, on, &mut wanted);
            }
        }
        if wanted.any() {
            waits.merge(wanted);
            drop(waits);
            self.changed.notify_one();
        }
    }

    /// The thread has made the calls for what it took.
    fn done(&self) {
        lock(&self.wanted).busy = false;
    }

    /// Keeps why a call was refused.
    fn note(&self, answer: Result<(), String>) {
        if let Err(why) = answer {
            self.said().refused = Some(why);
        }
    }

    /// Everything waiting, once something is or `wait` is over. `None` when
    /// Studio is done with the process.
    fn take(&self, wait: Duration) -> Option<Wanted> {
        let (mut wanted, _) = self
            .changed
            .wait_timeout_while(lock(&self.wanted), wait, |w| !w.any() && !w.closed)
            .unwrap_or_else(|e| e.into_inner());
        if wanted.closed {
            return None;
        }
        let took = std::mem::take(&mut *wanted);
        wanted.busy = took.any();
        Some(took)
    }

    fn close(&self) {
        lock(&self.wanted).closed = true;
        self.changed.notify_all();
    }

    fn closed(&self) -> bool {
        lock(&self.wanted).closed
    }

    fn said(&self) -> MutexGuard<'_, Said> {
        lock(&self.said)
    }
}

/// The thread's work, until Studio closes the process or it goes.
fn talk(endpoint: &Endpoint, control: &Control, files: &Path) -> Result<(), String> {
    let end = Instant::now() + CONNECT_FOR;
    let mut client = loop {
        if control.closed() {
            return Ok(());
        }
        match Client::connect_to(endpoint) {
            Ok(client) => break client,
            Err(e) if Instant::now() >= end => return Err(format!("it opened no socket in {CONNECT_FOR:?}: {e}")),
            Err(_) => thread::sleep(CONNECT_EVERY),
        }
    };
    client.set_timeout(Some(CALL)).map_err(|e| e.to_string())?;
    control.said().connected = true;
    serve(&mut Socket(client), control, files, true)
}

/// Makes the calls for what Studio wants, in the order it came in, until
/// Studio is done with the renderer or that is gone. With `asks` it asks how
/// far the renderer is too: one in this process is read without asking.
fn serve(calls: &mut impl Calls, control: &Control, files: &Path, asks: bool) -> Result<(), String> {
    // The level the renderer is on: Studio's revision and the open's serial.
    let mut on: Option<(u64, u64)> = None;
    let mut asked: Option<Instant> = None;
    // The shapes of `level.stand` it holds.
    let mut shapes = BTreeSet::new();
    loop {
        let rest = {
            let said = control.said();
            said.status.settled || matches!(said.status.state, State::Empty | State::Failed)
        };
        let every = if rest { ASK_REST } else { ASK_BUSY };
        let left = asked.filter(|_| asks).map_or(Duration::ZERO, |at| every.saturating_sub(at.elapsed()));
        let Some(mut wanted) = control.take(if asks { left } else { ASK_NEVER }) else { return Ok(()) };
        let told = wanted.tells();
        // The open first: it clears the camera and the placements the
        // renderer has, and what waits beside it is for the new level.
        if let Some((world, mut job)) = wanted.open.take() {
            let keep = job.params.keep;
            let numbers = std::mem::take(&mut job.numbers);
            let serial = match job.ready(files, world) {
                Err(why) => Err(why),
                Ok(params) => calls.open(params)?,
            };
            if let Err(why) = &serial {
                control.said().refused = Some(why.clone());
            }
            let mut said = control.said();
            if keep {
                // Refused, the level's last read stands.
                said.copies += 1;
                said.copy = serial.as_ref().err().cloned();
                if let (Ok(serial), Some((_, Ok(opens)))) = (&serial, &mut said.opened) {
                    opens.last = *serial;
                    said.numbers = numbers;
                    on = Some((world, *serial));
                }
            } else {
                on = serial.as_ref().ok().map(|serial| (world, *serial));
                shapes.clear();
                said.opened = Some((world, serial.map(|serial| Opens { first: serial, last: serial })));
                (said.copies, said.copy) = (0, None);
                said.numbers = numbers;
            }
        }
        if let Some(size) = wanted.size {
            control.note(calls.resize(size)?);
        }
        lay(calls, control, on, &mut wanted)?;
        if let Some((world, worn)) = wanted.dress
            && let Some((_, serial)) = on.filter(|(w, _)| *w == world)
        {
            match dress(files, serial, &worn) {
                Ok(params) => control.note(calls.dress(params)?),
                Err(why) => control.said().refused = Some(why),
            }
        }
        if let Some((world, laid)) = wanted.ground
            && let Some((_, serial)) = on.filter(|(w, _)| *w == world)
        {
            // A cave whose rock cannot be written is an opening with nothing
            // in it, and `level_view.refused` says why.
            let rock = laid.rock(files).unwrap_or_else(|why| {
                control.said().refused = Some(why);
                None
            });
            for mut params in laid.calls(serial) {
                params.rock.clone_from(&rock);
                control.note(calls.ground(params)?);
            }
        }
        if let Some((world, laid)) = wanted.plants
            && let Some((_, serial)) = on.filter(|(w, _)| *w == world)
        {
            match laid.call(serial, files) {
                Ok(params) => control.note(calls.plants(params)?),
                Err(why) => control.said().refused = Some(why),
            }
        }
        if let Some((world, stood)) = wanted.stood
            && let Some((_, serial)) = on.filter(|(w, _)| *w == world)
        {
            let said = match stood.call(serial, files, &mut shapes) {
                Ok(params) => calls.stand(params)?,
                Err(why) => Err(why),
            };
            if said.is_err() {
                shapes.clear();
            }
            control.note(said);
        }
        if let Some((_, serial)) = on {
            for (tag, painting) in wanted.images {
                let pixels = match painting.map(|p| store(files, tag, &p)).transpose() {
                    Ok(pixels) => pixels,
                    Err(why) => {
                        control.said().refused = Some(why);
                        continue;
                    }
                };
                control.note(calls.image(ImageParams { serial, tag, pixels })?);
            }
        }
        if let Some(eyes) = wanted.eyes {
            control.note(calls.eyes(eyes)?);
        }
        if let Some(pose) = wanted.pose {
            control.note(calls.view(pose)?);
        }
        if wanted.spare {
            control.note(calls.spare()?);
        }
        control.done();
        if asks && (told || asked.is_none_or(|at| at.elapsed() >= every)) {
            asked = Some(Instant::now());
            match calls.status()? {
                Ok(status) => control.said().status = status,
                Err(why) => control.said().refused = Some(why),
            }
        }
    }
}

/// The calls that read no file and make nothing large, for the level `on`:
/// how it looks, where its things are and what a run has in it. A renderer
/// in this process has them in the frame they were made in
/// ([`Control::put`]).
fn lay(calls: &mut impl Calls, control: &Control, on: Option<(u64, u64)>, wanted: &mut Wanted) -> Result<(), String> {
    let of = |world: u64| on.filter(|(w, _)| *w == world).map(|(_, serial)| serial);
    if let Some(look) = wanted.look.take() {
        control.note(calls.look(look)?);
    }
    if let Some((world, placements)) = wanted.place.take()
        && let Some(serial) = of(world)
    {
        let placements = control.said().placed(placements);
        control.note(calls.place(PlaceParams { serial, placements })?);
    }
    if let Some((world, placements)) = wanted.life.take()
        && let Some(serial) = of(world)
    {
        let placements = control.said().placed(placements);
        control.note(calls.life(PlaceParams { serial, placements })?);
    }
    if let Some((world, mut bodies)) = wanted.bodies.take()
        && let Some(serial) = of(world)
    {
        for body in &mut bodies.bodies {
            body.object = control.said().number(body.object);
        }
        control.note(calls.bodies(BodiesParams { serial, ..bodies })?);
    }
    if let Some((world, air)) = wanted.air.take()
        && let Some(serial) = of(world)
    {
        let (veils, mist) = (air.veils.map(Arc::unwrap_or_clone), air.mist.map(Arc::unwrap_or_clone));
        control.note(calls.air(AirParams { serial, air: veils, mist })?);
    }
    if let Some((world, own)) = wanted.water.take()
        && let Some(serial) = of(world)
    {
        control.note(calls.water(serial, own)?);
    }
    Ok(())
}

/// The painted pixels in a file: the process has read it when it answers,
/// so the bitmap's next ones may take its place.
fn store(files: &Path, tag: u32, painting: &Painting) -> Result<Pixels, String> {
    let file = files.join(format!("{tag:08x}.rgba"));
    std::fs::write(&file, &painting.rgba).map_err(|e| format!("writing {}: {e}", file.display()))?;
    Ok(Pixels { width: painting.width, height: painting.height, file })
}

/// What the map wears, its sky and its water in files the process has read
/// when it answers.
fn dress(files: &Path, serial: u64, worn: &Worn) -> Result<DressParams, String> {
    let Some(dressing) = &worn.0 else { return Ok(DressParams { serial, ..Default::default() }) };
    let write = |name: &str, bytes: &[u8]| {
        let file = files.join(name);
        std::fs::write(&file, bytes).map_err(|e| format!("writing {}: {e}", file.display()))?;
        Ok::<_, String>(file)
    };
    let sky = match &dressing.sky {
        Some(sky) => Some(Pixels { width: sky.width, height: sky.height, file: write("sky.rgba", &sky.rgba)? }),
        None => None,
    };
    let water = match dressing.water.as_slice() {
        [] => None,
        pools => Some(write("water.json", &serde_json::to_vec(pools).map_err(|e| e.to_string())?)?),
    };
    let weather = match &dressing.weather {
        Some(falls) => Some(write("weather.json", &serde_json::to_vec(falls).map_err(|e| e.to_string())?)?),
        None => None,
    };
    Ok(DressParams { serial, sky, water, weather })
}

/// Who draws the picture.
#[derive(Debug)]
enum Draws {
    /// ick itself, in the frame that shows it.
    Here(Box<Own>),
    /// A renderer that was built again, in a process of its own. Its picture
    /// comes when it comes.
    Apart { child: OwnedChild, socket: PathBuf, log: PathBuf },
}

/// The renderer and its picture. Dropping it ends both.
struct Renderer {
    draws: Draws,
    control: Arc<Control>,
    picture: Option<Picture>,
    /// Another picture is opened no sooner than this.
    reopen: Option<Instant>,
    started: Instant,
    /// The map and image files written for it.
    files: tempfile::TempDir,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer").field("draws", &self.draws).finish_non_exhaustive()
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.control.close();
        if let Draws::Apart { child, socket, .. } = &mut self.draws {
            let _ = child.kill();
            let _ = std::fs::remove_file(socket);
        }
    }
}

/// The renderer's program: beside Studio's own (the file a link resolves to
/// first, as `launch::find_h2` looks), then beside the `h2` in use. A test
/// program sits in `deps`, a folder below both.
pub fn find_beside(exe: Option<&Path>, h2: Option<&Path>) -> Option<PathBuf> {
    find_program_beside(::level_view::BIN, exe, h2)
}

pub(crate) fn find_program_beside(bin: &str, exe: Option<&Path>, h2: Option<&Path>) -> Option<PathBuf> {
    let name = format!("{bin}{}", std::env::consts::EXE_SUFFIX);
    [exe, h2]
        .into_iter()
        .flatten()
        .flat_map(|p| [std::fs::canonicalize(p).ok(), Some(p.to_owned())])
        .flatten()
        .filter_map(|p| {
            let dir = p.parent()?;
            let dir = if dir.file_name().is_some_and(|n| n == "deps") { dir.parent()? } else { dir };
            Some(dir.join(&name))
        })
        .find(|p| p.is_file())
}

/// The most bytes a socket's path may have: macOS keeps 104 for it, its
/// end included, and Linux 108.
const SOCKET_MOST: usize = 103;

/// `name` in `dir`, or where paths are short when a long home folder leaves
/// it no room.
fn socket_path(dir: &Path, name: &str) -> PathBuf {
    let fits = |path: &PathBuf| cfg!(not(unix)) || path.as_os_str().len() <= SOCKET_MOST;
    let short = format!("{}-{name}", ::level_view::BIN);
    [dir.join(name), std::env::temp_dir().join(&short)].into_iter().find(fits).unwrap_or_else(|| Path::new("/tmp").join(short))
}

impl Renderer {
    fn start(program: &Path, data: &Path, n: u32) -> Result<Self, String> {
        let pid = std::process::id();
        // Not beside the games' sockets: `launch::discover` takes every one
        // there for a game.
        let dir = agent_proto::cache_dir().join(::level_view::BIN);
        std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        let socket = socket_path(&dir, &format!("{pid}-{n}.sock"));
        let _ = std::fs::remove_file(&socket);
        let logs = launch::log_dir(data);
        std::fs::create_dir_all(&logs).map_err(|e| format!("creating {}: {e}", logs.display()))?;
        let log = logs.join(format!("{}-{pid}-{n}.log", ::level_view::BIN));
        let out = std::fs::File::create(&log).map_err(|e| format!("creating {}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let files = tempfile::Builder::new()
            .prefix(&format!("h2studio-level-{pid}-"))
            .tempdir()
            .map_err(|e| format!("a folder for its maps: {e}"))?;
        let copy = super::running_copy::of(program).map_err(|e| e.to_string())?;
        let child: OwnedChild = std::process::Command::new(copy)
            .arg("--socket")
            .arg(&socket)
            .env(agent_proto::editor::PARENT_ENV, pid.to_string())
            .stdin(std::process::Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("starting {}: {e}", program.display()))?
            .into();
        let control = Arc::new(Control::default());
        let draws = Draws::Apart { child, socket: socket.clone(), log };
        // Dropping the child ends the process.
        Self::served(draws, control, None, files, move |control, files| talk(&Endpoint::Unix(socket), control, files))
    }

    /// ick draws the level itself, on `ctx`.
    fn here(ctx: gfx::GfxContext) -> Result<Self, String> {
        Self::drawn_by(Own::start(ctx))
    }

    fn drawn_by(own: Own) -> Result<Self, String> {
        let files = tempfile::Builder::new()
            .prefix(&format!("h2studio-level-{}-", std::process::id()))
            .tempdir()
            .map_err(|e| format!("a folder for its maps: {e}"))?;
        let control = Arc::new(Control::default());
        control.said().connected = true;
        let shared = Arc::clone(&own.shared);
        Self::served(Draws::Here(Box::new(own)), control, Some(Picture::own()), files, move |control, files| {
            serve(&mut Here(shared), control, files, false)
        })
    }

    fn served(
        draws: Draws,
        control: Arc<Control>,
        picture: Option<Picture>,
        files: tempfile::TempDir,
        calls: impl FnOnce(&Control, &Path) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        let renderer = Self { draws, control, picture, reopen: None, started: Instant::now(), files };
        let (control, files) = (Arc::clone(&renderer.control), renderer.files.path().to_owned());
        thread::Builder::new()
            .name("h2studio-level".into())
            .spawn(move || {
                let ended = calls(&control, &files).err().unwrap_or_else(|| "ick closed it".into());
                control.said().ended = Some(ended);
            })
            .map_err(|e| e.to_string())?;
        Ok(renderer)
    }

    fn own(&self) -> Option<&Own> {
        match &self.draws {
            Draws::Here(own) => Some(own),
            Draws::Apart { .. } => None,
        }
    }

    /// Hands what Studio wants to whoever draws.
    fn put(&self, wanted: Wanted) {
        self.control.put(wanted, self.own().map(|own| &own.shared));
    }

    /// Why it is over, once it is.
    fn ended(&mut self) -> Option<String> {
        match &mut self.draws {
            Draws::Here(own) => {
                if let Some(why) = own.broke() {
                    return Some(why.clone());
                }
            }
            Draws::Apart { child, .. } => {
                if let Ok(Some(status)) = child.try_wait() {
                    return Some(status.to_string());
                }
            }
        }
        self.control.said().ended.clone()
    }

    /// The picture is opened once the process answers, and again after it
    /// closed or broke. ick's own is there from the start.
    fn keep_picture(&mut self, now: Instant) {
        let Draws::Apart { socket, .. } = &self.draws else { return };
        if self.picture.as_ref().is_some_and(Picture::dead) {
            self.picture = None;
            self.reopen = Some(now + BACKOFF);
        }
        if self.picture.is_none() && self.reopen.is_none_or(|at| now >= at) {
            self.picture = Some(Picture::open(Endpoint::Unix(socket.clone())));
        }
    }
}

/// `pose` as the renderer has it.
fn seen_from(Pose { eye, yaw, pitch, fov }: Pose) -> SeenFrom {
    SeenFrom { eye, yaw, pitch, fov }
}

fn seen(pose: Pose, [width, height]: [u32; 2]) -> Seen {
    Seen { pose: Some(seen_from(pose)), eyes: Vec::new(), size: (width, height) }
}

/// How often the creatures on the move are given: each time the process
/// lays all the level's things out anew.
const LIFE_EVERY: Duration = Duration::from_millis(50);
/// Where the creatures' places in their block begin, clear of the level's
/// own placements of it.
const LIFE_FROM: usize = 0x4000;

/// The flocks' creatures for the process, when it lacks them as they are.
fn life(life: &crate::app::creatures::life::Life, sent: Option<(u64, Instant)>, now: Instant) -> Option<Vec<Placement>> {
    let due = match sent {
        // A level with none was never told of any.
        None => !life.shown().is_empty(),
        Some((serial, at)) => serial != life.serial() && now.saturating_duration_since(at) >= LIFE_EVERY,
    };
    let of = |(n, one): (usize, &crate::app::creatures::life::Shown)| {
        Some(Placement {
            block: scenario_edit::BlockKind::Creatures.name().into(),
            index: LIFE_FROM + n,
            position: one.at,
            axes: one.axes,
            scale: one.size,
            object: one.tag?.0,
        })
    };
    due.then(|| life.shown().iter().enumerate().filter_map(of).collect())
}

/// How often a run of the simulation that moves is given.
const RUN_EVERY: Duration = Duration::from_millis(50);

/// What the World shows of a run, for the process, when that is another
/// moment than `sent`. No run any more is a call with nothing in it.
fn run(now: Now, sent: Option<Key>, at: Option<Instant>, time: Instant, bodies: impl FnOnce() -> Vec<wire::Body>) -> Option<(Option<Key>, BodiesParams)> {
    match now {
        Now::Coming => None,
        Now::Nothing => sent.map(|_| (None, BodiesParams::default())),
        Now::Moment { key, .. } if sent == Some(key) => None,
        Now::Moment { .. } if at.is_some_and(|at| time.saturating_duration_since(at) < RUN_EVERY) => None,
        Now::Moment { key, over } => {
            // Another run's things did not come from where this one's are.
            let over = if sent.is_some_and(|(of, _)| of == key.0) { over } else { Duration::ZERO };
            let over_ms = u32::try_from(over.as_millis()).unwrap_or(wire::BODIES_OVER).min(wire::BODIES_OVER);
            Some((Some(key), BodiesParams { serial: 0, over_ms, hides: hides(), bodies: bodies() }))
        }
    }
}

/// What the process was last told of the open level.
#[derive(Debug, Default)]
struct Sent {
    /// `Session::world_rev`: another level opened.
    world: Option<u64>,
    placements: Option<u64>,
    /// The preview of the flocks it was last given, and when.
    life: Option<(u64, Instant)>,
    /// The moment of a run it was last given, and when.
    run: Option<Key>,
    run_at: Option<Instant>,
    look: Option<LevelLook>,
    dress: Worn,
    air: Haze,
    /// The styles and shores of the level's own water, by its ID.
    water: WaterDoc,
    /// It has a height sheet.
    ground: bool,
    plants: plants::Sets,
    stood: Vec<stood::One>,
    size: Option<[u32; 2]>,
    pose: Option<Pose>,
    eyes: Vec<Eye>,
    /// What a page that looks through lenses has in its hand.
    held: Option<wire::Body>,
    /// It was told to let go of what it can spare, and nothing was read since.
    spare: bool,
}

/// How long the window is not seen before the process lets go of what it can
/// spare.
const HIDDEN: Duration = Duration::from_secs(10);
/// How long after a page last looked through a headset's lenses the picture
/// is the camera's again.
const LENSES_FOR: Duration = Duration::from_millis(250);
/// How long a frame that may still be of the other is waited past: a
/// picture at rest gives no second one.
const TURNS: Duration = Duration::from_millis(400);

/// A page looks at the level through a headset's lenses: the two of them
/// side by side in one picture of `size`, or one.
#[derive(Clone, Debug, PartialEq)]
struct Lenses {
    eyes: Vec<Eye>,
    /// A thing in the hand, drawn while no run is.
    held: Option<wire::Body>,
    size: [u32; 2],
    at: Instant,
}

/// The device the window draws with. Clones share it.
#[derive(Default)]
struct Lent(Option<gfx::GfxContext>);

impl std::fmt::Debug for Lent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Lent").field(&self.0.is_some()).finish()
    }
}

/// The renderer as Studio keeps it.
#[derive(Debug)]
pub struct LevelView {
    /// Studio may draw levels. Off under tests.
    pub enabled: bool,
    /// Draws in ick's place, in a process of its own: the tests' invented
    /// renderer.
    pub(crate) program: Option<PathBuf>,
    /// What ick draws the level on.
    lent: Lent,
    renderer: Option<Renderer>,
    sent: Sent,
    /// The open level's edits on their way to it.
    edits: Edits,
    /// A pane size not yet sent, and since when it has held.
    sizing: Option<([u32; 2], Instant)>,
    /// The process's last answers.
    said: Said,
    /// Ends in a row, and when it may start again.
    ends: u32,
    due: Option<Instant>,
    /// Why no process runs, and the level (`world_rev`) nothing more is
    /// tried on.
    gave_up: Option<(u64, String)>,
    /// Processes started: each has a socket and a log of its own.
    pub(super) starts: u32,
    /// No window draws the World (`h2studio --serve`): the picture is read
    /// here for the calls.
    pub unwatched: bool,
    /// When the World last had the picture's place on screen.
    placed: Option<Instant>,
    /// The level (`world_rev`) this follows, and since when.
    asked: Option<(u64, Instant)>,
    /// Since when no frame of the window has been drawn: it is covered,
    /// minimised or on another Space.
    hidden: Option<Instant>,
    /// Why the last one ended on its own, since [`Self::restart`].
    last_end: Option<String>,
    /// The World shows this picture, not the game's.
    has_world: bool,
    /// `view.compare_renderers`.
    pub(crate) compare: Comparison,
    lenses: Option<Lenses>,
    /// The frame in hand when the picture last went from the camera to
    /// lenses or back: up to it, and one that was being drawn, it is of the
    /// other. And when that was.
    turned: Option<(u64, Instant)>,
    /// The first renderer frame a capture may use after the latest change
    /// to the camera, pane, or level appearance.
    capture_from: u64,
}

impl Default for LevelView {
    fn default() -> Self {
        Self {
            enabled: !cfg!(test),
            program: None,
            lent: Lent::default(),
            renderer: None,
            sent: Sent::default(),
            edits: Edits::default(),
            sizing: None,
            said: Said::default(),
            ends: 0,
            due: None,
            gave_up: None,
            starts: 0,
            unwatched: false,
            placed: None,
            asked: None,
            hidden: None,
            last_end: None,
            has_world: false,
            compare: Comparison::default(),
            lenses: None,
            turned: None,
            capture_from: 1,
        }
    }
}

impl LevelView {
    /// The device the window draws with, once a frame. A level ick drew on
    /// another one is drawn again on this.
    pub fn lend(&mut self, ctx: Option<&gfx::GfxContext>) {
        let Some(ctx) = ctx else { return };
        if self.lent.0.as_ref().is_some_and(|had| had.device == ctx.device) {
            return;
        }
        if self.own().is_some_and(|own| own.ctx.device != ctx.device) {
            self.stop();
        }
        self.lent.0 = Some(ctx.clone());
    }

    /// The device ick draws the level on, for whoever shows its picture.
    pub fn device(&self) -> Option<&gfx::GfxContext> {
        self.lent.0.as_ref()
    }

    fn own(&self) -> Option<&Own> {
        self.renderer.as_ref()?.own()
    }

    /// ick draws the level itself, not a renderer in another process.
    pub fn is_here(&self) -> bool {
        self.own().is_some()
    }

    /// The World shows this picture, or waits for it, and not the running
    /// game's.
    pub fn has_world(&self) -> bool {
        self.has_world
    }

    /// How long drawing the last frame held the window.
    pub fn drawn_ms(&self) -> Option<f64> {
        Some(self.own()?.took()?.as_secs_f64() * 1000.0)
    }

    /// That the level is drawn again from the start, or not at all: for
    /// Problems, until another level opens or it is asked for again. The log
    /// has why.
    fn trouble(&self) -> Option<&'static str> {
        self.last_end.as_ref()?;
        Some(if self.gave_up.is_some() {
            "Drawing the level kept stopping, so it is left alone. Open the level again to have it drawn"
        } else {
            "Drawing the level stopped, and was started again from the beginning"
        })
    }

    /// Draws the level for a pane of `size` pixels from `camera`, in the
    /// frame that shows it. Nothing of it is waited for. A renderer in
    /// another process has the camera already.
    pub fn draw_from(&mut self, camera: &Camera, [width, height]: [u32; 2], now: Instant) {
        // A comparison has a camera and a size of its own (`step`).
        if self.own().is_none() || self.compare.view().is_some() || self.sent.world.is_none() {
            return;
        }
        let size = [width.clamp(1, 8192), height.clamp(1, 8192)];
        let Some(pose) = Pose::of(camera, size[0] as f32 / size[1] as f32) else { return };
        if self.sent.pose != Some(pose) || self.sent.size != Some(size) {
            self.expect_capture_draw();
        }
        (self.sent.pose, self.sent.size) = (Some(pose), Some(size));
        self.draw_here(seen(pose, size), true, now);
    }

    /// One frame of ick's own picture, or only what was read for it.
    fn draw_here(&mut self, seen: Seen, draws: bool, now: Instant) {
        let Some(Renderer { draws: Draws::Here(own), picture: Some(picture), .. }) = &mut self.renderer else { return };
        let seen = if draws && seen.eyes.is_empty() { own.paced(seen, now) } else { seen };
        own.frame(seen, draws, picture, now);
        self.said.status = own.status();
        if draws {
            own.keep_drawing();
        }
        if self.said.status.reading {
            crate::perf::keep_drawing("level");
        }
    }

    pub fn picture(&self) -> Option<&Picture> {
        self.renderer.as_ref()?.picture.as_ref()
    }

    pub fn picture_mut(&mut self) -> Option<&mut Picture> {
        self.renderer.as_mut()?.picture.as_mut()
    }

    /// The World has the picture's place on screen: there may be no picture
    /// to put there yet.
    pub fn place(&mut self, now: Instant) -> Option<&mut Picture> {
        self.placed = Some(now);
        let picture = self.picture_mut()?;
        picture.show(now);
        Some(picture)
    }

    /// A page looks through `eyes` with `held` in the hand, once a frame
    /// while it does. Its picture is [`Self::through`].
    pub fn look_through(&mut self, eyes: Vec<Eye>, held: Option<wire::Body>, size: [u32; 2], now: Instant) {
        self.lenses = Some(Lenses { eyes: eyes.clone(), held, size, at: now });
        self.send_eyes(now);
        let size = (size[0].clamp(1, 8192), size[1].clamp(1, 8192));
        let pose = self.sent.pose.map(seen_from);
        if self.sent.world.is_some() {
            self.draw_here(Seen { pose, eyes, size }, true, now);
        }
    }

    /// The picture through the lenses a page looks through, once it is drawn.
    pub fn through(&self) -> Option<&Picture> {
        let picture = self.picture()?;
        if let Some(own) = self.own() {
            return own.is_through_lenses().then_some(picture);
        }
        (!self.sent.eyes.is_empty() && self.frame_is_new(picture)).then_some(picture)
    }

    /// The frame in hand is of the camera, not of the lenses a page looked
    /// through a moment ago.
    pub fn by_camera(&self) -> bool {
        if let Some(own) = self.own() {
            return !own.is_through_lenses();
        }
        self.sent.eyes.is_empty() && self.picture().is_none_or(|p| self.frame_is_new(p))
    }

    fn frame_is_new(&self, picture: &Picture) -> bool {
        let Some((rev, at)) = self.turned else { return true };
        let newer = |by| picture.frame().is_some_and(|f| f.rev > rev + by);
        newer(1) || at.elapsed() >= TURNS && newer(0)
    }

    fn send_eyes(&mut self, now: Instant) {
        let Some(world) = self.sent.world else { return };
        let eyes = self.lenses.as_ref().map(|l| l.eyes.clone()).unwrap_or_default();
        // A run has the things of the level: they are not mixed.
        let held = self.lenses.as_ref().and_then(|l| l.held.clone()).filter(|_| self.sent.run.is_none());
        let (looks, holds) = (eyes != self.sent.eyes, held != self.sent.held && self.sent.run.is_none());
        if !looks && !holds {
            return;
        }
        if looks {
            self.expect_capture_draw();
        }
        let Some(renderer) = &mut self.renderer else { return };
        if eyes.is_empty() != self.sent.eyes.is_empty() {
            self.turned = renderer.picture.as_ref().and_then(Picture::frame).map(|f| (f.rev, now));
        }
        // Both at once: a gun that came a frame after the eyes would shake.
        let bodies = holds.then(|| (world, BodiesParams { bodies: held.iter().cloned().collect(), ..BodiesParams::default() }));
        renderer.put(Wanted { eyes: looks.then(|| eyes.clone()), bodies, ..Default::default() });
        (self.sent.eyes, self.sent.held) = (eyes, held);
        if let Some(picture) = &mut renderer.picture {
            picture.note_input(now);
        }
    }

    /// A frame of the window is drawn, or is not because nobody would see it.
    pub fn seen(&mut self, seen: bool, now: Instant) {
        if seen {
            self.hidden = None;
        } else {
            self.hidden.get_or_insert(now);
        }
    }

    /// The whole of the level at `world` is on show, whatever is still to
    /// settle.
    pub fn whole(&self, world: u64) -> bool {
        self.shows(world) && !self.reading(world)
    }

    /// When the level at `world` was opened, as far as this knows.
    pub fn asked_at(&self, world: u64) -> Option<Instant> {
        self.asked.filter(|(on, _)| *on == world).map(|(_, at)| at)
    }

    /// The process that draws, when it is not this one.
    pub fn pid(&self) -> Option<u32> {
        match &self.renderer.as_ref()?.draws {
            Draws::Here(_) => None,
            Draws::Apart { child, .. } => Some(child.id()),
        }
    }

    fn log(&self) -> Option<&Path> {
        match &self.renderer.as_ref()?.draws {
            Draws::Here(_) => None,
            Draws::Apart { log, .. } => Some(log),
        }
    }

    /// Levels the process keeps decoded, by its last word.
    pub fn kept_levels(&self) -> usize {
        self.said.status.kept
    }

    /// A process draws, or is about to.
    pub fn runs(&self) -> bool {
        self.renderer.is_some()
    }

    /// Nothing more is tried to draw the level at `world`.
    pub fn gave_up_on(&self, world: u64) -> bool {
        self.gave_up.as_ref().is_some_and(|(on, _)| *on == world) || matches!(&self.said.opened, Some((on, Err(_))) if *on == world)
    }

    /// Its picture is being compared with the game's.
    pub fn compares(&self) -> bool {
        self.compare.view().is_some()
    }

    /// Whether the World had the picture's place on screen since `at`.
    pub fn placed_since(&self, at: Instant) -> bool {
        self.placed.is_some_and(|placed| placed >= at)
    }

    /// A sketch of this copy is enough to capture the opening frame.
    /// A frame of an earlier edit may still be visible during a reload.
    pub(crate) fn sketch_ready(&self, world: u64) -> bool {
        self.sizing.is_none() && !self.edits.waiting() && self.opens(world).is_some_and(|opens| {
            self.picture().and_then(Picture::frame).is_some_and(|f| f.tick == Some(opens.last))
        })
    }

    /// The picture of the level at `world` is not the one it will settle
    /// on: there is none yet, more of the level is being read, or the last
    /// change is not drawn.
    pub fn catching_up(&self, world: u64) -> bool {
        self.renderer.is_some()
            && self.failure().is_none()
            && (!self.shows(world) || self.sizing.is_some() || self.reading(world) || !self.said.status.settled)
    }

    /// An edit waits for the copy of the map it is written to, with a
    /// renderer to show it.
    pub fn copying_edits(&self) -> bool {
        self.renderer.is_some() && self.failure().is_none() && self.edits.waiting()
    }

    /// The picture is of the level at `world` with every edit there is.
    pub fn rests(&self, world: u64) -> bool {
        self.sketch_ready(world) && !self.catching_up(world)
    }

    /// The status and picture travel separately. A capture needs the
    /// settled draw or a later frame, and a status at least as recent as
    /// the first frame from the requested camera.
    pub(crate) fn settled_frame(&self, world: u64, first: u64) -> bool {
        let status = &self.said.status;
        // On the first level the per-level count also names the draw,
        // including with a renderer that predates the sequence field.
        let present = if status.present == 0 && self.opens(world).is_some_and(|o| o.first == 1) {
            status.frames
        } else {
            status.present
        };
        self.rests(world) && self.picture().and_then(Picture::frame)
            .is_some_and(|f| (first..=f.present).contains(&present))
    }

    pub(crate) fn ready_for_capture(&self, world: u64) -> bool {
        self.settled_frame(world, self.capture_from)
    }

    fn expect_capture_draw(&mut self) {
        let picture = self.picture().and_then(Picture::frame).map_or(0, |f| f.present);
        self.capture_from = picture.max(self.said.status.present).saturating_add(1);
    }

    /// Whether the picture is read here. The process draws for a reader
    /// alone, and the World reads only what it shows: with no reader a level
    /// opened behind another tool, or in a run with no window, would never
    /// be drawn. Once the whole of it is there the World is the only reader,
    /// so a camera that moves behind the game's picture draws nothing. A
    /// comparison with the game's picture is a reader too.
    fn reads_picture(&self, world: u64) -> bool {
        self.unwatched || self.compare.view().is_some() || !self.shows(world) || self.reading(world)
    }

    /// The frame in hand is of the level that opened at `world`, with its
    /// edits or before them: a frame's tick is the serial of its open.
    pub fn shows(&self, world: u64) -> bool {
        self.opens(world).is_some_and(|opens| {
            let tick = self.picture().and_then(Picture::frame).and_then(|f| f.tick);
            tick.is_some_and(|tick| (opens.first..=opens.last).contains(&tick))
        })
    }

    /// The things of the run in the level at `world` that the picture lacks,
    /// by their ids. `None` when it shows no run: whoever marks them marks
    /// them all.
    fn run_lacks(&self, world: u64) -> Option<&[u32]> {
        let status = &self.said.status;
        let drawn = self.shows(world) && self.sent.run.is_some() && (status.bodies > 0 || !status.missing.is_empty());
        drawn.then_some(status.missing.as_slice())
    }

    /// How many things of a run the picture shows with their models.
    pub fn run_count(&self) -> usize {
        self.sent.run.map_or(0, |_| self.said.status.bodies)
    }

    /// [`Self::run_lacks`] while the World shows this picture.
    pub fn run_undrawn(&self) -> Option<&[u32]> {
        let (world, _) = self.asked.filter(|_| self.has_world)?;
        self.run_lacks(world)
    }

    /// The decorator sets whose laid plants the picture of the level at
    /// `world` shows.
    fn plants_drawn(&self, world: u64) -> BTreeSet<String> {
        if self.shows(world) { plants::drawn(&self.said.status.plants).collect() } else { BTreeSet::new() }
    }

    /// The structures it draws solid in the picture of the level at `world`,
    /// whose map is not built with them.
    fn stood_drawn(&self, world: u64) -> BTreeSet<u32> {
        if self.shows(world) { self.sent.stood.iter().map(|s| s.id).collect() } else { BTreeSet::new() }
    }

    fn opens(&self, world: u64) -> Option<Opens> {
        self.said.opened.as_ref().filter(|(on, _)| *on == world)?.1.as_ref().ok().copied()
    }

    /// The process is still at the level's newest open, or has not taken it.
    fn reading(&self, world: u64) -> bool {
        let status = &self.said.status;
        self.said.copies < self.edits.handed()
            || self
                .opens(world)
                .is_none_or(|opens| status.serial < opens.last || status.state == State::Opening || status.reading)
    }

    /// Why the picture lacks edits: their copy was not written, was refused
    /// or did not read.
    fn edits_why(&self) -> Option<&str> {
        let status = &self.said.status;
        let unread = status.why.as_deref().filter(|_| status.state == State::Ready);
        self.edits.why().or(self.said.copy.as_deref()).or(unread)
    }

    /// `edits` of `game.status`' `level_view`: whether the picture has them.
    fn edits_json(&self, world: u64) -> Value {
        let copied = self.edits.handed() > 0 && self.shows(world);
        let state = if self.edits.waiting() || (copied && self.reading(world)) {
            "waiting"
        } else if self.edits_why().is_some() {
            "failed"
        } else {
            "shown"
        };
        json!({"state": state, "why": self.edits_why()})
    }

    /// A first picture of the level at `world` is on its way.
    pub fn coming(&self, world: u64) -> bool {
        self.renderer.is_some() && self.sent.world == Some(world) && !self.shows(world) && self.failure().is_none()
    }

    /// Why the process has no picture of the level.
    pub fn failure(&self) -> Option<&str> {
        if let Some((_, why)) = &self.gave_up {
            return Some(why);
        }
        if let Some((_, Err(why))) = &self.said.opened {
            return Some(why);
        }
        (self.said.status.state == State::Failed).then(|| self.said.status.why.as_deref().unwrap_or("the level did not open"))
    }

    /// `game.status`' `level_view`.
    pub fn json(&self, world: u64) -> Value {
        let status = &self.said.status;
        let state = if !self.enabled {
            "off"
        } else if self.failure().is_some() {
            "failed"
        } else if self.renderer.is_none() {
            "none"
        } else if !self.said.connected {
            "starting"
        } else if self.shows(world) {
            "ready"
        } else {
            "opening"
        };
        json!({
            "state": state,
            "why": self.failure(),
            "pid": self.pid(),
            "log": self.log(),
            "stage": status.stage,
            "reading": status.reading,
            "size": status.size,
            "frames": status.frames,
            "first_ms": status.first_ms,
            "whole_ms": status.whole_ms,
            "kept": status.kept,
            "settled": status.settled,
            "gaps": status.gaps,
            "bodies": status.bodies,
            "bodies_missing": status.missing.len(),
            "edits": self.edits_json(world),
            "refused": self.said.refused,
        })
    }

    /// The camera the picture is drawn from, sent at once when it moved.
    pub fn look_from(&mut self, camera: &Camera, now: Instant) {
        // Before the level is asked for there is nothing to look at.
        if self.sent.world.is_none() {
            return;
        }
        let aspect = self.sent.size.filter(|[_, h]| *h > 0).map_or(DEFAULT_ASPECT, |[w, h]| w as f32 / h as f32);
        let pose = self.compare.view().map(|(pose, _)| pose).or_else(|| Pose::of(camera, aspect));
        let Some(pose) = pose.filter(|p| self.sent.pose != Some(*p)) else { return };
        self.expect_capture_draw();
        let Some(renderer) = &mut self.renderer else { return };
        self.sent.pose = Some(pose);
        if renderer.own().is_some() {
            return;
        }
        renderer.put(Wanted { pose: Some(pose.params()), ..Default::default() });
        if let Some(picture) = &mut renderer.picture {
            picture.note_input(now);
        }
    }

    /// Ends the process.
    fn stop(&mut self) {
        self.renderer = None;
        self.sent = Sent::default();
        self.edits = Edits::default();
        self.said = Said::default();
        self.sizing = None;
        self.capture_from = 1;
    }

    /// Ends the process, and starts it again in the next turn from the
    /// binary the rebuild names, for the same level, camera and edits.
    pub fn restart(&mut self) {
        self.stop();
        (self.gave_up, self.ends, self.due, self.last_end) = (None, 0, None, None);
    }

    /// Read the new lightmaps through the edited copy of the open level.
    pub(crate) fn light_baked(&mut self) {
        if self.renderer.is_some() {
            self.edits.light_baked();
        }
    }

    /// Whether the process has answered on its socket.
    pub fn is_connected(&self) -> bool {
        self.renderer.is_some() && self.said.connected
    }

    pub fn is_running(&self) -> bool {
        self.renderer.is_some()
    }

    /// Why the process started by [`Self::restart`] has no picture to give:
    /// it ended, or the level did not open in it.
    pub fn restart_failure(&self) -> Option<&str> {
        self.last_end.as_deref().or(self.failure())
    }

    /// Once a frame: the renderer follows the open level. `size` is the
    /// World's pane in pixels.
    fn step(&mut self, app: &mut App, size: Option<[u32; 2]>, now: Instant) {
        if !self.enabled {
            return;
        }
        if app.session.source().is_none() || app.session.map_name().is_none() {
            // The level is closed: its textures go with the process.
            self.stop();
            (self.gave_up, self.ends, self.due) = (None, 0, None);
            return;
        }
        let world = app.session.world_rev();
        if self.asked.is_none_or(|(on, _)| on != world) {
            self.asked = Some((world, now));
            self.last_end = None;
        }
        if self.gave_up.as_ref().is_some_and(|(on, _)| *on != world) {
            (self.gave_up, self.ends, self.due, self.last_end) = (None, 0, None, None);
        }
        if let Some(why) = self.renderer.as_mut().and_then(Renderer::ended) {
            self.ended(app, world, &why, now);
        }
        if self.renderer.is_none() {
            if self.gave_up.is_some() || self.due.is_some_and(|at| now < at) {
                return;
            }
            let rebuilt = app.rebuild.run_instead(Part::Renderer).filter(|p| p.is_file()).map(Path::to_path_buf);
            if rebuilt.is_none() && self.program.is_none() && self.lent.0.is_none() {
                // The window lends its device with its next frame. With no
                // window there is one to make, and nobody to hold up.
                if !self.unwatched {
                    return;
                }
                match gfx::GfxContext::headless() {
                    Ok(ctx) => self.lent.0 = Some(ctx),
                    Err(e) => {
                        self.gave_up = Some((world, format!("no renderer here: {e}")));
                        return;
                    }
                }
            }
            self.starts += 1;
            let started = match (rebuilt.or_else(|| self.program.clone()), self.lent.0.clone()) {
                (Some(program), _) => {
                    app.rebuild.launched_from(Part::Renderer, &program);
                    Renderer::start(&program, &app.data_root(), self.starts)
                }
                (None, Some(ctx)) => Renderer::here(ctx),
                (None, None) => return,
            };
            match started {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(why) => {
                    app.log_only(format!("The level's picture without the game: {why}"));
                    self.gave_up = Some((world, why));
                    return;
                }
            }
            self.due = None;
        }
        self.said = self.renderer.as_ref().map(|p| p.control.said().clone()).unwrap_or_default();
        if let Some(own) = self.own() {
            self.said.status = own.status();
        }
        // A comparison is of the camera's picture.
        self.lenses.take_if(|l| now.saturating_duration_since(l.at) >= LENSES_FOR || self.compare.view().is_some());
        let size = self.lenses.as_ref().map(|l| l.size).or(size);
        self.tell(app, world, self.compare.view().map(|(_, size)| size).or(size), now);
        self.send_eyes(now);
        if self.is_here() {
            self.draw_behind(app, world, self.compare.view().map(|(_, size)| size).or(size), now);
            return;
        }
        if self.said.connected
            && let Some(renderer) = &mut self.renderer
        {
            renderer.keep_picture(now);
        }
        if self.reads_picture(world)
            && let Some(picture) = self.picture_mut()
        {
            picture.poll(now);
        }
        self.look_from(app.session.camera(), now);
    }

    /// ick's own picture where no pane draws it in this frame: until there
    /// is one of the level to put there, for the calls with no window, and
    /// for a comparison. What was read of the level is taken in either way.
    fn draw_behind(&mut self, app: &App, world: u64, size: Option<[u32; 2]>, now: Instant) {
        let placed = self.placed_since(now.checked_sub(PLACED_FOR).unwrap_or(now));
        let draws = !self.shows(world) || self.unwatched || self.compare.view().is_some() || self.reading(world) && !placed;
        if draws {
            self.sent.size = size.or(self.sent.size);
            self.look_from(app.session.camera(), now);
        }
        let Some(pose) = self.sent.pose else {
            // The level opens on a view of its own.
            let size = self.sent.size.unwrap_or([1280, 720]);
            self.draw_here(Seen { pose: None, eyes: Vec::new(), size: (size[0], size[1]) }, false, now);
            return;
        };
        let size = self.sent.size.unwrap_or([1280, 720]);
        self.draw_here(seen(pose, size), draws, now);
    }

    /// The process ended on its own: again after [`BACKOFF`], up to
    /// [`MAX_ENDS`] in a row.
    fn ended(&mut self, app: &mut App, world: u64, why: &str, now: Instant) {
        let steady = self.renderer.as_ref().is_some_and(|p| now.saturating_duration_since(p.started) >= STEADY);
        let log = self.log().map(|log| format!("; its log: {}", log.display())).unwrap_or_default();
        self.stop();
        self.ends = if steady { 1 } else { self.ends + 1 };
        let line = format!("Drawing the level stopped ({why}){log}");
        self.last_end = Some(line.clone());
        if self.ends >= MAX_ENDS {
            app.log_only(format!("{line}. Left alone until another level opens"));
            self.gave_up = Some((world, format!("drawing it stopped {} times: {why}", self.ends)));
        } else {
            app.log_only(format!("{line}. Starting it again"));
            self.due = Some(now + BACKOFF);
        }
    }

    /// What changed since the process was last told, all at once.
    fn tell(&mut self, app: &mut App, world: u64, size: Option<[u32; 2]>, now: Instant) {
        let mut wanted = Wanted::default();
        if self.sent.world != Some(world) {
            let Some(job) = Job::of(app) else { return };
            // The open clears the process's camera, placements, images,
            // ground and what the level wears.
            (self.sent.placements, self.sent.pose, self.sent.dress) = (None, None, Worn::default());
            self.sent.eyes.clear();
            self.turned = None;
            self.sent.air = Haze::default();
            self.sent.water = WaterDoc::default();
            self.sent.ground = false;
            self.sent.life = None;
            (self.sent.run, self.sent.run_at) = (None, None);
            self.sent.held = None;
            self.sent.spare = false;
            self.sent.plants.clear();
            self.sent.stood.clear();
            self.edits = Edits::default();
            self.sent.world = Some(world);
            wanted.open = Some((world, job));
        }
        let inputs = crate::app::environment::level_inputs(app, timeline::host_clock::Instant::now());
        let mut look = inputs.with_layers(&app.layers);
        if !app.run_takes_the_world() {
            look.bsps = app.areas.rendered.bsp_look();
        }
        if self.sent.look.as_ref() != Some(&look) {
            wanted.look = Some(look.clone());
            self.sent.look = Some(look);
        }
        if self.sent.dress != inputs.dressing {
            self.sent.dress = inputs.dressing.clone();
            wanted.dress = Some((world, inputs.dressing));
        }
        if self.sent.air != inputs.air {
            self.sent.air = inputs.air.clone();
            wanted.air = Some((world, inputs.air));
        }
        if !app.water.own_is(&self.sent.water) {
            self.sent.water = app.water.own_doc();
            wanted.water = Some((world, self.sent.water.clone()));
        }
        wanted.ground = Laid::of(&mut app.terrain, &mut self.sent.ground).map(|laid| (world, laid));
        wanted.plants = plants::Laid::of(app, &mut self.sent.plants).map(|laid| (world, laid));
        wanted.stood = stood::Stood::of(app, &mut self.sent.stood).map(|stood| (world, stood));
        let revision = app.session.placement_rev();
        if self.sent.placements != Some(revision) {
            self.sent.placements = Some(revision);
            wanted.place = Some((world, app.session.markers().iter().filter_map(Placement::of).collect()));
        }
        if let Some(living) = life(&app.creatures.life, self.sent.life, now) {
            self.sent.life = Some((app.creatures.life.serial(), now));
            wanted.life = Some((world, living));
        }
        if let Some((key, bodies)) = run(app.run_now(), self.sent.run, self.sent.run_at, now, || app.run_bodies()) {
            (self.sent.run, self.sent.run_at) = (key, Some(now));
            // It takes the place of what was in the hand.
            self.sent.held = None;
            wanted.bodies = Some((world, bodies));
        }
        if self.is_here() || size.is_some() && self.sent.size == size {
            // Each of ick's own frames has the size it is shown at, and a
            // pane can snap back before SIZE_SETTLE: no resize is due.
            self.sizing = None;
        } else if let Some(size) = size {
            let held = self.sizing.filter(|(s, _)| *s == size).unwrap_or((size, now));
            self.sizing = Some(held);
            if self.sent.size.is_none() || now.saturating_duration_since(held.1) >= SIZE_SETTLE {
                self.sizing = None;
                self.sent.size = Some(size);
                // The lens follows the pane's shape.
                self.sent.pose = None;
                wanted.size = Some(size);
            }
        }
        let spare = self.hidden.is_some_and(|at| now.saturating_duration_since(at) >= HIDDEN) || host_shell::machine().short_of_memory();
        if spare && !self.sent.spare && self.whole(world) {
            self.sent.spare = true;
            wanted.spare = true;
        }
        // The first picture is not held up by edits made before it.
        if self.shows(world) {
            let reading = self.reading(world);
            if let Some(renderer) = &self.renderer {
                self.edits.step(app, &self.said.status, reading, renderer.files.path(), now, &mut wanted);
            }
        }
        if wanted.open.as_ref().is_some_and(|(_, copy)| !copy.numbers.is_empty()) {
            // The copy has numbers of its own for what its map lacks.
            self.sent.placements = None;
        }
        if wanted.open.is_some() || wanted.look.is_some() || wanted.size.is_some()
            || wanted.dress.is_some() || wanted.air.is_some() || wanted.water.is_some()
        {
            self.expect_capture_draw();
        }
        if wanted.any()
            && let Some(renderer) = &self.renderer
        {
            renderer.put(wanted);
        }
    }
}

impl Play {
    /// Once a frame: the renderer's process follows the open level, and the
    /// game starting behind its picture is kept out of the way.
    pub(crate) fn drive_level_view(&mut self, app: &mut App, now: Instant) {
        crate::app::environment::level_docs::tick(app, timeline::host_clock::Instant::now());
        let mut view = std::mem::take(&mut app.pairing.level_view);
        if app.creatures_go(now) {
            crate::perf::keep_animating("creatures");
        }
        view.step(app, self.world_size, now);
        // The running game has the creatures of its own copy.
        let by_game = self.picture_shown(app) && self.game_has_the_world(app);
        view.has_world = !by_game;
        app.creatures.drawn = !by_game && view.shows(app.session.world_rev());
        // Where the game draws the World, the plants are as its last build
        // had them.
        app.place_tools.plants_drawn = if by_game { BTreeSet::new() } else { view.plants_drawn(app.session.world_rev()) };
        app.standing.solid = if by_game { BTreeSet::new() } else { view.stood_drawn(app.session.world_rev()) };
        let trouble = view.trouble();
        app.pairing.level_view = view;
        if app.problems.drawing != trouble {
            app.problems.drawing = trouble;
            let rows = app.level_drawing_rows();
            app.problems.replace_rows(crate::app::problems::DRAWING, rows);
        }
        app.refresh_bsp_pictures();
        compare::drive(app, now);
        self.drive_upkeep(app, now);

        let start = Start {
            idle: app.pairing.at_rest(),
            drawn: app.pairing.level_view.shows(app.session.world_rev()),
            asked: app.pairing.play_due.is_some(),
            // The level is up in the game: its first picture is next.
            loaded: self.is_paired() && self.map().is_some() && self.game_load().is_none(),
            shown: self.picture_shown(app),
            warm: self.upkeep.is_warm(),
        };
        self.priority.keep(self.child.as_ref().map(|c| c.id()), start.quiet());
    }

    /// Whether the World shows the running game's picture, once it has one:
    /// while somebody plays in it or watches it play (Play, Walk here, a
    /// Spartan, Try it, a film, a scene, a game ick did not start). Every
    /// edit is made over ick's own picture, whether a game runs or not. The
    /// game's stands in only while ick has none of the level.
    pub(crate) fn game_has_the_world(&self, app: &App) -> bool {
        let p = &app.pairing;
        if !p.level_view.shows(app.session.world_rev()) {
            return true;
        }
        // A run of the simulation is ick's to draw: the game has none of it.
        if app.run_takes_the_world() {
            return false;
        }
        let runs = match p.play_state {
            PlayState::Playing => !p.held,
            PlayState::Booting | PlayState::Warm => false,
            PlayState::Idle => !p.held && self.is_paired(),
        };
        runs || p.input.captured()
            || p.view.mode() != super::camera::Mode::Editor
            || self.trying.is_on()
            || self.film.is_some()
            || self.package_preview.is_some()
            || self.original.is_some()
            || app.cinematics.possessed.is_some()
            || app.cinematics.take.is_some()
    }

    /// Whether Play waits for the game at rest instead of refusing or
    /// starting a second one: the renderer shows the level, and the game is
    /// on its way or nothing holds its start.
    pub(super) fn play_waits(&self, app: &App) -> bool {
        let p = &app.pairing;
        if p.game_start() == GameStart::Never
            || !p.level_view.shows(app.session.world_rev())
            || !(p.play_state == PlayState::Idle || p.unplayed())
            || !(self.waiting == Waiting::Idle || self.waiting == Waiting::Launch && p.held)
            || p.walkthrough
            || p.mission.is_some()
        {
            return false;
        }
        if self.child.is_some() {
            p.held && p.start_failure.is_none() && self.own_document.as_deref() == app.session.map_name() && !self.rest_ready(app)
        } else {
            !self.link_open() && !self.is_paired()
        }
    }

    /// The game at rest shows the open level: Play can mount it.
    fn rest_ready(&self, app: &App) -> bool {
        app.pairing.held && self.waiting == Waiting::Idle && self.is_paired() && self.own_game() && self.map_match(app) == MapMatch::Same && self.picture_shown(app)
    }

    /// Something that needs the game before it is up: kept, and the game
    /// started where nothing starts it.
    pub(super) fn play_when_ready(&mut self, app: &mut App, request: Request, start_due: bool) {
        let world = app.session.world_rev();
        app.pairing.hold_next = false;
        app.pairing.game_wanted = Some(world);
        self.upkeep.needed(Instant::now());
        if self.child.is_none() && !start_due {
            self.retry_rest(app);
        }
        app.pairing.play_due = Some((world, request));
    }

    /// Why what waits for the game will not be served.
    fn play_due_off(&self, app: &App, world: u64) -> Option<String> {
        let p = &app.pairing;
        if world != app.session.world_rev() {
            return Some("Another level was opened before the game was ready".into());
        }
        if let Some(why) = &p.start_failure {
            return Some(why.clone());
        }
        if p.game_start() == GameStart::Never {
            return Some(super::pair::GAME_NEVER.into());
        }
        if p.run.is_stopped(app.session.map_name()) {
            return Some("The game was stopped before it was ready".into());
        }
        let on_its_way = p.play_state == PlayState::Idle || p.unplayed();
        (!on_its_way).then(|| "Something else was started in the game first".into())
    }

    /// What waits is asked for again once the game shows the level, and
    /// dropped, with the reason, when the start fails, is stopped or another
    /// level opens. The game it waits for starts at rest.
    pub(super) fn drive_play_due(&mut self, app: &mut App, now: Instant) {
        let Some((world, _)) = &app.pairing.play_due else { return };
        if let Some(why) = self.play_due_off(app, *world) {
            app.pairing.drop_play_due(&why);
            return;
        }
        // Whatever page is in front, the game's first picture is what the
        // wait is for.
        if let Some(picture) = app.pairing.picture.as_mut() {
            picture.show(now);
            picture.poll(now);
        }
        match self.package_wait(app, self.rest_ready(app)) {
            Ok(false) => {}
            Ok(true) => {
                if let Some((_, request)) = app.pairing.play_due.take() {
                    app.pairing.requests.push(request);
                }
            }
            Err(why) => {
                if let Some((_, request)) = app.pairing.play_due.take() {
                    app.pairing.trying.refused(&request, &why);
                }
                app.error(format!("The game: {why}"));
            }
        }
    }
}

/// How far the game at rest is, for whether it may start slowly.
#[derive(Clone, Copy, Debug)]
struct Start {
    /// It is held and nobody plays.
    idle: bool,
    /// The renderer's process shows the level: nobody waits for the game.
    drawn: bool,
    /// Play was asked for.
    asked: bool,
    loaded: bool,
    shown: bool,
    /// Nobody has needed it yet: the renderer's picture stays when it is up.
    warm: bool,
}

impl Start {
    fn quiet(&self) -> bool {
        self.idle && self.drawn && !self.asked && (self.warm || !self.loaded && !self.shown)
    }
}

/// The own game's priority: the system's background state while it starts
/// behind the renderer's picture, once per process. Only macOS lets it be
/// taken off again without privileges.
#[derive(Debug, Default)]
pub(super) struct Priority {
    game: Option<u32>,
    low: bool,
    /// Taken off, and never put on this process again.
    done: bool,
}

impl Priority {
    fn keep(&mut self, game: Option<u32>, quiet: bool) {
        self.keep_with(game, quiet, set_background);
    }

    fn keep_with(&mut self, game: Option<u32>, quiet: bool, mut set: impl FnMut(u32, bool) -> bool) {
        if self.game != game {
            *self = Self { game, ..Self::default() };
        }
        let Some(pid) = game else { return };
        if quiet && !self.low && !self.done {
            self.low = set(pid, true);
            self.done = !self.low;
        } else if !quiet && self.low {
            set(pid, false);
            (self.low, self.done) = (false, true);
        }
    }
}

/// Whether the system took it.
#[cfg(target_os = "macos")]
fn set_background(pid: u32, on: bool) -> bool {
    let state = if on { libc::PRIO_DARWIN_BG } else { 0 };
    // SAFETY: setpriority takes three numbers and touches no memory; a
    // process that has gone answers ESRCH.
    unsafe { libc::setpriority(libc::PRIO_DARWIN_PROCESS, pid, state) == 0 }
}

#[cfg(not(target_os = "macos"))]
fn set_background(_: u32, _: bool) -> bool {
    false
}

#[cfg(test)]
#[path = "level_view/own_tests.rs"]
mod own_tests;
#[cfg(test)]
#[path = "level_view/tests.rs"]
pub(super) mod tests;

impl App {
    /// A headless client may read the finished pictures between shell
    /// frames. The view and the API drain the same worker's replies.
    pub(crate) fn refresh_bsp_pictures(&mut self) {
        if self.scenario_bsps().is_empty() || (self.scenario_bsps().len() == 1 && self.bsp_atlas().is_none()) {
            self.bsp_cache.stop();
            return;
        }
        // The plan is made of the collision too, which comes after the level.
        if self.bsp_atlas().is_none() && self.reads_collision() {
            self.bsp_cache.stop();
            self.areas.rendered.pictures.pending = true;
            return;
        }
        let r = &mut self.areas.rendered;
        let events = self.bsp_cache.step(&mut self.session, r.pictures.atlas.clone(), r.current);
        r.pictures.pending = self.bsp_cache.drawing() && r.pictures.atlas.is_none();
        if !events.is_empty() || (self.bsp_cache.drawing() && r.pictures.open) {
            crate::perf::keep_drawing("BSP pictures");
        }
        for event in events {
            use bsp_cache::Event;
            match event {
                Event::Plan(atlas, layers) => {
                    let pictures = &mut self.areas.rendered.pictures;
                    pictures.install(atlas, layers);
                    if let Some((index, eye)) = pictures.entry.take()
                        && self.bsp_now() == Some(index) && self.session.camera().eye() == eye
                    {
                        self.frame_bsp(index);
                    }
                }
                Event::Ready(i, data) => self.areas.rendered.pictures.receive(i, data),
                Event::Failed(index, reason) => {
                    let reason = match index.and_then(|i| self.scenario_bsps().get(i).map(|b| b.plain())) {
                        Some(name) => format!("{name}: {reason}"),
                        None => format!("BSP pictures: {reason}"),
                    };
                    self.log_only(&reason);
                    self.areas.rendered.pictures.fail(index, reason);
                }
                Event::Warning(reason) => {
                    self.log_only(&reason);
                    self.areas.rendered.pictures.warn(reason);
                }
                Event::Done => {}
            }
        }
    }
}
