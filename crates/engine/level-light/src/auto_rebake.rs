//! The background rebuild's pure parts (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebuild at launch"): which disc maps' BSPs need a bake ([`order`],
//! [`plan`], [`keeps`]) and which converted levels need their own lightmaps
//! imported again first ([`ImportSource`], [`converted`]), how much of the GPU each bake takes by the game's
//! phase ([`share_for`]) and how many bake at once ([`slots_for`]), the run's queue and progress across every BSP
//! ([`Run`]), and what the main menu's card and the level's corner line say
//! ([`card`], [`Corner`]). `game-render`'s `auto_rebake` drives them with the
//! scan, the bake's child process and the draw.
//!
//! ```text
//!  launch, BakeEnv set, setting on ──> scan every disc map's BSPs (state hash)
//!        none missing ──> nothing runs, nothing is drawn
//!        some missing ──> Run: the loaded map first, then multiplayer, then campaign
//!  per BSP: share by phase, two at once in the menus ──> rebake_job ──> ended
//!        the bakes when a level starts ──> stopped and queued first again, in order
//!  all ended ──> "Lighting updated" once
//! ```
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, RwLock};

use level_packs::lightmap_recipe::Tier;
use serde_json::{Value, json};

/// The disc's maps that hold only shared resources: never baked.
pub const SHARED_MAPS: [&str; 2] = ["shared", "single_player_shared"];

/// The plain-language reason the main menu's card gives.
pub const WHY: &str = "This version of the game bakes new lighting for every map. It runs while \
                       you are in the menus and waits while you play; maps show their original \
                       lighting until theirs is ready.";

/// The card's title while the rebuild runs, and the notice when it ends.
pub const TITLE: &str = "Updating lighting";
pub const DONE: &str = "Lighting updated";

/// How long the corner line and the done notice stay, and the fade at the end of it.
pub const SHOW_SECONDS: f64 = 4.0;
pub const FADE_SECONDS: f64 = 1.0;

/// One level of the main menu's levels lists (`tags::ui_levels`: the
/// multiplayer list by its sort order, the campaign's level select in play
/// order), as the game shows it: the map's stem and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub map: String,
    pub name: String,
    pub kind: Kind,
}

/// The name the levels list gives `map` (`03a_oldmombasa` is Outskirts),
/// else the map's stem.
pub fn display_name(map: &str, listed: &[Listed]) -> String {
    listed
        .iter()
        .find(|l| l.map.eq_ignore_ascii_case(map))
        .map_or_else(|| map.to_owned(), |l| l.name.clone())
}

/// Whether this launch rebuilds: `h2 play` offers it (`play`) unless it
/// runs as a lab job (`lab`); `H2_LIGHTING_BACKGROUND_REBUILD` (`env`) set
/// to on turns it on anywhere (`h2 serve`, `h2 run`, a lab job), set to off
/// turns it off.
pub fn opted_in(play: bool, lab: bool, env: Option<&str>) -> bool {
    match env.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("on" | "1" | "true") => true,
        Some("off" | "0" | "false") => false,
        _ => play && !lab,
    }
}

/// Which list a disc map is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Multiplayer,
    Campaign,
}

/// A campaign or multiplayer map on the disc (`level_boot::disc_levels`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    pub name: String,
    pub kind: Kind,
}

/// The maps a rebuild bakes, in the order it bakes them, and the disc maps
/// the levels list does not name: `playing` (the map loaded now) first,
/// then the multiplayer maps, then the campaign, each in `listed`'s order;
/// a map the list does not name after all of them, by stem (the caller logs
/// each). The shared maps are never taken, and a map is taken once.
pub fn order(levels: &[Level], listed: &[Listed], playing: Option<&str>) -> (Vec<String>, Vec<String>) {
    let mut keyed: Vec<((u8, usize, String), String)> = Vec::new();
    let mut unlisted = Vec::new();
    for l in levels.iter().filter(|l| !SHARED_MAPS.iter().any(|s| l.name.eq_ignore_ascii_case(s))) {
        let lower = l.name.to_ascii_lowercase();
        let at = listed.iter().position(|e| e.map.eq_ignore_ascii_case(&l.name));
        if at.is_none() && !unlisted.iter().any(|u: &String| u.eq_ignore_ascii_case(&l.name)) {
            unlisted.push(l.name.clone());
        }
        let key = if playing.is_some_and(|p| p.eq_ignore_ascii_case(&l.name)) {
            (0, 0, lower)
        } else {
            match at {
                Some(i) if listed[i].kind == Kind::Multiplayer => (1, i, lower),
                Some(i) => (2, i, lower),
                None => (3, 0, lower),
            }
        };
        keyed.push((key, l.name.clone()));
    }
    keyed.sort();
    let mut out: Vec<String> = Vec::new();
    for (_, name) in keyed {
        if !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    }
    unlisted.sort_by_key(|u| u.to_ascii_lowercase());
    (out, unlisted)
}

/// Where a BSP's bundle for its state stands (`game-render`'s scan).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bundle {
    /// The bundle of its state is there and stands for the recipe's bake.
    Current,
    /// None of its state, or one a stopped bake left short of the recipe's tier.
    Missing,
}

/// One BSP the scan read: a BSP with no lightmap is not one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scanned {
    pub map: String,
    pub bsp: u16,
    pub bundle: Bundle,
}

/// What one queued item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Bakes the BSP.
    Bake,
    /// Re-imports the converted level's own lightmaps (the map's every BSP;
    /// `Item::bsp` is 0): `label` names what, for the card ("Halo 3 lighting").
    Import { label: String },
}

/// One thing the rebuild does: bake a BSP, or re-import a converted level's lightmaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub map: String,
    pub bsp: u16,
    pub step: Step,
}

impl Item {
    pub fn bake(map: &str, bsp: u16) -> Item {
        Item { map: map.to_owned(), bsp, step: Step::Bake }
    }

    pub fn import(map: &str, label: &str) -> Item {
        Item { map: map.to_owned(), bsp: 0, step: Step::Import { label: label.to_owned() } }
    }

    pub fn is_import(&self) -> bool {
        matches!(self.step, Step::Import { .. })
    }
}

/// A converted level whose import must be redone, before its BSPs bake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub map: String,
    pub label: String,
}

/// Where a converted level's own lightmap import stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportState {
    /// Every BSP has an import bundle this build reads.
    Current,
    /// None, or one of an older layout (`BundleError::Outdated`).
    Missing,
}

/// A game's converted levels, whose lightmaps are imported from the game's
/// own data and which our bake fits to (docs/engine/native-render/lighting/gpu-lightmaps.md,
/// "Rebuild at launch"). A game crate implements it and registers it at
/// startup ([`register_import_source`]); the rebuild names no game.
pub trait ImportSource: Send + Sync {
    /// Who it is, for the log.
    fn name(&self) -> &'static str;
    /// What the import is, for the card ("Halo 3 lighting").
    fn label(&self) -> &'static str;
    /// The converted levels installed under `data`, by the name the game serves them as.
    fn maps(&self, data: &Path) -> Vec<String>;
    /// Whether `map`'s import under `data` is current.
    fn state(&self, data: &Path, map: &str) -> ImportState;
    /// The `h2` arguments that re-import only `map`'s lightmaps.
    fn import_args(&self, map: &str, disc: &Path, data: &Path) -> Vec<OsString>;
    /// The state hash of the import our bake of BSP `bsp` (of structure
    /// checksum `structure_checksum`) is fitted to, `None` with no import:
    /// the bake's bundle is named by it (`lightmap_recipe::fitted_state`).
    fn import_hash(&self, data: &Path, bsp: u16, structure_checksum: u32) -> Option<content_hash::Sha256>;
}

static IMPORT_SOURCES: RwLock<Vec<Arc<dyn ImportSource>>> = RwLock::new(Vec::new());

/// Adds `source` to the ones the rebuild asks. Each game's `register()`
/// calls this once; a second source of the same name is ignored.
pub fn register_import_source(source: Arc<dyn ImportSource>) {
    let mut s = IMPORT_SOURCES.write().unwrap_or_else(|e| e.into_inner());
    if !s.iter().any(|o| o.name() == source.name()) {
        s.push(source);
    }
}

/// The registered sources, in registration order.
pub fn import_sources() -> Vec<Arc<dyn ImportSource>> {
    IMPORT_SOURCES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// One converted level the sources own.
#[derive(Clone)]
pub struct Converted {
    pub map: String,
    pub label: &'static str,
    pub state: ImportState,
    pub source: Arc<dyn ImportSource>,
}

/// Every converted level `sources` own under `data`, by name, once each.
pub fn converted(sources: &[Arc<dyn ImportSource>], data: &Path) -> Vec<Converted> {
    let mut out: Vec<Converted> = Vec::new();
    for s in sources {
        for map in s.maps(data) {
            if out.iter().any(|c| c.map.eq_ignore_ascii_case(&map)) {
                continue;
            }
            let state = s.state(data, &map);
            out.push(Converted { map, label: s.label(), state, source: s.clone() });
        }
    }
    out.sort_by_key(|c| c.map.to_ascii_lowercase());
    out
}

/// `maps` (the disc's, in their order) and then the converted levels not
/// among them, by name: a converted level is planned though the main
/// menu's list does not name it.
pub fn with_converted(mut maps: Vec<String>, converted: &[Converted]) -> Vec<String> {
    for c in converted {
        if !maps.iter().any(|m| m.eq_ignore_ascii_case(&c.map)) {
            maps.push(c.map.clone());
        }
    }
    maps
}

/// The converted levels whose import is missing or outdated.
pub fn imports_needed(converted: &[Converted]) -> Vec<Import> {
    converted
        .iter()
        .filter(|c| c.state == ImportState::Missing)
        .map(|c| Import { map: c.map.clone(), label: c.label.to_owned() })
        .collect()
}

/// The work to do: for each of `maps` in their order, its import first
/// when `imports` names it, then its [`Bundle::Missing`] BSPs by BSP.
/// Nothing with the setting off (`enabled`), and nothing when every import
/// and bundle is current. A level whose import is redone has no scan
/// before it (its bundles are fitted to the import), so its BSPs are
/// added when the import ends ([`Run::extend`]).
pub fn plan(enabled: bool, maps: &[String], scanned: &[Scanned], imports: &[Import]) -> Vec<Item> {
    if !enabled {
        return Vec::new();
    }
    let mut out = Vec::new();
    for map in maps {
        if let Some(i) = imports.iter().find(|i| i.map.eq_ignore_ascii_case(map)) {
            out.push(Item::import(map, &i.label));
        }
        let mut bsps: Vec<u16> = scanned
            .iter()
            .filter(|s| s.map.eq_ignore_ascii_case(map) && s.bundle == Bundle::Missing)
            .map(|s| s.bsp)
            .collect();
        bsps.sort_unstable();
        bsps.dedup();
        out.extend(bsps.into_iter().map(|bsp| Item::bake(map, bsp)));
    }
    out
}

/// The tier a bake at the recipe's `tier` keeps: Preview is progressive,
/// written first and then replaced by Standard (gpu-lightmaps.md,
/// "Progressive bakes"), so it is Standard that stands for it.
pub fn kept_tier(tier: Tier) -> Tier {
    if tier == Tier::Preview { Tier::Standard } else { tier }
}

/// Whether a bundle of the BSP's state, of tier `held` (`None`: none, or
/// it does not read), with a live bounce beside it that is its own or not
/// (`live`), stands for a bake at the recipe's `tier`: as
/// `h2 lighting lightmaps --resume` keeps one. A bake stopped part way
/// leaves no bundle (bundles are written beside and renamed) or a
/// progressive one's Preview, so its BSP is baked again.
pub fn keeps(held: Option<&str>, live: bool, tier: Tier) -> bool {
    held.is_some_and(|h| Tier::rank(h) >= Tier::rank(kept_tier(tier).name())) && live
}

/// What the game is doing, as the rebuild paces itself by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// The main menu, a lobby, or no game yet.
    #[default]
    Menu,
    /// A level is loading.
    Loading,
    /// A level is being played.
    Playing,
    /// A cutscene plays in a level.
    Cinematic,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Menu => "menu",
            Phase::Loading => "loading",
            Phase::Playing => "playing",
            Phase::Cinematic => "cinematic",
        }
    }

    /// Whether a level is up (played, or in a cutscene).
    pub fn in_level(self) -> bool {
        matches!(self, Phase::Playing | Phase::Cinematic)
    }
}

/// How much of the GPU a bake takes (`h2 lighting lightmaps --gpu-share`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    Full,
    Low,
    /// Most of the GPU in pieces of a few ms: a menu stays smooth.
    Menu,
}

impl Share {
    pub fn name(self) -> &'static str {
        match self {
            Share::Full => "full",
            Share::Low => "low",
            Share::Menu => "menu",
        }
    }
}

/// The share a bake started in `phase` takes: most of the GPU in small
/// pieces in the menus, all of it while a level loads, and none while a
/// level is up: the rebuild waits for the menus (a bake at the paced
/// `low` share took some 8 times the menu's time and cost the level frames).
pub fn share_for(phase: Phase) -> Option<Share> {
    match phase {
        Phase::Menu => Some(Share::Menu),
        Phase::Loading => Some(Share::Full),
        Phase::Playing | Phase::Cinematic => None,
    }
}

/// How many bakes the rebuild runs at once in the menus: one's CPU steps
/// (fit, shade, finish) overlap the other's GPU steps.
pub const MENU_SLOTS: usize = 2;

/// How many BSPs the rebuild bakes at once in `phase`: [`MENU_SLOTS`] in the
/// menus, one while a level loads, none in a level.
pub fn slots_for(phase: Phase) -> usize {
    match phase {
        Phase::Menu => MENU_SLOTS,
        Phase::Loading => 1,
        Phase::Playing | Phase::Cinematic => 0,
    }
}

/// How one BSP's bake ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Baked, or its bundle was found kept.
    Baked,
    /// It failed: tried again at the next launch.
    Failed(String),
    /// Stopped by the rebuild (a full bake when a level started, a pause,
    /// the setting turned off): queued first again.
    Stopped,
}

/// A BSP baking now.
#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    pub item: Item,
    pub share: Share,
    /// When it started, in the run's seconds.
    pub started: f64,
    /// How far it is, 0 to 1, and the time it said it has left.
    pub frac: f32,
    pub left_s: Option<u64>,
    /// The order the run started it in.
    seq: u64,
}

/// One rebuild: its queue, the BSPs baking and what has ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub queue: VecDeque<Item>,
    /// The BSPs baking now, in the order they started: up to
    /// [`slots_for`] of them, or one import alone.
    pub current: Vec<Current>,
    /// The maps, in the order first planned (for "Map n of N").
    pub maps: Vec<String>,
    pub total: usize,
    /// The BSPs ended (baked, kept or failed), and the seconds the baked
    /// took at the share each ran at.
    pub done: usize,
    pub baked_seconds: Vec<(Share, f64)>,
    /// The game's phase the rebuild last saw: the share the BSPs after the
    /// current ones take, which the time left counts them at.
    pub phase: Phase,
    pub failed: Vec<(Item, String)>,
    /// The maps whose every BSP has ended.
    pub maps_finished: u32,
    pub paused: bool,
    /// Paused because a bake found the disk full ([`disk_full`]): cleared
    /// on resume.
    pub disk_full: bool,
    /// The levels list the map line names maps by ([`display_name`]).
    pub names: Vec<Listed>,
    /// Bakes started so far, and the stopped ones queued again with the order
    /// they started in (a level starting stops both: they go first in order).
    started: u64,
    resume: Vec<(Item, u64)>,
}

impl Run {
    pub fn new(items: Vec<Item>) -> Run {
        let mut maps: Vec<String> = Vec::new();
        for i in &items {
            if !maps.iter().any(|m| m.eq_ignore_ascii_case(&i.map)) {
                maps.push(i.map.clone());
            }
        }
        Run {
            total: items.len(),
            queue: items.into(),
            current: Vec::new(),
            maps,
            done: 0,
            baked_seconds: Vec::new(),
            phase: Phase::Menu,
            failed: Vec::new(),
            maps_finished: 0,
            paused: false,
            disk_full: false,
            names: Vec::new(),
            started: 0,
            resume: Vec::new(),
        }
    }

    /// Every BSP has ended.
    pub fn finished(&self) -> bool {
        self.current.is_empty() && self.queue.is_empty()
    }

    /// Adds `items` (a map's BSPs, found after its import) after the map's
    /// other queued items, leaving out one queued or running already, and
    /// counts them.
    pub fn extend(&mut self, items: Vec<Item>) {
        for item in items {
            let same = |i: &Item| i.map.eq_ignore_ascii_case(&item.map) && i.bsp == item.bsp && i.step == item.step;
            if self.queue.iter().any(same) || self.current.iter().any(|c| same(&c.item)) {
                continue;
            }
            if !self.maps.iter().any(|m| m.eq_ignore_ascii_case(&item.map)) {
                self.maps.push(item.map.clone());
            }
            let at = self.queue.iter().rposition(|i| i.map.eq_ignore_ascii_case(&item.map)).map_or(0, |p| p + 1);
            self.queue.insert(at, item);
            self.total += 1;
        }
    }

    /// The player loaded `map`: its BSPs still queued bake next, in order.
    pub fn prefer(&mut self, map: &str) {
        let (mut mine, rest): (VecDeque<Item>, VecDeque<Item>) = self.queue.drain(..).partition(|i| i.map.eq_ignore_ascii_case(map));
        mine.extend(rest);
        self.queue = mine;
    }

    /// The next BSP to bake and its share, when the run is not paused and
    /// fewer bake than [`slots_for`] `phase`: it is a current one from here.
    /// An import runs alone: it starts when nothing bakes, and nothing starts
    /// while it runs or while it waits at the queue's front.
    pub fn next(&mut self, phase: Phase, now: f64) -> Option<(Item, Share)> {
        if self.paused || self.current.iter().any(|c| c.item.is_import()) {
            return None;
        }
        let share = share_for(phase)?;
        let room = slots_for(phase).saturating_sub(self.current.len());
        let front_import = self.queue.front()?.is_import();
        if room == 0 || (front_import && !self.current.is_empty()) {
            return None;
        }
        let item = self.queue.pop_front()?;
        self.resume.retain(|(r, _)| *r != item);
        self.started += 1;
        self.current.push(Current { item: item.clone(), share, started: now, frac: 0.0, left_s: None, seq: self.started });
        Some((item, share))
    }

    /// `item`'s progress.
    pub fn progress(&mut self, item: &Item, frac: f32, left_s: Option<u64>) {
        if let Some(c) = self.current.iter_mut().find(|c| c.item == *item) {
            c.frac = frac.clamp(0.0, 1.0);
            c.left_s = left_s;
        }
    }

    /// Whether the BSPs baking must stop, queued first again for the
    /// menus: a level is up (an import, CPU only, carries on).
    pub fn restart_due(&self, phase: Phase) -> bool {
        phase.in_level() && self.current.iter().any(|c| !c.item.is_import())
    }

    /// `item`, baking, ended as `outcome`. A stopped one is queued first
    /// again, after the ones stopped before it that started earlier; any
    /// other counts as ended, and its map as finished when it was the map's
    /// last. True when a map finished.
    /// A failure for a full disk ([`disk_full`]) is a stop that pauses the
    /// run: every bake after it would fail the same way.
    pub fn ended(&mut self, item: &Item, outcome: Outcome, now: f64) -> bool {
        let outcome = match outcome {
            Outcome::Failed(why) if disk_full(&why) => {
                self.paused = true;
                self.disk_full = true;
                Outcome::Stopped
            }
            o => o,
        };
        let Some(at) = self.current.iter().position(|c| c.item == *item) else { return false };
        let c = self.current.remove(at);
        match outcome {
            Outcome::Stopped => {
                let before = self.queue.iter().take_while(|i| self.resume.iter().any(|(r, s)| r == *i && *s < c.seq)).count();
                self.resume.push((c.item.clone(), c.seq));
                self.queue.insert(before, c.item);
                return false;
            }
            // An import's time is not a bake's: it stays out of the estimate.
            Outcome::Baked if c.item.is_import() => {}
            Outcome::Baked => self.baked_seconds.push((c.share, (now - c.started).max(0.0))),
            Outcome::Failed(why) => self.failed.push((c.item.clone(), why)),
        }
        self.done += 1;
        let more = self.queue.iter().chain(self.current.iter().map(|c| &c.item)).any(|i| i.map.eq_ignore_ascii_case(&c.item.map));
        if !more {
            self.maps_finished += 1;
        }
        !more
    }

    /// The whole run's progress, 0 to 1: the ended BSPs and the current ones' parts.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        let part: f32 = self.current.iter().map(|c| c.frac).sum();
        ((self.done as f32 + part) / self.total as f32).clamp(0.0, 1.0)
    }

    pub fn percent(&self) -> u8 {
        if self.finished() {
            return 100;
        }
        (self.fraction() * 100.0).floor().clamp(0.0, 99.0) as u8
    }

    /// The seconds left: the longest of the current BSPs' own estimates, and
    /// each BSP after them at the time a BSP takes at the share it will get
    /// ([`share_for`] of [`Run::phase`], the menu's while a level is up),
    /// shared between the [`slots_for`] that share's phase: the mean of the
    /// baked ones at that share, else a current one's whole time (from its
    /// estimate) when it runs at that share, else the mean of every baked
    /// one. `None` until they say.
    pub fn seconds_left(&self) -> Option<u64> {
        if self.finished() {
            return Some(0);
        }
        let after = self.queue.len() as f64;
        let next = share_for(self.phase).unwrap_or(Share::Menu);
        let slots = slots_for(if self.phase.in_level() { Phase::Menu } else { self.phase }).max(1) as f64;
        let mean = |pick: &dyn Fn(Share) -> bool| {
            let times: Vec<f64> = self.baked_seconds.iter().filter(|(s, _)| pick(*s)).map(|(_, t)| *t).collect();
            (!times.is_empty()).then(|| times.iter().sum::<f64>() / times.len() as f64)
        };
        let whole = self
            .current
            .iter()
            .find_map(|c| Some((c.share, c.left_s? as f64 / f64::from(1.0 - c.frac.min(0.98)))).filter(|_| c.frac > 0.02));
        let each = mean(&|s| s == next).or_else(|| whole.filter(|(s, _)| *s == next).map(|(_, t)| t)).or_else(|| mean(&|_| true)).or(whole.map(|(_, t)| t));
        if self.current.is_empty() {
            return each.map(|m| (m * after / slots).round() as u64);
        }
        let mut left = 0.0_f64;
        for c in &self.current {
            left = left.max(c.left_s? as f64);
        }
        if after == 0.0 {
            return Some(left.round() as u64);
        }
        Some((left + each? * after / slots).round() as u64)
    }

    /// The map baking (the first of the current ones) or next up, and its
    /// place among the planned maps, from 1.
    pub fn map_at(&self) -> Option<(usize, &str)> {
        let map = self.current.first().map(|c| &c.item.map).or_else(|| self.queue.front().map(|i| &i.map))?;
        let at = self.maps.iter().position(|m| m.eq_ignore_ascii_case(map))?;
        Some((at + 1, self.maps[at].as_str()))
    }

    /// `lighting.state`'s `rebuild` fields for the run: the first current
    /// bake's in `map`, `bsp` and the rest, and `baking` lists every one.
    pub fn json(&self) -> Value {
        let state = if self.finished() {
            "done"
        } else if self.paused {
            "paused"
        } else {
            "running"
        };
        let c = self.current.first();
        json!({
            "state": state,
            "disk_full": self.disk_full,
            "bsps_done": self.done,
            "bsps_total": self.total,
            "maps_done": self.maps_finished,
            "maps_total": self.maps.len(),
            "map": c.map(|c| &c.item.map),
            "map_name": c.map(|c| display_name(&c.item.map, &self.names)),
            "bsp": c.map(|c| c.item.bsp),
            "share": c.map(|c| c.share.name()),
            "bsp_percent": c.map(|c| (c.frac * 100.0).floor() as u8),
            "percent": self.percent(),
            "seconds_left": self.seconds_left(),
            "importing": c.map(|c| c.item.is_import()),
            "baking": self.current.iter().map(|c| json!({
                "map": c.item.map,
                "bsp": c.item.bsp,
                "share": c.share.name(),
                "bsp_percent": (c.frac * 100.0).floor() as u8,
                "import": c.item.is_import(),
            })).collect::<Vec<_>>(),
            "queued": self.queue.iter().map(|i| json!({"map": i.map, "bsp": i.bsp, "import": i.is_import()})).collect::<Vec<_>>(),
            "failed": self.failed.iter().map(|(i, why)| json!({"map": i.map, "bsp": i.bsp, "error": why})).collect::<Vec<_>>(),
        })
    }
}

/// The card's time line while the rebuild waits for disk space.
pub const DISK_FULL: &str = "Paused: the disk is full";

/// Whether a bake's error is a full disk (`ENOSPC`, "No space left on
/// device"): the rebuild pauses rather than fail every BSP after it.
pub fn disk_full(error: &str) -> bool {
    error.contains("No space left on device") || error.contains("os error 28")
}

/// The time left in words.
pub fn time_left(seconds: Option<u64>) -> String {
    match seconds {
        None => "Working out the time left".into(),
        Some(s) if s < 60 => "Less than a minute left".into(),
        Some(s) if s < 90 * 60 => {
            let m = s.div_ceil(60);
            if m == 1 { "About 1 minute left".into() } else { format!("About {m} minutes left") }
        }
        Some(s) => {
            let h = (s as f64 / 3600.0 * 2.0).round() / 2.0;
            if h.fract() == 0.0 { format!("About {h:.0} hours left") } else { format!("About {h:.1} hours left") }
        }
    }
}

/// `text` broken into lines of at most `width` characters at spaces.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// What the main menu's card says: its title, the reason, the bar's fill,
/// the map line, the time left and the prompt.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub title: String,
    pub why: Vec<String>,
    pub bar: f32,
    pub map_line: String,
    pub time_line: String,
    pub prompt: String,
}

/// The characters a line of the card's reason holds.
pub const CARD_WRAP: usize = 52;

/// The card of `run`: `None` once it has finished (the done notice is [`Corner`]'s).
pub fn card(run: &Run) -> Option<Card> {
    if run.finished() {
        return None;
    }
    let map_line = match run.map_at() {
        Some((n, map)) => {
            let what = match run.current.first().map(|c| &c.item.step) {
                Some(Step::Import { label }) => format!(" (importing {label})"),
                _ => String::new(),
            };
            format!("Map {n} of {}: {}{what}", run.maps.len(), display_name(map, &run.names))
        }
        None => String::new(),
    };
    let time_line = if run.disk_full {
        DISK_FULL.to_owned()
    } else if run.paused {
        "Paused".to_owned()
    } else {
        time_left(run.seconds_left())
    };
    let prompt = if run.paused { "Resume" } else { "Pause" };
    Some(Card {
        title: TITLE.to_owned(),
        why: wrap(WHY, CARD_WRAP),
        bar: run.fraction(),
        map_line,
        time_line,
        prompt: prompt.to_owned(),
    })
}

/// The small line in a level's corner, and the one short notice when the
/// rebuild ends: shown for [`SHOW_SECONDS`] when a level starts while the
/// rebuild runs and again when a map finishes, fading over its last
/// [`FADE_SECONDS`]; never in a cutscene (a map that finishes during one
/// shows when it ends); "Lighting updated" once when every BSP has ended,
/// in a level or in the menus, then nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Corner {
    /// When the line shown now began.
    shown_at: Option<f64>,
    /// The maps finished the last line counted.
    seen_maps: u32,
    last_phase: Phase,
    /// The done notice was shown.
    said_done: bool,
    /// A line is owed (a map finished, a level started) and not yet shown.
    owed: bool,
}

/// The line to draw and its opacity, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub alpha: f32,
}

impl Corner {
    pub const fn new() -> Corner {
        Corner { shown_at: None, seen_maps: 0, last_phase: Phase::Menu, said_done: false, owed: false }
    }

    /// The line at `now` in `phase`, for a run at `percent` with
    /// `maps_finished` maps done and `finished` when every BSP has ended.
    pub fn tick(&mut self, now: f64, phase: Phase, percent: u8, maps_finished: u32, finished: bool) -> Option<Line> {
        let entered = phase == Phase::Playing && matches!(self.last_phase, Phase::Menu | Phase::Loading);
        self.last_phase = phase;
        if finished && !self.said_done {
            if matches!(phase, Phase::Menu | Phase::Playing) {
                self.said_done = true;
                self.owed = false;
                self.seen_maps = maps_finished;
                self.shown_at = Some(now);
            }
        } else if !finished {
            if maps_finished > self.seen_maps {
                self.seen_maps = maps_finished;
                self.owed = true;
            }
            if entered {
                self.owed = true;
            }
            if self.owed && phase == Phase::Playing {
                self.owed = false;
                self.shown_at = Some(now);
            }
        }
        let at = self.shown_at?;
        let age = now - at;
        if age >= SHOW_SECONDS || age < 0.0 {
            self.shown_at = None;
            return None;
        }
        if phase == Phase::Cinematic || phase == Phase::Loading {
            return None;
        }
        // In the menus only the done notice shows; the card says the rest.
        if !finished && !phase.in_level() {
            return None;
        }
        let alpha = ((SHOW_SECONDS - age) / FADE_SECONDS).clamp(0.0, 1.0) as f32;
        let text = if finished { DONE.to_owned() } else { format!("{TITLE} {percent}%, waiting for the menus") };
        Some(Line { text, alpha })
    }
}

#[cfg(test)]
mod tests;
