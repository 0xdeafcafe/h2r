//! Drop the game's cached copy of a map whose package changed while the
//! game runs (docs/runtime/cache-slots.md, "Changed maps").
//!
//! The game copies each map from the DVD into a cache slot and later reuses
//! a slot whose resident header names the same `d:\maps\<name>.map` path,
//! without opening the DVD file or comparing anything else (`0x214a60`
//! compares the path only). So when a package installed mid-session (a
//! Live join, the editor) changes what `maps\<name>.map` serves, a slot
//! still holding the old copy would be served stale. This feature watches
//! once a frame (after the sound service that follows `RENDER_FRAME`, on the main thread, where the copy
//! machine `0x2141f0` also runs), outside active campaign play, at most twice a second: for each
//! multiplayer or campaign slot (3, 4, 5) that is not the current map's,
//! while the copy machine is idle, it asks the VFS whether the map that
//! slot holds would now be served from another package than when it was
//! copied ([`vfs::Vfs::map_changed`]). If so it zeroes the slot's resident
//! header, as the game itself does before reusing a slot (`0x214485`): the
//! next request for that map misses and copies it afresh.
//!
//! Slots 0-2 (shared, single-player shared, main menu) are left alone:
//! other maps' copies check their headers as dependencies, so dropping one
//! mid-session could fail unrelated loads.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use timeline::host_clock::Instant;

use crate::layout_glue::Gm;

/// The slot records: a file handle at `+0`, then the slot's 0x800-byte
/// resident header copy (docs/runtime/cache-slots.md).
pub const RECORDS: u32 = 0x0055_7c90;
pub const STRIDE: u32 = 0x804;
/// The resident header's offset in a record.
pub const HEADER: u32 = 4;
pub const HEADER_LEN: usize = 0x800;
/// The slot's path, in its header (`+0x20`, 0x100 bytes).
pub const PATH: u32 = 0x20;
pub const PATH_LEN: usize = 0x100;
/// The copy machine's state: 0 when idle.
pub const STATE: u32 = 0x0055_bd04;
/// The slot of the map in use.
pub const CURRENT: u32 = 0x0055_aca8;
/// The slots this may drop: multiplayer (3) and campaign (4, 5).
pub const SLOTS: [u32; 3] = [3, 4, 5];
/// How often the folder is looked at.
pub const EVERY: Duration = Duration::from_secs(2);

/// The look at the folder: a level's sandbox is hashed file by file for it,
/// some 40 ms, so it is never made on the game's thread.
#[derive(Default)]
struct Sweep {
    /// When the last one ended. None before the first.
    last: Option<Instant>,
    running: bool,
    /// The slots found stale, for the next frame to drop.
    stale: Vec<(u32, String)>,
}

fn path_at<M: Gm>(m: &M, slot: u32) -> Option<String> {
    let mut b = [0u8; PATH_LEN];
    if !m.rd(RECORDS + slot * STRIDE + HEADER + PATH, &mut b) {
        return None;
    }
    let end = b.iter().position(|&c| c == 0)?;
    std::str::from_utf8(&b[..end]).ok().map(str::to_owned)
}

/// The source path retail recorded for its active cache slot.
pub fn current_source<M: Gm>(m: &M) -> Option<String> {
    let slot = m.u32(CURRENT)?;
    if !SLOTS.contains(&slot) {
        return None;
    }
    let path = path_at(m, slot)?;
    recorded_file(&path)?;
    Some(path)
}

/// The mounted object name used by the active scenario or main menu.
/// Retail opens T: and W: paths verbatim (docs/formats/content/map-pack.md, "What installing does").
/// Let the VFS follow the guest's drive links, which can point into a subdirectory.
pub fn active_file<M: Gm>(m: &M) -> Option<String> {
    let slot = m.u32(CURRENT)?;
    if slot != 2 && !SLOTS.contains(&slot) {
        return None;
    }
    recorded_file(&path_at(m, slot)?)
}

/// [`active_file`] over any view of guest memory.
pub fn active_file_of(m: &dyn guest_layout::memory::GuestMemory) -> Option<String> {
    active_file(&crate::layout_glue::ReadGm(m))
}

/// Decode a path recorded by the copier, including direct T: and W: names.
pub fn recorded_file(source: &str) -> Option<String> {
    if let Some((drive, path)) = source.split_once(":\\")
        && (drive.eq_ignore_ascii_case("t") || drive.eq_ignore_ascii_case("w"))
    {
        let (name, ext) = path.rsplit('\\').next()?.rsplit_once('.')?;
        if !name.is_empty()
            && ext.eq_ignore_ascii_case("map")
            && vfs::validate_fatx_path(path).is_ok()
        {
            return Some(source.to_owned());
        }
        return None;
    }
    slot_file(source)
}

/// A file reload targets the DVD source of the active scenario. The copier
/// must have closed its source before the host can offer another generation.
pub fn can_reload<M: Gm>(m: &M, source: &str) -> Result<(), String> {
    if m.u32(STATE) != Some(0) {
        return Err("the map copier is busy or its state is unreadable".into());
    }
    if map_name(source).is_none()
        || !current_source(m).is_some_and(|path| path.eq_ignore_ascii_case(source))
    {
        return Err("the active cache slot no longer names the requested DVD map".into());
    }
    Ok(())
}

/// A sandbox reload (`sandbox.apply`) targets the active slot's source,
/// a disc map or a content package's: the copier must be idle and the
/// active slot must still name `source`.
pub fn can_refresh<M: Gm>(m: &M, source: &str) -> Result<(), String> {
    if m.u32(STATE) != Some(0) {
        return Err("the map copier is busy or its state is unreadable".into());
    }
    if !current_source(m).is_some_and(|path| path.eq_ignore_ascii_case(source)) {
        return Err("the active cache slot no longer names the running level".into());
    }
    Ok(())
}

/// [`reload_keys`] for a sandbox reload: every slot holding `source`, so
/// the reload misses and the copier opens the level again through the VFS,
/// which serves it in the sandbox in force (docs/runtime/cache-slots.md,
/// "Changed maps").
pub fn refresh_keys<M: Gm>(m: &M, source: &str) -> Result<RetiredReloadKeys, String> {
    can_refresh(m, source)?;
    matching_keys(m, source)
}

/// Resident path keys retired for one reload. Keep the old spellings so a
/// cancelled reload can restore only keys that still belong to this request.
#[derive(Debug)]
pub struct RetiredReloadKeys(Vec<(u32, String)>);

impl RetiredReloadKeys {
    pub fn retire<M: Gm>(&mut self, m: &mut M) -> Result<(), String> {
        for index in 0..self.0.len() {
            let slot = self.0[index].0;
            let addr = RECORDS + slot * STRIDE + HEADER + PATH;
            if !m.wr(addr, &[0]) {
                self.0.truncate(index);
                return Err(format!("cannot retire the map cache path in slot {slot}"));
            }
        }
        Ok(())
    }

    pub fn restore<M: Gm>(&mut self, m: &mut M) -> Result<(), String> {
        self.0.retain(|(slot, path)| {
            let addr = RECORDS + slot * STRIDE + HEADER + PATH;
            let mut key = [0; PATH_LEN];
            if !m.rd(addr, &mut key) {
                return true;
            }
            // Only the nulled first byte and the exact remaining path belong
            // to our write. Forget restored and superseded keys permanently.
            key[0] == 0 && key[1..path.len()] == path.as_bytes()[1..]
                && key[path.len()] == 0 && !m.wr(addr, &path.as_bytes()[..1])
        });
        if self.0.is_empty() {
            Ok(())
        } else {
            let failed: Vec<_> = self.0.iter().map(|(slot, _)| *slot).collect();
            Err(format!("cannot restore retired map cache keys in slots {failed:?}"))
        }
    }
}

/// Capture every matching path before the first write. The ticket owns this
/// journal even if retirement stops partway through the matching slots.
pub fn reload_keys<M: Gm>(m: &M, source: &str) -> Result<RetiredReloadKeys, String> {
    can_reload(m, source)?;
    matching_keys(m, source)
}

/// A temporary multiplayer source can only be swapped from the menu.
pub fn round_keys<M: Gm>(m: &M, source: &str) -> Result<RetiredReloadKeys, String> {
    if m.u32(CURRENT) != Some(2) || m.u32(STATE) != Some(0) {
        return Err("waiting for the main menu and an idle map copier".into());
    }
    matching_keys(m, source)
}

fn matching_keys<M: Gm>(m: &M, source: &str) -> Result<RetiredReloadKeys, String> {
    let mut keys = Vec::new();
    for slot in SLOTS {
        let path = path_at(m, slot)
            .ok_or_else(|| format!("cannot read the path in map cache slot {slot}"))?;
        if path.eq_ignore_ascii_case(source) {
            keys.push((slot, path));
        }
    }
    Ok(RetiredReloadKeys(keys))
}

/// The map name in a slot path `d:\maps\<name>.map`, if it is one.
pub fn map_name(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let name = lower.strip_prefix("d:\\maps\\")?.strip_suffix(".map")?;
    (!name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then(|| name.to_owned())
}

/// The VFS object name of the file a slot path was copied from: a disc
/// map `d:\\maps\\<name>.map` on the DVD, or a content package's map
/// `t:\\$c\\<offer>\\<map>.map` (a new map's, docs/formats/content/map-pack.md
/// "Loading") on the data partition, where T: is `TDATA\\<title>`.
pub fn slot_file(path: &str) -> Option<String> {
    if let Some(name) = map_name(path) {
        return Some(format!("{}\\maps\\{name}.map", vfs::CDROM_DEVICE));
    }
    let lower = path.to_ascii_lowercase();
    let rest = lower.strip_prefix("t:\\$c\\")?;
    let (offer, file) = rest.split_once('\\')?;
    let name = file.strip_suffix(".map")?;
    let plain = |s: &str, ok: fn(u8) -> bool| !s.is_empty() && s.bytes().all(ok);
    (offer.len() == 16
        && plain(offer, |b| b.is_ascii_hexdigit())
        && plain(name, |b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then(|| {
        format!(
            "{}\\TDATA\\{:08X}\\{}\\{offer}\\{name}.map",
            vfs::DATA_DEVICE,
            crate::new_maps::HALO2_TITLE,
            vfs::CONTENT_DIR
        )
    })
}

/// Whether the copy machine is idle, and the current slot.
fn idle<M: Gm>(m: &M) -> Option<u32> {
    (m.u32(STATE)? == 0).then(|| m.u32(CURRENT)).flatten()
}

/// Slots for a periodic check. Resolving an inactive level can read the
/// entire sandbox and its variant tables. Campaign transitions already
/// check all keys at OPTIONS_QUEUE, including the current map on a restart.
pub fn candidates<M: Gm>(m: &M) -> Vec<(u32, String)> {
    if crate::level_boot::active_mode(m) == Some(crate::level_boot::MODE_CAMPAIGN) {
        return Vec::new();
    }
    let Some(current) = idle(m) else {
        return Vec::new();
    };
    // A level change is reported once per file. An inactive duplicate
    // must not consume the report while the current slot still needs it.
    let active = SLOTS.contains(&current)
        .then(|| path_at(m, current))
        .flatten()
        .and_then(|p| slot_file(&p));
    SLOTS
        .iter()
        .filter(|&&s| s != current)
        .filter_map(|&s| Some((s, slot_file(&path_at(m, s)?)?)))
        .filter(|(_, file)| active.as_ref() != Some(file))
        .collect()
}

/// The level backend reports a change once per path, even when more than
/// one campaign slot names it. Apply that answer to every matching record.
fn stale_slots(
    slots: Vec<(u32, String)>,
    mut changed: impl FnMut(&str) -> bool,
) -> Vec<(u32, String)> {
    let mut seen = std::collections::BTreeMap::new();
    slots
        .into_iter()
        .filter(|(_, file)| *seen.entry(file.clone()).or_insert_with(|| changed(file)))
        .collect()
}

/// Zero `slot`'s resident header if it still holds the copy of `file`
/// ([`slot_file`]), the copy machine is idle and it is not the current
/// map's. True when dropped.
pub fn drop_slot<M: Gm>(m: &mut M, slot: u32, file: &str) -> bool {
    if !SLOTS.contains(&slot) || idle(m).is_none_or(|current| current == slot) {
        return false;
    }
    if path_at(m, slot).and_then(|p| slot_file(&p)).as_deref() != Some(file) {
        return false;
    }
    m.wr(RECORDS + slot * STRIDE + HEADER, &[0; HEADER_LEN])
}

/// Only the destination can have its resident header written by a copy.
/// State 7 selects it at 0x214477 and clears it at 0x214485, in one
/// main-thread step. Earlier states have no destination. The full-header
/// sweep and explicit editor reloads still require the entire copier idle.
fn protected_slot<M: Gm>(m: &M) -> Option<Option<u32>> {
    m.u32(CURRENT)?;
    match m.u32(STATE)? {
        0..=7 => Some(None),
        8..=19 => {
            let slot = m.u32(crate::map_copy_direct::addr::SLOT)?;
            (slot < 6).then_some(Some(slot))
        }
        _ => None,
    }
}

/// A menu prefetch must not block retirement of the other path keys.
/// Include the running slot so a same-level restart sees the new build.
pub fn queued_candidates<M: Gm>(m: &M) -> Vec<(u32, String)> {
    let Some(protected) = protected_slot(m) else {
        return Vec::new();
    };
    SLOTS
        .iter()
        .filter(|&&s| Some(s) != protected)
        .filter_map(|&s| Some((s, slot_file(&path_at(m, s)?)?)))
        .collect()
}

/// Clears the first byte of the path key of each of `stale` (slot, file)
/// whose stable slot still holds that file. As with a reload's
/// [`RetiredReloadKeys::retire`], the next request for the
/// map misses and copies it afresh through the VFS. The cache file, the
/// slot handle and the rest of the header stay, so the running map plays
/// on until its transition. The slots retired.
pub fn retire_keys<M: Gm>(m: &mut M, stale: &[(u32, String)]) -> Vec<u32> {
    let Some(protected) = protected_slot(m) else {
        return Vec::new();
    };
    let mut retired = Vec::new();
    for (slot, file) in stale {
        if !SLOTS.contains(slot)
            || Some(*slot) == protected
            || path_at(m, *slot).and_then(|p| slot_file(&p)).as_deref() != Some(file.as_str())
        {
            continue;
        }
        if m.wr(RECORDS + slot * STRIDE + HEADER + PATH, &[0]) {
            retired.push(*slot);
        }
    }
    retired
}

/// Looks at the maps of `candidates` off the game's thread. It holds the VFS
/// for one map at a time and never with guest memory; the next frame drops
/// what it found.
fn look(sweep: &Arc<Mutex<Sweep>>, vfs: &Arc<Mutex<vfs::Vfs>>, candidates: Vec<(u32, String)>) {
    {
        let mut s = sweep.lock().unwrap_or_else(|e| e.into_inner());
        s.last = Some(Instant::now());
        s.running = !candidates.is_empty();
        if !s.running {
            return;
        }
    }
    let (to, vfs) = (Arc::clone(sweep), Arc::clone(vfs));
    let spawned = background::spawn_load("map-slots", move || {
        let stale = stale_slots(candidates, |file| {
            vfs.lock().unwrap_or_else(|e| e.into_inner()).map_changed(file)
        });
        let mut s = to.lock().unwrap_or_else(|e| e.into_inner());
        // Even a slow look leaves a full interval before the next one.
        *s = Sweep { last: Some(Instant::now()), running: false, stale };
    });
    if spawned.is_err() {
        sweep.lock().unwrap_or_else(|e| e.into_inner()).running = false;
    }
}

/// Keep guest memory and the VFS in separate lock scopes.
fn retire_changed(rt: &runtime::Runtime, vfs: &Mutex<vfs::Vfs>) {
    let candidates = queued_candidates(&*rt.memory());
    if candidates.is_empty() {
        return;
    }
    let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
    let stale = stale_slots(candidates, |file| v.map_changed(file));
    drop(v);
    if stale.is_empty() {
        return;
    }
    let retired = retire_keys(&mut *rt.memory(), &stale);
    for (slot, file) in stale {
        if retired.contains(&slot) {
            logging::info!(
                target: "map_slots", "{file} changed since it was copied; slot {slot}'s key retired, the queued game copies it again"
            );
        } else {
            logging::warn!(
                target: "map_slots", "{file} changed since it was copied; slot {slot}'s key not retired, the queued game may reuse the old copy"
            );
        }
    }
}

pub const FEATURE: &str = "map-slots";

/// The feature: once each frame after `RENDER_FRAME`, at most every [`EVERY`], drop
/// the [`candidates`] whose map the VFS says changed ([`drop_slot`]); and
/// before each game is queued (`OPTIONS_QUEUE`), retire the keys of the
/// [`queued_candidates`] whose map changed ([`retire_keys`]).
pub struct MapSlots {
    pub vfs: Arc<Mutex<vfs::Vfs>>,
}

impl hooks::Feature for MapSlots {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(FEATURE, "Recopy maps whose package changed mid-session")
            .doc("docs/runtime/cache-slots.md")
    }
    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        let vfs = Arc::clone(&self.vfs);
        let sweep: Arc<Mutex<Sweep>> = Arc::default();
        b.raw().observe_after(
            // A main-loop row: the sound service (the last item) follows the render with
            // nothing between, and the render's chain stays free of it.
            &hooks::points::SOUND_UPDATE,
            "drop outdated map slots",
            move |o| {
                let (stale, due) = {
                    let mut s = sweep.lock().unwrap_or_else(|e| e.into_inner());
                    let due = !s.running && s.last.is_none_or(|t| t.elapsed() >= EVERY);
                    (std::mem::take(&mut s.stale), due)
                };
                let rt = Arc::clone(o.runtime);
                if due {
                    let candidates = candidates(&*rt.memory());
                    look(&sweep, &vfs, candidates);
                }
                if stale.is_empty() {
                    return;
                }
                let mut mem = rt.memory();
                for (slot, file) in stale {
                    if drop_slot(&mut *mem, slot, &file) {
                        logging::info!(
                            target: "map_slots", "{file} changed since it was copied; slot {slot} dropped, the next load copies it again"
                        );
                    }
                }
            },
        );
        // A game being queued (any caller: the menus, `game.load`, a rules
        // restart) retires the key of each slot whose map changed, the
        // current one included, so a load of the same level under another
        // sandbox copies the new build instead of reusing the old copy.
        let vfs = Arc::clone(&self.vfs);
        let pending = Arc::new(AtomicBool::new(false));
        let queued = Arc::clone(&pending);
        b.raw().before(
            &hooks::points::OPTIONS_QUEUE,
            "retire changed maps' keys",
            move |c| {
                // Guest memory and the VFS are never held together.
                let rt = Arc::clone(c.ctx.runtime());
                queued.store(idle(&*rt.memory()).is_none(), Ordering::Release);
                retire_changed(&rt, &vfs);
                Ok(hooks::Flow::Continue)
            },
        );
        // A queue during a copy also needs to check the key the copier
        // publishes. Do this on its first idle return, before the next
        // status lookup, even when campaign play skips the periodic sweep.
        let vfs = Arc::clone(&self.vfs);
        b.raw().after(
            &hooks::points::CACHE_COPY_STEP,
            "check the map keys deferred by a copy",
            move |c| {
                if pending.load(Ordering::Acquire) {
                    let rt = c.ctx.runtime();
                    let ready = idle(&*rt.memory()).is_some();
                    if ready && pending.swap(false, Ordering::AcqRel) {
                        retire_changed(rt, &vfs);
                    }
                }
                Ok(())
            },
        );
        // Its throttle is wall-clock time, not machine state; which package
        // served each copied map is the VFS's state, saved with the VFS.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake(BTreeMap<u32, u8>);
    impl Gm for Fake {
        fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
            let m = &self.0;
            for (i, b) in out.iter_mut().enumerate() {
                match m.get(&(addr + i as u32)) {
                    Some(v) => *b = *v,
                    None => return false,
                }
            }
            true
        }
        fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
            let m = &mut self.0;
            for (i, b) in data.iter().enumerate() {
                m.insert(addr + i as u32, *b);
            }
            true
        }
    }

    /// Six slot records, idle, `current` in use; slot `s` holds `paths[s]`.
    fn world(current: u32, paths: [&str; 6]) -> Fake {
        let mut m = Fake::default();
        for (s, p) in paths.iter().enumerate() {
            let mut header = vec![0x5a; HEADER_LEN];
            header[PATH as usize..][..PATH_LEN].fill(0);
            header[PATH as usize..][..p.len()].copy_from_slice(p.as_bytes());
            m.wr(RECORDS + s as u32 * STRIDE, &[1, 0, 0, 0]);
            m.wr(RECORDS + s as u32 * STRIDE + HEADER, &header);
        }
        m.set_u32(STATE, 0);
        m.set_u32(CURRENT, current);
        m
    }
    const PATHS: [&str; 6] = [
        "d:\\maps\\shared.map",
        "d:\\maps\\single_player_shared.map",
        "d:\\maps\\mainmenu.map",
        "d:\\maps\\lockout.map",
        "d:\\maps\\01a_tutorial.map",
        "",
    ];
    fn header(m: &Fake, s: u32) -> Vec<u8> {
        let mut b = vec![0; HEADER_LEN];
        assert!(m.rd(RECORDS + s * STRIDE + HEADER, &mut b));
        b
    }

    #[test]
    fn slot_paths_name_maps() {
        assert_eq!(
            map_name("d:\\maps\\lockout.map").as_deref(),
            Some("lockout")
        );
        assert_eq!(
            map_name("D:\\MAPS\\Lockout.MAP").as_deref(),
            Some("lockout")
        );
        for not in [
            "",
            "t:\\$c\\x\\lockout.map",
            "d:\\maps\\.map",
            "d:\\maps\\a\\b.map",
        ] {
            assert_eq!(map_name(not), None, "{not}");
        }
    }

    fn disc(name: &str) -> String {
        format!("\\Device\\CdRom0\\maps\\{name}.map")
    }

    #[test]
    fn active_files_preserve_direct_title_and_workspace_map_paths() {
        for source in [
            r"t:\local.map",
            r"W:\maps\a b.MAP",
            r"T:\$C\0000000000000001\test.map",
        ] {
            let mut paths = PATHS;
            paths[3] = source;
            assert_eq!(active_file(&world(3, paths)).as_deref(), Some(source));
        }
    }

    /// A new map's slot names its content package's file on the data
    /// partition, so a converted map whose sandbox changed is dropped too.
    #[test]
    fn a_content_package_slot_names_its_file_on_the_data_partition() {
        let t = "\\Device\\Harddisk0\\Partition1\\TDATA\\4D530064\\$c\\4d53006400000101\\h1_gulch.map";
        assert_eq!(
            slot_file("t:\\$C\\4D53006400000101\\h1_gulch.map").as_deref(),
            Some(t)
        );
        assert_eq!(slot_file("d:\\maps\\lockout.map").unwrap(), disc("lockout"));
        for not in ["t:\\$c\\x\\lockout.map", "t:\\$c\\4D53006400000101\\a\\b.map", "w:\\x.map"] {
            assert_eq!(slot_file(not), None, "{not}");
        }
        let mut paths = PATHS;
        paths[3] = "t:\\$C\\4D53006400000101\\h1_gulch.map";
        let mut m = world(2, paths);
        let dropped = sweep(&mut m, |n| n == t);
        assert_eq!(dropped, vec![(3, t.to_owned())]);
        assert_eq!(header(&m, 3), vec![0; HEADER_LEN]);
    }

    /// What the feature does once: candidates, the VFS's word, drops.
    fn sweep(m: &mut Fake, changed: impl Fn(&str) -> bool) -> Vec<(u32, String)> {
        let stale: Vec<_> = candidates(m)
            .into_iter()
            .filter(|(_, n)| changed(n))
            .collect();
        stale
            .into_iter()
            .filter(|(s, n)| drop_slot(m, *s, n))
            .collect()
    }

    #[test]
    fn active_campaign_defers_hashing_but_the_next_queue_checks_both_slots() {
        use crate::level_boot::{GAME_GLOBALS, GLOBALS_ACTIVE, GLOBALS_OPTIONS, MODE_CAMPAIGN, MODE_MAINMENU, OPT_MODE};
        let mut m = world(4, PATHS);
        let globals = 0x10000;
        m.set_u32(GAME_GLOBALS, globals);
        m.wr(globals + GLOBALS_ACTIVE, &[1]);
        m.set_u32(globals + GLOBALS_OPTIONS + OPT_MODE, MODE_CAMPAIGN);
        for _ in 0..3 {
            assert!(sweep(&mut m, |_| panic!("campaign frame queried the VFS")).is_empty());
        }
        let queued = queued_candidates(&m);
        assert_eq!(queued, vec![(3, disc("lockout")), (4, disc("01a_tutorial"))]);
        m.set_u32(globals + GLOBALS_OPTIONS + OPT_MODE, MODE_MAINMENU);
        assert_eq!(candidates(&m), vec![(3, disc("lockout"))]);
        assert_eq!(retire_keys(&mut m, &queued), vec![3, 4]);
        assert!(queued_candidates(&m).is_empty());
    }

    #[test]
    fn a_changed_map_in_an_idle_unused_slot_is_dropped() {
        let mut m = world(2, PATHS);
        // Only slots 3-5 are candidates, and an empty slot is not.
        assert_eq!(
            candidates(&m),
            vec![(3, disc("lockout")), (4, disc("01a_tutorial"))]
        );
        let dropped = sweep(&mut m, |n| n == disc("lockout"));
        assert_eq!(dropped, vec![(3, disc("lockout"))]);
        assert_eq!(header(&m, 3), vec![0; HEADER_LEN], "header zeroed");
        assert_eq!(m.u32(RECORDS + 3 * STRIDE), Some(1), "handle kept");
        assert_ne!(header(&m, 4), vec![0; HEADER_LEN], "unchanged map kept");
        assert_eq!(candidates(&m), vec![(4, disc("01a_tutorial"))]);
    }

    #[test]
    fn private_round_rejects_busy_slots_restores_on_refusal_and_invalidates_on_return() {
        let mut m = world(2, PATHS);
        let original = m.0.clone();
        let source = r"D:\maps\LOCKOUT.map";
        let mut keys = round_keys(&m, source).unwrap();
        keys.retire(&mut m).unwrap();
        assert_eq!(path_at(&m, 3).as_deref(), Some(""));
        keys.restore(&mut m).unwrap();
        assert_eq!(m.0, original);
        m.set_u32(STATE, 1);
        assert!(round_keys(&m, source).is_err());
        m.set_u32(STATE, 0);
        m.set_u32(CURRENT, 3);
        assert!(round_keys(&m, source).is_err());
        m.set_u32(CURRENT, 2);
        round_keys(&m, source).unwrap().retire(&mut m).unwrap();
        assert_eq!(path_at(&m, 3).as_deref(), Some(""));
        assert_eq!(path_at(&m, 4).as_deref(), Some(PATHS[4]));
    }

    #[test]
    fn reload_retires_only_the_lookup_keys_of_matching_copies() {
        let mut paths = PATHS;
        paths[5] = "D:\\MAPS\\01A_TUTORIAL.MAP";
        let mut m = world(4, paths);
        let original = m.0.clone();
        reload_keys(&m, PATHS[4]).unwrap().retire(&mut m).unwrap();
        let mut expected = original;
        for slot in [4, 5] {
            expected.insert(RECORDS + slot * STRIDE + HEADER + PATH, 0);
        }
        assert_eq!(m.0, expected);
    }

    /// A sandbox reload retires a content package's level as well as a
    /// disc map, only while the copier is idle and the slot is the active one.
    #[test]
    fn a_sandbox_refresh_retires_the_active_level_disc_or_content() {
        let content = "t:\\$C\\4D53006400000101\\h1_gulch.map";
        let mut paths = PATHS;
        paths[3] = content;
        let mut m = world(3, paths);
        assert!(can_reload(&m, content).is_err(), "a file reload is the DVD's only");
        let original = m.0.clone();
        let mut keys = refresh_keys(&m, content).unwrap();
        keys.retire(&mut m).unwrap();
        let mut expected = original.clone();
        expected.insert(RECORDS + 3 * STRIDE + HEADER + PATH, 0);
        assert_eq!(m.0, expected);
        keys.restore(&mut m).unwrap();
        assert_eq!(m.0, original, "a refused reload puts the key back");

        let mut m = world(4, PATHS);
        refresh_keys(&m, PATHS[4]).unwrap().retire(&mut m).unwrap();
        assert_eq!(m.u8(RECORDS + 4 * STRIDE + HEADER + PATH), Some(0));
        let m = world(4, PATHS);
        let e = refresh_keys(&m, PATHS[3]).unwrap_err();
        assert!(e.contains("no longer names"), "{e}");
        let mut busy = world(4, PATHS);
        busy.set_u32(STATE, 1);
        assert!(refresh_keys(&busy, PATHS[4]).unwrap_err().contains("busy"));
    }

    #[test]
    fn a_second_key_write_failure_restores_the_first_key() {
        struct Fails {
            mem: Fake,
            fail_restore: bool,
        }
        impl Gm for Fails {
            fn rd(&self, at: u32, out: &mut [u8]) -> bool {
                self.mem.rd(at, out)
            }
            fn wr(&mut self, at: u32, bytes: &[u8]) -> bool {
                let first = RECORDS + 4 * STRIDE + HEADER + PATH;
                if at == first + STRIDE || (self.fail_restore && at == first && bytes != [0]) {
                    return false;
                }
                self.mem.wr(at, bytes)
            }
        }
        let mut paths = PATHS;
        paths[5] = PATHS[4];
        let mut guest = Fails { mem: world(4, paths), fail_restore: false };
        let before = guest.mem.0.clone();
        let mut keys = reload_keys(&guest, PATHS[4]).unwrap();
        let error = keys.retire(&mut guest).unwrap_err();
        assert!(error.contains("retire") && error.contains("slot 5"));
        guest.fail_restore = true;
        let error = keys.restore(&mut guest).unwrap_err();
        assert!(error.contains("restore") && error.contains("[4]"));
        guest.fail_restore = false;
        keys.restore(&mut guest).unwrap();
        assert_eq!(guest.mem.0, before);

        let mut keys = reload_keys(&guest, PATHS[4]).unwrap();
        assert!(keys.retire(&mut guest).is_err());
        let addr = RECORDS + 4 * STRIDE + HEADER + PATH;
        assert!(guest.mem.wr(addr, b"another owner\0"));
        let newer = guest.mem.0.clone();
        keys.restore(&mut guest).unwrap();
        assert_eq!(guest.mem.0, newer);
    }

    #[test]
    fn reload_leaves_busy_replaced_and_non_dvd_slots_intact() {
        for (slot, state, path) in [
            (3, 1, PATHS[3]),
            (4, 0, PATHS[3]),
            (2, 0, PATHS[2]),
            (3, 0, "t:\\$C\\4D53006400000101\\local.map"),
        ] {
            let mut m = world(slot, PATHS);
            m.set_u32(STATE, state);
            let original = m.0.clone();
            assert!(reload_keys(&m, path).is_err());
            assert_eq!(m.0, original);
        }
    }

    #[test]
    fn the_current_map_a_copy_in_flight_and_the_shared_slots_are_never_dropped() {
        // Lockout in use: kept until the game moves on.
        let mut m = world(3, PATHS);
        assert!(sweep(&mut m, |_| true).iter().all(|(s, _)| *s != 3));
        assert_ne!(header(&m, 3), vec![0; HEADER_LEN]);
        // A copy in flight: nothing at all.
        let mut m = world(2, PATHS);
        m.set_u32(STATE, 7);
        assert!(sweep(&mut m, |_| true).is_empty());
        assert!(!drop_slot(&mut m, 3, &disc("lockout")));
        // Shared, single-player shared and the menu: never.
        let mut m = world(5, PATHS);
        for s in 0..3 {
            let file = slot_file(PATHS[s as usize]).unwrap();
            assert!(!drop_slot(&mut m, s, &file));
        }
        // The slot was refilled with another map since the look.
        let mut m = world(2, PATHS);
        assert!(!drop_slot(&mut m, 3, &disc("midship")));
        // Unreadable memory: nothing.
        assert!(candidates(&Fake::default()).is_empty());
    }

    #[test]
    fn a_campaign_prefetch_protects_only_its_destination_until_idle() {
        let mut paths = PATHS;
        paths[5] = r"d:\maps\halo3_010_jungle.map";
        let mut m = world(2, paths);
        let old = m.0.clone();
        m.set_u32(STATE, 2);
        let asked = queued_candidates(&m);
        assert_eq!(asked.len(), 3, "before slot selection");
        // The copier selects slot 4 between reading and retiring the keys.
        m.set_u32(STATE, 12);
        m.set_u32(crate::map_copy_direct::addr::SLOT, 4);
        assert_eq!(retire_keys(&mut m, &asked), vec![3, 5]);
        assert!(queued_candidates(&m).is_empty());
        let mut expected = Fake(old);
        expected.set_u32(STATE, 12);
        expected.set_u32(crate::map_copy_direct::addr::SLOT, 4);
        for slot in [3, 5] {
            expected.wr(RECORDS + slot * STRIDE + HEADER + PATH, &[0]);
        }
        assert_eq!(m.0, expected.0, "only the two other key bytes change");
        m.set_u32(STATE, 0);
        assert_eq!(queued_candidates(&m), vec![(4, disc("01a_tutorial"))]);
    }

    #[test]
    fn one_change_report_retires_both_resident_campaign_keys() {
        let mut paths = PATHS;
        paths[3] = "";
        paths[5] = paths[4];
        let mut m = world(4, paths);
        assert!(candidates(&m).is_empty(), "defer the active file's duplicate");
        let mut reports = 0;
        let stale = stale_slots(queued_candidates(&m), |_| {
            reports += 1;
            reports == 1
        });
        assert_eq!(reports, 1);
        assert_eq!(retire_keys(&mut m, &stale), vec![4, 5]);
    }

    /// The current slot is a candidate for a queued game. The destination,
    /// a refilled slot and slots 0-2 are never retired.
    #[test]
    fn a_queued_game_retires_only_idle_slots_still_holding_their_file() {
        let m = world(3, PATHS);
        assert_eq!(
            queued_candidates(&m),
            vec![(3, disc("lockout")), (4, disc("01a_tutorial"))]
        );
        let mut busy = world(3, PATHS);
        busy.set_u32(STATE, 11);
        assert!(queued_candidates(&busy).is_empty(), "unreadable destination");
        busy.set_u32(crate::map_copy_direct::addr::SLOT, 3);
        assert_eq!(queued_candidates(&busy), vec![(4, disc("01a_tutorial"))]);
        assert!(retire_keys(&mut busy, &[(3, disc("lockout"))]).is_empty());

        let mut m = world(3, PATHS);
        let original = m.0.clone();
        let asked = [
            (3, disc("lockout")),
            (4, disc("midship")),
            (2, disc("mainmenu")),
        ];
        assert_eq!(retire_keys(&mut m, &asked), vec![3]);
        let mut expected = original;
        expected.insert(RECORDS + 3 * STRIDE + HEADER + PATH, 0);
        assert_eq!(m.0, expected, "one byte of slot 3's key, nothing else");
        assert!(queued_candidates(&m).iter().all(|(s, _)| *s != 3));
    }

    /// An image of `data` at `dir/<id>.{img,extents}`, one extent in the
    /// store at `dir/raw` (as the vfs crate's level map tests build them).
    fn image(dir: &std::path::Path, id: &str, data: &[u8]) -> vfs::store_map::LevelImage {
        use tags::repo::skeleton::{Extent, Extents, Skeleton};
        let (o, l, len) = (0x400u64, 0x200u64, data.len() as u64);
        let end = o + l;
        tags::repo::TagRepo::create(dir)
            .unwrap()
            .put_raw(&data[o as usize..end as usize])
            .unwrap();
        let mut skel = Skeleton { len, ranges: vec![(0, o), (end, len - end)], bytes: Vec::new() };
        skel.bytes.extend_from_slice(&data[..o as usize]);
        skel.bytes.extend_from_slice(&data[end as usize..]);
        let ext = Extents {
            file: tags::repo::hex(&tags::repo::sha256(data)),
            len,
            extents: vec![Extent {
                offset: o,
                len: l,
                hash: tags::repo::hex(&tags::repo::sha256(&data[o as usize..end as usize])),
            }],
        };
        let img = vfs::store_map::LevelImage {
            id: id.to_owned(),
            skeleton: dir.join(format!("{id}.img")),
            extents: dir.join(format!("{id}.extents")),
        };
        std::fs::write(&img.skeleton, skel.encode().unwrap()).unwrap();
        std::fs::write(&img.extents, ext.to_text()).unwrap();
        img
    }

    /// The level's build per sandbox.
    struct Builds(std::collections::HashMap<String, vfs::store_map::LevelImage>);
    impl vfs::level_map::LevelBuilds for Builds {
        fn id(&mut self, level: &str, sandbox: &str) -> Result<Option<String>, String> {
            Ok(self.image(level, sandbox)?.map(|i| i.id))
        }
        fn image(
            &mut self,
            level: &str,
            sandbox: &str,
        ) -> Result<Option<vfs::store_map::LevelImage>, String> {
            Ok(self.0.get(sandbox).filter(|_| level == "level").cloned())
        }
    }

    /// The copier's request for `path` into `slot`: a path hit reuses the
    /// slot's copy without opening the source (`0x214a60`); a miss opens
    /// the source through the VFS, copies it and writes the key.
    fn request(
        m: &mut Fake,
        copies: &mut std::collections::HashMap<u32, Vec<u8>>,
        v: &Mutex<vfs::Vfs>,
        slot: u32,
        path: &str,
    ) {
        if path_at(m, slot).is_some_and(|p| p.eq_ignore_ascii_case(path)) {
            return;
        }
        let file = slot_file(path).unwrap();
        let mut v = v.lock().unwrap();
        let h = v.open(&file, vfs::OpenOptions::default()).unwrap().handle;
        let mut bytes = Vec::new();
        let mut buf = [0u8; 0x777];
        loop {
            // A read at the end of the file is `EndOfFile`, as the guest's.
            let n = match v.read(h, vfs::Offset::Current, &mut buf) {
                Ok(n) => n,
                Err(vfs::Error::EndOfFile) => break,
                Err(e) => panic!("reading {file}: {e:?}"),
            };
            bytes.extend_from_slice(&buf[..n]);
        }
        v.close(h).unwrap();
        copies.insert(slot, bytes);
        let mut key = vec![0u8; PATH_LEN];
        key[..path.len()].copy_from_slice(path.as_bytes());
        assert!(m.wr(RECORDS + slot * STRIDE + HEADER + PATH, &key));
    }

    /// What the native readers open for the running map
    /// (`native_map::open` over the slot's source).
    fn served(v: &Mutex<vfs::Vfs>, file: &str) -> Vec<u8> {
        let Some(vfs::FileSource::Stream(f)) = v.lock().unwrap().file_source(file) else {
            panic!("a store level is a stream");
        };
        let mut out = vec![0u8; f.len() as usize];
        let mut at = 0;
        while at < out.len() {
            let n = f.read_at(at as u64, &mut out[at..]).unwrap();
            assert!(n > 0);
            at += n;
        }
        out
    }

    /// One store level loaded under halo1, then halo2, then halo3, each
    /// load queued while the level runs (the `game.load` of the same
    /// level after `settings.set game.sandbox`): each queue retires the
    /// running slot's key, so the copier copies the new sandbox's build,
    /// and the copy the guest runs is the build the VFS serves the native
    /// readers.
    #[test]
    fn the_same_level_queued_under_each_sandbox_in_turn_copies_each_build() {
        let dir = std::env::temp_dir().join(format!("h2-map-slots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("disc/maps")).unwrap();
        std::fs::write(dir.join("disc/maps/level.map"), vec![0xeeu8; 0x1000]).unwrap();
        let build = |seed: u8| -> Vec<u8> {
            (0..0x1000 + seed as usize * 0x10).map(|i| (i as u8).wrapping_mul(31) ^ seed).collect()
        };
        let sandboxes = ["halo1", "halo2", "halo3"];
        let mut images = std::collections::HashMap::new();
        for (i, s) in sandboxes.iter().enumerate() {
            images.insert(s.to_string(), image(&dir, &format!("{i:04x}"), &build(i as u8 + 1)));
        }
        let builds = vfs::level_map::SharedBuilds(
            Arc::new(Mutex::new(Builds(images))) as Arc<Mutex<dyn vfs::level_map::LevelBuilds>>,
        );
        let active = vfs::level_map::ActiveSandbox::default();
        let backend = vfs::level_map::LevelMapBackend::new(
            vfs::DirDiscBackend::open(dir.join("disc")).unwrap(),
            &dir,
            builds,
            active.clone(),
        );
        let mut v = vfs::Vfs::new();
        v.mount(vfs::CDROM_DEVICE, backend).unwrap();
        let v = Mutex::new(v);

        let path = "d:\\maps\\level.map";
        let file = slot_file(path).unwrap();
        let mut paths = PATHS;
        // Slot 3 empty; no campaign level copied, so slot 3 is the only
        // candidate (a retail level would count too once the sandbox moves).
        paths[3] = "";
        paths[4] = "";
        let mut m = world(2, paths);
        let mut copies = std::collections::HashMap::new();
        active.set("halo1");
        request(&mut m, &mut copies, &v, 3, path);
        m.set_u32(CURRENT, 3);
        assert_eq!(copies[&3], build(1));
        assert_eq!(served(&v, &file), build(1));

        for (i, sandbox) in sandboxes.iter().enumerate().skip(1) {
            active.set(sandbox);
            if i == 1 {
                // A reader opens the new build before OPTIONS_QUEUE. The
                // slot still holds the previous build under the same path.
                let mut vfs = v.lock().unwrap();
                let h = vfs.open(&file, vfs::OpenOptions::default()).unwrap().handle;
                vfs.close(h).unwrap();
                assert_eq!(copies[&3], build(1));
            }
            // A menu prefetch in slot 5 does not make the old slot 3
            // image safe to reuse. The queued game still needs a fresh copy.
            if i == 2 {
                m.set_u32(STATE, 11);
                m.set_u32(crate::map_copy_direct::addr::SLOT, 5);
            }
            let stale = stale_slots(queued_candidates(&m), |f| v.lock().unwrap().map_changed(f));
            assert_eq!(stale, vec![(3, file.clone())], "{sandbox}");
            assert_eq!(retire_keys(&mut m, &stale), vec![3]);
            m.set_u32(STATE, 0);
            request(&mut m, &mut copies, &v, 3, path);
            let want = build(i as u8 + 1);
            assert_eq!(copies[&3], want, "the copy under {sandbox}");
            assert_eq!(served(&v, &file), want, "the native readers under {sandbox}");
            // Queued again under the same sandbox: nothing moved, the copy is reused.
            let again: Vec<_> = queued_candidates(&m)
                .into_iter()
                .filter(|(_, f)| v.lock().unwrap().map_changed(f))
                .collect();
            assert!(again.is_empty(), "{sandbox}: {again:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
