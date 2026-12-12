//! Plain `h2 import`: finds what the disc folder holds and shows it, to
//! import what is picked (docs/apps/cli/import.md). [`run`] is the command; the
//! imports are an [`Installer`] the `h2` crate supplies (one per source, the
//! same as `h2 import halo1|halo2|halo3`), and [`ui`] is the full-screen
//! picker.
//!
//! [`scan`] looks at the folder and its immediate subfolders and names every
//! source by its contents, never its file name: an `.iso` by the XBE title ID
//! or its layout, a `.map` by its cache header.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub mod log;
pub mod schedule;
pub mod ring;
pub mod run;
pub mod ui;

pub use run::{Args, Event, Install, Installer, event_line, parse_args, pick, run, yes_picks};

use xiso::{Entry, Xiso};

/// Halo 2's title ID in the XBE certificate.
const HALO2_TITLE_ID: u32 = 0x4D53_0064;
/// The Halo 3 (Xbox 360) cache version, `head` at 0, big-endian at 4.
const H3_VERSION: u32 = 11;
/// Halo 1 PC's resource files: `.map` by name, not cache files.
const H1_RESOURCE_MAPS: [&str; 3] = ["bitmaps", "sounds", "loc"];
/// Bytes of map header read: the Halo 1 and Halo 2 headers are `0x800`.
const HEAD_LEN: usize = 0x800;
/// The Halo 2 header's build string.
const H2_BUILD_AT: usize = 0x120;
/// The XBE is a few MB; anything far bigger is not one.
const XBE_MAX: u32 = 64 << 20;

/// What a source is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// The Halo 2 Xbox disc.
    Halo2Xbox,
    /// The Halo 2 Multiplayer Map Pack disc.
    MapPack,
    /// The Halo: Combat Evolved Xbox disc.
    Halo1Xbox,
    /// The Halo 3 Xbox 360 disc.
    Halo3Xbox,
    /// A folder of Halo PC retail levels and resource maps.
    Halo1Pc,
    /// A folder of Halo Custom Edition (community) maps.
    Halo1Ce,
    /// A folder of Halo 2 Xbox (version 8, retail build) maps, as h2x DLC.
    Halo2XboxDlc,
    /// A folder of Halo 2 Vista maps.
    Halo2Pc,
}

/// Whether the installer can take a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// An import exists for it.
    Supported,
    /// Detected, not importable.
    Unsupported,
}

impl Kind {
    /// What the user sees.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Halo2Xbox => "Halo 2 (Xbox disc)",
            Kind::MapPack => "Halo 2 Multiplayer Map Pack (Xbox disc)",
            Kind::Halo1Xbox => "Halo: Combat Evolved (Xbox disc)",
            Kind::Halo3Xbox => "Halo 3 (Xbox 360 disc)",
            Kind::Halo1Pc => "Halo PC levels",
            Kind::Halo1Ce => "Halo Custom Edition maps",
            Kind::Halo2XboxDlc => "Halo 2 Xbox DLC maps",
            Kind::Halo2Pc => "Halo 2 Vista maps",
        }
    }

    /// Whether the installer takes it.
    pub fn status(self) -> Status {
        match self {
            Kind::Halo2Pc => Status::Unsupported,
            _ => Status::Supported,
        }
    }

    /// Every kind.
    pub const ALL: [Kind; 8] = [
        Kind::Halo2Xbox,
        Kind::MapPack,
        Kind::Halo2XboxDlc,
        Kind::Halo2Pc,
        Kind::Halo1Xbox,
        Kind::Halo1Pc,
        Kind::Halo1Ce,
        Kind::Halo3Xbox,
    ];

    /// A stable short name: the agent API's (Studio's `content.sources`).
    pub fn slug(self) -> &'static str {
        match self {
            Kind::Halo2Xbox => "halo2",
            Kind::MapPack => "mappack",
            Kind::Halo2XboxDlc => "dlc",
            Kind::Halo2Pc => "halo2-vista",
            Kind::Halo1Xbox => "halo1-xbox",
            Kind::Halo1Pc => "halo1-pc",
            Kind::Halo1Ce => "ce",
            Kind::Halo3Xbox => "halo3",
        }
    }

    /// The kind [`Kind::slug`] names.
    pub fn from_slug(slug: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.slug().eq_ignore_ascii_case(slug))
    }

    /// The game it belongs to.
    pub fn game(self) -> Game {
        match self {
            Kind::Halo2Xbox | Kind::MapPack | Kind::Halo2XboxDlc | Kind::Halo2Pc => Game::Halo2,
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => Game::Halo1,
            Kind::Halo3Xbox => Game::Halo3,
        }
    }
}

/// The game a source belongs to, in the order a list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Game {
    Halo2,
    Halo1,
    Halo3,
}

impl Game {
    pub const ALL: [Game; 3] = [Game::Halo2, Game::Halo1, Game::Halo3];

    pub fn label(self) -> &'static str {
        match self {
            Game::Halo2 => "Halo 2",
            Game::Halo1 => "Halo 1",
            Game::Halo3 => "Halo 3",
        }
    }
}

/// One thing the folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub kind: Kind,
    /// The disc image, or the folder of maps.
    pub path: PathBuf,
    /// Map file stems, lower case, sorted.
    pub maps: Vec<String>,
    /// The image's size, or the maps' total.
    pub bytes: u64,
    /// Seconds since the epoch: the image's, or the newest map's.
    pub mtime: u64,
}

/// A file the folder holds that no kind matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    pub path: PathBuf,
    pub reason: String,
}

/// What [`scan`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// Sorted by path, then kind.
    pub sources: Vec<Source>,
    /// `.iso` and `.map` files no kind matched, sorted by path.
    pub unknown: Vec<Unknown>,
}

impl Scan {
    /// A stable hash of every source's kind, path, size and mtime (FNV-1a;
    /// the same across runs and builds). It changes when a source is added,
    /// removed, resized or touched, and the maps' list is part of the size
    /// and time of a map folder. Studio's content home rescans on a change.
    pub fn fingerprint(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |b: &[u8]| {
            for &x in b {
                h ^= u64::from(x);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            h ^= 0xff;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for s in &self.sources {
            eat(format!("{:?}", s.kind).as_bytes());
            eat(s.path.to_string_lossy().as_bytes());
            eat(&s.bytes.to_le_bytes());
            eat(&s.mtime.to_le_bytes());
            eat(&(s.maps.len() as u64).to_le_bytes());
        }
        h
    }
}

/// Lists every source in `dir` and its immediate subfolders. A missing or
/// unreadable folder gives an empty scan.
pub fn scan(dir: &Path) -> Scan {
    let mut out = Scan::default();
    scan_dir(dir, &mut out);
    let mut subs: Vec<PathBuf> = read_dir_sorted(dir).into_iter().filter(|p| p.is_dir()).collect();
    subs.sort();
    for s in subs {
        scan_dir(&s, &mut out);
    }
    out.sources.sort_by(|a, b| (&a.path, a.kind).cmp(&(&b.path, b.kind)));
    out.unknown.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

fn ext_is(p: &Path, want: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(want))
}

fn mtime_secs(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

fn stem_lower(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The files of one folder: its discs, then its maps grouped by kind.
fn scan_dir(dir: &Path, out: &mut Scan) {
    let mut groups: Vec<(Kind, Source)> = Vec::new();
    for p in read_dir_sorted(dir) {
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if !meta.is_file() {
            continue;
        }
        if ext_is(&p, "iso") {
            match classify_iso(&p) {
                Ok((kind, maps)) => out.sources.push(Source {
                    kind,
                    path: p,
                    maps,
                    bytes: meta.len(),
                    mtime: mtime_secs(&meta),
                }),
                Err(reason) => out.unknown.push(Unknown { path: p, reason }),
            }
        } else if ext_is(&p, "map") {
            match classify_map(&p) {
                Ok(kind) => {
                    let at = match groups.iter().position(|(k, _)| *k == kind) {
                        Some(i) => i,
                        None => {
                            groups.push((kind, Source {
                                kind,
                                path: dir.to_path_buf(),
                                maps: Vec::new(),
                                bytes: 0,
                                mtime: 0,
                            }));
                            groups.len() - 1
                        }
                    };
                    let s = &mut groups[at].1;
                    s.maps.push(stem_lower(&p));
                    s.bytes += meta.len();
                    s.mtime = s.mtime.max(mtime_secs(&meta));
                }
                // Halo 1 PC's shared resource files sit beside its maps.
                Err(_) if H1_RESOURCE_MAPS.contains(&stem_lower(&p).as_str()) => {}
                Err(reason) => out.unknown.push(Unknown { path: p, reason }),
            }
        }
    }
    for (_, mut s) in groups {
        s.maps.sort();
        out.sources.push(s);
    }
}

/// What a `.map` is, from its header.
fn classify_map(path: &Path) -> Result<Kind, String> {
    let mut f = File::open(path).map_err(|e| format!("cannot open: {e}"))?;
    let mut head = Vec::with_capacity(HEAD_LEN);
    (&mut f).take(HEAD_LEN as u64).read_to_end(&mut head).map_err(|e| format!("cannot read: {e}"))?;
    classify_head(&head)
}

/// What a map header (its first bytes) is. `daeh` is the Halo 1 and Halo 2
/// signature (little-endian `head`), `head` Halo 3's.
pub fn classify_head(head: &[u8]) -> Result<Kind, String> {
    if head.len() < 8 {
        return Err(format!("{} bytes: too short for a map header", head.len()));
    }
    let version = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    // The Xbox 360 writes the version word big-endian.
    let version_be = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
    match &head[0..4] {
        b"daeh" => match version {
            h1_map::CE_VERSION => Ok(Kind::Halo1Ce),
            h1_map::PC_RETAIL_VERSION => Ok(Kind::Halo1Pc),
            h1_map::VERSION => Err("Halo 1 Xbox map: import it from the Halo 1 disc".into()),
            8 => {
                let build = head.get(H2_BUILD_AT..H2_BUILD_AT + 32).map(c_str).unwrap_or_default();
                if build == map::build::BUILD_STRING {
                    Ok(Kind::Halo2XboxDlc)
                } else {
                    Ok(Kind::Halo2Pc)
                }
            }
            v => Err(format!("`daeh` map, cache version {v}: not a version this reader knows")),
        },
        b"head" if version_be == H3_VERSION => Err("Halo 3 map: import it from the Halo 3 disc".into()),
        b"head" => Err(format!("`head` map, cache version {version_be}: not a version this reader knows")),
        _ => Err("not a map: no `daeh` or `head` signature".into()),
    }
}

fn c_str(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// What a disc image is, with the stems of its maps.
fn classify_iso(path: &Path) -> Result<(Kind, Vec<String>), String> {
    let f = File::open(path).map_err(|e| format!("cannot open: {e}"))?;
    let mut iso = Xiso::open(BufReader::new(f)).map_err(|e| format!("not an Xbox disc image: {e}"))?;
    let entries = iso.entries().map_err(|e| format!("unreadable directory: {e}"))?;
    classify_entries(iso, &entries)
}

/// The `.map` files directly under `/maps/`, as entry and lower-case stem.
fn disc_map_entries(entries: &[Entry]) -> Vec<(&Entry, String)> {
    let mut v: Vec<(&Entry, String)> = entries
        .iter()
        .filter(|e| !e.is_dir)
        .filter_map(|e| {
            let lower = e.path.to_ascii_lowercase();
            let name = lower.strip_prefix("/maps/")?;
            let stem = name.strip_suffix(".map")?;
            (!stem.contains('/')).then(|| (e, stem.to_owned()))
        })
        .collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

fn disc_maps(entries: &[Entry]) -> Vec<String> {
    disc_map_entries(entries).into_iter().map(|(_, s)| s).collect()
}

fn classify_entries<R: Read + Seek>(
    mut iso: Xiso<R>, entries: &[Entry],
) -> Result<(Kind, Vec<String>), String> {
    // The Map Pack carries a default.xbe too; its layout decides first.
    if xiso::mappack::is_map_pack(entries) {
        let mut maps: Vec<String> =
            xiso::mappack::maps(entries).into_iter().map(|m| m.name.to_ascii_lowercase()).collect();
        maps.sort();
        return Ok((Kind::MapPack, maps));
    }
    let find = |name: &str| entries.iter().find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(name));
    if let Some(x) = find("/default.xbe") {
        if x.size > XBE_MAX {
            return Err(format!("default.xbe is {} bytes, too big for an XBE", x.size));
        }
        let bytes = iso.read(x).map_err(|e| format!("default.xbe unreadable: {e}"))?;
        let cert = xbe::Xbe::parse(&bytes).map_err(|e| format!("default.xbe: {e}"))?.certificate;
        return match cert.title_id {
            HALO2_TITLE_ID => Ok((Kind::Halo2Xbox, disc_maps(entries))),
            h1_map::disc::HALO1_TITLE_ID => Ok((Kind::Halo1Xbox, disc_maps(entries))),
            t => Err(format!("Xbox disc, title {t:08X} ({}): not a game this installs", cert.title_name)),
        };
    }
    if find("/default.xex").is_some() {
        let maps = disc_map_entries(entries);
        let (first, _) = maps.first().ok_or("Xbox 360 disc with no maps/*.map: not Halo 3")?;
        let (at, len) = iso.file_range(first);
        if len < 8 {
            return Err("Xbox 360 disc: first map too short".into());
        }
        // A map is hundreds of MB: read its header in place, not the file.
        let mut head = [0u8; 8];
        let mut r = iso.into_inner();
        r.seek(SeekFrom::Start(at))
            .and_then(|_| r.read_exact(&mut head))
            .map_err(|e| format!("map unreadable: {e}"))?;
        return if &head[0..4] == b"head"
            && u32::from_be_bytes([head[4], head[5], head[6], head[7]]) == H3_VERSION
        {
            Ok((Kind::Halo3Xbox, maps.into_iter().map(|(_, s)| s).collect()))
        } else {
            Err("Xbox 360 disc whose maps are not Halo 3 cache version 11".into())
        };
    }
    Err("disc image with no default.xbe or default.xex".into())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;
