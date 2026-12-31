//! The Firefight tool of the Map home (docs/apps/studio/game-setup.md,
//! "Firefight"): the open map set up for Firefight and saved as its map
//! variant.
//!
//! | Part | Kept as | Edited by |
//! |---|---|---|
//! | Wave drops (zone `NN` is the `NN`th by position), defend points (`ff_base`, one a team), cover | the open map's labelled netgame flags (`scenario_edit::FlagLabel`), the ones the ground build reads | the tool's place rows, the viewport's gizmo, `scenario.add {block: "label"}` |
//! | Weapon and ammo crates | the tool's supplies: a spawner of an item collection, labelled `ff_weapon` or `ff_ammo` | the tool's place rows and `firefight.supply` |
//! | The waves | one `firefight::Def` (Holdout until edited) | the wave table and `firefight.waves`, `firefight.squad` |
//! | The ground's settings | the `ai_ground` recipe: the kit's version and the home team | `firefight.set {home}` |
//!
//! Save writes the map variant `map-variants/<map>/firefight.h2mapvariant`
//! of the edit target ([`super::variant_doc`]); opening the tool on a map
//! whose variant the target holds reads its waves, home and supplies back,
//! and places its marks on a map that has none.
//!
//! How a squad arrives (its faction's ship or pod, a Phantom, a Pelican,
//! a pod, on foot) is the squad's `arrival`;
//! which drops a pod or the Phantom can reach is the kit's to find (a clear
//! column above the drop), never the author's: the overlay marks each drop
//! with the arrivals the squads aimed at it ask for.
use content_hash::Sha256;
use firefight::{Arrival, Def, Drop, Skull, SquadSpec};
use forge_doc::waves::{self as fw, Problem};
use forge_doc::{GroundClass, GroundRecipe, TagKey};
use scenario_edit::{BlockKind, LabelKind, Session};
use serde_json::{Value, json};

use super::super::App;
use super::super::package_doc::Refusal;
use super::Check;
use super::variant_doc::{self, FlagMark, Parts, SpawnerMark};

/// The label a weapon crate carries.
pub const WEAPON_LABEL: &str = "ff_weapon";
/// The label an ammo crate carries.
pub const AMMO_LABEL: &str = "ff_ammo";
/// The skulls a Firefight round or set may switch on.
pub const SKULLS: [Skull; 10] = [
    Skull::Assassins,
    Skull::Thunderstorm,
    Skull::Famine,
    Skull::Ghost,
    Skull::BlackEye,
    Skull::Catch,
    Skull::Iron,
    Skull::Mythic,
    Skull::Angry,
    Skull::LowGravity,
];

/// A skull's word, as the definition spells it.
pub fn skull_word(s: Skull) -> String {
    serde_json::to_value(s).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The skull a word names.
pub fn skull_of(word: &str) -> Result<Skull, String> {
    serde_json::from_value(json!(word)).map_err(|_| {
        let all: Vec<String> = SKULLS.iter().map(|s| skull_word(*s)).collect();
        format!("skull {word:?}: {}", all.join(", "))
    })
}

/// Weapon or ammo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupplyKind {
    Weapon,
    Ammo,
}

impl SupplyKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Weapon => WEAPON_LABEL,
            Self::Ammo => AMMO_LABEL,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Ammo => "ammo",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        match word {
            "weapon" | WEAPON_LABEL => Some(Self::Weapon),
            "ammo" | AMMO_LABEL => Some(Self::Ammo),
            _ => None,
        }
    }
}

/// A weapon or ammo crate: a spawner of an item collection.
#[derive(Clone, Debug, PartialEq)]
pub struct Supply {
    pub kind: SupplyKind,
    /// The item collection's tag path (`itmc`).
    pub item: String,
    pub at: [f32; 3],
    pub facing: f32,
}

/// What the save compares with to know the tool is dirty.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub waves: Def,
    pub home: u8,
    pub supplies: Vec<Supply>,
    pub marks: Vec<FlagMark>,
}

/// The tool's state for the open map.
#[derive(Clone, Debug)]
pub struct FirefightTool {
    /// The map the state is for: another map open starts afresh.
    pub map: Option<String>,
    pub waves: Def,
    /// The home team: 0 red, 1 blue.
    pub home: u8,
    /// Classes past the Elite a loaded variant's recipe asked for, kept as
    /// they were.
    pub classes: Vec<GroundClass>,
    pub supplies: Vec<Supply>,
    pub saved: Option<Snapshot>,
    /// The package and path the variant was read from or saved to.
    pub source: Option<(String, String)>,
    /// The wave table's round.
    pub round: usize,
    /// The supply selected in the panel or the viewport.
    pub selected: Option<usize>,
    /// The place tool armed: the next click on the level puts a crate of
    /// this kind there.
    pub placing: Option<SupplyKind>,
    /// The item collection the next crate spawns.
    pub item: Option<String>,
    /// The overlay drawn in the World.
    pub overlay: bool,
}

impl Default for FirefightTool {
    fn default() -> Self {
        Self {
            map: None,
            waves: fw::default_set(),
            home: 0,
            classes: Vec::new(),
            supplies: Vec::new(),
            saved: None,
            source: None,
            round: 0,
            selected: None,
            placing: None,
            item: None,
            overlay: true,
        }
    }
}

/// An edit of the tool.
#[derive(Clone, Debug, PartialEq)]
pub enum FirefightEdit {
    /// The wave table shows round `n`.
    Round(usize),
    Home(u8),
    /// The whole wave set.
    Waves(Box<Def>),
    /// Back to Holdout.
    ResetWaves,
    /// Merge `set` (a squad's fields as the definition spells them) onto
    /// squad `squad` of the wave; `None` adds a squad like the wave's last.
    Squad { round: usize, wave: usize, squad: Option<usize>, set: Value },
    RemoveSquad { round: usize, wave: usize, squad: usize },
    /// A round's skulls.
    RoundSkulls { round: usize, skulls: Vec<Skull> },
    /// The set's skulls (sets 2 to 4).
    SetSkulls(Vec<Skull>),
    /// A round like the last, at the end.
    AddRound,
    RemoveRound(usize),
    Lives { pool_start: Option<u16>, per_round_bonus: Option<u16> },
    /// The gap before wave `wave` of round `round`, in ticks (30 a
    /// second). A round has five waves, the fifth its boss: the format's
    /// rule, so waves are not added, removed or made bosses.
    WaveGap { round: usize, wave: usize, gap_ticks: u32 },
    /// The set's rules: played again and again (`endless`; turning it off
    /// drops the scale and the set's skulls, which need it), and how much
    /// each set's squads grow (`scale`, thousandths a set, endless only).
    SetRules { endless: Option<bool>, scale: Option<u16> },
    /// Arm or disarm the crate place tool.
    Arm(Option<SupplyKind>),
    Item(String),
    AddSupply(Supply),
    MoveSupply { index: usize, at: [f32; 3], facing: Option<f32> },
    RemoveSupply(usize),
    SelectSupply(Option<usize>),
    Overlay(bool),
}

fn round_of(def: &Def, r: usize) -> Result<(), String> {
    if r >= def.rounds.len() {
        return Err(format!("no round {} (the set has {})", r + 1, def.rounds.len()));
    }
    Ok(())
}

impl FirefightTool {
    /// Apply an edit to the wave set or the crates. A wave set the
    /// validator refuses changes nothing and the refusal is answered.
    pub fn apply(&mut self, edit: FirefightEdit) -> Result<(), String> {
        let mut waves = self.waves.clone();
        match edit {
            FirefightEdit::Round(r) => {
                round_of(&self.waves, r)?;
                self.round = r;
                return Ok(());
            }
            FirefightEdit::Home(team) => {
                if team > 1 {
                    return Err("home is 0 (red) or 1 (blue)".into());
                }
                self.home = team;
                return Ok(());
            }
            FirefightEdit::Waves(def) => waves = *def,
            FirefightEdit::ResetWaves => waves = fw::default_set(),
            FirefightEdit::Squad { round, wave, squad, set } => {
                round_of(&waves, round)?;
                let w = waves.rounds[round]
                    .waves
                    .get_mut(wave)
                    .ok_or_else(|| format!("round {} has no wave {}", round + 1, wave + 1))?;
                let base = match squad {
                    Some(s) => w.squads.get(s).cloned().ok_or_else(|| format!("wave {} has no squad {}", wave + 1, s + 1))?,
                    None => w.squads.last().cloned().ok_or("the wave has no squad to copy")?,
                };
                let mut v = serde_json::to_value(&base).map_err(|e| e.to_string())?;
                let (Some(obj), Some(patch)) = (v.as_object_mut(), set.as_object()) else {
                    return Err("a squad is set with an object of its fields".into());
                };
                for (k, val) in patch {
                    obj.insert(k.clone(), val.clone());
                }
                let squad_spec: SquadSpec = serde_json::from_value(v).map_err(|e| format!("squad: {e}"))?;
                // A class the kit builds that the set does not score yet
                // gets its kill points (`scoring.by_class` must name every
                // squad's class).
                let class = squad_spec.class.clone();
                match squad {
                    Some(s) => w.squads[s] = squad_spec,
                    None => w.squads.push(squad_spec),
                }
                if fw::CLASSES.contains(&class.as_str()) && !waves.scoring.by_class.contains_key(&class) {
                    waves.scoring.by_class.insert(class.clone(), kill_points(&class));
                }
            }
            FirefightEdit::RemoveSquad { round, wave, squad } => {
                round_of(&waves, round)?;
                let w = waves.rounds[round].waves.get_mut(wave).ok_or("no such wave")?;
                if squad >= w.squads.len() {
                    return Err(format!("wave {} has no squad {}", wave + 1, squad + 1));
                }
                w.squads.remove(squad);
            }
            FirefightEdit::RoundSkulls { round, skulls } => {
                round_of(&waves, round)?;
                // A skull turns on in one round: setting it here takes it
                // off the round that had it.
                for (n, r) in waves.rounds.iter_mut().enumerate() {
                    if n != round {
                        r.skulls_on.retain(|s| !skulls.contains(s));
                    }
                }
                waves.rounds[round].skulls_on = skulls;
            }
            FirefightEdit::SetSkulls(skulls) => waves.set.skulls = skulls,
            FirefightEdit::AddRound => {
                let mut last = waves.rounds.last().cloned().ok_or("the set has no round to copy")?;
                // Its skulls stay with the round they turn on in.
                last.skulls_on.clear();
                waves.rounds.push(last);
            }
            FirefightEdit::RemoveRound(r) => {
                round_of(&waves, r)?;
                waves.rounds.remove(r);
            }
            FirefightEdit::Lives { pool_start, per_round_bonus } => {
                if let Some(n) = pool_start {
                    waves.lives.pool_start = n;
                }
                if let Some(n) = per_round_bonus {
                    waves.lives.per_round_bonus = n;
                }
            }
            FirefightEdit::WaveGap { round, wave, gap_ticks } => {
                round_of(&waves, round)?;
                let w = waves.rounds[round]
                    .waves
                    .get_mut(wave)
                    .ok_or_else(|| format!("round {} has no wave {}", round + 1, wave + 1))?;
                w.gap_ticks = gap_ticks;
            }
            FirefightEdit::SetRules { endless, scale } => {
                if let Some(e) = endless {
                    waves.set.endless = e;
                    // A scale and set skulls need an endless set: a
                    // finite one drops them.
                    if !e {
                        waves.set.scale = 0;
                        waves.set.skulls.clear();
                    }
                }
                if let Some(n) = scale {
                    waves.set.scale = n;
                }
            }
            FirefightEdit::Arm(kind) => {
                self.placing = kind;
                return Ok(());
            }
            FirefightEdit::Item(path) => {
                self.item = Some(path);
                return Ok(());
            }
            FirefightEdit::AddSupply(s) => {
                check_supply(&s)?;
                self.supplies.push(s);
                self.selected = Some(self.supplies.len() - 1);
                return Ok(());
            }
            FirefightEdit::MoveSupply { index, at, facing } => {
                let s = self.supplies.get_mut(index).ok_or_else(|| format!("no crate {index}"))?;
                s.at = at;
                if let Some(f) = facing {
                    s.facing = f;
                }
                return Ok(());
            }
            FirefightEdit::RemoveSupply(i) => {
                if i >= self.supplies.len() {
                    return Err(format!("no crate {i}"));
                }
                self.supplies.remove(i);
                self.selected = None;
                return Ok(());
            }
            FirefightEdit::SelectSupply(i) => {
                self.selected = i.filter(|i| *i < self.supplies.len());
                return Ok(());
            }
            FirefightEdit::Overlay(on) => {
                self.overlay = on;
                return Ok(());
            }
        }
        fw::check(&waves).map_err(|e| e.to_string())?;
        self.round = self.round.min(waves.rounds.len().saturating_sub(1));
        self.waves = waves;
        Ok(())
    }

    /// The recipe the variant carries.
    pub fn recipe(&self) -> GroundRecipe {
        GroundRecipe { kit_version: firefight::KIT_VERSION, home: self.home, probe: false, classes: self.classes.clone() }
    }

    /// The classes the ground will have: the Elite and the recipe's.
    pub fn built_classes(&self) -> Vec<String> {
        fw::GROUND_CLASSES.iter().map(|c| (*c).to_owned()).chain(self.classes.iter().map(|c| c.name.clone())).collect()
    }
}

fn check_supply(s: &Supply) -> Result<(), String> {
    if s.item.trim().is_empty() {
        return Err("a crate names the item collection it spawns".into());
    }
    if !s.at.iter().chain([&s.facing]).all(|v| v.is_finite()) {
        return Err("a crate's place and facing are numbers".into());
    }
    Ok(())
}

/// The open map's Firefight places: each labelled flag's index, label,
/// position, facing and team, drops in zone order first.
pub fn places(session: &Session) -> Vec<(usize, LabelKind, [f32; 3], f32, u8)> {
    let Some(s) = session.scenario() else { return Vec::new() };
    let flags = BlockKind::NetgameFlags;
    let mut out: Vec<_> = s
        .flag_labels()
        .into_iter()
        .filter(|(_, l)| matches!(l.kind, LabelKind::Drop | LabelKind::Base | LabelKind::Cover))
        .map(|(i, l)| {
            let at = s.get(flags, i, "position").ok().and_then(|v| v.as_vec3()).unwrap_or_default();
            let facing = s.get(flags, i, "facing").ok().and_then(|v| v.as_f32()).unwrap_or(0.0);
            let team = s.get(flags, i, "team").ok().and_then(|v| v.as_int()).unwrap_or(0).clamp(0, 1) as u8;
            (i, l.kind, at, facing, team)
        })
        .collect();
    let drops: Vec<(usize, [f32; 3], f32)> =
        out.iter().filter(|p| p.1 == LabelKind::Drop).map(|p| (p.0, p.2, p.3)).collect();
    let order = fw::zone_order(&drops);
    out.sort_by_key(|p| match p.1 {
        LabelKind::Drop => (0, order.iter().position(|i| *i == p.0).unwrap_or(usize::MAX)),
        LabelKind::Base => (1, p.0),
        _ => (2, p.0),
    });
    out
}

/// The Firefight editor's readiness list: a drop (Save waits on it), the
/// defend points ([`bases_problem`]), crates, the wave set's problems against
/// the map, and whether the variant is saved. `bases` counts defend points by
/// team; `saved` is whether the edit target holds the variant.
pub fn checklist(drops: usize, bases: [usize; 2], crates: usize, problems: usize, saved: bool, dirty: bool) -> Vec<Check> {
    let bases_wrong = bases_problem(bases);
    vec![
        Check {
            label: "Wave drop",
            done: drops > 0,
            note: if drops > 0 { format!("{drops} placed") } else { "Place one: squads land there".into() },
            blocks: true,
        },
        Check {
            label: "Defend points",
            done: bases_wrong.is_none(),
            note: match bases_wrong {
                Some(why) => why,
                None if bases == [0, 0] => "Optional: found from the map's flags".into(),
                None => "One for each team".into(),
            },
            blocks: false,
        },
        Check {
            label: "Crates",
            done: crates > 0,
            note: if crates > 0 { format!("{crates} placed") } else { "Optional: weapon and ammo resupply".into() },
            blocks: false,
        },
        Check {
            label: "Waves",
            done: problems == 0,
            note: match problems {
                0 => "Every squad can spawn".into(),
                1 => "1 problem".into(),
                n => format!("{n} problems"),
            },
            blocks: false,
        },
        Check {
            label: "Saved",
            done: saved && !dirty,
            note: match (saved, dirty) {
                (_, true) => "Unsaved changes".into(),
                (false, false) => "Not in the edit target yet".into(),
                (true, false) => "Up to date".into(),
            },
            blocks: false,
        },
    ]
}

/// Why the game would build no ground over these defend points
/// (`firefight_kit`'s labels): it takes one for each team, or finds both
/// itself.
fn bases_problem(bases: [usize; 2]) -> Option<String> {
    let [red, blue] = bases;
    (bases != [0, 0] && bases != [1, 1]).then(|| format!("Place one for each team, or none ({red} red, {blue} blue)"))
}

/// The item collections of the open map a crate may spawn, by path.
pub fn item_collections(app: &App) -> Vec<String> {
    let Some(s) = app.session.scenario() else { return Vec::new() };
    let mut out: Vec<String> = s
        .tags
        .values()
        .filter(|t| t.group.to_string() == "itmc")
        .filter_map(|t| t.name.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The kill points a class's first squad in a set gets: the built-in
/// sets' scale (an Elite is 100), the bigger the class the more.
fn kill_points(class: &str) -> u16 {
    match class {
        "grunt" => 25,
        "jackal" | "drone" => 50,
        "elite" | "brute" => 100,
        "hunter" => 200,
        _ => 50,
    }
}

/// The arrivals the squads aimed at zone `zone` ask for.
pub fn arrivals_at(def: &Def, zone: usize) -> Vec<Arrival> {
    let mut out: Vec<Arrival> = def
        .rounds
        .iter()
        .flat_map(|r| &r.waves)
        .flat_map(|w| &w.squads)
        .filter(|s| matches!(s.drop, Drop::PreferZone(z) if usize::from(z) == zone))
        .map(|s| s.arrival)
        .collect();
    out.sort_by_key(|a| a.number());
    out.dedup();
    out
}

fn arrival_word(a: Arrival) -> &'static str {
    a.word()
}

impl App {
    /// The tool's state, made afresh for another map, and read from the
    /// edit target's variant of the map the first time.
    pub fn firefight_tool(&mut self) -> &mut FirefightTool {
        let map = self.session.map_name().map(str::to_owned);
        if self.game_setup.firefight.map != map {
            self.game_setup.firefight = FirefightTool { map: map.clone(), ..FirefightTool::default() };
            if let Some(map) = map {
                let target = self.patch_package(None);
                let rel = variant_doc::source_of(&map, "firefight");
                if let Ok(Some(doc)) = variant_doc::open(self, &target, &rel) {
                    let _ = self.firefight_take(&doc, &target, &rel);
                }
            }
            let snap = self.firefight_snapshot();
            self.game_setup.firefight.saved = Some(snap);
        }
        &mut self.game_setup.firefight
    }

    fn firefight_snapshot(&self) -> Snapshot {
        let t = &self.game_setup.firefight;
        Snapshot { waves: t.waves.clone(), home: t.home, supplies: t.supplies.clone(), marks: self.firefight_marks() }
    }

    /// Whether the tool has changes its variant does not.
    pub fn firefight_dirty(&self) -> bool {
        self.game_setup.firefight.saved.as_ref().is_some_and(|s| *s != self.firefight_snapshot())
    }

    /// The marks the variant writes: the open map's drops, defend points
    /// and cover.
    pub fn firefight_marks(&self) -> Vec<FlagMark> {
        places(&self.session)
            .into_iter()
            .map(|(_, kind, at, facing, team)| FlagMark {
                label: kind.text().to_owned(),
                number: None,
                at,
                facing,
                team: if kind == LabelKind::Base { team } else { 0 },
            })
            .collect()
    }

    /// Take a saved variant's waves, recipe and crates, and place its
    /// marks when the open map has none of its own.
    fn firefight_take(&mut self, doc: &forge_doc::ForgeDoc, package: &str, rel: &str) -> Result<(), String> {
        let parts = variant_doc::read(doc);
        let recipe = doc.ground_recipe().map_err(|e| e.to_string())?;
        let has_marks = !places(&self.session).is_empty();
        let t = &mut self.game_setup.firefight;
        if let Some(w) = parts.waves {
            t.waves = w;
        }
        if let Some(r) = recipe {
            t.home = r.home;
            t.classes = r.classes;
        }
        t.supplies = parts
            .spawners
            .iter()
            .filter_map(|s| {
                Some(Supply { kind: SupplyKind::of(&s.label)?, item: s.item.path.clone(), at: s.at, facing: s.facing })
            })
            .collect();
        t.source = Some((package.to_owned(), rel.to_owned()));
        if !has_marks {
            for f in parts.flags {
                let Some(kind) = LabelKind::of(&f.label).filter(|k| matches!(k, LabelKind::Drop | LabelKind::Base | LabelKind::Cover))
                else {
                    continue;
                };
                self.session.add_label_at(kind, f.at, f.facing, f.team, 0).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// [`super::SetupAction::Firefight`].
    pub(crate) fn firefight_edit(&mut self, edit: FirefightEdit) -> Result<(), String> {
        self.firefight_tool().apply(edit)
    }

    /// The document Save would write.
    pub fn firefight_document(&mut self, sha256: Sha256) -> Result<forge_doc::ForgeDoc, String> {
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        self.firefight_tool();
        let marks = self.firefight_marks();
        if !marks.iter().any(|m| m.label == LabelKind::Drop.text()) {
            return Err("place a wave drop first: a Firefight map needs one".into());
        }
        let t = &self.game_setup.firefight;
        let parts = Parts {
            flags: marks,
            spawners: t
                .supplies
                .iter()
                .map(|s| SpawnerMark {
                    label: s.kind.label().to_owned(),
                    item: TagKey { group: "itmc".into(), path: s.item.clone() },
                    at: s.at,
                    facing: s.facing,
                })
                .collect(),
            labels: Vec::new(),
            recipes: vec![t.recipe().to_recipe()],
            waves: Some(t.waves.clone()),
        };
        let title = variant_doc::title("Firefight", &map);
        variant_doc::compose(&map, sha256, &title, "Set up in ick's Firefight tool.", &parts)
    }

    /// **Test my waves** boots the game, which a page cannot.
    #[cfg(not(feature = "native"))]
    pub fn firefight_playtest(&mut self) -> Result<String, String> {
        Err(super::super::script_page::NO_GAME.to_owned())
    }

    /// **Test my waves**: boot the open map as a Forge session holding the
    /// editor's setup as it is now, unsaved edits included (marks, crates,
    /// the `ai_ground` recipe and the wave set: [`Self::firefight_document`]).
    /// It goes the way Forge's own Play does: the document becomes Forge's
    /// open variant and `Request::StartOwnForge` launches with it as
    /// `--map-variant` (`play/forge.rs`). In the game, Forge's **Test
    /// waves** (`forge.waves.test`) builds the AI ground when it is stale
    /// and runs this set (docs/extensions/forge/forge-firefight.md, "Test
    /// waves"). Refused while Forge is on, or while Forge's open variant has
    /// edits a replacement would lose. Answers what was booted, in words.
    #[cfg(feature = "native")]
    pub fn firefight_playtest(&mut self) -> Result<String, String> {
        use super::super::forge_variants::{Open, Origin};
        if self.forge_mode_on() {
            return Err("leave Forge first: the test opens these waves as Forge's map variant".into());
        }
        if let Some(open) = self.forge_variants.open.as_ref().filter(|o| o.dirty()) {
            return Err(format!("Forge's open variant {} has unsaved edits: save or close it first", open.doc.title));
        }
        if let Some(why) = bases_problem(self.firefight_bases()) {
            return Err(format!("defend points: {why}"));
        }
        let sha = variant_doc::base_hash(self)?;
        let doc = self.firefight_document(sha)?;
        let what = if self.firefight_dirty() {
            "your waves with their unsaved edits"
        } else if self.game_setup.firefight.source.is_some() {
            "your saved waves"
        } else {
            "your waves (not saved yet)"
        };
        self.forge_variants.open = Some(Open::new("firefight", Origin::Store, doc));
        self.pairing.requests.push(crate::play::pair::Request::StartOwnForge);
        Ok(format!("booting a Forge session with {what}: start them with Test waves in Forge's Waves screen"))
    }

    /// Save the setup as the open map's Firefight variant in `package`.
    pub fn firefight_save(&mut self, package: &str) -> Result<String, Refusal> {
        let map = self.session.map_name().ok_or_else(|| Refusal::Refused("no map is open".into()))?.to_owned();
        let sha = variant_doc::base_hash(self).map_err(Refusal::Failed)?;
        let doc = self.firefight_document(sha).map_err(Refusal::Refused)?;
        let rel = variant_doc::source_of(&map, "firefight");
        variant_doc::save(self, package, &rel, &doc)?;
        let snap = self.firefight_snapshot();
        let t = &mut self.game_setup.firefight;
        t.saved = Some(snap);
        t.source = Some((package.to_owned(), rel.clone()));
        Ok(rel)
    }

    /// The wave set's problems against the open map: a class the ground
    /// will not have, a preferred zone no drop is.
    pub fn firefight_problems(&mut self) -> Vec<Problem> {
        let drops = places(&self.session).iter().filter(|p| p.1 == LabelKind::Drop).count();
        let t = self.firefight_tool();
        fw::problems(&t.waves, &t.built_classes(), drops)
    }

    /// The open map's defend points, by team.
    fn firefight_bases(&self) -> [usize; 2] {
        let mut bases = [0usize; 2];
        for p in places(&self.session).iter().filter(|p| p.1 == LabelKind::Base) {
            bases[usize::from(p.4.min(1))] += 1;
        }
        bases
    }

    /// [`checklist`] for the open map.
    pub fn firefight_checklist(&mut self) -> Vec<Check> {
        let problems = self.firefight_problems().len();
        let dirty = self.firefight_dirty();
        let places = places(&self.session);
        let drops = places.iter().filter(|p| p.1 == LabelKind::Drop).count();
        let bases = self.firefight_bases();
        let t = self.firefight_tool();
        checklist(drops, bases, t.supplies.len(), problems, t.source.is_some(), dirty)
    }

    /// What `firefight.status` answers.
    pub fn firefight_json(&mut self) -> Value {
        let problems = self.firefight_problems();
        let dirty = self.firefight_dirty();
        let places = places(&self.session);
        let t = self.firefight_tool().clone();
        let checks = self.firefight_checklist();
        let blocked = self.map_mode_blocker();
        let mut zone = 0usize;
        let places: Vec<Value> = places
            .iter()
            .map(|&(index, kind, at, facing, team)| {
                let mut v = json!({"flag": index, "label": kind.text(), "position": at, "facing": facing});
                match kind {
                    LabelKind::Drop => {
                        v["zone"] = json!(zone);
                        v["arrivals"] = json!(arrivals_at(&t.waves, zone).into_iter().map(arrival_word).collect::<Vec<_>>());
                        zone += 1;
                    }
                    LabelKind::Base => v["team"] = json!(team),
                    _ => {}
                }
                v
            })
            .collect();
        json!({
            "map": t.map,
            "dirty": dirty,
            "source": t.source.as_ref().map(|(p, r)| json!({"package": p, "path": r})),
            "home": t.home,
            "classes": t.built_classes(),
            "places": places,
            "supplies": t.supplies.iter().map(|s| json!({
                "kind": s.kind.word(), "item": s.item, "position": s.at, "facing": s.facing,
            })).collect::<Vec<_>>(),
            "waves": t.waves,
            "round": t.round,
            "problems": problems.iter().map(|p| json!({
                "round": p.round, "wave": p.wave, "squad": p.squad, "what": p.what, "sentence": p.sentence(&t.waves),
            })).collect::<Vec<_>>(),
            "overlay": t.overlay,
            "checklist": checks.iter().map(Check::json).collect::<Vec<_>>(),
            "blocked": blocked,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_squad_edit_merges_its_fields_and_a_bad_one_changes_nothing() {
        let mut t = FirefightTool::default();
        let before = t.waves.clone();
        let set = json!({"class": "grunt", "drop": {"prefer_zone": 2}, "arrival": "pod"});
        t.apply(FirefightEdit::Squad { round: 0, wave: 0, squad: Some(0), set }).unwrap();
        let s = &t.waves.rounds[0].waves[0].squads[0];
        assert_eq!(s.class, "grunt");
        assert_eq!(s.drop, Drop::PreferZone(2));
        assert_eq!(s.arrival, Arrival::Pod);
        assert_eq!(arrivals_at(&t.waves, 2), [Arrival::Pod]);
        let after = t.waves.clone();
        assert!(t.apply(FirefightEdit::Squad { round: 0, wave: 0, squad: Some(0), set: json!({"class": "flood_king"}) }).is_err());
        assert!(t.apply(FirefightEdit::Squad { round: 9, wave: 0, squad: Some(0), set: json!({}) }).is_err());
        assert_eq!(t.waves, after, "a refused edit changes nothing");
        t.apply(FirefightEdit::ResetWaves).unwrap();
        assert_eq!(t.waves, before);
    }

    #[test]
    fn rounds_skulls_and_lives_are_edited_within_the_validators_bounds() {
        let mut t = FirefightTool::default();
        let n = t.waves.rounds.len();
        t.apply(FirefightEdit::AddRound).unwrap();
        assert_eq!(t.waves.rounds.len(), n + 1);
        t.apply(FirefightEdit::RemoveRound(n)).unwrap();
        t.apply(FirefightEdit::RoundSkulls { round: 0, skulls: vec![Skull::Catch] }).unwrap();
        assert_eq!(t.waves.rounds[0].skulls_on, [Skull::Catch]);
        t.apply(FirefightEdit::Lives { pool_start: Some(12), per_round_bonus: None }).unwrap();
        assert_eq!(t.waves.lives.pool_start, 12);
        assert_eq!(skull_of("black_eye"), Ok(Skull::BlackEye));
        assert!(skull_of("envy").is_err(), "Envy has no Firefight effect");
        assert!(t.apply(FirefightEdit::Home(2)).is_err());
    }

    #[test]
    fn a_wave_gap_and_the_set_rules_are_edited_within_the_validators_bounds() {
        let mut t = FirefightTool::default();
        t.apply(FirefightEdit::WaveGap { round: 0, wave: 1, gap_ticks: 600 }).unwrap();
        assert_eq!(t.waves.rounds[0].waves[1].gap_ticks, 600);
        assert!(t.apply(FirefightEdit::WaveGap { round: 0, wave: 99, gap_ticks: 30 }).is_err());
        assert!(t.apply(FirefightEdit::WaveGap { round: 0, wave: 0, gap_ticks: 99_999 }).is_err(), "at most 9,000 ticks");
        // Holdout is one set, played once: a scale needs it endless.
        assert!(!t.waves.set.endless);
        assert!(t.apply(FirefightEdit::SetRules { endless: None, scale: Some(250) }).is_err(), "a scale needs an endless set");
        t.apply(FirefightEdit::SetRules { endless: Some(true), scale: Some(250) }).unwrap();
        assert!(t.waves.set.endless && t.waves.set.scale == 250);
        assert!(t.apply(FirefightEdit::SetRules { endless: None, scale: Some(501) }).is_err());
        t.apply(FirefightEdit::SetSkulls(vec![Skull::Iron])).unwrap();
        t.apply(FirefightEdit::SetRules { endless: Some(false), scale: None }).unwrap();
        assert!(t.waves.set.scale == 0 && t.waves.set.skulls.is_empty(), "finite drops what needs endless");
    }

    #[test]
    fn the_checklist_waits_on_a_drop_and_wants_a_defend_point_for_each_team() {
        let c = checklist(0, [0, 1], 0, 2, false, false);
        assert_eq!(c.iter().filter(|c| c.blocks && !c.done).count(), 1);
        assert_eq!(c[0].label, "Wave drop");
        assert_eq!(c[1].note, "Place one for each team, or none (0 red, 1 blue)");
        assert_eq!(c[3].note, "2 problems");
        assert_eq!(c[4].note, "Not in the edit target yet");
        let c = checklist(3, [0, 0], 2, 0, true, false);
        assert!(c.iter().all(|c| c.done), "{c:?}");
        assert_eq!(checklist(3, [1, 1], 0, 0, true, true)[1].note, "One for each team");
        assert_eq!(checklist(3, [1, 1], 0, 0, true, true)[4].note, "Unsaved changes");
    }

    #[test]
    fn every_arrival_is_set_by_its_word_and_read_back_at_its_drop() {
        let mut t = FirefightTool::default();
        for a in Arrival::ALL {
            let set = json!({"arrival": a.word(), "drop": {"prefer_zone": 1}});
            t.apply(FirefightEdit::Squad { round: 0, wave: 0, squad: Some(0), set }).unwrap();
            assert_eq!(t.waves.rounds[0].waves[0].squads[0].arrival, a);
            assert_eq!(arrival_word(a), a.word());
        }
        assert!(arrivals_at(&t.waves, 1).contains(&Arrival::Pelican));
    }

    #[test]
    fn crates_are_placed_moved_and_removed() {
        let mut t = FirefightTool::default();
        let crate_at = |x| Supply { kind: SupplyKind::Weapon, item: "multiplayer\\rockets".into(), at: [x, 0.0, 0.0], facing: 0.0 };
        t.apply(FirefightEdit::AddSupply(crate_at(1.0))).unwrap();
        assert_eq!(t.selected, Some(0));
        t.apply(FirefightEdit::MoveSupply { index: 0, at: [5.0, 0.0, 0.0], facing: Some(1.0) }).unwrap();
        assert_eq!(t.supplies[0].at[0], 5.0);
        assert!(t.apply(FirefightEdit::AddSupply(Supply { item: String::new(), ..crate_at(0.0) })).is_err());
        t.apply(FirefightEdit::RemoveSupply(0)).unwrap();
        assert!(t.supplies.is_empty());
        assert_eq!(SupplyKind::of("ff_ammo"), Some(SupplyKind::Ammo));
    }
}
