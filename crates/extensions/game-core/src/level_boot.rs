//! Level boot: start a campaign level or local multiplayer game directly (`h2 play --level`, `H2_LEVEL`), and mark the level's first frame
//! for `H2_PERF_FROM=level`.
//!
//! The research and every address are in docs/apps/app/level-boot.md. In short: the
//! main loop asks for the main menu (`0x18f1c0`) while no game runs and none
//! is pending. That function builds game options on its stack (clear and
//! default them, `0x138110`; mode 3, the main-menu scenario path; one
//! default local player, `0x138640`) and queues them (`0x18e790`). The first
//! call normally gets answered here with the same three calls building campaign
//! options (mode 1) for the requested scenario and difficulty, filled the way
//! the main menu's own campaign start (`0x23643f`) fills them. A
//! rendered campaign with a local profile uses the menu cache and opens the loading
//! widget at the root screen request. Its completed load queues the requested
//! options. A multiplayer map gets mode 2 options filled the way the game's session
//! start (`0x6ec80`) fills them for a local game, with a default Slayer
//! variant from the game's own variant defaults (`0x19d220`). Every later
//! call goes to the original, so a failed load still reaches the menu.
//!
//! Activation (`0x18f000`) runs the original, then reads what loaded from
//! the game globals; the present count at that point is the "loaded" mark
//! [`loaded_at`] that `H2_PERF_FROM=level` waits on.
//!
//! The logic is written over [`Gm`] so it is tested without a guest. Each
//! step says one line on stderr, prefixed `level boot:`.

mod loading_widget;

use std::collections::VecDeque;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use agent::sim::calls::{Arg, GameStep};
use anyhow::{Context, Result, bail, ensure};
use runtime::exec::OriginalHandler;
use runtime::guest::Permissions;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

use content::campaign_list as cl;

use crate::layout_glue::Gm;

// ---- guest addresses (docs/apps/app/level-boot.md) ----

/// `request_mainmenu(reason)`, stdcall, `ret 4`.
pub const REQUEST_MAINMENU: u32 = guest_layout::game::REQUEST_MAINMENU;
/// Clear and default a game-options block; the block in ESI.
pub const OPTIONS_NEW: u32 = hooks::points::OPTIONS_NEW.base;
/// Default local players: stdcall `(count, options)`, `ret 8`. Both retail
/// calls (0x18f1a9 and 0x18f23d) also keep the options address in ESI.
pub const OPTIONS_PLAYERS: u32 = guest_layout::game::OPTIONS_PLAYERS;
/// Queue game options for the next transition; the block in EAX.
pub const OPTIONS_QUEUE: u32 = hooks::points::OPTIONS_QUEUE.base;
/// Build a default game variant: stdcall `(variant out, goof game type)`,
/// `ret 8`; code only (the name lookup is skipped while no globals tag is
/// loaded).
pub const VARIANT_DEFAULTS: u32 = guest_layout::game::VARIANT_DEFAULTS;
/// The game's options check: stdcall `(options)`, `ret 4`, AL 1 when valid.
pub const OPTIONS_CHECK: u32 = guest_layout::game::OPTIONS_CHECK;
pub const GUEST_CALLS: &[u32] = &[
    OPTIONS_NEW,
    OPTIONS_PLAYERS,
    OPTIONS_CHECK,
    OPTIONS_QUEUE,
    VARIANT_DEFAULTS,
    REQUEST_MAINMENU,
];

/// Game activation after the scenario's cache is loaded; options in EAX,
/// returns AL (1 once the map and its first BSP are in). Hooked through the
/// `game` bridge.
pub const GAME_ACTIVATE: u32 = hooks::points::GAME_ACTIVATE.base;
/// Pointer to the game globals: the active options at `+8`, the "map
/// active" byte at `+0x1120` (activation sets it).
pub const GAME_GLOBALS: u32 = hooks::points::GAME_GLOBALS.base;

/// Game options (`0x1118` bytes).
pub const OPTIONS_SIZE: u32 = 0x1118;
pub const OPT_MODE: u32 = 0x0;
pub const OPT_CAMPAIGN: u32 = 0x14;
pub const OPT_MAP: u32 = 0x18;
pub const OPT_PATH: u32 = 0x1c;
pub const OPT_PATH_LEN: u32 = 0x104;
pub const OPT_DIFFICULTY: u32 = 0x12a;
/// More than one local player (the menu's start sets it from its count).
pub const OPT_SPLIT: u32 = 0x12c;
/// Its inverse, as the menu's start writes it.
pub const OPT_SINGLE: u32 = 0x12d;
/// Session kind byte: 1 for a local game (`0x6ec80` writes 1, 2 or 3 by
/// session type; `OPTIONS_NEW` leaves 0).
pub const OPT_SESSION: u32 = 0x5;
/// The variant's content index (`0x6ec80`: from the session, else -1).
pub const OPT_VARIANT_INDEX: u32 = 0x130;
/// The game variant, `0x130` bytes.
pub const OPT_VARIANT: u32 = 0x134;
pub const VARIANT_SIZE: u32 = 0x130;
pub const MODE_CAMPAIGN: u32 = 1;
pub const MODE_MULTIPLAYER: u32 = 2;
pub const MODE_MAINMENU: u32 = 3;
/// `goof` game type 0, Slayer (docs/formats/variants/community-gametypes.md).
pub const GAME_TYPE_SLAYER: u32 = 0;
pub const GLOBALS_OPTIONS: u32 = 0x8;
pub const GLOBALS_ACTIVE: u32 = 0x1120;

/// The globals tag's campaign level list, as `0x19c270` reads it:
/// `matg +0x170` is a block whose element 0 starts with a `(count,
/// address)` block of `0x108`-byte levels (`+0` campaign id, `+4` map id,
/// `+8` scenario path, `0x100` bytes).
const MATG_CAMPAIGN: usize = 0x170;
const LEVEL_SIZE: usize = 0x108;
const LEVEL_PATH: usize = 8;
const MAX_LEVELS: u32 = 256;
/// The multiplayer list's own bound ([`content::map_list::MAX_SLOTS`]).
const MAX_MP_LEVELS: u32 = content::map_list::MAX_SLOTS as u32;
/// The multiplayer level list (`0x19c5f0`; `h2 live` reads it too):
/// `matg +0x178` element 0, block at `+0x10` of `0xc64`-byte levels, `+0`
/// map id, `+0xb4c` scenario path.
const MATG_MULTIPLAYER: usize = 0x178;
const MP_BLOCK: usize = 0x10;
const MP_LEVEL_SIZE: usize = 0xc64;
const MP_LEVEL_PATH: usize = 0xb4c;

/// The options we build.
const BUFFER: u32 = 0xa2f4_1000;
// Owned by this hook, just past the retail options struct in the same mapped
// two pages. Guest RAM snapshots carry the one-shot across cold Theater seeks.
const REQUEST_TAKEN: u32 = BUFFER + OPTIONS_SIZE;

fn take_level_request(guest: &mut runtime::Guest) -> Result<bool, GuestFault> {
    if guest.u8(REQUEST_TAKEN)? != 0 {
        return Ok(false);
    }
    guest.set_u8(REQUEST_TAKEN, 1)?;
    Ok(true)
}

// ---- requests ----

/// Campaign difficulty, the options' `+0x12a` word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    #[default]
    Normal,
    Heroic,
    Legendary,
}

impl Difficulty {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "easy" => Self::Easy,
            "normal" => Self::Normal,
            "heroic" => Self::Heroic,
            "legendary" => Self::Legendary,
            _ => bail!("unknown difficulty {s:?} (easy, normal, heroic or legendary)"),
        })
    }
    pub fn index(self) -> u16 {
        self as u16
    }
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Easy => "easy",
            Self::Normal => "normal",
            Self::Heroic => "heroic",
            Self::Legendary => "legendary",
        })
    }
}

/// Which game a level starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Campaign,
    /// A local game of [`local_players`], default Slayer.
    Multiplayer,
}

/// A campaign or multiplayer map on the disc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscLevel {
    /// The map file's stem, `03a_oldmombasa`, `ascension`.
    pub name: String,
    /// The cache header's scenario path.
    pub scenario: String,
    pub kind: Kind,
}

/// What to load in place of the main menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub name: String,
    pub scenario: String,
    /// Campaign and map ids from the globals' level list, `u32::MAX` (as
    /// the options default them) when the list does not name the scenario.
    pub campaign: u32,
    pub map: u32,
    /// Campaign only.
    pub difficulty: Difficulty,
    pub kind: Kind,
    pub variant: Option<BootVariant>,
    /// A recorded game's whole options block ([`Request::recorded`]),
    /// queued as it is in place of the block built from the fields above.
    pub options: Option<Vec<u8>>,
}

/// The game variant setting for the time limit in seconds, 0 for none.
const VARIANT_TIME_LIMIT: u32 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootVariant {
    record: variants::GameVariant,
    pub script: Option<Vec<u8>>,
}

impl BootVariant {
    /// The record's `0x130` bytes, as a lobby's variant setter takes them
    /// (`crate::editor_bots::host`).
    pub fn record_bytes(&self) -> &[u8] {
        self.record.bytes()
    }
}

impl Request {
    /// Use the supplied portable record for a local multiplayer boot.
    pub fn set_variant(&mut self, text: &str) -> Result<()> {
        if self.kind != Kind::Multiplayer {
            bail!("a game variant needs a multiplayer level");
        }
        let bundle = variants::portable::read(text)?;
        let record = bundle.variant()?;
        if let Some(problem) = variants::record::refused(&record).first() {
            bail!("the game variant is invalid: {}", problem.what);
        }
        self.variant = Some(BootVariant { record, script: bundle.ir()? });
        Ok(())
    }

    /// Use a stock game type by name (the names `h2 sim` and the dedicated
    /// host's `--variant` take: slayer, oddball, juggernaut, king, ctf,
    /// assault, territories; none is Slayer) for a local multiplayer boot,
    /// with the time limit in seconds and the score to win it is given
    /// (0 for none).
    pub fn set_stock_variant(
        &mut self,
        name: Option<&str>,
        time_limit: Option<u32>,
        score_limit: Option<u32>,
    ) -> Result<()> {
        let ty = match name {
            Some(n) => {
                let t = sim_bench::config::GameType::parse(n).map_err(anyhow::Error::msg)?;
                variants::GameType::from_list_index(t.list_index())
            }
            None => Some(variants::GameType::Slayer),
        }
        .context("no such game type")?;
        let mut v = variants::GameVariant::stock(ty).context("no stock record for that game type")?;
        if let Some(secs) = time_limit {
            v.set(variants::SettingId(VARIANT_TIME_LIMIT), secs as i32)
                .map_err(|e| anyhow::anyhow!("the time limit: {e}"))?;
        }
        if let Some(score) = score_limit {
            let id = ty.score_setting().context("this game type has no score to win")?;
            v.set(id, score as i32).map_err(|e| anyhow::anyhow!("the score to win: {e}"))?;
        }
        self.set_variant(&variants::portable::export(&v))
    }

    /// The request for a recorded game: its options block as the game held
    /// it at activation (`film::start::GameStart::options`). The block is
    /// queued whole; the fields are read from it for the log line and for
    /// [`is_wanted`]. A block of another size, or a mode that is neither a
    /// campaign nor a multiplayer game, is refused.
    pub fn recorded(options: &[u8]) -> Result<Self> {
        if options.len() != OPTIONS_SIZE as usize {
            bail!("the recorded game options are {} bytes, not {OPTIONS_SIZE}", options.len());
        }
        let word = |at: u32| u32::from_le_bytes(options[at as usize..at as usize + 4].try_into().unwrap());
        let kind = match word(OPT_MODE) {
            MODE_CAMPAIGN => Kind::Campaign,
            MODE_MULTIPLAYER => Kind::Multiplayer,
            mode => bail!("the recorded game has options mode {mode}, not a campaign or multiplayer game"),
        };
        let field = &options[OPT_PATH as usize..(OPT_PATH + OPT_PATH_LEN) as usize];
        let end = field.iter().position(|c| *c == 0).unwrap_or(field.len());
        let scenario = String::from_utf8_lossy(&field[..end]).into_owned();
        if scenario.is_empty() || end == field.len() {
            bail!("the recorded game options name no scenario");
        }
        let difficulty = match u16::from_le_bytes([options[OPT_DIFFICULTY as usize], options[OPT_DIFFICULTY as usize + 1]]) {
            0 => Difficulty::Easy,
            2 => Difficulty::Heroic,
            3 => Difficulty::Legendary,
            _ => Difficulty::Normal,
        };
        Ok(Self {
            name: short(&scenario).to_owned(),
            scenario,
            campaign: word(OPT_CAMPAIGN),
            map: word(OPT_MAP),
            difficulty,
            kind,
            variant: None,
            options: Some(options.to_vec()),
        })
    }

    /// Whether this is the main menu ([`main_menu_request`]): the game's
    /// own menu start loads it, so nothing replaces the menu request.
    pub fn is_main_menu(&self) -> bool {
        self.options.is_none() && self.name.eq_ignore_ascii_case(MAIN_MENU) && short(&self.scenario).eq_ignore_ascii_case(MAIN_MENU)
    }

    /// A local mission the light campaign runner can start directly.
    pub fn is_campaign_mission(&self) -> bool {
        self.kind == Kind::Campaign && self.options.is_none() && !self.is_main_menu()
    }

    /// What the `requesting` line says after the name.
    pub fn game(&self) -> String {
        if self.is_main_menu() {
            return "main menu".into();
        }
        match self.kind {
            Kind::Campaign => self.difficulty.to_string(),
            Kind::Multiplayer => self.variant.as_ref().map_or_else(|| "slayer".into(), |v| v.record.name()),
        }
    }
}

/// The main menu's map file stem.
pub const MAIN_MENU: &str = "mainmenu";

/// Whether `name` is the disc's main menu as a launch names it: `mainmenu`,
/// `mainmenu.map` or `halo2/mainmenu`, any case.
pub fn names_main_menu(name: &str) -> bool {
    let n = name.trim().trim_end_matches(".map");
    let n = n
        .split_once(['/', '\\'])
        .filter(|(game, _)| game.eq_ignore_ascii_case("halo2"))
        .map_or(n, |(_, stem)| stem);
    n.eq_ignore_ascii_case(MAIN_MENU)
}

/// The main menu as a level (`--level mainmenu`): the scenario its disc
/// header names, the game's own menu start in place of a level start
/// ([`install`] adds no menu replacement), and its activation the loaded
/// mark, so an editor game holds on it as on a level. It is how Studio
/// previews the menu's flythrough (docs/apps/app/level-boot.md, "The main
/// menu as a level").
pub fn main_menu_request(disc: &Path, difficulty: Difficulty) -> Result<Request> {
    let mut scenario = None;
    for_each_map(disc, |stem, file, at, len| {
        if !stem.eq_ignore_ascii_case(MAIN_MENU) {
            return true;
        }
        if let Ok(h) = map::Header::read_region(file, at, len)
            && h.cache_type == map::CacheType::MainMenu
        {
            scenario = Some(h.scenario_path);
        }
        false
    })?;
    let Some(scenario) = scenario else {
        bail!("the disc at {} has no main menu map ({MAIN_MENU}.map)", disc.display());
    };
    if scenario.is_empty() || scenario.len() >= OPT_PATH_LEN as usize {
        bail!("{MAIN_MENU}: scenario path {scenario:?} is not one the game options hold");
    }
    Ok(Request {
        name: MAIN_MENU.to_owned(),
        scenario,
        campaign: u32::MAX,
        map: u32::MAX,
        difficulty,
        kind: Kind::Campaign,
        variant: None,
        options: None,
    })
}

/// The level called `name` (a map file stem or a scenario path, any case),
/// or an error listing every level, campaign then multiplayer.
pub fn pick<'a>(levels: &'a [DiscLevel], name: &str) -> Result<&'a DiscLevel> {
    let n = name.trim().trim_end_matches(".map");
    if let Some(l) = levels.iter().find(|l| l.name.eq_ignore_ascii_case(n) || l.scenario.eq_ignore_ascii_case(n)) {
        return Ok(l);
    }
    let list = |k: Kind| {
        let mut v: Vec<&str> = levels.iter().filter(|l| l.kind == k).map(|l| l.name.as_str()).collect();
        v.sort_unstable();
        v
    };
    let (campaign, mp) = (list(Kind::Campaign), list(Kind::Multiplayer));
    if campaign.is_empty() && mp.is_empty() {
        bail!("no level {name:?}: the disc has no campaign or multiplayer maps");
    }
    let mut msg = format!("no level {name:?}; the disc has:");
    for (title, v) in [("campaign", campaign), ("multiplayer", mp)] {
        if !v.is_empty() {
            msg += &format!("\n {title}:\n  {}", v.join("\n  "));
        }
    }
    bail!("{msg}")
}

/// `(campaign id, map id, scenario path)` for each level of a globals tag;
/// `read` resolves a tag-memory address.
pub fn campaign_levels(matg: &[u8], read: &mut dyn FnMut(u32, u32) -> Option<Vec<u8>>) -> Vec<(u32, u32, String)> {
    let le = |b: &[u8], at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let (Some(n), Some(addr)) = (le(matg, MATG_CAMPAIGN), le(matg, MATG_CAMPAIGN + 4)) else {
        return Vec::new();
    };
    if n == 0 {
        return Vec::new();
    }
    let Some(head) = read(addr, 8) else {
        return Vec::new();
    };
    let (Some(count), Some(at)) = (le(&head, 0), le(&head, 4)) else {
        return Vec::new();
    };
    if count == 0 || count > MAX_LEVELS {
        return Vec::new();
    }
    let Some(all) = read(at, count * LEVEL_SIZE as u32) else {
        return Vec::new();
    };
    all.as_chunks::<LEVEL_SIZE>()
        .0
        .iter()
        .filter_map(|e| {
            let p = &e[LEVEL_PATH..];
            let p = &p[..p.iter().position(|c| *c == 0).unwrap_or(p.len())];
            Some((le(e, 0)?, le(e, 4)?, String::from_utf8_lossy(p).into_owned()))
        })
        .collect()
}

/// `(map id, scenario path)` for each multiplayer level of a globals tag.
pub fn multiplayer_levels(matg: &[u8], read: &mut dyn FnMut(u32, u32) -> Option<Vec<u8>>) -> Vec<(u32, String)> {
    let le = |b: &[u8], at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let (Some(n), Some(addr)) = (le(matg, MATG_MULTIPLAYER), le(matg, MATG_MULTIPLAYER + 4)) else {
        return Vec::new();
    };
    if n == 0 {
        return Vec::new();
    }
    let Some(head) = read(addr, (MP_BLOCK + 8) as u32) else {
        return Vec::new();
    };
    let (Some(count), Some(at)) = (le(&head, MP_BLOCK), le(&head, MP_BLOCK + 4)) else {
        return Vec::new();
    };
    if count == 0 || count > MAX_MP_LEVELS {
        return Vec::new();
    }
    let Some(all) = read(at, count * MP_LEVEL_SIZE as u32) else {
        return Vec::new();
    };
    all.as_chunks::<MP_LEVEL_SIZE>()
        .0
        .iter()
        .filter_map(|e| {
            let p = &e[MP_LEVEL_PATH..MP_LEVEL_PATH + 0x100];
            let p = &p[..p.iter().position(|c| *c == 0).unwrap_or(p.len())];
            Some((le(e, 0)?, String::from_utf8_lossy(p).into_owned()))
        })
        .collect()
}

/// The ids the level list gives `scenario`, if it names it.
pub fn ids_for(levels: &[(u32, u32, String)], scenario: &str) -> Option<(u32, u32)> {
    levels.iter().find(|(_, _, p)| p.eq_ignore_ascii_case(scenario)).map(|(c, m, _)| (*c, *m))
}

/// The disc's campaign and multiplayer maps, including a full parse for
/// the public game.levels list. Direct starts need only the headers to
/// choose a level and validate the chosen index in `level_ids`.
pub fn disc_levels(disc: &Path) -> Result<Vec<DiscLevel>> {
    read_levels(disc, true)
}

/// The launch catalogue for one resolution, shared across document aliases.
pub fn launch_levels(disc: &Path) -> Result<Vec<DiscLevel>> {
    read_levels(disc, false)
}

fn read_levels(disc: &Path, validate_all: bool) -> Result<Vec<DiscLevel>> {
    let mut out = Vec::new();
    for_each_map(disc, |stem, file, at, len| {
        let Ok(header) = map::Header::read_region(file, at, len) else {
            return true;
        };
        let kind = match header.cache_type {
            map::CacheType::Campaign => Kind::Campaign,
            map::CacheType::Multiplayer => Kind::Multiplayer,
            _ => return true,
        };
        if !validate_all || map::Map::from_region(std::io::BufReader::new(file), at, len).is_ok() {
            out.push(DiscLevel { name: stem.to_string(), scenario: header.scenario_path, kind });
        }
        true
    })?;
    Ok(out)
}

/// Visit bounded map regions in disc order. The caller decides which
/// files need tag and string tables, and returns false to stop.
fn for_each_map(disc: &Path, mut f: impl FnMut(&str, &mut std::fs::File, u64, u64) -> bool) -> Result<()> {
    if disc.is_dir() {
        for entry in std::fs::read_dir(disc).with_context(|| format!("listing {}", disc.display()))? {
            let entry = entry?;
            if !entry.file_name().eq_ignore_ascii_case("maps") || !entry.path().is_dir() {
                continue;
            }
            let maps = entry.path();
            for entry in std::fs::read_dir(&maps).with_context(|| format!("listing {}", maps.display()))? {
                let path = entry?.path();
                if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("map")) || !path.is_file() {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
                    continue;
                };
                let mut file = std::fs::File::open(&path).with_context(|| format!("opening {}", path.display()))?;
                let len = file.metadata()?.len();
                if !f(stem, &mut file, 0, len) {
                    return Ok(());
                }
            }
        }
        return Ok(());
    }
    let open = || std::fs::File::open(disc).with_context(|| format!("opening {}", disc.display()));
    let mut iso = xiso::Xiso::open(std::io::BufReader::new(open()?)).context("reading the disc")?;
    let base = iso.partition_offset();
    let mut file = open()?;
    let size = file.metadata()?.len();
    for e in iso.entries()?.iter().filter(|e| !e.is_dir && e.path.to_ascii_lowercase().ends_with(".map")) {
        let stem = e.path.rsplit('/').next().unwrap_or(&e.path);
        let stem = &stem[..stem.len() - 4];
        let at = base + u64::from(e.sector) * xiso::SECTOR;
        let len = u64::from(e.size);
        if at <= size && len <= size - at && !f(stem, &mut file, at, len) {
            break;
        }
    }
    Ok(())
}

/// The campaign and map ids for `level`: from its own globals, else the
/// main menu's.
fn level_ids(disc: &Path, level: &DiscLevel) -> Result<Option<(u32, u32)>> {
    let mut found = None;
    let mut validated = false;
    for_each_map(disc, |stem, file, at, len| {
        let selected = stem.eq_ignore_ascii_case(&level.name);
        if !selected && !stem.eq_ignore_ascii_case("mainmenu") {
            return true;
        }
        let Ok(mut m) = map::Map::from_region(std::io::BufReader::new(file), at, len) else {
            return true;
        };
        validated |= selected && m.header().scenario_path == level.scenario;
        if found.is_some() {
            return !validated;
        }
        let Some(id) = m.globals().map(|t| t.id) else {
            return true;
        };
        let Ok(matg) = m.read_tag_bytes(id) else {
            return true;
        };
        let mut read = |addr: u32, size: u32| {
            let off = m.file_offset(addr, size).ok()?;
            m.read_file_range(off, size.into()).ok()
        };
        found = match level.kind {
            Kind::Campaign => ids_for(&campaign_levels(&matg, &mut read), &level.scenario),
            Kind::Multiplayer => multiplayer_levels(&matg, &mut read)
                .iter()
                .find(|(_, p)| p.eq_ignore_ascii_case(&level.scenario))
                .map(|(m, _)| (u32::MAX, *m)),
        };
        found.is_none() || !validated
    })?;
    if !validated {
        bail!("cannot read the selected map {} on {}", level.name, disc.display());
    }
    Ok(found)
}

/// Resolves `name` against the disc's campaign and multiplayer maps.
pub fn resolve(disc: &Path, name: &str, difficulty: Difficulty) -> Result<Request> {
    resolve_in(disc, None, name, difficulty)
}

/// Whether a launch name matches an actual disc header. This only scopes
/// preparation. Resolution still checks for ambiguous bare names in the store.
pub fn names_disc_level(levels: &[DiscLevel], name: &str) -> bool {
    use level_store::key::{MapRef, parse_map_ref};
    match parse_map_ref(name) {
        MapRef::Disc(stem) | MapRef::Bare(stem) => pick(levels, stem).is_ok(),
        MapRef::Store(..) => false,
    }
}

/// Editor documents already identify their source. Imported maps have a
/// game-prefixed filename. An exact disc filename means that disc, even
/// when a different game has an identically named level in the store.
pub fn editor_level_name<'a>(levels: &[DiscLevel], name: &'a str) -> std::borrow::Cow<'a, str> {
    let stem = name.trim().trim_end_matches(".map");
    match levels.iter().find(|l| l.name.eq_ignore_ascii_case(stem)) {
        Some(level) => format!("halo2/{}", level.name).into(),
        None => name.into(),
    }
}

/// What a `--level` name is.
#[derive(Debug)]
enum Choice<'a> {
    /// A map of the disc.
    Disc(&'a DiscLevel),
    /// A level of the store.
    Store(crate::sandbox::StoreLevel),
    /// Not a disc map or a qualified store level: the installed campaigns,
    /// the store and the tags are tried, and this is the error if none has it.
    Elsewhere(anyhow::Error),
}

/// Whether store level `l` is the one `n` names: its stem, its map's name
/// (`halo3_zanzibar`, `halo1_a30`) or its scenario's basename.
fn names_store(l: &crate::sandbox::StoreLevel, n: &str) -> bool {
    l.stem.eq_ignore_ascii_case(n)
        || l.map().eq_ignore_ascii_case(n)
        || l.scenario.rsplit('\\').next().is_some_and(|b| b.eq_ignore_ascii_case(n))
}

/// The store level `n` names among `levels` (first match).
fn find_store<'a>(levels: &'a [crate::sandbox::StoreLevel], n: &str) -> Option<&'a crate::sandbox::StoreLevel> {
    levels.iter().find(|l| names_store(l, n))
}

/// Every store level `n` names: more than one is a name two games share.
fn store_hits<'a>(levels: &'a [crate::sandbox::StoreLevel], n: &str) -> Vec<&'a crate::sandbox::StoreLevel> {
    levels.iter().filter(|l| names_store(l, n)).collect()
}

/// Chooses between the disc's maps and the store's levels for `name`, read
/// as every resolver reads it (`level_store::key::parse_map_ref`): a name
/// qualified by its source (`halo2/beavercreek`, `halo1/beavercreek`,
/// `halo3/guardian`, or a store map's file name `halo3_guardian`: `halo2` is
/// the disc, any other the store's folder of that game) is that source's; a
/// bare name that more than one source holds (the disc and the store, or two
/// games' store levels) is an error naming each qualified choice.
fn choose<'a>(disc: &'a [DiscLevel], data_root: Option<&Path>, name: &str) -> Result<Choice<'a>> {
    use level_store::key::{MapRef, parse_map_ref};
    let n = name.trim().trim_end_matches(".map");
    let bare = match parse_map_ref(n) {
        MapRef::Disc(bare) => return pick(disc, bare).map(Choice::Disc),
        MapRef::Store(game, bare) if n.contains(['/', '\\']) => {
            let Some(root) = data_root else {
                bail!("no level {n:?}: there is no data directory to hold the {} store levels", game.dir());
            };
            let all = crate::sandbox::game_levels(root, game);
            let Some(level) = find_store(&all, bare) else {
                let mut stems: Vec<&str> = all.iter().map(|l| l.stem.as_str()).collect();
                stems.sort_unstable();
                bail!(
                    "no level {n:?}: the store's {} folder has {}",
                    game.dir(),
                    if stems.is_empty() { "no levels".to_owned() } else { stems.join(", ") }
                );
            };
            return Ok(Choice::Store(level.clone()));
        }
        // A store map's file name (`halo3_guardian`) is a bare name here: the
        // installed campaigns and Map Pack maps are tried before the store.
        MapRef::Store(..) | MapRef::Bare(_) => n,
    };
    let on_disc = pick(disc, bare);
    let in_store = data_root.map(crate::sandbox::store_levels);
    let hits = in_store.as_deref().map(|l| store_hits(l, bare)).unwrap_or_default();
    let disc_choice = on_disc.as_ref().ok().map(|d| format!("halo2/{}", d.name));
    let choices: Vec<String> = disc_choice
        .into_iter()
        .chain(hits.iter().map(|s| format!("{}/{}", s.folder, s.stem)))
        .collect();
    if choices.len() > 1 {
        bail!(
            "level {n:?} is more than one level; say which: {}",
            choices.iter().map(|c| format!("--level {c}")).collect::<Vec<_>>().join(" or ")
        );
    }
    match on_disc {
        Ok(d) => Ok(Choice::Disc(d)),
        Err(e) => Ok(Choice::Elsewhere(e)),
    }
}

fn store_level_request(level: &crate::sandbox::StoreLevel, difficulty: Difficulty) -> Option<Request> {
    let scenario = level.open_scenario();
    if scenario.len() >= OPT_PATH_LEN as usize {
        return None;
    }
    Some(Request {
        name: level.map().to_owned(),
        scenario,
        campaign: u32::MAX,
        map: u32::MAX,
        difficulty,
        kind: level.kind,
        variant: None,
        options: None,
    })
}

/// The names of every multiplayer map there is, as `--level` and a match
/// file's `map` take them: the disc's (`ascension`; `halo2/ascension` when a
/// store level shares the stem, [`choose`]) then the store's, qualified by
/// game (`halo1/bloodgulch`, `halo3/guardian`), each once.
pub fn multiplayer_names(disc: &Path, data_root: Option<&Path>) -> Result<Vec<String>> {
    let on_disc: Vec<String> = disc_levels(disc)?
        .into_iter()
        .filter(|l| l.kind == Kind::Multiplayer)
        .map(|l| l.name)
        .collect();
    let store: Vec<(String, String)> = data_root
        .map(crate::sandbox::store_levels)
        .unwrap_or_default()
        .into_iter()
        .filter(|l| l.kind == Kind::Multiplayer)
        .map(|l| (l.folder.to_owned(), l.stem))
        .collect();
    Ok(qualified_names(&on_disc, &store))
}

/// [`multiplayer_names`] over the disc's multiplayer names and the store's
/// `(game folder, stem)` pairs.
fn qualified_names(on_disc: &[String], store: &[(String, String)]) -> Vec<String> {
    let mut disc: Vec<String> = on_disc
        .iter()
        .map(|n| {
            if store.iter().any(|(_, stem)| stem.eq_ignore_ascii_case(n)) {
                format!("halo2/{n}")
            } else {
                n.clone()
            }
        })
        .collect();
    disc.sort();
    disc.dedup();
    let mut levels: Vec<String> = store.iter().map(|(game, stem)| format!("{game}/{stem}")).collect();
    levels.sort();
    levels.dedup();
    disc.extend(levels);
    disc
}

/// A request for a store multiplayer level, given the id and hosted
/// scenario the installed map list holds for it (`hosted`: map name to
/// `(list map id, scenario)`, `crate::new_maps::hosted_level`): the ids a
/// System Link lobby hosts it by. A request that already has a map id, a
/// campaign level, or a map the list does not hold is returned as it is.
pub fn with_hosted_catalogue(mut req: Request, hosted: &dyn Fn(&str) -> Option<(u32, String)>) -> Request {
    if req.kind == Kind::Multiplayer
        && req.map == u32::MAX
        && let Some((id, scenario)) = hosted(&req.name)
        && scenario.len() < OPT_PATH_LEN as usize
    {
        req.map = id;
        req.scenario = scenario;
    }
    req
}

/// Resolves `name` against the disc's campaign and multiplayer maps, then,
/// with a data root, the levels of the campaigns installed there
/// (`<data>/campaigns/<key>/`, such as Halo 1's `a30`) and the store's.
///
/// `halo2/<name>` is the disc's map and `<game>/<name>` (`halo1/beavercreek`)
/// the store's level of that game's folder. A bare name both hold is an
/// error that names both ([`choose`]). A store level's map name has its
/// game in it (`halo1_beavercreek`, [`crate::sandbox::StoreLevel::map`]), so
/// the VFS never serves a Halo 2 map for it.
pub fn resolve_in(disc: &Path, data_root: Option<&Path>, name: &str, difficulty: Difficulty) -> Result<Request> {
    resolve_from(disc, &launch_levels(disc)?, data_root, name, difficulty)
}

/// Resolve another spelling against the same disc headers. The store and
/// the selected map are still read from their sources.
pub fn resolve_from(
    disc: &Path,
    levels: &[DiscLevel],
    data_root: Option<&Path>,
    name: &str,
    difficulty: Difficulty,
) -> Result<Request> {
    if names_main_menu(name) {
        return main_menu_request(disc, difficulty);
    }
    let level = match choose(levels, data_root, name)? {
        Choice::Disc(l) => l,
        Choice::Store(level) => {
            // The qualified filename selects the same start record as
            // the picker, even for a level from another game's campaign.
            if level.kind == Kind::Campaign
                && let Some(r) = data_root.and_then(|d| installed_request(d, disc, level.map(), difficulty))
                && r.scenario == level.open_scenario()
            {
                return Ok(r);
            }
            let Some(r) = store_level_request(&level, difficulty) else {
                bail!("{}: scenario path {:?} is longer than the game options hold", level.stem, level.scenario);
            };
            return Ok(r);
        }
        Choice::Elsewhere(e) => {
            if let Some(r) = data_root.and_then(|d| installed_request(d, disc, name, difficulty)) {
                return Ok(r);
            }
            // A Map Pack map: its own content package's slot, unless the
            // map override folder holds a play copy of it (Studio's edits).
            let local = std::env::var_os("H2_MAP_DIR").map(std::path::PathBuf::from);
            if let Some(r) = data_root.and_then(|d| map_pack_request(d, local.as_deref(), name, difficulty)) {
                return Ok(r);
            }
            if let Some(r) = data_root.and_then(|d| store_request(d, name, difficulty)) {
                return Ok(r);
            }
            // A level of the tags: a play copy in the map override folder
            // (Studio's open map, edits included) or a map of the tag store.
            if let Some(r) = tags_request(local.as_deref(), data_root, name, difficulty) {
                return Ok(r);
            }
            return Err(e);
        }
    };
    if level.scenario.len() >= OPT_PATH_LEN as usize {
        bail!("{}: scenario path {:?} is longer than the game options hold", level.name, level.scenario);
    }
    let (campaign, map) = level_ids(disc, level)?.unwrap_or_else(|| {
        logging::warn!(
            target: "level_boot", "the globals' level list does not name {}; campaign and map ids left unset",
            level.scenario
        );
        (u32::MAX, u32::MAX)
    });
    Ok(Request {
        name: level.name.clone(),
        scenario: level.scenario.clone(),
        campaign,
        map,
        difficulty,
        kind: level.kind,
        variant: None,
        options: None,
    })
}

/// A level of an installed campaign, called by its manifest's map name
/// (`a30`), the name its file has (`halo1_a30`) or its scenario path: the
/// start record's campaign id, map id and scenario path as
/// [`crate::campaigns`] builds them, so the game opens
/// `d:\maps\<basename of the scenario>.map` (`halo1_a30.map` for a Halo 1
/// level), which the VFS's level backend builds from the store
/// (`vfs::level_map`). The request's name is that file's. A level several
/// campaigns list is the game's own campaign's, else the first one's.
pub fn campaign_request(built: &[cl::Built], name: &str, difficulty: Difficulty) -> Option<Request> {
    let n = name.trim().trim_end_matches(".map");
    let file = |l: &cl::BuiltLevel| short(&l.scenario).to_owned();
    let own = |b: &&cl::Built| cl::GAMES.contains(&b.key.as_str());
    built.iter().filter(own).chain(built.iter().filter(|b| !own(b))).find_map(|b| {
        b.levels
            .iter()
            .find(|l| {
                l.map.eq_ignore_ascii_case(n)
                    || l.scenario.eq_ignore_ascii_case(n)
                    || file(l).eq_ignore_ascii_case(n)
            })
            .map(|l| Request {
                name: file(l),
                scenario: l.scenario.clone(),
                campaign: b.campaign_id,
                map: l.map_id,
                difficulty,
                kind: Kind::Campaign,
                variant: None,
                options: None,
            })
    })
}

/// [`campaign_request`] over the campaigns installed under `data_root`,
/// built against the disc's lists exactly as at boot
/// ([`crate::campaigns::boot_state`]).
fn installed_request(data_root: &Path, disc: &Path, name: &str, difficulty: Difficulty) -> Option<Request> {
    let (names, campaigns, maps) = crate::campaigns::read_disc(disc).ok()?;
    let (ms, _) = crate::campaigns::installed(data_root, &|m| names.iter().any(|n| n == m));
    let built = crate::campaigns::build_installed(data_root, &ms, &campaigns, &maps).ok()?;
    campaign_request(&built, name, difficulty)
}

/// A level of the store (`<data>/tags/halo1/levels/<stem>.toml`), called
/// by its stem, its map's name or its scenario's basename: the game opens
/// `d:\maps\<map>.map` (`halo1_<stem>`, campaign or multiplayer), which the
/// VFS's level backend builds for the sandbox in force (docs/games/h1/asset-store.md, "Build on load"). The
/// campaign and map ids are the options' default, `u32::MAX`.
pub fn store_request(data_root: &Path, name: &str, difficulty: Difficulty) -> Option<Request> {
    let n = name.trim().trim_end_matches(".map");
    let levels = crate::sandbox::store_levels(data_root);
    store_level_request(find_store(&levels, n)?, difficulty)
}

/// An installed Map Pack map (`h2 import-mappack`), called by its file's
/// name (`deltatap`) or the name the game shows (`sanctuary`): a local
/// multiplayer game on the map list slot its content package fills. The
/// options carry what the menu's own start carries for that slot: the
/// slot's map id (the record's, `patch.lvl +0x10c`) and its load path
/// `t:\$C\<offer ID>\<map>` (slot `+0xb4c`), which `0x214db0` turns into
/// `t:\$C\<offer ID>\<map>.map`. The scenario path in the map's header
/// would instead become `d:\maps\<map>.map`, a file the disc does not
/// hold, and the load would fail (docs/formats/content/map-pack-playing.md
/// 8.1). `None` when `map_dir` holds a play copy of the map (the override
/// serves that under `d:\maps`), or no installed package is the map's.
pub fn map_pack_request(
    data_root: &Path,
    map_dir: Option<&Path>,
    name: &str,
    difficulty: Difficulty,
) -> Option<Request> {
    let root = vfs::Config::new(data_root, crate::new_maps::HALO2_TITLE)
        .title_data_dir()
        .join(vfs::CONTENT_DIR);
    map_pack_request_in(&root, map_dir, name, difficulty)
}

fn map_pack_request_in(
    content_root: &Path,
    map_dir: Option<&Path>,
    name: &str,
    difficulty: Difficulty,
) -> Option<Request> {
    let n = name.trim().trim_end_matches(".map");
    if n.is_empty() || n.contains(['/', '\\', ':']) {
        return None;
    }
    let has_copy = map_dir
        .and_then(|d| std::fs::read_dir(d).ok())
        .is_some_and(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map"))
                    && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(n))
            })
        });
    if has_copy {
        return None;
    }
    let mut dirs: Vec<_> = std::fs::read_dir(content_root).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    let packs = dirs
        .iter()
        .filter_map(|d| crate::map_select::map_of_package(d))
        .filter(|m| crate::map_select::is_map_pack(&m.path));
    packs.into_iter().find_map(|m| {
        let file = m.file();
        let by_title = content::map_pack::title(&file).is_some_and(|t| t.eq_ignore_ascii_case(n));
        if !(file.eq_ignore_ascii_case(n) || by_title) || m.path.len() >= OPT_PATH_LEN as usize {
            return None;
        }
        Some(Request {
            name: file,
            scenario: m.path,
            campaign: u32::MAX,
            map: m.id,
            difficulty,
            kind: Kind::Multiplayer,
            variant: None,
            options: None,
        })
    })
}

fn kind_of(cache: map::CacheType) -> Option<Kind> {
    match cache {
        map::CacheType::Campaign => Some(Kind::Campaign),
        map::CacheType::Multiplayer => Some(Kind::Multiplayer),
        _ => None,
    }
}

/// A level the disc does not list, opened from its tags: `<name>.map` in
/// `map_dir` (the override folder: its header names the scenario), else a
/// map of the tag store at `<data>/tags` (its manifest names the scenario).
/// The game opens `d:\maps\<name>.map` by that name and the map override or
/// the store serves it; the campaign and map ids are the options' default
/// (`u32::MAX`), as for a level the globals' list does not name.
pub fn tags_request(
    map_dir: Option<&Path>,
    data_root: Option<&Path>,
    name: &str,
    difficulty: Difficulty,
) -> Option<Request> {
    let stem = name.trim().trim_end_matches(".map");
    if stem.is_empty() || stem.contains(['/', '\\', ':']) {
        return None;
    }
    let (scenario, kind) = map_dir
        .and_then(|dir| {
            let file = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
                p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map"))
                    && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(stem))
            })?;
            let mut f = std::fs::File::open(&file).ok()?;
            let size = f.metadata().ok()?.len();
            let h = map::Header::read_region(&mut f, 0, size).ok()?;
            Some((h.scenario_path.clone(), kind_of(h.cache_type)?))
        })
        .or_else(|| {
            let repo = tags::repo::TagRepo::open(data_root?.join("tags")).ok()?;
            let key = stem.to_ascii_lowercase();
            if !repo.has_manifest(&key) {
                return None;
            }
            let m = repo.manifest(&key).ok()?;
            Some((m.scenario.as_ref()?.path.clone(), kind_of(m.cache_type())?))
        })?;
    if scenario.is_empty() || scenario.len() >= OPT_PATH_LEN as usize {
        return None;
    }
    Some(Request {
        name: stem.to_owned(),
        scenario,
        campaign: u32::MAX,
        map: u32::MAX,
        difficulty,
        kind,
        variant: None,
        options: None,
    })
}

/// `H2_LEVEL` and `H2_DIFFICULTY`, resolved against `disc` (and the
/// campaigns installed under `data_root`); `None` when `H2_LEVEL` is unset
/// or empty.
pub fn from_env(disc: &Path, data_root: Option<&Path>) -> Result<Option<Request>> {
    from_vars(
        disc,
        data_root,
        std::env::var("H2_LEVEL").ok().as_deref(),
        std::env::var("H2_DIFFICULTY").ok().as_deref(),
    )
}

pub fn from_vars(
    disc: &Path,
    data_root: Option<&Path>,
    level: Option<&str>,
    difficulty: Option<&str>,
) -> Result<Option<Request>> {
    let Some(level) = level.map(str::trim).filter(|l| !l.is_empty()) else {
        return Ok(None);
    };
    let difficulty = difficulty.filter(|d| !d.is_empty()).map(Difficulty::parse).transpose()?.unwrap_or_default();
    resolve_in(disc, data_root, level, difficulty).map(Some)
}

// ---- H2_PERF_FROM ----

/// When `H2_PERF_FROM` opens the profiler session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerfFrom {
    /// At present N.
    Present(u64),
    /// At the first present after the level loaded ([`loaded_at`]).
    Level,
}

impl PerfFrom {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.eq_ignore_ascii_case("level") {
            return Some(Self::Level);
        }
        s.parse().ok().map(Self::Present)
    }
    /// Whether the session opens now, with `presents` out and the level
    /// marked loaded at `loaded` presents.
    pub fn due(self, presents: u64, loaded: Option<u64>) -> bool {
        match self {
            Self::Present(n) => presents >= n,
            Self::Level => loaded.is_some_and(|l| presents > l),
        }
    }
}

static LOADED_AT: AtomicU64 = AtomicU64::new(u64::MAX);

static LOCAL_PLAYERS: AtomicU32 = AtomicU32::new(1);
static EDITOR: AtomicBool = AtomicBool::new(false);
static HOLD: AtomicBool = AtomicBool::new(false);
static HOLDER: std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = std::sync::Mutex::new(None);

/// `h2 play --editor [--editor-hold]`: a tool holds this game. The level
/// boots straight in with no loading screen: no campaign loading widget
/// ([`loading_widget::eligible`]) and no loading draw or cache-copy
/// percentage (`render_bridge::loading_share::quiet`). With `hold` the
/// level's load unmounts the simulation (`sim_mount`): the game draws every
/// frame and ticks nothing, and the tool mounts it (`sim.mount`) when it
/// wants the level to run (docs/apps/studio/game-view.md, "Own mode", "Sim
/// unmounted" and "No loading screens").
pub fn set_editor(hold: bool) {
    EDITOR.store(true, Ordering::Relaxed);
    HOLD.store(hold, Ordering::Relaxed);
    render_bridge::loading_share::set_quiet(true);
}

/// Most local players a level boot seats: the guest's four controller ports.
pub const MAX_LOCAL_PLAYERS: u32 = 4;

/// `h2 play --players N`: every level boot seats `n` local players, split
/// screen when more than one (`OPTIONS_PLAYERS(n, options)`, and a
/// campaign's `OPT_SPLIT`). Retail's options check passes a campaign of
/// one or two; three or four never start ticking, and `h2 play` refuses them
/// on a campaign level (docs/apps/app/level-boot.md, "Local players").
pub fn set_local_players(n: u32) -> Result<()> {
    ensure!((1..=MAX_LOCAL_PLAYERS).contains(&n), "local players must be 1 to {MAX_LOCAL_PLAYERS}, not {n}");
    LOCAL_PLAYERS.store(n, Ordering::Relaxed);
    Ok(())
}

/// The local players a level boot seats ([`set_local_players`]), 1 unless set.
pub fn local_players() -> u32 {
    LOCAL_PLAYERS.load(Ordering::Relaxed)
}

/// Campaign walkthrough is selected before the local editor game starts.
/// The script scheduler stays live while the engine suppresses AI and cutscene presentation.
pub fn set_editor_walkthrough() -> Result<()> {
    let switches = hooks::Switches::from_env().map_err(anyhow::Error::msg)?;
    for feature in ["hs-runtime", "sim-tick"] {
        if !switches.feature(feature, true) {
            bail!("--editor-walkthrough needs {feature}; H2_FEATURES disables it");
        }
    }
    engine::hs_runtime::set_editor_walkthrough();
    Ok(())
}

/// The level `req` boots as the campaign mission `mission`: its difficulty,
/// skulls, start and end apply as they do from the campaign picker
/// (docs/apps/studio/game-campaigns.md, "What a mission's settings do"). Its
/// co-op seats bound a lobby, and this boot has none. Refused for a level
/// that is no campaign's, and when a feature a setting needs is off.
pub fn set_mission(req: &Request, mission: &cl::LevelInfo) -> Result<()> {
    let switches = hooks::Switches::from_env().map_err(anyhow::Error::msg)?;
    let setup = mission.setup();
    mission_plays(req, &setup, &|feature| switches.feature(feature, true))?;
    logging::info!(target: "level_boot", "{} plays as mission {:?}: {}", req.name, mission.name, setup.identity());
    crate::campaigns::set_boot_setup(req.map, setup).map_err(anyhow::Error::msg)
}

fn mission_plays(req: &Request, setup: &cl::Setup, on: &dyn Fn(&str) -> bool) -> Result<()> {
    ensure!(req.kind == Kind::Campaign, "a mission's settings need a campaign level: {} is not one", req.name);
    let needs = [
        (crate::campaigns::FEATURE, !setup.is_empty()),
        (crate::campaign_menu::mission::FEATURE, setup.start.is_some() || setup.end.is_some()),
        (crate::skulls::FEATURE, !setup.skulls.is_empty()),
    ];
    for (feature, needed) in needs {
        ensure!(!needed || on(feature), "the mission's settings need {feature}; H2_FEATURES switches it off");
    }
    Ok(())
}

/// Whether the level boot is for a tool (see [`set_editor`]).
pub fn editor() -> bool {
    EDITOR.load(Ordering::Relaxed)
}

/// Whether the editor-mode game is to hold once its level is loaded.
pub fn hold_requested() -> bool {
    HOLD.load(Ordering::Relaxed)
}

/// What the hold does: `boot` gives it the agent's pause once that exists.
pub fn set_holder(holder: Arc<dyn Fn() + Send + Sync>) {
    *HOLDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(holder);
}

/// The hold of an editor-mode level that has just loaded: `holder` runs when
/// `hold` is asked for. `true` when it ran.
fn hold_loaded(hold: bool, holder: Option<&Arc<dyn Fn() + Send + Sync>>) -> bool {
    match holder {
        Some(holder) if hold => {
            holder();
            true
        }
        _ => false,
    }
}

/// The present count when the level activated, once it has.
pub fn loaded_at() -> Option<u64> {
    let v = LOADED_AT.load(Ordering::Relaxed);
    (v != u64::MAX).then_some(v)
}

// ---- guest-side logic ----

/// Writes the request into options `buf` that `OPTIONS_NEW` has cleared and
/// defaulted. A campaign level is filled as the main menu's campaign start
/// (`0x23643f`) fills it for one local player; a multiplayer map as the
/// session start (`0x6ec80`) fills a local game, before the variant is
/// built into it. A path longer than the field is refused.
pub fn fill_options<M: Gm>(m: &mut M, buf: u32, req: &Request) -> bool {
    if let Some(options) = &req.options {
        return m.wr(buf, &local_options(options));
    }
    let path = req.scenario.as_bytes();
    if path.len() >= OPT_PATH_LEN as usize || path.contains(&0) {
        return false;
    }
    let mut field = vec![0u8; OPT_PATH_LEN as usize];
    field[..path.len()].copy_from_slice(path);
    let common = m.set_u32(buf + OPT_CAMPAIGN, req.campaign)
        && m.set_u32(buf + OPT_MAP, req.map)
        && m.wr(buf + OPT_PATH, &field);
    common
        && match req.kind {
            Kind::Campaign => {
                m.set_u32(buf + OPT_MODE, MODE_CAMPAIGN)
                    && m.set_u16(buf + OPT_DIFFICULTY, req.difficulty.index())
                    && m.wr(buf + OPT_SPLIT, &[u8::from(local_players() > 1)])
                    && m.wr(buf + OPT_SINGLE, &[u8::from(local_players() == 1)])
            }
            Kind::Multiplayer => {
                m.set_u32(buf + OPT_MODE, MODE_MULTIPLAYER)
                    && m.wr(buf + OPT_SESSION, &[1])
                    && m.set_u32(buf + OPT_VARIANT_INDEX, u32::MAX)
            }
        }
}

/// A recorded options block as it is queued: the session kind byte
/// (`OPT_SESSION`) says a local game wherever the game was played, so the
/// game loads as the menu's own start loads it, with no session or network
/// to join. A campaign's byte is 0 (`OPTIONS_NEW`'s) and stays 0. Every
/// other byte is the recorded one.
pub fn local_options(options: &[u8]) -> Vec<u8> {
    let mut out = options.to_vec();
    if let Some(kind) = out.get_mut(OPT_SESSION as usize)
        && *kind != 0
    {
        *kind = 1;
    }
    out
}

/// One step of building the options, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `OPTIONS_NEW`, the block in ESI.
    New,
    /// [`fill_options`].
    Fill,
    /// `VARIANT_DEFAULTS(options + OPT_VARIANT, GAME_TYPE_SLAYER)`.
    Variant,
    /// `OPTIONS_PLAYERS(n, options)` after the mode is written, `n` the
    /// [`local_players`].
    Players,
    /// `OPTIONS_CHECK(options)`, reported only.
    Check,
    /// `OPTIONS_QUEUE`, the block in EAX.
    Queue,
}

/// The steps for `req`: a recorded block is written and queued, with no
/// defaults built under it; any other request builds its options
/// ([`steps`]).
pub fn steps_for(req: &Request) -> Vec<Step> {
    if req.options.is_some() {
        vec![Step::Fill, Step::Queue]
    } else {
        steps(req.kind)
    }
}

/// The steps for `kind`.
pub fn steps(kind: Kind) -> Vec<Step> {
    match kind {
        Kind::Campaign => vec![Step::New, Step::Fill, Step::Players, Step::Check, Step::Queue],
        Kind::Multiplayer => vec![
            Step::New, Step::Fill, Step::Variant, Step::Players, Step::Check, Step::Queue,
        ],
    }
}

/// Apply match settings to the System Link lobby's default variant.
pub fn configured_variant(
    raw: &[u8],
    settings: &[(u32, i32)],
) -> std::result::Result<variants::GameVariant, String> {
    let mut v = variants::GameVariant::from_bytes(raw).map_err(|e| e.to_string())?;
    for &(id, value) in settings {
        v.set(variants::SettingId(id), value).map_err(|e| format!("setting {id} = {value}: {e}"))?;
    }
    Ok(v)
}

/// A guest call: target, stack arguments (first argument first), and EAX
/// and ESI when the callee takes them there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestCall {
    pub target: u32,
    pub args: Vec<u32>,
    pub eax: Option<u32>,
    pub esi: Option<u32>,
}

/// The guest call for a step; `None` for [`Step::Fill`], which is ours.
pub fn call_of(step: Step, buf: u32) -> Option<GuestCall> {
    let (target, args, eax, esi) = match step {
        Step::New => (OPTIONS_NEW, vec![], None, Some(buf)),
        Step::Fill => return None,
        Step::Variant => (VARIANT_DEFAULTS, vec![buf + OPT_VARIANT, GAME_TYPE_SLAYER], None, None),
        Step::Players => (OPTIONS_PLAYERS, vec![local_players(), buf], None, Some(buf)),
        Step::Check => (OPTIONS_CHECK, vec![buf], None, None),
        Step::Queue => (OPTIONS_QUEUE, vec![], Some(buf), None),
    };
    Some(GuestCall { target, args, eax, esi })
}

/// Records the level boot's writes instead of making them.
#[derive(Default)]
struct Writes(Vec<(u32, Vec<u8>)>);

impl crate::layout_glue::Gm for Writes {
    fn rd(&self, _: u32, _: &mut [u8]) -> bool {
        false
    }
    fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
        self.0.push((addr, data.to_vec()));
        true
    }
}

/// The level boot's steps for `req` as guest-call steps over an options
/// block at offset 0 (`call_of` with the block's address
/// given at the call). `None` when the options can't hold the request.
pub fn game_steps(req: &Request) -> Option<Vec<GameStep>> {
    let call = |target: u32, args: Vec<Arg>, eax: Option<Arg>, esi: Option<Arg>, report| {
        GameStep::Call {
            target,
            args,
            eax,
            esi,
            report,
        }
    };
    let opts = Arg::Options(0);
    let mut out = Vec::new();
    for step in steps_for(req) {
        let s = match step {
            Step::New => call(OPTIONS_NEW, vec![], None, Some(opts), None),
            Step::Fill => {
                let mut w = Writes::default();
                if !fill_options(&mut w, 0, req) {
                    return None;
                }
                out.extend(
                    w.0.into_iter()
                        .map(|(offset, bytes)| GameStep::Write { offset, bytes }),
                );
                continue;
            }
            Step::Variant if let Some(variant) = &req.variant => {
                out.push(GameStep::Write {
                    offset: OPT_VARIANT,
                    bytes: variant.record.bytes().to_vec(),
                });
                continue;
            }
            Step::Variant => call(
                VARIANT_DEFAULTS,
                vec![
                    Arg::Options(OPT_VARIANT),
                    Arg::Value(GAME_TYPE_SLAYER),
                ],
                None,
                None,
                None,
            ),
            Step::Players => call(
                OPTIONS_PLAYERS,
                vec![Arg::Value(local_players()), opts],
                None,
                Some(opts),
                None,
            ),
            Step::Check => call(OPTIONS_CHECK, vec![opts], None, None, Some("check")),
            Step::Queue => call(OPTIONS_QUEUE, vec![], Some(opts), None, None),
        };
        out.push(s);
    }
    Some(out)
}

/// The active game's options mode (1 campaign, 2 multiplayer), once
/// activation has set the globals' active byte. Cheap: for per-tick hooks.
pub fn active_mode<M: Gm>(m: &M) -> Option<u32> {
    let g = m.u32(GAME_GLOBALS).filter(|g| *g != 0)?;
    if m.u8(g + GLOBALS_ACTIVE)? == 0 {
        return None;
    }
    m.u32(g + GLOBALS_OPTIONS + OPT_MODE)
}

/// The active game's mode and scenario path, once activation has set the
/// globals' active byte.
pub fn active_game<M: Gm>(m: &M) -> Option<(u32, String)> {
    let g = m.u32(GAME_GLOBALS).filter(|g| *g != 0)?;
    if m.u8(g + GLOBALS_ACTIVE)? == 0 {
        return None;
    }
    let o = g + GLOBALS_OPTIONS;
    let mut p = vec![0u8; OPT_PATH_LEN as usize];
    if !m.rd(o + OPT_PATH, &mut p) {
        return None;
    }
    p.truncate(p.iter().position(|c| *c == 0).unwrap_or(p.len()));
    Some((m.u32(o + OPT_MODE)?, String::from_utf8_lossy(&p).into_owned()))
}

/// Whether the game that activated is the level we wait for: the request's
/// scenario, or with no request any game that is not the main menu.
pub fn is_wanted(req: Option<&Request>, mode: u32, path: &str) -> bool {
    match req {
        Some(r) => path.eq_ignore_ascii_case(&r.scenario),
        None => mode != MODE_MAINMENU,
    }
}

/// The last part of a scenario path.
fn short(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

// ---- hooks ----

/// Installs the main-menu replacement when `req` is given, and adds the
/// activation mark to `registry` when `req` is given or `watch`
/// (`H2_PERF_FROM=level`).
pub fn install(
    rt: &runtime::Runtime,
    registry: &mut hooks::Registry,
    req: Option<Request>,
    watch: bool,
    show_campaign_loading: bool,
    local_profile: bool,
) -> Result<()> {
    if req.is_none() && !watch {
        return Ok(());
    }
    let req = req.map(Arc::new);
    registry
        .add(&LoadedMark(req.clone()))
        .map_err(|e| anyhow::anyhow!("level boot: {e}"))?;
    let Some(req) = req else { return Ok(()) };
    if req.is_main_menu() {
        // The game's own first menu request loads it; the loaded mark
        // above is its activation (and an editor game's hold).
        logging::info!(target: "level_boot", "main menu: the game's own menu start loads {}", req.scenario);
        return Ok(());
    }
    rt.memory().map_zeroed(BUFFER, 0x2000, Permissions::RW)?;
    let editor = editor();
    if loading_widget::eligible(&req, show_campaign_loading, editor, local_profile) {
        rt.memory().set_u8(REQUEST_TAKEN, loading_widget::ARMED)?;
        logging::info!(target: "level_boot", "widget: armed for {} (waiting for the shell's root-screen request at 0x1484df)", req.name);
        registry.add(&loading_widget::CampaignWidget(req, local_profile))
            .map_err(|e| anyhow::anyhow!("campaign loading widget: {e}"))?;
        return Ok(());
    }
    let Some(menu) = rt.resolve_original(REQUEST_MAINMENU).map(Arc::new) else {
        logging::warn!(target: "level_boot", "no generated entry at {REQUEST_MAINMENU:#x}; hook skipped");
        return Ok(());
    };
    registry
        .add(&MenuRequest { request: req, original: menu })
        .map_err(|e| anyhow::anyhow!("level boot menu: {e}"))?;
    Ok(())
}

/// Replaces the first main-menu request in the feature plan. Sharing the
/// registry chain lets `frame-items` observe both sides of this call.
struct MenuRequest {
    request: Arc<Request>,
    original: Arc<OriginalHandler>,
}

impl hooks::Feature for MenuRequest {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new("level-boot-menu", "Start the requested level at the menu transition")
            .always_on()
            .doc("docs/apps/app/level-boot.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> std::result::Result<(), hooks::BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        let request = Arc::clone(&self.request);
        let original = Arc::clone(&self.original);
        b.raw().implement(
            &guest_layout::points::LOOP_TRANSITION_MAP,
            "start the requested level",
            move |cpu, ctx, _| {
                if !take_level_request(&mut ctx.runtime().memory())? {
                    return Ok(original.invoke(cpu, ctx, REQUEST_MAINMENU));
                }
                request_level(cpu, ctx, Arc::clone(&request))
            },
        );
        Ok(())
    }
}

/// The activation mark (`level-boot`), a listener on the `game` bridge's
/// start: the first time a game starts, if it is the wanted level (or any
/// level with no request), the present count is [`loaded_at`]. It shares
/// activation with Live telemetry's match start.
pub struct LoadedMark(pub Option<Arc<Request>>);

impl hooks::Feature for LoadedMark {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new("level-boot", "Level boot loaded mark").doc("docs/apps/app/level-boot.md")
    }
    fn build(&self, b: &mut hooks::Builder) -> std::result::Result<(), hooks::BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        loading_widget::declare_profile_calls(b);
        let req = self.0.clone();
        b.game().on_start("loaded mark", move |o| {
            if loaded_at().is_some() {
                return;
            }
            let found = active_game(&*o.guest());
            match found {
                Some((mode, path)) if is_wanted(req.as_deref(), mode, &path) => {
                    let n = crate::presents::presents();
                    LOADED_AT.store(n, Ordering::Relaxed);
                    timeline::launch::mark("level loaded");
                    let holder = HOLDER.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if hold_loaded(hold_requested(), holder.as_ref()) {
                        logging::info!(target: "level_boot", "editor hold: paused at present {n}");
                    }
                    logging::info!(target: "level_boot", "{} loaded at present {n}", short(&path));
                }
                Some((MODE_MAINMENU, _)) if req.is_some() && loading_widget::awaiting_campaign(&o.guest()) => {}
                Some((mode, path)) if req.is_some() => {
                    eprintln!("{}", not_requested_note(short(&path), mode, vfs::write_failures()))
                }
                _ => {}
            }
        });
        // `LOADED_AT` is a host-side mark for perf sessions; the game never
        // reads it.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// The line for a game that activated in place of the requested level. The
/// game drops back to the main menu when the level's load fails (retail
/// does the same), and the request is made once, so the run never reaches
/// the level; a failed host data write (a full disk) is the usual cause and
/// is named.
fn not_requested_note(name: &str, mode: u32, write_failures: u64) -> String {
    let mut note = format!("level boot: {name} activated (mode {mode}), not the requested level");
    if write_failures > 0 {
        note.push_str(&format!(
            "; {write_failures} host data write(s) failed (a full disk?), so the level's load most likely failed"
        ));
    }
    note
}

/// In place of the first `request_mainmenu(reason)`: run [`steps`] on the
/// options at [`BUFFER`], then return as the original does (`ret 4`, ESI
/// preserved; the game's functions preserve the other callee-saved
/// registers).
fn request_level(cpu: &mut CpuAbi, ctx: &mut ExecCtx, req: Arc<Request>) -> Result<TransferAbi, GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let mem = rt.memory();
    let ret_pc = mem.u32(cpu.esp)?;
    let reason = mem.u32(cpu.esp.wrapping_add(4))?;
    drop(mem);
    timeline::launch::mark("level requested");
    logging::info!(
        target: "level_boot", "requesting {} {} (scenario {}, campaign {}, map {}; in place of the main menu, reason {reason})",
        req.name,
        req.game(),
        req.scenario,
        req.campaign as i32,
        req.map as i32
    );
    let entry = Entry { ret_pc, esp: cpu.esp, esi: cpu.esi };
    let todo = steps_for(&req).into();
    run_from(cpu, ctx, req, todo, entry)
}

/// The caller's state at the hook.
#[derive(Clone, Copy)]
struct Entry {
    ret_pc: u32,
    esp: u32,
    esi: u32,
}

fn run_from(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    req: Arc<Request>,
    mut todo: VecDeque<Step>,
    entry: Entry,
) -> Result<TransferAbi, GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let mut mem = rt.memory();
    while let Some(step) = todo.pop_front() {
        let written = match step {
            Step::Fill => Some(fill_options(&mut *mem, BUFFER, &req)),
            Step::Variant => req.variant.as_ref().map(|variant| {
                Gm::wr(&mut *mem, BUFFER + OPT_VARIANT, variant.record.bytes())
            }),
            _ => None,
        };
        if let Some(written) = written {
            if !written {
                // The hook is spent, so this reaches the original.
                logging::warn!(target: "level_boot", "could not write the options; loading the main menu");
                cpu.esi = entry.esi;
                cpu.esp = entry.esp;
                return Ok(TransferAbi::jump(REQUEST_MAINMENU));
            }
            continue;
        }
        let Some(GuestCall { target, args, eax, esi }) = call_of(step, BUFFER) else { continue };
        {
            use guest_layout::entry::live_in;
            let set = if eax.is_some() { live_in::EAX } else { 0 } | if esi.is_some() { live_in::ESI } else { 0 };
            live_in::check(&format!("level boot {step:?}"), target, set);
        }
        for a in args.iter().rev() {
            cpu.esp = cpu.esp.wrapping_sub(4);
            mem.set_u32(cpu.esp, *a)?;
        }
        if let Some(v) = eax {
            cpu.eax = v;
        }
        if let Some(v) = esi {
            cpu.esi = v;
        }
        return ctx.call_guest(cpu, &mut mem, target, move |cpu, ctx| {
            match step {
                Step::Check if cpu.eax & 0xff != 0 => logging::info!(target: "level_boot", "the game's options check passes"),
                Step::Check => logging::info!(
                    target: "level_boot", "the game's options check (0x138180) rejects the options; queueing them anyway"
                ),
                Step::Queue => {
                    logging::info!(target: "level_boot", "options queued");
                    cpu.esi = entry.esi;
                    cpu.esp = entry.esp.wrapping_add(8);
                    return Ok(TransferAbi::ret(entry.ret_pc));
                }
                _ => {}
            }
            run_from(cpu, ctx, req, todo, entry)
        });
    }
    // Not reached: the last step is the queue.
    cpu.esi = entry.esi;
    cpu.esp = entry.esp.wrapping_add(8);
    Ok(TransferAbi::ret(entry.ret_pc))
}

/// An installed Firefight kit package: its request and the base map's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kit {
    pub request: Request,
    /// The base map's list name (`Firefight · Lockout` is `Lockout`).
    pub base: String,
}

/// The installed Firefight kit package `name` names, as the lobby's map
/// select lists it: by its package directory (`firefight-<map>`, as
/// `h2 firefight kit` installs it), its list name (`Firefight · <map>`) or
/// its short alias (`m-…`, [`crate::map_select::Map::short_name`]). The
/// request is its map list slot.
pub fn kit(name: &str) -> Option<Kit> {
    let catalogue = crate::map_select::current()?;
    let map = kit_map_named(catalogue.all(), name)?;
    Some(Kit {
        request: Request {
            name: map.short_name(),
            // The game options' scenario path for a package is its slot path.
            scenario: map.path.clone(),
            campaign: u32::MAX,
            map: map.id,
            difficulty: Difficulty::Normal,
            kind: Kind::Multiplayer,
            variant: None,
            options: None,
        },
        base: crate::lobby_start::kit_base(&map.name)?.to_owned(),
    })
}

/// [`kit`]'s request alone.
pub fn kit_request(name: &str) -> Option<Request> {
    kit(name).map(|k| k.request)
}

/// Every installed kit package as `game.levels` names it: `firefight-<base>`
/// (the base lower case, without spaces) and its slot path.
pub fn kit_names() -> Vec<(String, String)> {
    let Some(catalogue) = crate::map_select::current() else {
        return Vec::new();
    };
    let mut kits: Vec<_> = catalogue
        .all()
        .filter_map(|m| {
            let base = crate::lobby_start::kit_base(&m.name)?;
            let base: String = base
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            Some((format!("firefight-{base}"), m.path.clone()))
        })
        .collect();
    kits.sort();
    kits.dedup();
    kits
}

/// The kit map among `maps` that `name` names ([`kit`]).
pub fn kit_map_named<'a>(
    mut maps: impl Iterator<Item = &'a crate::map_select::Map>,
    name: &str,
) -> Option<&'a crate::map_select::Map> {
    let name = name.trim().trim_end_matches(".map");
    let lower = name.to_ascii_lowercase();
    let dir_base = lower.strip_prefix("firefight-");
    maps.find(|m| {
        crate::lobby_start::kit_base(&m.name).is_some_and(|base| {
            m.name.eq_ignore_ascii_case(name)
                || m.short_name().eq_ignore_ascii_case(name)
                || dir_base.is_some_and(|d| crate::lobby_start::same_map(base, d))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;


    #[test]
    fn lab_import_scope_requires_a_matching_disc_header() {
        let levels = [DiscLevel {
            name: "03a_oldmombasa".into(),
            scenario: r"scenarios\solo\03a_oldmombasa\03a_oldmombasa".into(),
            kind: Kind::Campaign,
        }];
        for name in ["03a_oldmombasa", "Halo2/03A_OLDMOMBASA.map", &levels[0].scenario] {
            assert!(names_disc_level(&levels, name), "{name}");
        }
        for name in ["halo1/03a_oldmombasa", "halo3_03a_oldmombasa", "a30", "halo2/missing"] {
            assert!(!names_disc_level(&levels, name), "{name}");
        }
        assert!(!names_disc_level(&[], "03a_oldmombasa"));
    }

    #[test]
    fn a_stock_variant_takes_its_time_and_score_limits() {
        let mut req = mp_request();
        req.set_stock_variant(Some("Slayer"), Some(0), Some(0)).unwrap();
        let rec = &req.variant.as_ref().unwrap().record;
        assert_eq!(rec.get(variants::SettingId(10)), Some(0));
        assert_eq!(rec.get(variants::SettingId(2)), Some(0));
        let mut ctf = mp_request();
        ctf.set_stock_variant(Some("ctf"), Some(600), None).unwrap();
        let rec = &ctf.variant.as_ref().unwrap().record;
        assert_eq!(rec.get(variants::SettingId(10)), Some(600));
        assert!(mp_request().set_stock_variant(Some("nonsense"), None, None).is_err());
        let mut campaign = mp_request();
        campaign.kind = Kind::Campaign;
        assert!(campaign.set_stock_variant(None, Some(0), None).is_err());
    }

    #[test]
    fn editor_mode_holds_the_loaded_level_only_when_asked() {
        let ran = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = Arc::clone(&ran);
        let holder: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        assert!(!hold_loaded(false, Some(&holder)), "no hold asked");
        assert!(!hold_loaded(true, None), "nothing to hold with");
        assert_eq!(ran.load(Ordering::SeqCst), 0);
        assert!(hold_loaded(true, Some(&holder)));
        assert_eq!(ran.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_mission_needs_a_campaign_level_and_the_features_its_settings_use() {
        let mut req = Request {
            name: "03a_oldmombasa".into(),
            scenario: "scenarios\\solo\\03a_oldmombasa\\03a_oldmombasa".into(),
            campaign: 1,
            map: 301,
            difficulty: Difficulty::Normal,
            kind: Kind::Campaign,
            variant: None,
            options: None,
        };
        let plain = cl::Setup::default();
        let skulls = cl::Setup { skulls: vec![0], ..plain.clone() };
        let ends = cl::Setup { end: Some("tv_end".into()), ..plain.clone() };
        assert!(mission_plays(&req, &skulls, &|_| true).is_ok());
        assert!(mission_plays(&req, &plain, &|_| false).is_ok(), "nothing to apply");
        for (setup, off) in [
            (&skulls, crate::skulls::FEATURE),
            (&skulls, crate::campaigns::FEATURE),
            (&ends, crate::campaign_menu::mission::FEATURE),
        ] {
            let why = mission_plays(&req, setup, &|f| f != off).unwrap_err().to_string();
            assert!(why.contains(&format!("need {off};")), "{why}");
        }
        assert!(mission_plays(&req, &ends, &|f| f != crate::skulls::FEATURE).is_ok());
        req.kind = Kind::Multiplayer;
        let why = mission_plays(&req, &skulls, &|_| true).unwrap_err().to_string();
        assert!(why.contains("campaign level"), "{why}");
    }

    #[test]
    fn level_menu_replacement_chains_with_frame_item_observers() {
        let mut dispatch = runtime::Dispatch::default();
        let entries = crate::frame_items::ITEMS.iter().map(|(point, _)| point.base);
        for addr in entries.chain([guest_layout::points::GAME_ACTIVATE.base]) {
            dispatch
                .register_generated_rust(addr, |_, _, _| Ok(TransferAbi::stop(0)))
                .unwrap();
        }
        let rt = runtime::Runtime::new(runtime::Guest::new(), dispatch);
        let request = Request {
            name: "Ascension".into(),
            scenario: "scenarios\\multi\\ascension\\ascension".into(),
            campaign: u32::MAX,
            map: u32::MAX,
            difficulty: Difficulty::Normal,
            kind: Kind::Multiplayer,
            variant: None,
            options: None,
        };
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        crate::frame_items::install(&mut registry).unwrap();
        install(&rt, &mut registry, Some(request), false, false, false).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let chain = &plan.chains[&REQUEST_MAINMENU];
        assert_eq!(chain.observe_before.len(), 1, "frame item starts before the menu handler");
        assert_eq!(chain.observe_after.len(), 1, "frame item closes after the menu handler");
        assert_eq!(chain.implement.as_ref().unwrap().feature, "level-boot-menu");
        let installed = plan.install(&rt).unwrap();
        assert!(installed.off.is_empty(), "{:?}", installed.off);
    }

    #[test]
    fn a_menu_in_place_of_the_level_names_failed_writes() {
        let plain = not_requested_note("mainmenu", 3, 0);
        assert_eq!(plain, "level boot: mainmenu activated (mode 3), not the requested level");
        let full = not_requested_note("mainmenu", 3, 2);
        assert!(full.starts_with(&plain) && full.contains("2 host data write(s) failed"));
    }

    #[test]
    fn a_restored_direct_start_leaves_the_next_menu_request_to_retail() {
        let mut recorded = runtime::Guest::new();
        recorded.map_zeroed(BUFFER, 0x2000, Permissions::RW).unwrap();
        assert!(take_level_request(&mut recorded).unwrap());
        // The retail options constructor can clear the complete options block.
        recorded.write_bytes(BUFFER, &vec![0; OPTIONS_SIZE as usize], 1).unwrap();
        let pages = recorded.read::<0x2000>(BUFFER).unwrap();

        let mut restored = runtime::Guest::new();
        restored.map_zeroed(BUFFER, 0x2000, Permissions::RW).unwrap();
        restored.write_bytes(BUFFER, &pages, 1).unwrap();
        assert!(!take_level_request(&mut restored).unwrap());
    }

    #[test]
    fn provisioned_disc_maps_use_the_level_callbacks() {
        // An Xbox v8 header and an empty tag index, with no retail data.
        let mut map = [0u8; 0x820];
        map[..4].copy_from_slice(b"daeh");
        for (offset, value) in [
            (4, 8u32), (8, 0x820), (0x10, 0x800), (0x14, 0x20),
            (0x140, 1), (0x800, 0x8000_0020), (0x808, 0x8000_0020),
            (0x80c, u32::MAX), (0x810, u32::MAX),
        ] {
            map[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        map[0x120..0x12e].copy_from_slice(b"02.09.27.09809");
        map[0x1bc..0x1c0].copy_from_slice(b"test");
        map[0x7fc..0x800].copy_from_slice(b"toof");
        map[0x81c..].copy_from_slice(b"sgat");

        let disc = std::env::temp_dir().join(format!("h2-level-disc-{}", std::process::id()));
        let maps = disc.join("MAPS");
        std::fs::create_dir_all(&maps).unwrap();
        std::fs::write(maps.join("one.MAP"), map).unwrap();
        std::fs::write(maps.join("two.map"), map).unwrap();
        std::fs::write(maps.join("bad.map"), b"invalid cache").unwrap();
        std::fs::write(maps.join("not-a-map.txt"), map).unwrap();

        let levels = disc_levels(&disc).unwrap();
        assert_eq!(levels.len(), 2);
        assert!(levels.iter().all(|level| level.scenario == "test" && level.kind == Kind::Multiplayer));
        assert!(levels.iter().any(|level| level.name == "one"));
        let mut visits = 0;
        for_each_map(&disc, |_, _, _, _| {
            visits += 1;
            false
        }).unwrap();
        assert_eq!(visits, 1);

        // Reading headers must not make a corrupt selected map launchable.
        map[0x81c] = 0;
        std::fs::write(maps.join("broken.map"), map).unwrap();
        let headers = launch_levels(&disc).unwrap();
        assert_eq!(headers.len(), 3);
        assert_eq!(disc_levels(&disc).unwrap().len(), 2);
        let start = |name| resolve_from(&disc, &headers, None, name, Difficulty::Normal);
        assert_eq!(start("ONE").unwrap().scenario, "test");
        assert!(start("broken").unwrap_err().to_string().contains("broken"));
        std::fs::remove_dir_all(&disc).unwrap();
    }

    /// A sparse byte map standing in for guest memory; unwritten bytes read
    /// as absent.
    #[derive(Default)]
    struct Fake(BTreeMap<u32, u8>);
    impl Gm for Fake {
        fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
            for (i, b) in out.iter_mut().enumerate() {
                match self.0.get(&(addr + i as u32)) {
                    Some(v) => *b = *v,
                    None => return false,
                }
            }
            true
        }
        fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
            for (i, b) in data.iter().enumerate() {
                self.0.insert(addr + i as u32, *b);
            }
            true
        }
    }

    pub fn request(difficulty: Difficulty) -> Request {
        Request {
            name: "03a_oldmombasa".into(),
            scenario: r"scenarios\solo\03a_oldmombasa\03a_oldmombasa".into(),
            campaign: 1,
            map: 7,
            difficulty,
            kind: Kind::Campaign,
            variant: None,
            options: None,
        }
    }

    pub fn mp_request() -> Request {
        Request {
            name: "ascension".into(),
            scenario: r"scenarios\multi\ascension\ascension".into(),
            campaign: u32::MAX,
            map: 80,
            difficulty: Difficulty::Normal,
            kind: Kind::Multiplayer,
            variant: None,
            options: None,
        }
    }

    /// Options as `OPTIONS_NEW` leaves them for our purposes: every byte
    /// present (`0xcc` stands in for its defaults), mode 1, ids -1.
    fn defaulted(m: &mut Fake, buf: u32) {
        m.wr(buf, &vec![0xcc; OPTIONS_SIZE as usize]);
        m.set_u32(buf + OPT_MODE, MODE_CAMPAIGN);
        m.set_u32(buf + OPT_CAMPAIGN, u32::MAX);
        m.set_u32(buf + OPT_MAP, u32::MAX);
    }

    fn path_at(m: &Fake, at: u32) -> String {
        let mut p = vec![0; OPT_PATH_LEN as usize];
        assert!(m.rd(at, &mut p));
        p.truncate(p.iter().position(|c| *c == 0).unwrap());
        String::from_utf8(p).unwrap()
    }

    /// A recorded multiplayer game's options: every byte set, as an online
    /// game that was played on a public session left them.
    fn recorded_block() -> Vec<u8> {
        let mut block = vec![0x5a; OPTIONS_SIZE as usize];
        let put = |block: &mut Vec<u8>, at: u32, bytes: &[u8]| {
            block[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
        };
        put(&mut block, OPT_MODE, &MODE_MULTIPLAYER.to_le_bytes());
        put(&mut block, OPT_SESSION, &[2]);
        put(&mut block, OPT_CAMPAIGN, &u32::MAX.to_le_bytes());
        put(&mut block, OPT_MAP, &80u32.to_le_bytes());
        let mut path = vec![0u8; OPT_PATH_LEN as usize];
        let name = br"scenarios\multi\ascension\ascension";
        path[..name.len()].copy_from_slice(name);
        put(&mut block, OPT_PATH, &path);
        put(&mut block, OPT_DIFFICULTY, &2u16.to_le_bytes());
        block
    }

    #[test]
    fn the_recorded_options_are_queued_byte_for_byte_with_the_mode_set_to_local() {
        let block = recorded_block();
        let req = Request::recorded(&block).unwrap();
        assert_eq!(
            (req.name.as_str(), req.kind, req.campaign, req.map, req.difficulty),
            ("ascension", Kind::Multiplayer, u32::MAX, 80, Difficulty::Heroic)
        );
        // Nothing is built under the block: it is written, then queued.
        assert_eq!(steps_for(&req), [Step::Fill, Step::Queue]);

        let mut m = Fake::default();
        assert!(fill_options(&mut m, BUFFER, &req));
        let mut got = vec![0; OPTIONS_SIZE as usize];
        assert!(m.rd(BUFFER, &mut got));
        let mut want = block.clone();
        want[OPT_SESSION as usize] = 1;
        assert_eq!(got, want);
        assert_eq!(
            got.iter().zip(&block).filter(|(a, b)| a != b).count(),
            1,
            "only the session kind byte differs from the recorded block"
        );

        // The agent API's steps carry the same bytes and queue them.
        let steps = game_steps(&req).unwrap();
        assert!(matches!(&steps[0], GameStep::Write { offset: 0, bytes } if *bytes == want));
        assert!(matches!(steps.last(), Some(GameStep::Call { target: OPTIONS_QUEUE, .. })));
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn a_campaign_blocks_session_byte_stays_as_the_recorded_game_had_it() {
        let mut block = recorded_block();
        block[OPT_MODE as usize] = MODE_CAMPAIGN as u8;
        block[OPT_SESSION as usize] = 0;
        assert_eq!(local_options(&block), block);
        assert_eq!(Request::recorded(&block).unwrap().kind, Kind::Campaign);
    }

    #[test]
    fn a_recorded_block_of_another_size_mode_or_no_scenario_is_refused() {
        let block = recorded_block();
        assert!(Request::recorded(&block[..block.len() - 1]).is_err());
        let mut longer = block.clone();
        longer.push(0);
        assert!(Request::recorded(&longer).is_err());
        let mut menu = block.clone();
        menu[OPT_MODE as usize] = MODE_MAINMENU as u8;
        assert!(Request::recorded(&menu).is_err());
        let mut nameless = block.clone();
        nameless[OPT_PATH as usize] = 0;
        assert!(Request::recorded(&nameless).is_err());
        let mut unterminated = block;
        unterminated[(OPT_PATH + OPT_PATH_LEN - 1) as usize] = b'x';
        unterminated[OPT_PATH as usize..(OPT_PATH + OPT_PATH_LEN) as usize].fill(b'x');
        assert!(Request::recorded(&unterminated).is_err());
    }

    #[test]
    fn difficulty_names_and_indices() {
        for (s, d, i) in [
            ("easy", Difficulty::Easy, 0),
            ("Normal", Difficulty::Normal, 1),
            ("HEROIC", Difficulty::Heroic, 2),
            ("legendary", Difficulty::Legendary, 3),
        ] {
            let p = Difficulty::parse(s).unwrap();
            assert_eq!((p, p.index()), (d, i), "{s}");
            assert_eq!(p.to_string(), s.to_ascii_lowercase());
        }
        assert_eq!(Difficulty::default(), Difficulty::Normal);
        assert!(Difficulty::parse("impossible").is_err());
        assert!(Difficulty::parse("").is_err());
    }

    #[test]
    fn fills_campaign_options_like_the_menu_start() {
        let mut m = Fake::default();
        defaulted(&mut m, BUFFER);
        // A stale longer path must not survive past the terminator.
        m.wr(BUFFER + OPT_PATH, &[b'x'; 0x103]);
        let r = request(Difficulty::Legendary);
        assert!(fill_options(&mut m, BUFFER, &r));
        assert_eq!(m.u32(BUFFER + OPT_MODE), Some(MODE_CAMPAIGN));
        assert_eq!(m.u32(BUFFER + OPT_CAMPAIGN), Some(1));
        assert_eq!(m.u32(BUFFER + OPT_MAP), Some(7));
        assert_eq!(path_at(&m, BUFFER + OPT_PATH), r.scenario);
        assert_eq!(m.u8(BUFFER + OPT_PATH + OPT_PATH_LEN - 1), Some(0), "the whole field is written");
        assert_eq!(m.u16(BUFFER + OPT_DIFFICULTY), Some(3));
        assert_eq!((m.u8(BUFFER + OPT_SPLIT), m.u8(BUFFER + OPT_SINGLE)), (Some(0), Some(1)));
        // Nothing past the fields we own: the next byte after the path
        // field and the tick rate keep the defaults.
        assert_eq!(m.u8(BUFFER + OPT_PATH + OPT_PATH_LEN), Some(0xcc));
        assert_eq!(m.u16(BUFFER + 6), Some(0xcccc));
        assert_eq!(m.u8(BUFFER + OPTIONS_SIZE - 1), Some(0xcc));
    }

    #[test]
    fn fills_a_local_multiplayer_game_like_the_session_start() {
        let mut m = Fake::default();
        defaulted(&mut m, BUFFER);
        let r = mp_request();
        assert!(fill_options(&mut m, BUFFER, &r));
        assert_eq!(m.u32(BUFFER + OPT_MODE), Some(MODE_MULTIPLAYER));
        assert_eq!(m.u8(BUFFER + OPT_SESSION), Some(1), "local");
        assert_eq!(m.u32(BUFFER + OPT_CAMPAIGN), Some(u32::MAX));
        assert_eq!(m.u32(BUFFER + OPT_MAP), Some(80));
        assert_eq!(path_at(&m, BUFFER + OPT_PATH), r.scenario);
        assert_eq!(m.u32(BUFFER + OPT_VARIANT_INDEX), Some(u32::MAX));
        // Campaign-only fields and the variant (built after) are untouched.
        assert_eq!(m.u16(BUFFER + OPT_DIFFICULTY), Some(0xcccc));
        assert_eq!((m.u8(BUFFER + OPT_SPLIT), m.u8(BUFFER + OPT_SINGLE)), (Some(0xcc), Some(0xcc)));
        assert_eq!(m.u8(BUFFER + OPT_VARIANT), Some(0xcc));
        assert_eq!(m.u8(BUFFER + OPT_VARIANT + VARIANT_SIZE - 1), Some(0xcc));
        assert_eq!(r.game(), "slayer");
        assert_eq!(request(Difficulty::Heroic).game(), "heroic");
    }

    #[test]
    fn the_steps_build_then_queue() {
        use Step::*;
        assert_eq!(steps(Kind::Campaign), [New, Fill, Players, Check, Queue]);
        // The variant goes into the cleared block; players after the mode
        // is written (OPTIONS_PLAYERS reads it).
        assert_eq!(steps(Kind::Multiplayer), [New, Fill, Variant, Players, Check, Queue]);
        for k in [Kind::Campaign, Kind::Multiplayer] {
            let s = steps(k);
            let at = |x| s.iter().position(|y| *y == x).unwrap();
            assert!(at(New) < at(Fill) && at(Fill) < at(Players) && at(Players) < at(Queue));
            assert_eq!(s.last(), Some(&Queue));
        }
    }

    #[test]
    fn each_step_calls_the_game_with_its_arguments() {
        let b = BUFFER;
        assert_eq!(
            call_of(Step::New, b),
            Some(GuestCall { target: OPTIONS_NEW, args: vec![], eax: None, esi: Some(b) })
        );
        assert_eq!(call_of(Step::Fill, b), None);
        assert_eq!(
            call_of(Step::Variant, b),
            Some(GuestCall {
                target: VARIANT_DEFAULTS,
                args: vec![b + OPT_VARIANT, GAME_TYPE_SLAYER],
                eax: None,
                esi: None
            })
        );
        assert_eq!(
            call_of(Step::Players, b),
            Some(GuestCall { target: OPTIONS_PLAYERS, args: vec![1, b], eax: None, esi: Some(b) })
        );
        assert_eq!(
            call_of(Step::Check, b),
            Some(GuestCall { target: OPTIONS_CHECK, args: vec![b], eax: None, esi: None })
        );
        assert_eq!(
            call_of(Step::Queue, b),
            Some(GuestCall { target: OPTIONS_QUEUE, args: vec![], eax: Some(b), esi: None })
        );
        // The variant fits in the options block.
        const { assert!(OPT_VARIANT + VARIANT_SIZE <= OPTIONS_SIZE) };
        const { assert!(OPT_VARIANT_INDEX + 4 == OPT_VARIANT) };
    }

    #[test]
    fn default_player_calls_keep_the_options_address_in_esi() {
        use guest_layout::entry::live_in;

        let direct = call_of(Step::Players, BUFFER).unwrap();
        let set = if direct.esi.is_some() { live_in::ESI } else { 0 };
        assert_eq!(live_in::missing(direct.target, set).own, 0);

        // Agent loads relocate the options block. The register and second
        // argument must both resolve to the agent's buffer.
        let opts = Arg::Options(0);
        let players = GameStep::Call {
            target: OPTIONS_PLAYERS,
            args: vec![Arg::Value(1), opts],
            eax: None,
            esi: Some(opts),
            report: None,
        };
        for req in [request(Difficulty::Normal), mp_request()] {
            assert!(game_steps(&req).unwrap().contains(&players));
        }
    }

    /// Nextest runs each test in its own process, so the setting stays here.
    #[test]
    fn split_screen_seats_the_local_players_and_marks_a_campaign_split() {
        assert!(set_local_players(0).is_err());
        assert!(set_local_players(5).is_err());
        assert_eq!(local_players(), 1);
        set_local_players(4).unwrap();
        assert_eq!(call_of(Step::Players, BUFFER).unwrap().args, vec![4, BUFFER]);
        let players = GameStep::Call {
            target: OPTIONS_PLAYERS,
            args: vec![Arg::Value(4), Arg::Options(0)],
            eax: None,
            esi: Some(Arg::Options(0)),
            report: None,
        };
        assert!(game_steps(&mp_request()).unwrap().contains(&players));
        let mut w = Writes::default();
        assert!(fill_options(&mut w, 0, &request(Difficulty::Normal)));
        assert!(w.0.contains(&(OPT_SPLIT, vec![1])));
        assert!(w.0.contains(&(OPT_SINGLE, vec![0])));
    }

    #[test]
    fn unknown_ids_stay_unset_and_long_paths_are_refused() {
        let mut m = Fake::default();
        defaulted(&mut m, BUFFER);
        let mut r = request(Difficulty::Easy);
        (r.campaign, r.map) = (u32::MAX, u32::MAX);
        assert!(fill_options(&mut m, BUFFER, &r));
        assert_eq!((m.u32(BUFFER + OPT_CAMPAIGN), m.u32(BUFFER + OPT_MAP)), (Some(u32::MAX), Some(u32::MAX)));
        assert_eq!(m.u16(BUFFER + OPT_DIFFICULTY), Some(0));
        r.scenario = "s".repeat(OPT_PATH_LEN as usize);
        let mut fresh = Fake::default();
        assert!(!fill_options(&mut fresh, BUFFER, &r));
        assert!(fresh.0.is_empty(), "nothing written");
    }

    /// Game globals at `g` whose options name `path` in `mode`.
    fn globals(m: &mut Fake, g: u32, mode: u32, path: &str, active: bool) {
        m.set_u32(GAME_GLOBALS, g);
        m.wr(g, &vec![0; 0x1200]);
        m.set_u32(g + GLOBALS_OPTIONS + OPT_MODE, mode);
        m.wr(g + GLOBALS_OPTIONS + OPT_PATH, path.as_bytes());
        m.wr(g + GLOBALS_ACTIVE, &[active as u8]);
    }

    #[test]
    fn reads_the_active_game_from_the_globals() {
        let mut m = Fake::default();
        assert_eq!(active_game(&m), None, "no globals pointer");
        m.set_u32(GAME_GLOBALS, 0);
        assert_eq!(active_game(&m), None, "null globals");
        let r = request(Difficulty::Normal);
        globals(&mut m, 0x0060_0000, MODE_CAMPAIGN, &r.scenario, false);
        assert_eq!(active_game(&m), None, "not active yet");
        m.wr(0x0060_0000 + GLOBALS_ACTIVE, &[1]);
        assert_eq!(active_game(&m), Some((MODE_CAMPAIGN, r.scenario.clone())));
    }

    #[test]
    fn waits_for_the_requested_scenario_or_any_non_menu_game() {
        let r = request(Difficulty::Normal);
        let menu = r"scenarios\ui\mainmenu\mainmenu";
        assert!(is_wanted(Some(&r), MODE_CAMPAIGN, &r.scenario));
        assert!(is_wanted(Some(&r), MODE_CAMPAIGN, &r.scenario.to_ascii_uppercase()));
        assert!(!is_wanted(Some(&r), MODE_MAINMENU, menu));
        assert!(!is_wanted(Some(&r), MODE_CAMPAIGN, r"scenarios\solo\01a_tutorial\01a_tutorial"));
        // Without a request (H2_PERF_FROM=level alone): the first game that
        // is not the main menu.
        assert!(!is_wanted(None, MODE_MAINMENU, menu));
        assert!(is_wanted(None, MODE_CAMPAIGN, r"scenarios\solo\00a_introduction\00a_introduction"));
        assert!(is_wanted(None, MODE_MULTIPLAYER, r"scenarios\multi\example\example"));
        let mp = mp_request();
        assert!(is_wanted(Some(&mp), MODE_MULTIPLAYER, &mp.scenario));
        assert!(!is_wanted(Some(&mp), MODE_MAINMENU, menu));
        assert_eq!(short(&r.scenario), "03a_oldmombasa");
    }

    #[test]
    fn perf_from_parses_presents_and_level() {
        assert_eq!(PerfFrom::parse("440"), Some(PerfFrom::Present(440)));
        assert_eq!(PerfFrom::parse(" level "), Some(PerfFrom::Level));
        assert_eq!(PerfFrom::parse("LEVEL"), Some(PerfFrom::Level));
        assert_eq!(PerfFrom::parse("menu"), None);
        assert_eq!(PerfFrom::parse(""), None);
        assert!(PerfFrom::Present(10).due(10, None));
        assert!(!PerfFrom::Present(10).due(9, Some(0)));
        // Level: never before the mark, and only from the next present.
        assert!(!PerfFrom::Level.due(5000, None));
        assert!(!PerfFrom::Level.due(830, Some(830)));
        assert!(PerfFrom::Level.due(831, Some(830)));
    }

    fn levels() -> Vec<DiscLevel> {
        let solo = ["01a_tutorial", "03a_oldmombasa", "00a_introduction"].into_iter().map(|n| DiscLevel {
            name: n.into(),
            scenario: format!(r"scenarios\solo\{n}\{n}"),
            kind: Kind::Campaign,
        });
        let multi = ["lockout", "ascension"].into_iter().map(|n| DiscLevel {
            name: n.into(),
            scenario: format!(r"scenarios\multi\{n}\{n}"),
            kind: Kind::Multiplayer,
        });
        solo.chain(multi).collect()
    }

    #[test]
    fn picks_a_level_by_file_name_or_scenario_path() {
        let l = levels();
        assert_eq!(pick(&l, "03a_oldmombasa").unwrap().name, "03a_oldmombasa");
        assert_eq!(pick(&l, "03A_OldMombasa.map").unwrap().name, "03a_oldmombasa");
        assert_eq!(pick(&l, r"scenarios\solo\01a_tutorial\01a_tutorial").unwrap().name, "01a_tutorial");
        let a = pick(&l, "Ascension").unwrap();
        assert_eq!((a.name.as_str(), a.kind), ("ascension", Kind::Multiplayer));
    }

    /// A map file whose header is `cache` and names `scenario`.
    fn header_only_map(cache: map::CacheType, name: &str, scenario: &str) -> Vec<u8> {
        use map::build::{Block, TagPayload, TagSet};
        let mut set = TagSet::new(cache, name, scenario);
        for g in [b"matg", b"scnr"] {
            set.add_group(map::FourCC(*g), None, None);
        }
        set.globals = set.add_tag(map::FourCC(*b"matg"), "globals", TagPayload::Built(Block::zeroed(0x284))).unwrap();
        set.scenario = set.add_tag(map::FourCC(*b"scnr"), scenario, TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
        set.build().unwrap().0
    }

    #[test]
    fn the_main_menu_is_a_level_the_games_own_menu_start_loads() {
        for n in ["mainmenu", "MainMenu.map", "halo2/mainmenu", r"halo2\mainmenu.map", " mainmenu "] {
            assert!(names_main_menu(n), "{n}");
        }
        for n in ["halo1/mainmenu", "mainmenu2", "ascension", "", r"ui\mainmenu\mainmenu"] {
            assert!(!names_main_menu(n), "{n}");
        }
        let dir = std::env::temp_dir().join(format!("h2-main-menu-request-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let maps = dir.join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        // No mainmenu.map: refused, saying so.
        let e = main_menu_request(&dir, Difficulty::Normal).unwrap_err().to_string();
        assert!(e.contains("no main menu map"), "{e}");
        let menu = r"scenarios\ui\mainmenu\mainmenu";
        std::fs::write(maps.join("mainmenu.map"), header_only_map(map::CacheType::MainMenu, "mainmenu", menu)).unwrap();
        let r = resolve_from(&dir, &[], None, "halo2/mainmenu", Difficulty::Normal).unwrap();
        assert_eq!((r.name.as_str(), r.scenario.as_str(), r.campaign, r.map), ("mainmenu", menu, u32::MAX, u32::MAX));
        assert!(r.is_main_menu());
        assert!(!r.is_campaign_mission());
        assert!(request(Difficulty::Normal).is_campaign_mission());
        assert!(!mp_request().is_campaign_mission());
        assert_eq!(r.game(), "main menu");
        assert_eq!(resolve_from(&dir, &[], None, "mainmenu", Difficulty::Heroic).unwrap().scenario, menu);
        // Its activation is the wanted game: the loaded mark and the editor hold.
        assert!(is_wanted(Some(&r), MODE_MAINMENU, menu));
        assert!(!is_wanted(Some(&r), MODE_CAMPAIGN, r"scenarios\solo\01a_tutorial\01a_tutorial"));
        // A level is never the main menu, and has no variant.
        assert!(!request(Difficulty::Normal).is_main_menu());
        assert!(r.clone().set_variant("x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_tags_level_needs_a_map_or_a_store_manifest_under_a_plain_name() {
        let dir = std::env::temp_dir().join(format!("h2-tags-request-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let none = |name| tags_request(Some(&dir), Some(&dir), name, Difficulty::default());
        assert_eq!(none("gapeland"), None);
        assert_eq!(none(""), None);
        assert_eq!(none(r"..\gapeland"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_map_pack_map_boots_from_its_content_package_slot() {
        let dir = std::env::temp_dir().join(format!("h2-mappack-request-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("c");
        // Package 2, Sanctuary: the record names the scenario, the id is the slot's.
        let pkg = root.join("4d53006400000201");
        std::fs::create_dir_all(&pkg).unwrap();
        let v3 = content::patch_lvl::testing::v3_record(r"scenarios\multi\deltatap\deltatap", 0x4242, 7);
        std::fs::write(pkg.join("patch.lvl"), content::patch_lvl::v2_from_v3(&v3).unwrap()).unwrap();
        // Content that is not the Map Pack's is not offered.
        let other = root.join("4d53006400010001");
        std::fs::create_dir_all(&other).unwrap();
        let v3 = content::patch_lvl::testing::v3_record(r"scenarios\multi\mod\mod", 0x99, 7);
        std::fs::write(other.join("patch.lvl"), content::patch_lvl::v2_from_v3(&v3).unwrap()).unwrap();

        let get = |n: &str, copy: Option<&Path>| map_pack_request_in(&root, copy, n, Difficulty::default());
        let r = get("deltatap", None).unwrap();
        assert_eq!(r.scenario, r"t:\$C\4d53006400000201\deltatap");
        assert_eq!((r.map, r.campaign, r.kind, r.name.as_str()), (0x4242, u32::MAX, Kind::Multiplayer, "deltatap"));
        assert_eq!(get("Sanctuary.map", None), Some(r.clone()));
        assert_eq!(get("DELTATAP", None), Some(r));
        assert_eq!(get("mod", None), None);
        assert_eq!(get("lockout", None), None);
        assert_eq!(get(r"..\deltatap", None), None);
        // A play copy in the override folder keeps the d:\maps route.
        let copies = dir.join("copies");
        std::fs::create_dir_all(&copies).unwrap();
        std::fs::write(copies.join("DeltaTap.map"), b"x").unwrap();
        assert_eq!(get("deltatap", Some(&copies)), None);
        assert_eq!(get("deltatap", Some(&dir.join("none"))).unwrap().map, 0x4242);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_store_level_boots_by_its_stem_or_its_map_name() {
        let dir = std::env::temp_dir().join(format!("h2-store-request-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::new_maps::tests::store_level(&dir, "island_ce", "multiplayer", r"levels\ce\island");
        crate::new_maps::tests::store_level(&dir, "a30", "campaign", r"levels\a30\a30");
        let get = |name| store_request(&dir, name, Difficulty::Heroic);
        let island = get("island_ce").expect("by stem");
        assert_eq!(get("ISLAND.map"), Some(island.clone()), "by its scenario's basename");
        assert_eq!((island.name.as_str(), island.scenario.as_str()), ("halo1_island_ce", r"levels\ce\halo1_island_ce"));
        assert_eq!(get("halo1_island_ce"), Some(island.clone()), "by its map name");
        assert_eq!((island.kind, island.campaign, island.map), (Kind::Multiplayer, u32::MAX, u32::MAX));
        let a30 = get("a30").unwrap();
        assert_eq!((a30.kind, a30.difficulty), (Kind::Campaign, Difficulty::Heroic));
        // A campaign level's map name has its game in it, as a multiplayer
        // level's does; the game is asked for that file.
        assert_eq!((a30.name.as_str(), a30.scenario.as_str()), ("halo1_a30", r"levels\a30\halo1_a30"));
        assert_eq!(get("halo1_a30"), Some(a30.clone()), "by its map name");
        assert_eq!(get("b30"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_the_disc_and_the_store_both_hold_must_be_qualified() {
        let dir = std::env::temp_dir().join(format!("h2-choose-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::new_maps::tests::store_level(&dir, "lockout", "multiplayer", r"levels\ce\lockout");
        crate::new_maps::tests::store_level(&dir, "bloodgulch", "multiplayer", r"levels\ce\bloodgulch");
        let l = levels();
        let root = Some(dir.as_path());

        // Bare and held by both: an error naming both qualified choices.
        let e = choose(&l, root, "Lockout").unwrap_err().to_string();
        assert!(e.contains("--level halo2/lockout"), "{e}");
        assert!(e.contains("--level halo1/lockout"), "{e}");
        // Bare and held by one: as before.
        assert!(matches!(choose(&l, root, "ascension").unwrap(), Choice::Disc(d) if d.name == "ascension"));
        assert!(matches!(choose(&l, root, "bloodgulch").unwrap(), Choice::Elsewhere(_)));
        assert!(matches!(choose(&l, None, "lockout").unwrap(), Choice::Disc(_)));
        // Qualified: the disc's, or the store's.
        assert!(matches!(choose(&l, root, "halo2/lockout").unwrap(), Choice::Disc(d) if d.name == "lockout"));
        match choose(&l, root, r"halo1\Lockout.map").unwrap() {
            Choice::Store(level) => assert_eq!(
                (level.stem.as_str(), level.folder, level.map()),
                ("lockout", "halo1", "halo1_lockout"),
                "its map name is not Halo 2's"
            ),
            other => panic!("{other:?}"),
        }
        // By its map name no disc map holds: the store's, with no qualifier.
        assert!(matches!(choose(&l, root, "halo1_lockout").unwrap(), Choice::Elsewhere(_)));
        let r = store_request(&dir, "halo1_lockout", Difficulty::default()).unwrap();
        assert_eq!(r.name, "halo1_lockout");
        assert_eq!(short(&r.scenario), "halo1_lockout");
        // A name the source lacks lists what it has.
        let e = choose(&l, root, "halo1/nope").unwrap_err().to_string();
        assert!(e.contains("bloodgulch, lockout"), "{e}");
        let e = choose(&l, root, "halo3/lockout").unwrap_err().to_string();
        assert!(e.contains("no levels"), "{e}");
        assert!(choose(&l, root, "halo2/bloodgulch").is_err(), "the disc has no bloodgulch");
        // A bare name two games' store levels share lists both choices.
        crate::new_maps::tests::store_level_in(&dir, "halo1", "shared", "multiplayer", "disc", r"levels\ce\shared");
        crate::new_maps::tests::store_level_in(&dir, "halo3", "shared", "multiplayer", "disc", r"levels\shared");
        let e = choose(&l, root, "shared").unwrap_err().to_string();
        assert!(e.contains("--level halo1/shared") && e.contains("--level halo3/shared"), "{e}");
        assert!(matches!(choose(&l, root, "halo3/shared").unwrap(), Choice::Store(s) if s.folder == "halo3"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_store_level_is_hosted_by_its_installed_catalogue_entry() {
        let dir = std::env::temp_dir().join(format!("h2-hosted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::new_maps::tests::store_level_in(&dir, "halo3", "guardian", "multiplayer", "disc", r"levels\guardian");
        let r = store_request(&dir, "halo3_guardian", Difficulty::Normal).unwrap();
        assert_eq!(r.map, u32::MAX, "the store alone has no list id");
        let slot = r"t:\$C\4d530064e27e373f\halo3_guardian";
        let hosted = |m: &str| (m == "halo3_guardian").then(|| (0x77, slot.to_owned()));
        let h = with_hosted_catalogue(r.clone(), &hosted);
        assert_eq!((h.map, h.scenario.as_str()), (0x77, slot));
        assert!(is_wanted(Some(&h), MODE_MULTIPLAYER, &slot.to_ascii_uppercase()));
        assert!(!is_wanted(Some(&h), MODE_MULTIPLAYER, r"t:\$C\4d53006400000001\halo3_guardian"));
        assert!(!is_wanted(Some(&h), MODE_MULTIPLAYER, &crate::new_maps::hosted_scenario(&h.name)));
        assert_eq!(h.name, r.name);
        let other = Request { name: "halo3_nowhere".into(), ..r.clone() };
        assert_eq!(with_hosted_catalogue(other.clone(), &hosted), other, "a map the list lacks stays as it was");
        let campaign = Request { kind: Kind::Campaign, ..r };
        assert_eq!(with_hosted_catalogue(campaign.clone(), &hosted), campaign);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_multiplayer_map_is_named_once_and_the_names_resolve() {
        let disc = ["lockout".to_string(), "ascension".to_string()];
        let store = [
            ("halo3".to_string(), "guardian".to_string()),
            ("halo1".to_string(), "lockout".to_string()),
            ("halo1".to_string(), "bloodgulch".to_string()),
        ];
        assert_eq!(
            qualified_names(&disc, &store),
            ["ascension", "halo2/lockout", "halo1/bloodgulch", "halo1/lockout", "halo3/guardian"]
        );
        assert_eq!(qualified_names(&disc, &[]), ["ascension", "lockout"]);
        // Each name picks the one level: the qualified disc name is the disc's.
        let l = levels();
        assert!(matches!(choose(&l, None, "halo2/lockout").unwrap(), Choice::Disc(d) if d.name == "lockout"));
    }

    #[test]
    fn a_bad_name_lists_the_levels() {
        let e = pick(&levels(), "03a_oldmombassa").unwrap_err().to_string();
        assert!(e.contains("03a_oldmombassa"), "{e}");
        let listed: Vec<&str> = e.lines().skip(1).map(str::trim).collect();
        assert_eq!(
            listed,
            ["campaign:", "00a_introduction", "01a_tutorial", "03a_oldmombasa", "multiplayer:", "ascension", "lockout"],
            "by kind, sorted, one per line"
        );
        assert!(pick(&[], "x").unwrap_err().to_string().contains("no campaign or multiplayer maps"));
    }

    /// A synthetic globals tag: the campaign block at `+0x170` points at
    /// one element whose level block holds `entries`.
    fn matg(entries: &[(u32, u32, &str)]) -> (Vec<u8>, BTreeMap<u32, Vec<u8>>) {
        let mut tag = vec![0u8; 0x200];
        tag[MATG_CAMPAIGN..MATG_CAMPAIGN + 4].copy_from_slice(&1u32.to_le_bytes());
        tag[MATG_CAMPAIGN + 4..MATG_CAMPAIGN + 8].copy_from_slice(&0x1000u32.to_le_bytes());
        let mut head = Vec::new();
        head.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        head.extend_from_slice(&0x2000u32.to_le_bytes());
        let mut all = Vec::new();
        for (c, m, p) in entries {
            let mut e = vec![0u8; LEVEL_SIZE];
            e[0..4].copy_from_slice(&c.to_le_bytes());
            e[4..8].copy_from_slice(&m.to_le_bytes());
            e[LEVEL_PATH..LEVEL_PATH + p.len()].copy_from_slice(p.as_bytes());
            all.extend(e);
        }
        (tag, BTreeMap::from([(0x1000, head), (0x2000, all)]))
    }

    #[test]
    fn reads_campaign_and_map_ids_from_the_globals() {
        let (tag, mem) = matg(&[
            (1, 5, r"scenarios\solo\01a_tutorial\01a_tutorial"),
            (1, 9, r"scenarios\solo\03a_oldmombasa\03a_oldmombasa"),
        ]);
        let mut read = |a: u32, n: u32| mem.get(&a).filter(|b| b.len() >= n as usize).map(|b| b[..n as usize].to_vec());
        let all = campaign_levels(&tag, &mut read);
        assert_eq!(all.len(), 2);
        assert_eq!(ids_for(&all, r"SCENARIOS\solo\03a_oldmombasa\03a_oldmombasa"), Some((1, 9)));
        assert_eq!(ids_for(&all, r"scenarios\solo\05a_deltaapproach\05a_deltaapproach"), None);
    }

    /// A synthetic globals tag with a multiplayer list at `+0x178`.
    fn mp_matg(entries: &[(u32, &str)]) -> (Vec<u8>, BTreeMap<u32, Vec<u8>>) {
        let mut tag = vec![0u8; 0x200];
        tag[MATG_MULTIPLAYER..MATG_MULTIPLAYER + 4].copy_from_slice(&1u32.to_le_bytes());
        tag[MATG_MULTIPLAYER + 4..MATG_MULTIPLAYER + 8].copy_from_slice(&0x1000u32.to_le_bytes());
        let mut elem = vec![0u8; MP_BLOCK + 8];
        elem[MP_BLOCK..MP_BLOCK + 4].copy_from_slice(&(entries.len() as u32).to_le_bytes());
        elem[MP_BLOCK + 4..MP_BLOCK + 8].copy_from_slice(&0x3000u32.to_le_bytes());
        let mut all = Vec::new();
        for (id, p) in entries {
            let mut e = vec![0u8; MP_LEVEL_SIZE];
            e[0..4].copy_from_slice(&id.to_le_bytes());
            e[MP_LEVEL_PATH..MP_LEVEL_PATH + p.len()].copy_from_slice(p.as_bytes());
            all.extend(e);
        }
        (tag, BTreeMap::from([(0x1000, elem), (0x3000, all)]))
    }

    #[test]
    fn reads_multiplayer_map_ids_from_the_globals() {
        let (tag, mem) =
            mp_matg(&[(80, r"scenarios\multi\ascension\ascension"), (81, r"scenarios\multi\lockout\lockout")]);
        let mut read = |a: u32, n: u32| mem.get(&a).filter(|b| b.len() >= n as usize).map(|b| b[..n as usize].to_vec());
        let all = multiplayer_levels(&tag, &mut read);
        assert_eq!(
            all,
            [
                (80, r"scenarios\multi\ascension\ascension".to_string()),
                (81, r"scenarios\multi\lockout\lockout".to_string())
            ]
        );
        // The campaign reader finds nothing in it, and the reverse.
        assert!(campaign_levels(&tag, &mut read).is_empty());
        let (ctag, cmem) = matg(&[(1, 5, "x")]);
        let mut cread =
            |a: u32, n: u32| cmem.get(&a).filter(|b| b.len() >= n as usize).map(|b| b[..n as usize].to_vec());
        assert!(multiplayer_levels(&ctag, &mut cread).is_empty());
    }

    #[test]
    fn a_missing_or_implausible_level_list_reads_as_empty() {
        let mut none = |_: u32, _: u32| None;
        assert!(campaign_levels(&[0; 0x10], &mut none).is_empty(), "short tag");
        assert!(campaign_levels(&vec![0; 0x200], &mut none).is_empty(), "empty block");
        let (tag, mut mem) = matg(&[(1, 1, "a")]);
        mem.get_mut(&0x1000).unwrap()[0..4].copy_from_slice(&(MAX_LEVELS + 1).to_le_bytes());
        let mut read = |a: u32, n: u32| mem.get(&a).filter(|b| b.len() >= n as usize).map(|b| b[..n as usize].to_vec());
        assert!(campaign_levels(&tag, &mut read).is_empty());
    }

    /// Against your disc: `H2_DISC=disc/halo2.iso cargo test -p boot --lib
    /// level_boot -- --ignored --nocapture`. Every campaign and multiplayer
    /// map resolves, with a map id from its level list.
    #[test]
    #[ignore = "reads the disc named by H2_DISC"]
    fn every_disc_level_resolves() {
        let disc = std::path::PathBuf::from(std::env::var("H2_DISC").expect("H2_DISC"));
        let levels = disc_levels(&disc).unwrap();
        assert!(!levels.is_empty());
        for l in &levels {
            let r = resolve(&disc, &l.name, Difficulty::Normal).unwrap();
            assert_eq!(r.kind, l.kind);
            eprintln!("{:?} {} {} campaign {} map {}", r.kind, r.name, r.scenario, r.campaign as i32, r.map as i32);
            assert_ne!(r.map, u32::MAX, "{} has no map id", r.name);
        }
    }

    /// `--level a30` with Halo 1 imported: the level of the installed
    /// campaign, with the ids the campaign hooks give its start record and
    /// the scenario path whose basename names the map the VFS serves.
    #[test]
    fn an_installed_campaign_level_resolves_by_map_or_scenario() {
        let m = content::campaign_list::CampaignManifest::parse(content::campaign_list::HALO1).unwrap();
        let retail: Vec<u32> = (0..15).map(|i| 0x65 + i).collect();
        let built = cl::build(&[m], &[1], &retail).unwrap();
        let r = campaign_request(&built, "A30.map", Difficulty::Heroic).unwrap();
        assert_eq!(
            r,
            Request {
                name: "a30".into(),
                scenario: r"scenarios\solo\a30\a30".into(),
                campaign: 2,
                map: 0x1002,
                difficulty: Difficulty::Heroic,
                kind: Kind::Campaign,
                variant: None,
                options: None,
            }
        );
        assert_eq!(campaign_request(&built, r"scenarios\solo\d40\d40", Difficulty::Easy).unwrap().map, 0x100a);
        assert!(campaign_request(&built, "03a_oldmombasa", Difficulty::Easy).is_none());
        assert!(r.scenario.len() < OPT_PATH_LEN as usize);
    }

    #[test]
    fn no_level_variable_means_no_request() {
        let disc = Path::new("/nonexistent/halo2.iso");
        assert_eq!(from_vars(disc, None, None, Some("heroic")).unwrap(), None);
        assert_eq!(from_vars(disc, None, Some("  "), None).unwrap(), None);
        // A bad difficulty is refused before the disc is read.
        let e = from_vars(disc, None, Some("03a_oldmombasa"), Some("hard")).unwrap_err().to_string();
        assert!(e.contains("unknown difficulty"), "{e}");
        assert!(from_vars(disc, None, Some("03a_oldmombasa"), None).is_err(), "no disc");
    }

    /// A match file names a kit package by its directory or its list name;
    /// the disc map it is built on and the probe are not it.
    #[test]
    fn a_firefight_match_finds_its_kit_package() {
        use crate::map_select::Map;
        let map = |id, name: &str| Map {
            id,
            name: name.into(),
            sort: 0,
            path: format!("t:\\$C\\0000000{id}\\m-{id:08x}"),
            custom: false,
            community: false,
        };
        let maps = [
            map(1, "Beaver Creek"),
            map(2, "Firefight Probe \u{b7} beavercreek"),
            map(3, "Firefight \u{b7} beavercreek"),
            map(4, "Firefight \u{b7} lockout"),
        ];
        for name in [
            "firefight-beavercreek",
            "Firefight-BeaverCreek.map",
            "Firefight \u{b7} beavercreek",
        ] {
            assert_eq!(kit_map_named(maps.iter(), name).map(|m| m.id), Some(3), "{name}");
        }
        assert_eq!(kit_map_named(maps.iter(), "M-00000003").map(|m| m.id), Some(3), "alias");
        assert!(kit_map_named(maps.iter(), "m-00000001").is_none(), "a base map is not a kit");
        assert!(kit_map_named(maps.iter(), "beavercreek").is_none());
        assert!(kit_map_named(maps.iter(), "firefight-midship").is_none());
    }
}
