//! The pane at the left: what is in the cinematic, by kind, and the
//! cinematics of the level under it.

use std::collections::BTreeSet;

use ::workspace::cinematic::Change;
use ::workspace::cinematic::timeline::{Clip, Kind, Sound, SoundSource, What};
use scenario_edit::geometry::Vec3;

use super::drops::POINT;
use super::{act, change, menus, own, side, stage, tracks};
use crate::app::cinematics::authored::{Edit, Pick};
use crate::app::cinematics::set_piece::ActorKind;
use crate::app::cinematics::sheet::{clip_name, is_helper, leaf, seconds};
use crate::app::cinematics::timeline::Target;
use crate::app::cinematics::{See, acts, line, path};
use crate::app::shortcuts::Command;
use crate::app::{Action, App, CinematicAction};
use crate::ui::interact::{self, Panel};
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::find::fits;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, field, touch};
use crate::ui::shell::Cx;

const ADD: &str = "##cine-add-list";

/// What a row is of, and so what a press on it picks.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    /// A thing of the package's own.
    Mine(Pick),
    /// Somebody in it: the folder of what they do, and their name.
    Somebody(Option<u64>, String),
    /// A thing of the level's own script.
    Script(Target),
    /// A camera point of the level, by its place in it.
    Point(usize),
    /// A named mark on the ruler: the package's own by its id, one beside a
    /// level's own by its place in the list.
    Moment { mine: bool, key: u64 },
    /// Another cinematic of the level.
    Scene(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: String,
    words: String,
    note: String,
    icon: Icon,
    does: &'static str,
    of: Of,
    /// The tick a press goes to.
    at: Option<u32>,
    on: bool,
    /// It is there and does nothing, or is not found.
    dim: bool,
}

struct Group {
    key: &'static str,
    words: &'static str,
    icon: Icon,
    does: &'static str,
    /// What its note says while it is empty.
    none: &'static str,
    entries: Vec<Entry>,
}

impl Group {
    fn new(key: &'static str, words: &'static str, icon: Icon, does: &'static str, none: &'static str) -> Self {
        Self { key, words, icon, does, none, entries: Vec::new() }
    }
}

pub(super) struct Tree {
    find: String,
    /// The groups folded away.
    shut: BTreeSet<&'static str>,
    /// Whether a cinematic was shown in the last frame.
    shown: Option<bool>,
    /// Leaves out the groups with nothing in them.
    short: bool,
    naming: Option<Draft<(String, Of)>>,
}

impl Default for Tree {
    fn default() -> Self {
        Self { find: String::new(), shut: BTreeSet::from(["points", "level", "helpers"]), shown: None, short: false, naming: None }
    }
}

fn entry(id: impl Into<String>, words: impl Into<String>, icon: Icon, does: &'static str, of: Of) -> Entry {
    Entry { id: id.into(), words: words.into(), note: String::new(), icon, does, of, at: None, on: false, dim: false }
}

/// What is in the package's cinematic that is shown.
fn mine(app: &App) -> Vec<Group> {
    let Some((doc, line)) = own(app) else { return Vec::new() };
    let picked = app.cinematics.authored.picked;
    let on = |pick: Pick| picked == Some(pick);
    let clips = |kind: Kind, icon: Icon, does: &'static str| {
        line::clips(&line, kind).into_iter().map(move |c| Entry {
            note: seconds(c.len),
            at: Some(c.at),
            on: picked == Some(Pick::Clip(c.id)),
            dim: c.mute,
            ..entry(format!("clip-{}", c.id), clip_name(c), icon, does, Of::Mine(Pick::Clip(c.id)))
        })
    };
    let mut shots = Group::new("shots", "Shots", Icon::Camera, "What the camera sees, one after another", "none");
    shots.entries = clips(Kind::Camera, Icon::Camera, "A shot. A press goes to its start").collect();
    let mut people = Group::new("people", "Who is in it", Icon::Players, "The people and things that do something", "nobody");
    people.entries = line
        .cast
        .iter()
        .enumerate()
        .map(|(n, a)| {
            let folder = line.main.tracks.iter().find(|t| t.actor.as_deref() == Some(a.name.as_str()) && t.within.is_none()).map(|t| t.id);
            let missing = a.tag.is_none() && app.session.scenario().is_some() && app.object_named(&a.object).is_none();
            let icon = if a.tag_parts().is_some_and(|(class, _)| class == "vehi") { Icon::Vehicle } else { Icon::Players };
            let does = if missing { "The level has nobody of this name. Right click to pick another" } else { "Somebody in it. A press picks what they do" };
            Entry { note: if missing { "missing".into() } else { String::new() }, on: folder.is_some_and(|f| on(Pick::Track(f))), dim: missing, ..entry(format!("person-{n}"), &a.name, icon, does, Of::Somebody(folder, a.name.clone())) }
        })
        .collect();
    let mut marks = Group::new("marks", "Marks", Icon::Target, "Places in the level to walk to, to stand at or to look at", "none");
    marks.entries = doc.flags.iter().enumerate().map(|(i, f)| Entry { on: on(Pick::Flag(i)), ..entry(format!("flag-{i}"), &f.name, Icon::Target, "A place in the level", Of::Mine(Pick::Flag(i))) }).collect();
    let mut titles = Group::new("titles", "Titles", Icon::Text, "Words on the screen", "none");
    titles.entries = clips(Kind::Title, Icon::Text, "Words on the screen. A press goes to when they come up").collect();
    let mut sound = Group::new("sound", "Sound", Icon::Sound, "Lines, music and noises", "none");
    let heard = |c: &Clip| match &c.what {
        What::Dialogue(_) => "line",
        What::Sound(Sound { source: SoundSource::Tag { looped: false, .. }, .. }) => "noises",
        _ => "music",
    };
    sound.entries = clips(Kind::Sound, Icon::Sound, "Music, or a noise").chain(clips(Kind::Dialogue, Icon::Mic, "A line somebody says")).collect();
    for (e, c) in sound.entries.iter_mut().zip(line::clips(&line, Kind::Sound).into_iter().chain(line::clips(&line, Kind::Dialogue))) {
        e.note = heard(c).to_owned();
    }
    let mut points = Group::new("points", "Camera points", Icon::Camera, "Places to take shots from. Drag one onto the timeline", "none");
    points.entries = doc
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| Entry { on: on(Pick::Point(i)), ..entry(format!("point-{i}"), &p.name, Icon::Camera, "Drag it onto the timeline for a shot from it", Of::Mine(Pick::Point(i))) })
        .collect();
    let mut moments = Group::new("moments", "Moments", Icon::Flag, "Named marks on the ruler", "none");
    moments.entries = line.main.marks.iter().map(|m| Entry { note: seconds(m.from), at: Some(m.from), ..entry(format!("moment-{}", m.id), &m.text, Icon::Flag, "A press goes there. Right click to name it", Of::Moment { mine: true, key: m.id }) }).collect();
    vec![shots, people, marks, titles, sound, points, moments]
}

/// What is in the level's own that is shown.
fn scripted(app: &App) -> Vec<Group> {
    let tool = &app.cinematics;
    let (Some(row), Some(piece)) = (tool.row(), tool.piece()) else { return Vec::new() };
    let on = |t: &Target| tool.picked.as_ref() == Some(t);
    let mut shots = Group::new("shots", "Shots", Icon::Camera, "What the camera sees, one after another", "none");
    shots.entries = piece
        .shots
        .iter()
        .map(|s| {
            let target = Target::Shot(s.index, s.points.first().cloned());
            let words = s.points.first().map_or_else(|| s.call.clone(), Clone::clone);
            Entry { note: seconds(s.ticks), at: Some(s.start), on: on(&target), ..entry(format!("shot-{}", s.index), words, Icon::Camera, "A shot of the script", Of::Script(target)) }
        })
        .collect();
    let mut people = Group::new("people", "Who is in it", Icon::Players, "The people and things its script moves", "nobody");
    people.entries = piece
        .actors
        .iter()
        .enumerate()
        .map(|(n, a)| {
            let target = Target::Actor(a.name.clone());
            let icon = if a.kind == ActorKind::Ai { Icon::Squad } else { Icon::Players };
            Entry { on: on(&target), ..entry(format!("person-{n}"), &a.name, icon, "Somebody its script moves", Of::Script(target)) }
        })
        .collect();
    let mut marks = Group::new("marks", "Marks", Icon::Target, "The places its script names", "none");
    marks.entries = row
        .flags
        .iter()
        .enumerate()
        .map(|(n, f)| {
            let target = Target::Flag(f.clone());
            Entry { on: on(&target), ..entry(format!("flag-{n}"), f, Icon::Target, "A place its script names", Of::Script(target)) }
        })
        .collect();
    let mut titles = Group::new("titles", "Titles", Icon::Text, "Words on the screen", "none");
    let mut sound = Group::new("sound", "Sound", Icon::Sound, "Lines, music and noises", "none");
    for (n, l) in piece.lines.iter().enumerate() {
        let target = Target::Call(l.span);
        let sounds = l.sound.is_some();
        let words = l.text.clone().or_else(|| l.sound.as_deref().map(|s| leaf(s).to_owned())).unwrap_or_else(|| l.call.clone());
        let icon = if sounds { Icon::Sound } else { Icon::Text };
        let row = Entry { note: seconds(l.tick), at: Some(l.tick), on: on(&target), ..entry(format!("line-{n}"), words, icon, "A press goes to when it starts", Of::Script(target)) };
        if sounds { sound.entries.push(row) } else { titles.entries.push(row) }
    }
    let mut points = Group::new("points", "Camera points", Icon::Camera, "The camera points it takes its shots from", "none");
    if let Some(level) = tool.level() {
        let used: BTreeSet<usize> = path(&row.timeline, &level.points).into_iter().collect();
        points.entries = used
            .into_iter()
            .filter_map(|i| Some((i, level.points.get(i)?)))
            .map(|(i, p)| Entry { on: tool.point == Some(i), ..entry(format!("point-{i}"), &p.name, Icon::Camera, "A press shows it in the level, to move or turn", Of::Point(i)) })
            .collect();
    }
    let mut moments = Group::new("moments", "Moments", Icon::Flag, "Your named marks on the ruler. They stay until you close the level", "none");
    moments.entries = tool.markers_shown().iter().enumerate().map(|(n, m)| Entry { note: seconds(m.tick), at: Some(m.tick), ..entry(format!("moment-{n}"), &m.name, Icon::Flag, "A press goes there. Right click to name it", Of::Moment { mine: false, key: n as u64 }) }).collect();
    vec![shots, people, marks, titles, sound, points, moments]
}

/// The cinematics of the open level: the package's and the disc's, then the
/// scripts that only help them.
fn scenes(app: &App) -> Vec<Group> {
    let tool = &app.cinematics;
    let mut all = Group::new("level", "In this level", Icon::Film, "Every cinematic of the level, yours first", "none");
    let mut help = Group::new("helpers", "Helper scripts", Icon::Script, "Scripts that set one up or clear up after it", "none");
    let Some(Ok(rows)) = &tool.rows else { return vec![all] };
    for row in rows {
        let yours = tool.authored.index(&row.name);
        let on = tool.selected.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&row.name));
        let words = yours.and_then(|i| tool.authored.docs.get(i)).map_or_else(|| row.name.clone(), |d| d.title.clone());
        let (icon, does) = if yours.is_some() { (Icon::Film, "One of your package's") } else { (Icon::Disc, "The level's own, on the disc") };
        let made = Entry { note: seconds(row.timeline.ticks), on, ..entry(format!("scene-{}", row.name), words, icon, does, Of::Scene(row.name.clone())) };
        if yours.is_some() {
            all.entries.insert(0, made);
        } else if is_helper(row) {
            help.entries.push(made);
        } else {
            all.entries.push(made);
        }
    }
    if help.entries.is_empty() { vec![all] } else { vec![all, help] }
}

/// Where what is picked stands.
fn place(app: &App) -> Option<Vec3> {
    let tool = &app.cinematics;
    if let Some((doc, line)) = own(app) {
        return match tool.authored.picked? {
            Pick::Point(i) => doc.points.get(i).map(|p| p.position),
            Pick::Flag(i) => doc.flags.get(i).map(|f| f.position),
            Pick::Clip(id) => match line.main.track_of(id).ok()? {
                track if track.kind == Kind::Camera => stage::eye(app, line.main.clip(id).ok()?.at).map(|e| e.at),
                track => stand(app, track.actor.as_deref()?),
            },
            Pick::Track(id) => stand(app, line.main.actor_of(id)?),
            Pick::Title(_) | Pick::Shot(_) => None,
        };
    }
    let level = tool.level()?;
    match tool.picked.as_ref() {
        Some(Target::Shot(i, _)) => stage::eye(app, tool.piece()?.shots.get(*i)?.start).map(|e| e.at),
        Some(Target::Actor(name)) => tool.piece()?.actors.iter().find(|a| &a.name == name)?.stand_at(tool.shown_tick(), &level.flags).map(|s| s.position),
        Some(Target::Flag(name)) => level.flags.iter().find(|f| f.name.eq_ignore_ascii_case(name)).map(|f| f.position),
        _ => level.points.get(tool.point?).map(|p| p.position),
    }
}

fn stand(app: &App, name: &str) -> Option<Vec3> {
    let (doc, _) = own(app)?;
    let player = ::workspace::cinematic::Player::new(doc).ok()?;
    player.place_of(name, f64::from(app.cinematics.shown_tick())).map(|(at, _)| at.map(|v| v as f32))
}

impl Tree {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        use crate::ui::kit::layout::{Area, Dock};
        let ui = cx.ui;
        interact::panel(ui, Panel::Page);
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |head| {
            bar::ground(ui, head.width(), head.height());
            bar::ends(ui, head.width(), 2.0 * size::TOOL + bar::NEXT, |end| match end {
                bar::End::Left => Self::looks(cx),
                bar::End::Right => self.adds(cx),
            });
        });
        pane.search(|search| {
            interact::find_here(ui, Panel::Page);
            let tip = Tip::new("Search", "Finds what is in it, and the level's other cinematics, by name").key(Bound::Shell(Command::Find));
            field::search(ui, "cine-find", tip, "Search this cinematic", &mut self.find, search.width());
        });
        pane.fill(|body| {
            let room = body.size();
            crate::ui::kit::row::Rows::default().actions().scroll(ui, "##cine-rows", room, || self.rows(cx, room));
        });
    }

    fn looks(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let shown = !cx.app.cinematics.hide_points;
        if Tool::new("cine-points", Icon::Show, "Cameras and marks in the level", "Draws them in the picture, to pick and to drag").switch(shown).show(ui) {
            cx.actions.push(act(CinematicAction::ShowPoints(!shown)));
        }
        bar::next(ui);
        let at = place(cx.app);
        let off = at.is_none().then_some("Pick something that has a place first");
        if Tool::new("cine-target", Icon::Target, "Go to what is picked", "Shows the level, with it in the middle").off(off).show(ui)
            && let Some(at) = at
        {
            stage::go(cx.app, at);
            cx.actions.push(act(CinematicAction::See(See::Level)));
        }
    }

    fn adds(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if Tool::new("cine-short", Icon::Filter, "Only what it has", "Leaves out the kinds with nothing in them").switch(self.short).show(ui) {
            self.short = !self.short;
        }
        bar::next(ui);
        if Tool::new("cine-tree-add", Icon::Add, "Add", "Puts something new in the cinematic").show(ui) {
            menu::open_below(ui, ADD, false);
        }
        if let Some(_list) = menu::popup(ui, ADD) {
            let head = cx.app.cinematics.playhead;
            menus::add(cx, head);
        }
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let app = &*cx.app;
        let shown = app.cinematics.row().is_some();
        let mut groups = if own(app).is_some() { mine(app) } else { scripted(app) };
        // Camera points and named moments get groups once there are any.
        groups.retain(|g| !g.entries.is_empty() || (!self.short && !matches!(g.key, "points" | "moments")));
        // With nothing shown, the list to pick from opens.
        if self.shown != Some(shown) {
            if shown { self.shut.insert("level"); } else { self.shut.remove("level"); }
            self.shown = Some(shown);
        }
        groups.extend(scenes(app));
        if let Some(why) = &app.cinematics.scripts_why {
            feedback::message(ui, Level::Warning, &format!("The level's scripts do not read: {why}"), room[0]);
        }
        if let Some(Err(why)) = &app.cinematics.rows {
            feedback::message(ui, Level::Warning, why, room[0]);
        }
        let find = self.find.trim().to_owned();
        let mut any = false;
        for group in groups {
            let Group { key, words, icon, does, none, mut entries } = group;
            if !find.is_empty() {
                entries.retain(|e| fits(&e.words, &find).is_some());
                if entries.is_empty() {
                    continue;
                }
            }
            any = true;
            let open = !find.is_empty() || !self.shut.contains(key);
            let note = if entries.is_empty() { none.to_owned() } else { entries.len().to_string() };
            let hit = Row::new(&format!("cine-group-{key}"), words).icon(icon).note(&note).tree(0, (!entries.is_empty()).then_some(open)).dim(entries.is_empty() && key != "people").holds_nothing(entries.is_empty()).does(does).show(ui);
            if hit.fold.is_some() || hit.clicked {
                if open {
                    self.shut.insert(key);
                } else {
                    self.shut.remove(key);
                }
            }
            if open {
                for e in entries {
                    row(cx, e, &mut self.naming);
                }
            }
        }
        any |= crate::ui::cinematic_drafts::tree(cx, &find);
        if !any && !find.is_empty() && feedback::empty(ui, "cine-find-none", Icon::Search, "Nothing by that name", "Try a part of it", Some(("Clear", "Empties the search")), [room[0], 5.0 * size::ROW]) {
            self.find.clear();
        }
        drag::scroll_near_edge(ui);
    }
}

/// One row, and what a press, a drag and a right click on it do.
fn row(cx: &mut Cx<'_, '_>, e: Entry, naming: &mut Option<Draft<(String, Of)>>) {
    let ui = cx.ui;
    let id = format!("cine-row-{}", e.id);
    let scope = name_scope(cx.app, &e.of);
    if let Some(draft) = naming.as_mut().filter(|draft| draft.of.1 == e.of && scope.as_ref() == Some(&draft.of.0)) {
        let script = draft.of.0.clone();
        if draft.row_checked(ui, "cine-row-name", size::ROW, |name| renamed(cx.app, &script, &e.of, name)).is_some() {
            *naming = None;
        }
        return;
    }
    let hit = Row::new(&id, &e.words).icon(e.icon).note(&e.note).tree(1, None).selected(e.on, cx.focused).dim(e.dim).does(e.does).show(ui);
    if let Of::Mine(Pick::Point(_)) = e.of {
        drag::carry(ui, &hit.at, || Carried {
            what: Cargo::Entry { of: POINT.into(), key: e.words.clone() },
            name: e.words.clone(),
            icon: Icon::Camera,
            picture: None,
            count: 1,
        });
    }
    if hit.clicked {
        cx.actions.extend(pick(&e));
    }
    if hit.opened {
        cx.show_pane(super::PROPERTIES);
    }
    let menued = !matches!(e.of, Of::Point(_));
    if !menued {
        return;
    }
    let may_name = scope.is_some();
    let mut start = may_name && hit.rename;
    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
        if may_name {
            start |= MenuRow::new("cine-row-rename", "Rename").does("Changes the name shown here").key(Bound::Own("F2")).show(ui);
            menu::rule(ui);
        }
        match &e.of {
            Of::Mine(Pick::Clip(clip)) => {
                if let Some((_, line)) = own(cx.app) {
                    menus::clip(cx, &line, *clip);
                }
            }
            Of::Mine(pick) => menus::thing(cx, *pick),
            Of::Somebody(_, name) => {
                if let Some((_, line)) = own(cx.app) {
                    menus::actor(cx, &line, name, true);
                }
            }
            Of::Script(_) => menus::mine(cx),
            Of::Scene(name) => menus::scene(cx, name),
            Of::Moment { mine, key } => menus::moment(cx, *mine, *key),
            Of::Point(_) => {}
        }
    }
    if start && let Some(scene) = scope {
        *naming = Some(Draft::new((scene, e.of), &e.words));
        crate::perf::keep_drawing("cinematic rename");
    }
}

fn name_scope(app: &App, of: &Of) -> Option<String> {
    match of {
        Of::Scene(script) => app.cinematics.authored.doc(script).map(|doc| doc.script.clone()),
        Of::Mine(Pick::Clip(_)) | Of::Somebody(..) | Of::Moment { mine: true, .. } => own(app).map(|(doc, _)| doc.script.clone()),
        Of::Moment { mine: false, .. } => app.cinematics.row().map(|row| row.name.clone()),
        _ => None,
    }
}

fn renamed(app: &mut App, script: &str, of: &Of, name: &str) -> Result<(), String> {
    let edit = match of {
        Of::Scene(_) => Edit::About { title: Some(name.to_owned()), start: None, watching: None },
        Of::Mine(Pick::Clip(id)) => Edit::Line(vec![acts::called(*id, name)]),
        Of::Somebody(_, actor) => {
            let (_, line) = own(app).ok_or("The cinematic is no longer open")?;
            side::available_actor(&line, actor, name)?;
            let mut to = line.actor(actor).ok_or("This actor is no longer in the cast")?.clone();
            to.name = name.to_owned();
            Edit::Line(vec![Change::SetActor { actor: actor.clone(), to }])
        }
        Of::Moment { mine: true, key } => Edit::Line(vec![Change::SetMark { mark: *key, from: None, to: None, text: Some(name.to_owned()) }]),
        Of::Moment { mine: false, key } => {
            return app.cinematic_marker_set(*key as usize, None, Some(name)).map(drop).map_err(|why| why.message().to_owned());
        }
        _ => return Err("This item has no editable name".into()),
    };
    app.cinematic_author(Some(script), edit).map(drop).map_err(|why| why.message().to_owned())
}

/// What a press on a row does.
fn pick(e: &Entry) -> Vec<Action> {
    let mut asked = match &e.of {
        Of::Mine(pick) => vec![act(CinematicAction::AuthorPick(Some(*pick)))],
        Of::Somebody(folder, _) => vec![act(CinematicAction::AuthorPick(folder.map(Pick::Track)))],
        Of::Script(target) => vec![act(CinematicAction::Pick(Some(target.clone())))],
        Of::Point(i) => vec![act(CinematicAction::Pick(None)), act(CinematicAction::SelectPoint(Some(*i)))],
        Of::Moment { .. } => Vec::new(),
        Of::Scene(name) => vec![act(CinematicAction::NewForm(None)), act(CinematicAction::Select(name.clone()))],
    };
    if let Some(at) = e.at {
        tracks::to(&mut asked, at);
    }
    asked
}
