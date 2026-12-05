//! The cinematic depth of field (docs/rewrites/native-render/post/native-depth-of-field.md):
//! what a script's `cinematic_screen_effect_set_depth_of_field` leaves in
//! the screen-effect record and what the frame then draws from it, as pure
//! functions for the native renderer to draw it in the game's place.
//!
//! (Code, `h2 disasm`.) The record `[0x005093e0]` ([`RECORD`], `0x3fc`
//! bytes, made by `0x0001fbb0`). The script call `0x0001fc30` (focus in
//! XMM0, then three words per side on the stack) stores, from `+0xd8`:
//!
//! | Offset | Holds |
//! |---|---|
//! | `+0xd8` | the focus distance, floored at 0 |
//! | `+0xdc`, `+0xe0` | the near blur from and to |
//! | `+0xe4`, `+0xe8` | the near blend's start (the clock `[0x004858a0]`) and end (start plus the duration) |
//! | `+0xec`, `+0xf0`, `+0xf4`, `+0xf8` | the same for the far blur |
//!
//! A side's words are written only when its duration (the third stack
//! word of the side) is not negative. The frame's update `0x0001fd20`
//! (`render_bridge::fade_record`) blends each side `(clock - start) / (end
//! - start)`, clamped to 0..1, and leaves the live state at `+0x3c` (set
//! when either blur is above 0), `+0x40` the focus, `+0x44` the near blur,
//! `+0x48` the far blur: [`State`].
//!
//! The draw is the end of the scene wrapper `0x00013680`: with the state set,
//! the focus above 0, no view kind 5..7 (`0x00016ac0`) and a full-screen
//! single view (`0x00022710`) the guest renders the scene in two halves
//! split at the focus (the depth clip `[0x00485adc]`, `[0x00485ae0]` set by
//! `0x00013450` to the focus over the far plane times `[0x0045dd40]`,
//! [`focus_depth`]), then `0x00021a80(near, far, focus)` blurs and
//! composites each side with a blur above 0 (`0x00021c07`, `0x00021e44`):
//! a one-tap down-sample into a target of its own, `0x000211a0` on it,
//! the side's blur as the step count, scale 1.0, growth 0, then a blend of
//! the result over the view by the constant colour [`weight`].

use crate::glow::{BlurArgs, constant};
use crate::light_constants::Error;
use guest_layout::memory::GuestMemory;

/// The targets `0x00021a80` blurs in: the down-sample's (`0x00021c02`,
/// the quad draw's first word) and the blur's other buffer (`0x00021c14`),
/// 320 by 240 (the glow's 7 and 8 are 160 by 120).
pub const TARGET_DOWN: u32 = 5;
pub const TARGET_OTHER: u32 = 6;
/// The screen-effect record's pointer.
pub const RECORD: u32 = 0x0050_93e0;
/// The live state's offsets ([`State`]).
pub const ACTIVE: u32 = 0x3c;
pub const FOCUS: u32 = 0x40;
pub const NEAR: u32 = 0x44;
pub const FAR: u32 = 0x48;
/// The view kind, and the view's far plane `0x00013450` scales the focus
/// by.
pub const VIEW_KIND: u32 = 0x0048_5898;
pub const FAR_CLIP: u32 = 0x0048_5ad8;
/// The depth scale of the clip range (24 bits, a float).
pub const DEPTH_SCALE: u32 = 0x0045_dd40;
/// The composite weight's exponent (a double, 0.33 as a float: the bytes
/// `0x3fd51eb860000000`).
pub const WEIGHT_EXPONENT: u32 = 0x0045_e500;

/// The live depth of field `0x0001fd20` leaves in the record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub focus: f32,
    pub near: f32,
    pub far: f32,
}

/// The state the frame reads; `None` with no record, `+0x3c` clear or a
/// focus not above 0 (`0x00013701..0x00013710`), and for a view kind
/// 5..=7 (`0x00016ac0`).
pub fn read(mem: &dyn GuestMemory) -> Result<Option<State>, Error> {
    let at = mem.u32(RECORD)?;
    if at == 0 || mem.u8(at + ACTIVE)? == 0 {
        return Ok(None);
    }
    let focus = mem.f32(at + FOCUS)?;
    if !(focus > 0.0) {
        return Ok(None);
    }
    if (5..=7).contains(&(mem.u32(VIEW_KIND)? as i32)) {
        return Ok(None);
    }
    Ok(Some(State { focus, near: mem.f32(at + NEAR)?, far: mem.f32(at + FAR)? }))
}

/// `0x000222d0`'s blend constant for a side whose blur is `amount`
/// (`0x00021c48..0x00021ce0`): the blur held to 1, raised to the
/// image's exponent ([`WEIGHT_EXPONENT`], 0.33), held to 0..1.
pub fn weight(mem: &dyn GuestMemory, amount: f32) -> Result<f32, Error> {
    let exponent = f64::from_bits(u64::from(mem.u32(WEIGHT_EXPONENT)?) | u64::from(mem.u32(WEIGHT_EXPONENT + 4)?) << 32);
    let held = if amount > 1.0 { 1.0 } else { amount };
    Ok((f64::from(held).powf(exponent) as f32).clamp(0.0, 1.0))
}

/// `0x00013450`'s split: the focus over the far plane times the depth
/// scale, held to `0..scale`, in the image's single precision. The near
/// half is the depth at or below it, the far half at or above.
pub fn focus_depth(focus: f32, far: f32, scale: f32) -> f32 {
    let v = focus * (1.0 / far) * scale;
    if 0.0 > v {
        0.0
    } else if v > scale {
        scale
    } else {
        v
    }
}

/// One side the draw blurs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    /// The side's blur (`0x0001fd20`'s `+0x44` or `+0x48`).
    pub amount: f32,
    /// The composite's blend constant ([`weight`]).
    pub weight: f32,
    /// `0x000211a0`'s arguments for the side's blur: the down-sample as
    /// the source, the step count the blur, scale 1.0, growth 0.
    pub blur: BlurArgs,
}

/// What one frame draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub state: State,
    /// The split in depth-clip units ([`focus_depth`]).
    pub split: f32,
    /// The side nearer than the focus, drawn first.
    pub near: Option<Side>,
    /// The side beyond it.
    pub far: Option<Side>,
}

fn side(mem: &dyn GuestMemory, amount: f32) -> Result<Option<Side>, Error> {
    if !(amount > 0.0) {
        return Ok(None);
    }
    Ok(Some(Side {
        amount,
        weight: weight(mem, amount)?,
        blur: BlurArgs {
            source: TARGET_DOWN,
            steps: amount.to_bits(),
            scale: mem.u32(constant::ONE)?,
            growth: 0,
            dest: TARGET_OTHER,
            other: u32::MAX,
            last: u32::MAX,
        },
    }))
}

/// `0x00021a80`'s draw for the frame: `None` when the state does not read
/// ([`read`]) or neither side's blur is above 0 (`0x00021a89..0x00021a97`).
pub fn plan(mem: &dyn GuestMemory) -> Result<Option<Plan>, Error> {
    let Some(state) = read(mem)? else { return Ok(None) };
    let (near, far) = (side(mem, state.near)?, side(mem, state.far)?);
    if near.is_none() && far.is_none() {
        return Ok(None);
    }
    let split = focus_depth(state.focus, mem.f32(FAR_CLIP)?, mem.f32(DEPTH_SCALE)?);
    Ok(Some(Plan { state, split, near, far }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const AT: u32 = 0x0060_0000;

    fn world(active: bool, focus: f32, near: f32, far: f32) -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        m.set_u32(RECORD, AT).unwrap();
        m.set_u8(AT + ACTIVE, u8::from(active)).unwrap();
        m.set_f32(AT + FOCUS, focus).unwrap();
        m.set_f32(AT + NEAR, near).unwrap();
        m.set_f32(AT + FAR, far).unwrap();
        m.set_u32(constant::ONE, 1.0f32.to_bits()).unwrap();
        // The double 0x3fd51eb860000000.
        m.set_u32(WEIGHT_EXPONENT, 0x6000_0000).unwrap();
        m.set_u32(WEIGHT_EXPONENT + 4, 0x3fd5_1eb8).unwrap();
        m.set_f32(FAR_CLIP, 100.0).unwrap();
        m.set_f32(DEPTH_SCALE, 16_777_215.0).unwrap();
        m.set_u32(VIEW_KIND, 0).unwrap();
        m
    }

    /// 01b_spacestation's `x02_01_dof`, the cinematic of Johnson's "Relax,
    /// would ya?" line (`x02_0050_jon`): `(cinematic_screen_effect_set_depth_of_field
    /// 0.85 0.0 0.0 0.0 0.5 0.5 0.0)`. 0.85 focus, no near blur, a far
    /// blur of 0.5.
    #[test]
    fn the_relax_would_ya_shot_blurs_the_far_half_only() {
        let m = world(true, 0.85, 0.0, 0.5);
        let plan = plan(&m).unwrap().expect("a far blur draws");
        assert_eq!(plan.state, State { focus: 0.85, near: 0.0, far: 0.5 });
        assert!(plan.near.is_none(), "a near blur of 0 draws nothing");
        let far = plan.far.expect("the far side");
        assert_eq!(far.amount, 0.5);
        // 0.5 ** 0.33 under the image's exponent (0.33000001311302185).
        assert!((far.weight - 0.7955).abs() < 1e-3, "{}", far.weight);
        assert_eq!(far.blur.source, TARGET_DOWN);
        assert_eq!(far.blur.dest, TARGET_OTHER);
        assert_eq!(f32::from_bits(far.blur.steps), 0.5, "the blur is the step count");
        assert_eq!(f32::from_bits(far.blur.scale), 1.0);
        assert_eq!(far.blur.growth, 0);
        // The focus 0.85 over a 100 far plane, in 24-bit clip units.
        assert_eq!(plan.split, 0.85 * (1.0 / 100.0) * 16_777_215.0);
    }

    /// `x02_07_dof_01`: a rack focus from a near blur of 1 to 0.5 with a far
    /// blur 0 to 1, the blurs the 0x1fd20 blend leaves mid-way.
    #[test]
    fn both_sides_draw_near_first_and_a_full_blur_has_full_weight() {
        let m = world(true, 1.5, 1.0, 0.75);
        let plan = plan(&m).unwrap().unwrap();
        assert_eq!(plan.near.unwrap().weight, 1.0, "1 ** 0.33 is 1");
        assert!(plan.far.unwrap().weight < 1.0);
        let over = world(true, 1.5, 4.0, 0.0);
        let side = plan_of(&over).near.unwrap();
        assert_eq!(side.weight, 1.0, "a blur above 1 holds to 1 for the weight");
        assert_eq!(f32::from_bits(side.blur.steps), 4.0, "and keeps its steps");
    }

    fn plan_of(m: &FlatMemory) -> Plan {
        plan(m).unwrap().unwrap()
    }

    #[test]
    fn the_gates_of_the_scene_wrapper() {
        assert_eq!(plan(&world(false, 0.85, 0.5, 0.5)).unwrap(), None, "+0x3c clear");
        assert_eq!(plan(&world(true, 0.0, 0.5, 0.5)).unwrap(), None, "no focus");
        assert_eq!(plan(&world(true, 0.85, 0.0, 0.0)).unwrap(), None, "no blur on either side");
        let mut m = world(true, 0.85, 0.5, 0.5);
        m.set_u32(RECORD, 0).unwrap();
        assert_eq!(plan(&m).unwrap(), None, "no record");
        for kind in [5, 6, 7] {
            let mut m = world(true, 0.85, 0.5, 0.5);
            m.set_u32(VIEW_KIND, kind).unwrap();
            assert_eq!(plan(&m).unwrap(), None, "view kind {kind}");
        }
    }

    #[test]
    fn the_split_is_held_to_the_depth_scale() {
        assert_eq!(focus_depth(500.0, 100.0, 16_777_215.0), 16_777_215.0);
        assert_eq!(focus_depth(-1.0, 100.0, 16_777_215.0), 0.0);
    }
}
