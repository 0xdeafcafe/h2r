//! One step of something that is read as a sentence: a coloured edge, what
//! it does in bold, then its words with the parts that can be picked as
//! fields among them. A part with nothing in it is a dashed place to drop
//! something on.

use dear_imgui_rs::Ui;

use super::button::Button;
use super::icon::{self, Icon};
use super::layout::{Area, Len, Pad, flow, flow_height};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{self, Touch, fill, line, text};
use crate::theme;

const EDGE: f32 = 3.0;
const TITLE: f32 = 76.0;
const NOTE: f32 = 170.0;
const PAD: f32 = 6.0;

/// A part of a step's sentence.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Part<'a> {
    Words(&'a str),
    /// Something picked, or a place for it when `empty`.
    Pick { id: &'a str, icon: Option<Icon>, words: &'a str, does: &'a str, empty: bool },
    /// The rest goes on a line of its own.
    Break,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StepCard<'a> {
    pub id: &'a str,
    /// The colour of its kind, down its left edge.
    pub edge: [f32; 4],
    pub icon: Icon,
    pub title: &'a str,
    pub parts: &'a [Part<'a>],
    /// What it comes to, at the right.
    pub note: &'a str,
    pub selected: bool,
    /// The part the keyboard is on.
    pub held: Option<usize>,
}

/// What was done to a step.
#[derive(Clone, Debug, Default)]
pub(crate) struct StepHit {
    pub card: Touch,
    /// The part that was pressed.
    pub part: Option<usize>,
    /// Where each part that can be picked is, for what is dropped on it.
    pub places: Vec<(usize, [f32; 2], [f32; 2])>,
}

impl StepCard<'_> {
    /// The lines of its sentence, each with its parts and their sizes.
    fn lines(&self, ui: &Ui) -> Vec<(Vec<usize>, Vec<[f32; 2]>)> {
        let mut lines = vec![(Vec::new(), Vec::new())];
        for (n, part) in self.parts.iter().enumerate() {
            let wide = match part {
                Part::Break => {
                    lines.push((Vec::new(), Vec::new()));
                    continue;
                }
                Part::Words(words) => ui.calc_text_size(words)[0].ceil() + 1.0,
                Part::Pick { id, icon, words, does, .. } => button(id, *icon, words, does).natural(ui),
            };
            if let Some((parts, sizes)) = lines.last_mut() {
                parts.push(n);
                sizes.push([wide, size::FIELD]);
            }
        }
        lines
    }

    /// Draws it `width` wide at the cursor, as tall as its sentence.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> StepHit {
        let lines = self.lines(ui);
        let note = if self.note.is_empty() { 0.0 } else { NOTE.min(width * 0.25) };
        let room = (width - EDGE - TITLE - note - 3.0 * space::EDGE).max(size::FIELD);
        let gap = [space::WORD, space::ICON];
        let tall: Vec<f32> = lines.iter().map(|(_, sizes)| flow_height(room, gap, sizes).max(size::FIELD)).collect();
        let height = tall.iter().sum::<f32>() + space::ICON * (tall.len() - 1) as f32 + 2.0 * PAD;
        let mut hit = StepHit::default();
        let whole = Area::here(ui, [width, height]);
        whole.draw(ui, |area| {
            let (a, b) = area.corners();
            // The fields over the card take their own presses.
            ui.set_next_item_allow_overlap();
            hit.card = touch::touch(ui, &format!("##{}", self.id), area.size(), &Tip::default());
            let dl = theme::paint();
            fill(&dl, a, b, hit.card.ease(t::WINDOW, t::ROW_LIT, t::ROW_LIT));
            fill(&dl, a, [a[0] + EDGE, b[1]], self.edge);
            line(&dl, a, b, if self.selected { t::ACCENT_HOVER } else { t::LINE });
            hit.card.ring(ui, &dl, false);
            let cells = area.pad(Pad { left: EDGE + space::EDGE, ..Pad::all(0.0) })
                .columns(&[Len::Is(TITLE), Len::REST, Len::Is(note + space::EDGE)], 0.0);
            let ([x, y], _) = cells[0].corners();
            icon::draw_at(ui, self.icon, [x, touch::mid(y, height, size::ICON)], size::ICON, 1.0);
            let title_x = x + size::ICON + space::WORD;
            text(ui, &dl, title_x, y, height, cells[1].corners().0[0] - title_x, t::TEXT, self.title);
            let ([x, y], _) = cells[2].corners();
            text(ui, &dl, x, y, height, note, t::DIM, self.note);
            let rows: Vec<Len> = tall.iter().map(|h| Len::Is(*h)).collect();
            let rows = cells[1].pad(Pad::sides(0.0, PAD)).rows(&rows, space::ICON);
            for ((parts, sizes), row) in lines.iter().zip(rows) {
                row.draw(ui, |row| flow(ui, row.width(), gap, sizes, |n, cell| self.part(ui, parts[n], cell, &mut hit)));
            }
        });
        hit
    }

    fn part(&self, ui: &Ui, n: usize, cell: Area, hit: &mut StepHit) {
        let (a, b) = cell.corners();
        match self.parts[n] {
            Part::Words(words) => {
                text(ui, &theme::paint(), a[0], a[1], cell.height(), cell.width() + 1.0, t::LABEL, words);
            }
            Part::Pick { id, icon, words, does, empty } => {
                if button(id, icon, words, does).width(cell.width()).show(ui) {
                    hit.part = Some(n);
                }
                if empty || self.held == Some(n) {
                    line(&theme::paint(), a, b, if empty { t::ACCENT_HOVER } else { t::LINK });
                }
                hit.places.push((n, a, b));
            }
            Part::Break => {}
        }
    }
}

fn button<'a>(id: &'a str, icon: Option<Icon>, words: &'a str, does: &'a str) -> Button<'a> {
    let button = Button::new(id, words, does).beside_field();
    if let Some(icon) = icon { button.icon(icon) } else { button }
}
