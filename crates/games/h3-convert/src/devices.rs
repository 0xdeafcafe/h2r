//! Halo 3 machines and controls as Halo 2 `mach` and `ctrl` tags with the
//! Halo 3 engine extension (docs/engine/sim-objects/devices.md, slice 1).
//!
//! A Halo 3 `mach` or `ctrl` (`h3_map` `defs/mach.txt`, `defs/ctrl.txt`)
//! holds Halo 2's device fields with the same meaning and units, 16-byte
//! tag references and a longer object header. Each number goes to the
//! retail byte of the same meaning; what Halo 2 has no byte for goes to the
//! extension past the retail root (`crates/formats/tag-defs-data/defs/devi.txt`):
//!
//! | Halo 3 | Halo 2 |
//! |---|---|
//! | `+0xf8` device flags | bit 0 (position loops) to `devi +0xbc`; the whole word to the extension's `h3_device_flags` |
//! | `+0xfc..+0x110` six rates, `+0x114` lightmap flags, `+0x178` delay time, `+0x18c` activation radius | `devi +0xc0..+0xd4`, `+0xd8`, `+0x10c`, `+0x118` |
//! | `mach +0x190` type, `+0x192` flags, `+0x194` open time, `+0x198` occlusion bounds, `+0x1a0` collision response, `+0x1a2` elevator node, `+0x1a4` pathfinding policy | `mach +0x11c`, `+0x11e` (bits 3 to 5 are Halo 3's, kept in the word), `+0x120`, `+0x124`, `+0x12c`, `+0x12e`, `+0x130` |
//! | `ctrl +0x190` type, `+0x192` trigger, `+0x194` call value, `+0x198` action string | `ctrl +0x11c`, `+0x11e`, `+0x120`, `+0x124` |
//!
//! The sounds and effects a device plays (Halo 3 `+0x118..+0x168`, `+0x17c`
//! and a control's `+0x19c`, `+0x1ac`, `+0x1bc`) go to the Halo 2 slots of
//! the same meaning, by name: `open`, `close`, `opened`, `closed`,
//! `depowered`, `repowered` and `delay_effect` on the device layer
//! (`devi +0xdc..+0x104`, `+0x110`), `on`, `off` and `deny` on a `ctrl`
//! (`+0x128`, `+0x130`, `+0x138`). Each reference names a `snd!` or an
//! `effe`, converted by [`crate::arsenal::convert_refs`] ([`Reference`]);
//! one that does not convert leaves its slot empty and is named there.

use std::io::{Read, Seek};

use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use map::{FourCC, TagId};
use tags::defs::{Record, Str, Val};

use crate::structure::int;
use crate::{Result, invalid};

/// Halo 3 device flags: bit 0, the position loops; Halo 2's `devi +0xbc`
/// bit 0 means the same.
pub const POSITION_LOOPS: u32 = 1;
/// Halo 3 machine flag bits 0 to 5 (`mach +0x192`): Halo 2's bits 0 to 2
/// and Halo 3's 3 to 5, all in Halo 2's word `mach +0x11e`.
pub const MACHINE_FLAGS_MASK: u32 = 0x3f;
/// `lightmap_flags` bits 0 and 1.
pub const LIGHTMAP_FLAGS_MASK: u32 = 3;

/// The six rates, Halo 3's name and Halo 2's path.
pub const RATES: [(&str, &str); 6] = [
    ("power_rate", "devi.power_rate"),
    ("power_acceleration_rate", "devi.power_acceleration_rate"),
    ("position_rate", "devi.position_rate"),
    ("position_acceleration_rate", "devi.position_acceleration_rate"),
    ("depowered_position_rate", "devi.depowered_position_rate"),
    ("depowered_position_acceleration_rate", "devi.depowered_position_acceleration_rate"),
];

/// The references every device has.
const DEVICE_REFS: [&str; 7] = ["open", "close", "opened", "closed", "depowered", "repowered", "delay_effect"];
/// A control's own references.
const CONTROL_REFS: [&str; 3] = ["on", "off", "deny"];

/// A sound or effect reference of a Halo 3 device: its slot's name (also
/// the Halo 2 slot's name), the Halo 3 tag's group and id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reference {
    pub name: &'static str,
    pub group: FourCc,
    pub id: H3Id,
}

impl Reference {
    /// The Halo 2 field path of this slot on a `mach` or `ctrl` record.
    pub fn path(&self) -> String {
        if CONTROL_REFS.contains(&self.name) { self.name.to_owned() } else { format!("devi.{}", self.name) }
    }

    /// Whether Halo 2's slot takes the group (`snd!` or `effe`).
    pub fn convertible(&self) -> bool {
        matches!(self.group.to_string().as_str(), "snd!" | "effe")
    }
}

/// The device layer of a Halo 3 machine or control.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// `+0xf8`, whole.
    pub flags: u32,
    /// Power, power acceleration, position, position acceleration,
    /// depowered position, depowered acceleration: per second.
    pub rates: [f32; 6],
    pub lightmap_flags: u32,
    pub delay_time: f32,
    pub activation_radius: f32,
    /// The references the tag sets.
    pub references: Vec<Reference>,
}

/// A Halo 3 `mach`'s device fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    pub layer: Layer,
    /// Door 0, platform 1, gear 2.
    pub machine_type: u32,
    /// Bits 0 to 5, whole.
    pub flags: u32,
    pub door_open_time: f32,
    pub occlusion: [f32; 2],
    pub collision_response: u32,
    pub elevator_node: i32,
    pub pathfinding_policy: u32,
}

/// A Halo 3 `ctrl`'s device fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Control {
    pub layer: Layer,
    pub control_type: u32,
    pub trigger: u32,
    pub call_value: f32,
    /// The action string's text (empty for none).
    pub action: String,
}

/// A Halo 3 device, read.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Machine(Machine),
    Control(Control),
}

impl Source {
    pub fn layer(&self) -> &Layer {
        match self {
            Source::Machine(m) => &m.layer,
            Source::Control(c) => &c.layer,
        }
    }

    /// The Halo 2 group this device is written as.
    pub fn group(&self) -> &'static [u8; 4] {
        match self {
            Source::Machine(_) => b"mach",
            Source::Control(_) => b"ctrl",
        }
    }

    /// What the Halo 2 tag does not carry, each named: a reference of a
    /// group Halo 2's slot does not take. (A `snd!` or `effe` that does not
    /// convert is named by the conversion.)
    pub fn losses(&self) -> Vec<String> {
        self.layer()
            .references
            .iter()
            .filter(|r| !r.convertible())
            .map(|r| format!("{}: names a {}, which Halo 2's slot does not play; left empty", r.name, r.group))
            .collect()
    }
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    s.float(name).ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// `name`'s value, at most `max`: a value past it is not a Halo 3 device's.
fn limited(s: &Struct, name: &str, max: u32) -> Result<u32> {
    let v = int(s, name)?;
    if v < 0 || v > i64::from(max) {
        return Err(invalid(format!("{} {name} {v}: not one of the {} values Halo 3 names", s.def.name, max + 1)));
    }
    Ok(v as u32)
}

fn layer(s: &Struct, own: &[&'static str]) -> Result<Layer> {
    let mut rates = [0.0; 6];
    for (r, (name, _)) in rates.iter_mut().zip(RATES) {
        *r = float(s, name)?;
    }
    let references = DEVICE_REFS
        .iter()
        .chain(own)
        .copied()
        .filter_map(|name| {
            s.tag_ref(name).filter(|t| !t.datum.is_none()).map(|t| Reference { name, group: t.group, id: t.datum })
        })
        .collect();
    Ok(Layer {
        flags: int(s, "device_flags")? as u32,
        rates,
        lightmap_flags: int(s, "lightmap_flags")? as u32,
        delay_time: float(s, "delay_time")?,
        activation_radius: float(s, "activation_radius")?,
        references,
    })
}

/// A machine's fields out of the typed root `s` (`defs/mach.txt`).
pub fn machine(s: &Struct) -> Result<Machine> {
    let occlusion = s
        .floats("door_occlusion_bounds")
        .and_then(|f| <[f32; 2]>::try_from(f).ok())
        .ok_or_else(|| invalid("a machine has no door_occlusion_bounds"))?;
    Ok(Machine {
        layer: layer(s, &[])?,
        machine_type: limited(s, "machine_type", 2)?,
        flags: int(s, "machine_flags")? as u32,
        door_open_time: float(s, "door_open_time")?,
        occlusion,
        collision_response: limited(s, "collision_response", 1)?,
        elevator_node: int(s, "elevator_node")? as i32,
        pathfinding_policy: limited(s, "pathfinding_policy", 3)?,
    })
}

/// A control's fields out of the typed root `s` (`defs/ctrl.txt`); `action`
/// is its action string's text.
pub fn control(s: &Struct, action: String) -> Result<Control> {
    Ok(Control {
        layer: layer(s, &CONTROL_REFS)?,
        control_type: limited(s, "control_type", 3)?,
        trigger: limited(s, "control_trigger", 1)?,
        call_value: float(s, "call_value")?,
        action,
    })
}

/// Reads the `mach` or `ctrl` `id` of `m`. An error names a tag of another
/// group, or a value Halo 3 does not name.
pub fn read<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id, what: &str) -> Result<Source> {
    let group = m.tag_group(id)?;
    let tag = m.read_typed(id)?;
    let r = &tag.root;
    let fail = |e: crate::Error| invalid(format!("{what}: {e}"));
    if group == FourCc::new("mach").expect("fourcc") {
        machine(r).map(Source::Machine).map_err(fail)
    } else if group == FourCc::new("ctrl").expect("fourcc") {
        let sid = int(r, "action_string").map_err(fail)? as u32;
        let action = if sid == 0 { String::new() } else { m.string_id(sid).unwrap_or_default().to_owned() };
        control(r, action).map(Source::Control).map_err(fail)
    } else {
        Err(invalid(format!("{what}: a {group:?} tag is not a device")))
    }
}

fn put(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(e.to_string()))
}

/// Writes `src` into `r`, a `mach` record for a machine and a `ctrl` record
/// for a control, over the object header [`crate::objects::object_root`]
/// sets: Halo 2's fields at their retail bytes, Halo 3's word in the
/// extension.
pub fn apply(r: &mut Record, src: &Source) -> Result<()> {
    apply_with(r, src, &[])
}

/// [`apply`], with the converted sound and effect slots: each `(slot, group,
/// id)` is a [`Reference`] and the Halo 2 tag it became.
pub fn apply_with(r: &mut Record, src: &Source, slots: &[(Reference, FourCC, TagId)]) -> Result<()> {
    for (slot, group, id) in slots {
        put(r, &slot.path(), Val::tag(*group, *id))?;
    }
    let l = src.layer();
    put(r, "devi.device_flags", Val::Int(i64::from(l.flags & POSITION_LOOPS)))?;
    for ((_, path), v) in RATES.iter().zip(l.rates) {
        put(r, path, Val::Float(v))?;
    }
    put(r, "devi.lightmap_flags", Val::Flags(l.lightmap_flags & LIGHTMAP_FLAGS_MASK))?;
    put(r, "devi.delay_time", Val::Float(l.delay_time))?;
    put(r, "devi.activation_radius", Val::Float(l.activation_radius))?;
    put(r, "h3_device_flags", Val::Flags(l.flags))?;
    match src {
        Source::Machine(m) => {
            put(r, "machine_type", Val::Enum(m.machine_type))?;
            put(r, "machine_flags", Val::Flags(m.flags & MACHINE_FLAGS_MASK))?;
            put(r, "door_open_time", Val::Float(m.door_open_time))?;
            put(r, "door_occlusion_bounds", Val::floats(&m.occlusion))?;
            put(r, "collision_response", Val::Int(i64::from(m.collision_response)))?;
            put(r, "elevator_node", Val::Int(i64::from(m.elevator_node)))?;
            put(r, "pathfinding_policy", Val::Enum(m.pathfinding_policy))?;
        }
        Source::Control(c) => {
            put(r, "control_type", Val::Int(i64::from(c.control_type)))?;
            put(r, "control_trigger", Val::Int(i64::from(c.trigger)))?;
            put(r, "control_value", Val::Float(c.call_value))?;
            let action = if c.action.is_empty() { Str::Null } else { Str::Text(c.action.clone()) };
            put(r, "action_string", Val::String(action))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
