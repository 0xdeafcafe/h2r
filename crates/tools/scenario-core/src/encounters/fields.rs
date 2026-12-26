//! The encounter elements' named fields: what the inspector and the agent
//! API read and set. `folded` fields sit under **More** in the inspector.
use tags::bytes::{f32_at, i16_at, put_f32, put_u16, put_u32, u16_at, u32_at};

use super::{Target, name32, put_i16, put_name32, put_vec3, vec3};
use crate::{Error, Result};

/// How a field is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    I16,
    U16,
    U32,
    F32,
    /// Radians, shown in degrees.
    Angle,
    Vec3,
    /// 32 bytes of text.
    Name,
    /// A string ID (shown, not edited here).
    StringId,
}

/// What an index field indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Index {
    None,
    Characters,
    Weapons,
    Groups,
    Zones,
    Orders,
    /// The areas of the position's zone.
    Areas,
}

/// One field of an encounter element.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    /// The inspector's words for it.
    pub label: &'static str,
    pub offset: usize,
    pub ty: Ty,
    pub index: Index,
    pub folded: bool,
    pub read_only: bool,
    pub help: &'static str,
}

/// A field's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f32),
    Vec3([f32; 3]),
    Text(String),
}

const fn f(name: &'static str, label: &'static str, offset: usize, ty: Ty, help: &'static str) -> Field {
    Field { name, label, offset, ty, index: Index::None, folded: false, read_only: false, help }
}

impl Field {
    const fn of(mut self, index: Index) -> Self {
        self.index = index;
        self
    }
    const fn more(mut self) -> Self {
        self.folded = true;
        self
    }
    const fn fixed(mut self) -> Self {
        self.read_only = true;
        self
    }

    pub fn read(&self, raw: &[u8]) -> Val {
        let o = self.offset;
        match self.ty {
            Ty::I16 => Val::Int(i16_at(raw, o).into()),
            Ty::U16 => Val::Int(u16_at(raw, o).into()),
            Ty::U32 | Ty::StringId => Val::Int(u32_at(raw, o).into()),
            Ty::F32 | Ty::Angle => Val::Float(f32_at(raw, o)),
            Ty::Vec3 => Val::Vec3(vec3(raw, o)),
            Ty::Name => Val::Text(name32(raw, o)),
        }
    }

    pub(super) fn write(&self, raw: &mut [u8], value: &Val) -> Result<()> {
        let o = self.offset;
        let range = |v: i64, lo: i64, hi: i64| {
            if (lo..=hi).contains(&v) { Ok(v) } else { Err(Error::Value(self.name, "out of range for its type")) }
        };
        match (self.ty, value) {
            (Ty::I16, Val::Int(v)) => put_i16(raw, o, range(*v, -0x8000, 0x7fff)? as i16),
            (Ty::U16, Val::Int(v)) => put_u16(raw, o, range(*v, 0, 0xffff)? as u16),
            (Ty::U32, Val::Int(v)) => put_u32(raw, o, range(*v, 0, 0xffff_ffff)? as u32),
            (Ty::F32 | Ty::Angle, Val::Float(v)) if v.is_finite() => put_f32(raw, o, *v),
            (Ty::F32 | Ty::Angle, Val::Int(v)) => put_f32(raw, o, *v as f32),
            (Ty::Vec3, Val::Vec3(v)) if v.iter().all(|x| x.is_finite()) => put_vec3(raw, o, *v),
            (Ty::Name, Val::Text(t)) => put_name32(raw, o, t)?,
            (Ty::F32 | Ty::Angle | Ty::Vec3, _) => return Err(Error::Value(self.name, "must be finite numbers")),
            _ => return Err(Error::Value(self.name, "wrong value type")),
        }
        Ok(())
    }
}

use Index::{Areas, Characters, Groups, Orders, Weapons, Zones};
use Ty::*;

const GROUP: &[Field] = &[
    f("name", "Name", 0, Name, "The squad group's name"),
    f("parent", "Parent", 0x20, I16, "The group this one sits in (-1: none)").of(Groups),
    f("initial_orders", "Orders", 0x22, I16, "The orders the group's squads start with (-1: none)").of(Orders),
];

const SQUAD: &[Field] = &[
    f("name", "Name", 0, Name, "The squad's name: scripts name it"),
    f("character", "Character", 0x36, I16, "The character palette entry its actors are (-1: none; a spawn may name its own)").of(Characters),
    f("initial_weapon", "Weapon", 0x3c, I16, "The weapon palette entry its actors carry (-1: the character's)").of(Weapons),
    f("initial_secondary_weapon", "Secondary", 0x3e, I16, "The second weapon (-1: none)").of(Weapons),
    f("normal_count", "Normal", 0x2c, I16, "How many of its spawns are used on Easy and Normal"),
    f("legendary_count", "Legendary", 0x2e, I16, "How many of its spawns are used on Heroic and Legendary"),
    f("team", "Team", 0x24, U16, "0 default, 1 player, 2 human, 3 covenant, 4 flood, 5 sentinel, 6 heretic, 7 prophet"),
    f("squad_group", "Group", 0x26, I16, "The squad group it is in (-1: none)").of(Groups),
    f("initial_zone", "Zone", 0x38, I16, "The zone it starts in (-1: none)").of(Zones),
    f("initial_order", "Order", 0x42, I16, "The order it starts with (-1: none)").of(Orders),
    f("squad_flags", "Flags", 0x20, U32, "The squad's flags, as bits").more(),
    f("delay", "Delay", 0x28, F32, "Seconds before it spawns").more(),
    f("vehicle", "Vehicle", 0x34, I16, "The vehicle palette entry it rides in (-1: none)").more(),
    f("grenade_type", "Grenades", 0x40, U16, "The grenades its actors carry").more(),
    f("major_upgrade", "Upgrade", 0x30, U16, "Which of its actors become majors").more(),
    f("placement_script", "Script", 0x50, Name, "The script run as it is placed").more(),
];

const START: &[Field] = &[
    f("position", "Position", 0x4, Vec3, "Where the actor spawns, world units"),
    f("facing", "Facing", 0x14, Angle, "Which way it faces, degrees from +X"),
    f("character", "Character", 0x20, I16, "Its own character (-1: the squad's)").of(Characters),
    f("initial_weapon", "Weapon", 0x22, I16, "Its own weapon (-1: the squad's)").of(Weapons),
    f("initial_secondary_weapon", "Secondary", 0x24, I16, "Its own second weapon (-1: the squad's)").of(Weapons),
    f("name", "Name", 0, StringId, "Its name, a string: scripts name it").more().fixed(),
    f("pitch", "Pitch", 0x18, Angle, "Its look up or down, degrees").more(),
    f("start_flags", "Flags", 0x1c, U32, "The spawn's flags, as bits").more(),
    f("vehicle", "Vehicle", 0x28, I16, "The vehicle palette entry it spawns in (-1: none)").more(),
    f("seat_type", "Seat", 0x2a, U16, "The seat it takes").more(),
    f("grenade_type", "Grenades", 0x2c, U16, "Its grenades").more(),
    f("swarm_count", "Swarm", 0x2e, I16, "How many a swarm spawn makes").more(),
    f("initial_movement_distance", "Walk", 0x38, F32, "How far it walks on spawning, world units").more(),
    f("movement_mode", "Movement", 0x3e, U16, "How it moves on spawning").more(),
    f("placement_script", "Script", 0x40, Name, "The script run as it is placed").more().fixed(),
];

const ZONE: &[Field] = &[
    f("name", "Name", 0, Name, "The zone's name"),
    f("zone_flags", "Flags", 0x20, U32, "The zone's flags, as bits").more(),
    f("manual_bsp", "BSP", 0x24, I16, "The structure BSP it is fixed to (-1: none)").more(),
];

const AREA: &[Field] = &[
    f("name", "Name", 0, Name, "The area's name: orders name it"),
    f("mean", "Mean", 0x24, Vec3, "The centre of its firing positions, set as they change").fixed(),
    f("firing_position_count", "Positions", 0x3a, I16, "How many firing positions it has").fixed(),
    f("area_flags", "Flags", 0x20, U32, "The area's flags, as bits").more(),
    f("deviation", "Spread", 0x34, F32, "How far its positions spread").more(),
    f("first_firing_position", "First", 0x38, I16, "Its first firing position in the zone").more().fixed(),
];

const POSITION: &[Field] = &[
    f("position", "Position", 0, Vec3, "Where an actor can stand to fight, world units"),
    f("area", "Area", 0x10, I16, "The area of the zone it belongs to").of(Areas),
    f("position_flags", "Flags", 0xe, U16, "The position's flags, as bits").more(),
    f("cluster", "Cluster", 0x12, I16, "The BSP cluster it is in").more(),
    f("sector", "Sector", 0x14, U32, "The pathfinding sector it is on (all ones: none)").more().fixed(),
    f("normal_yaw", "Normal yaw", 0x18, Angle, "The surface's facing under it").more(),
    f("normal_pitch", "Normal pitch", 0x1c, Angle, "The surface's tilt under it").more(),
];

const ORDER: &[Field] = &[
    f("name", "Name", 0, Name, "The order's name"),
    f("style", "Style", 0x20, I16, "The style palette entry it fights with").more(),
    f("flags", "Flags", 0x24, U32, "The order's flags, as bits").more(),
    f("force_combat_status", "Combat", 0x28, U16, "0 none, 1 asleep, 2 idle, 3 alert, 4 combat").more(),
];

/// The fields of the kind `target` names, in the inspector's order.
pub fn fields(target: Target) -> &'static [Field] {
    match target {
        Target::Group(_) => GROUP,
        Target::Squad(_) => SQUAD,
        Target::Start(..) => START,
        Target::Zone(_) => ZONE,
        Target::Area(..) => AREA,
        Target::Position(..) => POSITION,
        Target::Order(_) => ORDER,
    }
}

pub(super) fn find(target: Target, name: &str) -> Result<&'static Field> {
    fields(target).iter().find(|f| f.name == name).ok_or_else(|| Error::NoField(name.to_owned()))
}
