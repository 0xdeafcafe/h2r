//! The cases that answer from flags and guest calls, the mean and the
//! blend of two ratios, and the cases whose calls stack words for a later
//! call. The single-ratio cases are in `super::ratios`.

use guest_layout::entry::GuestCall;

use super::{Out, Step, W, addr, at_body, at_def, call, name};
use crate::callout::Callout;

impl W {
    /// `f6da6`: one while body `+148` bit 12 is set (unclamped); else the
    /// unit's fraction `d1210`, clamped (`f6dc5`).
    pub(super) async fn f6da6<H: Callout>(&mut self, h: &mut H) -> Out {
        if h.read_u32(self.body.wrapping_add(at_body::MODE)) & 0x1000 != 0 {
            return Out::Value(h.f32_at(addr::ONE));
        }
        let c = GuestCall::new(call::FRACTION).eax(self.object);
        let level = self.frame();
        let r = self.call(h, "vehicle import f6d10: the unit's fraction d1210", level, c).await;
        Out::Clamp(f32::from_bits(r.xmm0 as u32))
    }

    /// `f6dca`: one when `f5d70` answers, body `+148` bit 1 is set or body
    /// `+348` bit 5 is set; else zero (`f6dd1`). Unclamped.
    pub(super) async fn f6dca<H: Callout>(&mut self, h: &mut H) -> Out {
        let c = GuestCall::new(call::HOLD).eax(self.object);
        let level = self.frame();
        let r = self.call(h, "vehicle import f6d10: the hold f5d70", level, c).await;
        let set = r.eax as u8 != 0
            || h.read_u8(self.body.wrapping_add(at_body::MODE)) & 2 != 0
            || (h.read_u8(self.body.wrapping_add(at_body::STATE)) >> 5) & 1 != 0;
        Out::Value(if set { h.f32_at(addr::ONE) } else { 0.0 })
    }

    /// `f6e15`: one when `e6fe0` finds the unit's state `32h`, else zero
    /// (`f6e21`). Unclamped.
    pub(super) async fn f6e15<H: Callout>(&mut self, h: &mut H) -> Out {
        let c = GuestCall::new(call::STATE).eax(self.object).ecx(0x32);
        let level = self.frame();
        let r = self.call(h, "vehicle import f6d10: the state test e6fe0", level, c).await;
        Out::Value(if r.eax as u8 == 0 { 0.0 } else { h.f32_at(addr::ONE) })
    }

    /// `body +a / definition +b` through `f78b0`, clamped (`f6ed7`, `f71aa`
    /// without the gate, `f7642`, `f773e`, `f779b`).
    pub(super) async fn field_ratio<H: Callout>(&mut self, h: &mut H, a: u32, b: u32) -> Out {
        let x = h.read_u32(self.body.wrapping_add(a));
        let y = h.read_u32(self.def.wrapping_add(b));
        let level = self.frame();
        Out::Clamp(self.ratio(h, level, x, y).await)
    }

    /// `f7380`: `|min(body +354, 0)| / |definition +1f8|` (`fdiv`) when
    /// `|definition +1f8|` is above the floor, else zero; the quotient
    /// through `E+4`, clamped. No call.
    pub(super) fn f7380<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let at = self.slot4();
        if self.s.above(self.b(h, at_body::SPEED), 0.0) {
            h.write_u32(at, 0);
        } else {
            // `f7395`.
            let m = h.read_u32(self.body.wrapping_add(at_body::SPEED));
            h.write_u32(at, m);
        }
        // `f73a3`.
        self.x.fld(self.d(h, at_def::REVERSE_SPEED))?;
        self.x.fabs()?;
        self.x.fld_st(0)?;
        self.x.fabs()?;
        self.x.fld(h.f32_at(addr::FLOOR))?;
        self.x.fxch(1)?;
        let ja = self.x.fcomip()?;
        self.x.fpop()?;
        let mut v = 0.0;
        if ja {
            self.x.fld(h.f32_at(at))?;
            self.x.fabs()?;
            self.x.fdiv_st(1)?;
            let q = self.x.fstp()?;
            h.put_f32(at, q);
            v = h.f32_at(at);
        }
        // `f73e1`.
        self.x.fpop()?;
        Ok(Out::Clamp(v))
    }

    /// `f6f93`: zero when body `+38b` is `fe` or `ff` (unclamped); else the
    /// mean of `|body +358| / max(|definition +22c|, |definition +230|)`
    /// and `body +378 / definition +264` (`f7004`, `f701a`), clamped.
    pub(super) async fn f6f93<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let cl = h.read_u8(self.body.wrapping_add(at_body::GEAR));
        if cl == 0xfe || cl == 0xff {
            return Ok(Out::Value(0.0));
        }
        let wide = self.wider(h, at_def::LEFT_SLIDE, at_def::RIGHT_SLIDE)?;
        // `f6fe8`.
        self.x.fld(self.b(h, at_body::INPUT_358))?;
        h.put_f32(self.slot4(), wide);
        let y = h.read_u32(self.slot4());
        self.x.fabs()?;
        let x = self.x.fstp()?;
        let level = self.frame();
        let first = self.ratio(h, level, x.to_bits(), y).await;
        // `f7004`: `movaps xmm1, xmm0`, then the second ratio.
        self.xmm1 = Some(first);
        let x = h.read_u32(self.body.wrapping_add(at_body::INPUT_378));
        let y = h.read_u32(self.def.wrapping_add(at_def::ENGINE_MAXIMUM_ANGULAR_VELOCITY));
        let second = self.ratio(h, level, x, y).await;
        // `f701a`.
        let sum = self.s.add(first, second);
        let half = h.f32_at(addr::HALF);
        Ok(Out::Clamp(self.s.mul(sum, half)))
    }

    /// `f709b`: with definition `+1f0` (a word) 0 or 1, `body +378 /
    /// definition +264` (`f71aa`); otherwise the two ratios `f70c6` to
    /// `f7156` blend by body `+34c`, the vector and the float picked by
    /// `f8070`'s answers. Then the gate `f71c0`.
    pub(super) async fn f709b<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let w = h.read_u16(self.def.wrapping_add(at_def::VEHICLE_TYPE));
        let level = self.frame();
        if w == 1 || w == 0 {
            // `f71aa`, then `f71bd`.
            let x = h.read_u32(self.body.wrapping_add(at_body::INPUT_378));
            let y = h.read_u32(self.def.wrapping_add(at_def::ENGINE_MAXIMUM_ANGULAR_VELOCITY));
            let v = self.ratio(h, level, x, y).await;
            return Ok(self.gate(h, v));
        }
        // `f70c6`: the vector at body `+3f0` when bit 7 is set, else `+88`.
        let vector = if self.flag(h).await { at_body::FLAGGED_VECTOR } else { at_body::VELOCITY[0] };
        let vector = self.body.wrapping_add(vector);
        // `f70e1`: body `+3dc` when it is set now, else `+354`, over `E+8`.
        let at = if self.flag(h).await { at_body::FLAGGED_SPEED } else { at_body::SPEED };
        let f = h.read_u32(self.body.wrapping_add(at));
        let object = h.read_u32(self.slot4());
        h.write_u32(self.slot8(), f);
        let limit2 = self.limit_of(h, level, object, 2).await;
        // `f710a`: `|body +70 . vector|`.
        self.x.fld(self.b(h, at_body::FORWARD[2]))?;
        self.x.fmul(h.f32_at(vector.wrapping_add(8)))?;
        self.x.fld(self.b(h, at_body::FORWARD[1]))?;
        self.x.fmul(h.f32_at(vector.wrapping_add(4)))?;
        self.x.faddp()?;
        self.x.fld(self.b(h, at_body::FORWARD[0]))?;
        self.x.fmul(h.f32_at(vector))?;
        self.x.faddp()?;
        self.x.fabs()?;
        let x = self.x.fstp()?;
        let first = self.ratio(h, level, x.to_bits(), limit2.to_bits()).await;
        // `f7133`: `movaps xmm3, xmm0`.
        self.xmm3 = Some(first);
        let limit0 = self.limit_of(h, level, object, 0).await;
        // `f713f`.
        self.x.fld(h.f32_at(self.slot8()))?;
        self.x.fabs()?;
        let x = self.x.fstp()?;
        let second = self.ratio(h, level, x.to_bits(), limit0.to_bits()).await;
        let v = self.blend(h, first, second);
        Ok(self.gate(h, v))
    }

    /// `f78e0 (object, index)` for `f709b`, whose `eax` is the object read
    /// back from `E+4`.
    async fn limit_of<H: Callout>(&mut self, h: &mut H, level: u32, object: u32, index: u32) -> f32 {
        let c = GuestCall::new(call::LIMIT).eax(object).args([index]);
        let r = self.call(h, "vehicle import f6d10: the limit f78e0", level, c).await;
        f32::from_bits(r.xmm0 as u32)
    }

    /// `f7156`: the weight `w = clamp((body +34c * k + 1) * half, 0, 1)`
    /// mixes the two ratios: `(1 - w) * first + w * second`.
    fn blend<H: Callout>(&mut self, h: &H, first: f32, second: f32) -> f32 {
        let count = f32::from(h.read_u8(self.body.wrapping_add(at_body::BLEND_COUNT)));
        let one = h.f32_at(addr::ONE);
        let mut w = self.s.mul(count, h.f32_at(addr::BLEND_SCALE));
        w = self.s.add(w, one);
        w = self.s.mul(w, h.f32_at(addr::HALF));
        if self.s.above(0.0, w) {
            w = 0.0;
        } else if self.s.above(w, one) {
            // `f718a`.
            w = one;
        }
        // `f7192`.
        let rest = self.s.sub(one, w);
        let w = self.s.mul(w, second);
        let rest = self.s.mul(rest, first);
        self.s.add(rest, w)
    }

    /// `f71c0`: for `F708F`'s name, zero with `bl` clear when body `+25c`
    /// is not above zero (`comiss xmm2, [esi+25c]; jb`; unordered is
    /// below); otherwise `bl` set and the value clamped (`f71db`).
    fn gate<H: Callout>(&mut self, h: &H, v: f32) -> Out {
        if self.name == h.read_u32(name::F71C0) && self.s.at_least(0.0, self.b(h, at_body::PULL)) {
            return Out::Value(0.0);
        }
        Out::Active(v)
    }

    /// `f71e2`: `max(body +354, 0)` (zero when zero is above it) through
    /// `E+4`, over `f78e0`'s limit 0 (`f720a`), clamped.
    pub(super) async fn f71e2<H: Callout>(&mut self, h: &mut H) -> Out {
        let at = self.slot4();
        if self.s.above(0.0, self.b(h, at_body::SPEED)) {
            h.write_u32(at, 0);
        } else {
            // `f71f3`.
            let m = h.read_u32(self.body.wrapping_add(at_body::SPEED));
            h.write_u32(at, m);
        }
        // `f7201`.
        let level = self.frame();
        let limit = self.limit(h, level, 0).await;
        let x = h.read_u32(at);
        Out::Clamp(self.ratio(h, level, x, limit.to_bits()).await)
    }

    /// `f75e5`: `11d580` writes the part of body `+88` across body `+70`
    /// at `E-18` (`esi`), and the part along it at `E-c` (`eax`, retail's
    /// `[esp+1c]`: with `eax` 0 it would use its own frame, with any other
    /// it writes there); its length over the pushed limit (`f75fb`, `f7607`),
    /// squared (`f7610`), clamped.
    pub(super) async fn f75e5<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let out = self.esp.wrapping_sub(0x18);
        let c = GuestCall::new(call::ACROSS)
            .eax(self.esp.wrapping_sub(0xc))
            .esi(out)
            .edx(self.body.wrapping_add(at_body::VELOCITY[0]))
            .ecx(self.body.wrapping_add(at_body::FORWARD[0]));
        let level = self.frame();
        self.call(h, "vehicle import f6d10: the part across 11d580", level, c).await;
        // `11d580` leaves its own `xmm1`.
        self.xmm1 = None;
        // `f75fb`.
        let limit = h.read_u32(addr::PUSH_F75FB);
        let pushed = self.push(h, level, limit);
        let len = self.length(h, pushed, out).await?;
        let r = self.ratio(h, level, len.to_bits(), limit).await;
        Ok(Out::Clamp(self.s.mul(r, r)))
    }

    /// `f77ae`: `(|body +88| / limit 0) * body +374 - offset` over the
    /// pushed limit (`f77bc` to `f77f1`), clamped.
    pub(super) async fn f77ae<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let limit = h.read_u32(addr::PUSH_F77AE);
        let level = self.frame();
        let l1 = self.push(h, level, limit);
        let limit0 = self.limit(h, l1, 0).await;
        // `f77bc`: the limit pushed for the ratio after the length.
        let l2 = self.push(h, l1, limit0.to_bits());
        let len = self.length(h, l2, self.body.wrapping_add(at_body::VELOCITY[0])).await?;
        // `f77cd`.
        let r = self.ratio(h, l1, len.to_bits(), limit0.to_bits()).await;
        // `f77d6`.
        let v = self.s.mul(r, self.b(h, at_body::INPUT_374));
        let v = self.s.sub(v, h.f32_at(addr::OFFSET));
        Ok(Out::Clamp(self.ratio(h, level, v.to_bits(), limit).await))
    }
}
