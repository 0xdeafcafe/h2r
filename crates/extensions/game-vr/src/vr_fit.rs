//! `vr.fit`: the hold of the equipped weapon moved with the headset on
//! (docs/extensions/game/vr-head-look.md, "Editing the grip live").
//!
//! The hand-aim tick gives the left hand's place on the gun ([`drive`]).
//! While the left trigger is held the gun follows that hand: its contact in
//! the right hand goes the other way by as much. The contact is pinned by
//! [`crate::vr_grip`], under the same lease and with the same effect: what is
//! drawn, and no shot. Where the left hand holds the gun is the package's, so
//! X only tells the client the place. The steps are the client's too: this
//! keeps the newest edits until they are read, and writes nothing.
//!
//! The hand turns nothing: a gun is turned by its barrel, which `vr.grip`
//! does not pin.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use agent_proto::{RpcError, code};
use agent_proto_vr::{VrFitDid, VrFitEdit, VrFitParams, VrFitReply, method};
use input_hands::headset::{Headset, bit};
use native_render::hand_pose as pose;
use timeline::host_clock::Instant;
use vr_grip::VrGripSetParams;

type V = [f32; 3];

/// Edits kept for a client that has not asked.
const KEPT: usize = 32;
/// A grab the tick has not come back to for this long is over: the hand was
/// lost, or hand aim let go.
const GRAB_HOLDS: Duration = Duration::from_millis(250);
/// The least a gun moves to be an edit, world units: a millimetre.
const LEAST: f32 = 0.001 / input_hands::hand_aim::WORLD_UNIT_M;

/// The weapon in the right hand.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    weapon: String,
    contact: V,
}

struct Grab {
    weapon: String,
    start: V,
    /// Where the left hand took the gun, from the right one.
    from: V,
    now: V,
    at: Instant,
}

struct Fit {
    until: Option<Instant>,
    /// The buttons of the last tick.
    was: u16,
    grab: Option<Grab>,
    n: u64,
    edits: VecDeque<VrFitEdit>,
    trouble: Option<String>,
}

static FIT: Mutex<Fit> = Mutex::new(Fit::new());

fn lock() -> MutexGuard<'static, Fit> {
    FIT.lock().unwrap_or_else(|e| e.into_inner())
}

impl Fit {
    const fn new() -> Self {
        Self { until: None, was: 0, grab: None, n: 0, edits: VecDeque::new(), trouble: None }
    }

    fn on(&self, now: Instant) -> bool {
        self.until.is_some_and(|t| now < t)
    }

    fn did(&mut self, did: VrFitDid, weapon: &str, at: V) {
        self.n += 1;
        self.edits.push_back(VrFitEdit { n: self.n, did, weapon: weapon.to_owned(), at });
        if self.edits.len() > KEPT {
            self.edits.pop_front();
        }
    }

    /// The gun is let go: where it got to is one edit.
    fn let_go(&mut self) {
        let Some(g) = self.grab.take() else { return };
        if (0..3).any(|i| (g.now[i] - g.start[i]).abs() >= LEAST) {
            self.did(VrFitDid::Right, &g.weapon, g.now);
        }
    }

    /// One tick: `left` is the left hand from the right one's place on the
    /// gun, in the frame of the gun's root. The contact to pin, if the gun
    /// is being moved.
    fn step(&mut self, held: Option<&Held>, left: Option<V>, buttons: u16, now: Instant) -> Option<V> {
        let down = buttons & !std::mem::replace(&mut self.was, buttons);
        if !self.on(now) || self.grab.as_ref().is_some_and(|g| now >= g.at + GRAB_HOLDS || held.is_none_or(|h| h.weapon != g.weapon)) {
            self.let_go();
        }
        if !self.on(now) {
            return None;
        }
        if down & bit::Y != 0 {
            self.let_go();
            self.did(VrFitDid::Undo, "", [0.0; 3]);
        }
        let (Some(held), Some(left)) = (held, left) else {
            self.let_go();
            return None;
        };
        if buttons & bit::LEFT_TRIGGER == 0 {
            self.let_go();
        } else if down & bit::LEFT_TRIGGER != 0 {
            self.grab = Some(Grab { weapon: held.weapon.clone(), start: held.contact, from: left, now: held.contact, at: now });
        }
        let moved = self.grab.as_mut().map(|g| {
            g.now = std::array::from_fn(|i| g.start[i] - (left[i] - g.from[i]));
            g.at = now;
            g.now
        });
        if down & bit::X != 0 {
            let contact = moved.unwrap_or(held.contact);
            self.did(VrFitDid::Left, &held.weapon, std::array::from_fn(|i| contact[i] + left[i]));
        }
        moved
    }

    fn ask(&mut self, p: VrFitParams, now: Instant) -> VrFitReply {
        self.until = p.on.then(|| now + Duration::from_secs(VrFitParams::LAPSES_S));
        if !p.on || self.grab.as_ref().is_some_and(|g| now >= g.at + GRAB_HOLDS) {
            self.let_go();
        }
        let since = p.since.unwrap_or(self.n);
        VrFitReply {
            on: p.on,
            moving: self.grab.is_some(),
            at: self.n,
            edits: self.edits.iter().filter(|e| e.n > since).cloned().collect(),
            trouble: self.trouble.clone(),
        }
    }
}

/// Whether the left hand fits: it neither steadies the gun nor presses its
/// own buttons meanwhile.
pub fn on(now: Instant) -> bool {
    lock().on(now)
}

/// Both hands as a tick has them: the right one's place and the gun's axes
/// as it is drawn, and the left one's place, in the world.
pub struct Hands {
    pub right: (V, V, V),
    pub left: V,
}

/// One tick of the left hand on the gun. `refused` is why this session takes
/// no edit, if it does not.
pub fn drive(tick: u64, hands: Option<Hands>, refused: impl FnOnce() -> Option<String>, now: Instant) {
    let pad = Headset::global();
    let mut fit = lock();
    if !fit.on(now) && fit.grab.is_none() {
        return;
    }
    pad.hold_fitting(tick, fit.on(now));
    let buttons = pad.newest(now).filter(|(_, age)| *age < GRAB_HOLDS).map_or(0, |(s, _)| s.b);
    let s = crate::vr_grip::state();
    let grip = s.equipped_weapon.map(|weapon| {
        let stock = pose::stock_or_typical(&weapon);
        let contact = s.edit.as_ref().filter(|e| e.weapon.eq_ignore_ascii_case(&weapon)).map_or(stock.point, |e| e.contact);
        (Held { weapon, contact }, stock)
    });
    let left = grip.as_ref().zip(hands).and_then(|((_, stock), h)| {
        let (at, forward, up) = h.right;
        let barrel = input_hands::gun_aim::barrel_frame(stock.axis, stock.roll_deg)?;
        Some(input_hands::gun_aim::in_root(at, h.left, forward, up, barrel)).filter(|p| p.iter().all(|v| v.is_finite()))
    });
    let (had, n) = (fit.grab.is_some(), fit.n);
    let held = grip.as_ref().map(|(held, _)| held);
    let contact = fit.step(held, left, buttons, now);
    // A hand that took, put or let go feels it.
    if fit.grab.is_some() != had || fit.n != n {
        pad.pulse_right(0.4, 2, now);
    }
    let (Some(contact), Some(held), Some(map)) = (contact, held, s.map) else { return };
    let took = match refused() {
        Some(why) => Err(why),
        None => crate::vr_grip::set(&VrGripSetParams { map, weapon: held.weapon.clone(), datum: s.equipped, base: None, contact })
            .map(|_| ())
            .map_err(|e| e.message),
    };
    fit.trouble = took.err();
    if fit.trouble.is_some() {
        // What the game does not draw is no edit.
        fit.grab = None;
    }
}

/// Registers `vr.fit` on `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_game_method(method::VR_FIT, agent::Access::Act, |value, ctx| {
        let p: VrFitParams = if value.is_null() {
            VrFitParams::default()
        } else {
            serde_json::from_value(value).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?
        };
        if p.on {
            let (view, live) = ctx.read_guest(|m| (crate::agent_glue::session_view(m), crate::agent_glue::live_edit_refusal(m)))?;
            crate::vr_grip::lease(view, live)?;
        }
        serde_json::to_value(lock().ask(p, Instant::now())).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(33);

    fn smg() -> Held {
        Held { weapon: "smg".into(), contact: [0.01, 0.0, -0.01] }
    }

    fn near(a: V, b: V) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
    }

    fn fitting(now: Instant) -> Fit {
        let mut f = Fit::new();
        assert_eq!(f.ask(VrFitParams { on: true, since: None }, now), VrFitReply { on: true, ..VrFitReply::default() });
        f
    }

    #[test]
    fn the_gun_follows_the_left_hand_and_the_move_is_one_edit() {
        let t = Instant::now();
        let (mut f, gun) = (fitting(t), smg());
        assert_eq!(f.step(Some(&gun), Some([0.1, 0.0, 0.0]), 0, t), None, "nothing is held");
        let held = f.step(Some(&gun), Some([0.1, 0.0, 0.0]), bit::LEFT_TRIGGER, t + TICK).unwrap();
        assert!(near(held, gun.contact), "taking it moves nothing");
        // The hand goes ahead and up, and the gun with it: the fist is further back on it.
        let held = f.step(Some(&gun), Some([0.13, 0.0, 0.02]), bit::LEFT_TRIGGER, t + TICK * 2).unwrap();
        assert!(near(held, [-0.02, 0.0, -0.03]), "{held:?}");
        assert!(f.ask(VrFitParams { on: true, since: Some(0) }, t + TICK * 2).moving);
        assert_eq!(f.step(Some(&gun), Some([0.13, 0.0, 0.02]), 0, t + TICK * 3), None);
        let said = f.ask(VrFitParams { on: true, since: Some(0) }, t + TICK * 3);
        assert_eq!((said.moving, said.at, said.edits.len()), (false, 1, 1));
        assert_eq!((said.edits[0].did, said.edits[0].weapon.as_str()), (VrFitDid::Right, "smg"));
        assert!(near(said.edits[0].at, [-0.02, 0.0, -0.03]));
        assert!(f.ask(VrFitParams { on: true, since: Some(1) }, t + TICK * 3).edits.is_empty(), "told once");
    }

    #[test]
    fn the_left_hands_place_and_an_undo_are_told_once_a_press() {
        let t = Instant::now();
        let (mut f, gun) = (fitting(t), smg());
        for n in 0..3 {
            assert_eq!(f.step(Some(&gun), Some([0.1, 0.02, 0.0]), bit::X, t + TICK * n), None);
        }
        f.step(Some(&gun), None, bit::Y, t + TICK * 3);
        let said = f.ask(VrFitParams { on: true, since: Some(0) }, t + TICK * 3);
        assert_eq!(said.edits.iter().map(|e| e.did).collect::<Vec<_>>(), [VrFitDid::Left, VrFitDid::Undo]);
        assert!(near(said.edits[0].at, [0.11, 0.02, -0.01]), "{:?}", said.edits[0].at);
    }

    #[test]
    fn a_grab_ends_with_the_hand_the_weapon_or_the_lease() {
        let t = Instant::now();
        let gun = smg();
        let grabbed = || {
            let mut f = fitting(t);
            f.step(Some(&gun), Some([0.1, 0.0, 0.0]), bit::LEFT_TRIGGER, t);
            f.step(Some(&gun), Some([0.2, 0.0, 0.0]), bit::LEFT_TRIGGER, t + TICK);
            f
        };
        let mut lost = grabbed();
        assert_eq!(lost.step(Some(&gun), None, bit::LEFT_TRIGGER, t + TICK * 2), None);
        assert_eq!(lost.n, 1);
        // The trigger has to be let go before it takes the gun again.
        assert_eq!(lost.step(Some(&gun), Some([0.2, 0.0, 0.0]), bit::LEFT_TRIGGER, t + TICK * 3), None);

        let mut swapped = grabbed();
        let other = Held { weapon: "magnum".into(), ..smg() };
        assert_eq!(swapped.step(Some(&other), Some([0.2, 0.0, 0.0]), bit::LEFT_TRIGGER, t + TICK * 2), None);
        assert_eq!(swapped.edits[0].weapon, "smg");

        let mut lapsed = grabbed();
        let late = t + Duration::from_secs(VrFitParams::LAPSES_S);
        assert!(!lapsed.on(late));
        assert_eq!(lapsed.step(Some(&gun), Some([0.3, 0.0, 0.0]), bit::LEFT_TRIGGER, late), None);
        assert_eq!(lapsed.n, 1, "what was moved is kept");

        // The tick that stopped coming: the next question settles it.
        let mut still = grabbed();
        assert_eq!(still.ask(VrFitParams { on: true, since: Some(0) }, t + TICK + GRAB_HOLDS).edits.len(), 1);
    }

    #[test]
    fn a_touch_that_moves_nothing_is_no_edit() {
        let t = Instant::now();
        let (mut f, gun) = (fitting(t), smg());
        f.step(Some(&gun), Some([0.1, 0.0, 0.0]), bit::LEFT_TRIGGER, t);
        f.step(Some(&gun), Some([0.1, 0.0, 0.0]), 0, t + TICK);
        assert_eq!(f.n, 0);
    }
}
