//! The type levels' import handlers besides the weapon's and the machine's
//! ([`super::levels`]): the unit's `c6b90`, the biped's `de3b0`, the
//! vehicle's `f6d10`, the projectile's `fbe70` and the device's `106d70`
//! (docs/engine/sim-objects/object-update.md, "Slice 3 bodies"). The
//! kernels `crate::unit_import`, `crate::biped_import`,
//! `crate::vehicle::import`, `crate::projectile::import` and
//! `crate::device::import`, which the typed entries
//! (`sim_bridge::sim_type_imports_a`, `sim_bridge::sim_type_imports_b`,
//! `sim_bridge::sim_vehicle_import`) run and the lifted differential
//! checks, are the oracle; this is the same arithmetic over Rust-owned
//! data.
//!
//! Each handler answers `Some((value, active))` for a name it knows, with
//! active "value above zero", and `None` for one it does not (retail's `al`
//! 0, nothing stored): the import dispatcher then asks the next level. The
//! vehicle's handler is in [`vehicle`].

mod vehicle;

use super::{Decline, Eval, Memory, NONE, R};
use guest_layout::tags::entry_layout;
use sim_core::det;
use sim_tags::generated::layout::{Jmad, JmadAnimations, JmadInheritance};

/// The four string ID bases used by the emblem channels.
pub(crate) struct EmblemNames {
    pub active: u32,
    pub toggle: u32,
    pub foreground: u32,
    pub first_flag: u32,
}

/// Unclamped value and whether the emblem answered. Only an enabled
/// index channel needs to read its byte. A failed read propagates to the
/// evaluator separately from a disabled emblem.
pub(crate) fn object_compute_emblem_function_value(
    fp: &mut det::Fp,
    name: u32,
    names: EmblemNames,
    flags: Option<u8>,
    scenario_enabled: impl FnOnce() -> Option<bool>,
    read_index: impl FnOnce(u32) -> Option<u8>,
    one: u32,
    emblem: super::Emblem,
) -> Option<(u32, bool)> {
    let Some(flags) = flags else { return Some((0, false)) };
    if flags & 8 == 0 && !scenario_enabled()? {
        return Some((0, false));
    }
    let bit = |mask: u8, set, clear| if flags & mask != 0 { set } else { clear };
    let value = if name == names.toggle {
        bit(1, 0, one)
    } else if name == names.active {
        one
    } else if name == names.foreground || name == names.foreground.wrapping_add(1) {
        let (offset, scale) = if name == names.foreground {
            (0x24, emblem.foreground_scale)
        } else {
            (0x25, emblem.background_scale)
        };
        fp.mul(det::from_int(i32::from(read_index(offset)?)), scale)
    } else if name == names.first_flag {
        bit(2, one, emblem.clear)
    } else if name == names.first_flag.wrapping_add(1) {
        bit(4, one, emblem.clear)
    } else {
        0
    };
    Some((value, true))
}

/// `c6b90`'s string IDs: the imm32 of each `cmp ecx, imm32` and `sub eax,
/// imm32`, named by the address it is read at, and the held weapon's
/// import names (the imm32 of `mov esi, imm32` at `c6d52` and `c6d9a`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnitNames {
    pub c6bb0: u32,
    pub c6bc5: u32,
    pub c6bcf: u32,
    pub c6bd7: u32,
    pub c6bdf: u32,
    pub c6c2f: u32,
    pub c6c37: u32,
    pub c6c3f: u32,
    pub c6cc6: u32,
    pub c6d27: u32,
    pub c6d2f: u32,
    pub c6d37: u32,
    pub c6d41: u32,
    pub c6d4a: u32,
    /// `sub eax, imm32` at `c6cd2` and `c6cd9`: the name `c6cd2`, then
    /// `c6cd9` further; one more is the third.
    pub sub_c6cd2: u32,
    pub sub_c6cd9: u32,
    pub weapon_c6d52: u32,
    pub weapon_c6d9a: u32,
    /// `d1410`'s `cmp eax, imm32` at `d1444` and `d145f`: the animation
    /// record's kind word at `+0x7c`.
    pub kind_d1444: u32,
    pub kind_d145f: u32,
}

/// The string IDs of every handler this module answers, and the image
/// constants they read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LevelNames {
    pub unit: UnitNames,
    /// `de3b0`: the three `cmp esi, imm32`.
    pub biped: [u32; 3],
    /// `fbe70`: the five `cmp eax, imm32`, in the order its cases are
    /// told here (the middle compare, then the lower names, then the
    /// upper).
    pub projectile: [u32; 5],
    /// `106d70`: the seven `cmp eax, imm32`.
    pub device: [u32; 7],
    /// `[0x45dc84]` and `[0x45dbdc]` (f32 bits): the compare at `106e1c`
    /// and the small-magnitude floor at `106f1f` and `106f4f`.
    pub device_threshold: u32,
    pub device_epsilon: u32,
    /// The device groups' array global (`[4e0328]`; data at `+44`, `0xc`
    /// bytes each).
    pub device_groups: u32,
    /// `f6d10`'s name tree: each `cmp edi, imm32`.
    pub vehicle: [u32; 30],
    /// The `sub edi, imm32` of each chain and its `sub edi, imm8` step
    /// (sign extended): the chain's names are the first and the first plus
    /// the step.
    pub vehicle_chain: [[u32; 2]; 5],
    pub vehicle_k: VehicleConstants,
}

/// The image constants `f6d10` reads (f32 bits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VehicleConstants {
    /// `[45dbbc]`: the mean's factor, and `f5d70`'s hold time.
    pub half: u32,
    /// `[45dc54]`: the definition's `+204` and `+208` scale.
    pub speed_scale: u32,
    /// `[45dc5c]`: the blend weight's step per count of body `+34c`.
    pub blend_scale: u32,
    /// `[45dc70]`: the floor `f78b0` and the `f7380` division test `|y|`
    /// against.
    pub floor: u32,
    /// `[4407b8]`: `f77ae`'s offset.
    pub offset: u32,
    /// The `push imm32` at `f75fb`: the limit of `f75e5`'s ratio.
    pub side_limit: u32,
    /// The `push imm32` at `f77ae`: the limit of that case's ratio.
    pub forward_limit: u32,
}

/// The x87's rounding: the precision-control field of its control word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Precision {
    Single,
    Double,
}

impl Precision {
    fn round(self, v: f64) -> f64 {
        match self {
            Precision::Single => f64::from(v as f32),
            Precision::Double => v,
        }
    }
}

impl<M: Memory> Eval<'_, M> {
    /// The precision the x87 rounds each operation to: single or double.
    /// Extended is not carried (a sum would round to 64 bits first).
    fn precision(&self) -> R<Precision> {
        if !self.env.x87_ready {
            return Err(Decline::Float);
        }
        match (self.env.x87_control >> 8) & 3 {
            0 => Ok(Precision::Single),
            2 => Ok(Precision::Double),
            _ => Err(Decline::Float),
        }
    }

    /// A body or definition float as the x87 loads it (`fld m32`).
    fn load32(&mut self, at: u32) -> R<f64> {
        let bits = self.w(at)?;
        self.fp.check(bits);
        Ok(f64::from(f32::from_bits(bits)))
    }

    /// `fstp m32` of an x87 result.
    fn store32(&mut self, v: f64) -> u32 {
        let bits = (v as f32).to_bits();
        self.fp.check(bits);
        bits
    }

    /// The answer a level gives for `value`: active is "above zero".
    fn given(&mut self, value: u32) -> Option<(u32, u8)> {
        let active = u8::from(self.above(value, 0));
        Some((value, active))
    }

    /// The clamped value's answer.
    fn given_clamped(&mut self, value: u32) -> Option<(u32, u8)> {
        let value = self.clamp(value);
        self.given(value)
    }

    /// One when `set`, else zero.
    fn given_flag(&mut self, set: bool) -> Option<(u32, u8)> {
        let one = self.k().one;
        self.given(if set { one } else { 0 })
    }

    /// A body float, clamped.
    fn given_field(&mut self, body: u32, off: u32) -> R<Option<(u32, u8)>> {
        let v = self.w(body.wrapping_add(off))?;
        Ok(self.given_clamped(v))
    }

    /// `bc970` (`bcfa2`): the emblem names the base level hands to its
    /// component callout. The names are told by the compares `bc970`
    /// makes: the emblem toggle (`component_b`) and the active name
    /// (`component`), the two index names (`component_lo` plus one, then
    /// plus two) and the two flag names above `component_lo_b`. The body's
    /// byte `+26` holds the flags, `+24` and `+25` the indices. With a null
    /// handle, or a scenario whose `+10` word is zero while byte `+26` bit 3
    /// is clear, nothing is answered (value 0, inactive); a name it does not
    /// know answers 0, active. The value is clamped as `bcfc0` does.
    pub(super) fn component(&mut self, handle: u32, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let k = *self.k();
        let m = self.m;
        let names = EmblemNames {
            active: k.base.component,
            toggle: k.base.component_b,
            foreground: k.base.component_lo.wrapping_add(1),
            first_flag: k.base.component_lo_b.wrapping_add(1),
        };
        let flags = if handle == NONE { None } else { Some(self.b(body.wrapping_add(0x26))?) };
        let (raw, active) = object_compute_emblem_function_value(
            &mut self.fp,
            name,
            names,
            flags,
            || {
                let scenario = m.u32(k.globals.scenario)?;
                Some(scenario == 0 || m.u16(scenario.wrapping_add(0x10))? != 0)
            },
            |offset| m.u8(body.wrapping_add(offset)),
            k.one,
            k.emblem,
        ).ok_or(Decline::Fault)?;
        Ok(Some((self.clamp(raw), u8::from(active))))
    }

    /// `c6b90`: the unit level.
    pub(super) fn unit(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let k = *self.k();
        let n = k.levels.unit;
        let third = n.sub_c6cd2.wrapping_add(n.sub_c6cd9).wrapping_add(1);
        let second = n.sub_c6cd2.wrapping_add(n.sub_c6cd9);
        let answer = if name == n.c6bb0 {
            return self.given_field(body, 0x1b8);
        } else if name == n.c6bc5 {
            let v = self.animation_ratio(body)?;
            self.given_clamped(v)
        } else if name == n.c6c2f {
            let v = self.animation_ratio(body)?;
            let v = self.fp.sub(k.one, v);
            self.given_clamped(v)
        } else if name == n.c6bcf {
            let v = self.import_fraction(body)?;
            self.given_clamped(v)
        } else if name == n.c6bd7 {
            return self.given_field(body, 0x2c4);
        } else if name == n.c6bdf {
            // `c6beb`: zero while body `+10a` bit 2 or `+134` bit 18 is
            // set, else one; stored as it is.
            let held = (self.b(body.wrapping_add(0x10a))? >> 2) & 1 != 0
                || (self.w(body.wrapping_add(0x134))? >> 0x12) & 1 != 0;
            self.given_flag(!held)
        } else if name == n.c6c37 || name == n.c6d37 {
            // A byte over 255: body `+243`, or `+1f8`.
            let at = if name == n.c6c37 { 0x243 } else { 0x1f8 };
            let x = det::from_int(i32::from(self.b(body.wrapping_add(at))?));
            let v = self.fp.mul(x, k.curve.byte);
            self.given_clamped(v)
        } else if name == n.c6c3f {
            return self.given_field(body, 0x208);
        } else if name == n.c6cc6 {
            // `c6d0a`: one when body `+248` is set, or `+134` bit 1.
            let set = self.w(body.wrapping_add(0x248))? != NONE || (self.w(body.wrapping_add(0x134))? >> 1) & 1 != 0;
            self.given_flag(set)
        } else if name == n.c6d27 {
            let set = self.w(body.wrapping_add(0x24c))? != NONE;
            self.given_flag(set)
        } else if name == n.c6d2f {
            return self.given_field(body, 0x264);
        } else if name == n.sub_c6cd2 {
            return self.given_field(body, 0x2b0);
        } else if name == second {
            return self.given_field(body, 0x25c);
        } else if name == third {
            return self.given_field(body, 0x260);
        } else if name == n.c6d41 || name == n.c6d4a {
            let held = if name == n.c6d41 { n.weapon_c6d9a } else { n.weapon_c6d52 };
            return self.held_weapon(body, held);
        } else {
            return Ok(None);
        };
        Ok(answer)
    }

    /// `c6d9f`: the held weapon's answer to `name`. The weapon index is
    /// the signed byte at body `+212` (-1 is none); the weapon's handle is
    /// the word at `+218 + 4 × index`.
    fn held_weapon(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let index = i32::from(self.b(body.wrapping_add(0x212))? as i8);
        if index == -1 {
            return Ok(None);
        }
        let handle = self.w(body.wrapping_add((index as u32).wrapping_mul(4)).wrapping_add(0x218))?;
        if handle == NONE {
            return Ok(None);
        }
        let weapon = self.body(handle)?;
        self.weapon(handle, weapon, name)
    }

    /// `d1210`: the unit's import fraction. Nothing while the ramp's level
    /// (body `+334`) is not above zero. With its hold (`+338`) zero, the
    /// level over the definition's rise (`+1d4`), or one when the rise is
    /// not above the level; else, while the level is above the hold, the
    /// level less the hold over the definition's fall (`+1dc`), or nothing.
    fn import_fraction(&mut self, body: u32) -> R<u32> {
        let (level, hold) = (self.w(body.wrapping_add(0x334))?, self.w(body.wrapping_add(0x338))?);
        if !self.above(level, 0) {
            return Ok(0);
        }
        let def = self.definition(body)?;
        let one = self.k().one;
        if self.is_equal(hold, 0) {
            let rise = self.w(def.wrapping_add(0x1d4))?;
            Ok(if self.above(rise, level) { self.fp.div(level, rise) } else { one })
        } else if self.above(level, hold) {
            let fall = self.w(def.wrapping_add(0x1dc))?;
            let d = self.fp.sub(level, hold);
            Ok(self.fp.div(d, fall))
        } else {
            Ok(0)
        }
    }

    /// `d1410`: the animation record at body `+12a` (a signed offset from
    /// the body). For the two record kinds the compares name, zero when it
    /// holds no clip (its first word all ones, or its word at `+6` as
    /// `ffff`), and with a clip `1c6e30`'s ratio, which is the guest's; any
    /// other kind is one. The second kind's value is the first's
    /// complement.
    fn animation_ratio(&mut self, body: u32) -> R<u32> {
        let k = *self.k();
        let n = k.levels.unit;
        let record = body.wrapping_add(i32::from(self.h(body.wrapping_add(0x12a))? as i16) as u32);
        let kind = self.w(record.wrapping_add(0x7c))?;
        let complement = if kind == n.kind_d1444 {
            false
        } else if kind == n.kind_d145f {
            true
        } else {
            return Ok(k.one);
        };
        if self.w(record)? != NONE && self.h(record.wrapping_add(6))? != 0xffff {
            let ratio = self.clip_progress(record)?;
            return Ok(if complement { self.fp.sub(k.one, ratio) } else { ratio });
        }
        Ok(if complement { k.one } else { 0 })
    }

    /// `1c6e30`: how far the clip of the animation record has played, the
    /// record's position (`+1c`) over the clip's frame count, clamped to
    /// zero and one. The clip is the packed word at `+4` (`1daea0`'s
    /// element, in the record's graph tag at `+0`: its element array at
    /// `+30`, `0x6c` bytes each, and a slot's parent graph at `+50`/`+4c`;
    /// [`Self::clip_element`]), whose frame count is the word at element
    /// `+14`. A clip with no element half (`ffff`) is zero, as is one with
    /// no frames (`1c6e30` leaves its saved zero).
    fn clip_progress(&mut self, record: u32) -> R<u32> {
        let clip = self.w(record.wrapping_add(4))?;
        if (clip >> 16) as u16 == 0xffff {
            return Ok(0);
        }
        let tags = self.w(self.k().globals.tags)?;
        let graph = self.w(entry_layout::data_field(tags, self.w(record)?))?;
        let element = self.clip_element(graph, clip)?;
        let frames = i32::from(self.h(JmadAnimations::FRAME_COUNT.at(element))? as i16);
        if frames <= 0 {
            return Ok(0);
        }
        let position = self.w(record.wrapping_add(0x1c))?;
        let ratio = self.fp.div(position, det::from_int(frames));
        Ok(self.clamp(ratio))
    }

    /// `1daea0` without its preload (a cache request, not state): the
    /// element of a packed clip `(element << 16) | slot` in `graph`, or in
    /// the slot's parent graph (`1dafc0`: the slot's `+4` tag id, none
    /// when the slot is past the count). No element is a fault, as the
    /// guest would read at address zero.
    fn clip_element(&self, graph: u32, clip: u32) -> R<u32> {
        let (element, slot) = ((clip >> 16) as u16, clip as u16);
        let owner = if slot == 0xffff {
            graph
        } else {
            let slot = i32::from(slot as i16);
            if slot >= self.w(Jmad::INHERITANCE_COUNT.at(graph))? as i32 {
                return Err(Decline::Fault);
            }
            let slots = self.w(Jmad::INHERITANCE.at(graph))?;
            let row = slots.wrapping_add((slot as u32).wrapping_mul(JmadInheritance::SIZE));
            let parent = self.w(JmadInheritance::GRAPH.at(row))?;
            if parent == NONE {
                return Err(Decline::Fault);
            }
            let tags = self.w(self.k().globals.tags)?;
            self.w(entry_layout::data_field(tags, parent))?
        };
        let index = i32::from(element as i16);
        Ok(self.w(Jmad::ANIMATIONS.at(owner))?.wrapping_add((index as u32).wrapping_mul(JmadAnimations::SIZE)))
    }

    /// `de3b0`: the biped level, three names.
    pub(super) fn biped(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let names = self.k().levels.biped;
        let one = self.k().one;
        if name == names[0] {
            // `de471`: one while body `+3dc` is 2.
            let set = self.b(body.wrapping_add(0x3dc))? == 2;
            return Ok(self.given_clamped(if set { one } else { 0 }));
        }
        if name == names[1] {
            // `de45b`: one while body `+39d` is set; no answer otherwise.
            if self.b(body.wrapping_add(0x39d))? == 0 {
                return Ok(None);
            }
            return Ok(self.given_clamped(one));
        }
        if name != names[2] {
            return Ok(None);
        }
        // `de41f`: the length of body `+88` over the definition's `+2dc`,
        // in the x87; no answer unless the scale is above zero.
        let def = self.definition(body)?;
        let scale = self.w(def.wrapping_add(0x2dc))?;
        if !self.above(scale, 0) {
            return Ok(None);
        }
        let precision = self.precision()?;
        let x = self.load32(body.wrapping_add(0x88))?;
        let y = self.load32(body.wrapping_add(0x8c))?;
        let z = self.load32(body.wrapping_add(0x90))?;
        let s = precision.round(precision.round(x * x) + precision.round(y * y));
        let s = precision.round(s + precision.round(z * z));
        let length = precision.round(s.sqrt());
        let v = precision.round(length / f64::from(f32::from_bits(scale)));
        let bits = self.store32(v);
        Ok(self.given_clamped(bits))
    }

    /// `fbe70`: the projectile level, five names; values stored as they
    /// are.
    pub(super) fn projectile(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let n = self.k().levels.projectile;
        let one = self.k().one;
        if !n.contains(&name) {
            return Ok(None);
        }
        let def = self.definition(body)?;
        let flags = self.w(body.wrapping_add(0x12c))?;
        if name == n[0] {
            // `fbeda`: the body's `+168` over the definition's `+e0`.
            let limit = self.w(def.wrapping_add(0xe0))?;
            if self.is_equal(limit, 0) {
                return Ok(self.given(0));
            }
            let b168 = self.w(body.wrapping_add(0x168))?;
            let v = self.fp.div(b168, limit);
            return Ok(self.given(v));
        }
        if name == n[1] {
            return Ok(self.given_flag((flags >> 1) & 1 != 0));
        }
        if name == n[2] {
            let v = self.w(body.wrapping_add(0x158))?;
            return Ok(self.given(v));
        }
        if name == n[3] {
            return Ok(self.given_flag((flags >> 3) & 1 != 0));
        }
        // `fbf18`: one when flags bit 8 is set or the definition's `+17c`
        // or `+180` is zero; else the body's `+168` less the definition's
        // `+18c`, times its `+194`, clamped.
        if (flags >> 8) & 1 != 0 {
            return Ok(self.given(one));
        }
        for off in [0x17c, 0x180] {
            let v = self.w(def.wrapping_add(off))?;
            if self.is_equal(v, 0) {
                return Ok(self.given(one));
            }
        }
        let b168 = self.w(body.wrapping_add(0x168))?;
        let d18c = self.w(def.wrapping_add(0x18c))?;
        let d194 = self.w(def.wrapping_add(0x194))?;
        let v = self.fp.sub(b168, d18c);
        let v = self.fp.mul(v, d194);
        Ok(self.given_clamped(v))
    }

    /// `106d70`: the device level, seven names.
    pub(super) fn device(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let k = *self.k();
        let n = k.levels;
        let one = k.one;
        let Some(at) = n.device.iter().position(|&d| d == name) else {
            return Ok(None);
        };
        let def = self.definition(body)?;
        let answer = match at {
            // `106e46`: one while body `+134` is zero; then, with the
            // body's type byte 7 and a power group, the group's flags.
            0 => {
                let b134 = self.w(body.wrapping_add(0x134))?;
                let mut v = if self.is_equal(b134, 0) { one } else { 0 };
                if self.b(body.wrapping_add(0xaa))? != 7 {
                    return Ok(self.given_clamped(v));
                }
                let group = self.w(body.wrapping_add(0x13c))?;
                if group == NONE {
                    return Ok(self.given_clamped(v));
                }
                let groups = self.w(n.device_groups)?;
                let data = self.w(groups.wrapping_add(0x44))?;
                let record = data.wrapping_add((group & 0xffff).wrapping_mul(12));
                let flags = self.w(body.wrapping_add(0x1cc))?;
                if flags & 0x0d != 0 {
                    v = one;
                }
                let state = self.h(record.wrapping_add(2))?;
                if state & 1 != 0 && state & 2 != 0 {
                    v = one;
                }
                let b140 = self.w(body.wrapping_add(0x140))?;
                if !self.is_equal(b140, one) && flags & 0x10 == 0 {
                    return Ok(self.given_clamped(v));
                }
                return Ok(self.given(0));
            }
            // `106e1c`: one unless the threshold is below body `+140`.
            1 => {
                let b140 = self.w(body.wrapping_add(0x140))?;
                self.fp.check_compared(n.device_threshold);
                self.fp.check_compared(b140);
                let below = det::compare(n.device_threshold, b140) == std::cmp::Ordering::Less;
                self.given_clamped(if below { 0 } else { one })
            }
            2 => return self.given_field(body, 0x134),
            // `106ddc`: game seconds over the definition's `+10c`, times
            // the body's `+148` (a signed word).
            3 => {
                let period = self.w(def.wrapping_add(0x10c))?;
                if !self.above(period, 0) {
                    return Ok(self.given(0));
                }
                let clock = self.w(k.globals.game_time)?;
                let seconds = self.w(clock.wrapping_add(4))?;
                let count = i32::from(self.h(body.wrapping_add(0x148))? as i16);
                let v = self.fp.div(seconds, period);
                let v = self.fp.mul(v, det::from_int(count));
                self.given_clamped(v)
            }
            4 => return self.given_field(body, 0x140),
            // `106f75`: `|body +138| / definition +c0`, zero when either
            // is zero.
            5 => {
                let b138 = self.w(body.wrapping_add(0x138))?;
                let limit = self.w(def.wrapping_add(0xc0))?;
                if self.is_equal(b138, 0) || self.is_equal(limit, 0) {
                    return Ok(self.given(0));
                }
                let precision = self.precision()?;
                let x = self.load32(body.wrapping_add(0x138))?.abs();
                let d = self.load32(def.wrapping_add(0xc0))?;
                let bits = self.store32(precision.round(x / d));
                self.given_clamped(bits)
            }
            // `106eeb`: `|body +144|` over a magnitude chosen by the
            // body's flag word.
            _ => {
                let b144 = self.w(body.wrapping_add(0x144))?;
                if self.is_equal(b144, 0) {
                    return Ok(self.given(0));
                }
                let flags = self.w(body.wrapping_add(0x12c))?;
                let precision = self.precision()?;
                let epsilon = f64::from(f32::from_bits(n.device_epsilon));
                self.fp.check(n.device_epsilon);
                if flags & 8 == 0 {
                    // `106f47`: over the definition's `+c8`, zero below the
                    // floor.
                    let limit = self.load32(def.wrapping_add(0xc8))?;
                    if epsilon > limit.abs() {
                        return Ok(self.given(0));
                    }
                    let top = self.load32(body.wrapping_add(0x144))?.abs();
                    let bits = self.store32(precision.round(top / limit));
                    self.given_clamped(bits)
                } else if flags & 0x20 != 0 {
                    self.given(0)
                } else {
                    // `106f15`: over `|body +164|`, zero below the floor.
                    let limit = self.load32(body.wrapping_add(0x164))?.abs();
                    if epsilon > limit {
                        return Ok(self.given(0));
                    }
                    let top = self.load32(body.wrapping_add(0x144))?.abs();
                    let bits = self.store32(precision.round(top / limit));
                    self.given_clamped(bits)
                }
            }
        };
        Ok(answer)
    }
}
