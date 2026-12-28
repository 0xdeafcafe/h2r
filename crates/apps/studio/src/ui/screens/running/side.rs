//! The panes round the objects and the passes: the game's session, what it
//! holds in memory, and the object that is picked.

use std::time::{Duration, Instant};

use dear_imgui_rs::{TableColumnWidth, Ui};
use serde_json::Value;

use super::{Does, GO, TAG, instead, lacks, old, say};
use crate::app::App;
use crate::play::engine::live::{Live, Selected, State, Which, bytes, span};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, form, live, row, tabs, words};
use crate::ui::screens::parts::facts::fact;
use crate::ui::screens::parts::{button, leaf, opens, words_in};
use crate::ui::screens::world::TEAMS;
use crate::ui::shell::Cx;

/// A line the game gave a value for; one it has not is not shown.
fn given<T: ToString>(ui: &Ui, id: &str, name: &str, does: &str, value: Option<T>) {
    if let Some(value) = value {
        fact(ui, &format!("running-{id}"), name, does, &value.to_string());
    }
}

const UNSAID: &str = "The game has not said yet";
const OBJECT_FIELDS: [&str; 5] = ["kind", "team", "pos", "velocity", "health"];

fn clock_time(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// A count or a size the game names, by its name.
fn census(name: &str, v: f64) -> String {
    if name.ends_with("_bytes") { bytes(v.max(0.0) as u64) } else { format!("{v}") }
}

/// A name as the game writes it, in words.
fn words_of(name: &str) -> String {
    name.strip_suffix("_bytes").unwrap_or(name).replace(['_', '.'], " ")
}

fn title(name: &str) -> String {
    let mut label = words_of(name);
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}

/// How far something is, on a line under its words.
fn along(ui: &Ui, part: f32) {
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
        inner.put(|width| feedback::progress(ui, width, Some(part)));
    }));
}

/// Players shown before their list scrolls.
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

const MEMORY: [(&str, &str); 3] = [
    ("Process", "Memory held by the game and its parts"),
    ("Data arrays", "How many places the game has filled in each array"),
    ("On the GPU", "Memory and counts reported by the renderer"),
];

fn process(ui: &Ui, live: &Live) {
    let Some(m) = &live.objects.memory else {
        words_in(ui, "The game has not reported its memory use");
        return;
    };
    let v = &m.value;
    fact(ui, "running-held", "In use", "What the whole process holds", &bytes(v.footprint));
    if let Some((part, _)) = v.fraction().filter(|(_, what)| *what != "peak") {
        along(ui, part);
    }
    fact(ui, "running-peak", "Peak", "The most the process has held", &bytes(v.peak));
    given(ui, "soft", "Soft limit", "The game tries to keep below this", (v.soft > 0).then(|| bytes(v.soft)));
    given(ui, "hard", "Hard limit", "The most the process may hold", (v.hard > 0).then(|| bytes(v.hard)));
    if let Some(g) = v.growth_per_min {
        let sign = if g < 0.0 { "-" } else { "+" };
        fact(ui, "running-growth", "Per minute", "Change in memory use", &format!("{sign}{}", bytes(g.abs() as u64)));
    }
    given(ui, "watched", "Watched for", "How long memory has been measured", v.uptime_ms.map(span));
    for (name, value) in &v.probes {
        fact(ui, &format!("running-probe-{name}"), &title(name), name, &census(name, *value));
    }
}

fn pools(ui: &Ui, live: &Live) {
    let arrays = live.objects.pools.as_ref().map(|p| p.value.as_slice()).unwrap_or_default();
    if !arrays.iter().any(|a| a.used.is_some() || a.capacity.is_some()) {
        words_in(ui, "The game has not reported any data arrays");
        return;
    }
    let columns = layout::solve(&[
        Len::Part { share: 0.3, least: size::VALUE_ROW_NUMBER, most: size::RUNNING_ARRAY },
        Len::Part { share: 0.18, least: size::VALUE_ROW_INLINE, most: size::DIALOG_MIN_BUTTON },
        Len::Part { share: 0.18, least: size::VALUE_ROW_INLINE, most: size::DIALOG_MIN_BUTTON },
        Len::REST,
    ], ui.content_region_avail()[0], 0.0);
    let Some(table) = row::Table::data(ui, "##running-arrays", 4, [0.0; 2]) else { return };
    for (title, &(_, width)) in ["Data array", "Used", "Capacity"].iter().zip(&columns) {
        table.column(title, Some(TableColumnWidth::Fixed(width.max(1.0))));
    }
    table.column("Share in use", Some(TableColumnWidth::Stretch(1.0)));
    table.head(&[1, 2]);
    for pool in arrays.iter().filter(|a| a.used.is_some() || a.capacity.is_some()) {
        table.row(size::row());
        table.next_cell();
        words::body(ui, title(&pool.name));
        for n in [pool.used, pool.capacity] {
            table.next_cell();
            if let Some(n) = n {
                row::cell_right(ui, &n.to_string());
            }
        }
        table.next_cell();
        if let Some(part) = pool.fraction() {
            let width = ui.content_region_avail()[0];
            let ([x, y], end) = Area::here(ui, [width, size::row()])
                .stick(Stick::Centre, [width, space::EDGE]).corners();
            feedback::progress_at(ui, [x, y], end, Some(part));
        }
    }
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

/// The last good answer for one selection, including the load that gave it.
/// A game may reuse an ID on the very next load of the same level.
struct Reading {
    session: Option<u64>,
    map: Option<String>,
    loads: Option<u64>,
    id: String,
    at: Instant,
    fields: Value,
}

impl Reading {
    fn belongs_to(&self, live: &Live, id: &str) -> bool {
        let session = live.session.as_ref();
        self.session == live.session_key()
            && self.id == id
            && self.map.as_deref() == session.and_then(|s| s.map.as_deref())
            && self.loads == session.and_then(|s| s.loads)
    }

    /// The disc model is a picture of the tag, never a camera in the game.
    /// The worker resolves just this key. An older request completing while
    /// the person arrows through the list cannot replace the current one.
    fn picture(&self, cx: &mut Cx<'_, '_>, area: Area) -> bool {
        use crate::app::object_pictures::Stands;

        let Some(map) = self.map.as_deref().filter(|s| !s.is_empty()) else { return false };
        let Some(key) = model_tag(&self.fields) else { return false };
        let image = match cx.app.tag_picture(&key, true, |_| vec![leaf(map).to_owned()]) {
            Stands::Ready(image) => image,
            Stands::Coming(small) => {
                crate::perf::keep_drawing("Object tag preview");
                let Some(image) = small else { return false };
                image
            }
            Stands::Never => return false,
        };
        let Some(texture) = cx.studio.map_list.picture(cx.gpu, "running-tag", &image) else { return false };
        let ui = cx.ui;
        area.draw(ui, |area| {
            icon::fitted(ui, texture, [image.width as f32, image.height as f32], area.size());
            let caption = "Tag preview from the disc";
            let age = format!("Read {} s ago", self.at.elapsed().as_secs());
            let overlay = area.pad(Pad::all(space::EDGE));
            let caption_width = picture_chip(ui, overlay, Stick::BottomLeft, caption);
            let age_width = chip_width(ui, &age);
            if overlay.width() >= caption_width + age_width + space::EDGE {
                picture_chip(ui, overlay, Stick::BottomRight, &age);
            }
        }).is_some()
    }
}

fn chip_width(ui: &Ui, text: &str) -> f32 {
    ui.calc_text_size(text)[0].ceil() + 2.0 * space::WORD
}

fn picture_chip(ui: &Ui, overlay: Area, stick: Stick, text: &str) -> f32 {
    let chip = overlay.stick(stick, [chip_width(ui, text), size::CHIP]);
    if chip.height() >= size::CHIP {
        let ([x, _], [_, foot]) = chip.corners();
        bar::facts(ui, [x, foot], chip.width(), text, "");
    }
    chip.width()
}

fn mission_choice(ui: &Ui, id: &str, tip: Tip<'_>, names: &[&str], on: usize) -> Option<usize> {
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |fields| {
        fields.band(size::field(), |field| {
            Combo::new(id, tip, names.get(on).copied().unwrap_or("None"), field.width()).choose(ui, names, on)
        }).flatten()
    }))
}

fn after_notice(ui: &Ui, id: &str, said: &[(Level, String)], room: Area) -> Area {
    let mut dock = Dock::new(ui, room);
    dock.top(live::NOTE, |_| live::note(ui, id, said));
    dock.rest()
}

/// A tag datum on its own does not identify a model on another level.
fn model_tag(v: &Value) -> Option<tags::repo::TagKey> {
    use agent_proto::Kind;

    let path = v["tag_name"].as_str().filter(|s| !s.is_empty())?;
    let group = match Kind::parse(v["kind"].as_str()?)? {
        Kind::Player | Kind::Actor | Kind::Body => b"bipd",
        Kind::Weapon => b"weap",
        Kind::Vehicle => b"vehi",
        Kind::Scenery => b"scen",
        Kind::Projectile => b"proj",
        Kind::Machine => b"mach",
        Kind::Equipment => b"eqip",
        Kind::Control => b"ctrl",
        Kind::Crate => b"bloc",
        Kind::Creature => b"crea",
    };
    Some(tags::repo::TagKey::new(map::FourCC(*group), path))
}

/// Keep structured observations, such as a vehicle's drive and a player's
/// physics, readable without putting a JSON document into a value cell.
fn object_field(ui: &Ui, name: &str, value: &Value) {
    match value {
        Value::Null => return,
        Value::Object(fields) => {
            for (key, part) in fields {
                object_field(ui, &format!("{name}.{key}"), part);
            }
            return;
        }
        Value::Array(values) if values.is_empty() || values.len() > 4 || !values.iter().all(Value::is_number) => {
            for (n, part) in values.iter().enumerate() {
                object_field(ui, &format!("{name}.{}", n + 1), part);
            }
            return;
        }
        _ => {}
    }
    let label = match name {
        "pos" => "Position".to_owned(),
        "position" => "Device position".to_owned(),
        "tag" => "Tag ID".to_owned(),
        "tag_name" => "Tag".to_owned(),
        _ => title(name),
    };
    let whole = match value {
        Value::Bool(true) => "Yes".to_owned(),
        Value::Bool(false) => "No".to_owned(),
        Value::String(s) if name == "kind" => title(s),
        Value::Array(values) if matches!(name, "pos" | "velocity") && values.len() == 3 && values.iter().all(Value::is_number) =>
            super::objects::position(Some([values[0].as_f64().unwrap(), values[1].as_f64().unwrap(), values[2].as_f64().unwrap()])),
        _ => field(value),
    };
    let shown = if name == "tag_name" { leaf(&whole) } else { &whole };
    let tip = if name == "tag_name" { whole.as_str() } else { "From the last object reading" };
    fact(ui, &format!("object-{name}"), &label, tip, shown);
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
    memory_view: usize,
    filters: bool,
    fields: bool,
    tag: bool,
    details: bool,
    last: Option<Reading>,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            cost: false,
            apart: false,
            setup: false,
            squad: 0,
            count: 2,
            team: 0,
            projectile: 0,
            level: true,
            process: true,
            code: false,
            players: true,
            memory_view: 1,
            filters: true,
            fields: true,
            tag: true,
            details: false,
            last: None,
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
        let open = opens(ui, "running-apart", "Mission without a picture", "", &mut self.apart);
        if open || self.setup {
            app.apart.poll();
        }
        let (said, runs) = (app.apart.said(), app.apart.runs());
        let mut op = None;
        if open && runs {
            let state = if said.answers { "Running" } else { "Starting" };
            given(ui, "apart-state", app.apart.level().unwrap_or("Level"), "It has no window, no drawing and no sound", Some(state));
            given(ui, "apart-tick", "Tick", "How far the game is, 30 to a second of its clock", said.tick);
            given(ui, "apart-speed", "Speed", "Over the last second", said.speed.map(crate::app::playtest_words::speed));
            given(ui, "apart-memory", "Memory", "What the whole process holds", app.apart.pid().and_then(mem_watch::footprint).map(bytes));
            let on = PACES.iter().position(|(id, _)| Some(*id) == said.pace.as_deref()).unwrap_or(0);
            let names = PACES.map(|(_, name)| name);
            let tip = Tip::new("Pace", "The most it may go at. It is the same game at any pace");
            if let Some(n) = mission_choice(ui, "running-apart-pace", tip, &names, on) {
                op = Some(Op::Pace(PACES[n].0.to_owned()));
            }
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
            if button(ui, Button::new("apart-stop", "Stop it", "Ends the mission. The last look stays").icon(Icon::Stop)) {
                op = Some(Op::Stop);
            }
        } else if open {
            let does = "Runs the open campaign level out of sight, beside any game in the World";
            if button(ui, Button::new("apart-start", "Run it", does).icon(Icon::Play).off(off(app))) {
                op = Some(Op::Start(None));
            }
        }
        if open && app.apart.look.is_some() && button(ui, Button::new("apart-forget", "Put the look away", "The World shows the level as it is placed again")) {
            op = Some(Op::Forget);
        }
        if open && let Some(why) = said.refused.as_deref().or(app.apart.over().filter(|_| !runs)) {
            words_in(ui, why);
        }
        if runs {
            op = self.set_up(ui, app, &said).or(op);
        } else if opens(ui, "running-apart-setup", "Put something in it", "", &mut self.setup) {
            words_in(ui, "Run the mission to put something in it.");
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
            *on = (*on).min(words.len().saturating_sub(1));
            if let Some(n) = mission_choice(ui, id, tip, words, *on) {
                *on = n;
            }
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
            Area::here(ui, cx.room).scroll(ui, "##running-cost", |column| column.put(|_| {
                if cx.app.pairing.engine_live.session_key().is_none() {
                    if let Some(map) = cx.app.session.map_name() {
                        let name = cx.app.name_of_map(map);
                        row::group(ui, "Open in Studio");
                        fact(ui, "running-open-level", "Level", "Press Play to start on this level", &name);
                    }
                } else {
                    live::note(ui, "running-no-session", &[(Level::Info, it.words)]);
                }
                self.cost(ui, cx.app, now);
                self.apart(ui, cx.app);
            }));
            return None;
        }
        let mut said = lacks(cx.app, Which::Session, now);
        let at = cx.app.pairing.resolver.current().map(|s| (s.origin.name(), s.endpoint.to_string()));
        let live = &cx.app.pairing.engine_live;
        let s = live.session.clone()?;
        let gate = live.gate(Which::Session);
        // A load says its own age (`lacks`).
        said.extend(gate.answered.filter(|_| !gate.loading).and_then(|at| old(at, now)).map(|words| (Level::Warning, words)));
        let body = after_notice(ui, "running-session-said", &said, Area::here(ui, cx.room));
        body.scroll(ui, "##running-session", |column| column.put(|_| {
            if opens(ui, "running-level", "Level", "", &mut self.level) {
                given(ui, "map", "Name", "The level the game has loaded", s.map.as_deref().map(|map| cx.app.name_of_map(leaf(map))));
                given(ui, "mode", "Mode", "Campaign, multiplayer or the menus", s.mode.as_deref().map(title));
                let phase = s.phase.as_deref().map(|p| {
                    let name = if p == "gameplay" { "Playing".to_owned() } else { title(p) };
                    if s.paused == Some(true) { format!("{name}, paused") } else { name }
                });
                given(ui, "phase", "Phase", "What the game is doing", phase);
                given(ui, "tick", "Tick", "Ticks simulated since it started, 30 a second", s.tick.map(|n| words::thousands(n as usize)));
                given(ui, "since", "On this level", "How long the level has run", s.map_ticks.map(|t| clock_time(t.saturating_mul(1000) / 30)));
                given(ui, "loads", "Loads ended", "Levels loaded since it started", s.loads);
            }
            if opens(ui, "running-process", "Process", "", &mut self.process) {
                if let Some((origin, endpoint)) = &at {
                    let does = format!("Where this game answers: {endpoint}");
                    given(ui, "at", "Game", &does, Some(title(origin)));
                }
                given(ui, "pid", "Process ID", "The number this Mac knows it by", s.pid);
                let window = s.windowed.map(|w| if w { "Yes" } else { "None: it draws no picture here" });
                given(ui, "window", "Window", "Whether it has one of its own", window);
                given(ui, "uptime", "Up for", "How long it has run", s.uptime_ms.map(clock_time));
                given(ui, "footprint", "Memory", "What the whole process holds", s.footprint.map(bytes));
                given(ui, "fps", "Frame rate", "Frames shown a second", s.fps.map(|f| format!("{f:.1} fps")));
                given(ui, "present", "Frames shown", "Since it started", s.present.map(|n| words::thousands(n as usize)));
            }
            if opens(ui, "running-code", "Game code", "", &mut self.code) {
                if s.code_read {
                    given(ui, "tier", "Tier", "How its code was built: clang is the one players run", s.tier.as_deref());
                    given(ui, "build", "Build", "The build's own stamp", s.build.as_deref());
                    let does = "The build that takes over once it is ready, for a game started on a quicker one";
                    given(ui, "background", "Full-speed build", does, s.background.as_deref().map(title));
                } else {
                    words_in(ui, UNSAID);
                }
                given(ui, "protocol", "Protocol", "The version of the agent API it speaks", s.protocol);
            }
            let count = s.players.as_ref().map_or_else(String::new, |p| p.len().to_string());
            if opens(ui, "running-players", "Players", &count, &mut self.players) {
                let none = if s.players.is_some() { "No one plays" } else { "They are read once the level has loaded" };
                let names = s.players.as_deref().unwrap_or_default();
                live::list(ui, "##running-players-now", names.len().clamp(1, PLAYERS), names.len(), none, || {
                    for (n, name) in names.iter().enumerate() {
                        crate::ui::kit::row::Row::new(&format!("running-player-{n}"), name)
                            .list()
                            .icon(Icon::Players)
                            .does("Plays in this game")
                            .show(ui);
                    }
                });
            }
            self.apart(ui, cx.app);
            self.cost(ui, cx.app, now);
            if self.level && let Some((stage, part)) = &s.load {
                let value = format!("{}, {:.0}%", title(stage), part * 100.0);
                given(ui, "load", "Loading", "The level that is on its way", Some(value));
                feedback::progress(ui, ui.content_region_avail()[0], Some(*part as f32));
            }
        }));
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
        let live = &cx.app.pairing.engine_live;
        if let Some(tab) = crate::api::tour_state::memory_tab() {
            self.memory_view = tab;
        }
        let view = &mut self.memory_view;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let summary = live.objects.memory.as_ref().filter(|_| *view != 0).map(|p| {
            format!("In use · {}    Peak · {}", bytes(p.value.footprint), bytes(p.value.peak))
        });
        let width = tabs::switch_width(ui, &MEMORY);
        dock.top(size::PANE_TOOLS, |tools| {
            let inner = tools.pad(Pad::sides(space::EDGE, 0.0)).width();
            let right = summary.as_deref().filter(|s| width + ui.calc_text_size(s)[0] + 2.0 * space::EDGE <= inner);
            bar::pane_tools(ui, tools.width(), right.map_or(0.0, |s| ui.calc_text_size(s)[0]), |end| match end {
                bar::End::Left => {
                    let pick = if width <= inner {
                        tabs::switch(ui, "running-memory-view", &MEMORY, *view)
                    } else {
                        let tip = Tip::new("Memory", "Choose which figures to show");
                        Combo::new("running-memory-view", tip, MEMORY[*view].0, inner.max(1.0))
                            .choose(ui, &MEMORY.map(|(title, _)| title), *view)
                    };
                    if let Some(n) = pick {
                        *view = n;
                    }
                }
                bar::End::Right => {
                    if let Some(summary) = right {
                        bar::said(ui, summary);
                    }
                }
            });
        });
        let body = dock.rest();
        if live.session_key().is_none() {
            let (title, hint) = [
                ("Process memory", "Track current and peak memory use and how fast it grows."),
                ("Data array capacity", "Compare the number of objects and effects in use with the space available for each."),
                ("GPU memory", "See how much memory the renderer uses for its pictures."),
            ][*view];
            body.draw(ui, |body| feedback::empty(ui, "running-no-memory", Icon::Layers, title, hint, None, body.size()));
            return None;
        }
        if !ready(Which::Objects) && !ready(Which::Rendering)
            && let Some(it) = instead(cx.app, Which::Objects, now)
        {
            body.draw(ui, |body| say(ui, "running-no-memory", &it, false, body.size()));
            return None;
        }
        let mut said = if *view == 2 { lacks(cx.app, Which::Rendering, now) } else { Vec::new() };
        said.extend(pressing(live, now));
        let body = if said.is_empty() { body } else { after_notice(ui, "running-memory-said", &said, body) };
        let id = format!("##running-memory-{view}");
        body.scroll(ui, &id, |column| column.put(|_| match *view {
            0 => process(ui, live),
            1 => pools(ui, live),
            _ => {
                let gpu = live.rendering.as_deref().unwrap_or_default();
                if gpu.is_empty() {
                    words_in(ui, "The game has not reported any GPU figures");
                }
                for (name, value) in gpu {
                    fact(ui, &format!("running-gpu-{name}"), &title(name), name, &census(name, *value));
                }
            }
        }));
        None
    }

    fn remember(&mut self, live: &Live, id: &str) -> Option<&Reading> {
        let reading = live.objects.selected.as_ref()?;
        if let Selected::Object(fields) = &reading.value
            && self.last.as_ref().is_none_or(|last| last.at != reading.at || last.id != id)
            && fields["id"].as_str().is_none_or(|got| got == id)
        {
            self.last = Some(Reading {
                session: live.session_key(),
                map: live.session.as_ref().and_then(|s| s.map.clone()),
                loads: live.session.as_ref().and_then(|s| s.loads),
                id: id.to_owned(),
                at: reading.at,
                fields: fields.clone(),
            });
        }
        self.last.as_ref().filter(|last| last.belongs_to(live, id))
    }

    /// Keep the selection and its actions above the table, including when
    /// the Properties pane is closed. A missing model leaves the list tall.
    pub(super) fn preview(&mut self, cx: &mut Cx<'_, '_>, area: Area) -> (Area, Option<Does>) {
        let ui = cx.ui;
        let live = &cx.app.pairing.engine_live;
        let Some(id) = live.query.selected.as_deref() else {
            self.last = None;
            return (area, None);
        };
        let gone = live.objects.selected.as_ref().is_some_and(|s| matches!(s.value, Selected::Gone));
        let off = gone.then_some("This object has left the level");
        let acts = [
            (Button::new("object-go", "Go to it", GO).icon(Icon::Target).key(Bound::Own("J")).off(off), Does::Go { tag: false }),
            (Button::new("object-tag", "Open its tag", TAG).icon(Icon::Crate).key(Bound::Own("T")).off(off), Does::Go { tag: true }),
            (Button::new("object-leave", "Let it go", "Stops reading this object").key(Bound::Own("Esc")), Does::Leave),
        ];
        let last = self.remember(live, id);
        let name = object_name(live, id, last);
        let mut dock = Dock::new(ui, area);
        let asked = dock.top(size::BAND, |bar| selection_tools(ui, bar, &name, id, acts)).flatten();
        let body = dock.rest();
        let mut dock = Dock::new(ui, body);
        let picture = dock.cut(Edge::Top, Len::Part { share: 0.6, least: 0.0, most: f32::MAX });
        let list = dock.rest();
        let shown = list.height() >= size::BAND + 3.0 * size::ROW
            && last.is_some_and(|r| r.picture(cx, picture));
        (if shown { list } else { body }, asked)
    }

    /// The Properties of the object that is picked. It stays picked through
    /// searches and pages, and says so when it has left the level.
    pub(super) fn object(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let live = &cx.app.pairing.engine_live;
        let Some(id) = live.query.selected.clone() else {
            self.last = None;
            Area::here(ui, cx.room).scroll(ui, "##running-filters", |column| column.put(|_| {
                if opens(ui, "running-kinds", "Find objects by kind", "", &mut self.filters) {
                    let live = &mut cx.app.pairing.engine_live;
                    for (kind, label) in [
                        ("", "All objects"), ("vehicle", "Vehicles"), ("weapon", "Weapons"),
                        ("player", "Players"), ("actor", "Characters"), ("scenery", "Scenery"),
                    ] {
                        let selected = live.filter == kind;
                        let id = format!("running-find-{kind}");
                        let row = row::Row::new(&id, label).list().icon(super::objects::icon(kind));
                        if row.selected(selected, cx.focused).does("Replace the search with this filter").show(ui).clicked {
                            live.set_filter(kind);
                        }
                    }
                }
                if cx.app.pairing.engine_live.session_key().is_some() {
                    words_in(ui, "Select an object to see its properties.");
                }
            }));
            return None;
        };
        let mut asked = None;
        let read = live.objects.selected.as_ref();
        let gone = read.is_some_and(|p| matches!(p.value, Selected::Gone));
        let mut expanded = self.fields;
        let mut tag = self.tag;
        let mut details = self.details;
        let last = self.remember(live, &id);
        let name = object_name(live, &id, last);
        let mut said = Vec::new();
        if gone {
            let when = last.map(|r| format!(" Last read {} s ago.", r.at.elapsed().as_secs())).unwrap_or_default();
            said.push((Level::Warning, format!("This object has left the level.{when}")));
        } else if let Some(last) = last {
            said.extend(old(last.at, Instant::now()).filter(|_| !live.hold).map(|words| (Level::Warning, words)));
        } else {
            said.push((Level::Info, unread(live).to_owned()));
        }
        let body = after_notice(ui, "running-object-said", &said, Area::here(ui, cx.room));
        body.scroll(ui, "##running-object", |column| column.put(|_| {
            let note = if name == id { "" } else { id.as_str() };
            form::band_with(ui, "object-id", &name, note, &mut expanded, size::TOOL, || {
                if crate::ui::kit::button::Tool::new("object-copy", Icon::Copy, "Copy ID", "Copies the object ID")
                    .key(Bound::Own("C")).show(ui)
                {
                    asked = Some(Does::Copy);
                }
            });
            if expanded && let Some(fields) = last.and_then(|r| r.fields.as_object()) {
                for name in OBJECT_FIELDS {
                    if let Some(value) = fields.get(name) {
                        object_field(ui, name, value);
                    }
                }
                if let Some(path) = fields.get("tag_name").and_then(Value::as_str)
                    && opens(ui, "object-tag-band", "Tag", "", &mut tag)
                {
                    let kind = fields.get("kind").and_then(Value::as_str).unwrap_or_default();
                    let row = row::Row::new("object-tag_name", leaf(path)).list().icon(super::objects::icon(kind))
                        .does(path).trail_on_hover(Icon::FolderOpen, "Open its tag", TAG);
                    let hit = row.off(gone.then_some("This object has left the level")).show(ui);
                    if hit.trail {
                        asked = Some(Does::Go { tag: true });
                    }
                    words_in(ui, path);
                }
                let extra = fields.iter().filter(|(name, value)| {
                    !matches!(name.as_str(), "id" | "tag_name") && !OBJECT_FIELDS.contains(&name.as_str()) && !value.is_null()
                });
                if extra.clone().next().is_some() && opens(ui, "object-more", "More properties", "", &mut details) {
                    for (name, value) in extra {
                        object_field(ui, name, value);
                    }
                }
            }
        }));
        self.fields = expanded;
        self.tag = tag;
        self.details = details;
        asked
    }
}

fn selection_tools(ui: &Ui, area: Area, name: &str, id: &str, actions: [(Button<'_>, Does); 3]) -> Option<Does> {
    let width = actions.iter().map(|(button, _)| button.natural(ui)).sum::<f32>() + 2.0 * space::ICON;
    let mut asked = None;
    bar::ground(ui, area.width(), area.height());
    bar::ends(ui, area.width(), width, |end| match end {
        bar::End::Left => {
            bar::word(ui, name);
            if name != id {
                bar::said(ui, id);
            }
        }
        bar::End::Right => bar::centred(ui, size::button(), || {
            bar::action_group_spaced(ui, space::ICON, |row| {
                for (button, action) in actions {
                    if row.show(button) {
                        asked = Some(action);
                    }
                }
            });
        }),
    });
    asked
}

fn object_name(live: &Live, id: &str, last: Option<&Reading>) -> String {
    let path = last.and_then(|r| r.fields["tag_name"].as_str())
        .or_else(|| live.objects.table.as_ref()?.value.rows.iter().find(|r| r.id == id).map(|r| r.definition.as_str()));
    path.map(leaf).filter(|s| !s.is_empty()).map(title).unwrap_or_else(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use super::super::tests::{filled, frames, press};
    use crate::app::shell::LinkPage;
    use crate::play::engine::live::{Answer, Job, Part};

    #[test]
    fn memory_switches_keep_the_same_readings_and_show_one_set_at_a_time() {
        filled("running-memory", LinkPage::Objects, |h, app| {
            let process = "pane-running-memory>###running-held";
            let gpu = "pane-running-memory>###running-gpu-pipelines";
            let arrays = &app.pairing.engine_live.objects.pools.as_ref().unwrap().value;
            assert_eq!(arrays.iter().map(|p| p.fraction()).collect::<Vec<_>>(), [None, Some(0.5), None]);
            assert!(h.scene.find(process).is_err() && h.scene.find(gpu).is_err());
            press(h, app, "pane-running-memory>###running-memory-view-0");
            assert_eq!(app.pairing.engine_live.objects.memory.as_ref().unwrap().value.footprint, 3_400_000);
            assert!(h.scene.find(process).is_ok() && h.scene.find(gpu).is_err());
            press(h, app, "pane-running-memory>###running-memory-view-2");
            assert!(app.pairing.engine_live.rendering.as_ref().unwrap().iter().any(|(k, n)| k == "pipelines" && *n == 40.0));
            assert!(h.scene.find(gpu).is_ok() && h.scene.find(process).is_err());
            press(h, app, "pane-running-memory>###running-memory-view-1");
            assert!(h.scene.find(process).is_err() && h.scene.find(gpu).is_err());
            assert!(h.scene.find("win:##running-memory-1").is_ok());
        });
    }

    #[test]
    fn a_departed_object_keeps_only_its_own_fields_until_the_level_changes() {
        filled("running-gone", LinkPage::Objects, |h, app| {
            press(h, app, "screen-running>###running-object-weapon.e0000002");
            let id = "weapon.e0000002";
            assert_eq!(app.pairing.engine_live.query.selected.as_deref(), Some(id));
            let field = "pane-running-properties>###object-team";
            let missing = "pane-running-properties>###object-pos";
            let fields = json!({"id": id, "team": 1, "pos": null});
            app.pairing.engine_live.objects.selected = Some(Part { value: Selected::Object(fields), at: Instant::now() });
            frames(h, app, 2);
            assert!(h.scene.find(field).is_ok() && h.scene.find(missing).is_err());
            app.pairing.engine_live.objects.selected = Some(Part { value: Selected::Gone, at: Instant::now() });
            frames(h, app, 2);
            assert!(h.scene.find(field).is_ok());
            app.pairing.engine_live.session.as_mut().unwrap().loads = Some(2);
            frames(h, app, 2);
            assert!(h.scene.find(field).is_err());
            press(h, app, "screen-running>###object-leave");
            assert!(app.pairing.engine_live.query.selected.is_none());
            assert!(h.scene.find("screen-running>###object-go").is_err());
        });
    }

    #[test]
    fn the_picture_is_only_for_a_named_object_tag() {
        let v = json!({"kind": "vehicle", "tag_name": "vehicles\\warthog"});
        let tag = model_tag(&v).unwrap();
        assert_eq!(tag.group.0, *b"vehi");
        assert_eq!(tag.path, "vehicles\\warthog");
        assert!(model_tag(&json!({"kind": "vehicle", "tag": "12345678"})).is_none());
        assert!(model_tag(&json!({"tag_name": "vehicles\\warthog"})).is_none());
    }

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
