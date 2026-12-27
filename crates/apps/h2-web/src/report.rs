//! What the page shows about a disc: plain data built from the format
//! crates, with no browser in it, so the host tests cover it.

use serde::Serialize;
use std::collections::BTreeMap;
use std::io::{Read, Seek};

/// The files a disc or folder holds that the page reports on.
#[derive(Debug, Serialize)]
pub struct DiscReport {
    /// "iso" for a disc image, "folder" for loose files (the page fills that in).
    pub source: &'static str,
    /// Byte offset of the game partition in the image (0 for an XISO).
    pub partition_offset: u64,
    pub files: usize,
    pub xbe: Option<XbeReport>,
    pub maps: Vec<MapReport>,
    /// Files the reports couldn't read, with why. The page lists them.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Serialize)]
pub struct Problem {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct XbeReport {
    pub path: String,
    pub bytes: usize,
    pub title_id: String,
    pub title_name: String,
    pub version: u32,
    pub kind: &'static str,
    pub base: u32,
    pub entry: u32,
    pub size_of_image: u32,
    pub sections: Vec<SectionReport>,
    pub libraries: Vec<LibraryReport>,
}

#[derive(Debug, Serialize)]
pub struct SectionReport {
    pub name: String,
    pub flags: String,
    pub va: u32,
    pub vsize: u32,
}

#[derive(Debug, Serialize)]
pub struct LibraryReport {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Serialize)]
pub struct MapReport {
    pub path: String,
    pub bytes: u64,
    pub name: String,
    pub kind: String,
    pub scenario: String,
    pub tags: usize,
    /// Tag count per group, most first.
    pub groups: Vec<(String, usize)>,
}

#[derive(Debug, Serialize)]
pub struct TagRow {
    pub group: String,
    pub name: String,
}

pub fn xbe(path: &str, data: &[u8]) -> Result<XbeReport, String> {
    let x = xbe::Xbe::parse(data).map_err(|e| e.to_string())?;
    Ok(XbeReport {
        path: path.to_owned(),
        bytes: data.len(),
        title_id: format!("{:08X}", x.certificate.title_id),
        title_name: x.certificate.title_name.clone(),
        version: x.certificate.version,
        kind: match x.kind {
            xbe::BuildKind::Retail => "retail",
            xbe::BuildKind::Debug => "debug",
            xbe::BuildKind::Chihiro => "chihiro",
        },
        base: x.base,
        entry: x.entry,
        size_of_image: x.size_of_image,
        sections: x
            .sections
            .iter()
            .map(|s| SectionReport { name: s.name.clone(), flags: s.flags.to_string(), va: s.va, vsize: s.vsize })
            .collect(),
        libraries: x
            .libraries
            .iter()
            .map(|l| LibraryReport { name: l.name.clone(), version: format!("{}.{}.{}", l.major, l.minor, l.build) })
            .collect(),
    })
}

fn cache_kind(t: map::CacheType) -> String {
    match t {
        map::CacheType::Campaign => "campaign".into(),
        map::CacheType::Multiplayer => "multiplayer".into(),
        map::CacheType::MainMenu => "main menu".into(),
        map::CacheType::Shared => "shared".into(),
        map::CacheType::SinglePlayerShared => "campaign shared".into(),
        map::CacheType::Unknown(n) => format!("unknown ({n})"),
    }
}

/// The map in `reader` at `base`, `length` bytes long.
pub fn map<R: Read + Seek>(path: &str, reader: R, base: u64, length: u64) -> Result<MapReport, String> {
    let m = map::Map::from_region(reader, base, length).map_err(|e| e.to_string())?;
    let h = m.header();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in m.tags() {
        *counts.entry(t.group.to_string()).or_default() += 1;
    }
    let mut groups: Vec<(String, usize)> = counts.into_iter().collect();
    groups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(MapReport {
        path: path.to_owned(),
        bytes: length,
        name: h.name.clone(),
        kind: cache_kind(h.cache_type),
        scenario: h.scenario_path.clone(),
        tags: m.tags().len(),
        groups,
    })
}

/// Every tag in the map, in index order: the page's tag browser.
pub fn map_tags<R: Read + Seek>(reader: R, base: u64, length: u64) -> Result<Vec<TagRow>, String> {
    let m = map::Map::from_region(reader, base, length).map_err(|e| e.to_string())?;
    Ok(m.tags()
        .iter()
        .map(|t| TagRow { group: t.group.to_string(), name: t.name.clone().unwrap_or_default() })
        .collect())
}

fn is_map(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".map")
}

pub(crate) fn is_font(path: &str) -> bool {
    path.to_ascii_lowercase().starts_with("/maps/fonts/")
}

/// A disc image. `open` hands out a fresh reader over the same image: the
/// directory walk and each map get their own.
pub fn iso<R: Read + Seek>(open: impl Fn() -> R) -> Result<DiscReport, String> {
    let mut disc = xiso::Xiso::open(open()).map_err(|e| e.to_string())?;
    let partition = disc.partition_offset();
    let entries = disc.entries().map_err(|e| e.to_string())?;
    let mut problems = Vec::new();
    let xbe = match entries.iter().find(|e| !e.is_dir && e.path.eq_ignore_ascii_case("/default.xbe")) {
        Some(e) => match disc.read(e).map_err(|e| e.to_string()).and_then(|b| xbe(&e.path, &b)) {
            Ok(x) => Some(x),
            Err(error) => {
                problems.push(Problem { path: e.path.clone(), error });
                None
            }
        },
        None => None,
    };
    let mut maps = Vec::new();
    for e in entries.iter().filter(|e| !e.is_dir && is_map(&e.path)) {
        let base = partition + u64::from(e.sector) * xiso::SECTOR;
        match map(&e.path, open(), base, u64::from(e.size)) {
            Ok(m) => maps.push(m),
            Err(error) => problems.push(Problem { path: e.path.clone(), error }),
        }
    }
    Ok(DiscReport {
        source: "iso",
        partition_offset: partition,
        files: entries.iter().filter(|e| !e.is_dir).count(),
        xbe,
        maps,
        problems,
    })
}

/// A disc image's first step: its files, the executable, and the maps still
/// to read. The page then reads each map with [`iso_map`], so it can show
/// progress map by map.
#[derive(Debug, Serialize)]
pub struct IsoListing {
    pub partition_offset: u64,
    pub files: usize,
    pub xbe: Option<XbeReport>,
    pub maps: Vec<Pending>,
    /// The files of `maps/fonts`, which the text of the game's screens is
    /// drawn with.
    pub fonts: Vec<Pending>,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Serialize)]
pub struct Pending {
    pub path: String,
    pub bytes: u64,
}

pub fn iso_list<R: Read + Seek>(reader: R) -> Result<IsoListing, String> {
    let mut disc = xiso::Xiso::open(reader).map_err(|e| e.to_string())?;
    let entries = disc.entries().map_err(|e| e.to_string())?;
    let mut problems = Vec::new();
    let xbe = match entries.iter().find(|e| !e.is_dir && e.path.eq_ignore_ascii_case("/default.xbe")) {
        Some(e) => match disc.read(e).map_err(|e| e.to_string()).and_then(|b| xbe(&e.path, &b)) {
            Ok(x) => Some(x),
            Err(error) => {
                problems.push(Problem { path: e.path.clone(), error });
                None
            }
        },
        None => None,
    };
    let list = |of: &dyn Fn(&str) -> bool| {
        let files = entries.iter().filter(|e| !e.is_dir && of(&e.path));
        files.map(|e| Pending { path: e.path.clone(), bytes: u64::from(e.size) }).collect()
    };
    Ok(IsoListing {
        partition_offset: disc.partition_offset(),
        files: entries.iter().filter(|e| !e.is_dir).count(),
        xbe,
        maps: list(&is_map),
        fonts: list(&is_font),
        problems,
    })
}

/// The map at `path` inside a disc image. `open` hands out fresh readers.
pub fn iso_map<R: Read + Seek>(open: impl Fn() -> R, path: &str) -> Result<MapReport, String> {
    let (base, len) = iso_file(open(), path)?;
    map(path, open(), base, len)
}

/// Where the map at `path` sits in the image `reader`: (base, length).
pub fn iso_file<R: Read + Seek>(reader: R, path: &str) -> Result<(u64, u64), String> {
    let mut disc = xiso::Xiso::open(reader).map_err(|e| e.to_string())?;
    let e = disc.find(path).map_err(|e| e.to_string())?;
    Ok((disc.partition_offset() + u64::from(e.sector) * xiso::SECTOR, u64::from(e.size)))
}


/// What a disc image is, read from its directory as
/// `level_sources::facts` reads it natively: the Map Pack's layout, an Xbox
/// disc's `default.xbe` title, or an Xbox 360 disc's `default.xex`. The page
/// sorts a picked folder's images by it (web/src/halo2/discFolder.ts).
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "layout", rename_all = "lowercase")]
pub enum IsoLayout {
    MapPack,
    Xbox { title_id: String, title_name: String },
    Xbox360,
    Unknown { why: String },
}

/// The XBE is a few MB; anything far bigger is not one (as `level_sources`).
const XBE_MAX: u32 = 64 << 20;

pub fn iso_identify<R: Read + Seek>(reader: R) -> IsoLayout {
    let opened = xiso::Xiso::open(reader)
        .map_err(|e| format!("not an Xbox disc image: {e}"))
        .and_then(|mut d| d.entries().map(|es| (d, es)).map_err(|e| format!("unreadable directory: {e}")));
    let (mut disc, entries) = match opened {
        Ok(v) => v,
        Err(why) => return IsoLayout::Unknown { why },
    };
    if !xiso::mappack::maps(&entries).is_empty() {
        return IsoLayout::MapPack;
    }
    let find = |name: &str| entries.iter().find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(name));
    if let Some(x) = find("/default.xbe") {
        if x.size > XBE_MAX {
            return IsoLayout::Unknown { why: format!("default.xbe is {} bytes, too big for an XBE", x.size) };
        }
        return match disc.read(x).map_err(|e| e.to_string()).and_then(|b| xbe::Xbe::parse(&b).map(|x| (x.certificate.title_id, x.certificate.title_name.to_string())).map_err(|e| e.to_string())) {
            Ok((id, name)) => IsoLayout::Xbox { title_id: format!("{id:08X}"), title_name: name },
            Err(e) => IsoLayout::Unknown { why: format!("default.xbe: {e}") },
        };
    }
    if find("/default.xex").is_some() {
        return IsoLayout::Xbox360;
    }
    IsoLayout::Unknown { why: "a disc image with no default.xbe or default.xex".into() }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A one-file XISO: the volume descriptor at sector 32 and a root
    /// directory at sector 33 holding `name`, whose bytes start at sector 34.
    fn tiny_iso(name: &str, body: &[u8]) -> Vec<u8> {
        let mut img = vec![0u8; 34 * 2048 + body.len().max(1)];
        let vd = 32 * 2048;
        img[vd..vd + 20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        img[vd + 20..vd + 24].copy_from_slice(&33u32.to_le_bytes());
        img[vd + 24..vd + 28].copy_from_slice(&2048u32.to_le_bytes());
        let d = 33 * 2048;
        // left, right, sector, size, attributes, name length, name
        img[d..d + 2].copy_from_slice(&0u16.to_le_bytes());
        img[d + 2..d + 4].copy_from_slice(&0u16.to_le_bytes());
        img[d + 4..d + 8].copy_from_slice(&34u32.to_le_bytes());
        img[d + 8..d + 12].copy_from_slice(&(body.len() as u32).to_le_bytes());
        img[d + 12] = 0x80;
        img[d + 13] = name.len() as u8;
        img[d + 14..d + 14 + name.len()].copy_from_slice(name.as_bytes());
        img[34 * 2048..34 * 2048 + body.len()].copy_from_slice(body);
        img
    }

    #[test]
    fn a_disc_with_a_bad_map_names_the_problem() {
        let img = tiny_iso("junk.map", b"not a map at all");
        let r = iso(|| Cursor::new(img.clone())).unwrap();
        assert_eq!(r.files, 1);
        assert!(r.xbe.is_none());
        assert!(r.maps.is_empty());
        assert_eq!(r.problems.len(), 1);
        assert_eq!(r.problems[0].path, "/junk.map");
    }

    #[test]
    fn a_file_is_found_by_path() {
        let img = tiny_iso("a.map", b"0123");
        assert_eq!(iso_file(Cursor::new(img), "/a.map").unwrap(), (34 * 2048, 4));
    }

    #[test]
    fn an_image_is_told_by_its_directory() {
        let none = iso_identify(Cursor::new(tiny_iso("junk.map", b"x")));
        assert_eq!(none, IsoLayout::Unknown { why: "a disc image with no default.xbe or default.xex".into() });
        assert_eq!(iso_identify(Cursor::new(tiny_iso("default.xex", b"XEX2"))), IsoLayout::Xbox360);
        assert!(matches!(iso_identify(Cursor::new(tiny_iso("default.xbe", b"nope"))), IsoLayout::Unknown { why } if why.starts_with("default.xbe: ")));
        assert!(matches!(iso_identify(Cursor::new(vec![0u8; 4096])), IsoLayout::Unknown { why } if why.starts_with("not an Xbox disc image")));
        let json = serde_json::to_string(&IsoLayout::Xbox { title_id: "4D530064".into(), title_name: "Halo 2".into() }).unwrap();
        assert_eq!(json, r#"{"layout":"xbox","title_id":"4D530064","title_name":"Halo 2"}"#);
    }

    #[test]
    fn a_listing_names_the_maps_to_read() {
        let img = tiny_iso("junk.map", b"not a map at all");
        let l = iso_list(Cursor::new(img.clone())).unwrap();
        assert_eq!(l.files, 1);
        assert_eq!(l.maps.len(), 1);
        assert_eq!(l.maps[0].path, "/junk.map");
        assert_eq!(l.maps[0].bytes, 16);
        assert!(l.fonts.is_empty());
        assert!(is_font("/maps/Fonts/conduit-9") && !is_font("/maps/zanzibar.map"));
        assert!(iso_map(|| Cursor::new(img.clone()), "/junk.map").is_err());
    }

    #[test]
    fn not_a_disc_is_an_error() {
        assert!(iso(|| Cursor::new(vec![0u8; 4096])).is_err());
    }

    #[test]
    fn a_bad_xbe_is_an_error() {
        assert!(xbe("/default.xbe", b"MZ..").is_err());
    }
}
