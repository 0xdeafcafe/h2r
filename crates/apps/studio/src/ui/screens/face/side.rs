//! What stands at the right: what the camera sees of the face, what the part
//! that is marked and the whole take come from, what is known of what the
//! game plays, and where the line gets the take.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, Ui};
use face_desk::{Light, Part, Seen, Settings, light, sight};
use mocap::face::{BlendWeights, Channel, PoseBinding, SourceTrack};

use super::super::model::parts::property;
use super::super::parts::{button, fact, fact_state, inset, says, words_in};
use super::{FROM, NO_TAKE, SOURCES, act, chosen, guesses, speaker, told};
use crate::app::App;
use crate::app::faces::{Act, PLAYS, Step, TRACKS, Taken, channel_words};
use crate::app::lips::Showing;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number, Slider};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Pad;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// The frames of a facial pose animation a line can name, for a choice.
const FRAMES: f32 = 23.0;
/// The most of a pose a control gives.
const GAIN: f32 = 4.0;

const IDS: [&str; 4] = ["face-from-face", "face-from-words", "face-from-sound", "face-from-blend"];

#[derive(Default)]
pub(super) struct Side {
    /// The bands a press opened or folded.
    open: BTreeMap<&'static str, bool>,
    held: bool,
}

/// What the camera sees of the face, each part with how well.
pub(super) fn sees(ui: &Ui, app: &App, band: &mut dyn FnMut(&'static str, &str) -> bool) {
    if !band("face-sees", "Can it see your face?") {
        return;
    }
    let bench = &app.faces;
    let Some(face) = &bench.live else {
        words_in(ui, if bench.looking() { "Looking for your face." } else { "The camera is off." });
        return;
    };
    for (n, (part, seen)) in Part::ALL.into_iter().zip(sight(face)).enumerate() {
        let level = match seen {
            Seen::Clear => Level::Done,
            Seen::Partly => Level::Warning,
            Seen::No => Level::Error,
        };
        fact_state(ui, &format!("face-sees-{n}"), part.words(), "How sure the camera is of its points", level, seen.words());
    }
    if let Some((_, picture)) = &bench.picture
        && let Some(found) = light(&picture.rgba, [picture.width, picture.height], face.bounds)
    {
        let level = if found == Light::Good { Level::Done } else { Level::Warning };
        fact_state(ui, "face-light", "Light", "How bright your face is in the picture", level, found.words());
    }
}

/// The weight of a source as a share of all three.
fn shares(of: SourceTrack, weights: Option<BlendWeights>) -> [f32; 3] {
    match of {
        SourceTrack::Face => [1.0, 0.0, 0.0],
        SourceTrack::Words => [0.0, 1.0, 0.0],
        SourceTrack::Sound => [0.0, 0.0, 1.0],
        SourceTrack::Blend => {
            let w = weights.unwrap_or_default();
            let all = (w.face + w.words + w.sound).max(1e-6);
            [w.face / all, w.words / all, w.sound / all]
        }
    }
}

/// `shares` with number `n` at `to`: the others share the rest as they did.
fn shared(shares: [f32; 3], n: usize, to: f32) -> [f32; 3] {
    let to = to.clamp(0.0, 1.0);
    let others = 1.0 - shares[n];
    let mut out = shares.map(|s| if others > 1e-4 { s / others * (1.0 - to) } else { (1.0 - to) * 0.5 });
    out[n] = to;
    out
}

impl Side {
    /// Whether something was changed that is written when it is let go of.
    pub(super) fn let_go(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    fn band(&mut self, ui: &Ui, id: &'static str, words: &str) -> bool {
        let open = self.open.entry(id).or_insert(true);
        form::band(ui, id, words, "", open);
        *open
    }

    /// Change what is chosen of the take, one step for a whole drag.
    fn edit(&mut self, app: &mut App, name: &str, change: impl FnOnce(&mut Settings)) {
        let run = Some(app.faces.run());
        let done = app.faces_set(name, run, change);
        told(app, done);
        self.held = true;
    }

    /// Set up: whether it can start.
    pub(super) fn you(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##face-you", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            sees(ui, cx.app, &mut |id, words| self.band(ui, id, words));
            if !self.band(ui, "face-becomes", "Whose face") {
                return;
            }
            match speaker(cx.app) {
                Some((_, name)) => fact(ui, "face-becomes-who", "Character", "Pick another under Speaker, above the picture", &name),
                None => words_in(ui, "The sound names nobody. Pick a character under Speaker, above the picture."),
            }
            fact(ui, "face-becomes-line", "Line", "The sound this page is of", line.name());
            if self.band(ui, "face-count-band", "What happens") {
                for words in ["Rest your lips for the first second.", "Open your mouth wide for the second. It measures you by both.", "Then say the line."] {
                    words_in(ui, words);
                }
            }
        });
    }

    /// Clean up: the part that is marked, the whole take and what the game
    /// plays.
    pub(super) fn properties(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##face-properties", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let app = &mut *cx.app;
            let Some(settings) = app.faces.settings().cloned() else {
                words_in(ui, "Record a take first. What is chosen here is each take's own.");
                return;
            };
            self.from(ui, app);
            self.whole(ui, app, &settings);
            self.plays(ui, app);
        });
    }

    fn from(&mut self, ui: &Ui, app: &mut App) {
        if !self.band(ui, "face-comes-from", "Comes from") {
            return;
        }
        let Some(part) = chosen(app) else { return };
        let on = SOURCES.iter().position(|s| *s == part.source).unwrap_or(0);
        let pad = Pad { top: space::EDGE, bottom: space::ICON, ..Pad::sides(space::EDGE, 0.0) };
        let picked = inset(ui, pad, |w| tabs::named_choices(ui, "face-from", &IDS, &FROM, &[], on, Some(w))).filter(|n| *n != on);
        if let Some(n) = picked {
            act(app, &Act::From { from: part.from, to: part.to, source: SOURCES[n], weights: None });
            return;
        }
        let now = shares(part.source, part.weights);
        let does = ["How much of it is your lips as they were seen", "How much of it is the shapes the words need", "How much of it is how loud the voice is"];
        for (n, name) in ["My face", "The words", "The sound"].into_iter().enumerate() {
            let tip = Tip::new(name, does[n]);
            let id = ["face-share-face", "face-share-words", "face-share-sound"][n];
            let mut value = now[n] * 100.0;
            let mut changed = false;
            property(ui, &format!("{id}-row"), tip, "", None, |w| {
                changed = Slider { id, tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: if n == 0 { 100.0 } else { 0.0 }, off: None }.show(ui, &mut value);
            });
            if changed {
                let [face, words, sound] = shared(now, n, value / 100.0);
                self.edit(app, "Comes from", |s| {
                    s.lay(mocap::face::Stretch { from: part.from, to: part.to, source: SourceTrack::Blend, weights: Some(BlendWeights { face, words, sound }) });
                });
            }
        }
    }

    fn whole(&mut self, ui: &Ui, app: &mut App, settings: &Settings) {
        if !self.band(ui, "face-whole", "Whole take") {
            return;
        }
        let usual = Settings::default();
        type Of = fn(&mut Settings) -> &mut f32;
        type Line = (&'static str, &'static str, &'static str, [f32; 2], f32, usize, &'static str, Of);
        const TIMES: &str = "\u{d7}";
        const LINES: [Line; 3] = [
            ("face-smooth", "Smooth", "How much of the shake is taken out. Shut lips and blinks stay as quick as they were", [0.0, 100.0], 100.0, 0, "%", |s| &mut s.smooth),
            ("face-mouth", "Mouth", "How far it opens, times what was seen", [0.0, Settings::MOST], 1.0, 2, TIMES, |s| &mut s.mouth),
            ("face-brows", "Brows", "How far they go, times what was seen", [0.0, Settings::MOST], 1.0, 2, TIMES, |s| &mut s.brows),
        ];
        for (id, name, does, ends, scale, decimals, unit, of) in LINES {
            let mut value = *of(&mut settings.clone()) * scale;
            let usual = *of(&mut usual.clone()) * scale;
            let tip = Tip::new(name, does);
            let mut changed = false;
            property(ui, &format!("{id}-row"), tip, "", None, |w| {
                changed = Slider { id, tip, width: w, ends, decimals, unit, usual, off: None }.show(ui, &mut value);
            });
            if changed {
                let value = value.clamp(ends[0], ends[1]) / scale;
                self.edit(app, name, |s| *of(s) = value);
            }
        }
        type On = fn(&mut Settings) -> &mut bool;
        let ticks: [(&str, &str, &str, &str, On); 2] = [
            ("face-shut", "Lips shut on", "M, B and P", "The lips meet where the words have one of these, whatever the camera saw", |s| &mut s.shut),
            ("face-blinks", "Blinks", "as I blinked", "Off, the eyes stay open all through", |s| &mut s.blinks),
        ];
        for (id, name, words, does, of) in ticks {
            let mut on = *of(&mut settings.clone());
            let changed = on != *of(&mut usual.clone());
            let mut hit = false;
            property(ui, &format!("{id}-row"), Tip::new(name, does), "", None, |_| {
                hit = check(ui, id, &Tip::new(words, does), &mut on, changed, None);
            });
            if hit {
                self.edit(app, name, |s| *of(s) = on);
            }
        }
        let tip = Tip::new("Lips lead by", "How long before the sound the lips move. Under 0 they come after it");
        let mut lead = settings.lead;
        let mut changed = false;
        property(ui, "face-lead-row", tip, "", None, |w| {
            changed = Slider { id: "face-lead", tip, width: w, ends: [-Settings::LEAD, Settings::LEAD], decimals: 0, unit: "ms", usual: 0.0, off: None }.show(ui, &mut lead);
        });
        if changed {
            self.edit(app, "Lips lead by", |s| s.lead = lead.clamp(-Settings::LEAD, Settings::LEAD));
        }
    }

    /// What is known of what the game plays, and nothing more.
    fn plays(&mut self, ui: &Ui, app: &mut App) {
        if !self.band(ui, "face-plays", "What the game plays") {
            return;
        }
        for (n, (what, by, proven)) in PLAYS.into_iter().enumerate() {
            let does = if proven { "Every line drives it, in every level" } else { "Nothing has shown the game moving it for a line yet" };
            fact_state(ui, &format!("face-plays-{n}"), what, does, if proven { Level::Done } else { Level::Warning }, by);
        }
        words_in(ui, TRACKS);
        let only = app.faces.doc().is_some_and(|d| d.edits.now().only_open);
        let does = "The line gets how open the mouth is and no face track. Off, you say which facial pose is which, and the line gets a track too";
        let icon = if only { Icon::Done } else { Icon::Mouth };
        if button(ui, Button::new("face-only-open", "Only how open the mouth is", does).icon(icon)) {
            act(app, &Act::OnlyOpen { on: !only });
        }
        if !only {
            self.poses(ui, app);
        }
    }

    /// Which control of the face is on which frame of the character's facial
    /// poses.
    fn poses(&mut self, ui: &Ui, app: &mut App) {
        if !self.band(ui, "face-poses", "Facial poses") {
            return;
        }
        words_in(ui, "A face track names frames of the character's own facial animation. ick cannot tell which frame is which pose: look at them on the Pose page, and say here.");
        let now = app.faces.doc().map(|d| d.edits.now().binding.clone()).unwrap_or_default();
        let channels: Vec<Channel> = Channel::ALL.into_iter().filter(|c| !Channel::HEAD.contains(c)).collect();
        let names: Vec<&str> = channels.iter().map(|c| channel_words(*c)).collect();
        let mut next = now.clone();
        for (n, one) in now.iter().enumerate() {
            let on = channels.iter().position(|c| *c == one.channel).unwrap_or(0);
            let title = format!("Pose {}", n + 1);
            let tip = Tip::new(&title, "What of your face moves it");
            property(ui, &format!("face-pose-row-{n}"), tip, "", None, |w| {
                if let Some(to) = Combo::new(&format!("face-pose-{n}"), tip, names[on], w).choose(ui, &names, on) {
                    next[n].channel = channels[to];
                }
            });
            let tip = Tip::new("Frame", "The frame of the facial animation it is, counted from 0");
            let mut frame = f32::from(one.frame);
            property(ui, &format!("face-pose-frame-row-{n}"), tip, "", None, |w| {
                if Number::new(&format!("face-pose-frame-{n}"), tip, w).step(0.1, 0).ends([0.0, FRAMES]).show(ui, &mut frame) {
                    next[n].frame = frame.round().clamp(0.0, FRAMES) as u8;
                }
            });
            let tip = Tip::new("How much", "Times how far your face goes. Under 0 it goes the other way");
            property(ui, &format!("face-pose-gain-row-{n}"), tip, "", None, |w| {
                Number::new(&format!("face-pose-gain-{n}"), tip, w).step(0.01, 2).unit("\u{d7}").usual(1.0).ends([-GAIN, GAIN]).show(ui, &mut next[n].gain);
            });
            if button(ui, Button::new(&format!("face-pose-gone-{n}"), "Take this pose off", "The line no longer names it").icon(Icon::Delete)) {
                next.remove(n);
                break;
            }
        }
        let free = (0..=FRAMES as u8).find(|f| !now.iter().any(|b| b.frame == *f));
        let off = free.is_none().then_some("Every frame has a control");
        if button(ui, Button::new("face-pose-more", "Add a pose", "Names another frame of the facial animation").icon(Icon::Add).off(off))
            && let Some(frame) = free
        {
            next.push(PoseBinding { frame, channel: Channel::Wide, gain: 1.0 });
        }
        if next != now {
            act(app, &Act::Binding { binding: next });
        }
    }

    /// What the line gets, and the button that gives it.
    pub(super) fn put(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##face-put", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let app = &mut *cx.app;
            if self.band(ui, "face-gets", "What the line gets") {
                fact(ui, "face-gets-line", "Line", "The sound this page is of", line.name());
                let take = app.faces.taken().map_or_else(|| "None yet".to_owned(), |t| format!("Take {}, {:.1} s", t.id, t.length()));
                fact(ui, "face-gets-take", "Take", "Pick another under Takes", &take);
                let who = speaker(app).map_or_else(|| "The line's".to_owned(), |(_, name)| format!("{name}'s"));
                let voice = match app.faces.doc().map(|d| d.edits.now().voice) {
                    Some(crate::app::faces::Voice::Yours) => "Yours".to_owned(),
                    _ => who,
                };
                fact(ui, "face-gets-voice", "Voice", "Clean up has the other one", &voice);
                fact(ui, "face-gets-long", "Length", "The mouth is as long as the line, whatever the take was", &format!("{:.2} s", line.length));
                let left = guesses(app).len();
                if left > 0 {
                    says(ui, Level::Warning, &format!("{left} of the camera's guesses were not looked at. Clean up has them"));
                }
            }
            self.plays(ui, app);
            let none = app.faces.taken().map(Taken::length).is_none().then(|| NO_TAKE.to_owned());
            let off = none.or_else(|| app.faces_put_off());
            let into = format!("One step of the sound: Undo takes it back. Save writes it to {}", app.write_target_name());
            let mut put = false;
            inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| {
                put = Button::new("face-put", "Put it in the line", &into).icon(Icon::Package).tone(Tone::Primary).big().off(off.as_deref()).width(w).show(ui);
            });
            if put {
                act(app, &Act::Put {});
            }
            if let Some(why) = &off {
                says(ui, Level::Warning, why);
            } else if app.faces.doc().is_some_and(|d| d.edits.now().is_put()) {
                says(ui, Level::Done, "A take of this page is in the line. Save writes it to your package.");
            }
            if button(ui, Button::new("face-back", "Back to Clean up", "Goes on choosing what each part comes from").icon(Icon::Back)) {
                act(app, &Act::Step { step: Step::CleanUp });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_share_up_takes_from_the_others_as_they_are() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(shared([0.4, 0.6, 0.0], 0, 0.7), [0.7, 0.3, 0.0]));
        assert_eq!(shared([1.0, 0.0, 0.0], 0, 0.5), [0.5, 0.25, 0.25], "nothing else had any");
        assert!(near(shared([0.5, 0.25, 0.25], 1, 1.0), [0.0, 1.0, 0.0]));
        assert_eq!(shares(SourceTrack::Blend, Some(BlendWeights { face: 0.4, words: 0.4, sound: 0.0 })), [0.5, 0.5, 0.0]);
    }
}
