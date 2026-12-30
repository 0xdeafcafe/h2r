//! A host directory served as the DVD: the disc's files copied out with
//! their tree (`cargo run -p xiso --example subset`), read-only.
//!
//! The tvOS app bundles a trimmed copy of the disc this way, since a 7 GB
//! image does not fit (docs/apps/h2host/tvos.md). Names match without regard to case,
//! as on the disc. The directory is indexed when it is opened; a name that is not
//! in the index is looked for once more when its folder has changed since, so a
//! map that a computer sends while the game runs is there from then on
//! (docs/apps/device-play/device-link.md). What is indexed stays as it is.

use crate::{
    ATTR_DIRECTORY, ATTR_READONLY, BasicInfo, DirectoryEntry, Error, HostFile, Metadata, Result,
    Timestamp, VolumeInfo, backend::Backend, path::components,
};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The end of the name of a file that is still being written.
const PART: &str = ".new";

struct Node {
    /// The name as the directory spells it.
    name: String,
    host: PathBuf,
    is_dir: bool,
    size: u64,
    /// When what a folder holds last changed, as it was indexed.
    changed: Option<SystemTime>,
}

impl Node {
    /// The file or folder `name` at `host`. Links are followed, as the bundle
    /// copy may use them.
    fn read(name: String, host: PathBuf) -> std::io::Result<Self> {
        let meta = std::fs::metadata(&host)?;
        let is_dir = meta.is_dir();
        Ok(Self {
            name,
            host,
            is_dir,
            size: if is_dir { 0 } else { meta.len() },
            changed: is_dir.then(|| meta.modified().ok()).flatten(),
        })
    }
}

/// See the module docs.
pub struct DirDiscBackend {
    root: PathBuf,
    /// Lower-case backslash path from the root (no leading separator).
    entries: BTreeMap<String, Node>,
    volume_bytes: u64,
    /// When what the root holds last changed, as it was indexed.
    changed: Option<SystemTime>,
    /// The last file read, kept open: the game streams maps in many reads.
    open: Option<(String, File, Option<crate::disc::MappedDisc>)>,
    mmap: bool,
}

impl DirDiscBackend {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_mapping(root, false)
    }

    fn open_with_mapping(root: impl AsRef<Path>, mmap: bool) -> Result<Self> {
        let root = Node::read(String::new(), root.as_ref().to_path_buf())?;
        if !root.is_dir {
            return Err(Error::ObjectPathNotFound);
        }
        let mut disc = Self {
            root: root.host.clone(),
            entries: BTreeMap::new(),
            volume_bytes: 0,
            changed: root.changed,
            open: None,
            mmap,
        };
        disc.index(root.host, String::new())?;
        Ok(disc)
    }

    /// Takes in what `dir`, the folder `prefix`, holds that is not in the
    /// index yet.
    fn index(&mut self, dir: PathBuf, prefix: String) -> Result<()> {
        let mut stack = vec![(dir, prefix)];
        while let Some((dir, prefix)) = stack.pop() {
            for e in std::fs::read_dir(&dir)? {
                let e = e?;
                let Ok(name) = e.file_name().into_string() else {
                    continue;
                };
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}\\{name}")
                };
                let key = path.to_ascii_lowercase();
                if key.ends_with(PART)
                    || self.entries.contains_key(&key)
                    || components(&path).is_err()
                {
                    continue;
                }
                let node = Node::read(name, e.path())?;
                self.volume_bytes += node.size;
                if node.is_dir {
                    stack.push((e.path(), path));
                }
                self.entries.insert(key, node);
            }
        }
        Ok(())
    }

    /// Looks once more for `path` when it is not in the index: in the nearest
    /// folder there is, if that changed.
    fn look_for(&mut self, path: &str) {
        let mut key = path.to_ascii_lowercase();
        if self.entries.contains_key(&key) || components(path).is_err() {
            return;
        }
        while !key.is_empty() {
            key.truncate(key.rfind('\\').unwrap_or(0));
            if self.entries.contains_key(&key) {
                break;
            }
        }
        self.look_in(key);
    }

    /// Takes in what is new in the folder `key` since it was indexed. One that
    /// can't be read is as it was.
    fn look_in(&mut self, key: String) {
        let (dir, before) = match self.entries.get(&key) {
            Some(node) if node.is_dir => (node.host.clone(), node.changed),
            None if key.is_empty() => (self.root.clone(), self.changed),
            _ => return,
        };
        // Asked first: what is added while it is read counts the next time.
        let Ok(now) = std::fs::metadata(&dir).and_then(|m| m.modified()) else {
            return;
        };
        if Some(now) == before || self.index(dir, key.clone()).is_err() {
            return;
        }
        match self.entries.get_mut(&key) {
            Some(node) => node.changed = Some(now),
            None => self.changed = Some(now),
        }
    }

    /// The directory served.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn entry(&self, path: &str) -> Result<&Node> {
        components(path)?;
        if let Some(e) = self.entries.get(&path.to_ascii_lowercase()) {
            return Ok(e);
        }
        if let Some((parent, _)) = path.rsplit_once('\\') {
            match self.entries.get(&parent.to_ascii_lowercase()) {
                Some(e) if e.is_dir => {}
                _ => return Err(Error::ObjectPathNotFound),
            }
        }
        Err(Error::ObjectNameNotFound)
    }

    fn metadata(node: Option<&Node>) -> Metadata {
        let directory = node.is_none_or(|n| n.is_dir);
        let size = node.map_or(0, |n| n.size);
        Metadata {
            basic: BasicInfo {
                attributes: ATTR_READONLY | if directory { ATTR_DIRECTORY } else { 0 },
                // As for the image: no timestamps on the disc.
                creation_time: Timestamp(0),
                last_access_time: Timestamp(0),
                last_write_time: Timestamp(0),
                change_time: Timestamp(0),
            },
            end_of_file: size,
            allocation_size: size.div_ceil(xiso::SECTOR) * xiso::SECTOR,
        }
    }
}

impl Backend for DirDiscBackend {
    fn read_only(&self) -> bool {
        true
    }
    fn film_source(&mut self, path: &str) -> Result<Option<crate::FilmMapSource>> {
        self.look_for(path);
        let key = path.to_ascii_lowercase();
        let file = match &self.open {
            Some((opened, file, _)) if *opened == key => file.try_clone()?,
            _ => File::open(&self.entry(path)?.host)?,
        };
        Ok(Some(if self.mmap {
            crate::FilmMapSource::immutable_region(file, 0, self.entry(path)?.size)
        } else {
            crate::FilmMapSource::region(file, 0)
        }))
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        self.look_for(path);
        let e = self.entry(path).ok().filter(|e| !e.is_dir)?;
        Some(HostFile {
            generation: None,
            path: e.host.clone(),
            offset: 0,
            len: e.size,
        })
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        self.look_for(path);
        Ok(Self::metadata(if path.is_empty() {
            None
        } else {
            Some(self.entry(path)?)
        }))
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        if !self.stat(path)?.is_directory() {
            return Err(Error::InvalidParameter);
        }
        self.look_in(path.to_ascii_lowercase());
        let base = if path.is_empty() {
            String::new()
        } else {
            format!("{}\\", path.to_ascii_lowercase())
        };
        Ok(self
            .entries
            .iter()
            .filter_map(|(key, node)| {
                let rest = key.strip_prefix(&base)?;
                if rest.is_empty() || rest.contains('\\') {
                    return None;
                }
                Some(DirectoryEntry {
                    name: node.name.clone(),
                    metadata: Self::metadata(Some(node)),
                })
            })
            .collect())
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if path.is_empty() {
            return Err(Error::FileIsADirectory);
        }
        self.look_for(path);
        let node = self.entry(path)?;
        if node.is_dir {
            return Err(Error::FileIsADirectory);
        }
        let len = node.size.saturating_sub(offset).min(buffer.len() as u64) as usize;
        if len == 0 {
            return Ok(0);
        }
        let key = path.to_ascii_lowercase();
        if self.open.as_ref().is_none_or(|opened| opened.0 != key) {
            let file = File::open(&node.host)?;
            let mapping = if self.mmap && key.ends_with(".map") {
                crate::disc::MappedDisc::new(&file)
            } else {
                None
            };
            self.open = Some((key, file, mapping));
        }
        let (_, file, mapping) = self.open.as_mut().expect("DVD file opened above");
        if let Some(map) = mapping {
            map.read(offset, &mut buffer[..len])?;
        } else {
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut buffer[..len])?;
        }
        Ok(len)
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        Ok(VolumeInfo {
            label: "Xbox DVD".into(),
            filesystem: "XDVDFS",
            serial: 0,
            read_only: true,
            bytes_per_sector: 2048,
            sectors_per_allocation_unit: 1,
            total_allocation_units: self.volume_bytes.div_ceil(2048),
            available_allocation_units: 0,
            maximum_component_name_length: 255,
        })
    }
}

/// The DVD: a disc image ([`crate::DiscBackend`]) or a directory holding a
/// copy of the disc's files ([`DirDiscBackend`]), from [`open_disc`].
///
/// A concrete enum, not `Box<dyn Backend>`: mounts are stored boxed, so an
/// `impl Backend for Box<dyn Backend>` would be picked for every mount and
/// shadow each backend's own write methods with the read-only defaults
/// (every hard-disk write failed with MediaWriteProtected).
pub enum AnyDisc {
    Image(crate::DiscBackend<std::fs::File>),
    Dir(DirDiscBackend),
}

/// The DVD at `path`: a disc image or a directory of the disc's files.
pub fn open_disc(path: impl AsRef<Path>) -> Result<AnyDisc> {
    open_disc_with_mapping(path, false)
}

/// The DVD mount for an immutable disc. Mapping permits multiple processes
/// to use the same file-backed pages. Keep the underlying files unmodified
/// while hosts are running. Non-mappable inputs use the normal reads.
pub fn open_disc_with_mapping(path: impl AsRef<Path>, mmap: bool) -> Result<AnyDisc> {
    let path = path.as_ref();
    if std::fs::metadata(path)?.is_dir() {
        Ok(AnyDisc::Dir(DirDiscBackend::open_with_mapping(path, mmap)?))
    } else {
        Ok(AnyDisc::Image(crate::DiscBackend::open_with_mapping(
            path, mmap,
        )?))
    }
}

macro_rules! either {
    ($self:ident, $d:ident => $e:expr) => {
        match $self {
            AnyDisc::Image($d) => $e,
            AnyDisc::Dir($d) => $e,
        }
    };
}

impl Backend for AnyDisc {
    fn read_only(&self) -> bool {
        either!(self, d => d.read_only())
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        either!(self, d => d.stat(path))
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        either!(self, d => d.read_directory(path))
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        either!(self, d => d.read_at(path, offset, buffer))
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        either!(self, d => d.volume_info())
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        either!(self, d => d.host_file(path))
    }
    fn file_source(&mut self, path: &str) -> Option<crate::FileSource> {
        either!(self, d => d.file_source(path))
    }
    fn film_source(&mut self, path: &str) -> Result<Option<crate::FilmMapSource>> {
        match self {
            Self::Image(d) => d.film_region(path),
            Self::Dir(d) => d.film_source(path),
        }
    }
    fn map_id(&mut self, path: &str) -> Option<content::MapId> {
        either!(self, d => d.map_id(path))
    }
    fn resolves_on_use(&mut self, path: &str) -> bool {
        either!(self, d => d.resolves_on_use(path))
    }
    fn prepare(&mut self, path: &str) -> bool {
        either!(self, d => d.prepare(path))
    }

    fn cleanup(&mut self, path: &str, write_access: bool) -> Result<()> {
        either!(self, d => d.cleanup(path, write_access))
    }
    // Both kinds are read-only: the mutation defaults stand.
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let base = std::env::var_os("TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let p = base.join(format!(
                "h2-vfs-dir-disc-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tree() -> Temp {
        let t = Temp::new();
        std::fs::create_dir_all(t.0.join("maps/fonts")).unwrap();
        std::fs::write(t.0.join("default.xbe"), b"XBEH....").unwrap();
        std::fs::write(
            t.0.join("maps/MainMenu.map"),
            (0u8..=255).collect::<Vec<_>>(),
        )
        .unwrap();
        std::fs::write(t.0.join("maps/fonts/font_table.txt"), b"x").unwrap();
        t
    }

    #[test]
    fn serves_a_directory_case_insensitively_and_read_only() {
        let t = tree();
        let mut d = DirDiscBackend::open(&t.0).unwrap();
        assert!(d.read_only());
        let m = d.stat("MAPS\\mainmenu.MAP").unwrap();
        assert_eq!(m.end_of_file, 256);
        assert!(!m.is_directory());
        assert!(d.stat("maps").unwrap().is_directory());
        assert!(d.stat("").unwrap().is_directory());
        let mut buf = [0u8; 8];
        assert_eq!(d.read_at("maps\\mainmenu.map", 250, &mut buf).unwrap(), 6);
        assert_eq!(&buf[..6], &[250, 251, 252, 253, 254, 255]);
        assert_eq!(d.read_at("maps\\mainmenu.map", 256, &mut buf).unwrap(), 0);
        assert_eq!(d.read_at("default.xbe", 0, &mut buf).unwrap(), 8);
        assert_eq!(&buf[..4], b"XBEH");
        assert!(matches!(
            d.read_at("maps", 0, &mut buf),
            Err(Error::FileIsADirectory)
        ));
        assert!(matches!(
            d.write_at("default.xbe", 0, b"x"),
            Err(Error::MediaWriteProtected)
        ));
        assert!(matches!(
            d.create("new.txt", false, 0),
            Err(Error::MediaWriteProtected)
        ));
    }

    #[test]
    fn mapped_and_streamed_maps_return_the_same_partial_reads() {
        let t = tree();
        let mut streamed = open_disc(&t.0).unwrap();
        let mut mapped = open_disc_with_mapping(&t.0, true).unwrap();
        for offset in [0, 19, 250, 256, u64::MAX] {
            let mut a = [0; 32];
            let mut b = [0; 32];
            let path = "maps\\mainmenu.map";
            assert_eq!(
                streamed.read_at(path, offset, &mut a),
                mapped.read_at(path, offset, &mut b)
            );
            assert_eq!(a, b);
        }
        assert!(matches!(
            &mapped,
            AnyDisc::Dir(d) if d.open.as_ref().is_some_and(|file| file.2.is_some())
        ));
    }

    #[test]
    fn missing_names_and_paths_are_told_apart() {
        let t = tree();
        let mut d = DirDiscBackend::open(&t.0).unwrap();
        assert!(matches!(
            d.stat("maps\\zanzibar.map"),
            Err(Error::ObjectNameNotFound)
        ));
        assert!(matches!(
            d.stat("bink\\intro_60.bik"),
            Err(Error::ObjectPathNotFound)
        ));
        assert!(matches!(
            d.stat("default.xbe\\x"),
            Err(Error::ObjectPathNotFound)
        ));
    }

    #[test]
    fn a_map_that_comes_while_the_disc_is_open_is_there() {
        let t = tree();
        let mut d = DirDiscBackend::open(&t.0).unwrap();
        let mut buf = [0u8; 4];
        assert!(d.stat("maps\\zanzibar.map").is_err());
        // One that is still being written is none.
        std::fs::write(t.0.join("maps/lockout.map.new"), b"half").unwrap();
        assert!(d.stat("maps\\lockout.map.new").is_err());
        assert!(d.stat("maps\\lockout.map").is_err());
        std::fs::rename(
            t.0.join("maps/lockout.map.new"),
            t.0.join("maps/lockout.map"),
        )
        .unwrap();
        std::fs::write(t.0.join("maps/Zanzibar.map"), b"whole").unwrap();
        assert_eq!(d.stat("Maps\\zanzibar.MAP").unwrap().end_of_file, 5);
        assert_eq!(d.read_at("maps\\lockout.map", 0, &mut buf).unwrap(), 4);
        assert_eq!(&buf, b"half");
        // A folder that comes brings its files, and a list has what is new.
        std::fs::create_dir_all(t.0.join("bink")).unwrap();
        std::fs::write(t.0.join("bink/credits_60.bik"), b"BIKi").unwrap();
        assert_eq!(d.host_file("bink\\credits_60.bik").unwrap().len, 4);
        std::fs::write(t.0.join("maps/ascension.map"), b"new").unwrap();
        let names = d.read_directory("maps").unwrap();
        assert_eq!(
            names.iter().filter(|e| e.name == "ascension.map").count(),
            1
        );
        assert_eq!(names.len(), 5);
    }

    #[test]
    fn lists_one_level_with_the_names_as_spelled() {
        let t = tree();
        let mut d = DirDiscBackend::open(&t.0).unwrap();
        let mut names: Vec<String> = d
            .read_directory("maps")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        names.sort();
        assert_eq!(names, ["MainMenu.map", "fonts"]);
        let mut root: Vec<String> = d
            .read_directory("")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        root.sort();
        assert_eq!(root, ["default.xbe", "maps"]);
        assert!(matches!(
            d.read_directory("default.xbe"),
            Err(Error::InvalidParameter)
        ));
    }

    #[test]
    fn host_files_are_whole_files() {
        let t = tree();
        let mut d = DirDiscBackend::open(&t.0).unwrap();
        let h = d.host_file("maps\\MAINMENU.map").unwrap();
        assert_eq!((h.offset, h.len), (0, 256));
        assert_eq!(std::fs::read(&h.path).unwrap().len(), 256);
        assert!(d.host_file("maps").is_none());
    }

    #[test]
    fn open_disc_picks_the_directory_backend_for_a_directory() {
        let t = tree();
        let mut b = open_disc(&t.0).unwrap();
        assert_eq!(b.stat("maps\\mainmenu.map").unwrap().end_of_file, 256);
        // A file that is not an image is refused, as before.
        assert!(open_disc(t.0.join("default.xbe")).is_err());
        assert!(open_disc(t.0.join("absent")).is_err());
    }
}
