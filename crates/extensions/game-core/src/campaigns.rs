//! More than one campaign in the menus (docs/games/h1-runtime/campaign-picker.md).
//!
//! 1.0's campaign data is already keyed by a campaign id, but its menus use
//! campaign 1 only: the level select's list is built for campaign 1
//! (`0x19c190` calls `0x19c6d0(list, 1)`), and every writer of the menu's
//! campaign selection (`0x54e7c0`) writes 1. Profiles keep map ids, not
//! campaign ids. So the data path is ours and small, and a few hooks
//! carry the campaign through:
//!
//! - **Lists.** Each installed campaign's levels go into the globals tag's
//!   two level lists ([`extend`]): first into the lists' own free slots,
//!   then, when they run out, into copies of the lists in our memory. Done
//!   the first time a reader runs after a map load (the lists live in the
//!   loaded map's tag memory).
//! - **Which campaign the level select shows.** Our picker screen sets it
//!   ([`Selection`]); the list build gets that id in place of its 1, and
//!   the level select's constructor leaves it in `0x54e7c0`.
//! - **Starting a level.** The menu's start (`0x23643f`) looks the level up
//!   by `(0x54e7c0, 0x54e7c4)`; before it runs, `0x54e7c0` is set to the
//!   campaign the selected map id belongs to.
//! - **Progress.** A profile's progress is the highest map id finished per
//!   difficulty, compared across campaigns, so another campaign's ids (all
//!   above Halo 2's) would unlock all of Halo 2. Another campaign's
//!   progress and last level are kept here instead ([`Progress`],
//!   `<data>/campaigns/progress.toml`) and the profile is left as retail.
//!
//! The picker always includes Halo 2. Its level lists need no extension
//! until the store supplies a campaign mission.

pub mod checkpoint;
pub mod legacy_checkpoint;
pub mod packaged;
mod run;
pub use run::SavedRun;
pub(crate) use run::{RunSettings, RETAIL_KEY};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use content::campaign_list::{
    self as cl, Built, CampaignManifest, FREE, START_LEN, UI_CAMPAIGN_LEN, UI_LEVEL_LEN,
};
use hostfs::PathExt;
use serde::{Deserialize, Serialize};

use crate::layout_glue::Gm;

/// The feature's id on the plan.
pub const FEATURE: &str = "campaigns";

/// The globals tag (`matg`) of the loaded map.
pub const GLOBALS_TAG: u32 = 0x004e_034c;
/// `matg +0x170`: one element whose block `+0` is the start-level list.
pub const MATG_START: u32 = 0x170;
/// `matg +0x178`: one element (`0x18` bytes) whose blocks `+0` and `+8`
/// are the level select's campaigns and levels.
pub const MATG_UI: u32 = 0x178;
pub const UI_CAMPAIGNS: u32 = 0;
pub const UI_LEVELS: u32 = 8;
/// A card's reference group, `bitm` as the guest stores it.
pub const CARD_GROUP: u32 = u32::from_be_bytes(*b"bitm");
/// The Halo 1 campaign's key (`content::campaign_list::HALO1`'s
/// `[campaign] key`).
pub const HALO1_KEY: &str = "halo1";
/// The menu's selection: campaign id, map id, difficulty.
pub const SELECTED_CAMPAIGN: u32 = 0x0054_e7c0;
pub const SELECTED_MAP: u32 = 0x0054_e7c4;
/// The level select's data array of map ids (`0x19c670` returns it).
pub const LEVEL_ARRAY: u32 = 0x004e_e4e8;
/// Halo 2's own campaign.
pub const RETAIL_CAMPAIGN: u32 = 1;
/// Most elements a list we copy may have.
const MAX_ELEMENTS: u32 = 256;

/// A store campaign level's scenario paths: its own, and the one its start
/// record holds (`crate::sandbox::StoreLevel::open_scenario`), whose
/// basename is the file the game opens (`halo1_a30`).
struct StoreScenario {
    own: String,
    open: String,
}

/// A manifest can mix sources. A level's explicit game wins over the
/// campaign key. Other keys default to the disc.
fn level_store(key: &str, level: &cl::LevelInfo) -> Option<&'static str> {
    level_store::key::Game::from_dir(level.game.as_deref().unwrap_or(key)).map(|g| g.dir())
}

type StoreCampaigns = BTreeMap<&'static str, BTreeMap<String, StoreScenario>>;

fn store_campaigns(data_root: &Path) -> StoreCampaigns {
    let mut campaigns = StoreCampaigns::new();
    for l in crate::sandbox::store_levels(data_root) {
        if l.kind == crate::level_boot::Kind::Campaign {
            let name = l.scenario.rsplit('\\').next().unwrap_or(&l.stem).to_owned();
            let scenario = StoreScenario { open: l.open_scenario(), own: l.scenario };
            campaigns.entry(l.folder).or_default().insert(name, scenario);
        }
    }
    campaigns
}

/// Keep the manifest's map names for pictures and progress. Only start
/// records use the qualified filenames the VFS opens.
pub fn build_installed(
    data_root: &Path,
    manifests: &[CampaignManifest],
    retail_campaigns: &[u32],
    retail_maps: &[u32],
) -> Result<Vec<Built>, content::campaign_list::CampaignError> {
    let mut built = cl::build(manifests, retail_campaigns, retail_maps)?;
    let stored = store_campaigns(data_root);
    for campaign in &mut built {
        let manifest = manifests.iter().find(|m| m.campaign.key == campaign.key)
            .expect("each built campaign comes from one manifest");
        for (l, source) in campaign.levels.iter_mut().zip(&manifest.levels) {
            let Some(folder) = level_store(&campaign.key, source) else { continue };
            let entry = stored.get(folder).and_then(|levels| levels.get(&l.map))
                .ok_or_else(|| cl::CampaignError(format!("{folder}/{}: campaign level unavailable", l.map)))?;
            if entry.open.len() >= cl::PATH_LEN || !entry.open.is_ascii() || entry.open.contains('\0') {
                return Err(cl::CampaignError(format!("{folder}/{}: campaign start path does not fit", l.map)));
            }
            l.scenario = entry.open.clone();
        }
    }
    Ok(built)
}

/// A campaign that is installed but cannot be listed: the picker shows it by
/// name with why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub name: String,
    pub why: String,
}

/// What [`installed_all`] found.
#[derive(Clone, Debug, Default)]
pub struct Installed {
    pub campaigns: Vec<CampaignManifest>,
    pub refused: Vec<Refused>,
    /// What to log: each refusal, and each mission with no map.
    pub lines: Vec<String>,
}

impl Installed {
    fn refuse(&mut self, name: String, why: String) {
        self.lines.push(format!("campaigns: {name} refused: {why}"));
        self.refused.push(Refused { name, why });
    }

    /// Refuses, by name, the campaigns past what the game's level lists
    /// hold, the later ones first.
    fn cap(&mut self) {
        let mut used = 0;
        for m in std::mem::take(&mut self.campaigns) {
            let n = m.levels.len();
            if used + n > MAX_ADDED {
                let why = format!("its {n} missions do not fit: added campaigns hold {MAX_ADDED} together, and {used} are taken");
                self.refuse(m.campaign.name.trim().to_owned(), why);
                continue;
            }
            used += n;
            self.campaigns.push(m);
        }
    }
}

/// The most missions the added campaigns may have together: a list we copy
/// holds [`MAX_COPIED`], and the start list has 20 slots of its own.
pub const MAX_ADDED: usize = MAX_COPIED as usize - 20;

/// Drops the levels with no map here, in the store for the named game or on
/// the disc for native levels, and gives the rest their scenario paths.
/// Returns the maps dropped.
fn keep_playable(
    m: &mut CampaignManifest,
    stored: &StoreCampaigns,
    disc_has: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut missing = Vec::new();
    let key = m.campaign.key.clone();
    m.levels.retain_mut(|l| {
        let kept = match level_store(&key, l) {
            None => disc_has(&l.map),
            Some(folder) => match stored.get(folder).and_then(|levels| levels.get(&l.map)) {
                Some(scenario) => {
                    l.scenario = Some(scenario.own.clone());
                    true
                }
                None => false,
            },
        };
        if !kept {
            missing.push(l.map.clone());
        }
        kept
    });
    missing
}

/// The campaigns [`installed_all`] lists, and its lines.
pub fn installed(
    data_root: &Path,
    disc_has: &dyn Fn(&str) -> bool,
) -> (Vec<CampaignManifest>, Vec<String>) {
    let all = installed_all(data_root, disc_has);
    (all.campaigns, all.lines)
}

/// The campaigns installed under `<data>/campaigns`, every
/// `<key>/campaign.toml` that parses, then those the packages carry
/// ([`packaged`]), each with the levels this machine has. A campaign left
/// with no level is not installed. One that cannot be listed is in
/// [`Installed::refused`].
pub fn installed_all(data_root: &Path, disc_has: &dyn Fn(&str) -> bool) -> Installed {
    let mut out = Installed::default();
    let root = data_root.join("campaigns");
    let mut dirs: Vec<PathBuf> = hostfs::read_dir(&root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.fs_is_dir())
        .collect();
    let stored = store_campaigns(data_root);
    for key in [HALO1_KEY, "halo3"] {
        let dir = root.join(key);
        if stored.contains_key(key) && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.sort();
    for dir in dirs {
        let file = dir.join(cl::MANIFEST_FILE);
        let folder = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let text = match hostfs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let Some(key) = dir.file_name().and_then(|v| v.to_str()) else { continue };
                match key {
                    HALO1_KEY if stored.contains_key(key) => cl::HALO1.to_owned(),
                    "halo3" if stored.contains_key(key) => cl::HALO3.to_owned(),
                    _ => continue,
                }
            }
            Err(e) => {
                out.refuse(folder, format!("{} does not read: {e}", file.display()));
                continue;
            }
        };
        let mut m = match CampaignManifest::parse(&text) {
            Ok(m) => m,
            Err(e) => {
                out.refuse(folder, content::package::local::plain(&e.0));
                continue;
            }
        };
        if folder != m.campaign.key {
            let why = format!("its key is {}, but its folder is {folder}", m.campaign.key);
            out.refuse(m.campaign.name.trim().to_owned(), why);
            continue;
        }
        // An older import's manifest has no descriptions: the built-in
        // ones show without rewriting the user's file.
        if let Some(b) = CampaignManifest::builtin(&m.campaign.key) {
            m.fill_from(&b);
        }
        let before = m.levels.len();
        let missing = keep_playable(&mut m, &stored, disc_has);
        if !missing.is_empty() {
            out.lines.push(format!(
                "campaigns: {}: {} of {before} levels have no map yet; listing the rest",
                m.campaign.key,
                missing.len()
            ));
        }
        if m.levels.is_empty() {
            out.lines.push(format!(
                "campaigns: {}: no level has a map; not listed",
                m.campaign.key
            ));
            continue;
        }
        out.campaigns.push(m);
    }
    packaged::add(data_root, &stored, disc_has, &mut out);
    out.cap();
    out
}

// ---------------------------------------------------------------------------
// The lists.

/// A block's `(count, address)` and its element size.
#[derive(Clone, Copy, Debug)]
struct Block {
    /// Where the `(count, address)` pair is.
    at: u32,
    count: u32,
    addr: u32,
    len: u32,
}

fn block<M: Gm>(m: &M, at: u32, len: u32) -> Option<Block> {
    let count = m.u32(at)?;
    let addr = m.u32(at + 4)?;
    (count <= MAX_ELEMENTS && (count == 0 || addr != 0)).then_some(Block {
        at,
        count,
        addr,
        len,
    })
}

fn elements<M: Gm>(m: &M, b: &Block) -> Option<Vec<Vec<u8>>> {
    let mut all = vec![0u8; (b.count * b.len) as usize];
    if !m.rd(b.addr, &mut all) {
        return None;
    }
    Some(all.chunks(b.len as usize).map(<[u8]>::to_vec).collect())
}

/// Element 0's address of the one-element block at `matg + at`.
fn element0<M: Gm>(m: &M, matg: u32, at: u32) -> Option<u32> {
    let n = m.u32(matg + at)?;
    let addr = m.u32(matg + at + 4)?;
    (n >= 1 && addr != 0).then_some(addr)
}

/// Guest memory of ours the lists may be copied into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub base: u32,
    pub len: u32,
}

impl Region {
    /// Room for three copied lists of [`MAX_COPIED`] elements each.
    pub const LEN: u32 = 0x6_0000;
    /// Ours, below the level boot's buffers' neighbours: `0xa2f6_0000` to
    /// `0xa2fc_0000` (the layouts use `0xa2f0_0000`-`0xa2f2_1000`, the level
    /// boot `0xa2f4_0000`-`0xa2f4_3000`).
    pub const BASE: u32 = 0xa2f6_0000;
    /// Transient UI-only record for a mission whose details are hidden.
    pub const HIDDEN: u32 = Self::BASE + Self::LEN - UI_LEVEL_LEN as u32;
    pub const OURS: Region = Region {
        base: Self::BASE,
        len: Self::LEN,
    };
}

/// The most elements a list we copy may have.
pub const MAX_COPIED: u32 = 64;
const _: () = assert!(
    MAX_COPIED * (START_LEN as u32 + UI_CAMPAIGN_LEN as u32 + UI_LEVEL_LEN as u32) + 0x30
        <= Region::HIDDEN - Region::BASE
);

/// What [`extend`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extended {
    /// No globals tag, or it has no campaign list.
    pub no_lists: bool,
    /// The lists already hold our campaigns.
    pub already: bool,
    /// Records written into free slots, and appended in copies, per list
    /// (start, campaigns, levels).
    pub in_place: [u32; 3],
    pub appended: [u32; 3],
}

impl Extended {
    pub fn line(&self) -> String {
        if self.no_lists {
            return "campaigns: the loaded map has no campaign level list".into();
        }
        if self.already {
            return "campaigns: the level lists already hold our campaigns".into();
        }
        format!(
            "campaigns: level lists extended: start {}+{}, campaigns {}+{}, levels {}+{} (free slots + copied)",
            self.in_place[0],
            self.appended[0],
            self.in_place[1],
            self.appended[1],
            self.in_place[2],
            self.appended[2]
        )
    }
}

/// One list's new contents: records go into free slots first, then after
/// the end. `free` says whether an element is a free slot. Returns the
/// list and how many went in place.
fn merge(
    mut old: Vec<Vec<u8>>,
    new: Vec<Vec<u8>>,
    free: impl Fn(&[u8]) -> bool,
    keep: impl Fn(&[u8], &mut Vec<u8>),
) -> (Vec<Vec<u8>>, u32, u32) {
    let (mut placed, mut appended) = (0, 0);
    let mut slots = (0..old.len())
        .filter(|&i| free(&old[i]))
        .collect::<Vec<_>>()
        .into_iter();
    for mut r in new {
        match slots.next() {
            Some(i) => {
                keep(&old[i], &mut r);
                old[i] = r;
                placed += 1;
            }
            None => {
                old.push(r);
                appended += 1;
            }
        }
    }
    (old, placed, appended)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// Writes `list` over block `b`: in place when it is no longer, else into
/// our region at `*next` and the block repointed.
fn store<M: Gm>(
    m: &mut M,
    b: &Block,
    list: &[Vec<u8>],
    region: &Region,
    next: &mut u32,
) -> Result<(), String> {
    let bytes: Vec<u8> = list.concat();
    if list.len() as u32 > MAX_COPIED {
        return Err(format!(
            "a list of {} is more than {MAX_COPIED}",
            list.len()
        ));
    }
    if list.len() as u32 == b.count {
        return m
            .wr(b.addr, &bytes)
            .then_some(())
            .ok_or("a list is not writable".into());
    }
    let at = (*next + 0xf) & !0xf;
    if at + bytes.len() as u32 > region.base + region.len {
        return Err("our list memory is full".into());
    }
    if !m.wr(at, &bytes) || !m.set_u32(b.at + 4, at) || !m.set_u32(b.at, list.len() as u32) {
        return Err("our list memory is not writable".into());
    }
    *next = at + bytes.len() as u32;
    Ok(())
}

/// Puts `built`'s campaigns into the loaded map's level lists (see the
/// module docs). Idempotent: lists that already hold our first campaign's
/// id are left alone. A level's picture is its `picture` level's, found by
/// map name through the start list; else the free slot's own; else the
/// list's first.
pub fn extend<M: Gm>(m: &mut M, built: &[Built], region: &Region) -> Result<Extended, String> {
    extend_with_cards(m, built, region, &BTreeMap::new())
}

/// [`extend`], a level in `cards` (its card's `bitm` datum by map name,
/// `campaign_cards`) showing its own picture.
pub fn extend_with_cards<M: Gm>(
    m: &mut M,
    built: &[Built],
    region: &Region,
    cards: &BTreeMap<String, u32>,
) -> Result<Extended, String> {
    let mut r = Extended::default();
    let Some(matg) = m.u32(GLOBALS_TAG).filter(|&a| a != 0) else {
        r.no_lists = true;
        return Ok(r);
    };
    let Some(first) = built.first() else {
        r.already = true;
        return Ok(r);
    };
    let Some(start) = element0(m, matg, MATG_START).and_then(|e| block(m, e, START_LEN as u32))
    else {
        r.no_lists = true;
        return Ok(r);
    };
    let starts = elements(m, &start).ok_or("the start list is unreadable")?;
    if starts.iter().any(|e| u32_at(e, 0) == first.campaign_id) {
        r.already = true;
        return Ok(r);
    }
    // Map name -> map id, from the retail start records.
    let retail: BTreeMap<String, u32> = starts
        .iter()
        .filter_map(|e| cl::read_start(e))
        .filter(|(c, _, _)| *c != FREE)
        .filter_map(|(_, id, p)| Some((p.rsplit('\\').next()?.to_ascii_lowercase(), id)))
        .collect();
    let mut next = region.base;
    let new: Vec<Vec<u8>> = built
        .iter()
        .flat_map(|b| {
            b.levels
                .iter()
                .map(move |l| cl::start_record(b.campaign_id, l).to_vec())
        })
        .collect();
    let free = |e: &[u8]| u32_at(e, 0) == FREE && u32_at(e, 4) == FREE;
    let (list, placed, appended) = merge(starts, new, free, |_, _| {});
    store(m, &start, &list, region, &mut next)?;
    (r.in_place[0], r.appended[0]) = (placed, appended);

    // The level select's lists, when this map has them.
    let Some(ui) = element0(m, matg, MATG_UI) else {
        return Ok(r);
    };
    if let Some(b) = block(m, ui + UI_CAMPAIGNS, UI_CAMPAIGN_LEN as u32) {
        let old = elements(m, &b).ok_or("the campaign list is unreadable")?;
        let new = built.iter().map(cl::ui_campaign_record).collect();
        let (list, placed, appended) = merge(old, new, |e| u32_at(e, 0) == FREE, |_, _| {});
        store(m, &b, &list, region, &mut next)?;
        (r.in_place[1], r.appended[1]) = (placed, appended);
    }
    if let Some(b) = block(m, ui + UI_LEVELS, UI_LEVEL_LEN as u32) {
        let old = elements(m, &b).ok_or("the level select's list is unreadable")?;
        let picture_of = |id: u32| {
            old.iter().find(|e| u32_at(e, 4) == id).map(|e| {
                [
                    u32_at(e, cl::UI_LEVEL_PICTURE),
                    u32_at(e, cl::UI_LEVEL_PICTURE + 4),
                ]
            })
        };
        let fallback = old.first().map_or([0, FREE], |e| {
            [
                u32_at(e, cl::UI_LEVEL_PICTURE),
                u32_at(e, cl::UI_LEVEL_PICTURE + 4),
            ]
        });
        // A partial card set can leave a blank retail slot. Use the
        // campaign's picker art when neither mission source has a picture.
        let new: Vec<Vec<u8>> = built
            .iter()
            .flat_map(|b| {
                b.levels.iter().map(|l| {
                    let card = cards
                        .get(&l.map.to_ascii_lowercase())
                        .map(|&datum| [CARD_GROUP, datum]);
                    let own = card.or_else(|| {
                        l.picture
                            .as_ref()
                            .and_then(|p| retail.get(p))
                            .and_then(|&id| picture_of(id))
                    });
                    let picture = own.or_else(|| {
                        cards
                            .get(&format!("@picker/{}", b.key))
                            .map(|&datum| [CARD_GROUP, datum])
                    });
                    // A retail free slot can contain another game's art.
                    // Keep an explicit null bitmap for an unillustrated import.
                    let empty = if matches!(b.key.as_str(), HALO1_KEY | "halo3") {
                        [CARD_GROUP, FREE]
                    } else {
                        [FREE, FREE]
                    };
                    cl::ui_level_record(b.campaign_id, l, picture.unwrap_or(empty))
                })
            })
            .collect();
        let at = cl::UI_LEVEL_PICTURE;
        let (list, placed, appended) = merge(old.clone(), new, free, |slot, rec| {
            if u32_at(rec, at) == FREE {
                rec[at..at + 8].copy_from_slice(&slot[at..at + 8]);
            }
        });
        let list: Vec<Vec<u8>> = list
            .into_iter()
            .map(|mut e| {
                if u32_at(&e, at) == FREE {
                    e[at..at + 4].copy_from_slice(&fallback[0].to_le_bytes());
                    e[at + 4..at + 8].copy_from_slice(&fallback[1].to_le_bytes());
                }
                e
            })
            .collect();
        store(m, &b, &list, region, &mut next)?;
        (r.in_place[2], r.appended[2]) = (placed, appended);
    }
    Ok(r)
}

/// Each campaign's first level's picture in the level select's list (the
/// picture of its smallest map id), by campaign id, as `bitm` datums of
/// the loaded map. The picker can use these when it has no campaign
/// artwork. Empty when the loaded map has no list.
pub fn first_pictures<M: Gm>(m: &M) -> BTreeMap<u32, u32> {
    let mut out: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    let Some(matg) = m.u32(GLOBALS_TAG).filter(|&a| a != 0) else {
        return BTreeMap::new();
    };
    let Some(levels) = element0(m, matg, MATG_UI)
        .and_then(|ui| block(m, ui + UI_LEVELS, UI_LEVEL_LEN as u32))
        .and_then(|b| elements(m, &b))
    else {
        return BTreeMap::new();
    };
    for e in &levels {
        let (campaign, map) = (u32_at(e, cl::UI_LEVEL_CAMPAIGN), u32_at(e, cl::UI_LEVEL_MAP));
        let (group, datum) = (u32_at(e, cl::UI_LEVEL_PICTURE), u32_at(e, cl::UI_LEVEL_PICTURE + 4));
        if campaign == FREE || map == FREE || group != CARD_GROUP || datum == FREE {
            continue;
        }
        let first = out.entry(campaign).or_insert((map, datum));
        if map < first.0 {
            *first = (map, datum);
        }
    }
    out.into_iter().map(|(c, (_, d))| (c, d)).collect()
}

/// The campaign id a map id belongs to, among `built`.
pub fn campaign_of(built: &[Built], map_id: u32) -> Option<&Built> {
    built
        .iter()
        .find(|b| b.levels.iter().any(|l| l.map_id == map_id))
}

// ---------------------------------------------------------------------------
// Which campaign the menu shows.

/// The campaign the level select shows (1 until the picker says
/// otherwise), and whether the level-select constructor is running.
#[derive(Debug)]
pub struct Selection {
    campaign: AtomicU32,
    building: AtomicBool,
    /// Seen as the picker opened: the signed-in profiles, and each
    /// campaign's first level's picture (`bitm` datum) in the loaded map.
    seen: Mutex<Seen>,
    runs: Mutex<run::Runs>,
    /// A requested checkpoint capture or a paired full restore.
    pub checkpoints: checkpoint::Checkpoints,
    /// The campaigns the picker shows by name and does not start.
    pub refused: Vec<Refused>,
    /// Most recent picker press on this visit and its observed screen request.
    pub pick: Mutex<Option<Pick>>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Pick {
    pub campaign: u32,
    pub request: Option<OptionsRequest>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct OptionsRequest {
    pub mask: u16,
    pub window: u32,
    pub slot: u32,
    pub loader: u32,
}

/// [`Selection::seen`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub profiles: Vec<String>,
    /// The solo profile needs a save file before it can select a mission.
    pub needs_profile: bool,
    pub pictures: BTreeMap<u32, u32>,
}

impl Default for Selection {
    fn default() -> Self {
        Selection {
            campaign: AtomicU32::new(RETAIL_CAMPAIGN),
            building: AtomicBool::new(false),
            seen: Mutex::new(Seen::default()),
            runs: Mutex::default(),
            checkpoints: checkpoint::Checkpoints::default(),
            refused: Vec::new(),
            pick: Mutex::new(None),
        }
    }
}

impl Selection {
    pub(crate) fn runs(&self) -> std::sync::MutexGuard<'_, run::Runs> {
        self.runs.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn set_seen(&self, seen: Seen) {
        *self.pick.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = seen;
    }
    pub fn campaign(&self) -> u32 {
        self.campaign.load(Ordering::SeqCst)
    }
    pub fn set(&self, id: u32) {
        self.campaign.store(id, Ordering::SeqCst);
    }
    pub fn set_building(&self, on: bool) {
        self.building.store(on, Ordering::SeqCst);
    }
    pub fn building(&self) -> bool {
        self.building.load(Ordering::SeqCst)
    }
    /// A snapshot cannot carry an in-progress list build or checkpoint ticket.
    pub fn snapshot_live(&self) -> Option<String> {
        self.building()
            .then(|| "the level select is being built".into())
            .or_else(|| self.checkpoints.pending().then(|| "a campaign checkpoint request is pending".into()))
    }
}

// ---------------------------------------------------------------------------
// Progress.

/// Another campaign's progress for one profile.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignProgress {
    /// The highest map id finished, per difficulty (easy .. legendary);
    /// `-1` none.
    pub finished: [i64; 4],
    /// Basenames of recorded high marks. A missing mission can reappear
    /// after a later import, even after a clear in a partial installation.
    #[serde(default, skip_serializing_if = "no_named_clears")]
    pub finished_maps: [Vec<String>; 4],
    /// The last level started, `-1` none.
    pub last: i64,
    /// Map basenames survive changes in the order of installed maps.
    #[serde(default)]
    pub last_map: Option<String>,
    #[serde(default)]
    pub difficulty: Option<u16>,
    #[serde(default)]
    pub checkpoint: bool,
    /// Absent on saves made before the menu recorded launch settings.
    #[serde(default)]
    pub skulls: Option<Vec<String>>,
    #[serde(default)]
    pub sandbox: Option<String>,
}

fn no_named_clears(maps: &[Vec<String>; 4]) -> bool {
    maps.iter().all(Vec::is_empty)
}

impl CampaignProgress {
    pub(crate) fn level<'a>(&self, game: &'a Built) -> Option<&'a cl::BuiltLevel> {
        game.levels.iter().find(|level| match &self.last_map {
            Some(name) => level.map == *name,
            None => i64::from(level.map_id) == self.last,
        })
    }

    /// Where Resume goes: the last level played, and `true`. A film level
    /// has nothing to resume, so after one it is the next mission, and
    /// `false`: a checkpoint is not that mission's.
    pub(crate) fn resumed<'a>(&self, game: &'a Built) -> Option<(&'a cl::BuiltLevel, bool)> {
        let last = self.level(game)?;
        if last.film && let Some(next) = game.mission_after(last.map_id) {
            return Some((next, false));
        }
        Some((last, true))
    }

    fn fresh() -> Self {
        CampaignProgress {
            finished: [-1; 4],
            last: -1,
            ..Self::default()
        }
    }
}

/// `progress.toml`: `[<profile>.<campaign key>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProgressFile(pub BTreeMap<String, BTreeMap<String, CampaignProgress>>);

/// Per-profile imported progress and retail checkpoint details in
/// `<data>/campaigns/progress.toml` (written whole, through a rename).
pub struct Progress {
    path: Option<PathBuf>,
    writable: bool,
    saved: Option<fn()>,
    levels: BTreeMap<String, BTreeMap<u32, String>>,
    file: Mutex<ProgressFile>,
}

pub const PROGRESS_FILE: &str = "progress.toml";

impl Progress {
    /// Reads `path` (a missing or unreadable file is empty; an unreadable
    /// one is never overwritten).
    pub fn load(path: PathBuf) -> (Self, Option<String>) {
        let (file, why, keep) = match hostfs::read_to_string(&path) {
            Ok(t) => match toml::from_str(&t) {
                Ok(f) => (f, None, true),
                Err(e) => (
                    ProgressFile::default(),
                    Some(format!(
                        "campaigns: {} unreadable ({e}); progress not kept this run",
                        path.display()
                    )),
                    false,
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (ProgressFile::default(), None, true),
            Err(e) => (
                ProgressFile::default(),
                Some(format!("campaigns: {} unreadable ({e}); progress not kept this run", path.display())),
                false,
            ),
        };
        (
            Progress {
                path: Some(path),
                writable: keep,
                saved: None,
                levels: BTreeMap::new(),
                file: Mutex::new(file),
            },
            why,
        )
    }

    /// In memory only (tests, headless).
    pub fn memory() -> Self {
        Progress {
            path: None,
            writable: false,
            saved: None,
            levels: BTreeMap::new(),
            file: Mutex::new(ProgressFile::default()),
        }
    }

    /// Resolve named clears once for both the retail list hook and the
    /// picker. Legacy numeric-only records retain their original meaning.
    fn index_levels(&mut self, games: &[Built]) {
        let file = self.file.get_mut().unwrap_or_else(|e| e.into_inner());
        for game in games {
            for progress in file.0.values_mut().filter_map(|p| p.get_mut(&game.key)) {
                for (best, names) in progress.finished.iter_mut().zip(&progress.finished_maps) {
                    if !names.is_empty() {
                        *best = game
                            .levels
                            .iter()
                            .filter(|level| names.contains(&level.map))
                            .map(|level| i64::from(level.map_id))
                            .max()
                            .unwrap_or(-1);
                    }
                }
            }
            self.levels.insert(
                game.key.clone(),
                game.levels
                    .iter()
                    .map(|level| (level.map_id, level.map.clone()))
                    .collect(),
            );
        }
    }

    /// A host with a separate directory index can flush it after a
    /// successful atomic save.
    pub fn on_saved(&mut self, saved: fn()) {
        self.saved = Some(saved);
    }

    fn with<R>(&self, f: impl FnOnce(&mut ProgressFile) -> (R, bool)) -> R {
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let (r, changed) = f(&mut file);
        if changed
            && self.writable
            && let Some(path) = &self.path
        {
            if let Err(e) = write(path, &file) {
                logging::warn!(target: "campaigns", "could not write {}: {e}", path.display());
            } else if let Some(saved) = self.saved {
                drop(file);
                saved();
            }
        }
        r
    }

    /// Level `map_id` finished on `difficulty` by `profile`: raises that
    /// difficulty's progress. Returns whether it changed.
    pub fn finished(&self, profile: &str, key: &str, difficulty: u32, map_id: u32) -> bool {
        let d = difficulty.min(3) as usize;
        self.with(|f| {
            let p =
                f.0.entry(profile.into())
                    .or_default()
                    .entry(key.into())
                    .or_insert_with(CampaignProgress::fresh);
            let changed = i64::from(map_id) > p.finished[d];
            if changed {
                p.finished[d] = map_id.into();
                if let Some(name) = self.levels.get(key).and_then(|levels| levels.get(&map_id))
                    && !p.finished_maps[d].contains(name)
                {
                    p.finished_maps[d].push(name.clone());
                }
            }
            (changed, changed)
        })
    }

    /// Record a launch only after a difficulty has been confirmed.
    pub fn launched(
        &self,
        profile: &str,
        key: &str,
        level: &cl::BuiltLevel,
        difficulty: u16,
        restore: bool,
    ) {
        self.record_launch(
            profile,
            key,
            level,
            difficulty,
            restore,
            &RunSettings::default(),
        );
    }

    pub(crate) fn record_launch(
        &self,
        profile: &str,
        key: &str,
        level: &cl::BuiltLevel,
        difficulty: u16,
        restore: bool,
        settings: &RunSettings,
    ) {
        self.with(|f| {
            let p =
                f.0.entry(profile.into())
                    .or_default()
                    .entry(key.into())
                    .or_insert_with(CampaignProgress::fresh);
            let before = p.clone();
            p.checkpoint &= restore && p.last_map.as_deref() == Some(level.map.as_str());
            p.last_map = Some(level.map.clone());
            p.last = level.map_id.into();
            p.difficulty = (difficulty <= 3).then_some(difficulty);
            if !p.checkpoint {
                // A restore still points at the same on-disk checkpoint.
                // Do not backfill an old save with today's settings.
                p.skulls.clone_from(&settings.skulls);
                p.sandbox.clone_from(&settings.sandbox);
            }
            ((), *p != before)
        })
    }

    pub fn checkpoint_saved(&self, profile: &str, key: &str) {
        self.record_checkpoint(profile, key, None);
    }

    pub(crate) fn record_checkpoint(
        &self,
        profile: &str,
        key: &str,
        settings: Option<&RunSettings>,
    ) {
        self.with(|f| {
            let Some(p) = f.0.get_mut(profile).and_then(|games| games.get_mut(key)) else {
                return ((), false);
            };
            let before = p.clone();
            p.checkpoint = true;
            if let Some(settings) = settings {
                p.skulls.clone_from(&settings.skulls);
                p.sandbox.clone_from(&settings.sandbox);
            }
            ((), *p != before)
        })
    }

    /// Only an accepted retail checkpoint replaces the saved details.
    /// There is no retail completion or unlock data in this file.
    pub(crate) fn retail_checkpoint(
        &self,
        profile: &str,
        map: u32,
        difficulty: u16,
        settings: RunSettings,
    ) {
        self.with(|f| {
            let saved = CampaignProgress {
                last: map.into(),
                difficulty: Some(difficulty),
                checkpoint: true,
                skulls: settings.skulls,
                sandbox: settings.sandbox,
                ..CampaignProgress::fresh()
            };
            let games = f.0.entry(profile.into()).or_default();
            let changed = games.get(RETAIL_KEY) != Some(&saved);
            if changed {
                games.insert(RETAIL_KEY.into(), saved);
            }
            ((), changed)
        })
    }

    /// The highest map id any of `profiles` finished in `key` on any
    /// difficulty, as the game's own `0x190565` answers for Halo 2; `-1`
    /// for none, which reveals only the first mission’s details.
    pub fn max(&self, profiles: &[String], key: &str) -> i32 {
        self.with(|f| {
            let m = profiles
                .iter()
                .filter_map(|p| f.0.get(p)?.get(key))
                .flat_map(|c| c.finished)
                .max()
                .unwrap_or(-1);
            (m.clamp(-1, i64::from(i32::MAX)) as i32, false)
        })
    }

    pub fn get(&self, profile: &str, key: &str) -> Option<CampaignProgress> {
        self.with(|f| (f.0.get(profile).and_then(|p| p.get(key)).cloned(), false))
    }
}

fn write(path: &Path, file: &ProgressFile) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        hostfs::create_dir_all(dir)?;
    }
    let text = toml::to_string(file).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("toml.tmp");
    hostfs::write(&tmp, text)?;
    hostfs::rename(tmp, path)
}

// ---------------------------------------------------------------------------
// The picker's rows.

/// The picker: the installed campaigns whose `order` is below
/// [`cl::HALO2_ORDER`] (Halo 1), then Halo 2, then the rest, each group in
/// the campaigns' own order. Row `n` names its campaign id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    pub rows: Vec<(u32, String)>,
}

impl Picker {
    pub fn new(built: &[Built]) -> Self {
        let above = |b: &&Built| b.order.is_some_and(|o| o < cl::HALO2_ORDER);
        let row = |b: &Built| (b.campaign_id, b.names[0].clone());
        let mut rows: Vec<(u32, String)> = built.iter().filter(above).map(row).collect();
        rows.push((RETAIL_CAMPAIGN, "Halo 2".to_owned()));
        rows.extend(built.iter().filter(|b| !above(b)).map(row));
        Picker { rows }
    }
    /// The campaign row `row` picks.
    pub fn campaign(&self, row: i16) -> Option<u32> {
        usize::try_from(row)
            .ok()
            .and_then(|r| self.rows.get(r))
            .map(|r| r.0)
    }
}

/// Everything the hooks share.
pub struct State {
    pub built: Vec<Built>,
    pub selection: Selection,
    pub progress: Progress,
    /// The level cards' datums in mainmenu, once the VFS has served it
    /// (`campaign_cards`).
    pub cards: crate::campaign_cards::Table,
}

/// The map id and settings of the level a tool boots ([`set_boot_setup`]).
static BOOT_SETUP: OnceLock<(u32, cl::Setup)> = OnceLock::new();

/// Gives the level this process boots, map id `map_id`, a mission's
/// settings (`level_boot::set_mission`). Called once, before the boot.
pub(crate) fn set_boot_setup(map_id: u32, setup: cl::Setup) -> Result<(), String> {
    BOOT_SETUP
        .set((map_id, setup))
        .map_err(|_| "the level has a mission's settings already".to_owned())
}

/// The settings `given` holds for `map_id`: another level the game goes on
/// to has its own.
fn boot_setup_of(given: Option<&(u32, cl::Setup)>, map_id: u32) -> Option<&cl::Setup> {
    given.filter(|(map, _)| *map == map_id).map(|(_, setup)| setup)
}

impl State {
    /// The key of the campaign a map id belongs to, when it is one of ours.
    pub fn key_of(&self, map_id: u32) -> Option<&str> {
        campaign_of(&self.built, map_id).map(|b| b.key.as_str())
    }
    /// What a campaign sets for the level with map id `map_id`, when it
    /// sets anything.
    ///
    /// The level a tool started with a mission's settings plays on those
    /// ([`set_boot_setup`]), whatever an installed campaign gives it.
    pub fn setup_of(&self, map_id: u32) -> Option<&cl::Setup> {
        if let Some(setup) = boot_setup_of(BOOT_SETUP.get(), map_id) {
            return Some(setup).filter(|s| !s.is_empty());
        }
        campaign_of(&self.built, map_id)?
            .levels
            .iter()
            .find(|l| l.map_id == map_id)
            .map(|l| &l.setup)
            .filter(|s| !s.is_empty())
    }
    /// The key of campaign id `id`, when it is one of ours.
    pub fn key_of_campaign(&self, id: u32) -> Option<&str> {
        self.built
            .iter()
            .find(|b| b.campaign_id == id)
            .map(|b| b.key.as_str())
    }
    /// Before a lookup by `(campaign, map)` (`0x19c270`, `0x19c440`): the
    /// campaign to ask for instead, when the caller's doesn't own the map.
    /// Map ids are unique across campaigns, so the map names its campaign:
    /// one of ours for our ids, else Halo 2's when the caller asked one of
    /// ours. 1.0's callers that hard-code campaign 1 (the level select's
    /// press `0x2c5118`, Continue `0x199ab7`, `0x24a9e9`) would otherwise
    /// find no record for one of our levels.
    pub fn lookup_campaign(&self, campaign: u32, map: u32) -> Option<u32> {
        let want = match campaign_of(&self.built, map) {
            Some(b) => b.campaign_id,
            None if self.key_of_campaign(campaign).is_some() => RETAIL_CAMPAIGN,
            None => campaign,
        };
        (want != campaign).then_some(want)
    }
    /// Before the next-level lookup (`0x19c440`): the map to ask about
    /// instead, when a film level follows `map`. A film has no ending, so
    /// the campaign goes on to the next mission, or ends.
    pub fn next_from(&self, map: u32) -> Option<u32> {
        campaign_of(&self.built, map)?.past_films(map)
    }
    /// Before the menu's campaign start: the campaign of the selected map.
    pub fn fix_selection<M: Gm>(&self, m: &mut M) -> Option<u32> {
        let map = m.u32(SELECTED_MAP)?;
        let want = campaign_of(&self.built, map).map_or(RETAIL_CAMPAIGN, |b| b.campaign_id);
        let now = m.u32(SELECTED_CAMPAIGN)?;
        (now != want && (now == RETAIL_CAMPAIGN || self.key_of_campaign(now).is_some()))
            .then(|| m.set_u32(SELECTED_CAMPAIGN, want).then_some(want))
            .flatten()
    }
}

// ---------------------------------------------------------------------------
// At boot.

/// The disc's map names (lower case) and `mainmenu.map`'s retail ids: the
/// level select's campaign ids and the start list's map ids.
pub fn read_disc(disc: &Path) -> anyhow::Result<(Vec<String>, Vec<u32>, Vec<u32>)> {
    use anyhow::Context;
    let open = || std::fs::File::open(disc).with_context(|| format!("opening {}", disc.display()));
    let mut iso = xiso::Xiso::open(std::io::BufReader::new(open()?)).context("reading the disc")?;
    let base = iso.partition_offset();
    let entries = iso.entries()?.clone();
    let names: Vec<String> = entries
        .iter()
        .filter(|e| !e.is_dir)
        .filter_map(|e| {
            let p = e.path.to_ascii_lowercase();
            let (dir, file) = p.rsplit_once('/')?;
            (dir.ends_with("maps") && file.ends_with(".map"))
                .then(|| file[..file.len() - 4].to_owned())
        })
        .collect();
    let e = entries
        .iter()
        .find(|e| e.path.to_ascii_lowercase().ends_with("maps/mainmenu.map"))
        .context("the disc has no mainmenu.map")?;
    let mut m = map::Map::from_region(
        std::io::BufReader::new(open()?),
        base + u64::from(e.sector) * xiso::SECTOR,
        e.size.into(),
    )
    .context("parsing mainmenu.map")?;
    let (campaigns, maps) = mainmenu_ids(&mut m)?;
    Ok((names, campaigns, maps))
}

/// Read the retail ids from an already open main menu. Browser discs
/// supply their map reader directly and have no host file name.
pub fn mainmenu_ids<R: std::io::Read + std::io::Seek>(
    m: &mut map::Map<R>,
) -> anyhow::Result<(Vec<u32>, Vec<u32>)> {
    use anyhow::Context;
    let tag = m
        .globals()
        .map(|t| t.id)
        .context("mainmenu.map has no globals tag")?;
    let matg = m.read_tag_bytes(tag)?;
    let mut read = |addr: u32, size: u32| -> Option<Vec<u8>> {
        let off = m.file_offset(addr, size).ok()?;
        m.read_file_range(off, size.into()).ok()
    };
    let le = |b: &[u8], at: usize| {
        b.get(at..at + 4)
            .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
    };
    let list = |read: &mut dyn FnMut(u32, u32) -> Option<Vec<u8>>,
                el: u32,
                at: usize,
                len: usize|
     -> Vec<Vec<u8>> {
        let Some(head) = read(el, at as u32 + 8) else {
            return Vec::new();
        };
        let (Some(n), Some(a)) = (le(&head, at), le(&head, at + 4)) else {
            return Vec::new();
        };
        if n == 0 || n > MAX_ELEMENTS {
            return Vec::new();
        }
        read(a, n * len as u32)
            .map(|b| b.chunks(len).map(<[u8]>::to_vec).collect())
            .unwrap_or_default()
    };
    let start_el = le(&matg, MATG_START as usize + 4).context("no start list")?;
    let maps: Vec<u32> = list(&mut read, start_el, 0, START_LEN)
        .iter()
        .map(|e| u32_at(e, 4))
        .collect();
    let campaigns: Vec<u32> = match le(&matg, MATG_UI as usize + 4) {
        Some(ui) if le(&matg, MATG_UI as usize) != Some(0) => {
            list(&mut read, ui, UI_CAMPAIGNS as usize, UI_CAMPAIGN_LEN)
                .iter()
                .map(|e| u32_at(e, 0))
                .collect()
        }
        _ => Vec::new(),
    };
    let mut campaigns = campaigns;
    campaigns.extend(
        list(&mut read, start_el, 0, START_LEN)
            .iter()
            .map(|e| u32_at(e, 0)),
    );
    Ok((campaigns, maps))
}

fn has_installed_store_campaign(data_root: &Path) -> bool {
    // The initial scan needs no disc. Only store missions require us to
    // allocate campaign IDs against the disc's lists.
    !installed(data_root, &|_| false).0.is_empty()
}

/// The campaigns built against the disc's lists, and those refused by name.
fn imported_campaigns(data_root: &Path, disc: &Path) -> (Vec<Built>, Vec<Refused>) {
    // A package may list the disc's own levels alone.
    if !has_installed_store_campaign(data_root) && !packaged::any(data_root) {
        return Default::default();
    }
    let (names, retail_campaigns, retail_maps) = match read_disc(disc) {
        Ok(v) => v,
        Err(e) => {
            logging::warn!(
                target: "campaigns", "the disc's level lists are unreadable ({e:#}), skipping imported campaigns"
            );
            return Default::default();
        }
    };
    let mut all = installed_all(data_root, &|m| names.iter().any(|n| n == m));
    for l in &all.lines {
        eprintln!("{l}");
    }
    if all.campaigns.is_empty() {
        return (Vec::new(), all.refused);
    }
    match build_installed(data_root, &all.campaigns, &retail_campaigns, &retail_maps) {
        Ok(b) => (b, all.refused),
        Err(e) => {
            logging::warn!(target: "campaigns", "{e}, skipping imported campaigns");
            all.refused.extend(all.campaigns.iter().map(|m| Refused {
                name: m.campaign.name.trim().to_owned(),
                why: e.0.clone(),
            }));
            (Vec::new(), all.refused)
        }
    }
}

/// Halo 2 supplies the menu and saved runs even when every import failed.
/// A host without menus needs hooks only for imported campaign records.
pub fn boot_state(data_root: &Path, disc: &Path, has_menu: bool) -> Option<State> {
    let (built, refused) = imported_campaigns(data_root, disc);
    if !has_menu && built.is_empty() {
        return None;
    }
    let mut state = state_for(data_root, built);
    state.selection.refused = refused;
    Some(state)
}

/// The shared progression and picker state for a host that already built
/// the campaign records against its own disc's ids.
pub fn state_for(data_root: &Path, built: Vec<Built>) -> State {
    let (mut progress, why) = Progress::load(data_root.join("campaigns").join(PROGRESS_FILE));
    progress.index_levels(&built);
    if let Some(w) = why {
        eprintln!("{w}");
    }
    for b in &built {
        logging::info!(
            target: "campaigns", "{} is campaign {} with {} levels (map ids {:#x}..={:#x})",
            b.key,
            b.campaign_id,
            b.levels.len(),
            b.levels.first().map_or(0, |l| l.map_id),
            b.levels.last().map_or(0, |l| l.map_id)
        );
    }
    State {
        built,
        selection: Selection::default(),
        progress,
        cards: Default::default(),
    }
}

#[cfg(test)]
mod tests;
