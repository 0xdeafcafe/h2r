//! The connection to a running game's agent socket, on its own thread so
//! the UI never waits on the game.
//!
//! The thread connects (retrying while a launched game starts), then runs
//! the calls it is sent in order and polls `session.status` every
//! [`POLL`], between calls when they queue.
//! The binary mirror has its own connection. Control replies come back as
//! [`Event`]s that the UI drains once a frame ([`Link::drain`]).

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint, method};
use serde_json::Value;

use super::{presence::PlayerMove, stream::Stream};

mod lab;

/// The relay child a lab connection (`lab://HOST/ID`) runs through. Dropping
/// it ends the connection.
pub(crate) struct LabHold(#[allow(dead_code)] lab::Relay);

/// Connects to a lab endpoint through the `h2-lab studio` relay, for a reader
/// outside the link (the Director's own connection).
pub(crate) fn lab_client(
    ep: &Endpoint,
    timeout: Duration,
) -> Result<(agent_proto::Client, LabHold), String> {
    lab::connect(ep, timeout).map(|(client, relay)| (client, LabHold(relay)))
}
mod object;
pub(super) use object::ObjectDispatch;

/// How often the idle link polls the game.
pub const POLL: Duration = Duration::from_millis(250);
/// How long one call may wait for its answer. A slow answer fails that
/// call only; the connection stays up and the late reply is skipped.
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// What a call was for, so its answer finds its way back.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    /// The loaded file, map epoch and session write permissions.
    Map,
    Capabilities,
    Reload(u64),
    Focus,
    Indicator,
    Marks,
    Journal(u64),
    Revert {
        leave: bool,
        epoch: u64,
    },

    /// Stream counters on the JSON control connection.
    LiveStatus,
    /// One in-flight conditional document batch.
    Edit(u64),
    Object(u64),
    Take { id: u64, at: u32 },
    Teleport(u64),
    Spawn(Instant),
    /// One call of the subject's object in the own game (`play::subject`).
    Subject(u64),
    Control(&'static str),
    /// The Spartan read before an unmount (`play::figure`).
    Figure(u64),
    /// The `state.save` or `state.load` a rebuild asks of the game of this
    /// launch (`play::rebuild::moment`).
    Moment(u32),
    /// The script editor's `rules.reload`.
    Rules,
    /// A level script into the running level (`hs.swap`).
    ScriptSwap,
    /// The stops in the level's scripts (`hs.stops`), and a step past one
    /// (`hs.step`).
    ScriptStops,
    ScriptStep,
    /// What the game says of its script, for the Game pane (`rules.state`).
    RulesState,
    /// The Light tool's `lighting.reload` after a bake (`play::light_reload`).
    LightingReload,
    /// `host.memory`, for what the game still compiles (`play::level_view::handover`).
    Handover,
    /// The Water tool's `water.reload` after an edit (`play::water`).
    WaterReload,
    /// The Water tool's `water.state`: the looks the level's water has.
    WaterState,
    /// The level's ground (`play::terrain`).
    Terrain(super::terrain::Asked),
    /// The rendered BSP's `sim.bsp.switch` to this index (`play::rendered_bsp`).
    RenderBsp(u16),
    WaterPick(u64, u64, Option<f32>),
    /// The Shader tab's `render.reload` for one program's override.
    ShaderOverride(u64),
    /// A Forge document edit's `forge.propose` (`play::forge`).
    Forge,
    /// The own game in Forge's `forge.things` (`play::forge`).
    ForgeThings,
    /// The own game's monitor tool, selected or read (`play::forge`).
    ForgeTool,
    /// The own game in Forge's `forge.capacity`: its object pool (`play::forge`).
    ForgeCapacity,
    /// The Sandbox State pane applied or released the preview inputs.
    SandboxHudHold(bool),
    /// One `vr.grip.set` or `vr.grip.reset` of the grip inspector (`play::grip`).
    Grip(u64),
    Possession(u64),
    /// `bots.add` of a trained clanker (`play::clankers`).
    Seat,
    /// A live bot roster read or change.
    Roster(u64),
    /// One call of a tag tried in the game (`play::try_it`).
    Try(u64),
    /// One call of the VR section (`play::vr`): status, poll, enable, disable, pose or capture.
    Vr(&'static str),
    /// One call of the VR bench (`play::vr_bench`).
    Bench(&'static str),
    /// One call of the VR editor (`play::vr_editor`); the method names it.
    VrEditor,
    /// One call of the VR page (`play::vr_desk`): the frames or the stand-in.
    VrDesk(&'static str),
    /// The Render Passes panel's calls (`play::render_passes`).
    RenderPasses,
    /// The Engine bench's reads (`play::engine`).
    Engine,
    /// Inspect's `render.pick` and `cheat.set game_speed` (`play::inspect`).
    Inspect,
    /// A screen of the menus' map opened: `ui.reload`, then `ui.open`
    /// (`play::menu_open`).
    MenuOpen,
    /// The light inspector's `sim.lights` and `render.pick` (`play::light_tools`).
    LightTools,
    /// The World's hover or click `world.pick` (`play::world_pick`), by its serial.
    WorldPick(u64),
    /// One call of a physics inspector cycle (`play::physics_lab`).
    PhysicsLab(u64),
    /// The Profiler's `world.object`, for the object a costly call was
    /// given (`play::profiler`).
    Profiler(crate::app::profiler::Jump),
    /// The film player's `theater.*` calls (`play::film`); the method's
    /// short name.
    Film(&'static str),
    /// A call the user asked for by hand.
    Other,
}

/// A call for the link's thread.
#[derive(Clone, Debug)]
pub struct Call {
    pub method: String,
    pub params: Value,
    pub purpose: Purpose,
}

#[derive(Debug)]
enum QueuedCall {
    Control {
        call: Call,
        /// A queued move cannot keep its stream alive after the editor unpairs.
        player: Option<(Weak<Stream>, PlayerMove)>,
    },
    /// Play owns the payload until the worker enters the socket.
    Object { ticket: u64, edit: Weak<ObjectDispatch> },
    /// A token for one call waiting in the link's latest slots
    /// ([`Link::call_latest`]); a token with its call already replaced
    /// or run does nothing.
    Latest,
}

impl QueuedCall {
    fn check_player(&self) -> Result<(), CallError> {
        let Self::Control { player: Some((stream, request)), .. } = self else {
            return Ok(());
        };
        stream
            .upgrade()
            .ok_or("the game stream closed before the move")
            .and_then(|s| request.check_latest(&s))
            .map_err(|why| {
                CallError::Rpc(agent_proto::RpcError::new(agent_proto::sim::REFUSED, why))
            })
    }
}

/// What the link reports.
#[derive(Clone, Debug)]
pub enum Event {
    Connected,
    /// Connecting failed for good, or the connection broke.
    Lost(String),
    /// The control connection's latest session status.
    Poll(Value),
    /// A status poll went unanswered for the call timeout: the game is busy
    /// and is asked again.
    Slow,
    /// The edit was withdrawn or its stream changed before it reached the socket.
    ObjectSkipped(u64),
    Answer {
        purpose: Purpose,
        method: String,
        result: Result<Value, agent_proto::RpcError>,
    },
}

/// How to connect.
#[derive(Clone, Debug)]
pub struct Options {
    /// Keep trying to connect for this long (a game being launched opens
    /// its socket once it has booted); zero tries once.
    pub wait: Duration,
    pub poll: Duration,
    /// How long an unanswered request keeps this connection open.
    pub call_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            wait: Duration::ZERO,
            poll: POLL,
            call_timeout: CALL_TIMEOUT,
        }
    }
}

/// The UI's end of a connection. Dropping it ends the thread.
pub struct Link {
    pub endpoint: Endpoint,
    calls: Sender<QueuedCall>,
    events: Receiver<Event>,
    stop: Sender<Close>,
    latest: Latest,
    busy: Busy,
}

/// Calls where the newest of each kind replaces the one waiting.
type Latest = Arc<std::sync::Mutex<Vec<Call>>>;

/// The request the link's thread waits in the socket for, and since when.
/// A game that leaves it unanswered is busy (a level load, a structure
/// activation), which the World says (docs/apps/studio/game-view.md, "A
/// slow game is waited for").
type Busy = Arc<std::sync::Mutex<Option<(String, Instant)>>>;

/// Marks the request `method` in the socket until dropped.
struct InCall<'a>(&'a Busy);

impl<'a> InCall<'a> {
    fn enter(busy: &'a Busy, method: &str) -> Self {
        *busy.lock().unwrap_or_else(|e| e.into_inner()) = Some((method.to_owned(), Instant::now()));
        InCall(busy)
    }
}

impl Drop for InCall<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[derive(Debug, Default)]
struct Close {
    clears: Vec<Call>,
    done: Option<Sender<()>>,
}

/// A retiring worker can still hold or clear either lease on this game.
pub(super) struct ClosingLink {
    pub(super) endpoint: Endpoint,
    done: Receiver<()>,
}

impl ClosingLink {
    pub(super) fn pending(&self) -> bool {
        // A dropped sender means the worker already lost the connection.
        matches!(self.done.try_recv(), Err(mpsc::TryRecvError::Empty))
    }
}

impl Link {
    pub fn open(endpoint: Endpoint, options: Options) -> Link {
        let (calls, call_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let (stop, stop_rx) = mpsc::channel();
        let ep = endpoint.clone();
        let latest = Latest::default();
        let slots = Arc::clone(&latest);
        let busy = Busy::default();
        let in_call = Arc::clone(&busy);
        let _ = thread::Builder::new()
            .name("h2studio-agent".into())
            .spawn(move || run(ep, options, call_rx, event_tx, stop_rx, slots, in_call));
        Link {
            endpoint,
            calls,
            events,
            stop,
            latest,
            busy,
        }
    }

    /// The request the game has not answered yet and how long it has
    /// waited, while one is in the socket.
    pub fn unanswered(&self) -> Option<(String, Duration)> {
        self.busy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(method, since)| (method.clone(), since.elapsed()))
    }

    /// Like [`Link::call`], but the newest call of this `method` and
    /// `purpose` replaces one still waiting its turn: a camera sent every
    /// frame never queues behind its own older poses, so the game is told
    /// where the camera is now, not where it was.
    pub fn call_latest(&self, method: &str, params: Value, purpose: Purpose) {
        let call = Call {
            method: method.to_owned(),
            params,
            purpose,
        };
        {
            let mut slots = self.latest.lock().unwrap_or_else(|e| e.into_inner());
            match slots.iter_mut().find(|c| c.method == call.method && c.purpose == call.purpose) {
                Some(waiting) => {
                    *waiting = call;
                    // The token of the call replaced is still in the queue.
                    return;
                }
                None => slots.push(call),
            }
        }
        let _ = self.calls.send(QueuedCall::Latest);
    }

    /// Calls waiting in the latest slots (tests).
    pub fn latest_waiting(&self) -> usize {
        self.latest.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn call(&self, method: &str, params: Value, purpose: Purpose) {
        let call = Call {
            method: method.to_owned(),
            params,
            purpose,
        };
        let _ = self.calls.send(QueuedCall::Control { call, player: None });
    }

    pub(super) fn offer_object(&self, ticket: u64, edit: &Arc<ObjectDispatch>) -> bool {
        self.calls.send(QueuedCall::Object { ticket, edit: Arc::downgrade(edit) }).is_ok()
    }

    pub(super) fn move_player(
        &self,
        request: PlayerMove,
        stream: &Arc<Stream>,
        ticket: u64,
    ) -> Result<(), String> {
        let call = Call {
            method: agent_proto::sim::method::STATE_SET.into(),
            params: request.state_set_params(),
            purpose: Purpose::Teleport(ticket),
        };
        self.calls
            .send(QueuedCall::Control {
                call,
                player: Some((Arc::downgrade(stream), request)),
            })
            .map_err(|_| "the game link closed before the move".to_owned())
    }

    /// Discard queued work and release presentation leases on this connection.
    /// The worker finishes an in-flight call before sending the clears.
    pub(super) fn close_with(self, clears: Vec<Call>) -> ClosingLink {
        let (ack, done) = mpsc::channel();
        let _ = self.stop.send(Close {
            clears,
            done: Some(ack),
        });
        ClosingLink {
            endpoint: self.endpoint.clone(),
            done,
        }
    }

    /// Everything reported since the last drain.
    pub fn drain(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    /// Waits up to `t` for the next event (tests).
    pub fn next(&self, t: Duration) -> Option<Event> {
        self.events.recv_timeout(t).ok()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stop.send(Close::default());
    }
}

fn connect(ep: &Endpoint, options: &Options, stop: &Receiver<Close>) -> Result<Client, String> {
    // A launched game binds a private local socket. Catch it within one
    // display frame on a normal start, then back off for long image builds.
    let started = Instant::now();
    let until = started + options.wait;
    loop {
        match Client::connect_to(ep) {
            Ok(c) => return Ok(c),
            Err(e) if Instant::now() >= until => {
                return Err(format!(
                    "connecting to {ep}: {e} (is a game running with its agent socket there?)"
                ));
            }
            Err(_) => {}
        }
        let interval = if matches!(ep, Endpoint::Unix(_)) && started.elapsed() < Duration::from_secs(5) {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(300)
        };
        match stop.recv_timeout(interval.min(until.saturating_duration_since(Instant::now()))) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return Err("stopped".into()),
        }
    }
}

fn run(
    ep: Endpoint,
    options: Options,
    calls: Receiver<QueuedCall>,
    events: Sender<Event>,
    stop: Receiver<Close>,
    latest: Latest,
    busy: Busy,
) {
    let mut relay = None;
    let connection = if matches!(ep, Endpoint::Lab { .. }) {
        lab::connect(&ep, options.call_timeout).map(|(client, child)| {
            relay = Some(child);
            client
        })
    } else {
        connect(&ep, &options, &stop)
    };
    let mut c = match connection {
        Ok(c) => c,
        Err(e) => {
            let _ = events.send(Event::Lost(e));
            return;
        }
    };
    let reason = |error: &CallError| {
        if let Some(child) = &relay {
            return child.reason(error);
        }
        error.to_string()
    };
    let _ = c.set_timeout(Some(options.call_timeout));
    // A line over the game's limit would close the connection mid-write
    // (`Broken pipe`): such a call fails alone, unsent.
    c.limit_lines(agent_proto::MAX_REQUEST_LINE);
    let _ = events.send(Event::Connected);
    let mut next_poll = Instant::now();
    let mut just_polled = false;
    loop {
        let wait = next_poll.saturating_duration_since(Instant::now());
        // A due poll goes before the queued calls: a stream of them (the
        // fill, edit reads, camera moves) must not hold back the status
        // that makes the World's cut to the level (`world_cut`).
        // Even a status request slower than POLL must leave a turn for
        // an already queued command, especially Play.
        let due = wait.is_zero() && !just_polled;
        match next_work(&stop, || if due { Err(RecvTimeoutError::Timeout) } else { calls.recv_timeout(wait) }) {
            Work::Call(queued) => {
                just_polled = false;
                let checked = queued.check_player();
                // Reading the exact sample can overlap an unpair. Give its
                // close request priority again before entering the socket.
                if let Ok(close) = stop.try_recv() {
                    clear_leases(&mut c, close);
                    return;
                }
                let call = match queued {
                    QueuedCall::Control { call, .. } => call,
                    QueuedCall::Latest => {
                        let mut slots = latest.lock().unwrap_or_else(|e| e.into_inner());
                        if slots.is_empty() {
                            continue;
                        }
                        slots.remove(0)
                    }
                    QueuedCall::Object { ticket, edit } => {
                        let edit = edit.upgrade();
                        let current = edit.as_ref().is_some_and(|edit| edit.current_stream());
                        if let Ok(close) = stop.try_recv() {
                            clear_leases(&mut c, close);
                            return;
                        }
                        let Some(call) = edit.and_then(|edit| edit.dispatch(current)) else {
                            let _ = events.send(Event::ObjectSkipped(ticket));
                            continue;
                        };
                        call
                    }
                };
                let result = checked.and_then(|()| {
                    let _in_call = InCall::enter(&busy, &call.method);
                    if relay.is_some() && call.method == agent_proto_vr::method::VR_CAPTURE {
                        return lab::capture(&mut c, call.params);
                    }
                    c.call(&call.method, call.params)
                });
                // A map reload's reply can be lost with the load itself: its
                // timeout reconnects, and the reconnect checks the map's
                // identity (`play::reload_tests`). Any other slow call fails
                // alone and the link stays up.
                let broke = matches!(&result, Err(e)
                    if lost(e) || (e.is_timeout() && matches!(call.purpose, Purpose::Reload(_))));
                if broke {
                    let _ = events.send(Event::Lost(reason(&result.unwrap_err())));
                    return;
                }
                let _ = events.send(Event::Answer {
                    purpose: call.purpose,
                    method: call.method,
                    result: result.map_err(|e| match e {
                        CallError::Rpc(e) => e,
                        e if e.is_timeout() => {
                            let mut e = agent_proto::RpcError::new(
                                agent_proto::code::UNAVAILABLE,
                                format!("no answer in {:?}; the game is busy", options.call_timeout),
                            );
                            e.data = Some(serde_json::json!({"timeout": true}));
                            e
                        }
                        e => agent_proto::RpcError::new(
                            agent_proto::code::UNAVAILABLE,
                            e.to_string(),
                        ),
                    }),
                });
            }
            Work::Close(close) => {
                clear_leases(&mut c, close);
                return;
            }
            Work::Poll => {
                just_polled = true;
                next_poll = Instant::now() + options.poll;
                match {
                    let _in_call = InCall::enter(&busy, method::STATUS);
                    c.call(method::STATUS, Value::Null)
                } {
                    Ok(status) => {
                        let _ = events.send(Event::Poll(status));
                    }
                    // A busy game (a load, a bake) answers late: poll again.
                    Err(e) if e.is_timeout() => {
                        let _ = events.send(Event::Slow);
                    }
                    // The lab host turns the same game socket timeout into
                    // an RPC response so this session stays usable.
                    Err(CallError::Rpc(e)) if e.code == agent_proto::code::TIMEOUT => {
                        let _ = events.send(Event::Slow);
                    }
                    Err(e) => {
                        let _ = events.send(Event::Lost(reason(&e)));
                        return;
                    }
                }
            }
        }
    }
}

enum Work {
    Call(QueuedCall),
    Poll,
    Close(Close),
}

fn next_work(
    stop: &Receiver<Close>,
    receive: impl FnOnce() -> Result<QueuedCall, RecvTimeoutError>,
) -> Work {
    if let Ok(close) = stop.try_recv() {
        return Work::Close(close);
    }
    let received = receive();
    // Unpair can arrive while recv_timeout waits, including when it wakes for a move.
    if let Ok(close) = stop.try_recv() {
        return Work::Close(close);
    }
    match received {
        Ok(call) => Work::Call(call),
        Err(RecvTimeoutError::Timeout) => Work::Poll,
        Err(RecvTimeoutError::Disconnected) => Work::Close(Close::default()),
    }
}

fn clear_leases(client: &mut Client, close: Close) {
    for clear in close.clears {
        let _ = client.call(&clear.method, clear.params);
    }
    if let Some(done) = close.done {
        let _ = done.send(());
    }
}

/// A call's answer that is the link's own timeout, not the game's refusal.
pub(super) fn timed_out(e: &agent_proto::RpcError) -> bool {
    e.data.as_ref().is_some_and(|d| d["timeout"] == true)
}

/// An error that means the connection is gone (not a refused request).
fn lost(e: &CallError) -> bool {
    !matches!(e, CallError::Rpc(_)) && !e.is_timeout()
}

#[cfg(all(test, unix))]
mod tests;
