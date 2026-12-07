//! What a folder of discs and maps holds, read without knowing a game:
//! each disc image's title and layout and its maps' header bytes, each
//! loose map's header bytes. A game's finder claims what it owns by these.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use xiso::{Entry, Xiso};

/// Bytes of map header kept per map: Halo 1 and Halo 2 headers are `0x800`.
pub const HEAD_LEN: usize = 0x800;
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFile {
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
    /// Seconds since the epoch.
    pub mtime: u64,
    /// What it is.
    pub layout: Layout,
    /// The `.map` files directly under `/maps/`, by stem.
    pub maps: Vec<MapFile>,
}

/// A folder's `.map` files, with each file's head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapDir {
    /// The folder.
    pub path: PathBuf,
    /// Its maps, by stem.
    pub maps: Vec<MapFile>,
    /// Their total size.
    pub bytes: u64,
    /// The newest one's mtime, seconds since the epoch.
    pub mtime: u64,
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

fn mtime_secs(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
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
        let mut out = Self { folder: dir.to_path_buf(), ..Self::default() };
        out.read_dir(dir);
        for sub in read_dir_sorted(dir).into_iter().filter(|p| p.is_dir()) {
            out.read_dir(&sub);
        }
        out.discs.sort_by(|a, b| a.path.cmp(&b.path));
        out.dirs.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn read_dir(&mut self, dir: &Path) {
        let mut maps = Vec::new();
        let (mut bytes, mut mtime) = (0, 0);
        for p in read_dir_sorted(dir) {
            let Ok(meta) = std::fs::metadata(&p) else { continue };
            if !meta.is_file() {
                continue;
            }
            if ext_is(&p, "iso") {
                self.discs.push(read_disc(&p, meta.len(), mtime_secs(&meta)));
            } else if ext_is(&p, "map") {
                let Ok(f) = File::open(&p) else { continue };
                let mut head = Vec::with_capacity(HEAD_LEN);
                if f.take(HEAD_LEN as u64).read_to_end(&mut head).is_err() {
                    continue;
                }
                maps.push(MapFile { stem: crate::stem_of(&p), head });
                bytes += meta.len();
                mtime = mtime.max(mtime_secs(&meta));
            }
        }
        if !maps.is_empty() {
            maps.sort_by(|a, b| a.stem.cmp(&b.stem));
            self.dirs.push(MapDir { path: dir.to_path_buf(), maps, bytes, mtime });
        }
    }
}

fn read_disc(path: &Path, bytes: u64, mtime: u64) -> Disc {
    let mut disc = Disc { path: path.to_path_buf(), bytes, mtime, layout: Layout::Unknown(String::new()), maps: Vec::new() };
    let opened = File::open(path).map_err(|e| format!("cannot open: {e}")).and_then(|f| {
        let mut iso = Xiso::open(BufReader::new(f)).map_err(|e| format!("not an Xbox disc image: {e}"))?;
        let entries = iso.entries().map_err(|e| format!("unreadable directory: {e}"))?;
        Ok((iso, entries))
    });
    match opened {
        Ok((mut iso, entries)) => {
            disc.layout = layout_of(&mut iso, &entries);
            disc.maps = disc_maps(&mut iso, &entries);
        }
        Err(why) => disc.layout = Layout::Unknown(why),
    }
    disc
}

fn layout_of<R: Read + Seek>(iso: &mut Xiso<R>, entries: &[Entry]) -> Layout {
    // The Map Pack carries a default.xbe too; its layout decides first.
    if xiso::mappack::is_map_pack(entries) {
        return Layout::MapPack;
    }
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
        // A map is hundreds of MB: read its header, not the file.
        let clip = Entry { size: e.size.min(HEAD_LEN as u32), ..e.clone() };
        let head = if clip.size == 0 { Vec::new() } else { iso.read(&clip).unwrap_or_default() };
        out.push(MapFile { stem: stem.to_owned(), head });
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    out
}
