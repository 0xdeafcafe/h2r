//! A fake game for the sections' tests: it answers each agent method the
//! way the host does (the formats the methods really return, read from
//! their implementations, not from a guess), and keeps the calls it got.

use serde_json::{Value, json};

use crate::model::{Answer, Call, Row, Section};

pub struct Game {
    pub calls: Vec<Call>,
    /// `sim.session`'s kind: `local`, `coop_host`, ...
    pub kind: &'static str,
    /// `session.status`' `at.mode`.
    pub mode: &'static str,
    pub god: bool,
    pub speed: f64,
    pub cheats_refused: Option<String>,
    /// `bump_possession`'s own refusal.
    pub bump_refused: Option<String>,
    /// `jetpack`'s value.
    pub jetpack: bool,
    /// Every simulation cheat's own refusal (a co-op session's), as the game
    /// gives it to each by its reach.
    pub simulation_refused: Option<String>,
    /// Only the commands' refusal (a networked host's: it keeps the simulation
    /// cheats, and nothing replicates a command to the guests).
    pub commands_refused: Option<String>,
    /// `cheat.list` also lists the classic switches that came last
    /// (`super_jump`, `valhalla`, `chevy`, `omnipotent`).
    pub late_switches: bool,
    /// `edit.tags` also lists a tag for every item of every Drop Objects
    /// submenu (its real group and name), as a map that has them all would.
    pub every_drop_tag: bool,
    pub snapshots: Vec<&'static str>,
    pub with_players: bool,
    pub frame_stats: bool,
    /// `game.code`: clang's background build has finished.
    pub code_ready: bool,
    /// `host.pause`'s window pause.
    pub paused: bool,
    /// `session.methods` lists `sandbox.apply` (the game serves store levels).
    pub sandbox_reload: bool,
    /// `sandbox.apply`'s refusal: the store cannot build the level in the
    /// sandbox the settings name.
    pub sandbox_refusal: Option<String>,
    /// `render.flycam`'s free camera.
    pub flycam: bool,
    /// `render.sun`'s clock: the time of day in hours, and its speed.
    pub sun_time: Option<f64>,
    pub sun_speed: f64,
}

impl Default for Game {
    fn default() -> Self {
        Game {
            calls: Vec::new(),
            kind: "local",
            mode: "campaign",
            god: false,
            sun_time: None,
            sun_speed: 0.0,
            speed: 1.0,
            cheats_refused: None,
            bump_refused: None,
            jetpack: false,
            simulation_refused: None,
            commands_refused: None,
            late_switches: false,
            every_drop_tag: false,
            snapshots: vec!["quick", "before_the_bridge"],
            with_players: true,
            frame_stats: true,
            code_ready: false,
            paused: false,
            sandbox_reload: true,
            sandbox_refusal: None,
            flycam: false,
        }
    }
}

const WRITE_REFUSED: &str = "a co-op (synchronous) session: a host write desyncs the guests and \
                             trips the sim hash; drive the player with pads instead";

impl Game {
    pub fn call(&mut self, c: &Call) -> Result<Value, String> {
        self.calls.push(c.clone());
        let p = &c.params;
        match c.method.as_str() {
            "session.status" => Ok(json!({
                "at": {"tick": 5412, "ticks": 5400, "activation": 2, "map_ticks": 900,
                       "present": 7000, "map": "coagulation", "mode": self.mode,
                       "phase": "gameplay", "paused": false, "boundary": "tick"},
                "protocol": 1, "fps": 29.97, "controller": false, "claimed": false,
            })),
            // game::game_code::GameCode::answer, on the fast tier.
            "game.code" => {
                let ready = self.code_ready;
                Ok(json!({
                    "tier": "fast", "full_speed": false,
                    "module": "/tmp/h2boot/fast/libh2game.dylib",
                    "stamp": "xbe 1f2e generator 9a8b abi 7",
                    "background": {
                        "state": if ready { "ready" } else { "building" },
                        "log": "/tmp/h2boot/clang-build.log",
                        "elapsed_s": 230, "typical_s": 900,
                        "step": if ready { "clang (O1): 965 compiled, 42 reused" } else { "emit: 2.6s, 18662 owners" },
                    },
                    "restart": {
                        "ok": ready,
                        "why": (!ready).then_some("the full-speed version is still building"),
                    },
                }))
            }
            "sim.session" => {
                let coop = self.kind == "coop_host";
                Ok(json!({
                    "kind": self.kind, "sim_mode": 1, "writes": !coop,
                    "why": coop.then_some(WRITE_REFUSED),
                }))
            }
            "sim.view" => {
                let players = if self.with_players {
                    json!({
                        "1": {"id": "player.1", "kind": "player", "pos": [36.7, -80.8, 1.7],
                              "forward": [0.0, 1.0, 0.0], "yaw": 90.0, "pitch": 0.0,
                              "name": "afr", "local_user": 0, "team": 0,
                              "health": 1.0, "shield": 1.0},
                        "2": {"id": "player.2", "kind": "player", "pos": [40.0, -70.0, 1.7],
                              "forward": [-1.0, 0.0, 0.0], "yaw": 180.0, "name": "clanker 1"},
                    })
                } else {
                    json!({})
                };
                Ok(json!({"at": {"tick": 5412}, "player": players}))
            }
            "edit.tags" => {
                let group = p["group"].as_str().unwrap_or("");
                let mut all: Vec<(String, String, String)> = [
                    ("0xe1230045", "weap", "objects\\weapons\\rifle\\battle_rifle\\battle_rifle"),
                    ("0xe1230046", "weap", "objects\\weapons\\pistol\\magnum\\magnum"),
                    ("0xe2000001", "vehi", "objects\\vehicles\\warthog\\warthog"),
                    ("0xe2000002", "vehi", "objects\\vehicles\\scorpion\\scorpion"),
                    ("0xe3000001", "scen", "scenery\\barrel\\barrel"),
                    ("0xe4000001", "eqip", "objects\\weapons\\grenade\\frag_grenade\\frag_grenade"),
                    ("0xe5000001", "bipd", "objects\\characters\\masterchief\\masterchief"),
                ]
                .map(|(t, g, n)| (t.to_owned(), g.to_owned(), n.to_owned()))
                .into();
                if self.every_drop_tag {
                    for it in super::drop::SUBMENUS.iter().flat_map(|s| s.items) {
                        if !all.iter().any(|t| t.1 == it.group && t.2 == it.name) {
                            let datum = format!("0xe6{:06x}", all.len());
                            all.push((datum, it.group.to_owned(), it.name.to_owned()));
                        }
                    }
                }
                let tags: Vec<Value> = all
                    .iter()
                    .filter(|t| group.is_empty() || t.1 == group)
                    .map(|t| {
                        json!({"tag": t.0, "group": t.1, "name": t.2,
                               "address": "0x10000000", "size": 64, "defined": true})
                    })
                    .collect();
                Ok(json!({"scenario": "0xe0000000", "names": true,
                          "total": tags.len(), "tags": tags}))
            }
            "sim.give" | "sim.spawn" | "sim.state.set" => {
                if self.kind == "coop_host" {
                    return Err(WRITE_REFUSED.into());
                }
                let tag = p["weapon"].as_str().or(p["tag"].as_str());
                Ok(json!({"player": p["player"], "object": "e2000003",
                          "weapon": {"tag": tag, "group": "weap", "name": "objects\\weapons\\rifle\\battle_rifle\\battle_rifle"},
                          "tag": {"tag": tag, "group": "vehi", "name": "objects\\vehicles\\warthog\\warthog"},
                          "held": true, "mode": 2}))
            }
            "cheat.list" => {
                let mut v = json!({"refused": self.cheats_refused, "cheats": [
                {"name": "god", "label": "God mode", "about": "no damage", "refused": null,
                 "kind": "bool", "value": self.god},
                {"name": "infinite_ammo", "label": "Infinite ammo", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                {"name": "bottomless_clip", "label": "Bottomless clip", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                {"name": "game_speed", "label": "Game speed", "about": "", "refused": null,
                 "kind": "choice", "value": self.speed,
                 "choices": [{"value": 0.5, "label": "0.5x"}, {"value": 1.0, "label": "1x"},
                             {"value": 2.0, "label": "2x"}]},
                {"name": "fly", "label": "Fly", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                {"name": "noclip", "label": "Noclip", "about": "", "refused": null,
                 "kind": "bool", "value": true},
                {"name": "hide_hud", "label": "Hide HUD", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                {"name": "ai_off", "label": "AI off", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                {"name": "hidden", "label": "Hidden from AI", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                // The original debug build's: all but all_vehicles and all_powerups,
                // which this game does not list.
                {"name": "teleport_to_camera", "label": "Teleport to camera", "about": "", "refused": null,
                 "kind": "action", "value": false},
                {"name": "bump_possession", "label": "Bump possession", "about": "",
                 "refused": self.bump_refused, "kind": "bool", "value": false},
                {"name": "jetpack", "label": "Jetpack", "about": "", "refused": null,
                 "kind": "bool", "value": self.jetpack},
                {"name": "medusa", "label": "Medusa", "about": "", "refused": null,
                 "kind": "bool", "value": false},
                {"name": "active_camouflage", "label": "Active camouflage", "about": "", "refused": null,
                 "kind": "action", "value": false},
                {"name": "reflexive_damage_effects", "label": "Reflexive damage", "about": "",
                 "refused": null, "kind": "bool", "value": false},
                {"name": "all_weapons", "label": "All weapons", "about": "", "refused": null,
                 "kind": "action", "value": false},
            ]});
                let cheats = v["cheats"].as_array_mut().expect("a list");
                if self.late_switches {
                    for (name, label) in [
                        ("super_jump", "Super jump"),
                        ("valhalla", "Valhalla"),
                        ("chevy", "Chevy"),
                        ("omnipotent", "Omnipotent"),
                    ] {
                        cheats.push(json!({"name": name, "label": label, "about": "", "refused": null,
                                           "kind": "bool", "value": false}));
                    }
                }
                // Each cheat says what it reaches, as the game's list does.
                for c in cheats.iter_mut() {
                    let reach = match c["name"].as_str() {
                        Some("game_speed") => "clock",
                        Some("hide_hud") => "local",
                        // The one-shots: what makes, gives or moves objects.
                        Some("teleport_to_camera" | "active_camouflage" | "all_weapons" | "all_vehicles" | "all_powerups") => "command",
                        _ => "simulation",
                    };
                    c["reach"] = json!(reach);
                    if c["refused"].is_null() {
                        // A command is refused wherever a simulation cheat is, and
                        // by a host as well.
                        c["refused"] = match reach {
                            "simulation" => json!(self.simulation_refused),
                            "command" => json!(self.simulation_refused.as_ref().or(self.commands_refused.as_ref())),
                            _ => Value::Null,
                        };
                    }
                }
                Ok(v)
            }
            "cheat.set" => Ok(json!({})),
            "state.list" => Ok(json!({"dir": "/cache/snapshots", "snapshots": self.snapshots.iter().map(|n| json!({
                "name": n, "bytes": 52_428_800u64, "tick": 4000, "presents": 5000,
                "notes": {"map": "coagulation", "mode": "campaign"},
            })).collect::<Vec<_>>()})),
            // agent_proto::method::METHODS: a list of names.
            "session.methods" => {
                let mut m = vec!["session.status", "sim.session", "settings.list", "map.reload"];
                if self.sandbox_reload {
                    m.push("sandbox.apply");
                }
                Ok(json!(m))
            }
            // agent_proto::sim::MapReloadResult, with the sandbox.
            "sandbox.apply" => match &self.sandbox_refusal {
                Some(why) => Err(why.clone()),
                None => Ok(json!({"queued": true, "map": "coagulation", "activation": 3,
                                  "sandbox": "halo1"})),
            },
            "state.save" | "state.load" | "map.reload" | "game.menu" => {
                Ok(json!({"name": p["name"], "queued": true, "map": "coagulation"}))
            }
            "maps.test.list" => Ok(json!({"recipes": [], "maps": [
                {"name": "bridge-rig", "base": "coagulation", "state": "ready", "dir": "/maps/bridge-rig"},
                {"name": "half-built", "base": "zanzibar", "state": "building", "dir": "/maps/half"},
                {"name": "broken", "base": "lockout", "state": "failed", "dir": "/maps/b", "error": "no BSP"},
            ]})),
            "maps.test.load" => Ok(json!({"name": p["name"], "queued": true})),
            // agent_proto::host_pause::PauseState.
            "host.pause" => {
                if let Some(on) = p["on"].as_bool() {
                    self.paused = on;
                }
                Ok(json!({"paused": self.paused, "held": self.paused, "tick": 5412}))
            }
            // agent_proto_render::FlycamReply.
            "render.flycam" => {
                if let Some(on) = p["on"].as_bool() {
                    self.flycam = on;
                }
                if self.flycam {
                    Ok(json!({"on": true, "speed": 1.0, "eye": [10.0, 20.0, 30.0],
                              "yaw": std::f64::consts::FRAC_PI_2, "pitch": 0.0, "fov": 70.0}))
                } else {
                    Ok(json!({"on": false, "speed": 1.0}))
                }
            }
            // native_render::sun_live::answer.
            "render.sun" => {
                if !p["speed"].is_null() {
                    self.sun_speed = p["speed"].as_f64().ok_or("speed is clock hours a game second")?;
                }
                if p.get("time").is_some() {
                    self.sun_time = p["time"].as_f64();
                }
                Ok(json!({"tag": {"yaw": -50.0, "pitch": 35.0}, "live": {
                    "yaw": -50.0, "pitch": 35.0, "scale": 1.0, "sweeping": false,
                    "time": self.sun_time, "speed": self.sun_speed, "orbit_day": 0.0, "light": null,
                }}))
            }
            // native_render::debug_mode::mode_call.
            "render.mode" => Ok(json!({"mode": "lit", "projection": "full", "modes": [
                {"name": "lit", "projection": "full", "about": ""},
                {"name": "wireframe", "projection": "preview", "about": ""},
                {"name": "lights", "projection": "lighting_art", "about": "", "why": "not drawn here"},
            ]})),
            // agent::sim's sim.bsps and sim.bsp.switch.
            "sim.bsps" => Ok(json!({"loaded": 1, "active": 1, "count": 3})),
            "sim.bsp.switch" => {
                if self.kind == "coop_host" {
                    return Err(WRITE_REFUSED.into());
                }
                Ok(json!({"from": 1, "to": p["bsp"], "bsp": p["bsp"]}))
            }
            "cinematic.skip" => Ok(json!({"skipped": true})),
            // game_render::lightmap_state::state.
            "lighting.state" => Ok(json!({
                "bsps": [
                    {"map": "ascension", "bsp": 0, "source": "bundle", "why": "", "tier": "final"},
                    {"map": "ascension", "bsp": 1, "source": "stale", "why": "the recipe changed", "tier": "standard"},
                ],
            })),
            "host.step" => {
                if !self.paused {
                    return Err("not paused: host.pause {\"on\": true} first".into());
                }
                let ticks = p["ticks"].as_u64().unwrap_or(1);
                Ok(json!({"paused": true, "held": true, "tick": 5412 + ticks, "stepped": ticks}))
            }
            // agent_proto::game_load::Levels and Loaded.
            "game.levels" => Ok(json!({
                "campaign": [
                    {"name": "03a_oldmombasa", "scenario": "scenarios\\solo\\03a_oldmombasa\\03a_oldmombasa"},
                ],
                "multiplayer": [
                    {"name": "coagulation", "scenario": "scenarios\\multi\\coagulation\\coagulation"},
                    {"name": "lockout", "scenario": "scenarios\\multi\\lockout\\lockout"},
                ],
                "difficulties": ["easy", "normal", "heroic", "legendary"],
                "variants": ["slayer", "oddball", "juggernaut", "king", "ctf", "assault", "territories"],
            })),
            "game.load" => Ok(json!({
                "name": p["scenario"], "scenario": p["scenario"], "kind": "multiplayer",
                "check": true, "queued": true,
            })),
            // agent_proto::sim::Mark and sim.state.set's teleport result.
            "player.mark" => Ok(json!({
                "slot": p["slot"].as_str().unwrap_or("quick"), "player": "player.1",
                "pos": [36.7, -80.8, 1.7], "yaw": 90.0, "pitch": 0.0,
                "map": "coagulation", "slots": ["quick"],
            })),
            "player.recall" => Ok(json!({
                "slot": "quick", "player": "player.1", "wrote": true, "teleport": true,
                "session": "local",
            })),
            // agent_proto::host_shot::Shot.
            "host.screenshot" => Ok(json!({
                "path": "/shots/h2-123.png", "width": 1280, "height": 960,
            })),
            "perf.overlay" => Ok(json!({"on": true})),
            "profile.counters" if !self.frame_stats => {
                Err("no frames in the frame-stats window yet".into())
            }
            "profile.counters" => Ok(json!({
                "at": {"tick": 5412}, "frames": 150, "fps": 29.97,
                "p50_ms": 33.3, "p99_ms": 41.26, "max_ms": 80.5,
                "phase_ms": {"cpu": 20.1, "decode": 1.2, "encode": 3.4, "submit": 0.5,
                             "gpu-wait": 6.0, "pace": 25.0, "render-wait": 2.2, "d3d": 4.4},
                "counts": {"draws": 1100.0, "passes": 12.0},
            })),
            "profile.capture" => Ok(json!({
                "at": {"tick": 5800}, "ticks": 300, "complete": true, "frames": 300,
                "wall_ms": 10000.0, "fps": 30.0,
                "frame_ms": {"mean": 33.3, "p50": 33.2, "p95": 36.0, "p99": 41.0, "max": 60.0, "total": 9990.0},
                "csv": "/cache/captures/a.csv",
            })),
            "debug.views" => Ok(json!({"views": [
                {"name": "hitboxes", "label": "Hitboxes", "on": false},
            ], "range": 48, "trace_ticks": 30})),
            "render.toggle" => Ok(json!({"toggles": [
                {"name": "overrides", "on": true, "default": true, "about": "all overrides"},
                {"name": "fog", "on": false, "default": false, "about": ""},
                {"name": "pass.first_person", "on": true, "default": true, "about": "first-person weapon"},
                {"name": "pass.sky", "on": true, "default": true, "about": "the sky"},
                {"name": "pass.fog", "on": true, "default": true, "about": "atmospheric fog"},
            ]})),
            "render.param" => Ok(json!({"params": [
                {"name": "gain", "value": 1.0, "default": 1.0, "about": "x.wgsl"},
            ]})),
            "settings.list" => {
                let prefix = p["prefix"].as_str().unwrap_or("");
                let all = vec![
                    json!({"key": "graphics.fov", "label": "Field of view", "help": "degrees",
                           "apply": "live", "scope": "view", "kind": "int", "min": 60, "max": 120,
                           "steps": [{"value": 60, "label": "60"}, {"value": 70, "label": "70"}],
                           "value": 70, "running": 70, "pending": false}),
                    json!({"key": "graphics.resolution", "label": "Resolution", "help": "",
                           "apply": "restart", "scope": "host", "kind": "resolution", "value": 1}),
                    json!({"key": "controls.aim_assist", "label": "Aim assist", "help": "",
                           "apply": "live", "scope": "sim", "kind": "bool", "value": true}),
                    json!({"key": "coop.max_players", "label": "Max players", "help": "",
                           "apply": "next_map", "scope": "sim", "kind": "int", "min": 2, "max": 4,
                           "value": 4}),
                    json!({"key": "skulls.envy", "label": "Envy", "help": "campaign skull",
                           "apply": "next_map", "scope": "sim", "kind": "bool", "value": false}),
                    json!({"key": "game.sandbox", "label": "Sandbox", "help": "",
                           "apply": "live", "scope": "sim", "kind": "choice", "value": 0,
                           "choices": [{"value": 0, "label": "Native"}, {"value": 1, "label": "Halo 1"}]}),
                    json!({"key": "superbounce.fall_assist", "label": "Fall assist", "help": "",
                           "apply": "live", "scope": "sim", "kind": "bool", "value": false,
                           "locked": "env"}),
                    json!({"key": "brand_new.thing", "label": "Brand new", "help": "",
                           "apply": "live", "scope": "host", "kind": "bool", "value": false}),
                ];
                // game_core::appearance::DEFS, with two of each colour list's
                // choices.
                let colours = json!([{"value": 0, "name": "white", "label": "White"},
                                     {"value": 2, "name": "red", "label": "Red"}]);
                let mut all = all;
                for (key, label, help, value, choices) in [
                    ("model", "Player Model",
                     "Your multiplayer model, as a profile holds it. The game reads it when you spawn, so it changes at your next spawn; saved in settings.toml.",
                     1, json!([{"value": 0, "name": "spartan", "label": "Spartan"},
                               {"value": 1, "name": "elite", "label": "Covenant Elite"}])),
                    ("primary", "Primary Player Color",
                     "Your primary armour colour. In team games your team's colour takes its place. Your player changes at once; saved in settings.toml.",
                     2, colours.clone()),
                    ("secondary", "Secondary Player Color", "Your player changes at once.", 0, colours.clone()),
                    ("emblem_primary", "Primary Emblem Color", "Your player changes at once.", 0, colours.clone()),
                    ("emblem_secondary", "Secondary Emblem Color", "Your player changes at once.", 2, colours.clone()),
                    ("emblem_foreground", "Emblem Foreground", "Your player changes at once.", 12,
                     json!([{"value": 12, "name": "jolly_roger", "label": "Jolly Roger"}])),
                    ("emblem_background", "Emblem Background", "Your player changes at once.", 14,
                     json!([{"value": 14, "name": "circle", "label": "Circle"}])),
                ] {
                    all.push(json!({"key": format!("appearance.{key}"), "label": label, "help": help,
                                    "apply": "live", "scope": if key == "model" { "sim" } else { "view" },
                                    "kind": "choice", "value": value, "choices": choices}));
                }
                Ok(json!({"settings": all.into_iter()
                    .filter(|s| s["key"].as_str().unwrap_or("").starts_with(prefix))
                    .collect::<Vec<_>>()}))
            }
            // game_core::appearance::answer, a profile signed in and a
            // player in the game.
            "player.appearance" => Ok(json!({
                "fields": [],
                "setting": {"model": "elite", "primary": "red"},
                "profile": {"port": 0, "name": "afr", "look": {"model": "elite", "primary": "red"}},
                "live": {"player": "player.1", "look": {"model": "spartan", "primary": "red"}},
                "pending": false,
                "colours": [],
                "feature": true,
            })),
            "edit.changes" => Ok(json!({"changes": [
                {"id": 3, "group": "weap", "name": "objects\\weapons\\rifle\\battle_rifle\\battle_rifle",
                 "tag": "0xe1230045", "path": "magazines[0].rounds_loaded_maximum",
                 "old": 36, "new": 99, "stale": false, "live": true},
            ]})),
            "edit.revert" => Ok(json!({"reverted": []})),
            "render.overrides" => Ok(json!({
                "dir": "/tmp/o", "enabled": true, "overrides": [
                    {"program": "00000000000000aa", "file": "aa.wgsl", "params": [], "state": "applied"},
                    {"program": "00000000000000bb", "file": "bb.wgsl", "params": [], "state": "rejected", "error": "binding 3"},
                ], "problems": []})),
            "render.reload" => Ok(json!({"loaded": []})),
            "render.stats" => Ok(json!({"at": {"tick": 1}, "pipeline": {"frames": 12, "on": true}})),
            "features.list" => Ok(json!({"at": {"tick": 1}, "plan": [
                "feature agent: on",
                "feature lockstep: off (not requested)",
                "feature cheats: on",
                "0x00123456 game_tick: observe_before [agent:tick] -> original -> after [cheats:apply]",
                "0x00123abc entry agent:server",
                "locale: strings loaded",
                "note: 3 points placed",
                "warning: feature debug-views wanted 0x0 and lost it",
            ]})),
            m => Err(format!("no method {m}")),
        }
    }

    /// The calls made to `method`.
    pub fn made(&self, method: &str) -> Vec<Call> {
        self.calls
            .iter()
            .filter(|c| c.method == method)
            .cloned()
            .collect()
    }
}

/// The rows of `s` over `g`: each call answered, then the rows function.
pub fn rows(g: &mut Game, s: &Section) -> Vec<Row> {
    let answers: Vec<Answer> = s.calls.iter().map(|c| Some(g.call(c))).collect();
    (s.rows)(&answers)
}

/// The section with `id`.
pub fn section(id: &str) -> Section {
    super::all()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("no section {id}"))
}

/// Rows of the section `id`.
pub fn page(g: &mut Game, id: &str) -> Vec<Row> {
    rows(g, &section(id))
}

/// The row labelled `label`.
pub fn row(rows: &[Row], label: &str) -> Row {
    rows.iter()
        .find(|r| r.label == label)
        .unwrap_or_else(|| {
            panic!(
                "no row {label:?} among {:?}",
                rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>()
            )
        })
        .clone()
}
