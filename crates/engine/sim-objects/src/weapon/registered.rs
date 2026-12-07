//! The registered step's branches in the weapon update
//! ([`crate::weapon_steps`]; docs/games/h3/weapon-sim.md, "The trigger arms"
//! and "The heat latch"). Two places ask the registry: the trigger loop
//! ([`triggers`], which runs a game's loop in place of [`super::triggers`])
//! and the heat handling ([`heat`], which adds the game's overheat latch to
//! [`super::state`]'s).
//!
//! A weapon takes the branch when a registered step claims its definition's
//! format and the match's model enables it ([`WeaponSteps::route`]); every
//! other weapon, and every weapon in a match with no registered step, runs
//! Halo 2's code unchanged and asks the host for nothing but its format.
//!
//! The step answers [`Cmd`]s. The two that are the barrel's request bits
//! are written to the body here, at the barrel record's offsets (the
//! record the barrel loop reads: `+1a4 + 34 × barrel`, its flags at `+4`);
//! the rest are the host's ([`WeaponHost::step_command`]).

use guest_layout::Datum;
use std::sync::Arc;

use super::*;
use crate::movement::MovementModel;
use crate::weapon_steps::{
    BarrelNow, Cmd, Facts, HeatRule, Lock, LockFacts, Pressed, Route, TargetNow, TriggerTick, WeaponStepHost,
};

/// Body offset of the first barrel's record, and a record's size.
const BARREL_BASE: u32 = 0x1a4;
const BARREL_STRIDE: u32 = 0x34;

/// The barrel's request bit (`+4` bit 0) and its latched bit (`+4` bit 6).
const REQUEST: u8 = 1;
const LATCHED: u8 = 0x40;

/// A host seen as the seam's [`WeaponStepHost`].
struct View<'a, H: WeaponHost>(&'a mut H);

impl<H: WeaponHost> WeaponStepHost for View<'_, H> {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.0.step_store(kind)
    }
    fn weapon(&mut self, weapon: u32) -> Option<Arc<sim_tags::generated::Weap>> {
        self.0.step_weapon(weapon)
    }
}

/// The model whose registered step runs this weapon, if one does; a weapon
/// with a game's data under a model that does not enable it logs its gap.
fn model_of<H: WeaponHost>(host: &mut H, datum: Datum) -> Option<MovementModel> {
    let steps = host.weapon_steps();
    let format = host.format_of(datum.raw());
    if !steps.claims_any(format) {
        return None;
    }
    let model = host.movement_model();
    match steps.route(model, format) {
        Route::Registered(model) => Some(model),
        Route::Gap(model) => {
            let definition = datum.raw();
            let _ = logging::gap!(
                false,
                "{model} weapon (definition {definition:#010x}): the weapon has another game's data and the match's movement model does not enable it"
            );
            None
        }
        Route::Halo2 => None,
    }
}

/// The barrels as the loop reads them. The can-start test is asked only on
/// a tick with a pressed input or a counted shot, as Halo 2's loop starts a
/// barrel only then.
async fn barrels_now<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    object: u32,
    def: &Definition,
    asked: bool,
) -> Vec<BarrelNow> {
    let mut barrels = Vec::new();
    for i in 0..def.barrel_count.max(0) as u32 {
        let at = BARREL_BASE + BARREL_STRIDE * i;
        let can_start = asked && host.start(body, object, i).await;
        barrels.push(BarrelNow { state: body.b8(at + 1), burst: body.b16(at + 6) as i16, can_start });
    }
    barrels
}

/// What a game's lock-on states read from the world, answered by Halo 2's
/// own lock-on (docs/games/h3/weapon-sim.md, "Lock-on"): Halo 2's rocket
/// launcher tracks the same way, through the two callees its trigger
/// states 3, 5 and 6 already call. The unit's shot-assist target (body
/// `+1c8`, its index `+1cc`, its score `+1e4`, written by the aim assist)
/// is the target the game's `0x82351028` reads from the unit's own block,
/// and the weapon's link (`+194`, marker `+177`, stamp `+24c`) is the lock
/// its `0x82351120` reads.
///
/// | Fact | Halo 2's callee |
/// |---|---|
/// | [`LockFacts::fresh`], [`LockFacts::current`] | `106280` ([`WeaponHost::owner_test`]): the stamp is under a second old and the link names a live object |
/// | [`LockFacts::from_holder`], [`LockFacts::from_owner`] | `1061c0` ([`WeaponHost::owner_link`]) on the weapon's holder: the shot-assist target when its score reaches one and its marker is a lock-on marker |
///
/// Only a player's weapon runs the lock-on states, so a weapon in an AI's
/// hands, or none, asks the host for nothing. The callees run on a copy of
/// the frame, so no byte of Halo 2's loop's own scratch changes. `notifiable`
/// and `dead` stay off: Halo 2 has no warning to the target to send, and
/// its test of a live object is the same one that names the target.
async fn lock_facts<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &Frame,
    object: u32,
    player: bool,
) -> LockFacts {
    if !player {
        return LockFacts::default();
    }
    let mut scratch = frame.clone();
    let held = host.owner_test(body, &mut scratch, object, triggers::WORD_OWNER, triggers::OUT_BYTE).await;
    let holder = if body.b8(body::FLAGS_12C) & 1 != 0 { body.b32(body::CHARGE_HANDLE) } else { NONE };
    let acquired = host.owner_link(body, &mut scratch, holder).await.then(|| Lock {
        handle: scratch.word(triggers::WORD_LINK),
        marker: scratch.get(triggers::OUT_FLAG),
        target: TargetNow { exists: true, ..Default::default() },
    });
    LockFacts {
        player: true,
        fresh: held,
        current: TargetNow { exists: held, ..Default::default() },
        from_holder: acquired,
        from_owner: acquired,
    }
}

/// The registered step's trigger loop in place of Halo 2's: `true` when it
/// ran (the frame's result byte is set from its answer), `false` when
/// Halo 2's loop is to run.
pub(super) async fn triggers<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    holder: u32,
    def: &Definition,
) -> bool {
    let datum = body.field(ObjectCore::DEFINITION);
    let Some(model) = model_of(host, datum) else {
        return false;
    };
    let mut inputs = [Pressed::default(); 3];
    for (k, p) in inputs.iter_mut().enumerate() {
        *p = Pressed { down: frame.get(0x1c + k) != 0, held: frame.get(0x20 + k) != 0 };
    }
    let facts: Facts = host.step_facts(object);
    let lock = lock_facts(host, body, frame, object, holder != NONE).await;
    let asked = inputs.iter().any(|p| p.down || p.held) || facts.presses != 0;
    let barrels = barrels_now(host, body, object, def, asked).await;
    let tick = TriggerTick {
        rate: host.tick_rate(),
        inputs,
        not_ready: frame.get(Frame::NOT_READY) != 0,
        barrels,
        holder: holder != NONE,
        alt_barrel: body.b8(body::FLAGS_16E) >> 6 & 1 != 0,
        overheated: body.b8(body::FLAGS_16C) >> 1 & 1 != 0,
        facts,
        lock: Some(lock),
    };
    let steps = host.weapon_steps();
    let Some(step) = steps.for_model(model) else {
        return false;
    };
    let answer = step.triggers(object, &tick, &mut View(&mut *host));
    let Some(out) = crate::weapon_steps::ran(answer, model, datum.raw()) else {
        return false;
    };
    for cmd in out.commands {
        crate::steps::trace("weapon", object, || format!("{cmd:?}"));
        match cmd {
            Cmd::Request { barrel } => {
                let at = triggers::barrel_mark(barrel as u16);
                body.put8(at, body.b8(at) | REQUEST);
            }
            Cmd::Unlatch { barrel } => {
                let at = triggers::barrel_mark(barrel as u16);
                body.put8(at, body.b8(at) & !LATCHED);
            }
            other => host.step_command(body, object, other).await,
        }
    }
    // Halo 2's own readers of a trigger's lock-on state (the tracking
    // indicator, the HUD's lock reticle) look at the body's trigger record;
    // the step's states are written there.
    for (i, (state, countdown)) in out.mirror.iter().enumerate() {
        let at = 0x20c + 12 * i as u32;
        body.put8(at, *state);
        body.put16(at + 2, *countdown as u16);
    }
    if out.result {
        frame.set(Frame::RESULT, 1);
    }
    true
}

/// The registered step's overheat rule; the default (no latch) when no step
/// runs this weapon or the step is unported.
pub(super) async fn heat<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    object: u32,
    def: &Definition,
) -> HeatRule {
    let datum = body.field(ObjectCore::DEFINITION);
    let Some(model) = model_of(host, datum) else {
        return HeatRule::default();
    };
    let barrels = barrels_now(host, body, object, def, false).await;
    let steps = host.weapon_steps();
    let Some(step) = steps.for_model(model) else {
        return HeatRule::default();
    };
    let answer = step.heat(object, &barrels, &mut View(&mut *host));
    crate::weapon_steps::ran(answer, model, datum.raw()).unwrap_or_default()
}
