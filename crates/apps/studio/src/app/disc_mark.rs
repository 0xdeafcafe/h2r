//! What is built from the player's own disc stays on this machine
//! (docs/apps/studio/structure-pack.md, "Built from your disc"): the open
//! map and the map in front are looked at before an export writes them or
//! the live link sends them to a game on another machine.
use std::io::{Read, Seek, SeekFrom};
use std::net::IpAddr;
use std::sync::Mutex;

use agent_proto::Endpoint;
use content::disc_mark::{self, Refused, Way};
use content::patch::{Bps, Known, Patch, PatchError, write};
use geometry_edit::held::{Held, held};
use scenario_edit::GeometryChanges;
use scenario_edit::geometry::RawFiles;
use scenario_edit::save::MapSource;

use super::App;
use super::extract::{Item, Kind};

/// Whether the open map was marked when last read, by the map's revision.
#[derive(Default)]
pub struct OpenMap(Mutex<Option<(u64, bool)>>);

impl App {
    /// Whether the open map holds something built from the disc, or its
    /// edits do and no save has marked it yet. The map is read once for each
    /// open.
    fn open_map_marked(&self) -> Result<bool, String> {
        if self.session.scenario().is_some_and(|s| s.geometry_changes().from_disc) {
            return Ok(true);
        }
        let Some(source) = self.session.source() else {
            return Ok(false);
        };
        let rev = self.session.world_rev();
        let mut last = self
            .open_map_mark
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((at, found)) = *last
            && at == rev
        {
            return Ok(found);
        }
        let found = source
            .reader_region()
            .and_then(|(from, at, len)| Ok(marked(from, at, len)?))
            .map_err(|e| format!("can't tell whether the open map was built from a disc: {e}"))?;
        *last = Some((rev, found));
        Ok(found)
    }

    /// Why the open map may not go `way`.
    pub(crate) fn open_map_stays(&self, way: Way) -> Option<String> {
        stays(self.loaded_map(), self.open_map_marked(), way)
    }

    /// Why the map in front, the browsed one or the open one, may not go
    /// `way`.
    pub(crate) fn shown_map_stays(&self, way: Way) -> Option<String> {
        if self.browsing().is_none() {
            return self.open_map_stays(way);
        }
        let found = self.shown_reader().and_then(|(mut from, region, name)| {
            let (at, len) = region.unwrap_or((0, u64::MAX));
            marked(&mut from, at, len).map_err(|e| format!("{name}: {e}"))
        });
        stays(self.shown_map_name(), found, way)
    }
}

impl App {
    /// Whether the open map's structure is its maker's: New map made the map,
    /// or built it from the recipe someone shared. Where the disc is in such a
    /// map, the map has the mark and no geometry leaves it
    /// ([`Self::open_map_stays`]).
    pub(crate) fn structure_is_the_makers(&self) -> bool {
        let Some(dir) = self.opened_package().and_then(|p| self.structure_package_dir(p).ok()) else {
            return false;
        };
        let shared = || {
            let text = std::fs::read_to_string(dir.join(content::manifest::MANIFEST_FILE)).ok()?;
            content::Manifest::from_toml(&text).ok()?.recipe
        };
        dir.join("report.json").is_file() || shared().is_some()
    }

    /// Whether all of the open map's own structure was made by its maker, with
    /// nothing of a disc built into it.
    pub(crate) fn ground_is_the_makers(&self) -> bool {
        self.structure_is_the_makers() && self.open_map_marked() == Ok(false)
    }

    /// Whether the geometry `item` extracts is the disc's. The rest is made
    /// here: the structure of the open map when it is its maker's, and the
    /// models of the block-out's pieces.
    pub(super) fn is_of_the_disc(&self, item: &Item) -> bool {
        match item.kind {
            Kind::Structure => self.browsing().is_some() || !self.structure_is_the_makers(),
            Kind::Model => !item.name.to_ascii_lowercase().starts_with(PIECES),
            _ => false,
        }
    }
}

/// A saved patch of the disc's map.
pub(crate) struct GeometryPatch {
    pub bytes: Vec<u8>,
    pub edited_len: usize,
    /// Why it has the mark, when it does.
    pub marked: Option<String>,
}

impl App {
    /// The patch `write` makes from the disc's map to `changes` over it as
    /// `edit` lays them. What it gives of the disc's own geometry is copied
    /// from the player's map where that has it ([`Self::copied_short`]), and
    /// it has the mark when it holds some even so: the finished patch is read,
    /// whatever kind of edit it came from. One that can't be read has the
    /// mark, and says why. So does one with collision compiled again, whatever
    /// is read in it. One with the mark is as `write` makes it.
    pub(crate) fn geometry_patch(
        &self,
        source: &MapSource,
        base: &[u8],
        changes: &GeometryChanges,
        edit: impl Fn(GeometryChanges) -> Result<Vec<u8>, String>,
        write: impl Fn(&[u8]) -> Vec<u8>,
    ) -> Result<GeometryPatch, String> {
        let with = |from_disc| {
            let edited = edit(GeometryChanges { from_disc, ..changes.clone() })?;
            Ok::<_, String>((write(&edited), edited))
        };
        let (bytes, edited) = with(false)?;
        let marked = match self.copied_short(source, base, &edited, bytes) {
            Ok((_, held)) if held.is_the_discs() => held.to_string(),
            Ok((_, held)) if self.modeling.session.compiles_collision() => format!("it has collision compiled again ({held})"),
            Ok((bytes, _)) => return Ok(GeometryPatch { bytes, edited_len: edited.len(), marked: None }),
            Err(why) => format!("whether it holds the disc's geometry can't be told: {why}"),
        };
        let (bytes, edited) = with(true)?;
        Ok(GeometryPatch { bytes, edited_len: edited.len(), marked: Some(marked) })
    }

    /// `patch`, from the disc's `base` to `edited`, with each corner, plane
    /// and face it gives that `base` has byte for byte copied from there, and
    /// what it holds of the disc's geometry then. One that holds no more than
    /// matches by chance is left as it is.
    pub(crate) fn copied_short(&self, source: &MapSource, base: &[u8], edited: &[u8], patch: Vec<u8>) -> Result<(Vec<u8>, Held), String> {
        let held = self.held_of_the_disc(source, base, edited, &patch)?;
        if !held.is_the_discs() || held.known.is_empty() {
            return Ok((patch, held));
        }
        let fail = |e: PatchError| e.to_string();
        // Only a BPS patch copies.
        let long = match Patch::parse(&patch).map_err(fail)? {
            Patch::Bps(bps) => bps,
            Patch::Ppf(_) | Patch::Ips(_) => Bps::parse(&write::bps(base, edited)).map_err(fail)?,
        };
        let known: Vec<_> = held.known.into_iter().map(|k| Known { at: k.at, from: k.from }).collect();
        let short = long.copying(base, &known).map_err(fail)?;
        // Read again as it is now, not taken from what was asked of it.
        let held = self.held_of_the_disc(source, base, edited, &short)?;
        Ok((short, held))
    }

    /// What `patch`, from the disc's `base` to `edited`, holds of the disc's
    /// geometry. It is looked for in the tags the patch writes to and in every
    /// one whose meshes are open: what an edit has of the disc came from one.
    pub(crate) fn held_of_the_disc(&self, source: &MapSource, base: &[u8], edited: &[u8], patch: &[u8]) -> Result<Held, String> {
        let literal = Patch::parse(patch).and_then(|p| p.literals()).map_err(|e| e.to_string())?;
        let mut away = RawFiles::open(source).map_err(|e| e.to_string())?;
        let mut open: Vec<_> = self.modeling.session.open_targets().iter().map(|t| t.tag).collect();
        open.sort_unstable_by_key(|t| t.0);
        open.dedup();
        held(base, edited, &mut away, &literal, &open).map_err(|e| e.to_string())
    }
}

/// Where the tags of the block-out's pieces are
/// (`forge_shapes::PieceDef::tag_path`).
const PIECES: &str = r"forge\blockout\";

/// `glb`, geometry of the disc, with the mark in it: it is never written
/// without.
pub(crate) fn marked_glb(glb: &[u8]) -> Result<Vec<u8>, String> {
    disc_mark::seal_glb(glb).ok_or_else(|| "the mesh can't be marked as built from your disc".to_owned())
}

fn marked(mut from: impl Read + Seek, at: u64, len: u64) -> std::io::Result<bool> {
    from.seek(SeekFrom::Start(at))?;
    disc_mark::read_holds(from.take(len))
}

/// A map that can't be read is not taken for an unmarked one.
fn stays(name: Option<&str>, found: Result<bool, String>, way: Way) -> Option<String> {
    match found {
        Ok(true) if !way.allowed() => {
            let name = name.unwrap_or("The map").to_owned();
            Some(Refused { name, way }.to_string())
        }
        Ok(_) => None,
        Err(why) => Some(why),
    }
}

/// Whether the game at `endpoint` is on a machine that is not known to be
/// the player's own. `consoles` are the addresses Studio is set up to send
/// builds to.
pub(crate) fn on_another_machine(endpoint: &Endpoint, consoles: &[String]) -> bool {
    match endpoint {
        Endpoint::Unix(_) => false,
        Endpoint::Lab { .. } => true,
        Endpoint::Tcp(address) => {
            let host = address
                .rsplit_once(':')
                .map_or(address.as_str(), |(host, _)| host);
            let host = host.trim_start_matches('[').trim_end_matches(']');
            let here = host.eq_ignore_ascii_case("localhost")
                || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
            !here && !consoles.iter().any(|own| own.eq_ignore_ascii_case(host))
        }
    }
}

/// The consoles Studio is set up to send builds to.
pub(crate) fn own_consoles() -> Vec<String> {
    let configured = std::env::var("H2_XBOX").ok();
    crate::device_discovery::xbox_consoles(configured.as_deref())
        .into_iter()
        .map(|device| device.id)
        .collect()
}

#[cfg(test)]
#[path = "disc_mark_tests.rs"]
pub(crate) mod tests;
