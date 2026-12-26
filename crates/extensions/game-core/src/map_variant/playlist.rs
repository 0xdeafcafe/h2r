//! The map variant of a matchmade game: the playlist entry's, drawn with it
//! (docs/live/live-hle/live-matchmaking-hoppers.md, §6.10).
//!
//! The host's session state machine reads the playlist's block and draws an
//! entry by weight, then puts the entry's map id in the match's session,
//! where every member reads it. The block has no room for a map variant, so
//! each entry that has one is given the list id of its built package before
//! the draw. A package's list id comes from its [`MapId`]
//! (`content::map_list`), so the id the host puts in the session names the
//! same bytes on every console, and each has them: a console searches and
//! joins a playlist only with all of its map variants built
//! (`live_hle::playlist_variants`).
//!
//! An entry whose map variant is not ready here is left out of the draw. It
//! never plays the original map. A draw with no entry left fails as an
//! unreadable block does, and so does one from a playlist whose map variants
//! were never read: which entries have one is not known. Every search that
//! ends with this console hosting reads them first. A dedicated host draws
//! nothing (`LIVE_DEDICATED_HOPPERS` names its map).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bots::lobby;
use content::MapId;
use guest_layout::points::HOPPER_BLOCK_READ;
use hooks::{BuildError, Builder, Feature, Flow, Manifest};
use live_hle::playlist_variants::{Entry, EntryState, Known, unread};
use live_proto::hopper::{BLOCK, HopperError, map_variants::record_hash, remap_block};

use crate::layout_glue::Gm;
use crate::live_hopper::{PICKER_READ_RETURN, failed};

/// The feature: `live-playlist-map-variants`.
pub struct PlaylistMaps(pub Arc<live_hle::Hle>);

/// A draw's read of a playlist with map variants, by guest thread: its
/// entries that have one, or none when they were never read.
struct Read {
    hopper: u32,
    block: u32,
    entries: Option<Vec<Entry>>,
}

/// The entries a draw of a playlist in state `known` has to be given their
/// map variants: `None` leaves the draw alone, `Some(None)` fails it.
fn to_draw(known: Known) -> Option<Option<Vec<Entry>>> {
    match known {
        Known::Read(entries) => (!entries.is_empty()).then_some(Some(entries)),
        Known::Unread => Some(None),
        Known::NoMaps => None,
    }
}

/// What [`redraw`] left of a block.
#[derive(Debug, PartialEq, Eq)]
struct Redrawn {
    /// Entries left to draw from.
    left: usize,
    /// The map variants entries were given, and those left out, by name.
    given: Vec<String>,
    left_out: Vec<String>,
}

/// Gives each entry of `block` with a map variant among `entries` its
/// package's list id (`list_id`), and drops the ones with none. An entry is
/// known by its map and its game variant's hash, so an entry of another file
/// than the one the server serves keeps its map.
fn redraw(
    block: &mut [u8],
    entries: &[Entry],
    list_id: impl Fn(&MapId) -> Option<u32>,
) -> Result<Redrawn, HopperError> {
    let (mut given, mut left_out) = (Vec::new(), Vec::new());
    let left = remap_block(block, |map, slot| {
        // Most entries have none: hash only the ones on a map that has.
        let record = entries.iter().any(|e| e.map == map).then(|| record_hash(slot));
        let Some(entry) = entries.iter().find(|e| e.map == map && Some(e.record) == record) else {
            return Some(map);
        };
        let id = (entry.state == EntryState::Ready).then(|| list_id(&entry.map_id)).flatten();
        let named = if id.is_some() { &mut given } else { &mut left_out };
        named.push(entry.name.clone());
        id
    })?;
    Ok(Redrawn { left, given, left_out })
}

/// The list id of the installed package `id`, when the game's menu lists it.
fn listed(id: &MapId, ids: Option<&std::collections::BTreeSet<u32>>) -> Option<u32> {
    let slot = crate::map_select::current()?.package_map(*id)?.id;
    ids.is_none_or(|ids| ids.contains(&slot)).then_some(slot)
}

/// Whether the game is matchmaking's: its match's lobby, its game or after
/// it (`bots::lobby::matchmaking_cycle`).
pub fn matchmade<M: Gm + ?Sized>(m: &M) -> bool {
    m.u8(lobby::NETWORKING).is_some_and(|n| n != 0)
        && m.u32(lobby::SESSION_TYPE).is_some_and(|t| (6..=9).contains(&t))
}

/// The map this console's hosted match plays: the match's session's, while
/// this console hosts one. `None` outside matchmaking.
pub fn hosted_match<M: Gm + ?Sized>(m: &M) -> Option<u32> {
    let target = m.u32(lobby::TARGET_SESSION).filter(|&t| matchmade(m) && t != 0)?;
    crate::coop_probe::read_session_at(m, target)
        .filter(|s| s.live() && s.is_host())
        .map(|s| s.map)
}

impl Feature for PlaylistMaps {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "live-playlist-map-variants",
            "Play the Forge map variants a playlist's entries name",
        )
        .doc("docs/live/live-hle/live-matchmaking-hoppers.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let pending: Arc<Mutex<BTreeMap<u32, Read>>> = Arc::default();
        // The only state, held only while a thread is inside the read.
        let reading = Arc::clone(&pending);
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            let held = reading.lock().unwrap_or_else(|e| e.into_inner());
            (!held.is_empty()).then(|| "a playlist is being drawn from".to_owned())
        }));
        let writes = Arc::clone(&pending);
        let hle = Arc::clone(&self.0);
        let note = b.raw().before(&HOPPER_BLOCK_READ, "note the playlist being drawn from", move |c| {
            let hopper = c.cpu.eax;
            let (caller, block) = {
                let mem = c.ctx.memory();
                (mem.u32(c.cpu.esp)?, mem.u32(c.cpu.esp + 4)?)
            };
            if caller != PICKER_READ_RETURN {
                return Ok(Flow::Continue);
            }
            if let Some(entries) = to_draw(hle.playlist_variants(hopper)) {
                writes
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(c.ctx.thread_id, Read { hopper, block, entries });
            }
            Ok(Flow::Continue)
        });
        note.first();
        // Outermost, so it sees the block after the rotation is cut to the
        // maps everyone has (`crate::live_hopper`), which goes by the
        // entries' own maps.
        b.raw()
            .after(&HOPPER_BLOCK_READ, "give the entries their map variants", move |c| {
                let read = pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&c.ctx.thread_id);
                let Some(Read { hopper, block, entries }) = read else {
                    return Ok(());
                };
                if c.cpu.eax & 0xff == 0 {
                    return Ok(());
                }
                let Some(entries) = entries else {
                    failed(hopper, PICKER_READ_RETURN, unread(hopper));
                    c.cpu.eax &= !0xff;
                    return Ok(());
                };
                let mut mem = c.ctx.memory();
                let ids = crate::mod_slots::listed_ids(&*mem);
                let mut bytes = vec![0; BLOCK];
                mem.read_bytes(block, &mut bytes, 1)?;
                match redraw(&mut bytes, &entries, |id| listed(id, ids.as_ref())) {
                    Ok(drawn) => {
                        logging::info!(
                            target: "map_variants", "playlist {}: {} entries to draw from, on {:?}; left out {:?}",
                            hopper + 1, drawn.left, drawn.given, drawn.left_out
                        );
                        if drawn.left == 0 {
                            failed(hopper, PICKER_READ_RETURN, format!("No entry's map variant is ready: {:?}.", drawn.left_out));
                            c.cpu.eax &= !0xff;
                        } else {
                            mem.write_bytes(block, &bytes, 1)?;
                        }
                    }
                    Err(e) => {
                        failed(hopper, PICKER_READ_RETURN, format!("Invalid rotation in multiplayer_hopper.dat: {e}"));
                        c.cpu.eax &= !0xff;
                    }
                }
                Ok(())
            })
            .first();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use live_proto::hopper::{RECORD, VARIANT_AT};

    /// The first record of a data block, and a record's map id in it.
    const RECORDS: usize = 0x48;
    const MAP: usize = 4;
    const COUNT: usize = 0x44;

    /// A block of `(map, game variant)` records.
    fn block(records: &[(u32, u8)]) -> Vec<u8> {
        let mut b = vec![0; BLOCK];
        b[COUNT..COUNT + 4].copy_from_slice(&(records.len() as u32).to_le_bytes());
        for (i, &(map, game)) in records.iter().enumerate() {
            let slot = &mut b[RECORDS + i * RECORD..][..RECORD];
            slot[MAP..MAP + 4].copy_from_slice(&map.to_le_bytes());
            slot[VARIANT_AT..].fill(game);
        }
        b
    }

    fn maps(b: &[u8]) -> Vec<u32> {
        let at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        (0..at(COUNT) as usize).map(|i| at(RECORDS + i * RECORD + MAP)).collect()
    }

    fn entry(map: u32, game: u8, id: u8, state: EntryState) -> Entry {
        Entry {
            map,
            record: record_hash(&block(&[(map, game)])[RECORDS..][..RECORD]),
            map_id: MapId([id; 32]),
            name: format!("Variant {id}"),
            state,
        }
    }

    #[test]
    fn an_entry_with_a_map_variant_draws_its_package() {
        let mut b = block(&[(50, 1), (50, 2), (20, 1)]);
        let entries = [entry(50, 2, 9, EntryState::Ready)];
        let drawn = redraw(&mut b, &entries, |id| Some(9000 + u32::from(id.0[0]))).unwrap();
        // The same map with another game variant, and another map, play as
        // the file says.
        assert_eq!(maps(&b), [50, 9009, 20]);
        assert_eq!(drawn, Redrawn { left: 3, given: vec!["Variant 9".into()], left_out: vec![] });
        // The record is otherwise the file's.
        assert!(b[RECORDS + RECORD + VARIANT_AT..RECORDS + 2 * RECORD].iter().all(|&x| x == 2));
    }

    #[test]
    fn an_entry_whose_variant_is_not_ready_is_left_out_not_played_plain() {
        let mut b = block(&[(50, 1), (20, 1), (30, 1)]);
        let entries = [entry(50, 1, 1, EntryState::Preparing), entry(20, 1, 2, EntryState::Ready)];
        // The second is built, but the menu does not list it yet.
        let drawn = redraw(&mut b, &entries, |_| None).unwrap();
        assert_eq!(maps(&b), [30]);
        assert_eq!(drawn.left_out, ["Variant 1", "Variant 2"]);
        let mut only = block(&[(50, 1)]);
        assert_eq!(redraw(&mut only, &entries, |_| None).unwrap().left, 0);
    }

    #[test]
    fn an_entry_of_another_file_keeps_its_map() {
        let mut b = block(&[(50, 3)]);
        let entries = [entry(50, 1, 1, EntryState::Ready)];
        redraw(&mut b, &entries, |_| panic!("no entry matches")).unwrap();
        assert_eq!(maps(&b), [50]);
    }

    /// A playlist whose map variants were never read fails its draw; one with
    /// none, and a console that installs no maps, draw as the file says.
    #[test]
    fn a_playlist_never_read_fails_its_draw() {
        assert_eq!(to_draw(Known::Unread), Some(None));
        assert_eq!(to_draw(Known::Read(vec![])), None);
        assert_eq!(to_draw(Known::NoMaps), None);
        let entries = vec![entry(50, 1, 1, EntryState::Preparing)];
        assert_eq!(to_draw(Known::Read(entries.clone())), Some(Some(entries)));
    }

    /// Built beside the rotation filter, the plan orders the two.
    #[test]
    fn it_runs_outside_the_rotation_filter() {
        let hle = live_hle::Hle::new(live_hle::LiveConfig {
            server_url: Some("https://live.example".into()),
            ..Default::default()
        })
        .unwrap();
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        assert!(r.add(&crate::live_hopper::MapPackRotation(Arc::clone(&hle))).unwrap());
        assert!(r.add(&PlaylistMaps(hle)).unwrap());
        let plan = r.build(&hooks::Base).unwrap();
        assert!(plan.snapshot_blockers().is_empty());
        let text = plan.text();
        // The chain lists its `after` hooks in the order they run.
        let at = |id: &str| text.rfind(id).unwrap_or_else(|| panic!("{id} is not in\n{text}"));
        assert!(at("live-map-pack-rotation:") < at("live-playlist-map-variants:"), "{text}");
    }
}
