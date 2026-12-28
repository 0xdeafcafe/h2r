//! The tabs beside Properties: what of the cinematic no package holds yet,
//! what starts it, and the times it was saved.

use hs::Item;

use ::workspace::cinematic::differs::{Part, Way, differs};
use ::workspace::cinematic::timeline::{Clip, Kind, Timeline, What};
use ::workspace::cinematic::{Cinematic as Document, Start, Watcher};
use ::workspace::journal::Row as Saved;

use super::{act, own, tracks};
use crate::app::changes_history::{author, when};
use crate::app::cinematics::authored::Pick;
use crate::app::cinematics::bsp::call_at;
use crate::app::cinematics::sheet::{clip_name, seconds};
use crate::app::cinematics::words::sentence;
use crate::app::package_journal::ChangeRef;
use crate::app::shell::Dest;
use crate::app::{Action, App, CinematicAction, ScriptAction};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

pub(super) const CHANGES: &str = "cine-changes";
pub(super) const USED: &str = "cine-used-by";
pub(super) const HISTORY: &str = "cine-history";

/// One part that differs, as its row says it.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    part: Part,
    words: String,
    /// What it was and is, or what of it changed.
    note: String,
    icon: Icon,
    pick: Option<Pick>,
    at: Option<u32>,
}

/// What of `clip` changed: each by its name and by its two values.
fn of_clip(was: &Clip, now: &Clip) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let mut say = |name, a: String, b: String| {
        if a != b {
            out.push((name, format!("{name} {a} \u{2192} {b}")));
        }
    };
    say("Name", was.name.clone(), now.name.clone());
    say("Starts", seconds(was.at), seconds(now.at));
    say("Lasts", seconds(was.len), seconds(now.len));
    say("Fades in", seconds(was.fade_in.ticks), seconds(now.fade_in.ticks));
    say("Fades out", seconds(was.fade_out.ticks), seconds(now.fade_out.ticks));
    let plays = |c: &Clip| if c.mute { "off" } else { "on" }.to_owned();
    say("In it", plays(was), plays(now));
    match (&was.what, &now.what) {
        (What::Camera(a), What::Camera(b)) => {
            let parts = [("Camera", a.stand != b.stand), ("Looks at", a.look != b.look), ("Lens", a.fov != b.fov), ("Shakes", a.shake != b.shake)];
            out.extend(parts.into_iter().filter(|(_, other)| *other).map(|(name, _)| (name, name.to_owned())));
        }
        (a, b) if a != b => out.push(("What it does", "What it does".to_owned())),
        _ => {}
    }
    if out.is_empty() {
        // An ease, a speed or a group: smaller than the words above.
        out.push(("How it plays", "How it plays".to_owned()));
    }
    out
}

fn clip_note(was: &Timeline, now: &Clip) -> String {
    let Ok(was) = was.main.clip(now.id) else { return "new".to_owned() };
    let changed = of_clip(was, now);
    match &changed[..] {
        [(_, one)] => one.clone(),
        many => many.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", "),
    }
}

fn starts(start: &Start) -> String {
    match start {
        Start::Event => "When a script says".to_owned(),
        Start::Level => "As the level starts".to_owned(),
        Start::Script { script } => format!("After {script}"),
    }
}

fn watched(doc: &Document) -> String {
    let player = match doc.watching.player {
        Watcher::Hidden => "Player hidden",
        Watcher::Still => "Player still",
        Watcher::Free => "Player free",
    };
    format!("{player}, {}", if doc.watching.bars { "black bars" } else { "no bars" })
}

/// The parts of `now` that are not as `saved` has them.
fn lines(saved: &Document, now: &Document) -> Vec<Line> {
    let (was, is) = (saved.to_timeline(), now.to_timeline());
    let differs = differs(saved, now);
    let plain = |way: Way| match way {
        Way::Added => "new",
        Way::Changed => "changed",
        Way::Gone => "taken away",
    };
    let two = |a: String, b: String| format!("{a} \u{2192} {b}");
    differs
        .into_iter()
        .map(|(part, way)| {
            let made = |words: &str, note: String, icon: Icon, pick: Option<Pick>, at: Option<u32>| Line { part: part.clone(), words: words.to_owned(), note, icon, pick, at };
            let there = way != Way::Gone;
            match &part {
                Part::Title => made("Name", two(saved.title.clone(), now.title.clone()), Icon::Film, None, None),
                Part::Start => made("Plays", two(starts(&saved.start), starts(&now.start)), Icon::Script, None, None),
                Part::Watching => made("While it plays", two(watched(saved), watched(now)), Icon::Show, None, None),
                Part::Rest => made("Its length and what repeats", plain(way).to_owned(), Icon::Clock, None, None),
                Part::Point(name) => {
                    let at = now.points.iter().position(|p| p.name == *name);
                    made(name, plain(way).to_owned(), Icon::Camera, at.map(Pick::Point), None)
                }
                Part::Flag(name) => {
                    let at = now.flags.iter().position(|f| f.name == *name);
                    made(name, plain(way).to_owned(), Icon::Target, at.map(Pick::Flag), None)
                }
                Part::Actor(name) => {
                    let folder = is.main.tracks.iter().find(|t| t.actor.as_deref() == Some(name) && t.within.is_none());
                    made(name, plain(way).to_owned(), Icon::Players, folder.map(|t| Pick::Track(t.id)), None)
                }
                Part::Mark(id) => {
                    let of = if there { &is } else { &was };
                    let mark = of.main.marks.iter().find(|m| m.id == *id);
                    made(mark.map_or("Moment", |m| m.text.as_str()), plain(way).to_owned(), Icon::Flag, None, mark.filter(|_| there).map(|m| m.from))
                }
                Part::Track(id) => {
                    let of = if there { &is } else { &was };
                    let name = of.main.track(*id).map_or("Track", |t| t.name.as_str());
                    made(name, plain(way).to_owned(), Icon::Folder, there.then_some(Pick::Track(*id)), None)
                }
                Part::Clip(id) => {
                    let of = if there { &is } else { &was };
                    let Ok(clip) = of.main.clip(*id) else { return made("Part", plain(way).to_owned(), Icon::Film, None, None) };
                    let icon = match clip.what.kind() {
                        Kind::Camera => Icon::Camera,
                        Kind::Dialogue => Icon::Mic,
                        Kind::Sound => Icon::Sound,
                        Kind::Title => Icon::Text,
                        Kind::Event => Icon::Script,
                        _ => Icon::Film,
                    };
                    let note = if way == Way::Changed { clip_note(&was, clip) } else { plain(way).to_owned() };
                    made(&clip_name(clip), note, icon, there.then_some(Pick::Clip(*id)), there.then_some(clip.at))
                }
            }
        })
        .collect()
}

/// What starts the cinematic or comes after it.
#[derive(Clone, Debug, PartialEq)]
enum User {
    /// The level itself, as it starts.
    Level,
    /// Script `item` of the level's, by its name.
    Script(Item, String),
    /// Another cinematic that plays after it.
    Scene(String, String),
}

fn users(app: &App) -> Vec<User> {
    let Some(row) = app.cinematics.row() else { return Vec::new() };
    let name = row.name.as_str();
    let mut out = Vec::new();
    let start = own(app).map(|(doc, _)| doc.start.clone());
    if start == Some(Start::Level) || row.kind == "startup" {
        out.push(User::Level);
    }
    let after = if let Some(Start::Script { script }) = start { Some(script) } else { None };
    if let Ok(loaded) = app.scripts_loaded() {
        for e in loaded.entries.iter().filter(|e| e.kind != "global" && !e.source.name.eq_ignore_ascii_case(name)) {
            let starts = after.as_ref().is_some_and(|a| a.eq_ignore_ascii_case(&e.source.name));
            if starts || call_at(&e.source.source, name).is_some() {
                out.push(User::Script(e.source.item, e.source.name.clone()));
            }
        }
    }
    let waits = |d: &&Document| matches!(&d.start, Start::Script { script } if script.eq_ignore_ascii_case(name));
    out.extend(app.cinematics.authored.docs.iter().filter(waits).map(|d| User::Scene(d.script.clone(), d.title.clone())));
    out
}

/// A time a package saved it.
struct Kept {
    change: ChangeRef,
    package: String,
    at: String,
    by: String,
}

#[derive(Default)]
pub(super) struct Beside {
    /// The saves, and the file and the packages' revision they are of.
    past: Option<((String, std::path::PathBuf, u64), Vec<Kept>, Vec<String>)>,
}

/// Every package's saves of the file at `path`, the latest first, and why a
/// package could not be read.
fn past(app: &App, path: &str) -> (Vec<Kept>, Vec<String>) {
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let holds = |row: &Saved| matches!(row, Saved::File(f) if f.file.eq_ignore_ascii_case(path));
    for package in app.package_summaries().iter() {
        match app.change_list(&package.id) {
            Ok(all) => out.extend(all.iter().filter(|c| c.rows.iter().any(holds)).map(|c| Kept {
                change: ChangeRef::new(&package.id, c),
                package: package.name.clone(),
                at: c.at.clone(),
                by: c.by.clone(),
            })),
            Err(why) => errors.push(format!("{}: {why}", package.name)),
        }
    }
    out.sort_by(|a, b| b.at.cmp(&a.at));
    (out, errors)
}

/// The count after pane `id`'s name.
pub(super) fn note(app: &App, id: &str) -> Option<String> {
    let count = match id {
        CHANGES => own(app).map_or(0, |(doc, _)| differs(&app.cinematics.authored.kept(doc), doc).len()),
        USED => users(app).len(),
        _ => 0,
    };
    (count > 0).then(|| count.to_string())
}

impl Beside {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        match id {
            CHANGES => changes(cx),
            USED => used_by(cx),
            _ => self.history(cx),
        }
    }

    fn history(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(path) = own(cx.app).map(|(doc, _)| doc.source_path()) else { return theirs(cx) };
        let of = (path, cx.app.data_root(), cx.app.package_sets.rev());
        if self.past.as_ref().is_none_or(|(was, ..)| *was != of) {
            let (all, errors) = past(cx.app, &of.0);
            self.past = Some((of, all, errors));
        }
        let Some((_, all, errors)) = &self.past else { return };
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        for why in errors {
            dock.top(size::MESSAGE_ROW, |line| feedback::message(ui, Level::Error, why, line.width()));
        }
        let mut open = None;
        dock.fill(|body| {
            if all.is_empty() {
                feedback::empty(ui, "cine-history-none", Icon::Clock, "Not saved yet", "Each save of it is listed here", None, body.size());
                return;
            }
            Rows::default().scroll(ui, "##cine-history-rows", body.size(), || {
                for kept in all {
                    let does = format!("{}, {}. A click opens the change", when(&kept.at), author(&kept.by));
                    let id = format!("cine-history-{}-{}", kept.change.package, kept.change.id);
                    if Row::new(&id, &kept.change.name).icon(Icon::Package).note(&kept.package).tree(0, None).does(&does).show(ui).clicked {
                        open = Some(kept.change.clone());
                    }
                }
            });
        });
        if let Some(change) = open {
            cx.app.open_change(&change.package, &change.id);
        }
    }
}

/// What a level's own says in a tab only a package's has.
fn theirs(cx: &mut Cx<'_, '_>) {
    let (words, hint) = match super::fixed(cx.app) {
        Some(why) if cx.app.cinematics.row().is_some() => ("It is as it is on the disc", why),
        _ => ("No cinematic is picked", "Pick one at the left, or make one"),
    };
    feedback::empty(cx.ui, "cine-beside-none", Icon::Film, words, hint, None, cx.room);
}

fn changes(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some((name, all)) = own(cx.app).map(|(doc, _)| (doc.script.clone(), lines(&cx.app.cinematics.authored.kept(doc), doc))) else {
        return theirs(cx);
    };
    if all.is_empty() {
        feedback::empty(ui, "cine-changes-none", Icon::Save, "Everything in it is saved", "What you change is listed here until it is", None, cx.room);
        return;
    }
    let picked = cx.app.cinematics.authored.picked;
    let (mut back, mut go) = (None, None);
    Rows::default().actions().scroll(ui, "##cine-changes-rows", cx.room, || {
        for (n, line) in all.iter().enumerate() {
            let on = line.pick.is_some() && line.pick == picked;
            let does = if line.note.is_empty() { "Not saved yet".to_owned() } else { format!("{}. Not saved yet", line.note) };
            let hit = Row::new(&format!("cine-change-{n}"), &line.words)
                .icon(line.icon)
                .note(&line.note)
                .tree(0, None)
                .selected(on, cx.focused)
                .does(&does)
                .trail_on_hover(Icon::Undo, "Put back", "Makes this part as it was saved. One Undo takes it back")
                .show(ui);
            if hit.trail {
                back = Some(line.part.clone());
            } else if hit.clicked || hit.opened {
                go = Some((line.pick, line.at, hit.opened));
            }
        }
    });
    if let Some(part) = back
        && let Err(why) = cx.app.cinematic_put_back(&name, &part)
    {
        cx.app.info(sentence(why.message()));
    }
    if let Some((pick, at, open)) = go {
        cx.actions.push(act(CinematicAction::AuthorPick(pick)));
        if let Some(at) = at {
            tracks::to(cx.actions, at);
        }
        if open {
            cx.show_pane(super::PROPERTIES);
        }
    }
}

fn used_by(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let all = users(cx.app);
    if cx.app.cinematics.row().is_none() {
        return theirs(cx);
    }
    if all.is_empty() {
        let hint = "Plays, in the cinematic's Properties, can start it with the level or after a script";
        feedback::empty(ui, "cine-used-none", Icon::Link, "Nothing starts it yet", hint, None, cx.room);
        return;
    }
    let mut go = None;
    Rows::default().scroll(ui, "##cine-used-rows", cx.room, || {
        for (n, user) in all.iter().enumerate() {
            let (words, icon, note, does) = match user {
                User::Level => ("The level", Icon::Level, "as it starts", "It plays by itself as the level starts"),
                User::Script(_, name) => (name.as_str(), Icon::Script, "script", "Opens the script that starts it"),
                User::Scene(_, title) => (title.as_str(), Icon::Film, "plays after it", "Shows the cinematic that plays after it"),
            };
            let hit = Row::new(&format!("cine-user-{n}"), words).icon(icon).note(note).tree(0, None).does(does).show(ui);
            if hit.clicked || hit.opened {
                go = Some(user.clone());
            }
        }
    });
    match go {
        Some(User::Script(item, _)) => cx.actions.extend([Action::Go(Dest::Key("scripts".into())), Action::Script(ScriptAction::Select(item))]),
        Some(User::Scene(script, _)) => cx.actions.push(act(CinematicAction::Select(script))),
        Some(User::Level) | None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::cinematics::{acts, line};
    use ::workspace::cinematic::differs::put_back;
    use ::workspace::cinematic::timeline::TitleCard;

    #[test]
    fn a_change_says_what_it_was_and_goes_back() {
        let mut doc = Document::new("Lake", "example");
        let made = line::change(&mut doc, &[line::put(None, "one", 30, 60, What::Title(TitleCard { title: "t".into(), text: "The lake".into() }))]).unwrap();
        let id = *made.last().unwrap();
        let saved = doc.clone();
        assert_eq!(lines(&saved, &doc), []);
        let clip = doc.to_timeline().main.clip(id).unwrap().clone();
        line::change(&mut doc, &[acts::lasts(&clip, 90)]).unwrap();
        let all = lines(&saved, &doc);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].words.as_str(), all[0].note.as_str()), ("The lake", "Lasts 2.0 s \u{2192} 3.0 s"));
        assert_eq!((all[0].pick, all[0].at), (Some(Pick::Clip(id)), Some(30)));
        line::change(&mut doc, &[acts::called(id, "two")]).unwrap();
        assert_eq!(lines(&saved, &doc)[0].note, "Name, Lasts");
        put_back(&mut doc, &saved, &all[0].part).unwrap();
        assert_eq!(lines(&saved, &doc), []);
    }
}
