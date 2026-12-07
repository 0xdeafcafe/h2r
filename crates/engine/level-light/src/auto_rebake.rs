//! The background rebuild's pure parts (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebuild at launch"): which disc maps' BSPs need a bake ([`order`],
//! [`plan`], [`keeps`]), how much of the GPU each bake takes by the game's
//! phase ([`share_for`]), the run's queue and progress across every BSP
//! ([`Run`]), and what the main menu's card and the level's corner line say
//! ([`card`], [`Corner`]). `game-render`'s `auto_rebake` drives them with the
//! scan, the bake's child process and the draw.
//!
//! ```text
//!  launch, BakeEnv set, setting on ──> scan every disc map's BSPs (state hash)
//!        none missing ──> nothing runs, nothing is drawn
//!        some missing ──> Run: the loaded map first, then multiplayer, then campaign
//!  per BSP: share by phase (menus full, a level low) ──> rebake_job ──> ended
//!        a full bake when a level starts ──> stopped and queued first again, low
//!  all ended ──> "Lighting updated" once
//! ```
use std::collections::VecDeque;

use level_packs::lightmap_recipe::Tier;
use serde_json::{Value, json};

/// The disc's maps that hold only shared resources: never baked.
pub const SHARED_MAPS: [&str; 2] = ["shared", "single_player_shared"];

/// The plain-language reason the main menu's card gives.
pub const WHY: &str = "This version of the game bakes new lighting for every map. It runs in the \
                       background; you can play now, and maps show their original lighting until \
                       theirs is ready.";

/// The card's title while the rebuild runs, and the notice when it ends.
pub const TITLE: &str = "Updating lighting";
pub const DONE: &str = "Lighting updated";

/// How long the corner line and the done notice stay, and the fade at the end of it.
pub const SHOW_SECONDS: f64 = 4.0;
pub const FADE_SECONDS: f64 = 1.0;

/// The multiplayer maps in the levels list's order, with the names the
/// menus give them. A disc map not listed goes after these, by name.
pub const MULTIPLAYER: [(&str, &str); 25] = [
    ("ascension", "Ascension"),
    ("beavercreek", "Beaver Creek"),
    ("burial_mounds", "Burial Mounds"),
    ("coagulation", "Coagulation"),
    ("colossus", "Colossus"),
    ("foundation", "Foundation"),
    ("headlong", "Headlong"),
    ("cyclotron", "Ivory Tower"),
    ("lockout", "Lockout"),
    ("midship", "Midship"),
    ("waterworks", "Waterworks"),
    ("zanzibar", "Zanzibar"),
    ("backwash", "Backwash"),
    ("containment", "Containment"),
    ("derelict", "Desolation"),
    ("street_sweeper", "District"),
    ("elongation", "Elongation"),
    ("gemini", "Gemini"),
    ("dune", "Relic"),
    ("deltatap", "Sanctuary"),
    ("triplicate", "Terminal"),
    ("highplains", "Tombstone"),
    ("turf", "Turf"),
    ("needle", "Uplift"),
    ("warlock", "Warlock"),
];

/// The campaign's levels in play order, with their names.
pub const CAMPAIGN: [(&str, &str); 15] = [
    ("00a_introduction", "The Heretic"),
    ("01a_tutorial", "The Armory"),
    ("01b_spacestation", "Cairo Station"),
    ("03a_oldmombasa", "Outskirts"),
    ("03b_newmombasa", "Metropolis"),
    ("04a_gasgiant", "The Arbiter"),
    ("04b_floodlab", "The Oracle"),
    ("05a_deltaapproach", "Delta Halo"),
    ("05b_deltatowers", "Regret"),
    ("06a_sentinelwalls", "Sacred Icon"),
    ("06b_floodzone", "Quarantine Zone"),
    ("07a_highcharity", "Gravemind"),
    ("08a_deltacliffs", "Uprising"),
    ("07b_forerunnership", "High Charity"),
    ("08b_deltacontrol", "The Great Journey"),
];

/// The name the menus give `map` (`03a_oldmombasa` is Outskirts), else the map's own.
pub fn display_name(map: &str) -> String {
    MULTIPLAYER
        .iter()
        .chain(CAMPAIGN.iter())
        .find(|(m, _)| m.eq_ignore_ascii_case(map))
        .map_or_else(|| map.to_owned(), |(_, name)| (*name).to_owned())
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

/// The maps a rebuild bakes, in the order it bakes them: `playing` (the
/// map loaded now) first, then the multiplayer maps, then the campaign, each
/// in the levels list's order ([`MULTIPLAYER`], [`CAMPAIGN`]) and a map
/// neither lists after them by name. The shared maps are never taken, and a
/// map is taken once.
pub fn order(levels: &[Level], playing: Option<&str>) -> Vec<String> {
    let listed = |map: &str, list: &[(&str, &str)]| list.iter().position(|(m, _)| m.eq_ignore_ascii_case(map)).unwrap_or(usize::MAX);
    let mut keyed: Vec<((u8, usize, String), String)> = levels
        .iter()
        .filter(|l| !SHARED_MAPS.iter().any(|s| l.name.eq_ignore_ascii_case(s)))
        .map(|l| {
            let lower = l.name.to_ascii_lowercase();
            let key = if playing.is_some_and(|p| p.eq_ignore_ascii_case(&l.name)) {
                (0, 0, lower)
            } else {
                match l.kind {
                    Kind::Multiplayer => (1, listed(&l.name, &MULTIPLAYER), lower),
                    Kind::Campaign => (2, listed(&l.name, &CAMPAIGN), lower),
                }
            };
            (key, l.name.clone())
        })
        .collect();
    keyed.sort();
    let mut out: Vec<String> = Vec::new();
    for (_, name) in keyed {
        if !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    }
    out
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

/// One BSP to bake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub map: String,
    pub bsp: u16,
}

/// The BSPs to bake: every [`Bundle::Missing`] one of `maps`, in their
/// order and then by BSP. Nothing with the setting off (`enabled`), and
/// nothing when every bundle is current.
pub fn plan(enabled: bool, maps: &[String], scanned: &[Scanned]) -> Vec<Item> {
    if !enabled {
        return Vec::new();
    }
    let mut out = Vec::new();
    for map in maps {
        let mut bsps: Vec<u16> = scanned
            .iter()
            .filter(|s| s.map.eq_ignore_ascii_case(map) && s.bundle == Bundle::Missing)
            .map(|s| s.bsp)
            .collect();
        bsps.sort_unstable();
        bsps.dedup();
        out.extend(bsps.into_iter().map(|bsp| Item { map: map.clone(), bsp }));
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
}

impl Share {
    pub fn name(self) -> &'static str {
        match self {
            Share::Full => "full",
            Share::Low => "low",
        }
    }
}

/// The share a bake started in `phase` takes: all of the GPU in the menus
/// and while a level loads, the paced low share while a level is up.
pub fn share_for(phase: Phase) -> Share {
    if phase.in_level() { Share::Low } else { Share::Full }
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

/// The BSP baking now.
#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    pub item: Item,
    pub share: Share,
    /// When it started, in the run's seconds.
    pub started: f64,
    /// How far it is, 0 to 1, and the time it said it has left.
    pub frac: f32,
    pub left_s: Option<u64>,
}

/// One rebuild: its queue, the BSP baking and what has ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub queue: VecDeque<Item>,
    pub current: Option<Current>,
    /// The planned maps, in the order first planned (for "Map n of N").
    pub maps: Vec<String>,
    pub total: usize,
    /// The BSPs ended (baked, kept or failed), and the seconds the baked took.
    pub done: usize,
    pub baked_seconds: Vec<f64>,
    pub failed: Vec<(Item, String)>,
    /// The maps whose every BSP has ended.
    pub maps_finished: u32,
    pub paused: bool,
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
            current: None,
            maps,
            done: 0,
            baked_seconds: Vec::new(),
            failed: Vec::new(),
            maps_finished: 0,
            paused: false,
        }
    }

    /// Every BSP has ended.
    pub fn finished(&self) -> bool {
        self.current.is_none() && self.queue.is_empty()
    }

    /// The player loaded `map`: its BSPs still queued bake next, in order.
    pub fn prefer(&mut self, map: &str) {
        let (mut mine, rest): (VecDeque<Item>, VecDeque<Item>) = self.queue.drain(..).partition(|i| i.map.eq_ignore_ascii_case(map));
        mine.extend(rest);
        self.queue = mine;
    }

    /// The next BSP to bake and its share, when none bakes and the run is
    /// not paused: it is the current one from here.
    pub fn next(&mut self, phase: Phase, now: f64) -> Option<(Item, Share)> {
        if self.paused || self.current.is_some() {
            return None;
        }
        let item = self.queue.pop_front()?;
        let share = share_for(phase);
        self.current = Some(Current { item: item.clone(), share, started: now, frac: 0.0, left_s: None });
        Some((item, share))
    }

    /// The current BSP's progress.
    pub fn progress(&mut self, frac: f32, left_s: Option<u64>) {
        if let Some(c) = &mut self.current {
            c.frac = frac.clamp(0.0, 1.0);
            c.left_s = left_s;
        }
    }

    /// Whether the current bake must stop to start again at the low
    /// share: it takes all of the GPU and a level is up.
    pub fn restart_due(&self, phase: Phase) -> bool {
        phase.in_level() && self.current.as_ref().is_some_and(|c| c.share == Share::Full)
    }

    /// The current BSP ended as `outcome`. A stopped one is queued first
    /// again; any other counts as ended, and its map as finished when it
    /// was the map's last. True when a map finished.
    pub fn ended(&mut self, outcome: Outcome, now: f64) -> bool {
        let Some(c) = self.current.take() else { return false };
        match outcome {
            Outcome::Stopped => {
                self.queue.push_front(c.item);
                return false;
            }
            Outcome::Baked => self.baked_seconds.push((now - c.started).max(0.0)),
            Outcome::Failed(why) => self.failed.push((c.item.clone(), why)),
        }
        self.done += 1;
        let more = self.queue.iter().any(|i| i.map.eq_ignore_ascii_case(&c.item.map));
        if !more {
            self.maps_finished += 1;
        }
        !more
    }

    /// The whole run's progress, 0 to 1: the ended BSPs and the current one's part.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        let part = self.current.as_ref().map_or(0.0, |c| c.frac);
        ((self.done as f32 + part) / self.total as f32).clamp(0.0, 1.0)
    }

    pub fn percent(&self) -> u8 {
        if self.finished() {
            return 100;
        }
        (self.fraction() * 100.0).floor().clamp(0.0, 99.0) as u8
    }

    /// The seconds left: the current BSP's own estimate, and each BSP after
    /// it at the mean time the baked ones took (or the current one's whole
    /// time, from its estimate, before any has ended). `None` until one says.
    pub fn seconds_left(&self) -> Option<u64> {
        if self.finished() {
            return Some(0);
        }
        let after = self.queue.len() as f64;
        let mean = if self.baked_seconds.is_empty() {
            None
        } else {
            Some(self.baked_seconds.iter().sum::<f64>() / self.baked_seconds.len() as f64)
        };
        match &self.current {
            Some(c) => {
                let left = c.left_s? as f64;
                let each = mean.or_else(|| (c.frac > 0.02).then(|| left / f64::from(1.0 - c.frac.min(0.98))))?;
                Some((left + each * after).round() as u64)
            }
            None => mean.map(|m| (m * after).round() as u64),
        }
    }

    /// The map baking (or next up) and its place among the planned maps,
    /// from 1.
    pub fn map_at(&self) -> Option<(usize, &str)> {
        let map = self.current.as_ref().map(|c| &c.item.map).or_else(|| self.queue.front().map(|i| &i.map))?;
        let at = self.maps.iter().position(|m| m.eq_ignore_ascii_case(map))?;
        Some((at + 1, self.maps[at].as_str()))
    }

    /// `lighting.state`'s `rebuild` fields for the run.
    pub fn json(&self) -> Value {
        let state = if self.finished() {
            "done"
        } else if self.paused {
            "paused"
        } else {
            "running"
        };
        let c = self.current.as_ref();
        json!({
            "state": state,
            "bsps_done": self.done,
            "bsps_total": self.total,
            "maps_done": self.maps_finished,
            "maps_total": self.maps.len(),
            "map": c.map(|c| &c.item.map),
            "map_name": c.map(|c| display_name(&c.item.map)),
            "bsp": c.map(|c| c.item.bsp),
            "share": c.map(|c| c.share.name()),
            "bsp_percent": c.map(|c| (c.frac * 100.0).floor() as u8),
            "percent": self.percent(),
            "seconds_left": self.seconds_left(),
            "queued": self.queue.iter().map(|i| json!({"map": i.map, "bsp": i.bsp})).collect::<Vec<_>>(),
            "failed": self.failed.iter().map(|(i, why)| json!({"map": i.map, "bsp": i.bsp, "error": why})).collect::<Vec<_>>(),
        })
    }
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
        Some((n, map)) => format!("Map {n} of {}: {}", run.maps.len(), display_name(map)),
        None => String::new(),
    };
    let time_line = if run.paused { "Paused".to_owned() } else { time_left(run.seconds_left()) };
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
        let text = if finished { DONE.to_owned() } else { format!("{TITLE} {percent}%") };
        Some(Line { text, alpha })
    }
}

#[cfg(test)]
mod tests;
