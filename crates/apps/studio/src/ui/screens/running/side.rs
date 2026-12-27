//! The panes round the objects and the passes: the game's session, what it
//! holds in memory, and the object that is picked.

use std::time::Instant;

use dear_imgui_rs::Ui;
use serde_json::Value;

use super::{Does, GO, TAG, instead, lacks, old, say};
use crate::play::engine::live::{Live, Selected, State, Which, bytes, span};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{button, fact, opens, says, words_in};
use crate::ui::shell::Cx;

/// What stands for a value the game did not give.
fn or_dash<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "-".to_owned(), |v| v.to_string())
}

/// A count or a size the game names, by its name.
fn census(name: &str, v: f64) -> String {
    if name.ends_with("_bytes") { bytes(v.max(0.0) as u64) } else { format!("{v}") }
}

/// A name as the game writes it, in words.
fn words_of(name: &str) -> String {
    name.strip_suffix("_bytes").unwrap_or(name).replace(['_', '.'], " ")
}

/// How far something is, on a line under its words.
fn along(ui: &Ui, part: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    feedback::progress(ui, w.max(1.0), Some(part));
    end_at(ui, [x, y + 3.0 * space::ICON]);
}

/// How full something is, with a word on it once there is little room left.
fn full(ui: &Ui, part: f32) {
    along(ui, part);
    if let Some((level, words)) = nearly(part) {
        says(ui, level, &words);
    }
}

fn nearly(part: f32) -> Option<(Level, String)> {
    let level = match part {
        p if p >= 0.9 => Level::Error,
        p if p >= 0.7 => Level::Warning,
        _ => return None,
    };
    Some((level, format!("{:.0}% of it is in use", part * 100.0)))
}

/// One field of an object, on one line.
fn field(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) if a.len() <= 4 && a.iter().all(Value::is_number) => a
            .iter()
            .map(|n| n.as_f64().map_or_else(|| n.to_string(), |f| format!("{f:.2}")))
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

/// The picked object's line before it is read. It says "Reading" only
/// while a read is asked or under way, never of one that is not coming.
fn unread(live: &Live) -> &'static str {
    let gate = live.gate(Which::Objects);
    if gate.in_flight() || gate.dirty {
        "Reading the object"
    } else if live.hold {
        "It was not read: Hold is on. H reads the game again"
    } else {
        "The game did not say. It is asked again every second"
    }
}

pub(super) struct Side {
    level: bool,
    process: bool,
    code: bool,
    players: bool,
    used: bool,
    arrays: bool,
    gpu: bool,
    probes: bool,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            level: true,
            process: true,
            code: true,
            players: true,
            used: true,
            arrays: true,
            gpu: true,
            probes: false,
        }
    }
}

impl Side {
    /// The game's level, process, code and players.
    pub(super) fn session(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        cx.app.pairing.engine_live.want(Which::Session);
        let now = Instant::now();
        if let Some(it) = instead(cx.app, Which::Session, now) {
            say(ui, "running-no-session", &it, false, cx.room);
            return None;
        }
        let said = lacks(cx.app, Which::Session);
        let at = cx.app.pairing.resolver.current().map(|s| (s.origin.name(), s.endpoint.to_string()));
        let live = &cx.app.pairing.engine_live;
        let s = live.session.as_ref()?;
        scroll(ui, "##running-session", cx.room, || {
            for (level, words) in &said {
                says(ui, *level, words);
            }
            if let Some(words) = live.gate(Which::Session).answered.and_then(|at| old(at, now)) {
                says(ui, Level::Warning, &words);
            }
            let line = |id: &str, name: &str, does: &str, value: String| {
                fact(ui, &format!("running-{id}"), name, does, &value)
            };
            if opens(ui, "running-level", "Level", s.map.as_deref().unwrap_or(""), &mut self.level) {
                line("map", "Level", "The level the game has loaded", or_dash(s.map.as_deref()));
                line("mode", "Mode", "Campaign, multiplayer or the menus", or_dash(s.mode.as_deref()));
                let phase = match (s.phase.as_deref(), s.paused) {
                    (Some(p), Some(true)) => format!("{p}, paused"),
                    (p, _) => or_dash(p),
                };
                line("phase", "Phase", "What the game is doing", phase);
                line("tick", "Tick", "Ticks simulated since it started, 30 a second", or_dash(s.tick));
                line(
                    "since",
                    "On this level",
                    "How long the level has run",
                    s.map_ticks.map_or_else(|| "-".to_owned(), |t| span(t * 1000 / 30)),
                );
                if let Some((stage, part)) = &s.load {
                    line("load", "Loading", "The level that is on its way", format!("{stage}, {:.0}%", part * 100.0));
                    along(ui, *part as f32);
                }
                line("loads", "Loads ended", "Levels loaded since it started", or_dash(s.loads));
            }
            if opens(ui, "running-process", "Process", "", &mut self.process) {
                if let Some((origin, endpoint)) = &at {
                    let does = "Whether Studio started it or connected to it, and where it answers";
                    line("at", "Game", does, format!("{origin}, at {endpoint}"));
                }
                line("pid", "Process id", "The number this Mac knows it by", or_dash(s.pid));
                let window = s.windowed.map_or_else(
                    || "-".to_owned(),
                    |w| (if w { "Yes" } else { "None: it draws no picture here" }).to_owned(),
                );
                line("window", "Window", "Whether it has one of its own", window);
                line("uptime", "Up for", "How long it has run", s.uptime_ms.map_or_else(|| "-".to_owned(), span));
                line(
                    "footprint",
                    "Memory",
                    "What the whole process holds",
                    s.footprint.map_or_else(|| "-".to_owned(), bytes),
                );
                line(
                    "fps",
                    "Frame rate",
                    "Frames shown a second",
                    s.fps.map_or_else(|| "-".to_owned(), |f| format!("{f:.1} fps")),
                );
                line("present", "Frames shown", "Since it started", or_dash(s.present));
                line("protocol", "Protocol", "The version of the agent API it speaks", or_dash(s.protocol));
            }
            if opens(ui, "running-code", "Game code", s.tier.as_deref().unwrap_or(""), &mut self.code) {
                line(
                    "tier",
                    "Tier",
                    "How its code was built: clang is the one players run",
                    or_dash(s.tier.as_deref()),
                );
                line("build", "Build", "The build's own stamp", or_dash(s.build.as_deref()));
                let does = "The build that takes over once it is ready, for a game started on a quicker one";
                line(
                    "background",
                    "Full-speed build",
                    does,
                    s.background.clone().unwrap_or_else(|| "None under way".to_owned()),
                );
            }
            let count = s.players.as_ref().map_or_else(String::new, |p| p.len().to_string());
            if opens(ui, "running-players", "Players", &count, &mut self.players) {
                match &s.players {
                    None => words_in(ui, "They are read once the level has loaded"),
                    Some(p) if p.is_empty() => words_in(ui, "No one plays"),
                    Some(p) => {
                        for (n, name) in p.iter().enumerate() {
                            crate::ui::kit::row::Row::new(&format!("running-player-{n}"), name)
                                .list()
                                .icon(Icon::Players)
                                .does("Plays in this game")
                                .show(ui);
                        }
                    }
                }
            }
        });
        None
    }

    /// What the process, its fixed arrays and its pictures take.
    pub(super) fn memory(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let now = Instant::now();
        let live = &mut cx.app.pairing.engine_live;
        live.want(Which::Objects);
        live.want(Which::Rendering);
        let ready = |w| cx.app.pairing.engine_live.state(w) == State::Ready;
        if !ready(Which::Objects)
            && !ready(Which::Rendering)
            && let Some(it) = instead(cx.app, Which::Objects, now)
        {
            say(ui, "running-no-memory", &it, false, cx.room);
            return None;
        }
        let gpu_said = lacks(cx.app, Which::Rendering);
        let live = &cx.app.pairing.engine_live;
        let aged = |at: Instant| {
            if let Some(words) = old(at, now).filter(|_| !live.hold) {
                words_in(ui, &words);
            }
        };
        scroll(ui, "##running-memory", cx.room, || {
            let memory = live.objects.memory.as_ref();
            let held = memory.map_or_else(String::new, |m| bytes(m.value.footprint));
            if opens(ui, "running-used", "Process", &held, &mut self.used) {
                match memory {
                    None => words_in(ui, "The game does not say what it holds"),
                    Some(m) => {
                        let v = &m.value;
                        let of = v.fraction().map(|(part, what)| {
                            let limit = match what {
                                "soft limit" => v.soft,
                                "hard limit" => v.hard,
                                _ => v.peak,
                            };
                            (part, format!("{} of {}, its {what}", bytes(v.footprint), bytes(limit)))
                        });
                        let value = of.as_ref().map_or_else(|| bytes(v.footprint), |(_, words)| words.clone());
                        fact(ui, "running-held", "In use", "What the whole process holds, and the most it may", &value);
                        if let Some((part, _)) = of {
                            full(ui, part);
                        }
                        fact(ui, "running-peak", "At most", "The most it has held", &bytes(v.peak));
                        if let Some(g) = v.growth_per_min {
                            let sign = if g < 0.0 { "-" } else { "+" };
                            fact(
                                ui,
                                "running-growth",
                                "A minute",
                                "How fast it grows",
                                &format!("{sign}{}", bytes(g.abs() as u64)),
                            );
                        }
                        if let Some(u) = v.uptime_ms {
                            fact(
                                ui,
                                "running-watched",
                                "Watched for",
                                "How long its memory has been measured",
                                &span(u),
                            );
                        }
                        aged(m.at);
                    }
                }
            }
            if opens(ui, "running-arrays", "Data arrays", "", &mut self.arrays) {
                match live.objects.pools.as_ref() {
                    None => words_in(ui, "The game does not say how full its arrays are"),
                    Some(p) => {
                        for pool in &p.value {
                            let used = pool.used.map_or_else(|| "not made".to_owned(), |u| u.to_string());
                            let value = pool.capacity.map_or_else(|| used.clone(), |c| format!("{used} of {c}"));
                            let does = "How many are in use, of the most the game can have";
                            fact(ui, &format!("running-array-{}", pool.name), &words_of(&pool.name), does, &value);
                            if let Some(part) = pool.fraction() {
                                full(ui, part);
                            }
                        }
                        aged(p.at);
                    }
                }
            }
            let gpu = live.rendering.as_deref().unwrap_or_default();
            if opens(ui, "running-gpu", "On the GPU", "", &mut self.gpu) {
                for (level, words) in &gpu_said {
                    says(ui, *level, words);
                }
                if gpu.is_empty() {
                    words_in(ui, "The game named nothing it holds there");
                }
                for (name, value) in gpu {
                    fact(ui, &format!("running-gpu-{name}"), &words_of(name), name, &census(name, *value));
                }
            }
            if let Some(m) = memory.filter(|m| !m.value.probes.is_empty()) {
                let probes = &m.value.probes;
                if opens(ui, "running-probes", "Counts of its parts", &probes.len().to_string(), &mut self.probes) {
                    for (name, value) in probes {
                        fact(ui, &format!("running-probe-{name}"), &words_of(name), name, &census(name, *value));
                    }
                }
            }
        });
        None
    }

    /// The Properties of the object that is picked. It stays picked through
    /// searches and pages, and says so when it has left the level.
    pub(super) fn object(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let live = &cx.app.pairing.engine_live;
        let Some(id) = live.query.selected.clone() else {
            feedback::empty(
                ui,
                "running-no-object",
                Icon::Crate,
                "No object is picked",
                "Press one in the list",
                None,
                cx.room,
            );
            return None;
        };
        let mut asked = None;
        scroll(ui, "##running-object", cx.room, || {
            fact(ui, "object-id", "Id", "What the agent API calls it", &id);
            match live.objects.selected.as_ref() {
                None => words_in(ui, unread(live)),
                Some(p) => {
                    if !live.hold
                        && let Some(words) = old(p.at, Instant::now())
                    {
                        words_in(ui, &words);
                    }
                    match &p.value {
                        Selected::Gone => says(ui, Level::Warning, "It has left the level, or another took its place"),
                        Selected::Object(object) => {
                            for (name, value) in
                                object.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != "id")
                            {
                                let value = field(value);
                                let does = if value.len() > 24 { value.as_str() } else { "As the game holds it now" };
                                fact(ui, &format!("object-{name}"), &words_of(name), does, &value);
                            }
                        }
                    }
                }
            }
            let [x, y] = ui.cursor_screen_pos();
            end_at(ui, [x, y + size::ROW * 0.5]);
            let acts = [
                Button::new("object-go", "Go to it", GO).icon(Icon::Target).key(Bound::Own("J")),
                Button::new("object-tag", "Open its tag", TAG).icon(Icon::Crate).key(Bound::Own("T")),
                Button::new("object-leave", "Let it go", "Its values are no longer read from the game")
                    .key(Bound::Own("Esc")),
            ];
            for (act, does) in acts.into_iter().zip([Does::Go { tag: false }, Does::Go { tag: true }, Does::Leave]) {
                if button(ui, act) {
                    asked = Some(does);
                }
            }
        });
        asked
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::play::engine::live::{Answer, Job};

    /// Held, an object that is picked is still read, and its line says
    /// "Reading" only while that read is asked or under way: one that
    /// answered without the object says why, never "Reading" for ever.
    #[test]
    fn the_picked_line_says_reading_only_while_a_read_is_coming() {
        let nowhere = agent_proto::Endpoint::Unix(
            std::env::temp_dir().join(format!("h2e-objects-held-{}.sock", std::process::id())),
        );
        let mut live = Live::default();
        live.select(Some("weapon.e0000002".into()));
        live.hold = true;
        assert_eq!(unread(&live), "Reading the object", "asked");
        live.want(Which::Objects);
        live.pump(Some((1, nowhere)), Instant::now());
        assert!(live.gate(Which::Objects).in_flight(), "held, the object is read");
        assert_eq!(unread(&live), "Reading the object", "under way");
        let page = json!({"at": {"tick": 9}, "total": 0, "offset": 0, "more": false, "objects": []});
        live.answer_for_test(
            1,
            Job::Objects(live.query.clone()),
            vec![Answer { method: "world.query", result: Ok(page) }],
        );
        assert!(live.objects.selected.is_none(), "the answer held no world.object");
        assert!(unread(&live).contains("Hold is on"));
        live.hold = false;
        assert!(unread(&live).contains("did not say"));
    }

    #[test]
    fn names_and_values_read_as_words() {
        assert_eq!(words_of("native.decoded_image_bytes"), "native decoded image");
        assert_eq!(
            (census("a_bytes", 1_048_576.0), census("pipelines", 40.0)),
            ("1.0 MiB".to_owned(), "40".to_owned())
        );
        assert_eq!(field(&json!([1.0, 2.0, 3.5])), "1.00, 2.00, 3.50");
        assert_eq!(field(&json!({"a": 1})), "{\"a\":1}");
        assert!(nearly(0.69).is_none());
        assert_eq!(nearly(0.7).map(|n| n.0), Some(Level::Warning));
        assert_eq!(nearly(0.93), Some((Level::Error, "93% of it is in use".to_owned())));
    }
}
