//! The type levels' import handlers the evaluator answers besides the
//! base level's (docs/engine/sim-objects/object-update.md, "Slice 3
//! bodies"): the weapon's `ff5f0` and the machine and crate levels'
//! `11bd60` with the physics component's `1d3550`. The kernels
//! `crate::weapon::import` and `crate::machine::import`, which the typed
//! entries (`sim_bridge::sim_type_imports_b`) run and the lifted
//! differential checks, are the oracle; this is the same arithmetic over
//! Rust-owned data.
//!
//! Each handler answers `Some((value, active))` for a name it knows, with
//! active "value above zero", and `None` for one it does not (retail's
//! `al` 0, nothing stored): the import dispatcher then asks the next
//! level. The one step still the guest's is the weapon's multiplayer value
//! `162b70` (game type 9, through `242140`): a call that reaches it is
//! declined as an import.

use super::{Decline, Eval, Memory, NONE, R};
use sim_core::det;

/// The string IDs `ff5f0` compares the name with: the imm32 of each `cmp
/// esi, imm` or `sub eax, imm`, named by the address it is read at (the
/// engine's `weapon.rs` holds the same list), and the two sign-extended
/// imm8 steps of `sub eax, imm8`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeaponNames {
    pub ff632: u32,
    pub ff649: u32,
    pub ff655: u32,
    pub ff661: u32,
    pub ff66d: u32,
    pub ff7b2: u32,
    pub ff7c4: u32,
    pub ff7ce: u32,
    pub ff7d6: u32,
    pub ff7de: u32,
    pub ff82d: u32,
    pub ff835: u32,
    pub ff8d8: u32,
    pub ff8e2: u32,
    pub ff8ee: u32,
    pub ff8f6: u32,
    pub ff90c: u32,
    pub ff918: u32,
    pub ff9d2: u32,
    pub ffa17: u32,
    pub ffa29: u32,
    pub ffa31: u32,
    pub ffa39: u32,
    pub ffa8a: u32,
    pub ffab3: u32,
    pub ffafe: u32,
    pub ffb37: u32,
    pub ffb43: u32,
    pub ffba4: u32,
    pub ffbff: u32,
    /// `sub eax, imm8` at `ffb08` and `ffb3d`, sign-extended.
    pub step_ffb0a: u32,
    pub step_ffb3f: u32,
}

/// The string IDs `1d3550` subtracts from the name: the imm32 at
/// `1d3552` (the component's flag) and at `1d355f` (the step to the
/// byte at `+1b`; the byte at `+1a` is one further).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComponentNames {
    pub flag: u32,
    pub step: u32,
}

/// One tenth (f32 bits, `[45dc68]`): the rounds digits' scale.
pub const TENTH: u32 = 0x3dcc_cccd;

/// What a weapon name computes, before the store at `ffc28`.
enum Weapon {
    /// `ffc16`: clamped to `[0, 1]` first.
    Clamp(u32),
    /// Stored as it is.
    Raw(u32),
}

impl<M: Memory> Eval<'_, M> {
    fn f(&self, at: u32) -> R<u32> {
        self.w(at)
    }

    /// The definition of `body`'s tag.
    fn definition(&self, body: u32) -> R<u32> {
        let tags = self.w(self.k().globals.tags)?;
        self.w(tags.wrapping_add((self.w(body)? & 0xffff) << 4).wrapping_add(8))
    }

    /// `ucomiss; lahf; test ah, 44h; jnp`: ordered and equal.
    fn equal(&mut self, a: u32, b: u32) -> bool {
        self.fp.check_compared(a);
        self.fp.check_compared(b);
        det::compare(a, b) == std::cmp::Ordering::Equal
    }

    /// `if !(v > x) v = x` (`comiss; ja` over a `movaps`).
    fn raise(&mut self, v: u32, x: u32) -> u32 {
        if self.above(v, x) { v } else { x }
    }

    /// `ff5f0`.
    pub(super) fn weapon(&mut self, handle: u32, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let def = self.definition(body)?;
        let out = match self.weapon_value(handle, body, def, name)? {
            None => return Ok(None),
            Some(Weapon::Clamp(v)) => self.clamp(v),
            Some(Weapon::Raw(v)) => v,
        };
        let active = u8::from(self.above(out, 0));
        Ok(Some((out, active)))
    }

    /// `ff63e`: the name search.
    fn weapon_value(&mut self, handle: u32, body: u32, def: u32, name: u32) -> R<Option<Weapon>> {
        let n = self.k().weapon;
        let s = name as i32;
        let id = |v: u32| v as i32;
        if s <= id(n.ff632) {
            return self.weapon_low(handle, body, def, name);
        }
        if s <= id(n.ff649) {
            return self.weapon_mid(handle, body, def, name);
        }
        if s <= id(n.ff655) {
            return self.weapon_high(body, def, name);
        }
        if s == id(n.ff661) {
            return self.barrel(body, def, u32::from(name != n.ffbff), 0x1b8).map(Some);
        }
        if s != id(n.ff66d) {
            return Ok(None);
        }
        // `ff677`: zero while the world's byte `+82` is set.
        let world = self.w(self.k().globals.world)?;
        if self.b(world.wrapping_add(0x82))? != 0 {
            return Ok(Some(Weapon::Raw(0)));
        }
        self.maximum(body, def).map(Some)
    }

    /// `ff7aa`: names at or below `ff632`.
    fn weapon_low(&mut self, handle: u32, body: u32, def: u32, name: u32) -> R<Option<Weapon>> {
        let n = self.k().weapon;
        let s = name as i32;
        let id = |v: u32| v as i32;
        if s == id(n.ff632) {
            return self.barrel_age(body, def, name).map(Some);
        }
        if s > id(n.ff7b2) {
            return self.weapon_low_upper(handle, body, def, name);
        }
        if s == id(n.ff7b2) {
            // `ff8be`: body `+175` over 255.
            let x = det::from_int(i32::from(self.b(body.wrapping_add(0x175))?));
            let byte = self.k().curve.byte;
            return Ok(Some(Weapon::Clamp(self.fp.mul(x, byte))));
        }
        if s > id(n.ff7c4) {
            return self.weapon_ff82b(body, def, name);
        }
        let field = if s == id(n.ff7c4) {
            0x18c
        } else if s == id(n.ff7ce) {
            0x184
        } else if s == id(n.ff7d6) {
            0x180
        } else if s == id(n.ff7de) {
            // `ff7e8`: 1 when `10cf50` answers.
            let one = self.k().one;
            return Ok(Some(Weapon::Raw(if self.flag_10cf50(body)? { one } else { 0 })));
        } else {
            return Ok(None);
        };
        Ok(Some(Weapon::Clamp(self.f(body.wrapping_add(field))?)))
    }

    /// `ff82b`.
    fn weapon_ff82b(&mut self, body: u32, def: u32, name: u32) -> R<Option<Weapon>> {
        let n = self.k().weapon;
        let one = self.k().one;
        if name == n.ff82d {
            // `ff885`: with `10cf50` answering, zero unless body `+16c`
            // bit 5; then 1 when `+184` is below 1.
            if self.flag_10cf50(body)? && (self.b(body.wrapping_add(0x16c))? >> 5) & 1 == 0 {
                return Ok(Some(Weapon::Raw(0)));
            }
            let m = self.f(body.wrapping_add(0x184))?;
            return Ok(Some(Weapon::Raw(if self.above(one, m) { one } else { 0 })));
        }
        if name != n.ff835 {
            return Ok(None);
        }
        // `ff83f`: body `+16c` bit 1, then `(+180 - d) / (1 - d)` with `d`
        // definition `+150`, unless `d` is 1.
        if (self.b(body.wrapping_add(0x16c))? >> 1) & 1 == 0 {
            return Ok(Some(Weapon::Raw(0)));
        }
        let d = self.f(def.wrapping_add(0x150))?;
        if self.equal(d, one) {
            return Ok(Some(Weapon::Raw(0)));
        }
        let (heat, d2) = (self.f(body.wrapping_add(0x180))?, self.f(def.wrapping_add(0x150))?);
        let top = self.fp.sub(heat, d);
        let below = self.fp.sub(one, d2);
        Ok(Some(Weapon::Clamp(self.fp.div(top, below))))
    }

    /// `ff8d6`: names above `ff7b2` up to `ff632`.
    fn weapon_low_upper(&mut self, handle: u32, body: u32, def: u32, name: u32) -> R<Option<Weapon>> {
        let n = self.k().weapon;
        let s = name as i32;
        let id = |v: u32| v as i32;
        if s > id(n.ff8d8) {
            if s == id(n.ff90c) {
                return self.trigger(body, def, u32::from(name != n.ffa8a)).map(Some);
            }
            if s != id(n.ff918) {
                return Ok(None);
            }
            return self.multiplayer(handle, body, def).map(Some);
        }
        if s == id(n.ff8d8) || s == id(n.ff8ee) {
            return self.multiplayer(handle, body, def).map(Some);
        }
        if s == id(n.ff8e2) {
            return self.maximum(body, def).map(Some);
        }
        if s == id(n.ff8f6) {
            return self.barrel_age(body, def, name).map(Some);
        }
        Ok(None)
    }

    /// `ffa0f`: names above `ff632` up to `ff649`.
    fn weapon_mid(&mut self, handle: u32, body: u32, def: u32, name: u32) -> R<Option<Weapon>> {
        let n = self.k().weapon;
        let s = name as i32;
        let id = |v: u32| v as i32;
        if s == id(n.ff649) {
            return self.barrel(body, def, u32::from(name != n.ffbff), 0x1b8).map(Some);
        }
        if s > id(n.ffa17) {
            // `ffafb`.
            let e = name.wrapping_sub(n.ffafe);
            if e == 0 {
                return self.barrel(body, def, u32::from(name != n.ffba4), 0x1b4).map(Some);
            }
            if e.wrapping_sub(n.step_ffb0a) != 0 {
                return Ok(None);
            }
            // `ffb11`: body `+16e` bit 1.
            return self.body_bit(body, 1).map(Some);
        }
        if s == id(n.ffa17) || s == id(n.ffa31) {
            return self.magazine(body, def, u32::from(name != n.ffab3)).map(Some);
        }
        if s == id(n.ffa29) {
            return self.trigger(body, def, u32::from(name != n.ffa8a)).map(Some);
        }
        if s != id(n.ffa39) {
            return Ok(None);
        }
        self.multiplayer(handle, body, def).map(Some)
    }

    /// `ffb2e`: names above `ff649` up to `ff655`.
    fn weapon_high(&mut self, body: u32, def: u32, name: u32) -> R<Option<Weapon>> {
        let n = self.k().weapon;
        if name == n.ff655 {
            return self.rounds_digit(body, def, true).map(Some);
        }
        let e = name.wrapping_sub(n.ffb37);
        if e == 0 {
            return self.barrel(body, def, u32::from(name != n.ffba4), 0x1b4).map(Some);
        }
        let e = e.wrapping_sub(n.step_ffb3f);
        if e == 0 {
            // `ffb7b`: body `+16e` bit 2.
            return self.body_bit(body, 2).map(Some);
        }
        if e.wrapping_sub(n.ffb43) != 0 {
            return Ok(None);
        }
        self.rounds_digit(body, def, false).map(Some)
    }

    /// 1 when body `+16e` has bit `bit`, else 0.
    fn body_bit(&mut self, body: u32, bit: u32) -> R<Weapon> {
        let one = self.k().one;
        let set = (self.b(body.wrapping_add(0x16e))? >> bit) & 1 != 0;
        Ok(Weapon::Raw(if set { one } else { 0 }))
    }

    /// `10cf50 (object) -> al`: body `+12c` bit 0 set and bit 1 clear.
    fn flag_10cf50(&self, body: u32) -> R<bool> {
        let b = self.b(body.wrapping_add(0x12c))?;
        Ok(b & 1 != 0 && b & 2 == 0)
    }

    /// `ffbf5` (`field` `1b8`) and `ffb9a` (`1b4`): barrel `i`'s float.
    fn barrel(&mut self, body: u32, def: u32, i: u32, field: u32) -> R<Weapon> {
        let count = self.w(def.wrapping_add(0x2d0))? as i32;
        if i as i32 >= count {
            return Ok(Weapon::Raw(0));
        }
        Ok(Weapon::Clamp(self.f(body.wrapping_add(i * 0x34 + field))?))
    }

    /// `ff9c8`: barrel 0 or 1's float at `+1b4`, zero unless the body's
    /// tick at `+248` is at most one tick old.
    fn barrel_age(&mut self, body: u32, def: u32, name: u32) -> R<Weapon> {
        let i = u32::from(name != self.k().weapon.ff9d2);
        let count = self.w(def.wrapping_add(0x2d0))? as i32;
        if i as i32 >= count {
            return Ok(Weapon::Raw(0));
        }
        let time = self.w(self.k().globals.game_time)?;
        let tick = self.w(time.wrapping_add(8))?;
        let age = tick.wrapping_sub(self.w(body.wrapping_add(0x248))?) as i32;
        let v = self.f(body.wrapping_add(i * 0x34 + 0x1b4))?;
        Ok(if age <= 1 { Weapon::Clamp(v) } else { Weapon::Raw(0) })
    }

    /// `ffa80`: trigger `i`'s value (`102070`).
    fn trigger(&mut self, body: u32, def: u32, i: u32) -> R<Weapon> {
        let count = self.w(def.wrapping_add(0x2c8))? as i32;
        if i as i32 >= count {
            return Ok(Weapon::Raw(0));
        }
        Ok(Weapon::Clamp(self.trigger_value(body, def, i as i16)?))
    }

    /// `102070 (object: eax, trigger: stack 0) -> xmm0`: by the trigger
    /// state's byte (body `+20c + c × t`), 1 for state 2, and for state 1
    /// `1 - n / r × dt` with `n` the state's word `+2`, `r` the record's
    /// `+1c` (definition `+2cc`, `40` bytes each) and `dt` the seconds per
    /// tick; 0 otherwise or past the definition's `+2c8` count.
    fn trigger_value(&mut self, body: u32, def: u32, t: i16) -> R<u32> {
        let t = i32::from(t);
        if self.w(def.wrapping_add(0x2c8))? as i32 <= t {
            return Ok(0);
        }
        let state = body.wrapping_add(0x20c).wrapping_add((t as u32).wrapping_mul(0xc));
        let one = self.k().one;
        match self.b(state)? as i8 {
            1 => {
                let n = det::from_int(i32::from(self.h(state.wrapping_add(2))? as i16));
                let records = self.w(def.wrapping_add(0x2cc))?;
                let r = self.f(records.wrapping_add((t as u32) << 6).wrapping_add(0x1c))?;
                let time = self.w(self.k().globals.game_time)?;
                let dt = self.f(time.wrapping_add(4))?;
                let x = self.fp.div(n, r);
                let x = self.fp.mul(x, dt);
                Ok(self.fp.sub(one, x))
            }
            2 => Ok(one),
            _ => Ok(0),
        }
    }

    /// `ffaa9`: magazine `i`'s rounds (body `+22c + 10 × i`, i16) over
    /// its definition's word at `+0a` (records `+2c4`, `5c` bytes), when
    /// non-zero.
    fn magazine(&mut self, body: u32, def: u32, i: u32) -> R<Weapon> {
        let count = self.w(def.wrapping_add(0x2c0))? as i32;
        if i as i32 >= count {
            return Ok(Weapon::Raw(0));
        }
        let records = self.w(def.wrapping_add(0x2c4))?;
        let most = self.h(records.wrapping_add(i * 0x5c).wrapping_add(0x0a))?;
        if most == 0 {
            return Ok(Weapon::Raw(0));
        }
        let rounds = self.h(body.wrapping_add((i << 4) + 0x22c))? as i16;
        let x = self.fp.div(det::from_int(i32::from(rounds)), det::from_int(i32::from(most as i16)));
        Ok(Weapon::Clamp(x))
    }

    /// `ffbbd` (`tens`) and `ffb4d`: a digit of magazine 0's rounds, times
    /// 0.1; zero with no magazine.
    fn rounds_digit(&mut self, body: u32, def: u32, tens: bool) -> R<Weapon> {
        if self.w(def.wrapping_add(0x2c0))? as i32 <= 0 {
            return Ok(Weapon::Raw(0));
        }
        let rounds = i32::from(self.h(body.wrapping_add(0x22c))? as i16);
        // `idiv` and the `66666667h` multiply both truncate toward zero.
        let r = if tens { rounds / 10 } else { rounds };
        let x = self.fp.mul(det::from_int(r % 10), TENTH);
        Ok(Weapon::Clamp(x))
    }

    /// `ff91e` and `ffa43`: zero unless the game mode is 2, body `+17e` is
    /// not `ffff` and `162b10` answers (game type 9 at the game globals'
    /// `+180`, a handle, definition `+290` 1). Its value is `162b70`'s,
    /// through `242140`: declined.
    fn multiplayer(&mut self, handle: u32, body: u32, def: u32) -> R<Weapon> {
        let game = self.w(self.k().globals.game)?;
        if self.w(game.wrapping_add(8))? != 2 || self.h(body.wrapping_add(0x17e))? == 0xffff {
            return Ok(Weapon::Raw(0));
        }
        let gate = self.w(game.wrapping_add(0x180))? == 9
            && handle != NONE
            && self.h(def.wrapping_add(0x290))? == 1;
        if !gate {
            return Ok(Weapon::Raw(0));
        }
        Err(Decline::Import)
    }

    /// `ff69f`: the most of every barrel's float at body `+1bc + 34 × i`
    /// (definition `+2d0` barrels), each trigger's value times its record
    /// `+28` (when the record's `+1c` is positive) and, for a state of 2,
    /// `f + (1 - f) × body +188` with `f` the record's `+28`; then (`ff785`)
    /// body `+180` times definition `+164`. Clamped.
    fn maximum(&mut self, body: u32, def: u32) -> R<Weapon> {
        let one = self.k().one;
        let mut v = 0;
        let barrels = self.w(def.wrapping_add(0x2d0))? as i32;
        for i in 0..barrels.max(0) as u32 {
            let x = self.f(body.wrapping_add(0x1bc + 0x34 * i))?;
            v = self.raise(v, x);
        }
        let triggers = self.w(def.wrapping_add(0x2c8))? as i32;
        let records = self.w(def.wrapping_add(0x2cc))?;
        for i in 0..triggers.max(0) as u32 {
            let record = records.wrapping_add(0x40 * i);
            let state = body.wrapping_add(0x20c + 0xc * i);
            let f = self.f(record.wrapping_add(0x28))?;
            let rate = self.f(record.wrapping_add(0x1c))?;
            if self.above(rate, 0) {
                let x = self.trigger_value(body, def, i as i16)?;
                let x = self.fp.mul(x, f);
                v = self.raise(v, x);
            }
            if self.b(state)? == 2 {
                let x = self.fp.sub(one, f);
                let cool = self.f(body.wrapping_add(0x188))?;
                let x = self.fp.mul(x, cool);
                let x = self.fp.add(x, f);
                v = self.raise(v, x);
            }
        }
        let (heat, scale) = (self.f(body.wrapping_add(0x180))?, self.f(def.wrapping_add(0x164))?);
        let heat = self.fp.mul(heat, scale);
        v = self.raise(v, heat);
        Ok(Weapon::Clamp(v))
    }

    /// `11bd60`: through the object's physics component (body `+b4`), the
    /// component's `1d3550`: its `+4` bit 13 as 0 or 1, or its byte `+1b`
    /// or `+1a` over 255. No component, or a name it does not know, does
    /// not answer.
    pub(super) fn machine(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let component = self.w(body.wrapping_add(0xb4))?;
        if component == NONE {
            return Ok(None);
        }
        let k = *self.k();
        let pool = self.w(k.globals.components)?;
        let data = self.w(pool.wrapping_add(0x44))?;
        let record = data.wrapping_add((component & 0xffff).wrapping_mul(0xa0));
        let e = name.wrapping_sub(k.component.flag);
        let value = if e == 0 {
            if self.w(record.wrapping_add(4))? & 0x2000 != 0 { k.one } else { 0 }
        } else {
            let e = e.wrapping_sub(k.component.step);
            let at = match e {
                0 => 0x1b,
                1 => 0x1a,
                _ => return Ok(None),
            };
            let x = det::from_int(i32::from(self.b(record.wrapping_add(at))?));
            self.fp.mul(x, k.curve.byte)
        };
        let active = u8::from(self.above(value, 0));
        Ok(Some((value, active)))
    }
}
