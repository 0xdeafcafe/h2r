//! Hand pickup (docs/extensions/game/vr-head-look.md, "Hand pickup"): the
//! left grip takes the weapon the retail interaction marked, and a right
//! grip held ahead of the swap keeps the old gun for a throw. The pure
//! authority and the commands are `input_hands::hand_command`; this is the
//! game's side of them.
//!
//! One step a tick, at the fixed point `hand_aim_glue`'s row gives it (the
//! tick's admitted inputs in hand, before the next tick's collision
//! queries), reads only the admitted inputs and the sim's own state:
//!
//! 1. the left hand's [`Command`](input_hands::hand_command::Command) proposes
//!    the marked weapon ([`Marked`], `pickup_cue::candidate`), the one the
//!    prompt names; [`Scene`] answers the authority: the datum's
//!    generation, whether the retail action is that very candidate
//!    ([`World::legal`]), whether the grip is within [`GRAB_M`] of the
//!    item, and whether the sim's own cast from the unit's eye meets a wall
//!    first;
//! 2. an accepted grab holds the retail pickup (Xbox X, held:
//!    `Headset::hold_pickup`), so the inventory transaction is retail's own
//!    (take or swap, dual legality, ammunition, the drop). A candidate that
//!    changes under the hold (another item marked, the target gone) lets
//!    the hold go: a mismatched target is refused, never swapped for
//!    another. It ends when the target is in a weapon slot, on a release,
//!    on tracking loss, or after [`PICK_TICKS`];
//! 3. a right grip held when the grab is accepted arms a toss. If the swap
//!    detaches exactly one weapon, the right hand claims it
//!    (`Authority::claim_swap`) for up to [`TOSS_TICKS`]: each tick it is
//!    placed at the hand with no velocity ([`Carry`]); a release leaves it
//!    with the hand's velocity from the last accepted poses, capped
//!    (`input_hands::hand_command::MAX_RELEASE_SPEED`); a timeout, a tracking
//!    loss or a stale weapon sets it down at the hand with none. A grab
//!    that fills a free slot arms nothing.
//!
//! The Authority, the command edges and the pick and toss in flight are the
//! feature's state ([`State`]); a snapshot saves and loads it as JSON. The
//! button pickup is untouched: this only adds a hold when a grab is
//! accepted.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use input_hands::hand_admit::{Admitted, TICKS_PER_SECOND};
use input_hands::hand_command::{
    Authority, Cause, Commands, Edge, Outcome, Owner, Reach, Record, Side, Target, World,
};
use serde::{Deserialize, Serialize};

/// The opt-in proximity pickup and toss feature.
pub const FEATURE: &str = "hand-interact";

/// How near the grip is to the marked item to take it, metres.
pub const GRAB_M: f32 = 0.15;
/// How near a hand is to the marked item for the bracket to name the take
/// (`Take X`, `Swap Y for X`), metres.
pub const NEAR_M: f32 = 0.35;
/// The longest the old weapon stays in the right hand, ticks.
pub const TOSS_TICKS: u64 = 8;
/// The longest the pickup button is held for a grab, ticks (retail's own
/// hold threshold decides sooner; this only bounds a grab that never lands).
pub const PICK_TICKS: u64 = 24;
/// Weapons the unit carries before a take swaps one out.
pub const SLOTS_CARRIED: usize = 2;
/// The local seat.
pub const SEAT: u8 = 0;

/// The weapon the retail interaction marked: its datum handle, the
/// generation (the handle's salt) it has and where it stands, world units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marked {
    pub datum: u32,
    pub generation: u16,
    pub world: [f32; 3],
    /// The point a hand reaches for: the weapon's grip marker when its
    /// model has one, else its origin ([`world`](Self::world)).
    pub grip: [f32; 3],
    /// Retail's own candidate now. The focus hold keeps the last marked
    /// item for a tick or two after retail names another; a hand takes
    /// only retail's own.
    pub retail: bool,
}

impl Marked {
    /// The marked item named as the authority names a target.
    pub fn target(&self) -> Target {
        Target {
            datum: self.datum,
            generation: self.generation,
        }
    }
}

/// The generation of a datum handle: its salt, the top half.
pub fn generation_of(handle: u32) -> u16 {
    (handle >> 16) as u16
}

/// What the sim shows at a tick: everything the step reads of the game.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The weapon the retail pickup would take now, if its prompt shows.
    pub marked: Option<Marked>,
    /// The datums the step asked about ([`State::watch`]) that are live,
    /// with their generation.
    pub live: BTreeMap<u32, u16>,
    /// The datums in the unit's weapon slots.
    pub inventory: Vec<u32>,
    /// The retail camera, the rig heading and the metres in a world unit:
    /// the map from the recentred hand to the world.
    pub camera: [f32; 3],
    pub rig: f32,
    pub unit_m: f32,
    /// A cast from the unit's eye meets a wall before the marked item.
    pub blocked: bool,
    /// The marked weapon's name for the label, and the name of the weapon
    /// a take would swap out (the held one, with the slots full).
    pub take_name: Option<String>,
    pub held_name: Option<String>,
}

impl Scene {
    /// A recentred hand position, metres, in the world, world units.
    pub fn hand_world(&self, hand: [f32; 3]) -> [f32; 3] {
        let (offset, _, _) = input_hands::hand_aim::gun_frame_at_scale(
            self.rig,
            hand,
            [0.0, 0.0, 0.0, 1.0],
            self.unit_m.max(1e-6),
        );
        [0, 1, 2].map(|i| self.camera[i] + offset[i])
    }

    /// Metres from a recentred hand position to the item's reach point.
    pub fn distance_m(&self, hand: [f32; 3], item: &Marked) -> f32 {
        let at = self.hand_world(hand);
        let d2: f32 = (0..3).map(|i| (at[i] - item.grip[i]).powi(2)).sum();
        d2.sqrt() * self.unit_m
    }

    /// A rig-space velocity, m/s, as the object's world units a tick.
    fn velocity_per_tick(&self, v: [f32; 3]) -> [f32; 3] {
        input_hands::hand_aim::to_world(self.rig, v)
            .map(|c| c / self.unit_m.max(1e-6) / TICKS_PER_SECOND as f32)
    }
}

impl World for Scene {
    fn generation(&self, datum: u32) -> Option<u16> {
        self.live.get(&datum).copied()
    }

    /// The left hand takes exactly the retail candidate: any other target
    /// is not an action retail can commit.
    fn legal(&self, seat: u8, side: Side, target: Target) -> Option<Owner> {
        (seat == SEAT
            && side == Side::Left
            && self.marked.is_some_and(|m| m.retail && m.target() == target))
        .then_some(Owner::Swap)
    }

    fn reach(&self, _: u8, hand: [f32; 3], target: Target) -> Reach {
        let Some(item) = self.marked.filter(|m| m.target() == target) else {
            return Reach::TooFar;
        };
        if self.distance_m(hand, &item) > GRAB_M {
            Reach::TooFar
        } else if self.blocked {
            Reach::Obstructed
        } else {
            Reach::Clear
        }
    }
}

/// A grab in flight: the retail action is held for `target`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pick {
    target: Target,
    since: u64,
    /// The unit's weapons when the grab was accepted.
    before: Vec<u32>,
    /// The right grip was held and free at the accepted grab.
    toss: bool,
}

/// A detached weapon in the right hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Toss {
    weapon: Target,
    since: u64,
    /// The hand's last valid pose: where a frozen or lost hand holds it.
    at: input_hands::hand_command::QPose,
}

/// The feature's state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    commands: Commands,
    authority: Authority,
    pick: Option<Pick>,
    toss: Option<Toss>,
    tick: Option<u64>,
    /// The marked item held for [`pickup_cue::FOCUS_TICKS`](crate::pickup_cue::FOCUS_TICKS) ticks
    /// against a rival.
    focus: crate::pickup_cue::Focus<Marked>,
}

/// An old weapon the right hand carries this tick, for the glue to place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    pub weapon: u32,
    /// The hand's place, world units.
    pub world: [f32; 3],
    /// `Some` when it is let go this tick: the velocity it leaves with,
    /// world units a tick (zero: set down).
    pub release: Option<[f32; 3]>,
}

/// What one step asks of the game.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out {
    /// Hold the retail pickup button this tick.
    pub hold_pickup: bool,
    pub carry: Option<Carry>,
    /// The bracket's label while a hand is near the marked item.
    pub label: Option<String>,
    /// The right trigger reads released: the weapon just taken does not
    /// fire while the toss holds the old one.
    pub hold_fire: bool,
    pub records: Vec<Record>,
}

impl State {
    /// The datums whose generation the next step asks about: the marked
    /// item (the caller's), and what the state is following.
    pub fn watch(&self) -> Vec<u32> {
        let mut out = Vec::new();
        if let Some(p) = &self.pick {
            out.push(p.target.datum);
            out.extend(p.before.iter().copied());
        }
        if let Some(t) = &self.toss {
            out.push(t.weapon.datum);
        }
        out
    }

    /// What `side` holds.
    pub fn owner(&self, side: Side) -> Owner {
        self.authority.owner(SEAT, side)
    }

    /// The authority (read only).
    pub fn authority(&self) -> &Authority {
        &self.authority
    }

    /// The hands whose gestures an interaction silences, left first.
    pub fn owned(&self) -> [bool; 2] {
        self.authority.owned(SEAT)
    }

    /// Where the grab and the toss stand: ticks since each began.
    pub fn progress(&self, tick: u64) -> (Option<u64>, Option<u64>) {
        (
            self.pick.as_ref().map(|p| tick.saturating_sub(p.since)),
            self.toss.as_ref().map(|t| tick.saturating_sub(t.since)),
        )
    }

    /// The marked item after the focus hold: retail's candidate this tick
    /// (`None`: no item, the focus ends), kept as the focus until a
    /// different one has stood for `FOCUS_TICKS` ticks.
    pub fn focus(&mut self, raw: Option<Marked>) -> Option<Marked> {
        self.focus
            .step(raw.map(|m| (m.datum, m)))
            .map(|(m, retail)| Marked { retail, ..m })
    }

    /// Releases every hold (death, a vehicle, a level transfer).
    pub fn clear(&mut self, tick: u64, cause: Cause) {
        self.focus = Default::default();
        match cause {
            Cause::Level => self.authority.clear_all(tick, cause),
            _ => self.authority.clear_seat(tick, SEAT, cause),
        }
        self.pick = None;
        self.toss = None;
        self.commands.clear();
        if cause == Cause::Level {
            self.tick = None;
        }
    }

    /// One tick: the admitted inputs against the sim's scene.
    /// `proposal` is the item the hand offers (the sim's choice; the glue
    /// offers the marked one).
    pub fn step(
        &mut self,
        tick: u64,
        adm: &Admitted,
        scene: &Scene,
        proposal: Option<Target>,
    ) -> Out {
        if self.tick.is_some_and(|t| tick < t) {
            self.clear(tick, Cause::Level);
        }
        self.tick = Some(tick);
        let mut out = Out::default();

        // The commands. The right hand's grip level is kept every tick (its
        // edges); it is resolved only while it carries something.
        let mut left = self
            .commands
            .make_side(Side::Left, SEAT, tick, adm, proposal);
        if adm.fired.reload && left.edge == Edge::Press {
            // The grab-reload is the left hand's; it wins over a pickup.
            left.target = None;
        }
        let right = self
            .commands
            .make_side(Side::Right, SEAT, tick, adm, None);
        let mut batch = vec![left];
        if self.authority.owner(SEAT, Side::Right) != Owner::Free {
            batch.push(right);
        }
        let records = self.authority.resolve_for(&[Owner::Swap], &batch, scene);

        for r in &records {
            match (r.hand, r.outcome) {
                (
                    Side::Left,
                    Outcome::Accepted {
                        owner: Owner::Swap,
                        target: Some(t),
                    },
                ) => {
                    self.pick = Some(Pick {
                        target: t,
                        since: tick,
                        before: scene.inventory.clone(),
                        toss: adm.right_grip
                            && right.valid
                            && self.authority.owner(SEAT, Side::Right) == Owner::Free,
                    });
                }
                (Side::Left, Outcome::Released { .. } | Outcome::Cleared(_)) => self.pick = None,
                (
                    Side::Right,
                    Outcome::Released {
                        target: Some(t),
                        velocity,
                        gentle,
                        ..
                    },
                ) => {
                    let at = match (&self.toss, right.valid) {
                        (Some(toss), false) => toss.at,
                        _ => right.pose,
                    };
                    self.toss = None;
                    out.carry = Some(Carry {
                        weapon: t.datum,
                        world: scene.hand_world(at.metres()),
                        release: Some(if gentle {
                            [0.0; 3]
                        } else {
                            scene.velocity_per_tick(velocity)
                        }),
                    });
                }
                (Side::Right, Outcome::Cleared(_)) => self.toss = None,
                _ => {}
            }
        }
        out.records = records;

        self.advance_pick(tick, adm, scene, &right, &mut out);
        self.advance_toss(tick, scene, &right, &mut out);
        out.hold_fire = self.toss.is_some();
        out.label = self.label(scene, &left);
        out
    }

    /// `Take X` or `Swap Y for X` while the left hand is within [`NEAR_M`]
    /// of the marked item's reach point. Nothing for an unnamed weapon or a
    /// hand that is not tracked: the prompt stays retail's.
    fn label(&self, scene: &Scene, left: &input_hands::hand_command::Command) -> Option<String> {
        let item = scene.marked?;
        let take = scene.take_name.as_deref()?;
        (left.valid && scene.distance_m(left.pose.metres(), &item) <= NEAR_M)
            .then(|| crate::pickup_cue::label(take, scene.held_name.as_deref()))
    }

    fn advance_pick(
        &mut self,
        tick: u64,
        adm: &Admitted,
        scene: &Scene,
        right: &input_hands::hand_command::Command,
        out: &mut Out,
    ) {
        let Some(pick) = self.pick.clone() else {
            return;
        };
        let end = |s: &mut Self, out: &mut Out| {
            s.pick = None;
            out.records.extend(s.authority.expire_for(&[Owner::Swap], tick, SEAT, Side::Left));
        };
        if scene.inventory.contains(&pick.target.datum) {
            // Retail took it. A swap detached exactly one weapon: the one
            // in `before` that is no longer held.
            let detached: Vec<u32> = pick
                .before
                .iter()
                .copied()
                .filter(|d| !scene.inventory.contains(d))
                .collect();
            end(self, out);
            if let ([old], true, true) = (detached.as_slice(), pick.toss, adm.right_grip)
                && let Some(generation) = scene.live.get(old).copied()
            {
                let weapon = Target {
                    datum: *old,
                    generation,
                };
                if let Ok(()) = self.authority.claim_swap(
                    tick,
                    SEAT,
                    Side::Right,
                    weapon,
                    right.seq,
                    right.pose,
                    scene,
                ) {
                    self.toss = Some(Toss {
                        weapon,
                        since: tick,
                        at: right.pose,
                    });
                }
                out.records.extend(self.authority.log().back().copied());
            }
            return;
        }
        let still_marked = scene
            .marked
            .is_some_and(|m| m.retail && m.target() == pick.target);
        if !still_marked || tick.saturating_sub(pick.since) >= PICK_TICKS {
            end(self, out);
            return;
        }
        out.hold_pickup = true;
    }

    fn advance_toss(
        &mut self,
        tick: u64,
        scene: &Scene,
        right: &input_hands::hand_command::Command,
        out: &mut Out,
    ) {
        let Some(toss) = self.toss.as_mut() else {
            return;
        };
        if right.valid {
            toss.at = right.pose;
        }
        let toss = toss.clone();
        if out.carry.is_some_and(|c| c.release.is_some()) {
            return;
        }
        let at = scene.hand_world(toss.at.metres());
        let stale = scene.live.get(&toss.weapon.datum) != Some(&toss.weapon.generation);
        if stale || tick.saturating_sub(toss.since) >= TOSS_TICKS {
            self.toss = None;
            out.records.extend(self.authority.expire_for(&[Owner::Swap], tick, SEAT, Side::Right));
            if !stale {
                out.carry = Some(Carry {
                    weapon: toss.weapon.datum,
                    world: at,
                    release: Some([0.0; 3]),
                });
            }
            return;
        }
        out.carry = Some(Carry {
            weapon: toss.weapon.datum,
            world: at,
            release: None,
        });
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Status>> = Mutex::new(None);
/// The label the newest tick made and the item it names.
static LABEL: Mutex<Option<(u32, String)>> = Mutex::new(None);
static CALLS: OnceLock<agent::sim::calls::Shared> = OnceLock::new();

/// Runs `f` on the feature's state.
pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(State::default))
}

/// Whether the feature is built (not switched off).
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The game's own calls queue, for placing a carried weapon
/// (`agent_glue`); without it a toss is not armed.
pub fn set_calls(q: agent::sim::calls::Shared) {
    let _ = CALLS.set(q);
}

/// What the newest tick saw and did, for `vr.rig`.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub tick: u64,
    pub owners: [Owner; 2],
    pub marked: Option<u32>,
    /// Ticks since the grab and the toss began.
    pub pick: Option<u64>,
    pub toss: Option<u64>,
    pub hold_pickup: bool,
    /// The right trigger is held off for the toss.
    pub hold_fire: bool,
    /// The bracket's label while a hand is near.
    pub label: Option<String>,
    /// The newest record the tick made, as text.
    pub last: Option<String>,
}

/// The newest tick's status; `None` before the first or while off.
pub fn status() -> Option<Status> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bracket's label for the item `object`, while a hand is near it.
pub fn label_for(object: u32) -> Option<String> {
    LABEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .and_then(|(datum, text)| (datum == object).then_some(text))
}

/// The feature.
pub struct HandInteract;

impl hooks::Feature for HandInteract {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(FEATURE, "Pick up the marked weapon with the left hand in the headset")
            .doc("docs/extensions/game/vr-head-look.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        ENABLED.store(true, Ordering::Relaxed);
        b.snapshot(hooks::SnapshotPolicy::section(
            || with(|s| serde_json::to_vec(s).unwrap_or_default()),
            |bytes, _| {
                let loaded: State = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                with(|s| *s = loaded);
                Ok(())
            },
        ));
        Ok(())
    }
}

/// Adds the feature to `registry`.
pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<bool> {
    let added = registry
        .add(&HandInteract)
        .map_err(|e| anyhow::anyhow!("hand interact: {e}"))?;
    if !added {
        ENABLED.store(false, Ordering::Relaxed);
        logging::info!(target: "hand_interact", "off (H2_FEATURES); the weapon is picked up with the buttons");
    }
    Ok(added)
}

/// The glue's reads of the game at a tick.
#[cfg(feature = "gpu")]
pub struct Frame {
    pub tick: u64,
    pub control: Option<u32>,
    /// The rig heading and camera origin, when a headset view is available.
    pub view: Option<(f32, [f32; 3])>,
    pub on_foot: bool,
    pub cinematic: bool,
}

/// One tick against the game: reads the scene, steps the state and applies
/// what it asks (the pickup hold, the carried weapon).
#[cfg(feature = "gpu")]
pub fn drive(m: &mut runtime::ffi::MemoryGuard<'_>, adm: &Admitted, f: &Frame) {
    use guest_layout::view::objects;
    use guest_layout::{DatumHandle, Unit};
    use input_hands::grip_role::{Hand, Source};

    let headset = input_hands::headset::Headset::global();
    let off = |why: Option<Cause>| {
        headset.set_near(Source::Pickup, Hand::Left, false);
        headset.hold_pickup(f.tick, false);
        headset.hold_fire_off(f.tick, false);
        *LABEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(cause) = why {
            with(|s| crate::hand_authority::lend(s, |s| (&mut s.commands, &mut s.authority), |s| s.clear(f.tick, cause)));
        }
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    };
    let Some(pc) = f.control else {
        return off(None);
    };
    let unit = DatumHandle(m.u32(pc + crate::touch_glue::PC_UNIT).unwrap_or(u32::MAX));
    let Ok(Some((_, body))) = objects::get(&**m, unit) else {
        return off(Some(Cause::Death));
    };
    if !f.on_foot {
        return off(Some(Cause::Vehicle));
    }
    if f.cinematic {
        return off(None);
    }
    let Some((rig, camera)) = f.view else {
        return off(None);
    };
    let raw = crate::pickup_cue::candidate(&**m, 0)
        .ok()
        .flatten()
        .map(|c| Marked {
            datum: c.object.0,
            generation: generation_of(c.object.0),
            world: c.world,
            grip: crate::pickup_cue::grip_world(&**m, c.object).unwrap_or(c.world),
            retail: true,
        });
    let marked = with(|s| s.focus(raw));
    let inventory: Vec<u32> = (0..guest_layout::unit::WEAPON_SLOTS as i8)
        .filter_map(|slot| Unit::at(body.addr).weapon(&**m as &dyn guest_layout::memory::GuestMemory, slot).ok().flatten())
        .map(|d| d.0)
        .collect();
    let mut watch = with(|s| s.watch());
    watch.extend(marked.map(|x| x.datum));
    watch.extend(inventory.iter().copied());
    let live = watch
        .into_iter()
        .filter(|&d| objects::get(&**m, DatumHandle(d)).ok().flatten().is_some())
        .map(|d| (d, generation_of(d)))
        .collect();
    let blocked = adm.left_grip
        && marked.is_some_and(|x| {
            let hit = crate::pickup_cue::eye_cast(m, x.world);
            crate::pickup_cue::occluded(hit.map(|(d, _)| d), hit.map_or(0.0, |(_, away)| away))
        });
    // The names for the label: the marked weapon's and, with the slots
    // full, the held one's that a take swaps out.
    let take_name = marked.and_then(|x| crate::pickup_cue::weapon_name(&**m, DatumHandle(x.datum)));
    let held_name = (marked.is_some() && inventory.len() >= SLOTS_CARRIED)
        .then(|| {
            Unit::at(body.addr)
                .held_weapon(&**m as &dyn guest_layout::memory::GuestMemory)
                .ok()
                .flatten()
                .and_then(|d| crate::pickup_cue::weapon_name(&**m, DatumHandle(d.0)))
        })
        .flatten();
    let scene = Scene {
        marked,
        live,
        inventory,
        camera,
        rig,
        unit_m: frame_types::world_scale::unit_m(),
        blocked,
        take_name,
        held_name,
    };
    // The left hand is in reach of the marked weapon (the distance that
    // names the take): a squeeze that starts now is a grab, not a throw
    // (`input_hands::grip_role`).
    let near = marked
        .zip(crate::hand_aim_glue::left_hand_usable(adm.hands))
        .is_some_and(|(x, h)| scene.distance_m(h.grip.p, &x) <= NEAR_M);
    headset.set_near(Source::Pickup, Hand::Left, near);
    let (out, owners, progress) = with(|s| {
        crate::hand_authority::lend(s, |s| (&mut s.commands, &mut s.authority), |s| {
            let out = s.step(f.tick, adm, &scene, marked.map(|x| x.target()));
            (out, [s.owner(Side::Left), s.owner(Side::Right)], s.progress(f.tick))
        })
    });
    headset.hold_pickup(f.tick, out.hold_pickup);
    headset.hold_fire_off(f.tick, out.hold_fire);
    *LABEL.lock().unwrap_or_else(|e| e.into_inner()) = marked.zip(out.label.clone()).map(|(x, l)| (x.datum, l));
    if let Some(carry) = out.carry {
        carry_weapon(m, &carry);
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Status {
        tick: f.tick,
        owners,
        marked: marked.map(|x| x.datum),
        pick: progress.0,
        toss: progress.1,
        hold_pickup: out.hold_pickup,
        hold_fire: out.hold_fire,
        label: out.label.clone(),
        last: out.records.last().map(|r| format!("{:?}", r.outcome)),
    });
}

/// Places the carried weapon at the hand through the game's own object
/// move (`agent::sim::calls::Call::ObjectSet`, made before the next tick's
/// first guest call) and gives it the velocity it leaves with: zero while
/// held, the release's at the end.
#[cfg(feature = "gpu")]
fn carry_weapon(m: &mut runtime::ffi::MemoryGuard<'_>, c: &Carry) {
    use agent::sim::calls::{self, Call};
    use live_telemetry::layout::{BODY_VELOCITY, MOTION_VELOCITY, RIGID_MOTION};

    let Some(queue) = CALLS.get() else {
        logging::error_once!(target: "hand_interact", "no guest calls queue (agent-calls is off): a carried weapon stays where retail dropped it");
        return;
    };
    let id = agent_proto::ObjectId {
        kind: agent_proto::Kind::Weapon,
        key: c.weapon,
    };
    if let Err(why) = calls::submit(
        queue,
        Call::ObjectSet {
            id,
            pos: Some(c.world),
            forward: None,
            up: None,
        },
    ) {
        logging::error_once!(target: "hand_interact", "the carried weapon was not placed: {why}");
    }
    let v = c.release.unwrap_or([0.0; 3]);
    let mut bytes = [0u8; 12];
    for (i, c) in v.iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&c.to_bits().to_le_bytes());
    }
    let Some(handle) = guest_layout::DatumHandle::from_raw(c.weapon) else {
        return;
    };
    let Ok(Some((_, body))) = guest_layout::view::objects::get(&**m, handle) else {
        return;
    };
    let _ = m.write(body.addr.wrapping_add(BODY_VELOCITY), bytes);
    for e in live_telemetry::havok_agents::object_entities(&**m, c.weapon).unwrap_or_default() {
        if let Ok(motion) = m.u32(e + RIGID_MOTION)
            && motion != 0
        {
            let _ = m.write(motion + MOTION_VELOCITY, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_hands::hand_command::{MAX_RELEASE_SPEED, Reason};
    use input_hands::hands::{Hand, Pose};

    const UNIT_M: f32 = 3.048;
    /// Where a left hand at local (0, 0, -0.3) stands in the world, with
    /// the camera at the origin and the rig heading 0: 0.3 m ahead (+x).
    const WORLD: [f32; 3] = [0.3 / UNIT_M, 0.0, 0.0];
    const LEFT_AT: [f32; 3] = [0.0, 0.0, -0.3];
    const RIGHT_AT: [f32; 3] = [0.25, 0.0, -0.3];

    const NEW: u32 = 0x0001_0005;
    const OTHER: u32 = 0x0001_0006;
    const OLD: u32 = 0x0003_0001;
    const SPARE: u32 = 0x0001_0002;

    fn marked(datum: u32) -> Marked {
        Marked {
            datum,
            generation: generation_of(datum),
            world: WORLD,
            grip: WORLD,
            retail: true,
        }
    }

    fn hand(p: [f32; 3]) -> Hand {
        let pose = Pose {
            q: [0.0, 0.0, 0.0, 1.0],
            p,
        };
        Hand {
            grip: pose,
            aim: pose,
            ok: 3,
            ..Hand::default()
        }
    }

    fn adm(tick: u64, left: [f32; 3], lgrip: bool, right: [f32; 3], rgrip: bool) -> Admitted {
        Admitted {
            hands: Some([hand(left), hand(right)]),
            left_grip: lgrip,
            right_grip: rgrip,
            newest: Some((0, tick)),
            ..Admitted::default()
        }
    }

    /// A scene with `mark` named, `inventory` held and every datum in
    /// them live (and `extra`).
    fn scene(inventory: &[u32], mark: Option<u32>, extra: &[u32]) -> Scene {
        let live = inventory
            .iter()
            .chain(extra)
            .chain(mark.iter())
            .map(|&d| (d, generation_of(d)))
            .collect();
        Scene {
            marked: mark.map(marked),
            live,
            inventory: inventory.to_vec(),
            camera: [0.0; 3],
            rig: 0.0,
            unit_m: UNIT_M,
            blocked: false,
            take_name: Some("Needler".into()),
            held_name: None,
        }
    }

    fn step(s: &mut State, tick: u64, a: &Admitted, sc: &Scene) -> Out {
        s.step(tick, a, sc, sc.marked.map(|m| m.target()))
    }

    /// A grab at tick 2 (the left grip, and the right if `right_grip`),
    /// the hold through tick 3, and retail taking the item at tick 4:
    /// `before` held until then, `after` from tick 4.
    fn grab(s: &mut State, before: &[u32], after: &[u32], right_grip: bool) -> Vec<Out> {
        let held = scene(before, Some(NEW), &[OLD]);
        let mut outs = vec![
            step(s, 1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &held),
            step(s, 2, &adm(2, LEFT_AT, true, RIGHT_AT, right_grip), &held),
            step(s, 3, &adm(3, LEFT_AT, true, RIGHT_AT, right_grip), &held),
        ];
        let taken = scene(after, None, &[OLD]);
        outs.push(step(s, 4, &adm(4, LEFT_AT, true, RIGHT_AT, right_grip), &taken));
        outs
    }

    #[test]
    fn a_grab_takes_exactly_the_marked_candidate() {
        let mut s = State::default();
        let outs = grab(&mut s, &[SPARE], &[SPARE, NEW], false);
        assert!(!outs[0].hold_pickup, "no squeeze, no hold");
        assert!(outs[1].records.iter().any(|r| matches!(
            r.outcome,
            Outcome::Accepted { owner: Owner::Swap, target: Some(t) } if t == marked(NEW).target()
        )));
        assert!(outs[1].hold_pickup && outs[2].hold_pickup, "retail's pickup is held");
        assert!(!outs[3].hold_pickup, "let go once it is taken");
        assert_eq!(s.owner(Side::Left), Owner::Free);
        assert_eq!(s.owned(), [false, false]);
    }

    #[test]
    fn a_mismatched_target_is_refused_and_a_changed_candidate_lets_go() {
        let mut s = State::default();
        // The hand offers one item, retail marked another.
        let sc = scene(&[SPARE], Some(NEW), &[OTHER]);
        let offer = Some(marked(OTHER).target());
        s.step(1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &sc, offer);
        let out = s.step(2, &adm(2, LEFT_AT, true, RIGHT_AT, false), &sc, offer);
        assert!(!out.hold_pickup);
        assert!(matches!(
            out.records.as_slice(),
            [r] if r.outcome == Outcome::Rejected(Reason::Illegal)
        ));
        assert_eq!(s.owner(Side::Left), Owner::Free);

        // A grab in flight loses its candidate to another item: the hold
        // goes, nothing else is taken.
        let mut s = State::default();
        let sc = scene(&[SPARE], Some(NEW), &[]);
        step(&mut s, 1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &sc);
        assert!(step(&mut s, 2, &adm(2, LEFT_AT, true, RIGHT_AT, false), &sc).hold_pickup);
        let swapped = scene(&[SPARE], Some(OTHER), &[]);
        let out = step(&mut s, 3, &adm(3, LEFT_AT, true, RIGHT_AT, false), &swapped);
        assert!(!out.hold_pickup);
        assert_eq!(s.owner(Side::Left), Owner::Free);
        assert_eq!(s.progress(3), (None, None));
    }

    #[test]
    fn a_far_or_walled_off_grab_is_refused() {
        let mut s = State::default();
        let sc = scene(&[SPARE], Some(NEW), &[]);
        let far = [0.0, 0.0, -0.6];
        step(&mut s, 1, &adm(1, far, false, RIGHT_AT, false), &sc);
        let out = step(&mut s, 2, &adm(2, far, true, RIGHT_AT, false), &sc);
        assert!(matches!(out.records.as_slice(), [r] if r.outcome == Outcome::Rejected(Reason::TooFar)));
        let walled = Scene { blocked: true, ..sc };
        step(&mut s, 3, &adm(3, LEFT_AT, false, RIGHT_AT, false), &walled);
        let out = step(&mut s, 4, &adm(4, LEFT_AT, true, RIGHT_AT, false), &walled);
        assert!(matches!(out.records.as_slice(), [r] if r.outcome == Outcome::Rejected(Reason::Obstructed)));
        assert!(!out.hold_pickup);
    }

    #[test]
    fn a_swap_hands_over_the_old_weapon_and_conserves_both() {
        let mut s = State::default();
        let outs = grab(&mut s, &[OLD, SPARE], &[NEW, SPARE], true);
        let carry = outs[3].carry.expect("the old gun is in the right hand");
        // The marked weapon is the one taken, the detached one the one
        // carried: neither is swapped for another datum, and the unit's
        // weapons plus the carried one are what it held plus the new one.
        // Nothing here writes an inventory or an ammunition word: retail's
        // transaction moved both guns whole.
        assert_eq!(carry.weapon, OLD);
        assert_eq!(carry.release, None);
        assert_eq!(s.owner(Side::Right), Owner::Swap);
        assert_eq!(s.owned(), [false, true], "the right hand's gestures are silent");
        let mut held = vec![NEW, SPARE, carry.weapon];
        held.sort_unstable();
        let mut was = vec![OLD, SPARE, NEW];
        was.sort_unstable();
        assert_eq!(held, was);
        // It rides the hand: the right grip's place in the world.
        let want = scene(&[], None, &[]).hand_world(RIGHT_AT);
        assert_eq!(carry.world, want);
    }

    #[test]
    fn a_free_slot_pickup_arms_no_toss() {
        let mut s = State::default();
        let outs = grab(&mut s, &[SPARE], &[SPARE, NEW], true);
        assert!(outs.iter().all(|o| o.carry.is_none()));
        assert_eq!(s.owner(Side::Right), Owner::Free);
    }

    #[test]
    fn a_swap_without_the_right_grip_is_retails_drop() {
        let mut s = State::default();
        let outs = grab(&mut s, &[OLD, SPARE], &[NEW, SPARE], false);
        assert!(outs.iter().all(|o| o.carry.is_none()));
        assert_eq!(s.owner(Side::Right), Owner::Free);
    }

    /// Carries the old gun from tick 4 and runs on to `until` with `right`
    /// the right hand's place and grip each tick.
    fn carried(right: impl Fn(u64) -> ([f32; 3], bool), until: u64) -> (State, Vec<Out>) {
        let mut s = State::default();
        let mut outs = grab(&mut s, &[OLD], &[NEW], true);
        for t in 5..=until {
            let (at, grip) = right(t);
            outs.push(step(&mut s, t, &adm(t, LEFT_AT, true, at, grip), &scene(&[NEW], None, &[OLD])));
        }
        (s, outs)
    }

    #[test]
    fn a_release_leaves_with_the_hands_velocity_capped() {
        // The hand throws forward at 30 m/s (1 m a tick), well past the cap.
        let (s, outs) = carried(
            |t| {
                let travelled = -((t.min(7) - 4) as f32);
                ([0.25, 0.0, -0.3 + travelled], t < 8)
            },
            8,
        );
        let out = outs.last().unwrap();
        let carry = out.carry.expect("released");
        let v = carry.release.expect("let go");
        assert_eq!(carry.weapon, OLD);
        let speed = v.iter().map(|c| c * c).sum::<f32>().sqrt() * UNIT_M * TICKS_PER_SECOND as f32;
        assert!(speed > 0.0 && speed <= MAX_RELEASE_SPEED + 1e-3, "{speed} m/s");
        assert!(v[0] > 0.0, "thrown forward (+x): {v:?}");
        assert_eq!(s.owner(Side::Right), Owner::Free);
        assert_eq!(s.progress(8), (None, None));
    }

    #[test]
    fn a_hand_that_never_lets_go_sets_the_old_gun_down_after_eight_ticks() {
        let (s, outs) = carried(|_| (RIGHT_AT, true), 4 + TOSS_TICKS);
        let held = &outs[3..outs.len() - 1];
        assert!(held.iter().all(|o| o.carry.is_some_and(|c| c.release.is_none())));
        let last = outs.last().unwrap().carry.expect("timeout");
        assert_eq!(last.release, Some([0.0; 3]), "set down, no velocity");
        assert_eq!(last.world, scene(&[], None, &[]).hand_world(RIGHT_AT), "where the hand is");
        assert_eq!(s.owner(Side::Right), Owner::Free);
    }

    #[test]
    fn a_lost_hand_freezes_then_lets_the_old_gun_down_gently() {
        let mut s = State::default();
        grab(&mut s, &[OLD], &[NEW], true);
        let sc = scene(&[NEW], None, &[OLD]);
        let mut set_down = None;
        for t in 5..9 {
            let lost = Admitted {
                hands: None,
                left_grip: true,
                right_grip: true,
                newest: Some((0, t)),
                ..Admitted::default()
            };
            let out = step(&mut s, t, &lost, &sc);
            set_down = set_down.or(out.carry.and_then(|c| c.release));
        }
        assert_eq!(set_down, Some([0.0; 3]));
        assert_eq!(s.owner(Side::Right), Owner::Free);
    }

    #[test]
    fn a_gone_old_gun_is_not_carried() {
        let mut s = State::default();
        grab(&mut s, &[OLD], &[NEW], true);
        // The weapon was destroyed: its datum is not live.
        let out = step(&mut s, 5, &adm(5, LEFT_AT, true, RIGHT_AT, true), &scene(&[NEW], None, &[]));
        assert!(out.carry.is_none());
        assert_eq!(s.owner(Side::Right), Owner::Free);
    }

    #[test]
    fn the_buttons_alone_never_hold_the_pickup() {
        // No grip: whatever is marked, whatever the hands do, nothing is
        // asked of the pad and nothing is recorded.
        let mut s = State::default();
        for t in 1..20u64 {
            let sc = scene(&[SPARE], Some(NEW), &[]);
            let out = step(&mut s, t, &adm(t, LEFT_AT, false, RIGHT_AT, t % 2 == 0), &sc);
            assert!(!out.hold_pickup && out.carry.is_none() && out.records.is_empty());
        }
        // The grab-reload (left grip at the gun) is not a pickup.
        let mut s = State::default();
        let sc = scene(&[SPARE], Some(NEW), &[]);
        step(&mut s, 1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &sc);
        let mut press = adm(2, LEFT_AT, true, RIGHT_AT, false);
        press.fired.reload = true;
        let out = step(&mut s, 2, &press, &sc);
        assert!(!out.hold_pickup);
        assert_eq!(s.owner(Side::Left), Owner::Free);
    }

    #[test]
    fn identical_admitted_inputs_give_identical_results_and_survive_a_snapshot() {
        let run = || carried(|t| ([0.25, 0.0, -0.3 - 0.02 * t as f32], t < 7), 9);
        let (a, ao) = run();
        let (b, bo) = run();
        assert_eq!(a, b);
        assert_eq!(ao, bo);
        // A snapshot taken mid-carry gives the same continuation.
        let mut live = State::default();
        grab(&mut live, &[OLD], &[NEW], true);
        let saved = serde_json::to_vec(&live).unwrap();
        let mut loaded: State = serde_json::from_slice(&saved).unwrap();
        assert_eq!(loaded, live);
        for t in 5..10 {
            let a = adm(t, LEFT_AT, true, [0.25, 0.0, -0.3 - 0.02 * t as f32], t < 7);
            let sc = scene(&[NEW], None, &[OLD]);
            let (x, y) = (step(&mut live, t, &a, &sc), step(&mut loaded, t, &a, &sc));
            assert_eq!(x, y, "tick {t}");
        }
        assert_eq!(live, loaded);
    }

    #[test]
    fn death_a_vehicle_and_a_level_clear_the_holds() {
        for cause in [Cause::Death, Cause::Vehicle, Cause::Level] {
            let mut s = State::default();
            grab(&mut s, &[OLD], &[NEW], true);
            assert_eq!(s.owner(Side::Right), Owner::Swap);
            s.clear(10, cause);
            assert_eq!((s.owner(Side::Left), s.owner(Side::Right)), (Owner::Free, Owner::Free));
            assert_eq!(s.progress(10), (None, None));
        }
        // Ticks running backwards is a new level.
        let mut s = State::default();
        grab(&mut s, &[OLD], &[NEW], true);
        step(&mut s, 1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &scene(&[NEW], None, &[OLD]));
        assert_eq!(s.owner(Side::Right), Owner::Free);
    }

    // ---- the follow-ups: focus hold, labels, fire gate, grip marker ----

    /// The marked item changes only after the other stood two ticks; no
    /// candidate ends it at once; a rival that blinks away starts over.
    #[test]
    fn the_focus_moves_after_two_ticks_and_ends_with_the_candidate() {
        let mut s = State::default();
        let pick = |s: &mut State, d: Option<u32>| s.focus(d.map(marked));
        assert_eq!(pick(&mut s, Some(NEW)).map(|m| (m.datum, m.retail)), Some((NEW, true)));
        let held = pick(&mut s, Some(OTHER)).unwrap();
        assert_eq!((held.datum, held.retail), (NEW, false), "one tick of a rival: held, not retail's");
        assert_eq!(pick(&mut s, Some(NEW)).map(|m| m.datum), Some(NEW));
        assert_eq!(pick(&mut s, Some(OTHER)).map(|m| m.datum), Some(NEW), "the rival's count restarted");
        let won = pick(&mut s, Some(OTHER)).unwrap();
        assert_eq!((won.datum, won.retail), (OTHER, true), "two ticks in a row");
        assert_eq!(pick(&mut s, None), None, "the prompt is gone: no focus");
        assert_eq!(pick(&mut s, Some(NEW)).map(|m| m.datum), Some(NEW), "a new focus is taken at once");
    }

    /// A hand never takes the held focus while retail names another: the
    /// grab is refused as a mismatch, nothing is taken.
    #[test]
    fn a_held_focus_that_is_not_retails_candidate_is_not_taken() {
        let mut s = State::default();
        let mut sc = scene(&[SPARE], Some(NEW), &[]);
        sc.marked = sc.marked.map(|m| Marked { retail: false, ..m });
        step(&mut s, 1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &sc);
        let out = step(&mut s, 2, &adm(2, LEFT_AT, true, RIGHT_AT, false), &sc);
        assert!(!out.hold_pickup);
        assert!(matches!(out.records.as_slice(), [r] if r.outcome == Outcome::Rejected(Reason::Illegal)));
    }

    /// `Take X` with a free slot, `Swap Y for X` with the slots full, only
    /// while the left hand is within `NEAR_M` and the weapon has a name.
    #[test]
    fn a_near_hand_names_the_take_and_a_far_one_leaves_the_prompt() {
        let mut s = State::default();
        let take = scene(&[SPARE], Some(NEW), &[]);
        let at = |s: &mut State, t: u64, left: [f32; 3], sc: &Scene| {
            step(s, t, &adm(t, left, false, RIGHT_AT, false), sc).label
        };
        assert_eq!(at(&mut s, 1, LEFT_AT, &take).as_deref(), Some("Take Needler"));
        let swap = Scene { held_name: Some("SMG".into()), ..scene(&[SPARE, OLD], Some(NEW), &[]) };
        assert_eq!(at(&mut s, 2, LEFT_AT, &swap).as_deref(), Some("Swap SMG for Needler"));
        // 0.34 m off is near, 0.6 m is not.
        assert!(at(&mut s, 3, [0.0, 0.0, -0.3 - 0.34], &swap).is_some());
        assert_eq!(at(&mut s, 4, [0.0, 0.0, -0.9], &swap), None, "far: retail's prompt");
        let unnamed = Scene { take_name: None, ..take.clone() };
        assert_eq!(at(&mut s, 5, LEFT_AT, &unnamed), None, "no name: no label");
        let none = scene(&[SPARE], None, &[]);
        assert_eq!(at(&mut s, 6, LEFT_AT, &none), None, "nothing marked");
    }

    /// The same admitted inputs give the same labels (no clock, no render).
    #[test]
    fn the_label_is_deterministic() {
        let run = || {
            let mut s = State::default();
            let sc = scene(&[SPARE], Some(NEW), &[]);
            (1..6)
                .map(|t| step(&mut s, t, &adm(t, LEFT_AT, false, RIGHT_AT, false), &sc).label)
                .collect::<Vec<_>>()
        };
        assert_eq!(run(), run());
    }

    /// The trigger is held off from the tick the toss takes the old gun to
    /// the tick it ends, on a release or the eighth tick, and never else.
    #[test]
    fn the_new_gun_does_not_fire_while_the_toss_holds_the_old_one() {
        let (_, outs) = carried(|_| (RIGHT_AT, true), 12);
        // Ticks 1..=3 are the grab, 4 the take (outs[3]).
        assert!(outs[..3].iter().all(|o| !o.hold_fire), "not before the take");
        assert!(outs[3..11].iter().all(|o| o.hold_fire), "ticks 4..=11 hold the old gun");
        assert!(!outs[11].hold_fire, "the timeout ends it (tick 12)");

        let (_, released) = carried(|t| (RIGHT_AT, t < 7), 8);
        assert!(released[3..6].iter().all(|o| o.hold_fire));
        assert!(!released[6].hold_fire, "a release (tick 7) lets the gun fire");

        let mut s = State::default();
        let outs = grab(&mut s, &[SPARE], &[SPARE, NEW], true);
        assert!(outs.iter().all(|o| !o.hold_fire), "a free-slot take arms no toss: no gate");
        let outs = grab(&mut State::default(), &[OLD, SPARE], &[NEW, SPARE], false);
        assert!(outs.iter().all(|o| !o.hold_fire), "an open right grip arms none");
    }

    /// The reach point is the grip marker, not the origin, when there is one.
    #[test]
    fn the_hand_reaches_for_the_grip_marker() {
        // The item's origin is where the hand is, its grip 0.4 m off.
        let grip = [WORLD[0] + 0.4 / UNIT_M, 0.0, 0.0];
        let mut sc = scene(&[SPARE], Some(NEW), &[]);
        sc.marked = sc.marked.map(|m| Marked { grip, ..m });
        let mut s = State::default();
        step(&mut s, 1, &adm(1, LEFT_AT, false, RIGHT_AT, false), &sc);
        let out = step(&mut s, 2, &adm(2, LEFT_AT, true, RIGHT_AT, false), &sc);
        assert!(
            matches!(out.records.as_slice(), [r] if r.outcome == Outcome::Rejected(Reason::TooFar)),
            "at the origin, 0.4 m from the grip"
        );
        // At the grip it is taken.
        let at_grip = [0.0, 0.0, -0.7];
        let mut s = State::default();
        step(&mut s, 1, &adm(1, at_grip, false, RIGHT_AT, false), &sc);
        let out = step(&mut s, 2, &adm(2, at_grip, true, RIGHT_AT, false), &sc);
        assert!(out.hold_pickup, "{:?}", out.records);
    }
}
