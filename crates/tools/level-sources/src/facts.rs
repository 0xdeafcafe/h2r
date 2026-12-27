//! What a folder of discs and maps holds, read without knowing a game:
//! each disc image's title and layout and its maps' header bytes, each
//! loose map's header bytes. A game's finder claims what it owns by these.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use xiso::{Entry, Xiso};

/// Bytes of map header kept per map: Halo 1 and Halo 2 headers are `0x800`.
pub const HEAD_LEN: usize = 0x800;
/// Bytes of a container index's fixed head kept per `.utoc` (the UE5
/// IoStore toc header).
pub const TOC_HEAD_LEN: usize = 0x90;
/// The XBE is a few MB; anything far bigger is not one.
const XBE_MAX: u32 = 64 << 20;

/// What a disc image's directory says it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The Halo 2 Multiplayer Map Pack's layout (`xiso::mappack`).
    MapPack,
    /// An Xbox disc: the `default.xbe` certificate's title ID and name.
    Xbox {
        /// The title ID.
        title_id: u32,
        /// The title's name.
        title_name: String,
    },
    /// An Xbox 360 disc (a `default.xex`).
    Xbox360,
    /// Neither; why.
    Unknown(String),
}

/// One map file of a disc or a folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapFile {
    /// Loose file path, or path inside the disc.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
    /// Modification time since the epoch for loose files.
    pub mtime: Duration,
    /// Why the header could not be read, if the read failed.
    pub error: Option<String>,
    /// The file stem, lower case.
    pub stem: String,
    /// Up to [`HEAD_LEN`] bytes from the file's start.
    pub head: Vec<u8>,
}

/// A disc image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disc {
    /// The image.
    pub path: PathBuf,
    /// Its size.
    pub bytes: u64,
    /// Modification time since the epoch.
    pub mtime: Duration,
    /// What it is.
    pub layout: Layout,
    /// Level maps in the disc layout, sorted by stem.
    pub maps: Vec<MapFile>,
}

/// A folder's `.map` files, with each file's head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapDir {
    /// The folder.
    pub path: PathBuf,
    /// Its maps, by stem.
    pub maps: Vec<MapFile>,
    /// Its container indexes (`.utoc`), by stem.
    pub tocs: Vec<TocFile>,
}

/// A container index file of a folder: a `.utoc`, with its fixed head,
/// enough for a finder to claim it by content and read its chunk count,
/// flags and container id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TocFile {
    /// Loose file path.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
    /// Modification time since the epoch.
    pub mtime: Duration,
    /// The file stem, lower case.
    pub stem: String,
    /// Up to [`TOC_HEAD_LEN`] bytes from the file's start.
    pub head: Vec<u8>,
}

/// A folder and its immediate subfolders, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The folder looked in.
    pub folder: PathBuf,
    /// Disc images, sorted by path.
    pub discs: Vec<Disc>,
    /// Folders holding `.map` files, sorted by path.
    pub dirs: Vec<MapDir>,
}

fn ext_is(p: &Path, want: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(want))
}

fn modified(m: &std::fs::Metadata) -> Duration {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default()
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

impl Facts {
    /// Read `dir` and its immediate subfolders. A missing or unreadable
    /// folder gives empty facts.
    pub fn gather(dir: &Path) -> Self {
        Self::gather_with_disc(dir, None)
    }

    /// Also read the explicitly selected disc if it is a file outside the
    /// scan or its name has no image extension.
    pub fn gather_with_disc(dir: &Path, explicit: Option<&Path>) -> Self {
        let explicit: Vec<PathBuf> = explicit.filter(|p| p.is_file()).map(Path::to_owned).into_iter().collect();
        Self::gather_with_places(dir, &explicit, &[])
    }

    /// Also read `places` outside `dir`: a file is a disc image whatever its
    /// name says, a folder is read as `dir` is. What is found twice stays as
    /// it was found first, and a place that is not there gives nothing. A
    /// disc or a folder of maps in `away` is not read, wherever it is.
    pub fn gather_with_places(dir: &Path, places: &[PathBuf], away: &[PathBuf]) -> Self {
        let mut out = Self { folder: dir.to_owned(), ..Self::default() };
        out.read_folder(dir, away);
        for place in places {
            let Ok(meta) = std::fs::metadata(place) else { continue };
            if meta.is_dir() {
                out.read_folder(place, away);
            } else if meta.is_file() && !away.contains(place) && !out.has_disc(place) {
                out.discs.push(read_disc(place, meta.len(), modified(&meta)));
            }
        }
        out.discs.sort_by(|a, b| a.path.cmp(&b.path));
        out.dirs.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// Whether the disc at `path` was read, by this path or by another that
    /// leads to the same file.
    fn has_disc(&self, path: &Path) -> bool {
        if self.discs.iter().any(|d| d.path == path) {
            return true;
        }
        let target = path.canonicalize().ok();
        target.is_some() && self.discs.iter().any(|d| d.path.canonicalize().ok() == target)
    }

    /// The same for a folder of maps.
    fn has_dir(&self, path: &Path) -> bool {
        if self.dirs.iter().any(|d| d.path == path) {
            return true;
        }
        let target = path.canonicalize().ok();
        target.is_some() && self.dirs.iter().any(|d| d.path.canonicalize().ok() == target)
    }

    /// Read a folder and its immediate subfolders.
    fn read_folder(&mut self, dir: &Path, away: &[PathBuf]) {
        let entries = read_dir_sorted(dir);
        let subs: Vec<_> = entries.iter().filter(|p| p.is_dir()).cloned().collect();
        self.read_files(dir, entries, away);
        for sub in subs {
            self.read_files(&sub, read_dir_sorted(&sub), away);
        }
    }

    fn read_files(&mut self, dir: &Path, entries: Vec<PathBuf>, away: &[PathBuf]) {
        let mut maps = Vec::new();
        let mut tocs = Vec::new();
        let no_maps = away.iter().any(|a| a == dir);
        for path in entries {
            let is_toc = ext_is(&path, "utoc");
            let is_disc = ext_is(&path, "iso");
            if !is_toc && !is_disc && !ext_is(&path, "map") {
                continue;
            }
            if away.contains(&path) || (no_maps && !is_disc) {
                continue;
            }
            let meta = std::fs::metadata(&path);
            if meta.as_ref().is_ok_and(|m| !m.is_file()) {
                continue;
            }
            let bytes = meta.as_ref().map_or(0, |m| m.len());
            let mtime = meta.as_ref().map(modified).unwrap_or_default();
            if is_disc {
                if !self.has_disc(&path) {
                    self.discs.push(read_disc(&path, bytes, mtime));
                }
            } else if is_toc {
                // A container index: its fixed head is enough for a finder
                // to claim it by content.
                let mut head = Vec::with_capacity(TOC_HEAD_LEN);
                if File::open(&path)
                    .and_then(|f| f.take(TOC_HEAD_LEN as u64).read_to_end(&mut head))
                    .is_err()
                {
                    head.clear();
                }
                tocs.push(TocFile { stem: crate::stem_of(&path), path, bytes, mtime, head });
            } else {
                let mut head = Vec::with_capacity(HEAD_LEN);
                let result = File::open(&path)
                    .map_err(|e| format!("cannot open: {e}"))
                    .and_then(|f| f.take(HEAD_LEN as u64).read_to_end(&mut head)
                        .map_err(|e| format!("cannot read: {e}")));
                let error = result.err();
                if error.is_some() {
                    head.clear();
                }
                maps.push(MapFile { stem: crate::stem_of(&path), path, bytes, mtime, head, error });
            }
        }
        if (!maps.is_empty() || !tocs.is_empty()) && !self.has_dir(dir) {
            maps.sort_by(|a, b| a.stem.cmp(&b.stem));
            tocs.sort_by(|a, b| a.stem.cmp(&b.stem));
            self.dirs.push(MapDir { path: dir.to_owned(), maps, tocs });
        }
    }
}

fn read_disc(path: &Path, bytes: u64, mtime: Duration) -> Disc {
    let mut disc = Disc { path: path.to_path_buf(), bytes, mtime, layout: Layout::Unknown(String::new()), maps: Vec::new() };
    let opened = File::open(path).map_err(|e| format!("cannot open: {e}")).and_then(|f| {
        let mut iso = Xiso::open(BufReader::new(f)).map_err(|e| format!("not an Xbox disc image: {e}"))?;
        let entries = iso.entries().map_err(|e| format!("unreadable directory: {e}"))?;
        Ok((iso, entries))
    });
    match opened {
        Ok((mut iso, entries)) => {
            let pack = xiso::mappack::maps(&entries);
            if pack.is_empty() {
                disc.layout = layout_of(&mut iso, &entries);
                disc.maps = disc_maps(&mut iso, &entries);
            } else {
                disc.layout = Layout::MapPack;
                disc.maps = pack.iter().map(|m| read_map(&mut iso, &m.entry, m.name.to_ascii_lowercase())).collect();
            }
            disc.maps.sort_by(|a, b| a.stem.cmp(&b.stem));
        }
        Err(why) => disc.layout = Layout::Unknown(why),
    }
    disc
}

fn layout_of<R: Read + Seek>(iso: &mut Xiso<R>, entries: &[Entry]) -> Layout {
    let find = |name: &str| entries.iter().find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(name));
    if let Some(x) = find("/default.xbe") {
        if x.size > XBE_MAX {
            return Layout::Unknown(format!("default.xbe is {} bytes, too big for an XBE", x.size));
        }
        let parsed = iso
            .read(x)
            .map_err(|e| format!("default.xbe unreadable: {e}"))
            .and_then(|b| {
                xbe::Xbe::parse(&b).map(|x| x.certificate).map_err(|e| format!("default.xbe: {e}"))
            });
        return match parsed {
            Ok(cert) => Layout::Xbox { title_id: cert.title_id, title_name: cert.title_name },
            Err(why) => Layout::Unknown(why),
        };
    }
    if find("/default.xex").is_some() {
        return Layout::Xbox360;
    }
    Layout::Unknown("disc image with no default.xbe or default.xex".into())
}

/// The `.map` files directly under `/maps/`, with their heads.
fn disc_maps<R: Read + Seek>(iso: &mut Xiso<R>, entries: &[Entry]) -> Vec<MapFile> {
    let mut out = Vec::new();
    for e in entries.iter().filter(|e| !e.is_dir) {
        let lower = e.path.to_ascii_lowercase();
        let Some(stem) = lower.strip_prefix("/maps/").and_then(|n| n.strip_suffix(".map")) else { continue };
        if stem.contains('/') {
            continue;
        }
        out.push(read_map(iso, e, stem.to_owned()));
    }
    out
}

fn read_map<R: Read + Seek>(iso: &mut Xiso<R>, e: &Entry, stem: String) -> MapFile {
    let clip = Entry { size: e.size.min(HEAD_LEN as u32), ..e.clone() };
    // Keep a readable prefix of a truncated map. Eight bytes identify the
    // edition even when the rest of the mode header is damaged.
    let mut head = Vec::with_capacity(clip.size as usize);
    let error = match iso.copy_to(&clip, &mut head) {
        Ok(n) if n == u64::from(clip.size) => None,
        Ok(_) => Some("map unreadable: failed to fill whole buffer".into()),
        Err(xiso::Error::Io(e)) => Some(format!("map unreadable: {e}")),
        Err(e) => Some(format!("map unreadable: {e}")),
    };
    MapFile { stem, path: PathBuf::from(&e.path), bytes: e.size.into(), mtime: Duration::ZERO, head, error }
}
