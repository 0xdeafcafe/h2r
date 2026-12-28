//! Installed map packages on the data partition
//! (docs/formats/content/map-pack.md, "6. How the maps play on 1.0").
//!
//! 1.0 opens a new map from its content offer, `T:\$c\<offer>\<map>.map`,
//! which `game_core::new_maps` writes at boot as an empty placeholder.
//! [`PackageFiles`] sits over the data partition and serves that path from
//! the package it names ([`crate::ContentMaps`]), or from a verified server
//! copy (`H2_SERVER_MAP_DIR`), with nothing copied. The store's levels are
//! served on the same partition by [`crate::level_map::LevelMapBackend`]
//! over this one. Writes to a package's path are refused; everything else is
//! the inner backend's.
use std::{collections::BTreeMap, fs::File, path::PathBuf};

use crate::content_maps::ContentFiles;
use crate::map_override::resize;
use crate::{Backend, BasicInfo, DirectoryEntry, Error, HostFile, Metadata, Result, VolumeInfo};

struct ServerPack {
    source: File,
    mapping: memmap2::Mmap,
    file: HostFile,
}

fn map_pack_name(path: &str) -> Option<&str> {
    let mut components = path.split('\\');
    let (root, title, content_dir, offer, name) = (
        components.next()?,
        components.next()?,
        components.next()?,
        components.next()?,
        components.next()?,
    );
    if !root.eq_ignore_ascii_case("TDATA")
        || content_dir != crate::CONTENT_DIR
        || components.next().is_some()
        || !content::map_pack::is_offer(
            u32::from_str_radix(title, 16).ok()?,
            u64::from_str_radix(offer, 16).ok()?,
        )
    {
        return None;
    }
    let (stem, ext) = name.rsplit_once('.')?;
    (ext.eq_ignore_ascii_case("map") && content::map_pack::is_map(&stem.to_ascii_lowercase()))
        .then_some(name)
}

/// The packages and server copies over `inner` (the data partition's host
/// backend).
pub struct PackageFiles<B> {
    inner: B,
    packages: Option<ContentFiles>,
    server_dir: Option<PathBuf>,
    server_packs: BTreeMap<String, Option<ServerPack>>,
}

impl<B: Backend> PackageFiles<B> {
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            packages: None,
            server_dir: None,
            server_packs: BTreeMap::new(),
        }
    }

    /// The mounted package maps at their paths, from `root` (the data
    /// partition's host folder), with the copies a server gave in `server_maps`.
    pub fn with_packages(
        mut self,
        maps: crate::ContentMaps,
        root: &std::path::Path,
        server_maps: Option<std::path::PathBuf>,
    ) -> Self {
        self.server_dir = server_maps.clone();
        self.packages = Some(ContentFiles::new(maps, root, server_maps));
        self
    }

    fn package(&mut self, path: &str) -> Option<&mut ContentFiles> {
        self.packages.as_mut().filter(|maps| maps.contains(path))
    }

    fn server_pack(&mut self, path: &str) -> Option<&ServerPack> {
        let dir = self.server_dir.as_ref()?;
        let name = map_pack_name(path)?;
        let key = path.to_ascii_lowercase();
        if !self.server_packs.contains_key(&key) {
            let selected = (|| {
                let source = dir.join(name.to_ascii_lowercase());
                let mut file = File::open(&source).ok()?;
                let size = file.metadata().ok()?.len();
                let original = self.inner.stat(path).ok()?;
                let mut header = [0; 0x800];
                let n = self.inner.read_at(path, 0, &mut header).ok()?;
                if n != header.len()
                    || !crate::map_override::matching_server_copy(
                        &mut file,
                        size,
                        original.end_of_file,
                        &header,
                    )
                {
                    eprintln!(
                        "map pack: {}: server copy header or length differs",
                        source.display()
                    );
                    return None;
                }
                Some(ServerPack {
                    mapping: crate::disc::map_read_only(&file)?,
                    file: HostFile {
                        generation: None,
                        path: source,
                        offset: 0,
                        len: size,
                    },
                    source: file,
                })
            })();
            self.server_packs.insert(key.clone(), selected);
        }
        self.server_packs.get(&key)?.as_ref()
    }

    fn refuse_package(&mut self, path: &str) -> Result<()> {
        if self.package(path).is_some() {
            return Err(Error::AccessDenied);
        }
        Ok(())
    }

    pub fn into_inner(self) -> B {
        self.inner
    }
}

impl<B: Backend> Backend for PackageFiles<B> {
    fn snapshot_map_bindings(
        &self,
    ) -> std::result::Result<Vec<(String, String)>, crate::StateError> {
        self.inner.snapshot_map_bindings()
    }

    fn read_only(&self) -> bool {
        self.inner.read_only()
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        if let Some(p) = self.package(path) {
            let len = p.served(path)?.len;
            let mut meta = Metadata {
                basic: BasicInfo {
                    attributes: crate::ATTR_READONLY,
                    ..BasicInfo::default()
                },
                end_of_file: 0,
                allocation_size: 0,
            };
            resize(&mut meta, len);
            return Ok(meta);
        }
        self.inner.stat(path)
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        self.inner.read_directory(path)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if let Some(p) = self.package(path) {
            return p.served(path)?.read_at(offset, buffer);
        }
        if let Some(pack) = self.server_pack(path) {
            let len = pack.file.len.saturating_sub(offset).min(buffer.len() as u64) as usize;
            if len > 0 {
                crate::disc::copy_mapped(&pack.mapping, offset, &mut buffer[..len])?;
            }
            return Ok(len);
        }
        self.inner.read_at(path, offset, buffer)
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        self.inner.volume_info()
    }
    fn film_source(&mut self, path: &str) -> Result<Option<crate::FilmMapSource>> {
        if let Some(p) = self.package(path) {
            return p.served(path)?.film_source();
        }
        if let Some(pack) = self.server_pack(path) {
            return Ok(Some(crate::FilmMapSource::immutable_region(
                pack.source.try_clone()?,
                0,
                pack.file.len,
            )));
        }
        self.inner.film_source(path)
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        match self.package(path) {
            Some(p) => p.served(path).ok()?.host_file(),
            None => self
                .server_pack(path)
                .map(|pack| pack.file.clone())
                .or_else(|| self.inner.host_file(path)),
        }
    }
    /// A package map's served bytes, overlaid ones included: the slot
    /// path the game loaded (`T:\$c\<offer>\<map>.map`) opens outside
    /// the VFS as the guest reads it.
    fn file_source(&mut self, path: &str) -> Option<crate::FileSource> {
        if let Some(p) = self.package(path) {
            return Some(p.served(path).ok()?.file_source());
        }
        if let Some(pack) = self.server_pack(path) {
            return Some(crate::FileSource::Host(pack.file.clone()));
        }
        self.inner.file_source(path)
    }
    fn map_id(&mut self, path: &str) -> Option<content::MapId> {
        match self.package(path) {
            Some(p) => p.id(path),
            None => self.inner.map_id(path),
        }
    }
    fn opened(&mut self, path: &str) {
        if let Some(p) = &mut self.packages {
            p.opened(path);
        }
        self.inner.opened(path)
    }
    fn closed(&mut self, path: &str) {
        if let Some(p) = &mut self.packages {
            p.closed(path);
        }
        self.inner.closed(path)
    }
    fn rescan(&mut self) {
        if let Some(p) = &mut self.packages {
            p.prune();
        }
        self.inner.rescan()
    }
    fn resolves_on_use(&mut self, path: &str) -> bool {
        if let Some(p) = self.package(path) {
            return p.resolves_on_use(path);
        }
        self.inner.resolves_on_use(path)
    }
    fn prepare(&mut self, path: &str) -> bool {
        self.package(path).is_none() && self.inner.prepare(path)
    }


    fn map_changed(&mut self, path: &str) -> bool {
        self.packages.as_ref().is_some_and(|p| p.changed(path)) || self.inner.map_changed(path)
    }
    fn create(&mut self, path: &str, directory: bool, attributes: u32) -> Result<()> {
        self.inner.create(path, directory, attributes)
    }
    fn create_allocated(
        &mut self,
        path: &str,
        directory: bool,
        attributes: u32,
        allocation: u64,
        owner: u64,
    ) -> Result<()> {
        self.inner
            .create_allocated(path, directory, attributes, allocation, owner)
    }
    fn overwrite_allocated(&mut self, path: &str, allocation: u64, owner: u64) -> Result<()> {
        self.refuse_package(path)?;
        self.inner.overwrite_allocated(path, allocation, owner)
    }
    fn release_allocation(&mut self, path: &str, owner: u64) -> Result<()> {
        self.inner.release_allocation(path, owner)
    }
    fn write_at(&mut self, path: &str, offset: u64, buffer: &[u8]) -> Result<usize> {
        self.refuse_package(path)?;
        self.inner.write_at(path, offset, buffer)
    }
    fn set_len(&mut self, path: &str, size: u64) -> Result<()> {
        self.refuse_package(path)?;
        self.inner.set_len(path, size)
    }
    fn set_basic_info(&mut self, path: &str, basic: BasicInfo) -> Result<()> {
        self.refuse_package(path)?;
        self.inner.set_basic_info(path, basic)
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.refuse_package(path)?;
        self.inner.remove(path)
    }
    fn flush(&mut self, path: &str) -> Result<()> {
        self.inner.flush(path)
    }
    fn format(&mut self) -> Result<()> {
        self.inner.format()
    }
    fn guard_writes(&mut self, scratch: &std::path::Path) -> Result<()> {
        self.inner.guard_writes(scratch)
    }
    fn end_guard(&mut self) {
        self.inner.end_guard();
    }
    fn cleanup(&mut self, path: &str, write_access: bool) -> Result<()> {
        self.inner.cleanup(path, write_access)
    }
}
