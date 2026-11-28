//! R2's answer (docs/graphics/retire-d3d-r2.md, "R2's answer"): on every
//! frame the bodies Rust models do not run.
//!
//! - **Particles** are not here: the walk `0x00175610` is answered whole
//!   by [`crate::native_particle_walk`], and a refused walk panics by name.
//! - **Contrails.** At `0x00042cf0`'s entry the ribbon is made in Rust
//!   ([`engine::contrail_ribbon`]), written where the builder writes it,
//!   and the builder returns its AL; the polygon handler's draw of it is
//!   the native effect path's.
//!
//! - **Stamps.** At `0x00174420`'s entry the outermost call is made in
//!   Rust ([`view_update`]) over the arena with the render's stamps on it
//!   ([`stamps::View`]); its stamps stay in [`stamps`], its other writes
//!   (the particle-model singletons, the sorted entries) are made in the
//!   guest, and the call returns.
//!
//! What the answer does not take keeps its guest body, counted
//! `scene_kept_15_<kind>_<cause>`: the model's refusal (`fault`, `simd`,
//! `x87`, `unbounded`, ...) or the native draw's (`refused`, `no_host`,
//! `declaration`, ...).

use engine::contrail_ribbon as cr;
use guest_layout::memory::GuestMemory;

use super::{count, sse_supported, stamps, view_update, with_gate};

/// Whether this call is the answer's: every call in a frame that reads.
/// One whose frame does not read keeps its body, `scene_kept_15_<kind>_frame`.
fn ours(m: &dyn GuestMemory, kind: &str) -> bool {
    let Ok(frame) = m.u32(view_update::FRAME) else {
        kept(kind, "frame");
        return false;
    };
    with_gate(|g| g.frame(frame));
    true
}

fn kept(kind: &str, cause: &str) {
    crate::native_layers::count_kept_as("", 15, kind, cause, 1);
}

/// Makes `writes` in the guest. The model read every byte first, so a
/// store does not fault; one that does is counted and the rest go on.
fn apply<'a>(m: &mut dyn GuestMemory, writes: impl IntoIterator<Item = (&'a u32, &'a u8)>) {
    for (&a, &b) in writes {
        if m.set_u8(a, b).is_err() {
            count("answer_fault", 1);
        }
    }
}

/// At `0x00174420`'s entry (`esp` its return address), on a frame the
/// answer takes. True when the call is made and returns (`ret 0x10`);
/// false runs the guest's body.
pub(super) fn view_update(m: &mut dyn GuestMemory, esp: u32, mxcsr: u32, cw: u16) -> bool {
    if !sse_supported(mxcsr) {
        kept("stamps", "mxcsr");
        return false;
    }
    let mut args = [0; 4];
    for (i, a) in (0..).zip(args.iter_mut()) {
        match m.u32(esp.wrapping_add(4 + 4 * i)) {
            Ok(v) => *a = v,
            Err(_) => {
                kept("stamps", "fault");
                return false;
            }
        }
    }
    let rest = stamps::with(|s| {
        let p = view_update::predict(&s.view(&*m)?, args, cw)?;
        let rest = s.keep(&*m, &p.writes)?;
        Ok::<_, view_update::Refusal>((rest, p.entries.len()))
    });
    match rest {
        Ok((rest, entries)) => {
            apply(m, &rest);
            count("answer_stamps", 1);
            count("stamps_entries_queued", entries as u64);
            true
        }
        Err(r) => {
            kept("stamps", r.name());
            false
        }
    }
}

/// At `0x00042cf0`'s entry (`esp` its return address). `Some(al)` when
/// the ribbon is written and the builder returns (`ret 0xc`); `None` runs
/// the guest's body.
pub(super) fn contrail(m: &mut dyn GuestMemory, esp: u32, mxcsr: u32, fcw: u16) -> Option<u8> {
    if !ours(&*m, "contrail") {
        return None;
    }
    let p = match cr::predict(&*m, esp, mxcsr, fcw) {
        Ok(p) => p,
        Err(e) => {
            kept("contrail", cr::refusal(e));
            return None;
        }
    };
    apply(m, &p.writes);
    if m.write(p.out, &p.vertices).is_err() {
        count("answer_fault", 1);
    }
    count("answer_contrails", 1);
    Some(p.ret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fixtures::world;
    use guest_layout::memory::FlatMemory;

    fn counter(name: &str) -> u64 {
        crate::native_layers::counters()
            .into_iter()
            .find(|(k, _)| *k == name)
            .map_or(0, |(_, v)| v)
    }

    /// The world with the emitter on and its register table the retail
    /// one.
    fn answering_world() -> FlatMemory {
        let mut m = world();
        m.set_u8(native_render::particles::EMIT_ENABLED, 1).unwrap();
        for (i, r) in [1u32, 2, 3, 4, 5, 6, 7, 8].into_iter().enumerate() {
            m.set_u32(native_render::particles::ATTRIBUTE_REGISTERS + 4 * i as u32, r).unwrap();
        }
        m
    }

    #[test]
    fn every_frame_is_the_answers_and_an_unread_frame_is_kept_by_name() {
        let mut m = answering_world();
        for frame in [64, 65, 128] {
            m.set_u32(view_update::FRAME, frame).unwrap();
            assert!(ours(&m, "particle"), "frame {frame}");
        }
        let unread = FlatMemory::new(0x0010_0000, 0x10);
        let before = counter("scene_kept_15_particle_frame");
        assert!(!ours(&unread, "particle"));
        assert_eq!(counter("scene_kept_15_particle_frame"), before + 1);
    }
}
