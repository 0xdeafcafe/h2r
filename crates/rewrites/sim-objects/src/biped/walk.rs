//! The biped's walking move `e4450` (docs/rewrites/sim-world/sim-world-design.md, slice
//! K3): the landing that is running as the biped walks, over the biped's
//! record and the update's three-word request record.

use super::state::animation_block;
use super::{BipedHost, part, set_part};
use crate::BipedPart;
use crate::anim_channels::block;

/// The split-screen record's pointer (`[510c50]`): its byte `+5` hides the
/// impact.
pub const SPLIT_SCREEN: u32 = 0x0051_0c50;
/// The impact's kind and the weight (one) `e4d90` takes.
pub const IMPACT_KIND: u32 = 5;
/// The request words `+4` takes: the four that end a waiting landing early,
/// and the landing-name answers.
pub const ENDING: [u32; 4] = [0x0a00_0014, 0x0900_0015, 0x0900_0016, 0x0a00_0017];
pub const NAME_WALK: u32 = 0x0d00_003f;
pub const NAME_LAND: u32 = 0x0900_06b2;
pub const REQUEST_PROBE: u32 = 0x0700_0101;
pub const ANSWER_ONE: u32 = 0x0900_0020;
pub const ANSWER_ZERO: u32 = 0x0900_001f;

/// The landing finished: its kind all ones, its phase and ticks zero.
fn finish<H: BipedHost>(host: &mut H, object: u32) {
    set_part(host, object, BipedPart::LANDING_KIND, 0xffff);
    set_part(host, object, BipedPart::LANDING_PHASE, 0);
    set_part(host, object, BipedPart::LANDING_TICKS, 0);
}

/// `e4450 (object: stack 0, record: stack 1)`; `ret 8`.
///
/// The landing phase counts up (a signed byte). The landing is finished
/// when the phase reaches its ticks; otherwise, with kind 0 and the
/// request's word `+4` one of [`ENDING`], when the phase has reached half the
/// ticks (an arithmetic shift). Unless the split-screen record hides it, an
/// impact (`e4d90`, kind 5, weight one) follows when the phase is 1 or when
/// the phase equals what it would be clamped to (the larger of the ticks, and
/// the smaller of one and the phase). A landing still running ends the move;
/// otherwise the request's word `+4` is the walk's animation: the landing's
/// name when the animation block's name is [`NAME_WALK`] or [`NAME_LAND`]
/// and `10f340` allows it, else by kind 1 or 0 its two answers.
pub async fn walk_move<H: BipedHost>(host: &mut H, object: u32, record: u32) {
    let phase = part(host, object, BipedPart::LANDING_PHASE).wrapping_add(1) as i8;
    let ticks = part(host, object, BipedPart::LANDING_TICKS) as i8;
    set_part(host, object, BipedPart::LANDING_PHASE, phase as u8);
    let clamped = if phase >= ticks { i32::from(phase).min(1) } else { i32::from(ticks) };
    let equal = clamped == i32::from(phase);
    if phase >= ticks {
        finish(host, object);
    }
    if part(host, object, BipedPart::LANDING_KIND) == 0 && ENDING.contains(&host.read32(record.wrapping_add(4))) {
        let half = (part(host, object, BipedPart::LANDING_TICKS) as i8) >> 1;
        if (part(host, object, BipedPart::LANDING_PHASE) as i8) >= half {
            finish(host, object);
        }
    }
    let split = host.read32(SPLIT_SCREEN);
    let hidden = split != 0 && host.read8(split.wrapping_add(5)) != 0;
    if !hidden && (part(host, object, BipedPart::LANDING_PHASE) == 1 || equal) {
        host.fall_impact(object, IMPACT_KIND, 1.0f32.to_bits()).await;
    }
    if part(host, object, BipedPart::LANDING_KIND) == 0xffff {
        return;
    }
    let name = host.rec(object).body_u32(animation_block(host, object) + block::NAME_B);
    if (name == NAME_WALK || name == NAME_LAND) && host.animation_ready(object, REQUEST_PROBE, NAME_LAND).await {
        host.write32(record.wrapping_add(4), NAME_LAND);
        return;
    }
    match part(host, object, BipedPart::LANDING_KIND) {
        1 => host.write32(record.wrapping_add(4), ANSWER_ONE),
        0 => host.write32(record.wrapping_add(4), ANSWER_ZERO),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use crate::ObjectCore;

    /// A biped whose landing is `kind`, at `phase` of `ticks`; the request
    /// record at `0x8000`.
    fn landing(kind: u16, phase: u8, ticks: u8) -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_part(&mut f, o, BipedPart::LANDING_KIND, kind);
        set_part(&mut f, o, BipedPart::LANDING_PHASE, phase);
        set_part(&mut f, o, BipedPart::LANDING_TICKS, ticks);
        super::super::set_core(&mut f, o, ObjectCore::ANIMATION_MANAGER, 0x200);
        (f, o)
    }

    #[test]
    fn a_landing_that_reaches_its_ticks_finishes_and_hits_on_phase_one() {
        let (mut f, o) = landing(3, 0, 1);
        block_on(walk_move(&mut f, o, 0x8000));
        assert_eq!(part(&f, o, BipedPart::LANDING_KIND), 0xffff);
        assert_eq!(part(&f, o, BipedPart::LANDING_PHASE), 0);
        assert_eq!(f.log, [format!("fall_impact({o:#x}, 5, 0x3f800000)")]);
    }

    #[test]
    fn a_running_landing_counts_up_with_no_impact_before_its_first_phase() {
        let (mut f, o) = landing(1, 1, 9);
        f.put(0x8000 + 4, 0);
        block_on(walk_move(&mut f, o, 0x8000));
        assert_eq!(part(&f, o, BipedPart::LANDING_PHASE), 2);
        assert!(f.log.iter().all(|l| !l.starts_with("fall_impact")), "{:?}", f.log);
        assert_eq!(f.read32(0x8004), ANSWER_ONE, "kind 1 answers the first name");
    }

    #[test]
    fn a_waiting_landing_ends_at_half_its_ticks_on_an_ending_request() {
        let (mut f, o) = landing(0, 3, 8);
        f.put(0x8000 + 4, ENDING[2]);
        block_on(walk_move(&mut f, o, 0x8000));
        assert_eq!(part(&f, o, BipedPart::LANDING_KIND), 0xffff, "4 reaches 8 / 2");
        let (mut f, o) = landing(0, 2, 8);
        f.put(0x8000 + 4, ENDING[0]);
        block_on(walk_move(&mut f, o, 0x8000));
        assert_eq!(part(&f, o, BipedPart::LANDING_KIND), 0, "3 is under 4");
        assert_eq!(f.read32(0x8004), ANSWER_ZERO);
    }

    #[test]
    fn the_split_screen_record_hides_the_impact() {
        let (mut f, o) = landing(3, 0, 1);
        f.put(SPLIT_SCREEN, 0x9000);
        f.write8(0x9005, 1);
        block_on(walk_move(&mut f, o, 0x8000));
        assert!(f.log.is_empty());
    }
}
