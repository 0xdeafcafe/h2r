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

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, GameOptions, GameTime, Off, TagEntry, game};
use sim_tags::generated::layout::{Weap, WeapMagazines, WeapTriggers};

use super::BODY_MIN;
use super::part::{
    BarrelState, MagazineState, TriggerState, WeaponPart, WeaponTail, barrel_state, magazine_state, trigger_state,
};
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;

/// The guest functions the kernel calls.
pub mod callee {
    /// A trigger's value `(object: eax, trigger: stack 0) -> xmm0`; `ret 4`.
    pub const TRIGGER_VALUE: u32 = 0x0010_2070;
    /// `(object: ecx) -> al`; `ret`.
    pub const HELD_TEST: u32 = 0x0010_cf50;
    /// The multiplayer gate `(object: ecx) -> al`; `ret`.
    pub const MP_GATE: u32 = 0x0016_2b10;
    /// The multiplayer value `(object: stack 0) -> xmm0`; `ret 4`.
    pub const MP_VALUE: u32 = 0x0016_2b70;
}

/// The guest functions [`weapon_import`] calls, in a call list.
pub const GUEST_CALLS: &[u32] = &[callee::TRIGGER_VALUE, callee::HELD_TEST, callee::MP_GATE, callee::MP_VALUE];

/// The image's globals and constants the kernel reads.
pub mod global {
    /// The tag entries global; `10`-byte entries, the definition at `+8`.
    pub const TAGS: u32 = guest_layout::points::TAG_ENTRIES.base;
    /// Object phase state. Byte `+82` disables warthog chaingun illumination.
    pub const MAXIMUM_OFF: u32 = guest_layout::points::OBJECT_PHASE_STATE.base;
    /// The game globals; `+8` the game mode (2 multiplayer).
    pub const GAME_GLOBALS: u32 = guest_layout::points::GAME_GLOBALS.base;
    /// Game time; `+8` the tick (i32).
    pub const GAME_TIME: u32 = guest_layout::points::GAME_TIME.base;
    /// One (f32).
    pub const ONE: u32 = 0x0045_dbc0;
    /// The scale of the byte at body `+175` (f32).
    pub const BYTE_SCALE: u32 = 0x0045_dbb4;
    /// One tenth (f32), the rounds digits' scale.
    pub const TENTH: u32 = 0x0045_dc68;
}

/// Addresses of the string-ID operands in `ff5f0`. Names follow the map
/// string table. `SELECT_` and `TEST_` mark separate instructions that
/// compare the same ID again. `_STEP` marks a delta from the previous ID.
pub mod name {
    pub const SECONDARY_FIRING: u32 = 0x000f_f632;
    pub const PRIMARY_EJECTION_PORT: u32 = 0x000f_f649;
    pub const PRIMARY_AMMUNITION_TENS: u32 = 0x000f_f655;
    pub const SECONDARY_EJECTION_PORT: u32 = 0x000f_f661;
    pub const WARTHOG_CHAINGUN_ILLUMINATION: u32 = 0x000f_f66d;
    pub const BARREL_SPIN: u32 = 0x000f_f7b2;
    pub const POWER: u32 = 0x000f_f7c4;
    pub const AGE: u32 = 0x000f_f7ce;
    pub const HEAT: u32 = 0x000f_f7d6;
    pub const READY: u32 = 0x000f_f7de;
    pub const TURNED_ON: u32 = 0x000f_f82d;
    pub const OVERHEATED: u32 = 0x000f_f835;
    pub const BOMB_IS_ARMING: u32 = 0x000f_f8d8;
    pub const ILLUMINATION: u32 = 0x000f_f8e2;
    pub const BOMB_IS_ARMED: u32 = 0x000f_f8ee;
    pub const PRIMARY_FIRING: u32 = 0x000f_f8f6;
    pub const PRIMARY_CHARGED: u32 = 0x000f_f90c;
    pub const BOMB_IS_UNARMED: u32 = 0x000f_f918;
    pub const TEST_BOMB_IS_UNARMED: u32 = 0x000f_f955;
    pub const TEST_BOMB_IS_ARMING: u32 = 0x000f_f977;
    pub const TEST_BOMB_IS_ARMED: u32 = 0x000f_f9a1;
    pub const SELECT_PRIMARY_FIRING: u32 = 0x000f_f9d2;
    pub const SECONDARY_AMMUNITION: u32 = 0x000f_fa17;
    pub const SECONDARY_CHARGED: u32 = 0x000f_fa29;
    pub const PRIMARY_AMMUNITION: u32 = 0x000f_fa31;
    pub const BOMB_ARMING_AMOUNT: u32 = 0x000f_fa39;
    pub const SELECT_PRIMARY_CHARGED: u32 = 0x000f_fa8a;
    pub const SELECT_PRIMARY_AMMUNITION: u32 = 0x000f_fab3;
    pub const PRIMARY_RATE_OF_FIRE: u32 = 0x000f_fafe;
    pub const SECONDARY_RATE_OF_FIRE: u32 = 0x000f_fb37;
    pub const PRIMARY_AMMUNITION_ONES_STEP: u32 = 0x000f_fb43;
    pub const SELECT_PRIMARY_RATE_OF_FIRE: u32 = 0x000f_fba4;
    pub const SELECT_PRIMARY_EJECTION_PORT: u32 = 0x000f_fbff;
    /// Every imm32 above, for a test that copies them out of the image.
    pub const ALL: [u32; 33] = [
        SECONDARY_FIRING,
        PRIMARY_EJECTION_PORT,
        PRIMARY_AMMUNITION_TENS,
        SECONDARY_EJECTION_PORT,
        WARTHOG_CHAINGUN_ILLUMINATION,
        BARREL_SPIN,
        POWER,
        AGE,
        HEAT,
        READY,
        TURNED_ON,
        OVERHEATED,
        BOMB_IS_ARMING,
        ILLUMINATION,
        BOMB_IS_ARMED,
        PRIMARY_FIRING,
        PRIMARY_CHARGED,
        BOMB_IS_UNARMED,
        TEST_BOMB_IS_UNARMED,
        TEST_BOMB_IS_ARMING,
        TEST_BOMB_IS_ARMED,
        SELECT_PRIMARY_FIRING,
        SECONDARY_AMMUNITION,
        SECONDARY_CHARGED,
        PRIMARY_AMMUNITION,
        BOMB_ARMING_AMOUNT,
        SELECT_PRIMARY_CHARGED,
        SELECT_PRIMARY_AMMUNITION,
        PRIMARY_RATE_OF_FIRE,
        SECONDARY_RATE_OF_FIRE,
        PRIMARY_AMMUNITION_ONES_STEP,
        SELECT_PRIMARY_RATE_OF_FIRE,
        SELECT_PRIMARY_EJECTION_PORT,
    ];
    /// The imm8 of `sub eax, imm8` at `ffb08` and `ffb3d` (differences
    /// between string IDs, sign-extended).
    pub const PRIMARY_TRIGGER_DOWN_STEP: u32 = 0x000f_fb0a;
    pub const SECONDARY_TRIGGER_DOWN_STEP: u32 = 0x000f_fb3f;
}

/// `ff677` tests this byte of object phase state for the warthog import only.
const DISABLE_CHAINGUN_ILLUMINATION: Off<u8> = Off::new(0x82);
/// Bits of `WeaponPart::FIRED_FLAGS` used by the power and heat checks.
const OVERHEATED: u8 = 1 << 1;
const TURNED_ON_WHEN_HELD: u8 = 1 << 5;
/// Bits of `WeaponPart::SHOT_FLAGS`.
const PRIMARY_TRIGGER_DOWN: u8 = 1 << 1;
const SECONDARY_TRIGGER_DOWN: u8 = 1 << 2;
const CHARGED: u8 = 2;

/// The bytes below the entry `ESP` retail's frame takes: five pushes.
pub const FRAME_BYTES: u32 = 0x14;

guest_layout::layout! {
    /// Stack from `E-14` through the last argument. The maximum overwrites
    /// the name's slot with the trigger count and rereads it on each pass.
    struct Frame: 0x28 {
        EDI edi @ 0x00: u32,
        ESI esi @ 0x04: u32,
        EBP ebp @ 0x08: u32,
        EBX ebx @ 0x0c: u32,
        DEFINITION definition @ 0x10: u32,
        OBJECT object @ 0x18: u32,
        NAME_OR_COUNT name_or_count @ 0x1c: u32,
        VALUE_OUT value_out @ 0x20: u32,
        ACTIVE_OUT active_out @ 0x24: u32,
    }
}

/// The tag table is loaded once. The warthog import rereads the body
/// handle and the entry through that same pointer at `ff677`.
fn definition<H: Callout>(h: &H, tags: u32, body: u32) -> u32 {
    let index = h.field(body, ObjectCore::DEFINITION).index();
    h.field(tags.wrapping_add(u32::from(index) * TagEntry::SIZE), TagEntry::ADDRESS)
}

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
    /// The frame at `E-14`.
    frame: u32,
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
    let frame = esp.wrapping_sub(FRAME_BYTES);
    let tags = h.read_u32(global::TAGS);
    let one = h.f32_at(global::ONE);
    let name = h.field(frame, Frame::NAME_OR_COUNT);
    let object = h.field(frame, Frame::OBJECT);
    let body = h.body(Datum(object));
    let def = definition(h, tags, body);
    h.set_field(frame, Frame::DEFINITION, def);
    h.set_field(frame, Frame::EBX, saved.ebx);
    h.set_field(frame, Frame::EBP, saved.ebp);
    h.set_field(frame, Frame::ESI, saved.esi);
    h.set_field(frame, Frame::EDI, saved.edi);
    h.enter(frame);
    let mut w = W { frame, object, name, body, def, tags, one, s: Sse::new() };
    let v = match w.search(h).await {
        Out::Unknown(eax) => return eax & !0xff,
        Out::Value(v) => v,
        Out::Clamp(v) => w.clamp(v),
    };
    // `ffc28`.
    let active = w.s.above(v, 0.0);
    let value_out = h.field(frame, Frame::VALUE_OUT);
    h.put_f32(value_out, v);
    let active_out = h.field(frame, Frame::ACTIVE_OUT);
    h.write_u8(active_out, u8::from(active));
    1
}

impl W {
    fn id<H: Callout>(&self, h: &H, at: u32) -> i32 {
        h.read_u32(at) as i32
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
        if n <= self.id(h, name::SECONDARY_FIRING) {
            return self.low(h).await;
        }
        if n <= self.id(h, name::PRIMARY_EJECTION_PORT) {
            return self.mid(h).await;
        }
        if n <= self.id(h, name::PRIMARY_AMMUNITION_TENS) {
            return self.high(h);
        }
        if n == self.id(h, name::SECONDARY_EJECTION_PORT) {
            return self.barrel(h, name::SELECT_PRIMARY_EJECTION_PORT, BarrelState::EJECTION);
        }
        if n != self.id(h, name::WARTHOG_CHAINGUN_ILLUMINATION) {
            return Out::Unknown(self.tags);
        }
        // `ff677`.
        let phase = h.read_u32(global::MAXIMUM_OFF);
        if h.field(phase, DISABLE_CHAINGUN_ILLUMINATION) != 0 {
            return Out::Value(0.0);
        }
        self.def = definition(h, self.tags, self.body);
        h.set_field(self.frame, Frame::DEFINITION, self.def);
        self.maximum(h).await
    }

    /// `ff7aa`: names at or below `SECONDARY_FIRING`.
    async fn low<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n == self.id(h, name::SECONDARY_FIRING) {
            return self.barrel_age(h);
        }
        let m = self.id(h, name::BARREL_SPIN);
        if n > m {
            return self.low_upper(h).await;
        }
        if n == m {
            // `ff8be`.
            let b = f32::from(h.field(kind_part(self.body), WeaponPart::HEAT_BYTE));
            let scale = h.f32_at(global::BYTE_SCALE);
            return Out::Clamp(self.s.mul(b, scale));
        }
        let m = self.id(h, name::POWER);
        if n > m {
            return self.power_state(h).await;
        }
        if n == m {
            return Out::Clamp(h.field(kind_part(self.body), WeaponPart::VALUE));
        }
        if n == self.id(h, name::AGE) {
            return Out::Clamp(h.field(kind_part(self.body), WeaponPart::AGE));
        }
        if n == self.id(h, name::HEAT) {
            return Out::Clamp(h.field(kind_part(self.body), WeaponPart::HEAT));
        }
        if n != self.id(h, name::READY) {
            return Out::Unknown(self.tags);
        }
        // `ff7e8`, then `ff7ef`.
        let c = self.regs(GuestCall::new(callee::HELD_TEST).ecx(self.object), 0.0);
        let r = h.call("weapon import ff5f0: 10cf50", c).await;
        Out::Value(if r.eax as u8 != 0 { self.one } else { 0.0 })
    }

    /// `ff82b`: the turned-on and overheated imports.
    async fn power_state<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n == self.id(h, name::TURNED_ON) {
            // `ff885`, then `ff88c`: body `+16c` bit 5 when `al` is set.
            let c = self.regs(GuestCall::new(callee::HELD_TEST).ecx(self.object), 0.0);
            let r = h.call("weapon import ff5f0: 10cf50", c).await;
            if r.eax as u8 != 0 && h.field(kind_part(self.body), WeaponPart::FIRED_FLAGS) & TURNED_ON_WHEN_HELD == 0 {
                return Out::Value(0.0);
            }
            // `ff8a1`.
            let one = self.one;
            let m = h.field(kind_part(self.body), WeaponPart::AGE);
            return Out::Value(if self.s.above(one, m) { one } else { 0.0 });
        }
        if n != self.id(h, name::OVERHEATED) {
            return Out::Unknown(self.tags);
        }
        // `ff83f`: body `+16c` bit 1, then `(+180 - d) / (1 - d)` with `d`
        // definition `+150`, unless `d` is one.
        if h.field(kind_part(self.body), WeaponPart::FIRED_FLAGS) & OVERHEATED == 0 {
            return Out::Value(0.0);
        }
        let d = h.field(self.def, Weap::HEAT_RECOVERY_THRESHOLD);
        if !self.s.differs(d, self.one) {
            return Out::Value(0.0);
        }
        let v = self.s.sub(h.field(kind_part(self.body), WeaponPart::HEAT), d);
        let t = self.s.sub(self.one, h.field(self.def, Weap::HEAT_RECOVERY_THRESHOLD));
        Out::Clamp(self.s.div(v, t))
    }

    /// `ff8d6`: names above `BARREL_SPIN` up to `SECONDARY_FIRING`.
    async fn low_upper<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        let m = self.id(h, name::BOMB_IS_ARMING);
        if n > m {
            // `ff90a`.
            if n == self.id(h, name::PRIMARY_CHARGED) {
                return self.trigger(h).await;
            }
            if n != self.id(h, name::BOMB_IS_UNARMED) {
                return Out::Unknown(self.tags);
            }
            return self.multiplayer(h, true).await;
        }
        if n == m {
            return self.multiplayer(h, true).await;
        }
        if n == self.id(h, name::ILLUMINATION) {
            return self.maximum(h).await;
        }
        if n == self.id(h, name::BOMB_IS_ARMED) {
            return self.multiplayer(h, true).await;
        }
        if n == self.id(h, name::PRIMARY_FIRING) {
            return self.barrel_age(h);
        }
        Out::Unknown(self.tags)
    }

    /// `ffa0f`: names above `SECONDARY_FIRING` up to `PRIMARY_EJECTION_PORT`.
    async fn mid<H: Callout>(&mut self, h: &mut H) -> Out {
        let n = self.name as i32;
        if n == self.id(h, name::PRIMARY_EJECTION_PORT) {
            return self.barrel(h, name::SELECT_PRIMARY_EJECTION_PORT, BarrelState::EJECTION);
        }
        let m = self.id(h, name::SECONDARY_AMMUNITION);
        if n > m {
            // `ffafb`.
            let a = self.name.wrapping_sub(h.read_u32(name::PRIMARY_RATE_OF_FIRE));
            if a == 0 {
                return self.barrel(h, name::SELECT_PRIMARY_RATE_OF_FIRE, BarrelState::FIRING);
            }
            let a = a.wrapping_sub(step(h, name::PRIMARY_TRIGGER_DOWN_STEP));
            if a != 0 {
                return Out::Unknown(a);
            }
            // `ffb11`: body `+16e` bit 1.
            let set = h.field(kind_part(self.body), WeaponPart::SHOT_FLAGS) & PRIMARY_TRIGGER_DOWN != 0;
            return Out::Value(if set { self.one } else { 0.0 });
        }
        if n == m {
            return self.magazine(h);
        }
        if n == self.id(h, name::SECONDARY_CHARGED) {
            return self.trigger(h).await;
        }
        if n == self.id(h, name::PRIMARY_AMMUNITION) {
            return self.magazine(h);
        }
        if n != self.id(h, name::BOMB_ARMING_AMOUNT) {
            return Out::Unknown(self.tags);
        }
        // `ffa43`.
        self.multiplayer(h, false).await
    }

    /// `ffb2e`: names above `PRIMARY_EJECTION_PORT` up to `PRIMARY_AMMUNITION_TENS`.
    fn high<H: Callout>(&mut self, h: &mut H) -> Out {
        if self.name as i32 == self.id(h, name::PRIMARY_AMMUNITION_TENS) {
            // `ffbbd`: the tens digit of magazine 0's rounds.
            return self.digit(h, |r| (r / 10) % 10);
        }
        let a = self.name.wrapping_sub(h.read_u32(name::SECONDARY_RATE_OF_FIRE));
        if a == 0 {
            return self.barrel(h, name::SELECT_PRIMARY_RATE_OF_FIRE, BarrelState::FIRING);
        }
        let a = a.wrapping_sub(step(h, name::SECONDARY_TRIGGER_DOWN_STEP));
        if a == 0 {
            // `ffb7b`: body `+16e` bit 2.
            let set = h.field(kind_part(self.body), WeaponPart::SHOT_FLAGS) & SECONDARY_TRIGGER_DOWN != 0;
            return Out::Value(if set { self.one } else { 0.0 });
        }
        let a = a.wrapping_sub(h.read_u32(name::PRIMARY_AMMUNITION_ONES_STEP));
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
        if h.field(self.def, Weap::MAGAZINES_COUNT) <= 0 {
            return Out::Value(0.0);
        }
        let rounds = i32::from(h.field(magazine_state(self.body, 0), MagazineState::ROUNDS_LOADED) as i16);
        let tenth = h.f32_at(global::TENTH);
        Out::Clamp(self.s.mul(digit(rounds) as f32, tenth))
    }

    /// `ffbf5` and `ffb9a`: barrel 0 or 1's firing or ejection fraction.
    fn barrel<H: Callout>(&mut self, h: &mut H, at: u32, field: Off<f32>) -> Out {
        let count = h.field(self.def, Weap::BARRELS_COUNT);
        let i = self.index(h, at);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        Out::Clamp(h.field(barrel_state(self.body, i), field))
    }

    /// `ff9c8`: barrel 0 or 1's float at body `+1b4`, zero unless the
    /// body's tick at `+248` is at most one tick old.
    fn barrel_age<H: Callout>(&mut self, h: &mut H) -> Out {
        let count = h.field(self.def, Weap::BARRELS_COUNT);
        let i = self.index(h, name::SELECT_PRIMARY_FIRING);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        let now = h.field(h.read_u32(global::GAME_TIME), GameTime::TICK);
        let then = h.field(self.body.wrapping_add(BODY_MIN as u32), WeaponTail::LAST_FIRED);
        let v = h.field(barrel_state(self.body, i), BarrelState::FIRING);
        if now.wrapping_sub(then) as i32 <= 1 { Out::Clamp(v) } else { Out::Value(0.0) }
    }

    /// `ffa80`: trigger 0 or 1's value (`102070`), then `ffaa1`.
    async fn trigger<H: Callout>(&mut self, h: &mut H) -> Out {
        let count = h.field(self.def, Weap::TRIGGERS_COUNT);
        let i = self.index(h, name::SELECT_PRIMARY_CHARGED);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        let c = self.regs(GuestCall::new(callee::TRIGGER_VALUE).eax(self.object).args([i]), 0.0);
        let r = h.call("weapon import ff5f0: the trigger's value 102070", c).await;
        Out::Clamp(f32::from_bits(r.xmm0 as u32))
    }

    /// `ffaa9`: magazine 0 or 1's rounds (body `+22c + 10 × i`, i16) over
    /// its definition's word at `+0a` (records `+2c4`, `5c` bytes), when
    /// that is not zero.
    fn magazine<H: Callout>(&mut self, h: &mut H) -> Out {
        let count = h.field(self.def, Weap::MAGAZINES_COUNT);
        let i = self.index(h, name::SELECT_PRIMARY_AMMUNITION);
        if i as i32 >= count {
            return Out::Value(0.0);
        }
        let records = h.field(self.def, Weap::MAGAZINES);
        let record = records.wrapping_add(i.wrapping_mul(WeapMagazines::SIZE));
        let full = h.field(record, WeapMagazines::ROUNDS_LOADED_MAXIMUM);
        if full == 0 {
            return Out::Value(0.0);
        }
        let rounds = h.field(magazine_state(self.body, i), MagazineState::ROUNDS_LOADED) as i16;
        Out::Clamp(self.s.div(f32::from(rounds), f32::from(full)))
    }

    /// `ff91e` (`compare`, back at `ff953`) and `ffa43` (back at `ffa78`):
    /// zero unless the game mode is 2, body `+17e` is not `ffff` and
    /// `162b10` answers; then `162b70`'s value.
    async fn multiplayer<H: Callout>(&mut self, h: &mut H, compare: bool) -> Out {
        let options = h.read_u32(global::GAME_GLOBALS).wrapping_add(game::OPTIONS);
        let mode = h.field(options, GameOptions::MODE);
        if mode != game::MODE_MULTIPLAYER || h.field(kind_part(self.body), WeaponPart::NET_SLOT) == 0xffff {
            return Out::Value(0.0);
        }
        let c = self.regs(GuestCall::new(callee::MP_GATE).ecx(self.object), 0.0);
        let r = h.call("weapon import ff5f0: the multiplayer gate 162b10", c).await;
        if r.eax as u8 == 0 {
            return Out::Value(0.0);
        }
        let c = self.regs(GuestCall::new(callee::MP_VALUE).args([self.object]), 0.0);
        let r = h.call("weapon import ff5f0: the multiplayer value 162b70", c).await;
        let x = f32::from_bits(r.xmm0 as u32);
        if !compare {
            return Out::Clamp(x);
        }
        // `ff953`: zero, strictly inside `(0, 1)`, or one, each as 0 or 1
        // (NaN fails all three).
        let one = self.one;
        if self.name == h.read_u32(name::TEST_BOMB_IS_UNARMED) {
            return Out::Value(if self.s.differs(x, 0.0) { 0.0 } else { one });
        }
        if self.name == h.read_u32(name::TEST_BOMB_IS_ARMING) {
            let inside = self.s.above(x, 0.0) && self.s.above(one, x);
            return Out::Value(if inside { one } else { 0.0 });
        }
        if self.name != h.read_u32(name::TEST_BOMB_IS_ARMED) {
            return Out::Value(0.0);
        }
        Out::Value(if self.s.differs(x, one) { 0.0 } else { one })
    }

    /// `ff69f`: the maximum of every barrel's float at body `+1bc + 34 × i`
    /// (definition `+2d0` barrels, four at a time, then one at a time), of
    /// each trigger's value, and of the heat; then clamped.
    async fn maximum<H: Callout>(&mut self, h: &mut H) -> Out {
        let mut v = 0.0f32;
        let count = h.field(self.def, Weap::BARRELS_COUNT);
        // Both retail loops read barrel illumination in ascending order.
        for i in 0..count {
            let x = h.field(barrel_state(self.body, i as u32), BarrelState::ILLUMINATION);
            v = self.raise(v, x);
        }
        // `ff713`: the triggers (definition `+2c8` count, `+2cc` records of
        // `40` bytes; body `+20c` states of `0c` bytes). The count goes over
        // the name's argument slot and is read back each trigger.
        let triggers = h.field(self.def, Weap::TRIGGERS_COUNT);
        h.set_field(self.frame, Frame::NAME_OR_COUNT, triggers as u32);
        if triggers > 0 {
            let def = h.field(self.frame, Frame::DEFINITION);
            let mut record = h.field(def, Weap::TRIGGERS);
            let mut state = trigger_state(self.body, 0);
            let mut t = 0u32;
            loop {
                // `ff736`.
                let x = h.field(record, WeapTriggers::CHARGING_TIME);
                if self.s.above(x, 0.0) {
                    let object = h.field(self.frame, Frame::OBJECT);
                    let c = self.regs(GuestCall::new(callee::TRIGGER_VALUE).eax(object).args([t]), v).xmm0(u128::from(x.to_bits()));
                    let r = h.call("weapon import ff5f0: the trigger's value 102070", c).await;
                    // `ff74a`.
                    let x = self.s.mul(f32::from_bits(r.xmm0 as u32), h.field(record, WeapTriggers::CHARGED_ILLUMINATION));
                    v = self.raise(v, x);
                }
                // `ff756`: a trigger in state 2, `f + (1 - f) × body +188`.
                if h.field(state, TriggerState::STATE) == CHARGED {
                    let x = self.s.sub(self.one, h.field(record, WeapTriggers::CHARGED_ILLUMINATION));
                    let x = self.s.mul(x, h.field(kind_part(self.body), WeaponPart::HEAT_HOLD));
                    let x = self.s.add(x, h.field(record, WeapTriggers::CHARGED_ILLUMINATION));
                    v = self.raise(v, x);
                }
                // `ff776`.
                let count = h.field(self.frame, Frame::NAME_OR_COUNT);
                t = t.wrapping_add(1);
                record = record.wrapping_add(WeapTriggers::SIZE);
                state = state.wrapping_add(TriggerState::SIZE);
                if t as i32 >= count as i32 {
                    break;
                }
            }
        }
        // `ff785`: the heat, body `+180` times definition `+164`.
        let def = h.field(self.frame, Frame::DEFINITION);
        let x = self.s.mul(h.field(kind_part(self.body), WeaponPart::HEAT), h.field(def, Weap::HEAT_ILLUMINATION));
        v = self.raise(v, x);
        Out::Clamp(v)
    }
}

/// A sign-extended imm8.
fn step<H: Callout>(h: &H, at: u32) -> u32 {
    h.read_u8(at) as i8 as i32 as u32
}
