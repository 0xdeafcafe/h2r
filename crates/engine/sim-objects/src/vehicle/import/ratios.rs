//! The cases that are one ratio `f78b0 (x, y)` of an x87 quantity over a
//! limit, clamped: `x` a magnitude or an `|a . b|` stored as binary32
//! (`fstp dword [esp]`), `y` a definition magnitude through `E+4` or
//! `f78e0`'s limit by index.

use super::{Out, Step, W, addr, at_body, at_def};
use crate::callout::Callout;

impl W {
    /// `f6e3f` (`off` `204`) and `f6ea3` (`208`), then `f6eb8`:
    /// `|body +35c|` over `|definition +off * k|`.
    pub(super) async fn scaled<H: Callout>(&mut self, h: &mut H, off: u32) -> Step<Out> {
        self.x.fld(self.d(h, off))?;
        self.x.fmul(h.f32_at(addr::SPEED_SCALE))?;
        self.x.fabs()?;
        let v = self.x.fstp()?;
        h.put_f32(self.slot4(), v);
        let y = h.read_u32(self.slot4());
        self.x.fld(self.b(h, at_body::STEER))?;
        self.x.fabs()?;
        self.stored_ratio(h, y).await
    }

    /// `f6e75` (`22c` over `358`) and `f6ef6` (`230` over `358`):
    /// `|body +b|` over `|definition +a|`, through `E+4`.
    pub(super) async fn magnitude_over<H: Callout>(&mut self, h: &mut H, a: u32, b: u32) -> Step<Out> {
        self.x.fld(self.d(h, a))?;
        self.x.fabs()?;
        let v = self.x.fstp()?;
        h.put_f32(self.slot4(), v);
        let y = h.read_u32(self.slot4());
        self.x.fld(self.b(h, b))?;
        self.x.fabs()?;
        self.stored_ratio(h, y).await
    }

    /// `f732a` (`1f4`, `1f8` over `354`) and `f74a2` (`22c`, `230` over
    /// `358`): `|body +over|` over the wider of `|definition +a|` and
    /// `|definition +b|`.
    pub(super) async fn wider_over<H: Callout>(&mut self, h: &mut H, a: u32, b: u32, over: u32) -> Step<Out> {
        let wide = self.wider(h, a, b)?;
        self.x.fld(self.b(h, over))?;
        h.put_f32(self.slot4(), wide);
        let y = h.read_u32(self.slot4());
        self.x.fabs()?;
        self.stored_ratio(h, y).await
    }

    /// `f702b`, and `f742f` and `f74f8` past their tests: the length of
    /// body `+88` (`24590`, called with the wider limit pushed) over the
    /// wider of `|definition +a|` and `|definition +b|` (`f707e`, `f7087`).
    pub(super) async fn speed_over_wider<H: Callout>(&mut self, h: &mut H, a: u32, b: u32) -> Step<Out> {
        let wide = self.wider(h, a, b)?;
        h.put_f32(self.slot4(), wide);
        let y = h.read_u32(self.slot4());
        let level = self.frame();
        let pushed = self.push(h, level, y);
        let len = self.length(h, pushed, self.body.wrapping_add(at_body::VELOCITY[0])).await?;
        Ok(Out::Clamp(self.ratio(h, level, len.to_bits(), y).await))
    }

    /// `f6f24`, then `f6f2d`: `|body +7c . body +88|` (`+90 * +84`, `+8c *
    /// +80`, `+7c * +88`) over limit 2.
    pub(super) async fn f6f24<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let level = self.frame();
        let limit = self.limit(h, level, 2).await;
        self.x.fld(self.b(h, at_body::VELOCITY[2]))?;
        self.x.fmul(self.b(h, at_body::UP[2]))?;
        self.x.fld(self.b(h, at_body::VELOCITY[1]))?;
        self.x.fmul(self.b(h, at_body::UP[1]))?;
        self.x.faddp()?;
        self.x.fld(self.b(h, at_body::UP[0]))?;
        self.x.fmul(self.b(h, at_body::VELOCITY[0]))?;
        self.x.faddp()?;
        self.abs_ratio(h, limit.to_bits()).await
    }

    /// `f72af`: `|body +35c|` over the wider of `|definition +204 * k|` and
    /// `|definition +208 * k|`, through `E+4` and `E+8`.
    pub(super) async fn f72af<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let (a, b) = (self.slot4(), self.slot8());
        let k = h.f32_at(addr::SPEED_SCALE);
        self.x.fld(self.d(h, at_def::LEFT_TURN))?;
        self.x.fmul(k)?;
        self.x.fabs()?;
        let v = self.x.fstp()?;
        h.put_f32(a, v);
        self.x.fld(self.d(h, at_def::RIGHT_TURN))?;
        let mut wide = h.f32_at(a);
        self.x.fmul(h.f32_at(addr::SPEED_SCALE))?;
        self.x.fabs()?;
        let v = self.x.fst()?;
        h.put_f32(b, v);
        self.x.fld(h.f32_at(a))?;
        let ja = self.x.fcomip()?;
        self.x.fpop()?;
        if !ja {
            wide = h.f32_at(b);
        }
        // `f72f8`.
        self.x.fld(self.b(h, at_body::STEER))?;
        h.put_f32(a, wide);
        let y = h.read_u32(a);
        self.x.fabs()?;
        self.stored_ratio(h, y).await
    }

    /// `f723d`: the cross product of body `+70` and `+7c` into `E-18`,
    /// `E-14`, `E-10` (`fsubp`: `st(1) - st(0)`), then (`f7288`) its dot
    /// with body `+88` over limit 2.
    pub(super) async fn f723d<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let e = |x: u32| self.esp.wrapping_sub(x);
        let (c0, c1, c2) = (e(0x18), e(0x14), e(0x10));
        self.x.fld(self.b(h, at_body::FORWARD[2]))?;
        self.x.fmul(self.b(h, at_body::UP[1]))?;
        self.x.fld(self.b(h, at_body::FORWARD[1]))?;
        self.x.fmul(self.b(h, at_body::UP[2]))?;
        self.x.fsubp()?;
        let v = self.x.fstp()?;
        h.put_f32(c0, v);
        self.x.fld(self.b(h, at_body::FORWARD[0]))?;
        self.x.fmul(self.b(h, at_body::UP[2]))?;
        self.x.fld(self.b(h, at_body::UP[0]))?;
        self.x.fmul(self.b(h, at_body::FORWARD[2]))?;
        self.x.fsubp()?;
        let v = self.x.fstp()?;
        h.put_f32(c1, v);
        self.x.fld(self.b(h, at_body::UP[0]))?;
        self.x.fmul(self.b(h, at_body::FORWARD[1]))?;
        self.x.fld(self.b(h, at_body::FORWARD[0]))?;
        self.x.fmul(self.b(h, at_body::UP[1]))?;
        self.x.fsubp()?;
        let v = self.x.fstp()?;
        h.put_f32(c2, v);
        let level = self.frame();
        let limit = self.limit(h, level, 2).await;
        // `f7288`.
        self.x.fld(h.f32_at(c2))?;
        self.x.fmul(self.b(h, at_body::VELOCITY[2]))?;
        self.x.fld(h.f32_at(c1))?;
        self.x.fmul(self.b(h, at_body::VELOCITY[1]))?;
        self.x.faddp()?;
        self.x.fld(h.f32_at(c0))?;
        self.x.fmul(self.b(h, at_body::VELOCITY[0]))?;
        self.x.faddp()?;
        self.abs_ratio(h, limit.to_bits()).await
    }

    /// `f7576`: `|body +70 . body +88|` (`+78 * +90`, `+74 * +8c`, `+88 *
    /// +70`) over the wider of `|definition +1f4|` and `|definition +1f8|`.
    pub(super) async fn f7576<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let wide = self.wider(h, at_def::FORWARD_SPEED, at_def::REVERSE_SPEED)?;
        // `f75b3`.
        self.x.fld(self.b(h, at_body::FORWARD[2]))?;
        h.put_f32(self.slot4(), wide);
        self.x.fmul(self.b(h, at_body::VELOCITY[2]))?;
        let y = h.read_u32(self.slot4());
        self.x.fld(self.b(h, at_body::FORWARD[1]))?;
        self.x.fmul(self.b(h, at_body::VELOCITY[1]))?;
        self.x.faddp()?;
        self.x.fld(self.b(h, at_body::VELOCITY[0]))?;
        self.x.fmul(self.b(h, at_body::FORWARD[0]))?;
        self.x.faddp()?;
        self.abs_ratio(h, y).await
    }

    /// `f7655`: the larger of `|body +354|` over the wider of
    /// `|definition +1f4|` and `|definition +1f8|`, and `|body +358|` over
    /// the wider of `|definition +22c|` and `|definition +230|` (`f76ae`,
    /// `f770a`: the first when above the second), clamped.
    pub(super) async fn f7655<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let at = self.slot4();
        self.x.fld(self.d(h, at_def::FORWARD_SPEED))?;
        self.x.fld(self.d(h, at_def::REVERSE_SPEED))?;
        self.x.fabs()?;
        let v = self.x.fstp()?;
        h.put_f32(at, v);
        self.x.fabs()?;
        self.x.fld(h.f32_at(at))?;
        self.x.fxch(1)?;
        let ja = self.x.fcomip()?;
        self.x.fpop()?;
        let pick = if ja { at_def::FORWARD_SPEED } else { at_def::REVERSE_SPEED };
        // `f7692`.
        self.x.fld(self.d(h, pick))?;
        self.x.fabs()?;
        let v = self.x.fstp()?;
        h.put_f32(at, v);
        let y = h.read_u32(at);
        self.x.fld(self.b(h, at_body::SPEED))?;
        self.x.fabs()?;
        let x = self.x.fstp()?;
        let level = self.frame();
        let first = self.ratio(h, level, x.to_bits(), y).await;
        // `f76ae`: `movaps xmm1, xmm0` between the `fld` and the rest.
        self.xmm1 = Some(first);
        let wide = self.wider(h, at_def::LEFT_SLIDE, at_def::RIGHT_SLIDE)?;
        // `f76ee`.
        self.x.fld(self.b(h, at_body::INPUT_358))?;
        h.put_f32(at, wide);
        let y = h.read_u32(at);
        self.x.fabs()?;
        let x = self.x.fstp()?;
        let second = self.ratio(h, level, x.to_bits(), y).await;
        // `f770a`.
        Ok(Out::Clamp(if self.s.above(first, second) { first } else { second }))
    }

    /// `f7718`, then `f7721`: `|body +354 - body +35c|` over limit 2.
    pub(super) async fn f7718<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let level = self.frame();
        let limit = self.limit(h, level, 2).await;
        self.x.fld(self.b(h, at_body::SPEED))?;
        self.x.fop(x87::abi::arith_op::SUB, self.b(h, at_body::STEER))?;
        self.abs_ratio(h, limit.to_bits()).await
    }

    /// `f7751`, then `f775a`: `|body +35c + body +354|` over limit 2.
    pub(super) async fn f7751<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let level = self.frame();
        let limit = self.limit(h, level, 2).await;
        self.x.fld(self.b(h, at_body::STEER))?;
        self.x.fop(x87::abi::arith_op::ADD, self.b(h, at_body::SPEED))?;
        self.abs_ratio(h, limit.to_bits()).await
    }

    /// `f7835`, then `f783e`: `|body +354|` over limit 2.
    pub(super) async fn f7835<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let level = self.frame();
        let limit = self.limit(h, level, 2).await;
        self.x.fld(self.b(h, at_body::SPEED))?;
        self.abs_ratio(h, limit.to_bits()).await
    }
}
