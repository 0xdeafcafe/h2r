//! The map and raw resource files behind the native render loaders.
//!
//! A live open serves every selector through the raw overlay
//! ([`vfs::RawOverlay::global`], docs/apps/studio/realtime-edits.md, "The edit
//! overlay"), so a world, model or image loaded after a live raw edit
//! decodes the edited bytes; and reads the `Map` itself through it, so the
//! tag metadata it decodes holds every live tag write too.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};

use assets::{Region, ResourceFiles};
use map::{Map, ResourceFile, TagId};
use level_light::relight::MapOrigin;
use native_render::load::Error;
use vfs::{FileSource, Vfs};

use crate::pad_speaker::SHARED_MAPS;

pub trait MapReader: Read + Seek + Send {}
impl<R: Read + Seek + Send> MapReader for R {}

pub type NativeMap = Map<Box<dyn MapReader>>;

/// The editor's replacement map is published but the guest has not loaded
/// it yet ([`open`]): a native job opens only the activated source. It is
/// a wait, not a failure; the job asks again (the world load,
/// `native_world_setup`), and the guest's reload of the new file starts a
/// new map generation.
#[derive(Debug)]
pub struct AwaitingActivation;

impl std::fmt::Display for AwaitingActivation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the editor map is waiting for guest activation")
    }
}

impl std::error::Error for AwaitingActivation {}

/// Whether `e` is [`AwaitingActivation`].
pub fn awaiting_activation(e: &(dyn std::error::Error + 'static)) -> bool {
    e.downcast_ref::<AwaitingActivation>().is_some()
}

/// A queued GPU pass can hold the last reference to an old map after
/// its replacement has started drawing. Its final release sends the
/// resources here to be destroyed away from the render thread.
pub type RetireQueue = mpsc::Sender<(timeline::setup::Stage, Box<dyn Send>)>;

thread_local! {
    static RETIRING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn retire_queue() -> std::io::Result<RetireQueue> {
    static QUEUE: Mutex<Option<RetireQueue>> = Mutex::new(None);
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(send) = queue.as_ref() {
        return Ok(send.clone());
    }
    let (send, receive) = mpsc::channel::<(timeline::setup::Stage, Box<dyn Send>)>();
    background::serve("native-map retire", receive, |batch| {
        // Set for the batch only: in the browser this is the page's thread.
        RETIRING.set(true);
        for (stage, payload) in batch {
            let _timer = stage.worker();
            drop(payload);
        }
        RETIRING.set(false);
        background::Flow::Continue
    })?;
    *queue = Some(send.clone());
    Ok(send)
}

struct RetiredPayload<T> {
    _payload: T,
    _pending: mem_watch::Gauge,
}

fn tracked_retirement(payload: impl Send + 'static) -> Box<dyn Send> {
    static RETIRING_PAYLOADS: mem_watch::Counter =
        mem_watch::Counter::new("native.map_retired_payloads");
    Box::new(RetiredPayload { _payload: payload, _pending: RETIRING_PAYLOADS.track(1) })
}

/// Call from Drop after detaching the payload's sender so the worker
/// destroys the payload directly.
pub fn retire<T: Default + Send + 'static>(send: RetireQueue, stage: timeline::setup::Stage, payload: &mut T) {
    if !RETIRING.try_with(std::cell::Cell::get).unwrap_or(false) {
        let _ = send.send((stage, tracked_retirement(std::mem::take(payload))));
    }
}

/// Disconnects a map slot on activation and destroys its payload on the
/// retire worker. Passes already handed to the renderer keep their own pins.
pub fn retire_owned(stage: timeline::setup::Stage, payload: impl Send + 'static) {
    if let Ok(send) = retire_queue() {
        let _ = send.send((stage, tracked_retirement(payload)));
    }
}

struct RetireFence(mpsc::Sender<()>);

impl Drop for RetireFence {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// Map builds take turns per lane, so each lane's scratch allocation
/// headroom holds one build at a time. Three lanes, by what their builds
/// share ([`Lane`]): the world (BSP, screen effects); the objects (object
/// definitions, first-person models), which compile through the process's
/// one object pass memo (`native_render::object_program::clear_pass_memo`,
/// emptied as an object load starts and ends), so one of them at a time;
/// and the light models, which open their own map and build their own
/// sections, programs and stage images, and share no state with either.
/// A long object preload then keeps neither the level nor the lights
/// waiting. Waits on a loader thread for an older build in the same lane
/// to leave and for detached resources to be destroyed.
pub fn begin_load(
    stage: timeline::setup::Stage,
    current: impl Fn() -> bool,
) -> Option<MutexGuard<'static, ()>> {
    let guard = lane(Lane::of(stage)).lock().unwrap_or_else(|e| e.into_inner());
    if !current() {
        return None;
    }
    // `None` means only that the map moved on. A retire queue that is gone
    // would end every load with nothing published, so it stops by name.
    let (done, wait) = mpsc::channel();
    let queue = retire_queue()
        .unwrap_or_else(|e| panic!("native-map: the retire queue did not start ({e})"));
    queue
        .send((stage, Box::new(RetireFence(done))))
        .expect("native-map: the retire queue ended");
    background::recv(&wait)
        .expect("native-map: the retire queue dropped a load's fence");
    current().then_some(guard)
}

/// The loader lane a stage's build waits in ([`begin_load`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    /// BSP, screen effects.
    World,
    /// Object definitions and first-person models: they share the object
    /// pass memo, which an object load empties, so they never overlap.
    Objects,
    /// The light passes' models (`native_lights_glue::models`): their own
    /// map reader, shader library and buffers, and no pass memo.
    Lights,
}

impl Lane {
    fn of(stage: timeline::setup::Stage) -> Self {
        use timeline::setup::Stage;
        match stage {
            Stage::World => Self::World,
            Stage::Lights => Self::Lights,
            // Objects and first person, and any stage that has not chosen
            // a lane of its own: the conservative one.
            _ => Self::Objects,
        }
    }
}

fn lane(lane: Lane) -> &'static Mutex<()> {
    static WORLD: Mutex<()> = Mutex::new(());
    static OBJECTS: Mutex<()> = Mutex::new(());
    static LIGHTS: Mutex<()> = Mutex::new(());
    match lane {
        Lane::World => &WORLD,
        Lane::Objects => &OBJECTS,
        Lane::Lights => &LIGHTS,
    }
}

/// Resolve a live datum by its map tag index when the salt differs.
pub fn tag_of(map: &NativeMap, datum: u32) -> Option<TagId> {
    if let Ok(tag) = map.tag(TagId(datum)) {
        return Some(tag.id);
    }
    map.tags()
        .iter()
        .find(|tag| tag.id.0 & 0xffff == datum & 0xffff)
        .map(|tag| tag.id)
}

/// Boot owns the mount. Render workers can borrow it until boot returns.
pub struct MountedVfs {
    data_root: std::path::PathBuf,
    vfs: Arc<Mutex<Vfs>>,
    rebind: Option<vfs::MapRebind>,
    active: Mutex<Option<ActiveSource>>,
    /// The file the game loaded the running map from.
    loaded: Mutex<Option<LoadedSlot>>,
    /// The running map's name, with or without a recorded path.
    running: Mutex<Option<String>>,
}

/// The running map's name and the VFS path of the file its cache slot was
/// copied from (`map_slots::active_file`): a disc map, a mod map in the
/// data partition's content store, a Forge build, or a rewritten file.
#[derive(Clone)]
struct LoadedSlot {
    name: String,
    path: String,
}

#[derive(Clone)]
struct ActiveSource {
    name: String,
    path: String,
    generation: Option<vfs::HostFile>,
}

static SOURCES: Mutex<Weak<MountedVfs>> = Mutex::new(Weak::new());

#[must_use]
pub fn mount(vfs: Arc<Mutex<Vfs>>, rebind: Option<vfs::MapRebind>, data_root: &std::path::Path) -> Arc<MountedVfs> {
    let sources = Arc::new(MountedVfs {
        data_root: data_root.to_owned(),
        vfs,
        rebind,
        active: Mutex::new(None),
        loaded: Mutex::new(None),
        running: Mutex::new(None),
    });
    *SOURCES.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&sources);
    sources
}

static CHECKOUT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Sets the checkout whose `content/` the game's built-in packages come
/// from (`content/sky`, `content/vr`, `content/lighting`): `h2 play` gives
/// the tree it was built from, so a game started from any directory (a lab
/// run) finds them. The first call wins.
pub fn set_checkout(root: std::path::PathBuf) {
    let _ = CHECKOUT.set(root);
}

/// `rel` (a built-in package, `content/sky`) under the checkout
/// [`set_checkout`] gave, else under the working directory.
pub fn checkout_path(rel: &str) -> std::path::PathBuf {
    CHECKOUT.get().map_or_else(|| std::path::PathBuf::from(rel), |root| root.join(rel))
}

/// The checkout [`set_checkout`] gave, else the working directory.
pub fn checkout() -> std::path::PathBuf {
    CHECKOUT.get().cloned().unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// The active boot's data root, including a command-line override.
pub fn data_root() -> Option<std::path::PathBuf> {
    let sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).upgrade()?;
    Some(sources.data_root.clone())
}

/// A file of the mounted VFS as the guest reads it, the disc's rewrites
/// applied: `None` without a mount or for a file the VFS does not have.
pub fn guest_file(path: &str) -> Option<Vec<u8>> {
    let sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).upgrade()?;
    read_from(&sources.vfs, path)
}

/// A file of `vfs` as the guest reads it. The VFS is held only to find
/// where the file is, never while it is read.
fn read_from(vfs: &Mutex<Vfs>, path: &str) -> Option<Vec<u8>> {
    let source = vfs.lock().unwrap_or_else(|e| e.into_inner()).file_source(path)?;
    read_source(source)
}

/// A VFS file's bytes: a host file's region, the memory it is served from,
/// or a region of the reader it is read through.
fn read_source(source: FileSource) -> Option<Vec<u8>> {
    match source {
        FileSource::Host(file) => {
            let mut reader = File::open(&file.path).ok()?;
            reader.seek(SeekFrom::Start(file.offset)).ok()?;
            let mut bytes = vec![0; usize::try_from(file.len).ok()?];
            reader.read_exact(&mut bytes).ok()?;
            Some(bytes)
        }
        FileSource::Memory(bytes) => Some(bytes.to_vec()),
        FileSource::Spliced(file) => file.read_all().ok(),
        FileSource::Stream(file) => file.read_all().ok(),
    }
}

/// Only the editor's activation observer publishes a private generation.
pub fn set_active_source(name: &str, path: Option<String>, generation: Option<vfs::HostFile>) {
    let Some(sources) = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).upgrade() else {
        return;
    };
    *sources.active.lock().unwrap_or_else(|e| e.into_inner()) = path.map(|path| ActiveSource {
        name: name.to_owned(), path, generation,
    });
}

/// Publishes the file the game loaded `name` from, at each game start, so
/// every native reader opens that file rather than a path guessed from the
/// name. `None` when the slot's source is not a map path.
pub fn set_loaded_slot(name: &str, path: Option<String>) {
    let Some(sources) = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).upgrade() else {
        return;
    };
    if path.is_none() {
        // Named, once per map: the readers then find the map by its name.
        static LOGGED: Mutex<String> = Mutex::new(String::new());
        let mut last = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
        if !last.eq_ignore_ascii_case(name) {
            logging::info!(target: "native_map", "{name}: the active slot recorded no map path; the readers guess <cdrom>\\maps\\{name}.map");
            *last = name.to_owned();
        }
    }
    *sources.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.to_owned());
    *sources.loaded.lock().unwrap_or_else(|e| e.into_inner()) =
        path.map(|path| LoadedSlot { name: name.to_owned(), path });
}

/// The running map's name, set at each game start: `None` before the
/// first or without a mount.
pub fn running_name() -> Option<String> {
    let sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).upgrade()?;
    sources.running.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The boot's mount, or why there is none: no boot has mounted one, or
/// the boot that did has returned (its guest ended, perhaps faulted)
/// while a loader queued behind another map build was still waiting.
fn mounted(sources: &Weak<MountedVfs>) -> Result<Arc<MountedVfs>, Error> {
    if let Some(sources) = sources.upgrade() {
        return Ok(sources);
    }
    if Weak::ptr_eq(sources, &Weak::new()) {
        Err("the map's VFS is not mounted".into())
    } else {
        Err("the game ended before the load ran; its VFS is unmounted".into())
    }
}

pub fn open(name: &str) -> Result<(NativeMap, ResourceFiles), Error> {
    open_with_origin(name).map(|(map, files, _)| (map, files))
}

/// Whether a first look at the VFS file `name` would wait for a store
/// level to resolve (`vfs::Vfs::resolves_on_use`, asked as a background
/// reader, which only looks): if so it is asked for (`vfs::Vfs::prepare`,
/// the level backend's worker resolves it off this lock) and this is true.
/// False when the file is ready, is no store level, or cannot be made
/// ready off the lock (the caller's open then resolves it, as before).
/// Holds the VFS lock for the look only, never across a resolve
/// (docs/games/h1/asset-store.md, "Resolved ahead").
pub fn level_waits(vfs: &Mutex<Vfs>, name: &str) -> bool {
    level_waits_for(vfs, name, false)
}

/// [`level_waits`], with the ask urgent when `player` (the player waits for
/// the level: `vfs::level_map::as_urgent`, a resolve at a load's priority)
/// and at background priority otherwise.
pub fn level_waits_for(vfs: &Mutex<Vfs>, name: &str, player: bool) -> bool {
    let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
    vfs::level_map::as_background_reader(|| {
        v.resolves_on_use(name)
            && if player { vfs::level_map::as_urgent(|| v.prepare(name)) } else { v.prepare(name) }
    })
}

/// `open()` once the file `name` is ready ([`level_waits`]), else `None`
/// (it is asked for, and the caller goes on without it).
pub fn when_ready<T>(vfs: &Mutex<Vfs>, name: &str, open: impl FnOnce() -> T) -> Option<T> {
    (!level_waits(vfs, name)).then(open)
}

/// The VFS file [`open`] reads map `name` from when it is not the running
/// one: an installed content map's, else the disc's.
fn other_map_file(vfs: &Mutex<Vfs>, name: &str) -> String {
    let content = vfs.lock().unwrap_or_else(|e| e.into_inner()).content_map_path(name);
    content.unwrap_or_else(|| format!("{}\\maps\\{name}.map", vfs::CDROM_DEVICE))
}

/// [`open`] for a map that is not the running one (a donor: the Forge
/// hologram material's `00a_introduction`), without waiting for it: `None`
/// while its store level resolves, which this asks for, so a later call
/// has it. The thread never holds the VFS lock across the resolve, as
/// [`open`] of a cold level does.
pub fn open_ready(name: &str) -> Result<Option<(NativeMap, ResourceFiles)>, Error> {
    let sources = mounted(&SOURCES.lock().unwrap_or_else(|e| e.into_inner()))?;
    let file = other_map_file(&sources.vfs, name);
    when_ready(&sources.vfs, &file, || open(name)).transpose()
}

/// Ask for map `name` ahead of an [`open_ready`]: its store level resolves
/// off every lock and is kept until read. Nothing when no VFS is mounted.
pub fn ask(name: &str) {
    let Ok(sources) = mounted(&SOURCES.lock().unwrap_or_else(|e| e.into_inner())) else {
        return;
    };
    let file = other_map_file(&sources.vfs, name);
    level_waits(&sources.vfs, &file);
}

/// The mounted game's VFS, when a boot has mounted one.
pub fn mounted_vfs() -> Option<Arc<Mutex<Vfs>>> {
    let sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).upgrade()?;
    Some(Arc::clone(&sources.vfs))
}

/// Resolve the world and its lighting policy from the very same slot.
pub fn open_with_origin(name: &str) -> Result<(NativeMap, ResourceFiles, MapOrigin), Error> {
    let sources = mounted(&SOURCES.lock().unwrap_or_else(|e| e.into_inner()))?;
    let (slot, active) = sources.sources_of(name);
    open_resolved(&sources.vfs, name, slot.as_deref(), active, true)
}

/// Writes custom map `name` to `out` byte for byte as [`open`] reads it: the
/// file its slot was loaded from (else the one the VFS serves by its
/// name), with the disc's rewrites applied (the package set's items laid
/// over a level, a store level's image included) and the live tag writes
/// over it. The game's lightmap bake reads this copy, so a bundle records
/// the loaded map's checksums and light state
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install").
/// How many bytes it wrote.
pub fn write_custom_map(name: &str, out: &mut dyn std::io::Write) -> Result<u64, Error> {
    let sources = mounted(&SOURCES.lock().unwrap_or_else(|e| e.into_inner()))?;
    let (slot, active) = sources.sources_of(name);
    write_resolved(&sources.vfs, name, slot.as_deref(), active, out)
}

fn write_resolved(
    vfs: &Mutex<Vfs>,
    name: &str,
    slot: Option<&str>,
    active: Option<ActiveSource>,
    out: &mut dyn std::io::Write,
) -> Result<u64, Error> {
    let (local, _, origin) = resolve(vfs, name, slot, active, true)?;
    origin.require_custom(name)?;
    Ok(copy_source(&local, name, true, out)?)
}

impl MountedVfs {
    /// The file the game loaded `name` from (its slot's path), and the
    /// editor's activated source of it, when they are `name`'s.
    fn sources_of(&self, name: &str) -> (Option<String>, Option<ActiveSource>) {
        let active = self.rebind.as_ref().filter(|r| r.has_ever_bound()).and_then(|_| {
            self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                .filter(|a| a.name.eq_ignore_ascii_case(name))
                .cloned()
        });
        // The running map is read from the file the game loaded it from.
        let slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .filter(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| s.path);
        (slot, active)
    }
}

pub fn open_from_vfs(
    vfs: &Mutex<Vfs>,
    name: &str,
) -> Result<(NativeMap, ResourceFiles), Error> {
    open_source_from_vfs(vfs, name, None)
}

pub fn open_source_from_vfs(
    vfs: &Mutex<Vfs>,
    name: &str,
    slot_source: Option<&str>,
) -> Result<(NativeMap, ResourceFiles), Error> {
    open_resolved(vfs, name, slot_source, None, false).map(|(map, files, _)| (map, files))
}

fn open_resolved(
    vfs: &Mutex<Vfs>,
    name: &str,
    slot_source: Option<&str>,
    active: Option<ActiveSource>,
    live: bool,
) -> Result<(NativeMap, ResourceFiles, MapOrigin), Error> {
    let _scope = mem_watch::scope("assets.tag_load");
    let (local, shared, origin) = resolve(vfs, name, slot_source, active, live)?;
    let map = match &local {
        FileSource::Host(file) => {
            let reader: Box<dyn MapReader> = Box::new(BufReader::new(File::open(&file.path)?));
            Map::from_region(served(reader, name, file.offset, live)?, file.offset, file.len)?
        }
        FileSource::Memory(bytes) => {
            let reader: Box<dyn MapReader> = Box::new(Cursor::new(Arc::clone(bytes)));
            Map::from_reader(served(reader, name, 0, live)?)?
        }
        FileSource::Spliced(file) => {
            let reader: Box<dyn MapReader> = Box::new(BufReader::new(file.reader()?));
            Map::from_reader(served(reader, name, 0, live)?)?
        }
        FileSource::Stream(file) => {
            let reader: Box<dyn MapReader> = Box::new(BufReader::new(file.reader()));
            Map::from_reader(served(reader, name, 0, live)?)?
        }
    };
    let mut files = ResourceFiles::new();
    register(&mut files, ResourceFile::Local, local)?;
    for (file, source) in shared {
        if let Some(source) = source {
            register(&mut files, file, source)?;
        }
    }
    if live {
        overlay(&mut files, name, vfs::RawOverlay::global());
    }
    Ok((map, files, origin))
}

/// A live open's metadata is the file's with the live tag writes over it:
/// `reader`, whose map starts at `base`, through the raw overlay.
fn served(reader: Box<dyn MapReader>, name: &str, base: u64, live: bool) -> std::io::Result<Box<dyn MapReader>> {
    if !live {
        return Ok(reader);
    }
    let name = crate::hot_glue::overlay_name(ResourceFile::Local, name);
    Ok(Box::new(vfs::OverlaidReader::new(reader, vfs::RawOverlay::global().clone(), &name, base)?))
}

/// `local`'s bytes as [`open_resolved`] reads them, from the map's start
/// to its end, into `out`.
fn copy_source(local: &FileSource, name: &str, live: bool, out: &mut dyn std::io::Write) -> std::io::Result<u64> {
    let (reader, base, len): (Box<dyn MapReader>, u64, Option<u64>) = match local {
        FileSource::Host(file) => (Box::new(BufReader::new(File::open(&file.path)?)), file.offset, Some(file.len)),
        FileSource::Memory(bytes) => (Box::new(Cursor::new(Arc::clone(bytes))), 0, None),
        FileSource::Spliced(file) => (Box::new(BufReader::new(file.reader()?)), 0, None),
        FileSource::Stream(file) => (Box::new(BufReader::new(file.reader())), 0, None),
    };
    let mut reader = served(reader, name, base, live)?;
    reader.seek(SeekFrom::Start(base))?;
    match len {
        Some(len) => std::io::copy(&mut reader.take(len), out),
        None => std::io::copy(&mut reader, out),
    }
}

/// The file [`open_resolved`] reads `name` from, and the shared maps'
/// ([`SHARED_MAPS`]).
type Resolved = (FileSource, [(ResourceFile, Option<FileSource>); SHARED_MAPS.len()], MapOrigin);

fn resolve(
    vfs: &Mutex<Vfs>,
    name: &str,
    slot_source: Option<&str>,
    active: Option<ActiveSource>,
    live: bool,
) -> Result<Resolved, Error> {
    let activated = active.as_ref().and_then(|a| a.generation.as_ref())
        .and_then(|file| file.generation.clone());
    let (local, search, shared) = {
        let mut mounted = vfs.lock().unwrap_or_else(|e| e.into_inner());
        let mut search = None;
        let from_active_slot = active.and_then(|a| {
            let custom = activated.is_some() || mounted.is_custom_map(&a.path);
            a.generation.map(FileSource::Host).or_else(|| mounted.file_source(&a.path)).map(|file| (file, custom))
        });
        let local = if let Some(file) = from_active_slot {
            Some(file)
        } else if let Some(path) = slot_source {
            // The recorded slot: the file the game (or the film) loaded.
            // A path the VFS cannot serve is an error, not a name to guess.
            let file = mounted.file_source(path)
                .or_else(|| mounted.host_file(path).map(FileSource::Host));
            if file.is_none() {
                return Err(format!("the map's file {path} is not found").into());
            }
            file.map(|f| (f, mounted.is_custom_map(path)))
        } else if let Some(path) = mounted.content_map_path(name) {
            mounted.file_source(&path).map(|f| (f, mounted.is_custom_map(&path)))
        } else {
            let dir = format!("{}\\maps", vfs::CDROM_DEVICE);
            let path = format!("{dir}\\{name}.map");
            let local = mounted.file_source(&path)
                .or_else(|| mounted.host_file(&path).map(FileSource::Host));
            if local.is_none() {
                search = Some(dir);
            }
            local.map(|f| (f, mounted.is_custom_map(&path)))
        };
        // Raw pointers select fixed DVD paths, independent of the loaded map's
        // name and any installed content with the same name.
        let shared = SHARED_MAPS.map(|(file, path)| (file, mounted.file_source(path)));
        (local, search, shared)
    };
    let (local, custom) = local.or_else(|| {
        let dir = search?;
        // Even listing the DVD can build every cold sandbox image under
        // a startup override. Probe the known starter slot first.
        let candidates = crate::map_override::incursion_base(name).into_iter().chain(
            std::iter::once_with(|| {
                let mut mounted = vfs.lock().unwrap_or_else(|e| e.into_inner());
                crate::map_override::disc_map_paths(&mut mounted, &dir)
            }).flatten(),
        );
        candidates.into_iter().find_map(|path| {
            let (file, candidate_custom) = {
                let mut mounted = vfs.lock().unwrap_or_else(|e| e.into_inner());
                (mounted.host_file(&path).map(FileSource::Host).or_else(|| mounted.file_source(&path))?, mounted.is_custom_map(&path))
            };
            // The foreground uses this VFS too. Release it before opening and
            // seeking a candidate, even when every map has a different name.
            crate::map_override::source_header_name(&file)
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                .then_some((file, candidate_custom))
        })
    }).ok_or("the map's file is not found")?;

    if live && let FileSource::Host(file) = &local
        && file.generation.is_some() && file.generation != activated
    {
        // The DVD can publish the replacement before the old guest world
        // stops drawing. Its native jobs may use only the activated source.
        return Err(Box::new(AwaitingActivation));
    }
    Ok((local, shared, if custom { MapOrigin::Custom } else { MapOrigin::Shipped }))
}

/// One file's view of the raw overlay, for `assets::ResourceFiles`.
struct Overlaid {
    overlay: vfs::RawOverlay,
    name: String,
}

impl assets::resource::ResourceOverlay for Overlaid {
    fn apply(&self, offset: u64, buf: &mut [u8]) {
        let served = buf.len();
        self.overlay.apply(&self.name, offset, buf, served);
    }
    fn end(&self) -> u64 {
        self.overlay.len(&self.name, 0)
    }
}

/// Serves `files`' four selectors through `overlay`, read at each read.
fn overlay(files: &mut ResourceFiles, map: &str, overlay: &vfs::RawOverlay) {
    for file in [
        ResourceFile::Local,
        ResourceFile::MainMenu,
        ResourceFile::Shared,
        ResourceFile::SinglePlayerShared,
    ] {
        files.set_overlay(file, Arc::new(Overlaid {
            overlay: overlay.clone(),
            name: crate::hot_glue::overlay_name(file, map),
        }));
    }
}

fn register(files: &mut ResourceFiles, file: ResourceFile, source: FileSource) -> assets::Result<()> {
    match source {
        FileSource::Host(f) => {
            let region = Region { path: f.path, base: f.offset, length: f.len };
            if f.generation.is_some() {
                files.set_pinned(file, region)
            } else {
                files.set(file, region)
            }
        }
        FileSource::Memory(bytes) => {
            files.set_bytes(file, bytes);
            Ok(())
        }
        FileSource::Spliced(spliced) => {
            files.set_source(file, Arc::new(Spliced::new(spliced)));
            Ok(())
        }
        FileSource::Stream(stream) => {
            files.set_source(file, Arc::new(Streamed(stream)));
            Ok(())
        }
    }
}

/// A spliced map's served bytes as a resource file, its base opened once.
struct Spliced {
    file: vfs::SplicedFile,
    open: Mutex<Option<vfs::SplicedSource>>,
}

impl Spliced {
    fn new(file: vfs::SplicedFile) -> Self {
        Self { file, open: Mutex::new(None) }
    }
}

impl assets::ResourceSource for Spliced {
    fn len(&self) -> u64 {
        self.file.len()
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if open.is_none() {
            *open = Some(self.file.open()?);
        }
        let source = open.as_mut().expect("opened above");
        content::patch::Source::read_exact_at(source, offset, buf)
    }
}

/// A region of a shared reader as a resource file: a map on the browser's
/// disc, read through the page's reader.
struct Streamed(vfs::StreamFile);

impl assets::ResourceSource for Streamed {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.0.read_exact_at(offset, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_override::tests::{Temp, named_map};

    /// A loader that runs after its boot returned names the ended game,
    /// not a VFS that was never there (a mod map's world load queued
    /// behind its object preload outlived a guest fault).
    #[test]
    fn an_open_after_the_boot_returned_names_the_ended_game() {
        let never = mounted(&Weak::new()).err().expect("no boot mounted a VFS");
        assert_eq!(never.to_string(), "the map's VFS is not mounted");
        let mount = mount_into(Arc::new(Mutex::new(Vfs::new())));
        let weak = Arc::downgrade(&mount);
        assert!(mounted(&weak).is_ok());
        drop(mount);
        let ended = mounted(&weak).err().expect("the boot dropped its mount");
        assert!(ended.to_string().contains("the game ended"), "{ended}");
    }

    /// The game's lightmap bake reads the map the native open reads: a
    /// level the package set's rewrite lays its items over (a converted
    /// Halo 1 level's image) has a new header checksum, and the copy the
    /// bake reads carries it, byte for byte as the open serves it, so the
    /// bundle's checksums are the ones the loader matches against.
    #[test]
    fn the_bake_copy_is_the_map_the_open_reads_with_its_rewrite() {
        const CHECKSUM: u64 = 0x2d0;
        struct Restamp;
        impl vfs::Rewrite for Restamp {
            fn wants(&self, path: &str) -> bool {
                path.to_ascii_lowercase().starts_with("maps\\")
            }
            fn rewrite(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
                unreachable!("the VFS asks for the streamed rewrite")
            }
            fn rewrite_streamed(
                &mut self,
                _: &str,
                source: &mut dyn content::patch::Source,
            ) -> std::io::Result<Option<vfs::Rewritten>> {
                let mut o = content::patch::Overlay::new(source.size());
                o.write(CHECKSUM, &0x5eed_c0de_u32.to_le_bytes());
                Ok(Some(vfs::Rewritten::Over(o)))
            }
        }
        let t = Temp::new();
        let disc_bytes = named_map("bakecopy");
        std::fs::write(t.0.join("maps/bakecopy.map"), &disc_bytes).unwrap();
        let mut v = Vfs::new();
        let disc = vfs::DirDiscBackend::open(&t.0).unwrap();
        v.mount(vfs::CDROM_DEVICE, vfs::RewriteBackend::new(disc, Restamp)).unwrap();
        let v = Mutex::new(v);
        let slot = format!("{}\\maps\\bakecopy.map", vfs::CDROM_DEVICE);

        let mut copy = Vec::new();
        let refusal = write_resolved(&v, "bakecopy", Some(&slot), None, &mut copy).unwrap_err();
        assert!(refusal.to_string().contains("cannot bake a retail map"));
        assert!(copy.is_empty());
        let (file, _, origin) = resolve(&v, "bakecopy", Some(&slot), None, true).unwrap();
        assert_eq!(origin, MapOrigin::Shipped, "a tag rewrite leaves the disc map shipped");
        let n = copy_source(&file, "bakecopy", true, &mut copy).unwrap();
        assert_eq!(n, copy.len() as u64);
        assert_eq!(copy.len(), disc_bytes.len(), "the rewrite keeps the map's length");
        let at = CHECKSUM as usize;
        assert_eq!(copy[at..at + 4], 0x5eed_c0de_u32.to_le_bytes(), "the copy is the rewritten map");
        assert_eq!(copy[..at], disc_bytes[..at]);
        assert_eq!(copy[at + 4..], disc_bytes[at + 4..]);

        let (opened, _, _) = open_resolved(&v, "bakecopy", Some(&slot), None, true).unwrap();
        let baked = Map::from_reader(Cursor::new(copy)).unwrap();
        assert_eq!(baked.header().checksum, opened.header().checksum, "the bake's checksum is the loader's");
        assert_eq!(baked.header().name, opened.header().name);
        let disc = Map::from_reader(Cursor::new(disc_bytes)).unwrap();
        assert_ne!(disc.header().checksum, opened.header().checksum, "the disc's file is another revision");

        // With no slot the VFS's file by the map's name, the same bytes.
        let mut by_name = Vec::new();
        let (file, _, _) = resolve(&v, "bakecopy", None, None, true).unwrap();
        copy_source(&file, "bakecopy", true, &mut by_name).unwrap();
        assert_eq!(Map::from_reader(Cursor::new(by_name)).unwrap().header().checksum, 0x5eed_c0de);
    }

    fn mount_into(vfs: Arc<Mutex<Vfs>>) -> Arc<MountedVfs> {
        Arc::new(MountedVfs {
            data_root: std::path::PathBuf::new(),
            vfs,
            rebind: None,
            active: Mutex::new(None),
            loaded: Mutex::new(None),
            running: Mutex::new(None),
        })
    }

    /// Holds `stage`'s lane on a thread of its own until the returned
    /// sender sends (or drops); returns once the lane is held.
    fn hold_lane(stage: timeline::setup::Stage) -> (mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (held, holding) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let guard = begin_load(stage, || true).expect("the held build is current");
            held.send(()).unwrap();
            let _ = finished.recv();
            drop(guard);
        });
        holding.recv().unwrap();
        (finish, thread)
    }

    /// Whether a build of `stage` started, on a thread of its own.
    fn try_lane(stage: timeline::setup::Stage) -> mpsc::Receiver<bool> {
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let started = begin_load(stage, || true).is_some();
            let _ = send.send(started);
        });
        receive
    }

    /// Exercise both lock orders in one test. Separate tests could run
    /// concurrently and each hold the lane the other awaits.
    #[test]
    fn world_and_light_model_loads_do_not_wait_behind_object_preloads() {
        use std::time::Duration;
        use timeline::setup::Stage;
        let (finish, preload) = hold_lane(Stage::Objects);
        let world = try_lane(Stage::World);
        assert_eq!(world.recv_timeout(Duration::from_secs(10)), Ok(true));
        let lights = try_lane(Stage::Lights);
        assert_eq!(lights.recv_timeout(Duration::from_secs(10)), Ok(true), "the lights waited behind the preload");
        let first_person = try_lane(Stage::Objects);
        assert!(first_person.recv_timeout(Duration::from_millis(200)).is_err(), "first person ran beside the preload's pass memo");
        finish.send(()).unwrap();
        preload.join().unwrap();
        assert_eq!(first_person.recv_timeout(Duration::from_secs(10)), Ok(true));

        let (finish, first) = hold_lane(Stage::Lights);
        let objects = try_lane(Stage::Objects);
        assert_eq!(objects.recv_timeout(Duration::from_secs(10)), Ok(true), "the objects waited behind the lights");
        let second = try_lane(Stage::Lights);
        assert!(second.recv_timeout(Duration::from_millis(200)).is_err(), "two light model builds ran at once");
        finish.send(()).unwrap();
        first.join().unwrap();
        assert_eq!(second.recv_timeout(Duration::from_secs(10)), Ok(true));
    }

    /// The lanes by stage: the pass memo's users share one, the light
    /// models and the world have their own, and a stage with no lane of
    /// its own takes the objects'.
    #[test]
    fn each_stage_waits_in_the_lane_of_what_it_shares() {
        use timeline::setup::Stage;
        assert_eq!(Lane::of(Stage::World), Lane::World);
        assert_eq!(Lane::of(Stage::Lights), Lane::Lights);
        assert_eq!(Lane::of(Stage::Objects), Lane::Objects);
        assert_eq!(Lane::of(Stage::Decorators), Lane::Objects);
        assert!(!std::ptr::eq(lane(Lane::Lights), lane(Lane::Objects)));
        assert!(!std::ptr::eq(lane(Lane::Lights), lane(Lane::World)));
        assert!(!std::ptr::eq(lane(Lane::Objects), lane(Lane::World)));
    }

    #[test]
    fn a_private_source_is_visible_to_native_jobs_only_after_activation() {
        let temp = Temp::new();
        let path = format!("{}\\maps\\level.map", vfs::CDROM_DEVICE);
        let edit = temp.0.join("level.map");
        std::fs::write(temp.0.join("maps/level.map"), named_map("level")).unwrap();
        std::fs::write(&edit, named_map("level")).unwrap();
        let mut vfs = Vfs::new();
        vfs.mount(vfs::CDROM_DEVICE, vfs::DirDiscBackend::open(&temp.0).unwrap()).unwrap();
        let binding = vfs::MapRebind::default();
        binding.attach(&mut vfs).unwrap();
        binding.prepare("level", "level", &edit, map::CacheType::Multiplayer, 0x0500_0000)
            .unwrap().reserve(&vfs).unwrap().commit();
        let generation = vfs.host_file(&path).unwrap();
        assert!(generation.generation.is_some());
        let vfs = Mutex::new(vfs);
        let mut old = ActiveSource { name: "level".into(), path, generation: None };
        let waiting = open_resolved(&vfs, "level", None, Some(old.clone()), true).err().unwrap();
        assert!(awaiting_activation(waiting.as_ref()), "{waiting}");
        assert!(open_resolved(&vfs, "level", None, None, true).is_err());
        old.generation = Some(generation);
        let (activated, _, _) = open_resolved(&vfs, "level", None, Some(old), true).unwrap();
        assert_eq!(activated.header().name, "level");
    }

    /// A mod or Forge map lives in the data partition's content store, under
    /// a name no `<cdrom>\maps\<name>.map` guess finds. The recorded slot
    /// path opens it; an unserved path is named in the error.
    #[test]
    fn a_mod_map_opens_from_the_file_its_slot_was_copied_from() {
        let temp = Temp::new();
        let name = "m-0123abcd-0123456789abcdef0123";
        let store = temp.0.join("$c/00112233aabbccdd");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join(format!("{name}.map")), named_map(name)).unwrap();
        let mut vfs = Vfs::new();
        vfs.mount(vfs::CDROM_DEVICE, vfs::DirDiscBackend::open(&temp.0).unwrap()).unwrap();
        let data = temp.0.join("data");
        let tdata = data.join(format!("TDATA/{:08X}", crate::new_maps::HALO2_TITLE));
        std::fs::create_dir_all(tdata.join("$c/00112233aabbccdd")).unwrap();
        std::fs::copy(
            store.join(format!("{name}.map")),
            tdata.join(format!("$c/00112233aabbccdd/{name}.map")),
        ).unwrap();
        vfs.mount(vfs::DATA_DEVICE, vfs::DirDiscBackend::open(&data).unwrap()).unwrap();
        let vfs = Mutex::new(vfs);
        // `recorded_file` keeps a `t:` path verbatim for the guest's drive
        // links, which this VFS has none of; `slot_file` is the same file by
        // its object name on the data partition.
        let slot = crate::map_slots::slot_file(&format!("t:\\$c\\00112233aabbccdd\\{name}.map"))
            .unwrap();
        // The name alone is the guess that failed.
        assert!(open_resolved(&vfs, name, None, None, false).is_err());
        let (map, _, _) = open_resolved(&vfs, name, Some(&slot), None, false).unwrap();
        assert_eq!(map.header().name, name);
        let missing = slot.replace("00112233aabbccdd", "ffffffffffffffff");
        let Err(e) = open_resolved(&vfs, name, Some(&missing), None, false) else {
            panic!("an unserved slot path opened");
        };
        assert!(e.to_string().contains("ffffffffffffffff"), "{e}");
    }

    /// A Forge or mod map installed from a package (`new_maps`) is served
    /// at `T:\$c\<offer>\<map>.map` as an overlay over its base, under
    /// the map's own header name. The slot path the game records, `t:`
    /// kept verbatim, opens it through the guest's drive link.
    #[test]
    fn a_package_map_opens_from_its_t_slot_path() {
        let t = Temp::new();
        let name = "m-7f9e2cb1-b02c9cff29e0ece2ed41";
        let offer = "4d530064ff9e2cb1";
        let base = named_map("base");
        let base_path = t.0.join("base.map");
        std::fs::write(&base_path, &base).unwrap();
        let mut edited = base.clone();
        edited[0x7f0] ^= 0xff;
        let patch = content::patch::diff(&base, &edited, "base");
        let root = t.0.join("packages");
        let dir = root.join("forged");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.ppf"), &patch.bytes).unwrap();
        let mut m = content::Manifest::retail("base", content_hash::Sha256::of(&base));
        m.patches.push(content::manifest::Layer {
            file: "a.ppf".into(),
            sha256: content_hash::Sha256::of(&patch.bytes),
        });
        std::fs::write(dir.join("manifest.toml"), m.to_toml()).unwrap();
        let package = content::Library::open(&root).packages()[0].clone();

        let cfg = vfs::Config::new(t.0.join("data"), crate::new_maps::HALO2_TITLE);
        let mut v = Vfs::with_storage(cfg.clone()).unwrap();
        v.create_standard_links(&cfg).unwrap();
        cfg.content_maps.replace([(
            format!("TDATA\\{:08X}\\$c\\{offer}\\{name}.map", crate::new_maps::HALO2_TITLE),
            vfs::ContentMap {
                package,
                base: Some(vfs::HostFile {
                    generation: None,
                    path: base_path,
                    offset: 0,
                    len: base.len() as u64,
                }),
                alias: Some(name.into()),
            },
        )]);
        let vfs = Mutex::new(v);
        let slot = format!("t:\\$c\\{offer}\\{name}.map");
        let (map, _, origin) = open_resolved(&vfs, name, Some(&slot), None, false).unwrap();
        assert_eq!(origin, MapOrigin::Custom);
        let mut copy = Vec::new();
        write_resolved(&vfs, name, Some(&slot), None, &mut copy).unwrap();
        assert_eq!(Map::from_reader(Cursor::new(copy)).unwrap().header().name, name);
        assert_eq!(map.header().name, name);
        let active = ActiveSource { name: name.into(), path: slot, generation: None };
        let (map, _, _) = open_resolved(&vfs, name, None, Some(active), true).unwrap();
        assert_eq!(map.header().name, name);
    }

    /// A guest file's bytes are the VFS's: a file of the disc's directory
    /// read from the host, and a rewritten one as its rewrite serves it.
    #[test]
    fn a_guest_file_is_read_as_the_vfs_serves_it() {
        struct Double;
        impl vfs::Rewrite for Double {
            fn wants(&self, path: &str) -> bool {
                path.ends_with("doubled")
            }
            fn rewrite(&mut self, _path: &str, original: &[u8]) -> Option<Vec<u8>> {
                Some(original.repeat(2))
            }
        }
        let t = Temp::new();
        let fonts = t.0.join("maps/fonts");
        std::fs::create_dir_all(&fonts).unwrap();
        std::fs::write(fonts.join("plain"), [1, 2, 3]).unwrap();
        std::fs::write(fonts.join("doubled"), [4, 5]).unwrap();
        let mut vfs = Vfs::new();
        let disc = vfs::DirDiscBackend::open(&t.0).unwrap();
        vfs.mount(vfs::CDROM_DEVICE, vfs::RewriteBackend::new(disc, Double)).unwrap();
        let mounted = Mutex::new(vfs);
        let path = |name: &str| format!("{}\\maps\\fonts\\{name}", vfs::CDROM_DEVICE);
        assert_eq!(read_from(&mounted, &path("plain")).unwrap(), [1, 2, 3], "as the directory holds it");
        assert_eq!(read_from(&mounted, &path("doubled")).unwrap(), [4, 5, 4, 5], "as the rewrite serves it");
        assert_eq!(read_from(&mounted, &path("missing")), None);
    }

    /// The browser's disc has no host path (the page reads it through one
    /// shared reader) and the content set rewrites mainmenu.map as an
    /// overlay over it. The native loaders open the map the game loaded,
    /// by its slot path, through the VFS: the overlay over the reader's
    /// region, not a host file.
    #[test]
    fn a_map_spliced_over_a_disc_with_no_host_path_opens_by_its_slot() {
        struct Page(Vec<u8>);
        impl vfs::ReadAt for Page {
            fn size(&self) -> u64 {
                self.0.len() as u64
            }
            fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
                let at = (offset as usize).min(self.0.len());
                let n = buf.len().min(self.0.len() - at);
                buf[..n].copy_from_slice(&self.0[at..at + n]);
                Ok(n)
            }
        }
        /// `maps\level.map` on the page's disc, and nothing else.
        struct PageDisc(Arc<Page>);
        impl vfs::Backend for PageDisc {
            fn read_only(&self) -> bool {
                true
            }
            fn stat(&mut self, path: &str) -> vfs::Result<vfs::Metadata> {
                let (len, attributes) = match path.to_ascii_lowercase().as_str() {
                    "" | "maps" => (0, vfs::ATTR_DIRECTORY),
                    "maps\\level.map" => (self.0.0.len() as u64, 0),
                    _ => return Err(vfs::Error::ObjectNameNotFound),
                };
                let basic = vfs::BasicInfo { attributes: attributes | vfs::ATTR_READONLY, ..Default::default() };
                Ok(vfs::Metadata { basic, end_of_file: len, allocation_size: len })
            }
            fn read_directory(&mut self, _: &str) -> vfs::Result<Vec<vfs::DirectoryEntry>> {
                Ok(vec![])
            }
            fn read_at(&mut self, _: &str, offset: u64, buf: &mut [u8]) -> vfs::Result<usize> {
                Ok(vfs::ReadAt::read_at(&*self.0, offset, buf).expect("in memory"))
            }
            fn volume_info(&mut self) -> vfs::Result<vfs::VolumeInfo> {
                Err(vfs::Error::NotSupported)
            }
            fn file_source(&mut self, path: &str) -> Option<FileSource> {
                self.stat(path).ok().filter(|m| !m.basic.is_directory())?;
                Some(FileSource::Stream(vfs::StreamFile::whole(self.0.clone())))
            }
        }
        /// Every map as an overlay over the disc's, its first byte written
        /// back as it was.
        struct Over;
        impl vfs::Rewrite for Over {
            fn wants(&self, path: &str) -> bool {
                path.to_ascii_lowercase().starts_with("maps\\")
            }
            fn rewrite(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
                unreachable!("the VFS asks for the streamed rewrite")
            }
            fn rewrite_streamed(
                &mut self,
                _: &str,
                source: &mut dyn content::patch::Source,
            ) -> std::io::Result<Option<vfs::Rewritten>> {
                let mut first = [0];
                source.read_exact_at(0, &mut first)?;
                let mut o = content::patch::Overlay::new(source.size());
                o.write(0, &first);
                Ok(Some(vfs::Rewritten::Over(o)))
            }
        }
        let disc = PageDisc(Arc::new(Page(named_map("level"))));
        let mut v = Vfs::new();
        v.mount(vfs::CDROM_DEVICE, vfs::RewriteBackend::new(disc, Over)).unwrap();
        let slot = format!("{}\\maps\\level.map", vfs::CDROM_DEVICE);
        assert!(v.host_file(&slot).is_none(), "the page's disc has no host path");
        assert!(matches!(v.file_source(&slot), Some(FileSource::Spliced(_))));
        let v = Mutex::new(v);
        let (map, _) = open_source_from_vfs(&v, "level", Some(&slot)).unwrap();
        assert_eq!(map.header().name, "level");
        let (map, _) = open_from_vfs(&v, "level").unwrap();
        assert_eq!(map.header().name, "level");
    }

    /// A live open's resource files read through the overlay: a
    /// replacement in the local map, one in a shared map, and an extent
    /// appended past the local map's end.
    #[test]
    fn resource_reads_serve_the_raw_overlay() {
        let t = Temp::new();
        let local = t.0.join("level.map");
        let shared = t.0.join("shared.map");
        std::fs::write(&local, [1u8; 32]).unwrap();
        std::fs::write(&shared, [2u8; 32]).unwrap();
        let mut files = ResourceFiles::new();
        let region = |path: &std::path::Path| Region { path: path.to_owned(), base: 0, length: 32 };
        files.set(ResourceFile::Local, region(&local)).unwrap();
        files.set(ResourceFile::Shared, region(&shared)).unwrap();
        let o = vfs::RawOverlay::new();
        overlay(&mut files, "Level", &o);
        o.put("level", 4, &[9, 9]);
        o.put("shared", 0, &[8]);
        let at = o.append("level", 32, &[7, 7], 16);
        assert_eq!(at, 32);
        assert_eq!(files.read(ResourceFile::Local, 3, 4).unwrap(), [1, 9, 9, 1]);
        assert_eq!(files.read(ResourceFile::Shared, 0, 2).unwrap(), [8, 2]);
        assert_eq!(files.length(ResourceFile::Local), Some(34));
        assert_eq!(files.read(ResourceFile::Local, 31, 3).unwrap(), [1, 7, 7]);
        o.clear();
        assert_eq!(files.read(ResourceFile::Local, 3, 4).unwrap(), [1, 1, 1, 1]);
        assert!(files.read(ResourceFile::Local, 32, 2).is_err());
    }

    #[test]
    fn direct_drive_sources_follow_the_guest_links_and_missing_sources_use_the_catalog() {
        let t = Temp::new();
        std::fs::write(t.0.join("maps/level.map"), named_map("disc")).unwrap();
        let mut vfs = Vfs::new();
        for drive in ["T", "W"] {
            let dir = t.0.join(drive);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("local.map"), named_map(drive)).unwrap();
            vfs.namespace.create_symbolic_link(
                &format!(r"\??\{drive}:"),
                &format!("{}\\{drive}", vfs::CDROM_DEVICE),
            ).unwrap();
        }
        vfs.mount(vfs::CDROM_DEVICE, vfs::DirDiscBackend::open(&t.0).unwrap()).unwrap();
        let vfs = Mutex::new(vfs);
        for (path, expected) in [
            (r"t:\local.map", "T"),
            (r"W:\local.map", "W"),
            (r"W:\missing.map", "disc"),
        ] {
            let active = ActiveSource {
                name: "level".into(),
                path: path.into(),
                generation: None,
            };
            let (map, _, _) = open_resolved(&vfs, "level", None, Some(active), true).unwrap();
            assert_eq!(map.header().name, expected);
        }
    }
}
