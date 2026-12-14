//! `probe coop-roster [disc/halo2.iso] [--bipds]`: census of the player
//! representations of every campaign map on the disc.
//!
//! Opens the Halo 2 disc's XDVDFS volume, reads each campaign map's tag
//! index, finds the game globals (`matg`) tag and walks its player
//! representation block, and prints, per map, each representation element's
//! first-person hands, body and unit tagrefs, the roster's hero and armour
//! biped datums, and with `--bipds` the biped tags the map carries.
//!
//! Layouts as the repo's own readers parse them: the map header, index and
//! metadata address space from `crates/formats/map/src/reader.rs`, and the
//! representation block constants from `crates/games/h1-convert/src/globals.rs`
//! (`PLAYER_REPRESENTATION` 0x138, `PLAYER_REPRESENTATION_SIZE` 0xbc,
//! `REPRESENTATION_UNIT` 0xb0). The count is four on every disc map (the
//! ignored h1-convert test `every_disc_map_names_its_player_bipeds_there`);
//! this probe prints what each element is, which that test only asserts.
//! Reads the disc only; writes nothing
//! (docs/live/coop/notes/2026-12-02-coop-roster-census.md).

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};

use super::h2map::{Iso, cstr_at, h2_iso_path, u32_at};

const USAGE: &str = "\
cargo xtask probe coop-roster [disc/halo2.iso] [--bipds]
  the disc defaults to H2_ISO, else disc/halo2.iso; --bipds also lists each map's biped tags
";

const REPRESENTATION: usize = 0x138;
const REPRESENTATION_SIZE: usize = 0xBC;
/// The group `bipd`, as the index entries hold it.
const BIPD: u32 = 0x6269_7064;

/// A tagref: its datum and the tag's name.
type TagRef = Option<(u32, Option<String>)>;

/// One retail map image, indexed as `crates/formats/map`'s reader does.
struct MapImage {
    path: String,
    b: Vec<u8>,
    /// Per slot: group, datum, address.
    slots: Vec<Option<(u32, u32, u32)>>,
    meta_off: i64,
    meta_base: i64,
    names: Vec<String>,
}

impl MapImage {
    fn new(path: &str, b: Vec<u8>) -> Result<Self> {
        if b.get(..4) != Some(b"daeh".as_slice()) {
            bail!("not a map: {path}");
        }
        let index = u32_at(&b, 0x10)? as usize;
        let ih = b.get(index..index + 32).ok_or_else(|| anyhow!("no tag index in {path}"))?;
        if &ih[28..32] != b"sgat" {
            bail!("no tag index in {path}");
        }
        let groups_at = u32_at(ih, 0)?;
        let entries_at = u32_at(ih, 8)?;
        let slot_count = u32_at(ih, 24)? as usize;
        if slot_count > 1 << 20 {
            bail!("{path} has {slot_count} tag slots");
        }
        let anchor = if entries_at != 0 && entries_at < groups_at { entries_at } else { groups_at };
        // The tables' addresses are in the index's address space, where the
        // header starts at anchor - 32: file offset = index + addr - anchor
        // + 32. Retail maps anchor on the groups, so both follow the
        // 32-byte header.
        let tag_off = index as i64 + entries_at as i64 - anchor as i64 + 32;
        if tag_off < 0 {
            bail!("{path}: tag table before the file");
        }
        let tag_off = tag_off as usize;
        let mut slots = Vec::with_capacity(slot_count);
        for s in 0..slot_count {
            let e = tag_off + s * 16;
            let group = u32_at(&b, e)?;
            let tid = u32_at(&b, e + 4)?;
            let addr = u32_at(&b, e + 8)?;
            if group == 0xFFFF_FFFF || tid == 0xFFFF_FFFF || addr == 0 || addr == 0xFFFF_FFFF {
                slots.push(None);
            } else {
                slots.push(Some((group, tid, addr)));
            }
        }
        // The metadata space: the first tag's address anchors it at the
        // file offset just past the index region.
        let first = slots
            .iter()
            .flatten()
            .next()
            .map(|s| s.2)
            .ok_or_else(|| anyhow!("{path} has no tag with data"))?;
        let meta_off = index as i64 + u32_at(&b, 0x14)? as i64;
        let count = u32_at(&b, 0x2C0)? as usize;
        let offs = u32_at(&b, 0x2CC)? as usize;
        let data_at = u32_at(&b, 0x2C4)? as usize;
        let mut names = Vec::with_capacity(count);
        for i in 0..count {
            let o = u32_at(&b, offs + 4 * i)? as usize;
            names.push(cstr_at(&b, data_at + o)?);
        }
        Ok(Self { path: path.to_string(), b, slots, meta_off, meta_base: first as i64, names })
    }

    fn file_off(&self, addr: u32) -> Result<usize> {
        let o = addr as i64 - self.meta_base + self.meta_off;
        usize::try_from(o).map_err(|_| anyhow!("address {addr:#x} is before the metadata in {}", self.path))
    }

    fn name_of(&self, tid: u32) -> Option<String> {
        let i = self.slots.iter().position(|s| s.is_some_and(|s| s.1 == tid))?;
        self.names.get(i).cloned()
    }

    fn bipds(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (i, s) in self.slots.iter().enumerate() {
            if let Some(s) = s {
                if s.0 == BIPD {
                    if let Some(n) = self.names.get(i) {
                        out.push(n.clone());
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// The hero and armour bipeds the co-op roster uses, with their datums
    /// (the runtime table keys by the level's own hero datum).
    fn roster_datums(&self) -> BTreeMap<&'static str, u32> {
        let want = [
            ("objects\\characters\\masterchief\\masterchief", "chief"),
            ("objects\\characters\\dervish\\dervish", "dervish"),
            ("objects\\characters\\elite\\elite", "elite"),
            ("objects\\characters\\elite\\elite_ranger\\elite_ranger", "ranger"),
            ("objects\\characters\\heretic\\heretic", "heretic"),
        ];
        let mut out = BTreeMap::new();
        for (i, s) in self.slots.iter().enumerate() {
            let Some(s) = s else { continue };
            if s.0 != BIPD {
                continue;
            }
            let Some(name) = self.names.get(i) else { continue };
            if let Some((_, label)) = want.iter().find(|(n, _)| n == name) {
                out.insert(*label, s.1);
            }
        }
        out
    }

    /// Each player representation element's hands, body and unit.
    fn representations(&self) -> Result<Vec<(TagRef, TagRef, TagRef)>> {
        // The index header names the globals tag (index header + 16).
        let index = u32_at(&self.b, 0x10)? as usize;
        let gid = u32_at(&self.b, index + 16)?;
        let addr = self
            .slots
            .iter()
            .flatten()
            .find(|s| s.1 == gid)
            .map(|s| s.2)
            .ok_or_else(|| anyhow!("no globals tag in {}", self.path))?;
        let g = self.file_off(addr)?;
        let count = u32_at(&self.b, g + REPRESENTATION)? as usize;
        let block_addr = u32_at(&self.b, g + REPRESENTATION + 4)?;
        if count > 1024 {
            bail!("{}: {count} player representations", self.path);
        }
        let first = self.file_off(block_addr)?;
        let mut out = Vec::new();
        for e in 0..count {
            let el = first + e * REPRESENTATION_SIZE;
            out.push((self.tagref(el)?, self.tagref(el + 0x8)?, self.tagref(el + 0xB0)?));
        }
        Ok(out)
    }

    fn tagref(&self, at: usize) -> Result<TagRef> {
        let group = u32_at(&self.b, at)?;
        let datum = u32_at(&self.b, at + 4)?;
        if datum == 0 || datum == 0xFFFF_FFFF || group == 0 || group == 0xFFFF_FFFF {
            return Ok(None);
        }
        Ok(Some((datum, self.name_of(datum))))
    }
}

/// A tagref as a Python tuple would print it: `(datum, 'name')`.
fn show(t: &TagRef) -> String {
    match t {
        None => "None".to_string(),
        Some((d, None)) => format!("({d}, None)"),
        Some((d, Some(n))) => format!("({d}, '{}')", n.replace('\\', "\\\\")),
    }
}

/// A campaign map: a `.map` file named for a digit other than 2.
fn campaign(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".map") && name.starts_with(|c: char| c.is_ascii_digit()) && !name.starts_with('2')
}

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return Ok(true);
    }
    let with_bipds = args.iter().any(|a| a == "--bipds");
    let disc = match args.iter().find(|a| !a.starts_with("--")) {
        Some(p) => PathBuf::from(p),
        None => h2_iso_path(),
    };
    let iso = Iso::open(&disc)?;
    let mut maps: Vec<(String, MapImage)> = Vec::new();
    for (path, off, len) in iso.files() {
        if !campaign(path) {
            continue;
        }
        let file = path.rsplit('/').next().unwrap_or(path);
        let name = file[..file.len() - 4].to_string();
        maps.push((name, MapImage::new(path, iso.read(*off, *len as usize)?)?));
    }
    maps.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, m) in &maps {
        println!("== {name}");
        for (i, (hands, body, unit)) in m.representations()?.iter().enumerate() {
            println!("  [{i}] unit={} hands={} body={}", show(unit), show(hands), show(body));
        }
        // The roster's bipeds with their datums, as the runtime table
        // wants them (the loaded game's tag index carries no names).
        for (label, datum) in m.roster_datums() {
            println!("  roster {label} {datum:#010x}");
        }
        if with_bipds {
            for b in m.bipds() {
                println!("  bipd {b}");
            }
        }
    }
    Ok(true)
}
