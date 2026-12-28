//! The sandbox swap as a tag source (docs/games/h1/asset-store.md, "Build
//! on load").
//!
//! [`SandboxSource`] reads a store's tags for one level and one target
//! sandbox. The build edits these tags as it reads them:
//!
//! | Tag | What the build changes |
//! |---|---|
//! | the scenario (`scnr`) | each placed object and each character palette entry swapped by role ([`Resolved::object`], [`Resolved::character`]); netgame item spawns and campaign starting profile weapons the same |
//! | an item or vehicle collection (`itmc`, `vehc`) | each entry's object swapped by role, the entry's variant picking the role among those naming its tag ([`Resolved::object_variant`]: `warthog` with `gauss` is the rocket warthog) and the swapped entry taking the target row's variant (none when it has none); an entry whose role is `none` is removed |
//! | the globals (`matg`) | the player units of the level's mode (`player_representations`), when the unit is not the target sandbox's own, and their `first_person_hands` when the target names arms (`player.arms`); in multiplayer, element 3 (a profile that picks the Elite) takes the target's Elite unit and arms (`player.elite`) where it names them; a mode with no unit is an error |
//! | the multiplayer Elite biped (`bipd`) | when the Elite row sets `camera` (Halo 1's does not: the biped's own), its standing and crouched camera heights |
//! | the multiplayer Elite's model (`hlmt`) | when the Elite row sets `vitality`, the maximum body and shield points in its first damage info |
//! | the multiplayer globals (`mulg`) | each weapon and vehicle list entry swapped by role; with the target's globals sheet, each event response's sound Halo 1's line or none ([`crate::sandbox_globals`]); with the target's `scoreboard`, the scoreboard HUD (universal `+0x540`) |
//! | a player unit's HUD (`nhdt`) | with the target's `health` Halo 1, Halo 1's health meter (a band of segments around the HUD's shield plate, drawing a bitmap the build fits to it) added; Halo 2 or 3, the meter removed ([`crate::sandbox_health`], [`crate::sandbox_health_meter`]) |
//! | any HUD (`nhdt`), the zoom copies too | its converted Halo 1 and Halo 3 crosshairs marked to turn red on an aim target ([`crate::sandbox_reticle`]) |
//! | a player unit (`bipd`, the Elite in multiplayer) whose `unit.hud` the role ladder fills ([`crate::facets`]) | its HUD interfaces (`unit +0x1a0`) the donor's: the `hud` axis's player unit of its role, or that sandbox's kind donor |
//! | a weapon (`weap`) whose `weapon.hud` the role ladder fills | its HUD reference (`+0x2b0`) the donor's: the `hud` axis's weapon of its role or of the role's alias; a weapon that zooms gets its own copy of that HUD when its donor HUD has no zoom piece (the zoom pieces of the `hud` sandbox's nearest-zoom weapon added) or has baked zoom labels (`5x`, `10x`, `2x`) that are not the weapon's magnifications (each label a text of the held weapon's magnification) ([`crate::sandbox_zoom_hud`]) |
//! | a vehicle (`vehi`) whose `vehicle.drive` the role ladder fills, and its render and physics models | with a reader registered for its own model, the donor's drive refitted onto the vehicle's own ground points, markers for them on node 0, and its own mass; else, with a maker registered for the gameplay's model, that model's own drive record made from the vehicle's friction points and mass and the donor's tuning, and the vehicle marked as naming it; with neither, an error ([`vehicle_drive`]) |
//! | a vehicle (`vehi`) | each seat's entry prompt and the flip prompt another game names: its name in the HUD's string list (`<prefix><name>`) where a stored string list of its prefix holds its text; else the Halo 2 role donor's when the ladder fills `vehicle.prompts`, else its own ([`prompt_text`]) |
//! | the HUD's string list (`unic`, `hudg +0x3f8`) | the carried prompt rows, as a payload the build places after its own English rows ([`prompt_text`]) |
//! | a Halo 1 shader (`shad`) in a retail Halo 2 level | the `stem` and `spas` it names, where the level's copy (or a pass under it) is not the store's main file the shader was built on, become `halo1\<path>` copies of the main file ([`templates`]) |
//! | the HUD globals (`hudg`) the globals name | with the target's alarms for the level's mode, Halo 1's warning sounds in place of the sound cues |
//! | a player unit's animation graph (`jmad`) with no `dual` class, when the Weapons axis's game answers `weapon.dual_wield` other than off | the Weapons axis player's dual classes, retargeted onto its skeleton by node role into the modes it has; a skeleton that does not map, or a graph left without one, is an error ([`dual_wield`]) |
//!
//! With the target's damage table sheet (`damage`), the globals' damage
//! table (`matg +0xd0`) takes the sheet's groups and armour modifiers
//! ([`sheets::merge_damage_table`]; docs/games/h3/bipeds.md, "Shields and
//! damage").
//!
//! The globals' materials (`matg +0x150`) take Halo 3's global materials
//! after Halo 2's ([`sheets::append_materials`], docs/games/h3/geometry.md,
//! "Global materials"): with the target's materials sheet (`materials`),
//! with their own values; for a Halo 3 level, or a build that reads Halo 3
//! tags (Halo 3 weapons on a Halo 2 level), in a sandbox with none, each
//! as a copy of its Halo 2 alias, so the indices the level's collision,
//! models and projectile material responses hold resolve. A Halo 3 level whose store lacks the sheet is an
//! error naming it.
//!
//! With the target's player globals sheet (`player_globals`), the globals
//! take its engine extension (the player information, the falling damage
//! effects, the grenade slots past Halo 2's and the biped movement table)
//! and its format ([`sheets::copy_extension`]): the numbers a registered
//! movement step reads from the match's globals (docs/games/h3/bipeds.md,
//! "The engine host"). A sheet the store lacks is an error naming it.
//!
//! With the target's globals sheet (`globals`), the globals also take its
//! global sounds, grenade rows and falling damage
//! (docs/games/h1/assets/global-sounds.md). A Halo 1 key a sheet names that
//! the store lacks is logged once, by name, and its slot stays empty; a
//! sheet the store lacks is logged once and the level's own fields stay.
//!
//! A swap that has a target tag points the palette entry (or a new one) at
//! it; one that drops removes the placement. An object a script names
//! (`name_index` set) stays the level's own when the target's `keep` says
//! `scripted`. Campaign weapon replacements keep the scripted placement
//! and replace the weapon in its existing slot, also used by squad starts.
//! For other kinds, an entry the swap left with no placement is removed and
//! the placements are numbered again, as is each `object_names` entry that
//! named a placement. A role with no row, alias or `none` in the target is an
//! error naming the role and the sandbox file; nothing falls back to another
//! game's tag.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use map::FourCC;

pub(crate) mod dual_wield;
mod first_person;
mod prompt_text;
pub(crate) mod refit;
mod rider;
mod seat_modes;
mod templates;
mod vehicle_drive;
mod package_movement;
pub(crate) use package_movement::{finish_units, unbound_units};
mod weapon_modes;
pub use dual_wield::{DualBiped, DualModes, DualWield, Retargeted};
pub use prompt_text::PromptGap;
pub use templates::PinnedTemplate;
pub use vehicle_drive::{DRIVE_SPAN, GROUND_SPAN};
use templates::TemplatePins;
use tags::defs::{Record, Str, Target, Val, decode, encode_as};
use tags::repo::{Body, Error, LooseTag, RawRes, Result, TagKey, TagSource, Value};

use crate::edit::def_of;
use crate::facets::{self, Step};
use crate::sandbox::{CameraHeights, CharSwap, Resolved, Swap, Vitality, WEAPON_HUD};
use crate::sandbox_health;
use crate::sandbox_weapon_icon as icon;
use crate::sandbox_zoom_hud as zoom;
use crate::sandbox_reticle;
use crate::sandbox_health_meter;
use crate::sandbox_globals::{self as sheets, Copied};

/// The item's prompt strings a weapon takes from its HUD donor
/// (`item.pickup_message` to `item.switch_to_from_ai_message`, `+0xcc..+0xf0`).
const WEAPON_PROMPTS: [&str; 10] = [
    "pickup_message",
    "swap_message",
    "pickup_or_dual_wield_message",
    "swap_or_dual_wield_message",
    "dual_wield_only_message",
    "picked_up_message",
    "singular_quantity_message",
    "plural_quantity_message",
    "switch_to_message",
    "switch_to_from_ai_message",
];

/// `vehi`'s seats block (`+0x1c8`), a seat's entry prompt (`+0x84`) and
/// flags (`+0x0`), and the vehicle's flip prompt (`+0x21c`).
const VEHICLE_SEATS: &str = "seats";
const SEAT_PROMPT: &str = "enter_seat_string";
const VEHICLE_FLIP: &str = "flip_message";

/// What a seat is for: its flags' driver bit (2), gunner bit (3), else a
/// passenger's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SeatKind {
    Driver,
    Gunner,
    Passenger,
}

impl SeatKind {
    /// The kind of a seat whose flags are `flags`.
    fn of(flags: u32) -> SeatKind {
        if flags & (1 << 2) != 0 {
            SeatKind::Driver
        } else if flags & (1 << 3) != 0 {
            SeatKind::Gunner
        } else {
            SeatKind::Passenger
        }
    }
}

fn seat_kind(seat: &Record) -> SeatKind {
    let flags = seat
        .bytes("flags", 4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0, u32::from_le_bytes);
    SeatKind::of(flags)
}

/// The donor's seat that seat `i` of `kinds` takes its prompt from: the
/// nth donor seat of its kind, n being the seats of its kind before it;
/// past the last, the last; with none of the kind, the donor's first.
fn paired_seat<'a>(donor: &'a [Record], kinds: &[SeatKind], i: usize) -> Option<&'a Record> {
    let n = kinds[..i].iter().filter(|k| **k == kinds[i]).count();
    let same: Vec<&Record> = donor.iter().filter(|s| seat_kind(s) == kinds[i]).collect();
    same.get(n).or(same.last()).copied().or(donor.first())
}

/// A player unit's HUD interfaces (`bipd`, `unit +0x1a0`).
const UNIT_HUDS: &str = "unit.hud_interfaces";

/// A scenario's placeable object kinds: the object type's index
/// (`tags::object::OBJECT_TYPES`), the placement block and its palette.
struct Kind {
    ty: i64,
    group: &'static [u8; 4],
    placements: &'static str,
    palette: &'static str,
}

const KINDS: &[Kind] = &[
    Kind { ty: 0, group: b"bipd", placements: "bipeds", palette: "bipeds_palette" },
    Kind { ty: 1, group: b"vehi", placements: "vehicles", palette: "vehicles_palette" },
    Kind { ty: 2, group: b"weap", placements: "weapons", palette: "weapons_palette" },
    Kind { ty: 3, group: b"eqip", placements: "equipment", palette: "equipment_palette" },
    Kind { ty: 6, group: b"scen", placements: "scenery", palette: "scenery_palette" },
    Kind { ty: 7, group: b"mach", placements: "machines", palette: "machines_palette" },
    Kind { ty: 9, group: b"ligh", placements: "light_fixtures", palette: "light_fixture_palette" },
    Kind { ty: 10, group: b"ssce", placements: "sound_scenery", palette: "sound_scenery_palette" },
    Kind { ty: 11, group: b"bloc", placements: "crates", palette: "crates_palette" },
];

/// What the swap did, for the report and the tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Placements, items and campaign profile weapons moved to the target's tag.
    pub swapped: usize,
    /// Placements and items removed, and campaign profile weapon slots cleared.
    pub dropped: usize,
    /// Placements a script names, left as the level has them.
    pub kept: usize,
    /// Character palette entries moved to the target's `char`.
    pub characters: usize,
    /// Player units of the level's mode (globals), each the target's: set
    /// by the swap or already its own.
    pub players: usize,
    /// Weapon and vehicle list entries (multiplayer globals) swapped.
    pub list_entries: usize,
    /// Multiplayer globals given the target's scoreboard (`scoreboard`).
    pub scoreboards: usize,
    /// Global materials appended to the globals: Halo 3's, ported (the
    /// target's `materials`) or as their Halo 2 aliases.
    pub materials: usize,
    /// Damage groups the target's damage table sheet (`damage`) gave the
    /// globals' damage table.
    pub damage_groups: usize,
    /// Bytes of engine extension the target's player globals sheet
    /// (`player_globals`) gave the globals.
    pub player_numbers: usize,
    /// Fields and event responses given the sheets' Halo 1 values
    /// (global sounds, grenade rows, falling damage, announcer lines,
    /// HUD alarms).
    pub sheet_fields: usize,
    /// Player HUDs (`nhdt`) that gained or lost the health widget.
    pub health_huds: usize,
    /// Player HUDs the health meter or the shield warning was refused for
    /// ([`SandboxSource::player_hud`]): each is served as the store has it
    /// (logged once).
    pub health_gaps: Vec<HealthGap>,
    /// HUDs (`nhdt`) whose converted reticles were marked to turn red on
    /// an aim target ([`crate::sandbox_reticle`]).
    pub reticle_huds: usize,
    /// Weapons given a HUD of their own with zoom pieces copied in
    /// ([`crate::sandbox_zoom_hud`]).
    pub zoom_huds: Vec<ZoomHud>,
    /// Weapons given a picture drawn from their own model
    /// ([`crate::sandbox_weapon_icon`]).
    pub weapon_icons: Vec<WeaponIcon>,
    /// Weapons whose own panel is kept because the picture could not be fitted.
    pub weapon_picture_gaps: Vec<WeaponPictureGap>,
    /// Halo 2 templates a level's copy of differs from the store's main
    /// file, which the Halo 1 shaders are built on: the Halo 1 shaders draw
    /// with a copy of the main file ([`templates`]).
    pub pinned_templates: Vec<PinnedTemplate>,
    /// The ladder's fills written into a tag ([`crate::facets`]): object,
    /// facet, rung and donor. A fill whose donor's value the object already
    /// has is not listed.
    pub fills: Vec<Step>,
    /// Vehicle prompts whose text no stored string list holds
    /// ([`prompt_text`]): each shows its Halo 2 role donor's prompt, or none.
    pub prompt_gaps: Vec<PromptGap>,
    /// Rows the HUD's string list gained: vehicle prompts in their own
    /// game's text ([`prompt_text`]).
    pub carried_prompts: usize,
    /// Event responses left with no sound: Halo 1 has no line for them.
    pub silenced: usize,
    /// Halo 1 tags the sheets name that the store lacks: each slot is
    /// empty (logged once).
    pub missing: Vec<TagKey>,
    /// Seat labels a multiplayer player's graph took as a second name for
    /// one of its own modes of the same seat kind ([`rider::share`]).
    pub seat_modes: Vec<SeatMode>,
    /// Seat labels a multiplayer player's graph has no mode for and no
    /// mode of the seat's kind to share: that player cannot take the seat
    /// (logged once).
    pub seat_gaps: Vec<SeatGap>,
    /// The build's dual wield: the Weapons axis's game's `weapon.dual_wield`
    /// answer and how each player biped holds two ([`dual_wield`]).
    pub dual_wield: Option<DualWield>,
}

/// A seat label a player's graph answers with one of its own modes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatMode {
    /// The rider graph (`jmad`).
    pub graph: TagKey,
    /// The seat's label, the new mode name.
    pub seat: String,
    /// The graph's mode it shares.
    pub mode: String,
}

/// A player HUD that draws no health meter, or no shield warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HealthGap {
    /// The HUD (`nhdt`).
    pub hud: TagKey,
    /// Why the build left it out.
    pub why: String,
}

/// A seat a player's graph has no mode for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatGap {
    /// The rider graph (`jmad`).
    pub graph: TagKey,
    /// The vehicle whose seat it is.
    pub vehicle: TagKey,
    /// The seat's label.
    pub seat: String,
}

/// A zooming weapon's own copy of the donor's weapon HUD, with the zoom
/// pieces of another weapon's HUD added, its baked zoom labels made text of
/// the held weapon's magnification, or both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoomHud {
    /// The weapon.
    pub weapon: TagKey,
    /// The new HUD, the weapon's `+0x2b0`.
    pub hud: TagKey,
    /// The donor's HUD it is a copy of.
    pub base: TagKey,
    /// The weapon whose HUD gave the zoom pieces; none when the donor's HUD
    /// had its own.
    pub zoom_from: Option<TagKey>,
    /// How many pieces (widgets and screen effects) were added.
    pub pieces: usize,
    /// How many baked zoom label widgets became a text widget of the
    /// weapon's magnification ([`zoom::replace_labels`]).
    pub labels: usize,
}

/// A weapon of another game given its own picture on the HUD's weapon
/// panel, drawn from its model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponIcon {
    /// The weapon.
    pub weapon: TagKey,
    /// The HUD it draws, the weapon's `+0x2b0`: its own copy of the donor's
    /// (the zoom copy when it has one).
    pub hud: TagKey,
    /// The donor bitmap whose picture was replaced, and the bitmap that
    /// replaces it in the copy.
    pub from: TagKey,
    pub bitmap: TagKey,
    /// The picture's size in pixels, inside the donor's box.
    pub size: (usize, usize),
    /// How the drawer oriented and sized it.
    pub drawn: String,
}

/// One picture that the level could not put on a weapon panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponPictureGap {
    pub weapon: TagKey,
    pub panel: Option<TagKey>,
    pub why: String,
}

enum PictureError {
    Gap(String),
    Store(Error),
}

impl From<Error> for PictureError {
    fn from(error: Error) -> Self {
        Self::Store(error)
    }
}

type PictureResult<T> = std::result::Result<T, PictureError>;

struct PictureBitmap {
    tag: LooseTag,
    raws: Vec<(RawRes, Vec<u8>)>,
    size: (usize, usize),
    drawn: String,
}

/// The scenario and globals of a level, read from `inner` with the swaps
/// of sandbox `target` applied (module docs).
pub struct SandboxSource<S> {
    design: crate::hud_design::Design,
    design_store: std::path::PathBuf,
    inner: S,
    resolved: Resolved,
    target: String,
    scenario: TagKey,
    globals: TagKey,
    applied: Applied,
    material_remap: Option<sheets::MaterialRemap>,
    /// The built globals' material names, once prepared ([`Self::prepare_materials`]).
    material_names: Option<Vec<String>>,
    done: HashMap<TagKey, LooseTag>,
    /// Graphs created for the first-person slots of individual ported items.
    port_graphs: BTreeMap<TagKey, LooseTag>,
    /// Weapon HUDs made for zooming weapons ([`Self::zoom_hud`]).
    zoom_huds: BTreeMap<TagKey, LooseTag>,
    /// The store's main Halo 2 templates, for a retail Halo 2 level
    /// ([`Self::pin_templates_to`]); the Halo 1 copies it makes are served
    /// from here.
    pins: Option<TemplatePins>,
    /// The health meters' bitmaps ([`crate::sandbox_health_meter`]), one
    /// for each player HUD, and the pixels behind their raw resources by hash.
    strip_bitmaps: BTreeMap<TagKey, LooseTag>,
    strip_pixels: HashMap<[u8; 32], Vec<u8>>,
    /// CE equipment materials and model resources shared by this build.
    kit: h1_convert::kit::Palette,
    /// The inner source's keys, read once when a sheet asks.
    held: Option<HashSet<TagKey>>,
    /// The HUD globals the level's globals name, once looked up.
    hud_globals: Option<Option<TagKey>>,
    /// The HUDs (`nhdt`) of the target's player units, once looked up.
    player_huds: Option<HashSet<TagKey>>,
    /// Model reached through the multiplayer Elite biped and its sandbox maxima.
    elite_model: Option<(TagKey, Vitality)>,
    elite_camera: Option<(TagKey, CameraHeights)>,
    /// The role ladder's steps for the target ([`crate::facets::resolve`]).
    /// The tag the player numbers go in when the level's globals cannot
    /// grow ([`Self::player_numbers_apart`]); `None` puts them in the
    /// globals.
    numbers_apart: Option<TagKey>,
    steps: Vec<Step>,
    /// The registered readers of a vehicle's own drive and makers of a
    /// model's own drive record (`tags::facets::drives`), and the
    /// `vehicle.drive` fills planned with them ([`vehicle_drive`]).
    drive_set: tags::facets::Drives,
    drives: vehicle_drive::Plans,
    /// The vehicles' prompts and the HUD's list, once planned ([`prompt_text`]).
    prompt_plan: Option<prompt_text::Plan>,
    /// The payloads of the HUD's list served with carried prompts, by hash.
    prompt_payloads: HashMap<[u8; 32], Vec<u8>>,
    /// The graphs given the Weapons axis's dual modes ([`dual_wield`]),
    /// and the baked clips' resources by hash.
    dual_plans: BTreeMap<TagKey, dual_wield::Plan>,
    dual_raws: HashMap<[u8; 32], Vec<u8>>,
}

fn invalid(why: impl Into<String>) -> Error {
    Error::Invalid(why.into())
}

impl<S: TagSource> SandboxSource<S> {
    /// `inner` for the level whose scenario and globals are given, in the
    /// build for sandbox `target`.
    pub fn new(
        inner: S,
        resolved: Resolved,
        target: &str,
        scenario: TagKey,
        globals: TagKey,
    ) -> Result<Self> {
        Self::new_with_drives(inner, resolved, target, scenario, globals, tags::facets::drives())
    }

    /// [`Self::new`] with `drives` as the readers of a vehicle's own drive
    /// and makers of a model's record in place of the registered ones (`vehicle.drive`,
    /// [`vehicle_drive`]). A `vehicle.drive` fill with no donor fails here.
    pub fn new_with_drives(
        inner: S,
        resolved: Resolved,
        target: &str,
        scenario: TagKey,
        globals: TagKey,
        drives: tags::facets::Drives,
    ) -> Result<Self> {
        if resolved.get(target).is_none() {
            return Err(invalid(format!(
                "sandbox {target:?} is not one of the set's ({})",
                resolved
                    .sandboxes
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let mut source = Self::bare(inner, resolved, target, scenario, globals, drives);
        source.resolve_elite()?;
        source.resolve_facets()?;
        source.plan_dual_wield()?;
        source.plan_drives()?;
        Ok(source)
    }

    /// The source with nothing planned.
    fn bare(inner: S, resolved: Resolved, target: &str, scenario: TagKey, globals: TagKey, drives: tags::facets::Drives) -> Self {
        Self {
            inner,
            resolved,
            target: target.to_owned(),
            design: Default::default(),
            design_store: Default::default(),
            scenario,
            globals,
            applied: Applied::default(),
            material_remap: None,
            material_names: None,
            done: HashMap::new(),
            port_graphs: BTreeMap::new(),
            zoom_huds: BTreeMap::new(),
            pins: None,
            strip_bitmaps: BTreeMap::new(),
            strip_pixels: HashMap::new(),
            kit: Default::default(),
            held: None,
            hud_globals: None,
            player_huds: None,
            elite_model: None,
            elite_camera: None,
            steps: Vec::new(),
            numbers_apart: None,
            drive_set: drives,
            drives: Default::default(),
            prompt_plan: None,
            prompt_payloads: HashMap::new(),
            dual_plans: BTreeMap::new(),
            dual_raws: HashMap::new(),
        }
    }

    pub(crate) fn local_design(&mut self, store: &std::path::Path, editor: bool) -> std::result::Result<(),String> {
        let target = self.resolved.get(&self.target).expect("checked in new");
        let hud = facets::axis_sandbox(&self.resolved,target,"hud");
        self.design = crate::hud_design::Designs::read(store)?.0.remove(&hud.id).unwrap_or_default();
        self.design_store = store.to_path_buf();
        if editor {
            // The editor paints the current draft over the import-size box.
            self.design.pictures.clear();
        }
        Ok(())
    }

    /// The role ladder for the target: a gap fails the build, naming the
    /// object, the facet and the axis. The Elite is a subject in a
    /// multiplayer build only, where it is placed.
    fn resolve_facets(&mut self) -> Result<()> {
        let target = self.resolved.get(&self.target).expect("checked in new").clone();
        let multiplayer = target.player_elite.is_some() && self.scenario_type()? == Some(1);
        self.steps = facets::resolve(&self.resolved, &target, multiplayer)
            .map_err(|g| invalid(format!("sandbox {}: {g}", self.target)))?;
        Ok(())
    }

    /// Decides the build's dual wield from the Weapons axis's game's
    /// `weapon.dual_wield` answer and plans each player biped's dual modes
    /// ([`dual_wield::plan`]): a biped whose graph cannot take them fails
    /// the build, naming it.
    fn plan_dual_wield(&mut self) -> Result<()> {
        let target = self.resolved.get(&self.target).expect("checked in new").clone();
        let weapons = facets::axis_sandbox(&self.resolved, &target, "weapons").clone();
        let multiplayer = self.scenario_type()? == Some(1);
        let (record, plans) = dual_wield::plan(&mut self.inner, &weapons, &target, multiplayer)
            .map_err(|why| invalid(format!("sandbox {}: dual wield: {why}", self.target)))?;
        for biped in &record.bipeds {
            if biped.modes == DualModes::NoGraph {
                logging::log_once!(
                    warn,
                    target: "sandbox_dual_wield",
                    "sandbox {}: {}: no animation graph, so it plays no dual modes",
                    self.target,
                    biped.unit
                );
            }
        }
        self.applied.dual_wield = Some(record);
        self.dual_plans = plans;
        Ok(())
    }

    /// Gives graph `tag` the Weapons axis's dual modes when the plan names
    /// it, and counts them in the record.
    fn dual_modes(&mut self, tag: &mut LooseTag) -> Result<()> {
        let Some(plan) = self.dual_plans.get(&tag.key).cloned() else {
            return Ok(());
        };
        let done = dual_wield::retarget(&mut self.inner, &plan, tag, &mut self.dual_raws)
            .map_err(|why| self.fail(&tag.key, format!("dual modes from {}: {why}", plan.donor_graph)))?;
        if done.classes == 0 {
            return Err(self.fail(&tag.key, format!("{} gave no dual class", plan.donor_graph)));
        }
        let record = self.applied.dual_wield.as_mut().expect("planned with the record");
        for biped in record.bipeds.iter_mut().filter(|b| b.graph.as_ref() == Some(&tag.key)) {
            if let DualModes::Retargeted { done: d, .. } = &mut biped.modes {
                *d = done.clone();
            }
        }
        Ok(())
    }

    /// The role ladder's steps for the target, every subject's.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Puts the player numbers (the player globals sheet's extension) in a
    /// tag of their own instead of the level's globals, and returns its key
    /// for the build's roots; `None` when the target has no player globals
    /// sheet. A retail level's globals stay at the first metadata address,
    /// where Halo 2 finds them, and cannot grow there (their root is
    /// `0x284` bytes, the extension ends at `0x304`); the game finds the
    /// numbers by the tag's Halo 3 format (`sim_bridge::tag_store::globals`).
    /// The tag is the level's globals, swapped as for the level, with the
    /// extension copied in: every tag it names the globals name already.
    pub fn player_numbers_apart(&mut self) -> Option<TagKey> {
        self.resolved.get(&self.target).and_then(|s| s.player_globals.clone())?;
        let key = TagKey::new(FourCC(*b"matg"), NUMBERS_APART.to_owned());
        self.numbers_apart = Some(key.clone());
        Some(key)
    }

    /// The tag [`Self::player_numbers_apart`] names.
    fn numbers_apart_tag(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        let globals = self.globals.clone();
        let Some(mut tag) = self.read(&globals)? else {
            return Ok(None);
        };
        tag.key = key.clone();
        let tag = self.copy_numbers(tag)?;
        self.done.insert(key.clone(), tag.clone());
        Ok(Some(tag))
    }

    /// Writes each fill of `tag`'s object, by its facet's writer.
    fn fill(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let fills: Vec<Step> = self
            .steps
            .iter()
            .filter(|s| s.object == tag.key && (s.rung.fills() || self.drive_planned(s) || self.picture_step(s)))
            .cloned()
            .collect();
        for step in fills {
            // `vehicle.drive` writes its planned fill, which records its
            // own step (a kind donor's when the ladder found none).
            if step.facet == vehicle_drive::FACET {
                let (out, done) = self.vehicle_drive(tag)?;
                tag = out;
                self.applied.fills.extend(done);
                continue;
            }
            if !step.rung.fills() && self.picture_step(&step) {
                // At home the same fitter runs without changing prompts.
                // A missing placement role can still be held, using the
                // HUD's starting panel. Neither changes the role ladder.
                let from = if step.rung == facets::Rung::Absent {
                    self.starter_panel(&step.sandbox).unwrap_or_else(|| step.object.clone())
                } else {
                    step.object.clone()
                };
                tag = self.weapon_hud(tag, &from, &step.sandbox)?.0;
                continue;
            }
            let Some(donor) = step.donor.clone() else { continue };
            let (out, changed) = match step.facet.as_str() {
                "unit.hud" => self.unit_hud(tag, &donor)?,
                "weapon.hud" => self.weapon_hud(tag, &donor, &step.sandbox)?,
                "vehicle.prompts" => self.vehicle_prompts(tag, &donor)?,
                other => return Err(self.fail(&step.object, format!("facet {other}: the build has no writer for it"))),
            };
            tag = out;
            if changed {
                self.applied.fills.push(step);
            }
        }
        Ok(tag)
    }

    fn picture_step(&self, step: &Step) -> bool {
        step.facet == "weapon.hud"
            && self.resolved.provider(&step.sandbox).is_some_and(|s| s.weapon_icon.is_some())
    }

    fn starter_panel(&self, sandbox: &str) -> Option<TagKey> {
        let s = self.resolved.provider(sandbox)?;
        s.starting.iter().find_map(|role| match s.role_row(role)? {
            crate::sandbox::Row::Tag(p) => Some(p.key.clone()),
            _ => None,
        })
    }

    /// Whether `step` is a `vehicle.drive` fill planned for its vehicle.
    fn drive_planned(&self, step: &Step) -> bool {
        step.facet == vehicle_drive::FACET && self.drives.vehicles.contains_key(&step.object)
    }

    /// What the swaps did so far (the tags read).
    pub fn applied(&self) -> &Applied {
        &self.applied
    }

    /// The source under the swaps.
    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    fn fail(&self, key: &TagKey, why: impl std::fmt::Display) -> Error {
        invalid(format!("sandbox {}: {key}: {why}", self.target))
    }

    fn rec_of(&self, tag: &LooseTag) -> Result<Record> {
        let def = def_of(tag.key.group).map_err(|e| self.fail(&tag.key, e))?;
        decode(def, tag).map_err(|e| self.fail(&tag.key, format!("reading the tag: {e}")))
    }

    fn tag_of(&self, key: &TagKey, old: &LooseTag, rec: &Record) -> Result<LooseTag> {
        let def = def_of(key.group).map_err(|e| self.fail(key, e))?;
        let Body::Tree(t) = &old.body else {
            return Err(self.fail(key, "an alias has no bytes of its own"));
        };
        // A swapped tag keeps the format of the tag it was read from.
        let mut out = encode_as(def, key.clone(), rec, t.region, t.format)
            .map_err(|e| self.fail(key, format!("writing the tag: {e}")))?;
        if let Body::Tree(nt) = &mut out.body {
            nt.losses = t.losses.clone();
        }
        Ok(out)
    }

    fn scenario_type(&mut self) -> Result<Option<i64>> {
        let key = self.scenario.clone();
        let Some(tag) = self.inner.read(&key)? else {
            return Ok(None);
        };
        let rec = self.rec_of(&tag)?;
        Ok(match rec.get("scenario_type") {
            Some(Val::Int(n)) => Some(*n),
            _ => None,
        })
    }

    /// Multiplayer players can spawn in either representation. Read the
    /// resolved lists and collections before the closure visits their graphs.
    /// Each player's graph first takes the seats installed copies of itself
    /// hold ([`rider::complete`]), then shares its own modes for the rest
    /// ([`Self::share_seats`]).
    pub(crate) fn multiplayer_seats(&mut self, store: &std::path::Path) -> Result<()> {
        let globals = self.globals.clone();
        let scenario = self.scenario.clone();
        let (players, vehicles) = rider::multiplayer(&globals, &scenario, |key| self.read(key))?;
        let wanted: BTreeSet<String> =
            vehicles.values().flatten().map(|s| s.label.clone()).collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let mut seats = vehicles.clone();
        for player in players {
            let graph = self.complete_rider(store, player.clone(), wanted.clone(), BTreeMap::new())?;
            self.share_seats(&player, &graph, &vehicles, &mut seats)?;
        }
        Ok(())
    }

    /// Gives each seat label of `vehicles` that `player`'s graph still has
    /// no mode for one of the graph's own modes of the same seat kind
    /// ([`rider::share`], [`seat_modes::add`]). The donor seats are looked
    /// for, in order: on the vehicle of the seat's vehicle's role in the
    /// player's own sandbox (its row, or its alias's row: Halo 2's
    /// Mongoose is its Ghost); on every vehicle whose role has the same
    /// type word (`vehicle.warthog.troop`: `warthog`); on every vehicle. The
    /// player's own sandbox's rows come first in each, then the other
    /// sources', then the level's vehicles. A label that finds no mode is
    /// listed in [`Applied::seat_gaps`] and logged.
    fn share_seats(
        &mut self,
        player: &TagKey,
        graph: &TagKey,
        vehicles: &BTreeMap<TagKey, Vec<rider::Seat>>,
        seats: &mut BTreeMap<TagKey, Vec<rider::Seat>>,
    ) -> Result<()> {
        let Some(have) = self.done.get(graph).and_then(LooseTag::tree).map(rider::modes) else {
            return Ok(());
        };
        let missing = vehicles
            .values()
            .flatten()
            .any(|s| !have.contains(&s.label));
        if !missing {
            return Ok(());
        }
        // The vehicles a rung can name, owned, with their roles.
        let game = level_store::key::Game::of_key(player);
        let own = self
            .resolved
            .sources()
            .find(|s| {
                s.player_multiplayer == *player
                    || s.player_elite.as_ref().is_some_and(|e| e.unit == *player)
            })
            .or_else(|| self.resolved.sources().find(|s| s.store_game() == game));
        let vehicle_rows = |s: &crate::sandbox::Sandbox| -> Vec<(String, TagKey)> {
            s.roles
                .iter()
                .filter_map(|(role, row)| match row {
                    crate::sandbox::Row::Tag(p) if p.key.group == FourCC(*b"vehi") => {
                        Some((role.clone(), p.key.clone()))
                    }
                    _ => None,
                })
                .collect()
        };
        let mut pool: Vec<(Option<String>, TagKey)> = Vec::new();
        for s in own.into_iter().chain(self.resolved.sources()) {
            for (role, key) in vehicle_rows(s) {
                if !pool.iter().any(|(_, k)| *k == key) {
                    pool.push((Some(role), key));
                }
            }
        }
        for key in vehicles.keys() {
            if !pool.iter().any(|(_, k)| k == key) {
                let role = self.resolved.role_of(key).map(|r| r.role.to_owned());
                pool.push((role, key.clone()));
            }
        }
        fn type_word(role: &str) -> Option<&str> {
            role.strip_prefix("vehicle.")?.split('.').next()
        }
        let mut ladders: Vec<(TagKey, [Vec<TagKey>; 3])> = Vec::new();
        for vehicle in vehicles.keys() {
            let role = self.resolved.role_of(vehicle).map(|r| r.role.to_owned());
            let donor = role
                .as_deref()
                .and_then(|r| own.and_then(|s| s.role_row(r)))
                .and_then(|row| match row {
                    crate::sandbox::Row::Tag(p) => Some(p.key.clone()),
                    crate::sandbox::Row::None => None,
                });
            let word = role.as_deref().and_then(type_word);
            let kin = pool
                .iter()
                .filter(|(r, _)| word.is_some() && r.as_deref().and_then(type_word) == word)
                .map(|(_, k)| k.clone())
                .collect();
            let any = pool.iter().map(|(_, k)| k.clone()).collect();
            ladders.push((vehicle.clone(), [donor.into_iter().collect(), kin, any]));
        }
        // A donor seat list read once per build; a vehicle the store cannot
        // read gives no seats.
        for key in pool.iter().map(|(_, k)| k) {
            if !seats.contains_key(key) {
                let rows = match self.inner.read(key) {
                    Ok(Some(tag)) => tag.tree().map(rider::seat_rows).unwrap_or_default(),
                    _ => Vec::new(),
                };
                seats.insert(key.clone(), rows);
            }
        }
        let mut aliases = BTreeMap::new();
        let mut gaps = Vec::new();
        for (vehicle, rungs) in &ladders {
            let ladder: Vec<Vec<&[rider::Seat]>> = rungs
                .iter()
                .map(|rung| rung.iter().filter_map(|k| seats.get(k).map(Vec::as_slice)).collect())
                .collect();
            for seat in rider::share(&have, &vehicles[vehicle], &ladder, &mut aliases) {
                gaps.push((vehicle.clone(), seat));
            }
        }
        for (vehicle, seat) in gaps {
            if aliases.contains_key(&seat) {
                continue;
            }
            logging::log_once!(
                warn,
                target: "sandbox_seats",
                "sandbox {}: {graph}: no mode of {vehicle}'s seat {seat:?}'s kind to share; the player cannot take it",
                self.target
            );
            self.applied.seat_gaps.push(SeatGap { graph: graph.clone(), vehicle, seat });
        }
        if aliases.is_empty() {
            return Ok(());
        }
        let added = match self.done.get_mut(graph).map(|t| &mut t.body) {
            Some(Body::Tree(tree)) => seat_modes::add(tree, &aliases),
            _ => Err("expected a rider animation graph".into()),
        };
        added.map_err(|e| self.fail(graph, e))?;
        for (seat, mode) in aliases {
            self.applied.seat_modes.push(SeatMode { graph: graph.clone(), seat, mode });
        }
        Ok(())
    }

    /// A script asks for a seat by its label. The admission check
    /// (0xc8200) requires a mode of that name on the rider's own graph.
    /// Keep the seat and the script intact, and share the rider's matching
    /// animations under the mission label in this image only.
    pub(crate) fn campaign_seats(&mut self, store: &std::path::Path) -> Result<()> {
        let sandbox = self.resolved.get(&self.target).expect("checked in new");
        if sandbox.campaign_seats.is_empty() {
            return Ok(());
        }
        let key = sandbox.player_campaign.clone();
        let configured = sandbox.campaign_seats.clone();
        // Read the palette after swapping roles. Named or scripted vehicles
        // can still belong to the mission even under a different preset.
        let scenario = self.read(&self.scenario.clone())?;
        let Some(tree) = scenario.as_ref().and_then(LooseTag::tree) else { return Ok(()) };
        let aliases = seat_modes::requested(tree, &configured);
        let mut wanted = BTreeSet::new();
        if level_store::key::Game::of_key(&key).is_some() {
            let vehicles: BTreeSet<_> = tree.nodes.iter().flat_map(|n| &n.fields).filter_map(|(_, v)| match v {
                Value::Ref(k) if k.group == FourCC(*b"vehi") => Some(k),
                _ => None,
            }).collect();
            for vehicle in vehicles {
                if let Some(tag) = self.inner.read(vehicle)? && let Some(t) = tag.tree() {
                    wanted.extend(rider::seats(t).cloned());
                }
            }
            wanted.extend(aliases.values().cloned());
        }
        if aliases.is_empty() && wanted.is_empty() {
            return Ok(());
        }
        self.complete_rider(store, key, wanted, aliases)?;
        Ok(())
    }

    /// Completes the rider graph of player unit `key` and returns the
    /// graph's key.
    fn complete_rider(
        &mut self,
        store: &std::path::Path,
        mut key: TagKey,
        wanted: BTreeSet<String>,
        aliases: BTreeMap<String, String>,
    ) -> Result<TagKey> {
        for (offset, group) in [(0x34, *b"hlmt"), (0x10, *b"jmad")] {
            key = self.inner.read(&key)?
                .and_then(|t| t.tree()?.nodes.first().and_then(|n| sheets::ref_at(n, offset)))
                .filter(|k| k.group == FourCC(group))
                .ok_or_else(|| self.fail(&key, format!("rider needs a {} reference", FourCC(group))))?;
        }
        // Keep the selected weapon bindings when the rider graph is cached.
        let mut graph = self.read(&key)?.ok_or_else(|| self.fail(&key, "missing rider graph"))?;
        rider::complete(store, &mut graph, wanted).map_err(|e| self.fail(&key, e))?;
        let Body::Tree(tree) = &mut graph.body else {
            return Err(self.fail(&key, "expected a rider animation graph"));
        };
        if !aliases.is_empty() {
            seat_modes::add(tree, &aliases).map_err(|e| self.fail(&key, e))?;
        }
        self.done.insert(key.clone(), graph);
        Ok(key)
    }

    fn resolve_elite(&mut self) -> Result<()> {
        let Some(elite) = self.resolved.get(&self.target).and_then(|s| s.player_elite.clone())
        else {
            return Ok(());
        };
        if elite.camera.is_none() && elite.vitality.is_none() {
            return Ok(());
        }
        match self.scenario_type()? {
            Some(1) => {}
            Some(_) => return Ok(()),
            None => return Err(self.fail(&self.scenario, "player.elite: missing scenario type")),
        }
        let unit = elite.unit;
        self.elite_camera = elite.camera.map(|c| (unit.clone(), c));
        let Some(vitality) = elite.vitality else { return Ok(()) };
        let model = match self.inner.read(&unit)? {
            Some(LooseTag {
                body: Body::Tree(t),
                ..
            }) => t
                .nodes
                .first()
                .filter(|root| root.count == 1 && root.bytes.len() >= 0x3c)
                .and_then(|root| sheets::ref_at(root, 0x34))
                .filter(|model| model.group == FourCC(*b"hlmt")),
            _ => None,
        };
        let model =
            model.ok_or_else(|| self.fail(&unit, "player.elite.vitality: missing biped model"))?;
        self.elite_model = Some((model, vitality));
        Ok(())
    }

    /// The multiplayer Elite biped: its camera heights (`player.elite.camera`).
    /// Its HUD is the role ladder's (`unit.hud`, [`Self::fill`]).
    fn elite_biped(&self, mut tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let camera = self.elite_camera.as_ref().filter(|(k, _)| *k == key).map(|(_, c)| *c);
        let Body::Tree(tree) = &mut tag.body else {
            return Err(self.fail(&key, "player.elite: expected a biped tree"));
        };
        let root = tree.nodes.first_mut().filter(|n| n.count == 1)
            .ok_or_else(|| self.fail(&key, "player.elite: invalid biped root"))?;
        if let Some(camera) = camera {
            camera.write(&mut root.bytes).map_err(|e| self.fail(&key, e))?;
        }
        Ok(tag)
    }

    /// The model's global damage info, element zero (hlmt +0x60). Preserve
    /// its materials, recharge and damage response, and all other model bytes.
    fn apply_vitality(&self, mut tag: LooseTag, vitality: Vitality) -> Result<LooseTag> {
        let missing = || {
            self.fail(
                &tag.key,
                "player.elite.vitality: invalid global damage info",
            )
        };
        let Body::Tree(tree) = &mut tag.body else {
            return Err(missing());
        };
        // The global damage info is a singleton. Check the header count as
        // well as the child node before writing the first element.
        if tree.nodes.first().and_then(|n| n.bytes.get(0x60..0x64)) != Some(&1u32.to_le_bytes()) {
            return Err(missing());
        }
        let at = sheets::child(tree, 0, 0x60).ok_or_else(missing)?;
        let damage = tree
            .nodes
            .get_mut(at)
            .filter(|n| n.count == 1 && n.size as usize == n.bytes.len())
            .ok_or_else(missing)?;
        vitality
            .write(&mut damage.bytes)
            .map_err(|e| self.fail(&tag.key, format!("player.elite.vitality: {e}")))?;
        Ok(tag)
    }

    /// The sandbox a tag belongs to by its path: the one whose non-empty
    /// prefix starts it, else the one with no prefix.
    fn owner(&self, key: &TagKey) -> Option<&str> {
        let by_prefix = self
            .resolved
            .sources()
            .filter(|s| !s.prefix.is_empty() && key.path.starts_with(&s.prefix))
            .map(|s| s.id.as_str())
            .next();
        by_prefix.or_else(|| {
            self.resolved
                .sources()
                .find(|s| s.prefix.is_empty())
                .map(|s| s.id.as_str())
        })
    }

    fn object(&self, key: &TagKey) -> Result<Swap> {
        self.object_variant(key, None)
    }

    /// As [`Self::object`] for an object of variant `variant`.
    fn object_variant(&self, key: &TagKey, variant: Option<&str>) -> Result<Swap> {
        self.resolved
            .object_variant(&self.target, key, false, variant)
            .map_err(|e| invalid(format!("sandbox {}: {e}", self.target)))
    }

    fn character(&self, key: &TagKey) -> Result<CharSwap> {
        self.resolved
            .character(&self.target, key)
            .map_err(|e| invalid(format!("sandbox {}: {e}", self.target)))
    }

    /// Ranked, scripted and promoted characters may each name a unique
    /// colour variant of the same unit. Its model still identifies the
    /// underlying body. Keep the character identity used by scripts and
    /// the mission's perception, equipment and major references intact.
    fn character_unit(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        const UNIT: usize = 0x0c;
        const MODEL: usize = 0x34;
        let Body::Tree(tree) = &mut tag.body else { return Ok(tag) };
        let Some(root) = tree.nodes.first_mut() else { return Ok(tag) };
        let Some(unit) = sheets::ref_at(root, UNIT).filter(|k| k.group == FourCC(*b"bipd")) else {
            return Ok(tag);
        };
        let base = if self.resolved.character_role_of(&unit).is_some() {
            unit.clone()
        } else if let Some(model) = self.inner.read(&unit)?
            .and_then(|t| sheets::ref_at(t.tree()?.nodes.first()?, MODEL))
            .filter(|k| k.group == FourCC(*b"hlmt"))
        {
            TagKey::new(unit.group, model.path)
        } else {
            return Ok(tag);
        };
        match self.character(&base)? {
            CharSwap::Replace { biped, .. } if unit != biped => {
                if root.bytes.len() < UNIT + 8 {
                    return Err(self.fail(&tag.key, "short character unit reference"));
                }
                sheets::set_ref(root, UNIT, Some(&biped));
                self.applied.characters += 1;
            }
            CharSwap::Drop => return Err(self.fail(&tag.key, format!("cannot drop the AI unit {unit}"))),
            _ => {}
        }
        Ok(tag)
    }

    fn keeps_scripted(&self) -> bool {
        self.resolved
            .get(&self.target)
            .is_some_and(|s| s.keep.iter().any(|k| k == "scripted"))
    }

    // ---- the scenario ----

    fn swap_scenario(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let mut rec = self.rec_of(&tag)?;
        let keep_scripted = self.keeps_scripted();
        // Placement numbers removed, per object type, for `object_names`.
        let mut removed: HashMap<i64, Vec<usize>> = HashMap::new();
        for kind in KINDS {
            let Some(gone) = self.swap_kind(&key, &mut rec, kind, keep_scripted)? else {
                continue;
            };
            if !gone.is_empty() {
                removed.insert(kind.ty, gone);
            }
        }
        self.renumber_names(&mut rec, &removed);
        self.swap_campaign_profiles(&key, &mut rec)?;
        self.swap_netgame(&key, &mut rec)?;
        self.swap_character_palette(&key, &mut rec)?;
        self.tag_of(&key, &tag, &rec)
    }

    /// One object kind's placements and palette. Returns the numbers of the
    /// placements removed, `None` when the scenario has no such block.
    fn swap_kind(
        &mut self,
        key: &TagKey,
        rec: &mut Record,
        kind: &Kind,
        keep_scripted: bool,
    ) -> Result<Option<Vec<usize>>> {
        let (Some(Val::Block(palette)), Some(Val::Block(placed))) = (
            rec.get(kind.palette).cloned(),
            rec.get(kind.placements).cloned(),
        ) else {
            return Ok(None);
        };
        let campaign_weapons = kind.group == b"weap"
            && matches!(rec.get("scenario_type"), Some(Val::Int(0)));
        let mut palette = palette;
        let mut placed = placed;
        // What each palette entry becomes, by its tag.
        let mut plan: Vec<Option<(Plan, Option<String>)>> = Vec::new();
        for entry in &palette {
            let plan_of = match palette_ref(entry) {
                None => None,
                Some((_, k)) if kind.group == b"bipd" => Some(match self.character(&k)? {
                    CharSwap::Itself => (Plan::Itself, None),
                    CharSwap::Drop => (Plan::Drop, None),
                    CharSwap::Replace { biped, .. } => (Plan::To(biped), None),
                }),
                Some((_, k)) => Some(match self.object(&k)? {
                    Swap::Itself => (Plan::Itself, None),
                    Swap::Drop => (Plan::Drop, None),
                    Swap::Replace { key, variant } => (Plan::To(key), variant),
                }),
            };
            plan.push(plan_of);
        }
        // Squad and starting-location loadouts index this same palette, even
        // slots with no ground placement. Never reorder or deduplicate it.
        if campaign_weapons {
            for (entry, action) in palette.iter_mut().zip(&plan) {
                if let Some((Plan::To(to), _)) = action {
                    if to.group != FourCC(*b"weap") {
                        return Err(self.fail(key, format!("weapon palette requires a weapon, got {to}")));
                    }
                    set_palette_ref(entry, to);
                }
            }
        }
        let used_before: BTreeSet<usize> = placed
            .iter()
            .filter_map(|p| placement(p).and_then(palette_index))
            .collect();
        let mut gone = Vec::new();
        let mut kept_rows: Vec<Record> = Vec::new();
        for (n, mut p) in placed.drain(..).enumerate() {
            let Some(r) = placement(&p) else {
                kept_rows.push(p);
                continue;
            };
            let (Some(pi), name) = (palette_index(r), name_index(r)) else {
                kept_rows.push(p);
                continue;
            };
            let Some(Some((what, variant))) = plan.get(pi).cloned() else {
                kept_rows.push(p);
                continue;
            };
            if matches!(what, Plan::Itself) {
                kept_rows.push(p);
                continue;
            }
            // A named pickup can be created or destroyed by script. Its
            // name belongs to the placement, independent of the weapon tag.
            let replace_pickup = campaign_weapons && matches!(what, Plan::To(_));
            if keep_scripted && name >= 0 && !replace_pickup {
                self.applied.kept += 1;
                kept_rows.push(p);
                continue;
            }
            match what {
                Plan::Itself => unreachable!("kept above"),
                Plan::Drop => {
                    self.applied.dropped += 1;
                    gone.push(n);
                }
                Plan::To(to) => {
                    if !campaign_weapons {
                        let at = match palette
                            .iter()
                            .position(|e| palette_ref(e).is_some_and(|(_, k)| k == to))
                        {
                            Some(i) => i,
                            None => {
                                let mut fresh = palette[pi].clone();
                                set_palette_ref(&mut fresh, &to);
                                palette.push(fresh);
                                palette.len() - 1
                            }
                        };
                        set_placement_index(&mut p, at);
                    }
                    if let Some(v) = &variant {
                        set_variant(&mut p, v).map_err(|e| {
                            self.fail(key, format!("{} placement {n}: {e}", kind.placements))
                        })?;
                    }
                    self.applied.swapped += 1;
                    kept_rows.push(p);
                }
            }
        }
        if campaign_weapons {
            rec.set(kind.palette, Val::Block(palette)).map_err(|e| self.fail(key, e))?;
            rec.set(kind.placements, Val::Block(kept_rows)).map_err(|e| self.fail(key, e))?;
            return Ok(Some(gone));
        }
        // A palette entry the swap emptied goes; the others keep their order.
        let used_after: BTreeSet<usize> = kept_rows
            .iter()
            .filter_map(|p| placement(p).and_then(palette_index))
            .collect();
        let emptied: BTreeSet<usize> = used_before
            .iter()
            .copied()
            .filter(|i| !used_after.contains(i))
            .collect();
        let mut remap: HashMap<usize, usize> = HashMap::new();
        let mut kept_palette = Vec::new();
        for (i, e) in palette.into_iter().enumerate() {
            if emptied.contains(&i) {
                continue;
            }
            remap.insert(i, kept_palette.len());
            kept_palette.push(e);
        }
        for p in &mut kept_rows {
            if let Some(i) = placement(p).and_then(palette_index)
                && let Some(&to) = remap.get(&i)
            {
                set_placement_index(p, to);
            }
        }
        rec.set(kind.palette, Val::Block(kept_palette))
            .map_err(|e| self.fail(key, e))?;
        rec.set(kind.placements, Val::Block(kept_rows))
            .map_err(|e| self.fail(key, e))?;
        Ok(Some(gone))
    }

    /// `object_names` entries of removed placements point nowhere; the
    /// others follow their placement's new number.
    fn renumber_names(&self, rec: &mut Record, removed: &HashMap<i64, Vec<usize>>) {
        let Some(Val::Block(names)) = rec.get_mut("object_names") else {
            return;
        };
        for n in names {
            let (Some(Val::Int(ty)), Some(Val::Int(at))) =
                (n.get("object_type"), n.get("placement_index"))
            else {
                continue;
            };
            let (ty, at) = (*ty, *at);
            let Some(gone) = removed.get(&ty) else {
                continue;
            };
            if at < 0 {
                continue;
            }
            let at = at as usize;
            let new = if gone.contains(&at) {
                -1
            } else {
                (at - gone.iter().filter(|&&g| g < at).count()) as i64
            };
            let _ = n.set("placement_index", Val::Int(new));
        }
    }

    /// Scripts pass an index into scnr +0xf8 to unit_add_equipment. Keep every
    /// profile in place, including empty rows. The runtime skips a null slot
    /// before reading its round counts (sim_grenade::profile_apply).
    fn swap_campaign_profiles(&mut self, key: &TagKey, rec: &mut Record) -> Result<()> {
        if !matches!(rec.get("scenario_type"), Some(Val::Int(0))) {
            return Ok(());
        }
        let Some(Val::Block(profiles)) = rec.get_mut("player_starting_profiles") else {
            return Ok(());
        };
        for (index, profile) in profiles.iter_mut().enumerate() {
            for slot in ["primary_weapon", "secondary_weapon"] {
                let Some(Val::Ref { target, .. }) = profile.get_mut(slot) else {
                    continue;
                };
                let Target::Key(from) = target else { continue };
                match self.object(from)? {
                    Swap::Itself => {}
                    Swap::Replace { key: to, .. } => {
                        if to.group != FourCC(*b"weap") {
                            return Err(self.fail(key, format!(
                                "profile {index} {slot} requires a weapon, got {to}"
                            )));
                        }
                        set_ref(profile, slot, &to);
                        self.applied.swapped += 1;
                    }
                    Swap::Drop => {
                        *target = Target::Null;
                        self.applied.dropped += 1;
                    }
                }
            }
        }
        Ok(())
    }

    /// Netgame item spawns name a weapon, vehicle or collection.
    fn swap_netgame(&mut self, key: &TagKey, rec: &mut Record) -> Result<()> {
        let Some(Val::Block(items)) = rec.get("netgame_equipment").cloned() else {
            return Ok(());
        };
        let mut out = Vec::new();
        for mut item in items {
            let Some(Val::Ref { target: Target::Key(k), .. }) = item.get("item").cloned() else {
                out.push(item);
                continue;
            };
            match self.object(&k)? {
                Swap::Itself => out.push(item),
                Swap::Drop => self.applied.dropped += 1,
                Swap::Replace { key: to, .. } => {
                    set_ref(&mut item, "item", &to);
                    self.applied.swapped += 1;
                    out.push(item);
                }
            }
        }
        rec.set("netgame_equipment", Val::Block(out))
            .map_err(|e| self.fail(key, e))
    }

    /// A collection a netgame spawn names (Halo 1's multiplayer spawns name
    /// collections, not items): each entry's object swapped by role; an
    /// entry the target has `none` for is removed.
    fn swap_collection(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let mut rec = self.rec_of(&tag)?;
        let Some(Val::Block(entries)) = rec.get("entries").cloned() else {
            return Ok(tag);
        };
        let mut out = Vec::new();
        for mut e in entries {
            let Some(Val::Ref { target: Target::Key(k), .. }) = e.get("object").cloned() else {
                out.push(e);
                continue;
            };
            // The entry's variant picks the role among those naming its tag
            // (`warthog` with `gauss` is the rocket warthog), and the
            // target's row gives the swapped entry its own variant, none
            // when the row has none: the old one names nothing there.
            let variant = match e.get("variant") {
                Some(Val::String(Str::Text(v))) if !v.is_empty() => Some(v.clone()),
                _ => None,
            };
            match self.object_variant(&k, variant.as_deref())? {
                Swap::Itself => out.push(e),
                Swap::Drop => self.applied.dropped += 1,
                Swap::Replace { key: to, variant } => {
                    set_ref(&mut e, "object", &to);
                    if let Some(v) = e.get_mut("variant") {
                        *v = Val::String(Str::Text(variant.unwrap_or_default()));
                    }
                    self.applied.swapped += 1;
                    out.push(e);
                }
            }
        }
        rec.set("entries", Val::Block(out))
            .map_err(|e| self.fail(&key, e))?;
        self.tag_of(&key, &tag, &rec)
    }

    /// The characters squads draw from. A cast with a `char` here is that
    /// `char`; one with none keeps the level's own. A cast the target has
    /// `none` for cannot take a squad with it. Multiplayer levels such
    /// as Turf can retain a palette without having any squads.
    fn swap_character_palette(&mut self, key: &TagKey, rec: &mut Record) -> Result<()> {
        let Some(Val::Block(mut palette)) = rec.get("character_palette").cloned() else {
            return Ok(());
        };
        let unused = matches!(rec.get("scenario_type"), Some(Val::Int(1)))
            && matches!(rec.get("squads"), Some(Val::Block(squads)) if squads.is_empty());
        for entry in &mut palette {
            let Some(Val::Ref { target: Target::Key(k), .. }) = entry.get("character").cloned()
            else {
                continue;
            };
            match self.character(&k)? {
                CharSwap::Itself => {}
                CharSwap::Replace { char: None, .. } => {}
                CharSwap::Replace { char: Some(c), .. } => {
                    set_ref(entry, "character", &c);
                    self.applied.characters += 1;
                }
                CharSwap::Drop if unused => {
                    // Preserve palette numbering without pulling the AI's
                    // entire dependency tree into a multiplayer map.
                    if let Some(Val::Ref { target, .. }) = entry.get_mut("character") {
                        *target = Target::Null;
                    }
                }
                CharSwap::Drop => {
                    return Err(self.fail(
                        key,
                        format!(
                            "the character {k} is `none` in the target: its squads cannot be \
                             dropped by this build"
                        ),
                    ));
                }
            }
        }
        rec.set("character_palette", Val::Block(palette))
            .map_err(|e| self.fail(key, e))
    }

    // ---- the globals ----

    fn swap_globals(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let mode = self.scenario_type()?;
        let target = self
            .resolved
            .get(&self.target)
            .expect("checked in new")
            .clone();
        // Elements 0 and 1 are the campaign's, 2 and 3 the multiplayer's.
        // Each: (element, its unit, its arms, whether the unit is named for
        // the element itself). In multiplayer the profile's species byte
        // picks 2 (0, the Chief) or 3 (1, the Elite)
        // (`h1_convert::globals::PLAYER_REPRESENTATION`).
        let arms = match mode {
            Some(0) => target.player_campaign_arms.clone().or_else(|| target.player_arms.clone()),
            _ => target.player_arms.clone(),
        };
        let picks: [(usize, TagKey, Option<TagKey>, bool); 2] = match mode {
            Some(0) => [
                (0, target.player_campaign.clone(), arms.clone(), false),
                (1, target.player_campaign.clone(), arms, false),
            ],
            Some(1) => {
                let elite = match &target.player_elite {
                    Some(e) => (3, e.unit.clone(), Some(e.arms.clone()), true),
                    None => (3, target.player_multiplayer.clone(), arms.clone(), false),
                };
                [(2, target.player_multiplayer.clone(), arms, false), elite]
            }
            _ => return Ok(tag),
        };
        let elements = picks.each_ref().map(|p| p.0);
        let mut rec = self.rec_of(&tag)?;
        let mut reps = match rec.get("player_representations") {
            Some(Val::Block(r)) => r.clone(),
            _ => Vec::new(),
        };
        // The player units the mode spawns as: each the target's, set or
        // already its own. A globals with none for the mode (Halo 2's main
        // menu globals) spawns no player: an error, never a build.
        let (mut set, mut units) = (0, 0);
        for (i, unit, arms, own) in picks {
            let Some(e) = reps.get_mut(i) else { continue };
            let Some(Val::Ref { target: Target::Key(old), .. }) = e.get("unit").cloned() else {
                continue;
            };
            units += 1;
            // A unit named for the element (the Elite) replaces whatever the
            // globals name there; the mode's own unit replaces another
            // game's only.
            let replace = if own { old != unit } else { self.owner(&old) != Some(self.target.as_str()) };
            if replace {
                set_ref(e, "unit", &unit);
                set += 1;
            }
            // The unit's first-person arms, where the target names them.
            // The engine binds the arms' nodes to the held weapon's
            // first-person graph by name (E `0x001dd4c0`, from
            // `0x00168083`): Halo 2's arms bind no node of a Halo 1
            // weapon's graph (docs/games/h1/multiplayer/multiplayer-sandbox.md,
            // "First-person arms").
            if let Some(arms) = &arms {
                let have = match e.get("first_person_hands") {
                    Some(Val::Ref { target: Target::Key(k), .. }) => Some(k),
                    _ => None,
                };
                if have != Some(arms) {
                    set_ref(e, "first_person_hands", arms);
                    set += 1;
                }
            }
        }
        if units == 0 {
            return Err(self.fail(
                &key,
                format!(
                    "the globals have no player unit for the scenario's mode (player \
                     representations {}, elements {elements:?} name none): the level would \
                     spawn no player",
                    reps.len()
                ),
            ));
        }
        self.applied.players += units;
        if set == 0 {
            return Ok(tag);
        }
        rec.set("player_representations", Val::Block(reps))
            .map_err(|e| self.fail(&key, e))?;
        self.tag_of(&key, &tag, &rec)
    }

    // ---- the multiplayer globals ----

    /// The weapon list (`+0x68`) and the vehicle list (`+0x70`) of the
    /// universal element: 8-byte tag references.
    fn swap_lists(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(tag);
        };
        let child = |tree: &tags::repo::Tree, node: usize, at: u32| -> Option<usize> {
            tree.nodes.get(node)?.fields.iter().find_map(|(o, v)| match v {
                Value::Block(c) if *o == at => Some(*c as usize),
                _ => None,
            })
        };
        let Some(universal) = child(tree, 0, 0x8) else {
            return Ok(tag);
        };
        let mut plans: Vec<(usize, u32, Swap)> = Vec::new();
        for list in [0x68u32, 0x70] {
            let Some(n) = child(tree, universal, list) else {
                continue;
            };
            for (o, v) in &tree.nodes[n].fields {
                if let Value::Ref(k) = v {
                    plans.push((n, *o, self.object_in(&k.clone())?));
                }
            }
        }
        let mut changes = 0;
        for (n, o, swap) in plans {
            let node = &mut tree.nodes[n];
            let at = node.fields.iter().position(|(f, _)| *f == o).expect("listed");
            match swap {
                Swap::Itself => {}
                Swap::Replace { key: to, .. } => {
                    node.fields[at].1 = Value::Ref(to.clone());
                    // The group word sits before the datum.
                    node.bytes[(o - 4) as usize..o as usize]
                        .copy_from_slice(&to.group.as_u32().to_le_bytes());
                    changes += 1;
                }
                Swap::Drop => {
                    node.fields.remove(at);
                    node.bytes[(o - 4) as usize..(o + 4) as usize].fill(0xff);
                    changes += 1;
                }
            }
        }
        self.applied.list_entries += changes;
        let _ = key;
        Ok(tag)
    }

    fn object_in(&self, key: &TagKey) -> Result<Swap> {
        self.resolved
            .list_entry(&self.target, key)
            .map_err(|e| invalid(format!("sandbox {}: {e}", self.target)))
    }
}

// ---- the sheets: Halo 1's global sounds ----

impl<S: TagSource> SandboxSource<S> {
    /// A sheet the target names, read; `None` (logged once) when the
    /// store lacks it.
    fn sheet(&mut self, key: &TagKey) -> Result<Option<tags::repo::Tree>> {
        match self.inner.read(key)? {
            Some(LooseTag { body: Body::Tree(t), .. }) => Ok(Some(t)),
            Some(_) => Err(self.fail(key, "a sheet is a tree, not an alias")),
            None => {
                logging::log_once!(
                    warn,
                    target: "h1_sounds",
                    "sandbox {}: the sheet {key} is not in the store; the level's own fields stay \
                     (h2 import halo1 --force converts it)",
                    self.target
                );
                Ok(None)
            }
        }
    }

    /// Runs `copy` over `tag`'s tree with the store's keys at hand, then
    /// counts and logs what it did.
    fn copy_into(
        &mut self,
        mut tag: LooseTag,
        copy: impl FnOnce(&mut tags::repo::Tree, &mut sheets::Has<'_>, &mut Copied),
    ) -> Result<LooseTag> {
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(tag);
        };
        if self.held.is_none() {
            self.held = Some(self.inner.keys().into_iter().collect());
        }
        let held = self.held.as_ref().expect("read above");
        let mut out = Copied::default();
        copy(tree, &mut |k: &TagKey| held.contains(k), &mut out);
        for k in &out.missing {
            logging::log_once!(
                warn,
                target: "h1_sounds",
                "sandbox {}: {}: {k} is not in the store; its slot stays empty",
                self.target,
                tag.key
            );
            if !self.applied.missing.contains(k) {
                self.applied.missing.push(k.clone());
            }
        }
        for n in &out.notes {
            logging::log_once!(warn, target: "h1_sounds", "sandbox {}: {}: {n}", self.target, tag.key);
        }
        self.applied.sheet_fields += out.fields;
        self.applied.silenced += out.silenced;
        Ok(tag)
    }

    fn globals_of(&self) -> crate::sandbox::GlobalSheets {
        self.resolved
            .get(&self.target)
            .map(|s| s.globals.clone())
            .unwrap_or_default()
    }

    /// The globals: each part's sheet's sounds, grenades and falling damage.
    fn globals_sheet(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let g = self.globals_of();
        let mut read: Vec<(TagKey, tags::repo::Tree)> = Vec::new();
        for k in [&g.water, &g.grenades, &g.falling].into_iter().flatten() {
            if read.iter().all(|(r, _)| r != k)
                && let Some(t) = self.sheet(k)?
            {
                read.push((k.clone(), t));
            }
        }
        let pick = |k: &Option<TagKey>| read.iter().find(|(r, _)| Some(r) == k.as_ref()).map(|(_, t)| t);
        let parts = [pick(&g.water), pick(&g.grenades), pick(&g.falling)];
        if parts.iter().all(Option::is_none) {
            return Ok(tag);
        }
        self.copy_into(tag, |t, has, out| sheets::copy_globals_from(t, parts, has, out))
    }

    /// Whether the globals take Halo 3's global materials: the target
    /// names a materials sheet, the level is Halo 3's, or the build reads
    /// Halo 3 tags (a mix with Halo 3 weapons on a Halo 2 level). Those
    /// tags index the materials past Halo 2's; without the appended
    /// materials a projectile's response rows and a `foot`'s effects name
    /// no material of the level, and no impact effect plays.
    fn halo3_materials(&self) -> bool {
        let target = self.resolved.get(&self.target);
        target.is_some_and(|s| s.materials.is_some() || self.resolved.takes_halo3_tags(s))
            || level_store::key::Game::Halo3.owns(&self.scenario)
    }

    /// Establish the material indices before the closure can read an
    /// object, even when its key precedes the globals in the roots.
    pub(crate) fn prepare_materials(&mut self, store: &std::path::Path) -> Result<()> {
        let key = self.globals.clone();
        if !self.halo3_materials() {
            // No material is appended: the level's own table is the one
            // converted responses are resolved against.
            if let Some(LooseTag { body: Body::Tree(level), .. }) = self.inner.read(&key)? {
                self.material_names = Some(sheets::material_names(&level).map_err(|e| self.fail(&key, e))?);
            }
            return Ok(());
        }
        let mut export = tags::repo::TagRepo::gameplay(store, map::CacheType::Multiplayer)?;
        let Some(LooseTag { body: Body::Tree(base), .. }) = export.read(&key)? else {
            return Err(self.fail(&key, "missing exported multiplayer globals"));
        };
        let Some(mut tag) = self.inner.read(&key)? else {
            return Err(self.fail(&key, "missing level globals"));
        };
        let Body::Tree(level) = &mut tag.body else {
            return Err(self.fail(&key, "level globals must be a tree"));
        };
        self.material_remap = sheets::MaterialRemap::prepare(&base, level).map_err(|e| self.fail(&key, e))?;
        // Keep the prepared globals through the normal swaps and closure.
        let built = self.build_globals(tag)?;
        if let Body::Tree(t) = &built.body {
            self.material_names = Some(sheets::material_names(t).map_err(|e| self.fail(&key, e))?);
        }
        self.done.insert(key, built);
        Ok(())
    }

    fn build_globals(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let tag = self.swap_globals(tag)?;
        let tag = self.globals_sheet(tag)?;
        let tag = self.materials(tag)?;
        let tag = self.damage_table(tag)?;
        self.player_numbers(tag)
    }

    /// The globals: Halo 3's global materials appended after Halo 2's
    /// ([`sheets::append_materials`]): ported, with the target's materials
    /// sheet; as their Halo 2 aliases, for a Halo 3 level in a sandbox with
    /// none. A Halo 3 level whose store lacks the sheet is an error: its
    /// collision and models index past Halo 2's materials.
    fn materials(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let named = self.resolved.get(&self.target).and_then(|s| s.materials.clone());
        // A Halo 3 level, or a build that reads Halo 3 tags (Halo 3 weapons
        // on a Halo 2 level), whose sandbox has no sheet takes the aliases.
        let halo3 = self.halo3_materials();
        let (key, port) = match named {
            Some(k) => (k, true),
            None if halo3 => (TagKey::new(FourCC(*b"matg"), h1_convert::materials::sheet::PATH.to_owned()), false),
            None => return Ok(tag),
        };
        let sheet = match self.inner.read(&key)? {
            Some(LooseTag { body: Body::Tree(t), .. }) => t,
            Some(_) => return Err(self.fail(&key, "a sheet is a tree, not an alias")),
            None => {
                return Err(self.fail(
                    &key,
                    "the Halo 3 global materials sheet is not in the store, and the level's collision and \
                     models index past Halo 2's materials: run `h2 import halo3 --force` to convert the \
                     level again (the import names why the sheet did not store; the store's `halo3/errors.txt` lists it \
                     under the sheet's key)",
                ));
            }
        };
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(tag);
        };
        match sheets::append_for_level(tree, &sheet, port, self.material_remap) {
            Ok(n) => self.applied.materials += n,
            Err(why) => return Err(self.fail(&tag.key, why)),
        }
        Ok(tag)
    }

    /// The globals: the target's damage table sheet's groups merged into
    /// the globals' damage table ([`sheets::merge_damage_table`]), so Halo
    /// 2's own damage reads the game's armour modifiers.
    fn damage_table(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let Some(key) = self.resolved.get(&self.target).and_then(|s| s.damage.clone()) else {
            return Ok(tag);
        };
        let Some(sheet) = self.sheet(&key)? else {
            return Ok(tag);
        };
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(tag);
        };
        match sheets::merge_damage_table(tree, &sheet) {
            Ok(n) => self.applied.damage_groups += n,
            Err(why) => return Err(self.fail(&tag.key, why)),
        }
        Ok(tag)
    }

    fn player_sheet(&mut self, key: &TagKey) -> Result<tags::repo::Tree> {
        let Some(LooseTag { body: Body::Tree(sheet), .. }) = self.inner.read(key)? else {
            return Err(self.fail(key, "the player globals sheet is missing, run `h2 import halo3 --force` to convert it"));
        };
        Ok(sheet)
    }

    /// The idle timer follows the first-person graph and arms on the
    /// weapons axis. Its reader takes the original matg even when the
    /// movement extension lives in a separate tag.
    fn player_numbers(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let target = self.resolved.get(&self.target).expect("checked in new");
        let timing = facets::axis_sandbox(&self.resolved, target, "weapons").player_globals.clone();
        let movement = target.player_globals.clone();
        if let Some(key) = timing {
            let sheet = self.player_sheet(&key)?;
            let Body::Tree(tree) = &mut tag.body else {
                return Err(self.fail(&tag.key, "the level globals are not a tree"));
            };
            sheets::copy_first_person_timing(tree, &sheet).map_err(|why| self.fail(&key, why))?;
            if self.numbers_apart.is_none() && movement.as_ref() == Some(&key) {
                return self.install_numbers(tag, &key, &sheet);
            }
        }
        if self.numbers_apart.is_some() {
            return Ok(tag);
        }
        self.copy_numbers(tag)
    }

    fn copy_numbers(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let Some(key) = self.resolved.get(&self.target).and_then(|s| s.player_globals.clone()) else {
            return Ok(tag);
        };
        let sheet = self.player_sheet(&key)?;
        self.install_numbers(tag, &key, &sheet)
    }

    /// The physics axis supplies the movement extension, else the gameplay
    /// axis (`Resolved::compose`).
    fn install_numbers(&mut self, mut tag: LooseTag, key: &TagKey, sheet: &tags::repo::Tree) -> Result<LooseTag> {
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(tag);
        };
        // Which sheet the build read, as the store's view gave it (a level's
        // variant, else the main file): its key, the root's size and the
        // movement table's presence.
        logging::log_once!(
            info,
            target: "h1_sounds",
            "sandbox {}: the player globals are read from {key}: root {:#x} bytes, {:?} format, movement table {}",
            self.target,
            sheet.nodes.first().map_or(0, |n| n.bytes.len()),
            sheet.format,
            if sheets::child(sheet, 0, sheets::H3_MOVEMENT as u32).is_some() { "present" } else { "absent" },
        );
        match sheets::copy_extension(tree, sheet) {
            Ok(n) => self.applied.player_numbers += n,
            Err(why) => return Err(self.fail(&tag.key, why)),
        }
        self.drop_unbuilt_grenades(&mut tag)?;
        Ok(tag)
    }

    /// The extension's grenade slots (`h3_grenades`, slots 2 and 3) whose
    /// tags the store cannot build whole (a model naming a shader the import
    /// never stored) are emptied and named, as an equipment row whose tag the
    /// store lacks is dropped: one grenade the store holds in part must not
    /// refuse the level.
    fn drop_unbuilt_grenades(&mut self, tag: &mut LooseTag) -> Result<()> {
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(());
        };
        let Some(block) = sheets::child(tree, 0, sheets::H3_GRENADES) else {
            return Ok(());
        };
        let mut node = tree.nodes[block].clone();
        if node.bytes.len() < node.count as usize * sheets::H3_GRENADE_SIZE {
            return Err(self.fail(&tag.key, format!("the extension's grenade block is {:#x} bytes for {} slots", node.bytes.len(), node.count)));
        }
        for slot in 0..node.count as usize {
            let at = slot * sheets::H3_GRENADE_SIZE;
            let keys: Vec<TagKey> = sheets::H3_GRENADE_REFS.iter().filter_map(|r| sheets::ref_at(&node, at + r)).collect();
            if keys.is_empty() {
                continue;
            }
            let closure = tags::repo::closure(&mut self.inner, &keys)?;
            if closure.missing.is_empty() {
                continue;
            }
            let list: Vec<String> = closure.missing.iter().take(3).map(|(k, from)| format!("{k} (named by {from})")).collect();
            logging::log_once!(
                warn,
                target: "h1_sounds",
                "sandbox {}: grenade slot {} is not buildable from the store ({}); the slot is dropped",
                self.target,
                slot + 2,
                list.join(", ")
            );
            for r in sheets::H3_GRENADE_REFS {
                sheets::set_ref(&mut node, at + r, None);
            }
        }
        tree.nodes[block] = node;
        sheets::prune(tree);
        Ok(())
    }

    /// The multiplayer globals: the announcer sheet's Halo 1 lines.
    fn announcer(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let Some(k) = self.globals_of().announcer else {
            return Ok(tag);
        };
        let Some(sheet) = self.sheet(&k)? else {
            return Ok(tag);
        };
        let lines = sheets::halo1_lines(&sheet);
        self.copy_into(tag, |t, has, out| sheets::copy_events(t, &lines, has, out))
    }

    /// The multiplayer globals: the target's scoreboard
    /// ([`sheets::set_scoreboard`]).
    fn scoreboard(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let Some(k) = self.resolved.get(&self.target).and_then(|s| s.scoreboard.clone()) else {
            return Ok(tag);
        };
        let Body::Tree(tree) = &mut tag.body else {
            return Ok(tag);
        };
        match sheets::set_scoreboard(tree, &k) {
            Ok(set) => self.applied.scoreboards += usize::from(set),
            Err(why) => return Err(self.fail(&tag.key, why)),
        }
        Ok(tag)
    }

    /// The HUD globals: the alarms of the mode's player unit.
    fn alarms(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let alarms = self
            .resolved
            .get(&self.target)
            .map(|s| s.player_alarms.clone())
            .unwrap_or_default();
        let k = match self.scenario_type()? {
            Some(0) => alarms[1].clone(),
            Some(1) => alarms[0].clone(),
            _ => None,
        };
        let Some(k) = k else {
            return Ok(tag);
        };
        let Some(sheet) = self.sheet(&k)? else {
            return Ok(tag);
        };
        self.copy_into(tag, |t, has, out| sheets::copy_cues(t, &sheet, has, out))
    }

    /// The HUDs (`nhdt`) the target's player units (multiplayer, campaign and
    /// the Elite) name in their HUD interfaces, as the build gives them (a
    /// filled `unit.hud` is the donor's). A unit the store lacks names none.
    fn player_huds(&mut self) -> Result<&HashSet<TagKey>> {
        if self.player_huds.is_none() {
            let target = self.resolved.get(&self.target).expect("checked in new").clone();
            let units = [Some(target.player_multiplayer), Some(target.player_campaign), target.player_elite.map(|e| e.unit)];
            let mut huds: HashSet<TagKey> = HashSet::new();
            for unit in units.into_iter().flatten() {
                // The unit as the build gives it: its HUD may be a donor's
                // ([`Self::fill`]).
                let Some(tag) = TagSource::read(self, &unit)? else { continue };
                let rec = self.rec_of(&tag)?;
                if let Some(Val::Block(interfaces)) = rec.at("unit.hud_interfaces") {
                    for i in interfaces {
                        if let Some(Val::Ref { target: Target::Key(k), .. }) = i.get("hud_interface") {
                            huds.insert(k.clone());
                        }
                    }
                }
            }
            self.player_huds = Some(huds);
        }
        Ok(self.player_huds.as_ref().expect("set above"))
    }

    /// A player unit's HUD: Halo 1's health widget added when the target's
    /// health is Halo 1's, removed otherwise. A plain shield meter also
    /// needs the depletion warning, independently of the health rules.
    ///
    /// A refusal is that HUD's gap ([`Self::health_gap`]), never the
    /// level's failure: the HUD is served without the piece refused.
    fn player_hud(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let health = self.resolved.get(&self.target).expect("checked in new").health;
        let mut rec = self.rec_of(&tag)?;
        let ammo = sandbox_health::shader();
        let changed = if health.needs_health_meter() {
            match self.health_meter(&key, &mut rec, &ammo)? {
                Ok(changed) => changed,
                Err(why) => {
                    self.health_gap(&key, format!("{why}: it draws no health meter"));
                    false
                }
            }
        } else {
            sandbox_health::remove_health(&mut rec)
        };
        // On a copy: a refusal leaves the HUD as it was.
        let mut warned = rec.clone();
        let warning = match sandbox_health::shield_warning(&mut warned, &ammo) {
            Ok(true) => {
                rec = warned;
                true
            }
            Ok(false) => false,
            Err(why) => {
                self.health_gap(&key, format!("{why}: its shield meter has no warning"));
                false
            }
        };
        if !changed && !warning {
            return Ok(tag);
        }
        self.applied.health_huds += 1;
        self.tag_of(&key, &tag, &rec)
    }

    /// Halo 1's health meter added to the player HUD `rec` (`key`), fitted
    /// to its shield plate: whether the HUD changed. The inner error is a
    /// refusal, with `rec` as it was: the store lacks the meter's shader
    /// or a bitmap of the plate, the HUD has no shield meter to fit to, or
    /// no band can be made for its plate.
    fn health_meter(&mut self, key: &TagKey, rec: &mut Record, ammo: &TagKey) -> Result<std::result::Result<bool, String>> {
        if self.held.is_none() {
            self.held = Some(self.inner.keys().into_iter().collect());
        }
        if !self.held.as_ref().expect("read above").contains(ammo) {
            return Ok(Err(format!("the health meter draws {ammo}, which the store lacks")));
        }
        let plate = match sandbox_health::plate_of(rec, ammo) {
            Ok(Some(plate)) => plate,
            Ok(None) => return Ok(Ok(false)),
            Err(why) => return Ok(Err(why)),
        };
        // The bitmaps of the shield plate, which the meter is fitted to.
        let mut art = BTreeMap::new();
        for layer in plate.layers() {
            if art.contains_key(&layer.bitmap) {
                continue;
            }
            let Some(found) = self.inner.read(&layer.bitmap)? else {
                return Ok(Err(format!("the health meter is fitted to {}, which the store lacks", layer.bitmap)));
            };
            art.insert(layer.bitmap.clone(), found);
        }
        let made =
            sandbox_health_meter::make(key, &plate, &art, &mut |r| self.inner.raw(r).map_err(|e| e.to_string()));
        let meter = match made {
            Ok(meter) => meter,
            Err(why) => return Ok(Err(why)),
        };
        let changed = match sandbox_health::add_health(rec, &meter, ammo) {
            Ok(changed) => changed,
            Err(why) => return Ok(Err(why)),
        };
        for (res, bytes) in meter.raws {
            self.strip_pixels.insert(res.hash, bytes);
        }
        self.strip_bitmaps.insert(meter.bitmap.key.clone(), meter.bitmap);
        Ok(Ok(changed))
    }

    /// One player HUD's gap: logged once and listed in
    /// [`Applied::health_gaps`] once.
    fn health_gap(&mut self, hud: &TagKey, why: String) {
        logging::log_once!(warn, target: "sandbox_health", "sandbox {}: {hud}: {why}", self.target);
        let gap = HealthGap { hud: hud.clone(), why };
        if !self.applied.health_gaps.contains(&gap) {
            self.applied.health_gaps.push(gap);
        }
    }

    /// An imported HUD: its converted reticles marked to turn red on an aim target
    /// ([`crate::sandbox_reticle`]). The tag as it was when none is.
    fn reticles(&mut self, tag: LooseTag) -> Result<LooseTag> {
        if level_store::key::Game::of_key(&tag.key).is_none() {
            return Ok(tag);
        }
        // An alias draws the tag it names, which is marked when read.
        let Body::Tree(_) = &tag.body else { return Ok(tag) };
        let key = tag.key.clone();
        let mut rec = self.rec_of(&tag)?;
        let marked = sandbox_reticle::mark(&mut rec, &key.path).map_err(|e| self.fail(&key, e))?;
        if marked.reticles == 0 && marked.borders == 0 {
            return Ok(tag);
        }
        self.applied.reticle_huds += 1;
        self.tag_of(&key, &tag, &rec)
    }

    /// `unit.hud`'s writer: the HUD interfaces of `from`, the donor, in
    /// place of the unit's own, so the HUD Halo 2's code draws for the unit
    /// (its shield meter among the pieces) is the `hud` axis's. Everything
    /// else of the unit stays. Whether it changed the tag.
    fn unit_hud(&mut self, tag: LooseTag, from: &TagKey) -> Result<(LooseTag, bool)> {
        let key = tag.key.clone();
        let Some(source) = self.inner.read(from)? else {
            return Err(self.fail(&key, format!("its HUD is {from}'s, which the store lacks")));
        };
        let theirs = self.rec_of(&source)?;
        let Some(interfaces) = theirs.at(UNIT_HUDS).cloned() else {
            return Err(self.fail(&key, format!("{from} has no {UNIT_HUDS}")));
        };
        let mut rec = self.rec_of(&tag)?;
        if rec.at(UNIT_HUDS) == Some(&interfaces) {
            return Ok((tag, false));
        }
        rec.set(UNIT_HUDS, interfaces).map_err(|e| self.fail(&key, format!("{UNIT_HUDS}: {e}")))?;
        Ok((self.tag_of(&key, &tag, &rec)?, true))
    }

    /// `weapon.hud`'s writer: the HUD reference (`weap +0x2b0`) of `from`,
    /// the donor. A `from` with none leaves the weapon with none: the HUD
    /// style has no panel for the role. A weapon that zooms gets a HUD of
    /// its own when the donor's has no zoom piece ([`Self::zoom_hud`]);
    /// `hud_sandbox` is the `hud` axis's sandbox. Whether it changed the tag.
    fn weapon_hud(&mut self, mut tag: LooseTag, from: &TagKey, hud_sandbox: &str) -> Result<(LooseTag, bool)> {
        let key = tag.key.clone();
        let Body::Tree(tree) = &tag.body else {
            return Err(self.fail(&key, "an alias has no HUD reference of its own"));
        };
        let Some(root) = tree.nodes.first().filter(|n| n.bytes.len() >= WEAPON_HUD + 8) else {
            return Err(self.fail(&key, "the weapon's root is too short for its HUD reference"));
        };
        let own = sheets::ref_at(root, WEAPON_HUD);
        let Some(source) = self.inner.read(from)? else {
            return Err(self.fail(&key, format!("its HUD is {from}'s, which the store lacks")));
        };
        let hud = match &source.body {
            Body::Tree(t) => t
                .nodes
                .first()
                .filter(|root| root.bytes.len() >= WEAPON_HUD + 8)
                .and_then(|root| sheets::ref_at(root, WEAPON_HUD)),
            _ => return Err(self.fail(&key, format!("its HUD is {from}'s, an alias with no reference of its own"))),
        };
        let hud = match hud {
            Some(h) => {
                let before = self.applied.zoom_huds.len();
                let reticles = self.applied.reticle_huds;
                let h = if from == &key { h } else { self.zoom_hud(&tag, h, hud_sandbox)? };
                match self.weapon_icon_hud(&tag, h.clone(), hud_sandbox) {
                    Ok(drawn) => Some(drawn),
                    Err(PictureError::Store(error)) => return Err(error),
                    Err(PictureError::Gap(why)) => {
                        // This zoom refit belonged to the panel we could not fit.
                        if self.applied.zoom_huds.len() > before {
                            self.zoom_huds.remove(&h);
                            self.applied.zoom_huds.truncate(before);
                            self.applied.reticle_huds = reticles;
                        }
                        self.weapon_picture_gap(&key, own.clone(), why);
                        own.clone()
                    }
                }
            }
            None if self.resolved.provider(hud_sandbox).is_some_and(|s| s.weapon_icon.is_some()) => {
                if let Some(other) = self.starter_panel(hud_sandbox).filter(|k| k != from) {
                    return self.weapon_hud(tag, &other, hud_sandbox);
                }
                self.weapon_picture_gap(&key, own.clone(), format!("{from} has no HUD for the weapon picture"));
                own.clone()
            }
            None => None,
        };
        let Body::Tree(tree) = &mut tag.body else {
            return Err(self.fail(&key, "an alias has no HUD reference of its own"));
        };
        let Some(root) = tree.nodes.first_mut().filter(|n| n.bytes.len() >= WEAPON_HUD + 8) else {
            return Err(self.fail(&key, "the weapon's root is too short for its HUD reference"));
        };
        let hud_changed = sheets::ref_at(root, WEAPON_HUD) != hud;
        if hud_changed {
            sheets::set_ref(root, WEAPON_HUD, hud.as_ref());
        }
        if from == &key {
            return Ok((tag, hud_changed));
        }
        let (tag, prompts_changed) = self.weapon_prompts(tag, &source)?;
        Ok((tag, hud_changed || prompts_changed))
    }

    /// The HUD a weapon draws, `base` being the donor's. A weapon that does
    /// not zoom, or whose row says `no_zoom_hud`, draws `base`. Otherwise it
    /// draws a copy of `base` (`<weapon>_zoom_hud`) when the copy differs:
    ///
    /// - `base` has no zoom piece: the copy has the zoom pieces of the HUD
    ///   sandbox's weapon whose zoom is nearest ([`zoom::distance`], then the
    ///   sandbox's `zoom_donors`): the zoomed crosshair, zoom label and scope
    ///   screen effect, copied whole with their zoom state words. With no
    ///   such weapon it is an error naming the weapon.
    /// - the HUD has baked zoom labels (`5x`, `10x`, `2x`) and the weapon's
    ///   own magnifications are not their numbers: the copy draws each label
    ///   as a text of the held weapon's magnification ([`Self::relabel`]).
    fn zoom_hud(&mut self, weapon: &LooseTag, base: TagKey, hud_sandbox: &str) -> Result<TagKey> {
        let key = weapon.key.clone();
        let Some(mine) = zoom::zoom_of(&self.rec_of(weapon)?) else { return Ok(base) };
        let Some(base_tag) = self.inner.read(&base)? else {
            return Err(self.fail(&key, format!("its HUD is {base}, which the store lacks")));
        };
        if self.opts_out_of_zoom_hud(&key) {
            return Ok(base);
        }
        let mut hud = self.rec_of(&base_tag)?;
        // The HUD the labels come from: the donor's, or the weapon's whose pieces were added.
        let (mut labels_of, mut zoom_from, mut pieces) = (base.clone(), None, 0);
        if !zoom::has_zoom(&hud) {
            let (from, from_hud, from_rec) = self.zoom_donor(&key, mine, hud_sandbox)?;
            pieces = zoom::add_zoom(&mut hud, &from_rec).map_err(|e| self.fail(&key, format!("{from}: {e}")))?;
            (labels_of, zoom_from) = (from_hud, Some(from));
        }
        let labels = self.relabel(&key, &labels_of, mine, &mut hud, hud_sandbox)?;
        if zoom_from.is_none() && labels == 0 {
            return Ok(base);
        }
        let derived = TagKey::new(FourCC(*b"nhdt"), format!("{}_zoom_hud", key.path));
        if self.inner.read(&derived)?.is_some() {
            return Err(self.fail(&key, format!("a generated HUD would replace {derived}")));
        }
        if sandbox_reticle::mark(&mut hud, &base.path).map_err(|e| self.fail(&derived, e))?.reticles > 0 {
            self.applied.reticle_huds += 1;
        }
        let out = self.tag_of(&derived, &base_tag, &hud)?;
        self.zoom_huds.insert(derived.clone(), out);
        self.applied.zoom_huds.push(ZoomHud { weapon: key, hud: derived.clone(), base, zoom_from, pieces, labels });
        Ok(derived)
    }

    /// The HUD a weapon draws, `hud` (the donor's, or the weapon's zoom
    /// copy), with the weapon's own picture on its panel. When the `hud`
    /// axis's sandbox says how its panel draws a weapon (`weapon_icon`),
    /// a weapon that has not opted out (`hud_icon: donor`) gets the
    /// panel's bitmaps with the donor's picture replaced by a silhouette of
    /// its own model ([`crate::sandbox_weapon_icon`]): one copy of each
    /// bitmap (`<weapon>_icon_bkd`) and one HUD carrying them and the zoom
    /// pieces. A picture gap leaves the weapon's own panel in place.
    fn weapon_icon_hud(&mut self, weapon: &LooseTag, hud: TagKey, hud_sandbox: &str) -> PictureResult<TagKey> {
        let key = weapon.key.clone();
        let Some(marker) = self.resolved.provider(hud_sandbox).and_then(|x| x.weapon_icon.clone()) else {
            return Ok(hud);
        };
        if self.keeps_donor_icon(&key) {
            return Ok(hud);
        }
        let own_copy = self.zoom_huds.contains_key(&hud);
        let hud_tag = match self.zoom_huds.get(&hud) {
            Some(t) => t.clone(),
            None => self
                .inner
                .read(&hud)?
                .ok_or_else(|| self.fail(&key, format!("its HUD is {hud}, which the store lacks")))?,
        };
        let mut hud_rec = self.rec_of(&hud_tag)?;
        // The bitmaps of the panel's picture: those of the bitmap widgets
        // whose name holds the sandbox's text.
        let baked = matches!(marker.as_str(), "background" | "weapon_background");
        let named = |w: &Record| match w.get("name") {
            Some(Val::String(Str::Text(n))) if n.contains(marker.as_str()) => Some(false),
            Some(Val::String(Str::Text(n))) if baked && n == "backpack" => Some(true),
            _ => None,
        };
        let mut sheets = Vec::<(TagKey, bool, BTreeSet<i64>)>::new();
        if let Some(Val::Block(widgets)) = hud_rec.get("bitmap_widgets") {
            for w in widgets {
                let (Some(pack), Some(Val::Ref { target: Target::Key(k), .. })) =
                    (named(w), w.get("bitmap"))
                else { continue };
                let slots = match sheets.iter().position(|(sheet, stowed, _)| sheet == k && *stowed == pack) {
                    Some(i) => &mut sheets[i].2,
                    None => {
                        sheets.push((k.clone(), pack, BTreeSet::new()));
                        &mut sheets.last_mut().expect("just pushed a sheet").2
                    }
                };
                slots.extend(["sequence_full", "sequence_half", "sequence_quarter"].map(|field| {
                    sandbox_health_meter::int(w, field).unwrap_or(0)
                }));
            }
        }
        if !sheets.iter().any(|(_, pack, _)| !*pack) {
            let mut why = format!("HUD {hud} has no bitmap widget named {marker:?} for the weapon picture");
            if let Some(game) = match marker.as_str() {
                "h1_weapon_picture" => Some("Halo"),
                "h3_weapon_picture" => Some("Halo 3"),
                _ => None,
            } {
                why.push_str(&format!(". Reimport {game} in Games if its conversion is out of date"));
            }
            return Err(PictureError::Gap(why));
        }
        let wp = self.weapon_silhouette(weapon)?;
        let mut made = Vec::new();
        for (n, (sheet, pack, sequences)) in sheets.iter().enumerate() {
            let suffix = if n == 0 { String::new() } else { (n + 1).to_string() };
            let derived = TagKey::new(FourCC(*b"bitm"), format!("{}_icon_bkd{suffix}", key.path));
            if self.inner.read(&derived)?.is_some() || self.strip_bitmaps.contains_key(&derived) {
                return Err(self.fail(&key, format!("a generated bitmap would replace {derived}")).into());
            }
            let picture = if *pack {
                self.backpack_picture(&key, &wp, &derived)?
            } else {
                self.icon_bitmap(&key, &wp, sheet, &derived, baked.then_some(sequences))?
            };
            made.push((sheet.clone(), picture));
        }
        if let Some(Val::Block(widgets)) = hud_rec.get_mut("bitmap_widgets") {
            for w in widgets {
                let Some(Val::Ref { group, target: Target::Key(k) }) = w.get("bitmap").cloned() else { continue };
                let Some(pack) = named(w) else { continue };
                if let Some(i) = sheets.iter().position(|(sheet, stowed, _)| *sheet == k && *stowed == pack) {
                    let to = &made[i].1.tag.key;
                    if pack {
                        for field in ["sequence_full", "sequence_half", "sequence_quarter"] {
                            sandbox_health_meter::put(w, field, 0).map_err(|why| self.fail(&key, why))?;
                        }
                    }
                    w.set("bitmap", Val::Ref { group, target: Target::Key(to.clone()) })
                        .map_err(|e| self.fail(&key, format!("bitmap: {e}")))?;
                }
            }
        }
        let derived = if own_copy {
            hud.clone()
        } else {
            let d = TagKey::new(FourCC(*b"nhdt"), format!("{}_icon_hud", key.path));
            if self.inner.read(&d)?.is_some() || self.zoom_huds.contains_key(&d) {
                return Err(self.fail(&key, format!("a generated HUD would replace {d}")).into());
            }
            d
        };
        let out = self.tag_of(&derived, &hud_tag, &hud_rec)?;
        self.zoom_huds.insert(derived.clone(), out);
        for (from, PictureBitmap { tag, raws, size, drawn }) in made {
            let bitmap = tag.key.clone();
            self.strip_pixels.extend(raws.into_iter().map(|(raw, pixels)| (raw.hash, pixels)));
            self.strip_bitmaps.insert(bitmap.clone(), tag);
            self.applied.weapon_icons.push(WeaponIcon {
                weapon: key.clone(),
                hud: derived.clone(),
                from,
                bitmap,
                size,
                drawn,
            });
        }
        Ok(derived)
    }

    fn weapon_picture_gap(&mut self, weapon: &TagKey, panel: Option<TagKey>, why: String) {
        let gap = WeaponPictureGap { weapon: weapon.clone(), panel, why };
        if !self.applied.weapon_picture_gaps.contains(&gap) {
            logging::log_once!(warn, target: "sandbox_weapon_icon", "sandbox {}: {weapon}: {}", self.target, gap.why);
            self.applied.weapon_picture_gaps.push(gap);
        }
    }

    /// Whether a sandbox row names `weapon` with `hud_icon: donor`.
    fn keeps_donor_icon(&self, weapon: &TagKey) -> bool {
        self.resolved.sandboxes.iter().flat_map(|s| s.roles.values()).any(|row| {
            matches!(row, crate::sandbox::Row::Tag(p)
                if p.donor_icon && (p.key == *weapon || p.precision.as_ref() == Some(weapon)))
        })
    }

    /// The weapon's model as the drawer's weapon: its `model` (`hlmt`)'s
    /// render model, read loose ([`tags::model_loose`]).
    fn weapon_silhouette(&mut self, weapon: &LooseTag) -> PictureResult<weapon_glyph::draw::Weapon> {
        let rec = self.rec_of(weapon)?;
        let Some(Val::Ref { target: Target::Key(model), .. }) = rec.at("item.obje.model") else {
            return Err(PictureError::Gap("The weapon names no model to draw".into()));
        };
        let Some(model_tag) = self.inner.read(model)? else {
            return Err(PictureError::Gap(format!("Its model {model} is not in the store")));
        };
        let model_rec = self.rec_of(&model_tag)?;
        let Some(Val::Ref { target: Target::Key(mode), .. }) = model_rec.get("render_model") else {
            return Err(PictureError::Gap(format!("{model} names no render model")));
        };
        let Some(mode_tag) = self.inner.read(mode)? else {
            return Err(PictureError::Gap(format!("Its render model {mode} is not in the store")));
        };
        let loose = tags::model_loose::read(&mode_tag, &mut |r| self.inner.raw(r).map_err(|e| e.to_string()))
            .map_err(|e| PictureError::Gap(format!("Could not read its render model {mode}: {e}")))?;
        Ok(icon::weapon_of(&mode.path, &loose))
    }

    /// A copy of the donor bitmap `sheet` with the panel images replaced
    /// by the silhouette of `wp`, written as `derived`
    /// and served like the health strips. The picture's size and how it
    /// was drawn.
    fn icon_bitmap(
        &mut self,
        key: &TagKey,
        wp: &weapon_glyph::draw::Weapon,
        sheet: &TagKey,
        derived: &TagKey,
        baked_sequences: Option<&BTreeSet<i64>>,
    ) -> PictureResult<PictureBitmap> {
        let Some(tag) = self.inner.read(sheet)? else {
            return Err(PictureError::Gap(format!("Its panel picture is {sheet}, which the store lacks")));
        };
        let bad_picture = |why| PictureError::Gap(format!("{sheet}: {why}"));
        let mut rec = self.rec_of(&tag)?;
        let count = match rec.get("images") {
            Some(Val::Block(b)) => b.len(),
            _ => 0,
        };
        let selected = match baked_sequences {
            Some(sequences) => icon::panel_images(&rec, sequences, count)
                .map_err(bad_picture)?,
            None => (0..count).collect(),
        };
        let mut images = Vec::new();
        for i in selected {
            let (w, h, rgba) = sandbox_health_meter::image_rgba(&rec, i, &mut |r| {
                self.inner.raw(r).map_err(|e| e.to_string())
            })
            .map_err(bad_picture)?;
            images.push((i, (w, h, rgba)));
        }
        let size = if baked_sequences.is_some() {
            // Zoomed and unzoomed panels can have different dimensions.
            // The same atlas can also hold unrelated scope and meter art.
            let mut groups = std::collections::BTreeMap::new();
            for (i, (_, (w, h, _))) in images.iter().enumerate() {
                groups.entry((*w, *h)).or_insert_with(Vec::new).push(i);
            }
            let mut first = None;
            for (_, indices) in groups {
                let mut layers: Vec<_> = indices.iter()
                    .map(|&i| {
                        let (_, (w, h, rgba)) = &mut images[i];
                        (*w, *h, std::mem::take(rgba))
                    })
                    .collect();
                let size = match self.design.pictures.get(&key.path) {
                    Some(picture) => icon::panel_with(&mut layers, |r| {
                        picture.draw(wp, &self.design_store, &key.path, r.width(), r.height())
                    }),
                    None => icon::panel_linked(&mut layers, wp),
                }.map_err(bad_picture)?;
                if indices[0] == 0 {
                    first = Some(size);
                }
                for (i, layer) in indices.into_iter().zip(layers) {
                    images[i].1 = layer;
                }
            }
            first.ok_or_else(|| PictureError::Gap(format!("{sheet} has no panel images")))?
        } else {
            // Dedicated sprites keep their own registration and colour.
            // Transparent import slots take the widget shader's tint.
            for (_, (w, h, rgba)) in &mut images {
                let ink = rgba.chunks_exact(4).max_by_key(|p| p[3])
                    .filter(|p| p[3] != 0).map_or([255; 4], |p| [p[0], p[1], p[2], p[3]]);
                *rgba = self.sprite(key, wp, *w, *h, ink).map_err(bad_picture)?;
            }
            let (_, (w, h, _)) = images.first().ok_or_else(|| PictureError::Gap(format!("{sheet} has no images")))?;
            (*w, *h)
        };
        let Some(Val::Block(blocks)) = rec.get_mut("images") else {
            return Err(PictureError::Gap(format!("{sheet} has no images")));
        };
        for image in blocks.iter_mut() {
            image.set("own_tag", Val::Datum(Target::Key(derived.clone())))
                .map_err(|why| self.fail(key, format!("{sheet}: {why}")))?;
        }
        let mut raws = Vec::new();
        for (i, (_, _, rgba)) in images {
            let (res, pixels) = icon::rgba_lod(&mut blocks[i], derived, &rgba)
                .map_err(|why| PictureError::Gap(format!("{sheet} image {i}: {why}")))?;
            raws.push((res, pixels));
        }
        let out = self.tag_of(derived, &tag, &rec)?;
        Ok(PictureBitmap { tag: out, raws, size, drawn: format!("{}x{} model silhouette on {sheet}", size.0, size.1) })
    }

    fn sprite(&self, key:&TagKey, wp: &weapon_glyph::draw::Weapon, w: usize, h: usize, ink: [u8; 4]) -> std::result::Result<Vec<u8>, String> {
        let icon = match self.design.pictures.get(&key.path) {
            Some(picture)=>picture.draw(wp,&self.design_store,&key.path,w,h)?,
            None=>weapon_glyph::draw::adjusted_icon(wp, w, h, 0.0, 100.0, [0, 0], 50.0)?,
        };
        Ok(icon.cover.iter().zip(&icon.cut).flat_map(|(&cover, &cut)| {
            let opacity = (cover * (1.0 - 0.5 * cut)).clamp(0.0, 1.0);
            [ink[0], ink[1], ink[2], (opacity * f32::from(ink[3])).round() as u8]
        }).collect())
    }

    fn backpack_picture(&mut self, key: &TagKey, wp: &weapon_glyph::draw::Weapon, derived: &TagKey)
        -> PictureResult<PictureBitmap>
    {
        let mut rgba = self.sprite(key, wp, 31, 15, [0, 0, 255, 255]).map_err(PictureError::Gap)?;
        for p in rgba.chunks_exact_mut(4) {
            p[2] = p[3];
        }
        let mut raws = Vec::new();
        let tag = sandbox_health_meter::picture(derived, &[(31, 15, rgba)], &mut raws)
            .map_err(PictureError::Gap)?;
        Ok(PictureBitmap { tag, raws, size: (31, 15), drawn: "stowed model silhouette".into() })
    }

    /// Makes the baked zoom labels of `hud` (the HUD `hud_key`'s, as the
    /// HUD sandbox's `zoom_labels` lists them) text of the held weapon's
    /// magnification when the weapon's own magnifications `mine` are not
    /// their numbers; how many it made. A HUD with labels that the table
    /// does not list, or lists as other numbers, is an error naming the
    /// weapon and the HUD.
    fn relabel(&self, weapon: &TagKey, hud_key: &TagKey, mine: zoom::Zoom, hud: &mut Record, hud_sandbox: &str) -> Result<usize> {
        let found = zoom::labels(hud);
        if found.is_empty() {
            return Ok(0);
        }
        let Some(x) = self.resolved.provider(hud_sandbox) else {
            return Err(self.fail(weapon, format!("the HUD sandbox {hud_sandbox:?} is not in the set")));
        };
        let mut numbers: Vec<u32> = found.iter().map(|&(_, n)| n).collect();
        numbers.sort_unstable();
        numbers.dedup();
        match x.zoom_labels.get(&hud_key.path) {
            Some(listed) if *listed == numbers => {}
            Some(listed) => {
                return Err(self.fail(
                    weapon,
                    format!("its HUD {hud_key} has zoom labels {numbers:?}; sandbox {} lists {listed:?} in `zoom_labels`", x.id),
                ));
            }
            None => {
                return Err(self.fail(
                    weapon,
                    format!("its HUD {hud_key} has zoom labels {numbers:?} that sandbox {} does not list in `zoom_labels`", x.id),
                ));
            }
        }
        if zoom::fits(&zoom::magnifications(mine), &numbers) {
            return Ok(0);
        }
        zoom::replace_labels(hud).map_err(|e| self.fail(weapon, format!("{hud_key}: {e}")))
    }

    /// Whether a sandbox row names `weapon` with `no_zoom_hud`.
    fn opts_out_of_zoom_hud(&self, weapon: &TagKey) -> bool {
        self.resolved.sources().flat_map(|s| s.roles.values()).any(|row| {
            matches!(row, crate::sandbox::Row::Tag(p)
                if p.no_zoom_hud && (p.key == *weapon || p.precision.as_ref() == Some(weapon)))
        })
    }

    /// The weapon of the `hud` axis's sandbox whose HUD has zoom pieces and
    /// whose zoom is nearest `mine`, with its HUD's key and record.
    fn zoom_donor(&mut self, weapon: &TagKey, mine: zoom::Zoom, hud_sandbox: &str) -> Result<(TagKey, TagKey, Record)> {
        let Some(x) = self.resolved.provider(hud_sandbox) else {
            return Err(self.fail(weapon, format!("the HUD sandbox {hud_sandbox:?} is not in the set")));
        };
        let mut cands: Vec<(usize, String, TagKey)> = Vec::new();
        for (role, row) in &x.roles {
            let crate::sandbox::Row::Tag(p) = row else { continue };
            if !role.starts_with("weapon.") || p.key.group != FourCC(*b"weap") {
                continue;
            }
            let rank = x.zoom_donors.iter().position(|r| r == role).unwrap_or(usize::MAX);
            for k in std::iter::once(&p.key).chain(&p.precision) {
                cands.push((rank, role.clone(), k.clone()));
            }
        }
        let sandbox = x.id.clone();
        let mut best: Option<((i64, i64), usize, String, TagKey, TagKey, Record)> = None;
        for (rank, role, k) in cands {
            let Some(tag) = self.inner.read(&k)? else { continue };
            let rec = self.rec_of(&tag)?;
            let Some(theirs) = zoom::zoom_of(&rec) else { continue };
            let Some(Val::Ref { target: Target::Key(h), .. }) = rec.get("hud") else { continue };
            let Some(hud_tag) = self.inner.read(h)? else { continue };
            let hud = self.rec_of(&hud_tag)?;
            if !zoom::has_zoom(&hud) {
                continue;
            }
            let order = (zoom::distance(mine, theirs), rank, role);
            if best.as_ref().is_none_or(|(d, r, n, _, _, _)| order < (*d, *r, n.clone())) {
                best = Some((order.0, order.1, order.2, k, h.clone(), hud));
            }
        }
        match best {
            Some((_, _, _, k, hud_key, hud)) => Ok((k, hud_key, hud)),
            None => Err(self.fail(
                weapon,
                format!(
                    "it zooms ({} levels, magnification {:?}) and its HUD has no zoom piece; sandbox {sandbox} has no weapon with a zoom HUD to take them from (a row with `no_zoom_hud: true` accepts the HUD as it is)",
                    mine.levels, mine.range
                ),
            )),
        }
    }

    /// `weapon.hud`'s other half: the item's prompt strings (`item +0xcc..
    /// +0xf0`, [`WEAPON_PROMPTS`]) of the donor. Halo 2's HUD code looks a
    /// weapon's prompt up in the HUD globals' own `unic` by string id
    /// (`0x13925f`), so a weapon whose strings name another game's rows
    /// (Halo 1's routes into its level `hmt `) or none (Halo 3's) draws no
    /// "Hold X to pick up". The donor's rows exist in that `unic`.
    fn weapon_prompts(&self, tag: LooseTag, source: &LooseTag) -> Result<(LooseTag, bool)> {
        let key = tag.key.clone();
        let theirs = self.rec_of(source)?;
        let mut rec = self.rec_of(&tag)?;
        let mut changed = false;
        for field in WEAPON_PROMPTS {
            let path = format!("item.{field}");
            let Some(value) = theirs.at(&path).cloned() else { continue };
            if rec.at(&path) != Some(&value) {
                rec.set(&path, value).map_err(|e| self.fail(&key, format!("{path}: {e}")))?;
                changed = true;
            }
        }
        if !changed {
            return Ok((tag, false));
        }
        Ok((self.tag_of(&key, &tag, &rec)?, true))
    }

    /// `vehicle.prompts`' writer: the entry prompt of each seat
    /// (`vehi seats[].enter_seat_string`) and the flip prompt
    /// (`vehi +0x21c`). Halo 2's HUD code looks them up in the HUD globals'
    /// own `unic` by string id, so a prompt another game names is carried
    /// into that list with its own text where a stored string list holds it
    /// ([`prompt_text`]); a prompt that is not takes the one of `from`, the
    /// Halo 2 role donor. A seat takes the donor's seat of its kind (driver,
    /// gunner, passenger), the nth of that kind as it is the nth of its kind
    /// here, else the last of the kind, else the donor's first. Whether it
    /// took any of the donor's prompts (a vehicle whose prompts are all its
    /// own carried ones is not a fill).
    fn vehicle_prompts(&mut self, tag: LooseTag, from: &TagKey) -> Result<(LooseTag, bool)> {
        let key = tag.key.clone();
        let Some(source) = self.inner.read(from)? else {
            return Err(self.fail(&key, format!("its prompts are {from}'s, which the store lacks")));
        };
        let theirs = self.rec_of(&source)?;
        let (tag, _, took) = self.write_prompts(tag, Some(&theirs))?;
        Ok((tag, took))
    }

    /// The HUD globals the level's globals name (interface `+0x110`,
    /// element `+0x30`; `tag-defs-data/defs/matg.txt`), read from the inner
    /// source once.
    fn hud_globals(&mut self) -> Result<Option<TagKey>> {
        if let Some(k) = &self.hud_globals {
            return Ok(k.clone());
        }
        let key = self.globals.clone();
        let found = match self.inner.read(&key)? {
            Some(LooseTag { body: Body::Tree(t), .. }) => sheets::child(&t, 0, HUD_INTERFACE)
                .and_then(|n| sheets::ref_at(&t.nodes[n], HUD_GLOBALS))
                .filter(|k| k.group == FourCC(*b"hudg")),
            _ => None,
        };
        self.hud_globals = Some(found.clone());
        Ok(found)
    }
}

/// `matg +0x110`: the interface block; its element's HUD globals reference
/// at `+0x30` (V: `ui\hud\default` on `shared.map`).
const HUD_INTERFACE: u32 = 0x110;
const HUD_GLOBALS: usize = 0x30;

/// What a palette entry's placements become.
#[derive(Clone, Debug)]
enum Plan {
    Itself,
    Drop,
    To(TagKey),
}

fn palette_ref(entry: &Record) -> Option<(usize, TagKey)> {
    entry.fields.iter().enumerate().find_map(|(i, (_, v))| match v {
        Val::Ref { target: Target::Key(k), .. } => Some((i, k.clone())),
        _ => None,
    })
}

fn set_palette_ref(entry: &mut Record, to: &TagKey) {
    if let Some((i, _)) = palette_ref(entry) {
        entry.fields[i].1 = Val::Ref {
            group: to.group.as_u32(),
            target: Target::Key(to.clone()),
        };
    }
}

fn set_ref(rec: &mut Record, field: &str, to: &TagKey) {
    if let Some(v) = rec.get_mut(field) {
        *v = Val::Ref {
            group: to.group.as_u32(),
            target: Target::Key(to.clone()),
        };
    }
}

/// The record that holds `palette_index` and `name_index`: the `placement`
/// struct, or the element itself.
fn placement(p: &Record) -> Option<&Record> {
    match p.get("placement") {
        Some(Val::Struct(r)) => Some(r),
        _ => p.get("palette_index").map(|_| p),
    }
}

fn placement_mut(p: &mut Record) -> Option<&mut Record> {
    if matches!(p.get("placement"), Some(Val::Struct(_))) {
        match p.get_mut("placement") {
            Some(Val::Struct(r)) => Some(r),
            _ => None,
        }
    } else {
        Some(p)
    }
}

fn palette_index(r: &Record) -> Option<usize> {
    match r.get("palette_index") {
        Some(Val::Int(n)) if *n >= 0 => Some(*n as usize),
        _ => None,
    }
}

fn name_index(r: &Record) -> i64 {
    match r.get("name_index") {
        Some(Val::Int(n)) => *n,
        _ => -1,
    }
}

fn set_placement_index(p: &mut Record, to: usize) {
    if let Some(r) = placement_mut(p)
        && let Some(v) = r.get_mut("palette_index")
    {
        *v = Val::Int(to as i64);
    }
}

fn set_variant(p: &mut Record, variant: &str) -> std::result::Result<(), String> {
    match p.get_mut("variant") {
        Some(v) => {
            *v = Val::String(Str::Text(variant.to_owned()));
            Ok(())
        }
        None => Err(format!(
            "the sandbox names variant {variant:?} and this placement block has no variant field"
        )),
    }
}

/// The path of the tag the player numbers go in when the level's globals
/// cannot grow ([`SandboxSource::player_numbers_apart`]).
pub const NUMBERS_APART: &str = "globals\\halo3_player_numbers";

impl<S: TagSource> SandboxSource<S> {
    fn read_unstyled(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        if let Some(t) = self
            .done
            .get(key)
            .or_else(|| self.port_graphs.get(key))
            .or_else(|| self.zoom_huds.get(key))
            .or_else(|| self.pins.as_ref().and_then(|p| p.made().get(key)))
            .or_else(|| self.strip_bitmaps.get(key))
            .or_else(|| self.kit.get(key))
            .or_else(|| self.drives.made.get(key))
        {
            return Ok(Some(t.clone()));
        }
        if self.numbers_apart.as_ref() == Some(key) {
            return self.numbers_apart_tag(key);
        }
        let Some(mut tag) = self.inner.read(key)? else {
            return Ok(None);
        };
        if let Some(remap) = self.material_remap {
            remap.apply(&mut tag, self.applied.materials).map_err(|why| self.fail(key, why))?;
        }
        // Whatever the gameplay axis, a response or material effect holds
        // the index of its named material in the globals this build writes.
        if let Some(names) = &self.material_names {
            sheets::resolve_material_names(&mut tag, names).map_err(|why| self.fail(key, why))?;
        }
        if let Some(model) = h1_convert::kit::Model::for_key(key) {
            let target = self.resolved.get(&self.target).expect("checked in new");
            let weapons = facets::axis_sandbox(&self.resolved, target, "weapons");
            if weapons.store_game() == Some(level_store::key::Game::Halo1)
                && matches!(weapons.roles.get(model.role()), Some(crate::sandbox::Row::Tag(p)) if model.matches_weapon(&p.key))
            {
                let rebuilt = self
                    .kit
                    .render_model(&mut self.inner, model, &tag)
                    .map_err(|why| self.fail(key, why))?;
                self.done.insert(key.clone(), rebuilt.clone());
                return Ok(Some(rebuilt));
            }
        }
        if key.group == FourCC(*b"jmad") {
            weapon_modes::bind(&self.resolved, &self.target, &mut tag)
                .map_err(|why| self.fail(key, why))?;
            if self.dual_plans.contains_key(key) {
                self.dual_modes(&mut tag)?;
                self.done.insert(key.clone(), tag.clone());
                return Ok(Some(tag));
            }
        }
        let out = if key == &self.scenario && key.group == FourCC(*b"scnr") {
            self.swap_scenario(tag)?
        } else if key.group == FourCC(*b"char") {
            self.character_unit(tag)?
        } else if key == &self.globals && key.group == FourCC(*b"matg") {
            self.build_globals(tag)?
        } else if self.elite_camera.as_ref().is_some_and(|(k, _)| k == key) {
            let tag = self.elite_biped(tag)?;
            self.fill(tag)?
        } else if let Some((_, vitality)) = self.elite_model.as_ref().filter(|(k, _)| k == key) {
            self.apply_vitality(tag, *vitality)?
        } else if key.group == FourCC(*b"mulg") {
            let tag = self.swap_lists(tag)?;
            let tag = self.announcer(tag)?;
            self.scoreboard(tag)?
        } else if key.group == FourCC(*b"hudg") && self.hud_globals()?.as_ref() == Some(key) {
            self.alarms(tag)?
        } else if key.group == FourCC(*b"unic") && self.is_prompt_list(key)? {
            self.prompt_list(tag)?
        } else if key.group == FourCC(*b"nhdt") && self.player_huds()?.contains(key) {
            let tag = self.player_hud(tag)?;
            self.reticles(tag)?
        } else if key.group == FourCC(*b"nhdt") {
            self.reticles(tag)?
        } else if key.group == FourCC(*b"weap") && self.ported_weapon(key) {
            let tag = self.fill(tag)?;
            self.bind_ported_weapon(tag)?
        } else if self.steps.iter().any(|s| s.object == *key && (s.rung.fills() || self.drive_planned(s) || self.picture_step(s))) {
            self.fill(tag)?
        } else if self.drives.parts.contains_key(key) {
            self.drive_part(tag)?
        } else if self.carries_prompts(key)? {
            self.own_prompts(tag)?
        } else if key.group == FourCC(*b"itmc") || key.group == FourCC(*b"vehc") {
            self.swap_collection(tag)?
        } else if self.pins_templates(key) {
            self.pin_shader(tag)?
        } else {
            return Ok(Some(tag));
        };
        self.done.insert(key.clone(), out.clone());
        Ok(Some(out))
    }
}

impl<S: TagSource> TagSource for SandboxSource<S> {
    fn keys(&self) -> Vec<TagKey> {
        let mut keys = self.inner.keys();
        keys.extend(self.numbers_apart.clone());
        keys.extend(self.port_graphs.keys().cloned());
        keys.extend(self.zoom_huds.keys().cloned());
        keys.extend(self.pins.iter().flat_map(|p| p.made().keys().cloned()));
        keys.extend(self.strip_bitmaps.keys().cloned());
        keys.extend(self.kit.keys().cloned());
        keys.extend(self.drives.made.keys().cloned());
        keys
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        let mut result = self.read_unstyled(key)?;
        if let Some(tag) = result.as_mut() {
            self.design.apply(tag).map_err(|why| self.fail(key, why))?;
            self.prepare_movement(tag)?;
        }
        Ok(result)
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        if let Some(bytes) = self.prompt_payloads.get(&raw.hash) {
            return Ok(bytes.clone());
        }
        if let Some(bytes) = self.dual_raws.get(&raw.hash).filter(|b| b.len() == raw.len as usize) {
            return Ok(bytes.clone());
        }
        if let Some(bytes) = self.strip_pixels.get(&raw.hash).filter(|b| b.len() == raw.len as usize) {
            return Ok(bytes.clone());
        }
        if let Some(bytes) = self.kit.raw(raw) {
            return Ok(bytes.to_vec());
        }
        self.inner.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.inner.groups()
    }

    /// Generated textures carry their own resources.
    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<tags::repo::LowDetail>> {
        if self.strip_bitmaps.contains_key(key) || self.kit.get(key).is_some() {
            return Ok(None);
        }
        self.inner.low_detail_region(key)
    }
}
