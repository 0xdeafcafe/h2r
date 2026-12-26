//! `damage(o, part)` on the host (docs/formats/rules/rules-world-api.md,
//! "Advanced data"): a part of a full body taken from an object's health,
//! the shield left as it is.
//!
//! The health is the body's own word, marked for the clients as the
//! engine's damage step marks it ([`ENTITY_DIRTY`], bit `0x40`:
//! `sim_objects::damage::body`), so every machine in the match has it. At
//! nothing left the object goes the way the engine's own `unit_kill` sends a
//! unit: its kill bit is set and it is woken, and its next damage update
//! ends it, which the clients are sent as any other death. Any other object
//! has the pending kill bit the same update depletes it by. Nobody is
//! credited.

use ::rules::caps::{self, id};
use ::rules::vm::{Arg, Call as VmCall};
use guest_layout::entry::{Cx, GuestCall};
use guest_layout::object::{DEPLETED, Object, ObjectType};
use guest_layout::view::objects;
use guest_layout::{DatumHandle, GuestMemory, MemFault, points};

use super::objects::{from_fixed, to_fixed};

pub const GUEST_CALLS: &[u32] = &[points::OBJECT_WAKE.base, ENTITY_DIRTY];

/// Marks fields of an object's entity for the clients (stack: the entity,
/// the fields; `ret 8`).
const ENTITY_DIRTY: u32 = 0x000b_58c0;
/// The field: the body's health.
const HEALTH_FIELD: u32 = 0x40;
const NO_ENTITY: u32 = u32::MAX;

/// What the next damage update does to a body whose bit is set
/// (`sim_objects::damage_update::flags`): a unit is hurt to death as
/// `unit_kill` (`0x2a3320`) has it, anything else is depleted.
const KILL_UNIT: u16 = 0x20;
const KILL_OBJECT: u16 = 0x2000;
/// The bit `object_cannot_take_damage` sets.
const CANNOT_BE_HURT: u16 = 0x80;

/// One object hurt: how much of a full body, 16.16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blow {
    pub object: u32,
    pub part: i32,
}

/// What a `damage` call asks: `None` for a call through `none`, or a part of
/// nothing or less, which do nothing.
pub fn plan(call: &VmCall) -> Option<Blow> {
    match call.args[..] {
        [Arg::Object(Some(object)), Arg::Fixed(part)] if call.entry.id == id::DAMAGE && part > 0 => {
            Some(Blow { object, part })
        }
        _ => None,
    }
}

/// What a blow leaves: the body's words to write.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Left {
    body: u32,
    health: f32,
    flags: u16,
    entity: u32,
}

impl Left {
    fn dead(&self) -> bool {
        self.health <= 0.0
    }

    /// A dead body keeps the health it had, as `unit_kill` leaves it: the
    /// engine's own damage takes the last of it.
    fn write(&self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        if self.dead() {
            m.set_u16(self.body.wrapping_add(Object::DAMAGE_FLAGS.offset), self.flags)
        } else {
            m.set_f32(self.body.wrapping_add(Object::HEALTH.offset), self.health)
        }
    }
}

/// Works the blow out. `None` for an object already dead; an object that is
/// gone or cannot be hurt is the error.
fn left(m: &dyn GuestMemory, blow: Blow) -> anyhow::Result<Option<Left>> {
    let Blow { object, part } = blow;
    let live = DatumHandle::from_raw(object).and_then(|h| objects::get(m, h).ok()?);
    let Some((kind, body)) = live else {
        anyhow::bail!("object {object:#010x} is not in the world");
    };
    let (health, flags) = (body.health(m).map_err(guest)?, body.damage_flags(m).map_err(guest)?);
    if flags & DEPLETED != 0 {
        return Ok(None);
    }
    let whole = m.f32(body.addr.wrapping_add(Object::MAX_HEALTH.offset)).map_err(guest)?;
    anyhow::ensure!(
        whole > 0.0 && health.is_finite() && flags & CANNOT_BE_HURT == 0,
        "object {object:#010x} cannot be hurt"
    );
    let after = caps::hurt(to_fixed(health), part);
    let kill = match ObjectType::from_u8(kind) {
        Some(ObjectType::Biped | ObjectType::Vehicle) => KILL_UNIT,
        _ => KILL_OBJECT,
    };
    Ok(Some(Left {
        body: body.addr,
        health: from_fixed(after),
        flags: if after == 0 { flags | kill } else { flags },
        entity: m.u32(body.addr.wrapping_add(Object::ENTITY.offset)).map_err(guest)?,
    }))
}

/// Hurts the object. Made at the tick boundary, on the authority.
pub async fn hurt(cx: &Cx, blow: Blow) -> anyhow::Result<()> {
    let Some(left) = cx.read(|m| left(m, blow))? else {
        return Ok(());
    };
    cx.write(|m| left.write(m)).map_err(guest)?;
    if left.dead() {
        cx.call(GuestCall::new(points::OBJECT_WAKE.base).eax(blow.object)).await.map_err(guest)?;
    } else if left.entity != NO_ENTITY {
        cx.call(GuestCall::new(ENTITY_DIRTY).args([left.entity, HEALTH_FIELD])).await.map_err(guest)?;
    }
    Ok(())
}

fn guest(e: impl Into<guest_layout::entry::EntryError>) -> anyhow::Error {
    anyhow::anyhow!("{}", e.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::rules::caps::ENTRIES;
    use ::rules::ty::fixed::ONE;
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;
    use guest_layout::view::objects::Header;

    const OBJECTS: u32 = 0x1007_0000;
    const BODY: u32 = 0x1008_0000;

    /// One object of `kind` at full health, attached to an entity. Returns
    /// the memory and its datum.
    fn world(kind: ObjectType) -> (FakeGuest, u32) {
        let mut m = FakeGuest::new();
        m.put_u32(points::OBJECTS.base, OBJECTS);
        let array = fake::datums::<Header>(&mut m, OBJECTS, 4);
        let (handle, header) = fake::push(&mut m, &array);
        m.map(BODY, 0x400);
        header.set_body(&mut m, BODY).unwrap();
        header.set_kind(&mut m, kind as u8).unwrap();
        m.put_f32(BODY + Object::MAX_HEALTH.offset, 45.0)
            .put_f32(BODY + Object::HEALTH.offset, 1.0)
            .put_f32(BODY + Object::SHIELD.offset, 1.0)
            .put_u32(BODY + Object::ENTITY.offset, 0x0001_0007);
        (m, handle.raw())
    }

    fn strike(m: &mut FakeGuest, object: u32, part: i32) -> Option<Left> {
        let left = left(m, Blow { object, part }).unwrap();
        if let Some(left) = left {
            left.write(m).unwrap();
        }
        left
    }

    fn health(m: &FakeGuest) -> f32 {
        m.f32(BODY + Object::HEALTH.offset).unwrap()
    }

    #[test]
    fn a_call_asks_for_a_part_of_something() {
        let call = |object, part| VmCall {
            entry: &ENTRIES[usize::from(id::DAMAGE)],
            args: vec![Arg::Object(object), Arg::Fixed(part)],
        };
        assert_eq!(plan(&call(Some(7), ONE / 2)), Some(Blow { object: 7, part: ONE / 2 }));
        assert_eq!(plan(&call(None, ONE)), None);
        assert_eq!(plan(&call(Some(7), 0)), None);
        assert_eq!(plan(&call(Some(7), -ONE)), None, "it heals nobody");
    }

    /// The health falls by a part of a full body and the shield stays; what
    /// is left names the entity the clients are sent it by.
    #[test]
    fn a_blow_takes_a_part_of_the_health_and_leaves_the_shield() {
        let (mut m, unit) = world(ObjectType::Biped);
        let left = strike(&mut m, unit, ONE / 4).unwrap();
        assert_eq!((left.dead(), left.entity), (false, 0x0001_0007));
        assert_eq!(health(&m), 0.75);
        strike(&mut m, unit, ONE / 4);
        assert_eq!(health(&m), 0.5);
        assert_eq!(m.f32(BODY + Object::SHIELD.offset).unwrap(), 1.0);
        assert_eq!(m.u16(BODY + Object::DAMAGE_FLAGS.offset).unwrap(), 0);
    }

    /// The last of the health is the engine's to take, by the bit its own
    /// kill sets for that kind of object.
    #[test]
    fn a_body_with_nothing_left_is_marked_for_the_engine_to_end() {
        for (kind, bit) in [
            (ObjectType::Biped, KILL_UNIT),
            (ObjectType::Vehicle, KILL_UNIT),
            (ObjectType::Crate, KILL_OBJECT),
            (ObjectType::Machine, KILL_OBJECT),
        ] {
            let (mut m, object) = world(kind);
            assert!(strike(&mut m, object, ONE).unwrap().dead(), "{kind:?}");
            assert_eq!(m.u16(BODY + Object::DAMAGE_FLAGS.offset).unwrap(), bit, "{kind:?}");
            assert_eq!(health(&m), 1.0, "{kind:?}");
        }
    }

    #[test]
    fn a_dead_gone_or_unhurtable_object_is_left_alone() {
        let (mut m, object) = world(ObjectType::Crate);
        assert!(left(&m, Blow { object: 0x8000_0777, part: ONE }).is_err(), "gone");
        m.put_u16(BODY + Object::DAMAGE_FLAGS.offset, CANNOT_BE_HURT);
        assert!(left(&m, Blow { object, part: ONE }).is_err(), "cannot take damage");
        m.put_u16(BODY + Object::DAMAGE_FLAGS.offset, DEPLETED);
        assert_eq!(left(&m, Blow { object, part: ONE }).unwrap(), None, "dead already");
        m.put_u16(BODY + Object::DAMAGE_FLAGS.offset, 0).put_f32(BODY + Object::MAX_HEALTH.offset, 0.0);
        assert!(left(&m, Blow { object, part: ONE }).is_err(), "it has no health");
    }
}
