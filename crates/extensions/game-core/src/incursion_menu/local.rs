//! Solo Split Screen owns a temporary DVD source from the menu through
//! one local game. The desktop callbacks never run with guest memory held.
use super::{GameVariant, LAST, Options, Place, UNAVAILABLE, current_selection};
use crate::{
    editor_bots, game_load, game_menu,
    layout_glue::ReadGm,
    level_boot as boot,
    map_override::{IncursionLease, IncursionMount, PreparedIncursion},
    map_slots,
};
use agent::{Agent, GameCtx, sim::calls};
use guest_layout::GuestMemory;
use runtime::{Guest, Runtime};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU8, AtomicU64, Ordering},
};

type Launch = dyn Fn(Options) -> Result<boot::Request, String> + Send + Sync;
type Started = dyn Fn() -> Result<(), String> + Send + Sync;
type Epoch = Box<dyn Fn() -> bool + Send + Sync>;
static LAUNCH: OnceLock<Box<Launch>> = OnceLock::new();
static STARTED: OnceLock<Box<Started>> = OnceLock::new();
static FINISH: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static MOUNT: OnceLock<IncursionMount> = OnceLock::new();
static PREPARED: Mutex<Option<PreparedIncursion>> = Mutex::new(None);
static PENDING: Mutex<Option<Start>> = Mutex::new(None);
static CANCEL: AtomicU64 = AtomicU64::new(0);
static OWNED: Mutex<Option<Epoch>> = Mutex::new(None);
static LIGHT: AtomicU8 = AtomicU8::new(0);

/// Validate the selected Quick Options and arm the in-game Director.
pub fn install_launch(
    callback: impl Fn(Options) -> Result<boot::Request, String> + Send + Sync + 'static,
) {
    assert!(LAUNCH.set(Box::new(callback)).is_ok());
}

/// Start the Director on the verified local game.
pub fn install_started(callback: impl Fn() -> Result<(), String> + Send + Sync + 'static) {
    assert!(STARTED.set(Box::new(callback)).is_ok());
}

/// Cancel or drain the Director after every successful arm.
pub fn install_finish(callback: impl Fn() + Send + Sync + 'static) {
    assert!(FINISH.set(Box::new(callback)).is_ok());
}

/// Run on the preflight worker. Network restarts have their own map mount.
pub fn prepare_map() -> Result<(), String> {
    if let Some(mount) = MOUNT.get() {
        let map = mount.prepare()?;
        *PREPARED.lock().unwrap_or_else(|e| e.into_inner()) = Some(map);
    }
    Ok(())
}

pub(super) fn installed() -> bool {
    MOUNT.get().is_some() && STARTED.get().is_some() && FINISH.get().is_some()
}

/// Available to the first BSP load, before controller or native AI authority.
pub fn local_day_night() -> Option<bool> {
    match LIGHT.load(Ordering::Acquire) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

fn owned(m: &dyn GuestMemory, epoch: Option<&Epoch>) -> bool {
    epoch.is_some_and(|valid| valid())
        && crate::health::read_map_name(m, &mut [0; 32])
            .is_ok_and(|n| n.eq_ignore_ascii_case("incursion"))
}

pub(crate) fn local_owned(m: &dyn GuestMemory) -> bool {
    owned(m, OWNED.lock().unwrap_or_else(|e| e.into_inner()).as_ref())
}

pub(super) fn cancel_start() {
    CANCEL.fetch_add(1, Ordering::Release);
}

struct Start {
    selection: Options,
    request: boot::Request,
    generation: u64,
    waited: u32,
}

pub(super) fn enqueue(selection: Options) -> Result<(), String> {
    let generation = CANCEL.load(Ordering::Acquire);
    let request = LAUNCH.get().ok_or(UNAVAILABLE)?(selection)?;
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Start {
        selection,
        request,
        generation,
        waited: 0,
    });
    Ok(())
}

fn recheck(m: &dyn GuestMemory, selection: Options, generation: u64) -> Result<(), String> {
    if CANCEL.load(Ordering::Acquire) != generation
        || boot::active_mode(&ReadGm(m)) != Some(boot::MODE_MAINMENU)
        || current_selection(m) != Some((selection, Place::SplitScreen))
    {
        return Err("The Incursion lobby changed. Press Start to try again.".into());
    }
    if let Some(reason) = game_load::session_refusal(crate::cheats::sim_mode(m)) {
        return Err(reason.into());
    }
    Ok(())
}

fn local_steps(
    request: &boot::Request,
    selection: &Options,
) -> Result<Vec<calls::GameStep>, String> {
    let variant = request
        .variant
        .as_ref()
        .and_then(|v| GameVariant::from_bytes(v.record_bytes()).ok())
        .ok_or("Missing Incursion game variant.")?;
    let selected = GameVariant::from_bytes(selection).map_err(|e| e.to_string())?;
    if request.kind != boot::Kind::Multiplayer
        || request.options.is_some()
        || !request.name.eq_ignore_ascii_case("coagulation")
        || !request
            .scenario
            .rsplit(['/', '\\'])
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("coagulation"))
        || request.game() != "Incursion"
        || !variant.team_play()
        || variant.ext().script != selected.ext().script
        || variant.ext().day_night != selected.ext().day_night
        || !super::is_incursion(&variant)
    {
        return Err("The prepared game does not match the selected Incursion expedition.".into());
    }
    game_load::steps(request, None).ok_or_else(|| "Invalid Incursion map path.".into())
}

enum Phase {
    Preparing,
    Submitted,
    Loading,
    Playing,
    Releasing {
        rollback: bool,
        menu: Option<calls::PendingCall>,
    },
}

struct Round {
    start: Start,
    phase: Phase,
    lease: Option<IncursionLease>,
    ticket: Option<calls::PendingCall>,
    error: Option<String>,
}

enum Action {
    Wait,
    Attach,
    Stop {
        reason: Option<String>,
        rollback: bool,
        return_to_menu: bool,
    },
    Released,
}

fn failed(why: String, rollback: bool, return_to_menu: bool) -> Action {
    Action::Stop {
        reason: Some(why),
        rollback,
        return_to_menu,
    }
}

impl Round {
    fn new(start: Start) -> Self {
        Self {
            start,
            phase: Phase::Preparing,
            lease: None,
            ticket: None,
            error: None,
        }
    }

    fn submit(
        &mut self,
        guest: &mut Guest,
        queue: &calls::Shared,
        ctx: &mut GameCtx<'_>,
    ) -> Result<(), String> {
        let Start {
            selection,
            generation,
            ..
        } = self.start;
        recheck(guest, selection, generation)?;
        if guest.u32(map_slots::STATE).ok() != Some(0)
            || guest.u32(map_slots::CURRENT).ok() != Some(2)
        {
            self.start.waited += 1;
            return if self.start.waited < 900 {
                Ok(())
            } else {
                Err("The map copier is busy. Press Start to retry.".into())
            };
        }
        let steps = local_steps(&self.start.request, &selection)?;
        let map = PREPARED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or("Incursion map preparation expired.")?;
        self.lease = Some(map.arm(guest)?);
        let epoch = ctx.edit_epoch_guard();
        let ticket = calls::queue_local_game(queue, steps, move |m| {
            if !epoch() {
                return Err("The game changed before Incursion could start.".into());
            }
            recheck(m, selection, generation)
        })?;
        let day_night = GameVariant::from_bytes(&selection)
            .expect("checked selection")
            .ext()
            .day_night;
        LIGHT.store(if day_night { 2 } else { 1 }, Ordering::Release);
        self.start.waited = 0;
        self.ticket = Some(ticket);
        self.phase = Phase::Submitted;
        Ok(())
    }

    fn tick(&mut self, guest: &mut Guest, queue: &calls::Shared, ctx: &mut GameCtx<'_>) -> Action {
        match &mut self.phase {
            Phase::Preparing => {
                return match self.submit(guest, queue, ctx) {
                    Ok(()) => Action::Wait,
                    Err(why) => failed(why, true, false),
                };
            }
            Phase::Submitted => match self.ticket.as_ref().expect("submitted call").outcome() {
                None => return Action::Wait,
                Some(Err(error)) => return failed(error.message, true, false),
                Some(Ok(_)) => self.phase = Phase::Loading,
            },
            Phase::Releasing { rollback, menu } => {
                if let Some(ticket) = menu {
                    let Some(result) = ticket.outcome() else {
                        return Action::Wait;
                    };
                    if let Err(e) = result {
                        logging::warn!(target: "incursion", "Cannot return to menu: {}", e.message);
                    }
                    *menu = None;
                }
                let Some(lease) = &mut self.lease else {
                    return Action::Released;
                };
                if boot::active_mode(guest) != Some(boot::MODE_MAINMENU) {
                    return Action::Wait;
                }
                let released = if *rollback {
                    lease.rollback(guest)
                } else {
                    lease.release(guest)
                };
                return if released.is_ok() {
                    Action::Released
                } else {
                    Action::Wait
                };
            }
            Phase::Playing => {
                if !local_owned(guest) || boot::active_mode(guest) != Some(boot::MODE_MULTIPLAYER) {
                    return Action::Stop {
                        reason: None,
                        rollback: false,
                        return_to_menu: false,
                    };
                }
                return Action::Wait;
            }
            Phase::Loading => {}
        }
        let loading = agent::load_state().is_some();
        let Some((mode, path)) = boot::active_game(guest) else {
            return Action::Wait;
        };
        if !loading {
            self.start.waited += 1;
        }
        if mode == boot::MODE_MAINMENU {
            if self.start.waited >= 300 {
                return failed(
                    "The game could not load Incursion. Press Start to retry.".into(),
                    false,
                    false,
                );
            }
            return Action::Wait;
        }
        if mode != boot::MODE_MULTIPLAYER
            || !boot::is_wanted(Some(&self.start.request), mode, &path)
        {
            return failed(
                "A different game started while Incursion was loading.".into(),
                false,
                false,
            );
        }
        if let Err(why) = self.lease.as_ref().expect("submitted lease").verify(guest) {
            return failed(why, false, true);
        }
        {
            let mut mark = OWNED.lock().unwrap_or_else(|e| e.into_inner());
            if mark.is_none() {
                *mark = Some(Box::new(ctx.edit_epoch_guard()));
            }
        }
        if !loading && editor_bots::local_incursion_team(guest).is_some() {
            return Action::Attach;
        }
        if self.start.waited >= 300 {
            return failed(
                "Incursion could not confirm the local player.".into(),
                false,
                true,
            );
        }
        Action::Wait
    }

    fn stop(
        &mut self,
        queue: &calls::Shared,
        reason: Option<String>,
        rollback: bool,
        return_to_menu: bool,
    ) {
        *OWNED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        LIGHT.store(0, Ordering::Release);
        FINISH.get().expect("installed Director hooks")();
        if let Some(why) = &reason {
            logging::warn!(target: "incursion", "Ending launch: {why}");
        }
        self.error = reason;
        let menu = return_to_menu
            .then(|| {
                calls::submit(
                    queue,
                    calls::Call::QueueGame {
                        steps: game_menu::steps(),
                    },
                )
            })
            .and_then(|result| {
                result
                    .map_err(
                        |why| logging::warn!(target: "incursion", "Cannot return to menu: {why}"),
                    )
                    .ok()
            });
        self.phase = Phase::Releasing { rollback, menu };
    }
}

/// Installed on ordinary desktop play only. Keep the queue ticket alive
/// through dispatch and the lease through the return to an idle menu.
pub fn install_queue(
    agent: &Agent,
    runtime: &Arc<Runtime>,
    queue: calls::Shared,
    mount: IncursionMount,
) {
    if LAUNCH.get().is_none() || !editor_bots::install_local_round_policy() {
        return;
    }
    assert!(MOUNT.set(mount).is_ok());
    let runtime = Arc::downgrade(runtime);
    let mut round = None;
    agent.add_ticker("incursion", move |ctx| {
        if round.is_none() {
            round = PENDING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .map(Round::new);
        }
        let Some(active) = &mut round else { return };
        let Some(rt) = runtime.upgrade() else { return };
        let action = active.tick(&mut rt.memory(), &queue, ctx);
        match action {
            Action::Wait => {}
            Action::Attach => match STARTED.get().expect("installed Director hooks")() {
                Ok(()) => active.phase = Phase::Playing,
                Err(why) => active.stop(&queue, Some(why), false, true),
            },
            Action::Stop {
                reason,
                rollback,
                return_to_menu,
            } => active.stop(&queue, reason, rollback, return_to_menu),
            Action::Released => {
                *LAST.lock().unwrap_or_else(|e| e.into_inner()) = active
                    .error
                    .take()
                    .map(|why| (active.start.selection, Err(why)));
                round = None;
            }
        }
    });
}

#[cfg(all(test, feature = "rules"))]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn ownership_requires_both_the_local_epoch_and_the_loaded_header() {
        let mut m = FakeGuest::new();
        let current: Epoch = Box::new(|| true);
        let expired: Epoch = Box::new(|| false);
        m.put(crate::health::CACHE_MAP_NAME, b"Incursion\0");
        assert!(!owned(&m, None));
        assert!(owned(&m, Some(&current)));
        assert!(!owned(&m, Some(&expired)));
        m.put(crate::health::CACHE_MAP_NAME, b"coagulation\0");
        assert!(!owned(&m, Some(&current)));
    }

    #[test]
    fn local_queue_writes_the_full_incursion_record_and_rejects_replay_or_drift() {
        let ir = ::rules::compile(::rules::builtin::INCURSION).unwrap();
        let bundle = variants::portable::from_script(&ir, None, &[]).unwrap();
        let mut request = boot::Request {
            name: "coagulation".into(),
            scenario: r"scenarios\multi\halo\coagulation\coagulation".into(),
            campaign: u32::MAX,
            map: 90,
            difficulty: boot::Difficulty::Normal,
            kind: boot::Kind::Multiplayer,
            options: None,
            variant: None,
        };
        let mut choice = bundle.variant().unwrap();
        choice.set_name("My expedition").unwrap();
        assert!(local_steps(&request, choice.bytes()).is_err());
        request.set_variant(&bundle.canonical()).unwrap();
        let steps = local_steps(&request, choice.bytes()).unwrap();
        let record = request.variant.as_ref().unwrap().record_bytes();
        assert!(steps.iter().any(|s| matches!(s,
            calls::GameStep::Write { offset, bytes } if *offset == boot::OPT_VARIANT && bytes.as_slice() == record
        )));
        assert!(steps.iter().any(|s| matches!(s,
            calls::GameStep::Write { offset, bytes } if *offset == boot::OPT_SESSION && bytes.as_slice() == [1]
        )));
        let mut ext = choice.ext();
        ext.script.options ^= 1;
        choice.set_ext(&ext).unwrap();
        assert!(local_steps(&request, choice.bytes()).is_err());
        request.options = Some(vec![]);
        assert!(local_steps(&request, bundle.variant().unwrap().bytes()).is_err());
        request.options = None;
        request.scenario = "ascension".into();
        assert!(local_steps(&request, bundle.variant().unwrap().bytes()).is_err());
    }
}
