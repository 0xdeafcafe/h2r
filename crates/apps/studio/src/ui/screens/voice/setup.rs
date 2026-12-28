//! Set up: the four steps that make a voice ready, one under another, with
//! the one that runs lit. docs/apps/studio/design/voice.md, "Set up".

use dear_imgui_rs::Ui;

use super::{another, secs, tell, wave};
use crate::app::App;
use crate::app::voice_setup::{Act, Card, Mark};
use crate::app::voices::{ANNOUNCER, Heard, Pane as Shows};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{line, text};
use crate::ui::kit::words::{self, paragraph};
use crate::ui::shell::Cx;

const CLIP_H: f32 = size::WAVE_TRACK;
/// Said of the line that is listened to.
const LISTENING: &str = "listening";

/// The steps, and how tall each was when it was drawn last: its ground is
/// drawn before it.
#[derive(Default)]
pub(super) struct Steps {
    tall: [f32; 8],
}

fn icon_of(mark: Mark) -> Icon {
    match mark {
        Mark::Done => Icon::Done,
        Mark::Running => Icon::Refresh,
        Mark::Waiting => Icon::Clock,
        Mark::Warning => Icon::Warning,
    }
}

impl Steps {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let Some(setup) = cx.app.voice_setup(voice) else { return };
        if setup.running().is_some() {
            crate::perf::keep_drawing("voice setup");
        }
        let room = cx.room;
        let mut act = None;
        Area::here(ui, room).pad(Pad { top: size::PANE_TITLE, ..Pad::all(space::EDGE) })
            .stick(Stick::Top, [size::DIALOG_CREATION, room[1]]).scroll(ui, "##voice-steps", |steps| {
            for (n, card) in setup.cards.iter().enumerate() {
                let tall = self.tall.get(n).copied().unwrap_or(0.0);
                steps.put(|w| step(ui, card, w, tall, &mut act));
                if let Some(t) = self.tall.get_mut(n) {
                    *t = ui.item_rect_size()[1];
                }
            }
            steps.gap(space::WORD);
            steps.put(|w| paragraph(ui, &setup.note, t::DIM, w));
            });
        if let Some(act) = act {
            press(cx.app, voice, act);
        }
    }
}

/// Does what a step's button says.
fn press(app: &mut App, voice: &str, act: Act) {
    let done = match act {
        Act::ReadLevel => app.voice_read(voice, false).map(drop),
        Act::ReadAll => app.voice_read(voice, true).map(drop),
        Act::Listen => app.voice_listen(voice).map(drop),
        // What it learns from and how it came out have a page of their own.
        Act::Teach => {
            app.voices.pane = Shows::Teach;
            return;
        }
        Act::Write => {
            another(app, voice);
            return;
        }
        Act::Announcer => {
            app.open_voice(ANNOUNCER);
            app.voices.pane = Shows::Setup;
            return;
        }
        Act::LookAgain => {
            app.voice_look_again(voice);
            return;
        }
    };
    tell(app, done);
}

/// Draw a step as one card. Its measured content supplies the background's
/// height on the next frame, including any text wrapped onto another line.
fn step(ui: &Ui, card: &Card, width: f32, tall: f32, act: &mut Option<Act>) {
    let area = Area::here(ui, [width, tall]);
    let runs = card.mark == Mark::Running;
    if !area.is_empty() {
        let (a, b) = area.paint(if runs { t::SELECTED_CARD } else { t::WINDOW }).corners();
        line(&theme::paint(), a, b, t::LINE);
        if runs {
            area.stick(Stick::Left, [size::TAB_LINE, tall]).paint(t::ACCENT);
        }
    }
    ui.group(|| layout::column_wide(ui, width, |column| {
        column.inset(Pad::sides(size::ICON, space::LEVEL_CARD_INSET), |card_rows| {
            card_rows.gap(space::ICON);
            card_rows.band(size::ROW, |header| {
                let button = card.buttons.first().map(|b| step_button(&format!("voice-step-{}", b.act.id()), card, b.act, &b.words, &b.does, b.off.as_deref(), true).natural(ui)).unwrap_or_default();
                let sizes = [Len::Is(size::ICON), Len::REST, Len::Is(button)];
                layout::across(ui, header.size(), &sizes, space::WORD, |n, cell| match n {
                    0 => {
                        let (at, _) = cell.stick(Stick::Centre, [size::ICON; 2]).corners();
                        icon::draw(ui, icon_of(card.mark), at);
                    }
                    1 => {
                        let title = words::fit(ui, &card.title, cell.width());
                        let _bold = words::push_bold(ui);
                        words::body(ui, title);
                    }
                    _ => if let Some(b) = card.buttons.first() {
                        let id = format!("voice-step-{}", b.act.id());
                        if step_button(&id, card, b.act, &b.words, &b.does, b.off.as_deref(), true).width(cell.width()).show(ui) {
                            *act = Some(b.act);
                        }
                    },
                });
            });
            card_rows.inset(Pad { left: size::ICON + space::WORD, ..Pad::default() }, |body| {
                body.gap(space::ICON);
                body.put(|w| paragraph(ui, &card.words, t::DIM, w));
                if let Some(count) = &card.count {
                    body.put(|_| words::muted(ui, count));
                }
                if runs {
                    body.put(|w| feedback::progress(ui, w, card.progress));
                }
                if let Some(clip) = &card.clip {
                    body.band(CLIP_H, |area| listening(ui, clip, area));
                }
                if let Some(left) = &card.left {
                    body.put(|w| paragraph(ui, left, t::DIM, w));
                }
                extra_buttons(ui, card, body, act);
            });
        });
    }));
}

fn step_button<'a>(id: &'a str, card: &Card, act: Act, words: &'a str, does: &'a str, off: Option<&'a str>, first: bool) -> Button<'a> {
    let tone = if first && card.mark != Mark::Done && off.is_none() { Tone::Primary } else { Tone::Plain };
    let key = if act == Act::Write { Bound::Panel("Start another line") } else { Bound::None };
    Button::new(id, words, does).tone(tone).key(key).off(off)
}

fn extra_buttons(ui: &Ui, card: &Card, body: &mut Column<'_>, act: &mut Option<Act>) {
    if card.buttons.len() <= 1 {
        return;
    }
    body.put(|_| bar::action_group_spaced(ui, space::WORD, |row| {
        for b in &card.buttons[1..] {
            let id = format!("voice-step-{}", b.act.id());
            if row.show(step_button(&id, card, b.act, &b.words, &b.does, b.off.as_deref(), false)) {
                *act = Some(b.act);
            }
        }
    }));
}

/// The line that is listened to: its name, its waveform and its words.
fn listening(ui: &Ui, clip: &Heard, area: Area) {
    area.paint(t::WELL).pad(Pad::sides(space::EDGE, space::ICON)).draw(ui, |row| {
        let dl = theme::paint();
        let name = crate::voice::dataset::leaf(&clip.name);
        let long = secs(clip.duration_ms);
        let sizes = [Len::Is(size::FACT_LABEL[1]), Len::REST, Len::REST, Len::Is(ui.calc_text_size(LISTENING)[0]), Len::Is(ui.calc_text_size(&long)[0])];
        layout::across(ui, row.size(), &sizes, space::WORD, |n, part| {
            let (a, b) = part.corners();
            if n == 1 {
                wave(&dl, a, b, &clip.envelope, None);
            } else {
                let words = match n { 0 => name, 2 => clip.text.as_deref().unwrap_or("Nothing to hear in it"), 3 => LISTENING, _ => &long };
                text(ui, &dl, a[0], a[1], part.height(), part.width(), if n == 0 { t::TEXT } else { t::DIM }, words);
            }
        });
    });
}
