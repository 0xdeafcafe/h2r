//! The lists at the left: what is in the film, and the props, the people and
//! the sounds of the disc that go into one.

use std::collections::BTreeSet;

use film_desk::{Edit, Part, laid};
use short_film::{AudioSource, Id};

use super::picture::thumb;
use super::{Goes, Shared, act, edit, secs};
use crate::app::App;
use crate::app::film::Act;
use crate::app::film::found::{Body, Found, Kind};
use crate::app::film::video::WHERE;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::choice::{Card, cards};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, pane_search};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::model::parts::{thousands, tools};
use crate::ui::shell::Cx;

/// The lists things are carried from.
pub(super) const PEOPLE_OF: &str = "film-people";
pub(super) const PROPS_OF: &str = "film-props";
pub(super) const SOUNDS_OF: &str = "film-sounds";

const ADD: &str = "##film-add";
/// How tall a picture of a prop is, and how many there are in a row.
const PROP_H: f32 = 54.0;
const ACROSS: usize = 3;
const SCOPES: [(&str, &str); 3] =
    [("All", "Every sound of the game, and the film's own"), ("Sounds", "Feet, things and creatures"), ("Music", "The game's music. One let go of plays under the whole film")];

#[derive(Default)]
pub(super) struct Lists {
    folded: BTreeSet<&'static str>,
    /// The bodies whose other looks are shown.
    looks: BTreeSet<String>,
    find: [String; 3],
    caret: [bool; 3],
    scope: usize,
}

/// What a thing carried from a list is.
fn carried(of: &str, key: &str, name: &str, icon: Icon) -> Carried {
    Carried { what: Cargo::Entry { of: of.to_owned(), key: key.to_owned() }, name: name.to_owned(), icon, picture: None, count: 1 }
}

/// Put whoever or whatever `who` names (`Body::key`) into the film at `at`,
/// or beside the others.
pub(super) fn add(app: &mut App, who: &str, at: Option<[f64; 3]>) {
    let found = &app.film.found;
    let change = if let Some(body) = found.person(who) {
        Edit::AddPerson { who: body.cast(), at }
    } else if let Some(body) = found.body(who) {
        Edit::AddProp { name: body.name.clone(), model: body.model.clone(), map: Some(body.map.clone()), variant: body.variant.clone(), at }
    } else {
        app.film.said = Some(Err(format!("{who} is not in the levels read so far")));
        return;
    };
    edit(app, &change, None);
}

/// Pictures of `rows` from here down, to drag or to press. Answers the one
/// that is pressed.
fn pictures(cx: &mut Cx<'_, '_>, of: &str, icon: Icon, rows: &[Body]) -> Option<String> {
    let ui = cx.ui;
    // Only those in sight ask for their picture.
    let tall = Card::height(PROP_H) + crate::ui::kit::tokens::space::EDGE;
    let ([x, top], _) = Area::here(ui, [1.0, tall]).corners();
    let sight = |k: usize| {
        let y = top + (k / ACROSS) as f32 * tall;
        ui.is_rect_visible_min_max([x, y], [x + 1.0, y + tall])
    };
    let pictures: Vec<_> = rows.iter().enumerate().map(|(k, body)| if sight(k) { thumb(cx, body) } else { None }).collect();
    let does = "Drag it onto the stage. A press puts it beside the others";
    let keys: Vec<String> = rows.iter().map(Body::key).collect();
    let ids: Vec<String> = keys.iter().map(|key| format!("{of}-{key}")).collect();
    let all: Vec<Card<'_>> =
        rows.iter().zip(&ids).zip(&pictures).map(|((body, id), picture)| Card { id, tip: Tip::new(&body.name, does), picture: *picture, icon, selected: false, off: None }).collect();
    let mut pressed = None;
    cards(ui, ACROSS, PROP_H, &all, |k, on| {
        drag::carry(ui, on, || Carried { picture: pictures[k].map(|(id, _)| id), ..carried(of, &keys[k], &rows[k].name, icon) });
        if on.clicked && !drag::carrying() {
            pressed = Some(keys[k].clone());
        }
    });
    pressed
}

impl Lists {
    /// Everything the film has, under what it is.
    pub(super) fn film(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let picked = cx.app.film.desk.as_ref().and_then(|d| d.picked());
        let none = picked.is_none().then_some("Pick something in the list first");
        tools(ui, || {
            if Tool::new("film-look-at", Icon::Target, "Go to it", "Puts the playhead where what is picked starts").off(none).show(ui)
                && let Some(at) = picked.and_then(|id| starts(cx.app, id))
            {
                act(cx.app, &Act::Go { at });
            }
            bar::next(ui);
            if Tool::new("film-remove", Icon::Delete, "Take it out", "Takes what is picked out of the film. Undo brings it back").off(none).show(ui) {
                super::remove_picked(cx.app);
            }
            bar::next(ui);
            if Tool::new("film-add", Icon::Add, "Add", "Puts another person, prop, light, shot, line or title in").more().show(ui) {
                menu::open_below(ui, ADD, false);
            }
        });
        if let Some(_list) = menu::popup(ui, ADD) {
            add_rows(cx);
        }
        let Some(desk) = &cx.app.film.desk else { return };
        let film = desk.film();
        let (mut pick, mut fold) = (None, None);
        let room = [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(size::ROW)];
        scroll(ui, "##film-in", room, || {
            let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 0.0]));
            Row::new("film-whole", &film.name).tree(0, None).icon(Icon::Film).note(&secs(desk.length())).does("The film. Its name is changed under Cameras").show(ui);
            let mut group = |id: &'static str, words: &str, icon: Icon, rows: Vec<(Id, String, String)>| {
                let open = !self.folded.contains(id);
                let count = rows.len().to_string();
                let head = Row::new(id, words).tree(1, Some(open)).icon(icon).note(&count).does("Folds and opens its list").show(ui);
                if head.fold.is_some() || head.clicked {
                    fold = Some(id);
                }
                for (id, name, note) in rows.iter().filter(|_| open) {
                    let on = desk.picked() == Some(*id);
                    let row = format!("film-row-{id}");
                    if Row::new(&row, name).tree(2, None).icon(icon).note(note).selected(on, cx.focused).does("Picks it. The pane at the right is then about it").show(ui).clicked {
                        pick = Some(*id);
                    }
                }
            };
            let none = String::new;
            group("film-has-people", "Who is in it", Icon::Players, film.people.iter().map(|p| (p.id, p.name.clone(), none())).collect());
            group("film-has-props", "Props", Icon::Crate, film.props.iter().map(|p| (p.id, p.name.clone(), none())).collect());
            group("film-has-lights", "Lights", Icon::Light, film.lights.iter().map(|l| (l.id, l.name.clone(), format!("{:.0}%", l.strength * 100.0))).collect());
            group("film-has-shots", "Shots", Icon::Camera, laid(film).into_iter().map(|s| (s.id, s.name.clone(), secs(s.seconds()))).collect());
            group("film-has-lines", "Lines", Icon::Chat, film.lines.iter().map(|l| (l.id, if l.text.trim().is_empty() { "No words yet".to_owned() } else { l.text.clone() }, secs(l.span.duration()))).collect());
            let cues = film.sounds.iter().chain(&film.music);
            group("film-has-sounds", "Sounds and music", Icon::Sound, cues.map(|c| (c.id, cx.app.film_named(c.id).unwrap_or_default(), secs(c.span.duration()))).collect());
            if !film.titles.is_empty() {
                group("film-has-titles", "Titles", Icon::Text, film.titles.iter().map(|t| (t.id, t.text.clone(), secs(t.span.duration()))).collect());
            }
        });
        if let Some(id) = fold
            && !self.folded.remove(id)
        {
            self.folded.insert(id);
        }
        if let Some(id) = pick {
            act(cx.app, &Act::Pick { id: Some(id) });
        }
    }

    pub(super) fn props(&mut self, cx: &mut Cx<'_, '_>) {
        let count = cx.app.film.found.props.len();
        self.bodies(cx, 0, PROPS_OF, &format!("Search {} props", thousands(count)), "No props yet");
    }

    pub(super) fn people(&mut self, cx: &mut Cx<'_, '_>) {
        let count = cx.app.film.found.people.len();
        self.bodies(cx, 1, PEOPLE_OF, &format!("Search {} people and creatures", thousands(count)), "Nobody yet");
    }

    /// Pictures of people or props. One is dragged onto the stage, or put
    /// beside the others with a press. Each body is there once, and its other
    /// looks are folded away below: a search shows all it finds.
    fn bodies(&mut self, cx: &mut Cx<'_, '_>, n: usize, of: &str, hint: &str, empty: &str) {
        let (ui, room) = (cx.ui, cx.room);
        cx.app.film_found();
        pane_search(ui, room[0], |area| Search::new(&format!("{of}-find"), hint, area.width()).show(ui, &mut self.find[n], &mut self.caret[n]));
        let found = &cx.app.film.found;
        let all = if n == 0 { &found.props } else { &found.people };
        let rows = Found::matching(all, &self.find[n]);
        let (rows, more) = if self.find[n].trim().is_empty() { Found::folded(&rows) } else { (rows, Vec::new()) };
        let own = |rows: Vec<&Body>| rows.into_iter().cloned().collect::<Vec<Body>>();
        let (rows, more) = (own(rows), more.into_iter().map(own).collect::<Vec<_>>());
        let reading = found.reading();
        let room = [room[0], (room[1] - size::PANE_SEARCH).max(size::ROW)];
        let mut pressed = None;
        scroll(ui, &format!("##{of}"), room, || {
            if rows.is_empty() {
                let why = if reading { "The levels of the disc are being read" } else if self.find[n].trim().is_empty() { WHERE.empty } else { "None has these words in its name" };
                feedback::empty(ui, &format!("{of}-none"), Icon::Search, empty, why, None, room);
                return;
            }
            let icon = if n == 0 { Icon::Crate } else { Icon::Players };
            pressed = pictures(cx, of, icon, &rows);
            for looks in &more {
                let group = &looks[0].group;
                let open = self.looks.contains(group);
                let (id, count) = (format!("{of}-more-{group}"), looks.len().to_string());
                let words = format!("More of {group}");
                let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 0.0]));
                let head = Row::new(&id, &words).tree(0, Some(open)).icon(icon).note(&count).does("His other ranks, faces and clothes. A search finds them too").show(ui);
                if (head.fold.is_some() || head.clicked) && !self.looks.remove(group) {
                    self.looks.insert(group.clone());
                }
                if open {
                    pressed = pictures(cx, of, icon, looks).or(pressed.take());
                }
            }
        });
        if let Some(who) = pressed {
            add(cx.app, &who, None);
        }
    }

    /// The game's sounds and music, and the film's own recordings.
    pub(super) fn sounds(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared) {
        let (ui, room) = (cx.ui, cx.room);
        cx.app.film_found();
        let mut pane = Dock::new(ui, Area::here(ui, room));
        pane.top(size::TOOLBAR, |head| {
            let line = cx.app.film.desk.as_ref().and_then(|d| d.line()).map(|l| l.id);
            let recording = cx.app.film.recorder.is_some();
            let (words, does) = if recording { ("Stop", "Keeps what you said as a take of the line") } else { ("Record", "Turns the microphone on: what you say is a take of the line that is picked") };
            let button = Button::new("film-sounds-record", words, does).icon(if recording { Icon::Stop } else { Icon::Mic }).beside_field().off(line.is_none().then_some("Add a line first: a recording is what somebody says"));
            bar::tools(ui, "film-sounds-more", head.width(), button.natural(ui), |end, _| match end {
                bar::End::Left => self.scope = tabs::switch(ui, "film-sounds-scope", &SCOPES, self.scope).unwrap_or(self.scope),
                bar::End::Right => {
                    if button.show(ui)
                        && let Some(line) = line
                    {
                        super::talk::record_or_stop(cx, line);
                    }
                }
            });
        });
        let count = cx.app.film.found.sounds.len();
        pane.top(size::PANE_SEARCH, |area| {
            Search::new("film-sounds-find", &format!("Search {} sounds", thousands(count)), area.width()).show(ui, &mut self.find[2], &mut self.caret[2]);
        });
        pane.fill(|area| self.sound_rows(cx, shared, area.size()));
    }

    fn sound_rows(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, room: [f32; 2]) {
        /// A row: a kind's head, a sound by its place, or a recording.
        enum Line {
            Head(Kind, usize, bool),
            Sound(usize),
            Yours(usize),
            Own(Id, String, f64),
        }
        let ui = cx.ui;
        let find = self.find[2].trim().to_lowercase();
        let words: Vec<&str> = find.split_whitespace().collect();
        let found = &cx.app.film.found;
        let kinds: &[Kind] = match self.scope {
            1 => &[Kind::Steps, Kind::Things, Kind::Creatures],
            2 => &[Kind::Music],
            _ => &[Kind::Steps, Kind::Things, Kind::Creatures, Kind::Talk, Kind::Music],
        };
        let mut lines = Vec::new();
        for kind in kinds {
            let all: Vec<usize> =
                found.sounds.iter().enumerate().filter(|(_, s)| s.kind == *kind && words.iter().all(|w| s.name.to_lowercase().contains(w) || s.path.contains(w))).map(|(n, _)| n).collect();
            // A search shows what it found; without one the lists start shut.
            let open = !words.is_empty() || self.folded.contains(kind.words());
            lines.push(Line::Head(*kind, all.len(), open));
            if open {
                lines.extend(all.into_iter().map(Line::Sound));
            }
        }
        let own: Vec<(Id, String, f64)> = cx.app.film.desk.iter().flat_map(|d| &d.film().recordings).map(|r| (r.id, r.name.clone(), r.duration())).collect();
        if self.scope == 0 && !own.is_empty() {
            lines.push(Line::Yours(own.len()));
            lines.extend(own.into_iter().map(|(id, name, long)| Line::Own(id, name, long)));
        }
        let (mut fold, mut listen, mut hear) = (None, None, None);
        let mut into = None;
        let head = cx.app.film.desk.as_ref().map_or(0.0, |d| d.head);
        scroll(ui, "##film-sounds", room, || {
            let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 0.0]));
            if found.sounds.is_empty() {
                let why = if found.reading() { "The levels of the disc are being read" } else { WHERE.empty };
                feedback::empty(ui, "film-no-sounds", Icon::Sound, "No sounds yet", why, None, room);
                return;
            }
            crate::ui::kit::row::tree::clipped(ui, 0..lines.len(), None, |n| (usize::from(!matches!(lines[n], Line::Head(..) | Line::Yours(_))), None, false), |n| match &lines[n] {
                Line::Head(kind, count, open) => {
                    let (id, count) = (format!("film-kind-{}", kind.words()), thousands(*count));
                    let head = Row::new(&id, kind.words()).tree(0, Some(*open)).icon(Icon::Folder).note(&count).does("Folds and opens its list").show(ui);
                    if head.fold.is_some() || head.clicked {
                        fold = Some(kind.words());
                    }
                }
                Line::Sound(n) => {
                    let sound = &found.sounds[*n];
                    let id = format!("film-sound-{}", sound.path);
                    let icon = if sound.kind == Kind::Music { Icon::Playlist } else { Icon::Play };
                    let does = "A press plays it. Drag it onto the timeline, or press + to put it at the playhead";
                    let hit = Row::new(&id, &sound.name).tree(1, None).icon(icon).does(does).trail_on_hover(Icon::Add, "Put it in", "At the playhead, or under the whole film when it is music").show(ui);
                    drag::carry(ui, &hit.at, || carried(SOUNDS_OF, &sound.path, &sound.name, Icon::Sound));
                    if hit.trail {
                        into = Some((sound.path.clone(), sound.kind == Kind::Music));
                    } else if hit.clicked && !drag::carrying() {
                        listen = Some(sound.path.clone());
                    }
                }
                Line::Yours(count) => {
                    Row::new("film-kind-yours", "Yours").tree(0, Some(true)).icon(Icon::Folder).note(&count.to_string()).does("What was recorded for this film. It is kept in the film's file").show(ui);
                }
                Line::Own(id, name, long) => {
                    let row = format!("film-own-{id}");
                    if Row::new(&row, name).tree(1, None).icon(Icon::Mic).note(&secs(*long)).does("Plays it").show(ui).clicked {
                        hear = Some(*id);
                    }
                }
            });
        });
        if let Some(kind) = fold
            && !self.folded.remove(kind)
        {
            self.folded.insert(kind);
        }
        if let Some(sound) = listen {
            act(cx.app, &Act::Listen { sound });
        }
        if let Some(id) = hear {
            super::talk::hear(cx.app, &AudioSource::Recording { id });
        }
        if let Some((path, music)) = into {
            shared.sound(cx.app, game(path), if music { Goes::Music } else { Goes::Sound(head) });
        }
    }
}

/// A sound of the game, the first of its ways to sound.
pub(super) fn game(sound: String) -> AudioSource {
    AudioSource::Game { sound, range: 0, permutation: 0 }
}

/// When `id` starts to matter.
fn starts(app: &App, id: Id) -> Option<f64> {
    let film = app.film.desk.as_ref()?.film();
    let shot = laid(film).into_iter().find(|s| s.id == id).map(|s| s.from);
    let line = film.lines.iter().find(|l| l.id == id).map(|l| l.span.from);
    let cue = film.sounds.iter().chain(&film.music).find(|c| c.id == id).map(|c| c.span.from);
    let title = film.titles.iter().find(|t| t.id == id).map(|t| t.span.from);
    Some(shot.or(line).or(cue).or(title).unwrap_or(film.range.from))
}

/// What Add has.
fn add_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some((at, person, part)) = cx.app.film.desk.as_ref().map(|d| (d.head, d.person().map(|p| p.id), d.part)) else { return };
    let stage = (part != Part::Stage).then_some("People and props are put in on Stage");
    if MenuRow::new("film-add-person", "Person\u{2026}").icon(Icon::Players).does("Shows People: drag one onto the stage").off(stage).show(ui) {
        cx.show_pane(super::PEOPLE);
    }
    if MenuRow::new("film-add-prop", "Prop\u{2026}").icon(Icon::Crate).does("Shows Props: drag one onto the stage").off(stage).show(ui) {
        cx.show_pane(super::PROPS);
    }
    if MenuRow::new("film-add-light", "Light").icon(Icon::Light).does("Puts another light over the stage").show(ui) {
        edit(cx.app, &Edit::AddLight {}, None);
    }
    menu::rule(ui);
    let nobody = person.is_none().then_some("Put somebody in the film first");
    if MenuRow::new("film-add-line", "Line").icon(Icon::Chat).does("Something for whoever is picked to say, at the playhead").off(nobody).show(ui)
        && let Some(person) = person
    {
        edit(cx.app, &Edit::AddLine { person, at }, None);
    }
    if MenuRow::new("film-add-title", "Title").icon(Icon::Text).does("Words over the picture, at the playhead").show(ui) {
        edit(cx.app, &Edit::AddTitle { text: "Title".to_owned(), at }, None);
    }
    if MenuRow::new("film-add-shot", "Shot").icon(Icon::Camera).does("A wide shot, at the playhead").show(ui) {
        edit(cx.app, &Edit::AddShot { kind: short_film::Suggestion::Wide, at }, None);
    }
}
