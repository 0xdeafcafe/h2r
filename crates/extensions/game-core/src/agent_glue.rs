//! The agent attached to one run: the handle and what only reads the game.
//! The methods the agent answers are installed by [`crate::agent_methods`]
//! (docs/extensions/agent/agent-api.md).
//!
//! This module holds `AgentGlue` (the agent and its listeners), the socket
//! choice (`H2_AGENT`, `H2_HOST_AGENT_TCP`), the plan and takeover
//! registrations, the editor lifecycle, the live-session probes and the
//! session kind `sim.*` reads ([`session_view`]).

use std::path::PathBuf;

use agent_proto::Endpoint;
use anyhow::{Context, Result};

/// Optional second listener, supplied by the dedicated-host supervisor
/// as a TCP address (without the tcp:// prefix).
pub const HOST_TCP_ENV: &str = "H2_HOST_AGENT_TCP";

/// The agent attached to one run.
pub struct AgentGlue {
    pub agent: agent::Agent,
    /// `sim.*`'s state; `None` for [`crate::agent_methods::local`].
    pub sim: Option<agent::sim::SimHandle>,
    /// Empty for [`crate::agent_methods::local`], which has only in-process clients.
    _listeners: Vec<agent::Server>,
}

/// The socket path from `H2_AGENT`, when set, not empty and not one of the
/// switching-off values (`off`, `0`, ...; [`agent_proto::discover::is_off`]).
pub fn socket_from_env() -> Option<PathBuf> {
    std::env::var_os(agent_proto::ENV)
        .filter(|v| !v.is_empty())
        .filter(|v| !v.to_str().is_some_and(agent_proto::discover::is_off))
        .map(PathBuf::from)
}

/// The socket a game opens when `H2_AGENT` is unset: `<pid>.sock` in the
/// agents directory, where editors and `h2 agent --list` find it
/// ([`agent_proto::discover`]). `None` when `H2_AGENT` switches it off, or
/// where there are no Unix sockets.
pub fn discoverable_socket() -> Option<PathBuf> {
    if !cfg!(any(unix, windows)) || agent_proto::discover::off_from_env() {
        return None;
    }
    let path = agent_proto::discover::process_socket();
    // A Unix socket path must fit `sun_path` (104 bytes on macOS), and the
    // directory must be ours to make: a game that only wanted to be found
    // must not fail to start over it.
    let dir = path.parent()?;
    if path.as_os_str().len() > MAX_SOCKET_PATH {
        logging::warn!(target: "agent", "{} is too long for a socket; not listening by default", path.display());
        return None;
    }
    if let Err(e) = agent_proto::discover::create_private_dir(dir) {
        logging::info!(target: "agent", "{}: {e}; not listening by default", dir.display());
        return None;
    }
    Some(path)
}

/// The longest Unix socket path that binds on every platform we run on.
const MAX_SOCKET_PATH: usize = 100;

/// Recording/playback hosts retain the ordinary dispatch and report why a
/// live editor cannot queue a different set of options or map bytes.
pub fn reload_recording_refusal(
    theater_playback: bool,
    film: bool,
    lockstep: &crate::lockstep_glue::Config,
) -> Option<&'static str> {
    if theater_playback || lockstep.replay.is_some() {
        Some("map reload is disabled during playback")
    } else if lockstep.record.is_some() {
        Some("map reload is disabled while recording input")
    } else if film {
        Some("map reload is disabled while recording a film")
    } else {
        None
    }
}

pub fn editor_points() -> impl Iterator<Item = &'static hooks::points::Point> {
    use hooks::points::{GAME_ACTIVATE, GAME_STATE_REVERT, GAME_TICK};
    [&GAME_TICK, &GAME_ACTIVATE, &GAME_STATE_REVERT]
        .into_iter()
        .chain(agent::sim::calls::reload_hook_points())
}

impl AgentGlue {
    /// The glue over an agent, its `sim.*` state and the listeners that keep it
    /// reachable (`crate::agent_methods` builds it).
    pub fn from_parts(agent: agent::Agent, sim: Option<agent::sim::SimHandle>, listeners: Vec<agent::Server>) -> Self {
        Self { agent, sim, _listeners: listeners }
    }

    /// The installed plan, for `features.list`. The feature lines are
    /// written from the plan's features in `agent_proto::FeatureState`'s
    /// own form, so the answer's `features` array reads them back exactly
    /// (no client parses the text); the chains and notes follow.
    pub fn set_plan(&self, plan: &hooks::Plan, installed: &hooks::Installed) {
        let mut lines: Vec<String> = plan
            .features
            .iter()
            .map(|f| {
                agent_proto::FeatureState {
                    id: f.id.to_owned(),
                    on: f.off.is_none(),
                    reason: f.off.clone(),
                }
                .plan_line()
            })
            .collect();
        lines.extend(
            plan.text()
                .lines()
                .filter(|l| !l.starts_with("feature "))
                .map(str::to_owned),
        );
        lines.extend(installed.notes.iter().cloned());
        self.agent.set_plan(lines);
    }

    /// Windowed macOS games advertise an enabled agent to the lab even when
    /// the player uses a custom endpoint. `plan` registers the consent
    /// dialog's hooks; `accept` also takes the lab's requests (boot's
    /// `registration::lab_takeover`: a film's recording and its replay
    /// plan the same hooks, and only the player's game accepts).
    pub fn configure_takeover(
        &mut self,
        features: &mut hooks::Registry,
        window: bool,
        plan: bool,
        accept: bool,
    ) -> Result<()> {
        crate::lab_takeover::add_info(&self.agent, window);
        if plan {
            crate::lab_takeover::install(features, &self.agent, accept)?;
        }
        if cfg!(target_os = "macos")
            && window
            && !self._listeners.is_empty()
            && let Some(endpoint) = discoverable_socket().map(Endpoint::Unix)
            && !self._listeners.iter().any(|s| s.endpoint() == endpoint)
        {
            match listen(&endpoint, &self.agent) {
                Ok(listener) => self._listeners.push(listener),
                Err(e) => logging::info!(target: "agent", "lab discovery: {e:#}"),
            }
        }
        Ok(())
    }

    /// Publish capabilities once the ordinary tick hooks are installed. Hook
    /// the reload and placement lifecycle only on the first authorized write.
    pub fn install_editor_methods(
        &self,
        plan: &hooks::Plan,
        installed: &hooks::Installed,
        rt: &std::sync::Arc<runtime::Runtime>,
        enabled: bool,
        recording_or_playback: Option<&'static str>,
        skulls: Option<std::sync::Arc<crate::skulls::Tracker>>,
        sources: Option<std::sync::Arc<crate::loaded_map::EditorSources>>,
        rebind: agent::sim::MapRebind,
        before_edit: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) {
        let Some(sim) = &self.sim else { return };
        let active = |feature: &str| plan.is_on(feature) && installed.off_reason(feature).is_none();
        if !active("agent") || !active(agent::sim::calls::FEATURE) {
            return;
        }
        if let Some(reason) = recording_or_playback {
            sim.install_reload_refusal(&self.agent, reason);
            return;
        }
        if !enabled {
            return;
        }
        let Some(queue) = sim.calls() else { return };
        let Some(scratch) = plan.allocs.iter().find(|a| a.feature == agent::sim::calls::FEATURE)
            .map(|a| a.addr)
        else { return };
        // The late plan's chains take free slots on a boot return shadow
        // page; the tick has none of its own (its hooks are tick rows,
        // `hooks::tick`), so any editor point's will do.
        let Some(shadow) = editor_points()
            .filter_map(|p| plan.chains.get(&p.base).and_then(|c| c.shadow))
            .find(|s| installed.placed.contains(s))
        else { return };
        // A late wrapper can invoke the active handler at entry. A native
        // implementation with separate resume PCs owns additional dispatch
        // state, so leave those chains intact.
        if editor_points().any(|p| {
            rt.resolve_original(p.base).is_none() || plan.chains.get(&p.base)
                .and_then(|chain| chain.implement.as_ref())
                .is_some_and(|hook| active(hook.feature) && !hook.continuation_sites().0.is_empty())
        }) {
            return;
        }
        if active(crate::map_slots::FEATURE) {
            sim.set_map_rebind(rebind);
        }
        let runtime = std::sync::Arc::downgrade(rt);
        sim.on_first_edit(&self.agent, move |agent| {
            // A default film recording cannot replay an outside write.
            if let Some(before) = &before_edit {
                before();
            }
            let rt = runtime.upgrade().ok_or("the game has shut down")?;
            let mut registry = hooks::Registry::new(hooks::Switches::default());
            let sources = sources.clone().map(|sources| -> agent::EditorActivation {
                std::sync::Arc::new(move |guest| sources.activated(guest))
            });
            registry.add(&agent::EditLifecycleFeature(queue.clone(), agent.clone(), sources))
                .map_err(|e| format!("editor lifecycle: {e}"))?;
            let observers = registry.build(&hooks::Base)
                .map_err(|conflicts| format!("editor lifecycle: {conflicts:?}"))?;
            observers.attach_observers(&rt, shadow)?;
            if let Some(tracker) = &skulls {
                tracker.set_editor_queue(scratch, &queue);
            }
            Ok(())
        });
        sim.install_world_edits(&self.agent);
    }

    /// Between slices: answer what's queued.
    pub fn after_slice(&self, rt: &runtime::Runtime, presents: u64) {
        let mut reader = agent::GuestReader::new(|| rt.memory());
        self.agent.between_slices(&mut reader, presents);
    }
}

pub fn listen(endpoint: &Endpoint, agent: &agent::Agent) -> Result<agent::Server> {
    agent::Server::listen_on(endpoint, agent.clone())
        .with_context(|| format!("agent: listening on {endpoint}"))
}

/// [`crate::layout_glue::Gm`] over the agent's guest memory.
struct Mem<'a>(&'a dyn guest_layout::GuestMemory);

impl crate::layout_glue::Gm for Mem<'_> {
    fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
        self.0.read(addr, out).is_ok()
    }
    fn wr(&mut self, _: u32, _: &[u8]) -> bool {
        false
    }
}

/// Called on an external Live service, at gameplay boundaries. Matchmaking plays
/// in its target session, custom games in the squad. Refuse an unreadable
/// session until the next probe can positively identify its network class.
pub fn remote_live_game(m: &dyn guest_layout::GuestMemory) -> bool {
    use bots::lobby;
    use crate::variant_ext::{SESSION_NETWORK_CLASS, SYSTEM_LINK};

    let local = || -> Option<bool> {
        if m.u8(lobby::NETWORKING).ok()? == 0 {
            return Some(true);
        }
        let cycle = m.u32(lobby::SESSION_TYPE).ok()?;
        let session = m.u32(lobby::game_session_at(cycle)).ok()?;
        if session == 0 || m.u32(session.checked_add(lobby::STATE)?).ok()? == 0 {
            return Some(true);
        }
        let class = m.u32(session.checked_add(SESSION_NETWORK_CLASS)?).ok()?;
        Some(matches!(class, 0 | SYSTEM_LINK))
    };
    local() != Some(true)
}

/// Whether edits are refused on an external Live game ([`remote_live_game`]
/// refuses the live stream on every one). A Live custom game this console
/// hosts takes edits as a System Link host does: other machines behind
/// `confirm_peers`, a placement count change only with no other people.
/// Matchmaking (life-cycle types 6 to 9, whoever hosts), a client and a
/// session that cannot be read refuse.
pub fn live_edit_refusal(m: &dyn guest_layout::GuestMemory) -> Option<&'static str> {
    use bots::lobby;

    if !remote_live_game(m) {
        return None;
    }
    let Ok(ty) = m.u32(lobby::SESSION_TYPE) else {
        return Some("the Live session cannot be read");
    };
    if (6..=9).contains(&ty) {
        return Some("a matchmaking game");
    }
    if !(1..=4).contains(&ty) {
        return Some("the Live session cannot be identified as a custom game");
    }
    let host = m.u32(lobby::SESSION).ok().filter(|&s| s != 0).and_then(|s| {
        Some(m.u32(s.checked_add(lobby::HOST_PEER)?).ok()? == m.u32(s.checked_add(lobby::PEER)?).ok()?)
    });
    match host {
        Some(true) => None,
        Some(false) => Some("a Live game another console hosts"),
        None => Some("the Live session cannot be read"),
    }
}

/// The session kind from the simulation mode, and the squad session
/// (`coop_probe::read_sim`, `read_session`).
pub fn session_view(m: &dyn guest_layout::GuestMemory) -> agent_proto::sim::SessionView {
    use crate::coop_probe::{protocol_name, read_session, read_sim};
    let m = Mem(m);
    let sim = read_sim(&m);
    let s = read_session(&m);
    agent_proto::sim::SessionView {
        kind: sim.map_or(agent_proto::sim::SessionKind::Unknown, |s| {
            agent_proto::sim::SessionKind::from_sim_mode(s.mode)
        }),
        sim_mode: sim.map(|s| s.mode),
        host: s.map(|s| s.is_host()),
        peers: s.map(|s| s.peers),
        players: s.map(|s| s.players),
        protocol: s.map(|s| protocol_name(s.protocol).into()),
        campaign: s.map(|s| s.is_campaign()),
        campaign_id: s.map(|s| s.campaign as i32),
        map_id: s.map(|s| s.map as i32),
        difficulty: s.map(|s| u32::from(s.difficulty)),
        ..Default::default()
    }
}

impl Drop for AgentGlue {
    fn drop(&mut self) {
        self.agent.shutdown();
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_live_probe_uses_the_active_session_and_refuses_unreadable_state() {
        use bots::lobby;
        use crate::variant_ext::{SESSION_NETWORK_CLASS, SYSTEM_LINK};
        let mut g = guest_layout::testing::FakeGuest::new();
        assert!(remote_live_game(&g));
        let squad = 0x4000;
        let target = 0x14000;
        g.map(lobby::NETWORKING, 0x80)
            .put_u8(lobby::NETWORKING, 1)
            .put_u32(lobby::SESSION, squad)
            .put_u32(lobby::TARGET_SESSION, target);
        for (addr, class) in [(squad, SYSTEM_LINK), (target, 2)] {
            g.map(addr, 0x8000)
                .put_u32(addr + lobby::STATE, 5)
                .put_u32(addr + SESSION_NETWORK_CLASS, class);
        }
        g.put_u32(lobby::SESSION_TYPE, 3);
        assert!(!remote_live_game(&g));
        g.put_u32(lobby::SESSION_TYPE, 8);
        assert!(remote_live_game(&g));
        g.put_u8(lobby::NETWORKING, 0);
        assert!(!remote_live_game(&g));
    }

    #[test]
    fn live_edits_are_open_to_a_custom_game_host_only() {
        use bots::lobby;
        use crate::variant_ext::{SESSION_NETWORK_CLASS, SYSTEM_LINK};
        let squad = 0x4000;
        let target = 0x14000;
        let scene = |ty: u32, class: u32, squad_host: bool, target_host: bool| {
            let mut g = guest_layout::testing::FakeGuest::new();
            g.map(lobby::NETWORKING, 0x80)
                .put_u8(lobby::NETWORKING, 1)
                .put_u32(lobby::SESSION, squad)
                .put_u32(lobby::TARGET_SESSION, target)
                .put_u32(lobby::SESSION_TYPE, ty);
            for (addr, host) in [(squad, squad_host), (target, target_host)] {
                g.map(addr, 0x8000)
                    .put_u32(addr + lobby::STATE, 5)
                    .put_u32(addr + SESSION_NETWORK_CLASS, class)
                    .put_u32(addr + lobby::PEER, 1)
                    .put_u32(addr + lobby::HOST_PEER, if host { 1 } else { 0 });
            }
            g
        };
        // Live custom game: its host is admitted, a client is not.
        assert_eq!(live_edit_refusal(&scene(3, 2, true, false)), None);
        assert_eq!(live_edit_refusal(&scene(1, 2, true, false)), None);
        assert!(live_edit_refusal(&scene(3, 2, false, true)).unwrap().contains("another console"));
        // Matchmaking is refused, hosted here or not.
        for host in [true, false] {
            assert_eq!(live_edit_refusal(&scene(8, 2, false, host)), Some("a matchmaking game"));
            assert_eq!(live_edit_refusal(&scene(6, 2, false, host)), Some("a matchmaking game"));
        }
        // System Link and a local game are not Live at all.
        assert_eq!(live_edit_refusal(&scene(3, SYSTEM_LINK, false, false)), None);
        let mut g = scene(3, 2, true, false);
        g.put_u8(lobby::NETWORKING, 0);
        assert_eq!(live_edit_refusal(&g), None);
        // An unreadable game is refused.
        assert!(live_edit_refusal(&guest_layout::testing::FakeGuest::new()).is_some());
        assert!(live_edit_refusal(&scene(5, 2, true, true)).unwrap().contains("custom game"));
    }

    #[test]
    fn the_sim_session_kind_comes_from_the_simulation_mode() {
        use agent_proto::sim::SessionKind;
        let mut g = guest_layout::testing::FakeGuest::new();
        assert_eq!(session_view(&g).kind, SessionKind::Unknown);
        let globals = 0x9000_0000;
        g.map(guest_layout::points::SIM_GLOBALS.base, 4);
        g.put_u32(guest_layout::points::SIM_GLOBALS.base, globals);
        g.map(globals, 0x40);
        for (mode, kind) in [
            (2, SessionKind::CoopHost),
            (3, SessionKind::CoopGuest),
            (4, SessionKind::MpHost),
            (5, SessionKind::MpClient),
            (1, SessionKind::Local),
        ] {
            g.put_u32(globals + 8, mode);
            let v = session_view(&g);
            assert_eq!((v.kind, v.sim_mode), (kind, Some(mode)));
            assert_eq!(v.host, None, "no squad session");
            assert_eq!(
                (v.campaign_id, v.map_id, v.difficulty),
                (None, None, None),
                "no squad session"
            );
        }
    }
<<<<<<< ours
=======

    /// The session view names what the lobby holds, the campaign, its map
    /// and the difficulty, as the co-op lobby's publisher reads them
    /// (`coop_live::Lobby::sync_retail`: a session is a campaign once its
    /// difficulty is set). A run could not say why a lobby advertised
    /// nothing until it could read these.
    #[test]
    fn the_sim_session_names_the_campaign_it_holds() {
        use crate::coop_probe::layout;
        use guest_layout::points::{NETWORK_READY, SQUAD_SESSION};
        let s = 0x8000_0000;
        let mut g = guest_layout::testing::FakeGuest::new();
        g.map(NETWORK_READY.base, 1)
            .put_u8(NETWORK_READY.base, 1)
            .map(SQUAD_SESSION.base, 4)
            .put_u32(SQUAD_SESSION.base, s)
            .map(s, 0x8000)
            .put_u32(s + layout::STATE, 5)
            .put_u32(s + layout::HOST_PEER, 0)
            .put_u32(s + layout::LOCAL_PEER, 0)
            .put_u32(s + layout::PEERS, 3)
            .put_u32(s + layout::PLAYERS, 3)
            .put_u32(s + layout::PROTOCOL, 1)
            .put_u32(s + layout::CAMPAIGN, u32::MAX)
            .put_u32(s + layout::MAP, u32::MAX)
            .put_u16(s + layout::DIFFICULTY, crate::coop_probe::NO_DIFFICULTY);
        let held = |g: &guest_layout::testing::FakeGuest| {
            let v = session_view(g);
            let j = serde_json::to_value(&v).unwrap();
            (
                v.campaign,
                j["campaign_id"].clone(),
                j["map_id"].clone(),
                j["difficulty"].clone(),
            )
        };
        // A lobby nobody gave a level to: not a campaign, nothing held.
        assert_eq!(
            held(&g),
            (
                Some(false),
                serde_json::json!(-1),
                serde_json::json!(-1),
                serde_json::json!(65535)
            )
        );
        // Cairo Station (map 105) on Normal.
        g.put_u32(s + layout::CAMPAIGN, 1)
            .put_u32(s + layout::MAP, 105)
            .put_u16(s + layout::DIFFICULTY, 1);
        assert_eq!(
            held(&g),
            (
                Some(true),
                serde_json::json!(1),
                serde_json::json!(105),
                serde_json::json!(1)
            )
        );
        // A level alone is not a campaign: the difficulty is what says so.
        g.put_u16(s + layout::DIFFICULTY, crate::coop_probe::NO_DIFFICULTY);
        assert_eq!(held(&g).0, Some(false));
        assert_eq!(held(&g).2, serde_json::json!(105), "the map is still held");
    }

    #[test]
    fn the_glue_answers_pad_and_profiler_methods() {
        let a = agent::Agent::new();
        add_host_methods(&a);
        let _tap = a.input_tap(None);
        let (tx, rx) = std::sync::mpsc::sync_channel(16);
        let c = a.connect(tx);
        struct Nothing;
        impl agent::Reader for Nothing {
            fn status(&mut self) -> agent::GameStatus {
                agent::GameStatus::default()
            }
            fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
                Ok(vec![])
            }
        }
        let call = |m: &str, p: Value| -> Value {
            a.submit(
                c,
                &json!({"jsonrpc": "2.0", "id": 1, "method": m, "params": p}).to_string(),
            );
            a.between_slices(&mut Nothing, 0);
            serde_json::from_str(&rx.recv_timeout(Duration::from_secs(5)).unwrap()).unwrap()
        };
        let r = call(method::UI_LOBBY_PLAYERS, json!({"unknown": true}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(method::UI_LOBBY_TABS, json!({"unknown": true}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(method::UI_BROWSER_FILTERS, json!({"kind": "coop"}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(method::UI_BROWSER_FILTERS, Value::Null);
        assert_eq!(
            r["result"]["filters"],
            serde_json::to_value(crate::custom_games::browser_filters::active_filters()).unwrap()
        );
        let r = call(agent_proto::sim::method::BOT_STATS, json!({}));
        assert!(r["result"]["bots"].is_array(), "{r}");
        let r = call(method::RENDER_STATS, Value::Null);
        assert!(r["result"].as_object().is_some_and(|o| o.contains_key("counters")), "{r}");
        let r = call(method::PROFILE_FALLBACKS, json!({"top": 3}));
        assert!(r["result"]["top"].is_array(), "{r}");
        let r = call(method::PROFILE_FALLBACKS, json!({"top": 0}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let rt = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        add_runtime_methods(&a, &rt);
        let r = call(method::PROFILE_ENTRIES, json!({"addrs": [4096]}));
        assert_eq!(r["result"]["rows"][0]["entries"], 0, "{r}");
        let r = call(method::PROFILE_ENTRIES, json!({"addrs": [], "ranges": []}));
        assert_eq!(r["result"]["watching"], false, "{r}");
        let r = call(method::PROFILE_FAULTS, json!({"top": 3}));
        assert_eq!(r["result"]["generated"], 0, "{r}");
        assert_eq!(r["result"]["precise_exits_needed"], false, "{r}");
        assert_eq!(r["result"]["clock"], "accesses", "{r}");
        assert_eq!(r["result"]["imprecise_faults"], false, "{r}");
        assert!(r["result"]["top"].is_array(), "{r}");
        let r = call(method::PROFILE_FAULTS, json!({"top": 3, "x": 1}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(method::PROFILE_TRIPS, json!({"top": 3, "targets": true}));
        assert_eq!(r["result"]["counts"]["after-host"], 0, "{r}");
        assert_eq!(r["result"]["counts"].as_object().map(|o| o.len()), Some(runtime::trips::NAMES.len()), "{r}");
        assert_eq!(r["result"]["targets"], json!([]), "{r}");
        let r = call(method::PROFILE_TRIPS, json!({"targets": 1}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        {
            let mut g = rt.memory();
            // Residue 0x1000 under a residue-0 page: outside on any host
            // with 16 KiB pages, inside on 4 KiB ones.
            g.map(0x0002_0000, 0x1000, 0x0020_1000, runtime::guest::Permissions::RW).unwrap();
        }
        let r = call(method::PROFILE_MEMORY_PAGES, json!({"top": 5, "census": false}));
        assert_eq!(r["result"]["census"]["armed"], false, "{r}");
        assert!(r["result"]["census"]["top"].is_array(), "{r}");
        assert!(r["result"]["outside"]["largest"].is_array(), "{r}");
        let outside = r["result"]["outside"]["pages"].as_u64().unwrap();
        assert!(outside <= 1, "{r}");
        if outside == 1 {
            assert_eq!(r["result"]["outside"]["by_reason"]["non_congruent"], 1, "{r}");
            assert_eq!(r["result"]["outside"]["largest"][0]["va"], "0x00020000", "{r}");
        }
        let r = call(method::PROFILE_MEMORY_PAGES, json!({"census": 1}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(method::PROFILE_MEMORY_PAGES, json!({"x": 1}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(method::RENDER_FRAME, Value::Null);
        assert_eq!(r["result"]["armed"], false, "{r}");
        let r = call(method::INPUT_STATE, Value::Null);
        assert_eq!(r["result"]["pad"]["active"], false, "{r}");
        let r = call(method::SAMPLE_STATUS, Value::Null);
        assert!(r["result"]["available"].is_boolean(), "{r}");
        let r = call(method::INPUT_PAD, json!({"steps": [{"buttons": ["nope"]}]}));
        assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
        let r = call(
            method::INPUT_PAD,
            json!({"steps": [{"buttons": ["a"], "ms": 50}]}),
        );
        assert_eq!(r["result"]["queued"], 1, "{r}");
    }

    /// The capture's tick source reports what moved since its last report:
    /// the ledger's ticks and rows, the store seams and the callouts.
    #[test]
    fn tick_sims_report_what_moved_since_the_last_take() {
        use agent::TickSimSource as _;
        let rt = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        let mut sims = TickSims::new(rt);
        sims.take();
        let seam = engine::store_stats::seam("test tick seam", "read", "");
        let callee = engine::store_stats::callout("test tick callee");
        drop(seam.time());
        drop(callee.time());
        drop(callee.time());
        assert!(callee.is_slowest(4_000_000));
        callee.set_slowest(engine::store_stats::Slowest { ns: 4_000_000, args: vec![("actor", 0xe001_0002)] });
        let mut phase = [0u64; engine::sim_tick::SYSTEMS.len()];
        phase[2] = 5_000_000;
        {
            let mut l = sim_bridge::tick::LEDGER.lock().unwrap();
            l.finish_tick(1, &phase, 6_000_000);
            l.host_usage(2_000_000, timeline::host::Faults { minor: 7, major: 1, preempted: 2 });
        }
        let s = sims.take().expect("a report");
        assert_eq!((s.ticks, s.tick_ns), (1, 6_000_000));
        assert_eq!((s.cpu_ns, s.faults, s.major_faults, s.preempted), (2_000_000, 7, 1, 2));
        let row = engine::sim_tick::SYSTEMS[2].name;
        assert!(s.rows.iter().any(|p| p.name == row && p.ns == 5_000_000 && p.calls == 1), "{:?}", s.rows);
        assert!(s.seams.iter().any(|p| p.name == "test tick seam" && p.calls == 1), "{:?}", s.seams);
        let c = s.callouts.iter().find(|p| p.name == "test tick callee" && p.calls == 2).expect("the callee");
        assert_eq!((c.max_ns, c.slowest.clone()), (4_000_000, vec![("actor".to_owned(), 0xe001_0002)]));
        // Nothing since: an empty report.
        let s = sims.take().expect("a report");
        assert_eq!((s.ticks, s.rows.len(), s.seams.len(), s.callouts.len()), (0, 0, 0, 0));
    }

    /// `profile.stores` answers each seam's crossings since the last
    /// `reset`, with a watched reader's vouched, whole and written pages.
    #[test]
    fn profile_stores_answers_each_seam_since_the_last_reset() {
        let watched = engine::store_stats::seam("test glue watched", "watched", "pools");
        let row = |v: &Value, name: &str| v["seams"].as_array().unwrap().iter().find(|r| r["name"] == name).cloned();
        for vouched in [true, false] {
            let _t = watched.time();
            watched.watched(vouched, 3);
            watched.items(2, 13);
        }
        let v = stores_json(&json!({"top": 500, "reset": true})).unwrap();
        let r = row(&v, "test glue watched").expect("the seam is listed");
        assert_eq!((r["calls"].as_u64(), r["vouched"].as_u64(), r["whole"].as_u64()), (Some(2), Some(1), Some(1)), "{r}");
        assert_eq!((r["pages_written"].as_u64(), r["read"].as_u64(), r["kept"].as_u64()), (Some(6), Some(4), Some(26)), "{r}");
        assert_eq!(r["unit"], "pools");
        // After the reset only what is new: nothing, so the seam is left out.
        let v = stores_json(&json!({"top": 500})).unwrap();
        assert!(row(&v, "test glue watched").is_none(), "{v}");
        drop(watched.time());
        let r = row(&stores_json(&json!({"top": 500})).unwrap(), "test glue watched").expect("listed again");
        assert_eq!(r["calls"].as_u64(), Some(1));
        assert!(stores_json(&json!({"reset": 1})).is_err());
        assert!(stores_json(&json!({"nope": 1})).is_err());
    }
>>>>>>> theirs
}
