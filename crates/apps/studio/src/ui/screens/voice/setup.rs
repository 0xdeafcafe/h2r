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
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, line, mid, scroll, text};
use crate::ui::kit::words::{paragraph, push_bold};
use crate::ui::shell::Cx;

/// How wide the steps are, at the most, and the room round them.
const WIDTH: f32 = 640.0;
const TOP: f32 = 24.0;
const PAD: [f32; 2] = [16.0, 12.0];
/// Where a step's words start: after its mark.
const LEAD: f32 = PAD[0] + size::ICON + space::WORD;
/// The edge of the step that runs.
const LIT: f32 = 2.0;
const CLIP_H: f32 = size::WAVE_TRACK;
const CLIP_NAME: f32 = 132.0;

/// The steps, and how tall each was when it was drawn last: its ground is
/// drawn before it.
#[derive(Default)]
pub(super) struct Steps {
    tall: [f32; 8],
}

fn icon_of(mark: Mark) -> Icon {
    match mark {
        Mark::Done => Icon::Done,
        Mark::Running => Icon::Clock,
        Mark::Waiting => Icon::Info,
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
        scroll(ui, "##voice-steps", room, || {
            let [x, y] = ui.cursor_screen_pos();
            let avail = ui.content_region_avail()[0];
            let w = (avail - 2.0 * space::EDGE).min(WIDTH).max(1.0);
            let left = x + ((avail - w) * 0.5).max(0.0).round();
            let mut top = y + TOP;
            for (n, card) in setup.cards.iter().enumerate() {
                let tall = self.tall.get(n).copied().unwrap_or(0.0);
                let end = step(ui, card, [left, top], w, tall, &mut act);
                if let Some(t) = self.tall.get_mut(n) {
                    *t = end - top;
                }
                top = end;
            }
            ui.set_cursor_screen_pos([left, top + space::WORD]);
            paragraph(ui, &setup.note, t::DIM, w);
            let below = ui.item_rect_max()[1] + space::EDGE;
            end_at(ui, [x, below]);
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
        Act::Teach => app.voice_clone_train(voice, None, None).map(drop),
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

/// Draws a step with its top left at `[x, y]`. Where it ends.
fn step(ui: &Ui, card: &Card, [x, y]: [f32; 2], w: f32, tall: f32, act: &mut Option<Act>) -> f32 {
    let dl = theme::paint();
    let runs = card.mark == Mark::Running;
    if tall > 0.0 {
        let max = [x + w, y + tall];
        fill(&dl, [x, y], max, if runs { t::SELECTED_CARD } else { t::WINDOW });
        line(&dl, [x, y], max, t::LINE);
        if runs {
            fill(&dl, [x, y], [x + LIT, max[1]], t::ACCENT);
        }
    }
    let buttons: Vec<_> = card.buttons.iter().enumerate().map(|(n, b)| {
        let tone = if n == 0 && card.mark != Mark::Done && b.off.is_none() { Tone::Primary } else { Tone::Plain };
        let key = if b.act == Act::Write { Bound::Panel("Start another line") } else { Bound::None };
        (format!("voice-step-{}", b.act.id()), b, tone, key)
    }).collect();
    let widest = buttons.iter().map(|(id, b, _, _)| Button::new(id, &b.words, &b.does).natural(ui)).fold(0.0, f32::max);
    let beside = !buttons.is_empty() && w - LEAD - PAD[0] - widest >= size::COMBO_MIN;
    let (left, edge) = (x + LEAD, x + w - PAD[0]);
    let right = if beside { edge - widest - space::WORD } else { edge };
    let first = y + PAD[1];
    let mut top = first;
    icon::draw(ui, icon_of(card.mark), [x + PAD[0], mid(top, size::ROW, size::ICON)]);
    let count = card.count.as_deref().unwrap_or("");
    let cw = ui.calc_text_size(count)[0].ceil();
    {
        let _bold = push_bold(ui);
        text(ui, &dl, left, top, size::ROW, right - left - cw - space::WORD, t::TEXT, &card.title);
    }
    text(ui, &dl, right - cw, top, size::ROW, cw + 1.0, t::DIM, count);
    top += size::ROW;

    ui.set_cursor_screen_pos([left, top]);
    paragraph(ui, &card.words, t::DIM, right - left);
    top = ui.item_rect_max()[1] + space::WORD;

    if runs {
        ui.set_cursor_screen_pos([left, top]);
        feedback::progress(ui, right - left, card.progress);
        top = ui.item_rect_max()[1] + space::WORD;
    }
    if let Some(clip) = &card.clip {
        listening(ui, clip, [left, top], right - left);
        top += CLIP_H + space::WORD;
    }
    if let Some(left_of) = &card.left {
        text(ui, &dl, left, top, size::ROW, right - left, t::DIM, left_of);
        top += size::ROW + space::ICON;
    }
    if !buttons.is_empty() {
        ui.set_cursor_screen_pos(if beside { [edge - widest, first] } else { [left, top] });
        let show = |row: &mut bar::ActionGroup<'_>| {
            for (id, b, tone, key) in &buttons {
                if row.show(Button::new(id, &b.words, &b.does).tone(*tone).key(*key).off(b.off.as_deref())) {
                    *act = Some(b.act);
                }
            }
        };
        if beside {
            let _room = crate::ui::kit::pane::window::RightRoom::new(ui, (ui.content_region_avail()[0] - widest).max(0.0));
            ui.group(|| bar::action_group_spaced(ui, space::WORD, show));
        } else {
            ui.group(|| bar::action_group_spaced(ui, space::WORD, show));
        }
        top = top.max(ui.item_rect_max()[1] + space::icon());
    }
    let end = top - space::ICON + PAD[1];
    end_at(ui, [x, end]);
    end
}

/// The line that is listened to: its name, how it sounds and what was
/// heard in it.
fn listening(ui: &Ui, clip: &Heard, [x, y]: [f32; 2], w: f32) {
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + CLIP_H], t::WELL);
    let name = crate::voice::dataset::leaf(&clip.name);
    text(ui, &dl, x + space::EDGE, y, CLIP_H, CLIP_NAME - space::EDGE, t::TEXT, name);
    let long = secs(clip.duration_ms);
    let lw = ui.calc_text_size(&long)[0].ceil();
    let from = x + CLIP_NAME + space::WORD;
    let wide = ((w - CLIP_NAME) * 0.4).max(24.0);
    wave(&dl, [from, y + 4.0], [from + wide, y + CLIP_H - 4.0], &clip.envelope, None);
    let words = from + wide + space::WORD;
    let said = clip.text.as_deref().unwrap_or("Nothing to hear in it");
    text(ui, &dl, words, y, CLIP_H, (x + w - space::EDGE - lw - space::WORD - words).max(0.0), t::DIM, said);
    text(ui, &dl, x + w - space::EDGE - lw, y, CLIP_H, lw + 1.0, t::DIM, &long);
}
