//! A report's navigation, title band and visual evidence. The measured
//! dimensions live here so a page supplies only content and commands.

use dear_imgui_rs::Ui;

use super::button::Button;
use super::card::{self, Shown};
use super::feedback::{self, Level};
use super::icon::{self, Icon};
use super::layout::{Area, Dock, Edge, Len, Pad, Stick};
use super::tokens::{self as t, size, space};
use super::touch::text;
use super::words;
use crate::theme;

pub(crate) const NAV: f32 = 240.0;
pub(crate) const BAR: f32 = 28.0;
pub(crate) const GROUP: f32 = 24.0;
pub(crate) const FILTER: f32 = 44.0;
pub(crate) const STEP: f32 = 32.0;
pub(crate) const TRIAL: f32 = 48.0;
pub(crate) const FILM_FRAME: [f32; 2] = [176.0, 100.0];
pub(crate) const EVIDENCE: f32 = 146.0;
pub(crate) const SEARCH: f32 = 172.0;
pub(crate) const RUN_PROGRESS: f32 = 280.0;

pub(crate) struct Ledger {
    pub row: f32,
    pub thumbnail: [f32; 2],
    pub picture_col: f32,
    pub title_col: f32,
    pub status_col: f32,
    pub check_col: f32,
}

pub(crate) const SHORT: Ledger = Ledger {
    row: 44.0, thumbnail: [56.0, 36.0], picture_col: 80.0, title_col: 136.0,
    status_col: 84.0, check_col: 70.0,
};

pub(crate) const TALL: Ledger = Ledger {
    row: 60.0, thumbnail: [120.0, 50.0], picture_col: 144.0, title_col: 148.0,
    status_col: 84.0, check_col: 76.0,
};

pub(crate) fn split(ui: &Ui, room: [f32; 2]) -> (Area, Area) {
    let mut dock = Dock::new(ui, Area::here(ui, room).paint(t::DOCUMENT));
    dock.gap(1.0);
    let nav = dock.cut(Edge::Left, Len::Part { share: 0.24, least: 144.0, most: NAV });
    (nav.paint(t::PANE), dock.rest())
}

pub(crate) const HEAD: f32 = 56.0;

pub(crate) fn heading(
    ui: &Ui,
    area: Area,
    status: Level,
    title: &str,
    detail: &str,
    actions: &[Button<'_>],
    beside: Option<(&str, Option<f32>)>,
) -> Option<usize> {
    area.paint(t::WINDOW);
    area.stick(Stick::Bottom, [area.width(), 1.0]).paint(t::LINE);
    let mut dock = Dock::new(ui, area.pad(Pad::sides(12.0, 0.0)));
    dock.gap(space::ICON);
    let mut pressed = None;
    for (i, button) in actions.iter().enumerate().rev() {
        let w = button.natural(ui);
        let cell = dock.cut(Edge::Right, Len::Is(w));
        let button_h = size::button();
        cell.stick(Stick::Centre, [w, button_h]).draw(ui, |_| {
            if button.show(ui) {
                pressed = Some(i);
            }
        });
    }
    if let Some((note, ratio)) = beside {
        let cell = dock.cut(Edge::Right, Len::Part { share: 0.32, least: 96.0, most: RUN_PROGRESS });
        cell.stick(Stick::Centre, [cell.width(), 26.0]).draw(ui, |cell| {
            let caption = cell.stick(Stick::Top, [cell.width(), 18.0]);
            line(ui, caption, t::LABEL, note);
            cell.stick(Stick::Bottom, [cell.width(), 6.0]).draw(ui, |a| {
                feedback::progress_labelled(ui, a.size(), ratio, t::ACCENT, "");
            });
        });
    }
    let mut head = Dock::new(ui, dock.rest());
    head.gap(space::ICON);
    let dot = head.cut(Edge::Left, Len::Is(size::ICON));
    icon::draw(ui, status.icon(), dot.stick(Stick::Centre, [size::ICON; 2]).corners().0);
    let [title_row, detail_row] = head.rest().two_lines();
    {
        let _title = words::push_title(ui);
        line(ui, title_row, t::TEXT, title);
    }
    line(ui, detail_row, t::LABEL, detail);
    pressed
}

pub(crate) fn line(ui: &Ui, area: Area, colour: [f32; 4], value: &str) {
    if !area.is_empty() {
        let [x, y] = area.corners().0;
        text(ui, &theme::paint(), x, y, area.height(), area.width(), colour, value);
    }
}

pub(crate) fn image(ui: &Ui, area: Area, image: Option<Shown>, empty: Icon) {
    let (a, b) = area.corners();
    card::picture::preview(ui, &theme::paint(), a, b, image, empty);
}

pub(crate) fn verdict(ui: &Ui, status: Level, label: &str) {
    let ink = match status {
        Level::Done => t::OK,
        Level::Warning => t::WARN,
        Level::Error => t::ERROR,
        Level::Info => t::DIM,
    };
    words::coloured(ui, ink, label);
}
