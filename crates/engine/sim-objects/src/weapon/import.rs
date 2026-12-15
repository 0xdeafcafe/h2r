//! `ff5f0 (object: stack 0, name: stack 1, value out: stack 2, active out:
//! stack 3) -> al`; `ret 10`: the `weap` level's function import (slot
//! `+4c` of the descriptor, also called directly by the unit import `c6b90`
//! for the held weapon), as retail computes it
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Type function imports").
//!
//! A binary search on the name (signed compares against the string IDs in
//! the instruction bytes, read from the loaded image) picks one value: a
//! body float, a barrel's float (body `+1b4`/`+1b8` + `34 × i`, definition
//! `+2d0` the barrel count), a trigger's value (`102070`, definition `+2c8`
//! count, `+2cc` records of `40` bytes, body `+20c` states of `0c` bytes),
//! the maximum over barrels and triggers, a magazine's fraction or a digit
//! of its rounds (body `+22c` words of `10` bytes, definition `+2c0` count,
//! `+2c4` records of `5c` bytes), a body flag as 0 or 1, or a multiplayer
//! value (`162b10`, `162b70`). Most values are clamped to `[0, 1]`
//! (`ffc16`). A recognised name stores the value at `[stack 2]` and "value
//! above zero" at `[stack 3]` and answers `eax` 1; an unknown name answers
//! `al` 0 over what `eax` held (the tag table, or the name's difference
//! from a string ID) and stores nothing.
//!
//! **Frame.** Retail pushes `ecx`, `ebx`, `ebp`, `esi` and `edi` (`E` the
//! entry `ESP`, `E-4`..`E-14`) and keeps the definition over the saved
//! `ecx`; the maximum overwrites the name's argument slot (`E+8`) with the
//! trigger count and reads it back each trigger. The kernel writes the same
//! words and makes its guest calls below `E-14`, with `xmm2` the value so
//! far, `xmm3` zero and `xmm4` one, as retail's registers hold them.
//!
//! The float arithmetic is scalar SSE in retail's operand order ([`Sse`]).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::sse::Sse;

/// The guest functions the kernel calls.
pub mod call {
    /// A trigger's value `(object: eax, trigger: stack 0) -> xmm0`; `ret 4`.
    pub const TRIGGER_VALUE: u32 = 0x0010_2070;
    /// `(object: ecx) -> al`; `ret`.
    pub const FLAG_10CF50: u32 = 0x0010_cf50;
    /// The multiplayer gate `(object: ecx) -> al`; `ret`.
    pub const MP_GATE: u32 = 0x0016_2b10;
    /// The multiplayer value `(object: stack 0) -> xmm0`; `ret 4`.
    pub const MP_VALUE: u32 = 0x0016_2b70;
}

/// The guest functions [`weapon_import`] calls, in a call list.
pub const GUEST_CALLS: &[u32] = &[call::TRIGGER_VALUE, call::FLAG_10CF50, call::MP_GATE, call::MP_VALUE];

/// The image's globals and constants the kernel reads.
pub mod addr {
    /// The object array global; data at `+44`, `0c`-byte headers.
    pub const OBJECTS: u32 = 0x004e_0300;
    /// The tag entries global; `10`-byte entries, the definition at `+8`.
    pub const TAGS: u32 = 0x004e_3b44;
    /// A global whose byte `+82`, when set, answers zero for `NAME_FF66D`.
    pub const GLOBAL_4DE2F4: u32 = 0x004d_e2f4;
    /// The game globals; `+8` the game mode (2 multiplayer).
    pub const GAME_GLOBALS: u32 = 0x004e_6948;
    /// Game time; `+8` the tick (i32).
    pub const GAME_TIME: u32 = 0x0051_0c54;
    /// One (f32).
    pub const ONE: u32 = 0x0045_dbc0;
    /// The scale of the byte at body `+175` (f32).
    pub const BYTE_SCALE: u32 = 0x0045_dbb4;
    /// One tenth (f32), the rounds digits' scale.
    pub const TENTH: u32 = 0x0045_dc68;
}

/// The imm32 of each `cmp esi, imm` (or `sub eax, imm`): the string IDs the
/// name is compared with, at the address each is read.
pub mod name {
    pub const FF632: u32 = 0x000f_f632;
    pub const FF649: u32 = 0x000f_f649;
    pub const FF655: u32 = 0x000f_f655;
    pub const FF661: u32 = 0x000f_f661;
    pub const FF66D: u32 = 0x000f_f66d;
    pub const FF7B2: u32 = 0x000f_f7b2;
    pub const FF7C4: u32 = 0x000f_f7c4;
    pub const FF7CE: u32 = 0x000f_f7ce;
    pub const FF7D6: u32 = 0x000f_f7d6;
    pub const FF7DE: u32 = 0x000f_f7de;
    pub const FF82D: u32 = 0x000f_f82d;
    pub const FF835: u32 = 0x000f_f835;
    pub const FF8D8: u32 = 0x000f_f8d8;
    pub const FF8E2: u32 = 0x000f_f8e2;
    pub const FF8EE: u32 = 0x000f_f8ee;
    pub const FF8F6: u32 = 0x000f_f8f6;
    pub const FF90C: u32 = 0x000f_f90c;
    pub const FF918: u32 = 0x000f_f918;
    pub const FF955: u32 = 0x000f_f955;
    pub const FF977: u32 = 0x000f_f977;
    pub const FF9A1: u32 = 0x000f_f9a1;
    pub const FF9D2: u32 = 0x000f_f9d2;
    pub const FFA17: u32 = 0x000f_fa17;
    pub const FFA29: u32 = 0x000f_fa29;
    pub const FFA31: u32 = 0x000f_fa31;
    pub const FFA39: u32 = 0x000f_fa39;
    pub const FFA8A: u32 = 0x000f_fa8a;
    pub const FFAB3: u32 = 0x000f_fab3;
    pub const FFAFE: u32 = 0x000f_fafe;
    pub const FFB37: u32 = 0x000f_fb37;
    pub const FFB43: u32 = 0x000f_fb43;
    pub const FFBA4: u32 = 0x000f_fba4;
    pub const FFBFF: u32 = 0x000f_fbff;
    /// Every imm32 above, for a test that copies them out of the image.
    pub const ALL: [u32; 33] = [
        FF632, FF649, FF655, FF661, FF66D, FF7B2, FF7C4, FF7CE, FF7D6, FF7DE, FF82D, FF835, FF8D8, FF8E2, FF8EE,
        FF8F6, FF90C, FF918, FF955, FF977, FF9A1, FF9D2, FFA17, FFA29, FFA31, FFA39, FFA8A, FFAB3, FFAFE, FFB37,
        FFB43, FFBA4, FFBFF,
    ];
    /// The imm8 of `sub eax, imm8` at `ffb08` and `ffb3d` (differences
    /// between string IDs, sign-extended).
    pub const STEP_FFB0A: u32 = 0x000f_fb0a;
    pub const STEP_FFB3F: u32 = 0x000f_fb3f;
}

/// The bytes below the entry `ESP` retail's frame takes: five pushes.
pub const FRAME_BYTES: u32 = 0x14;

/// The caller's registers retail pushes, written to the frame as it does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub ebx: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
}

/// What a name computes, before the store at `ffc28`.
enum Out {
    /// Stored as it is.
    Value(f32),
    /// `ffc16`: clamped to `[0, 1]` first.
    Clamp(f32),
    /// `ff900`: an unknown name; `eax` as retail holds it before `al` 0.
    Unknown(u32),
}

/// The registers retail keeps across the search.
struct W {
    /// The entry `ESP` (`E`).
    esp: u32,
    object: u32,
    name: u32,
    body: u32,
    def: u32,
    /// The tag table, `eax` from the entry to the search.
    tags: u32,
    one: f32,
    s: Sse,
}

/// `ff5f0`. `esp` is the entry `ESP` (the stack arguments above it);
/// `saved` the caller's registers retail pushes. Answers `eax`.
pub async fn weapon_import<H: Callout>(h: &mut H, esp: u32, saved: Saved) -> u32 {
    let e = |x: u32| esp.wrapping_add(x);
    let tags = h.read_u32(addr::TAGS);
    let one = h.f32_at(addr::ONE);
    let name = h.read_u32(e(8));
    let object = h.read_u32(e(4));
    let body = h.body(Datum(object));
    let def = h.read_u32(tags.wrapping_add((h.read_u32(body) & 0xffff) << 4).wrapping_add(8));
    h.write_u32(esp.wrapping_sub(4), def);
    h.write_u32(esp.wrapping_sub(8), saved.ebx);
    h.write_u32(esp.wrapping_sub(0xc), saved.ebp);
    h.write_u32(esp.wrapping_sub(0x10), saved.esi);
    h.write_u32(esp.wrapping_sub(0x14), saved.edi);
    h.enter(esp.wrapping_sub(FRAME_BYTES));
    let mut w = W { esp, object, name, body, def, tags, one, s: Sse::new() };
    let v = match w.search(h).await {
        Out::Unknown(eax) => return eax & !0xff,
        Out::Value(v) => v,
        Out::Clamp(v) => w.clamp(v),
    };
    // `ffc28`.
    let active = w.s.above(v, 0.0);
    let value_out = h.read_u32(e(0xc));
    h.put_f32(value_out, v);
    let active_out = h.read_u32(e(0x10));
    h.write_u8(active_out, u8::from(active));
    1
}

impl W {
    fn id<H: Callout>(&self, h: &H, at: u32) -> i32 {
        h.read_u32(at) as i32
    }

    fn f<H: Callout>(&self, h: &H, off: u32) -> f32 {
        h.f32_at(self.body.wrapping_add(off))
    }

    /// `setne` after `xor r, r; cmp esi, imm`: the barrel, trigger or
    /// magazine index, 0 or 1.
    fn index<H: Callout>(&self, h: &H, at: u32) -> u32 {
        u32::from(self.name != h.read_u32(at))
    }

    /// `if !(v > x) v = x` (`comiss; ja` over a `movaps`).
    fn raise(&mut self, v: f32, x: f32) -> f32 {
        if self.s.above(v, x) { v } else { x }
    }

    /// `ffc16`: into `[0, 1]`.
    fn clamp(&mut self, v: f32) -> f32 {
        if self.s.above(0.0, v) {
            0.0
        } else if self.s.above(v, self.one) {
            self.one
        } else {
            v
        }
    }

    /// `c` with retail's `xmm2` (the value so far), `xmm3` and `xmm4`.
    fn regs(&self, c: GuestCall, v: f32) -> GuestCall {
        c.xmm2(u128::from(v.to_bits())).xmm(3, 0).xmm(4, u128::from(self.one.to_bits()))
    }

    /// `ff63e`: the top of the search.
    async fn search<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n <= self.id(h, name::FF632) {
            return self.low(h).await;
        }
        if n <= self.id(h, name::FF649) {
            return self.mid(h).await;
        }
        if n <= self.id(h, name::FF655) {
            return self.high(h);
        }
        if n == self.id(h, name::FF661) {
            return self.barrel(h, name::FFBFF, 0x1b8);
        }
        if n != self.id(h, name::FF66D) {
            return Out::Unknown(self.tags);
        }
        // `ff677`.
        let global = h.read_u32(addr::GLOBAL_4DE2F4);
        if h.read_u8(global.wrapping_add(0x82)) != 0 {
            return Out::Value(0.0);
        }
        self.def = h.read_u32(self.tags.wrapping_add((h.read_u32(self.body) & 0xffff) << 4).wrapping_add(8));
        h.write_u32(self.esp.wrapping_sub(4), self.def);
        self.maximum(h).await
    }

    /// `ff7aa`: names at or below `FF632`.
    async fn low<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n == self.id(h, name::FF632) {
            return self.barrel_age(h);
        }
        let m = self.id(h, name::FF7B2);
        if n > m {
            return self.low_upper(h).await;
        }
        if n == m {
            // `ff8be`.
            let b = f32::from(h.read_u8(self.body.wrapping_add(0x175)));
            let scale = h.f32_at(addr::BYTE_SCALE);
            return Out::Clamp(self.s.mul(b, scale));
        }
        let m = self.id(h, name::FF7C4);
        if n > m {
            return self.ff82b(h).await;
        }
        if n == m {
            return Out::Clamp(self.f(h, 0x18c));
        }
        if n == self.id(h, name::FF7CE) {
            return Out::Clamp(self.f(h, 0x184));
        }
        if n == self.id(h, name::FF7D6) {
            return Out::Clamp(self.f(h, 0x180));
        }
        if n != self.id(h, name::FF7DE) {
            return Out::Unknown(self.tags);
        }
        // `ff7e8`, then `ff7ef`.
        let c = self.regs(GuestCall::new(call::FLAG_10CF50).ecx(self.object), 0.0);
        let r = h.call("weapon import ff5f0: 10cf50", c).await;
        Out::Value(if r.eax as u8 != 0 { self.one } else { 0.0 })
    }

    /// `ff82b`.
    async fn ff82b<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n == self.id(h, name::FF82D) {
            // `ff885`, then `ff88c`: body `+16c` bit 5 when `al` is set.
            let c = self.regs(GuestCall::new(call::FLAG_10CF50).ecx(self.object), 0.0);
            let r = h.call("weapon import ff5f0: 10cf50", c).await;
            if r.eax as u8 != 0 && (h.read_u8(self.body.wrapping_add(0x16c)) >> 5) & 1 == 0 {
                return Out::Value(0.0);
            }
            // `ff8a1`.
            let one = self.one;
            let m = self.f(h, 0x184);
            return Out::Value(if self.s.above(one, m) { one } else { 0.0 });
        }
        if n != self.id(h, name::FF835) {
            return Out::Unknown(self.tags);
        }
        // `ff83f`: body `+16c` bit 1, then `(+180 - d) / (1 - d)` with `d`
        // definition `+150`, unless `d` is one.
        if (h.read_u8(self.body.wrapping_add(0x16c)) >> 1) & 1 == 0 {
            return Out::Value(0.0);
        }
        let d = h.f32_at(self.def.wrapping_add(0x150));
        if !self.s.differs(d, self.one) {
            return Out::Value(0.0);
        }
        let v = self.s.sub(self.f(h, 0x180), d);
        let t = self.s.sub(self.one, h.f32_at(self.def.wrapping_add(0x150)));
        Out::Clamp(self.s.div(v, t))
    }

    /// `ff8d6`: names above `FF7B2` up to `FF632`.
    async fn low_upper<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        let m = self.id(h, name::FF8D8);
        if n > m {
            // `ff90a`.
            if n == self.id(h, name::FF90C) {
                return self.trigger(h).await;
            }
            if n != self.id(h, name::FF918) {
                return Out::Unknown(self.tags);
            }
            return self.multiplayer(h, true).await;
        }
        if n == m {
            return self.multiplayer(h, true).await;
        }
        if n == self.id(h, name::FF8E2) {
            return self.maximum(h).await;
        }
        if n == self.id(h, name::FF8EE) {
            return self.multiplayer(h, true).await;
        }
        if n == self.id(h, name::FF8F6) {
            return self.barrel_age(h);
        }
        Out::Unknown(self.tags)
    }

    /// `ffa0f`: names above `FF632` up to `FF649`.
    async fn mid<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n == self.id(h, name::FF649) {
            return self.barrel(h, name::FFBFF, 0x1b8);
        }
        let m = self.id(h, name::FFA17);
        if n > m {
            // `ffafb`.
            let a = self.name.wrapping_sub(h.read_u32(name::FFAFE));
            if a == 0 {
                return self.barrel(h, name::FFBA4, 0x1b4);
            }
            let a = a.wrapping_sub(step(h, name::STEP_FFB0A));
            if a != 0 {
                return Out::Unknown(a);
            }
            // `ffb11`: body `+16e` bit 1.
            let set = (h.read_u8(self.body.wrapping_add(0x16e)) >> 1) & 1 != 0;
            return Out::Value(if set { self.one } else { 0.0 });
        }
        if n == m {
            return self.magazine(h);
        }
        if n == self.id(h, name::FFA29) {
            return self.trigger(h).await;
        }
        if n == self.id(h, name::FFA31) {
            return self.magazine(h);
        }
        if n != self.id(h, name::FFA39) {
            return Out::Unknown(self.tags);
        }
        // `ffa43`.
        self.multiplayer(h, false).await
    }

    /// `ffb2e`: names above `FF649` up to `FF655`.
    fn high<H: Callout>(&mut self, h: &mut H) -> Out {
        if self.name as i32 == self.id(h, name::FF655) {
            // `ffbbd`: the tens digit of magazine 0's rounds.
            return self.digit(h, |r| (r / 10) % 10);
        }
        let a = self.name.wrapping_sub(h.read_u32(name::FFB37));
        if a == 0 {
            return self.barrel(h, name::FFBA4, 0x1b4);
        }
        let a = a.wrapping_sub(step(h, name::STEP_FFB3F));
        if a == 0 {
            // `ffb7b`: body `+16e` bit 2.
            let set = (h.read_u8(self.body.wrapping_add(0x16e)) >> 2) & 1 != 0;
            return Out::Value(if set { self.one } else { 0.0 });
        }
        let a = a.wrapping_sub(h.read_u32(name::FFB43));
        if a != 0 {
            return Out::Unknown(a);
        }
        // `ffb4d`: the ones digit.
        self.digit(h, |r| r % 10)
    }

    /// `ffb4d` and `ffbbd`: a digit of magazine 0's rounds (body `+22c`,
    /// i16) times one tenth, when the definition has a magazine. `cdq; idiv`
    /// and the reciprocal multiply both truncate toward zero, as `/` and
    /// `%` on `i32` do; the digit is in `-9..=9`, exact as `f32`.
    fn digit<H: Callout>(&mut self, h: &mut H, digit: fn(i32) -> i32) -> Out {
        if h.read_u32(self.def.wrapping_add(0x2c0)) as i32 <= 0 {
            return Out::Value(0.0);
        }
        let rounds = i32::from(h.read_u16(self.body.wrapping_add(0x22c)) as i16);
        let tenth = h.f32_at(addr::TENTH);
        Out::Clamp(self.s.mul(digit(rounds) as f32, tenth))
    }

    /// `ffbf5` and `ffb9a`: barrel 0 or 1's float at body `off + 34 × i`.
    fn barrel<H: Callout>(&mut self, h: &mut H, at: u32, off: u32) -> Out {
        let count = h.read_u32(self.def.wrapping_add(0x2d0)) as i32;
        let i = self.index(h, at);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        Out::Clamp(self.f(h, i.wrapping_mul(0x34).wrapping_add(off)))
    }

    /// `ff9c8`: barrel 0 or 1's float at body `+1b4`, zero unless the
    /// body's tick at `+248` is at most one tick old.
    fn barrel_age<H: Callout>(&mut self, h: &mut H) -> Out {
        let count = h.read_u32(self.def.wrapping_add(0x2d0)) as i32;
        let i = self.index(h, name::FF9D2);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        let now = h.read_u32(h.read_u32(addr::GAME_TIME).wrapping_add(8));
        let then = h.read_u32(self.body.wrapping_add(0x248));
        let v = self.f(h, i.wrapping_mul(0x34).wrapping_add(0x1b4));
        if now.wrapping_sub(then) as i32 <= 1 { Out::Clamp(v) } else { Out::Value(0.0) }
    }

    /// `ffa80`: trigger 0 or 1's value (`102070`), then `ffaa1`.
    async fn trigger<H: Callout>(&mut self, h: &mut H) -> Out {
        let count = h.read_u32(self.def.wrapping_add(0x2c8)) as i32;
        let i = self.index(h, name::FFA8A);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        let c = self.regs(GuestCall::new(call::TRIGGER_VALUE).eax(self.object).args([i]), 0.0);
        let r = h.call("weapon import ff5f0: the trigger's value 102070", c).await;
        Out::Clamp(f32::from_bits(r.xmm0 as u32))
    }

    /// `ffaa9`: magazine 0 or 1's rounds (body `+22c + 10 × i`, i16) over
    /// its definition's word at `+0a` (records `+2c4`, `5c` bytes), when
    /// that is not zero.
    fn magazine<H: Callout>(&mut self, h: &mut H) -> Out {
        let count = h.read_u32(self.def.wrapping_add(0x2c0)) as i32;
        let i = self.index(h, name::FFAB3);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        let records = h.read_u32(self.def.wrapping_add(0x2c4));
        let full = h.read_u16(i.wrapping_mul(0x5c).wrapping_add(records).wrapping_add(0x0a));
        if full == 0 {
            return Out::Value(0.0);
        }
        let rounds = h.read_u16((i << 4).wrapping_add(self.body).wrapping_add(0x22c)) as i16;
        Out::Clamp(self.s.div(f32::from(rounds), f32::from(full as i16)))
    }

    /// `ff91e` (`compare`, back at `ff953`) and `ffa43` (back at `ffa78`):
    /// zero unless the game mode is 2, body `+17e` is not `ffff` and
    /// `162b10` answers; then `162b70`'s value.
    async fn multiplayer<H: Callout>(&mut self, h: &mut H, compare: bool) -> Out {
        let mode = h.read_u32(h.read_u32(addr::GAME_GLOBALS).wrapping_add(8));
        if mode != 2 || h.read_u16(self.body.wrapping_add(0x17e)) == 0xffff {
            return Out::Value(0.0);
        }
        let c = self.regs(GuestCall::new(call::MP_GATE).ecx(self.object), 0.0);
        let r = h.call("weapon import ff5f0: the multiplayer gate 162b10", c).await;
        if r.eax as u8 == 0 {
            return Out::Value(0.0);
        }
        let c = self.regs(GuestCall::new(call::MP_VALUE).args([self.object]), 0.0);
        let r = h.call("weapon import ff5f0: the multiplayer value 162b70", c).await;
        let x = f32::from_bits(r.xmm0 as u32);
        if !compare {
            return Out::Clamp(x);
        }
        // `ff953`: zero, strictly inside `(0, 1)`, or one, each as 0 or 1
        // (NaN fails all three).
        let one = self.one;
        if self.name == h.read_u32(name::FF955) {
            return Out::Value(if self.s.differs(x, 0.0) { 0.0 } else { one });
        }
        if self.name == h.read_u32(name::FF977) {
            let inside = self.s.above(x, 0.0) && self.s.above(one, x);
            return Out::Value(if inside { one } else { 0.0 });
        }
        if self.name != h.read_u32(name::FF9A1) {
            return Out::Value(0.0);
        }
        Out::Value(if self.s.differs(x, one) { 0.0 } else { one })
    }

    /// `ff69f`: the maximum of every barrel's float at body `+1bc + 34 × i`
    /// (definition `+2d0` barrels, four at a time, then one at a time), of
    /// each trigger's value, and of the heat; then clamped.
    async fn maximum<H: Callout>(&mut self, h: &mut H) -> Out {
        let mut v = 0.0f32;
        let count = h.read_u32(self.def.wrapping_add(0x2d0));
        let mut i = 0u32;
        if count as i32 >= 4 {
            let groups = (count.wrapping_sub(4) >> 2).wrapping_add(1);
            let mut p = self.body.wrapping_add(0x1f0);
            i = groups.wrapping_mul(4);
            for _ in 0..groups {
                for off in [0u32.wrapping_sub(0x34), 0, 0x34, 0x68] {
                    let x = h.f32_at(p.wrapping_add(off));
                    v = self.raise(v, x);
                }
                p = p.wrapping_add(0xd0);
            }
        }
        // `ff6f2`.
        if (i as i32) < count as i32 {
            let mut p = i.wrapping_mul(0x34).wrapping_add(self.body).wrapping_add(0x1bc);
            for _ in 0..count.wrapping_sub(i) {
                let x = h.f32_at(p);
                v = self.raise(v, x);
                p = p.wrapping_add(0x34);
            }
        }
        // `ff713`: the triggers (definition `+2c8` count, `+2cc` records of
        // `40` bytes; body `+20c` states of `0c` bytes). The count goes over
        // the name's argument slot and is read back each trigger.
        let slot = self.esp.wrapping_add(8);
        let triggers = h.read_u32(self.def.wrapping_add(0x2c8));
        h.write_u32(slot, triggers);
        if triggers as i32 > 0 {
            let def = h.read_u32(self.esp.wrapping_sub(4));
            let mut record = h.read_u32(def.wrapping_add(0x2cc)).wrapping_add(0x28);
            let mut state = self.body.wrapping_add(0x20c);
            let mut t = 0u32;
            loop {
                // `ff736`.
                let x = h.f32_at(record.wrapping_sub(0x0c));
                if self.s.above(x, 0.0) {
                    let object = h.read_u32(self.esp.wrapping_add(4));
                    let c = self.regs(GuestCall::new(call::TRIGGER_VALUE).eax(object).args([t]), v).xmm0(u128::from(x.to_bits()));
                    let r = h.call("weapon import ff5f0: the trigger's value 102070", c).await;
                    // `ff74a`.
                    let x = self.s.mul(f32::from_bits(r.xmm0 as u32), h.f32_at(record));
                    v = self.raise(v, x);
                }
                // `ff756`: a trigger in state 2, `f + (1 - f) × body +188`.
                if h.read_u8(state) == 2 {
                    let x = self.s.sub(self.one, h.f32_at(record));
                    let x = self.s.mul(x, self.f(h, 0x188));
                    let x = self.s.add(x, h.f32_at(record));
                    v = self.raise(v, x);
                }
                // `ff776`.
                let count = h.read_u32(slot);
                t = t.wrapping_add(1);
                record = record.wrapping_add(0x40);
                state = state.wrapping_add(0x0c);
                if t as i32 >= count as i32 {
                    break;
                }
            }
        }
        // `ff785`: the heat, body `+180` times definition `+164`.
        let def = h.read_u32(self.esp.wrapping_sub(4));
        let x = self.s.mul(self.f(h, 0x180), h.f32_at(def.wrapping_add(0x164)));
        v = self.raise(v, x);
        Out::Clamp(v)
    }
}

/// A sign-extended imm8.
fn step<H: Callout>(h: &H, at: u32) -> u32 {
    h.read_u8(at) as i8 as i32 as u32
}
