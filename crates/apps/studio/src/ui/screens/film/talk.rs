//! Talk's pane at the right: what the line that is picked says and how it is
//! said (typed, recorded or a line of the game), its takes, the face that
//! goes with it and where it is in the film.

use std::sync::Arc;

use dear_imgui_rs::{StyleVar, Ui};
use film_desk::{Edit, LineSet, fly};
use short_film::{ActionKind, AudioSource, Face, Film, Id, Line, Person, ShotCamera};

use super::acting::{looks_at, tick};
use super::picture::{self, Pictures};
use super::{Goes, Shared, act, edit, secs};
use crate::app::App;
use crate::app::film::Act;
use crate::app::film::found::Kind;
use crate::app::film::video::TYPED;
use crate::app::mixes::ByHand;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::choice::{Card, Said, cards};
use crate::ui::kit::field::{self, Combo, Number, Search, Slider};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Pad;
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::model::parts::property;
use crate::ui::screens::parts::{button, inset, words_in};
use crate::ui::shell::Cx;

const TEXT_H: f32 = 56.0;
const FACE_H: f32 = 60.0;
const FACE_PX: [u32; 2] = [136, 120];
/// The most lines of the game that a search shows.
const SHOWN: usize = 40;
const WAYS: [(&str, &str); 3] = [
    ("Type it", TYPED),
    ("Record it", "Say it yourself: the lips follow what you said"),
    ("From the game", "A line the game already has"),
];
const FACES: [(&str, Face); 4] = [("Calm", Face::Neutral), ("Cross", Face::Angry), ("Shocked", Face::Surprised), ("Smug", Face::Happy)];

#[derive(Default)]
pub(super) struct Talk {
    way: usize,
    find: String,
    caret: bool,
}

/// Over the document, in Talk.
pub(super) fn tools(ui: &Ui, stage: &mut super::stage::Stage, shared: &mut Shared) {
    if Tool::new("film-text", Icon::Text, "Text", "Shows what is said over the shot, the word that is said now in gold").switch(stage.text).show(ui) {
        stage.text = !stage.text;
    }
    bar::next(ui);
    if Tool::new("film-mouth", Icon::Mouth, "Mouth", "Shows the words and the lips under each line in the timeline").switch(!shared.no_mouth).show(ui) {
        shared.no_mouth = !shared.no_mouth;
    }
}

/// Turn the microphone on for `line`, or keep what it heard. Only a press in
/// the window turns it on.
pub(super) fn record_or_stop(cx: &mut Cx<'_, '_>, line: Id) {
    if cx.app.film.recorder.is_some() {
        return act(cx.app, &Act::StopRecord {});
    }
    match ByHand::of(cx.studio) {
        Some(by) => drop(cx.app.film_record(line, by)),
        None => cx.app.film.said = Some(Err("The microphone stays off: there is no window here for a person to press Record in".to_owned())),
    }
}

/// Play `source` alone.
pub(super) fn hear(app: &mut App, source: &AudioSource) {
    app.film.said = match app.film_heard_of(source) {
        None => Some(Ok("Reading the sound. Press it again in a moment".to_owned())),
        Some(Err(why)) => Some(Err(why)),
        Some(Ok(heard)) => app.film_plays(&heard.samples).err().map(Err),
    };
}

/// `person` with a face, close up, for its picture.
fn faced(film: &Film, person: &Person, face: Face) -> Film {
    let mut one = Film::new("one");
    one.range = film.range;
    one.backdrop = short_film::Backdrop::PlainStage { colour: [0.1, 0.11, 0.13] };
    let mut person = person.clone();
    person.place = short_film::Place::default();
    person.actions = vec![short_film::Action { span: film.range, what: ActionKind::Face { face } }];
    let camera = fly::before_face(&person, [0.0; 3]);
    one.shots = vec![short_film::Shot { id: one.next_id(), name: String::new(), at: film.range.from, camera: ShotCamera::Manual { camera, push: None }, comes_in: short_film::Arrival::Cut }];
    // The lights are numbered already, and no two things have one number.
    person.id = one.next_id();
    one.people.push(person);
    one
}

impl Talk {
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##film-says", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let Some(desk) = &cx.app.film.desk else { return };
            let (film, head) = (desk.film().clone(), desk.head);
            let who = desk.person().cloned();
            let Some(line) = desk.line().cloned() else {
                words_in(ui, "He says nothing yet.");
                let off = who.is_none().then_some("Put somebody in the film first, on Stage");
                if button(ui, Button::new("film-first-line", "Add a line", "Something for him to say, at the playhead").icon(Icon::Chat).off(off))
                    && let Some(person) = who
                {
                    edit(cx.app, &Edit::AddLine { person: person.id, at: head }, None);
                }
                return;
            };
            let Some(person) = film.people.iter().find(|p| p.id == line.person) else { return };
            inset(ui, Pad::sides(space::EDGE, space::EDGE), |_| self.way = tabs::switch(ui, "film-way", &WAYS, self.way).unwrap_or(self.way));
            words(ui, cx.app, shared, &line);
            match self.way {
                0 => typed(ui, cx.app, &line, person),
                1 => recorded(cx, &line),
                _ => self.game(ui, cx.app, shared, &line),
            }
            takes(ui, cx.app, &line);
            face(cx, shared, pictures, &film, person, &line);
            this_line(ui, cx.app, shared, &line, &film);
        });
    }

    /// The game's own lines, to hear and to use.
    fn game(&mut self, ui: &Ui, app: &mut App, shared: &mut Shared, line: &Line) {
        inset(ui, Pad::sides(space::EDGE, space::ICON), |w| {
            Search::new("film-lines-find", "Search the game's lines", w).show(ui, &mut self.find, &mut self.caret);
        });
        let find = self.find.to_lowercase();
        let wants: Vec<&str> = find.split_whitespace().collect();
        let found: Vec<(String, String)> = app
            .film_found()
            .sounds
            .iter()
            .filter(|s| s.kind == Kind::Talk && wants.iter().all(|w| s.name.to_lowercase().contains(w) || s.path.contains(w)))
            .take(SHOWN + 1)
            .map(|s| (s.path.clone(), s.name.clone()))
            .collect();
        if found.is_empty() {
            return words_in(ui, "The game has no line with these words in its name, in the levels read so far.");
        }
        for (path, name) in found.iter().take(SHOWN) {
            let id = format!("film-game-line-{path}");
            let hit = Row::new(&id, name).icon(Icon::Play).does("A press plays it").trail(Icon::Done, "Say this one", "The line is this sound from now on").show(ui);
            if hit.trail {
                shared.sound(app, super::lists::game(path.clone()), Goes::Line(line.id));
            } else if hit.clicked {
                act(app, &Act::Listen { sound: path.clone() });
            }
        }
        if found.len() > SHOWN {
            words_in(ui, "There are more. Search for part of a name.");
        }
    }
}

fn words(ui: &Ui, app: &mut App, shared: &mut Shared, line: &Line) {
    let mut text = line.text.clone();
    let tip = Tip::new("What he says", "The words that show under the picture, and that his lips say");
    if inset(ui, Pad::sides(space::EDGE, space::ICON), |w| field::area(ui, "film-line-text", tip, &mut text, [w, TEXT_H])) {
        shared.drags(app, &Edit::Line { id: line.id, set: LineSet { text: Some(text), ..LineSet::default() } });
    }
}

fn typed(ui: &Ui, app: &mut App, line: &Line, person: &Person) {
    let voices = app.film_voices();
    let now = app.film_voice_of(person);
    let on = voices.iter().position(|(id, _)| Some(id) == now.as_ref()).unwrap_or(voices.len());
    let names: Vec<&str> = voices.iter().map(|(_, name)| name.as_str()).collect();
    let tip = Tip::new("Voice", "Who says it. A voice is taught under Voices, from the game's own lines");
    let mut picked = None;
    property(ui, "film-voice-row", tip, "", None, |w| {
        picked = Combo::new("film-voice", tip, names.get(on).copied().unwrap_or("Pick a voice"), w).icon(Icon::Mic).choose(ui, &names, on);
    });
    if let Some(n) = picked {
        act(app, &Act::Voice { person: person.id, voice: voices[n].0.clone() });
    }
    let feel = if line.feel.is_empty() { "As he was taught" } else { &line.feel };
    let tip = Tip::new("Says it", "How he feels as he says it");
    property(ui, "film-feel-row", tip, "", None, |w| {
        let off = Some("A voice that was taught here says a line one way for now. Once more draws another take");
        Combo::new("film-feel", tip, feel, w).off(off).choose(ui, &[feel], 0);
    });
    words_in(ui, "A made voice, not the actor.");
    let off = app.film_say_off(line.id);
    let saying = app.film.saying.as_ref().is_some_and(|s| s.line == line.id);
    let words = if saying { "Saying it" } else if line.takes.is_empty() { "Say it" } else { "Once more" };
    let say = Button::new("film-say", words, "Says the words with this voice, as another take").icon(if line.takes.is_empty() { Icon::Play } else { Icon::Refresh }).tone(Tone::Primary);
    if button(ui, say.off(off.as_deref())) {
        act(app, &Act::Say { line: line.id });
    }
    if let Some(why) = off.filter(|_| !saying) {
        words_in(ui, &format!("{why}."));
    }
}

fn recorded(cx: &mut Cx<'_, '_>, line: &Line) {
    let ui = cx.ui;
    let now = cx.app.film.recorder.as_ref().filter(|r| r.line == line.id).map(|r| (r.seconds(), r.loud));
    let (words, does, icon, tone) = match now {
        Some(_) => ("Stop", "Keeps it as a take, and the line is said with it", Icon::Stop, Tone::Danger),
        None => ("Record", "Turns the microphone on. Say the words, then press again", Icon::Record, Tone::Primary),
    };
    if button(ui, Button::new("film-record", words, does).icon(icon).tone(tone)) {
        record_or_stop(cx, line.id);
    }
    match now {
        Some((seconds, loud)) => {
            inset(ui, Pad::sides(space::EDGE, space::ICON), |w| crate::ui::kit::feedback::progress(ui, w, Some(loud.clamp(0.0, 1.0))));
            words_in(ui, &format!("{} so far.", secs(seconds)));
        }
        None => words_in(ui, "The microphone is off until you press Record. What it hears is kept in the film's file and goes nowhere else."),
    }
}

fn takes(ui: &Ui, app: &mut App, line: &Line) {
    if line.takes.is_empty() {
        return;
    }
    let count = line.takes.len();
    words_in(ui, &if count == 1 { "1 take".to_owned() } else { format!("{count} takes") });
    for (n, take) in line.takes.iter().enumerate() {
        let source = AudioSource::Recording { id: *take };
        let heard = app.film_heard_of(&source).and_then(Result::ok);
        let (id, name) = (format!("film-take-{take}"), format!("Take {}", n + 1));
        let long = heard.as_ref().map(|h| secs(h.seconds())).unwrap_or_default();
        let wave = heard.map_or_else(|| Arc::from([]), |h| Arc::clone(&h.wave));
        let said = Said { id: &id, name: &name, wave: &wave, note: &long, playing: false, selected: line.audio.as_ref() == Some(&source) };
        let hit = inset(ui, Pad::sides(space::EDGE, 1.0), |w| said.show(ui, w));
        if hit.play {
            hear(app, &source);
        } else if hit.row {
            edit(app, &Edit::Take { id: line.id, take: *take }, None);
        }
    }
}

fn face(cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures, film: &Film, person: &Person, line: &Line) {
    let ui = cx.ui;
    if !shared.band(ui, "film-face-band", "Face", "") {
        return;
    }
    let now = person.actions.iter().find_map(|a| match a.what {
        ActionKind::Face { face } if a.span.contains(line.span.from) => Some(face),
        _ => None,
    });
    let who = film_desk::who::of(person);
    let shots = FACES.map(|(name, face)| {
        let key = format!("face/{who}/{name}");
        pictures.small(cx.gpu, &key, picture::of((&who, name)), &faced(film, person, face), film.range.from, FACE_PX)
    });
    let ids = FACES.map(|(name, _)| format!("film-face-{name}"));
    let all: Vec<Card<'_>> = (0..FACES.len())
        .map(|n| Card { id: &ids[n], tip: Tip::new(FACES[n].0, "His face while he says this line"), picture: shots[n], icon: Icon::Players, selected: now.unwrap_or(Face::Neutral) == FACES[n].1, off: None })
        .collect();
    let mut picked = None;
    cards(ui, 4, FACE_H, &all, |n, on| {
        if on.clicked {
            picked = Some(FACES[n].1);
        }
    });
    let span = line.span;
    if let Some(face) = picked {
        edit(cx.app, &Edit::Face { person: person.id, face, from: span.from, to: span.to }, None);
    }
    looks_at(ui, cx.app, film, person, [span.from, span.to]);
    let set = |lips| Edit::Line { id: line.id, set: LineSet { lips: Some(lips), ..LineSet::default() } };
    if let Some(on) = tick(ui, "film-lips", "Lips move with the words", "His mouth makes the shapes of what is said, by itself", line.lips, None) {
        edit(cx.app, &set(on), None);
    }
    if let Some(on) = tick(ui, "film-nods", "Head nods as he talks", "A little, with the louder words", person.nods, None) {
        edit(cx.app, &Edit::Nods { person: person.id, on }, None);
    }
    if let Some(on) = tick(ui, "film-blinks", "Blinks by itself", "Every few seconds, as people do", person.blinks, None) {
        edit(cx.app, &Edit::Blinks { person: person.id, on }, None);
    }
}

fn this_line(ui: &Ui, app: &mut App, shared: &mut Shared, line: &Line, film: &Film) {
    if !shared.band(ui, "film-line-band", "This line", "") {
        return;
    }
    let tip = Tip::new("Starts", "When he begins to say it");
    let (mut at, mut changed) = (line.span.from as f32, false);
    let last = (film.range.to - film_desk::LEAST) as f32;
    property(ui, "film-line-starts-row", tip, "", None, |w| changed = Number::new("film-line-starts", tip, w).step(0.01, 2).unit("s").ends([film.range.from as f32, last]).show(ui, &mut at));
    if changed {
        let from = f64::from(at);
        shared.drags(app, &Edit::LineSpan { id: line.id, from, to: from + line.span.duration() });
    }
    let tip = Tip::new("Loudness", "How loud he says it, against as it was recorded");
    let (mut loud, mut changed) = (line.gain * 100.0, false);
    property(ui, "film-line-loud-row", tip, "", None, |w| {
        changed = Slider { id: "film-line-loud", tip, width: w, ends: [0.0, 200.0], decimals: 0, unit: "%", usual: 100.0, off: None }.show(ui, &mut loud);
    });
    if changed {
        shared.drags(app, &Edit::Loudness { id: line.id, gain: loud / 100.0 });
    }
    if let Some(on) = tick(ui, "film-line-subtitle", "Subtitle, the same words", "Shows the words at the foot of the video while he says them", line.subtitle, None) {
        edit(app, &Edit::Line { id: line.id, set: LineSet { subtitle: Some(on), ..LineSet::default() } }, None);
    }
    if button(ui, Button::new("film-line-remove", "Take the line out", "The line and its subtitle leave the film. Undo brings them back").icon(Icon::Delete)) {
        edit(app, &Edit::Remove { id: line.id }, None);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn the_picture_of_a_face_is_of_him_alone_with_that_face() {
        let film = Film::new("soda");
        let person = crate::app::film::tests::person();
        let one = faced(&film, &person, Face::Angry);
        assert_eq!((one.people.len(), one.shots.len()), (1, 1));
        assert_eq!(one.check(), Ok(()));
        assert_eq!(short_film::evaluate(&one, 0.0, [64, 64]).people[0].face, Face::Angry);
    }
}
