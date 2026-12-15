//! What a vehicle definition holds of Halo 2's vehicle body, and whether
//! that is enough for Halo 2's update to drive it
//! (docs/engine/sim-objects/object-update-bodies-units.md, "The vehicle
//! body a definition needs"). Read from the definition's words, so the
//! vehicle update, the contact filter and the agent API's drive read all
//! answer from one rule; it names no game.
//!
//! | What Halo 2 reads | Where (E) | Without it |
//! |---|---|---|
//! | the wheel phantom: one sphere per friction point, sphere `i` for point `i` | physics creation builds it from `phantom_shapes[0]` (`+0x38` sets, `+0x60 + 0x90 n` each, `+0xc` spheres; `0x1d5776..0x1d5808`, at the component's `+0x98`); the friction loop casts it once (`0x1821d0` at `0x2067b8`) and reads result `i` for point `i` (`0x2067dd`, `0x207ab0`) | every result stays "no contact" (`0x182229`): no point touches the ground, no spring, no grip; the body rests on its hull |
//! | the box phantom, for anti-gravity points | `0x205510` copies the box when the element count is non-zero and flags bit 0 is set; `0x1d58ff` builds it at the component's `+0x9c` | the hover loop skips each point's lift (`0x2063e6`) |
//! | a powered seat | the unit update raises the driver's power at body `+0x25c` from `unit +0x1b8` (`0xc5f85`); the hover type scales thrust and lift by it (`0xf3055`, `0xf401e`, `0xf40ea`), the fighter its thrust (`0xf51cf`, `0xf5a91`) | the power stays 0: no thrust, no lift |
//! | at most 16 friction points | the friction loop's result buffer holds 16 (`0x206786..0x20679b`) | the cast writes past it |

/// `vehi +0x1f0`: the vehicle type (`i16`).
pub const TYPE: u32 = 0x1f0;
/// `unit +0x1b8`: the powered seats' count.
pub const POWERED_SEATS: u32 = 0x1b8;
/// `vehi +0x2e8`: the anti-gravity points' count.
pub const ANTI_GRAVITY_POINTS: u32 = 0x2e8;
/// `vehi +0x2f0`: the friction points' count.
pub const FRICTION_POINTS: u32 = 0x2f0;
/// `vehi +0x2f8`: the phantom elements' count; `+0x2fc` their address.
pub const PHANTOM_SHAPES: u32 = 0x2f8;
/// A phantom element's sphere sets (`+0x38`), flags (`+0x3c`, bit 0 the
/// box), first set (`+0x60`) and a set's stride and sphere count (`+0xc`).
pub const PHANTOM_SETS: u32 = 0x38;
pub const PHANTOM_FLAGS: u32 = 0x3c;
pub const PHANTOM_FIRST_SET: u32 = 0x60;
pub const PHANTOM_SET_STRIDE: u32 = 0x90;
pub const PHANTOM_SET_SPHERES: u32 = 0xc;
/// The sets an element holds and the spheres a set holds.
pub const MAX_SETS: u32 = 4;
pub const MAX_SET_SPHERES: u32 = 8;
/// The friction points the friction loop has results for.
pub const MAX_FRICTION_POINTS: u32 = 16;

/// A definition's vehicle body counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Halo2Body {
    /// The vehicle type.
    pub kind: i16,
    pub friction_points: u32,
    pub anti_gravity_points: u32,
    /// The wheel phantom's spheres: every set's of the first element, each
    /// set at most [`MAX_SET_SPHERES`].
    pub phantom_spheres: u32,
    /// The first element's box is built (flags bit 0, `0x205510`).
    pub phantom_box: bool,
    pub powered_seats: u32,
}

impl Halo2Body {
    /// The counts of the definition at `definition`, its words read by
    /// `word` (a 32-bit little-endian read); `None` when a read fails.
    pub fn read(word: impl Fn(u32) -> Option<u32>, definition: u32) -> Option<Self> {
        let at = |o: u32| word(definition.checked_add(o)?);
        let count = |o: u32| at(o).map(|c| if (c as i32) < 0 { 0 } else { c });
        let mut body = Self {
            kind: at(TYPE)? as u16 as i16,
            friction_points: count(FRICTION_POINTS)?,
            anti_gravity_points: count(ANTI_GRAVITY_POINTS)?,
            powered_seats: count(POWERED_SEATS)?,
            ..Self::default()
        };
        if count(PHANTOM_SHAPES)? > 0 {
            let element = at(PHANTOM_SHAPES + 4)?;
            let e = |o: u32| word(element.checked_add(o)?);
            let sets = e(PHANTOM_SETS)?;
            let sets = if (sets as i32) < 0 { 0 } else { sets.min(MAX_SETS) };
            for n in 0..sets {
                let spheres = e(PHANTOM_FIRST_SET + n * PHANTOM_SET_STRIDE + PHANTOM_SET_SPHERES)?;
                body.phantom_spheres += if (spheres as i32) < 0 { 0 } else { spheres.min(MAX_SET_SPHERES) };
            }
            body.phantom_box = e(PHANTOM_FLAGS)? & 1 != 0;
        }
        Some(body)
    }

    /// Whether Halo 2's update can drive the vehicle on this body (module
    /// docs): every friction point has its phantom sphere and is within
    /// the loop's results; a tread or wheeled vehicle has friction points;
    /// a boat, plane, hover vehicle or flier has a powered seat and, with
    /// anti-gravity points, the box. A turret (6), or an unknown type, has
    /// no drive to run: no.
    pub fn complete(&self) -> bool {
        let points = self.friction_points <= MAX_FRICTION_POINTS && self.phantom_spheres >= self.friction_points;
        match self.kind {
            0 | 1 => self.friction_points > 0 && points,
            2..=5 => points && self.powered_seats > 0 && (self.anti_gravity_points == 0 || self.phantom_box),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const DEF: u32 = 0x1000;
    const ELEMENT: u32 = 0x4000;

    fn memory(words: &[(u32, u32)]) -> impl Fn(u32) -> Option<u32> {
        let m: HashMap<u32, u32> = words.iter().copied().collect();
        move |a| Some(m.get(&a).copied().unwrap_or(0))
    }

    fn body(kind: u32, friction: u32, lift: u32, seats: u32, sets: &[u32], flags: u32) -> Halo2Body {
        let mut w = vec![
            (DEF + TYPE, kind),
            (DEF + FRICTION_POINTS, friction),
            (DEF + ANTI_GRAVITY_POINTS, lift),
            (DEF + POWERED_SEATS, seats),
            (DEF + PHANTOM_SHAPES, 1),
            (DEF + PHANTOM_SHAPES + 4, ELEMENT),
            (ELEMENT + PHANTOM_SETS, sets.len() as u32),
            (ELEMENT + PHANTOM_FLAGS, flags),
        ];
        for (n, s) in sets.iter().enumerate() {
            w.push((ELEMENT + PHANTOM_FIRST_SET + n as u32 * PHANTOM_SET_STRIDE + PHANTOM_SET_SPHERES, *s));
        }
        Halo2Body::read(memory(&w), DEF).unwrap()
    }

    #[test]
    fn a_wheeled_or_tread_vehicle_needs_a_phantom_sphere_per_friction_point() {
        // The retail warthog: four points, one set of four, flags 3.
        assert!(body(1, 4, 0, 1, &[4], 3).complete());
        // The retail scorpion: twelve points as eight and four.
        let scorpion = body(0, 12, 0, 1, &[8, 4], 3);
        assert_eq!(scorpion.phantom_spheres, 12);
        assert!(scorpion.complete());
        // A refit with the turret's element: no sets, so no contacts.
        assert!(!body(1, 4, 0, 0, &[], 0).complete());
        assert!(!body(1, 4, 0, 1, &[3], 3).complete());
        assert!(!body(1, 0, 0, 1, &[], 3).complete());
        // Past the loop's sixteen results.
        assert!(!body(0, 17, 0, 1, &[8, 8, 1], 3).complete());
        // A set holds eight at most, the element four sets.
        assert_eq!(body(0, 0, 0, 0, &[9, 8, 8, 8, 8], 3).phantom_spheres, 32);
    }

    #[test]
    fn a_hover_vehicle_or_flier_needs_a_powered_seat_and_the_box_for_its_lift() {
        // The retail ghost: three lift points, flags 1, no spheres.
        assert!(body(4, 0, 3, 1, &[], 1).complete());
        assert!(!body(4, 0, 3, 0, &[], 1).complete(), "no powered seat");
        assert!(!body(4, 0, 3, 1, &[], 2).complete(), "no box");
        assert!(!body(4, 2, 3, 1, &[], 1).complete(), "friction points with no spheres");
        // The retail banshee: no points, no phantom.
        assert!(body(5, 0, 0, 1, &[], 0).complete());
        assert!(!body(5, 0, 0, 0, &[], 0).complete());
        // A turret has no drive.
        assert!(!body(6, 0, 0, 1, &[], 0).complete());
    }

    #[test]
    fn a_definition_with_no_phantom_element_reads_none() {
        let w = memory(&[(DEF + TYPE, 1), (DEF + FRICTION_POINTS, 4), (DEF + POWERED_SEATS, 1)]);
        let b = Halo2Body::read(w, DEF).unwrap();
        assert_eq!((b.phantom_spheres, b.phantom_box), (0, false));
        assert!(!b.complete());
        assert_eq!(Halo2Body::read(|_| None, DEF), None);
    }
}
