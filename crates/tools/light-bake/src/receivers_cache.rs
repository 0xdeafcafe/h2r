//! The receivers' cache (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The receivers' cache"): a BSP's pages as [`crate::receivers::resolve`]
//! leaves them, kept beside the transport cache so a bake of the same
//! geometry at the same density rasterises and traces nothing for them.
//!
//! The file is `receivers-<density>x.h2gi` (a `.h2gi`, so no package ships
//! it: each machine bakes its own) and is named by a key over everything
//! the receivers read ([`key`]): the mesh, the tracer's triangles and
//! coverage masks, the pages and their density, and [`VERSION`]. A file
//! whose key differs is baked over.
//!
//! The pages are written and read in the bake's order, one at a time, so
//! neither side holds more than a page beyond what the bake holds.
//!
//! | Part | Bytes |
//! |---|---|
//! | magic `H2RC`, [`VERSION`], key | 4, 4, 32 |
//! | pages | 4 |
//! | a page: index, width, height, edge texels, texels | 4 each |
//! | its texels ([`Texel`], 60 bytes) | 60 a texel |
//! | its footprints: rows, then the index (4 a texel), the points (192 a row), the lifted bits (2 a row, padded to 4) | |
use crate::receivers::{FOOTPRINT, Footprints, Mesh, Page, Texel};
use crate::{V3, World};
use anyhow::{Context, Result, bail, ensure};
use content_hash::{Hasher, Sha256};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"H2RC";
/// Bumped whenever the receivers change for the same inputs (the
/// rasteriser, `receivers::resolve`). Version 2: the rasteriser
/// interpolates the vertex normals, and a normal leaning past
/// `receivers::SMOOTH_LEAN` is turned to it.
pub const VERSION: u32 = 2;

/// The cache's file for pages baked at `density` texels a retail texel,
/// in `dir`.
pub fn path(dir: &Path, density: u32) -> PathBuf {
    dir.join(format!("receivers-{density}x.h2gi"))
}

/// The key a cache is named by: everything [`crate::receivers::resolve`]
/// reads for `pages` (index and size at `density`) of `mesh`, traced
/// against `world`'s triangles under `masks`.
pub fn key(mesh: &Mesh, world: &World, masks: &crate::mask::Masks, pages: &[(u32, [u32; 2])]) -> Sha256 {
    let mut h = Hasher::default();
    h.update(MAGIC);
    h.update(&VERSION.to_le_bytes());
    let mut words: Vec<u32> = Vec::with_capacity(mesh.tris.len() * 40);
    let v3 = |w: &mut Vec<u32>, v: V3| w.extend(v.map(f32::to_bits));
    for t in &mesh.tris {
        for v in &t.v {
            v3(&mut words, v.position);
            v3(&mut words, v.normal);
            words.extend(v.tangent.map(f32::to_bits));
            words.extend(v.uv.map(f32::to_bits));
        }
        words.push(t.page);
        words.push(t.chart);
    }
    h.update(&(mesh.tris.len() as u64).to_le_bytes());
    h.update(bytemuck::cast_slice(&words));
    words.clear();
    for t in &world.tris {
        for p in t.p {
            v3(&mut words, p);
        }
        for uv in t.uv {
            words.extend(uv.map(f32::to_bits));
        }
        words.push(t.material);
        words.push(t.cluster);
    }
    h.update(&(world.tris.len() as u64).to_le_bytes());
    h.update(bytemuck::cast_slice(&words));
    h.update(&(masks.materials().len() as u64).to_le_bytes());
    h.update(bytemuck::cast_slice(masks.materials()));
    h.update(bytemuck::cast_slice(masks.words()));
    h.update(&(pages.len() as u64).to_le_bytes());
    for (index, size) in pages {
        h.update(&index.to_le_bytes());
        h.update(&size[0].to_le_bytes());
        h.update(&size[1].to_le_bytes());
    }
    h.finish()
}

fn u32_of(r: &mut impl Read) -> Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn pods<T: bytemuck::Pod>(r: &mut impl Read, n: usize) -> Result<Vec<T>> {
    let mut bytes = vec![0u8; n * std::mem::size_of::<T>()];
    r.read_exact(&mut bytes)?;
    Ok(bytemuck::pod_collect_to_vec(&bytes))
}

/// A cache being read, a page at a time in the bake's order.
pub struct Reader {
    file: BufReader<std::fs::File>,
    left: u32,
}

impl Reader {
    /// The cache at `path` when it is there and its key is `key`; `None`
    /// otherwise (a missing file silently, any other reason on stderr).
    pub fn open(path: &Path, key: &Sha256) -> Option<Self> {
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                eprintln!("light bake: {}: {e}; the receivers are made again", path.display());
                return None;
            }
        };
        let mut file = BufReader::with_capacity(1 << 20, file);
        let head = (|| -> Result<u32> {
            let mut magic = [0u8; 4];
            file.read_exact(&mut magic)?;
            ensure!(&magic == MAGIC, "not a receivers cache");
            ensure!(u32_of(&mut file)? == VERSION, "another version");
            let mut theirs = [0u8; 32];
            file.read_exact(&mut theirs)?;
            ensure!(theirs == key.0, "another BSP's geometry or density");
            u32_of(&mut file)
        })();
        match head {
            Ok(left) => Some(Self { file, left }),
            Err(e) => {
                eprintln!("light bake: {}: {e:#}; the receivers are made again", path.display());
                None
            }
        }
    }

    /// The next page, which must be page `index` of `size`, and its edge
    /// texels.
    pub fn next(&mut self, index: u32, size: [u32; 2]) -> Result<(Page, usize)> {
        ensure!(self.left > 0, "the cache has no more pages");
        self.left -= 1;
        let f = &mut self.file;
        let (i, w, h) = (u32_of(f)?, u32_of(f)?, u32_of(f)?);
        ensure!(
            (i, [w, h]) == (index, size),
            "the cache's page {i} of {w} by {h} is not page {index} of {size:?}"
        );
        let edges = u32_of(f)? as usize;
        let n = u32_of(f)? as usize;
        ensure!(n == (w * h) as usize, "a page's texels are width by height");
        let texels: Vec<Texel> = pods(f, n)?;
        let rows = u32_of(f)? as usize;
        let footprints = if rows == u32::MAX as usize {
            None
        } else {
            let index: Vec<u32> = pods(f, n)?;
            let points: Vec<[V3; FOOTPRINT]> = pods(f, rows)?;
            let lifted: Vec<u16> = pods(f, rows.next_multiple_of(2))?;
            Some(Footprints {
                index,
                points,
                lifted: lifted[..rows].to_vec(),
            })
        };
        Ok((
            Page {
                index,
                size,
                texels,
                footprints,
            },
            edges,
        ))
    }
}

/// A cache being written beside its file, renamed over it when every
/// page is in.
pub struct Writer {
    file: BufWriter<std::fs::File>,
    tmp: PathBuf,
    path: PathBuf,
    left: u32,
}

impl Writer {
    pub fn create(path: &Path, key: &Sha256, pages: u32) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let tmp = path.with_extension("h2gi.tmp");
        let file = std::fs::File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
        let mut file = BufWriter::with_capacity(1 << 20, file);
        file.write_all(MAGIC)?;
        file.write_all(&VERSION.to_le_bytes())?;
        file.write_all(&key.0)?;
        file.write_all(&pages.to_le_bytes())?;
        Ok(Self {
            file,
            tmp,
            path: path.to_owned(),
            left: pages,
        })
    }

    /// Writes the next page, resolved, with its edge texels.
    pub fn page(&mut self, page: &Page, edges: usize) -> Result<()> {
        if self.left == 0 {
            bail!("more pages than the cache was made for");
        }
        self.left -= 1;
        let f = &mut self.file;
        for v in [page.index, page.size[0], page.size[1], edges as u32, page.texels.len() as u32] {
            f.write_all(&v.to_le_bytes())?;
        }
        f.write_all(bytemuck::cast_slice(&page.texels))?;
        match &page.footprints {
            None => f.write_all(&u32::MAX.to_le_bytes())?,
            Some(fp) => {
                f.write_all(&(fp.points.len() as u32).to_le_bytes())?;
                f.write_all(bytemuck::cast_slice(&fp.index))?;
                f.write_all(bytemuck::cast_slice(&fp.points))?;
                let mut lifted = fp.lifted.clone();
                lifted.resize(lifted.len().next_multiple_of(2), 0);
                f.write_all(bytemuck::cast_slice(&lifted))?;
            }
        }
        Ok(())
    }

    /// Publishes the file: every page must be in.
    pub fn finish(mut self) -> Result<()> {
        ensure!(self.left == 0, "{} pages short", self.left);
        self.file.flush()?;
        drop(self.file);
        std::fs::rename(&self.tmp, &self.path).with_context(|| format!("publish {}", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receivers::{MeshTri, Vertex};

    fn tri(page: u32) -> MeshTri {
        let v = |p: V3, uv: [f32; 2]| Vertex {
            position: p,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv,
        };
        MeshTri {
            v: [
                v([0.0, 0.0, 0.0], [0.05, 0.05]),
                v([4.0, 0.0, 0.0], [0.95, 0.05]),
                v([0.0, 4.0, 0.0], [0.05, 0.95]),
            ],
            page,
            chart: 0,
        }
    }

    /// Pages written come back the same, footprints and all; a page out of
    /// order, or another key, is refused.
    #[test]
    fn pages_round_trip_and_another_key_is_refused() {
        let mesh = Mesh {
            tris: vec![tri(0), tri(1)],
        };
        let mut a = crate::receivers::reference(&mesh, 0, [8, 8]);
        crate::receivers::resolve(&mesh, &mut a, &|r: &[crate::flat::Ray]| vec![crate::flat::Record::MISS; r.len()]);
        assert!(a.footprints.is_some());
        let b = crate::receivers::reference(&mesh, 1, [4, 3]);
        let dir = std::env::temp_dir().join(format!("receivers-cache-{}", std::process::id()));
        let path = path(&dir, 1);
        let key = Sha256::of(b"one");
        let mut w = Writer::create(&path, &key, 2).unwrap();
        w.page(&a, 3).unwrap();
        w.page(&b, 0).unwrap();
        w.finish().unwrap();
        let mut r = Reader::open(&path, &key).unwrap();
        assert_eq!(r.next(0, [8, 8]).unwrap(), (a, 3));
        assert_eq!(r.next(1, [4, 3]).unwrap(), (b, 0));
        assert!(r.next(2, [1, 1]).is_err());
        assert!(Reader::open(&path, &Sha256::of(b"two")).is_none());
        let mut r = Reader::open(&path, &key).unwrap();
        assert!(r.next(1, [4, 3]).is_err(), "page 0 comes first");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
