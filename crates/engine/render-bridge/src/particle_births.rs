//! A particle walk's births (docs/engine/native-render/objects/native-particles.md, "Walking a
//! system's particles"): what [`engine::particle_walk`] hands each
//! callback, as GPU particle system births
//! ([`native_render::particle_mirror`]), batched by [`Key`] in the guest's
//! order. The callback never runs: the host builds each batch's system
//! from `particle_mirror::owned(definition, &batch.key)`
//! (`native_particle_walk`). Pure.

use std::collections::BTreeMap;

use guest_layout::memory::GuestMemory;
use engine::particle_model::{self, Placement};
use engine::particle_walk::{self as pw, Call, Emitted};
use native_render::particle_mirror::{self as nm, Key};
use native_render::particle_system::Spawn;

/// One system's particles of one walk, in the guest's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub key: Key,
    pub spawns: Vec<Spawn>,
    /// The game view whose first-person weapon the walk was made for: set
    /// by the walk's answer ([`crate::native_particle_walk::origin`]), `None`
    /// from [`batches`].
    pub first_person: Option<u8>,
    /// Where the walk's location was born in the world
    /// ([`location_origin`]), the same for every batch of the walk: the
    /// point the soft draw's side test reads for the whole system. `None`
    /// from [`batches`], and where the location gives none.
    pub origin: Option<[f32; 3]>,
}

/// One walk's batches and the input block's writes it makes
/// (`particle_walk::Walk::writes`), for the guest to take in place of
/// running it.
#[derive(Clone, Debug, PartialEq)]
pub struct Births {
    pub batches: Vec<Batch>,
    pub writes: BTreeMap<u32, u8>,
}

/// One particle model's particle (`PRTM`, the callback `0x00224fd0`):
/// what the callback draws it from, by value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelParticle {
    /// The particle model's tag data (`[draw]`).
    pub model: u32,
    /// The model's `shad` datum (`+0x1c`, `0x00224db6`): its pass draws it.
    pub shader: u32,
    /// The model's part record the particle takes (`0x00224fe4` on): its
    /// lane `+0x1a` modulo the model's `+0x80` count, the record at
    /// `+0x84` plus 8 each, and the two words of it the draw reads
    /// (`+4`, `+6`, `0x002256a8`).
    pub slot: u32,
    pub part: [u16; 2],
    /// The callback's arguments: the position, axis, size and tint, and
    /// the inputs after its caching.
    pub emitted: Emitted,
    /// What the callback pushes for the draw, from those arguments
    /// ([`engine::particle_model::place`]): the transform's three rows with
    /// the position, and the tint.
    pub placement: Placement,
}

/// One particle-model walk's particles and the input block's writes.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelBirths {
    pub particles: Vec<ModelParticle>,
    pub writes: BTreeMap<u32, u8>,
}

/// The part record the lane `lane` takes of `model`: the slot and the two
/// words the draw reads.
fn part_of(m: &dyn GuestMemory, model: u32, lane: u16) -> Result<(u32, [u16; 2]), &'static str> {
    let r = |at: u32| m.u32(at).map_err(|_| "fault");
    let h = |at: u32| m.u16(at).map_err(|_| "fault");
    let (count, parts) = (r(model.wrapping_add(0x80))?, r(model.wrapping_add(0x84))?);
    if count == 0 {
        return Err("no_parts");
    }
    let slot = u32::from(lane) % count;
    let record = parts.wrapping_add(slot.wrapping_mul(8));
    Ok((slot, [h(record.wrapping_add(4))?, h(record.wrapping_add(6))?]))
}

/// The particle-model walk entered as `call` (callback `0x00224fd0`) as
/// its particles. `Err` names why not: the walk's refusal, `no_parts` (the
/// model's `+0x80` count is 0, where the guest's `idiv` traps), the
/// placement's (`orientation_other`, or an arithmetic refusal) or `fault`.
pub fn model_births(m: &dyn GuestMemory, call: Call, mxcsr: u32, fcw: u16) -> Result<ModelBirths, &'static str> {
    let w = pw::walk(m, call, mxcsr, fcw).map_err(pw::Refused::name)?;
    let mut particles = Vec::with_capacity(w.emitted.len());
    if w.emitted.is_empty() {
        return Ok(ModelBirths { particles, writes: w.writes });
    }
    let model = m.u32(call.draw).map_err(|_| "fault")?;
    let shader = m.u32(model.wrapping_add(0x1c)).map_err(|_| "fault")?;
    for e in &w.emitted {
        let (slot, part) = part_of(m, model, e.lane)?;
        let placement = particle_model::place(m, mxcsr, fcw, model, call.state, e)?;
        particles.push(ModelParticle { model, shader, slot, part, emitted: *e, placement });
    }
    Ok(ModelBirths { particles, writes: w.writes })
}

/// The walk entered as `call`, under `mxcsr` and `fcw`, as batches. `Err`
/// names why not: the walk's refusal (`particle_walk::Refused::name`), the
/// mirror's (`particle_mirror::Refused::name`) or `fault`.
pub fn births(m: &dyn GuestMemory, call: Call, mxcsr: u32, fcw: u16) -> Result<Births, &'static str> {
    let w = pw::walk(m, call, mxcsr, fcw).map_err(pw::Refused::name)?;
    let mut batches = batches(m, call.draw, &w.emitted)?;
    let origin = location_origin(m, call.location);
    batches.iter_mut().for_each(|b| b.origin = origin);
    Ok(Births { batches, writes: w.writes })
}

/// `emitted`, drawn through `draw`, as batches: a run of particles with
/// one tint and size is one. Nothing is read for no particle.
pub fn batches(m: &dyn GuestMemory, draw: u32, emitted: &[Emitted]) -> Result<Vec<Batch>, &'static str> {
    if emitted.is_empty() {
        return Ok(Vec::new());
    }
    let r = |at: u32| m.u32(at).map_err(|_| "fault");
    let (definition, bitmap) = (r(draw)?, r(draw.wrapping_add(4))?);
    let class = r(definition.wrapping_add(4))? as u16;
    nm::check(class).map_err(nm::Refused::name)?;
    let mut out: Vec<Batch> = Vec::new();
    for e in emitted {
        let key = Key { definition, bitmap, tint: e.tint, size: e.size };
        let inputs = e.inputs.map(f32::from_bits);
        let (position, axis) = (e.position.map(f32::from_bits), e.axis.map(f32::from_bits));
        let spawn = nm::spawn(&inputs, e.cached, position, axis, e.words, e.packed, e.particle);
        match out.last_mut() {
            Some(b) if b.key == key => b.spawns.push(spawn),
            _ => out.push(Batch { key, spawns: vec![spawn], first_person: None, origin: None }),
        }
    }
    Ok(out)
}

/// Where the location `location` a walk draws was born in the world: its
/// first emitter instance's (`location + 4` through [`pw::EMITTERS`],
/// stride 0x4c) matrix position, `+0x34`, the origin a local-space walk
/// places its particles from (`particle_walk`'s `Frame`, `0x00248450`). Read
/// only, after the walk: a fault here changes nothing of the walk's.
/// `None` where the location rides with the view (its byte 2 set: the
/// position is camera-relative), it has no emitter, a read faults, or the
/// position is not finite.
pub fn location_origin(m: &dyn GuestMemory, location: u32) -> Option<[f32; 3]> {
    if m.u8(location.wrapping_add(2)).ok()? != 0 {
        return None;
    }
    let emitter = m.u32(location.wrapping_add(4)).ok()?;
    if emitter == u32::MAX {
        return None;
    }
    let table = m.u32(pw::EMITTERS).ok()?;
    let base = m.u32(table.wrapping_add(0x44)).ok()?;
    let instance = base.wrapping_add((emitter & 0xffff).wrapping_mul(0x4c));
    let at = |i: u32| m.u32(instance.wrapping_add(0x34 + 4 * i)).ok().map(f32::from_bits);
    let origin = [at(0)?, at(1)?, at(2)?];
    origin.iter().all(|v| v.is_finite()).then_some(origin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const DRAW: u32 = 0x0041_0000;
    const DEF: u32 = 0x0041_0100;

    fn world() -> FlatMemory {
        let mut m = FlatMemory::new(0x0041_0000, 0x0005_0000);
        m.set_u32(DRAW, DEF).unwrap();
        m.set_u32(DRAW + 4, 0x0042_0000).unwrap();
        m
    }

    fn emitted(particle: u32, size: f32) -> Emitted {
        let mut inputs = [0; 16];
        inputs[0] = 0.5f32.to_bits();
        inputs[1] = 1.0f32.to_bits();
        Emitted {
            particle,
            position: [1.0f32, 2.0, 3.0].map(f32::to_bits),
            axis: [0.0f32, 1.0, 0.0].map(f32::to_bits),
            size: size.to_bits(),
            tint: [1.0f32; 4].map(f32::to_bits),
            inputs,
            cached: 0x4803,
            words: 0x0001_0000,
            packed: 0x00ff_0000,
            lane: 0,
        }
    }

    /// 05a's `hyperspace_ripple_expanding` (mask `0x4805`, no input 1): the
    /// age slot holds the block's old bytes, and its birth still has the
    /// walk's life and a positive lifetime.
    #[test]
    fn a_definition_that_never_reads_the_age_keeps_its_life_over_junk_in_the_slot() {
        let mut e = emitted(0x100, 1.0);
        e.cached = 0x4805;
        e.inputs[1] = 0xe164_0001;
        let b = batches(&world(), DRAW, &[e]).unwrap();
        let s = b[0].spawns[0];
        assert!(s.lifetime > 0.0, "a negative lifetime reads as life 0 on the GPU");
        assert_eq!(s.age / s.lifetime, 0.5);
    }

    #[test]
    fn a_run_of_one_tint_and_size_is_one_batch_in_order() {
        let e = [emitted(0x100, 1.0), emitted(0x140, 1.0), emitted(0x180, 2.0)];
        let b = batches(&world(), DRAW, &e).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].key, Key { definition: DEF, bitmap: 0x0042_0000, tint: e[0].tint, size: e[0].size });
        let ids: Vec<u32> = b.iter().flat_map(|b| b.spawns.iter().map(|s| s.id)).collect();
        assert_eq!(ids, [0x100, 0x140, 0x180]);
        let s = &b[0].spawns[0];
        assert_eq!((s.position, s.age, s.lifetime), ([1.0, 2.0, 3.0], 1.0, 2.0));
        assert_eq!((s.words, s.tint), (0x0001_0000, 0xff), "red to the low byte");
        assert_eq!(s.axis, [0.0, 1.0, 0.0], "the callback's axis");
    }

    #[test]
    fn a_model_particle_takes_its_part_record_by_lane_modulo_the_count() {
        let mut m = world();
        // The model's data is [draw]: a count of 3 parts at +0x84.
        m.set_u32(DEF + 0x80, 3).unwrap();
        m.set_u32(DEF + 0x84, 0x0042_0000).unwrap();
        m.set_u16(0x0042_0000 + 2 * 8 + 4, 7).unwrap();
        m.set_u16(0x0042_0000 + 2 * 8 + 6, 9).unwrap();
        assert_eq!(part_of(&m, DEF, 5), Ok((2, [7, 9])), "lane 5 of 3 parts");
        m.set_u32(DEF + 0x80, 0).unwrap();
        assert_eq!(part_of(&m, DEF, 5), Err("no_parts"), "the guest idiv would trap");
    }

    #[test]
    fn the_mirrors_refusal_stands_and_no_particle_reads_nothing() {
        let mut m = world();
        m.set_u16(DEF + 4, 3).unwrap();
        assert_eq!(batches(&m, DRAW, &[emitted(0x100, 1.0)]), Err("orientation_3"));
        assert_eq!(batches(&m, 0x0100_0000, &[]), Ok(Vec::new()));
        assert_eq!(batches(&m, 0x0100_0000, &[emitted(0x100, 1.0)]), Err("fault"));
    }
    /// A location's origin is its first emitter instance's `+0x34`; a
    /// location that rides with the view, one with no emitter and one
    /// whose position is not a number give none.
    #[test]
    fn a_locations_origin_is_its_first_emitters_position() {
        let mut m = FlatMemory::new(0x0041_0000, 0x0012_0000);
        let (location, table, base) = (0x0041_1000, 0x0041_2000, 0x0041_3000);
        m.set_u32(pw::EMITTERS, table).unwrap();
        m.set_u32(table + 0x44, base).unwrap();
        m.set_u32(location + 4, 0x1234_0002).unwrap();
        let instance = base + 2 * 0x4c;
        for (i, v) in [1.5f32, -2.0, 0.25].into_iter().enumerate() {
            m.set_u32(instance + 0x34 + 4 * i as u32, v.to_bits()).unwrap();
        }
        assert_eq!(location_origin(&m, location), Some([1.5, -2.0, 0.25]));
        m.set_u8(location + 2, 1).unwrap();
        assert_eq!(location_origin(&m, location), None, "camera-relative");
        m.set_u8(location + 2, 0).unwrap();
        m.set_u32(instance + 0x38, f32::NAN.to_bits()).unwrap();
        assert_eq!(location_origin(&m, location), None, "not a number");
        m.set_u32(location + 4, u32::MAX).unwrap();
        assert_eq!(location_origin(&m, location), None, "no emitter");
    }
}
