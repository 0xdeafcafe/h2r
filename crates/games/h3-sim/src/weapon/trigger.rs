//! The trigger loop of Halo 3's weapon update (`0x820fe428`, the loop over
//! the definition's triggers at `+0x454`, `0x90` bytes each), and the
//! functions it calls: the charge begin (`0x8234e700`), complete
//! (`0x8234cfa8`), reset (`0x8234e2f8`) and discharge (`0x8234d090`), the
//! can-charge and fully-charged tests (`0x8234e3d8`, `0x823512d0`), the
//! barrel request and unlatch (`0x8234d358`, `0x8234d3b8`) and the autofire
//! input (`0x8234c730`). Every number is read from the XEX
//! ([the note](../../../../docs/games/h3/notes/2026-12-06-h3-weapons-slice-4.md)).
//!
//! ```text
//! iteration i:  countdown, minimum hold count down
//!               inputs by the trigger's input (the melee input is never held)
//!               state 0 idle   -> the arm by behaviour (0 to 4, 6, 7; 5 is lock-on)
//!                     1 charging -> countdown 0: complete; released: fire or reset
//!                     2 charged  -> ramp the charge; release or the countdown ends
//!                     4 spew     -> nothing (the switch has no case 4)
//!                     3, 7 tracking -> released: fire the first barrel on a held grace, reset;
//!                                      else a held lock starts state 5
//!                     5 acquiring -> as 3, a held lock keeps it, the countdown's end locks (6)
//!                     6 locked  -> hold the lock; a player's countdown ends it
//!               the result when the state is not 0 or an input is on
//! ```
//!
//! A barrel is named by its index; `-1` is none. The barrel the loop
//! "requests" gets its request bit set and its state machine does the rest
//! (the host's barrel loop); the loop reads each barrel's state and burst
//! counter and whether it may start, from the tick ([`TriggerTick`]).
//!
//! **Lock-on** (slice 5, `0x8234e510`, `0x8234e608`, `0x8234e498`,
//! `0x82351028`, `0x82351120`): arm 5, the `track` action, a tracking
//! weapon's latch arm and the states 3, 5, 6 and 7 read the world through
//! [`TriggerTick::lock`]; the weapon's lock handle and marker are in
//! [`WeaponState`]. With no lock facts from the host the step names the
//! gap ([`LOCK_ON`]) and Halo 2's loop runs.
//!
//! **Not run:** the charging effect's per-tick update (`0x8234bc18`,
//! `0x8223e4b8`), the campaign hooks `0x8234ac10` and `0x823aa930`.
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use sim_objects::weapon_steps::{Cmd, LockFacts, TargetNow, TriggerOut, TriggerTick};

use super::def::{TriggerDef, WeaponDef, action, behavior, kind, overcharge};
use super::state::{NO_LOCK, TriggerRec, WeaponState, bits, states};

/// The step's gap for the lock-on pieces when the host does not answer the
/// world's side of them ([`TriggerTick::lock`]).
pub const LOCK_ON: &str = "lock-on needs the host's lock facts (this host answers none)";

/// `(short)(int)fmadds(rate, seconds, 0.5)`: a time in seconds as a tick
/// countdown (`0x8234e700`, `0x8234cfa8`, `0x8234d090`).
pub fn ticks_of(rate: i16, seconds: f32) -> i16 {
    (f32::from(rate).mul_add(seconds, 0.5) as i32) as i16
}

/// The charge's rise in a tick: `drain / rate + charge`, in single
/// precision (`fdivs`, `fadds`), clamped to 0 to 1 (`0x820ff98c..0x820ff9c8`).
pub fn ramp(charge: f32, drain: f32, rate: i16) -> f32 {
    let v = drain / f32::from(rate) + charge;
    if v > 0.0 {
        if v >= 1.0 { 1.0 } else { v }
    } else {
        0.0
    }
}

/// One tick of `def`'s triggers over `w`; `w` is left as the loop left it
/// when it answers `Ok`.
pub fn run(def: &WeaponDef, w: &mut WeaponState, tick: &TriggerTick) -> Result<TriggerOut, &'static str> {
    if w.triggers.len() != def.triggers.len() {
        return Err("the weapon's state does not match its definition");
    }
    let start_lock = w.lock;
    // The weapon's lock goes when its target is gone (`0x820ac748` finds no
    // object, or its flag bit 2 is set).
    if w.lock != NO_LOCK {
        let f = tick.lock.ok_or(LOCK_ON)?;
        if !f.current.exists || f.current.dead {
            w.lock = NO_LOCK;
        }
    }
    let mut run = Run { def, tick, w, out: TriggerOut::default(), start_lock };
    for i in 0..def.triggers.len() {
        run.iteration(i)?;
    }
    Ok(run.out)
}

struct Run<'a> {
    def: &'a WeaponDef,
    tick: &'a TriggerTick,
    w: &'a mut WeaponState,
    out: TriggerOut,
    /// The weapon's lock handle when the tick began, the one
    /// [`LockFacts::current`] describes.
    start_lock: u32,
}

impl Run<'_> {
    /// The tick's barrel `b`, `None` for none or beyond the weapon's.
    fn barrel(&self, b: i16) -> Option<&sim_objects::weapon_steps::BarrelNow> {
        usize::try_from(b).ok().and_then(|b| self.tick.barrels.get(b))
    }

    /// `0x8234c410`: the barrel exists and may start.
    fn ready(&self, b: i16) -> bool {
        self.barrel(b).is_some_and(|n| n.can_start)
    }

    /// `0x8234d358(barrel, 1)`: the barrel's request bit.
    fn request(&mut self, b: i16) {
        if self.barrel(b).is_some() {
            self.out.commands.push(Cmd::Request { barrel: b });
        }
    }

    /// The barrel requested when it may start.
    fn start_if_ready(&mut self, b: i16) {
        if self.ready(b) {
            self.request(b);
        }
    }

    /// `0x8234d3b8`: the latched bit of barrel 0 or 1, unless it is firing.
    fn unlatch(&mut self, b: i16) {
        if (0..=1).contains(&b) && self.barrel(b).is_some_and(|n| n.state != 1) {
            self.out.commands.push(Cmd::Unlatch { barrel: b });
        }
    }

    /// The host's lock facts, or the lock-on gap.
    fn lock_facts(&self) -> Result<LockFacts, &'static str> {
        self.tick.lock.ok_or(LOCK_ON)
    }

    /// The state of the object `handle` names, from the facts the host
    /// gave; an unknown handle is no object.
    fn target(&self, f: &LockFacts, handle: u32) -> TargetNow {
        if handle == self.start_lock {
            return f.current;
        }
        [f.from_holder, f.from_owner]
            .into_iter()
            .flatten()
            .find(|l| l.handle == handle)
            .map_or_else(TargetNow::default, |l| l.target)
    }

    /// `0x82351120`: the weapon's lock, still held: it was refreshed within
    /// the last second and its target is an object. Answers the handle and
    /// the marker (`+0x1a4`, `+0x17e`).
    fn held(&self, f: &LockFacts) -> Option<(u32, u8)> {
        if !f.fresh || self.w.lock == NO_LOCK || !self.target(f, self.w.lock).exists {
            return None;
        }
        Some((self.w.lock, self.w.marker))
    }

    /// `0x8234e510` and `0x8234e608`: the trigger enters lock state
    /// `state` for `seconds` (the hold time for 6, the acquire time for 5)
    /// and the owner's tracking indicator goes on.
    fn lock_state(&mut self, r: &mut TriggerRec, state: u8, seconds: f32) {
        r.state = state;
        r.countdown = ticks_of(self.tick.rate, seconds);
        self.out.commands.push(Cmd::TrackIndicator);
    }

    /// `0x8234e498`: the trigger tracks: state 3, no countdown, the owner's
    /// tracking indicator on.
    fn begin_track(&mut self, r: &mut TriggerRec) {
        r.countdown = 0;
        r.state = states::TRACKING;
        self.out.commands.push(Cmd::TrackIndicator);
    }

    /// The lock's target is told it is tracked (mode 2) or locked (mode 4)
    /// (`0x82322390`), when the target is an object of a warned type.
    fn warn(&mut self, f: &LockFacts, mode: u8) {
        let handle = self.w.lock;
        if handle != NO_LOCK && self.target(f, handle).notifiable {
            self.out.commands.push(Cmd::TargetWarn { handle, mode });
        }
    }

    /// The trigger's lock ends: no countdown, idle (the label at
    /// `0x820fff48`; no flags change, no reset effect).
    fn drop_lock(r: &mut TriggerRec) {
        r.countdown = 0;
        r.state = states::IDLE;
    }

    /// The first barrel is fired when it may start, and the fresh-press bit
    /// is spent.
    fn fire_first(&mut self, t: &TriggerDef, r: &mut TriggerRec) {
        if self.ready(t.first) {
            self.request(t.first);
            r.flags &= !bits::REARM;
        }
    }

    /// `0x823512d0`: the charge is full (and, for the laser, no
    /// heat-generating barrel is in its burst).
    fn charge_full(&self) -> bool {
        let amount = if self.tick.facts.charge_blocked { 0.0 } else { self.w.charge };
        if !(1.0 <= amount) {
            return false;
        }
        if self.def.kind == kind::SPLASER {
            let bursting = self
                .tick
                .barrels
                .iter()
                .zip(&self.def.heat_per_round)
                .any(|(b, heat)| b.burst != 0 && *heat > 0.0);
            if bursting {
                return false;
            }
        }
        true
    }

    /// `0x8234e3d8`: a charge may begin: the second barrel is idle and the
    /// charge is not full.
    fn can_charge(&self, t: &TriggerDef) -> bool {
        let second_busy = self.barrel(t.second).is_some_and(|n| n.state != 0);
        !second_busy && !self.charge_full()
    }

    /// `0x8234e700`.
    fn begin_charge(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec) {
        self.out.commands.push(Cmd::ChargeStarted { trigger: i as u16 });
        r.state = states::CHARGING;
        r.countdown = ticks_of(self.tick.rate, t.charging_time);
        if self.tick.holder {
            self.out.commands.push(Cmd::HolderCharging(true));
        }
    }

    /// `0x8234cfa8`.
    fn charge_done(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec) {
        r.state = states::CHARGED;
        r.countdown = ticks_of(self.tick.rate, t.charged_time);
        self.out.commands.push(Cmd::ChargeDone { trigger: i as u16 });
        self.out.commands.push(Cmd::UnitEvent(0xd));
    }

    /// `0x8234e2f8`: state and countdown cleared; the laser tells its unit;
    /// `clear` drops the owner shot bits.
    fn reset(&mut self, i: usize, r: &mut TriggerRec, clear: bool) {
        r.countdown = 0;
        r.state = states::IDLE;
        if self.def.kind == kind::SPLASER {
            self.out.commands.push(Cmd::UnitEvent(0));
        }
        if clear {
            r.flags &= !(bits::FIRST_SHOT | bits::SECOND_SHOT);
        }
        self.out.commands.push(Cmd::TriggerReset { trigger: i as u16 });
    }

    /// `0x8234d090`: the discharge effects; a spew time enters the spew
    /// state, else the second barrel fires, a sword strikes, and the
    /// trigger resets.
    fn discharge(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec) {
        self.out.commands.push(Cmd::Discharged { trigger: i as u16 });
        if t.spew_time > 0.0 {
            r.state = states::SPEW;
            r.countdown = ticks_of(self.tick.rate, t.spew_time);
            return;
        }
        self.request(t.second);
        if t.behavior == behavior::SWORD_CHARGE && self.tick.holder {
            self.out.commands.push(Cmd::Strike { trigger: i as u16 });
        }
        self.reset(i, r, true);
    }

    fn iteration(&mut self, i: usize) -> Result<(), &'static str> {
        let t = self.def.triggers[i];
        let mut r = self.w.triggers[i];
        if r.countdown > 0 {
            self.out.result = true;
            r.countdown -= 1;
        }
        if r.min_hold != 0 {
            self.out.result = true;
            r.min_hold -= 1;
        }
        if self.def.tracking == 1 && t.behavior == behavior::LATCH && self.lock_facts()?.player {
            self.out.result = true;
        }
        let (mut down, mut held, mut raw_down) = (false, false, false);
        if !self.tick.not_ready {
            let p = self.tick.inputs.get(usize::from(t.input)).copied().unwrap_or_default();
            raw_down = p.down;
            down = p.down || r.flags & bits::FORCE_DOWN != 0;
            // The melee input has no held byte (`abStack_122[2] = 0`).
            held = p.held && t.input != 2;
        }
        match r.state {
            states::IDLE => self.idle(i, &t, &mut r, down, held, raw_down)?,
            states::CHARGING => self.charging(i, &t, &mut r, down, held),
            states::CHARGED => self.charged(i, &t, &mut r, down, held),
            states::SPEW => {}
            states::TRACKING | states::SEVEN => self.tracking(i, &t, &mut r, down)?,
            states::ACQUIRING => self.acquiring(i, &t, &mut r, down)?,
            states::LOCKED => self.locked(i, &t, &mut r, down)?,
            _ => {}
        }
        if r.state != states::IDLE || down || held {
            self.out.result = true;
        }
        self.out.mirror.push(match r.state {
            states::TRACKING | states::ACQUIRING | states::LOCKED | states::SEVEN => (r.state, r.countdown),
            _ => (0, 0),
        });
        self.w.triggers[i] = r;
        Ok(())
    }

    /// State 0, by the trigger's behaviour.
    fn idle(
        &mut self,
        i: usize,
        t: &TriggerDef,
        r: &mut TriggerRec,
        down: bool,
        held: bool,
        raw_down: bool,
    ) -> Result<(), &'static str> {
        let pressed = down || held;
        match t.behavior {
            behavior::SPEW => {
                if !pressed || !self.ready(t.first) {
                    r.flags &= !bits::SPEWING;
                } else {
                    if r.flags & bits::SPEWING == 0 {
                        r.flags |= bits::SPEWING;
                        // `0x820ff064`: the minimum hold, a byte.
                        let hold = f32::from(self.tick.rate).mul_add(self.tick.facts.min_hold_seconds, 0.5) as i32;
                        r.min_hold = (if hold > 0xfe { 0xff } else { hold }) as u8;
                    }
                    self.request(t.first);
                }
                if !down || held {
                    self.unlatch(t.first);
                }
            }
            behavior::LATCH => {
                if !down {
                    r.flags |= bits::REARM;
                    self.unlatch(t.first);
                } else if r.flags & bits::REARM != 0 && self.ready(t.first) {
                    self.request(t.first);
                    r.flags &= !bits::REARM;
                }
                // A tracking weapon in a player's hands acquires: the lock
                // `0x82351028` finds on the holder is taken and held.
                if self.def.tracking == 1 {
                    let f = self.lock_facts()?;
                    if let (true, Some(l)) = (f.player, f.from_holder) {
                        self.w.lock = l.handle;
                        self.w.marker = l.marker;
                        self.lock_state(r, states::LOCKED, t.lock_hold);
                    }
                }
            }
            behavior::LATCH_AUTOFIRE => self.latch_autofire(i, t, r, held)?,
            behavior::CHARGE | behavior::SWORD_CHARGE => {
                if !pressed || !self.can_charge(t) {
                    self.unlatch(t.first);
                } else {
                    if held {
                        r.flags |= bits::HELD_CHARGE;
                    }
                    self.begin_charge(i, t, r);
                }
            }
            behavior::LATCH_ZOOM => {
                if !down || r.flags & bits::REARM == 0 {
                    if !raw_down {
                        r.flags |= bits::REARM;
                        self.unlatch(t.first);
                        self.unlatch(t.second);
                    }
                } else {
                    let b = if self.tick.alt_barrel { t.second } else { t.first };
                    if self.ready(b) {
                        self.request(b);
                        r.flags &= !bits::REARM;
                    }
                }
            }
            behavior::SPEW_CHARGE => {
                if !pressed || r.flags & bits::REARM == 0 || !self.can_charge(t) {
                    if !pressed {
                        r.flags |= bits::REARM;
                        self.unlatch(t.first);
                        self.unlatch(t.second);
                    } else if r.flags & bits::REARM != 0 && self.charge_full() {
                        // Pressed, a fresh press, the charge cannot begin: the
                        // full charge fires the second barrel.
                        self.request(t.second);
                    }
                } else {
                    if held {
                        r.flags |= bits::HELD_CHARGE;
                    }
                    self.begin_charge(i, t, r);
                    r.flags &= !bits::REARM;
                }
            }
            behavior::LATCH_ROCKETLAUNCHER => self.rocket(t, r, down)?,
            _ => {}
        }
        Ok(())
    }

    /// Idle arm 5 (latch rocketlauncher): the press starts a grace
    /// countdown of `lock_grace` seconds in the hold byte; a player's press
    /// with a held lock goes to acquiring, a non-player's fires the second
    /// barrel; a release inside the grace fires the first barrel for a
    /// player.
    fn rocket(&mut self, t: &TriggerDef, r: &mut TriggerRec, down: bool) -> Result<(), &'static str> {
        let f = self.lock_facts()?;
        if down {
            // The test is on barrel 0 itself (`li r4,0`), not the trigger's.
            if r.flags & bits::REARM != 0 && self.ready(0) {
                if r.flags & bits::LOCK_GRACE == 0 {
                    let ticks = f32::from(self.tick.rate).mul_add(t.lock_grace, 0.5) as i32;
                    // `cmpwi 0xff; blt`: under 255 the count, else 255.
                    r.hold = (if ticks < 0xff { ticks } else { 0xff }) as u8;
                    r.flags |= bits::LOCK_GRACE;
                } else if r.hold != 0 {
                    r.hold -= 1;
                }
                r.flags |= bits::LOCK_PRESSED;
                if !f.player {
                    // `0x820ff22c`: the second barrel, as the zoom arm's.
                    if self.ready(t.second) {
                        self.request(t.second);
                        r.flags &= !bits::REARM;
                    }
                } else if self.held(&f).is_some() {
                    self.lock_state(r, states::ACQUIRING, t.lock_acquire);
                    r.flags &= !bits::LOCK_PRESSED;
                }
            }
            return Ok(());
        }
        if r.flags & bits::LOCK_PRESSED != 0 && r.hold != 0 && f.player && self.ready(t.first) {
            self.request(t.first);
        }
        // `& 0xfcfe | 1`: the lock bits clear, a fresh press is owed.
        r.flags = (r.flags & !(bits::LOCK_PRESSED | bits::LOCK_GRACE)) | bits::REARM;
        self.unlatch(t.first);
        self.unlatch(t.second);
        Ok(())
    }

    /// States 3 and 7: released, the first barrel fires on a latch
    /// rocketlauncher trigger or an unexpired grace (not in 7) and the
    /// trigger resets; otherwise the grace counts down and a held lock
    /// starts acquiring.
    fn tracking(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec, down: bool) -> Result<(), &'static str> {
        let f = self.lock_facts()?;
        if !down && !self.tick.not_ready {
            if r.state != states::SEVEN && (t.behavior == behavior::LATCH_ROCKETLAUNCHER || r.hold != 0) {
                self.fire_first(t, r);
            }
            self.reset(i, r, false);
        } else {
            if r.hold != 0 {
                r.hold -= 1;
            }
            if self.held(&f).is_some() {
                self.lock_state(r, states::ACQUIRING, t.lock_acquire);
            }
        }
        Ok(())
    }

    /// State 5: as state 3 on release (7's exception does not apply); held,
    /// the lock keeps it, and its countdown's end locks (state 6); a lost
    /// lock idles it.
    fn acquiring(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec, down: bool) -> Result<(), &'static str> {
        let f = self.lock_facts()?;
        if !down && !self.tick.not_ready {
            if t.behavior == behavior::LATCH_ROCKETLAUNCHER || r.hold != 0 {
                self.fire_first(t, r);
            }
            self.reset(i, r, false);
            return Ok(());
        }
        if r.hold != 0 {
            r.hold -= 1;
        }
        let Some((handle, marker)) = self.held(&f) else {
            Self::drop_lock(r);
            return Ok(());
        };
        if self.w.lock == handle {
            self.w.marker = marker;
            if r.countdown == 0 {
                self.lock_state(r, states::LOCKED, t.lock_hold);
            }
        } else {
            self.lock_state(r, states::ACQUIRING, t.lock_acquire);
            self.w.lock = handle;
            self.w.marker = marker;
        }
        self.warn(&f, 2);
        Ok(())
    }

    /// State 6: a latch trigger keeps its fire and unlatch while held, any
    /// other fires the second barrel on release and resets. While it holds,
    /// a fresh lock from the owner refreshes the hold time and the target
    /// is warned (mode 4); a gone target ends the state; a player's
    /// countdown at 0 drops the lock.
    fn locked(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec, down: bool) -> Result<(), &'static str> {
        let f = self.lock_facts()?;
        if t.behavior == behavior::LATCH {
            if !down {
                r.flags |= bits::REARM;
                self.unlatch(t.first);
            } else if r.flags & bits::REARM != 0 {
                self.fire_first(t, r);
            }
        } else if !down && !self.tick.not_ready {
            if self.ready(t.second) {
                self.request(t.second);
            }
            self.reset(i, r, false);
            return Ok(());
        }
        if r.hold != 0 {
            r.hold -= 1;
        }
        if let Some(l) = f.from_owner {
            self.w.lock = l.handle;
            self.w.marker = l.marker;
            self.lock_state(r, states::LOCKED, t.lock_hold);
        }
        if self.w.lock == NO_LOCK {
            Self::drop_lock(r);
        } else {
            let target = self.target(&f, self.w.lock);
            if target.exists {
                self.warn(&f, 4);
                if target.dead {
                    Self::drop_lock(r);
                }
            }
        }
        if r.countdown == 0 && f.player {
            self.w.lock = NO_LOCK;
            Self::drop_lock(r);
        }
        Ok(())
    }

    /// Idle arm 2 (latch autofire): the owner's two shots by the counted
    /// presses; a charge or a fire by each shot's action.
    fn latch_autofire(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec, held: bool) -> Result<(), &'static str> {
        if self.tick.not_ready {
            self.w.shots = 0;
            self.w.prev = 0;
            self.w.phase = 0;
            return Ok(());
        }
        if self.w.shots == 0 && self.w.prev == 0 {
            if !held {
                self.release_shots(t, r);
            } else if t.secondary_action == action::CHARGE && self.can_charge(t) {
                self.begin_charge(i, t, r);
                r.flags |= bits::HELD_CHARGE;
            }
            return Ok(());
        }
        let (first, second, release) = self.autofire(t, r);
        if first {
            r.flags |= bits::FIRST_SHOT;
            self.shot(i, t, r, (t.primary_action, false), t.first, t.second)?;
        }
        if second {
            r.flags |= bits::SECOND_SHOT;
            self.shot(i, t, r, (t.secondary_action, true), t.second, t.first)?;
        }
        if release {
            self.release_shots(t, r);
        }
        Ok(())
    }

    /// The owner shots dropped and both barrels unlatched (`0x820ff6c0`).
    fn release_shots(&mut self, t: &TriggerDef, r: &mut TriggerRec) {
        r.flags &= !(bits::FIRST_SHOT | bits::SECOND_SHOT);
        self.unlatch(t.first);
        self.unlatch(t.second);
    }

    /// One owner shot by its action (and whether it is the second shot):
    /// `own` the barrel it fires, `other` the other one. The `track` action
    /// begins tracking; the second shot of a holder that is not a player
    /// goes straight to the lock hold instead.
    fn shot(
        &mut self,
        i: usize,
        t: &TriggerDef,
        r: &mut TriggerRec,
        (act, second): (i16, bool),
        own: i16,
        other: i16,
    ) -> Result<(), &'static str> {
        match act {
            action::FIRE => self.start_if_ready(own),
            action::CHARGE => {
                if self.can_charge(t) {
                    self.begin_charge(i, t, r);
                }
            }
            action::TRACK => {
                let player = self.lock_facts()?.player;
                if second && !player {
                    self.lock_state(r, states::LOCKED, t.lock_hold);
                } else {
                    self.begin_track(r);
                }
            }
            action::FIRE_OTHER => self.start_if_ready(other),
            _ => {}
        }
        Ok(())
    }

    /// `0x8234c730`: the autofire input: which shots this tick's press count
    /// asks for, and whether the trigger is released. Updates the counters.
    fn autofire(&mut self, t: &TriggerDef, r: &TriggerRec) -> (bool, bool, bool) {
        let rate = self.tick.rate;
        let (shots, prev) = (self.w.shots, self.w.prev);
        let time = f32::from(rate).mul_add(t.autofire_time, 0.5) as i32;
        let throw = ((t.autofire_throw * 255.0) as i64) as u8;
        let (mut first, mut second, mut release) = (false, false, false);
        let mut counted = false;
        if shots < prev {
            if self.w.phase == 1 {
                if i32::from(prev) - i32::from(self.w.edge) > 0x14 {
                    first = true;
                }
                self.w.edge = prev;
                self.w.idle = 0;
                self.w.phase = -1;
            }
        } else if shots == prev {
            counted = self.w.phase == 1;
        } else if self.w.phase == -1 {
            if i32::from(self.w.edge) - i32::from(prev) > 0x14 {
                release = true;
            }
            self.w.edge = prev;
            self.w.phase = 1;
            self.w.idle = 0;
        } else if self.w.phase == 0 {
            self.w.edge = 0;
            self.w.phase = 1;
            self.w.idle = 0;
        } else {
            counted = true;
        }
        if counted {
            // A signed byte: it wraps to -128 after 127 ticks (`extsb`).
            let idle = i32::from(self.w.idle) + 1;
            let idle = if idle > 0xff { 0xff } else { idle };
            self.w.idle = idle as i8;
            if i32::from(idle as i8) >= time {
                if i32::from(shots) - i32::from(self.w.edge) < i32::from(throw) && shots < 0xfa {
                    first = true;
                } else {
                    second = true;
                }
            }
        }
        if self.charge_full() && second {
            second = false;
            first = true;
        }
        if shots == 0 && !first && !second {
            release = true;
        }
        if !release {
            if first && r.flags & (bits::FIRST_SHOT | bits::SECOND_SHOT) != 0 {
                first = false;
            }
            if second && (r.flags & bits::SECOND_SHOT != 0 || (t.flags & 1 != 0 && r.flags & bits::FIRST_SHOT != 0)) {
                second = false;
            }
        }
        self.w.prev = shots;
        self.w.shots = 0;
        (first, second, release)
    }

    /// State 1: the countdown of `charging_time`.
    fn charging(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec, down: bool, held: bool) {
        if r.countdown == 0 {
            self.charge_done(i, t, r);
            return;
        }
        if !down && !held {
            if r.flags & bits::HELD_CHARGE == 0 {
                self.request(t.first);
            } else {
                r.flags &= !bits::HELD_CHARGE;
            }
            r.flags |= bits::REARM;
            self.reset(i, r, false);
        } else if t.behavior == behavior::SPEW_CHARGE {
            self.request(t.first);
        }
    }

    /// State 2: the charge amount rises by `charged_drain_rate`; a release
    /// discharges or cancels; the countdown's end is the overcharged action.
    fn charged(&mut self, i: usize, t: &TriggerDef, r: &mut TriggerRec, down: bool, held: bool) {
        let not_ready = self.tick.not_ready;
        if t.drain_rate > 0.0 && !self.tick.facts.charge_blocked {
            self.w.charge = ramp(self.w.charge, t.drain_rate, self.tick.rate);
            if self.charge_full() && r.flags & bits::HELD_CHARGE == 0 {
                self.w.charge = 1.0;
                self.discharge(i, t, r);
            }
            self.out.result = true;
        }
        if r.flags & bits::HELD_CHARGE == 0 {
            if !down && !not_ready {
                let (cur, prev) = (self.w.shots, self.w.prev);
                let counted = i32::from(prev) - i32::from(cur);
                if i32::from(t.cancelled_throw) < counted
                    || (prev == cur && cur == 0)
                    || t.behavior != behavior::LATCH_AUTOFIRE
                {
                    self.discharge(i, t, r);
                    self.w.prev = 0;
                    self.w.shots = 0;
                } else {
                    self.reset(i, r, true);
                    self.out.commands.push(Cmd::UnitEvent(0));
                    self.w.phase = -1;
                }
            }
            if r.countdown == 0 {
                match t.overcharged_action {
                    overcharge::EXPLODE => self.out.commands.push(Cmd::Exploded),
                    overcharge::DISCHARGE => self.discharge(i, t, r),
                    _ => {}
                }
            }
        } else {
            let mut released = !held && !not_ready;
            if self.def.kind == kind::PLASMA_PISTOL {
                released = self.tick.overheated || released;
            }
            if released {
                self.reset(i, r, false);
                r.flags &= !bits::HELD_CHARGE;
            }
        }
        if t.behavior == behavior::LATCH_AUTOFIRE {
            self.out.result = true;
            self.w.prev = self.w.shots;
        }
    }
}
