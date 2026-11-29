//! `x::coll`: collision (`0x11b....`), as the AI calls it.

use super::call_mem;
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// Where a point is in the level: a leaf (none when outside), a cluster and a bsp.
#[derive(Clone, Copy)]
pub struct Location {
    pub leaf: u32,
    pub cluster: i16,
    pub bsp: i16,
}

/// `11bed0` (`esi` a pointer to two words, written: the leaf, then the cluster and bsp; `edx` a
/// pointer to the point's three floats): the point's location. With no bsp loaded (`[0x4686c4]` is
/// -1) the callee is not called and the location is none, -1, -1.
pub fn f11bed0(cx: &mut AiCx, point: [f32; 3]) -> Location {
    if cx.ai.word_4686c4 == -1 {
        return Location { leaf: u32::MAX, cluster: -1, bsp: -1 };
    }
    let bits = point.map(f32::to_bits);
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 2])), Some(Mem::new(Slot::Reg(Reg::Edx), &bits))];
    call_mem(cx, 0x11bed0, &[], &[], &mut mem);
    let out = mem[0].expect("the block comes back");
    Location { leaf: out.words[0], cluster: out.words[1] as u16 as i16, bsp: (out.words[1] >> 16) as u16 as i16 }
}
