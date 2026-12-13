//! The cache slots of maps larger than retail's: converted campaign levels
//! in slots 4 and 5, and every multiplayer map in slot 3.
//! Local raw sound chunks are streamed from the campaign's normal cache file.
//! Retail has two independent limits. The header validator calls 0x214ed0
//! for the per-type limit. Slot initialization at 0x2139d4 and slot selection
//! at 0x214bd0 (and 0x214c90, 0x214cc0) read {first slot, last slot,
//! capacity} rows from 0x448f98: main menu, shared, single-player shared,
//! multiplayer, campaign. See docs/runtime/cache-slots.md.

use std::path::Path;

use anyhow::{Result, ensure};
use hooks::{BuildError, Builder, Flow, Manifest};
use map::writer::{
    NATIVE_CAMPAIGN_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT, NATIVE_MULTIPLAYER_FILE_LIMIT,
    NATIVE_STORE_MULTIPLAYER_FILE_LIMIT, RETAIL_MULTIPLAYER_FILE_LIMIT,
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
        3 => {
            let capacity = memory.u32(MULTIPLAYER_ROW + 8).map_err(|e| e.to_string())?;
            Ok((map::CacheType::Multiplayer, capacity.min(NATIVE_STORE_MULTIPLAYER_FILE_LIMIT)))
        }
        4 | 5 => {
            let capacity = memory.u32(CAMPAIGN_ROW + 8).map_err(|e| e.to_string())?;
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
fn slot_size(store_campaign: bool, overrides: Option<&Path>) -> u32 {
    let installed = store_campaign.then_some(u64::from(NATIVE_CAMPAIGN_FILE_LIMIT));
    // A loose map can have a retail filename and a converted header name.
    let loose = overrides
        .and_then(|dir| dir.read_dir().ok())
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")));
    let loose_sizes = loose
        .filter_map(|path| {
            let meta = path.metadata().ok()?;
            if !meta.is_file() || meta.len() <= u64::from(RETAIL) {
                return None;
            }
            let file = vfs::HostFile {
                generation: None,
                path,
                offset: 0,
                len: meta.len(),
            };
            let name = crate::map_override::header_name(&file)?;
            is_h1_level(name.as_bytes()).then_some(file.len)
        });
    capacity(installed.into_iter().chain(loose_sizes).max().unwrap_or(0))
}

fn capacity(bytes: u64) -> u32 {
    bytes
        .clamp(RETAIL.into(), NATIVE_CAMPAIGN_FILE_LIMIT.into())
        .next_multiple_of(1 << 20) as u32
}

fn is_h1_level(name: &[u8]) -> bool {
    crate::health::HALO1_LEVELS
        .iter()
        .any(|n| n.as_bytes().eq_ignore_ascii_case(name))
}

// The header holds the unqualified stem, even when the opened file was
// game-qualified. Loose converted disc levels can also exist without a store.
fn converted_name(name: &[u8], installed: &[String]) -> bool {
    is_h1_level(name) || installed.iter().any(|n| name.eq_ignore_ascii_case(n.as_bytes()))
}

struct CampaignLimit(Vec<String>);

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
        let installed = self.0.clone();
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
/// here, as for [`slot_size`]).
fn multiplayer_slot(store_multiplayer: bool) -> u32 {
    if store_multiplayer {
        NATIVE_STORE_MULTIPLAYER_FILE_LIMIT
    } else {
        NATIVE_MULTIPLAYER_FILE_LIMIT
    }
}

pub fn configure(
    features: &mut hooks::Registry,
    rt: &runtime::Runtime,
    cfg: &mut vfs::Config,
    store_campaign: &[String],
    store_multiplayer: bool,
    overrides: Option<&Path>,
) -> Result<()> {
    let (mut multiplayer, mut menu) = (MULTIPLAYER.retail, MAIN_MENU.retail);
    if features.add(&MultiplayerLimit).map_err(anyhow::Error::msg)? {
        multiplayer = multiplayer_slot(store_multiplayer);
        resize_row(&mut rt.memory(), MULTIPLAYER, multiplayer)?;
        resize_row(&mut rt.memory(), MAIN_MENU, NATIVE_MAINMENU_FILE_LIMIT)?;
        menu = NATIVE_MAINMENU_FILE_LIMIT;
    }
    let mut campaign = RETAIL;
    let size = slot_size(!store_campaign.is_empty(), overrides);
    if size > RETAIL && features.add(&CampaignLimit(store_campaign.to_vec())).map_err(anyhow::Error::msg)? {
        resize_slots(&mut rt.memory(), size)?;
        campaign = size;
    }
    // XAPI may choose any utility partition for N:.
    cfg.extra_cache_bytes = extra_cache_bytes(campaign, multiplayer, menu);
    Ok(())
}

/// What each utility partition gains for N:'s slots past retail's: slot 2's
/// and slot 3's growth and both campaign slots'.
fn extra_cache_bytes(campaign: u32, multiplayer: u32, menu: u32) -> u32 {
    2 * (campaign - CAMPAIGN.retail) + (multiplayer - MULTIPLAYER.retail) + (menu - MAIN_MENU.retail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn converted_cache_capacity_matches_whole_mib_within_native_bounds() {
        assert_eq!(capacity(0), RETAIL);
        assert_eq!(capacity(u64::from(RETAIL) + 1), RETAIL + (1 << 20));
        assert_eq!(capacity(u64::MAX), NATIVE_CAMPAIGN_FILE_LIMIT);
        assert!(is_h1_level(b"A30"));
        assert!(!is_h1_level(b"a30_extra"));
        assert!(!is_h1_level(b"05a_deltaapproach"));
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
        assert_eq!(slot_size(false, None), RETAIL);
        assert_eq!(slot_size(true, None), NATIVE_CAMPAIGN_FILE_LIMIT);
        let loose = dir.0.join("loose");
        write(
            loose.join("large.map"),
            "05a_deltaapproach",
            NATIVE_CAMPAIGN_FILE_LIMIT,
        );
        write(loose.join("override.MAP"), "a10", RETAIL + (3 << 20));
        assert_eq!(slot_size(false, Some(&loose)), RETAIL + (3 << 20));
    }

    #[test]
    fn reload_uses_the_active_slot_and_its_installed_header_validator() {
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
        m.set_u32(crate::map_slots::CURRENT, 0).unwrap();
        assert!(reload_limits(&m, "a30", Some(&[])).is_err());
    }

    #[test]
    fn both_slots_get_the_new_capacity_and_the_table_stays_read_only() {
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
        for campaign in [RETAIL, RETAIL + (3 << 20), NATIVE_CAMPAIGN_FILE_LIMIT] {
            for (multiplayer, menu) in [(r, r), (NATIVE_MULTIPLAYER_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT)] {
                let extra = extra_cache_bytes(campaign, multiplayer, menu);
                assert!(
                    n(campaign, multiplayer, menu) <= PARTITION + u64::from(extra),
                    "N: at campaign {campaign:#x}, multiplayer {multiplayer:#x}, menu {menu:#x}"
                );
                // Retail's spare room on N: is kept.
                assert_eq!(
                    PARTITION + u64::from(extra) - n(campaign, multiplayer, menu),
                    PARTITION - n(RETAIL, r, r)
                );
            }
        }
        assert_eq!(extra_cache_bytes(RETAIL, NATIVE_MULTIPLAYER_FILE_LIMIT, NATIVE_MAINMENU_FILE_LIMIT), 240 << 20);
    }

    #[test]
    #[ignore = "reads the owner's Halo 2 disc ($H2_DISC)"]
    fn retail_slot_table_covers_both_campaign_slots() {
        let path = std::env::var_os("H2_DISC").expect("set H2_DISC");
        let file = crate::read_xbe(Path::new(&path)).unwrap();
        let xbe = xbe::Xbe::parse(&file).unwrap();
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
