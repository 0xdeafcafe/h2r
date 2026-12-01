//! A guest particle as a GPU particle system's birth (docs/graphics/retire-d3d-r2.md,
//! "R2's particle mirror"). The guest owns the particle; each frame its
//! state at the callback `0x00224550` becomes a [`Spawn`] at its own age,
//! and the system is those births alone
//! ([`crate::particle_compute::GpuParticles::mirror`]). Pure.
//!
//! | Guest | [`Spawn`] |
//! |---|---|
//! | the callback's `position` | `position`; `velocity` zero (nothing integrates) |
//! | input 1 (age) | `age` |
//! | input 0 (life, age over lifetime) | `lifetime` = age / life; life 0 is an unbounded lifetime |
//! | inputs 2, 3, 14, 15 | `random` (`particle_definition::INPUT_LANES`) |
//! | input 11 (the spin phase `+0x38`, wrapped) | `spin`; `spin_rate` zero (nothing turns) |
//! | the callback's `axis` (particle `+0x28`) | `axis`, which orientations 1 and 2 lay the quad on |
//! | inputs 4 to 10, 12, 13 | `guest` (`particle_system::HELD_INPUTS`), which the definition's held lanes read |
//! | particle `+0x14` (u32) | `words`: bit 0 flips u, `+0x16` bit 0 flips v, `+0x16` picks the sequence |
//! | particle `+0x3c`, red in bits 16..23 | `tint`, red in the low byte |
//!
//! The callback's `tint` and `size` arguments are the system's
//! (`Definition::tint`, `size_scale`), so a [`Key`] groups the particles
//! one system draws.

use crate::particle_system::{Definition, GUEST, HELD_INPUTS, NO_INPUT, Spawn, flag, orientation};

/// The particles one system draws together: one definition and bitmap,
/// one callback `tint` and `size` (their bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub definition: u32,
    pub bitmap: u32,
    pub tint: [u32; 4],
    pub size: u32,
}

/// Why a particle is not mirrored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// `0x0023ea80`'s program class (definition `+4`) is past the three
    /// the draw lays out (`particle_system::orientation`: programs 7 to 9
    /// of the `particle` `vrtx`). The disc's tags use 0 to 2.
    Orientation(u16),
}

impl Refused {
    /// The refusal's name, with the class for an orientation
    /// (`orientation_<class>`: the `prt3`'s `+4`, 3 or 4, else
    /// `orientation_other`), so a log line and a count say which one.
    pub fn name(self) -> &'static str {
        match self {
            Refused::Orientation(3) => "orientation_3",
            Refused::Orientation(4) => "orientation_4",
            Refused::Orientation(_) => "orientation_other",
        }
    }
}

/// Whether a particle of a definition with program class `class` has a
/// mirror. (Flag `0x180`'s tint scale, `0x0045dbb4` times `0x0045dc0c`, is
/// the definition's: `particle_definition::Image::tint_scale`.)
pub fn check(class: u16) -> Result<(), Refused> {
    if u32::from(class) >= orientation::COUNT {
        return Err(Refused::Orientation(class));
    }
    Ok(())
}

/// The birth for a particle with the cached `inputs` of its block, at
/// `position` with the callback's `axis`, with its `+0x14` `words` and
/// `+0x3c` packed tint. `id` is the particle's address.
///
/// `cached` is the block's mask of inputs that hold a value
/// (`Emitted::cached`). A definition whose properties do not read input 1
/// (its `+0x98` mask lacks bit 1, as `hyperspace_ripple_expanding`'s does)
/// never has it cached, and the slot holds the block's old bytes
/// (`0xe1640001`, -2.6e20, on 05a): taken as the age they make a negative
/// lifetime, which the GPU reads as life 0. Nothing reads the age then, so
/// it is the life and the lifetime one: the GPU's life, age over lifetime,
/// is the guest's input 0 either way.
pub fn spawn(inputs: &[f32; 16], cached: u32, position: [f32; 3], axis: [f32; 3], words: u32, packed: u32, id: u32) -> Spawn {
    let life = inputs[0];
    let (age, lifetime) = if cached & 2 == 0 {
        (if life > 0.0 { life } else { 0.0 }, 1.0)
    } else if life > 0.0 {
        (inputs[1], inputs[1] / life)
    } else {
        (inputs[1], f32::INFINITY)
    };
    Spawn {
        position,
        lifetime,
        velocity: [0.0; 3],
        id,
        random: [inputs[2], inputs[3], inputs[14], inputs[15]],
        words,
        tint: ((packed >> 16) & 0xff) | (packed & 0xff00) | ((packed & 0xff) << 16),
        age,
        spin: inputs[11],
        spin_rate: 0.0,
        axis,
        guest: std::array::from_fn(|k| HELD_INPUTS.get(k).map_or(0.0, |&i| inputs[i as usize])),
    }
}

/// Whether a held lane of `definition` that its baked curve covers only
/// over 0..1 (`Held::bounded`) holds a value of `spawn` outside 0..1 (or
/// NaN): the curve is then not the guest's, and the system is refused
/// for the frame (`held_beyond_the_curve`).
pub fn beyond_the_curve(definition: &Definition, spawn: &Spawn) -> bool {
    let h = &definition.held;
    h.lanes.iter().enumerate().any(|(k, &lane)| {
        h.bounded & 1 << k != 0
            && lane != NO_INPUT
            && spawn.guest.get(lane as usize).is_none_or(|v| !(0.0..=1.0).contains(v))
    })
}

const _: () = assert!(HELD_INPUTS.len() <= GUEST);

/// `definition` as the system of `key` draws it: the callback's tint and
/// size scale, and no movement. The definition's own `tint` rgb is its
/// particle-tint scale (`Image::tint_scale`, one without flag `0x180`),
/// which multiplies the callback's.
pub fn owned(definition: &Definition, key: &Key) -> Definition {
    let t = key.tint.map(f32::from_bits);
    Definition {
        tint: [t[0], t[1] * definition.tint[1], t[2] * definition.tint[2], t[3] * definition.tint[3]],
        size_scale: f32::from_bits(key.size),
        gravity: [0.0; 3],
        drag: 0.0,
        ..*definition
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_particle_becomes_a_birth_at_its_own_age_with_its_lanes_and_tint() {
        let mut inputs = [0.0; 16];
        inputs[0] = 0.25;
        inputs[1] = 1.5;
        inputs[2] = 0.1;
        inputs[3] = 0.2;
        inputs[14] = 0.3;
        inputs[15] = 0.4;
        inputs[11] = 0.75;
        let s = spawn(&inputs, 0xffff, [1.0, 2.0, 3.0], [0.0, 0.5, 2.0], 0x0003_0001, 0x00aa_bbcc, 0x4c_1000);
        assert_eq!(s.age, 1.5);
        assert_eq!(s.lifetime, 6.0, "life is age over lifetime");
        assert_eq!(s.random, [0.1, 0.2, 0.3, 0.4], "inputs 2, 3, 14, 15");
        assert_eq!((s.spin, s.spin_rate), (0.75, 0.0), "input 11, not turned");
        assert_eq!(s.tint, 0x00cc_bbaa, "red moves to the low byte");
        assert_eq!((s.words, s.id, s.velocity), (0x0003_0001, 0x4c_1000, [0.0; 3]));
        assert_eq!(s.axis, [0.0, 0.5, 2.0], "the callback's axis, as it is");
    }

    #[test]
    fn the_guest_inputs_the_gpu_lacks_ride_with_the_birth() {
        let inputs: [f32; 16] = std::array::from_fn(|i| i as f32 * 0.5);
        let s = spawn(&inputs, 0xffff, [0.0; 3], [0.0; 3], 0, 0, 1);
        assert_eq!(s.guest, [2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 6.0, 6.5, 0.0, 0.0, 0.0], "inputs 4 to 10, 12, 13");
    }

    #[test]
    fn a_bounded_lane_outside_0_to_1_is_beyond_the_curve() {
        use crate::particle_system::Held;
        let mut d: Definition = bytemuck::Zeroable::zeroed();
        d.held = Held { lanes: [0, 1, NO_INPUT, NO_INPUT], bounded: 0b01, _pad: [0; 3] };
        let with = |a: f32, b: f32| {
            let mut s = Spawn::default();
            s.guest[0] = a;
            s.guest[1] = b;
            s
        };
        assert!(!beyond_the_curve(&d, &with(0.0, 7.0)), "lane 1 is not bounded");
        assert!(!beyond_the_curve(&d, &with(1.0, 0.0)), "1 is on the curve");
        assert!(beyond_the_curve(&d, &with(1.5, 0.0)));
        assert!(beyond_the_curve(&d, &with(-0.25, 0.0)));
        assert!(beyond_the_curve(&d, &with(f32::NAN, 0.0)));
        d.held.bounded = 0;
        assert!(!beyond_the_curve(&d, &with(1.5, 0.0)), "a holding function covers any value");
    }

    #[test]
    fn an_uncached_age_is_not_read_so_the_life_survives_junk_in_its_slot() {
        // 05a's `hyperspace_ripple_expanding`: mask `0x4805`, input 1 never cached.
        let mut inputs = [0.0; 16];
        inputs[0] = 0.5;
        inputs[1] = f32::from_bits(0xe164_0001);
        let s = spawn(&inputs, 0x4805, [0.0; 3], [0.0; 3], 0, 0, 1);
        assert!(s.lifetime > 0.0 && s.age.is_finite());
        assert_eq!(s.age / s.lifetime, 0.5, "the GPU's life is input 0");
        let held = spawn(&inputs, 0x4807, [0.0; 3], [0.0; 3], 0, 0, 1);
        assert_eq!(held.age, inputs[1], "a cached age is the guest's");
    }

    #[test]
    fn a_particle_at_life_zero_has_an_unbounded_lifetime_so_its_life_reads_zero() {
        let s = spawn(&[0.0; 16], 0xffff, [0.0; 3], [0.0; 3], 0, 0, 1);
        assert_eq!((s.age, s.lifetime), (0.0, f32::INFINITY));
        assert_eq!(s.age / s.lifetime, 0.0);
    }

    #[test]
    fn the_three_drawn_classes_mirror() {
        for class in 0..3 {
            assert_eq!(check(class), Ok(()), "programs 7 to 9");
        }
        assert_eq!(check(3), Err(Refused::Orientation(3)));
    }

    #[test]
    fn an_orientation_refusal_names_its_class() {
        assert_eq!(Refused::Orientation(3).name(), "orientation_3");
        assert_eq!(Refused::Orientation(4).name(), "orientation_4");
        assert_eq!(Refused::Orientation(2).name(), "orientation_other", "a drawn class is never refused");
        assert_eq!(Refused::Orientation(9).name(), "orientation_other");
    }

    #[test]
    fn the_system_takes_the_callbacks_tint_and_size_and_does_not_move() {
        let d = Definition { gravity: [0.0, 0.0, -9.8], drag: 0.5, tint: [1.0; 4], ..bytemuck::Zeroable::zeroed() };
        let key = Key { definition: 1, bitmap: 2, tint: [0.5f32, 1.0, 0.25, 0.75].map(f32::to_bits), size: 2.0f32.to_bits() };
        let o = owned(&d, &key);
        assert_eq!((o.tint, o.size_scale, o.gravity, o.drag), ([0.5, 1.0, 0.25, 0.75], 2.0, [0.0; 3], 0.0));
    }

    #[test]
    fn the_definitions_particle_tint_scale_multiplies_the_callbacks_colour_not_its_alpha() {
        let d = Definition { tint: [1.0, 2.0, 2.0, 2.0], ..bytemuck::Zeroable::zeroed() };
        let key = Key { definition: 1, bitmap: 2, tint: [0.5f32, 1.0, 0.25, 0.75].map(f32::to_bits), size: 1f32.to_bits() };
        assert_eq!(owned(&d, &key).tint, [0.5, 2.0, 0.5, 1.5]);
    }
}
