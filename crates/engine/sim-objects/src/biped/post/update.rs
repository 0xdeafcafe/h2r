//! The biped post-physics update `dd990` (docs/engine/sim-world/sim-world-design.md,
//! slice K3; the `bipd` descriptor's slot `+44`), over the step systems of
//! [`super`], the ground probe and the physics input.
//!
//! In order: the root `baf80`, the crouch step into a float, the ground
//! probe. Unless the root's body `+c1` bit 0 is set: the AI hook `1ec500`,
//! and when it answers, the marks' bit 7 is set and outside network mode 4
//! (the game globals `+c`) a damage packet from the matg's `+144` record
//! `+28`. The crouch height: when it answers, the root velocity less the
//! height on its `z`, set back (`b7740`), clamped (`1c4b00`), and above a
//! squared speed `[45dbdc]` the biped settles (`b9b90`) and wakes (`b7360`,
//! `bba20`). The unit's `crouch` plus the step, clamped to `[0, [45dbc0]]`
//! (not for a biped a registered step moved: the step moved its crouch);
//! the marks' bit 3 cleared; the jump update; the component update
//! `1d1c10`; unless either answered, a set core `physics_flags` bit 6 ends
//! the update. Then the marks' bit 4 cleared, the world position into
//! `world_position`, the contact words cleared unless `+c1` bit 0;
//! unparented with `physics_flags` bit 6, or in state 3 with `+404` set, the
//! physics input, the physics step `1e5a60` and, with its index in range of
//! the component's contacts (`+88`, `48` bytes each, `+8c` of them,
//! inclusive), the contact by its kind: a surface, an object through
//! `1efb40` and `1efd80`, a structure's surface, or the record's own object.
//! In state 1 with the output's bit 1, the landing update with the speed
//! `[+45c]` (plus the component's `+14` when `1cfdf0` answers); the contact
//! record's two vectors into `contact_vector` and `contact_normal`, `1201a0`
//! on the second (normalised, or the default at `[4687b0]`) and the first
//! into the position; the contact update with the output's object; the
//! flags' bit 0 from the output's bit 0. Every exit clears the flags' bit 7.
//!
//! A biped a registered step moved this tick
//! ([`crate::biped::step_host::take_stepped`]) runs none of Halo 2's
//! motion here: the component transform `bc5e0` ran first and copied the
//! physics component's (resting) velocity over the step's, so the step's is
//! put back unless a phantom pushed the active component. In either case
//! the crouch height's velocity change, the jump update (the
//! step jumps the biped itself; Halo 2's would launch it a second time and
//! hand Havok the launch) and the physics step do not run. A grounded
//! step still publishes the matching component contact for pathfinding.
//!
//! The record the physics step fills and the output block are guest frames
//! ([`BipedHost::frame`]); the output block overlays the root velocity's, as
//! retail's does.

use super::input::{PhysicsInput, component_row, physics_input};
use super::{
    BipedHost, K_45DBC0, NONE, contact_update, crouch_height, crouch_step, f, jump_update, landing_update, probe,
};
use crate::biped::state1::UnitRow;
use crate::biped::{core, object_definition, part, set_part, set_unit, step_host, tag_view, unit};
use crate::kinds::biped::{LATCH, tail};
use crate::object_callouts::{CLIENT, GameGlobals};
use crate::{BipedPart, ObjectCore, UnitPart};
use guest_layout::points;
use sim_collision::{layout, live_faces, live_floor};
use sim_tags::generated::layout::{
    Hlmt, HlmtRegions, HlmtRegionsPermutations, MatgFallingDamage, Obje, Sbsp, SbspCollisionBsp,
    SbspInstancedGeometryDefinitions as GeometryDefinition, SbspInstancedGeometryDefinitionsBspPhysics as BspPhysics,
    SbspInstancedGeometryInstances as GeometryInstance,
};

/// `.rdata`: a squared speed.
const K_45DBDC: u32 = 0x0045_dbdc;
/// Holds the object-per-index table a kind-4 contact reads.
const CONTACT_OBJECTS: u32 = 0x0051_e9cc;
/// Holds the word `1201a0` takes in `ecx`: the vector it copies over one
/// too short to normalise.
const CONTACT_BASIS: u32 = 0x0046_87b0;

guest_layout::layout! {
    /// The output of `1e5a60`, over the earlier velocity scratch.
    struct PhysicsOutput: 0x10 {
        FLAGS flags @ 0x04: u8,
        CONTACT_INDEX contact_index @ 0x08: u32,
        OBJECT object @ 0x0c: u32,
    }
}

guest_layout::layout! {
    /// A component contact as read by `dd990`. Both vectors are copied as words.
    struct Contact: 0x48 {
        KEY key @ 0x04: u32,
        OBJECT_SURFACE object_surface @ 0x0c: u32,
        OBJECT object @ 0x18: u32,
        POINT point @ 0x1c: [u32; 3],
        NORMAL normal @ 0x28: [u32; 3],
        FLAGS flags @ 0x44: u8,
    }
}

impl Contact {
    fn row(base: u32, index: u32) -> Self {
        Self::at(base.wrapping_add(index.wrapping_mul(Self::SIZE)))
    }

    fn words(self, host: &impl BipedHost, field: guest_layout::Off<[u32; 3]>) -> [u32; 3] {
        let start = self.addr_of(field);
        [0, 1, 2].map(|i| host.read32(start.wrapping_add(4 * i)))
    }
}

/// The guest address of a field of `object`'s biped part, for the callees
/// that fill it.
fn part_addr<T>(host: &impl BipedHost, object: u32, field: guest_layout::Off<T>) -> u32 {
    crate::kind_part::in_body(field).at(host.body_addr(object))
}

/// The object's velocity (`+88`) set to what a registered step left it.
fn core_velocity(host: &mut impl BipedHost, object: u32, velocity: [f32; 3]) {
    crate::biped::set_core(host, object, ObjectCore::VELOCITY, velocity);
}

/// The most Havok's world step may have moved a stepped biped for the post
/// update to take it back: its depenetration of the component (a few
/// centimetres a tick), not a teleport or a carry.
const PUT_BACK_LIMIT: f32 = 0.25;

/// The position a registered step placed `object` at, put back after the
/// component transform `bc5e0` copied the component's over it. The component
/// is the step's pill's stand-in, a shape of its own that can rest in the
/// floor; Havok pushes it out as a velocity, and the object, copied from
/// it, hops by that every other tick. The step's position is the
/// authority, so the object and the component are placed there again.
async fn put_back<H: BipedHost>(host: &mut H, object: u32, position: [f32; 3]) {
    let now = core(host, object, ObjectCore::POSITION);
    let off = [0, 1, 2].map(|i| now[i] - position[i]);
    let far = off[0] * off[0] + off[1] * off[1] + off[2] * off[2];
    if far == 0.0 || !(far <= PUT_BACK_LIMIT * PUT_BACK_LIMIT) {
        return;
    }
    let (forward, up) = (core(host, object, ObjectCore::FORWARD), core(host, object, ObjectCore::UP));
    crate::biped::set_core(host, object, ObjectCore::POSITION, position);
    host.step_place(object, position, forward, up).await;
}

/// Every exit: the flags' bit 7 cleared.
fn exit(host: &mut impl BipedHost, object: u32) {
    let v = part(host, object, BipedPart::FLAGS) & 0x7f;
    set_part(host, object, BipedPart::FLAGS, v);
}

fn clear_marks(host: &mut impl BipedHost, object: u32, mask: u8) {
    let v = part(host, object, BipedPart::MARKS) & mask;
    set_part(host, object, BipedPart::MARKS, v);
}

/// `dd990 (object: stack 0)`.
pub async fn post_update<H: BipedHost>(host: &mut H, object: u32) {
    let handle = core(host, object, ObjectCore::PHYSICS);
    if handle == NONE {
        exit(host, object);
        return;
    }
    // A registered step moved the object this tick (its move is the physics
    // step's): Halo 2's character physics below does not run.
    let moved = step_host::take_stepped_at(object);
    let stepped = moved.is_some();
    if let Some((velocity, position)) = moved {
        // A phantom may run after the biped's update, before the world
        // step and the component transform (bc5e0).
        if step_host::phantom_push(host, object) {
            step_host::accept_phantom(host, object);
        } else {
            core_velocity(host, object, velocity);
            if let Some(position) = position {
                put_back(host, object, position).await;
            }
        }
    }
    let component = component_row(host, handle);
    let out = host.frame(PhysicsOutput::SIZE);
    // dd990 uses the same local at esp+40 for d6660 and dd0d0. The
    // physics initializer leaves parts of the damage packet untouched.
    let record = host.frame(PhysicsInput::SIZE.max(0x88));

    let root = host.root(object).await;
    let step = crouch_step(host, object).await;
    probe::ground_probe(host, object).await;
    if core(host, root, LATCH) & 1 == 0 && host.ai_hook(object).await {
        let v = part(host, object, BipedPart::MARKS) | 0x80;
        set_part(host, object, BipedPart::MARKS, v);
        let globals = GameGlobals::at(host.read32(points::GAME_GLOBALS.base));
        if host.read8(globals.addr_of(GameGlobals::ROLE)) != CLIENT {
            let damage = probe::falling_damage(host);
            let effect = host.read32(damage.addr_of(MatgFallingDamage::DISTANCE_DAMAGE));
            host.damage_packet(object, effect, record).await;
        }
    }

    if let Some(height) = if stepped { None } else { crouch_height(host, object).await } {
        host.velocity_at(object, out).await;
        let z = f(host, out.wrapping_add(8)) - height;
        host.write32(out.wrapping_add(8), z.to_bits());
        host.set_velocity(object, out).await;
        host.clamp_velocity(object, out).await;
        let (x, y, z) = (f(host, out), f(host, out.wrapping_add(4)), f(host, out.wrapping_add(8)));
        if x * x + z * z + y * y > f(host, K_45DBDC) {
            host.settle(object).await;
            host.wake(object).await;
            host.wake_for_post(object).await;
        }
    }

    // A registered step moved the crouch itself (its own crouch rate, on
    // its own numbers): Halo 2's step is not added to it.
    if !stepped {
        let fraction = step + unit(host, object, UnitPart::CROUCH);
        let one = f(host, K_45DBC0);
        let fraction = if 0.0 > fraction {
            0.0
        } else if fraction > one {
            one
        } else {
            fraction
        };
        set_unit(host, object, UnitPart::CROUCH, fraction);
    }
    clear_marks(host, object, 0xf7);

    let jumped = !stepped && jump_update(host, object).await;
    let alive = host.component_update(component.addr, object).await;
    if !alive && !jumped && (core(host, object, ObjectCore::PHYSICS_FLAGS) >> 6) & 1 != 0 {
        exit(host, object);
        return;
    }

    clear_marks(host, object, 0xef);
    let position = part_addr(host, object, BipedPart::WORLD_POSITION);
    host.world_position(object, position).await;
    if core(host, object, LATCH) & 1 == 0 {
        for field in [
            BipedPart::GROUND_SURFACE,
            BipedPart::GROUND_AUX,
            BipedPart::GROUND_STRUCTURE,
            BipedPart::GROUND_OBJECT,
            BipedPart::GROUND_KEY,
        ] {
            set_part(host, object, field, NONE);
        }
    }
    let unparented = core(host, object, ObjectCore::PARENT).raw() == NONE;
    let input = (unparented && (core(host, object, ObjectCore::PHYSICS_FLAGS) >> 6) & 1 != 0)
        || (part(host, object, BipedPart::STATE) == 3 && core(host, object, tail::STATE3_WORD) != NONE);
    if stepped && unparented && core(host, object, LATCH) & 1 == 0 {
        if let Some((index, point)) = stepped_support(host, object, component) {
            contact_switch(host, object, component, index).await;
            set_part(host, object, BipedPart::CONTACT_VECTOR, point);
            set_part(host, object, BipedPart::WORLD_POSITION, point);
            let marks = part(host, object, BipedPart::MARKS);
            set_part(host, object, BipedPart::MARKS, marks | 0x10);
        }
    }
    if !input || stepped {
        exit(host, object);
        return;
    }

    // The physics input's flag word: the crouch step's bits, the jump
    // update's answer in the low byte.
    let flag = (step.to_bits() & 0xffff_ff00) | u32::from(jumped);
    physics_input(host, object, record, flag).await;
    let state = part_addr(host, object, BipedPart::STATE);
    host.physics_step(record, out, state).await;

    let out = PhysicsOutput::at(out);
    let index = host.read32(out.addr_of(PhysicsOutput::CONTACT_INDEX));
    if core(host, object, LATCH) & 1 == 0 && index != NONE {
        let count = host.read32(component.addr_of(UnitRow::CONTACT_COUNT)) as i32;
        if (index as i32) >= 0 && (index as i32) <= count {
            contact_switch(host, object, component, index).await;
        }
    }

    if part(host, object, BipedPart::STATE) == 1 && host.read8(out.addr_of(PhysicsOutput::FLAGS)) & 2 != 0 {
        let mut speed = core(host, object, tail::SPEED);
        if host.landing_gate(component.addr, speed.to_bits()).await {
            speed += f(host, component.addr_of(UnitRow::LANDING_SPEED_ADJUSTMENT));
        }
        landing_update(host, object, speed);
    }

    if index != NONE {
        let record = Contact::row(host.read32(component.addr_of(UnitRow::CONTACTS)), index);
        let vector = record.words(host, Contact::POINT);
        let normal = record.words(host, Contact::NORMAL);
        set_part(host, object, BipedPart::CONTACT_VECTOR, vector);
        set_part(host, object, BipedPart::CONTACT_NORMAL, normal);
        // `dded0`: `eax` is the second vector (`lea eax, [ebp+374h]`); the
        // first stays as the record holds it.
        let basis = host.read32(CONTACT_BASIS);
        let second = part_addr(host, object, BipedPart::CONTACT_NORMAL);
        host.contact_orient(second, basis).await;
        let v = part(host, object, BipedPart::MARKS) | 0x10;
        set_part(host, object, BipedPart::MARKS, v);
        let first = part(host, object, BipedPart::CONTACT_VECTOR);
        set_part(host, object, BipedPart::WORLD_POSITION, first);
    }

    let contact = host.read32(out.addr_of(PhysicsOutput::OBJECT));
    contact_update(host, object, contact).await;
    let flags = part(host, object, BipedPart::FLAGS);
    if host.read8(out.addr_of(PhysicsOutput::FLAGS)) & 1 == 0 {
        set_part(host, object, BipedPart::FLAGS, flags & 0xfe);
    } else {
        set_part(host, object, BipedPart::FLAGS, flags | 1);
    }
    exit(host, object);
}

/// The step tested its own pill. Its contact index cannot address the
/// component's independent manifold. Match the supporting plane at the
/// feet and leave the step's normal intact for the next movement tick.
fn stepped_support<H: BipedHost>(host: &H, object: u32, component: UnitRow) -> Option<(u32, [u32; 3])> {
    let ground = part(host, object, BipedPart::CONTACT_NORMAL).map(f32::from_bits);
    if part(host, object, BipedPart::FLAGS) & step_host::UNIT_AIRBORNE != 0 || ground[2] <= 0.0 {
        return None;
    }
    let base = host.read32(component.addr_of(UnitRow::CONTACTS));
    let count = host.read32(component.addr_of(UnitRow::CONTACT_COUNT)) as i32;
    // The guest buffer is also bounded to 32 contacts by live telemetry.
    if base == 0 || base == NONE || !(1..=32).contains(&count) {
        return None;
    }
    let feet = core(host, object, ObjectCore::POSITION);
    // Allow slight differences between the two queries at triangle edges.
    let mut best = 0.99;
    let mut found = None;
    for index in 0..count as u32 {
        let record = Contact::row(base, index);
        if host.read8(record.addr_of(Contact::FLAGS)) & 2 != 0 {
            continue;
        }
        let n = record.words(host, Contact::NORMAL).map(f32::from_bits);
        let alignment = ground[0] * n[0] + ground[1] * n[1] + ground[2] * n[2];
        let point = record.words(host, Contact::POINT);
        let [x, y, z] = point.map(f32::from_bits);
        let distance2 = (x - feet[0]).powi(2) + (y - feet[1]).powi(2) + (z - feet[2]).powi(2);
        if n[2] > 0.0 && alignment > best && distance2 <= PUT_BACK_LIMIT * PUT_BACK_LIMIT {
            best = alignment;
            found = Some((index, point));
        }
    }
    found
}

/// The five contact words in retail's order for a kind: the structure
/// surface, the object, its key, the surface and the aux word.
fn contact_words(host: &mut impl BipedHost, object: u32, structure: u32, thing: u32, key: u32, surface: u32, aux: u32) {
    set_part(host, object, BipedPart::GROUND_STRUCTURE, structure);
    set_part(host, object, BipedPart::GROUND_OBJECT, thing);
    set_part(host, object, BipedPart::GROUND_KEY, key);
    set_part(host, object, BipedPart::GROUND_SURFACE, surface);
    set_part(host, object, BipedPart::GROUND_AUX, aux);
}

/// The contact record `index` of the component, by its kind (bits 29 to 31
/// of its word `+4`; its two fields are bits 16 to 28 and 0 to 15): 1 a
/// surface index alone, 4 an object through the per-index table and its
/// model's part surfaces (`1efb40`, then the shape `1efd80` answers), 5 a
/// structure surface; a live terrain key can name a verified BSP surface.
/// Any other kind, and none, take the record's own
/// object `+18` when it is in the world (body `+4` bit 22).
async fn contact_switch<H: BipedHost>(host: &mut H, object: u32, component: UnitRow, index: u32) {
    let record = Contact::row(host.read32(component.addr_of(UnitRow::CONTACTS)), index);
    let word = host.read32(record.addr_of(Contact::KEY));
    if word != NONE {
        let (a, bb) = ((word >> 16) & 0x1fff, word & 0xffff);
        match word >> 29 {
            1 => {
                contact_words(host, object, NONE, NONE, NONE, bb, NONE);
                return;
            }
            4 => {
                if object_surface(host, object, record, a, bb).await {
                    return;
                }
            }
            5 => {
                let structure = Sbsp::at(host.read32(layout::ACTIVE_STRUCTURE));
                let instances = host.read32(structure.addr_of(Sbsp::INSTANCED_GEOMETRY_INSTANCES));
                let definitions = host.read32(structure.addr_of(Sbsp::INSTANCED_GEOMETRY_DEFINITIONS));
                let instance = GeometryInstance::at(instances.wrapping_add(bb.wrapping_mul(GeometryInstance::SIZE)));
                let index = host.read16(instance.addr_of(GeometryInstance::DEFINITION_INDEX)) as i16;
                let offset = (i32::from(index) as u32).wrapping_mul(GeometryDefinition::SIZE);
                let definition = GeometryDefinition::at(definitions.wrapping_add(offset));
                let physics = BspPhysics::at(host.read32(definition.addr_of(GeometryDefinition::BSP_PHYSICS)));
                let bsp = host.read32(physics.addr_of(BspPhysics::RUNTIME_BSP));
                let flagged = super::surface_flag(host, bsp, a);
                set_part(host, object, BipedPart::GROUND_STRUCTURE, bb);
                if !flagged {
                    set_part(host, object, BipedPart::GROUND_SURFACE, a);
                    set_part(host, object, BipedPart::GROUND_OBJECT, NONE);
                    set_part(host, object, BipedPart::GROUND_KEY, NONE);
                    set_part(host, object, BipedPart::GROUND_AUX, NONE);
                }
                return;
            }
            live_faces::KEY_TYPE if word & live_faces::PATCH_BIT != 0 => {
                if let Some(surface) = terrain_support(host, record, word) {
                    contact_words(host, object, NONE, NONE, NONE, surface, NONE);
                    return;
                }
            }
            _ => {}
        }
    }
    own_object(host, object, record);
}

fn terrain_support(host: &impl BipedHost, record: Contact, key: u32) -> Option<u32> {
    if host.read32(record.addr_of(Contact::OBJECT)) != NONE || host.read8(record.addr_of(Contact::FLAGS)) & 2 != 0 {
        return None;
    }
    let bsp = host.read32(super::SURFACES);
    let surface = live_floor::terrain_contact(
        host.read16(layout::BSP_INDEX) as i16,
        host.read32(layout::ACTIVE_STRUCTURE),
        bsp,
        key,
        record.words(host, Contact::POINT).map(f32::from_bits),
        record.words(host, Contact::NORMAL).map(f32::from_bits),
    )?;
    // The following ground-sector lookup uses the active BSP's surface
    // array. Only that lookup owns the sector cache at body +0x358.
    (u32::from(surface) < host.read32(SbspCollisionBsp::SURFACES_COUNT.at(bsp))).then_some(u32::from(surface))
}

/// Whether the object `contact` is in the world (body flags bit 22).
fn in_world(host: &impl BipedHost, contact: u32) -> bool {
    (core(host, contact, ObjectCore::BODY_FLAGS) >> 0x16) & 1 != 0
}

/// Kind 4: whether the contact took the object's part surface.
async fn object_surface<H: BipedHost>(host: &mut H, object: u32, record: Contact, a: u32, bb: u32) -> bool {
    let thing = host.read32(host.read32(CONTACT_OBJECTS).wrapping_add(bb.wrapping_mul(4)));
    if thing == NONE {
        return false;
    }
    if !in_world(host, thing) {
        return false;
    }
    let definition = object_definition::<Obje>(host, thing);
    let model = tag_view::<Hlmt>(host, host.read32(definition.addr_of(Obje::MODEL)));
    let regions = host.read32(model.addr_of(Hlmt::REGIONS));
    let region = HlmtRegions::at(regions.wrapping_add((a & 0x1f).wrapping_mul(HlmtRegions::SIZE)));
    let permutations = host.read32(region.addr_of(HlmtRegions::PERMUTATIONS));
    let high = u32::from(host.read8(region.addr_of(HlmtRegions::COLLISION_REGION)));
    let offset = ((a >> 5) & 0xff).wrapping_mul(HlmtRegionsPermutations::SIZE);
    let permutation = HlmtRegionsPermutations::at(permutations.wrapping_add(offset));
    let low = u32::from(host.read8(permutation.addr_of(HlmtRegionsPermutations::COLLISION_PERMUTATION)));
    let key = ((high << 8) | low) << 16;
    let Some(shape) = host.contact_shape(thing, key).await else {
        return false;
    };
    let surface = host.read32(record.addr_of(Contact::OBJECT_SURFACE));
    if super::surface_flag(host, shape, surface) {
        return false;
    }
    contact_words(host, object, NONE, thing, key, surface, NONE);
    true
}

/// The record's own object, when it is in the world.
fn own_object(host: &mut impl BipedHost, object: u32, record: Contact) {
    let thing = host.read32(record.addr_of(Contact::OBJECT));
    if thing == NONE {
        return;
    }
    if !in_world(host, thing) {
        return;
    }
    contact_words(host, object, NONE, thing, NONE, NONE, NONE);
}

#[cfg(test)]
mod tests {
    use super::super::super::fake::{Fake, block_on};
    use super::super::input::STATE_TABLE;
    use super::*;
    use crate::biped::set_core;
    use guest_layout::datum::layout::DATA;

    #[test]
    fn terrain_contact_publishes_only_the_active_surface_until_the_next_update() {
        use sim_collision::{live_floor::{Floor, Source}, patches};
        use std::sync::Arc;

        let at = [18, -12];
        let grid = Arc::new(patches::Grid::new(at, 1280, vec![0; 65 * 65], [0; 64]).unwrap());
        patches::publish(vec![grid]);
        let set = patches::current().unwrap();
        let slot = set.slot_at(at).unwrap();
        let key = live_faces::patch_key(slot, set.generation(slot), 3 * 64 + 55, 0);
        let floor = Floor {
            surface: 219,
            quad: [[602.5, -383., 2.5], [608., -383., 2.5], [608., -378.5, 2.5], [602.5, -378.5, 2.5]],
            faces: vec![(Source::Patch(at), [0., 0., 1., 2.5])],
        };
        live_floor::publish(5, 2, 0x4000, 0x5000, vec![floor]).unwrap();
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        let component = 0x2000 + 5 * 0xa0;
        f.put(component + 0x88, 0x3000);
        f.put(component + 0x8c, 1);
        f.put(layout::BSP_INDEX, 2);
        f.put(layout::ACTIVE_STRUCTURE, 0x4000);
        f.put(super::super::SURFACES, 0x5000);
        f.put(0x5000 + 0x28, 220);
        let position = [603.96967f32, -382.08493, 2.51];
        set_core(&mut f, o, ObjectCore::POSITION, position);
        f.put(0x3000 + 4, key);
        f.put(0x3000 + 0x18, NONE);
        for (i, v) in position.into_iter().enumerate() {
            f.put(0x3000 + 0x1c + 4 * i as u32, v.to_bits());
        }
        f.put(0x3000 + 0x30, 0.99999994f32.to_bits());
        // The ordinary physics output selects contact zero. The registered
        // step then independently selects the same contact at the feet.
        set_part(&mut f, o, BipedPart::STATE, 3);
        f.put(STATE_TABLE + 8, 0x000d_d25d);
        block_on(post_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::GROUND_SURFACE), 219);
        assert_eq!(part(&f, o, BipedPart::GROUND_AUX), NONE);
        assert_eq!(part(&f, o, BipedPart::WORLD_POSITION), position.map(f32::to_bits));
        set_part(&mut f, o, BipedPart::STATE, 1);
        let step = |f: &mut Fake| {
            step_host::mark_stepped(o, Some([0.; 3]));
            block_on(post_update(f, o));
            assert_eq!(part(f, o, BipedPart::GROUND_AUX), NONE);
            assert_eq!(part(f, o, BipedPart::GROUND_OBJECT), NONE);
            assert_eq!(part(f, o, BipedPart::GROUND_STRUCTURE), NONE);
            assert_eq!(part(f, o, BipedPart::GROUND_KEY), NONE);
            part(f, o, BipedPart::GROUND_SURFACE)
        };
        assert_eq!(step(&mut f), 219);
        f.put(layout::BSP_INDEX, 1);
        assert_eq!(step(&mut f), NONE);
        f.put(layout::BSP_INDEX, 2);
        f.put(0x5000 + 0x28, 219);
        assert_eq!(step(&mut f), NONE);
        f.put(0x5000 + 0x28, 220);
        assert_eq!(step(&mut f), 219);
        patches::publish(Vec::new());
        assert_eq!(step(&mut f), NONE);
    }

    #[test]
    fn stepped_ground_publishes_the_matching_surface_without_replacing_motion() {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        let component = 0x2000 + 5 * 0xa0;
        f.put(component + 0x88, 0x3000);
        f.put(component + 0x8c, 5);
        let up = [0.0f32, 0.0, 1.0].map(f32::to_bits);
        set_part(&mut f, o, BipedPart::CONTACT_NORMAL, up);
        let velocity = [1.0, 2.0, 0.0];
        // Wall, ignored floor, distant floor, nearby slope and a better match.
        for (i, (nx, nz, z)) in [
            (1.0f32, 0.0f32, 0.0f32), (0.0, 1.0, 0.0), (0.0, 1.0, 2.0),
            (0.10, 0.995, 0.01), (0.02, 0.9998, 0.002),
        ].into_iter().enumerate() {
            let r = 0x3000 + i as u32 * 0x48;
            f.put(r + 4, 0x2000_0000 | (100 + i as u32));
            f.put(r + 0x24, z.to_bits());
            f.put(r + 0x28, nx.to_bits());
            f.put(r + 0x30, nz.to_bits());
            f.put(r + 0x44, if i == 1 { 2 } else { 0 });
        }
        step_host::mark_stepped(o, Some(velocity));
        block_on(post_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::GROUND_SURFACE), 104);
        assert_eq!(part(&f, o, BipedPart::GROUND_AUX), NONE);
        assert_eq!(part(&f, o, BipedPart::CONTACT_NORMAL), up);
        let point = [0, 0, 0.002f32.to_bits()];
        assert_eq!(part(&f, o, BipedPart::CONTACT_VECTOR), point);
        assert_eq!(part(&f, o, BipedPart::WORLD_POSITION), point);
        assert_eq!(part(&f, o, BipedPart::MARKS) & 0x10, 0x10);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), velocity);

        // A retained manifold after takeoff must not republish the floor.
        set_part(&mut f, o, BipedPart::FLAGS, step_host::UNIT_AIRBORNE);
        step_host::mark_stepped(o, Some(velocity));
        block_on(post_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::GROUND_SURFACE), NONE);
        assert_eq!(part(&f, o, BipedPart::MARKS) & 0x10, 0);
    }

    #[test]
    fn a_contact_normalises_the_vector_at_374_and_the_position_takes_the_one_at_380() {
        // State 3 with `+404` set runs the physics input and step; the
        // step's output (all zero here) names contact 0.
        let mut f = Fake::default();
        let o = f.biped();
        let b = 0x1000;
        set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        set_part(&mut f, o, BipedPart::STATE, 3);
        // The state table's entry for state 3 (`dd25d`).
        f.put(STATE_TABLE + 8, 0x000d_d25d);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        let component = 0x2000 + 5 * 0xa0;
        f.put(component + 0x88, 0x3000);
        // Contact 0: its object is none, its vectors at `+1c` and `+28`.
        f.put(0x3000 + 4, NONE);
        f.put(0x3000 + 0x18, NONE);
        for i in 0..3 {
            f.put(0x3000 + 0x1c + 4 * i, 0x10 + i);
            f.put(0x3000 + 0x28 + 4 * i, 0x20 + i);
        }
        f.put(CONTACT_BASIS, 0x0046_9000);
        set_part(&mut f, o, BipedPart::FLAGS, 0x80);

        block_on(post_update(&mut f, o));

        let orient: Vec<&String> = f.log.iter().filter(|l| l.starts_with("contact_orient")).collect();
        assert_eq!(orient, [&format!("contact_orient({:#x}, 0x469000)", b + 0x374)], "dded0: eax = &body[+374]");
        assert_eq!(part(&f, o, BipedPart::CONTACT_VECTOR), [0x10, 0x11, 0x12]);
        assert_eq!(part(&f, o, BipedPart::CONTACT_NORMAL), [0x20, 0x21, 0x22]);
        assert_eq!(part(&f, o, BipedPart::WORLD_POSITION), [0x10, 0x11, 0x12], "the position is the vector at +380");
        assert_eq!(part(&f, o, BipedPart::MARKS) & 0x10, 0x10);
        assert_eq!(part(&f, o, BipedPart::FLAGS) & 0x80, 0, "every exit clears bit 7");
    }

    #[test]
    fn a_biped_a_registered_step_moved_runs_none_of_halo_2s_character_physics() {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        set_part(&mut f, o, BipedPart::STATE, 3);
        f.put(STATE_TABLE + 8, 0x000d_d25d);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        set_part(&mut f, o, BipedPart::FLAGS, 0x80);
        crate::biped::step_host::mark_stepped(o, Some([1.0, 2.0, -3.0]));
        set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, 1 << 1);

        block_on(post_update(&mut f, o));

        assert!(f.log.iter().all(|l| !l.starts_with("physics_step") && !l.starts_with("physics_prepare")), "{:?}", f.log);
        // The jump request is held: the step jumps the biped, not Halo 2's
        // jump, and nothing hands the component a velocity.
        assert_eq!(part(&f, o, BipedPart::JUMP_TICKS), 0, "Halo 2's jump update (e4680) did not run");
        assert!(f.log.iter().all(|l| !l.starts_with("clamp_velocity") && !l.starts_with("set_velocity")), "{:?}", f.log);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [1.0, 2.0, -3.0], "the step's velocity over the component's");
        assert_eq!(part(&f, o, BipedPart::FLAGS) & 0x80, 0, "every exit clears bit 7");
        assert_eq!(crate::biped::step_host::take_stepped(o), None, "the mark is spent");
    }

    /// A stepped biped on a slope that Havok's depenetration of the
    /// component hopped each tick stays where its step placed it: the
    /// object and the component are put back, and the velocity is the
    /// step's, none along the ground normal.
    #[test]
    fn a_stepped_biped_havok_hopped_is_put_back_where_its_step_placed_it() {
        let placed = [10.0, 20.0, 3.4];
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        set_part(&mut f, o, BipedPart::STATE, 3);
        f.put(STATE_TABLE + 8, 0x000d_d25d);
        set_part(&mut f, o, BipedPart::FLAGS, 0x80);
        for hop in [0.0f32, 0.0, 0.04, -0.02, 0.0, 0.04] {
            crate::biped::step_host::mark_stepped_at(o, Some([0.0; 3]), Some(placed));
            // `bc5e0` copied the component's depenetrated position over it.
            set_core(&mut f, o, ObjectCore::POSITION, [placed[0] - 0.01 * hop, placed[1], placed[2] + hop]);
            block_on(post_update(&mut f, o));
            let z = core(&f, o, ObjectCore::POSITION)[2];
            assert!((z - placed[2]).abs() < 1e-3, "z {z} after a hop of {hop}");
            assert_eq!(core(&f, o, ObjectCore::POSITION), placed);
            assert_eq!(core(&f, o, ObjectCore::VELOCITY), [0.0; 3], "no velocity along the normal");
        }
        // A move too big to be a depenetration (a teleport) is not undone.
        crate::biped::step_host::mark_stepped_at(o, Some([0.0; 3]), Some(placed));
        set_core(&mut f, o, ObjectCore::POSITION, [50.0, 20.0, 3.4]);
        block_on(post_update(&mut f, o));
        assert_eq!(core(&f, o, ObjectCore::POSITION), [50.0, 20.0, 3.4]);
    }

    /// A crouching biped: the crouch request held, the definition's crouch
    /// rate 1 a second over half-second ticks, the crouch at `crouch`.
    fn crouching(crouch: f32) -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
        f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
        f.put(0x1800 + DATA, 0x2000);
        f.put(points::GAME_TIME.base, 0x8000);
        f.put(0x8004, 0.5f32.to_bits());
        f.put(points::TAG_ENTRIES.base, 0x6000);
        f.put(0x6000 + 8, 0x7000);
        set_core(&mut f, o, ObjectCore::DEFINITION, guest_layout::Datum(0));
        f.put(0x7000 + 0x250, 1.0f32.to_bits());
        f.put(K_45DBC0, 1.0f32.to_bits());
        set_unit(&mut f, o, UnitPart::FLAGS, 1 << 23);
        set_unit(&mut f, o, UnitPart::CROUCH, crouch);
        (f, o)
    }

    #[test]
    fn halo_2s_crouch_step_moves_an_unstepped_biped_and_leaves_a_stepped_ones() {
        let (mut f, o) = crouching(0.25);
        block_on(post_update(&mut f, o));
        assert_eq!(unit(&f, o, UnitPart::CROUCH), 0.75, "Halo 2's step: half a second at 1 a second");

        // A registered step wrote its own crouch this tick (Halo 1's
        // `0x4c34c`): Halo 2's step is not added on top.
        let (mut f, o) = crouching(0.25);
        crate::biped::step_host::mark_stepped(o, Some([0.0; 3]));
        block_on(post_update(&mut f, o));
        assert_eq!(unit(&f, o, UnitPart::CROUCH), 0.25);
    }

    #[test]
    fn a_biped_with_no_component_only_clears_the_guard_bit() {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, NONE);
        set_part(&mut f, o, BipedPart::FLAGS, 0xff);
        block_on(post_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::FLAGS), 0x7f);
        assert!(f.log.is_empty());
    }

    #[test]
    fn a_kind_1_contact_holds_only_its_surface() {
        let mut f = Fake::default();
        let o = f.biped();
        f.put(0x2000 + 0x88, 0x3000);
        f.put(0x3000 + 4, (1 << 29) | 9);
        block_on(contact_switch(&mut f, o, UnitRow::at(0x2000), 0));
        assert_eq!(part(&f, o, BipedPart::GROUND_SURFACE), 9);
        assert_eq!(part(&f, o, BipedPart::GROUND_STRUCTURE), NONE);
        assert_eq!(part(&f, o, BipedPart::GROUND_OBJECT), NONE);
    }
}
