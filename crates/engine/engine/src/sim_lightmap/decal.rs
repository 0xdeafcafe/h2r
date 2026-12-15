//! The decal shade `0x000d47d0` (`surface_shade`, stdcall `ret 4`, EAX the
//! colour's output, the placement pushed) over the lightmap store
//! (docs/engine/sim-effects/decal-builder-port.md, "Interfaces";
//! docs/engine/wide-geometry.md, "What the guest keeps"). Emit
//! (`sim_effects::decal_build::emit`) asks it for a tag of layer 0 or 1
//! through `DecalShade`.
//!
//! The lifted body: the default colour `[[0x004686d4]+4]` into the output;
//! with a lightmap (`[0x004e0344]` set), the structure hit `0x0014ac60`
//! under the placement (`DECAL_CREATE`'s collision result) into a `0x38`-byte
//! hit in its frame, and when that resolves a triangle, the sample
//! `0x000d16d0` ([`super::sample::lightmap_sample`]) into the output. AL is
//! 0 on every path (`xor al,al` at `0x000d481b`), so the builder never reads
//! the colour and emit's shade stays 1; the colour is still the lifted
//! body's, for a differential.
//!
//! | Map | The surface | The answer |
//! |---|---|---|
//! | retail | `0x0014ac60` on the placement's record ([`super::object`]'s `structure_hit`) | the lifted body's |
//! | wide | `0x0014ac60` on the placement's record, its wide hit naming the leaf and plane and the `wgeo` lit block the run (`structure_hit`'s wide arm; docs/engine/wide-geometry.md, "Lightmap leaf runs") | the lifted body's, over the store's wide sections; a placement J kept no wide hit for (a copied record) is a named gap with the default colour |
//!
//! `0x0014ac60` writes its frame and the hit, and reads a byte of its frame
//! it may not have set (`[esp+0x12]` at `0x0014ae25`), so they are guest
//! memory at retail's addresses below the shade's ESP, as for the object
//! sample.

use sim_effects::decal_build::emit::Shade;

use super::object::structure_hit;
use super::sample::lightmap_sample;
use super::store::Store;
use super::view::View;
use crate::light_constants::Fpu;
use crate::sim_native::Memory;
use runtime::GuestFault;

/// `surface_shade`.
pub const SURFACE_SHADE: u32 = 0x000d_47d0;
/// A pointer to a record whose `+4` is the default colour, three floats.
pub const DEFAULT: u32 = 0x0046_86d4;
/// The active lightmap tag.
const LIGHTMAP: u32 = 0x004e_0344;
/// The return address of `0x0014ac60`'s call at `0x000d4803`.
const RET_STRUCTURE_HIT: u32 = 0x000d_4808;
/// The hit sits at `[esp+4]` of the shade's frame: `sub esp,0x38`, then a
/// push, below the return address.
const HIT_BELOW: u32 = 0x38;
/// `0x0014ac60`'s return address: the frame, one push, two arguments.
const CALL_BELOW: u32 = 0x48;

/// Where the shade is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Under {
    /// A retail map: the placement's record at guest `placement`, with the
    /// shade's ESP at its entry (its return address there, the placement's
    /// pointer above) as retail's call at `0x00180fca` would leave it.
    Retail { esp: u32, placement: u32 },
    /// A wide map: as [`Under::Retail`], the placement's record holding the
    /// wide hit J kept for it this tick.
    Wide { esp: u32, placement: u32 },
}

/// `0x000d47d0`.
pub fn surface_shade<M: Memory>(g: &mut M, store: &Store, fpu: Fpu, under: Under) -> Result<Shade, GuestFault> {
    let colour = default_colour(g)?;
    let unlit = Shade { colour, lit: false };
    let (esp, placement) = match under {
        Under::Retail { esp, placement } => (esp, placement),
        Under::Wide { esp, placement } => {
            if g.u32(LIGHTMAP)? != 0 && !kept_wide_hit(g, placement)? {
                return logging::gap!(
                    Ok(unlit),
                    "decal shade: J kept no wide hit for the placement at {placement:#x} (a copied record) to find its lightmap triangle by (docs/engine/wide-geometry.md, Lightmap leaf runs); the default colour"
                );
            }
            (esp, placement)
        }
    };
    if g.u32(LIGHTMAP)? == 0 {
        return Ok(unlit);
    }
    let hit = esp.wrapping_sub(HIT_BELOW);
    let entry = esp.wrapping_sub(CALL_BELOW);
    if !structure_hit(g, store, fpu, [entry, RET_STRUCTURE_HIT, placement, hit])? {
        return Ok(unlit);
    }
    let sampled = lightmap_sample(&View::new(&*g, store), hit)?;
    Ok(Shade { colour: sampled.unwrap_or(colour), lit: false })
}

/// Whether J kept a wide hit for the record at `record` this tick
/// (`[[0x510c54] + 8]`, as J keys it).
fn kept_wide_hit<M: Memory>(g: &M, record: u32) -> Result<bool, GuestFault> {
    let time = g.u32(guest_layout::points::GAME_TIME.base)?;
    let tick = if time == 0 { 0 } else { g.u32(time.wrapping_add(8))? };
    Ok(sim_collision::wide_level::hit_of(record, tick).is_some())
}

/// `0x000d47d6..0x000d47ed`:`[[0x004686d4]+4]`, three floats.
pub fn default_colour<M: Memory>(g: &M) -> Result<[u32; 3], GuestFault> {
    let at = g.u32(DEFAULT)?.wrapping_add(4);
    Ok([g.u32(at)?, g.u32(at.wrapping_add(4))?, g.u32(at.wrapping_add(8))?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_lightmap::sample::BSP;

    /// Guest memory from 0, 6 MiB, so the globals sit where the guest has them.
    struct Flat(Vec<u8>);

    impl Memory for Flat {
        fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), GuestFault> {
            let o = addr as usize;
            match self.0.get(o..o + dst.len()) {
                Some(b) => {
                    dst.copy_from_slice(b);
                    Ok(())
                }
                None => Err(GuestFault {
                    addr,
                    len: dst.len(),
                    access: runtime::guest::Access::Read,
                    reason: runtime::guest::FaultReason::Unmapped,
                }),
            }
        }

        fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), GuestFault> {
            let o = addr as usize;
            self.0[o..o + src.len()].copy_from_slice(src);
            Ok(())
        }
    }

    const FPU: Fpu = Fpu { mxcsr: 0x1f80, x87_control: 0x027f };
    const DEFAULTS: u32 = 0x0010_0000;
    const PLACEMENT: u32 = 0x0011_0000;
    const ESP: u32 = 0x0018_0000;

    fn world() -> Flat {
        let mut m = Flat(vec![0; 0x60_0000]);
        m.set_u32(DEFAULT, DEFAULTS).unwrap();
        for (i, c) in [0.25f32, 0.5, 0.75].into_iter().enumerate() {
            m.set_u32(DEFAULTS + 4 + 4 * i as u32, c.to_bits()).unwrap();
        }
        m
    }

    fn default() -> [u32; 3] {
        [0.25f32, 0.5, 0.75].map(f32::to_bits)
    }

    /// No lightmap: the default colour, AL 0, no structure hit made (the
    /// stack below the shade is not written).
    #[test]
    fn no_lightmap_gives_the_default_colour_unlit() {
        let mut m = world();
        let shade = surface_shade(&mut m, &Store::empty(), FPU, Under::Retail { esp: ESP, placement: PLACEMENT }).unwrap();
        assert_eq!(shade, Shade { colour: default(), lit: false });
        assert_eq!(m.u32(ESP - CALL_BELOW).unwrap(), 0);
    }

    /// A lightmap but a structure hit that resolves nothing (its cluster's
    /// section is not resident): the default colour, AL 0. The call's
    /// return address and arguments are where `0x000d4803` pushes them.
    #[test]
    fn an_unresolved_hit_gives_the_default_colour_unlit() {
        let mut m = world();
        m.set_u32(LIGHTMAP, 0x0012_0000).unwrap();
        m.set_u32(BSP, 0x0013_0000).unwrap();
        // A structure hit (kind 1) on leaf 0 whose cluster's block has no
        // section: `0x0012de70` answers not resident.
        m.set_u32(PLACEMENT, 1).unwrap();
        m.set_u32(PLACEMENT + 0x3c, u32::MAX).unwrap();
        m.set_u32(0x0013_0000 + 0x30, 0x0014_0000).unwrap();
        m.set_u32(0x0013_0000 + 0xa0, 0x0015_0000).unwrap();
        m.set_u32(0x0015_0000 + 0x28, u32::MAX).unwrap();
        let shade = surface_shade(&mut m, &Store::empty(), FPU, Under::Retail { esp: ESP, placement: PLACEMENT }).unwrap();
        assert_eq!(shade, Shade { colour: default(), lit: false });
        let entry = ESP - CALL_BELOW;
        assert_eq!(
            [m.u32(entry).unwrap(), m.u32(entry + 4).unwrap(), m.u32(entry + 8).unwrap()],
            [RET_STRUCTURE_HIT, PLACEMENT, ESP - HIT_BELOW]
        );
    }

    /// On a wide map, a placement J kept no wide hit for is a named gap that
    /// answers the default colour. Under `H2_GAPS=panic` (every xtask run)
    /// the gap panics.
    #[test]
    fn a_wide_placement_with_no_wide_hit_is_a_gap_with_the_default_colour() {
        let result = std::panic::catch_unwind(|| {
            let mut m = world();
            m.set_u32(LIGHTMAP, 0x0012_0000).unwrap();
            surface_shade(&mut m, &Store::empty(), FPU, Under::Wide { esp: ESP, placement: PLACEMENT }).unwrap()
        });
        match result {
            Ok(shade) => assert_eq!(shade, Shade { colour: default(), lit: false }),
            Err(e) => {
                let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                assert!(text.contains("J kept no wide hit for the placement"), "{text}");
            }
        }
    }
}
