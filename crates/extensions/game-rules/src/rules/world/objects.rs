//! Objects in motion on the host (docs/formats/rules/rules-world-api.md,
//! "Objects"): `o.position` and `o.velocity`, `teleport`, `push`, and the
//! steps of a mover.
//!
//! A script's coordinates are 16.16 world units; the object datum's are
//! `f32` world units ([`to_fixed`], [`from_fixed`]). A read ([`read`]) is
//! of the root ancestor's body, as an attached object's own place is
//! parent-relative. A put ([`put`]) is the engine's `OBJECT_SET_TRANSFORM`
//! (`0xb7430`) with the object's own facing kept, which answers false for a
//! position outside the world: that is a refused call, recorded with the
//! tick's other refusals (`rules.state`).
//!
//! The VM holds the movers (`rules::vm::RulesExt::movers`) and tells the
//! game each tick's step through `Game::step_object`; the host makes it as
//! a put at the next tick boundary, like a `teleport`.
//!
//! A push ([`push`]) adds to the velocity the object's physics body has
//! (`OBJECT_ROOT_VELOCITY`) and gives it the sum through the engine's own
//! impulse (`0xb77d0`), as the vehicle solver's pull does: the setter alone
//! (`OBJECT_SET_VELOCITY`) changes the object's copy, which the body's next
//! pose overwrites.
//!
//! **Not built**, for the research the page names. Whether
//! `OBJECT_SET_TRANSFORM` marks the position flag for a host-moved object
//! (R2) and whether a host-made or host-moved object of each group has an
//! entity (R3) decide whether a client sees the move at all; the put
//! passes `notify` as the engine's own callers do, and the velocity a step
//! carries is not pushed (what marks the entity is part of R2). How a
//! client's own predicted biped takes a host-set position or velocity (R9)
//! is why a player's unit is not moved: the checker refuses `teleport`,
//! `move_to` and `push` of a player, and a push of a player's unit is a
//! refused call.

use ::rules::caps::id;
use ::rules::vm::{Arg, Call as VmCall};
use guest_layout::entry::{Cx, GuestCall};
use guest_layout::view::objects;
use guest_layout::{DatumHandle, GuestMemory, points};
use guest_layout::object::{Object, ObjectHeader, ObjectType, header::DELETE};

pub const GUEST_CALLS: &[u32] = &[
    points::OBJECT_SET_TRANSFORM.base,
    points::OBJECT_ROOT_VELOCITY.base,
    points::ITEM_DROP_RESET.base,
    IMPULSE,
];

/// The engine's impulse (`esi` object, `eax` angular or null; stack: linear;
/// `ret 4`): the object's velocity and its physics body's set, and the
/// object woken (`sim_objects::vehicle_leaves::impulse`).
const IMPULSE: u32 = 0x000b_77d0;

/// An item's flags in its body, and the bit of one at rest on a surface
/// (`sim_objects::item`), which holds it there until the drop reset clears it.
const ITEM_FLAGS: u32 = 0x12c;
const RESTING: u8 = 1 << 5;

/// How far up an attachment chain a read looks for the root.
const MAX_DEPTH: usize = 8;

// `to_fixed` lives beside the medal chain's inputs (`bounce_model::vm_input`).
pub use crate::bounce_model::vm_input::to_fixed;

/// The world coordinate of a 16.16 value.
pub fn from_fixed(v: i32) -> f32 {
    (f64::from(v) / 65536.0) as f32
}

/// The body of the root ancestor of the object `handle` names: the object's
/// own when it has no parent.
pub(super) fn root(m: &dyn GuestMemory, handle: DatumHandle) -> Option<(DatumHandle, objects::Body)> {
    let mut at = handle;
    for _ in 0..MAX_DEPTH {
        let (_, body) = objects::get(m, at).ok()??;
        match body.parent(m).ok()? {
            Some(parent) => at = parent,
            None => return Some((at, body)),
        }
    }
    None
}

/// `object_pos` and `object_vel`: one axis of the root ancestor's position
/// or velocity, as 16.16. An object that is `none`, gone or not readable
/// reads 0, and so does an axis past z.
pub fn read(m: &dyn GuestMemory, call: &VmCall) -> i32 {
    let (Some(Arg::Object(Some(object))), Some(Arg::Int(axis))) = (call.args.first(), call.args.get(1)) else {
        return 0;
    };
    let Some(axis) = usize::try_from(*axis).ok().filter(|&a| a < 3) else {
        return 0;
    };
    let Some((_, body)) = DatumHandle::from_raw(*object).and_then(|h| root(m, h)) else {
        return 0;
    };
    let at = if call.entry.id == id::OBJECT_VEL {
        body.addr.wrapping_add(Object::VELOCITY.offset)
    } else {
        body.addr.wrapping_add(Object::POSITION.offset)
    };
    m.vec3(at).map_or(0, |v| to_fixed(v[axis]))
}

/// Finds the unique live object of this type at a scenario placement.
pub fn placed_datum(m: &dyn GuestMemory, kind: u8, index: i16) -> Option<u32> {
    let array = objects::array(m).ok()??;
    let mut found = None;
    for row in array.live_iter(m, i32::from(u16::MAX) + 1).ok()? {
        let (handle, header) = row.ok()?;
        let h = ObjectHeader::at(header.addr);
        if h.kind(m).ok()? != kind || h.flags(m).ok()? & DELETE != 0 {
            continue;
        }
        let body = h.body(m).ok()?;
        if body != 0 && Object::at(body).placement_index(m).ok()? == index {
            if found.is_some() {
                return None;
            }
            found = Some(handle.raw());
        }
    }
    found
}

/// The placement a labelled thing's handle names (`super::super::census`),
/// by its block and index; none for a live object's datum, whose salt has
/// bit 15 set.
pub fn placement(object: u32) -> Option<(forge_doc::BlockKind, u32)> {
    if object & 0xc000_0000 != crate::rules::census::HANDLE {
        return None;
    }
    let block = (object & 0x3fff_ffff) >> 16;
    let def = map::scenario_layout::BLOCKS.iter().find(|d| d.kind as u32 == block)?;
    Some((def.kind, object & 0xffff))
}

/// The index of the trigger volume a labelled thing's handle names.
fn volume_index(object: u32) -> Option<u32> {
    (object & !0xffff == crate::rules::census::VOLUME_BASE).then_some(object & 0xffff)
}

/// The live object `object` names: a labelled placement's handle is the
/// object that was made from the placement, and anything else is itself.
/// None for a placement that is no object's, or whose object is gone, and
/// for a trigger volume.
pub fn live(m: &dyn GuestMemory, object: u32) -> Option<u32> {
    let Some((block, index)) = placement(object) else {
        return volume_index(object).is_none().then_some(object);
    };
    let kind = map::scenario_layout::block(block).object_type?;
    placed_datum(m, u8::try_from(kind).ok()?, i16::try_from(index).ok()?)
}

/// Where each labelled object of `table` the script declares is now, by its
/// handle: one walk of the object list, and none when there is none to find.
pub fn labelled_places(m: &dyn GuestMemory, table: &crate::rules::census::Table) -> Vec<(u32, [f32; 3])> {
    let mut wanted = std::collections::BTreeMap::new();
    for t in table.things().iter().filter(|t| t.label.is_some()) {
        if let Some(kind) = t.block.and_then(|b| map::scenario_layout::block(b).object_type)
            && let (Ok(kind), Ok(index)) = (u8::try_from(kind), i16::try_from(t.index))
        {
            wanted.insert((kind, index), t.handle());
        }
    }
    let mut out = Vec::new();
    if wanted.is_empty() {
        return out;
    }
    let Ok(Some(array)) = objects::array(m) else { return out };
    let Ok(rows) = array.live_iter(m, i32::from(u16::MAX) + 1) else { return out };
    for (handle, header) in rows.flatten() {
        let place = || {
            let h = ObjectHeader::at(header.addr);
            let body = h.body(m).ok().filter(|&b| b != 0 && h.flags(m).is_ok_and(|f| f & DELETE == 0))?;
            let thing = *wanted.get(&(h.kind(m).ok()?, Object::at(body).placement_index(m).ok()?))?;
            Some((thing, root(m, handle)?.1.position(m).ok()?))
        };
        out.extend(place().filter(|(_, at)| at.iter().all(|v| v.is_finite())));
    }
    out.sort_by_key(|(thing, _)| *thing);
    out
}

/// What a script holds for the live object `object`: its placement's
/// handle when `table` has it under a label the script declares, so that
/// `o is gate` holds, else its datum.
pub fn named(m: &dyn GuestMemory, table: &crate::rules::census::Table, object: u32) -> u32 {
    let handle = || {
        let (kind, body) = objects::get(m, DatumHandle::from_raw(object)?).ok()??;
        let index = u32::try_from(Object::at(body.addr).placement_index(m).ok()?).ok()?;
        let block = map::scenario_layout::BLOCKS.iter().find(|d| d.object_type == Some(i16::from(kind)))?;
        table.handle_of(block.kind, index)
    };
    handle().unwrap_or(object)
}

/// Where the object `object` names is: its root ancestor's position, or
/// for a labelled netgame flag of `table` (a placement's handle), the
/// flag's, and for a trigger volume its place (`super::zones::volume_place`).
/// None for `none`, an object that is gone and a place that is not finite.
pub fn position(m: &dyn GuestMemory, table: Option<&crate::rules::census::Table>, object: u32) -> Option<[f32; 3]> {
    let at = match table.and_then(|t| t.get(object)) {
        Some(t) if t.block == Some(forge_doc::BlockKind::NetgameFlags) => {
            engine::objectives::netgame_flags(m).ok()?.get(t.index as usize)?.0
        }
        Some(t) if t.block.is_none() => super::zones::volume_place(&super::zones::volume(m, t.index)?),
        _ => root(m, DatumHandle::from_raw(live(m, object)?)?)?.1.position(m).ok()?,
    };
    at.iter().all(|v| v.is_finite()).then_some(at)
}

/// The root object's position and datum to ignore in a sight trace.
pub fn sight_endpoint(m: &dyn GuestMemory, object: u32) -> Option<([f32; 3], u32)> {
    let (root, body) = root(m, DatumHandle::from_raw(object)?)?;
    let at = body.position(m).ok()?;
    at.iter().all(|v| v.is_finite()).then_some((at, root.raw()))
}

/// One object put at a place, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub object: u32,
    pub at: [f32; 3],
}

impl Place {
    /// A place from a script's 16.16 coordinates.
    pub fn of_fixed(object: u32, at: [i32; 3]) -> Place {
        Place {
            object,
            at: at.map(from_fixed),
        }
    }
}

/// The put a `teleport` call asks: `None` for a call through `none`, which
/// does nothing.
pub fn plan(call: &VmCall) -> Option<Place> {
    match call.args[..] {
        [Arg::Object(Some(object)), Arg::Fixed(x), Arg::Fixed(y), Arg::Fixed(z)] if call.entry.id == id::TELEPORT => {
            Some(Place::of_fixed(object, [x, y, z]))
        }
        _ => None,
    }
}

/// The way the thing `object` names faces, in radians from +x towards +y: a
/// flag's own facing, a trigger volume's forward or the live object's.
pub fn yaw(m: &dyn GuestMemory, object: u32) -> Option<f32> {
    if let Some(index) = volume_index(object) {
        let [[x, y, _], ..] = super::zones::volume(m, index)?.axes;
        return Some(y.atan2(x));
    }
    let yaw = match placement(object) {
        Some((forge_doc::BlockKind::NetgameFlags, index)) => {
            *engine::objectives::netgame_flag_facings(m).ok()?.get(index as usize)?
        }
        _ => {
            let ([x, y, _], _) = facing(m, live(m, object)?)?;
            y.atan2(x)
        }
    };
    yaw.is_finite().then_some(yaw)
}

/// The object's forward and up, which a put keeps.
fn facing(m: &dyn GuestMemory, object: u32) -> Option<([f32; 3], [f32; 3])> {
    let (_, body) = objects::get(m, DatumHandle::from_raw(object)?).ok()??;
    Some((body.forward(m).ok()?, body.up(m).ok()?))
}

/// Puts the object at the place with its facing kept. The engine answers
/// false for a position outside the world, which is the error.
pub async fn put(cx: &Cx, place: Place) -> anyhow::Result<()> {
    // A mover holds its object by the handle the script does, and the VM is
    // told of a refused put by it, so the object is found here.
    let found = cx.read(|m| {
        let object = live(m, place.object)?;
        Some((object, facing(m, object)?))
    });
    let Some((object, (forward, up))) = found else {
        anyhow::bail!("object {:#010x} is not in the world", place.object);
    };
    // The pose rides the stack under the call's own nine words, as the AI
    // control's teleports pass theirs (`h1_ai_control::actors`).
    let base = cx.entry().esp.wrapping_sub(36);
    let args = [object, base, base.wrapping_add(12), base.wrapping_add(24), 0, 1, 1, 0, 0]
        .into_iter()
        .chain([place.at, forward, up].into_iter().flatten().map(f32::to_bits));
    let result = cx
        .call(GuestCall::new(points::OBJECT_SET_TRANSFORM.base).args(args))
        .await
        .map_err(guest)?;
    anyhow::ensure!(
        result.eax as u8 != 0,
        "{:?} is outside the world, and the engine would not put object {:#010x} there",
        place.at,
        place.object
    );
    Ok(())
}

/// One object pushed: what is added to its velocity, in 16.16 world units
/// a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub object: u32,
    pub by: [i32; 3],
}

/// What a `push` call asks: `None` for a call through `none`, which does
/// nothing.
pub fn plan_push(call: &VmCall) -> Option<Push> {
    match call.args[..] {
        [Arg::Object(Some(object)), Arg::Fixed(x), Arg::Fixed(y), Arg::Fixed(z)] if call.entry.id == id::PUSH => {
            Some(Push { object, by: [x, y, z] })
        }
        _ => None,
    }
}

/// Whether the object can be pushed, and whether it is an item at rest,
/// which is let go first.
fn pushable(m: &dyn GuestMemory, object: u32) -> anyhow::Result<bool> {
    let live = DatumHandle::from_raw(object).and_then(|h| objects::get(m, h).ok()?);
    let Some((kind, body)) = live else {
        anyhow::bail!("object {object:#010x} is not in the world");
    };
    let item = match ObjectType::from_u8(kind) {
        Some(ObjectType::Weapon | ObjectType::Equipment | ObjectType::Garbage) => true,
        Some(
            ObjectType::Biped
            | ObjectType::Vehicle
            | ObjectType::Projectile
            | ObjectType::Crate
            | ObjectType::Creature,
        ) => false,
        Some(still) => anyhow::bail!("object {object:#010x} is a {still:?}, which a velocity does not move"),
        None => anyhow::bail!("object {object:#010x} is of no known type ({kind})"),
    };
    anyhow::ensure!(
        body.parent(m).map_err(guest)?.is_none(),
        "object {object:#010x} is carried by or attached to another, which would have to be pushed"
    );
    if let Some(player) = super::zones::player_of(m, object) {
        anyhow::bail!(
            "object {object:#010x} is player {player}'s unit, and how their own machine takes a velocity the host sets is not researched (R9)"
        );
    }
    Ok(item && m.u8(body.addr.wrapping_add(ITEM_FLAGS)).map_err(guest)? & RESTING != 0)
}

/// Adds the push to the object's velocity. One past the bound, or of an
/// object a velocity does not move, is the error.
pub async fn push(cx: &Cx, push: Push) -> anyhow::Result<()> {
    let Push { object, by } = push;
    let resting = cx.read(|m| pushable(m, object))?;
    ::rules::caps::pushed([0; 3], by).map_err(anyhow::Error::msg)?;
    // The three words under the entry's stack hold the vector: the callee
    // writes the velocity there, and the sum rides there under the
    // impulse's one word.
    let vector = cx.entry().esp.wrapping_sub(12);
    cx.call(GuestCall::new(points::OBJECT_ROOT_VELOCITY.base).eax(object).ecx(vector).args([0]).reserve(12))
        .await
        .map_err(guest)?;
    let now = cx.read(|m| m.vec3(vector)).map_err(guest)?;
    let velocity = ::rules::caps::pushed(now.map(to_fixed), by).map_err(anyhow::Error::msg)?;
    if resting {
        cx.call(GuestCall::new(points::ITEM_DROP_RESET.base).ecx(object)).await.map_err(guest)?;
    }
    let [x, y, z] = velocity.map(|v| from_fixed(v).to_bits());
    cx.call(GuestCall::new(IMPULSE).esi(object).eax(0).args([vector, x, y, z])).await.map_err(guest)?;
    Ok(())
}

fn guest(e: impl Into<guest_layout::entry::EntryError>) -> anyhow::Error {
    anyhow::anyhow!("{}", e.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::rules::caps::ENTRIES;
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;
    use guest_layout::view::objects::Header;

    const OBJECTS: u32 = 0x1007_0000;
    const BODIES: u32 = 0x1008_0000;

    fn call(entry: u16, args: Vec<Arg>) -> VmCall {
        VmCall {
            entry: &ENTRIES[entry as usize],
            args,
        }
    }

    /// Two objects: the second attached to the first. Returns the memory
    /// and their datums.
    fn world() -> (FakeGuest, [u32; 2]) {
        let mut m = FakeGuest::new();
        m.put_u32(points::OBJECTS.base, OBJECTS);
        let array = fake::datums::<Header>(&mut m, OBJECTS, 4);
        let mut out = [0; 2];
        for (i, slot) in out.iter_mut().enumerate() {
            let (handle, header) = fake::push(&mut m, &array);
            let at = BODIES + i as u32 * 0x400;
            m.map(at, 0x400);
            header.set_body(&mut m, at).unwrap();
            *slot = handle.raw();
        }
        let body = |i: u32| objects::Body::at(BODIES + i * 0x400);
        for i in 0..2 {
            body(i).set_parent(&mut m, None).unwrap();
        }
        body(0).set_position(&mut m, [1.5, -2.0, 3.0]).unwrap();
        body(0).set_forward(&mut m, [0.0, 1.0, 0.0]).unwrap();
        body(0).set_up(&mut m, [0.0, 0.0, 1.0]).unwrap();
        m.put_f32(BODIES + Object::VELOCITY.offset, 4.0)
            .put_f32(BODIES + Object::VELOCITY.offset + 4, 0.0)
            .put_f32(BODIES + Object::VELOCITY.offset + 8, -0.5);
        body(1).set_position(&mut m, [100.0, 100.0, 100.0]).unwrap();
        (m, out)
    }

    #[test]
    fn coordinates_convert_to_16_16_and_back_without_drift() {
        assert_eq!(to_fixed(1.5), 98_304);
        assert_eq!(to_fixed(-2.0), -131_072);
        assert_eq!(to_fixed(f32::NAN), 0);
        assert_eq!(to_fixed(f32::INFINITY), 0);
        assert_eq!(to_fixed(1.0e9), i32::MAX);
        assert_eq!(from_fixed(98_304), 1.5);
        // An f32 holds every whole number to 2^24 exactly.
        for v in [0, 1, -1, 65_536, -98_304, 1 << 24, -(1 << 24)] {
            assert_eq!(to_fixed(from_fixed(v)), v, "{v}");
        }
    }

    #[test]
    fn a_read_gives_one_axis_of_the_position_or_velocity() {
        let (m, [a, _]) = world();
        let pos = |axis| read(&m, &call(id::OBJECT_POS, vec![Arg::Object(Some(a)), Arg::Int(axis)]));
        let vel = |axis| read(&m, &call(id::OBJECT_VEL, vec![Arg::Object(Some(a)), Arg::Int(axis)]));
        assert_eq!([pos(0), pos(1), pos(2)], [98_304, -131_072, 196_608]);
        assert_eq!([vel(0), vel(1), vel(2)], [262_144, 0, -32_768]);
        assert_eq!((pos(3), pos(-1)), (0, 0), "an axis past z reads 0");
        assert_eq!(read(&m, &call(id::OBJECT_POS, vec![Arg::Object(None), Arg::Int(0)])), 0);
        assert_eq!(read(&m, &call(id::OBJECT_POS, vec![Arg::Object(Some(0x8000_0777)), Arg::Int(0)])), 0);
    }

    #[test]
    fn a_child_reads_its_root_ancestors_place() {
        let (mut m, [a, b]) = world();
        let child = objects::Body::at(BODIES + 0x400);
        child.set_parent(&mut m, DatumHandle::from_raw(a)).unwrap();
        let x = read(&m, &call(id::OBJECT_POS, vec![Arg::Object(Some(b)), Arg::Int(0)]));
        assert_eq!(x, 98_304, "the parent's x, not the child's own 100");
    }

    #[test]
    fn a_teleport_call_plans_a_put_in_world_units_and_none_plans_nothing() {
        let c = call(
            id::TELEPORT,
            vec![Arg::Object(Some(7)), Arg::Fixed(98_304), Arg::Fixed(-131_072), Arg::Fixed(0)],
        );
        assert_eq!(plan(&c), Some(Place { object: 7, at: [1.5, -2.0, 0.0] }));
        let none = call(
            id::TELEPORT,
            vec![Arg::Object(None), Arg::Fixed(0), Arg::Fixed(0), Arg::Fixed(0)],
        );
        assert_eq!(plan(&none), None);
        assert_eq!(plan(&call(id::STOP, vec![Arg::Object(Some(7))])), None);
    }

    /// One push of an object of `kind` at the velocity `now`, with whether
    /// it is an item at rest. What came of it and the calls made.
    fn pushed(kind: ObjectType, resting: bool, now: [f32; 3], by: [i32; 3]) -> (bool, Vec<GuestCall>) {
        use guest_layout::entry::{EntryFuture, Regs, Ret, testing};
        const STACK: u32 = 0x800100;
        let (mut m, [a, _]) = world();
        let array = objects::array(&m).unwrap().unwrap();
        let header = array.get(&m, DatumHandle::from_raw(a).unwrap()).unwrap().unwrap();
        header.set_kind(&mut m, kind as u8).unwrap();
        m.put(BODIES + ITEM_FLAGS, &[if resting { RESTING } else { 0 }]);
        m.map(STACK - 0x40, 0x80);
        let run = testing::run(
            &move |cx| -> EntryFuture {
                Box::pin(async move {
                    let r = push(&cx, Push { object: a, by }).await;
                    Ok(Ret::new(u32::from(r.is_ok()), 0))
                })
            },
            m,
            Regs { esp: STACK, ..Default::default() },
            move |call, m| {
                if call.target == points::OBJECT_ROOT_VELOCITY.base {
                    assert_eq!((call.eax, call.ecx, &call.args[..]), (Some(a), Some(STACK - 12), &[0][..]));
                    for (k, v) in now.into_iter().enumerate() {
                        m.set_u32(STACK - 12 + 4 * k as u32, v.to_bits()).unwrap();
                    }
                }
                Regs::default()
            },
        );
        (run.result == Ok(Ret::new(1, 0)), run.calls)
    }

    #[test]
    fn a_push_adds_to_the_bodys_velocity_through_the_engines_impulse() {
        let by = [0, 0, 10 << 16];
        let (ok, calls) = pushed(ObjectType::Crate, false, [1.5, 0.0, -2.0], by);
        assert!(ok);
        assert_eq!(calls.len(), 2, "the velocity read, then the impulse");
        let impulse = &calls[1];
        assert_eq!((impulse.target, impulse.eax), (IMPULSE, Some(0)), "no spin is given");
        assert_eq!(impulse.esi, calls[0].eax);
        // The pointer names the words the vector rides in.
        assert_eq!(impulse.args[0], 0x800100 - 12);
        let v: Vec<_> = impulse.args[1..].iter().map(|&b| f32::from_bits(b)).collect();
        assert_eq!(v, [1.5, 0.0, 8.0]);
        // An item at rest is let go first; one in the air is not.
        let targets = |resting| pushed(ObjectType::Weapon, resting, [0.0; 3], by).1.iter().map(|c| c.target).collect::<Vec<_>>();
        let read = points::OBJECT_ROOT_VELOCITY.base;
        assert_eq!(targets(true), [read, points::ITEM_DROP_RESET.base, IMPULSE]);
        assert_eq!(targets(false), [read, IMPULSE]);
    }

    #[test]
    fn a_push_past_the_bound_or_of_a_thing_that_never_moves_makes_no_call() {
        let (ok, calls) = pushed(ObjectType::Crate, false, [0.0; 3], [51 << 16, 0, 0]);
        assert!(!ok && calls.is_empty());
        for kind in [ObjectType::Machine, ObjectType::Scenery, ObjectType::Control] {
            let (ok, calls) = pushed(kind, false, [0.0; 3], [0, 0, 1 << 16]);
            assert!(!ok && calls.is_empty(), "{kind:?}");
        }
        // Something carried or attached is refused by its parent.
        let (mut m, [a, b]) = world();
        for body in [BODIES, BODIES + 0x400] {
            m.put(body + ITEM_FLAGS, &[0]);
        }
        assert!(pushable(&m, a).is_ok());
        objects::Body::at(BODIES + 0x400).set_parent(&mut m, DatumHandle::from_raw(a)).unwrap();
        assert!(pushable(&m, b).unwrap_err().to_string().contains("attached"));
        assert!(pushable(&m, 0x8000_0777).is_err(), "an object that is gone");
    }

    #[test]
    fn a_push_call_plans_its_vector_and_none_plans_nothing() {
        let args = |o| vec![Arg::Object(o), Arg::Fixed(1), Arg::Fixed(2), Arg::Fixed(3)];
        assert_eq!(plan_push(&call(id::PUSH, args(Some(7)))), Some(Push { object: 7, by: [1, 2, 3] }));
        assert_eq!(plan_push(&call(id::PUSH, args(None))), None);
        assert_eq!(plan(&call(id::PUSH, args(Some(7)))), None, "no put");
    }

    #[test]
    fn a_put_keeps_the_objects_facing_and_an_outside_position_is_refused() {
        use guest_layout::entry::{EntryFuture, Regs, Ret, testing};
        const STACK: u32 = 0x800100;
        let outcome = |eax: u32| {
            let (m, [a, _]) = world();
            testing::run(
                &move |cx| -> EntryFuture {
                    Box::pin(async move {
                        let r = put(&cx, Place { object: a, at: [5.0, 6.0, 7.0] }).await;
                        Ok(Ret::new(u32::from(r.is_ok()), 0))
                    })
                },
                m,
                Regs { esp: STACK, ..Default::default() },
                move |call, _| {
                    assert_eq!(call.target, points::OBJECT_SET_TRANSFORM.base);
                    let pose = STACK - 36;
                    assert_eq!(call.args[..9], [a, pose, pose + 12, pose + 24, 0, 1, 1, 0, 0]);
                    let floats: Vec<_> = call.args[9..].iter().map(|&bits| f32::from_bits(bits)).collect();
                    assert_eq!(floats, [5.0, 6.0, 7.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
                    Regs { eax, ..Default::default() }
                },
            )
        };
        assert_eq!(outcome(1).result, Ok(Ret::new(1, 0)));
        assert_eq!(outcome(0).result, Ok(Ret::new(0, 0)), "al 0: outside the world");
    }
}
