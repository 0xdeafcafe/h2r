//! `fe5ff..fefee`: the trigger loop. For trigger `i` with the definition's
//! record `t` (`40` bytes at definition `+2cc`): the trigger's body state
//! is `0c` bytes at body `+20c`: `+0` the state byte, `+2` a countdown
//! word, `+4` flag bits, `+8` an effect handle (field names L).
//!
//! Each iteration counts the word down, reads the trigger's two input
//! bytes (down and held: the frame bytes `[S+1c..+21]` chosen by `t`'s `+4`,
//! and down when state bit 7 is set) unless not ready, then runs the
//! state's arm:
//!
//! | State | Arm | Calls |
//! |---|---|---|
//! | 0 idle | by `t`'s `+6` | `102540` (start barrel `+8` or `+0a`), `102f70` (stop), `103a90`, `103ce0`, `103b10`, `103bd0`, `103c40`, `1027b0`, `106280` |
//! | 1 | | `102d60` when the countdown is zero; else the barrel marked and the effect ended by `177260` |
//! | 2 | | `102e10`, `102f10`; or the effect ended |
//! | 3, 7 | | `106280`, `103c40`; 7 resets, 3 starts the barrel |
//! | 4 | none | |
//! | 5 | | `106280`, `102540`, `103bd0`, `103c40`, `103b70` |
//! | 6 | | `1061c0`, `102540`, `103bd0`, `103b70` |
//!
//! Then the result is set when the state is not zero or an input is on.
//! Barrel `n`'s state is body `+1a4 + n × 34`; marking it is `or byte [+4],
//! 1`.
//!
//! Every weapon runs this loop, another game's converted ones too. The
//! charge arm (3) and state 1 ask a registered step's [`ChargeRule`]
//! ([`super::registered::charge`]; docs/games/h3/weapons.md, "What Halo 2's
//! update does not do"): a fresh press per charge (bit 0, as the latch
//! arm's) and the first barrel marked every held tick of the charge. With
//! no step the rule is the default and the arm is Halo 2's.
//!
//! [`ChargeRule`]: crate::weapon_steps::ChargeRule

use super::*;
use super::part::{BARREL_SIZE, BARREL_STATES, BarrelState, TRIGGER_STATES, TriggerState, WeaponPart};
use crate::kind_part::in_body;

/// A trigger of the definition (`40` bytes at `+2cc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    /// `+4`: which frame input pair the trigger reads.
    pub input: i16,
    /// `+6`: the idle arm.
    pub idle: i16,
    /// `+8`, `+a`: the barrels it drives, `ffff` for none.
    pub first: u16,
    pub second: u16,
    /// `+18`: the arm the second shot takes.
    pub mode: i16,
    /// `+1a`: the arm the first shot takes.
    pub arm: i16,
}

/// The frame bytes `1027b0` and `106280` and `1061c0` fill.
pub const OUT_FIRST: usize = 0x18;
pub const OUT_SECOND: usize = 0x19;
pub const OUT_THIRD: usize = 0x1a;
pub const OUT_FLAG: usize = 0x1b;
pub const OUT_BYTE: usize = 0x17;
/// The words `106280` and `1061c0` fill.
pub const WORD_OWNER: usize = 0x3c;
pub const WORD_LINK: usize = 0x40;
pub const WORD_TEST: usize = 0x44;

/// Body offsets of the trigger input bytes and the aim node.
const INPUT_HELD: u32 = in_body(WeaponPart::INPUT_HELD).offset;
const INPUT_LAST: u32 = in_body(WeaponPart::INPUT_LAST).offset;
const INPUT_EDGE: u32 = in_body(WeaponPart::INPUT_EDGE).offset;
const TARGET_NODE: u32 = in_body(WeaponPart::TARGET_NODE).offset;
const BITS_FIRE: u32 = 0x40;

struct Tr<'a, H> {
    host: &'a mut H,
    body: &'a mut ObjectRecord,
    frame: &'a mut Frame,
    object: u32,
    holder: u32,
    i: u32,
    t: &'a Trigger,
    /// Body `+20c + i × c`.
    ts: u32,
}

/// `movsx` of a barrel field, then `* 34` and the base of its `+4`.
pub(super) fn barrel_mark(barrel: u16) -> u32 {
    (BARREL_STATES + BarrelState::FLAGS.offset).wrapping_add((barrel as i16 as i32 as u32).wrapping_mul(BARREL_SIZE))
}

pub(super) async fn run<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    holder: u32,
    def: &Definition,
) {
    if def.trigger_count <= 0 {
        return;
    }
    let mut i = 0u32;
    loop {
        let t = def.triggers[i as usize];
        let mut tr = Tr { host: &mut *host, body: &mut *body, frame: &mut *frame, object, holder, i, t: &t, ts: TRIGGER_STATES + TriggerState::SIZE * i };
        tr.iteration().await;
        i = i.wrapping_add(1);
        if (i as u16 as i16 as i32) >= def.trigger_count {
            break;
        }
    }
}

impl<H: WeaponHost> Tr<'_, H> {
    fn bits(&self) -> u32 {
        self.body.b32(self.ts + 4)
    }
    fn set_bits(&mut self, v: u32) {
        self.body.put32(self.ts + 4, v);
    }
    fn or_bits(&mut self, m: u32) {
        self.set_bits(self.bits() | m);
    }
    fn clear_bits(&mut self, m: u32) {
        self.set_bits(self.bits() & !m);
    }
    fn down(&self) -> bool {
        self.frame.get(Frame::DOWN) != 0
    }
    fn held(&self) -> bool {
        self.frame.get(Frame::HELD) != 0
    }
    fn not_ready(&self) -> bool {
        self.frame.get(Frame::NOT_READY) != 0
    }
    fn mark(&mut self, barrel: u16) {
        let at = barrel_mark(barrel);
        self.body.put8(at, self.body.b8(at) | 1);
    }
    /// `102540(object, barrel, 0)`: its `al`.
    async fn start(&mut self, barrel: u16) -> bool {
        self.host.start(self.body, self.object, u32::from(barrel)).await
    }
    /// A barrel the trigger names, started; the barrel is marked when it
    /// starts.
    async fn begin(&mut self, barrel: u16) -> bool {
        if barrel == 0xffff {
            return false;
        }
        let ok = self.start(barrel).await;
        if ok {
            self.mark(barrel);
        }
        ok
    }
    async fn stop(&mut self, barrel: u16) {
        self.host.stop(self.body, self.object, barrel).await;
    }
    /// `feb93`: the bits stored and both barrels stopped.
    async fn release(&mut self, bits: u32) {
        self.set_bits(bits);
        self.stop(self.t.first).await;
        self.stop(self.t.second).await;
    }
    /// `fec96`: the state byte and the countdown cleared.
    fn reset(&mut self) {
        self.body.put8(self.ts, 0);
        self.body.put16(self.ts + 2, 0);
    }
    fn countdown_zero(&self) -> bool {
        self.body.b16(self.ts + 2) == 0
    }
    /// The effect handle ended and cleared, if there is one.
    async fn effect_clear(&mut self) {
        let effect = self.body.b32(self.ts + 8);
        if effect != NONE {
            self.host.effect_end(self.body, effect).await;
            self.body.put32(self.ts + 8, NONE);
        }
    }
    async fn can_fire(&mut self) -> bool {
        self.host.can_fire(self.body, self.object, self.i).await
    }
    async fn fire(&mut self) {
        self.host.fire(self.body, self.object, self.i).await;
    }

    async fn iteration(&mut self) {
        self.frame.set(Frame::DOWN, 0);
        self.frame.set(Frame::HELD, 0);
        let cd = self.body.b16(self.ts + 2);
        if (cd as i16) > 0 {
            self.body.put16(self.ts + 2, cd.wrapping_sub(1));
            self.frame.set(Frame::RESULT, 1);
        }
        if !self.not_ready() {
            let at = (Frame::INPUTS as i32 + i32::from(self.t.input)) as usize;
            let (mut down, mut held) = (self.frame.get(at), self.frame.get(at + 4));
            // An AI in a seat that disallows AI shooting does not fire.
            if (down != 0 || held != 0) && self.host.ai_fire_held(self.body, self.object) {
                (down, held) = (0, 0);
            }
            self.frame.set(Frame::DOWN, down);
            self.frame.set(Frame::HELD, held);
            if self.body.b8(self.ts + TriggerState::FLAGS.offset) & 0x80 != 0 {
                self.frame.set(Frame::DOWN, 1);
            }
        }
        let state = self.body.b8(self.ts) as i8 as i32 as u32;
        match state {
            0 => self.idle().await,
            1 => self.state_one().await,
            2 => self.state_two().await,
            3 | 7 => self.state_three(state == 7).await,
            5 => self.state_five().await,
            6 => self.state_six().await,
            _ => {}
        }
        // `fefb0`.
        if self.body.b8(self.ts) != 0 || self.down() || self.held() {
            self.frame.set(Frame::RESULT, 1);
        }
    }

    /// State 0 by the trigger's `+6`.
    async fn idle(&mut self) {
        let t = *self.t;
        match t.idle as i32 as u32 {
            0 => {
                if (self.down() || self.held()) && self.begin(t.first).await {
                    self.or_bits(0x20);
                } else {
                    // A held tick between shots sets the request again.
                    // Stock fire consumes it at the next period even after
                    // release. Some imported triggers sample the hold each
                    // tick instead. Cancel only a repeat after a real shot.
                    if !self.down() && !self.held() && self.bits() & 0x20 != 0 && t.first < 2 {
                        let mark = barrel_mark(t.first);
                        if self.body.b8(mark - 3) == 1 && self.body.b16(mark + 2) != 0 {
                            let tag = self.body.field(ObjectCore::DEFINITION);
                            if self.host.weapon_steps().cancels_repeat(crate::bridge::home(self.host.format_of(tag.raw()))) {
                                self.body.put8(mark, self.body.b8(mark) & !1);
                            }
                        }
                    }
                    self.clear_bits(0x20);
                }
                if self.down() && !self.held() {
                    return;
                }
                self.stop(t.first).await;
            }
            1 => {
                if !self.down() {
                    self.or_bits(1);
                    self.stop(t.first).await;
                } else if self.bits() & 1 != 0 && self.begin(t.first).await {
                    self.clear_bits(1);
                }
            }
            2 => self.idle_two().await,
            3 => self.idle_three().await,
            4 => {
                if !self.down() {
                    let bits = self.bits() | 1;
                    return self.release(bits).await;
                }
                if self.bits() & 1 == 0 {
                    return;
                }
                let alt = self.body.b8(body::SHOT_FLAGS) >> 6 & 1;
                self.frame.set(OUT_FLAG, alt);
                let barrel = if alt != 0 { t.second } else { t.first };
                if self.begin(barrel).await {
                    self.clear_bits(1);
                }
            }
            5 => {
                if !self.down() {
                    let bits = self.bits() | 1;
                    return self.release(bits).await;
                }
                if self.bits() & 1 == 0 {
                    return;
                }
                if !self.host.start(self.body, self.object, 0).await {
                    return;
                }
                let barrel = if self.holder == NONE {
                    t.second
                } else {
                    let ok = self.host.owner_test(self.body, self.frame, self.object, WORD_TEST, OUT_FLAG).await;
                    if ok {
                        self.host.owner_set(self.body, self.object, self.i).await;
                        return;
                    }
                    t.first
                };
                if self.begin(barrel).await {
                    self.clear_bits(1);
                }
            }
            _ => {}
        }
    }

    /// Idle arm 2 (`fe92d`): fire on the first press, on the owner's say.
    async fn idle_two(&mut self) {
        let t = *self.t;
        if self.not_ready() {
            // `febb5`.
            for at in [INPUT_LAST, INPUT_HELD, INPUT_EDGE] {
                self.body.put8(at, 0);
            }
            return;
        }
        if self.body.b8(INPUT_HELD) != 0 || self.body.b8(INPUT_LAST) != 0 {
            return self.idle_shots().await;
        }
        if !self.held() {
            let bits = self.bits() & !0x18;
            return self.release(bits).await;
        }
        if t.mode != 1 {
            return;
        }
        if !self.can_fire().await {
            return;
        }
        self.fire().await;
        self.or_bits(BITS_FIRE);
    }

    /// `fe996..feb7d`: the owner's two shots.
    async fn idle_shots(&mut self) {
        let t = *self.t;
        self.host.inputs(self.body, self.frame, self.object, self.i).await;
        if self.frame.get(OUT_FIRST) != 0 {
            self.or_bits(8);
            match t.arm as i32 as u32 {
                0 => {
                    self.begin(t.first).await;
                }
                1 => {
                    if self.can_fire().await {
                        self.fire().await;
                    }
                }
                2 => self.host.owner_fire(self.body, self.object, self.i).await,
                3 => {
                    self.begin(t.second).await;
                }
                _ => {}
            }
        }
        if self.frame.get(OUT_SECOND) != 0 {
            self.or_bits(0x10);
            match t.mode as i32 as u32 {
                0 => {
                    self.begin(t.second).await;
                }
                1 => {
                    if self.can_fire().await {
                        self.fire().await;
                    }
                }
                2 => {
                    if self.holder == NONE {
                        self.host.owner_spare(self.body, self.object, self.i).await;
                    } else {
                        self.host.owner_fire(self.body, self.object, self.i).await;
                    }
                }
                3 => {
                    self.begin(t.first).await;
                }
                _ => {}
            }
        }
        if self.frame.get(OUT_THIRD) != 0 {
            let bits = self.bits() & !0x18;
            self.release(bits).await;
        }
    }

    /// A registered step's rule for this trigger's charge.
    fn charge_rule(&mut self) -> crate::weapon_steps::ChargeRule {
        super::registered::charge(&mut *self.host, &*self.body, self.object, self.i)
    }

    /// Idle arm 3 (`febcf`): fire while an input is on. A step's
    /// `fresh_press` holds the charge until the input is let go and
    /// pressed again (bit 0, set while released).
    async fn idle_three(&mut self) {
        let t = *self.t;
        let pressed = self.down() || self.held();
        let fresh_press = self.charge_rule().fresh_press;
        if fresh_press {
            if !pressed {
                self.or_bits(1);
                return self.stop(t.first).await;
            }
            if self.bits() & 1 == 0 {
                return;
            }
        }
        if pressed && self.can_fire().await {
            if self.held() {
                self.or_bits(BITS_FIRE);
            }
            self.fire().await;
            if fresh_press {
                self.clear_bits(1);
            }
            return;
        }
        self.stop(t.first).await;
    }

    /// State 1 (`fec28`): the countdown ran out, or the trigger lets go. A
    /// step's `spew_while_charging` marks the first barrel on every held
    /// tick; its `fresh_press` owes a fresh press on the release.
    async fn state_one(&mut self) {
        if self.countdown_zero() {
            return self.host.weapon_trigger_fully_charged(self.body, self.object, self.i).await;
        }
        if self.down() || self.held() {
            if self.t.first != 0xffff && self.charge_rule().spew_while_charging {
                self.mark(self.t.first);
            }
            return;
        }
        let bits = self.bits();
        if bits & BITS_FIRE != 0 {
            self.set_bits(bits & !BITS_FIRE);
        } else if self.t.first != 0xffff {
            self.mark(self.t.first);
        }
        if self.charge_rule().fresh_press {
            self.or_bits(1);
        }
        self.reset();
        self.effect_clear().await;
    }

    /// State 2 (`fecf2`).
    async fn state_two(&mut self) {
        if self.bits() & BITS_FIRE != 0 {
            if self.held() {
                return;
            }
            self.reset();
            self.effect_clear().await;
            self.clear_bits(BITS_FIRE);
            return;
        }
        if !(self.down() || self.not_ready()) {
            self.host.weapon_trigger_release_charge(self.body, self.object, self.i).await;
        }
        if !self.countdown_zero() {
            return;
        }
        self.host.weapon_trigger_overcharged(self.body, self.object, self.i).await;
    }

    /// States 3 and 7 (`fed94`); `seven` for 7.
    async fn state_three(&mut self, seven: bool) {
        if self.down() || self.not_ready() {
            let ok = self.host.owner_test(self.body, self.frame, self.object, WORD_TEST, OUT_FLAG).await;
            if ok {
                self.host.owner_set(self.body, self.object, self.i).await;
            }
            return;
        }
        if seven {
            return self.reset();
        }
        self.restart().await;
    }

    /// `feded`: the first barrel started, then the state reset.
    async fn restart(&mut self) {
        if self.begin(self.t.first).await {
            self.clear_bits(1);
        }
        self.reset();
    }

    /// State 5 (`feddd`).
    async fn state_five(&mut self) {
        if !(self.down() || self.not_ready()) {
            return self.restart().await;
        }
        let ok = self.host.owner_test(self.body, self.frame, self.object, WORD_OWNER, OUT_BYTE).await;
        if !ok {
            return self.host.weapon_trigger_begin_safe_tracking(self.body, self.object, self.i).await;
        }
        let owner = self.frame.word(WORD_OWNER);
        if self.body.b32(body::LINK) == owner {
            self.body.put8(TARGET_NODE, self.frame.get(OUT_BYTE));
            if !self.countdown_zero() {
                return;
            }
            self.host.owner_spare(self.body, self.object, self.i).await;
        } else {
            self.host.owner_set(self.body, self.object, self.i).await;
            self.body.put32(body::LINK, owner);
            self.body.put8(TARGET_NODE, self.frame.get(OUT_BYTE));
        }
    }

    /// State 6 (`feec6`).
    async fn state_six(&mut self) {
        if self.down() || self.not_ready() {
            let handle = if self.body.b8(body::FLAGS) & 1 != 0 { self.body.b32(body::HOLDER) } else { NONE };
            let ok = self.host.owner_link(self.body, self.frame, handle).await;
            if ok && self.body.b32(body::LINK) == self.frame.word(WORD_LINK) {
                self.host.owner_spare(self.body, self.object, self.i).await;
            }
            if !self.countdown_zero() || self.holder == NONE {
                return;
            }
            return self.host.weapon_trigger_begin_safe_tracking(self.body, self.object, self.i).await;
        }
        self.begin(self.t.second).await;
        self.reset();
    }
}
