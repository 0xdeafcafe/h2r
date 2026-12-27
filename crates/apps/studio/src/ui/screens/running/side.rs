//! The panes round the objects and the passes: the game's session, what it
//! holds in memory, and the object that is picked.

use std::time::{Duration, Instant};

use dear_imgui_rs::Ui;
use serde_json::Value;

use super::{Does, GO, TAG, instead, lacks, old, say};
use crate::app::App;
use crate::play::engine::live::{Live, Selected, State, Which, bytes, span};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::live;
use crate::ui::kit::field::Combo;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{button, fact, opens, words_in};
use crate::ui::screens::world::TEAMS;
use crate::ui::shell::Cx;

/// A line the game gave a value for; one it has not is not shown.
fn given<T: ToString>(ui: &Ui, id: &str, name: &str, does: &str, value: Option<T>) {
    if let Some(value) = value {
        fact(ui, &format!("running-{id}"), name, does, &value.to_string());
    }
}

const UNSAID: &str = "The game has not said yet";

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

/// What [`along`] takes, in points.
const ALONG: f32 = 3.0 * space::ICON;
/// Players a list has room for at the least.
const PLAYERS: usize = 4;

/// That little of something is left.
fn nearly(part: f32) -> Option<(Level, String)> {
    let level = match part {
        p if p >= 0.9 => Level::Error,
        p if p >= 0.7 => Level::Warning,
        _ => return None,
    };
    Some((level, format!("{:.0}% of it is in use", part * 100.0)))
}

/// What there is little left of in the game's memory, and how old that is.
fn pressing(live: &Live, now: Instant) -> Vec<(Level, String)> {
    let memory = live.objects.memory.as_ref();
    let arrays = live.objects.pools.as_ref();
    let mut parts: Vec<(String, f32)> = Vec::new();
    // Its own peak is no limit: it is always near that.
    let limited = memory.and_then(|m| m.value.fraction()).filter(|(_, what)| *what != "peak");
    parts.extend(limited.map(|(part, _)| ("Memory".to_owned(), part)));
    parts.extend(arrays.into_iter().flat_map(|p| &p.value).filter_map(|a| Some((words_of(&a.name), a.fraction()?))));
    let mut out: Vec<_> = parts.into_iter().filter_map(|(name, part)| nearly(part).map(|(level, words)| (level, format!("{name}: {words}")))).collect();
    let oldest = memory.map(|m| m.at).into_iter().chain(arrays.map(|p| p.at)).min();
    out.extend(oldest.filter(|_| !live.hold).and_then(|at| old(at, now)).map(|words| (Level::Warning, words)));
    out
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

/// Room for what stands under the two programs' numbers in a short pane.
const UNDER: f32 = 160.0;

/// How long a picture took.
fn took(t: Duration) -> String {
    format!("{:.1} s", t.as_secs_f32())
}

/// How many characters are put down at once.
const COUNTS: [u16; 5] = [1, 2, 4, 8, 16];

pub(super) struct Side {
    cost: bool,
    apart: bool,
    /// What is set up in the mission: folded away or not, the squad's row in
    /// what the mission named, how many of it, the team, and the projectile's
    /// row in the level's.
    setup: bool,
    squad: usize,
    count: usize,
    team: usize,
    projectile: usize,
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
            cost: true,
            apart: false,
            setup: false,
            squad: 0,
            count: 2,
            team: 0,
            projectile: 0,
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
    /// What the renderer and Studio's own game cost
    /// (docs/apps/studio/level-view.md, "What it costs"). What was not
    /// measured has no line.
    fn cost(&mut self, ui: &Ui, app: &mut App, now: Instant) {
        if !app.session.is_open() || !opens(ui, "running-cost", "Renderer and game", "", &mut self.cost) {
            return;
        }
        app.pairing.cost.read(now);
        let p = &app.pairing;
        for (id, name, side) in [("renderer", "Renderer", p.cost.renderer), ("own-game", "Game", p.cost.game)] {
            let runs = side.pid.map_or_else(|| "Not running".to_owned(), |pid| format!("Runs, process {pid}"));
            given(ui, id, name, "Whether ick runs it for this level", Some(runs));
            given(ui, &format!("{id}-memory"), "Memory", "What the whole process holds", side.memory.map(bytes));
            given(ui, &format!("{id}-first"), "First picture", "How long the level took to be there at all", side.clock.first.map(took));
            given(ui, &format!("{id}-whole"), "Whole picture", "How long it took with every texture and light in", side.clock.whole.map(took));
        }
        let own = &p.game_own;
        if p.cost.game.pid.is_none() {
            let early = own.warm_off.unwrap_or("Soon: this Mac is idle and has room");
            given(ui, "early", "Ready early", "Whether the game starts before you need it, or why not yet", Some(early));
        } else {
            given(ui, "unused", "Not used for", "It ends after a while of this, and the renderer draws on", own.unused.map(|t| span(t.as_millis() as u64)));
            given(ui, "kept", "Kept because", "Why it does not end by itself", own.kept);
        }
    }

    /// The mission that runs with no picture (docs/apps/studio/playtest.md,
    /// "A campaign level with no picture"): how far it is, how fast it goes,
    /// and a look at it in the World.
    fn apart(&mut self, ui: &Ui, app: &mut App) {
        use crate::play::apart::{Op, PACES, off};
        if !opens(ui, "running-apart", "Mission with no picture", "", &mut self.apart) {
            return;
        }
        app.apart.poll();
        let (said, runs) = (app.apart.said(), app.apart.runs());
        let mut op = None;
        if runs {
            let state = if said.answers { "Running" } else { "Starting" };
            given(ui, "apart-state", app.apart.level().unwrap_or("Level"), "It has no window, no drawing and no sound", Some(state));
            given(ui, "apart-tick", "Tick", "How far the game is, 30 to a second of its clock", said.tick);
            given(ui, "apart-speed", "Speed", "Over the last second", said.speed.map(crate::app::playtest_words::speed));
            given(ui, "apart-memory", "Memory", "What the whole process holds", app.apart.pid().and_then(mem_watch::footprint).map(bytes));
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            let on = PACES.iter().position(|(id, _)| Some(*id) == said.pace.as_deref()).unwrap_or(0);
            let names = PACES.map(|(_, name)| name);
            let room = (ui.content_region_avail()[0] - space::EDGE).max(1.0);
            let tip = Tip::new("Pace", "The most it may go at. It is the same game at any pace");
            if let Some(n) = Combo::new("running-apart-pace", tip, names[on], room).choose(ui, &names, on) {
                op = Some(Op::Pace(PACES[n].0.to_owned()));
            }
            end_at(ui, [x, y + space::ICON + size::FIELD]);
            if button(ui, Button::new("apart-look", "Look at it", "Shows everything in the World as it is at this moment").icon(Icon::Target)) {
                op = Some(Op::Look);
            }
            let (words, does) = if app.apart.follows {
                ("Leave it at that", "The last look stays in the World")
            } else {
                ("Follow it", "Looks again and again while the World shows the level")
            };
            if button(ui, Button::new("apart-follow", words, does).icon(Icon::Repeat)) {
                op = Some(Op::Follow(!app.apart.follows));
            }
            op = self.set_up(ui, app, &said).or(op);
            if button(ui, Button::new("apart-stop", "Stop it", "Ends the mission. The last look stays").icon(Icon::Stop)) {
                op = Some(Op::Stop);
            }
        } else {
            let does = "Runs the open campaign level out of sight, beside any game in the World";
            if button(ui, Button::new("apart-start", "Run it", does).icon(Icon::Play).off(off(app))) {
                op = Some(Op::Start(None));
            }
        }
        if app.apart.look.is_some() && button(ui, Button::new("apart-forget", "Put the look away", "The World shows the level as it is placed again")) {
            op = Some(Op::Forget);
        }
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);
        if let Some(why) = said.refused.as_deref().or(app.apart.over().filter(|_| !runs)) {
            words_in(ui, why);
        }
        if let Some(op) = op
            && let Err(why) = app.apart_act(op)
        {
            app.error(why);
        }
    }

    /// What can be put into the mission that runs: some of a squad, the
    /// object that is picked, or a shot. What came of it is seen in a look.
    fn set_up(&mut self, ui: &Ui, app: &App, said: &crate::play::apart::Said) -> Option<crate::play::apart::Op> {
        use crate::play::apart::{Op, Set, drop_picked, looked_at, shot_from};
        if !opens(ui, "running-apart-setup", "Put something in it", "", &mut self.setup) {
            return None;
        }
        let list = |id: &str, tip: Tip<'_>, words: &[&str], on: &mut usize| {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            let room = (ui.content_region_avail()[0] - space::EDGE).max(1.0);
            *on = (*on).min(words.len().saturating_sub(1));
            if let Some(n) = Combo::new(id, tip, words.get(*on).copied().unwrap_or("None"), room).choose(ui, words, *on) {
                *on = n;
            }
            end_at(ui, [x, y + space::ICON + size::FIELD]);
        };
        let mut op = None;
        if said.squads.is_empty() {
            if button(ui, Button::new("apart-squads", "Name its squads", "Asks the mission which squads it has").icon(Icon::Squad)) {
                op = Some(Op::Squads);
            }
        } else {
            let names: Vec<String> = said.squads.iter().map(|s| format!("{}, {}", s.name, s.character.as_deref().unwrap_or("no character"))).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            list("running-apart-squad", Tip::new("Squad", "Whose characters are put down"), &names, &mut self.squad);
            let counts = COUNTS.map(|n| crate::app::frame::plural(n.into(), "character", "characters"));
            list("running-apart-count", Tip::new("How many", "They stand round the place you look at"), &counts.each_ref().map(String::as_str), &mut self.count);
            let mut teams = TEAMS;
            teams[0] = "The squad's own team";
            list("running-apart-team", Tip::new("Team", "Put two squads of two teams near each other to see them fight"), &teams, &mut self.team);
            if button(ui, Button::new("apart-place", "Put them down", "Where the middle of the World's picture is").icon(Icon::Squad)) {
                let squad = said.squads[self.squad].index.to_string();
                let team = u16::try_from(self.team).ok().filter(|t| *t > 0);
                op = Some(Op::Set(Set::Squad { squad, count: COUNTS[self.count], at: looked_at(app), team }));
            }
        }
        let picked = drop_picked(app);
        let off = picked.as_ref().err().map(String::as_str);
        let does = "Lets a copy of it fall where the middle of the World's picture is";
        if button(ui, Button::new("apart-drop", "Drop the picked object", does).icon(Icon::Drop).off(off)) {
            op = picked.ok().map(Op::Set);
        }
        let shots: Vec<_> = app.tags.tags().iter().filter(|t| &t.group.0 == b"proj").collect();
        if !shots.is_empty() {
            let names: Vec<&str> = shots.iter().map(|t| crate::app::tag_tree::leaf(&t.name)).collect();
            list("running-apart-projectile", Tip::new("Projectile", "What is shot"), &names, &mut self.projectile);
            let camera = app.session.camera();
            let tag = format!("{:08x}", shots[self.projectile].id.0);
            let shot = app.apart.look.as_ref().ok_or_else(|| "Look at it first".to_owned()).and_then(|l| shot_from(l, camera.eye(), camera.forward(), tag));
            let off = shot.as_ref().err().map(String::as_str);
            let does = "From where you look, at the character or vehicle in the middle of the picture";
            if button(ui, Button::new("apart-shoot", "Shoot at it", does).icon(Icon::Target).off(off)) {
                op = shot.ok().map(Op::Set);
            }
        }
        if let Some(came) = &said.came {
            words_in(ui, &crate::play::apart::came_to(came));
        }
        op
    }

    /// The game's level, process, code and players.
    pub(super) fn session(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        cx.app.pairing.engine_live.want(Which::Session);
        let now = Instant::now();
        cx.app.pairing.reads_game(now);
        if let Some(it) = instead(cx.app, Which::Session, now) {
            let [w, h] = cx.room;
            scroll(ui, "##running-cost", cx.room, || {
                let top = ui.cursor_screen_pos()[1];
                self.cost(ui, cx.app, now);
                self.apart(ui, cx.app);
                let used = ui.cursor_screen_pos()[1] - top;
                say(ui, "running-no-session", &it, false, [w, (h - used).max(UNDER)]);
            });
            return None;
        }
        let mut said = lacks(cx.app, Which::Session, now);
        let at = cx.app.pairing.resolver.current().map(|s| (s.origin.name(), s.endpoint.to_string()));
        let live = &cx.app.pairing.engine_live;
        let s = live.session.clone()?;
        let gate = live.gate(Which::Session);
        // A load says its own age (`lacks`).
        said.extend(gate.answered.filter(|_| !gate.loading).and_then(|at| old(at, now)).map(|words| (Level::Warning, words)));
        let room = live::above(ui, "running-session-said", &said, cx.room);
        scroll(ui, "##running-session", room, || {
            self.cost(ui, cx.app, now);
            self.apart(ui, cx.app);
            if opens(ui, "running-level", "Level", s.map.as_deref().unwrap_or(""), &mut self.level) {
                given(ui, "map", "Level", "The level the game has loaded", s.map.as_deref());
                given(ui, "mode", "Mode", "Campaign, multiplayer or the menus", s.mode.as_deref());
                let phase = s.phase.as_deref().map(|p| if s.paused == Some(true) { format!("{p}, paused") } else { p.to_owned() });
                given(ui, "phase", "Phase", "What the game is doing", phase);
                given(ui, "tick", "Tick", "Ticks simulated since it started, 30 a second", s.tick);
                given(ui, "since", "On this level", "How long the level has run", s.map_ticks.map(|t| span(t * 1000 / 30)));
                given(ui, "loads", "Loads ended", "Levels loaded since it started", s.loads);
                live::room(ui, "##running-loading", size::PROPERTY + ALONG, || {
                    if let Some((stage, part)) = &s.load {
                        let value = format!("{stage}, {:.0}%", part * 100.0);
                        given(ui, "load", "Loading", "The level that is on its way", Some(value));
                        along(ui, *part as f32);
                    }
                });
            }
            if opens(ui, "running-process", "Process", "", &mut self.process) {
                if let Some((origin, endpoint)) = &at {
                    let does = "Whether Studio started it or connected to it, and where it answers";
                    given(ui, "at", "Game", does, Some(format!("{origin}, at {endpoint}")));
                }
                given(ui, "pid", "Process id", "The number this Mac knows it by", s.pid);
                let window = s.windowed.map(|w| if w { "Yes" } else { "None: it draws no picture here" });
                given(ui, "window", "Window", "Whether it has one of its own", window);
                given(ui, "uptime", "Up for", "How long it has run", s.uptime_ms.map(span));
                given(ui, "footprint", "Memory", "What the whole process holds", s.footprint.map(bytes));
                given(ui, "fps", "Frame rate", "Frames shown a second", s.fps.map(|f| format!("{f:.1} fps")));
                given(ui, "present", "Frames shown", "Since it started", s.present);
                given(ui, "protocol", "Protocol", "The version of the agent API it speaks", s.protocol);
            }
            if opens(ui, "running-code", "Game code", s.tier.as_deref().unwrap_or(""), &mut self.code) {
                if s.code_read {
                    given(ui, "tier", "Tier", "How its code was built: clang is the one players run", s.tier.as_deref());
                    given(ui, "build", "Build", "The build's own stamp", s.build.as_deref());
                    let does = "The build that takes over once it is ready, for a game started on a quicker one";
                    let under_way = s.background.as_deref().unwrap_or("None under way");
                    given(ui, "background", "Full-speed build", does, Some(under_way));
                } else {
                    words_in(ui, UNSAID);
                }
            }
            let count = s.players.as_ref().map_or_else(String::new, |p| p.len().to_string());
            if opens(ui, "running-players", "Players", &count, &mut self.players) {
                let none = if s.players.is_some() { "No one plays" } else { "They are read once the level has loaded" };
                let names = s.players.as_deref().unwrap_or_default();
                live::list(ui, "##running-players-now", live::rest(ui, PLAYERS), names.len(), none, || {
                    for (n, name) in names.iter().enumerate() {
                        crate::ui::kit::row::Row::new(&format!("running-player-{n}"), name)
                            .list()
                            .icon(Icon::Players)
                            .does("Plays in this game")
                            .show(ui);
                    }
                });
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
        let mut said = lacks(cx.app, Which::Rendering, now);
        let live = &cx.app.pairing.engine_live;
        said.extend(pressing(live, now));
        let room = live::above(ui, "running-memory-said", &said, cx.room);
        scroll(ui, "##running-memory", room, || {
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
                            along(ui, part);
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
                                along(ui, part);
                            }
                        }
                    }
                }
            }
            let gpu = live.rendering.as_deref().unwrap_or_default();
            if opens(ui, "running-gpu", "On the GPU", "", &mut self.gpu) {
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
        let read = live.objects.selected.as_ref();
        let mut said = Vec::new();
        match read {
            None => said.push((Level::Info, unread(live).to_owned())),
            Some(p) => {
                if matches!(p.value, Selected::Gone) {
                    said.push((Level::Warning, "It has left the level, or another took its place".to_owned()));
                }
                said.extend(old(p.at, Instant::now()).filter(|_| !live.hold).map(|words| (Level::Warning, words)));
            }
        }
        let room = live::above(ui, "running-object-said", &said, cx.room);
        scroll(ui, "##running-object", room, || {
            fact(ui, "object-id", "Id", "What the agent API calls it", &id);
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
            let [x, y] = ui.cursor_screen_pos();
            end_at(ui, [x, y + size::ROW * 0.5]);
            // Another kind of object has other fields, so nothing is under
            // them.
            if let Some(Selected::Object(object)) = read.map(|p| &p.value) {
                for (name, value) in object.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != "id") {
                    let value = field(value);
                    let does = if value.len() > 24 { value.as_str() } else { "As the game holds it now" };
                    fact(ui, &format!("object-{name}"), &words_of(name), does, &value);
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
