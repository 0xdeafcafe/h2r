//! A campaign level's encounters: the scenario's squad groups, squads with
//! their starting locations, zones with their firing positions and areas,
//! and orders (docs/tools/scenario-edit/encounters.md).
//!
//! The blocks are kept as raw element bytes, each with its nested blocks,
//! so every byte the editor does not name survives. [`Encounters`] is one
//! value: an edit makes a new one and the history keeps the old
//! ([`crate::edit::Op::Encounters`]), so undo is exact and a drag merges
//! into one step. [`EncounterState::changes`] turns the difference from
//! the source into writes: element bytes in place while every block still
//! fits its source, a nested block that outgrew its source as a
//! [`crate::TagGrown`], and a top block with more elements than its source
//! as one [`crate::TreeGrown`] (its elements, then their nested blocks,
//! the pointers rebased where the copy lands).
//!
//! Offsets are `crates/formats/tag-defs-data/defs/scnr.txt`'s, with their
//! evidence there.
use std::collections::HashMap;

use tags::bytes::{f32_at, i16_at, put_f32, put_u16, put_u32, u16_at, u32_at};

use crate::scenario::{TagGrown, TagRef, TreeGrown};
use crate::{Error, Result};

pub mod audit;
mod fields;
mod halves;
mod scripts;
pub use audit::{Finding, Severity, audit};
pub use fields::{Field, Index, Ty, Val, fields};
pub use halves::SquadsOver;
pub use scripts::ScriptUses;

/// `(offset in its parent, element size)` of each block.
pub mod layout {
    pub const SQUAD_GROUPS: (u32, usize) = (0x158, 0x24);
    pub const SQUADS: (u32, usize) = (0x160, 0x74);
    pub const ZONES: (u32, usize) = (0x168, 0x38);
    pub const CHARACTERS: (u32, usize) = (0x178, 0x8);
    pub const ORDERS: (u32, usize) = (0x240, 0x7c);
    pub const TRIGGERS: (u32, usize) = (0x248, 0x30);
    /// In a squad.
    pub const STARTS: (usize, usize) = (0x48, 0x64);
    /// In a zone.
    pub const POSITIONS: (usize, usize) = (0x28, 0x20);
    pub const AREAS: (usize, usize) = (0x30, 0x88);
    /// In an order: its primary and secondary area sets.
    pub const ORDER_PRIMARY: (usize, usize) = (0x54, 0x8);
    pub const ORDER_SECONDARY: (usize, usize) = (0x5c, 0x8);

    /// In an AI trigger.
    pub const CONDITIONS: (usize, usize) = (0x28, 0x38);

    pub const SQUAD_GROUP: usize = 0x26;
    /// How many come out on Normal and on Legendary.
    pub const SQUAD_NORMAL: usize = 0x2c;
    pub const SQUAD_LEGENDARY: usize = 0x2e;
    pub const SQUAD_CHARACTER: usize = 0x36;
    pub const SQUAD_ZONE: usize = 0x38;
    pub const SQUAD_WEAPON: usize = 0x3c;
    pub const SQUAD_ORDER: usize = 0x42;
    pub const START_POSITION: usize = 0x4;
    pub const START_FACING: usize = 0x14;
    pub const START_CHARACTER: usize = 0x20;
    pub const START_WEAPON: usize = 0x22;
    pub const POSITION_AT: usize = 0x0;
    pub const POSITION_AREA: usize = 0x10;
    pub const POSITION_CLUSTER: usize = 0x12;
    pub const POSITION_SECTOR: usize = 0x14;
    pub const AREA_MEAN: usize = 0x24;
    pub const AREA_FIRST: usize = 0x38;
    pub const AREA_COUNT: usize = 0x3a;
}

/// The most elements a block read here may claim: past it the block is
/// taken as damaged.
const MAX_ELEMENTS: u32 = 0x8000;

/// A campaign skill, in the game's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skill {
    Easy,
    #[default]
    Normal,
    Heroic,
    Legendary,
}

impl Skill {
    pub const ALL: [Skill; 4] = [Skill::Easy, Skill::Normal, Skill::Heroic, Skill::Legendary];

    pub const fn name(self) -> &'static str {
        match self {
            Skill::Easy => "Easy",
            Skill::Normal => "Normal",
            Skill::Heroic => "Heroic",
            Skill::Legendary => "Legendary",
        }
    }
}

/// One squad: its element and its starting locations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Squad {
    pub raw: Vec<u8>,
    pub starts: Vec<Vec<u8>>,
}

/// One zone: its element, firing positions and areas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub raw: Vec<u8>,
    pub positions: Vec<Vec<u8>>,
    pub areas: Vec<Vec<u8>>,
}

/// An order's area: a zone and one of its areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaRef {
    /// 0 default, 1 search, 2 goal.
    pub kind: u16,
    pub zone: i16,
    pub area: i16,
}

/// Which of an order's two area sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaSet {
    Primary,
    Secondary,
}

impl AreaSet {
    pub fn name(self) -> &'static str {
        match self {
            AreaSet::Primary => "primary",
            AreaSet::Secondary => "secondary",
        }
    }
}

impl AreaRef {
    /// The element's 8 bytes: kind at `+0`, zone at `+4`, area at `+6`;
    /// `+2` is written zero, as the Halo 1 converter writes it.
    pub fn bytes(&self) -> Vec<u8> {
        let mut raw = vec![0u8; layout::ORDER_PRIMARY.1];
        put_u16(&mut raw, 0, self.kind);
        put_i16(&mut raw, 4, self.zone);
        put_i16(&mut raw, 6, self.area);
        raw
    }
}

/// One order: its element and the areas its two sets name (written back
/// in place, or grown when a set outgrows its source).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Order {
    pub raw: Vec<u8>,
    pub primary: Vec<AreaRef>,
    pub secondary: Vec<AreaRef>,
}

/// One AI trigger: its element and its conditions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trigger {
    pub raw: Vec<u8>,
    pub conditions: Vec<Vec<u8>>,
}

/// The encounter blocks as they are now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Encounters {
    /// Scenario character references, indexed by squads and their starts.
    pub characters: Vec<TagRef>,
    pub groups: Vec<Vec<u8>>,
    pub squads: Vec<Squad>,
    pub zones: Vec<Zone>,
    pub orders: Vec<Order>,
    pub triggers: Vec<Trigger>,
}

/// What an edit names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Target {
    Group(usize),
    Squad(usize),
    /// A squad's starting location.
    Start(usize, usize),
    Zone(usize),
    /// A zone's area.
    Area(usize, usize),
    /// A zone's firing position.
    Position(usize, usize),
    Order(usize),
}

impl Target {
    /// The kind's word in the agent API and the docs.
    pub fn kind(self) -> &'static str {
        match self {
            Target::Group(_) => "group",
            Target::Squad(_) => "squad",
            Target::Start(..) => "start",
            Target::Zone(_) => "zone",
            Target::Area(..) => "area",
            Target::Position(..) => "position",
            Target::Order(_) => "order",
        }
    }
}

pub fn name32(raw: &[u8], at: usize) -> String {
    let b = &raw[at..at + 32];
    let end = b.iter().position(|&c| c == 0).unwrap_or(32);
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn put_name32(raw: &mut [u8], at: usize, text: &str) -> Result<()> {
    if !text.is_ascii() || text.len() > 31 {
        return Err(Error::Value("name", "at most 31 ASCII characters"));
    }
    raw[at..at + 32].fill(0);
    raw[at..at + text.len()].copy_from_slice(text.as_bytes());
    Ok(())
}

fn put_i16(raw: &mut [u8], at: usize, v: i16) {
    raw[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn vec3(raw: &[u8], at: usize) -> [f32; 3] {
    [f32_at(raw, at), f32_at(raw, at + 4), f32_at(raw, at + 8)]
}

fn put_vec3(raw: &mut [u8], at: usize, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        put_f32(raw, at + 4 * k, x);
    }
}

fn pair(raw: &[u8], at: usize) -> (u32, u32) {
    (u32_at(raw, at), u32_at(raw, at + 4))
}

fn put_pair(raw: &mut [u8], at: usize, (count, address): (u32, u32)) {
    put_u32(raw, at, count);
    put_u32(raw, at + 4, address);
}

impl Squad {
    pub fn name(&self) -> String {
        name32(&self.raw, 0)
    }
    pub fn group(&self) -> i16 {
        i16_at(&self.raw, layout::SQUAD_GROUP)
    }
    pub fn character(&self) -> i16 {
        i16_at(&self.raw, layout::SQUAD_CHARACTER)
    }
    pub fn weapon(&self) -> i16 {
        i16_at(&self.raw, layout::SQUAD_WEAPON)
    }
    pub fn zone(&self) -> i16 {
        i16_at(&self.raw, layout::SQUAD_ZONE)
    }
    pub fn order(&self) -> i16 {
        i16_at(&self.raw, layout::SQUAD_ORDER)
    }
    /// How many of it come out on `skill`, as `squad_create` (`0x00201520`)
    /// takes them: Easy and Normal have the one count, Legendary the other,
    /// and Heroic half of the two together, rounded towards zero.
    pub fn count(&self, skill: Skill) -> i16 {
        let [normal, legendary] = [layout::SQUAD_NORMAL, layout::SQUAD_LEGENDARY].map(|at| i16_at(&self.raw, at));
        match skill {
            Skill::Easy | Skill::Normal => normal,
            Skill::Heroic => ((i32::from(normal) + i32::from(legendary)) / 2) as i16,
            Skill::Legendary => legendary,
        }
    }
    /// The squad's spawns' centre, if it has any.
    pub fn centre(&self) -> Option<[f32; 3]> {
        centre(self.starts.iter().map(|s| start_position(s)))
    }
}

/// A starting location's position.
pub fn start_position(raw: &[u8]) -> [f32; 3] {
    vec3(raw, layout::START_POSITION)
}
/// A starting location's facing: yaw, pitch, radians.
pub fn start_facing(raw: &[u8]) -> [f32; 2] {
    [f32_at(raw, layout::START_FACING), f32_at(raw, layout::START_FACING + 4)]
}
/// A starting location's own character (-1: the squad's).
pub fn start_character(raw: &[u8]) -> i16 {
    i16_at(raw, layout::START_CHARACTER)
}
/// A starting location's own weapon (-1: the squad's).
pub fn start_weapon(raw: &[u8]) -> i16 {
    i16_at(raw, layout::START_WEAPON)
}
/// A starting location's name, a string ID (0: none).
pub fn start_name_id(raw: &[u8]) -> u32 {
    u32_at(raw, 0)
}
/// A firing position's position.
pub fn position_at(raw: &[u8]) -> [f32; 3] {
    vec3(raw, layout::POSITION_AT)
}
/// A firing position's area in its zone.
pub fn position_area(raw: &[u8]) -> i16 {
    i16_at(raw, layout::POSITION_AREA)
}

fn centre(points: impl Iterator<Item = [f32; 3]>) -> Option<[f32; 3]> {
    let (mut sum, mut n) = ([0.0f64; 3], 0usize);
    for p in points {
        for k in 0..3 {
            sum[k] += f64::from(p[k]);
        }
        n += 1;
    }
    (n > 0).then(|| sum.map(|s| (s / n as f64) as f32))
}

impl Zone {
    pub fn name(&self) -> String {
        name32(&self.raw, 0)
    }
    /// Area `area`'s name.
    pub fn area_name(&self, area: usize) -> Option<String> {
        self.areas.get(area).map(|a| name32(a, 0))
    }
    /// The firing positions of area `area`, by index in the zone.
    pub fn area_positions(&self, area: usize) -> Vec<usize> {
        (0..self.positions.len())
            .filter(|&p| position_area(&self.positions[p]) as i64 == area as i64)
            .collect()
    }
    /// The area's mean as the block holds it.
    pub fn area_mean(&self, area: usize) -> Option<[f32; 3]> {
        self.areas.get(area).map(|a| vec3(a, layout::AREA_MEAN))
    }

    /// Put the firing positions in area order (each area's run together,
    /// in their present order otherwise), and set every area's first and
    /// count to its run. The means of `touched` areas are set again from
    /// their positions; the others keep the bytes they have.
    fn regroup(&mut self, touched: &[usize]) {
        let areas = self.areas.len();
        let key = |p: &Vec<u8>| {
            let a = position_area(p);
            if a >= 0 && (a as usize) < areas { a as usize } else { areas }
        };
        self.positions.sort_by_key(key);
        for a in 0..areas {
            let first = self.positions.iter().position(|p| key(p) == a);
            let count = self.positions.iter().filter(|p| key(p) == a).count();
            let raw = &mut self.areas[a];
            put_i16(raw, layout::AREA_FIRST, first.unwrap_or(self.positions.len()) as i16);
            put_i16(raw, layout::AREA_COUNT, count as i16);
        }
        for &a in touched {
            self.remean(a);
        }
    }

    /// Set area `a`'s mean from its positions (an empty area keeps its).
    fn remean(&mut self, a: usize) {
        let Some(mean) = centre(self.area_positions(a).into_iter().map(|p| position_at(&self.positions[p])))
        else {
            return;
        };
        if let Some(raw) = self.areas.get_mut(a) {
            put_vec3(raw, layout::AREA_MEAN, mean);
        }
    }
}

impl Order {
    pub fn name(&self) -> String {
        name32(&self.raw, 0)
    }
    pub fn set(&self, set: AreaSet) -> &Vec<AreaRef> {
        match set {
            AreaSet::Primary => &self.primary,
            AreaSet::Secondary => &self.secondary,
        }
    }
    fn set_mut(&mut self, set: AreaSet) -> &mut Vec<AreaRef> {
        match set {
            AreaSet::Primary => &mut self.primary,
            AreaSet::Secondary => &mut self.secondary,
        }
    }
    /// Its area sets as element bytes, primary then secondary.
    fn rows(&self) -> Vec<Vec<Vec<u8>>> {
        vec![
            self.primary.iter().map(AreaRef::bytes).collect(),
            self.secondary.iter().map(AreaRef::bytes).collect(),
        ]
    }
}

/// A new squad's bytes: no group, character, zone, weapon, vehicle or
/// order, one spawn each on normal and legendary.
fn new_squad(name: &str) -> Result<Vec<u8>> {
    let mut raw = vec![0u8; layout::SQUADS.1];
    put_name32(&mut raw, 0, name)?;
    for at in [
        layout::SQUAD_GROUP,
        0x34,
        layout::SQUAD_CHARACTER,
        layout::SQUAD_ZONE,
        layout::SQUAD_WEAPON,
        0x3e,
        layout::SQUAD_ORDER,
        0x70,
    ] {
        put_i16(&mut raw, at, -1);
    }
    put_i16(&mut raw, 0x2c, 1);
    put_i16(&mut raw, 0x2e, 1);
    Ok(raw)
}

/// A new starting location's bytes, from the squad's last one when it
/// has one (its name left off: a name is the script's handle on it).
fn new_start(template: Option<&Vec<u8>>, at: [f32; 3], yaw: f32) -> Vec<u8> {
    let mut raw = match template {
        Some(t) => t.clone(),
        None => {
            let mut raw = vec![0u8; layout::STARTS.1];
            for o in [0x10, layout::START_CHARACTER, layout::START_WEAPON, 0x24, 0x28, 0x3c, 0x60] {
                put_i16(&mut raw, o, -1);
            }
            raw
        }
    };
    put_u32(&mut raw, 0, 0);
    put_vec3(&mut raw, layout::START_POSITION, at);
    put_f32(&mut raw, layout::START_FACING, yaw);
    put_f32(&mut raw, layout::START_FACING + 4, 0.0);
    raw
}

/// A new firing position in area `area`: the flags and cluster of the
/// zone's nearest one, no reference frame, and no pathfinding sector
/// (all ones, as retail leaves positions the sectors do not reach).
fn new_position(zone: &Zone, area: usize, at: [f32; 3]) -> Vec<u8> {
    let near = zone
        .positions
        .iter()
        .min_by(|a, b| {
            let d = |p: &Vec<u8>| {
                let q = position_at(p);
                (0..3).map(|k| (q[k] - at[k]).powi(2)).sum::<f32>()
            };
            d(a).total_cmp(&d(b))
        });
    let mut raw = vec![0u8; layout::POSITIONS.1];
    put_vec3(&mut raw, layout::POSITION_AT, at);
    put_i16(&mut raw, 0xc, -1);
    put_u16(&mut raw, 0xe, near.map_or(0, |p| u16_at(p, 0xe)));
    put_i16(&mut raw, layout::POSITION_AREA, area as i16);
    put_i16(&mut raw, layout::POSITION_CLUSTER, near.map_or(-1, |p| i16_at(p, layout::POSITION_CLUSTER)));
    put_u32(&mut raw, layout::POSITION_SECTOR, u32::MAX);
    raw
}

fn new_area(name: &str) -> Result<Vec<u8>> {
    let mut raw = vec![0u8; layout::AREAS.1];
    put_name32(&mut raw, 0, name)?;
    put_i16(&mut raw, 0x30, -1);
    put_i16(&mut raw, 0x7c, -1);
    Ok(raw)
}

fn new_zone(name: &str) -> Result<Vec<u8>> {
    let mut raw = vec![0u8; layout::ZONES.1];
    put_name32(&mut raw, 0, name)?;
    put_i16(&mut raw, 0x24, -1);
    Ok(raw)
}

impl Encounters {
    pub fn squad(&self, i: usize) -> Result<&Squad> {
        self.squads.get(i).ok_or(Error::Value("squad", "no such squad"))
    }
    fn squad_mut(&mut self, i: usize) -> Result<&mut Squad> {
        self.squads.get_mut(i).ok_or(Error::Value("squad", "no such squad"))
    }
    pub fn zone(&self, i: usize) -> Result<&Zone> {
        self.zones.get(i).ok_or(Error::Value("zone", "no such zone"))
    }
    fn zone_mut(&mut self, i: usize) -> Result<&mut Zone> {
        self.zones.get_mut(i).ok_or(Error::Value("zone", "no such zone"))
    }

    /// The bytes `target` names.
    pub fn raw(&self, target: Target) -> Option<&[u8]> {
        Some(match target {
            Target::Group(i) => self.groups.get(i)?,
            Target::Squad(i) => &self.squads.get(i)?.raw,
            Target::Start(s, i) => self.squads.get(s)?.starts.get(i)?,
            Target::Zone(i) => &self.zones.get(i)?.raw,
            Target::Area(z, a) => self.zones.get(z)?.areas.get(a)?,
            Target::Position(z, p) => self.zones.get(z)?.positions.get(p)?,
            Target::Order(i) => &self.orders.get(i)?.raw,
        })
    }
    fn raw_mut(&mut self, target: Target) -> Option<&mut Vec<u8>> {
        Some(match target {
            Target::Group(i) => self.groups.get_mut(i)?,
            Target::Squad(i) => &mut self.squads.get_mut(i)?.raw,
            Target::Start(s, i) => self.squads.get_mut(s)?.starts.get_mut(i)?,
            Target::Zone(i) => &mut self.zones.get_mut(i)?.raw,
            Target::Area(z, a) => self.zones.get_mut(z)?.areas.get_mut(a)?,
            Target::Position(z, p) => self.zones.get_mut(z)?.positions.get_mut(p)?,
            Target::Order(i) => &mut self.orders.get_mut(i)?.raw,
        })
    }

    /// Field `name` of `target`.
    pub fn get(&self, target: Target, name: &str) -> Result<Val> {
        let raw = self.raw(target).ok_or(Error::Value("target", "no such element"))?;
        let field = fields::find(target, name)?;
        Ok(field.read(raw))
    }

    /// Every squad's and squad group's name: what an `ai` literal may spell.
    pub fn ai_names(&self) -> impl Iterator<Item = String> + '_ {
        self.squads
            .iter()
            .map(Squad::name)
            .chain(self.groups.iter().map(|g| name32(g, 0)))
    }

    /// Whether a squad or a squad group other than `except` has the name
    /// `text`, ignoring case as scripts do.
    fn named(&self, text: &str, except: Option<Target>) -> bool {
        let squads = (0..self.squads.len()).map(Target::Squad);
        squads
            .chain((0..self.groups.len()).map(Target::Group))
            .filter(|&t| Some(t) != except)
            .filter_map(|t| self.raw(t))
            .any(|raw| name32(raw, 0).eq_ignore_ascii_case(text))
    }

    /// Refuses a squad or group name scripts could not spell, or could not
    /// tell from another: both are names of one script type.
    fn check_name(&self, text: &str, except: Option<Target>) -> Result<()> {
        crate::scenario::names::check_spelling(text, 31)?;
        if self.named(text, except) {
            return Err(Error::Declined(format!("another squad or squad group is named {text}")));
        }
        Ok(())
    }

    /// Check a name in its own namespace before changing an encounter.
    /// Squads and groups share the script namespace. Area names are local
    /// to their zone, and zones and orders each have their own namespace.
    pub fn check_rename(&self, target: Target, text: &str) -> Result<()> {
        let field = fields::find(target, "name")?;
        if field.read_only {
            return Err(Error::ReadOnly(field.name));
        }
        let raw = self.raw(target).ok_or(Error::Value("target", "no such element"))?;
        if name32(raw, field.offset) == text {
            return Ok(());
        }
        if matches!(target, Target::Squad(_) | Target::Group(_)) {
            return self.check_name(text, Some(target));
        }
        if text.trim().is_empty() {
            return Err(Error::Value("name", "must not be empty"));
        }
        let mut bytes = [0; 32];
        put_name32(&mut bytes, 0, text)?;
        if text.as_bytes().contains(&0) {
            return Err(Error::Value("name", "must not contain a zero byte"));
        }
        let taken = match target {
            Target::Zone(index) => self.zones.iter().enumerate().any(|(i, zone)| i != index && zone.name().eq_ignore_ascii_case(text)),
            Target::Order(index) => self.orders.iter().enumerate().any(|(i, order)| i != index && order.name().eq_ignore_ascii_case(text)),
            Target::Area(zone, index) => {
                let zone = self.zone(zone)?;
                (0..zone.areas.len()).filter(|&i| i != index)
                    .any(|i| zone.area_name(i).is_some_and(|name| name.eq_ignore_ascii_case(text)))
            }
            _ => false,
        };
        if taken {
            return Err(Error::Declined(format!("another {} is named {text}", target.kind())));
        }
        Ok(())
    }

    /// Set field `name` of `target`. Indices are checked against what
    /// they index (`limits`: the character and weapon palettes' sizes).
    /// A name must be valid in its namespace ([`Self::check_rename`]).
    /// A firing position that changes area moves into that area's run; one
    /// that moves gives its area a new mean and loses its pathfinding
    /// sector, which the game's sectors no longer vouch for.
    pub fn set(&mut self, target: Target, name: &str, value: Val, limits: &Limits) -> Result<()> {
        let field = fields::find(target, name)?;
        if field.read_only {
            return Err(Error::ReadOnly(field.name));
        }
        self.check_index(target, field, &value, limits)?;
        if let ("name", Val::Text(text)) = (name, &value) {
            self.check_rename(target, text)?;
        }
        let was = self.raw(target).map(position_area);
        let raw = self.raw_mut(target).ok_or(Error::Value("target", "no such element"))?;
        field.write(raw, &value)?;
        if let Target::Position(z, p) = target {
            let zone = self.zone_mut(z)?;
            match name {
                "area" => {
                    let now = position_area(&zone.positions[p]);
                    let touched: Vec<usize> =
                        [was, Some(now)].into_iter().flatten().filter(|&a| a >= 0).map(|a| a as usize).collect();
                    zone.regroup(&touched);
                }
                "position" => {
                    put_u32(&mut zone.positions[p], layout::POSITION_SECTOR, u32::MAX);
                    let a = position_area(&zone.positions[p]);
                    if a >= 0 {
                        zone.remean(a as usize);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn check_index(&self, target: Target, field: &Field, value: &Val, limits: &Limits) -> Result<()> {
        let Val::Int(v) = *value else { return Ok(()) };
        let n = match field.index {
            fields::Index::None => return Ok(()),
            fields::Index::Characters => limits.characters,
            fields::Index::Weapons => limits.weapons,
            fields::Index::Groups => self.groups.len(),
            fields::Index::Zones => self.zones.len(),
            fields::Index::Orders => self.orders.len(),
            fields::Index::Areas => match target {
                Target::Position(z, _) => self.zone(z)?.areas.len(),
                _ => 0,
            },
        };
        // An area must be one; the rest may be none (-1).
        let none_ok = !matches!(field.index, fields::Index::Areas);
        if (none_ok && v == -1) || (0..n as i64).contains(&v) {
            Ok(())
        } else {
            Err(Error::Value(field.name, "not an index of what it names"))
        }
    }

    /// Add a starting location to squad `squad` at `at`, facing `yaw`.
    /// Returns its index.
    pub fn add_start(&mut self, squad: usize, at: [f32; 3], yaw: f32) -> Result<usize> {
        finite(&at, yaw)?;
        let s = self.squad_mut(squad)?;
        let raw = new_start(s.starts.last(), at, yaw);
        s.starts.push(raw);
        Ok(s.starts.len() - 1)
    }

    /// Take starting location `index` off its squad; the later ones move
    /// down one.
    pub fn remove_start(&mut self, squad: usize, index: usize) -> Result<()> {
        let s = self.squad_mut(squad)?;
        if index >= s.starts.len() {
            return Err(Error::Value("start", "no such starting location"));
        }
        s.starts.remove(index);
        Ok(())
    }

    /// Add a squad named `name`, with no spawns. Returns its index.
    pub fn add_squad(&mut self, name: &str) -> Result<usize> {
        self.check_name(name, None)?;
        self.squads.push(Squad { raw: new_squad(name)?, starts: Vec::new() });
        Ok(self.squads.len() - 1)
    }

    /// Take squad `index` off; the later ones move down one, and the
    /// orders and groups that name squads keep their numbers (only a
    /// squad added since the map was opened may go: [`EncounterState::check`]).
    pub fn remove_squad(&mut self, index: usize) -> Result<()> {
        self.squad(index)?;
        self.squads.remove(index);
        Ok(())
    }

    /// Add a zone named `name` with one area. Returns its index.
    pub fn add_zone(&mut self, name: &str) -> Result<usize> {
        self.zones.push(Zone {
            raw: new_zone(name)?,
            positions: Vec::new(),
            areas: vec![new_area("area_0")?],
        });
        Ok(self.zones.len() - 1)
    }

    /// Add an area named `name` to zone `zone`. Returns its index.
    pub fn add_area(&mut self, zone: usize, name: &str) -> Result<usize> {
        let z = self.zone_mut(zone)?;
        z.areas.push(new_area(name)?);
        z.regroup(&[]);
        Ok(z.areas.len() - 1)
    }

    /// Add a firing position to area `area` of zone `zone` at `at`. The
    /// zone's positions stay in area order, so the index answered is where
    /// it landed.
    pub fn add_position(&mut self, zone: usize, area: usize, at: [f32; 3]) -> Result<usize> {
        Ok(*self.add_positions(zone, area, &[at])?.first().expect("one point"))
    }

    /// [`Self::add_position`] for each of `points`, the area's mean set
    /// once. Answers where each landed.
    pub fn add_positions(&mut self, zone: usize, area: usize, points: &[[f32; 3]]) -> Result<Vec<usize>> {
        for p in points {
            finite(p, 0.0)?;
        }
        let z = self.zone_mut(zone)?;
        if area >= z.areas.len() {
            return Err(Error::Value("area", "no such area in the zone"));
        }
        for &p in points {
            let raw = new_position(z, area, p);
            z.positions.push(raw);
        }
        // A stable sort keeps the new ones last in their area's run.
        z.regroup(&[area]);
        let run = z.area_positions(area);
        Ok(run[run.len() - points.len()..].to_vec())
    }

    /// Send order `order`'s squads to area `area` of zone `zone` too, in
    /// `set`, with `kind` (0 default, 1 search, 2 goal). An area the set
    /// already names is refused. Answers its index in the set.
    pub fn add_order_area(&mut self, order: usize, set: AreaSet, zone: usize, area: usize, kind: u16) -> Result<usize> {
        if kind > 2 {
            return Err(Error::Value("kind", "0 default, 1 search or 2 goal"));
        }
        if self.zone(zone)?.areas.len() <= area {
            return Err(Error::Value("area", "no such area in the zone"));
        }
        let o = self.orders.get_mut(order).ok_or(Error::Value("order", "no such order"))?;
        let refs = o.set_mut(set);
        if refs.iter().any(|r| r.zone as i64 == zone as i64 && r.area as i64 == area as i64) {
            return Err(Error::Value("area", "the order already names that area in the set"));
        }
        refs.push(AreaRef { kind, zone: zone as i16, area: area as i16 });
        Ok(refs.len() - 1)
    }

    /// Take entry `index` off order `order`'s `set`.
    pub fn remove_order_area(&mut self, order: usize, set: AreaSet, index: usize) -> Result<()> {
        let o = self.orders.get_mut(order).ok_or(Error::Value("order", "no such order"))?;
        let refs = o.set_mut(set);
        if index >= refs.len() {
            return Err(Error::Value("index", "no such entry in the order's set"));
        }
        refs.remove(index);
        Ok(())
    }

    /// Bind firing position `index` of zone `zone` to the sector it stands
    /// on (its index in its BSP's data and the surface's facing), or
    /// clear its sector to all ones with `None`.
    pub fn put_sector(&mut self, zone: usize, index: usize, on: Option<&crate::nav_view::OnSector>) -> Result<()> {
        let raw = self
            .zone_mut(zone)?
            .positions
            .get_mut(index)
            .ok_or(Error::Value("position", "no such firing position"))?;
        match on {
            Some(on) => {
                put_u32(raw, layout::POSITION_SECTOR, on.sector as u32);
                let [yaw, pitch] = on.normal_angles();
                put_f32(raw, 0x18, yaw);
                put_f32(raw, 0x1c, pitch);
            }
            None => put_u32(raw, layout::POSITION_SECTOR, u32::MAX),
        }
        Ok(())
    }

    /// Take firing position `index` off zone `zone`.
    pub fn remove_position(&mut self, zone: usize, index: usize) -> Result<()> {
        let z = self.zone_mut(zone)?;
        if index >= z.positions.len() {
            return Err(Error::Value("position", "no such firing position"));
        }
        let a = position_area(&z.positions[index]);
        z.positions.remove(index);
        let touched: Vec<usize> = (a >= 0).then_some(a as usize).into_iter().collect();
        z.regroup(&touched);
        Ok(())
    }
}

fn finite(at: &[f32; 3], yaw: f32) -> Result<()> {
    if at.iter().chain([&yaw]).all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(Error::Value("position", "must be finite"))
    }
}

/// The sizes of the palettes squads index outside the encounter blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub characters: usize,
    pub weapons: usize,
}

/// The encounter blocks of the open scenario: as the source has them, as
/// they are now, and what labels them.
#[derive(Clone, Debug, Default)]
pub struct EncounterState {
    pub source: Encounters,
    pub now: Encounters,
    /// Element 0's address of each top block in the source (0 when empty):
    /// groups, squads, zones, orders, triggers.
    at: [u32; 5],
    /// The AI triggers' names, by index (orders name them).
    pub triggers: Vec<String>,
    /// Starting location names, by string ID.
    pub names: HashMap<u32, String>,
    /// Why the blocks did not read, when they did not: nothing is shown or
    /// edited then, and the rest of the scenario still opens.
    pub error: Option<String>,
    /// The scenario has compiled scripts, which may name squads' starting
    /// locations by their place.
    pub scripted: bool,
    /// Squads the map's compiled scripts name, by index
    /// ([`crate::Scenario::set_script_uses`]).
    pub(crate) script_squads: Vec<usize>,
}

/// Why an edit to the source's own squads, zones or areas is refused.
pub const KEEP_SOURCE: &str = "the map's own squads, zones and areas stay: scripts and orders name them by their place. Only ones added in Studio can be removed";
/// Why a removal is refused that would take or move a squad a script names.
pub const KEEP_SCRIPTED_SQUAD: &str = "a compiled script names a squad this would take off or move to another index";
/// Why a source starting location of a scripted map is refused removal.
pub const KEEP_SCRIPTED_START: &str = "the map's scripts may name this squad's starting locations by their place: only ones added in Studio can be removed";

impl EncounterState {
    /// Read the blocks from the scenario payload at virtual `address`;
    /// `read(address, size)` fetches the bytes of a block (in the payload
    /// or elsewhere in the metadata).
    pub(crate) fn decode(payload: &[u8], read: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>) -> Self {
        match Self::try_decode(payload, read) {
            Ok(s) => s,
            Err(e) => Self { error: Some(e.to_string()), ..Self::default() },
        }
    }

    fn try_decode(
        payload: &[u8],
        read: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        let mut block = |raw: &[u8], at: usize, stride: usize| -> Result<(u32, Vec<Vec<u8>>)> {
            if raw.len() < at + 8 {
                return Err(Error::Invalid("an encounter block's pair is past the scenario"));
            }
            let (count, pointer) = pair(raw, at);
            if count == 0 {
                return Ok((0, Vec::new()));
            }
            if count > MAX_ELEMENTS || pointer == 0 {
                return Err(Error::Invalid("an encounter block is not valid"));
            }
            let bytes = read(pointer, count * stride as u32)?;
            Ok((pointer, bytes.chunks_exact(stride).map(<[u8]>::to_vec).collect()))
        };
        let mut top = |(o, s): (u32, usize)| block(payload, o as usize, s);
        let (g_at, groups) = top(layout::SQUAD_GROUPS)?;
        let (s_at, squad_rows) = top(layout::SQUADS)?;
        let (z_at, zone_rows) = top(layout::ZONES)?;
        let (o_at, order_rows) = top(layout::ORDERS)?;
        let (_, chars) = top(layout::CHARACTERS)?;
        let (t_at, trigger_rows) = top(layout::TRIGGERS)?;
        let mut squads = Vec::with_capacity(squad_rows.len());
        for raw in squad_rows {
            let (_, starts) = block(&raw, layout::STARTS.0, layout::STARTS.1)?;
            squads.push(Squad { raw, starts });
        }
        let mut zones = Vec::with_capacity(zone_rows.len());
        for raw in zone_rows {
            let (_, positions) = block(&raw, layout::POSITIONS.0, layout::POSITIONS.1)?;
            let (_, areas) = block(&raw, layout::AREAS.0, layout::AREAS.1)?;
            zones.push(Zone { raw, positions, areas });
        }
        let mut orders = Vec::with_capacity(order_rows.len());
        for raw in order_rows {
            let refs = |rows: Vec<Vec<u8>>| {
                rows.iter()
                    .map(|r| AreaRef { kind: u16_at(r, 0), zone: i16_at(r, 4), area: i16_at(r, 6) })
                    .collect()
            };
            let (_, p) = block(&raw, layout::ORDER_PRIMARY.0, layout::ORDER_PRIMARY.1)?;
            let (_, s) = block(&raw, layout::ORDER_SECONDARY.0, layout::ORDER_SECONDARY.1)?;
            orders.push(Order { primary: refs(p), secondary: refs(s), raw });
        }
        let names = trigger_rows.iter().map(|t| name32(t, 0)).collect();
        let mut triggers = Vec::with_capacity(trigger_rows.len());
        for raw in trigger_rows {
            let (_, conditions) = block(&raw, layout::CONDITIONS.0, layout::CONDITIONS.1)?;
            triggers.push(Trigger { raw, conditions });
        }
        let characters = chars.iter().map(|e| TagRef::decode(e)).collect();
        let now = Encounters { characters, groups, squads, zones, orders, triggers };
        Ok(Self {
            source: now.clone(),
            now,
            at: [g_at, s_at, z_at, o_at, t_at],
            triggers: names,
            names: HashMap::new(),
            error: None,
            scripted: false,
            script_squads: Vec::new(),
        })
    }

    /// Name the starting locations from the map's string table.
    pub fn resolve_names(&mut self, strings: &[Option<String>]) {
        let ids = self
            .now
            .squads
            .iter()
            .flat_map(|s| s.starts.iter().map(|r| start_name_id(r)))
            .filter(|&id| id != 0);
        for id in ids.collect::<Vec<_>>() {
            if let Some(Some(s)) = strings.get((id & 0x00ff_ffff) as usize)
                && !s.is_empty()
            {
                self.names.insert(id, s.clone());
            }
        }
    }

    /// A starting location's name, if it has one.
    pub fn start_name(&self, raw: &[u8]) -> Option<&str> {
        self.names.get(&start_name_id(raw)).map(String::as_str)
    }

    /// Whether the map has any encounter: a campaign level does.
    pub fn is_empty(&self) -> bool {
        self.now.squads.is_empty() && self.now.zones.is_empty() && self.now.groups.is_empty()
    }

    /// Whether `next` keeps what may not go: every source squad, zone and
    /// area (by count; an edit never reorders them), on a scripted map
    /// every source starting location, and every squad a script names at
    /// its index.
    pub fn check(&self, next: &Encounters) -> Result<()> {
        let src = &self.source;
        if !next.characters.starts_with(&self.now.characters) {
            return Err(Error::Refused("existing character palette indices must stay in place"));
        }
        if next.squads.len() < src.squads.len()
            || next.zones.len() < src.zones.len()
            || next.groups.len() != src.groups.len()
            || next.orders.len() != src.orders.len()
            || next.triggers.len() != src.triggers.len()
            || next.triggers.iter().zip(&src.triggers).any(|(n, s)| n.conditions.len() != s.conditions.len())
            || next.zones.iter().zip(&src.zones).any(|(n, s)| n.areas.len() < s.areas.len())
        {
            return Err(Error::Refused(KEEP_SOURCE));
        }
        let now = &self.now;
        if next.squads.len() < now.squads.len()
            && self.script_squads.iter().any(|&i| next.squads.get(i) != now.squads.get(i))
        {
            return Err(Error::Refused(KEEP_SCRIPTED_SQUAD));
        }
        if self.scripted
            && next.squads.iter().zip(&src.squads).any(|(n, s)| n.starts.len() < s.starts.len())
        {
            return Err(Error::Refused(KEEP_SCRIPTED_START));
        }
        Ok(())
    }

    /// Whether going to `next`, a state before or after this one, takes a
    /// squad a compiled script names or moves it to another index.
    pub(crate) fn moves_script_squad(&self, next: &Encounters) -> bool {
        next.squads.len() != self.now.squads.len()
            && self.script_squads.iter().any(|&i| next.squads.get(i) != self.now.squads.get(i))
    }

    /// Whether writing `next` needs room the source blocks do not have.
    pub fn grows(&self, next: &Encounters) -> bool {
        let src = &self.source;
        next.characters.len() > src.characters.len()
            || next.squads.len() > src.squads.len()
            || next.zones.len() > src.zones.len()
            || next.squads.iter().zip(&src.squads).any(|(n, s)| n.starts.len() > s.starts.len())
            || next.zones.iter().zip(&src.zones).any(|(n, s)| {
                n.positions.len() > s.positions.len() || n.areas.len() > s.areas.len()
            })
            || next.orders.iter().zip(&src.orders).any(|(n, s)| {
                n.primary.len() > s.primary.len() || n.secondary.len() > s.secondary.len()
            })
    }

    /// Whether any element differs from the source.
    pub fn is_modified(&self) -> bool {
        self.now != self.source
    }

    /// The writes that turn the source's blocks into these, for a scenario
    /// whose payload is at `address`.
    pub(crate) fn changes(
        &self,
        address: u32,
        patches: &mut Vec<(u32, Vec<u8>)>,
        grown: &mut Vec<TagGrown>,
        tree: &mut Vec<TreeGrown>,
    ) {
        if self.error.is_some() || !self.is_modified() {
            return;
        }
        let (src, now) = (&self.source, &self.now);
        if now.characters != src.characters {
            grown.push(TagGrown {
                root: address + layout::CHARACTERS.0,
                count: now.characters.len() as u32,
                bytes: now.characters.iter().flat_map(|r| r.encode()).collect(),
            });
        }
        diff_rows(patches, self.at[0], layout::SQUAD_GROUPS.1, &now.groups, &src.groups);
        // Orders keep their count; their area sets are written in place or
        // grown.
        let nested = [layout::ORDER_PRIMARY, layout::ORDER_SECONDARY];
        for (i, (n, s)) in now.orders.iter().zip(&src.orders).enumerate() {
            let at = self.at[3] + (i * layout::ORDERS.1) as u32;
            in_place(patches, grown, at, &n.raw, &s.raw, &nested, &n.rows(), &s.rows());
        }
        // AI triggers keep their count and their conditions'.
        for (i, (n, s)) in now.triggers.iter().zip(&src.triggers).enumerate() {
            let at = self.at[4] + (i * layout::TRIGGERS.1) as u32;
            let rows = |t: &Trigger| [t.conditions.clone()];
            in_place(patches, grown, at, &n.raw, &s.raw, &[layout::CONDITIONS], &rows(n), &rows(s));
        }
        // Squads.
        let rows = |s: &Squad| vec![s.starts.clone()];
        let nested = [layout::STARTS];
        if now.squads.len() == src.squads.len() {
            for (i, (n, s)) in now.squads.iter().zip(&src.squads).enumerate() {
                let at = self.at[1] + (i * layout::SQUADS.1) as u32;
                in_place(patches, grown, at, &n.raw, &s.raw, &nested, &rows(n), &rows(s));
            }
        } else {
            let elements: Vec<(&[u8], Vec<Vec<Vec<u8>>>)> =
                now.squads.iter().map(|s| (s.raw.as_slice(), rows(s))).collect();
            tree.push(lay_out(address + layout::SQUADS.0, layout::SQUADS.1, &nested, &elements));
        }
        // Zones.
        let rows = |z: &Zone| vec![z.positions.clone(), z.areas.clone()];
        let nested = [layout::POSITIONS, layout::AREAS];
        if now.zones.len() == src.zones.len() {
            for (i, (n, s)) in now.zones.iter().zip(&src.zones).enumerate() {
                let at = self.at[2] + (i * layout::ZONES.1) as u32;
                in_place(patches, grown, at, &n.raw, &s.raw, &nested, &rows(n), &rows(s));
            }
        } else {
            let elements: Vec<(&[u8], Vec<Vec<Vec<u8>>>)> =
                now.zones.iter().map(|z| (z.raw.as_slice(), rows(z))).collect();
            tree.push(lay_out(address + layout::ZONES.0, layout::ZONES.1, &nested, &elements));
        }
    }
}

/// Patches for rows that keep their count.
fn diff_rows(out: &mut Vec<(u32, Vec<u8>)>, address: u32, stride: usize, now: &[Vec<u8>], was: &[Vec<u8>]) {
    for (i, (n, w)) in now.iter().zip(was).enumerate() {
        diff_bytes(out, address + (i * stride) as u32, n, w);
    }
}

fn diff_bytes(out: &mut Vec<(u32, Vec<u8>)>, base: u32, now: &[u8], was: &[u8]) {
    let mut k = 0;
    while k < now.len().min(was.len()) {
        if now[k] == was[k] {
            k += 1;
            continue;
        }
        let s = k;
        while k < now.len().min(was.len()) && now[k] != was[k] {
            k += 1;
        }
        out.push((base + s as u32, now[s..k].to_vec()));
    }
}

/// The writes for one element at `at` that stays in place: each nested
/// block in place while it fits its source's room (its count patched),
/// else appended whole and its pair pointed there.
#[allow(clippy::too_many_arguments)]
fn in_place(
    patches: &mut Vec<(u32, Vec<u8>)>,
    grown: &mut Vec<TagGrown>,
    at: u32,
    now: &[u8],
    was: &[u8],
    nested: &[(usize, usize)],
    now_rows: &[Vec<Vec<u8>>],
    was_rows: &[Vec<Vec<u8>>],
) {
    let mut raw = now.to_vec();
    for (k, &(offset, stride)) in nested.iter().enumerate() {
        let (rows, old) = (&now_rows[k], &was_rows[k]);
        let (_, address) = pair(was, offset);
        if rows.len() <= old.len() {
            put_pair(&mut raw, offset, (rows.len() as u32, address));
            diff_rows(patches, address, stride, rows, &old[..rows.len()]);
        } else {
            // The pair stays as the source's here; the grown copy's write
            // sets it after the patches.
            put_pair(&mut raw, offset, pair(was, offset));
            grown.push(TagGrown { root: at + offset as u32, count: rows.len() as u32, bytes: rows.concat() });
        }
    }
    diff_bytes(patches, at, &raw, was);
}

/// One top block written whole: its elements, then each element's nested
/// blocks in order, every nested pair pointing into the copy (as offsets
/// from its start, rebased on save).
fn lay_out(
    root: u32,
    stride: usize,
    nested: &[(usize, usize)],
    elements: &[(&[u8], Vec<Vec<Vec<u8>>>)],
) -> TreeGrown {
    let mut bytes: Vec<u8> = elements.iter().flat_map(|(raw, _)| raw.iter().copied()).collect();
    let mut rebase = Vec::new();
    for (i, (_, rows)) in elements.iter().enumerate() {
        for (k, &(offset, _)) in nested.iter().enumerate() {
            let pair_at = i * stride + offset;
            let block = rows[k].concat();
            if block.is_empty() {
                put_pair(&mut bytes, pair_at, (0, 0));
                continue;
            }
            while bytes.len() % 4 != 0 {
                bytes.push(0);
            }
            let start = bytes.len() as u32;
            bytes.extend_from_slice(&block);
            put_pair(&mut bytes, pair_at, (rows[k].len() as u32, start));
            rebase.push((pair_at + 4) as u32);
        }
    }
    TreeGrown { root, count: elements.len() as u32, bytes, rebase }
}

#[cfg(test)]
mod count_tests {
    use super::*;

    #[test]
    fn a_squad_has_as_many_as_the_game_takes_at_each_skill() {
        let mut squad = Squad { raw: vec![0; layout::SQUADS.1], starts: Vec::new() };
        let mut counts = |normal: i16, legendary: i16| {
            squad.raw[layout::SQUAD_NORMAL..][..2].copy_from_slice(&normal.to_le_bytes());
            squad.raw[layout::SQUAD_LEGENDARY..][..2].copy_from_slice(&legendary.to_le_bytes());
            Skill::ALL.map(|skill| squad.count(skill))
        };
        assert_eq!(counts(3, 6), [3, 3, 4, 6]);
        assert_eq!(counts(2, 2), [2, 2, 2, 2]);
        assert_eq!(counts(5, 0), [5, 5, 2, 0]);
    }
}
