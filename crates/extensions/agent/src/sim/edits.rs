//! Host writes for the paired editor. Read options at dispatch, and resolve
//! objects and scenario bytes inside the guest-call hook where they are used.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use super::calls::{Arg, GameStep, RespawnTarget};
use super::*;
use agent_proto::sim::REFUSED;

/// Check the active DVD slot and start a worker to open and validate the play copy.
pub type MapRebind = Box<
    dyn Fn(&str, &str, &Path, Arc<AtomicBool>) -> Result<Receiver<Result<PreparedMapReload, String>>, String>
        + Send,
>;

/// `sandbox.apply`'s host part (docs/extensions/agent/agent-api-sandbox.md,
/// "Sandbox reload"): given the running cache's name and the active
/// scenario path, it answers at once with the sandbox id in force, and on
/// the receiver, once a worker has built the level's image for that
/// sandbox, the binding whose reservation retires the level's cache slot
/// (so the reload opens the level again through the VFS), or why the
/// sandbox cannot build it. An `Err` refuses before anything starts.
pub type LevelRefresh = Box<
    dyn Fn(&str, &str, Arc<AtomicBool>) -> Result<(String, Receiver<Result<PreparedMapReload, String>>), String>
        + Send,
>;

/// What `sandbox.apply` says other people in the game would be left with.
const SANDBOX_PEOPLE: &str = "would leave them on the old sandbox's map";

/// The deferred RPC owns the cancellation signal for the worker and the VFS.
#[derive(Default)]
struct PreparationGuard(Arc<AtomicBool>);

impl Drop for PreparationGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// A map reload under way ([`Sim::start_reload`]): the held transition,
/// the play copy's preparation while it runs, and the answer so far.
/// Dropping it withdraws the reload and revokes a running preparation.
pub(super) struct Reloading {
    pending: calls::PendingCall,
    preparing: Option<(Receiver<Result<PreparedMapReload, String>>, Vec<u8>)>,
    _guard: PreparationGuard,
    result: wire::MapReloadResult,
}

impl Reloading {
    /// The reload's answer once the game has taken it; none while the copy
    /// is prepared or the transition waits for its tick.
    fn poll(&mut self) -> Option<Result<wire::MapReloadResult, RpcError>> {
        if let Some((worker, _)) = &self.preparing {
            let binding = match worker.try_recv() {
                Ok(Ok(binding)) => binding,
                Ok(Err(why)) => return Some(Err(refused(why))),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    return Some(Err(refused("the map preparation worker stopped")));
                }
            };
            // A file reload answers the play copy's checksum; a sandbox
            // reload has no copy.
            if self.result.file.is_some() {
                self.result.checksum = Some(binding.checksum);
            }
            let (_, options) = self.preparing.take().expect("preparing reload");
            self.pending.schedule_reload(options, Some(binding));
        }
        self.pending
            .outcome()
            .map(|out| out.map(|_| self.result.clone()))
    }
}

/// A reload a game-side caller asked for ([`MapReloader::reload`]).
pub struct MapReload {
    state: State,
    /// The queue of a game with no agent ([`reload_onto`]): nothing there
    /// sees the map start, so the reload is over once the game has it.
    alone: Option<calls::Shared>,
}

enum State {
    Asked(Arc<Mutex<Option<Result<Reloading, String>>>>),
    Begun(Reloading),
}

/// A reload asked for and not begun; its caller holds the other end.
pub(super) struct Asked {
    file: String,
    begun: std::sync::Weak<Mutex<Option<Result<Reloading, String>>>>,
}

impl MapReload {
    /// The play copy's header checksum once the game has queued the
    /// reload onto it, or why it did not; none while it is under way.
    pub fn poll(&mut self) -> Option<Result<u32, String>> {
        if let State::Asked(begun) = &self.state {
            let begun = begun.lock().unwrap_or_else(|e| e.into_inner()).take()?;
            match begun {
                Ok(reloading) => self.state = State::Begun(reloading),
                Err(why) => return Some(Err(why)),
            }
        }
        let State::Begun(reloading) = &mut self.state else {
            return None;
        };
        let out = reloading.poll()?;
        if let Some(queue) = self.alone.take() {
            calls::lock(&queue).forget_transition();
        }
        Some(
            out.map(|result| result.checksum.unwrap_or_default())
                .map_err(|e| e.message)
        )
    }
}

/// `map.reload {file}` for a caller on the game thread (Forge's **Rebuild
/// map**; docs/extensions/forge/forge-design.md): the same reload
/// ([`Sim::start_reload`]), begun once the caller's tick is over.
#[derive(Clone)]
pub struct MapReloader {
    sim: SimHandle,
}

impl MapReloader {
    /// Reload the running map onto the play copy at `file`, which must be
    /// named for the running cache, as `map.reload`'s. The caller's tick
    /// holds the guest's memory, which adopting the game and preparing the
    /// copy take: the reload begins in [`SimHandle::start_asked`].
    pub fn reload(&self, file: &Path) -> Result<MapReload, String> {
        let file = file.to_str().ok_or("the play copy's path is not UTF-8")?.to_owned();
        let begun = Arc::default();
        self.sim.lock().asked.push(Asked { file, begun: Arc::downgrade(&begun) });
        Ok(MapReload { state: State::Asked(begun), alone: None })
    }
}

/// The map, the session and the options block a reload is asked over.
fn running(
    probe: &SharedProbe,
    m: &dyn GuestMemory,
) -> Result<(EditIdentity, SessionView, Vec<u8>), String> {
    let session = read_session(probe, m);
    session.kind.writes().map_err(str::to_owned)?;
    let identity = EditIdentity::read(m).map_err(|e| e.message)?;
    Ok((identity, session, active_options(m).map_err(|e| e.message)?))
}

/// The check at the execution boundary of a reload a game-side caller asked
/// for: the map, the simulation and the session are the ones it asked over.
fn unchanged(
    identity: EditIdentity,
    session: SessionView,
    probe: impl Fn(&dyn GuestMemory) -> SessionView + Send + 'static,
) -> calls::EditCheck {
    Box::new(move |m| {
        if EditIdentity::read(m)? != identity {
            return Err(refused("the active map or session changed before the reload"));
        }
        let current = probe(m);
        if current.kind != session.kind
            || current.host != session.host
            || current.protocol != session.protocol
            || current.peers != session.peers
        {
            return Err(refused("the session or its peer count changed before the reload"));
        }
        Ok(())
    })
}

/// [`MapReloader::reload`] for a host with no agent, onto a map it has ready:
/// `binding` is given the running cache's name and answers the map's header
/// checksum and how it takes the place of the running one's file. `q` is the
/// queue of the game's guest calls and `probe` reads the session.
pub fn reload_onto(
    q: &calls::Shared,
    m: &dyn GuestMemory,
    probe: impl Fn(&dyn GuestMemory) -> SessionView + Send + 'static,
    binding: impl FnOnce(&str) -> Result<PreparedMapReload, String>,
) -> Result<MapReload, String> {
    let session = probe(m).settle();
    session.kind.writes().map_err(str::to_owned)?;
    let identity = EditIdentity::read(m).map_err(|e| e.message)?;
    let len = identity.name.iter().position(|&b| b == 0).unwrap_or(identity.name.len());
    let map = String::from_utf8_lossy(&identity.name[..len]).into_owned();
    if map.is_empty() {
        return Err("the running map has no name".into());
    }
    let options = active_options(m).map_err(|e| e.message)?;
    let check = unchanged(identity, session, move |m| probe(m).settle());
    let mut pending = calls::hold_reload(q, check).map_err(|e| e.message)?;
    let binding = binding(&map)?;
    let result = wire::MapReloadResult {
        queued: true,
        map,
        activation: pending.activation(),
        file: None,
        checksum: Some(binding.checksum),
        sandbox: None,
    };
    pending.schedule_reload(options, Some(binding));
    let reloading = Reloading { pending, preparing: None, _guard: PreparationGuard::default(), result };
    Ok(MapReload { state: State::Begun(reloading), alone: Some(q.clone()) })
}

/// A validated file and the host operation that retires its old cache entry.
pub struct PreparedMapReload {
    pub(super) checksum: u32,
    reserve: Box<dyn FnOnce() -> Result<ReservedMapReload, String> + Send>,
}

impl std::fmt::Debug for PreparedMapReload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedMapReload")
            .field("checksum", &self.checksum)
            .finish_non_exhaustive()
    }
}

impl PreparedMapReload {
    pub fn new(
        checksum: u32,
        reserve: impl FnOnce() -> Result<ReservedMapReload, String> + Send + 'static,
    ) -> Self {
        Self {
            checksum,
            reserve: Box::new(reserve),
        }
    }

    pub(super) fn reserve(self) -> Result<ReservedMapReload, String> {
        (self.reserve)()
    }
}

/// The DVD source is reserved and the old resident paths have been retired.
/// Publishing cannot fail. Cancellation restores the paths before releasing
/// the reservation, and can be retried if guest memory is unavailable.
pub struct ReservedMapReload {
    pub(super) publish: Box<dyn FnOnce() + Send>,
    pub(super) restore: Box<dyn FnMut() -> Result<(), String> + Send>,
    pub(super) retirement_error: Option<String>,
}

impl ReservedMapReload {
    pub fn new(
        publish: impl FnOnce() + Send + 'static,
        restore: impl FnMut() -> Result<(), String> + Send + 'static,
    ) -> Self {
        Self {
            publish: Box::new(publish),
            restore: Box::new(restore),
            retirement_error: None,
        }
    }

    /// A partial retirement still returns its journal so cancellation can
    /// repair the keys that were written.
    pub fn with_retirement(mut self, result: Result<(), String>) -> Self {
        self.retirement_error = result.err();
        self
    }
}

impl SimHandle {
    /// An authorized editor write adopts the game on the game thread. Passive
    /// discovery and editor presentation leave the boot dispatch alone.
    pub fn on_first_edit(
        &self,
        agent: &Agent,
        install: impl Fn(&Agent) -> Result<(), String> + Send + 'static,
    ) {
        let agent = agent.weak_handle();
        let Some(queue) = self.calls() else { return };
        self.lock().adopt_editor = Some(Box::new(move || {
            let agent = agent().ok_or("the game agent has shut down")?;
            install(&agent)?;
            agent.editor_adopted(queue.clone());
            Ok(())
        }));
    }

    /// Begin the reloads asked for inside a tick. The host calls it between
    /// slices, with no lock of the guest held.
    pub fn start_asked(&self, agent: &Agent, game: &mut dyn crate::Reader) {
        let input = agent.edit_input();
        let mut sim = self.lock();
        for asked in std::mem::take(&mut sim.asked) {
            let Some(begun) = asked.begun.upgrade() else { continue };
            let reloading = sim.start_asked(asked.file, &input, game);
            *begun.lock().unwrap_or_else(|e| e.into_inner()) = Some(reloading);
        }
    }

    /// Where this host can bind an editor play copy on the next map load.
    pub fn set_map_rebind(&self, prepare: MapRebind) {
        self.lock().map_rebind = Some(prepare);
    }

    /// The map reload for a caller on the game thread ([`MapReloader`]).
    /// It holds no strong reference to the agent.
    pub fn map_reloader(&self) -> MapReloader {
        MapReloader {
            sim: self.clone(),
        }
    }

    /// This host serves store levels: offer `sandbox.apply`, with
    /// `refresh` building the level for the sandbox in force and retiring
    /// its cache slot ([`LevelRefresh`]).
    pub fn set_level_refresh(&self, agent: &Agent, refresh: LevelRefresh) {
        self.lock().level_refresh = Some(refresh);
        let sim = self.clone();
        let input = agent.edit_input();
        agent.add_game_method(method::SANDBOX_APPLY, Access::Act, move |v, ctx| {
            sim.lock().apply_sandbox(v, ctx, &input)
        });
    }

    /// A film or input replay can explain why this host cannot reload.
    pub fn install_reload_refusal(&self, agent: &Agent, reason: &'static str) {
        if self.calls().is_none() {
            return;
        }
        for name in [method::MAP_RELOAD, method::SANDBOX_APPLY] {
            agent.add_game_method(name, Access::Act, move |_, _| Err(refused(reason)));
        }
    }

    /// The host installs these only with both tick features and outside playback.
    pub fn install_world_edits(&self, agent: &Agent) {
        for &name in method::EDITS {
            let sim = self.clone();
            let input = agent.edit_input();
            agent.add_game_method(name, Access::Act, move |v, ctx| {
                sim.lock().edit(name, v, ctx, &input)
            });
        }
    }
}

pub(super) fn refused(why: impl Into<String>) -> RpcError {
    let why = why.into();
    let mut err = RpcError::new(REFUSED, why.clone());
    err.data = Some(json!({ "why": why }));
    err
}

pub(super) fn object_id(s: &str) -> Result<ObjectId, RpcError> {
    ObjectId::parse(s)
        .filter(|id| id.kind != Kind::Player)
        .ok_or_else(|| invalid("id must be <kind>.<8 hex digits> from world.object"))
}

pub(super) fn valid_axes(forward: [f32; 3], up: [f32; 3]) -> bool {
    let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    (dot(forward, forward) - 1.0).abs() < 0.001
        && (dot(up, up) - 1.0).abs() < 0.001
        && dot(forward, up).abs() < 0.001
}

/// The loaded scenario and the simulation and squad that own its objects.
/// The cache name/checksum are the same fields the public map stamp reads.
#[derive(PartialEq)]
struct EditIdentity {
    name: [u8; 32],
    active_name: String,
    checksum: u32,
    scenario: u32,
    simulation: u32,
    squad: u32,
}

impl EditIdentity {
    fn read(m: &dyn GuestMemory) -> Result<Self, RpcError> {
        use guest_layout::{game::cache_checksum, global};
        let fault = |e: guest_layout::MemFault| {
            refused(format!("cannot identify the active map and session at {:#x}", e.addr))
        };
        let mut name = [0; 32];
        m.read(global::CACHE_MAP_NAME.base, &mut name).map_err(fault)?;
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let active_name = live_telemetry::qualified_map_name(m, String::from_utf8_lossy(&name[..end]).into_owned());
        let scenario = global::SCENARIO.pointer(m).map_err(fault)?
            .ok_or_else(|| refused("no loaded scenario"))?;
        Ok(Self {
            name,
            active_name,
            checksum: cache_checksum(m).map_err(fault)?,
            scenario,
            simulation: m.u32(global::SIM_GLOBALS.base).map_err(fault)?,
            squad: m.u32(global::SQUAD_SESSION.base).map_err(fault)?,
        })
    }
}

impl Sim {
    /// The session must take host writes, and the map, the simulation and
    /// the session must be the same when the reload runs.
    fn start_asked(
        &mut self,
        file: String,
        input: &Mutex<crate::Input>,
        game: &mut dyn crate::Reader,
    ) -> Result<Reloading, String> {
        let q = self.calls().map_err(|e| e.message)?;
        let mut read = Err("the running game cannot be read".to_owned());
        game.with_guest(&mut |m| read = running(&self.probe, m));
        let (identity, session, options) = read?;
        let len = identity.name.iter().position(|&b| b == 0).unwrap_or(identity.name.len());
        let name = String::from_utf8_lossy(&identity.name[..len]).into_owned();
        if name.is_empty() {
            return Err("the running map has no name".into());
        }
        let probe = Arc::clone(&self.probe);
        let check = unchanged(identity, session, move |m| read_session(&probe, m));
        self.start_reload(name, options, Some(file), q, check, input).map_err(|e| e.message)
    }

    fn adopt_editor(&mut self) -> Result<(), RpcError> {
        if let Some(install) = &self.adopt_editor {
            install().map_err(refused)?;
            self.adopt_editor = None;
        }
        Ok(())
    }

    pub(super) fn edit_check(
        &self,
        session: SessionView,
        params: &Value,
        ctx: &mut GameCtx<'_>,
    ) -> Result<calls::EditCheck, RpcError> {
        crate::hot::permit(session.clone(), params, ctx.epoch)?;
        let identity = ctx.with_guest(|m| EditIdentity::read(m))?;
        if !ctx.at.map.as_ref().is_some_and(|name| name.eq_ignore_ascii_case(&identity.active_name)) {
            return Err(refused("the active map changed before the edit"));
        }
        let lifetime = ctx.edit_lifetime();
        let epoch = ctx.epoch;
        let (live, live_edit) = (ctx.live_session, ctx.live_edit);
        let probe = Arc::clone(&self.probe);
        let params = params.clone();
        Ok(Box::new(move |m| {
            let current_epoch = lifetime.load(std::sync::atomic::Ordering::Acquire);
            crate::hot::check_epoch(&params, current_epoch)?;
            if current_epoch != epoch || EditIdentity::read(m)? != identity {
                return Err(refused("the active map or session changed before the edit"));
            }
            if let Some(why) = crate::exec::live_edit_refusal(live, live_edit, m) {
                return Err(refused(why));
            }
            let current = read_session(&probe, m);
            if current.kind != session.kind
                || current.host != session.host
                || current.protocol != session.protocol
                || current.peers != session.peers
            {
                return Err(refused("the session or its peer count changed before the edit"));
            }
            crate::hot::permit(current, &params, current_epoch)
        }))
    }

    fn edit(&mut self, name: &str, v: Value, ctx: &mut GameCtx<'_>, input: &Mutex<crate::Input>) -> R {
        let (live, live_edit) = (ctx.live_session, ctx.live_edit);
        if let Some(why) = ctx.read_guest(|m| crate::exec::live_edit_refusal(live, live_edit, m))? {
            return Err(refused(why));
        }
        let session = self.host_write(ctx)?;
        let check = self.edit_check(session.clone(), &v, ctx)?;
        let q = self.calls()?;
        if name == method::MAP_RELOAD {
            return self.reload_map(params(v)?, ctx, q, check, input);
        }
        let call = match name {
            method::OBJECT_SET => {
                let p: wire::ObjectSetParams = params(v)?;
                if p.pos.is_none() && p.forward.is_none() && p.up.is_none() {
                    return Err(invalid("give pos, forward or up"));
                }
                if p.pos.is_some_and(|p| !p.iter().all(|c| c.abs() < 1e6)) {
                    return Err(invalid("pos: three finite world coordinates"));
                }
                Call::ObjectSet {
                    id: object_id(&p.id)?,
                    pos: p.pos,
                    forward: p.forward,
                    up: p.up,
                }
            }
            method::OBJECT_DELETE => {
                let p: wire::ObjectDeleteParams = params(v)?;
                Call::ObjectDelete { id: object_id(&p.id)? }
            }
            method::OBJECT_RESPAWN => {
                let p: wire::ObjectRespawnParams = params(v)?;
                match (p.id, p.placement, p.definition) {
                    (Some(id), None, None) => Call::ObjectRespawn {
                        target: RespawnTarget::Object(object_id(&id)?),
                    },
                    (None, Some(place), None) => Call::ObjectRespawn {
                        target: RespawnTarget::Placement(place),
                    },
                    (None, None, Some(definition)) => Call::ObjectRespawnDefinition {
                        definition: u32::from_str_radix(
                            definition.trim_start_matches("0x"),
                            16,
                        )
                        .map_err(|_| invalid("definition: a tag datum handle in hex"))?,
                    },
                    _ => {
                        return Err(invalid("give exactly one of id, placement or definition"));
                    }
                }
            }
            method::PLACEMENT_EDIT => {
                let plan = calls::PlacementPlan::new(params(v)?)?;
                if plan.changes_count() {
                    self.refuse_count_change(&session)?;
                }
                Call::PlacementEdit { plan: Box::new(plan) }
            }
            method::PLACEMENT_FILL => Call::PlacementFill,
            _ => unreachable!("only the registered edit methods"),
        };
        self.adopt_editor()?;
        let pending = calls::queue_edit(&q, call, check)?;
        ctx.defer(CALL_TICKS, Box::new(move |_| pending.outcome()));
        Ok(Value::Null)
    }

    /// A placement count that changes while other people are in the game: a
    /// client checks the placement index in a network object creation against
    /// its own count (docs/tools/scenario-edit/scenario-editor.md section 6), so the machines
    /// would disagree. Bots are not other people: each is a phantom peer
    /// (docs/live/bots/bots.md section 5), a seat on the host, which the host's
    /// own simulation serves. The peers that are people are the session's
    /// peers less the host and the phantoms that have joined. A matchmade or
    /// Live game never reaches here: `edit` refuses an external Live session
    /// first.
    fn refuse_count_change(&self, session: &SessionView) -> Result<(), RpcError> {
        self.refuse_people(
            session,
            "a placement count change",
            "would disagree with their copy of the map",
        )
    }

    /// Refuses `what` (which `consequence` follows) on a multiplayer host
    /// with other people in the game, as [`Sim::refuse_count_change`] says.
    fn refuse_people(&self, session: &SessionView, what: &str, consequence: &str) -> Result<(), RpcError> {
        if session.kind != SessionKind::MpHost {
            return Ok(());
        }
        let peers = session
            .peers
            .ok_or_else(|| refused("the multiplayer peer count is unknown"))?;
        let phantoms = self.bots.joined_phantoms();
        let others = peers.saturating_sub(1);
        // More phantoms than other machines: the counts were read at different
        // moments, and a person could be hiding in the difference.
        let people = if phantoms > others { others.max(1) } else { others - phantoms };
        if people == 0 {
            return Ok(());
        }
        let why = if phantoms > others {
            format!(
                "the session counts {peers} machines but {phantoms} bots have joined; {what} \
                 waits for the counts to agree"
            )
        } else {
            format!(
                "{people} other {} in the game: {what} {consequence} (bots do not count)",
                if people == 1 { "person is" } else { "people are" }
            )
        };
        let mut e = RpcError::new(REFUSED, why.clone());
        e.data = Some(json!({ "why": why, "people": people, "peers": peers, "phantoms": phantoms }));
        Err(e)
    }

    fn reload_map(
        &mut self,
        p: wire::MapReloadParams,
        ctx: &mut GameCtx<'_>,
        q: calls::Shared,
        check: calls::EditCheck,
        input: &Mutex<crate::Input>,
    ) -> R {
        let name = ctx
            .at
            .map
            .clone()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| refused("the running map has no name"))?;
        let options = ctx.with_guest(|m| active_options(m))?;
        let mut reloading = self.start_reload(name, options, p.file, q, check, input)?;
        let file = reloading.preparing.is_some();
        let poll: crate::exec::Later =
            Box::new(move |_| reloading.poll().map(|out| out.map(|result| json!(result))));
        if file {
            ctx.defer_file(poll);
        } else {
            ctx.defer(CALL_TICKS, poll);
        }
        Ok(Value::Null)
    }

    /// `sandbox.apply`: the running level again, in the sandbox the settings
    /// put in force. The host builds the level's image on a worker first
    /// ([`LevelRefresh`]); a sandbox that cannot build it refuses with the
    /// store's reason and the game goes on as it was. Once built, the
    /// transition is the one `map.reload {}` queues (retail's options
    /// queue over the active options: the same map, mode, variant,
    /// difficulty and players), with the level's cache slot retired at the
    /// tick boundary so the game copies the level afresh from the VFS.
    fn apply_sandbox(&mut self, v: Value, ctx: &mut GameCtx<'_>, input: &Mutex<crate::Input>) -> R {
        let wire::SandboxApplyParams {} = params(v)?;
        let (live, live_edit) = (ctx.live_session, ctx.live_edit);
        if let Some(why) = ctx.read_guest(|m| crate::exec::live_edit_refusal(live, live_edit, m))? {
            return Err(refused(why));
        }
        if self.level_refresh.is_none() {
            return Err(refused("this game serves no store levels; the sandbox applies at the level's next load"));
        }
        let session = self.host_write(ctx)?;
        self.refuse_people(&session, "a sandbox reload", SANDBOX_PEOPLE)?;
        // Only bots are on the other machines (refused above otherwise), so
        // the peer count is confirmed for the caller.
        let confirmed = json!({ "confirm_peers": session.peers });
        let check = self.edit_check(session, &confirmed, ctx)?;
        let q = self.calls()?;
        let name = ctx
            .at
            .map
            .clone()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| refused("the running map has no name"))?;
        let options = ctx.with_guest(|m| active_options(m))?;
        let mut reloading = self.start_sandbox_reload(name, options, q, check, input)?;
        let poll: crate::exec::Later =
            Box::new(move |_| reloading.poll().map(|out| out.map(|result| json!(result))));
        // The build runs in wall time, as a play copy's preparation does.
        ctx.defer_file(poll);
        Ok(Value::Null)
    }

    /// Hold the game transition and start the level's build for the
    /// sandbox in force; the transition is scheduled once it is built
    /// ([`Reloading::poll`]).
    fn start_sandbox_reload(
        &mut self,
        name: String,
        options: Vec<u8>,
        q: calls::Shared,
        check: calls::EditCheck,
        input: &Mutex<crate::Input>,
    ) -> Result<Reloading, RpcError> {
        let scenario = active_scenario(&options)?.to_owned();
        let pending = {
            let mut input = crate::tap::lock(input);
            input.allow_reload(&q).map_err(refused)?;
            calls::hold_reload(&q, check)?
        };
        let guard = PreparationGuard::default();
        let refresh = self
            .level_refresh
            .as_ref()
            .ok_or_else(|| refused("this game serves no store levels"))?;
        let (sandbox, worker) = refresh(&name, &scenario, Arc::clone(&guard.0)).map_err(refused)?;
        // Adopted only once the build has started: a refusal before it
        // leaves the editor hooks and a default film recording alone.
        self.adopt_editor()?;
        let result = wire::MapReloadResult {
            queued: true,
            map: name,
            activation: pending.activation(),
            file: None,
            checksum: None,
            sandbox: Some(sandbox),
        };
        Ok(Reloading { pending, preparing: Some((worker, options)), _guard: guard, result })
    }

    /// The one map reload `map.reload` and a game-side caller
    /// ([`MapReloader::reload`]) start: hold the game transition, then
    /// either replay the active options at once or, with a play copy
    /// `file`, prepare it on a worker and replay them when it is bound.
    /// `name` is the running cache's name, `options` its options block and
    /// `check` the recheck at the execution boundary.
    fn start_reload(
        &mut self,
        name: String,
        options: Vec<u8>,
        file: Option<String>,
        q: calls::Shared,
        check: calls::EditCheck,
        input: &Mutex<crate::Input>,
    ) -> Result<Reloading, RpcError> {
        let mut pending = {
            let mut input = crate::tap::lock(input);
            input.allow_reload(&q).map_err(refused)?;
            calls::hold_reload(&q, check)?
        };
        let result = wire::MapReloadResult {
            queued: true,
            map: name,
            activation: pending.activation(),
            file,
            checksum: None,
            sandbox: None,
        };
        let guard = PreparationGuard::default();
        let Some(file) = &result.file else {
            self.adopt_editor()?;
            pending.schedule_reload(options, None);
            return Ok(Reloading { pending, preparing: None, _guard: guard, result });
        };
        let path = Path::new(file);
        if !path.is_absolute() {
            return Err(refused("file must have an absolute path to a .map file"));
        }
        let map = &result.map;
        let filename = path.file_name().and_then(|s| s.to_str());
        if !filename.is_some_and(|f| f.eq_ignore_ascii_case(&format!("{map}.map"))) {
            return Err(refused(format!("file must be named {map}.map for the active map")));
        }
        let scenario = active_scenario(&options)?;
        if self.map_rebind.is_none() {
            return Err(refused("this host has no writable editor map mount"));
        }
        self.adopt_editor()?;
        let prepare = self.map_rebind.as_ref().expect("checked writable mount");
        let worker = prepare(map, scenario, path, Arc::clone(&guard.0)).map_err(refused)?;
        Ok(Reloading { pending, preparing: Some((worker, options)), _guard: guard, result })
    }
}

/// The scenario path in an options block: NUL-terminated at
/// `level_boot::OPT_PATH` (0x1c), at most `OPT_PATH_LEN` (0x104) bytes.
fn active_scenario(options: &[u8]) -> Result<&str, RpcError> {
    let field = options
        .get(0x1c..0x1c + 0x104)
        .ok_or_else(|| refused("the active options block is short"))?;
    let end = field.iter().position(|b| *b == 0)
        .ok_or_else(|| refused("the active scenario path is unterminated"))?;
    std::str::from_utf8(&field[..end]).ok().filter(|s| !s.is_empty())
        .ok_or_else(|| refused("the active scenario path is empty or invalid"))
}

/// GAME_ACTIVATE publishes the active options at globals +8. OPTIONS_QUEUE
/// takes a complete options block in EAX (docs/apps/app/level-boot.md).
pub fn active_options(m: &dyn GuestMemory) -> Result<Vec<u8>, RpcError> {
    use guest_layout::game::{GameGlobals, MODE_CAMPAIGN, MODE_MULTIPLAYER};
    let fault = |e: guest_layout::MemFault| {
        refused(format!("cannot read active game options at {:#x}", e.addr))
    };
    let globals = GameGlobals::current(m)
        .map_err(fault)?
        .ok_or_else(|| refused("no game globals"))?;
    let options = globals.options();
    if globals.map_active(m).map_err(fault)? == 0
        || !matches!(
            options.mode(m).map_err(fault)?,
            MODE_CAMPAIGN | MODE_MULTIPLAYER
        )
    {
        return Err(refused("no active campaign or multiplayer map"));
    }
    m.bytes(options.addr, calls::OPTIONS_SIZE as usize)
        .map_err(fault)
}

pub(super) fn replay_options(bytes: Vec<u8>) -> Call {
    Call::QueueGame {
        steps: vec![
            GameStep::Write { offset: 0, bytes },
            GameStep::Call {
                target: guest_layout::points::OPTIONS_QUEUE.base,
                args: vec![],
                eax: Some(Arg::Options(0)),
                esi: None,
                report: None,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::bots::FakeBots;

    #[test]
    fn edit_identity_tracks_the_active_file_even_when_the_cache_name_is_unchanged() {
        use guest_layout::{global, testing::FakeGuest};
        use live_telemetry::layout::{SLOT_CURRENT, SLOT_PATHS, SLOT_STRIDE};

        let mut mem = FakeGuest::new();
        mem.put(global::CACHE_MAP_NAME.base, b"garden\0");
        mem.put_u32(global::SCENARIO.base, 0x8110_0000);
        mem.put_u32(global::SIM_GLOBALS.base, 0x8120_0000);
        mem.put_u32(global::SQUAD_SESSION.base, 0x8130_0000);
        mem.put_u32(SLOT_CURRENT, 3);
        let path = SLOT_PATHS + 3 * SLOT_STRIDE;
        mem.put(path, b"d:\\maps\\one_garden.map\0");
        let first = EditIdentity::read(&mem).unwrap();
        assert_eq!(first.active_name, "one_garden");
        mem.put(path, b"d:\\maps\\two_garden.map\0");
        let second = EditIdentity::read(&mem).unwrap();
        assert_eq!(second.active_name, "two_garden");
        assert!(first != second);
        mem.put(path, b"d:\\maps\\two_meadow.map\0");
        assert_eq!(EditIdentity::read(&mem).unwrap().active_name, "garden");
    }

    fn sim(joined: u32) -> Sim {
        let bots = FakeBots::default();
        for handle in 1..=joined {
            bots.log().phantom_players.insert(handle, handle);
        }
        Sim {
            bots: Box::new(bots),
            probe: Arc::new(Mutex::new(None)),
            players: Default::default(),
            next: 1,
            calls: None,
            map_rebind: None,
            level_refresh: None,
            adopt_editor: None,
            asked: Vec::new(),
            tags: None,
            marks: Default::default(),
            overhead: None,
        }
    }

    fn session(kind: SessionKind, peers: Option<u32>) -> SessionView {
        SessionView { kind, peers, ..Default::default() }.settle()
    }

    #[test]
    fn a_count_change_waits_for_other_people_but_not_for_bots() {
        // (session, peers, phantoms joined, allowed)
        let cases = [
            (SessionKind::Local, None, 0, true),
            (SessionKind::None, None, 0, true),
            (SessionKind::MpHost, Some(1), 0, true),
            (SessionKind::MpHost, Some(2), 0, false),
            (SessionKind::MpHost, Some(3), 2, true),
            (SessionKind::MpHost, Some(3), 1, false),
            (SessionKind::MpHost, Some(5), 4, true),
            (SessionKind::MpHost, Some(5), 2, false),
        ];
        for (kind, peers, joined, allowed) in cases {
            let verdict = sim(joined).refuse_count_change(&session(kind, peers));
            assert_eq!(verdict.is_ok(), allowed, "{kind:?} peers {peers:?} with {joined} bots");
            if let Err(e) = verdict {
                assert_eq!(e.code, REFUSED);
                let data = e.data.unwrap();
                assert_eq!(data["peers"], peers.unwrap());
                assert_eq!(data["phantoms"], joined);
                assert_eq!(data["people"], peers.unwrap() - 1 - joined);
                assert_eq!(data["why"], e.message);
            }
        }
    }

    #[test]
    fn a_sandbox_reload_is_refused_with_other_people_but_not_with_bots() {
        let s = session(SessionKind::MpHost, Some(3));
        assert!(sim(2).refuse_people(&s, "a sandbox reload", SANDBOX_PEOPLE).is_ok());
        let e = sim(1).refuse_people(&s, "a sandbox reload", SANDBOX_PEOPLE).unwrap_err();
        assert_eq!(e.code, REFUSED);
        assert_eq!(
            e.message,
            "1 other person is in the game: a sandbox reload would leave them on the old \
             sandbox's map (bots do not count)"
        );
        let e = sim(3).refuse_people(&s, "a sandbox reload", SANDBOX_PEOPLE).unwrap_err();
        assert!(e.message.ends_with("a sandbox reload waits for the counts to agree"), "{}", e.message);
    }

    #[test]
    fn the_active_scenario_is_read_from_the_options_block() {
        let mut options = vec![0u8; 0x200];
        assert!(active_scenario(&options).unwrap_err().message.contains("empty"));
        options[0x1c..0x1c + 4].copy_from_slice(b"a\\b\0");
        assert_eq!(active_scenario(&options).unwrap(), "a\\b");
        options[0x1c..0x1c + 0x104].fill(b'x');
        assert!(active_scenario(&options).unwrap_err().message.contains("unterminated"));
        assert!(active_scenario(&options[..0x40]).unwrap_err().message.contains("short"));
    }

    #[test]
    fn a_count_change_refuses_counts_that_disagree_or_are_unknown() {
        // Two bots joined to a session of two machines: read at different moments.
        let e = sim(2).refuse_count_change(&session(SessionKind::MpHost, Some(2))).unwrap_err();
        assert_eq!(e.code, REFUSED);
        assert!(e.message.contains("agree"), "{}", e.message);
        let e = sim(0).refuse_count_change(&session(SessionKind::MpHost, None)).unwrap_err();
        assert!(e.message.contains("unknown"), "{}", e.message);
    }

    #[test]
    fn the_session_gate_keeps_placement_edits_out_of_matchmaking_and_other_session_kinds() {
        // Matchmaking and Live games are the external Live probe's: `edit`
        // refuses them before any method runs, and this method is one of
        // `EDITS`. Co-op, clients and unknown sessions are `SessionKind::writes`'.
        assert!(method::EDITS.contains(&method::PLACEMENT_EDIT));
        for kind in [
            SessionKind::CoopHost,
            SessionKind::CoopGuest,
            SessionKind::MpClient,
            SessionKind::Unknown,
        ] {
            assert!(kind.writes().is_err(), "{kind:?}");
        }
    }
}
