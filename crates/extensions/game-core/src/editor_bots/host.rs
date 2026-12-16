//! Studio's own game with bots (`h2 play --editor --bots N`): the level is
//! hosted as a System Link lobby on loopback XNet, as `h2 sim`'s host
//! opens one (`crate::sim_glue::hosted`), so the bots can join it as
//! phantom peers. A level boot's game is local (session protocol 0, no
//! peers), and no phantom joins one (docs/live/bots/bots.md, "1. Decision").
//!
//! The boot reserves the loopback port block (`sim_glue::hosted::Network`)
//! and hands the level here instead of to `level_boot`. Each menu tick
//! this follows the System Link browser's Create Game path
//! (`host_lobby::retail::Machine`): create the squad, set the level's map
//! and variant (the `--game-variant` record, else retail's Slayer), let the
//! bots [`super::request`] seated join the pregame lobby, then start.
//!
//! The lobby is seated (`host_lobby::retail::Machine::seated`): before
//! Create, controller 0 signs in a profile ([`super::profile`]), so the
//! session adds it as this machine's player beside the phantoms, and the
//! round starts with one local player and the bots. Studio's Player camera
//! and its input drive that player.

use std::sync::{Arc, Mutex};

use guest_layout::entry::{Cx, EntryError, GuestCall, Ret};
use guest_layout::memory::GuestMemory;
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy, points};

use super::profile;
use crate::coop_probe;
use crate::host_lobby::{PlayerlessLobby, SimStart, SquadId};
use crate::level_boot;
use crate::sim_glue::hosted::{Facts, Step, open_step, start_gate};

/// The feature's name (`features.editor-bots`).
pub const FEATURE: &str = "editor-bots";

struct State {
    step: Step,
    in_tick: bool,
    lobby: Option<PlayerlessLobby>,
    owned_squad: Option<SquadId>,
    waiting: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        State {
            step: Step::Create,
            in_tick: false,
            lobby: Some(PlayerlessLobby::seated()),
            owned_squad: None,
            waiting: None,
        }
    }
}

impl State {
    fn update(&mut self, step: Step, why: Option<String>) {
        if step != self.step {
            logging::info!(target: "editor_bots", "System Link host {:?} -> {step:?}", self.step);
        }
        if self.waiting != why || self.step != step {
            if let Some(w) = &why {
                logging::info!(target: "editor_bots", "System Link host at {step:?}: {w}");
            }
        }
        self.step = step;
        self.waiting = why;
    }
}

/// The editor game's System Link host over `level`.
pub struct EditorHost {
    level: Arc<level_boot::Request>,
    state: Arc<Mutex<State>>,
}

impl EditorHost {
    /// The host for `level`, a multiplayer level with a retail lobby map
    /// id; a campaign level or a map the lobby cannot name is refused.
    pub fn new(level: level_boot::Request) -> anyhow::Result<EditorHost> {
        anyhow::ensure!(
            level.kind == level_boot::Kind::Multiplayer,
            "editor bots: {} is a campaign level; bots play multiplayer maps",
            level.name
        );
        anyhow::ensure!(
            level.map != u32::MAX,
            "editor bots: no retail lobby map id for {}",
            level.name
        );
        Ok(EditorHost {
            level: Arc::new(level),
            state: Arc::default(),
        })
    }
}

/// Incursion starts with one human alone. Its defenders join in play.
fn seats() -> usize {
    let minimum = usize::from(!super::requested().is_some_and(|r| r.count == 0));
    bots::phantom::list().len().max(minimum)
}

/// A patrol leaving, including the last defender dying, must not award a
/// forfeit to the driver. Only the boot's own private team game qualifies.
pub(super) fn patrol_round(m: &dyn GuestMemory, owner: Option<SquadId>) -> bool {
    use bots::phantom::session;
    use crate::variant_ext::{SESSION_NETWORK_CLASS, SYSTEM_LINK};

    let Ok(s) = session::host_session(m) else { return false };
    owner.is_some_and(|id| id.hosted_here(m))
        && m.u32(bots::lobby::SESSION) == Ok(s)
        && m.u32(s + SESSION_NETWORK_CLASS) == Ok(SYSTEM_LINK)
        && session::team_game(m, s) == Ok(true)
        && session::solo_host(m, s) == Ok(true)
        && crate::health::read_map_name(m, &mut [0; 32])
            .is_ok_and(|name| name.eq_ignore_ascii_case("incursion"))
}

/// The lobby's players at the start: controller 0's and one per bot.
pub fn players(seats: usize) -> usize {
    seats + 1
}

/// Where controller 0's sign-in keeps its scratch in the feature's buffer
/// (the variant record is at the start).
const PROFILE_SCRATCH: u32 = 0x800;

impl Feature for EditorHost {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Studio's own game with bots: a loopback System Link host")
            .doc("docs/apps/studio/game-view.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.calls_guest_slice(crate::sim_glue::hosted::GUEST_CALLS);
        b.calls_guest_slice(crate::host_lobby::retail::GUEST_CALLS);
        b.calls_guest_slice(profile::GUEST_CALLS);
        if super::requested().is_some_and(|r| r.count == 0) {
            b.game().on_start("Incursion private lobby handoff", |o| {
                if level_boot::active_mode(&*o.guest()) == Some(level_boot::MODE_MULTIPLAYER) {
                    crate::incursion_menu::private_loaded();
                }
            });
        }
        let buffer = b.guest_alloc(0x1000, runtime::guest::Permissions::RW)?;
        let live = self.state.clone();
        b.snapshot(SnapshotPolicy::forbid_while(move || {
            let s = live.lock().unwrap_or_else(|e| e.into_inner());
            (s.step != Step::Loading || s.in_tick)
                .then(|| "the editor game's System Link lobby is opening".into())
        }));
        let guard = self.state.clone();
        crate::host_lobby::seated_hooks(b, move || {
            guard.lock().unwrap_or_else(|e| e.into_inner()).owned_squad
        });
        let (stage, level) = (self.state.clone(), self.level.clone());
        b.tick()
            .before("editor bots: System Link host", move |c| {
                let g = c.ctx.runtime().memory();
                let mut state = stage.lock().unwrap_or_else(|e| e.into_inner());
                let step = state.step;
                if state.in_tick || step == Step::Loading {
                    return Ok(hooks::TickFlow::Continue);
                }
                let map = level.map;
                let facts = Facts::read(&*g);
                if let Some(why) = facts.wait() {
                    state.update(step, Some(why.into()));
                    return Ok(hooks::TickFlow::Continue);
                }
                let current = state.owned_squad.and_then(|id| id.is_current(&*g));
                if facts.lost_after(step, current) {
                    state.lobby = Some(PlayerlessLobby::seated());
                    state.owned_squad = None;
                    state.update(Step::Create, Some("the hosted squad retired or was replaced".into()));
                    return Ok(hooks::TickFlow::Continue);
                }
                if state.owned_squad.is_some() && current.is_none() {
                    state.update(step, Some("the owned squad is unreadable".into()));
                    return Ok(hooks::TickFlow::Continue);
                }
                let seats = seats();
                if step == Step::Start {
                    let session = coop_probe::read_session(&*g);
                    let why =
                        start_gate(session.as_ref(), facts.session_type, map, players(seats), seats + 1);
                    if why.is_some() {
                        state.update(step, why);
                        return Ok(hooks::TickFlow::Continue);
                    }
                }
                drop(g);
                let mut lobby = state.lobby.take().expect("lobby present outside its tick");
                state.in_tick = true;
                drop(state);
                let (stage, level) = (stage.clone(), level.clone());
                c.answer_async(move |cx| {
                    Box::pin(async move {
                        let result = advance(&cx, &level, step, seats, buffer, &mut lobby).await;
                        {
                            let mut state = stage.lock().unwrap_or_else(|e| e.into_inner());
                            state.owned_squad = lobby.owned_squad();
                            state.lobby = Some(lobby);
                            match result {
                                Ok((next, why)) => state.update(next, why),
                                Err(e) => {
                                    state.update(step, Some(e.to_string()));
                                    state.in_tick = false;
                                    return Err(e);
                                }
                            }
                        }
                        // Publish before retail runs: the load can stop menu
                        // ticks. The guard lets the re-entered tick run once.
                        let r = cx.call(GuestCall::new(points::GAME_TICK.base)).await;
                        stage.lock().unwrap_or_else(|e| e.into_inner()).in_tick = false;
                        Ok(Ret::new(r?.eax, 0))
                    })
                })
            })
            .last()
            // Forge parks its body's biped before the tick too, and last:
            // it runs outside this one. The editor's game registers both
            // (`--editor --bots N`), and two `before` hooks with no order
            // between them refuse the plan.
            .after_feature(crate::feature_ids::FORGE);
        Ok(())
    }
}

/// One step of the host on a menu tick. At Create, controller 0 signs a
/// profile in first, on a tick of its own; Create follows on the next.
/// `seats` is the bots'.
pub async fn advance(
    cx: &Cx,
    level: &level_boot::Request,
    step: Step,
    seats: usize,
    buffer: u32,
    lobby: &mut PlayerlessLobby,
) -> Result<(Step, Option<String>), EntryError> {
    if step == Step::Create && !cx.read(|m| bots::guest::signed_in(m, profile::PORT))? {
        let who = profile::sign_in(cx, buffer + PROFILE_SCRATCH).await?;
        logging::info!(
            target: "editor_bots", "controller 0 signed in as {:?} ({:?})",
            who.name, who.source
        );
        return Ok((step, Some(format!("controller 0 signed in as {:?}; Create next", who.name))));
    }
    match step {
        Step::Create | Step::SquadCreated | Step::SessionStarted => {
            let variant = level.variant.as_ref().map(level_boot::BootVariant::record_bytes);
            let open = lobby
                .advance_editor_open(cx, level.map, variant, buffer)
                .await
                .map_err(|e| EntryError::IsolatedCall(e.to_string()))?;
            Ok(open_step(step, open))
        }
        Step::Start => {
            let started = lobby
                .start_sim(cx, players(seats))
                .await
                .map_err(|e| EntryError::IsolatedCall(e.to_string()))?;
            Ok(match started {
                SimStart::Started => (Step::Loading, None),
                SimStart::Wait(why) => (step, Some(why)),
            })
        }
        Step::Loading => Ok((step, None)),
    }
}

/// Installs Studio's own game with bots: `level` is hosted as a loopback
/// System Link lobby ([`EditorHost`]) with controller 0's profile in it,
/// and `request`'s bots are seated in it as phantom peers. The level's variant script, if any, goes to the
/// run's script store, as the level boot's does.
pub fn install(
    features: &mut hooks::Registry,
    mut level: level_boot::Request,
    request: super::Request,
) -> anyhow::Result<()> {
    if let Some(blob) = level.variant.as_mut().and_then(|v| v.script.take()) {
        crate::game_variants::store()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add_script(blob)
            .map_err(anyhow::Error::msg)?;
    }
    let host = EditorHost::new(level)?;
    anyhow::ensure!(
        features.add(&host).map_err(anyhow::Error::msg)?,
        "editor bots: the {FEATURE} feature is off"
    );
    // The host plays: the phantoms take their configurations from its
    // session, as a person's System Link lobby gives them.
    bots::phantom::global().set_playerless_host(false);
    if request.count == 0 {
        let state = Arc::downgrade(&host.state);
        anyhow::ensure!(
            engine::game_shared::update::keep_round_open_when(move |m| {
                let Some(state) = state.upgrade() else { return false };
                let owner = state.lock().unwrap_or_else(|e| e.into_inner()).owned_squad;
                patrol_round(m, owner)
            }),
            "editor bots: a last-player policy is already installed"
        );
        logging::info!(target: "editor_bots", "Incursion starts on loopback, defenders join in play");
        return Ok(());
    }
    let seated = super::global()
        .add(request.count, request.difficulty, None)
        .map_err(|e| anyhow::anyhow!("editor bots: {e}"))?;
    let names: Vec<&str> = seated.iter().map(|s| s.name.as_str()).collect();
    logging::info!(
        target: "editor_bots", "{} {} bots ({}) join the System Link lobby as phantom peers",
        seated.len(),
        request.difficulty.name(),
        names.join(", ")
    );
    Ok(())
}
