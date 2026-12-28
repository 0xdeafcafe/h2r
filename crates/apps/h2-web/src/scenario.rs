//! A level's scenario document for Studio
//! (docs/apps/studio-web/studio-crates.md, "Opening a map in a document").
//!
//! The scenario document ([`Session`]) reads a level's structure and its
//! geometry as well as its tags, and some of that from the shared caches
//! beside the map. The disc worker opens it once over files that note
//! which blocks were read ([`record`]) and sends those blocks of every
//! file as one buffer ([`encode`]). Studio opens the same document with
//! the same code ([`open`]) from files made of them.
//!
//! The tag document is loaded over the same files, so the map's file that
//! Studio ends with serves both.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hostfs::{Fs, MemFs, Overlay, ReadOnly};
use scenario_edit::MapSource;
pub use scenario_edit::Session;
use tags::registry::Registry;

use crate::doc::WebDoc;
use crate::ranges::{Cursor, Ranges};

/// Where a level's files are in the file systems here and in Studio's.
pub const MAPS: &str = "/maps";

const MAGIC: &[u8; 4] = b"H2RS";
const VERSION: u32 = 1;

/// What is kept around a read: whole blocks, so a reader whose buffer
/// starts elsewhere still finds its bytes.
const BLOCK: u64 = 4096;

/// A file that notes which of its blocks were read.
struct Noted {
    source: Arc<dyn ReadOnly>,
    blocks: Mutex<BTreeSet<u64>>,
}

impl ReadOnly for Noted {
    fn size(&self) -> u64 {
        self.source.size()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read_at(offset, buf)?;
        if n > 0 {
            let last = (offset + n as u64 - 1) / BLOCK;
            self.blocks.lock().unwrap_or_else(|e| e.into_inner()).extend(offset / BLOCK..=last);
        }
        Ok(n)
    }
}

impl Noted {
    /// The noted blocks, read again: only their numbers are kept while the
    /// document is open.
    fn ranges(&self) -> io::Result<Ranges> {
        let size = self.source.size();
        let mut out = Ranges { len: size, end: size, ..Ranges::default() };
        let blocks = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = blocks.iter().copied().peekable();
        while let Some(first) = next.next() {
            let mut last = first;
            while next.next_if_eq(&(last + 1)).is_some() {
                last += 1;
            }
            let at = first * BLOCK;
            let mut run = vec![0; (((last + 1) * BLOCK).min(size) - at) as usize];
            let mut got = 0;
            while got < run.len() {
                match self.source.read_at(at + got as u64, &mut run[got..])? {
                    0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                    n => got += n,
                }
            }
            out.keep_run(at, run);
        }
        Ok(out)
    }
}

/// What the worker found while it read a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Summary {
    /// Placements with a position.
    pub placements: usize,
    /// Triangles of the structure.
    pub triangles: usize,
    /// Bytes sent, of every file.
    pub held: u64,
}

/// The scenario document of the level at `path` of `fs`, without the art
/// (sky, models, textures). Studio's page reads what it draws of it later.
pub fn open(fs: Arc<dyn Fs>, path: &Path) -> Result<Session, String> {
    let mut session = Session::new();
    session.build_scenes = false;
    session.open(MapSource::on(fs, path)).map_err(|e| e.to_string())?;
    Ok(session)
}

/// The page presents the shape first and advances collision between
/// frames. It has its own incremental readers for sky, textures and models.
pub fn open_shape(fs: Arc<dyn Fs>, path: &Path) -> Result<(Session, Box<scenario_edit::session::ReadDetails>), String> {
    let mut session = Session::new();
    session.build_scenes = false;
    let mut options = session.read_options();
    options.defer_details = true;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("map");
    let mut read = scenario_edit::session::read_map(
        MapSource::on(fs, path), name, "", &options, &mut |_| true,
    ).map_err(|e| e.to_string())?;
    let details = read.take_details().ok_or("missing collision reader")?;
    session.install(read);
    Ok((session, details))
}

/// Open the level `files[0]`, with the shared caches after it, and give
/// back what was read of each file, by name. A file nothing read is left
/// out.
pub fn record(
    files: Vec<(String, Arc<dyn ReadOnly>)>,
    registry: &'static Registry,
) -> Result<(Summary, Vec<(String, Ranges)>), String> {
    let mut noted: Vec<(String, Arc<Noted>)> = Vec::new();
    let mut fs = Overlay::new(Arc::new(MemFs::new()));
    for (name, source) in files {
        // A level opened from a shared cache's own file is not its sibling.
        if noted.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let file = Arc::new(Noted { source, blocks: Mutex::default() });
        fs.add(&maps_path(&name), file.clone()).map_err(|e| format!("{name}: {e}"))?;
        noted.push((name, file));
    }
    let level = maps_path(&noted.first().ok_or("no map to read")?.0);
    let fs: Arc<dyn Fs> = Arc::new(fs);
    load_tags(&fs, &level, registry)?;
    let (session, details) = open_shape(fs.clone(), &level)?;
    drop(details);
    // The continuation only reads the raw structure tags. Record their
    // ranges here without classifying every face a second time.
    let mut map = MapSource::on(fs, &level).open().map_err(|e| e.to_string())?;
    if let Some(scenario) = session.scenario() {
        for id in scenario.structure_bsps().unwrap_or_default() {
            let _ = map.read_tag_bytes(id);
        }
    }
    drop(map);
    let mut summary =
        Summary { placements: session.markers().len(), triangles: session.world().0.len(), held: 0 };
    // Its memory goes before the bytes are read again.
    drop(session);
    let mut out = Vec::new();
    for (name, file) in noted {
        let ranges = file.ranges().map_err(|e| format!("{name}: {e}"))?;
        if ranges.held() > 0 {
            summary.held += ranges.held();
            out.push((name, ranges));
        }
    }
    Ok((summary, out))
}

/// The path of the file `name` in [`MAPS`].
pub fn maps_path(name: &str) -> PathBuf {
    Path::new(MAPS).join(name)
}

/// The tag document of the map at `path` of `fs`.
pub fn load_tags(fs: &Arc<dyn Fs>, path: &Path, registry: &'static Registry) -> Result<WebDoc, String> {
    let file = hostfs::portable::scoped(Arc::clone(fs), || hostfs::portable::File::open(path));
    let mut map = map::Map::from_reader(file.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    WebDoc::load(&mut map, registry).map_err(|e| e.to_string())
}

/// Write `map` with `changes`, when they are what `scenario_edit`'s save
/// carries (`save::carry`): a level's placements and tags, or the tag
/// document's alone. `None` for another buffer.
pub fn save_carried<R: io::Read + io::Seek>(map: &mut map::Map<R>, changes: &[u8], out: &mut (impl io::Write + io::Seek)) -> Option<Result<u64, String>> {
    use scenario_edit::save::carry;
    carry::is_carried(changes).then(|| carry::write_carried(map, changes, out).map_err(|e| e.to_string()))
}

/// A patch that [`patch`] made.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Patched {
    /// The SHA-256 of the map it is for, in hexadecimal.
    pub sha256: String,
    /// The patch's size.
    pub bytes: usize,
}

/// A map's SHA-256 ([`sum`]).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Summed {
    /// In hexadecimal.
    pub sha256: String,
}

/// The sum of the whole `map`, by which a map variant names it.
pub fn sum(map: &[u8]) -> Summed {
    Summed { sha256: scenario_edit::save::carry::sum(map).to_string() }
}

/// The map `base` with a level's `changes` in it, whole.
pub fn edited(base: &[u8], changes: &[u8]) -> Result<Vec<u8>, String> {
    scenario_edit::save::carry::edited(base, changes).map_err(|e| e.to_string())
}

/// The patch from the map `base` to `edited`, which a package keeps
/// (`save::carry::patch_between`). `what` is its description.
pub fn patch(base: &[u8], edited: &[u8], what: &str) -> (Patched, Vec<u8>) {
    let (sum, patch) = scenario_edit::save::carry::patch_between(base, edited, what);
    (Patched { sha256: sum.to_string(), bytes: patch.len() }, patch)
}

/// The map `base` with the `patch` that a package keeps of it laid over it.
/// `sha256` is of the map it was made for.
pub fn lay(base: Vec<u8>, sha256: &str, patch: &[u8]) -> Result<Vec<u8>, String> {
    let sum = sha256.parse().map_err(|_| "it names no map".to_owned())?;
    scenario_edit::save::carry::lay_patch(base, sum, patch).map_err(|e| e.to_string())
}

/// One buffer: `"H2RS"`, the version, the file count, then each file's
/// name and ranges ([`Ranges::encode`]), each after its length.
/// Little-endian.
pub fn encode(files: &[(String, Ranges)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(files.iter().map(|(n, r)| n.len() + r.encoded_len() + 8).sum::<usize>() + 12);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (name, ranges) in files {
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(ranges.encoded_len() as u32).to_le_bytes());
        ranges.encode_into(&mut out);
    }
    out
}

/// The files [`encode`] wrote, the level first.
pub fn decode(bytes: &[u8]) -> Result<Vec<(String, Ranges)>, String> {
    let mut r = Cursor { bytes, at: 0 };
    if r.take(4)? != MAGIC {
        return Err("not a level's files".into());
    }
    let version = r.u32()?;
    if version != VERSION {
        return Err(format!("level files version {version}, this build reads {VERSION}"));
    }
    let mut out = Vec::new();
    for _ in 0..r.u32()? {
        let n = r.u32()? as usize;
        let name = std::str::from_utf8(r.take(n)?).map_err(|e| e.to_string())?.to_owned();
        let n = r.u32()? as usize;
        out.push((name, Ranges::decode(r.take(n)?)?));
    }
    if r.at != bytes.len() {
        return Err("bytes after the last file".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
