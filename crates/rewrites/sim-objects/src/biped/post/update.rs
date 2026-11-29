//! The biped post-physics update `dd990` (docs/engine/sim-world-design.md,
//! slice K3; the `bipd` descriptor's slot `+44`), over the step systems of
//! [`super`], the ground probe and the physics input.
//!
//! In order: the root `baf80`, the crouch step into a float, the ground
//! probe. Unless the root's body `+c1` bit 0 is set: the AI hook `1ec500`,
//! and when it answers, body `+349 |= 80` and outside network mode 4 (the
//! game globals `+c`) a damage packet from the matg's `+144` record `+28`.
//! The crouch height: when it answers, the root velocity less the height on
//! its `z`, set back (`b7740`), clamped (`1c4b00`), and above a squared
//! speed `[45dbdc]` the biped settles (`b9b90`) and wakes (`b7360`,
//! `bba20`). Body `+2c4` plus the step, clamped to `[0, [45dbc0]]`; `+349
//! &= f7`; the jump update; the component update `1d1c10`; unless either
//! answered, a set body `+c0` bit 6 ends the update. Then `+349 &= ef`, the
//! world position into body `+368`, the contact `+354..364` cleared unless
//! `+c1` bit 0; unparented with `+c0` bit 6, or in state 3 with `+404` set,
//! the physics input, the physics step `1e5a60` and, with its index in range
//! of the component's contacts (`+88`, `48` bytes each, `+8c` of them,
//! inclusive), the contact by its kind: a surface, an object through
//! `1efb40` and `1efd80`, a structure's surface, or the record's own object.
//! In state 1 with the output's bit 1, the landing update with the speed
//! `[+45c]` (plus the component's `+14` when `1cfdf0` answers); the contact
//! record's two vectors into body `+380` and `+374`, `1201a0` on the one at
//! `+374` (normalised, or the default at `[4687b0]`) and `+380` into the
//! position `+368`; the contact update with the output's object; body
//! `+348` bit 0 from the output's bit 0. Every exit clears body `+348` bit
//! 7.
//!
//! The record the physics step fills and the output block are guest frames
//! ([`BipedHost::frame`]); the output block overlays the root velocity's, as
//! retail's does.

use super::{
    BipedHost, K_45DBC0, NONE, contact_update, crouch_height, crouch_step, f, jump_update, landing_update, probe,
};
use super::input::physics_input;
use guest_layout::datum::layout::DATA;
use guest_layout::points;

/// `.rdata`: a squared speed.
const K_45DBDC: u32 = 0x0045_dbdc;
/// Holds the structure (BSP) whose `+144`, `+13c` the surface contact
/// reads.
const STRUCTURE: u32 = 0x004e_0348;
/// Holds the object-per-index table a kind-4 contact reads.
const CONTACT_OBJECTS: u32 = 0x0051_e9cc;
/// Holds the word `1201a0` takes in `ecx`: the vector it copies over one
/// too short to normalise.
const CONTACT_BASIS: u32 = 0x0046_87b0;
/// Network mode 4 (`[game globals + c]`), where no damage packet is sent.
const MODE_4: u8 = 4;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// Every exit: body `+348` bit 7 cleared.
fn exit(host: &mut impl BipedHost, b: u32) {
    let v = host.read8(at(b, 0x348)) & 0x7f;
    host.write8(at(b, 0x348), v);
}

fn clear_bits(host: &mut impl BipedHost, addr: u32, mask: u8) {
    let v = host.read8(addr) & mask;
    host.write8(addr, v);
}

/// `dd990 (object: stack 0)`.
pub async fn post_update<H: BipedHost>(host: &mut H, object: u32) {
    let b = host.body(object);
    let handle = host.read32(at(b, 0xb4));
    if handle == NONE {
        exit(host, b);
        return;
    }
    let data = host.read32(host.read32(points::PHYSICS_COMPONENTS.base).wrapping_add(DATA));
    let component = at(data, (handle & 0xffff).wrapping_mul(0xa0));
    let out = host.frame(16);
    let record = host.frame(0x60);

    let root = host.root(object).await;
    let root_body = host.body(root);
    let step = crouch_step(host, object).await;
    probe::ground_probe(host, object).await;
    if host.read8(at(root_body, 0xc1)) & 1 == 0 && host.ai_hook(object).await {
        let v = host.read8(at(b, 0x349)) | 0x80;
        host.write8(at(b, 0x349), v);
        let globals = host.read32(points::GAME_GLOBALS.base);
        if host.read8(at(globals, 0xc)) != MODE_4 {
            let matg = host.read32(host.read32(points::GLOBALS_TAG.base).wrapping_add(0x144));
            let effect = host.read32(at(matg, 0x28));
            host.damage_packet(object, effect).await;
        }
    }

    if let Some(height) = crouch_height(host, object).await {
        host.velocity_at(object, out).await;
        let z = f(host, at(out, 8)) - height;
        host.write32(at(out, 8), z.to_bits());
        host.set_velocity(object, out).await;
        host.clamp_velocity(object, out).await;
        let (x, y, z) = (f(host, out), f(host, at(out, 4)), f(host, at(out, 8)));
        if x * x + z * z + y * y > f(host, K_45DBDC) {
            host.settle(object).await;
            host.wake(object).await;
            host.wake_for_post(object).await;
        }
    }

    let fraction = step + f(host, at(b, 0x2c4));
    let one = f(host, K_45DBC0);
    let fraction = if 0.0 > fraction {
        0.0
    } else if fraction > one {
        one
    } else {
        fraction
    };
    host.write32(at(b, 0x2c4), fraction.to_bits());
    clear_bits(host, at(b, 0x349), 0xf7);

    let jumped = jump_update(host, object).await;
    let alive = host.component_update(component, object).await;
    if !alive && !jumped && (host.read8(at(b, 0xc0)) >> 6) & 1 != 0 {
        exit(host, b);
        return;
    }

    clear_bits(host, at(b, 0x349), 0xef);
    host.world_position(object, at(b, 0x368)).await;
    if host.read8(at(b, 0xc1)) & 1 == 0 {
        for offset in [0x354, 0x358, 0x35c, 0x360, 0x364] {
            host.write32(at(b, offset), NONE);
        }
    }
    let unparented = host.read32(at(b, 0x14)) == NONE;
    let input = (unparented && (host.read8(at(b, 0xc0)) >> 6) & 1 != 0)
        || (host.read8(at(b, 0x3dc)) == 3 && host.read32(at(b, 0x404)) != NONE);
    if !input {
        exit(host, b);
        return;
    }

    // The physics input's flag word: the crouch step's bits, the jump
    // update's answer in the low byte.
    let flag = (step.to_bits() & 0xffff_ff00) | u32::from(jumped);
    physics_input(host, object, record, flag).await;
    host.physics_step(record, out, at(b, 0x3dc)).await;

    let index = host.read32(at(out, 8));
    if host.read8(at(b, 0xc1)) & 1 == 0 && index != NONE {
        let count = host.read32(at(component, 0x8c)) as i32;
        if (index as i32) >= 0 && (index as i32) <= count {
            contact_switch(host, b, component, index).await;
        }
    }

    if host.read8(at(b, 0x3dc)) == 1 && host.read8(at(out, 4)) & 2 != 0 {
        let mut speed = f(host, at(b, 0x45c));
        if host.landing_gate(component, speed.to_bits()).await {
            speed = f(host, at(component, 0x14)) + speed;
        }
        landing_update(host, object, speed);
    }

    if index != NONE {
        let record = at(host.read32(at(component, 0x88)), index.wrapping_mul(0x48));
        for (from, to) in [(0x1c, 0x380), (0x28, 0x374)] {
            for i in 0..3 {
                let v = host.read32(at(record, from + 4 * i));
                host.write32(at(b, to + 4 * i), v);
            }
        }
        // `dded0`: `eax` is the second vector (`lea eax, [ebp+374h]`); the
        // first stays as the record holds it.
        let basis = host.read32(CONTACT_BASIS);
        host.contact_orient(at(b, 0x374), basis).await;
        let v = host.read8(at(b, 0x349)) | 0x10;
        host.write8(at(b, 0x349), v);
        for i in 0..3 {
            let v = host.read32(at(b, 0x380 + 4 * i));
            host.write32(at(b, 0x368 + 4 * i), v);
        }
    }

    let contact = host.read32(at(out, 12));
    contact_update(host, object, contact).await;
    if host.read8(at(out, 4)) & 1 == 0 {
        clear_bits(host, at(b, 0x348), 0xfe);
    } else {
        let v = host.read16(at(b, 0x348)) | 1;
        host.write16(at(b, 0x348), v);
    }
    exit(host, b);
}

/// The five contact words `+354..364` in retail's order for a kind.
fn contact_words(host: &mut impl BipedHost, b: u32, words: [(u32, u32); 5]) {
    for (offset, v) in words {
        host.write32(at(b, offset), v);
    }
}

/// The contact record `index` of the component, by its kind (bits 29 to 31
/// of its word `+4`; its two fields are bits 16 to 28 and 0 to 15): 1 a
/// surface index alone, 4 an object through the per-index table and its
/// model's part surfaces (`1efb40`, then the shape `1efd80` answers), 5 a
/// structure surface; any other kind, and none, take the record's own
/// object `+18` when it is in the world (body `+4` bit 22).
async fn contact_switch<H: BipedHost>(host: &mut H, b: u32, component: u32, index: u32) {
    let record = at(host.read32(at(component, 0x88)), index.wrapping_mul(0x48));
    let word = host.read32(at(record, 4));
    if word != NONE {
        let (a, bb) = ((word >> 16) & 0x1fff, word & 0xffff);
        match word >> 29 {
            1 => {
                contact_words(host, b, [(0x35c, NONE), (0x354, bb), (0x360, NONE), (0x364, NONE), (0x358, NONE)]);
                return;
            }
            4 => {
                if object_surface(host, b, record, a, bb).await {
                    return;
                }
            }
            5 => {
                let structure = host.read32(STRUCTURE);
                let records = host.read32(at(structure, 0x144));
                let clusters = host.read32(at(structure, 0x13c));
                let cluster = (host.read16(at(at(records, bb.wrapping_mul(0x58)), 0x34)) as i16 as i32 as u32).wrapping_mul(0xc8);
                let t = host.read32(at(at(clusters, cluster), 0xb4));
                let t = host.read32(at(t, 0xc));
                let table = host.read32(at(t, 0x2c));
                let flagged = host.read8(at(at(table, a.wrapping_mul(8)), 4)) & 1 != 0;
                host.write32(at(b, 0x35c), bb);
                if !flagged {
                    host.write32(at(b, 0x354), a);
                    host.write32(at(b, 0x360), NONE);
                    host.write32(at(b, 0x364), NONE);
                    host.write32(at(b, 0x358), NONE);
                }
                return;
            }
            _ => {}
        }
    }
    own_object(host, b, record);
}

/// Kind 4: whether the contact took the object's part surface.
async fn object_surface<H: BipedHost>(host: &mut H, b: u32, record: u32, a: u32, bb: u32) -> bool {
    let object = host.read32(host.read32(CONTACT_OBJECTS).wrapping_add(bb.wrapping_mul(4)));
    if object == NONE {
        return false;
    }
    let body = host.body(object);
    if (host.read32(at(body, 4)) >> 0x16) & 1 == 0 {
        return false;
    }
    let definition = host.tag_data(host.read32(body));
    let model = host.tag_data(host.read32(at(definition, 0x38)));
    let parts = host.read32(at(model, 0x74));
    let part = at(parts, (a & 0x1f) << 4);
    let surfaces = host.read32(at(part, 0xc));
    let high = u32::from(host.read8(at(part, 4)));
    let low = u32::from(host.read8(at(at(surfaces, ((a >> 5) & 0xff).wrapping_mul(8)), 5)));
    let key = ((high << 8) | low) << 16;
    let Some(shape) = host.contact_shape(object, key).await else {
        return false;
    };
    let surface = host.read32(at(record, 0xc));
    let table = host.read32(at(shape, 0x2c));
    if host.read8(at(at(table, surface.wrapping_mul(8)), 4)) & 1 != 0 {
        return false;
    }
    contact_words(host, b, [(0x35c, NONE), (0x360, object), (0x364, key), (0x354, surface), (0x358, NONE)]);
    true
}

/// The record's own object, when it is in the world.
fn own_object(host: &mut impl BipedHost, b: u32, record: u32) {
    let object = host.read32(at(record, 0x18));
    if object == NONE {
        return;
    }
    let body = host.body(object);
    if (host.read32(at(body, 4)) >> 0x16) & 1 == 0 {
        return;
    }
    contact_words(host, b, [(0x35c, NONE), (0x360, object), (0x354, NONE), (0x364, NONE), (0x358, NONE)]);
}

#[cfg(test)]
mod tests {
    use super::super::super::fake::{Fake, block_on};
    use super::super::input::STATE_TABLE;
    use super::*;

    #[test]
    fn a_contact_normalises_the_vector_at_374_and_the_position_takes_the_one_at_380() {
        // State 3 with `+404` set runs the physics input and step; the
        // step's output (all zero here) names contact 0.
        let mut f = Fake { body: 0x1000, ..Default::default() };
        let b = 0x1000;
        f.put(b + 0xb4, 0xe300_0005);
        f.write8(b + 0x3dc, 3);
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
        f.write8(b + 0x348, 0x80);

        block_on(post_update(&mut f, 1));

        let orient: Vec<&String> = f.log.iter().filter(|l| l.starts_with("contact_orient")).collect();
        assert_eq!(orient, [&format!("contact_orient({:#x}, 0x469000)", b + 0x374)], "dded0: eax = &body[+374]");
        for i in 0..3 {
            assert_eq!(f.read32(b + 0x380 + 4 * i), 0x10 + i);
            assert_eq!(f.read32(b + 0x374 + 4 * i), 0x20 + i);
            assert_eq!(f.read32(b + 0x368 + 4 * i), 0x10 + i, "the position is the vector at +380");
        }
        assert_eq!(f.read8(b + 0x349) & 0x10, 0x10);
        assert_eq!(f.read8(b + 0x348) & 0x80, 0, "every exit clears bit 7");
    }
}
