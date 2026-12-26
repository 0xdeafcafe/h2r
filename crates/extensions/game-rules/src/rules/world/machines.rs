//! `set_open`, `set_locked` and `set_position` of the map's own doors and
//! lifts on the host (docs/formats/rules/rules-world-api.md, "Objects").
//!
//! A machine moves to the value of its position group, and a script sets
//! that value through the engine's own `DEVICE_GROUP_SET` (`0x1071e0`), the
//! call a switch of the map makes. The engine wakes the machines of the
//! group and marks each one's entity for the clients, so every player sees
//! it go, and one who joins is sent where it stands.
//!
//! | A script's | Is |
//! |---|---|
//! | open, close, part of the way | the group's value, 0 to 1; the power group's, when the machine is off and has to move |
//! | stays open | the door word's bit 1, which stops the door's own timer |
//! | locked | the group's flags, "changes once" and "has changed": the engine then refuses every change, a switch's and an automatic door's alike, and no switch on it can be used |
//!
//! Only the authority runs switches and automatic doors, so the door word and
//! the group's flags are this machine's alone. The engine puts the values
//! back as each round begins and leaves these two, which [`free`] puts back
//! as the map has them, read from its placements.

use ::rules::caps::id;
use ::rules::ir::{Ir, Op};
use ::rules::ty::fixed;
use ::rules::vm::{Machine, Travel};
use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, GuestCall};
use guest_layout::object::{Object, ObjectType};
use guest_layout::view::objects::{self, Body};
use guest_layout::{DatumHandle, GuestMemory, MemFault, points};
use map::scenario_layout::{self, BlockKind};
use sim_bridge::sim_device::DEVICE_GROUPS;

use super::super::runtime::Call;
use super::objects::{from_fixed, to_fixed};

pub const GUEST_CALLS: &[u32] = &[points::DEVICE_GROUP_SET.base];

/// In a machine's body: its power group, its position group, both datums,
/// and the door word.
const POWER_GROUP: u32 = 0x130;
const POSITION_GROUP: u32 = 0x13c;
const DOOR: u32 = 0x1cc;
/// The door word's bit: the door does not close by itself.
const STAYS: u32 = 1 << 1;

/// In a group's record: its flags and its value.
const GROUP_FLAGS: u32 = 2;
const GROUP_VALUE: u32 = 4;
/// It changes once a round; it has changed; a device made it for itself.
const ONCE: u16 = 1 << 0;
const CHANGED: u16 = 1 << 1;
const PRIVATE: u16 = 1 << 2;

/// The scenario's device groups (count, address), their stride, and the
/// flags of one, whose bit 0 is [`ONCE`].
const GROUP_BLOCK: u32 = 0xa0;
const GROUP_STRIDE: u32 = 0x28;
const GROUP_BLOCK_FLAGS: u32 = 0x24;
/// In a machine's placement: the device flags, whose bit 2 makes its own
/// group [`ONCE`], and the machine flags, whose bit 5 is [`STAYS`].
const DEVICE_FLAGS: u32 = 0x38;
const DEVICE_ONCE: u32 = 1 << 2;
const MACHINE_FLAGS: u32 = 0x3c;
const MACHINE_STAYS: u32 = 1 << 5;

/// Whether the script works the map's machines, and whether it locks them.
pub fn works(ir: &Ir) -> bool {
    calls(ir, &[id::SET_OPEN, id::SET_LOCKED, id::SET_POSITION])
}

pub fn locks(ir: &Ir) -> bool {
    calls(ir, &[id::SET_LOCKED])
}

fn calls(ir: &Ir, entries: &[u16]) -> bool {
    let made = |op: &Op| matches!(op, Op::Call { entry, .. } if entries.contains(entry));
    ir.handlers.iter().any(|h| h.code.iter().any(made))
}

/// A live machine that has a position group.
struct Found {
    body: Body,
    /// The group's datum and record.
    group: (u32, u32),
    /// The same for its power, when it has one.
    power: Option<(u32, u32)>,
}

/// The record of the group `datum` names.
fn group(m: &dyn GuestMemory, datum: u32) -> Result<Option<(u32, u32)>, MemFault> {
    let Some(handle) = DatumHandle::from_raw(datum) else { return Ok(None) };
    let array = m.u32(DEVICE_GROUPS)?;
    if array == 0 {
        return Ok(None);
    }
    let at = DatumArray::at(array).get_absolute(m, i32::from(handle.index()))?;
    Ok(at.map(|at| (datum, at)))
}

fn found(m: &dyn GuestMemory, kind: u8, body: Body) -> Result<Option<Found>, MemFault> {
    if ObjectType::from_u8(kind) != Some(ObjectType::Machine) {
        return Ok(None);
    }
    let of = |field: u32| m.u32(body.addr.wrapping_add(field)).and_then(|datum| group(m, datum));
    let power = of(POWER_GROUP)?;
    Ok(of(POSITION_GROUP)?.map(|group| Found { body, group, power }))
}

fn machine(m: &dyn GuestMemory, object: u32) -> Option<Found> {
    let (kind, body) = objects::get(m, DatumHandle::from_raw(object)?).ok()??;
    found(m, kind, body).ok()?
}

impl Found {
    fn flags(&self, m: &dyn GuestMemory) -> Result<u16, MemFault> {
        m.u16(self.group.1.wrapping_add(GROUP_FLAGS))
    }

    fn door(&self, m: &dyn GuestMemory) -> Result<u32, MemFault> {
        m.u32(self.body.addr.wrapping_add(DOOR))
    }

    fn travel(&self, m: &dyn GuestMemory) -> Result<Travel, MemFault> {
        Ok(Travel {
            to: to_fixed(m.f32(self.group.1.wrapping_add(GROUP_VALUE))?),
            stays: self.door(m)? & STAYS != 0,
            locked: self.flags(m)? & (ONCE | CHANGED) == ONCE | CHANGED,
        })
    }

    /// Whether the map lets its group change once only, and whether the map
    /// has it stay open.
    fn own(&self, m: &dyn GuestMemory) -> Result<(bool, bool), MemFault> {
        let index = Object::at(self.body.addr).placement_index(m)?;
        let machines = scenario_layout::block(BlockKind::Machines);
        let placed = element(m, (machines.offset, machines.stride), u32::try_from(index).ok())?;
        let bit = |field: u32, bit: u32| -> Result<bool, MemFault> {
            placed.map_or(Ok(false), |p| Ok(m.u32(p.wrapping_add(field))? & bit != 0))
        };
        let once = if self.flags(m)? & PRIVATE != 0 {
            bit(DEVICE_FLAGS, DEVICE_ONCE)?
        } else {
            match element(m, (GROUP_BLOCK, GROUP_STRIDE), Some(self.group.0 & 0xffff))? {
                Some(row) => m.u32(row.wrapping_add(GROUP_BLOCK_FLAGS))? & 1 != 0,
                None => false,
            }
        };
        Ok((once, bit(MACHINE_FLAGS, MACHINE_STAYS)?))
    }

    fn set_stays(&self, m: &mut dyn GuestMemory, stays: bool) -> Result<(), MemFault> {
        let word = self.door(m)?;
        let next = if stays { word | STAYS } else { word & !STAYS };
        if next != word {
            m.set_u32(self.body.addr.wrapping_add(DOOR), next)?;
        }
        Ok(())
    }

    /// Locks the group, or gives it the map's own rule back, unused.
    fn set_locked(&self, m: &mut dyn GuestMemory, locked: bool, once: bool) -> Result<(), MemFault> {
        let kept = self.flags(m)? & !(ONCE | CHANGED);
        let set = match (locked, once) {
            (true, _) => ONCE | CHANGED,
            (false, true) => ONCE,
            (false, false) => 0,
        };
        m.set_u16(self.group.1.wrapping_add(GROUP_FLAGS), kept | set)
    }
}

/// Element `index` of the loaded scenario's block at `offset`.
fn element(m: &dyn GuestMemory, (offset, stride): (u32, u32), index: Option<u32>) -> Result<Option<u32>, MemFault> {
    let scenario = m.u32(points::SCENARIO.base)?;
    let Some(index) = index.filter(|_| scenario != 0) else { return Ok(None) };
    let count = m.u32(scenario.wrapping_add(offset))?;
    let first = m.u32(scenario.wrapping_add(offset + 4))?;
    Ok((index < count).then(|| first.wrapping_add(index.wrapping_mul(stride))))
}

/// How `object` stands once the calls that wait for it are made, and the
/// map's own word on whether it stays: `None` for one that is no machine.
/// `waiting` are the calls of this moment, in order.
pub fn stands(m: &dyn GuestMemory, object: u32, waiting: &[Call]) -> Option<(Travel, bool)> {
    let machine = machine(m, object)?;
    let (_, own) = machine.own(m).ok()?;
    let now = machine.travel(m).ok()?;
    let then = waiting.iter().fold(now, |t, call| match *call {
        Call::Machine(o, ask) if o == object => t.after(ask, own),
        Call::FreeMachines { doors } => Travel { stays: if doors { own } else { t.stays }, locked: false, ..t },
        _ => t,
    });
    Some((then, own))
}

/// Works a machine. Made at the tick boundary, on the authority.
pub async fn work(cx: &Cx, object: u32, ask: Machine) -> anyhow::Result<()> {
    let read = |m: &dyn GuestMemory| -> Option<(Found, Travel, Travel, bool, bool)> {
        let machine = machine(m, object)?;
        let (once, own) = machine.own(m).ok()?;
        let now = machine.travel(m).ok()?;
        let off = match machine.power {
            Some((_, at)) => m.f32(at.wrapping_add(GROUP_VALUE)).ok()? <= 0.0,
            None => false,
        };
        Some((machine, now, now.after(ask, own), once, off))
    };
    let Some((machine, now, next, once, off)) = cx.read(read) else {
        anyhow::bail!("object {object:#010x} is no door or lift of the map");
    };
    if next.to != now.to {
        if let Some((power, _)) = machine.power.filter(|_| off) {
            set(cx, power, fixed::ONE).await?;
        }
        anyhow::ensure!(
            set(cx, machine.group.0, next.to).await?,
            "object {object:#010x} would not go: its device group refused"
        );
    }
    cx.write(|m| -> Result<(), MemFault> {
        if next.stays != now.stays {
            machine.set_stays(m, next.stays)?;
        }
        if next.locked != now.locked {
            machine.set_locked(m, next.locked, once)?;
        }
        Ok(())
    })
    .map_err(guest)
}

/// Sets a group's value; whether the engine took it.
async fn set(cx: &Cx, group: u32, value: i32) -> anyhow::Result<bool> {
    let call = GuestCall::new(points::DEVICE_GROUP_SET.base).args([group, from_fixed(value).to_bits()]);
    Ok(cx.call(call).await.map_err(guest)?.eax & 0xff != 0)
}

/// [`free`], made at the tick boundary.
pub fn release(cx: &Cx, doors: bool) -> anyhow::Result<()> {
    cx.write(|m| free(m, doors)).map_err(guest)
}

/// Takes every lock off, and with `doors` lets the automatic doors close by
/// themselves again: each as the map has it.
pub fn free(m: &mut dyn GuestMemory, doors: bool) -> Result<(), MemFault> {
    let mut machines = Vec::new();
    if let Some(array) = objects::array(m)? {
        for row in array.live_iter_all(m)? {
            let (_, header) = row?;
            let body = header.body(m)?;
            if body == 0 {
                continue;
            }
            if let Some(machine) = found(m, header.kind(m)?, Body::at(body))? {
                let own = machine.own(m)?;
                machines.push((machine, own));
            }
        }
    }
    for (machine, (once, stays)) in machines {
        // Not by whether it is locked: the round's reset has already said the
        // group has not changed. One the map itself lets change once is left.
        if machine.flags(m)? & ONCE != 0 && !once {
            machine.set_locked(m, false, once)?;
        }
        if doors {
            machine.set_stays(m, stays)?;
        }
    }
    Ok(())
}

fn guest(e: impl Into<guest_layout::entry::EntryError>) -> anyhow::Error {
    anyhow::anyhow!("{}", e.into())
}
