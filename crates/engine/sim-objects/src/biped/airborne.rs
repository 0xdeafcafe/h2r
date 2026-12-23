//! The airborne move `e40d0` (docs/engine/sim-world/sim-world-design.md, slice K3),
//! over the biped's record and the update's three-word request record. The
//! random draws are the image's generator; the angle's sine and cosine and the
//! scalings run on the `x87` model under the game's control word, in retail's
//! operand order (`projectile_hit::fpu`).

use super::state::animation_block;
use super::{BipedHost, NONE, core, object_definition, set_core};
use crate::anim_channels::block;
use crate::projectile_hit::fpu::Fpu;
use guest_layout::{Off, points};
use sim_tags::generated::layout::Bipd;
use x87::abi::arith_op;

/// `[4e7408]`: the address of the generator's word.
const RNG: u32 = 0x004e_7408;
/// `[45dc50]` (the draw's scale), `[45e620]`, `[4123ec]` (the strength's
/// scale and offset), `[43f17c]` (the angle's turn).
const K_DRAW: u32 = 0x0045_dc50;
const K_STRENGTH_SCALE: u32 = 0x0045_e620;
const K_STRENGTH_OFFSET: u32 = 0x0041_23ec;
const K_TURN: u32 = 0x0043_f17c;
/// `[44ae88]`: the speed above which the jitter is along the vertical.
const K_SPEED: u32 = 0x0044_ae88;
/// `[45dbd8]`: the length a cross vector must exceed.
const K_LENGTH: u32 = 0x0045_dbd8;
/// `[4687b0]`: the address of the reference vector.
const REFERENCE: u32 = 0x0046_87b0;
/// `[510c54]`: the address of the tick record, whose `+4` is the tick's seconds.
const TICK: u32 = 0x0051_0c54;
/// The animation names the jitter applies to, and the record words.
const JITTER_NAMES: [u32; 2] = [0x0e00_0038, 0x0a00_0040];
const KEEP_NAMES: [u32; 2] = [0x0a00_003e, 0x0d00_003f];
const NAME_KEEP: u32 = 0x0d00_003f;
const NAME_FALL: u32 = 0x0800_001e;
/// The body's float fields the jitter reads (`+7c`, `+80`, `+84`: the
/// forward and up directions' last three) and adds to (`+94`, `+98`, `+9c`).
const DIRECTION: [u32; 3] = [0x7c, 0x80, 0x84];
const VELOCITY: [u32; 3] = [0x94, 0x98, 0x9c];
/// The network mode (`[[4e6948]+c]`) that skips the seat exit.
const MODE_4: u8 = 4;
/// The channels block's second name: its first word, word `+6` and the name `+8`.
const CHANNEL_NAME: usize = 0x9c;

fn field(host: &impl BipedHost, object: u32, at: u32) -> f32 {
    f32::from_bits(core(host, object, Off::<u32>::new(at)))
}

/// `10f8f0 (object: eax) -> eax`: the name of the unit's second channel
/// (channels block `+9c`: its word `+8`), none when the channel has no name
/// (`+0` all ones) or `+6` is all ones.
pub fn channel_name(host: &impl BipedHost, object: u32) -> u32 {
    let channels = usize::try_from(i16::from_ne_bytes(core(host, object, Off::<u16>::new(0x33e)).to_ne_bytes()))
        .unwrap_or_else(|_| panic!("biped airborne move: the biped has no channels block"));
    let r = host.rec(object);
    let at = channels + CHANNEL_NAME;
    if r.body_u32(at) == NONE || r.body_u16(at + 6) == 0xffff { NONE } else { r.body_u32(at + 8) }
}

/// One draw of the generator (`imul eax, 19660Dh; add eax, 3C6EF35Fh; shr
/// eax, 10h`), stored back.
fn draw(host: &mut impl BipedHost) -> u32 {
    let at = host.read32(RNG);
    let v = host.read32(at).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    host.write32(at, v);
    v >> 16
}

/// The jitter of a falling biped: a strength of one draw (`fild`, scale,
/// scale, offset, stored as `f32`), a direction (the cross product of the body's
/// direction and the reference vector, normalised, when the up speed is below
/// `[44ae88]` and the cross is long enough, else the cosine and sine of an
/// angle of a second draw and zero), and the product of the tick's seconds and
/// the strength along it, added to the body's three velocity words.
async fn jitter<H: BipedHost>(host: &mut H, object: u32) {
    let mut x = Fpu::new();
    x.ld_int(draw(host) as i32);
    x.op_mem(arith_op::MUL, host.read32(K_DRAW));
    x.op_mem(arith_op::MUL, host.read32(K_STRENGTH_SCALE));
    x.op_mem(arith_op::ADD, host.read32(K_STRENGTH_OFFSET));
    let strength = f32::from_bits(x.store(true));

    let [d0, d1, d2] = DIRECTION.map(|o| field(host, object, o));
    let mut along = None;
    if f32::from_bits(host.read32(K_SPEED)) > d2 {
        let v = host.read32(REFERENCE);
        let [v0, v1, v2] = [0, 4, 8].map(|o| f32::from_bits(host.read32(v.wrapping_add(o))));
        let cross = [d1 * v2 - v1 * d2, v0 * d2 - d0 * v2, v1 * d0 - d1 * v0];
        let frame = host.frame(12);
        for (i, w) in cross.into_iter().enumerate() {
            host.write32(frame.wrapping_add(4 * i as u32), w.to_bits());
        }
        let length = f32::from_bits(host.normalize(frame).await);
        if length > f32::from_bits(host.read32(K_LENGTH)) {
            along = Some([0, 4, 8].map(|o| f32::from_bits(host.read32(frame.wrapping_add(o)))));
        }
    }
    let [c0, c1, c2] = along.unwrap_or_else(|| {
        let mut x = Fpu::new();
        x.ld_int(draw(host) as i32);
        x.op_mem(arith_op::MUL, host.read32(K_DRAW));
        x.op_mem(arith_op::MUL, host.read32(K_TURN));
        x.ld_st(0);
        x.cos();
        let c = f32::from_bits(x.store(true));
        x.sin();
        let s = f32::from_bits(x.store(true));
        [c, s, 0.0]
    });
    let seconds = f32::from_bits(host.read32(host.read32(TICK).wrapping_add(4)));
    let scale = seconds * strength;
    for (offset, c) in VELOCITY.into_iter().zip([c0, c1, c2]) {
        let v = c * scale + field(host, object, offset);
        set_core(host, object, Off::<u32>::new(offset), v.to_bits());
    }
}

/// `e40d0 (object: stack 0, record: stack 1)`; `ret 8`. Outside network
/// mode 4 the seat's exit test (`e3700`) runs. With the definition's `+1f0`
/// bit 3 set: when the unit's second channel plays one of [`JITTER_NAMES`]
/// the velocity is jittered ([`jitter`]), then the state 3 turn (`e3910`)
/// runs. Last the request record's second word is [`NAME_KEEP`] while the
/// animation block's name (`+7c`) is one of [`KEEP_NAMES`], else [`NAME_FALL`].
pub async fn airborne_move<H: BipedHost>(host: &mut H, object: u32, record: u32) {
    let definition = object_definition::<Bipd>(host, object);
    let at = animation_block(host, object);
    if host.read8(host.read32(points::GAME_GLOBALS.base).wrapping_add(0xc)) != MODE_4 {
        host.seat_exit(object).await;
    }
    if (host.read32(definition.addr_of(Bipd::BIPD_FLAGS)) >> 3) & 1 != 0 {
        if JITTER_NAMES.contains(&channel_name(host, object)) {
            jitter(host, object).await;
        }
        host.state3_turn(object).await;
    }
    let name = host.rec(object).body_u32(at + block::NAME_B);
    let word = if KEEP_NAMES.contains(&name) { NAME_KEEP } else { NAME_FALL };
    host.write32(record.wrapping_add(4), word);
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use super::super::set_core;
    use crate::ObjectCore;

    fn world() -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::ANIMATION_MANAGER, 0x200);
        set_core(&mut f, o, Off::<u16>::new(0x33e), 0x300);
        f.put(points::GAME_GLOBALS.base, 0x6000);
        f.write8(0x600c, 4);
        (f, o)
    }

    #[test]
    fn a_definition_without_the_bit_only_sets_the_record() {
        let (mut f, o) = world();
        f.rec_mut(o).set_body_u32(0x200 + block::NAME_B, 0x0a00_003e);
        block_on(airborne_move(&mut f, o, 0x8000));
        assert_eq!(f.read32(0x8004), NAME_KEEP);
        assert!(f.log.is_empty(), "mode 4 skips the seat exit: {:?}", f.log);
        f.rec_mut(o).set_body_u32(0x200 + block::NAME_B, 1);
        block_on(airborne_move(&mut f, o, 0x8000));
        assert_eq!(f.read32(0x8004), NAME_FALL);
    }

    #[test]
    fn a_channel_with_no_name_is_none() {
        let (mut f, o) = world();
        f.rec_mut(o).set_body_u32(0x300 + CHANNEL_NAME, NONE);
        assert_eq!(channel_name(&f, o), NONE);
        f.rec_mut(o).set_body_u32(0x300 + CHANNEL_NAME, 5);
        f.rec_mut(o).set_body_u16(0x300 + CHANNEL_NAME + 6, 0xffff);
        assert_eq!(channel_name(&f, o), NONE);
        f.rec_mut(o).set_body_u16(0x300 + CHANNEL_NAME + 6, 1);
        f.rec_mut(o).set_body_u32(0x300 + CHANNEL_NAME + 8, 0x0e00_0038);
        assert_eq!(channel_name(&f, o), 0x0e00_0038);
    }
}
