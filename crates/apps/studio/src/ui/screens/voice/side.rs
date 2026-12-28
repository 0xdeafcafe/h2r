//! What is set about the line or the voice in front, at the right: the
//! sound the new line becomes, whose voice it is and what plays it; a line
//! of the list that is picked; or, beside Set up, the voice itself.
//! docs/apps/studio/design/voice.md, "This line", "This voice".

use dear_imgui_rs::Ui;
use map::TagId;

use super::lines::Lines;
use super::{Ears, MARGIN, Sound, draft, draft_mut, secs, tell, wave};
use crate::app::events::EventAction;
use crate::app::new_line::Draft;
use crate::app::voice_cast::{CastChange, LANGUAGES, pronouns};
use crate::app::voice_lines::Pick;
use crate::app::voice_setup::long;
use crate::app::voice_teach::{Change, Stage};
use crate::app::voice_takes::{Lips, SPOKEN, engine_of};
use crate::app::voices::Pane as Shows;
use crate::app::{Action, Doc};
use crate::theme;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::menu;
use crate::ui::kit::button::{Button, Tool, check};
use crate::ui::kit::field::{Combo, Number, Shown, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::touch::{scroll};
use crate::ui::screens::model::parts::{Names, Picking, property, words_in};
use crate::ui::screens::parts::{opens, thumbnail};
use crate::ui::shell::Cx;
use crate::voice::dataset::{leaf, norm};
use crate::voice::f5;
use crate::voice::Engine;

const FACE_H: f32 = size::LIST_SIDE_MIN;
const REMOVE: &str = "##voice-kept-remove";
/// How many of a voice's lines are asked whose face says them.
const ASKED: usize = 8;
/// Frames what is set about a voice holds before its file is read again.
const HOLDS: usize = 90;

/// What kind of sound a line is, as the game files it.
const KINDS: [(&str, &str); 5] = [
    ("mission_dialog", "Mission talk"),
    ("cinematic_dialog", "Cinematic talk"),
    ("unit_dialog", "Fighting talk"),
    ("cortana_mission", "Cortana, in a mission"),
    ("cortana_cinematic", "Cortana, in a cinematic"),
];

/// Text that is typed: its field, itself and the frame it was last drawn
/// in. It is answered once, when it is let go of.
#[derive(Default)]
struct Typed(Option<(String, String, usize)>);

impl Typed {
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, now: &str, w: f32, off: Option<&str>) -> Option<String> {
        let frame = ui.frame_count();
        self.0.take_if(|d| frame.saturating_sub(d.2) > 1);
        let mine = self.0.as_ref().filter(|d| d.0 == id).map(|d| d.1.clone());
        let typing = mine.is_some();
        let mut value = mine.unwrap_or_else(|| now.to_owned());
        if TextField::new(id, tip, hint, w).off(off).show(ui, &mut value) || typing {
            self.0 = Some((id.to_owned(), value, frame));
        }
        if !typing || ui.is_any_item_active() {
            return None;
        }
        self.0.take().map(|d| d.1).filter(|v| v != now)
    }
}

/// Whose face it is, for a voice on a level.
struct Face {
    voice: String,
    map: Option<String>,
    actor: Option<TagId>,
}

/// What is set about a voice, as its field shows it.
#[derive(Clone, Default)]
struct Set {
    name: String,
    ends: String,
    folders: String,
    language: String,
    own: bool,
}

#[derive(Default)]
pub(super) struct Side {
    folded: [bool; 4],
    typed: Typed,
    picking: Picking,
    face: Option<Face>,
    set: Option<(String, usize, Set)>,
    /// How long it learns, while the number is in hand: which of the two.
    asked: Option<(usize, f32)>,
    /// The kept voice that is asked about before it is removed, and whether
    /// the question is still to be put.
    removing: Option<(String, bool)>,
}

/// `text` when it says something.
fn some(text: &str) -> Option<String> {
    Some(text.trim()).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// The words between commas.
fn listed(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// `26 December`, of seconds since 1970.
fn day(at: u64) -> String {
    let heading = crate::app::dates::day_heading(at * 1000, crate::app::dates::now_ms());
    heading.split_once(' ').map_or(heading.clone(), |(_, rest)| rest.to_owned())
}

/// `16 MB`.
fn megabytes(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb < 0.1 => "nothing yet".to_owned(),
        mb if mb < 10.0 => format!("{mb:.1} MB"),
        mb if mb < 1000.0 => format!("{mb:.0} MB"),
        mb => format!("{:.1} GB", mb / 1000.0),
    }
}

impl Side {
    /// Another voice is in front.
    pub(super) fn reset(&mut self) {
        self.typed = Typed::default();
        self.set = None;
        (self.asked, self.removing) = (None, None);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, lines: &mut Lines, ears: &mut Ears) {
        let ui = cx.ui;
        let Some(voice) = cx.app.voices.doc.clone() else {
            words_in(ui, "Pick a voice first");
            return;
        };
        let room = cx.room;
        scroll(ui, "##voice-side", room, || {
            self.portrait(cx, &voice, ears);
            if cx.app.voices.pane == Shows::Setup {
                self.voice(cx, &voice);
                return;
            }
            if cx.app.voices.pane == Shows::Teach {
                self.taught(cx, &voice);
                return;
            }
            match lines.front(cx.app) {
                Some(pick) => self.picked(cx, &voice, &pick, lines, ears),
                None => self.line(cx, &voice),
            }
        });
    }

    fn open(&mut self, ui: &Ui, n: usize, words: &str) -> bool {
        let mut open = !self.folded[n];
        opens(ui, &format!("voice-part-{n}"), words, "", &mut open);
        self.folded[n] = !open;
        open
    }

    /// The head of who says it, when the level has it.
    fn portrait(&mut self, cx: &mut Cx<'_, '_>, voice: &str, ears: &mut Ears) {
        let ui = cx.ui;
        let map = cx.app.voice_level().map().map(str::to_owned);
        if self.face.as_ref().is_none_or(|f| f.voice != voice || f.map != map) {
            let sounds: Vec<TagId> = cx.app.voice_real_lines(voice).iter().take(ASKED).map(|l| TagId(l.sound.id)).collect();
            let actor = sounds.into_iter().find_map(|s| cx.app.lipsync_implied_actor(s)).map(|(id, _)| id);
            self.face = Some(Face { voice: voice.to_owned(), map, actor });
        }
        let Some(actor) = self.face.as_ref().and_then(|f| f.actor) else { return };
        let scale = ui.io().display_framebuffer_scale()[0];
        let (picture, pixels) = match cx.studio.lips_face.front(cx.app, cx.gpu, actor, FACE_H, scale) {
            Ok(drawn) => drawn,
            Err(why) => {
                words_in(ui, &why);
                return;
            }
        };
        layout::column(ui, |column| {
            column.inset(Pad::all(space::EDGE), |inner| {
                inner.band(FACE_H, |area| {
                    let name = cx.app.voice_name(voice).unwrap_or_default();
                    let tip = Tip::new(&name, "Plays the first real line of the voice").picture(Some(picture));
                    if thumbnail(ui, "voice-face", &tip, Some(picture), pixels, area.size())
                        && let Some(first) = cx.app.voice_real_lines(voice).first().map(|l| Pick::Real(l.tag.clone()))
                    {
                        ears.press(cx.app, voice, Sound::Line(first));
                    }
                });
            });
        });
    }

    /// The new line.
    fn line(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let d = draft(cx.app, voice).cloned();
        if self.open(ui, 0, "This line") {
            self.becomes(cx, voice, d.as_ref());
        }
        if self.open(ui, 1, "Said by") {
            who(cx, voice, d.as_ref());
        }
        if self.open(ui, 2, "Played by") {
            played(cx, d.as_ref());
        }
    }

    /// The sound a kept take becomes.
    fn becomes(&mut self, cx: &mut Cx<'_, '_>, voice: &str, d: Option<&Draft>) {
        let ui = cx.ui;
        let now = d.map(|d| d.becomes.clone()).unwrap_or_default();
        let mut to = now.clone();
        let tag = d.map(Draft::tag).unwrap_or_default();

        let tip = Tip::new("Name", "What the sound is called. It goes in the folder of the line it was started from. A whole path is taken as it is").note(&tag);
        let off = now.replaces.is_some().then_some("It takes the name of the sound it is heard in place of");
        let auto = leaf(&tag);
        property(ui, "voice-name-row", tip, "", off, |w| {
            let had = now.name.clone().unwrap_or_default();
            if let Some(v) = self.typed.text(ui, "voice-name", tip, auto, &had, w, off) {
                to.name = some(&v);
            }
        });

        let tip = Tip::new("In place of", "A sound of the game that this line is heard instead of, wherever it plays");
        let named = now.replaces.as_ref().map(|r| format!("snd!:{r}")).unwrap_or_default();
        let names = Names { id: "voice-replaces", tip, now: &named, takes: &["snd!"], off: None };
        let mut picked = None;
        property(ui, "voice-replaces-row", tip, "", None, |w| picked = self.picking.field(cx, names, w));
        if let Some(path) = picked {
            to.replaces = path.map(|p| p.split_once(':').map_or(p.clone(), |(_, path)| path.to_owned()));
        }

        let tip = Tip::new("Kind", "How the game treats it: how far it carries, and what goes quiet for it");
        let class = now.class.as_deref().unwrap_or(SPOKEN);
        let on = KINDS.iter().position(|k| k.0 == class);
        property(ui, "voice-kind-row", tip, "", None, |w| {
            let words = KINDS.map(|k| k.1);
            if let Some(n) = Combo::new("voice-kind", tip, on.map_or(class, |n| words[n]), w).choose(ui, &words, on.unwrap_or(words.len())) {
                to.class = Some(KINDS[n].0.to_owned());
            }
        });

        let tip = Tip::new("Shown as words", "Its words are on the screen while a script of the map plays it, when subtitles are on");
        property(ui, "voice-shown-row", tip, "", None, |_| {
            check(ui, "voice-shown", &Tip { name: "When subtitles are on", ..tip }, &mut to.words, false, None);
        });

        let tip = Tip::new("Subtitle", "The words on the screen, when they are not just the words that are said");
        let off = (!now.words).then_some("Its words are not shown");
        let text = d.map(|d| d.text.clone()).unwrap_or_default();
        property(ui, "voice-subtitle-row", tip, "", off, |w| {
            let had = now.subtitle.clone().unwrap_or_default();
            if let Some(v) = self.typed.text(ui, "voice-subtitle", tip, &text, &had, w, off) {
                to.subtitle = some(&v);
            }
        });

        let tip = Tip::new("Lips", "How the mouth of whoever says it moves");
        property(ui, "voice-lips-row", tip, "", None, |w| {
            let words = Lips::ALL.map(Lips::words);
            let on = Lips::ALL.iter().position(|l| *l == now.lips).unwrap_or(0);
            if let Some(n) = Combo::new("voice-lips", tip, words[on], w).choose(ui, &words, on) {
                to.lips = Lips::ALL[n];
            }
        });

        if to != now
            && let Some(d) = draft_mut(cx.app, voice)
        {
            d.becomes = to;
        }
    }

    /// The voice, beside its steps.
    fn voice(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let frame = ui.frame_count();
        if self.set.as_ref().is_none_or(|(of, at, _)| of != voice || frame.saturating_sub(*at) > HOLDS) {
            let read = cx.app.voice_cast(voice).and_then(|c| Ok((c, cx.app.voice_rules(voice, None)?)));
            let (cast, rules) = match read {
                Ok(read) => read,
                Err(why) => {
                    words_in(ui, &why.readable());
                    return;
                }
            };
            let set = Set {
                name: cx.app.voice_name(voice).unwrap_or_default(),
                ends: rules.codes.join(", "),
                folders: cast.folders.join(", "),
                language: cx.app.voice_language(voice),
                own: cast.own,
            };
            self.set = Some((voice.to_owned(), frame, set));
        }
        let Some(set) = self.set.as_ref().map(|(_, _, s)| s.clone()) else { return };
        let fish = engine_of(voice) == Engine::Fish;
        let their = pronouns(voice).their;
        let mut change = CastChange::default();
        if self.open(ui, 0, "This voice") {
            let tip = Tip::new("Name", "What the voice is called here");
            property(ui, "voice-cast-name-row", tip, "", None, |w| {
                change.name = self.typed.text(ui, "voice-cast-name", tip, "Name", &set.name, w, None);
            });
            let off = fish.then_some("Fish Audio has its own voice for the announcer: no line is read");
            let head = format!("{}{} lines end in", their[..1].to_uppercase(), &their[1..]);
            let tip = Tip::new(&head, "The letters after the last _ of a sound's name, two to four of them. More than one stand between commas");
            property(ui, "voice-cast-ends-row", tip, "", off, |w| {
                change.ends = self.typed.text(ui, "voice-cast-ends", tip, "None", &set.ends, w, off).map(|v| listed(&v.replace('_', "")));
            });
            let tip = Tip::new("Also look in", "Folders of sounds that are this voice's whatever their names end in. More than one stand between commas");
            property(ui, "voice-cast-folders-row", tip, "", off, |w| {
                change.folders = self.typed.text(ui, "voice-cast-folders", tip, "No other folder", &set.folders, w, off).map(|v| listed(&v));
            });
            let tip = Tip::new("Listens in", "The language its lines are heard in when they are written down");
            property(ui, "voice-cast-language-row", tip, "", off, |w| {
                let words = LANGUAGES.map(|l| l.1);
                let on = LANGUAGES.iter().position(|l| l.0 == set.language).unwrap_or(0);
                if let Some(n) = Combo::new("voice-cast-language", tip, words[on], w).off(off).choose(ui, &words, on) {
                    change.language = Some(LANGUAGES[n].0.to_owned());
                }
            });
            if set.own && set.ends.is_empty() && set.folders.is_empty() {
                words_in(ui, "Say how its lines end, or which folder they are in. Then read the levels for them");
            }
        }
        let changed = change.name.is_some() || change.ends.is_some() || change.folders.is_some() || change.language.is_some();
        if changed {
            let done = cx.app.voice_cast_set(voice, change);
            tell(cx.app, done);
            self.set = None;
        }
        if self.open(ui, 3, host_shell::words::fixed("Kept on this Mac")) {
            stays(cx, voice, their);
        }
    }

    /// What it says each time, how long it learns, and what was kept.
    fn taught(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let Some(b) = cx.app.voice_board(voice) else {
            words_in(ui, "Fish Audio has its own voice for the announcer: there is nothing to teach");
            return;
        };
        let learning = matches!(b.stage, Stage::Learning).then_some("It says the same lines until it is done, or starts again");
        let mut change = None;
        if self.open(ui, 0, "Says each time") {
            layout::column(ui, |column| {
                column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                    inner.gap(space::ICON);
                    for (n, says) in b.choices.say.iter().enumerate() {
                        let name = format!("Line {} of 3", n + 1);
                        let tip = Tip::new(&name, "Said before it begins and at every stop. A plain one, a question and a shout tell the most");
                        inner.put(|w| {
                            if let Some(v) = self.typed.text(ui, &format!("voice-says-{n}"), tip, "A line for it to say", says, w, learning) {
                                change = Some(Change::Say(n, v));
                            }
                        });
                    }
                });
            });
            words_in(ui, "The same three at every stop, so you can hear what changed.");
        }
        if self.open(ui, 1, "How long") {
            let rows = [
                ("voice-teach-steps", "Steps", "How many times it goes over a line. More is nearer to the voice, until it only repeats what it heard", [50.0, 5_000.0], b.choices.steps(b.ready.lines), ""),
                ("voice-teach-every", "Hear it every", "How often it stops to say the three lines", [50.0, 1_000.0], b.choices.every(b.ready.lines), "steps"),
            ];
            for (n, (id, name, does, ends, now, unit)) in rows.into_iter().enumerate() {
                let tip = Tip::new(name, does);
                property(ui, &format!("{id}-row"), tip, "", learning, |w| {
                    let mut v = self.asked.filter(|(of, _)| *of == n).map_or(now as f32, |(_, v)| v);
                    if Number::new(id, tip, w).ends(ends).step(10.0, 0).unit(unit).off(learning).show(ui, &mut v) {
                        self.asked = Some((n, v));
                    }
                });
            }
            // One step of Undo, however far it was dragged.
            if !ui.is_any_item_active()
                && let Some((n, v)) = self.asked.take()
            {
                let v = Some(v.round() as u64);
                change = Some(if n == 0 { Change::Steps(v) } else { Change::Every(v) });
            }
        }
        if let Some(change) = change {
            let done = cx.app.voice_teach_set(voice, change);
            tell(cx.app, done);
        }
        if self.open(ui, 2, host_shell::words::fixed("Kept on this Mac")) {
            if b.kept.is_empty() {
                words_in(ui, "Nothing yet");
            }
            for k in b.kept.iter() {
                let used = b.in_use.as_deref() == Some(k.id.as_str());
                let name = format!("Step {}", k.step);
                let words = format!("{}{}, {}", if used { "In use, " } else { "" }, day(k.began), megabytes(k.bytes));
                let from = format!("From {} lines, {}", k.lines, long(k.ms));
                let tip = Tip::new(&name, if used { "This one says the new lines" } else { "Says the new lines with this one" }).note(&from);
                property(ui, &format!("voice-kept-{}-row", k.id), tip, "", None, |w| {
                    layout::across(ui, [w, size::FIELD], &[Len::REST, Len::Is(size::TOOL)], space::ICON, |n, part| {
                        if n == 0 {
                            if Shown::opens(&format!("voice-kept-{}", k.id), tip, &words, part.width()).show(ui).clicked && !used {
                                let done = cx.app.voice_teach_use(voice, &k.id);
                                tell(cx.app, done);
                            }
                        } else if Tool::new(&format!("voice-kept-remove-{}", k.id), Icon::Delete, "Remove", "Takes it off this computer").show(ui) {
                            self.removing = Some((k.id.clone(), true));
                        }
                    });
                });
            }
        }
        if self.open(ui, 3, "Learns with") {
            let model = format!("F5, {}", megabytes(f5::base_bytes()));
            let rows = [("Model", "The voice that every other starts from", model.as_str()), ("Terms", f5::TERMS, "Not for commercial use")];
            for (n, (name, does, value)) in rows.into_iter().enumerate() {
                let tip = Tip::new(name, does);
                property(ui, &format!("voice-with-{n}-row"), tip, "", None, |w| {
                    Shown::new(&format!("voice-with-{n}"), tip, value, w).show(ui);
                });
            }
        }
    }

    /// The question before a kept voice is removed, while it is asked.
    pub(super) fn removal(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let Some((id, ask)) = &mut self.removing else { return };
        if std::mem::take(ask) {
            menu::open_here(ui, REMOVE);
        }
        let Some(_popup) = menu::here(ui, REMOVE) else {
            self.removing = None;
            return;
        };
        let answer = layout::column_wide(ui, size::EMPTY_WIDTH, |column| {
            column.gap(space::WORD);
            column.put(|w| paragraph(ui, host_shell::words::fixed("Remove this voice from this Mac? The lines it said stay. Learning it again takes as long as it did."), t::TEXT, w));
            column.put(|_| menu::popup_actions(ui, "voice-kept-gone", "Remove", true, None))
        });
        let Some(yes) = answer else { return };
        ui.close_current_popup();
        let id = std::mem::take(id);
        self.removing = None;
        if yes {
            let done = cx.app.voice_teach_remove(voice, &id);
            tell(cx.app, done);
        }
    }

    /// A line of the list.
    fn picked(&mut self, cx: &mut Cx<'_, '_>, voice: &str, pick: &Pick, lines: &mut Lines, ears: &mut Ears) {
        let ui = cx.ui;
        if !self.open(ui, 0, "This line") {
            return;
        }
        let mut facts: Vec<(&str, &str, String)> = Vec::new();
        let (loud, ms) = match pick {
            Pick::Real(tag) => {
                let Some(l) = cx.app.voice_real_lines(voice).iter().find(|l| l.tag == *tag).cloned() else {
                    words_in(ui, "This line is not on the level that is open");
                    return;
                };
                facts.push(("Name", "What the sound is called", leaf(&l.tag).to_owned()));
                facts.push(("Words", "What is said in it", l.words.clone().unwrap_or_else(|| "Not written down yet".into())));
                facts.push(("Words from", "Where the words are from", l.from.words().to_owned()));
                facts.push(("Kind", "How the game files it", kind_of(l.sound.class)));
                (l.envelope, l.ms)
            }
            Pick::Made(id) => {
                let made = cx.app.made_of(voice, *id);
                let m = match made {
                    Ok(m) => m,
                    Err(why) => {
                        words_in(ui, &why);
                        return;
                    }
                };
                facts.push(("Words", "What is said in it", m.text.clone()));
                facts.push(("Made by", "Who said it. It is no line of the game's", m.maker.clone()));
                facts.push(("Sounds like", "The real line whose way of saying it was copied", m.like.as_deref().map_or("No one line".into(), |l| leaf(l).to_owned())));
                facts.push(("Speed", "How fast it was asked to be said", format!("{:.2}\u{d7}", m.speed)));
                facts.push(("Kept in", "The package that has a copy of it", m.kept.as_ref().map_or("No package".into(), |k| format!("{} as {}", k.package, leaf(&k.tag)))));
                (m.envelope, Some(m.duration_ms))
            }
            Pick::Draft(id) => {
                let Some(d) = cx.app.voices.new_lines.draft(*id) else { return };
                facts.push(("Name", "What the sound will be called", leaf(&d.tag()).to_owned()));
                facts.push(("Words", "What is to be said", d.text.clone()));
                (Vec::new(), None)
            }
        };
        if let Some(ms) = ms {
            facts.push(("Length", "How long it is", secs(ms)));
        }
        if !loud.is_empty() {
            let along = ms.and_then(|ms| ears.along(cx.app, &Sound::Line(pick.clone()), ms));
            layout::column(ui, |column| {
                column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                    inner.band(size::WAVE_TRACK, |area| {
                        let (from, to) = area.corners();
                        wave(&theme::paint(), from, to, &loud, along);
                    });
                });
            });
        }
        for (n, (name, does, value)) in facts.iter().enumerate() {
            let tip = Tip::new(name, does).note(value);
            property(ui, &format!("voice-fact-{n}-row"), tip, "", None, |w| {
                Shown::new(&format!("voice-fact-{n}"), tip, value, w).show(ui);
            });
        }
        let (words, does) = match pick {
            Pick::Real(_) => ("Say the new line like this", "The new line copies the way this one is said"),
            _ => ("Open it again", "Shows it as the new line, to say again or to keep"),
        };
        if side_action(ui, Button::new("voice-picked-act", words, does)) {
            match pick {
                Pick::Real(tag) => {
                    if let Some(d) = draft_mut(cx.app, voice) {
                        d.how.like = Some(tag.clone());
                    }
                    lines.leave(cx.app);
                }
                _ => lines.open(cx.app, voice, pick, ears),
            }
        }
    }
}

fn kind_of(class: u8) -> String {
    let name = tag_writers::sounds::H2_NAMES.get(usize::from(class)).copied().flatten().unwrap_or("Another kind");
    KINDS.iter().find(|k| k.0 == name).map_or(name, |k| k.1).to_owned()
}

/// Who says the new line, and how loud.
fn who(cx: &mut Cx<'_, '_>, voice: &str, d: Option<&Draft>) {
    let ui = cx.ui;
    let people = cx.app.voice_people();
    let names: Vec<&str> = people.iter().map(|v| v.name.as_str()).collect();
    let on = people.iter().position(|v| v.id == voice).unwrap_or(names.len());
    let tip = Tip::new("Voice", "Whose voice says it. Takes of another voice stay in its own list");
    let off = d.is_some_and(Draft::busy).then_some("Its takes are being said");
    let mut to = None;
    property(ui, "voice-who-row", tip, "", off, |w| {
        to = Combo::new("voice-who", tip, names.get(on).copied().unwrap_or("None"), w).icon(Icon::Mic).off(off).choose(ui, &names, on);
    });
    if let Some(v) = to.and_then(|n| people.get(n)) {
        let done = d.map_or(Ok(()), |d| cx.app.new_line_set_character(d.id, &v.id));
        if tell(cx.app, done).is_some() {
            cx.app.open_voice(&v.id);
        }
    }

    let said = d.and_then(Draft::front).and_then(|t| t.said.as_ref());
    let words = match (engine_of(voice), said) {
        (_, Some(s)) if s.limited => "As loud as it goes without breaking up".to_owned(),
        (Engine::Fish, _) => "Matched to the game's announcer".to_owned(),
        (Engine::Clone, _) => format!("Matched to {} other lines", pronouns(voice).their),
    };
    let level = said.map(|s| format!("{:.1} LUFS", s.levels.lufs)).unwrap_or_default();
    let tip = Tip::new("Loudness", "Set by itself, so that the line sits with the others").note(&level);
    property(ui, "voice-loud-row", tip, "", None, |w| {
        Shown::new("voice-loud", tip, &words, w).show(ui);
    });
    let maker = cx.app.voice_maker(engine_of(voice)).name();
    let tip = Tip::new("Made by", "Who says it. A line that is kept is marked as made, and by whom");
    property(ui, "voice-maker-row", tip, "", None, |w| {
        Shown::new("voice-maker", tip, maker, w).show(ui);
    });
}

/// The events of the level that play it: by the name it was kept under, or
/// as the sound it is heard in place of.
fn played(cx: &mut Cx<'_, '_>, d: Option<&Draft>) {
    let ui = cx.ui;
    let tags: Vec<String> = d.into_iter().flat_map(|d| d.kept.iter().map(|k| norm(&k.tag)).chain(d.becomes.replaces.as_deref().map(norm))).collect();
    let now = cx.app.events_now();
    let level = cx.app.loaded_map().unwrap_or_default().to_owned();
    let mut any = false;
    for (i, e) in now.list.events.iter().enumerate() {
        let plays = e.actions.iter().any(|a| matches!(a, ::rules::events::Action::PlaySound { sound, .. } if tags.contains(&norm(sound))));
        if !plays {
            continue;
        }
        any = true;
        let does = "Goes to the event that plays it, in the level";
        let hit = Row::new(&format!("voice-event-{i}"), &e.name).icon(Icon::Event).subtitle(&level).trail(Icon::Target, "See", does).does(does).show(ui);
        if hit.clicked || hit.trail {
            cx.actions.push(Action::Event(EventAction::Select(Some(i))));
            cx.actions.push(Action::FocusDoc(Doc::Map));
        }
    }
    if !any {
        words_in(ui, if tags.is_empty() { "Keep a take first. An event of the level can play it then" } else { "No event of this level plays it. Add one in the level, with Play a sound" });
    }
}

/// What this Mac keeps of a voice.
fn stays(cx: &mut Cx<'_, '_>, voice: &str, their: &str) {
    let ui = cx.ui;
    let Some(facts) = cx.app.voice_facts(voice) else { return };
    let made = cx.app.voice_made(voice).map_or(0, <[_]>::len);
    let read = match &facts.summary {
        Some(s) => format!("{}, {}", s.lines, megabytes(facts.bytes())),
        None => "None read yet".to_owned(),
    };
    let head = format!("{}{} lines", their[..1].to_uppercase(), &their[1..]);
    let with_words = facts.summary.as_ref().map(|s| format!("{} with words", long(s.usable_ms))).unwrap_or_default();
    let rows = [
        (head.as_str(), "The lines that were read from the game, on this Mac alone", read, with_words),
        ("Learnt voice", "What it learnt from those lines. It is never put in a package", facts.standing.learnt.clone().unwrap_or_else(|| "None yet".into()), String::new()),
        ("Made lines", "Takes, kept or not. They are in the list under Lines", made.to_string(), String::new()),
    ];
    for (n, (name, does, value, note)) in rows.iter().enumerate() {
        let tip = Tip::new(name, does).note(note);
        property(ui, &format!("voice-stays-{n}-row"), tip, "", None, |w| {
            Shown::new(&format!("voice-stays-{n}"), tip, value, w).show(ui);
        });
    }
    let dir = cx.app.voice_dir(voice);
    let off = (!dir.is_dir()).then_some("There is nothing yet");
    if side_action(ui, Button::new("voice-finder", host_shell::words::show_in_manager(), "Shows its folder").off(off)) {
        cx.actions.push(Action::RevealPath(dir.display().to_string()));
    }
}

fn side_action(ui: &Ui, button: Button<'_>) -> bool {
    layout::column(ui, |column| {
        column.inset(Pad { top: space::WORD, bottom: MARGIN, ..Pad::sides(space::EDGE, 0.0) }, |inner| {
            inner.put(|_| button.show(ui))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_typed_between_commas() {
        assert_eq!(listed(" cor, cmt ,,"), ["cor", "cmt"]);
        assert!(listed(" , ").is_empty());
    }

    #[test]
    fn a_size_reads_in_the_unit_it_needs() {
        assert_eq!([0, 4_200_000, 16_000_000, 1_500_000_000].map(megabytes), ["nothing yet", "4.2 MB", "16 MB", "1.5 GB"]);
    }
}
