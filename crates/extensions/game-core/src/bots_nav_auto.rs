//! The bots' nav meshes at launch: read, never built. `h2 ark` builds them
//! for the imported levels in its "Finishing" step ([`crate::ark_stamp`],
//! docs/apps/cli/ark.md, "Finishing"; `h2 bots nav` builds one by hand) and
//! the bots load `<data>/bots/<map>.<bsp>.bots` when a map does
//! (docs/live/bots/bots.md §10, stage 2). No worker runs in the game: a map
//! with no mesh (a mod's, a Studio map) has bots walking toward known goals.
//!
//! [`vfs_source`] and [`host_region`] open a map as the VFS serves it, for
//! the tools that build meshes from a running game's mount.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use bots::autonav::{Region, Source};

type SharedVfs = Arc<Mutex<vfs::Vfs>>;

/// The launch's whole nav step: points the verified-spot files at the
/// nav cache and says once, at debug, when it holds no meshes. Builds
/// nothing and starts no thread.
pub fn read_path(data_root: &Path) {
    let dir = bots::cache::dir(data_root);
    bots::spots::set_verified_dir(dir.clone());
    if !has_meshes(&dir) {
        logging::debug!(
            target: "bots", "no nav meshes in {}: bots use their fallback until `h2 ark` builds them",
            dir.display()
        );
    }
}

/// Whether `dir` holds any mesh file.
fn has_meshes(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().ends_with(".bots"))
}

/// Pin the opened source, including an overlay and any alias in its
/// header. Backends without a detached Unix reader use a host region or
/// a chunked VFS handle. The worker leaves a cold package to the game.
pub fn vfs_source(vfs: &SharedVfs, key: &str, path: &str) -> Option<Box<dyn Source>> {
    let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
    if v.resolves_on_use(path) {
        return None;
    }
    #[cfg(unix)]
    if let Some((reader, len)) = v.detached_map_reader(path) {
        return Some(Box::new(Region::new(key, 0, len, Box::new(move || {
            Ok(Box::new(std::io::BufReader::new(reader.clone())))
        }))));
    }
    if let Some(h) = v.host_file(path) {
        return Some(host_region(key, h));
    }
    let r = v.open(path, vfs::OpenOptions::default()).ok()?;
    let len = v
        .query_information(r.handle)
        .map(|i| i.metadata.end_of_file);
    let _ = v.close(r.handle);
    let len = len.ok()?;
    drop(v);
    let (vfs, path) = (Arc::clone(vfs), path.to_owned());
    Some(Box::new(Region::new(
        key,
        0,
        len,
        Box::new(move || {
            let f = VfsFile::open(Arc::clone(&vfs), &path)?;
            Ok(Box::new(std::io::BufReader::with_capacity(
                VfsFile::CHUNK,
                f,
            )))
        }),
    )))
}

pub fn host_region(key: &str, file: vfs::HostFile) -> Box<dyn Source> {
    Box::new(Region::new(key, file.offset, file.len, Box::new(move || {
        let pinned = &file;
        Ok(Box::new(std::io::BufReader::new(std::fs::File::open(&pinned.path)?)))
    })))
}

/// A file read through the VFS, a chunk per lock, so the game's own reads
/// wait at most one chunk.
pub struct VfsFile {
    vfs: SharedVfs,
    handle: vfs::Handle,
    pos: u64,
    len: u64,
}

impl VfsFile {
    pub const CHUNK: usize = 256 * 1024;

    pub fn open(vfs: SharedVfs, path: &str) -> std::io::Result<Self> {
        let err = |e: vfs::Error| std::io::Error::other(format!("{path}: {e:?}"));
        let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
        let r = v.open(path, vfs::OpenOptions::default()).map_err(err)?;
        let len = match v.query_information(r.handle) {
            Ok(i) => i.metadata.end_of_file,
            Err(e) => {
                let _ = v.close(r.handle);
                return Err(err(e));
            }
        };
        drop(v);
        Ok(VfsFile {
            vfs,
            handle: r.handle,
            pos: 0,
            len,
        })
    }
}

impl Read for VfsFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        let n = buf
            .len()
            .min(Self::CHUNK)
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        if n == 0 {
            return Ok(0);
        }
        let mut v = self.vfs.lock().unwrap_or_else(|e| e.into_inner());
        let got = v
            .read(self.handle, vfs::Offset::Absolute(self.pos), &mut buf[..n])
            .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        self.pos += got as u64;
        Ok(got)
    }
}

impl Seek for VfsFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = at.ok_or_else(|| std::io::Error::other("seek before the start"))?;
        Ok(self.pos)
    }
}

impl Drop for VfsFile {
    fn drop(&mut self) {
        let _ = self
            .vfs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .close(self.handle);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("boot-bots-nav-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn storage(root: &Path) -> SharedVfs {
        let cfg = vfs::Config::new(root, crate::new_maps::HALO2_TITLE);
        Arc::new(Mutex::new(vfs::Vfs::with_storage(cfg).unwrap()))
    }

    /// A content package's map: a synthetic cache header and a tail.
    fn put_package_map(root: &Path, offer: &str, name: &str) -> Vec<u8> {
        let dir = vfs::Config::new(root, crate::new_maps::HALO2_TITLE).title_data_dir().join(vfs::CONTENT_DIR).join(offer);
        std::fs::create_dir_all(&dir).unwrap();
        let mut b = vec![0u8; autonav::MAP_HEADER_LEN + 4096];
        b[..4].copy_from_slice(b"daeh");
        b[0x140..0x144].copy_from_slice(&1u32.to_le_bytes());
        b[0x198..0x198 + name.len()].copy_from_slice(name.as_bytes());
        b[0x7fc..0x800].copy_from_slice(b"toof");
        for (i, x) in b[0x800..].iter_mut().enumerate() {
            *x = i as u8;
        }
        std::fs::write(dir.join(format!("{name}.map")), &b).unwrap();
        b
    }

    #[test]
    fn the_launch_reads_and_builds_nothing() {
        let root = tmp("read-path");
        read_path(&root);
        assert!(!root.join("bots").exists());
        std::fs::create_dir_all(root.join("bots")).unwrap();
        assert!(!has_meshes(&root.join("bots")));
        std::fs::write(root.join("bots").join("m.0.bots"), b"x").unwrap();
        assert!(has_meshes(&root.join("bots")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_vfs_file_reads_and_seeks_in_chunks() {
        let root = tmp("read");
        let vfs = storage(&root);
        let bytes = put_package_map(&root, "4d53006400000401", "m");
        let path = format!(
            "{}\\TDATA\\{:08X}\\$c\\4d53006400000401\\m.map",
            vfs::DATA_DEVICE,
            crate::new_maps::HALO2_TITLE
        );
        let mut f = VfsFile::open(Arc::clone(&vfs), &path).unwrap();
        let mut all = Vec::new();
        f.read_to_end(&mut all).unwrap();
        assert_eq!(all, bytes);
        assert_eq!(f.seek(SeekFrom::End(-4)).unwrap(), bytes.len() as u64 - 4);
        let mut tail = [0u8; 8];
        assert_eq!(f.read(&mut tail).unwrap(), 4);
        assert_eq!(tail[..4], bytes[bytes.len() - 4..]);
        f.seek(SeekFrom::Start(0x198)).unwrap();
        let mut name = [0u8; 1];
        f.read_exact(&mut name).unwrap();
        assert_eq!(&name, b"m");
        assert!(f.seek(SeekFrom::Current(-0x1000)).is_err());
        drop(f);
        assert!(VfsFile::open(vfs, "\\Device\\Harddisk0\\Partition1\\nothing.map").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
