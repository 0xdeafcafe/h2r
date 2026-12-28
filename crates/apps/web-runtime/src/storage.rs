//! The browser's storage: the visitor's disc on `\Device\CdRom0` (D:), and
//! the hard disk's five partitions in memory, laid out as
//! `vfs::Vfs::with_storage` lays out the host's (sizes, Partition1's
//! `TDATA` and `UDATA` title directories). XAPI makes the drive letters
//! itself. The page keeps Partition1 and Partition2 between visits as one
//! [`crate::store`] blob: [`Storage::export`] after a step that changed
//! them, [`Storage::restore`] before the guest starts. Partitions 3 to 5
//! are the console's scratch caches (X:, Y:, Z:), which a title rebuilds
//! whenever it finds them empty; they live for the visit only.

use crate::disc::{BlockCache, DiscSource};
use crate::store;
use std::sync::{Arc, Mutex, MutexGuard};
use vfs::{Backend, BasicInfo, DirectoryEntry, Metadata, MemoryBackend, Result, VolumeInfo, Vfs};

/// Partition `n`'s size, as `Vfs::with_storage` gives the host's.
pub fn partition_capacity(n: u8) -> u64 {
    match n {
        1 => 5 * 1024 * 1024 * 1024,
        2 => 500 * 1024 * 1024,
        _ => 750 * 1024 * 1024,
    }
}

/// The partitions a visit keeps for the next one ([`Storage::export`]):
/// Partition1 (E:, saves) and Partition2 (C:). The caches are not kept:
/// Halo 2 copies maps into its utility partition, hundreds of megabytes a
/// visit has no need to write out again.
pub const KEPT: [u8; 2] = [1, 2];

/// The device a partition is mounted on.
pub fn partition_device(n: u8) -> String {
    format!("\\Device\\Harddisk0\\Partition{n}")
}

/// The XDVDFS image `source` as the D: backend, read through one shared
/// reader: its files' `file_source` is a `vfs::FileSource::Stream` region
/// of that reader, for the host-side readers.
pub fn open_disc<S: DiscSource + Send + 'static>(
    source: S,
) -> std::result::Result<vfs::DiscBackend<vfs::StreamReader>, String> {
    open_disc_shared(source).map(|(_, backend)| backend)
}

/// [`open_disc`], and the shared reader it reads through, for a reader of
/// the same disc beside the guest's (`crate::halo1`: the Halo 1 import reads
/// Halo 2's `default.xbe` through it).
pub fn open_disc_shared<S: DiscSource + Send + 'static>(
    source: S,
) -> std::result::Result<
    (Arc<dyn vfs::ReadAt + Send + Sync>, vfs::DiscBackend<vfs::StreamReader>),
    String,
> {
    let reader: Arc<dyn vfs::ReadAt + Send + Sync> = Arc::new(SharedDisc::new(source));
    let backend = vfs::DiscBackend::shared(Arc::clone(&reader)).map_err(|e| format!("disc: {e:?}"))?;
    Ok((reader, backend))
}

/// A [`DiscSource`] read through a block cache ([`BlockCache`]) behind a
/// lock, shared by the guest's D: backend and the host-side readers
/// (`vfs::FileSource::Stream`) as one `vfs::ReadAt`.
pub struct SharedDisc<S> {
    size: u64,
    source: Mutex<BlockCache<S>>,
}

impl<S: DiscSource> SharedDisc<S> {
    pub fn new(source: S) -> Self {
        Self { size: source.size(), source: Mutex::new(BlockCache::new(source)) }
    }
}

impl<S: DiscSource> vfs::ReadAt for SharedDisc<S> {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        if offset >= self.size {
            return Ok(0);
        }
        self.source.lock().unwrap_or_else(|e| e.into_inner()).read_at(offset, buf)
    }
}

/// The whole file at `path` on `backend` (`default.xbe` from the disc).
pub fn read_file(backend: &mut impl Backend, path: &str) -> std::result::Result<Vec<u8>, String> {
    let meta = backend.stat(path).map_err(|e| format!("{path}: {e:?}"))?;
    let len = usize::try_from(meta.end_of_file).map_err(|_| format!("{path}: too large"))?;
    let mut out = vec![0; len];
    let mut at = 0;
    while at < len {
        let n = backend
            .read_at(path, at as u64, &mut out[at..])
            .map_err(|e| format!("{path}: {e:?}"))?;
        if n == 0 {
            return Err(format!("{path}: ends at {at} of {len} bytes"));
        }
        at += n;
    }
    Ok(out)
}

/// A volume the VFS and this module both hold: the VFS for the guest, this
/// module to read the contents out for the page.
#[derive(Clone)]
pub struct SharedVolume(Arc<Mutex<MemoryBackend>>);

impl SharedVolume {
    fn lock(&self) -> MutexGuard<'_, MemoryBackend> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Backend for SharedVolume {
    fn read_only(&self) -> bool {
        self.lock().read_only()
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        self.lock().stat(path)
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        self.lock().read_directory(path)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        self.lock().read_at(path, offset, buffer)
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        self.lock().volume_info()
    }
    fn file_source(&mut self, path: &str) -> Option<vfs::FileSource> {
        self.lock().file_source(path)
    }
    fn create(&mut self, path: &str, directory: bool, attributes: u32) -> Result<()> {
        self.lock().create(path, directory, attributes)
    }
    fn write_at(&mut self, path: &str, offset: u64, buffer: &[u8]) -> Result<usize> {
        self.lock().write_at(path, offset, buffer)
    }
    fn set_len(&mut self, path: &str, size: u64) -> Result<()> {
        self.lock().set_len(path, size)
    }
    fn set_basic_info(&mut self, path: &str, basic: BasicInfo) -> Result<()> {
        self.lock().set_basic_info(path, basic)
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.lock().remove(path)
    }
    fn format(&mut self) -> Result<()> {
        self.lock().format()
    }
}

/// A converted level's offer is rebuilt from the tag store. Map Pack
/// offers stream from their own disc. Keeping either in a profile blob
/// would re-list maps that disappeared between visits.
fn generated_content(partition: u8, path: &str) -> bool {
    #[cfg(feature = "halo1")]
    if partition == 1 {
        let mut parts = path.split('\\');
        if let (Some(tdata), Some(title), Some(content), Some(offer)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
            && tdata.eq_ignore_ascii_case("TDATA")
            && u32::from_str_radix(title, 16).ok() == Some(mappack_layout::HALO2_TITLE)
            && content.eq_ignore_ascii_case(vfs::CONTENT_DIR)
            && offer.len() == 16
            && let Ok(id) = u64::from_str_radix(offer, 16)
            && id >> 32 == u64::from(mappack_layout::HALO2_TITLE)
        {
            let low = id as u32;
            return content::map_list::is_new_map_offer(low) || content::map_pack::OFFERS.contains(&low);
        }
    }
    #[cfg(not(feature = "halo1"))]
    let _ = (partition, path);
    false
}

/// The five partitions, by number (index 0 is Partition1). A clone holds the
/// same volumes.
#[derive(Clone)]
pub struct Storage {
    partitions: [SharedVolume; 5],
}

impl Storage {
    /// Empty partitions with Partition1's title directories for `title_id`.
    pub fn new(title_id: u32) -> std::result::Result<Self, String> {
        let partitions = std::array::from_fn(|i| {
            let n = i as u8 + 1;
            let label = format!("Partition{n}");
            let volume = if KEPT.contains(&n) {
                MemoryBackend::new(label, n.into(), partition_capacity(n))
            } else {
                MemoryBackend::new_sparse(label, n.into(), partition_capacity(n))
            };
            SharedVolume(Arc::new(Mutex::new(volume)))
        });
        let s = Self { partitions };
        {
            let mut p1 = s.partitions[0].lock();
            for base in ["TDATA", "UDATA"] {
                for dir in [base.to_owned(), format!("{base}\\{title_id:08X}")] {
                    p1.create(&dir, true, 0)
                        .map_err(|e| format!("storage: {dir}: {e:?}"))?;
                }
            }
            p1.take_changed();
        }
        Ok(s)
    }

    /// Run `f` on partition `n`'s volume (1 to 5).
    pub fn volume<R>(&self, n: u8, f: impl FnOnce(&mut MemoryBackend) -> R) -> R {
        f(&mut self.partitions[usize::from(n - 1)].lock())
    }

    /// Put back what [`Storage::export`] gave a previous visit. Entries
    /// already present (the title directories) are kept.
    pub fn restore(&self, blob: &[u8]) -> std::result::Result<(), String> {
        for e in store::decode(blob)? {
            if generated_content(e.partition, &e.path) {
                continue;
            }
            let mut volume = self.partitions[usize::from(e.partition - 1)].lock();
            if e.data.is_none() && volume.stat(&e.path).is_ok_and(|m| m.is_directory()) {
                continue;
            }
            volume
                .restore(&e.path, e.data.as_deref())
                .map_err(|err| format!("storage: partition {} {}: {err:?}", e.partition, e.path))?;
        }
        for p in &self.partitions {
            p.lock().take_changed();
        }
        Ok(())
    }

    /// Whether the guest changed a kept partition ([`KEPT`]) since the
    /// last call.
    pub fn take_changed(&self) -> bool {
        // Every partition's flag is cleared, not just the first set one.
        self.partitions.iter().enumerate().fold(false, |any, (i, p)| {
            let changed = p.lock().take_changed();
            any | (changed && KEPT.contains(&(i as u8 + 1)))
        })
    }

    /// The kept partitions' contents ([`KEPT`]) as one blob.
    pub fn export(&self) -> Vec<u8> {
        let locks: Vec<_> = KEPT
            .iter()
            .map(|&n| (n, self.partitions[usize::from(n - 1)].lock()))
            .collect();
        let entries = locks.iter().flat_map(|(n, volume)| {
            volume.entries().into_iter()
                .filter(move |(path, _)| !generated_content(*n, path))
                .map(move |(path, data)| (*n, path, data))
        });
        store::encode(entries)
    }

    /// A VFS with `disc` ([`open_disc`]) on `\Device\CdRom0` and these
    /// partitions mounted.
    pub fn vfs(&self, disc: impl Backend + 'static) -> std::result::Result<Vfs, String> {
        self.vfs_with(disc, None, None)
    }

    /// [`Storage::vfs`] with the store's levels at qualified DVD paths and the
    /// content paths the map list install registered
    /// (`vfs::level_map::LevelMapBackend::on_paths`), and the mounted packages'
    /// maps under the maps folder `packages` gives (`vfs::PackageFiles`), as
    /// `vfs::Vfs::with_storage` does.
    pub fn vfs_with(
        &self,
        disc: impl Backend + 'static,
        levels: Option<(vfs::level_map::LevelServe, vfs::level_map::LevelPaths)>,
        packages: Option<(vfs::ContentMaps, std::path::PathBuf)>,
    ) -> std::result::Result<Vfs, String> {
        let mut v = Vfs::new();
        let levels = match levels {
            Some((serve, paths)) => {
                let dvd = vfs::level_map::LevelMapBackend::on_paths(
                    disc,
                    serve.root.clone(),
                    serve.builds.clone(),
                    serve.active.clone(),
                    paths,
                );
                v.mount(vfs::CDROM_DEVICE, over(vfs::CDROM_DEVICE, dvd)).map_err(|e| format!("disc: mount: {e:?}"))?;
                Some(serve)
            }
            None => {
                v.mount(vfs::CDROM_DEVICE, over(vfs::CDROM_DEVICE, disc)).map_err(|e| format!("disc: mount: {e:?}"))?;
                None
            }
        };
        let data = |p: &SharedVolume| {
            let files = vfs::PackageFiles::new(p.clone());
            match &packages {
                Some((maps, root)) => files.with_packages(maps.clone(), root, None),
                None => files,
            }
        };
        for (i, p) in self.partitions.iter().enumerate() {
            let device = partition_device(i as u8 + 1);
            let mounted = match (&levels, i) {
                (Some(l), 0) => v.mount(
                    &device,
                    over(
                        vfs::DATA_DEVICE,
                        vfs::level_map::LevelMapBackend::on_paths(
                            data(p),
                            l.root.clone(),
                            l.builds.clone(),
                            l.active.clone(),
                            l.paths.clone(),
                        )
                        .with_preview(l.preview.clone()),
                    ),
                ),
                (None, 0) => v.mount(&device, over(vfs::DATA_DEVICE, data(p))),
                _ => v.mount(&device, p.clone()),
            };
            mounted.map_err(|e| format!("{device}: mount: {e:?}"))?;
        }
        Ok(v)
    }
}

/// `volume`, mounted on `device`, with the map Forge built over it
/// (`crate::placed`).
#[cfg(feature = "services")]
fn over<B: Backend>(device: &'static str, volume: B) -> crate::placed::Over<B> {
    crate::placed::Over::new(device, volume)
}

#[cfg(not(feature = "services"))]
fn over<B: Backend>(_device: &'static str, volume: B) -> B {
    volume
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_disc_reads_seeks_and_stops_at_the_end() {
        use std::io::{Read, Seek, SeekFrom};
        let bytes: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
        let shared: Arc<dyn vfs::ReadAt + Send + Sync> = Arc::new(SharedDisc::new(crate::disc::BytesDisc(bytes.clone())));
        assert_eq!(shared.size(), 5000);
        let mut buf = [0; 8];
        assert_eq!(shared.read_at(4996, &mut buf).unwrap(), 4);
        assert_eq!(buf[..4], bytes[4996..]);
        assert_eq!(shared.read_at(5000, &mut buf).unwrap(), 0);
        let region = vfs::StreamFile { reader: shared, offset: 1000, len: 100 };
        let mut r = region.reader();
        r.seek(SeekFrom::Start(90)).unwrap();
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, bytes[1090..1100]);
    }

    #[test]
    fn partitions_have_the_title_directories_and_round_trip_through_a_blob() {
        let s = Storage::new(0x4d53_0064).unwrap();
        assert!(!s.take_changed());
        {
            let mut p1 = s.partitions[0].clone();
            assert!(p1.stat("UDATA\\4D530064").unwrap().is_directory());
            assert!(p1.stat("TDATA\\4D530064").unwrap().is_directory());
            p1.create("UDATA\\4D530064\\save", false, 0).unwrap();
            p1.write_at("UDATA\\4D530064\\save", 0, b"progress").unwrap();
            let mut p5 = s.partitions[4].clone();
            p5.create("cache", false, 0).unwrap();
        }
        assert!(s.take_changed());
        assert!(!s.take_changed());
        let blob = s.export();

        let again = Storage::new(0x4d53_0064).unwrap();
        again.restore(&blob).unwrap();
        assert!(!again.take_changed());
        assert_eq!(again.export(), blob);
        let mut buf = [0u8; 16];
        let n = again.partitions[0].clone().read_at("UDATA\\4D530064\\save", 0, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"progress");
        assert!(again.restore(b"junk").is_err());
        assert!(again.partitions[4].clone().stat("cache").is_err(), "the caches are not kept");
    }

    #[test]
    fn dvd_and_offer_paths_share_the_active_builder_and_leave_retail_alone() {
        use vfs::level_map::{LevelBuilds, LevelPaths, LevelServe, SharedBuilds};
        struct Observe(Arc<Mutex<Vec<(String, String)>>>);
        impl LevelBuilds for Observe {
            fn id(&mut self, _: &str, _: &str) -> std::result::Result<Option<String>, String> {
                Ok(None)
            }
            fn image(&mut self, level: &str, sandbox: &str) -> std::result::Result<Option<vfs::store_map::LevelImage>, String> {
                self.0.lock().unwrap().push((level.to_owned(), sandbox.to_owned()));
                Ok(None)
            }
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let dvd = LevelPaths::default();
        dvd.register("maps\\halo1_a10.map", "halo1_a10");
        let serve = LevelServe {
            root: Default::default(),
            builds: SharedBuilds(Arc::new(Mutex::new(Observe(calls.clone())))),
            active: Default::default(),
            paths: LevelPaths::default(),
            preview: None,
        };
        let offer = "TDATA\\4D530064\\$c\\4d53006480010001\\halo1_beavercreek.map";
        serve.paths.register(offer, "halo1/beavercreek");
        let active = serve.active.clone();
        let storage = Storage::new(mappack_layout::HALO2_TITLE).unwrap();
        let disc = MemoryBackend::new("DVD", 0, 1 << 20);
        let mut v = storage.vfs_with(disc, Some((serve, dvd)), None).unwrap();
        // Each backend's worker also resolves its table's levels ahead, under
        // whatever sandbox is in force (vfs::level_map::ahead), so the calls
        // are a set the worker adds to, not a sequence. An open waits for its
        // level under the sandbox in force, so each open's call is in it.
        let _ = v.query_path(&format!("{}\\maps\\beavercreek.map", vfs::CDROM_DEVICE));
        active.set("halo2");
        let _ = v.query_path(&format!("{}\\maps\\halo1_a10.map", vfs::CDROM_DEVICE));
        active.set("halo1");
        let _ = v.query_path(&format!("{}\\{offer}", vfs::DATA_DEVICE));
        let calls = calls.lock().unwrap().clone();
        for want in [("halo1_a10", "halo2"), ("halo1/beavercreek", "halo1")] {
            assert!(calls.iter().any(|(l, s)| (l.as_str(), s.as_str()) == want), "{want:?} in {calls:?}");
        }
        // Retail stays the disc's: only the two registered levels are asked
        // for, and the DVD's unregistered beavercreek never is.
        assert!(calls.iter().all(|(l, _)| l == "halo1_a10" || l == "halo1/beavercreek"), "{calls:?}");
    }

    #[cfg(feature = "halo1")]
    #[test]
    fn profile_saves_never_restore_an_offer_after_its_source_is_gone() {
        let title = mappack_layout::HALO2_TITLE;
        let root = format!("TDATA\\{title:08X}\\$c");
        let paths = ["4d53006480010001", "4d53006400000101", "4d53006400000007"]
            .map(|offer| format!("{root}\\{offer}"));
        let old = store::encode(std::iter::once((1, root.as_str(), None))
            .chain(paths.iter().map(|dir| (1, dir.as_str(), None))));
        let store = Storage::new(title).unwrap();
        store.restore(&old).unwrap();
        store.volume(1, |v| {
            for path in &paths[..2] {
                assert!(v.stat(path).is_err());
                v.create(path, true, 0).unwrap();
            }
            assert!(v.stat(&paths[2]).unwrap().is_directory());
        });
        let kept = store::decode(&store.export()).unwrap();
        assert!(kept.iter().any(|e| e.path == paths[2]));
        assert!(kept.iter().all(|e| !paths[..2].contains(&e.path)));
    }

    /// A title filling its cache partition is not a save: the change is not
    /// reported and the blob holds none of it.
    #[test]
    fn the_cache_partitions_are_not_kept() {
        let s = Storage::new(0x4d53_0064).unwrap();
        let empty = s.export();
        let mut p5 = s.partitions[4].clone();
        p5.create("mainmenu.map", false, 0).unwrap();
        p5.write_at("mainmenu.map", 0, &[7u8; 4096]).unwrap();
        assert!(!s.take_changed());
        assert_eq!(s.export(), empty);
    }
}
