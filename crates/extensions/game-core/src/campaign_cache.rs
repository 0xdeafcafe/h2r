//! The cache slots of maps larger than retail's: converted campaign levels
//! in slots 4 and 5, and every multiplayer map in slot 3.
//! Local raw sound chunks are streamed from the campaign's normal cache file.
//! The header validator checks an absolute ceiling before calling 0x214ed0
//! for the per-type limit. Slot initialization at 0x2139d4 and slot selection
//! at 0x214bd0 (and 0x214c90, 0x214cc0) read {first slot, last slot,
//! capacity} rows from 0x448f98: main menu, shared, single-player shared,
//! multiplayer, campaign. See docs/runtime/cache-slots.md.

use std::path::Path;

use anyhow::{Result, ensure};
use hooks::{BuildError, Builder, Flow, Manifest};
use map::writer::{
    NATIVE_CAMPAIGN_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT, NATIVE_MULTIPLAYER_FILE_LIMIT,
    NATIVE_STORE_CAMPAIGN_FILE_LIMIT, NATIVE_STORE_MULTIPLAYER_FILE_LIMIT, RETAIL_MULTIPLAYER_FILE_LIMIT,
    store_campaign_file_limit,
};
use runtime::guest::{Guest, PAGE_SIZE, Permissions};

const CAMPAIGN_ROW: u32 = 0x0044_8fc8;
const RETAIL: u32 = 0x1180_0000;
const MULTIPLAYER_ROW: u32 = 0x0044_8fbc;
const MAIN_MENU_ROW: u32 = 0x0044_8f98;

/// A row of the slot table: its address, its slots and retail's capacity.
#[derive(Clone, Copy)]
struct Row {
    at: u32,
    first: u32,
    last: u32,
    retail: u32,
}

const CAMPAIGN: Row = Row { at: CAMPAIGN_ROW, first: 4, last: 5, retail: RETAIL };
const MAIN_MENU: Row = Row {
    at: MAIN_MENU_ROW,
    first: 2,
    last: 2,
    retail: RETAIL_MULTIPLAYER_FILE_LIMIT,
};
const MULTIPLAYER: Row = Row {
    at: MULTIPLAYER_ROW,
    first: 3,
    last: 3,
    retail: RETAIL_MULTIPLAYER_FILE_LIMIT,
};

/// Slot 3's boot allocation, capped at the header validator's absolute bound.
/// Both editor reloads and Forge snapshot the same limit before reading a file.
pub fn multiplayer_capacity(memory: &impl crate::layout_glue::Gm) -> Result<u32, String> {
    let capacity = memory.u32(MULTIPLAYER_ROW + 8).ok_or("Cannot read multiplayer slot capacity.")?;
    Ok(capacity.min(NATIVE_STORE_MULTIPLAYER_FILE_LIMIT))
}

/// The retail selector assigns multiplayer to slot 3 and campaigns to
/// slots 4 and 5 (kernel/tests/cache_slots.rs). Only a registered campaign
/// header can use the enlarged campaign table and its validator override;
/// every multiplayer map has slot 3's capacity, which the boot sets.
pub fn reload_limits(
    memory: &Guest,
    name: &str,
    extended_campaign: Option<&[String]>,
) -> std::result::Result<(map::CacheType, u32), String> {
    let slot = memory.u32(crate::map_slots::CURRENT).map_err(|e| e.to_string())?;
    match slot {
        2 => {
            let capacity = memory.u32(MAIN_MENU_ROW + 8).map_err(|e| e.to_string())?;
            Ok((map::CacheType::MainMenu, capacity.min(NATIVE_MAINMENU_FILE_LIMIT)))
        }
        3 => Ok((map::CacheType::Multiplayer, multiplayer_capacity(memory)?)),
        4 | 5 => {
            let capacity = memory.u32(CAMPAIGN_ROW + 8).map_err(|e| e.to_string())?;
            // Editor reload accepts loose files. A registered name alone
            // does not make the editor's replacement a store build.
            let limit = if extended_campaign.is_some_and(|names| converted_name(name.as_bytes(), names)) {
                NATIVE_CAMPAIGN_FILE_LIMIT
            } else {
                RETAIL
            };
            Ok((map::CacheType::Campaign, capacity.min(limit)))
        }
        _ => Err("the active slot is not the main menu, a campaign or a multiplayer map".into()),
    }
}

/// The store's campaign levels and loose maps can be loaded during
/// a session. Reserve enough room for the largest at boot, rounded up to a
/// MiB. A store level's image is built on open, for the sandbox in force,
/// so its size is not known here: with any in the store the slots get the
/// native limit.
fn campaign_slots(installed: &[String], overrides: Option<&Path>) -> (u32, CampaignLimit) {
    let mut large = installed.to_vec();
    let mut size = if installed.is_empty() { RETAIL } else { NATIVE_STORE_CAMPAIGN_FILE_LIMIT };
    // A loose override can use a retail filename and another internal
    // name. It takes precedence over the store in the DVD mount.
    for entry in overrides.and_then(|dir| dir.read_dir().ok()).into_iter().flatten().flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) {
            continue;
        }
        let Ok(meta) = path.metadata() else { continue };
        if !meta.is_file() || meta.len() <= u64::from(RETAIL) {
            continue;
        }
        let file = vfs::HostFile { generation: None, path, offset: 0, len: meta.len() };
        let Some(name) = crate::map_override::header_name(&file) else { continue };
        if file.len > u64::from(NATIVE_CAMPAIGN_FILE_LIMIT) {
            large.retain(|n| !n.eq_ignore_ascii_case(&name));
        }
        if is_campaign_level(name.as_bytes()) {
            size = size.max(capacity(file.len));
        }
    }
    (size, CampaignLimit { installed: installed.to_vec(), large, ceiling: NATIVE_STORE_CAMPAIGN_FILE_LIMIT })
}

/// The campaign row's capacity for slots whose files hold `size`: with
/// slot views on and a store campaign installed, the view's
/// ([`store_campaign_file_limit`]), which no host file holds
/// ([`raised_slots`]); else `size`.
fn campaign_row(size: u32, store: bool, slot_views: bool) -> u32 {
    if slot_views && store { size.max(store_campaign_file_limit(true)) } else { size }
}

/// The slot files of `row` whose capacity `capacity` is past the `held`
/// bytes their host files are preallocated to (docs/runtime/cache-slots.md,
/// "Rows past the host files"); none when it is not.
fn raised_slots(row: Row, held: u32, capacity: u32) -> Vec<vfs::RaisedSlot> {
    if capacity <= held {
        return Vec::new();
    }
    (row.first..=row.last)
        .map(|slot| vfs::RaisedSlot {
            file: format!("cache{slot:03}.map"),
            held: held.into(),
            capacity: capacity.into(),
        })
        .collect()
}

fn capacity(bytes: u64) -> u32 {
    bytes
        .clamp(RETAIL.into(), NATIVE_CAMPAIGN_FILE_LIMIT.into())
        .next_multiple_of(1 << 20) as u32
}

/// Whether the header name `name` is a registered game's converted campaign
/// level (`game_registry::Game::campaign_levels`).
fn is_campaign_level(name: &[u8]) -> bool {
    std::str::from_utf8(name).is_ok_and(|n| game_registry::of_campaign_level(n).is_some())
}

// The header holds the unqualified stem, even when the opened file was
// game-qualified. Loose converted disc levels can also exist without a store.
fn converted_name(name: &[u8], installed: &[String]) -> bool {
    is_campaign_level(name) || installed.iter().any(|n| name.eq_ignore_ascii_case(n.as_bytes()))
}

struct CampaignLimit {
    installed: Vec<String>,
    large: Vec<String>,
    /// The largest store campaign the validator hook accepts:
    /// [`store_campaign_file_limit`] for the boot's slot views.
    ceiling: u32,
}

// At 0x12289b the validator rejects lengths above 520 MiB before its
// per-type call. ESI still names the original header at return. Recheck
// every remaining predicate for this one interval. An unreadable or
// malformed header must keep its original rejection. A registered store
// campaign over the slots' capacity or `ceiling` keeps it too, logged once.
fn store_header_result(memory: &Guest, header: u32, eax: u32, large: &[String], ceiling: u32) -> u32 {
    if eax as u8 != 0 || large.is_empty() {
        return eax;
    }
    let Ok(h) = memory.read::<0x800>(header) else { return eax };
    let size = u32::from_le_bytes(h[8..12].try_into().unwrap());
    if size <= NATIVE_CAMPAIGN_FILE_LIMIT
        || h[..4] != *b"daeh"
        || h[0x7fc..] != *b"toof"
        || h[4..8] != 8u32.to_le_bytes()
        || h[0x140..0x142] != 0u16.to_le_bytes()
    {
        return eax;
    }
    let name = &h[0x198..0x1b8];
    let Some(end) = name.iter().position(|&b| b == 0) else { return eax };
    let name = &name[..end];
    if end == 0 || !large.iter().any(|n| n.as_bytes().eq_ignore_ascii_case(name)) {
        return eax;
    }
    // An unreadable row holds nothing.
    let limit = memory.u32(CAMPAIGN_ROW + 8).map_or(0, |capacity| capacity.min(ceiling));
    if size > limit {
        refused_once(name, size, limit);
        return eax;
    }
    // AL was zero. Keep the guest's remaining register bits intact.
    eax | 1
}

/// Logs, once a level, that the validator keeps its rejection of the
/// registered store campaign `name` of `size` bytes, over `limit`.
fn refused_once(name: &[u8], size: u32, limit: u32) {
    static REFUSED: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(Vec::new());
    let name = name.to_ascii_lowercase();
    let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    if refused.contains(&name) {
        return;
    }
    logging::warn!(
        target: "map_copy",
        "store campaign {}: {size:#x} bytes is over the campaign slots' limit of {limit:#x}; the game refuses to load it (with map-copy.alias the limit is {:#x})",
        String::from_utf8_lossy(&name),
        store_campaign_file_limit(true),
    );
    refused.push(name);
}

/// Every multiplayer map: slot 3 at [`NATIVE_MULTIPLAYER_FILE_LIMIT`]
/// (or [`NATIVE_STORE_MULTIPLAYER_FILE_LIMIT`] when the store holds a
/// multiplayer level, [`multiplayer_slot`]) and the validator's type 1
/// limit read from it. No switch: maps over retail's
/// 80 MiB are built for it (`map::writer::cache_size_limit`).
struct MultiplayerLimit;

/// The validator's return address in `0x122870`: only that call's ESI is a
/// header.
const VALIDATOR_RETURN: u32 = 0x0012_28bd;

/// The validator passes the type in ECX and the header in ESI. Take the
/// capacity from the same word the native allocator and selector use.
fn converted_limit(
    memory: &Guest,
    kind: u32,
    header: u32,
    installed: &[String],
) -> Result<Option<u32>, runtime::GuestFault> {
    if kind != 0 {
        return Ok(None);
    }
    let name = memory.read::<32>(header.wrapping_add(0x198))?;
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    if converted_name(&name[..end], installed) {
        return Ok(Some(memory.u32(CAMPAIGN_ROW + 8)?));
    }
    Ok(None)
}

impl hooks::Feature for CampaignLimit {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "h1-campaign-cache",
            "Stream converted campaign maps from larger cache slots",
        )
        .doc("docs/games/h1/assets/sounds.md")
    }

    fn build(&self, b: &mut Builder) -> std::result::Result<(), BuildError> {
        if !self.large.is_empty() {
            let (large, ceiling) = (self.large.clone(), self.ceiling);
            b.raw().after(
                &guest_layout::points::CACHE_VALIDATE_HEADER,
                "validate registered store campaign header",
                move |c| {
                    c.cpu.eax =
                        store_header_result(&c.ctx.runtime().memory(), c.cpu.esi, c.cpu.eax, &large, ceiling);
                    Ok(())
                },
            );
        }
        let installed = self.installed.clone();
        b.raw().before(
            &guest_layout::points::CACHE_TYPE_LIMIT,
            "converted campaign size",
            move |c| {
                // ESI is the header at 0x1228b8. Only interpret it at that call.
                let limit = {
                    let mem = c.ctx.runtime().memory();
                    if mem.u32(c.cpu.esp)? != VALIDATOR_RETURN {
                        return Ok(Flow::Continue);
                    }
                    converted_limit(&mem, c.cpu.ecx, c.cpu.esi, &installed)?
                };
                if let Some(size) = limit {
                    c.cpu.eax = size;
                    return c.ret(0).map(Flow::Return);
                }
                Ok(Flow::Continue)
            },
        )
        // The two limits answer disjoint map kinds (campaign 0 here,
        // multiplayer 1 there), so either order is right; one is declared
        // so the plan does not refuse the pair.
        .after_feature(MULTIPLAYER_FEATURE);
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// The multiplayer and main menu types' limits: slot 3's and slot 2's
/// capacities, the words the allocator and selector read.
fn multiplayer_limit(memory: &Guest, kind: u32) -> Result<Option<u32>, runtime::GuestFault> {
    let row = match kind {
        1 => MULTIPLAYER_ROW,
        2 => MAIN_MENU_ROW,
        _ => return Ok(None),
    };
    Ok(Some(memory.u32(row + 8)?))
}

/// The multiplayer limit's feature id.
pub const MULTIPLAYER_FEATURE: &str = "multiplayer-cache";

impl hooks::Feature for MultiplayerLimit {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            MULTIPLAYER_FEATURE,
            "Copy multiplayer maps and the main menu up to 200 MiB into larger cache slots",
        )
        .doc("docs/runtime/cache-slots.md")
        .always_on()
    }

    fn build(&self, b: &mut Builder) -> std::result::Result<(), BuildError> {
        b.raw().before(
            &guest_layout::points::CACHE_TYPE_LIMIT,
            "multiplayer size",
            |c| {
                let limit = {
                    let mem = c.ctx.runtime().memory();
                    if mem.u32(c.cpu.esp)? != VALIDATOR_RETURN {
                        return Ok(Flow::Continue);
                    }
                    multiplayer_limit(&mem, c.cpu.ecx)?
                };
                if let Some(size) = limit {
                    c.cpu.eax = size;
                    return c.ret(0).map(Flow::Return);
                }
                Ok(Flow::Continue)
            },
        );
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// The loader maps .rdata one page at a time. Change the capacity word at
/// startup, restoring the page permissions before any guest code runs.
fn resize_slots(memory: &mut Guest, limit: u32) -> Result<()> {
    resize_row(memory, CAMPAIGN, limit)
}

fn resize_row(memory: &mut Guest, row: Row, limit: u32) -> Result<()> {
    let at = row.at + 8;
    ensure!(
        memory.u32(row.at)? == row.first
            && memory.u32(row.at + 4)? == row.last
            && memory.u32(at)? == row.retail,
        "unrecognized cache slot table row at {:#x}",
        row.at
    );
    let page = at & !(PAGE_SIZE - 1);
    let permissions = memory
        .mappings()
        .iter()
        .find(|m| m.virtual_start == page && m.len == PAGE_SIZE)
        .ok_or_else(|| anyhow::anyhow!("cache slot table page is missing"))?
        .permissions;
    memory.protect(page, Permissions::RW)?;
    let written = memory.set_u32(at, limit);
    memory.protect(page, permissions)?;
    Ok(written?)
}

/// Slot 3's capacity: [`NATIVE_MULTIPLAYER_FILE_LIMIT`], grown to
/// [`NATIVE_STORE_MULTIPLAYER_FILE_LIMIT`] only when a store multiplayer
/// level is installed (its image is built on open, so its size is not known
/// here, as for [`campaign_slots`]).
fn multiplayer_slot(store_multiplayer: bool) -> u32 {
    if store_multiplayer {
        NATIVE_STORE_MULTIPLAYER_FILE_LIMIT
    } else {
        NATIVE_MULTIPLAYER_FILE_LIMIT
    }
}

/// Sizes the slot rows and N:'s partitions. `slot_views` says the copy
/// machine binds slots as views of their sources and `cfg`'s VFS answers
/// [`vfs::Config::raised_slots`] (`map_copy_direct::alias_enabled`; the
/// boot's VFS does): a store campaign's row is then
/// [`store_campaign_file_limit`]`(true)` while slots 4 and 5 keep their host
/// files at the size they have without it (docs/runtime/cache-slots.md,
/// "Rows past the host files").
pub fn configure(
    features: &mut hooks::Registry,
    rt: &runtime::Runtime,
    cfg: &mut vfs::Config,
    store_campaign: &[String],
    store_multiplayer: bool,
    overrides: Option<&Path>,
    slot_views: bool,
) -> Result<()> {
    let (mut multiplayer, mut menu) = (MULTIPLAYER.retail, MAIN_MENU.retail);
    if features.add(&MultiplayerLimit).map_err(anyhow::Error::msg)? {
        multiplayer = multiplayer_slot(store_multiplayer);
        resize_row(&mut rt.memory(), MULTIPLAYER, multiplayer)?;
        resize_row(&mut rt.memory(), MAIN_MENU, NATIVE_MAINMENU_FILE_LIMIT)?;
        menu = NATIVE_MAINMENU_FILE_LIMIT;
    }
    let mut campaign = RETAIL;
    let (size, mut limits) = campaign_slots(store_campaign, overrides);
    let row = campaign_row(size, !store_campaign.is_empty(), slot_views);
    limits.ceiling = store_campaign_file_limit(slot_views);
    cfg.raised_slots.clear();
    if row > RETAIL && features.add(&limits).map_err(anyhow::Error::msg)? {
        resize_slots(&mut rt.memory(), row)?;
        // The host files hold `size`; a view answers the rest.
        campaign = size;
        cfg.raised_slots = raised_slots(CAMPAIGN, size, row);
    }
    // XAPI may choose any utility partition for N:.
    cfg.extra_cache_bytes = extra_cache_bytes(campaign, multiplayer, menu);
    // A slot bound in an earlier process comes back only at its row's
    // capacity now (docs/runtime/cache-slots-host-copy.md, "Bound slots
    // across launches").
    cfg.bindable_slots = if slot_views { bindable_slots(&rt.memory()) } else { Vec::new() };
    Ok(())
}

/// Every slot of the slot table's rows (`0x448f98`, {first, last,
/// capacity}) as its file name and the row's capacity, as the boot left
/// them: the capacities `map_copy_direct::slot_capacity` binds views at.
fn bindable_slots(memory: &Guest) -> Vec<(String, u64)> {
    let mut slots = Vec::new();
    for row in 0..5 {
        let at = MAIN_MENU_ROW + 12 * row;
        let (Ok(first), Ok(last), Ok(capacity)) = (memory.u32(at), memory.u32(at + 4), memory.u32(at + 8)) else {
            continue;
        };
        for slot in first..=last.min(5) {
            slots.push((format!("cache{slot:03}.map"), u64::from(capacity)));
        }
    }
    slots.sort();
    slots
}

/// What each utility partition gains for N:'s slots past retail's: slot 2's
/// and slot 3's growth and both campaign slots', each at what its host file
/// holds (a raised row's capacity past that takes no partition space).
fn extra_cache_bytes(campaign: u32, multiplayer: u32, menu: u32) -> u32 {
    2 * (campaign - CAMPAIGN.retail) + (multiplayer - MULTIPLAYER.retail) + (menu - MAIN_MENU.retail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn converted_cache_capacity_matches_whole_mib_within_native_bounds() {
        crate::register_games();
        assert_eq!(capacity(0), RETAIL);
        assert_eq!(capacity(u64::from(RETAIL) + 1), RETAIL + (1 << 20));
        assert_eq!(capacity(u64::MAX), NATIVE_CAMPAIGN_FILE_LIMIT);
        assert!(is_campaign_level(b"A30"));
        assert!(!is_campaign_level(b"a30_extra"));
        assert!(!is_campaign_level(b"05a_deltaapproach"));
    }

    #[test]
    fn multiplayer_capacity_follows_the_slot_without_exceeding_the_validator() {
        assert!(multiplayer_capacity(&Guest::new()).is_err());
        assert_eq!(multiplayer_capacity(&retail_table()).unwrap(), RETAIL_MULTIPLAYER_FILE_LIMIT);
        for size in [multiplayer_slot(false), multiplayer_slot(true), u32::MAX] {
            let mut m = retail_table();
            resize_row(&mut m, MULTIPLAYER, size).unwrap();
            assert_eq!(multiplayer_capacity(&m).unwrap(), size.min(NATIVE_STORE_MULTIPLAYER_FILE_LIMIT));
        }
    }

    #[test]
    fn slot_3_grows_only_for_an_installed_store_multiplayer_level() {
        assert_eq!(multiplayer_slot(false), NATIVE_MULTIPLAYER_FILE_LIMIT);
        assert_eq!(multiplayer_slot(true), NATIVE_STORE_MULTIPLAYER_FILE_LIMIT);
        assert!(multiplayer_slot(true) > multiplayer_slot(false));
        // The validator's absolute bound.
        assert!(multiplayer_slot(true) <= 0x2080_0000);
        // The validator answers the slot's word.
        let mut m = retail_table();
        resize_row(&mut m, MULTIPLAYER, multiplayer_slot(true)).unwrap();
        assert_eq!(multiplayer_limit(&m, 1).unwrap(), Some(NATIVE_STORE_MULTIPLAYER_FILE_LIMIT));
        // Its disk cost is the slot's growth, on every partition.
        let (store, plain) = (multiplayer_slot(true), multiplayer_slot(false));
        assert_eq!(
            extra_cache_bytes(RETAIL, store, NATIVE_MAINMENU_FILE_LIMIT)
                - extra_cache_bytes(RETAIL, plain, NATIVE_MAINMENU_FILE_LIMIT),
            store - plain
        );
    }

    #[test]
    fn size_covers_store_levels_and_the_internal_name_of_a_loose_map() {
        crate::register_games();
        use std::io::{Seek, SeekFrom, Write};
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let path = std::env::temp_dir().join(format!("h2-campaign-slot-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let dir = Temp(path);
        std::fs::create_dir(dir.0.join("loose")).unwrap();
        let write = |path: PathBuf, name: &str, size: u32| {
            let mut f = std::fs::File::create_new(path).unwrap();
            f.set_len(size.into()).unwrap();
            f.seek(SeekFrom::Start(0x198)).unwrap();
            f.write_all(name.as_bytes()).unwrap();
        };
        assert_eq!(campaign_slots(&[], None).0, RETAIL);
        let installed = ["050_floodvoi".to_owned(), "A10".to_owned()];
        assert_eq!(campaign_slots(&installed, None).0, NATIVE_STORE_CAMPAIGN_FILE_LIMIT);
        let loose = dir.0.join("loose");
        write(
            loose.join("large.map"),
            "05a_deltaapproach",
            NATIVE_CAMPAIGN_FILE_LIMIT,
        );
        write(loose.join("override.MAP"), "a10", RETAIL + (3 << 20));
        assert_eq!(campaign_slots(&[], Some(&loose)).0, RETAIL + (3 << 20));
        write(loose.join("oversize.map"), "a10", NATIVE_STORE_CAMPAIGN_FILE_LIMIT);
        assert_eq!(campaign_slots(&[], Some(&loose)).0, NATIVE_CAMPAIGN_FILE_LIMIT);
        let (size, limits) = campaign_slots(&installed, Some(&loose));
        assert_eq!(size, NATIVE_STORE_CAMPAIGN_FILE_LIMIT);
        assert_eq!(limits.large, ["050_floodvoi"]);
        assert_eq!(limits.installed, installed);
    }

    #[test]
    fn reload_uses_the_active_slot_and_its_installed_header_validator() {
        crate::register_games();
        let mut m = Guest::new();
        for at in [crate::map_slots::CURRENT, CAMPAIGN_ROW] {
            m.map_zeroed(at & !(PAGE_SIZE - 1), PAGE_SIZE, Permissions::RW).unwrap();
        }
        m.set_u32(CAMPAIGN_ROW + 8, RETAIL + (1 << 20)).unwrap();
        m.set_u32(MULTIPLAYER_ROW + 8, RETAIL_MULTIPLAYER_FILE_LIMIT).unwrap();
        m.set_u32(crate::map_slots::CURRENT, 3).unwrap();
        assert_eq!(
            reload_limits(&m, "a30", Some(&[])).unwrap(),
            (map::CacheType::Multiplayer, RETAIL_MULTIPLAYER_FILE_LIMIT)
        );
        // Slot 3 at the boot's capacity: any multiplayer map, any name.
        m.set_u32(MULTIPLAYER_ROW + 8, NATIVE_MULTIPLAYER_FILE_LIMIT).unwrap();
        for (name, extended) in [("sidewinder", false), ("zanzibar", true)] {
            assert_eq!(
                reload_limits(&m, name, extended.then_some(&[])).unwrap(),
                (map::CacheType::Multiplayer, NATIVE_MULTIPLAYER_FILE_LIMIT)
            );
        }
        m.set_u32(crate::map_slots::CURRENT, 4).unwrap();
        assert_eq!(
            reload_limits(&m, "a30", Some(&[])).unwrap(),
            (map::CacheType::Campaign, RETAIL + (1 << 20))
        );
        assert_eq!(reload_limits(&m, "a30", None).unwrap().1, RETAIL);
        assert_eq!(reload_limits(&m, "other", Some(&[])).unwrap().1, RETAIL);
        m.set_u32(CAMPAIGN_ROW + 8, NATIVE_STORE_CAMPAIGN_FILE_LIMIT).unwrap();
        let installed = ["050_floodvoi".to_owned()];
        for slot in [4, 5] {
            m.set_u32(crate::map_slots::CURRENT, slot).unwrap();
            assert_eq!(
                reload_limits(&m, "050_floodvoi", Some(&installed)).unwrap().1,
                NATIVE_CAMPAIGN_FILE_LIMIT
            );
            assert_eq!(reload_limits(&m, "a10", Some(&installed)).unwrap().1, NATIVE_CAMPAIGN_FILE_LIMIT);
            assert_eq!(reload_limits(&m, "other", Some(&installed)).unwrap().1, RETAIL);
        }
        m.set_u32(crate::map_slots::CURRENT, 0).unwrap();
        assert!(reload_limits(&m, "a30", Some(&[])).is_err());
    }

    #[test]
    fn only_a_registered_store_campaign_can_exceed_the_retail_header_ceiling() {
        crate::register_games();
        const HEADER: u32 = 0x1000;
        const REJECTED: u32 = 0xfeed_ab00;
        const OK: u32 = REJECTED | 1;
        let limit = NATIVE_STORE_CAMPAIGN_FILE_LIMIT;
        let old = NATIVE_CAMPAIGN_FILE_LIMIT;
        let installed = ["050_floodvoi".to_owned()];
        let mut m = retail_table();
        m.map_zeroed(HEADER, PAGE_SIZE, Permissions::RW).unwrap();
        m.write(HEADER, *b"daeh").unwrap();
        m.write(HEADER + 0x7fc, *b"toof").unwrap();
        m.set_u32(HEADER + 4, 8).unwrap();
        m.set_u32(HEADER + 8, limit).unwrap();
        m.write(HEADER + 0x198, *b"050_FLOODVOI\0").unwrap();
        let result = |m: &Guest| store_header_result(m, HEADER, REJECTED, &installed, limit);
        assert_eq!(result(&m), REJECTED, "unresized slot");
        resize_slots(&mut m, limit).unwrap();
        assert_eq!(result(&m), OK);
        assert_eq!(store_header_result(&m, HEADER, REJECTED, &[], limit), REJECTED);
        assert_eq!(store_header_result(&m, 0, REJECTED, &installed, limit), REJECTED);
        assert_eq!(store_header_result(&m, HEADER, 0x1234_5678, &installed, limit), 0x1234_5678);
        for (size, expected) in [
            (0, REJECTED), (old, REJECTED), (old + 1, OK), (limit, OK),
            (limit + 1, REJECTED), (1 << 30, REJECTED), (u32::MAX, REJECTED),
        ] {
            m.set_u32(HEADER + 8, size).unwrap();
            assert_eq!(result(&m), expected, "{size:#x}");
        }
        m.set_u32(HEADER + 8, limit).unwrap();
        for kind in [1, 2, 3, 4, 5, u16::MAX] {
            m.set_u16(HEADER + 0x140, kind).unwrap();
            assert_eq!(result(&m), REJECTED, "type {kind}");
        }
        m.set_u16(HEADER + 0x140, 0).unwrap();
        for offset in [0, 4, 0x7fc] {
            let original = m.u32(HEADER + offset).unwrap();
            m.set_u32(HEADER + offset, original ^ 1).unwrap();
            assert_eq!(result(&m), REJECTED, "header {offset:#x}");
            m.set_u32(HEADER + offset, original).unwrap();
        }
        m.write(HEADER + 0x198, *b"050_floodvoix\0").unwrap();
        assert_eq!(result(&m), REJECTED);
        m.write(HEADER + 0x198, *b"a10\0").unwrap();
        assert_eq!(result(&m), REJECTED, "loose campaign");
        m.write(HEADER + 0x198, [b'x'; 32]).unwrap();
        let name = ["x".repeat(32)];
        assert_eq!(store_header_result(&m, HEADER, REJECTED, &name, limit), REJECTED);
        m.set_u8(HEADER + 0x198 + 31, 0).unwrap();
        assert_eq!(store_header_result(&m, HEADER, REJECTED, &["x".repeat(31)], limit), OK);
        m.set_u8(HEADER + 0x198, 0).unwrap();
        assert_eq!(store_header_result(&m, HEADER, REJECTED, &[String::new()], limit), REJECTED);
    }

    #[test]
    fn both_slots_get_the_new_capacity_and_the_table_stays_read_only() {
        crate::register_games();
        let mut m = Guest::new();
        let page = CAMPAIGN_ROW & !(PAGE_SIZE - 1);
        m.map_zeroed(page, PAGE_SIZE, Permissions::RW).unwrap();
        for (i, value) in [4, 5, RETAIL].into_iter().enumerate() {
            m.set_u32(CAMPAIGN_ROW + 4 * i as u32, value).unwrap();
        }
        m.protect(page, Permissions::READ).unwrap();
        resize_slots(&mut m, NATIVE_CAMPAIGN_FILE_LIMIT).unwrap();
        assert_eq!(m.u32(CAMPAIGN_ROW + 8).unwrap(), NATIVE_CAMPAIGN_FILE_LIMIT);
        assert!(m.set_u32(CAMPAIGN_ROW + 8, 0).is_err());

        let header = 0x1000;
        m.map_zeroed(header, PAGE_SIZE, Permissions::RW).unwrap();
        m.write(header + 0x198, *b"a30\0").unwrap();
        assert_eq!(
            converted_limit(&m, 0, header, &[]).unwrap(),
            Some(NATIVE_CAMPAIGN_FILE_LIMIT)
        );
        assert_eq!(converted_limit(&m, 1, header, &[]).unwrap(), None);
        let installed = [String::from("010_jungle"), String::from("01b_spacestation")];
        m.write(header + 0x198, *b"010_JUNGLE\0").unwrap();
        assert_eq!(converted_limit(&m, 0, header, &installed).unwrap(), Some(NATIVE_CAMPAIGN_FILE_LIMIT));
        assert_eq!(converted_limit(&m, 0, header, &[]).unwrap(), None);
        assert_eq!(converted_limit(&m, 1, header, &installed).unwrap(), None);
        m.write(header + 0x198, *b"01B_SPACESTATION\0").unwrap();
        assert_eq!(converted_limit(&m, 0, header, &installed).unwrap(), Some(NATIVE_CAMPAIGN_FILE_LIMIT));
        assert_eq!(converted_limit(&m, 0, header, &[]).unwrap(), None);
        assert_eq!(converted_limit(&m, 1, header, &installed).unwrap(), None);
        m.write(header + 0x198, *b"05a_").unwrap();
        assert_eq!(converted_limit(&m, 0, header, &[]).unwrap(), None);
    }

    /// The retail table's rows, at their addresses, in a read-only page.
    fn retail_table() -> Guest {
        let mut m = Guest::new();
        let page = CAMPAIGN_ROW & !(PAGE_SIZE - 1);
        m.map_zeroed(page, PAGE_SIZE, Permissions::RW).unwrap();
        let rows: [[u32; 3]; 5] = [
            [2, 2, 0x0500_0000],
            [0, 0, 0x0b40_0000],
            [1, 1, 0x2080_0000],
            [3, 3, 0x0500_0000],
            [4, 5, RETAIL],
        ];
        for (i, row) in rows.iter().enumerate() {
            for (k, v) in row.iter().enumerate() {
                m.set_u32(0x0044_8f98 + 12 * i as u32 + 4 * k as u32, *v).unwrap();
            }
        }
        m.protect(page, Permissions::READ).unwrap();
        m
    }

    #[test]
    fn slot_three_gets_the_native_multiplayer_capacity_and_the_validator_reads_it() {
        let mut m = retail_table();
        assert_eq!(m.u32(MULTIPLAYER_ROW + 8).unwrap(), RETAIL_MULTIPLAYER_FILE_LIMIT);
        resize_row(&mut m, MULTIPLAYER, NATIVE_MULTIPLAYER_FILE_LIMIT).unwrap();
        assert_eq!(m.u32(MULTIPLAYER_ROW + 8).unwrap(), NATIVE_MULTIPLAYER_FILE_LIMIT);
        assert!(m.set_u32(MULTIPLAYER_ROW + 8, 0).is_err(), "the table stays read-only");
        // The other rows are retail's until resized: main menu, shared, campaign.
        assert_eq!(m.u32(MAIN_MENU_ROW + 8).unwrap(), 0x0500_0000);
        assert_eq!(m.u32(0x0044_8fa4 + 8).unwrap(), 0x0b40_0000);
        assert_eq!(m.u32(CAMPAIGN_ROW + 8).unwrap(), RETAIL);
        resize_row(&mut m, MAIN_MENU, NATIVE_MAINMENU_FILE_LIMIT).unwrap();
        assert_eq!(m.u32(MAIN_MENU_ROW + 8).unwrap(), NATIVE_MAINMENU_FILE_LIMIT);
        // Types 1 and 2 read their rows; campaign (0) and the rest are left to retail.
        assert_eq!(multiplayer_limit(&m, 1).unwrap(), Some(NATIVE_MULTIPLAYER_FILE_LIMIT));
        assert_eq!(multiplayer_limit(&m, 2).unwrap(), Some(NATIVE_MAINMENU_FILE_LIMIT));
        for kind in [0, 3, 4] {
            assert_eq!(multiplayer_limit(&m, kind).unwrap(), None);
        }
        // A row already resized, or another row's numbers, is refused.
        assert!(resize_row(&mut m, MULTIPLAYER, NATIVE_MULTIPLAYER_FILE_LIMIT).is_err());
        let wrong = Row { at: MULTIPLAYER_ROW - 12, ..MULTIPLAYER };
        assert!(resize_row(&mut retail_table(), wrong, NATIVE_MULTIPLAYER_FILE_LIMIT).is_err());
        // Both rows resized side by side.
        let mut m = retail_table();
        resize_row(&mut m, MULTIPLAYER, NATIVE_MULTIPLAYER_FILE_LIMIT).unwrap();
        resize_slots(&mut m, NATIVE_CAMPAIGN_FILE_LIMIT).unwrap();
        assert_eq!(m.u32(MULTIPLAYER_ROW + 8).unwrap(), NATIVE_MULTIPLAYER_FILE_LIMIT);
        assert_eq!(m.u32(CAMPAIGN_ROW + 8).unwrap(), NATIVE_CAMPAIGN_FILE_LIMIT);
    }

    #[test]
    fn the_utility_partitions_hold_every_slot_at_its_largest() {
        // Retail's utility partition (vfs::Vfs::with_storage).
        const PARTITION: u64 = 750 << 20;
        // N: holds slots 2 to 5 (main menu, multiplayer, both campaigns).
        let n = |campaign: u32, multiplayer: u32, menu: u32| {
            u64::from(menu) + u64::from(multiplayer) + 2 * u64::from(campaign)
        };
        // Z: holds slots 0 and 1, which keep retail's capacities.
        let z = u64::from(0x0b40_0000u32) + u64::from(0x2080_0000u32);
        assert!(z <= PARTITION, "Z: holds shared and single-player shared");
        let r = RETAIL_MULTIPLAYER_FILE_LIMIT;
        assert_eq!(extra_cache_bytes(RETAIL, r, r), 0);
        for campaign in [RETAIL, RETAIL + (3 << 20), NATIVE_CAMPAIGN_FILE_LIMIT, NATIVE_STORE_CAMPAIGN_FILE_LIMIT] {
            for (multiplayer, menu) in [
                (r, r),
                (NATIVE_MULTIPLAYER_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT),
                (NATIVE_STORE_MULTIPLAYER_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT),
            ] {
                let extra = extra_cache_bytes(campaign, multiplayer, menu);
                assert!(
                    n(campaign, multiplayer, menu) <= PARTITION + u64::from(extra),
                    "N: at campaign {campaign:#x}, multiplayer {multiplayer:#x}, menu {menu:#x}"
                );
                assert!(PARTITION + u64::from(extra) <= i32::MAX as u64);
                // Retail's spare room on N: is kept.
                assert_eq!(
                    PARTITION + u64::from(extra) - n(campaign, multiplayer, menu),
                    PARTITION - n(RETAIL, r, r)
                );
            }
        }
        assert_eq!(extra_cache_bytes(RETAIL, NATIVE_MULTIPLAYER_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT), 240 << 20);
    }

    /// With slot views a store campaign's row is the view's 1,000 MiB, the
    /// validator answers and accepts up to it, and slots 4 and 5 keep their
    /// host files at 640 MiB: N: grows by nothing for the raise.
    #[test]
    fn slot_views_raise_the_campaign_row_past_the_host_files() {
        let view = map::writer::VIEW_STORE_CAMPAIGN_FILE_LIMIT;
        let held = NATIVE_STORE_CAMPAIGN_FILE_LIMIT;
        // The row: raised only for a store campaign with views on.
        assert_eq!(campaign_row(held, true, true), view);
        assert_eq!(campaign_row(held, true, false), held);
        assert_eq!(campaign_row(RETAIL, false, true), RETAIL);
        assert_eq!(campaign_row(RETAIL + (3 << 20), false, true), RETAIL + (3 << 20));
        // The raised files: both campaign slots, held at the size they
        // have without the raise; none when the row is not past it.
        let raised = raised_slots(CAMPAIGN, held, view);
        assert_eq!(
            raised.iter().map(|r| (r.file.as_str(), r.held, r.capacity)).collect::<Vec<_>>(),
            [("cache004.map", u64::from(held), u64::from(view)), ("cache005.map", u64::from(held), u64::from(view))]
        );
        assert!(raised_slots(CAMPAIGN, held, held).is_empty());
        // N:'s growth is the host files', not the row's.
        let r = RETAIL_MULTIPLAYER_FILE_LIMIT;
        assert_eq!(extra_cache_bytes(held, r, r), 2 * (held - RETAIL));

        // The campaign row at `row` and a registered store campaign's
        // header of `size` bytes.
        const HEADER: u32 = 0x1000;
        const REJECTED: u32 = 0xfeed_ab00;
        let installed = ["050_floodvoi".to_owned()];
        let guest = |row: u32, size: u32| {
            let mut m = retail_table();
            resize_slots(&mut m, row).unwrap();
            m.map_zeroed(HEADER, PAGE_SIZE, Permissions::RW).unwrap();
            m.write(HEADER, *b"daeh").unwrap();
            m.write(HEADER + 0x7fc, *b"toof").unwrap();
            m.set_u32(HEADER + 4, 8).unwrap();
            m.set_u32(HEADER + 8, size).unwrap();
            m.write(HEADER + 0x198, *b"050_floodvoi\0").unwrap();
            m
        };
        let result = |row: u32, size: u32, ceiling: u32| {
            store_header_result(&guest(row, size), HEADER, REJECTED, &installed, ceiling)
        };
        // The row raised; the validator's type 0 answer is the row's word.
        let m = guest(view, view);
        assert_eq!(m.u32(CAMPAIGN_ROW + 8).unwrap(), view);
        assert_eq!(converted_limit(&m, 0, HEADER, &installed).unwrap(), Some(view));
        // A 1,000 MiB store level passes with views, one byte more does not;
        // without views (a 640 MiB ceiling) it is refused.
        let views = store_campaign_file_limit(true);
        assert_eq!(result(view, view, views), REJECTED | 1);
        assert_eq!(result(view, held + 1, views), REJECTED | 1);
        assert_eq!(result(view, view + 1, views), REJECTED);
        assert_eq!(result(view, view, store_campaign_file_limit(false)), REJECTED);
        // A row left at 640 MiB refuses it whatever the ceiling.
        assert_eq!(result(held, view, views), REJECTED);
        assert_eq!(result(held, held, views), REJECTED | 1);

        // The slots a persisted binding may come back to, at their rows'
        // capacities as the boot left them.
        let mut m = retail_table();
        resize_slots(&mut m, view).unwrap();
        let slots = bindable_slots(&m);
        let capacity = |name: &str| slots.iter().find(|(n, _)| n == name).map(|(_, c)| *c);
        assert_eq!(slots.len(), 6);
        assert_eq!(capacity("cache004.map"), Some(u64::from(view)));
        assert_eq!(capacity("cache005.map"), Some(u64::from(view)));
        assert_eq!(capacity("cache003.map"), Some(u64::from(RETAIL_MULTIPLAYER_FILE_LIMIT)));
        assert_eq!(capacity("cache000.map"), Some(0x0b40_0000));
    }

    #[test]
    #[ignore = "reads the owner's Halo 2 disc ($H2_DISC)"]
    fn retail_slot_table_covers_both_campaign_slots() {
        let path = std::env::var_os("H2_DISC").expect("set H2_DISC");
        let file = crate::read_xbe(Path::new(&path)).unwrap();
        let xbe = xbe::Xbe::parse(&file).unwrap();
        // Absolute cmp edx, imm32 precedes the validator's type-limit call.
        assert_eq!(xbe.read_u32(0x0012_289d).unwrap(), NATIVE_CAMPAIGN_FILE_LIMIT);
        assert_eq!(xbe.read_u32(VALIDATOR_RETURN - 4).unwrap() + VALIDATOR_RETURN, 0x0021_4ed0);
        assert_eq!(xbe.read_u32(CAMPAIGN_ROW).unwrap(), 4);
        assert_eq!(xbe.read_u32(CAMPAIGN_ROW + 4).unwrap(), 5);
        assert_eq!(xbe.read_u32(CAMPAIGN_ROW + 8).unwrap(), RETAIL);
        assert_eq!(xbe.read_u32(MULTIPLAYER_ROW).unwrap(), 3);
        assert_eq!(xbe.read_u32(MULTIPLAYER_ROW + 4).unwrap(), 3);
        assert_eq!(
            xbe.read_u32(MULTIPLAYER_ROW + 8).unwrap(),
            RETAIL_MULTIPLAYER_FILE_LIMIT
        );

        let loaded = runtime::load_xbe_with(&file, &runtime::loader::LoadOptions::halo2()).unwrap();
        let mut mem = loaded.runtime.memory();
        resize_slots(&mut mem, NATIVE_CAMPAIGN_FILE_LIMIT).unwrap();
        assert_eq!(
            mem.u32(CAMPAIGN_ROW + 8).unwrap(),
            NATIVE_CAMPAIGN_FILE_LIMIT
        );
        assert!(mem.set_u32(CAMPAIGN_ROW + 8, RETAIL).is_err());
        resize_row(&mut mem, MULTIPLAYER, NATIVE_MULTIPLAYER_FILE_LIMIT).unwrap();
        assert_eq!(
            mem.u32(MULTIPLAYER_ROW + 8).unwrap(),
            NATIVE_MULTIPLAYER_FILE_LIMIT
        );
    }
}
