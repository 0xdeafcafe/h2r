//! Xbox object-manager storage, independent of guest memory and kernel ABI packing.
//!
//! See `docs/runtime/vfs/storage.md` for mappings, supported semantics, and the integration contract.
#![deny(unsafe_code)]

mod backend;
mod clone;
mod content_maps;
mod dir_disc;
mod disc;
mod host;
mod journal;
mod film_map;
#[cfg(unix)]
pub use film_map::DetachedMapReader;
pub use film_map::{FilmMap, FilmMapSource, ImmutableRead};
mod map_override;
mod memory;
mod packages;
mod path;
pub mod raw_store;
mod reads;
mod rewrite;
pub mod save_meta;
pub mod sim_store;
mod slot_view;
pub use slot_view::{RaisedSlot, SlotView, SlotViewError, ViewSource, open_source as open_view_source};
mod state;
mod status;
mod stream;
pub mod level_map;
pub mod store_map;
mod types;
mod package_files;
mod write_behind;
pub use write_behind::write_failures;

pub use backend::Backend;
pub use clone::clone_or_copy;
pub use content_maps::{ContentMap, ContentMaps};
pub use dir_disc::{AnyDisc, DirDiscBackend, open_disc, open_disc_with_mapping};
pub use disc::DiscBackend;
pub use host::{HostBackend, METADATA_STALE, flush_pending_metadata};
pub use journal::{FileReference, MAX_JOURNAL_BYTES};
pub use map_override::{
    MapGeneration, MapLease, MapOverrideBackend, MapOverrideNotice, MapRebind, OverlaidReader, OverlaySummary,
    PreparedMapRebind, RawOverlay, ReservedMapRebind,
};
pub use memory::MemoryBackend;
pub use packages::{PackageBackend, Scope as PackageScope};
pub use reads::PathReads;
pub use rewrite::{Chain, Rewrite, RewriteBackend, Rewritten};
pub use sim_store::SimStoreBackend;
pub use path::{Namespace, validate_fatx_name, validate_fatx_path, wildcard_matches};
pub use state::{MAX_CARRIED_BYTES, SavedFile, SavedView, StateError, VfsState};
pub use status::{Error, Result};
pub use stream::{ReadAt, StreamFile, StreamReader};
pub use store_map::StoreMapBackend;
pub use types::*;
pub use package_files::PackageFiles;

use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

pub const CDROM_DEVICE: &str = "\\Device\\CdRom0";
pub const DATA_DEVICE: &str = "\\Device\\Harddisk0\\Partition1";

/// Directory under a title's `T:` that holds installed content (downloaded or
/// installed from a disc), one subdirectory per offer.
pub const CONTENT_DIR: &str = "$c";

/// Name of a content package's directory: the 64-bit offer ID as 16 lowercase
/// hex digits, the `%016I64x` the title formats it with.
pub fn content_dir_name(offer_id: u64) -> String {
    format!("{offer_id:016x}")
}

/// An offer ID for `title_id`: the title ID in the high half, the title's own
/// content number in the low half.
pub fn offer_id(title_id: u32, content: u32) -> u64 {
    (u64::from(title_id) << 32) | u64::from(content)
}

#[derive(Debug, Clone)]
pub struct Config {
    pub data_root: PathBuf,
    pub title_id: u32,
    /// Retail utility area is selected from cache partitions 3..=5.
    pub utility_partition: u8,
    /// Additional logical space per cache partition for native campaign slots.
    pub extra_cache_bytes: u32,
    /// The tag store's levels, served by (level, sandbox)
    /// ([`level_map::LevelMapBackend`], docs/games/h1/asset-store.md "Build
    /// on load"): on the data partition at the paths its table names here;
    /// the boot lays the DVD's over the disc. `None` serves no store level.
    pub levels: Option<level_map::LevelServe>,
    /// Independent paths for installed multiplayer packages.
    pub content_maps: ContentMaps,
    /// Map packages (normally `<data>/maps`) served over the Multiplayer
    /// Map Pack's maps installed on the data partition
    /// ([`PackageBackend::over_map_pack`], docs/formats/content/maps.md "Importing a
    /// mod"); `None` serves the partition as it is.
    pub map_packages: Option<PathBuf>,
    /// Use read-only mappings for the immutable DVD, when possible.
    pub mmap_disc: bool,
    /// Serve eligible guest reads by installing private file pages.
    pub map_guest_reads: bool,
    /// Verified server copies, keyed by DVD filename or installed MapId.
    pub server_maps: Option<PathBuf>,
    /// Sim stores ([`sim_store`]): serve `maps\<map>.map` from this
    /// directory's `<map>.h2store` files instead of the disc. Maps with no
    /// store come from the disc as usual.
    pub sim_store: Option<PathBuf>,
    /// The tag store ([`store_map`], docs/tools/workspace/asset-store.md) whose maps
    /// are served as `maps\<name>.map` in place of the disc's, which are
    /// never read; a map the store lacks is a named error. `None` serves
    /// the disc's maps.
    pub store_maps: Option<PathBuf>,
    /// With [`Config::store_maps`]: the images of the levels the game's
    /// packages are laid over ([`store_map::Levels`]); `None` serves every
    /// level as the store has it.
    pub store_levels: Option<store_map::SharedLevels>,
    /// Seed directories for the cache volume N: ([`Vfs::seed_device`]).
    /// Each holds `disk/` (root files) and `metadata/` (their records, laid
    /// out as [`HostBackend`] stores them). Straight after the boot formats
    /// N:, their files are cloned in. Empty seeds nothing.
    pub cache_seed: Vec<PathBuf>,
    /// Keep N:'s slot files across its format at boot when the source each
    /// was copied from still has the identity it had
    /// ([`Vfs::format_cache_device`], docs/runtime/cache-slots-host-copy.md, "N: kept
    /// across launches"). Off formats N: as retail does.
    pub keep_cache_slots: bool,
    /// Slot files whose row capacity is past what their host files hold
    /// ([`RaisedSlot`], docs/runtime/cache-slots.md, "Rows past the host
    /// files"). Empty raises none.
    pub raised_slots: Vec<RaisedSlot>,
    /// The slot files the copy machine may bind as views of their sources
    /// (`cacheNNN.map`), each with its slot table row's capacity: a binding
    /// an earlier process persisted ([`SLOT_VIEWS`]) is restored only for a
    /// file here at the same capacity, and only with
    /// [`Config::keep_cache_slots`] (docs/runtime/cache-slots-host-copy.md,
    /// "Bound slots across launches"). Empty restores none.
    pub bindable_slots: Vec<(String, u64)>,
}

/// The environment variable `h2 sim batch` names its runs' N: seed
/// directories in ([`Config::cache_seed`]), joined as `PATH` is
/// (docs/runtime/cache-slots.md, "Sim batches: a warm N:").
pub const CACHE_SEED_ENV: &str = "H2_SIM_CACHE_SEED";

/// Under `<data>/metadata`: one record per slot file of the source it was
/// last filled from ([`Vfs::note_slot_source`]).
pub const SLOT_SOURCES: &str = "slot-sources";

/// Under `<data>/metadata`, beside [`SLOT_SOURCES`]: one record per slot
/// file bound as a view of its source ([`Vfs::bind_slot_view`]), laid out as
/// the slot-sources records are (`<volume>/<file>`), with the header overlay
/// beside it (`<file>.header`, [`SLOT_HEADER_LEN`] bytes).
pub const SLOT_VIEWS: &str = "slot-views";

/// Under `<data>/metadata`: whole-payload checksums of slot sources by
/// their identity and range ([`Vfs::slot_checksum`]).
pub const SLOT_CHECKSUMS: &str = "slot-checksums";

/// The version of the slot payload's recorded form, mixed into each
/// record's identity: a record made under another version is never kept, so
/// every kept slot is copied again once when the copy or the serving of maps
/// changes. Bump it with any change to what a slot file holds for a source.
pub const SLOT_FORMAT: u32 = 2;

/// How many spread windows of a slot's bytes its record digests, beside the
/// map header ([`SLOT_HEADER_LEN`]), and the size of each.
pub const SLOT_SAMPLE_WINDOWS: u64 = 16;
pub const SLOT_SAMPLE_WINDOW_LEN: usize = 4096;

/// A cache slot file's header, which the copy writes as zeros first and as
/// the map's header last (docs/runtime/cache-slots.md, "The slot files").
pub const SLOT_HEADER_LEN: usize = 0x800;

/// A cache slot file's name: `cache%03d.map`.
pub fn is_slot_file(name: &str) -> bool {
    let n = name.as_bytes();
    n.len() == 12
        && n[..5].eq_ignore_ascii_case(b"cache")
        && n[5..8].iter().all(u8::is_ascii_digit)
        && n[8..].eq_ignore_ascii_case(b".map")
}

/// The slot number of slot file `name` (`cache004.map` is `4`), or the name.
fn slot_number(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let n = n.trim_start_matches("cache").trim_end_matches(".map");
    n.parse::<u32>().map_or(name.to_owned(), |n| n.to_string())
}

/// A slot's binding as its record ([`SLOT_VIEWS`]) holds it, checked.
struct ViewRecord {
    /// The source's mount and path.
    source: usize,
    path: String,
    /// The source's identity as bound, without `v<SLOT_FORMAT>`.
    identity: String,
    capacity: u64,
    header: Box<[u8; SLOT_HEADER_LEN]>,
}

/// The header overlay beside the binding record `record`.
fn view_header_path(record: &std::path::Path) -> PathBuf {
    let mut path = record.as_os_str().to_owned();
    path.push(".header");
    PathBuf::from(path)
}

/// Removes the binding record `record` and its header overlay.
fn remove_view_record(record: &std::path::Path) {
    let _ = std::fs::remove_file(record);
    let _ = std::fs::remove_file(view_header_path(record));
}

impl Config {
    pub fn new(data_root: impl Into<PathBuf>, title_id: u32) -> Self {
        Self {
            data_root: data_root.into(),
            title_id,
            utility_partition: 5,
            extra_cache_bytes: 0,
            levels: None,
            content_maps: ContentMaps::default(),
            map_packages: None,
            mmap_disc: false,
            map_guest_reads: false,
            server_maps: None,
            sim_store: None,
            store_maps: None,
            store_levels: None,
            cache_seed: Vec::new(),
            keep_cache_slots: false,
            raised_slots: Vec::new(),
            bindable_slots: Vec::new(),
        }
    }
    /// Host directory behind `T:`: `<data_root>/disk/Partition1/TDATA/<TITLE>`.
    pub fn title_data_dir(&self) -> PathBuf {
        self.data_root
            .join("disk")
            .join("Partition1")
            .join("TDATA")
            .join(format!("{:08X}", self.title_id))
    }
    /// Host directory of one installed content package, `T:\$c\<offer id>`.
    /// See [`content_dir_name`] and docs/formats/content/map-pack.md.
    pub fn content_dir(&self, offer_id: u64) -> PathBuf {
        self.title_data_dir()
            .join(CONTENT_DIR)
            .join(content_dir_name(offer_id))
    }
    /// The layout under the host's app data directory:
    /// [`host_dirs::data`].
    pub fn for_title(title_id: u32) -> Result<Self> {
        let root = host_dirs::data().ok_or(Error::InvalidParameter)?;
        Ok(Self::new(root, title_id))
    }
}

/// Successful NtReadFile bytes for one mounted machine, including map loads.
#[derive(Default, Clone, Copy, Debug)]
pub struct GuestReadBytes {
    pub mapped: u64,
    pub copied: u64,
}

struct Mount {
    device: String,
    backend: Box<dyn Backend>,
}
struct Enumeration {
    entries: Vec<DirectoryEntry>,
    next: usize,
    pattern: String,
}
struct OpenFile {
    mount: usize,
    path: String,
    key: String,
    options: OpenOptions,
    position: u64,
    enumeration: Option<Enumeration>,
    delete_requested: bool,
    directory: bool,
    /// Created, overwritten, written or truncated through this object:
    /// reported as [`ChangeKind::Written`] at its last close.
    changed: bool,
}

/// Told about every file (not directory) the VFS opens; see
/// [`Vfs::set_open_observer`].
pub type OpenObserver = Box<dyn FnMut(&OpenedFile) + Send>;

/// Told about every file written and every file or directory removed; see
/// [`Vfs::set_change_observer`].
pub type ChangeObserver = Box<dyn FnMut(&Changed) + Send>;

/// One storage session and its NT file objects. Use one Vfs for all guest threads;
/// put a mutex around it in the kernel. Share checks span every alias within this instance.
#[derive(Default)]
pub struct Vfs {
    map_guest_reads: bool,
    read_copy_reasons: HashSet<&'static str>,
    guest_reads: GuestReadBytes,
    read_log: reads::ReadLog,
    extra_cache_bytes: u32,
    pub namespace: Namespace,
    mounts: Vec<Mount>,
    content_maps: ContentMaps,
    handles: BTreeMap<u64, u64>,
    objects: BTreeMap<u64, OpenFile>,
    pending: HashSet<(usize, String)>,
    cleanup_pending: HashSet<(usize, String)>,
    next_handle: u64,
    observer: Option<OpenObserver>,
    change_observer: Option<ChangeObserver>,
    /// [`Config::cache_seed`].
    cache_seed: Vec<PathBuf>,
    /// Where each slot file's source is recorded
    /// (`<data>/metadata/slot-sources`), and whether a cache format keeps
    /// the slots whose source is unchanged ([`Config::keep_cache_slots`]).
    slot_sources: Option<PathBuf>,
    keep_cache_slots: bool,
    /// The raw overlay reads serve through ([`RawOverlay::global`] unless
    /// [`Vfs::set_raw_overlay`] gave another).
    raw_overlay: Option<RawOverlay>,
    /// Large files open for writing that snapshots carry by reference
    /// (docs/runtime/snapshot/snapshots.md, "vfs and storage").
    journals: journal::Journals,
    /// Slot files served as views of their sources, by (mount, key)
    /// ([`Vfs::bind_slot_view`]).
    slot_views: BTreeMap<(usize, String), slot_view::BoundSlot>,
    /// [`Config::raised_slots`], by lowercased file name.
    raised_slots: BTreeMap<String, RaisedSlot>,
    /// [`Config::bindable_slots`], by lowercased file name.
    bindable_slots: BTreeMap<String, u64>,
}

/// A slot view's refusal, as the guest is given it: named on stderr, then
/// its NTSTATUS.
fn view_refused(e: SlotViewError) -> Error {
    eprintln!("vfs: {e}");
    e.status()
}
impl Vfs {
    /// Additional logical bytes across the three host-backed cache partitions.
    pub fn extra_disk_bytes(&self) -> u64 {
        3 * u64::from(self.extra_cache_bytes)
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes the snapshot journal holds: what changes since a capture
    /// overwrote in files carried by reference ([`FileReference`]), at most
    /// [`MAX_JOURNAL_BYTES`].
    pub fn journal_bytes(&self) -> u64 {
        self.journals.bytes()
    }

    /// This VFS's identity in the [`FileReference`]s it captures.
    pub fn journal_instance(&self) -> u64 {
        self.journals.instance()
    }

    /// Serves reads through `overlay` instead of the process's (tests).
    pub fn set_raw_overlay(&mut self, overlay: RawOverlay) {
        self.raw_overlay = Some(overlay);
    }

    fn raw_overlay(&self) -> &RawOverlay {
        self.raw_overlay.as_ref().unwrap_or_else(|| RawOverlay::global())
    }

    /// The map `path` on `mount` is served as through the raw overlay: an
    /// alias the hot-edit glue set for a cache slot file, while the overlay
    /// holds that map (docs/apps/studio/realtime-edits.md, "The edit overlay").
    fn overlaid(&self, mount: usize, path: &str) -> Option<String> {
        let overlay = self.raw_overlay();
        if overlay.is_empty() {
            return None;
        }
        let device = &self.mounts[mount].device;
        overlay.aliased(&if path.is_empty() { device.clone() } else { format!("{device}\\{path}") })
    }

    /// Standard hard disk layout: mounts the device objects only (`\\Device\\Harddisk0\\PartitionN`)
    /// and creates no drive-letter links. The kernel provides devices; XAPI creates D:/T:/U:/Z: itself
    /// and treats an existing T: as a fatal collision. Host tools that want the links call
    /// [`Vfs::create_standard_links`]. Callers may mount CDROM_DEVICE separately for a disc-less session.
    pub fn with_storage(config: Config) -> Result<Self> {
        if !(3..=5).contains(&config.utility_partition) {
            return Err(Error::InvalidParameter);
        }
        // Before anything opens U:'s files: a profile whose SaveMeta.xbx
        // was left damaged is made visible again (docs/platform/xapi/xapi.md
        // "Damaged save metadata").
        let udata = config
            .data_root
            .join("disk")
            .join("Partition1")
            .join("UDATA")
            .join(format!("{:08X}", config.title_id));
        match save_meta::repair_saves(&udata, &config.data_root) {
            Ok(done) => {
                for repair in done {
                    eprintln!("vfs: {repair}");
                }
            }
            Err(e) => eprintln!("vfs: damaged saves not repaired: {e}"),
        }
        let mut vfs = Self::new();
        vfs.map_guest_reads = config.map_guest_reads;
        vfs.extra_cache_bytes = config.extra_cache_bytes;
        vfs.content_maps = config.content_maps.clone();
        vfs.cache_seed = config.cache_seed.clone();
        vfs.slot_sources = Some(config.data_root.join("metadata").join(SLOT_SOURCES));
        vfs.keep_cache_slots = config.keep_cache_slots;
        vfs.set_raised_slots(config.raised_slots.clone());
        vfs.set_bindable_slots(config.bindable_slots.clone());
        for partition in 1..=5 {
            let name = format!("Partition{partition}");
            let mut backend = HostBackend::new(
                config.data_root.join("disk").join(&name),
                config.data_root.join("metadata").join(&name),
            )?
            .with_volume(
                name.clone(),
                partition,
                match partition {
                    1 => 5 * 1024 * 1024 * 1024,
                    2 => 500 * 1024 * 1024,
                    _ => 750 * 1024 * 1024 + u64::from(config.extra_cache_bytes),
                },
            );
            if partition == 1 {
                for base in ["TDATA", "UDATA"] {
                    for dir in [base.to_owned(), format!("{base}\\{:08X}", config.title_id)] {
                        match backend.stat(&dir) {
                            Ok(m) if m.is_directory() => {}
                            Ok(_) => return Err(Error::NotADirectory),
                            Err(Error::ObjectNameNotFound) => backend.create(&dir, true, 0)?,
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
            let device = format!("\\Device\\Harddisk0\\{name}");
            if partition == 1 {
                // The store's multiplayer levels sit over the packages, at
                // the content paths their table names.
                fn with_levels(
                    vfs: &mut Vfs,
                    device: &str,
                    levels: Option<&level_map::LevelServe>,
                    b: impl Backend + 'static,
                ) -> Result<()> {
                    match levels {
                        Some(l) => vfs.mount(
                            device,
                            level_map::LevelMapBackend::on_paths(
                                b,
                                l.root.clone(),
                                l.builds.clone(),
                                l.active.clone(),
                                l.paths.clone(),
                            ).with_preview(l.preview.clone()),
                        ),
                        None => vfs.mount(device, b),
                    }
                }
                let levels = config.levels.as_ref();
                match &config.map_packages {
                    Some(root) => {
                        let library = content::Library::open(root);
                        let packages =
                            PackageBackend::over_map_pack(backend, library, config.title_id);
                        with_levels(&mut vfs, &device, levels, packages)?
                    }
                    None => with_levels(
                        &mut vfs,
                        &device,
                        levels,
                        PackageFiles::new(backend).with_packages(
                            config.content_maps.clone(),
                            &config.data_root.join("maps"),
                            config.server_maps.clone(),
                        ),
                    )?,
                }
            } else {
                vfs.mount(&device, backend)?;
            }
        }
        Ok(vfs)
    }
    /// Creates D:, T:, U: and Z: for host tools that have no XAPI. Not for the boot or game path:
    /// XAPI creates these links and fails if T: already exists. Pass the `Config` given to
    /// `with_storage`; errors with `ObjectNameCollision` if any link exists already. Not atomic: links
    /// created before a failure are not rolled back.
    pub fn create_standard_links(&mut self, config: &Config) -> Result<()> {
        if !(3..=5).contains(&config.utility_partition) {
            return Err(Error::InvalidParameter);
        }
        for (drive, target) in [
            ('D', CDROM_DEVICE.to_owned()),
            (
                'Z',
                format!("\\Device\\Harddisk0\\Partition{}", config.utility_partition),
            ),
            (
                'T',
                format!("{DATA_DEVICE}\\TDATA\\{:08X}", config.title_id),
            ),
            (
                'U',
                format!("{DATA_DEVICE}\\UDATA\\{:08X}", config.title_id),
            ),
        ] {
            self.namespace
                .create_symbolic_link(&format!("\\??\\{drive}:"), &target)?;
        }
        Ok(())
    }
    pub fn with_disc(config: Config, disc: impl AsRef<std::path::Path>) -> Result<Self> {
        // Fail a bad image before creating persistent storage directories.
        // A directory holding the disc's files serves as well (tvOS).
        let disc = open_disc_with_mapping(disc, config.mmap_disc)?;
        let mut vfs = Self::with_storage(config)?;
        vfs.mount(CDROM_DEVICE, disc)?;
        Ok(vfs)
    }
    /// [`Vfs::with_disc`], with some of the disc's files served rewritten
    /// (see [`RewriteBackend`]). The image itself is never modified.
    pub fn with_disc_rewrite(
        config: Config,
        disc: impl AsRef<std::path::Path>,
        rewrite: impl Rewrite + 'static,
    ) -> Result<Self> {
        let disc = open_disc_with_mapping(disc, config.mmap_disc)?;
        let mut vfs = Self::with_storage(config)?;
        vfs.mount(CDROM_DEVICE, RewriteBackend::new(disc, rewrite))?;
        Ok(vfs)
    }
    /// Storage plus `disc` as the DVD: [`Vfs::with_disc`] for a disc backend
    /// already built (for example one wrapped in [`MapOverrideBackend`]).
    pub fn with_disc_backend(config: Config, disc: impl Backend + 'static) -> Result<Self> {
        let mut vfs = Self::with_storage(config)?;
        vfs.mount(CDROM_DEVICE, disc)?;
        Ok(vfs)
    }
    pub fn mount(&mut self, device: &str, backend: impl Backend + 'static) -> Result<()> {
        let device = path::object_name(device)?;
        if !device.to_ascii_lowercase().starts_with("\\device\\") {
            return Err(Error::ObjectNameInvalid);
        }
        if self.mounts.iter().any(|m| {
            path::prefix(&device, &m.device).is_some() || path::prefix(&m.device, &device).is_some()
        }) {
            return Err(Error::ObjectNameCollision);
        }
        self.mounts.push(Mount {
            device,
            backend: Box::new(backend),
        });
        Ok(())
    }
    /// Quick-format one mounted device (`\Device\Harddisk0\PartitionN`, exact name). For XAPI's
    /// cache volumes, which retail formats from raw sectors; here the backend empties itself.
    /// Fails with `SharingViolation`, changing nothing, while any file object on the volume is open.
    /// Any other failure also changes nothing: a failed format leaves the volume as it was.
    /// Symbolic links are left alone.
    pub fn format_device(&mut self, device: &str) -> Result<()> {
        let device = path::object_name(device)?;
        let index = self
            .mounts
            .iter()
            .position(|m| m.device.eq_ignore_ascii_case(&device))
            .ok_or(Error::ObjectPathNotFound)?;
        if self.objects.values().any(|f| f.mount == index)
            || self.pending.iter().any(|(m, _)| *m == index)
        {
            return Err(Error::SharingViolation);
        }
        self.slot_views.retain(|(m, _), _| *m != index);
        self.journals.forget_mount(index);
        self.mounts[index].backend.format()?;
        self.forget_slot_sources(index, &[]);
        if let Some(dir) = self.view_record_path(index, "x").and_then(|p| p.parent().map(PathBuf::from)) {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }
    /// Guards every mounted volume's writes: each writable volume reads and
    /// writes a private copy of itself under `scratch` until
    /// [`Vfs::end_guard`], and its real files, records and times are never
    /// written (a film plays without touching the player's profile or
    /// saves, docs/live/theater-state/theater-design.md "What the guest is given while a
    /// film plays"). Call it with no guest running. On a failure no volume
    /// stays guarded and `scratch` is gone.
    pub fn guard_writes(&mut self, scratch: &std::path::Path) -> Result<()> {
        for index in 0..self.mounts.len() {
            let dir = scratch.join(format!("mount{index}"));
            if let Err(e) = self.mounts[index].backend.guard_writes(&dir) {
                self.end_guard();
                let _ = std::fs::remove_dir_all(scratch);
                return Err(e);
            }
        }
        Ok(())
    }
    /// Drops what [`Vfs::guard_writes`] wrote; the real volumes are served
    /// again as they were.
    pub fn end_guard(&mut self) {
        for m in &mut self.mounts {
            m.backend.end_guard();
        }
    }
    /// What names the bytes of the file open as `handle` across processes
    /// ([`Backend::identity`]), with its volume and path. `None` when the
    /// backend cannot name them or the raw overlay edits the file.
    pub fn identity(&mut self, handle: Handle) -> Option<String> {
        let f = self.object(handle).ok()?;
        let (mount, path) = (f.mount, f.path.clone());
        self.identity_at(mount, &path)
    }
    fn identity_at(&mut self, mount: usize, path: &str) -> Option<String> {
        if self.overlaid(mount, path).is_some() || self.view_at(mount, path).is_some() {
            return None;
        }
        self.mounts[mount].backend.identity(path)
    }
    /// The record of slot file `path` on `mount`.
    fn slot_source_path(&self, mount: usize, path: &str) -> Option<PathBuf> {
        let volume = self.mounts[mount].device.rsplit('\\').next()?.to_ascii_lowercase();
        Some(self.slot_sources.as_ref()?.join(volume).join(path.to_ascii_lowercase().replace('\\', "_")))
    }
    /// The (offset, length) windows a slot's digest covers for a source of
    /// `len` bytes: the header, then [`SLOT_SAMPLE_WINDOWS`] windows at fixed
    /// fractions of the length (the first at 0, the last at the end).
    fn sample_windows(len: u64) -> Vec<(u64, usize)> {
        let mut windows = vec![(0, (SLOT_HEADER_LEN as u64).min(len) as usize)];
        let win = SLOT_SAMPLE_WINDOW_LEN as u64;
        for i in 0..SLOT_SAMPLE_WINDOWS {
            let at = len.saturating_sub(win) * i / (SLOT_SAMPLE_WINDOWS - 1);
            windows.push((at, win.min(len - at) as usize));
        }
        windows
    }
    /// The digest of the sample windows of a `len`-byte file `path` on
    /// `mount`, read through the backend (the bytes the VFS serves); `None`
    /// when a window does not read in full.
    fn sample_digest(&mut self, mount: usize, path: &str, len: u64) -> Option<String> {
        let mut hasher = content_hash::Hasher::default();
        hasher.update(&len.to_le_bytes());
        let backend = &mut self.mounts[mount].backend;
        for (at, n) in Self::sample_windows(len) {
            let mut buf = vec![0u8; n];
            let mut got = 0;
            while got < n {
                match backend.read_at(path, at + got as u64, &mut buf[got..]) {
                    Ok(0) | Err(_) => return None,
                    Ok(k) => got += k,
                }
            }
            hasher.update(&buf);
        }
        Some(hasher.finish().to_string())
    }
    /// Records that the cache slot file open as `slot` is being filled from
    /// the file open as `source`: its volume, path, identity (with
    /// [`SLOT_FORMAT`]) and the digest of a sample of the source's bytes as
    /// the VFS serves them now (the map header and [`SLOT_SAMPLE_WINDOWS`]
    /// windows). A source with no identity removes the record, so the slot
    /// is never kept. The copy machine's hook calls it as the payload starts
    /// (`game_core::map_copy`), after the slot's header was zeroed.
    pub fn note_slot_source(&mut self, slot: Handle, source: Handle) {
        let Ok(f) = self.object(slot) else { return };
        let (mount, path) = (f.mount, f.path.clone());
        let Some(record) = self.slot_source_path(mount, &path) else { return };
        let text = self.object(source).ok().map(|s| (s.mount, s.path.clone())).and_then(|(m, p)| {
            let id = self.identity_at(m, &p)?;
            let len = self.mounts[m].backend.stat(&p).ok()?.end_of_file;
            let digest = self.sample_digest(m, &p, len)?;
            Some(format!("{}\n{p}\nv{SLOT_FORMAT} {id}\n{len} {digest}\n", self.mounts[m].device))
        });
        let done = match text {
            Some(text) => record
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| content::store::write_atomic(&record, text.as_bytes())),
            None => match std::fs::remove_file(&record) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        };
        if let Err(e) = done {
            eprintln!("vfs: the source of {path} is not recorded ({e}); it is copied again next boot");
            let _ = std::fs::remove_file(&record);
        }
    }
    /// Why the record `text` of slot file `name` on `mount` does not hold
    /// now, or `None` when the slot may stay: the source's identity (with
    /// [`SLOT_FORMAT`]) is the recorded one, and the sample windows read from
    /// the source and from the slot file both digest to the recorded digest.
    fn slot_stale(&mut self, mount: usize, name: &str, text: &str) -> Option<String> {
        let mut lines = text.lines();
        let (Some(device), Some(path), Some(id), Some(sample)) =
            (lines.next(), lines.next(), lines.next(), lines.next())
        else {
            return Some("its record is not in this version's form".into());
        };
        let Some(source) = self.mounts.iter().position(|m| m.device.eq_ignore_ascii_case(device)) else {
            return Some(format!("its source volume {device} is not mounted"));
        };
        if self.identity_at(source, path).map(|now| format!("v{SLOT_FORMAT} {now}")).as_deref() != Some(id) {
            return Some(format!("{path} changed, or the slot was copied under another slot format"));
        }
        let Some((len, digest)) = sample.split_once(' ').and_then(|(l, d)| Some((l.parse::<u64>().ok()?, d))) else {
            return Some("its sample record is malformed".into());
        };
        if self.sample_digest(source, path, len).as_deref() != Some(digest) {
            return Some(format!("{path} reads differently from when it was copied"));
        }
        if self.sample_digest(mount, name, len).as_deref() != Some(digest) {
            return Some("the slot file's bytes differ from its source's".into());
        }
        None
    }
    /// The root files of `mount` whose recorded source has the identity
    /// it was copied with and whose bytes still match it
    /// ([`Vfs::slot_stale`]); each other record's slot is named on a line.
    /// The slots in `bound` are bound as views ([`Vfs::restorable_views`]):
    /// judged by their binding record and source, not by their host files
    /// (which hold a zeroed header), they are neither kept here nor named.
    fn unchanged_slots(&mut self, mount: usize, bound: &[String]) -> Vec<String> {
        let Some(dir) = self.slot_source_path(mount, "x").and_then(|p| p.parent().map(PathBuf::from)) else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut keep = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            if name.contains('_') || bound.iter().any(|b| b.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
            match self.slot_stale(mount, &name, &text) {
                None => keep.push(name),
                Some(why) => {
                    eprintln!("vfs: N: slot {} re-copied: {why}", slot_number(&name));
                }
            }
        }
        keep.sort();
        keep
    }
    /// [`Vfs::format_device`] for the cache volume N: at boot. With
    /// [`Config::keep_cache_slots`], the slot files whose recorded source
    /// ([`Vfs::note_slot_source`]) still has the same identity stay, with
    /// their records; everything else goes, as the format would make it.
    /// The game then reads their headers at boot as it reads Z:'s, and a
    /// map it copied last time is not copied again. A slot bound as a view
    /// of its source ([`SLOT_VIEWS`]) is judged by its binding record and
    /// its source's identity ([`Vfs::restorable_views`]), not by its host
    /// file: it stays, with its records, and is bound again when the title
    /// opens it. Returns the files kept, bound ones too. Without the
    /// switch, or on failure, nothing is kept and the records go with the
    /// files.
    ///
    /// The game's boot pass (`0x213970`) deletes every slot above the first
    /// slot file whose size is not its slot's capacity, and a slot file the
    /// format removed comes back empty. So each other slot file below the
    /// highest kept one ([`Vfs::blank_slots`]) stays too, at its size, with
    /// its 0x800-byte header zeroed: the boot reads it as an empty slot, as
    /// it reads one it has just resized, and keeps the slots above it.
    pub fn format_cache_device(&mut self, device: &str) -> Result<Vec<String>> {
        let device = path::object_name(device)?;
        let index = self
            .mounts
            .iter()
            .position(|m| m.device.eq_ignore_ascii_case(&device))
            .ok_or(Error::ObjectPathNotFound)?;
        if self.objects.values().any(|f| f.mount == index)
            || self.pending.iter().any(|(m, _)| *m == index)
        {
            return Err(Error::SharingViolation);
        }
        self.slot_views.retain(|(m, _), _| *m != index);
        // Bound slots stay with their host files and come back as views
        // when the title opens them (`restore_view`).
        let bound = self.restorable_views(index);
        let mut keep = if self.keep_cache_slots { self.unchanged_slots(index, &bound) } else { Vec::new() };
        keep.extend(bound.iter().cloned());
        keep.sort();
        let blank = self.blank_slots(index, &keep);
        self.journals.forget_mount(index);
        let both: Vec<String> = keep.iter().chain(&blank).cloned().collect();
        let result = self.mounts[index].backend.format_keeping(&both);
        let Ok(moved) = result else {
            self.forget_slot_sources(index, &[]);
            return result;
        };
        let mut kept = Vec::new();
        let mut blanked = Vec::new();
        for name in moved {
            if !blank.iter().any(|b| b.eq_ignore_ascii_case(&name)) {
                kept.push(name);
                continue;
            }
            let backend = &mut self.mounts[index].backend;
            let zeroed = backend.write_at(&name, 0, &[0u8; SLOT_HEADER_LEN]).and_then(|_| backend.flush(&name));
            match zeroed {
                Ok(()) => blanked.push(name),
                Err(e) => {
                    eprintln!("vfs: {name} could not be kept empty ({e:?}); the format removes it");
                    let _ = backend.remove(&name);
                }
            }
        }
        if !blanked.is_empty() {
            eprintln!(
                "vfs: {device}: kept {} empty (header zeroed), so the boot keeps the slots above",
                blanked.join(", ")
            );
        }
        self.forget_slot_sources(index, &kept);
        Ok(kept)
    }
    /// The root slot files of `mount` (`cacheNNN.map`) that are not in
    /// `keep` and sort below the highest slot file in it; none when `keep`
    /// names no slot file.
    fn blank_slots(&mut self, mount: usize, keep: &[String]) -> Vec<String> {
        let Some(highest) = keep.iter().filter(|n| is_slot_file(n)).map(|n| n.to_ascii_lowercase()).max() else {
            return Vec::new();
        };
        let Ok(entries) = self.mounts[mount].backend.read_directory("") else { return Vec::new() };
        let mut blank: Vec<String> = entries
            .into_iter()
            .filter(|e| !e.metadata.is_directory() && is_slot_file(&e.name))
            .map(|e| e.name)
            .filter(|n| n.to_ascii_lowercase() < highest && !keep.iter().any(|k| k.eq_ignore_ascii_case(n)))
            .collect();
        blank.sort();
        blank
    }
    /// The title deleted the file `path` on `mount`: a slot file with a
    /// source record loses it and is named, since a deleted slot is copied
    /// again (the boot's slot pass `0x213970` and the cache services'
    /// preferences check `0x2136c0` delete slots, docs/runtime/cache-slots.md).
    fn slot_removed(&self, mount: usize, path: &str) {
        let Some(record) = self.slot_source_path(mount, path) else { return };
        let Ok(text) = std::fs::read_to_string(&record) else { return };
        let _ = std::fs::remove_file(&record);
        let source = text.lines().nth(1).unwrap_or("?");
        eprintln!("vfs: the title deleted {}\\{path}, a cache slot copied from {source}", self.mounts[mount].device);
    }
    /// Sets [`Config::bindable_slots`] (for a VFS built without
    /// [`Vfs::with_storage`]). Replaces any given before.
    pub fn set_bindable_slots(&mut self, slots: Vec<(String, u64)>) {
        self.bindable_slots = slots.into_iter().map(|(n, c)| (n.to_ascii_lowercase(), c)).collect();
    }
    /// The binding record of slot file `path` on `mount` ([`SLOT_VIEWS`]).
    fn view_record_path(&self, mount: usize, path: &str) -> Option<PathBuf> {
        let volume = self.mounts[mount].device.rsplit('\\').next()?.to_ascii_lowercase();
        let root = self.slot_sources.as_ref()?.parent()?.join(SLOT_VIEWS);
        Some(root.join(volume).join(path.to_ascii_lowercase().replace('\\', "_")))
    }
    /// Writes the binding record of the bound slot at `key` on `mount`: its
    /// source's volume, path and identity (with [`SLOT_FORMAT`]), its
    /// capacity, and its header overlay. With [`Config::keep_cache_slots`]
    /// off, or a source with no identity, the slot keeps no record.
    fn persist_view(&self, mount: usize, key: &str) {
        let Some(record) = self.view_record_path(mount, key) else { return };
        let Some(bound) = self.slot_views.get(&(mount, key.to_owned())) else { return };
        let Some(id) = bound.view.identity().filter(|_| self.keep_cache_slots) else {
            remove_view_record(&record);
            return;
        };
        let (from, from_path) = &bound.source;
        let text = format!(
            "{}\n{from_path}\nv{SLOT_FORMAT} {id}\n{}\n",
            self.mounts[*from].device,
            bound.view.capacity()
        );
        let done = record
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| content::store::write_atomic(&view_header_path(&record), &bound.view.header()[..]))
            .and_then(|()| content::store::write_atomic(&record, text.as_bytes()));
        if let Err(e) = done {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!("vfs: the binding of {key} is not recorded ({e}); it is copied again next launch");
            }
            remove_view_record(&record);
        }
    }
    /// Removes the binding record of slot file `path` on `mount`, if any.
    fn forget_view_record(&self, mount: usize, path: &str) {
        if is_slot_file(path)
            && let Some(record) = self.view_record_path(mount, path)
        {
            remove_view_record(&record);
        }
    }
    /// The binding record of slot file `name` on `mount` as it stands now:
    /// `None` without one, else the record or why it no longer holds (the
    /// row's capacity, the source's volume or identity, the header).
    fn view_record(&mut self, mount: usize, name: &str) -> Option<std::result::Result<ViewRecord, String>> {
        let record = self.view_record_path(mount, name)?;
        let text = std::fs::read_to_string(&record).ok()?;
        let mut lines = text.lines();
        let (Some(device), Some(path), Some(id), Some(capacity)) = (lines.next(), lines.next(), lines.next(), lines.next())
        else {
            return Some(Err("its binding record is not in this version's form".into()));
        };
        let Ok(capacity) = capacity.parse::<u64>() else {
            return Some(Err("its binding record is malformed".into()));
        };
        let row = self.bindable_slots.get(&name.to_ascii_lowercase()).copied();
        if row != Some(capacity) {
            return Some(Err(match row {
                None => "slot views are off for it".into(),
                Some(row) => format!("its row is {row:#x} bytes now, not the {capacity:#x} it was bound at"),
            }));
        }
        let Some(source) = self.mounts.iter().position(|m| m.device.eq_ignore_ascii_case(device)) else {
            return Some(Err(format!("its source volume {device} is not mounted")));
        };
        let prefix = format!("v{SLOT_FORMAT} ");
        let Some(identity) = id.strip_prefix(&prefix) else {
            return Some(Err("it was bound under another slot format".into()));
        };
        if self.identity_at(source, path).as_deref() != Some(identity) {
            return Some(Err(format!("{path} changed or is gone")));
        }
        let header = std::fs::read(view_header_path(&record)).ok().and_then(|b| <[u8; SLOT_HEADER_LEN]>::try_from(b).ok());
        let Some(header) = header else {
            return Some(Err("its header overlay is missing".into()));
        };
        Some(Ok(ViewRecord {
            source,
            path: path.to_owned(),
            identity: identity.to_owned(),
            capacity,
            header: Box::new(header),
        }))
    }
    /// Binds the root slot file `path` on `mount` again from its record
    /// ([`SLOT_VIEWS`]), as the copy machine left it in an earlier process:
    /// the same source, capacity and header overlay, nothing copied. A
    /// record that no longer holds is removed and named once; the slot then
    /// reads as its host file does (a zeroed header: the game copies it).
    /// Nothing happens for a slot already bound or with no record, or with
    /// [`Config::keep_cache_slots`] off.
    fn restore_view(&mut self, mount: usize, path: &str) {
        if !self.keep_cache_slots || !is_slot_file(path) || self.view_at(mount, path).is_some() {
            return;
        }
        let Some(found) = self.view_record(mount, path) else { return };
        let slot_name = format!("{}\\{path}", self.mounts[mount].device);
        let bound = found.and_then(|r| {
            let map_name = format!("{}\\{}", self.mounts[r.source].device, r.path);
            let backing = self.mounts[r.source].backend.file_source(&r.path).ok_or("its source gives no file to read")?;
            let opened = slot_view::open_source(backing).map_err(|e| format!("{map_name} does not open: {e}"))?;
            if self.identity_at(r.source, &r.path).as_deref() != Some(r.identity.as_str()) {
                return Err(format!("{map_name} changed while it was opened"));
            }
            let mut view = SlotView::new(slot_name.clone(), map_name, Some(r.identity), opened, r.capacity)
                .map_err(|e| e.to_string())?;
            view.set_header(&r.header);
            Ok(slot_view::BoundSlot { view, source: (r.source, r.path) })
        });
        let slot = slot_number(path);
        match bound {
            Ok(bound) => {
                eprintln!("vfs: slot {slot}: bound ({slot_name} is a view of {}, nothing copied)", bound.view.map());
                self.slot_views.insert((mount, path.to_ascii_lowercase()), bound);
            }
            Err(why) => {
                eprintln!("vfs: slot {slot}: not bound again, it is copied: {why}");
                self.forget_view_record(mount, path);
            }
        }
    }
    /// The root slot files of `mount` whose binding record holds now
    /// ([`Vfs::view_record`]), sorted; every other record is removed and
    /// named. None, and every record removed, with
    /// [`Config::keep_cache_slots`] off.
    fn restorable_views(&mut self, mount: usize) -> Vec<String> {
        let Some(dir) = self.view_record_path(mount, "x").and_then(|p| p.parent().map(PathBuf::from)) else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
        let names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| is_slot_file(n))
            .collect();
        if !self.keep_cache_slots {
            let _ = std::fs::remove_dir_all(&dir);
            return Vec::new();
        }
        let mut keep = Vec::new();
        for name in names {
            match self.view_record(mount, &name) {
                Some(Ok(_)) => keep.push(name),
                Some(Err(why)) => {
                    eprintln!("vfs: slot {}: not bound again, it is copied: {why}", slot_number(&name));
                    self.forget_view_record(mount, &name);
                }
                None => self.forget_view_record(mount, &name),
            }
        }
        keep.sort();
        keep
    }
    /// Where the checksum stored under `key` lives ([`SLOT_CHECKSUMS`]).
    fn checksum_path(&self, key: &str) -> Option<PathBuf> {
        let mut hasher = content_hash::Hasher::default();
        hasher.update(key.as_bytes());
        Some(self.slot_sources.as_ref()?.parent()?.join(SLOT_CHECKSUMS).join(hasher.finish().to_string()))
    }
    /// A slot source's whole-payload checksum stored under `key` (the
    /// source's identity, with [`SLOT_FORMAT`], and the payload's range) by
    /// this process or an earlier one ([`Vfs::set_slot_checksum`]).
    pub fn slot_checksum(&self, key: &str) -> Option<u64> {
        let text = std::fs::read_to_string(self.checksum_path(key)?).ok()?;
        let (stored, xor) = text.trim_end().rsplit_once('\n')?;
        (stored == key).then(|| u64::from_str_radix(xor, 16).ok()).flatten()
    }
    /// Stores `xor` as the checksum under `key`, or with `None` forgets it.
    /// Without storage nothing is kept; a failed store is named once.
    pub fn set_slot_checksum(&self, key: &str, xor: Option<u64>) {
        let Some(path) = self.checksum_path(key) else { return };
        let done = match xor {
            Some(xor) => path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| content::store::write_atomic(&path, format!("{key}\n{xor:016x}\n").as_bytes())),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        };
        if let Err(e) = done {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!("vfs: a slot checksum is not stored ({e}); the next process reads its source again");
            }
        }
    }
    /// Removes `mount`'s slot records but those of `kept`.
    fn forget_slot_sources(&self, mount: usize, kept: &[String]) {
        let Some(dir) = self.slot_source_path(mount, "x").and_then(|p| p.parent().map(PathBuf::from)) else { return };
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for entry in entries.flatten() {
            if !entry.file_name().to_str().is_some_and(|n| kept.iter().any(|k| k == n)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    /// Serves the slot file open as `slot` as a view of the file open as
    /// `source` ([`SlotView`], docs/runtime/cache-slots.md, "Slot views"):
    /// `capacity` bytes long, its header a 0x800-byte overlay (zeros now),
    /// every byte past it the source's. Nothing is copied and the slot's
    /// host file is not touched while bound. The binding is by path, so it
    /// outlives `slot`'s handle; it ends with [`Vfs::unbind_slot_view`],
    /// an overwrite or deletion of the slot file, or a format of its
    /// volume. Binding again replaces it.
    ///
    /// The source is opened once, now, and held; its identity
    /// ([`Backend::identity`]) is recorded for [`Vfs::check_slot_views`].
    /// Fails, binding nothing, when either handle is a directory or the
    /// same file, the slot's volume is read-only, the raw overlay edits the
    /// source, the source's backend gives no [`FileSource`], the source
    /// changed while it was opened, or it (or the header) is longer than
    /// `capacity`.
    pub fn bind_slot_view(&mut self, slot: Handle, source: Handle, capacity: u64) -> Result<()> {
        let f = self.object(slot)?;
        let s = self.object(source)?;
        if f.directory || s.directory {
            return Err(Error::FileIsADirectory);
        }
        if (f.mount, &f.key) == (s.mount, &s.key) {
            return Err(Error::InvalidParameter);
        }
        let (mount, path, key) = (f.mount, f.path.clone(), f.key.clone());
        let (from, from_path) = (s.mount, s.path.clone());
        if self.mounts[mount].backend.read_only() {
            return Err(Error::MediaWriteProtected);
        }
        if self.overlaid(from, &from_path).is_some() {
            return Err(Error::NotSupported);
        }
        let name = |vfs: &Self, m: usize, p: &str| format!("{}\\{p}", vfs.mounts[m].device);
        let (slot_name, map_name) = (name(self, mount, &path), name(self, from, &from_path));
        let identity = self.identity_at(from, &from_path);
        let backing = self.mounts[from].backend.file_source(&from_path).ok_or(Error::NotSupported)?;
        let opened = slot_view::open_source(backing)?;
        if self.identity_at(from, &from_path) != identity {
            eprintln!("vfs: {slot_name} not bound: {map_name} changed while it was opened");
            return Err(Error::SharingViolation);
        }
        let view = SlotView::new(slot_name, map_name, identity, opened, capacity).map_err(view_refused)?;
        self.slot_views.insert((mount, key.clone()), slot_view::BoundSlot { view, source: (from, from_path) });
        self.persist_view(mount, &key);
        Ok(())
    }
    /// Ends the binding of the slot file open as `slot`
    /// ([`Vfs::bind_slot_view`]) and returns its view (its header with it).
    /// The slot's host file is served again as it is. `None` when it was
    /// not bound.
    pub fn unbind_slot_view(&mut self, slot: Handle) -> Option<SlotView> {
        let f = self.object(slot).ok()?;
        let (mount, path, key) = (f.mount, f.path.clone(), f.key.clone());
        let view = self.slot_views.remove(&(mount, key)).map(|b| b.view);
        self.forget_view_record(mount, &path);
        view
    }
    /// The view the slot file open as `slot` is served as, if bound.
    pub fn slot_view(&self, slot: Handle) -> Option<&SlotView> {
        let f = self.object(slot).ok()?;
        self.slot_views.get(&(f.mount, f.key.clone())).map(|b| &b.view)
    }
    /// Names every bound slot's source again ([`Backend::identity`]) and
    /// returns a [`SlotViewError::SourceChanged`] for each whose identity
    /// differs from the one bound ([`SlotView::check_identity`]). A changed
    /// view keeps serving its held source; the caller binds it again (or
    /// unbinds it). Empty when nothing changed.
    pub fn check_slot_views(&mut self) -> Vec<SlotViewError> {
        let keys: Vec<(usize, String)> = self.slot_views.keys().cloned().collect();
        let mut changed = Vec::new();
        for key in keys {
            let (from, from_path) = self.slot_views[&key].source.clone();
            let now = self.identity_at(from, &from_path);
            if let Some(bound) = self.slot_views.get_mut(&key)
                && let Err(e) = bound.view.check_identity(now)
            {
                changed.push(e);
            }
        }
        changed
    }
    /// The bound slot at `path` on `mount`, if any.
    fn view_at(&self, mount: usize, path: &str) -> Option<&SlotView> {
        if self.slot_views.is_empty() {
            return None;
        }
        self.slot_views.get(&(mount, path.to_ascii_lowercase())).map(|b| &b.view)
    }
    /// Sets the slot files whose row capacity is past what their host files
    /// hold ([`Config::raised_slots`], for a VFS built without
    /// [`Vfs::with_storage`]). Replaces any given before.
    pub fn set_raised_slots(&mut self, slots: Vec<RaisedSlot>) {
        self.raised_slots = slots.into_iter().map(|s| (s.file.to_ascii_lowercase(), s)).collect();
    }
    /// The raised slot `path` on `mount` is, when it is one and not bound:
    /// a root slot file of a writable volume ([`RaisedSlot`]).
    fn raised_at(&self, mount: usize, path: &str) -> Option<&RaisedSlot> {
        if self.raised_slots.is_empty() || path.contains('\\') || self.view_at(mount, path).is_some() {
            return None;
        }
        if self.mounts[mount].backend.read_only() {
            return None;
        }
        self.raised_slots.get(&path.to_ascii_lowercase())
    }
    /// `metadata` of `path` on `mount` as a bound slot's view answers it
    /// (the capacity as its length), or a raised slot's
    /// ([`RaisedSlot::guest_len`]).
    fn view_metadata(&self, mount: usize, path: &str, metadata: &mut Metadata) {
        let len = match (self.view_at(mount, path), self.raised_at(mount, path)) {
            (Some(view), _) => view.capacity(),
            (None, Some(raised)) if !metadata.is_directory() && raised.guest_len(metadata.end_of_file) != metadata.end_of_file => {
                raised.capacity
            }
            _ => return,
        };
        metadata.end_of_file = len;
        metadata.allocation_size = len.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE;
    }
    /// The backend's metadata for `path` on `mount`, a bound slot's length
    /// its capacity.
    fn stat_at(&mut self, mount: usize, path: &str) -> Result<Metadata> {
        let mut metadata = self.mounts[mount].backend.stat(path)?;
        self.view_metadata(mount, path, &mut metadata);
        Ok(metadata)
    }
    /// `entries` of the directory `dir` on `mount`, bound and raised slots'
    /// lengths as [`Vfs::view_metadata`] answers them.
    fn view_entries(&self, mount: usize, dir: &str, entries: &mut [DirectoryEntry]) {
        if self.slot_views.is_empty() && self.raised_slots.is_empty() {
            return;
        }
        for e in entries {
            let path = if dir.is_empty() { e.name.clone() } else { format!("{dir}\\{}", e.name) };
            self.view_metadata(mount, &path, &mut e.metadata);
        }
    }
    /// Replaces the seed directories [`Config::cache_seed`] gave (for a VFS
    /// built without [`Vfs::with_storage`]).
    pub fn set_cache_seed(&mut self, seed: Vec<PathBuf>) {
        self.cache_seed = seed;
    }
    /// Clones [`Config::cache_seed`]'s files and records into `device`, a
    /// volume just formatted (XAPI's mount of N:, `VfsStorage::mount_cache`).
    /// Returns how many files it placed; 0 with no seed. Fails, like a
    /// format, while a file is open on the volume. On any other failure it
    /// formats the volume again, so it is left empty as the boot's format
    /// left it, and returns the error.
    pub fn seed_device(&mut self, device: &str) -> Result<usize> {
        if self.cache_seed.is_empty() {
            return Ok(0);
        }
        let device = path::object_name(device)?;
        let index = self
            .mounts
            .iter()
            .position(|m| m.device.eq_ignore_ascii_case(&device))
            .ok_or(Error::ObjectPathNotFound)?;
        if self.objects.values().any(|f| f.mount == index)
            || self.pending.iter().any(|(m, _)| *m == index)
        {
            return Err(Error::SharingViolation);
        }
        self.journals.forget_mount(index);
        let backend = &mut self.mounts[index].backend;
        let mut placed = 0;
        for seed in &self.cache_seed {
            match backend.seed(seed) {
                Ok(n) => placed += n,
                Err(e) => {
                    let _ = backend.format();
                    return Err(e);
                }
            }
        }
        Ok(placed)
    }
    /// The mounted device `name` resolves into, after every symbolic link (including links into
    /// a subdirectory of a volume). Identifies the volume a drive letter really names.
    pub fn device_of(&self, name: &str) -> Result<&str> {
        let (index, _) = self.resolve(name)?;
        Ok(&self.mounts[index].device)
    }
    fn resolve(&self, name: &str) -> Result<(usize, String)> {
        let resolved = self.namespace.resolve(name)?;
        for (index, mount) in self.mounts.iter().enumerate() {
            if let Some(rest) = path::prefix(&resolved, &mount.device) {
                path::components(rest)?;
                return Ok((index, rest.to_owned()));
            }
        }
        Err(Error::ObjectPathNotFound)
    }
    fn object(&self, handle: Handle) -> Result<&OpenFile> {
        let id = self.handles.get(&handle.0).ok_or(Error::InvalidHandle)?;
        self.objects.get(id).ok_or(Error::InvalidHandle)
    }
    fn object_mut(&mut self, handle: Handle) -> Result<&mut OpenFile> {
        let id = self.handles.get(&handle.0).ok_or(Error::InvalidHandle)?;
        self.objects.get_mut(id).ok_or(Error::InvalidHandle)
    }
    fn allocate_handle(&mut self) -> Result<u64> {
        self.next_handle = self
            .next_handle
            .checked_add(1)
            .ok_or(Error::InvalidHandle)?;
        Ok(self.next_handle)
    }
    pub fn open(&mut self, name: &str, options: OpenOptions) -> Result<OpenResult> {
        self.open_allocated(name, options, 0)
    }
    /// Calls `observer` after every successful open of a file (not a
    /// directory), with the guard on this `Vfs` held: it must be quick and
    /// must not call back into the VFS. The controller-speaker sound index
    /// uses it to see which maps the game loads (docs/platform/audio/playstation-audio.md).
    /// `None` removes it.
    pub fn set_open_observer(&mut self, observer: Option<OpenObserver>) {
        self.observer = observer;
    }
    /// Calls `observer` when a change is finished, with the guard on this
    /// `Vfs` held (quick, and no calls back into the VFS):
    /// [`ChangeKind::Written`] at the last close of a file object that
    /// created, overwrote, wrote or truncated a file (after its cleanup,
    /// so the bytes are on the host), and [`ChangeKind::Removed`] when a
    /// deletion is carried out. Cloud saves watch U: with it
    /// (docs/live/cloud-saves/live-cloud-saves.md). `None` removes it.
    pub fn set_change_observer(&mut self, observer: Option<ChangeObserver>) {
        self.change_observer = observer;
    }
    fn report_change(&mut self, mount: usize, path: &str, kind: ChangeKind) {
        if let Some(observe) = self.change_observer.as_mut() {
            observe(&Changed {
                device: self.mounts[mount].device.clone(),
                path: path.to_owned(),
                kind,
            });
        }
    }
    /// Where the file `name` (any object name or link) sits on the host, as
    /// [`Backend::host_file`] says; `None` if it is not one contiguous host
    /// region or does not exist.
    pub fn host_file(&mut self, name: &str) -> Option<HostFile> {
        let (mount, path) = self.resolve(name).ok()?;
        if self.view_at(mount, &path).is_some() {
            return None;
        }
        self.mounts[mount].backend.host_file(&path)
    }
    /// The backing for `name` as mounted, when it can be read outside the VFS.
    pub fn file_source(&mut self, name: &str) -> Option<FileSource> {
        let (mount, path) = self.resolve(name).ok()?;
        if self.view_at(mount, &path).is_some() {
            return None;
        }
        self.mounts[mount].backend.file_source(&path)
    }
    /// The entries of the directory `name` (any object name or link), as
    /// its backend lists them: for host-side readers that look for a file
    /// by its contents (a map by its header's name), not for the guest.
    pub fn list_directory(&mut self, name: &str) -> Result<Vec<DirectoryEntry>> {
        let (mount, path) = self.resolve(name)?;
        let mut entries = self.mounts[mount].backend.read_directory(&path)?;
        self.view_entries(mount, &path, &mut entries);
        Ok(entries)
    }
    /// Which map exactly `name` serves, when it isn't the retail disc map:
    /// a map package's `MapId`, or a whole-file override's. `None` means
    /// retail (or not a map). See [`Backend::map_id`].
    pub fn map_id(&mut self, name: &str) -> Option<content::MapId> {
        let (mount, path) = self.resolve(name).ok()?;
        self.mounts[mount].backend.map_id(&path)
    }

    /// A user map package or whole-file override at the actual load path.
    /// Pass the resolved device or drive path, e.g. the path returned by
    /// [`Self::content_map_path`]. A Studio map retains its package identity
    /// even if its BSP includes a lightmap tag.
    /// Converted variants have a common list key derived from their game
    /// and source map, distinct from the selected file's MapId.
    pub fn is_custom_map(&mut self, name: &str) -> bool {
        if let Ok((mount, path)) = self.resolve(name)
            && self.mounts[mount].device.eq_ignore_ascii_case(DATA_DEVICE)
            && let Some(map) = self.content_maps.get(&path)
        {
            return map.package.list_key == map.package.id;
        }
        // Disc and store backends have no package identity. An ordinary
        // package rewrite of their tags leaves that identity unchanged.
        self.map_id(name).is_some()
    }

    /// The device path of an installed package with this short name, when unique.
    pub fn content_map_path(&self, name: &str) -> Option<String> {
        let path = self.content_maps.path_for_name(name)?;
        Some(format!("{DATA_DEVICE}\\{path}"))
    }

    /// The original map name used to group matches by base in telemetry.
    pub fn content_base_name(&self, name: &str) -> Option<String> {
        let path = self.content_maps.path_for_name(name)?;
        Some(self.content_maps.get(&path)?.package.manifest.base.map)
    }

    /// The base of the package at this device path. A DVD slot can share a
    /// filename with a package on the data partition.
    pub fn content_base_at(&self, name: &str) -> Option<String> {
        let (mount, path) = self.resolve(name).ok()?;
        if !self.mounts[mount].device.eq_ignore_ascii_case(DATA_DEVICE) {
            return None;
        }
        Some(self.content_maps.get(&path)?.package.manifest.base.map)
    }

    /// Look again at map packages (`<data>/maps`) on every mount, after
    /// one was installed or edited while the game runs: a map whose
    /// package changed is resolved again at its next open; a file open now
    /// keeps what it had. See [`Backend::rescan`]. The packages backend
    /// also notices changes by itself on each map open; this is for a
    /// writer that knows it just changed something.
    pub fn rescan_maps(&mut self) {
        for m in &mut self.mounts {
            m.backend.rescan();
        }
    }
    /// Whether a cached copy of `name` needs to be refreshed from its
    /// source (see [`Backend::map_changed`]).
    pub fn map_changed(&mut self, name: &str) -> bool {
        let Ok((mount, path)) = self.resolve(name) else {
            return false;
        };
        self.mounts[mount].backend.map_changed(&path)
    }
    /// Whether a first look at `name` would resolve a map package for it,
    /// reading its whole base with this `Vfs` held (see
    /// [`Backend::resolves_on_use`]).
    pub fn resolves_on_use(&mut self, name: &str) -> bool {
        let Ok((mount, path)) = self.resolve(name) else {
            return false;
        };
        self.mounts[mount].backend.resolves_on_use(&path)
    }
    /// Ask for `name`, which [`Vfs::resolves_on_use`] says a first look
    /// would wait for, to be made ready off this `Vfs`'s lock: true when
    /// that is under way (see [`Backend::prepare`]).
    pub fn prepare(&mut self, name: &str) -> bool {
        let Ok((mount, path)) = self.resolve(name) else {
            return false;
        };
        self.mounts[mount].backend.prepare(&path)
    }


    /// NtCreateFile's initial allocation hint, applied only on create/overwrite.
    /// It reserves logical volume capacity without changing the initial EOF.
    pub fn open_allocated(
        &mut self,
        name: &str,
        mut options: OpenOptions,
        allocation: u64,
    ) -> Result<OpenResult> {
        if name.ends_with('\\') {
            if options.directory == Some(false) {
                return Err(Error::InvalidParameter);
            }
            options.directory = Some(true);
        }
        self.open_resolved(self.resolve(name)?, options, allocation)
    }
    /// OBJECT_ATTRIBUTES.RootDirectory support. Absolute names must use open().
    pub fn open_relative(
        &mut self,
        directory: Handle,
        name: &str,
        options: OpenOptions,
    ) -> Result<OpenResult> {
        self.open_relative_allocated(directory, name, options, 0)
    }
    pub fn open_relative_allocated(
        &mut self,
        directory: Handle,
        name: &str,
        options: OpenOptions,
        allocation: u64,
    ) -> Result<OpenResult> {
        path::components(name)?;
        let root = self.object(directory)?;
        let (mount, root_path) = (root.mount, root.path.clone());
        if !self.mounts[mount].backend.stat(&root_path)?.is_directory() {
            return Err(Error::NotADirectory);
        }
        let joined = if root_path.is_empty() {
            name.to_owned()
        } else if name.is_empty() {
            root_path
        } else {
            format!("{root_path}\\{name}")
        };
        self.open_resolved((mount, joined), options, allocation)
    }
    fn open_resolved(
        &mut self,
        (mount, path): (usize, String),
        mut options: OpenOptions,
        allocation: u64,
    ) -> Result<OpenResult> {
        // A raised slot's host file reserves no more than it holds.
        let allocation = match self.raised_at(mount, &path) {
            Some(raised) => allocation.min(raised.held),
            None => allocation,
        };
        options.access = Access::from_nt(options.access.0)?;
        if options.share.0 & !7 != 0 || options.attributes & !(FATX_ATTRIBUTES | ATTR_NORMAL) != 0 {
            return Err(Error::InvalidParameter);
        }
        if options.delete_on_close
            && (path.is_empty()
                || options.attributes & ATTR_READONLY != 0
                || !options.access.contains(Access::DELETE))
        {
            return Err(Error::AccessDenied);
        }
        let key = path.to_ascii_lowercase();
        if self
            .pending
            .iter()
            .any(|(m, p)| *m == mount && path::prefix(&key, p).is_some())
        {
            return Err(Error::DeletePending);
        }
        let overwriting = matches!(
            options.disposition,
            CreateDisposition::Supersede
                | CreateDisposition::Overwrite
                | CreateDisposition::OverwriteIf
        );
        if overwriting && options.directory == Some(true) {
            return Err(Error::InvalidParameter);
        }
        if matches!(
            options.disposition,
            CreateDisposition::Overwrite | CreateDisposition::OverwriteIf
        ) && !options.access.contains(Access::WRITE)
        {
            return Err(Error::AccessDenied);
        }
        let existing = match self.mounts[mount].backend.stat(&path) {
            Ok(m) => Some(m),
            Err(Error::ObjectNameNotFound) => None,
            Err(e) => return Err(e),
        };
        if let Some(info) = &existing {
            if options.disposition == CreateDisposition::Create {
                return Err(Error::ObjectNameCollision);
            }
            if options.directory == Some(true) && !info.is_directory() {
                return Err(Error::NotADirectory);
            }
            if options.directory == Some(false) && info.is_directory() {
                return Err(Error::FileIsADirectory);
            }
            if overwriting && info.is_directory() {
                return Err(Error::FileIsADirectory);
            }
        } else if matches!(
            options.disposition,
            CreateDisposition::Open | CreateDisposition::Overwrite
        ) {
            return Err(Error::ObjectNameNotFound);
        }
        let read_only = self.mounts[mount].backend.read_only();
        if read_only
            && (existing.is_none()
                || overwriting
                || options.delete_on_close
                || options.access.0
                    & (Access::WRITE.0
                        | Access::APPEND.0
                        | Access::WRITE_ATTRIBUTES.0
                        | Access::DELETE.0)
                    != 0)
        {
            return Err(Error::MediaWriteProtected);
        }
        if existing
            .as_ref()
            .is_some_and(|info| info.basic.attributes & ATTR_READONLY != 0)
            && (options.access.0 & (Access::WRITE.0 | Access::APPEND.0 | Access::DELETE.0) != 0
                || overwriting)
        {
            return Err(Error::AccessDenied);
        }
        // Bidirectional checks: old share must permit new access, and new share must permit old access.
        // Overwrite/supersede also modify data even when a caller passes unusual rights.
        for old in self
            .objects
            .values()
            .filter(|f| f.mount == mount && f.key == key)
        {
            let checked_access =
                if existing.is_some() && options.disposition == CreateDisposition::Supersede {
                    options.access | Access::DELETE
                } else {
                    options.access
                };
            if checked_access.sharing() & !old.options.share.0 != 0
                || old.options.access.sharing() & !options.share.0 != 0
            {
                return Err(Error::SharingViolation);
            }
        }
        if options.delete_on_close
            && existing.as_ref().is_some_and(Metadata::is_directory)
            && !self.mounts[mount].backend.read_directory(&path)?.is_empty()
        {
            return Err(Error::DirectoryNotEmpty);
        }
        // Allocate the identity before the backend reserves capacity. Duplicate
        // handles keep this object identity until their last close.
        let handle = self.allocate_handle()?;
        let opened = (|| {
            Ok(if existing.is_some() {
                if overwriting {
                    self.journals.before(
                        self.mounts[mount].backend.as_mut(),
                        mount,
                        &key,
                        journal::Change::SetLen(0),
                    );
                    self.mounts[mount]
                        .backend
                        .overwrite_allocated(&path, allocation, handle)?;
                    let mut basic = self.mounts[mount].backend.stat(&path)?.basic;
                    basic.attributes = if options.disposition == CreateDisposition::Supersede {
                        (options.attributes & FATX_ATTRIBUTES & !ATTR_DIRECTORY) | ATTR_ARCHIVE
                    } else {
                        basic.attributes
                            | (options.attributes & FATX_ATTRIBUTES & !ATTR_DIRECTORY)
                            | ATTR_ARCHIVE
                    };
                    self.mounts[mount].backend.set_basic_info(&path, basic)?;
                    if options.disposition == CreateDisposition::Supersede {
                        CreateInformation::Superseded
                    } else {
                        CreateInformation::Overwritten
                    }
                } else {
                    CreateInformation::Opened
                }
            } else {
                self.journals.before(
                    self.mounts[mount].backend.as_mut(),
                    mount,
                    &key,
                    journal::Change::SetLen(0),
                );
                self.mounts[mount].backend.create_allocated(
                    &path,
                    options.directory == Some(true),
                    options.attributes,
                    allocation,
                    handle,
                )?;
                CreateInformation::Created
            })
        })();
        let information = match opened {
            Ok(information) => information,
            Err(error) => {
                let _ = self.mounts[mount].backend.release_allocation(&path, handle);
                return Err(error);
            }
        };
        // An overwritten slot file is its own again, empty.
        if matches!(information, CreateInformation::Superseded | CreateInformation::Overwritten) {
            self.slot_views.remove(&(mount, key.clone()));
        }
        self.handles.insert(handle, handle);
        let directory = existing
            .as_ref()
            .map_or(options.directory == Some(true), Metadata::is_directory);
        if !directory {
            self.mounts[mount].backend.opened(&path);
        }
        // A slot file bound in an earlier process is bound again as it is
        // opened (the boot's slot pass, `0x213970`); one made or emptied
        // here is its own file, and its binding record goes.
        if !directory && is_slot_file(&path) {
            if information == CreateInformation::Opened {
                self.restore_view(mount, &path);
            } else if !self.slot_views.contains_key(&(mount, key.clone())) {
                self.forget_view_record(mount, &path);
            }
        }
        if !directory && let Some(observe) = self.observer.as_mut() {
            let m = &mut self.mounts[mount];
            observe(&OpenedFile {
                device: m.device.clone(),
                path: path.clone(),
                host: m.backend.host_file(&path),
            });
        }
        self.objects.insert(
            handle,
            OpenFile {
                mount,
                path,
                key: key.clone(),
                options,
                position: 0,
                enumeration: None,
                delete_requested: false,
                directory,
                changed: !directory && information != CreateInformation::Opened,
            },
        );
        Ok(OpenResult {
            handle: Handle(handle),
            information,
        })
    }
    /// NtDuplicateObject: same file object, including position, search cursor and share reservation.
    pub fn duplicate(&mut self, handle: Handle) -> Result<Handle> {
        let object = *self.handles.get(&handle.0).ok_or(Error::InvalidHandle)?;
        let duplicate = self.allocate_handle()?;
        self.handles.insert(duplicate, object);
        Ok(Handle(duplicate))
    }
    pub fn close(&mut self, handle: Handle) -> Result<()> {
        let id = self.handles.remove(&handle.0).ok_or(Error::InvalidHandle)?;
        if self.handles.values().any(|object| *object == id) {
            return Ok(());
        }
        let object = self.objects.remove(&id).ok_or(Error::InvalidHandle)?;
        if !object.directory {
            self.mounts[object.mount].backend.closed(&object.path);
        }
        let key = (object.mount, object.key.clone());
        let write_access = !object.directory
            && object.options.access.0 & (Access::WRITE.0 | Access::APPEND.0) != 0;
        if let Err(error) = self.mounts[object.mount]
            .backend
            .cleanup(&object.path, write_access)
        {
            // The handle is already closed. Preserve close success; explicit flush is
            // the API for callers that need a synchronous durability error.
            eprintln!("vfs: file-object cleanup sync failed: {error}");
        }
        if let Err(error) = self.mounts[object.mount]
            .backend
            .release_allocation(&object.path, id)
        {
            eprintln!("vfs: allocation release failed: {error}");
        }
        if object.options.delete_on_close || object.delete_requested {
            self.pending.insert(key.clone());
            self.cleanup_pending.insert(key.clone());
        }
        if self.pending.contains(&key)
            && !self
                .objects
                .values()
                .any(|f| f.mount == object.mount && f.key == object.key)
        {
            self.journals.before(
                self.mounts[object.mount].backend.as_mut(),
                object.mount,
                &object.key,
                journal::Change::SetLen(0),
            );
            let result = self.mounts[object.mount].backend.remove(&object.path);
            self.pending.remove(&key);
            self.cleanup_pending.remove(&key);
            result?;
            self.slot_views.remove(&key);
            self.forget_view_record(object.mount, &object.path);
            self.slot_removed(object.mount, &object.path);
            self.report_change(object.mount, &object.path, ChangeKind::Removed);
            return Ok(());
        }
        if object.changed {
            self.report_change(object.mount, &object.path, ChangeKind::Written);
        }
        Ok(())
    }
    pub fn query_information(&mut self, handle: Handle) -> Result<FileInformation> {
        let file = self.object(handle)?;
        let (mount, path, position, access, pending) = (
            file.mount,
            file.path.clone(),
            file.position,
            file.options.access,
            self.pending.contains(&(file.mount, file.key.clone())),
        );
        Ok(FileInformation {
            metadata: self.stat_at(mount, &path)?,
            position,
            access,
            delete_pending: pending,
            device_path: if path.is_empty() {
                self.mounts[mount].device.clone()
            } else {
                format!("{}\\{path}", self.mounts[mount].device)
            },
        })
    }
    pub fn query_path(&mut self, path: &str) -> Result<Metadata> {
        let (mount, path) = self.resolve(path)?;
        self.stat_at(mount, &path)
    }
    /// For recording a sparse sim store: the exact ranges it can serve.
    pub fn map_ranges(&mut self, name: &str) -> Result<Option<Vec<(u64, u64)>>> {
        let (mount, path) = self.resolve(name)?;
        Ok(self.mounts[mount].backend.map_ranges(&path))
    }

    pub fn query_volume_information(&mut self, handle: Handle) -> Result<VolumeInfo> {
        let mount = self.object(handle)?.mount;
        self.mounts[mount].backend.volume_info()
    }
    pub fn set_position(&mut self, handle: Handle, position: u64) -> Result<()> {
        if position > i64::MAX as u64 {
            return Err(Error::InvalidParameter);
        }
        self.object_mut(handle)?.position = position;
        Ok(())
    }
    pub fn guest_read_bytes(&self) -> GuestReadBytes {
        self.guest_reads
    }

    /// What the guest read, by path (`wall.reads`).
    pub fn guest_path_reads(&self) -> BTreeMap<String, PathReads> {
        self.read_log.snapshot()
    }

    pub fn note_guest_copy(&mut self, bytes: usize) {
        self.guest_reads.copied += bytes as u64;
    }

    /// Try one NtReadFile before its ordinary bounded-copy loop. A refusal
    /// leaves the file position and the guest's bytes alone. Ordinary reads
    /// report backend errors (including sparse store misses) as usual.
    pub fn try_map_read(
        &mut self,
        handle: Handle,
        offset: Offset,
        length: usize,
        install: impl FnOnce(&ImmutableRead<'_>) -> std::result::Result<usize, &'static str>,
    ) -> Option<usize> {
        if !self.map_guest_reads || length == 0 {
            return None;
        }
        let file = self.object(handle).ok()?;
        if !file.path.as_bytes().get(file.path.len().saturating_sub(4)..)?.eq_ignore_ascii_case(b".map") {
            return None;
        }
        let (mount, path) = (file.mount, file.path.clone());
        let at = match offset {
            Offset::Current => file.position,
            Offset::Absolute(at) if at <= i64::MAX as u64 => at,
            _ => return None,
        };
        let result = if !file.options.access.contains(Access::READ)
            || file.options.access.0 & (Access::WRITE.0 | Access::APPEND.0) != 0 {
            Err("writable handle")
        } else if self.overlaid(mount, &path).is_some() {
            Err("raw overlay")
        } else if self.view_at(mount, &path).is_some() {
            Err("slot view")
        } else if length < 16 * 4096 {
            Err("short read")
        } else if let Ok(Some(source)) = self.mounts[mount].backend.film_source(&path) {
            match source.immutable_read(at, length) {
                Some(span) => install(&span).map(|mapped| (span.byte_len(), mapped)),
                None => Err("mutable, composed or noncontiguous source"),
            }
        } else {
            Err("no immutable file region")
        };
        match result {
            Ok((len, mapped)) => {
                self.object_mut(handle).expect("open during read").position = at + len as u64;
                if sim_store::record::enabled() {
                    sim_store::record::note(&self.mounts[mount].device, &path, at, len as u64);
                }
                self.guest_reads.mapped += mapped as u64;
                self.read_log.mapped(&path, len, mapped);
                self.note_guest_copy(len - mapped);
                Some(len)
            }
            Err(reason) => {
                self.read_log.refused(&path, reason);
                if self.read_copy_reasons.insert(reason) {
                    eprintln!("guest mapped read: copying {path} at {at} ({length} bytes): {reason}");
                }
                None
            }
        }
    }

    /// Synchronous I/O: both current and explicit successful reads update the file-object position.
    pub fn read(&mut self, handle: Handle, offset: Offset, buffer: &mut [u8]) -> Result<usize> {
        let file = self.object(handle)?;
        if !file.options.access.contains(Access::READ) {
            return Err(Error::AccessDenied);
        }
        let at = match offset {
            Offset::Current => file.position,
            Offset::Absolute(n) => n,
            Offset::EndOfFile => return Err(Error::InvalidParameter),
        };
        if at > i64::MAX as u64 {
            return Err(Error::InvalidParameter);
        }
        let (mount, path, key) = (file.mount, file.path.clone(), file.key.clone());
        let mut len = match self.slot_views.get_mut(&(mount, key)) {
            Some(bound) => bound.view.read_at(at, buffer).map_err(view_refused)?,
            None => self.mounts[mount].backend.read_at(&path, at, buffer)?,
        };
        // A raised slot reads zeros past its host file, up to its capacity.
        if len < buffer.len()
            && let Some(raised) = self.raised_at(mount, &path).cloned()
        {
            let host_len = self.mounts[mount].backend.stat(&path)?.end_of_file;
            let n = raised.read_len(at, buffer.len(), len, host_len);
            buffer[len..n].fill(0);
            len = n;
        }
        if let Some(map) = self.overlaid(mount, &path) {
            len = self.raw_overlay().apply(&map, at, buffer, len);
        }
        if len == 0 && !buffer.is_empty() {
            return Err(Error::EndOfFile);
        }
        if sim_store::record::enabled() {
            sim_store::record::note(&self.mounts[mount].device, &path, at, len as u64);
        }
        self.read_log.copied(&path, len);
        self.object_mut(handle)?.position = at + len as u64;
        Ok(len)
    }
    pub fn write(&mut self, handle: Handle, offset: Offset, buffer: &[u8]) -> Result<usize> {
        let file = self.object(handle)?;
        if file.options.access.0 & (Access::WRITE.0 | Access::APPEND.0) == 0 {
            return Err(Error::AccessDenied);
        }
        let (mount, path, key, position) = (
            file.mount,
            file.path.clone(),
            file.key.clone(),
            file.position,
        );
        let append_only = !file.options.access.contains(Access::WRITE);
        let at = if append_only || offset == Offset::EndOfFile {
            self.stat_at(mount, &path)?.end_of_file
        } else {
            match offset {
                Offset::Current => position,
                Offset::Absolute(n) => n,
                Offset::EndOfFile => unreachable!(),
            }
        };
        if at > i64::MAX as u64 {
            return Err(Error::InvalidParameter);
        }
        // A bound slot's view takes the write; its host file is untouched.
        if let Some(bound) = self.slot_views.get_mut(&(mount, key.clone())) {
            let len = bound.view.write_at(at, buffer).map_err(view_refused)?;
            // The header overlay changed: its record follows it.
            if at < SLOT_HEADER_LEN as u64 && len > 0 {
                self.persist_view(mount, &key);
            }
            let object = self.object_mut(handle)?;
            object.position = at + len as u64;
            object.changed |= len > 0;
            return Ok(len);
        }
        self.journals.before(
            self.mounts[mount].backend.as_mut(),
            mount,
            &key,
            journal::Change::Write {
                at,
                len: buffer.len() as u64,
            },
        );
        let len = self.mounts[mount].backend.write_at(&path, at, buffer)?;
        let object = self.object_mut(handle)?;
        object.position = at + len as u64;
        object.changed |= len > 0;
        Ok(len)
    }
    pub fn set_end_of_file(&mut self, handle: Handle, size: u64) -> Result<()> {
        let file = self.object(handle)?;
        if !file.options.access.contains(Access::WRITE) {
            return Err(Error::AccessDenied);
        }
        let (mount, path, key) = (file.mount, file.path.clone(), file.key.clone());
        if let Some(bound) = self.slot_views.get_mut(&(mount, key.clone())) {
            return bound.view.set_len(size).map_err(view_refused);
        }
        // A raised slot's capacity is its held length on the host.
        let size = match self.raised_at(mount, &path).cloned() {
            Some(raised) => raised.host_len(size, self.mounts[mount].backend.stat(&path)?.end_of_file),
            None => size,
        };
        self.journals.before(
            self.mounts[mount].backend.as_mut(),
            mount,
            &key,
            journal::Change::SetLen(size),
        );
        self.mounts[mount].backend.set_len(&path, size)?;
        self.object_mut(handle)?.changed = true;
        Ok(())
    }
    /// Full logical metadata replacement. Kernel merges zero/-1 NT sentinel fields first.
    pub fn set_basic_information(&mut self, handle: Handle, basic: BasicInfo) -> Result<()> {
        let file = self.object(handle)?;
        if !file.options.access.contains(Access::WRITE_ATTRIBUTES) {
            return Err(Error::AccessDenied);
        }
        let (mount, path) = (file.mount, file.path.clone());
        self.mounts[mount].backend.set_basic_info(&path, basic)
    }
    pub fn set_delete_pending(&mut self, handle: Handle, delete: bool) -> Result<()> {
        let file = self.object(handle)?;
        if !file.options.access.contains(Access::DELETE) {
            return Err(Error::AccessDenied);
        }
        let (mount, path, key) = (file.mount, file.path.clone(), file.key.clone());
        if delete {
            if path.is_empty() {
                return Err(Error::AccessDenied);
            }
            let metadata = self.mounts[mount].backend.stat(&path)?;
            if metadata.basic.attributes & ATTR_READONLY != 0 {
                return Err(Error::AccessDenied);
            }
            if metadata.is_directory()
                && !self.mounts[mount].backend.read_directory(&path)?.is_empty()
            {
                return Err(Error::DirectoryNotEmpty);
            }
        }
        self.object_mut(handle)?.delete_requested = delete;
        if delete {
            self.pending.insert((mount, key));
        } else if !self.cleanup_pending.contains(&(mount, key.clone()))
            && !self
                .objects
                .values()
                .any(|f| f.mount == mount && f.key == key && f.delete_requested)
        {
            self.pending.remove(&(mount, key));
        }
        Ok(())
    }
    pub fn flush(&mut self, handle: Handle) -> Result<()> {
        let file = self.object(handle)?;
        let (mount, path) = (file.mount, file.path.clone());
        if self.view_at(mount, &path).is_some() {
            return Ok(());
        }
        self.mounts[mount].backend.flush(&path)
    }
    /// Returns one entry, so kernel buffer overflow never consumes additional entries.
    /// The first expression is captured for the file object; later expressions are ignored.
    /// Restart refreshes the snapshot and rewinds using that captured expression.
    pub fn query_directory(
        &mut self,
        handle: Handle,
        pattern: Option<&str>,
        restart: bool,
    ) -> Result<DirectoryEntry> {
        self.peek_directory(handle, pattern, restart)?;
        self.consume_directory(handle)
    }
    /// Pack first, then call consume_directory only after the entry fits the guest buffer.
    pub fn peek_directory(
        &mut self,
        handle: Handle,
        pattern: Option<&str>,
        restart: bool,
    ) -> Result<DirectoryEntry> {
        let file = self.object(handle)?;
        if !file.options.access.contains(Access::READ) {
            return Err(Error::AccessDenied);
        }
        let first = file.enumeration.is_none();
        if first || restart {
            let expression = file
                .enumeration
                .as_ref()
                .map(|e| e.pattern.as_str())
                .unwrap_or(pattern.filter(|p| !p.is_empty()).unwrap_or("*"));
            if expression.is_empty()
                || !expression.is_ascii()
                || expression
                    .bytes()
                    .any(|b| !(0x20..0x7f).contains(&b) || b"\\/:\"<>|".contains(&b))
            {
                return Err(Error::ObjectNameInvalid);
            }
            let (mount, path, expression) = (file.mount, file.path.clone(), expression.to_owned());
            let mut entries = self.mounts[mount].backend.read_directory(&path)?;
            self.view_entries(mount, &path, &mut entries);
            entries.retain(|e| wildcard_matches(&expression, &e.name));
            entries.sort_by_key(|e| e.name.to_ascii_lowercase());
            self.object_mut(handle)?.enumeration = Some(Enumeration {
                entries,
                next: 0,
                pattern: expression,
            });
        }
        let search = self.object(handle)?.enumeration.as_ref().unwrap();
        search.entries.get(search.next).cloned().ok_or(if first {
            Error::NoSuchFile
        } else {
            Error::NoMoreFiles
        })
    }
    pub fn consume_directory(&mut self, handle: Handle) -> Result<DirectoryEntry> {
        let search = self
            .object_mut(handle)?
            .enumeration
            .as_mut()
            .ok_or(Error::InvalidParameter)?;
        let entry = search
            .entries
            .get(search.next)
            .cloned()
            .ok_or(Error::NoMoreFiles)?;
        search.next += 1;
        Ok(entry)
    }
}

impl Drop for Vfs {
    fn drop(&mut self) {
        // Normal shutdown closes file objects, including delete-on-close requests.
        // Explicit close() is required when the caller needs to observe a cleanup failure.
        let handles: Vec<_> = self.handles.keys().copied().collect();
        for handle in handles {
            let _ = self.close(Handle(handle));
        }
    }
}
