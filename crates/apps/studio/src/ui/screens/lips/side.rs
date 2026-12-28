//! The Properties pane: the mouth at the playhead, what is said, and the
//! whole line.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, Ui};
use map::TagId;
use sound_edit::lipsync::Between;
use sound_edit::words::Shape;
use tags::localization::Language;

use super::super::model::parts::{property, words_in};
use super::tracks::{NO_TARGET, named};
use super::{act, said_here};
use crate::app::App;
use crate::app::lips::matching::{MATCHES, moved};
use crate::app::lips::{self, Act, By, FaceTrack, MOST, SOFTEST, Showing, Take, language};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Combo, Shown, Slider, area};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// How long after the last letter the words are fitted, in seconds.
const STOPPED: f64 = 0.6;
const WORDS_H: f32 = 52.0;
const WHOLE_MENU: &str = "##lips-whole-menu";

const NO_SHAPE: &str = "No word is said here. Pick a shape, or put the playhead on one";

#[derive(Default)]
pub(super) struct Side {
    /// The bands a press opened or folded.
    open: BTreeMap<&'static str, bool>,
    /// The words while they are typed, and when the last letter was.
    typed: Option<(TagId, Take, String, f64)>,
}

/// `in 9 languages`.
fn languages(count: usize) -> String {
    match count {
        0 => "Nowhere".to_owned(),
        1 => "in 1 language".to_owned(),
        n => format!("in {n} languages"),
    }
}

impl Side {
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        let open = self.open.entry(id).or_insert(true);
        form::band(ui, id, words, note, open);
        *open
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##lips-side", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let app = &mut *cx.app;
            if let Err(why) = &s.wave {
                words_in(ui, &format!("Can't play this take. {}", crate::plain::shown(why)));
            }
            self.mouth(ui, app, s);
            self.face(ui, app, s);
            self.words(ui, app, s);
            self.whole(ui, app, s);
        });
    }

    /// The mouth at the playhead.
    fn mouth(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let at = app.lips.head;
        if !self.band(ui, "lips-here", "Mouth", "") {
            return;
        }
        let off = s.why.as_deref();
        let run = Some(app.lips.run());
        let mut open = s.open(at) * 100.0;
        let tip = Tip::new("Open", "How far open the mouth is here. Changing it keys it");
        property(ui, "lips-open-row", tip, "", off, |w| {
            if (Slider { id: "lips-open-field", tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off }).show(ui, &mut open) {
                let _said = app.lips_act_in(&Act::Open { at: None, open: (open / 100.0).clamp(0.0, 1.0) }, run);
            }
        });
        let here = said_here(app, s);
        let piece = here.map(|(word, piece)| &s.sheet.words[word].pieces[piece]);
        let off = off.or(here.is_none().then_some(NO_SHAPE));
        let on = piece.and_then(|p| Shape::ALL.iter().position(|s| *s == p.shape));
        let names = Shape::ALL.map(|s| named(s).0);
        let does = piece.map_or("What the lips do here", |p| named(p.shape).2);
        let tip = Tip::new("Shape", does);
        property(ui, "lips-shape-row", tip, "", off, |w| {
            let picked = Combo::new("lips-shape-field", tip, on.map_or("None", |n| names[n]), w).icon(Icon::Mouth).off(off).choose(ui, &names, on.unwrap_or(names.len()));
            if let (Some(n), Some((word, piece))) = (picked, here) {
                act(app, &Act::Shape { word, piece, shape: Some(Shape::ALL[n]), much: None, from: None, to: None });
            }
        });
        let mut much = piece.map_or(0.0, |p| p.much as f32 * 100.0);
        let tip = Tip::new("How much", "How much of the shape there is: a word said under the breath needs less");
        property(ui, "lips-much-row", tip, "", off, |w| {
            let changed = (Slider { id: "lips-much-field", tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 100.0, off }).show(ui, &mut much);
            if let (true, Some((word, piece))) = (changed, here) {
                let much = Some(f64::from(much / 100.0).clamp(0.0, 1.0));
                let _said = app.lips_act_in(&Act::Shape { word, piece, shape: None, much, from: None, to: None }, run);
            }
        });
        let tip = Tip::new("Between keys", "Shapes the mouth's opening between its keys. The game reads the opening 30 times a second.");
        let off = s.why.as_deref().or((s.keys.len() < 2).then_some("The mouth needs two keys first"));
        let shapes = [Between::Linear, Between::Smooth];
        let names = shapes.map(Between::label);
        let on = usize::from(s.sheet.between == Between::Smooth);
        property(ui, "lips-between-row", tip, "", off, |w| {
            if let Some(to) = Combo::new("lips-between", tip, names[on], w).off(off).choose(ui, &names, on) {
                act(app, &Act::Between { shape: shapes[to] });
            }
        });
        if here.is_some() && s.sheet.by != By::Words {
            words_in(ui, "The shapes are not the mouth's yet: From the words draws it from them.");
        }
    }

    fn face(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        if !self.band(ui, "lips-face-section", "Face", "") {
            return;
        }
        let tip = Tip::new("Looks at", NO_TARGET);
        property(ui, "lips-looks-at-row", tip, "", Some(NO_TARGET), |w| {
            Shown::new("lips-looks-at", tip, "No target", w).show(ui);
        });
        let rig = app.lips_face_rig();
        let run = Some(app.lips.run());
        for (track, row, field, does, low, off) in [
            (FaceTrack::Brows, "lips-brows-row", "lips-brows-field", "Raise or lower the brows at the playhead", -100.0, "The speaker's rig has no brow bones"),
            (FaceTrack::Blinks, "lips-blinks-row", "lips-blinks-field", "Close the eyelids at the playhead", 0.0, "The speaker's rig has no paired eyelid bones"),
        ] {
            let off = s.why.as_deref().or_else(|| match &rig {
                Err(why) => Some(why.as_str()),
                Ok(rig) if !rig.moves(track) => Some(off),
                Ok(_) => None,
            });
            let span = 100.0 - low;
            let mut value = low + s.sheet.face_at(track, app.lips.head) * span;
            let tip = Tip::new(track.label(), does).note("Changing it adds a key to the timing sheet for this portrait");
            property(ui, row, tip, "", off, |w| {
                if (Slider { id: field, tip, width: w, ends: [low, 100.0], decimals: 0, unit: "%", usual: 0.0, off }).show(ui, &mut value) {
                    let value = ((value - low) / span).clamp(0.0, 1.0);
                    let _said = app.lips_act_in(&Act::FaceKey { track, at: None, value }, run);
                }
            });
        }
    }

    /// What is said.
    fn words(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        if !self.band(ui, "lips-words", "The words", "") {
            return;
        }
        let off = s.why.as_deref();
        let now = ui.time();
        self.typed.take_if(|t| (t.0, t.1) != (s.id, s.take));
        let mut text = self.typed.as_ref().map_or_else(|| s.sheet.text.clone(), |t| t.2.clone());
        let tip = Tip::new("The words", off.unwrap_or("What is said. The words are fitted to the sound again as you stop"));
        let pad = Pad { top: space::GROUP, bottom: space::EDGE + space::GROUP, ..Pad::sides(space::EDGE, 0.0) };
        let changed = layout::column(ui, |column| {
            column.inset(pad, |body| body.put(|w| {
                let _off = crate::ui::kit::touch::disabled::off(ui, off);
                area(ui, "lips-text", tip, &mut text, [w, WORDS_H])
            }))
        });
        if changed && off.is_none() {
            self.typed = Some((s.id, s.take, text, now));
        }
        if let Some((.., last)) = &self.typed {
            if now - last > STOPPED || !ui.is_any_item_active() {
                let text = self.typed.take().map(|t| t.2).unwrap_or_default();
                if text != s.sheet.text {
                    act(app, &Act::Words { text });
                }
            } else {
                crate::perf::keep_drawing("words typed");
            }
        }
        let none = off.or(s.sheet.text.trim().is_empty().then_some("Write what is said first")).or(s.wave.as_ref().err().map(String::as_str));
        let does = "Puts each word where it is heard again. Words that were moved go back";
        property(ui, "lips-fit-row", Tip::new("Fit", does), "", none, |w| {
            let fit = Button::new("lips-fit-words", "Fit the words to the sound", does).beside_field().off(none);
            if fit.width(fit.natural(ui).min(w)).show(ui) {
                act(app, &Act::Fit {});
            }
        });
        let shown = app.lips_texts(s.name());
        let said: Vec<String> = shown.iter().map(|(l, text)| format!("{}: {text}", language(*l))).collect();
        let does = if said.is_empty() { "The level has no words to show for this line".to_owned() } else { said.join("\n") };
        let tip = Tip::new("Shown", &does);
        property(ui, "lips-shown", tip, "", None, |w| {
            Combo::new("lips-shown-field", tip, &languages(shown.len()), w).off(shown.is_empty().then_some("The level has no words to show for this line")).list(ui, || {
                for (l, text) in &shown {
                    if MenuRow::new(language(*l), language(*l)).does(text).off(off).show(ui) {
                        act(app, &Act::Words { text: text.clone() });
                    }
                }
            });
        });
        let english = shown.iter().find(|(l, _)| *l == Language::English);
        if english.is_some_and(|(_, text)| *text != s.sheet.text) {
            words_in(ui, "The level still shows its own words. Its strings change them.");
        }
    }

    /// **Match the sound**: this line's mouth, or every picked line's.
    fn timing(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let mut lines = app.lips.picked.clone();
        lines.insert(s.id);
        let many = lines.len() > 1;
        let (label, does, off) = if many {
            let label = format!("Match {} lines to their sound", lines.len());
            let off = app.lips_matching().then(|| "The picked lines are being matched".to_owned());
            (label, "Moves the mouth of each picked line to its own sound, by as far as that one is off. The words stay".to_owned(), off)
        } else {
            let known = s.why.clone().or_else(|| (s.sheet.by == By::Missing).then(|| "The line has no mouth yet".to_owned()));
            let behind = known.map_or_else(|| app.lips_behind(s), Err);
            let (does, off) = match behind {
                Ok(0) => (String::new(), Some(MATCHES.to_owned())),
                Ok(by) => (format!("Moves the mouth {}", moved(by)), None),
                Err(why) => (String::new(), Some(why)),
            };
            let does = if does.is_empty() { "Moves the mouth to where its sound is".to_owned() } else { does };
            ("Match the sound".to_owned(), does, off)
        };
        let off = off.as_deref();
        property(ui, "lips-match-row", Tip::new("Timing", &does), "", off, |w| {
            let button = Button::new("lips-match", &label, &does).item_label("##lips-match").icon(Icon::Wave).beside_field().off(off);
            if button.width(button.natural(ui).min(w)).show(ui) {
                if many {
                    app.lips_match(&lines);
                } else {
                    act(app, &Act::MatchSound {});
                }
            }
        });
    }

    /// The whole curve.
    fn whole(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let off = s.why.as_deref();
        let as_drawn = s.sheet.gain == 1.0 && s.sheet.softer == 0.0;
        let own = match s.sheet.by {
            By::Sound if as_drawn => Some("It is the one the sound came with"),
            By::Missing => Some("The line has no mouth yet"),
            _ => None,
        };
        let (name, does) = if s.given {
            ("The mouth as it was saved", "Puts back the curve the package has for this line, or none when it has none. The words stay")
        } else {
            ("The mouth it came with", "Puts back the curve the sound came with. The words stay")
        };
        let open = self.open.entry("lips-whole").or_insert(true);
        form::band_with(ui, "lips-whole", "Whole line", "", open, size::TOOL, || {
            if Tool::new("lips-whole-more", Icon::More, "Whole line actions", "Actions for the entire mouth curve").key(Bound::None).show(ui) {
                menu::open_below(ui, WHOLE_MENU, false);
            }
            if let Some(_menu) = menu::popup(ui, WHOLE_MENU)
                && MenuRow::from_label(&format!("{name}###lips-revert")).does(does).icon(Icon::Undo).off(off.or(own)).show(ui)
            {
                act(app, &Act::Revert {});
            }
        });
        if !*open {
            return;
        }
        self.timing(ui, app, s);
        let run = Some(app.lips.run());
        for (id, field, name, does, value, most, unit, usual, first) in [
            ("lips-gain-row", "lips-gain-field", "Mouth", "How much further it opens than was drawn, all through", s.sheet.gain, MOST, "\u{d7}", 1.0, true),
            ("lips-softer-row", "lips-softer-field", "Softer", "How slowly it opens and closes, all through", s.sheet.softer, SOFTEST, "", 0.0, false),
        ] {
            let tip = Tip::new(name, does);
            let mut value = value;
            property(ui, id, tip, "", off, |w| {
                if (Slider { id: field, tip, width: w, ends: [0.0, most], decimals: 2, unit, usual, off }).show(ui, &mut value) {
                    let value = Some(value.clamp(0.0, most));
                    let finish = if first { Act::Finish { gain: value, softer: None } } else { Act::Finish { gain: None, softer: value } };
                    let _said = app.lips_act_in(&finish, run);
                }
            });
        }
        if s.copied {
            words_in(ui, "Many levels share this sound's mouth. What is drawn here is your package's own copy of it, and Save keeps it there.");
        }
        let long = lips::secs(s.ticks() as f64);
        if s.length - long > 0.5 {
            words_in(ui, &format!("The mouth ends at {long:.2} s, before the sound does: the game shuts it there."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_line_is_shown_is_said_in_words() {
        assert_eq!([0, 1, 9].map(languages), ["Nowhere", "in 1 language", "in 9 languages"]);
    }
}
