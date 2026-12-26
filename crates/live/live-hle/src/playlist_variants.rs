//! The Forge map variants of a playlist's entries, made ready before the
//! playlist is played (docs/live/live-hle/live-matchmaking-hoppers.md,
//! §6.10; docs/extensions/forge/forge-map-variants-files.md, "How a pick
//! names a map variant").
//!
//! A hopper file's entry names a disc map, and the server names the map
//! variant it plays beside the file, with the SHA-256 of the entry's game
//! variant (`GET /v1/hoppers/pins`,
//! `live_proto::hopper::map_variants::HopperVariant`). The host draws an
//! entry once the players are in, too late to build a map, so every map
//! variant of the playlist is made ready first: a search waits for them,
//! and so does a join of a session of that playlist. All of them, since no
//! one knows which entry the host will draw, and every console must hold
//! the same bytes.
//!
//! [`PlaylistVariants::known`] is what the host's draw reads
//! (`game::map_variant::playlist`). Until the server's answer has been read
//! once, which entries have a map variant is not known: a search that would
//! end with this console hosting stops with the reason, and so does a draw.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use live_proto::hopper::{is_base_map, map_variants::HopperVariant};
use live_proto::maps::{MapId, Sha256};
use timeline::host_clock::Instant;

use crate::maps::{Fetch, MapGate, Refusal};

/// How long the server's answer stands before a search or a join asks again.
const FRESH: Duration = Duration::from_secs(60);

/// Where one entry's map variant stands on this console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryState {
    Preparing,
    /// Its package is installed here.
    Ready,
    Refused(Refusal),
}

/// One entry of a playlist with a map variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The level id in the entry's record.
    pub map: u32,
    /// The SHA-256 of the record's game variant
    /// (`live_proto::hopper::map_variants::record_hash`): with `map`, what
    /// tells the entry from the others of its playlist.
    pub record: Sha256,
    pub map_id: MapId,
    pub name: String,
    pub state: EntryState,
}

/// What this console knows of a playlist's map variants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// The entries with a map variant, as last read.
    Read(Vec<Entry>),
    /// The server's answer was never read.
    Unread,
    /// This console installs no maps (a browser tab), or is not on Live: it
    /// reads none.
    NoMaps,
}

#[derive(Default)]
struct Playlist {
    entries: Vec<Entry>,
    read: Option<Instant>,
    /// A thread is preparing it.
    working: bool,
}

/// Every playlist read this session, by hopper index.
#[derive(Default)]
pub struct PlaylistVariants {
    playlists: Mutex<BTreeMap<u32, Playlist>>,
    /// Held while maps are fetched and built, so a join waits for the
    /// search's thread instead of building the same map beside it.
    work: Mutex<()>,
}

/// Whether every map variant is here: `Ok(false)` while one is not yet, and
/// the first refusal.
fn standing(entries: &[Entry]) -> Result<bool, Refusal> {
    let refused = entries.iter().find_map(|e| match &e.state {
        EntryState::Refused(why) => Some(why.clone()),
        _ => None,
    });
    match refused {
        Some(why) => Err(why),
        None => Ok(entries.iter().all(|e| e.state == EntryState::Ready)),
    }
}

/// Whether trying again may help: the server or the line failed, not the
/// map or this console.
pub(crate) fn passing(why: &Refusal) -> bool {
    matches!(why, Refusal::Download(_))
}

/// Why a search or a draw of `hopper` cannot go on: its map variants were
/// never read.
pub fn unread(hopper: u32) -> String {
    format!("Live's map variants for playlist {} could not be read.", hopper + 1)
}

impl PlaylistVariants {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u32, Playlist>> {
        self.playlists.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The entries of `hopper` with a map variant, as last read; `None`
    /// before the first read.
    pub fn entries(&self, hopper: u32) -> Option<Vec<Entry>> {
        let playlists = self.lock();
        let playlist = playlists.get(&hopper)?;
        playlist.read.is_some().then(|| playlist.entries.clone())
    }

    /// [`PlaylistVariants::entries`] for a draw.
    pub fn known(&self, hopper: u32) -> Known {
        self.entries(hopper).map_or(Known::Unread, Known::Read)
    }

    /// Reads `hopper`'s map variants when they never were: a search that can
    /// end with this console hosting needs them for its draw. `Err` is the
    /// sentence it stops with.
    pub(crate) fn read(&self, gate: &MapGate, f: &dyn Fetch, hopper: u32) -> Result<(), String> {
        match self.check(gate, f, hopper) {
            Err(why) if self.entries(hopper).is_none() => {
                eprintln!("live: playlist {}: {why}", hopper + 1);
                Err(unread(hopper))
            }
            _ => Ok(()),
        }
    }

    /// Reads `hopper`'s map variants, unless the last answer is fresh or
    /// being worked on, and says whether they are all here. Builds nothing.
    pub(crate) fn check(&self, gate: &MapGate, f: &dyn Fetch, hopper: u32) -> Result<bool, Refusal> {
        if let Some(p) = self.lock().get(&hopper)
            && p.read.is_some_and(|at| p.working || at.elapsed() < FRESH)
        {
            return standing(&p.entries);
        }
        let entries: Vec<Entry> = crate::maps::pins(f)?
            .variants
            .into_iter()
            // A console without the Map Pack is never matched on its maps.
            .filter(|v| v.hopper_id == hopper && (is_base_map(v.map) || gate.has_map_pack()))
            .map(|HopperVariant { map, record, variant, .. }| Entry {
                map,
                record,
                state: match gate.package_of(&variant.map_id) {
                    Some(_) => EntryState::Ready,
                    None => EntryState::Preparing,
                },
                map_id: variant.map_id,
                name: variant.name,
            })
            .collect();
        let ready = standing(&entries);
        let mut playlists = self.lock();
        let playlist = playlists.entry(hopper).or_default();
        playlist.entries = entries;
        playlist.read = Some(Instant::now());
        ready
    }

    /// Fetches and builds what `hopper` still lacks. Blocks for as long as
    /// that takes.
    fn work(&self, gate: &MapGate, f: &dyn Fetch, hopper: u32) {
        let _one = self.work.lock().unwrap_or_else(|e| e.into_inner());
        let next = || {
            let entries = self.entries(hopper)?;
            entries.into_iter().find(|e| e.state == EntryState::Preparing)
        };
        while let Some(entry) = next() {
            eprintln!("live: playlist {}: preparing {}", hopper + 1, entry.name);
            let state = match gate.install(f, entry.map_id, &mut |_, _| {}) {
                Ok(_) => EntryState::Ready,
                Err(why) => {
                    eprintln!("live: playlist {}: {}: {why}", hopper + 1, entry.name);
                    EntryState::Refused(why)
                }
            };
            let mut playlists = self.lock();
            let Some(playlist) = playlists.get_mut(&hopper) else { return };
            for e in playlist.entries.iter_mut().filter(|e| e.map_id == entry.map_id) {
                e.state = state.clone();
            }
        }
    }

    /// [`PlaylistVariants::check`], and builds what is missing before it
    /// answers: a join, which has nothing else to wait on.
    pub(crate) fn ensure(&self, gate: &MapGate, f: &dyn Fetch, hopper: u32) -> Result<(), Refusal> {
        if !self.check(gate, f, hopper)? {
            self.work(gate, f, hopper);
        }
        let entries = self.entries(hopper).unwrap_or_default();
        standing(&entries).map(|_| ())
    }
}

/// Prepares `hopper`'s map variants from the API at `api` on a thread of its
/// own, unless one is at it. A console with no threads (the browser) does it
/// here.
pub(crate) fn start(gate: &Arc<MapGate>, api: &str, hopper: u32) {
    /// Clears the mark however the work ends.
    struct Working(Arc<MapGate>, u32);
    impl Drop for Working {
        fn drop(&mut self) {
            if let Some(p) = self.0.playlists().lock().get_mut(&self.1) {
                p.working = false;
            }
        }
    }
    {
        let mut playlists = gate.playlists().lock();
        let playlist = playlists.entry(hopper).or_default();
        if std::mem::replace(&mut playlist.working, true) {
            return;
        }
    }
    let run = {
        let (working, api) = (Working(Arc::clone(gate), hopper), api.to_owned());
        move || {
            let agent = crate::maps::download_agent();
            let fetch = crate::maps::HttpFetch { agent: &agent, api: &api, reader: None };
            working.0.playlists().work(&working.0, &fetch, hopper);
        }
    };
    #[cfg(target_arch = "wasm32")]
    run();
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(e) = std::thread::Builder::new().name("h2-live-playlist".into()).spawn(run) {
        eprintln!("live: playlist {}: no thread to prepare its maps: {e}", hopper + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::tests::{Server, builder, dir, gate, server_of, variant};
    use crate::maps::{Got, VariantRefusal};
    use live_proto::map_variants::MapVariant;

    const HOPPER: u32 = 2;
    /// A base-disc level (Lockout).
    const DISC: u32 = 50;

    fn with_pins(mut s: Server, rows: &[(u32, u32, &MapVariant)]) -> Server {
        let rows: Vec<HopperVariant> = rows
            .iter()
            .enumerate()
            .map(|(entry, (hopper_id, map, v))| HopperVariant {
                hopper_id: *hopper_id,
                entry: entry as u32,
                map: *map,
                record: Sha256([entry as u8; 32]),
                variant: live_proto::hopper::map_variants::EntryVariant {
                    map_id: v.map_id,
                    id: v.id.clone(),
                    name: v.name.clone(),
                    base_map: v.base_map.clone(),
                    available: true,
                },
            })
            .collect();
        let pins = serde_json::json!({"pins": [], "variants": rows, "position": 1});
        s.answers.insert("/hoppers/pins".into(), Got::Ok(serde_json::to_vec(&pins).unwrap()));
        s
    }

    fn asked(s: &Server, path: &str) -> usize {
        s.asked.lock().unwrap().iter().filter(|p| *p == path).count()
    }

    #[test]
    fn a_join_builds_every_variant_of_the_playlist_once() {
        let maps = dir("playlist");
        let v = variant("lockout");
        // Two of its entries play one variant; another playlist's is not its own.
        let s = with_pins(server_of(&v), &[(HOPPER, DISC, &v), (HOPPER, DISC, &v), (3, DISC, &v)]);
        let g = gate(&maps, true);
        let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        g.on_build(builder(&maps, &v, Arc::clone(&seen)));
        let p = g.playlists();
        assert_eq!(p.entries(HOPPER), None, "not read yet");
        assert_eq!(p.check(&g, &s, HOPPER), Ok(false), "a check builds nothing");
        assert!(seen.lock().unwrap().is_empty());
        p.ensure(&g, &s, HOPPER).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1, "one build for the two entries");
        let entries = p.entries(HOPPER).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.state == EntryState::Ready && e.map_id == v.map_id));
        assert_eq!(p.check(&g, &s, HOPPER), Ok(true));
        assert_eq!(asked(&s, "/hoppers/pins"), 1, "a fresh answer stands");
        std::fs::remove_dir_all(&maps).unwrap();
    }

    #[test]
    fn a_variant_that_cannot_be_built_refuses_the_playlist_by_name() {
        let maps = dir("playlist-refused");
        let v = variant("lockout");
        let s = with_pins(server_of(&v), &[(HOPPER, DISC, &v)]);
        let g = gate(&maps, true);
        g.on_build(Box::new(|_| Err(VariantRefusal::new("variant_expect", "Basin did not build."))));
        let why = g.playlists().ensure(&g, &s, HOPPER).unwrap_err();
        assert_eq!(why.to_string(), "Basin did not build.");
        assert!(!passing(&why), "the search stops with the reason");
        assert_eq!(g.playlists().check(&g, &s, HOPPER), Err(why));
        std::fs::remove_dir_all(&maps).unwrap();
    }

    #[test]
    fn a_playlist_without_variants_and_a_map_pack_entry_need_nothing() {
        let maps = dir("playlist-none");
        let v = variant("lockout");
        let g = gate(&maps, true);
        // A server with no pins route, then one whose only variant is on a
        // map this console was never matched on.
        let p = g.playlists();
        assert_eq!(p.check(&g, &Server::default(), HOPPER), Ok(true));
        assert_eq!(p.entries(HOPPER), Some(vec![]));
        assert!(!is_base_map(9999));
        let s = with_pins(server_of(&v), &[(4, 9999, &v)]);
        assert_eq!(p.check(&g, &s, 4), Ok(true));
        assert_eq!(p.entries(4), Some(vec![]));
        std::fs::remove_dir_all(&maps).unwrap();
    }

    #[test]
    fn a_playlist_never_read_stops_a_search_and_one_read_once_does_not() {
        /// A server that answers nothing.
        struct Down;
        impl Fetch for Down {
            fn get(&self, _: &str, _: u64) -> Result<Got, String> {
                Err("HTTP 503".into())
            }
        }
        let maps = dir("playlist-unread");
        let v = variant("lockout");
        let g = gate(&maps, true);
        let p = g.playlists();
        assert_eq!(p.read(&g, &Down, HOPPER), Err(unread(HOPPER)));
        assert_eq!(p.known(HOPPER), Known::Unread);
        let s = with_pins(server_of(&v), &[(HOPPER, DISC, &v)]);
        assert_eq!(p.read(&g, &s, HOPPER), Ok(()));
        let Known::Read(entries) = p.known(HOPPER) else { panic!("read") };
        assert_eq!(entries.len(), 1);
        // The answer is a minute old and the server is gone: the last one
        // still says which entries have a variant.
        p.lock().get_mut(&HOPPER).unwrap().read = Instant::now().checked_sub(FRESH);
        assert_eq!(p.read(&g, &Down, HOPPER), Ok(()));
        assert_eq!(p.known(HOPPER), Known::Read(entries));
        std::fs::remove_dir_all(&maps).unwrap();
    }

    #[test]
    fn a_failed_line_is_tried_again() {
        assert!(passing(&Refusal::Download("HTTP 503".into())));
        assert!(!passing(&Refusal::NoBase { name: "Basin".into(), map: "lockout".into() }));
    }
}
