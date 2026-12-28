//! The agent API in the browser (docs/extensions/agent/agent-api.md, "The
//! browser game"): what the page's game answers, and how its lines go back
//! to the worker. Std only, so the native tests check both.
//!
//! The dev server (`web/mock/agentRelay.ts`) gives each page a socket where
//! `h2 agent` finds games and relays every connection's lines over a
//! WebSocket to the game worker, which hands them to the runtime
//! (`h2rt_agent_line`, `services::agent`) and carries the answers back
//! ([`encode`], `h2rt_agent_serve`). The page asks for the agent only on
//! localhost with the dev server's relay answering (option `agent=1`), so
//! the site's own pages never carry it.
//!
//! The worker has one thread and no files, processes, clock of std's or
//! sockets: [`browser_gate`] is the list of what it answers. Everything else
//! is refused with `UNAVAILABLE` before it can run, and `session.methods`
//! lists only what it lets through (`agent::Agent::set_gate`).

/// Methods the browser answers, by name.
const METHODS: &[&str] = &[
    "session.status",
    "session.methods",
    "session.claim",
    "session.release",
    "session.resume",
    "session.wait",
    "session.subscribe",
    "world.count",
    "world.query",
    "world.object",
    "world.breakable",
    "features.list",
    "load.timeline",
    "log.read",
    "input.pad",
    "input.release",
    "input.state",
    "input.route",
    "input.route.status",
    "input.route.stop",
    "rules.state",
    "rules.watch",
    "variants.quick",
    "superbounce.state",
    "superbounce.assist",
    "game.menu",
    "profile.trips",
    "profile.faults",
    "profile.stores",
    "profile.counters",
    "profile.capture",
    "profile.gpu",
    "render.stats",
    "render.first_person",
    "render.view",
    "render.view.live",
    "render.view.current",
    "render.spawn_view",
    "render.flycam",
    "render.sun",
    "render.environment",
    "world.placement.edit",
    "world.placement.fill",
    "world.object.set",
    "world.object.animate",
    "world.object.delete",
    "world.object.respawn",
    "map.reload",
    "edit.map",
    "edit.tags",
    "edit.get",
    "edit.set",
    "edit.read",
    "edit.batch",
    "edit.changes",
    "edit.revert",
];

/// Method groups the browser answers, by prefix: reads of the game at a
/// tick, and the game's own calls (teleports, give, spawn) made at its next
/// tick. None of them touches a file, a thread or std's clock.
const GROUPS: &[&str] = &[
    "sim.", "hs.", "ui.", "ai.", "pools.", "havok.", "collision.", "anim.", "actors.", "net.", "firefight.", "cheat.",
    "player.", "bots.",
];

/// Why a method the browser does not answer is refused.
fn why(method: &str) -> String {
    let what = if matches!(method, "session.pause" | "session.step") {
        "the page's step loop can't hold the game inside a tick; read at ticks with session.wait"
    } else if method.starts_with("render.") || method.starts_with("frame.") {
        "the page has no files or GPU readbacks for this method (use render.stats, render.first_person or render.view)"
    } else if method.starts_with("state.") {
        "machine snapshots are boot's"
    } else if method.starts_with("trace.")
        || method.starts_with("flight.")
        || method.starts_with("profile.")
        || matches!(method, "input.record" | "input.replay" | "input.stop" | "input.list" | "input.log.read")
    {
        "it writes or reads files, and the page has none"
    } else if method.starts_with("host.") || method.starts_with("live.") {
        "it reads the native host (its process, threads or sockets)"
    } else {
        "the page answers only what docs/extensions/agent/agent-api.md, \"The browser game\", lists"
    };
    format!("{method} is not available in the browser game: {what}")
}

/// The browser's gate (`agent::Agent::set_gate`): `Ok` for a method the
/// page answers, else why not.
pub fn browser_gate(method: &str) -> Result<(), String> {
    if METHODS.contains(&method) || GROUPS.iter().any(|g| method.starts_with(g)) {
        Ok(())
    } else {
        Err(why(method))
    }
}

/// What `h2rt_agent_serve` leaves in the result buffer for the worker: one
/// record a line, `<id> <line>` for a line to connection `id` and `<id>`
/// alone for a connection the agent dropped. The agent's lines are JSON on
/// one line, so a newline only ever ends a record.
pub fn encode<'a>(out: impl IntoIterator<Item = (u32, Option<&'a str>)>) -> String {
    let mut s = String::new();
    for (id, line) in out {
        s.push_str(&id.to_string());
        if let Some(line) = line {
            s.push(' ');
            s.push_str(line.trim_end_matches(['\n', '\r']));
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_lets_through_the_browsers_methods() {
        for m in [
            "session.status",
            "session.wait",
            "world.query",
            "input.pad",
            "sim.players",
            "ui.stack",
            "hs.eval",
            "bots.add",
            "profile.trips",
            "profile.faults",
            "profile.stores",
            "profile.counters",
            "profile.capture",
            "profile.gpu",
            "render.stats",
            "render.first_person",
            "render.view",
            "render.view.live",
            "render.flycam",
            "sim.mount",
            "sim.state.set",
            "world.object.delete",
            "world.placement.edit",
        ] {
            assert_eq!(browser_gate(m), Ok(()), "{m}");
        }
    }

    #[test]
    fn the_gate_refuses_the_rest_with_why() {
        for (m, says) in [
            ("session.pause", "step loop"),
            ("session.step", "step loop"),
            ("render.capture", "GPU readbacks"),
            ("state.save", "snapshots"),
            ("input.record", "files"),
            ("profile.sample.start", "files"),
            ("host.metrics", "native host"),
            ("edit.overlay", "\"The browser game\""),
        ] {
            let why = browser_gate(m).unwrap_err();
            assert!(why.starts_with(&format!("{m} is not available in the browser game: ")), "{why}");
            assert!(why.contains(says), "{m}: {why}");
        }
    }

    #[test]
    fn records_are_one_a_line() {
        let text = encode([(3, Some("{\"id\":1}\n")), (12, None), (3, Some("{\"id\":2}"))]);
        assert_eq!(text, "3 {\"id\":1}\n12\n3 {\"id\":2}\n");
        assert_eq!(encode([]), "");
    }
}
