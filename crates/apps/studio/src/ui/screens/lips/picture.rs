//! The face of who says the line at the playhead, with the sentence under it
//! and how open the mouth is in the corner.

use std::f32::consts::FRAC_PI_2;
use std::ops::Range;

use dear_imgui_rs::{MouseButton, Ui};
use map::TagId;
use sound_edit::words::{self, Word};

use super::super::parts::on_glass;
use super::said_here;
use crate::app::App;
use crate::app::lips::{HZ, Showing};
use crate::theme;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::Cx;

/// Where the face is seen from, and how far round that is.
pub(super) const SEEN: [(&str, f32); 4] = [("Front", 0.0), ("Between", FRAC_PI_2 * 0.5), ("His left", FRAC_PI_2), ("His right", -FRAC_PI_2)];
const CAPTION_SIZE: f32 = 16.0;
const CAPTION_BOTTOM: f32 = 36.0;

pub(super) fn draw(cx: &mut Cx<'_, '_>, s: &Showing) {
    let ui = cx.ui;
    let stage = Area::here(ui, cx.room);
    stage.draw(ui, |area| {
        let note = match cx.app.lips_speaker() {
            Some((actor, _)) => face(cx, s, actor),
            None => {
                nobody(cx);
                None
            }
        };
        let content = area.pad(Pad::all(space::WORD));
        if let Some(note) = note {
            let (top, _) = content.corners();
            on_glass(ui, "lips-note", top, Some(Level::Warning), &[(note, t::TEXT)]);
        }
        if cx.app.lips.said_shown {
            let (time, open) = (format!("{:.2} s", cx.app.lips.head), opened(cx.app, s));
            let (foot, _) = content.stick(Stick::BottomLeft, [content.width(), size::TOOL]).corners();
            on_glass(ui, "lips-open", foot, None, &[(time.as_str(), t::TEXT), (open.as_str(), t::LABEL)]);
        }
        if cx.app.lips.words_shown {
            let captions = area.pad(Pad { bottom: CAPTION_BOTTOM, ..Pad::sides(space::EDGE, 0.0) });
            caption(ui, &s.sheet.words, &s.sheet.text, f64::from(cx.app.lips.head * HZ), Stick::Bottom, captions);
        }
    });
}

/// The face at the playhead. What is to be said of it.
fn face(cx: &mut Cx<'_, '_>, s: &Showing, actor: TagId) -> Option<&'static str> {
    let ui = cx.ui;
    let byte = (s.open(cx.app.lips.head) * 255.0).round() as u8;
    let scale = ui.io().display_framebuffer_scale()[0];
    let held = ui.is_mouse_down(MouseButton::Left);
    let shot = cx.studio.lips_face.face(cx.app, cx.gpu, actor, byte, cx.room, scale, held);
    let (picture, words, note) = match &shot {
        Ok(shot) => (Some(shot.picture), "", shot.note),
        Err(why) => (None, why.as_str(), None),
    };
    let tip = Tip::new("The face", "Drag to turn it, scroll to go nearer. A double click looks from the front");
    let hit = Stage { id: "lips-face", tip, picture, icon: Icon::Players, words, busy: false }.show(ui, cx.room);
    let view = &mut cx.app.lips.view;
    if hit.moved() {
        view.yaw -= hit.turn[0];
        view.pitch = (view.pitch + hit.turn[1]).clamp(-1.4, 1.4);
        view.zoom = (view.zoom / hit.nearer).clamp(0.2, 8.0);
    }
    if hit.picked || (hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) {
        *view = Default::default();
    }
    note
}

/// The sound names no face: ask for one.
fn nobody(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let hint = if cx.app.lips_actors().iter().any(|actor| actor.character.is_none()) {
        "Choose a face under Speaker above. The line keeps its mouth either way."
    } else {
        "There is no face to preview in this level. You can still shape the mouth below."
    };
    feedback::empty(ui, "lips-nobody", Icon::Players, "Who says this?", hint, None, cx.room);
}

/// `A, open 55%`.
fn opened(app: &App, s: &Showing) -> String {
    let open = format!("open {:.0}%", s.open(app.lips.head) * 100.0);
    match said_here(app, s) {
        Some((word, piece)) if app.lips.piece.is_none() => format!("{}, {open}", s.sheet.words[word].pieces[piece].letters.to_uppercase()),
        _ => open,
    }
}

/// The words round the playhead, and which of them is said.
fn sentence(words: &[Word], tick: f64) -> (Range<usize>, Option<usize>) {
    let at = words::at(words, tick);
    let round = if words.is_empty() { 0..0 } else { words::sentence(words, at.unwrap_or(0)) };
    (round, at.filter(|n| tick < words[*n].to))
}

/// Words of these widths laid on lines of `room`, `gap` between two.
fn laid(widths: &[f32], gap: f32, room: f32) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut used = 0.0;
    for (n, w) in widths.iter().enumerate() {
        match out.last_mut().filter(|_| used + gap + w <= room) {
            Some(line) => {
                line.end = n + 1;
                used += gap + w;
            }
            None => {
                out.push(n..n + 1);
                used = *w;
            }
        }
    }
    out
}

/// The sentence at `tick`, at the `side` of `area`: the word that is said in
/// gold. All of `whole` while no words are fitted.
pub(in crate::ui::screens) fn caption(ui: &Ui, words: &[Word], whole: &str, tick: f64, side: Stick, area: Area) {
    let (round, now) = sentence(words, tick);
    let first = round.start;
    let shown: Vec<&str> = if words.is_empty() { whole.split_whitespace().collect() } else { words[round].iter().map(|w| w.text.as_str()).collect() };
    if shown.is_empty() {
        return;
    }
    let _font = ui.push_font_with_size(None, CAPTION_SIZE);
    let bold = theme::BOLD_FONT.get();
    let active = now.and_then(|n| n.checked_sub(first));
    let widths: Vec<f32> = shown.iter().enumerate().map(|(i, w)| {
        let _bold = (active == Some(i)).then(|| ui.push_font_with_size(bold, CAPTION_SIZE));
        ui.calc_text_size(w)[0]
    }).collect();
    let gap = ui.calc_text_size(" ")[0];
    let room = (area.width() - 2.0 * space::EDGE).max(1.0);
    let lines = laid(&widths, gap, room);
    let long = |line: &Range<usize>| widths[line.clone()].iter().sum::<f32>() + gap * (line.len() - 1) as f32;
    let wide = lines.iter().map(long).fold(0.0, f32::max).ceil() + 2.0 * space::EDGE;
    let tall = lines.len() as f32 * size::TOOL + 2.0 * space::ICON;
    area.stick(side, [wide, tall]).overlay(ui, |caption| {
        let ([left, top], end) = caption.corners();
        bar::glass(ui, caption.size());
        let dl = theme::paint();
        let _clip = dl.clip([left, top], end);
        for (n, line) in lines.iter().enumerate() {
            let mut x = left + ((caption.width() - long(line)) * 0.5).max(space::EDGE);
            for i in line.clone() {
                let hot = active == Some(i);
                let _bold = hot.then(|| ui.push_font_with_size(bold, CAPTION_SIZE));
                let ink = if hot { t::GOLD } else { t::TEXT };
                text(ui, &dl, x, top + space::ICON + n as f32 * size::TOOL, size::TOOL, widths[i] + 1.0, ink, shown[i]);
                x += widths[i] + gap;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, from: f64, to: f64) -> Word {
        Word { text: text.to_owned(), from, to, heard: true, pieces: Vec::new() }
    }

    #[test]
    fn a_sentence_too_long_for_the_picture_goes_on_under_itself() {
        assert_eq!(laid(&[30.0, 30.0, 30.0], 10.0, 70.0), [0..2, 2..3]);
        assert_eq!(laid(&[90.0, 10.0], 10.0, 70.0), [0..1, 1..2], "a word wider than the room has a line of its own");
        assert!(laid(&[], 10.0, 70.0).is_empty());
    }

    #[test]
    fn the_word_that_is_said_is_the_one_in_gold() {
        let words = [word("Cortana?", 2.0, 10.0), word("What", 20.0, 24.0), word("now?", 25.0, 30.0)];
        assert_eq!(sentence(&words, 0.0), (0..1, None), "the first sentence is up before it is said");
        assert_eq!(sentence(&words, 5.0), (0..1, Some(0)));
        assert_eq!(sentence(&words, 15.0), (0..1, None), "between two");
        assert_eq!(sentence(&words, 26.0), (1..3, Some(2)));
        assert_eq!(sentence(&[], 3.0), (0..0, None));
    }
}
