//! The water phase: vehicles, bipeds and crates on a level with registered
//! bodies of water float on its waves, whatever game their definition is
//! from (docs/engine/native-render/water.md, "Waves as simulation state";
//! the values are `sim_objects::object_floats`).
//!
//! It runs once at the end of the tick, after the phases and before the
//! node matrices ([`crate::tick`]): the object table goes to the arena, each
//! eligible object's root velocity is read (`ba1d0`), the buoyancy step
//! ([`sim_objects::buoyancy::step_in`], at the game tick) gives the motion
//! after the tick, and a changed motion is written back as an impulse
//! (`b77d0`, as a vehicle behaviour's is); the table is then read back.
//!
//! Eligible: an object of header type biped, vehicle or crate
//! ([`ObjectKind::of_header`]), or an item, scenery or machine whose
//! definition's source lists it ([`FloaterSource::kinds`], Halo 1's and Halo 3's), with a physics body and no parent (a rider
//! or a carried crate moves with what holds it). With no body of water
//! registered the phase returns before it touches the table, so a level
//! without waves is bit-identical.

use std::sync::Mutex;

use guest_layout::entry::{Cx, EntryError};
use sim_core::water::Bodies;
use sim_objects::{ObjectCore, ObjectTable};
use sim_objects::defs::GuestTags;
use sim_objects::object_floats::{self, Definition, FloaterSources, ObjectKind};
use sim_objects::vehicle::VehicleHost;
use sim_objects::vehicle_behaviour::Motion;
use sim_objects::vehicle_leaves::{self, ImpulseHost, VecRef};

use super::{GRAVITY, K_WAKE, NONE, VECTOR, VehicleCalls};
use crate::object_writes::ObjectReads;

/// The objects the phase works on: handle and kind.
fn candidates(objects: &Mutex<ObjectTable>, sources: &FloaterSources) -> Vec<(u32, ObjectKind)> {
    sim_objects::store::lock_objects(objects)
        .iter()
        .filter_map(|(handle, record)| {
            let kind = ObjectKind::of_header(record.kind).or_else(|| {
                let kind = ObjectKind::of_header_opt_in(record.kind)?;
                let datum = record.field(ObjectCore::DEFINITION).raw();
                let data = sim_objects::bridge::model_of(sim_objects::bridge::Capability::Floating, datum);
                sources.claiming(data, datum)?.kinds().contains(&kind).then_some(kind)
            })?;
            if record.body_addr == 0 {
                return None;
            }
            let physics = record.field(ObjectCore::PHYSICS);
            let parent = record.field(ObjectCore::PARENT).raw();
            (physics != NONE && parent == NONE).then_some((handle.raw(), kind))
        })
        .collect()
}

/// One tick of the water phase: how many objects it moved.
pub async fn phase(cx: &Cx, waves: &Bodies) -> Result<usize, EntryError> {
    phase_in(cx, waves, &crate::world::objects(), &crate::world::WORLD_READS).await
}

/// The phase with the object table and its read watch supplied by its caller.
pub(super) async fn phase_in(
    cx: &Cx,
    waves: &Bodies,
    objects: &Mutex<ObjectTable>,
    object_reads: &Mutex<ObjectReads>,
) -> Result<usize, EntryError> {
    if waves.is_empty() {
        return Ok(0);
    }
    let sources = object_floats::registered();
    let found = candidates(objects, &sources);
    if found.is_empty() {
        return Ok(0);
    }
    cx.write(|m| crate::world::scatter_object_table(m, objects))?;
    let mut moved = 0;
    for (handle, kind) in found {
        let (body_addr, mut body) = VehicleCalls::record(cx, handle);
        let mut host = VehicleCalls::new(cx.clone(), body_addr, &body);
        let datum = body.field(ObjectCore::DEFINITION).raw();
        let address = host.definition_address(datum);
        let resolved = cx.read(|m| {
            let word = |at: u32| m.u32(address.wrapping_add(at)).unwrap_or(0);
            let tags = GuestTags(m);
            let def = Definition { datum, address, format: sim_tags::formats::of(datum), word: &word, tags: &tags };
            object_floats::resolve(&sources, kind, &def)
        });
        let (linear_at, angular_at) = (host.s(VECTOR), host.s(VECTOR + 0x18));
        let linear = host.velocity(&mut body, handle).await;
        let before = Motion {
            linear,
            angular: host.vector_at(angular_at),
            forward: body.field(ObjectCore::FORWARD),
            up: body.field(ObjectCore::UP),
        };
        let clock = host.clock();
        let after = sim_objects::buoyancy::step_in(
            waves,
            clock.tick,
            &resolved.floater,
            body.field(ObjectCore::POSITION),
            before,
            clock.step,
            GRAVITY,
        );
        if after == before {
            continue;
        }
        let threshold = host.f32_at(K_WAKE);
        let first = VecRef { addr: linear_at, v: after.linear };
        let second = VecRef { addr: angular_at, v: after.angular };
        vehicle_leaves::impulse(&mut host, &mut body, handle, Some(first), Some(second), threshold).await;
        host.flush(&body);
        moved += 1;
    }
    cx.write(|m| {
        let mut reads = object_reads.lock().unwrap_or_else(|e| e.into_inner());
        reads.sync(m, &mut sim_objects::store::lock_objects(objects));
    });
    Ok(moved)
}
