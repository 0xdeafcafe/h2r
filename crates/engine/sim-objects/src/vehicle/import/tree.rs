//! `f6d4f`: the name tree. Each node compares the name (`edi`) signed
//! against a string ID: above goes right, equal takes the node's case,
//! below goes on. The leaves test equality; five pairs of names are found
//! by `sub edi, imm32` then `sub edi, imm8` (zero after the first is the
//! first name, after the second the second).

use super::{Out, Step, W, at_body, at_def, id, name, step};
use crate::callout::Callout;

/// Which name of a `sub edi` chain matched.
enum Chain {
    First,
    Second,
    Neither,
}

impl W {
    /// The chain whose `sub edi, imm32` and `sub edi, imm8` are read at
    /// `at`.
    fn chain<H: Callout>(&self, h: &H, at: (u32, u32)) -> Chain {
        let e = self.name.wrapping_sub(h.read_u32(at.0));
        if e == 0 {
            return Chain::First;
        }
        if e.wrapping_sub(step(h, at.1)) == 0 {
            return Chain::Second;
        }
        Chain::Neither
    }

    /// `f6d4f`: the root.
    pub(super) async fn search<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F6D4F);
        if n > k {
            return self.f73e8(h).await;
        }
        if n == k {
            return self.f7380(h);
        }
        let k = id(h, name::F6D64);
        if n > k {
            return self.f6f57(h).await;
        }
        if n == k {
            return self.f6f24(h).await;
        }
        let k = id(h, name::F6D76);
        if n > k {
            return self.f6e56(h).await;
        }
        if n == k {
            return self.scaled(h, at_def::LEFT_TURN).await;
        }
        let k = id(h, name::F6D88);
        if n > k {
            // `f6e01`.
            if n == id(h, name::F6E01) {
                return Ok(Out::Clamp(self.b(h, at_body::INPUT_374)));
            }
            if n == id(h, name::F6E09) {
                return Ok(self.f6e15(h).await);
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            return Ok(Out::Clamp(self.b(h, at_body::INPUT_370)));
        }
        if n == id(h, name::F6D92) {
            return Ok(self.f6dca(h).await);
        }
        if n == id(h, name::F6D9A) {
            return Ok(self.f6da6(h).await);
        }
        Ok(Out::Unknown)
    }

    /// `f6e56`.
    async fn f6e56<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F6E56);
        if n > k {
            // `f6eea`.
            if n == id(h, name::F6EEA) {
                return self.magnitude_over(h, at_def::RIGHT_SLIDE, at_body::INPUT_358).await;
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            return Ok(self.field_ratio(h, at_body::INPUT_378, at_def::ENGINE_MAXIMUM_ANGULAR_VELOCITY).await);
        }
        match self.chain(h, name::CHAINS[0]) {
            Chain::First => self.scaled(h, at_def::RIGHT_TURN).await,
            Chain::Second => self.magnitude_over(h, at_def::LEFT_SLIDE, at_body::INPUT_358).await,
            Chain::Neither => Ok(Out::Unknown),
        }
    }

    /// `f6f57`.
    async fn f6f57<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F6F57);
        if n > k {
            return self.f721a(h).await;
        }
        if n == k {
            return Ok(self.f71e2(h).await);
        }
        let k = id(h, name::F6F69);
        if n > k {
            // `f708f`.
            if n == id(h, name::F708F) {
                return self.f709b(h).await;
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            return self.speed_over_wider(h, at_def::FORWARD_SPEED, at_def::REVERSE_SPEED).await;
        }
        if n == id(h, name::F6F7B) {
            return self.f709b(h).await;
        }
        if n == id(h, name::F6F87) {
            return self.f6f93(h).await;
        }
        Ok(Out::Unknown)
    }

    /// `f721a`.
    async fn f721a<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F721A);
        if n > k {
            // `f731e`.
            if n == id(h, name::F731E) {
                return self.wider_over(h, at_def::FORWARD_SPEED, at_def::REVERSE_SPEED, at_body::SPEED).await;
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            return Ok(Out::Clamp(self.b(h, at_body::CONTACT_MEAN)));
        }
        match self.chain(h, name::CHAINS[1]) {
            Chain::First => self.f72af(h).await,
            Chain::Second => self.f723d(h).await,
            Chain::Neither => Ok(Out::Unknown),
        }
    }

    /// `f73e8`.
    async fn f73e8<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F73E8);
        if n > k {
            return self.f776b(h).await;
        }
        if n == k {
            return self.f7751(h).await;
        }
        let k = id(h, name::F73FA);
        if n > k {
            return self.f761f(h).await;
        }
        if n == k {
            return self.f75e5(h).await;
        }
        let k = id(h, name::F740C);
        if n > k {
            // `f756a`.
            if n == id(h, name::F756A) {
                return self.f7576(h).await;
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            // `f74f8`: zero while body `+34f` is zero.
            if h.read_u8(self.body.wrapping_add(at_body::IMPORT_ACTIVE)) == 0 {
                return Ok(Out::Value(0.0));
            }
            return self.speed_over_wider(h, at_def::FORWARD_SPEED, at_def::REVERSE_SPEED).await;
        }
        match self.chain(h, name::CHAINS[2]) {
            Chain::First => self.wider_over(h, at_def::LEFT_SLIDE, at_def::RIGHT_SLIDE, at_body::INPUT_358).await,
            Chain::Second => {
                // `f742f`: zero unless body `+4` has a bit of `0c`.
                if h.read_u8(self.body.wrapping_add(at_body::BODY_FLAGS)) & 0x0c == 0 {
                    return Ok(Out::Value(0.0));
                }
                self.speed_over_wider(h, at_def::FORWARD_SPEED, at_def::REVERSE_SPEED).await
            }
            Chain::Neither => Ok(Out::Unknown),
        }
    }

    /// `f761f`.
    async fn f761f<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F761F);
        if n > k {
            // `f7732`.
            if n == id(h, name::F7732) {
                return Ok(self.field_ratio(h, at_body::TREADS[1], at_def::WHEEL_CIRCUMFERENCE).await);
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            return self.f7718(h).await;
        }
        match self.chain(h, name::CHAINS[3]) {
            Chain::First => self.f7655(h).await,
            Chain::Second => Ok(self.field_ratio(h, at_body::TREADS[0], at_def::WHEEL_CIRCUMFERENCE).await),
            Chain::Neither => Ok(Out::Unknown),
        }
    }

    /// `f776b`; every miss below it is `f7829` (`f77fe` is the same code).
    async fn f776b<H: Callout>(&mut self, h: &mut H) -> Step<Out> {
        let n = self.name as i32;
        let k = id(h, name::F776B);
        if n > k {
            // `f780a`.
            let k = id(h, name::F780A);
            if n > k {
                // `f7821`.
                if n == id(h, name::F7821) {
                    return self.f7835(h).await;
                }
                return Ok(Out::Unknown);
            }
            if n == k {
                return Ok(self.field_ratio(h, at_body::FRONT_WHEEL_TRAVEL, at_def::WHEEL_CIRCUMFERENCE).await);
            }
            return match self.chain(h, name::CHAINS[4]) {
                Chain::First | Chain::Second => self.f7835(h).await,
                Chain::Neither => Ok(Out::Unknown),
            };
        }
        if n == k {
            return Ok(self.field_ratio(h, at_body::FRONT_WHEEL_TRAVEL, at_def::WHEEL_CIRCUMFERENCE).await);
        }
        let k = id(h, name::F7779);
        if n > k {
            // `f77f6`.
            if n == id(h, name::F77F6) {
                return Ok(self.field_ratio(h, at_body::FRONT_WHEEL_TRAVEL, at_def::WHEEL_CIRCUMFERENCE).await);
            }
            return Ok(Out::Unknown);
        }
        if n == k {
            return self.f7835(h).await;
        }
        if n == id(h, name::F7787) {
            return self.f77ae(h).await;
        }
        if n == id(h, name::F778F) {
            return Ok(self.field_ratio(h, at_body::FRONT_WHEEL_TRAVEL, at_def::WHEEL_CIRCUMFERENCE).await);
        }
        Ok(Out::Unknown)
    }
}
