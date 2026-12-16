//! The card (docs/apps/studio/design-standards.md, "Cards"): one group of
//! controls that belong together, raised on its panel. The visual
//! system's card: the `CARD` fill, a 1 pt `LINE_STRONG` edge, radius
//! `CARD_R`, a `CARD_HEAD` band (`CARD_HEAD_H`, 26 compact) holding a
//! fold chevron, the SemiBold title, a faint count and ghost commands
//! anchored right; a `RULE` under the band; the body inside `CARD_PAD`;
//! the drop edge under it. Cards stand [`card_gap`] apart, the first in a
//! pane at its top.
//!
//! ```text
//! ┌──────────────────────────────────────────┐
//! │ ▾ Title  12                  [Act] [Act] │ ← head band, CARD_HEAD
//! ├──────────────────────────────────────────┤ ← RULE
//! │  body, CARD_PAD in                       │ ← CARD
//! └──────────────────────────────────────────┘
//!  ▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔  ← drop edge
//! ```

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{ChildFlags, StyleColor, StyleVar, Ui};

use super::drawer::Act;
use super::{Kind, record};
use crate::theme;
use crate::theme::tag_look::{self, Look};

/// A card's head: its title, and what else the band holds.
pub struct CardHead<'a> {
    pub title: &'a str,
    /// A faint count after the title (the rows the body lists).
    pub count: Option<usize>,
    /// A field sheet adds its facts and Copy section menu to the band.
    pub section: Option<super::sheet::Section>,
    /// Whether the body shows: with one, the band's chevron and a click on
    /// the band fold and unfold it.
    pub fold: Option<&'a mut bool>,
    /// Ghost commands at the band's right edge.
    pub acts: &'a [Act<'a>],
}

impl<'a> CardHead<'a> {
    pub fn new(title: &'a str) -> Self {
        CardHead { title, count: None, section: None, fold: None, acts: &[] }
    }

    pub fn count(mut self, n: usize) -> Self {
        self.count = Some(n);
        self
    }

    pub fn fold(mut self, open: &'a mut bool) -> Self {
        self.fold = Some(open);
        self
    }

    pub fn acts(mut self, acts: &'a [Act<'a>]) -> Self {
        self.acts = acts;
        self
    }
}

/// The space between two cards.
pub fn card_gap() -> f32 {
    theme::CARD_GAP
}

/// The head band's height and the body's padding at the density drawn.
pub fn card_metrics() -> (f32, [f32; 2]) {
    match theme::current_density() {
        theme::Density::Comfortable => (theme::CARD_HEAD_H, theme::CARD_PAD),
        theme::Density::Form => (theme::CARD_HEAD_H, super::sheet::CARD_PAD),
        theme::Density::Compact => (theme::CARD_HEAD_H_COMPACT, theme::CARD_PAD_COMPACT),
    }
}

/// A card as tall as its body, at the cursor across the room left; the
/// head's command pressed, if one was.
pub fn card(ui: &Ui, id: &str, head: CardHead<'_>, body: impl FnOnce()) -> Option<usize> {
    draw(ui, id, head, None, body)
}

/// A [`card`] that takes the pane's height left, for a body ending in a
/// list that scrolls on its own. Folded, it is its head alone.
pub fn card_filling(ui: &Ui, id: &str, head: CardHead<'_>, body: impl FnOnce()) -> Option<usize> {
    draw(ui, id, head, Some(0.0), body)
}

/// A [`card_filling`] that leaves `below` points of the pane under it, for
/// the cards drawn after it (their heights and the gaps above them).
pub fn card_filling_above(ui: &Ui, id: &str, head: CardHead<'_>, below: f32, body: impl FnOnce()) -> Option<usize> {
    draw(ui, id, head, Some(below.max(0.0)), body)
}

/// `fill`: the card takes the pane's height left but this much under it;
/// `None` sizes it to its body.
fn draw(ui: &Ui, id: &str, head: CardHead<'_>, fill: Option<f32>, body: impl FnOnce()) -> Option<usize> {
    let plain = head.section.is_some() && tag_look::active() != Look::Cards;
    let spacing = ui.clone_style().item_spacing()[1];
    if ui.cursor_pos()[1] > ui.cursor_start_pos()[1] + ui.scroll_y() + spacing {
        let gap = if plain { super::sheet::GAP } else { card_gap() };
        let h = gap - 2.0 * spacing;
        if h > 0.0 {
            ui.dummy([0.0, h]);
        }
    }
    let (band, pad) = if head.section.is_some() {
        super::sheet::section_metrics(tag_look::active())
    } else {
        card_metrics()
    };
    let [x, y] = ui.cursor_screen_pos();
    let [w, room] = ui.content_region_avail();
    let open = head.fold.as_deref().is_none_or(|o| *o);
    let mut pressed = None;
    let mut toggled = false;
    let _id = ui.push_id(id);
    // A body sized to what it holds is measured on its first frame (Dear
    // ImGui shows it from the second): on that frame the card draws no
    // band and no frame, so it is never an empty box. The body itself is
    // drawn as always, so it is measured.
    let unmeasured = fill.is_none() && open && first_frame(ui);
    theme::beneath(
        ui,
        || {
            if unmeasured {
                clip_out([x, y]);
            }
            pressed = band_parts(ui, &head, [x, y], w, band, pad, open, &mut toggled);
            if unmeasured {
                // SAFETY: pops the clip `clip_out` pushed, on the UI thread.
                unsafe { dear_imgui_rs::sys::igPopClipRect() };
            }
            ui.set_cursor_screen_pos([x, y + band]);
            if !open {
                ui.dummy([w, 0.0]);
                return;
            }
            let _pad = ui.push_style_var(StyleVar::WindowPadding(pad));
            let _bg = ui.push_style_color(StyleColor::ChildBg, [0.0; 4]);
            let mut flags = ChildFlags::ALWAYS_USE_WINDOW_PADDING;
            if fill.is_none() {
                flags |= ChildFlags::AUTO_RESIZE_Y;
            }
            let h = fill.map_or(0.0, |below| (room - band - below).floor().max(band));
            let mut window = dear_imgui_rs::WindowFlags::empty();
            if head.section.is_some() {
                // Off-screen rows still take part in outline jumps and
                // path tracking. Only the enclosing form scrolls.
                flags |= ChildFlags::ALWAYS_AUTO_RESIZE;
                window |= dear_imgui_rs::WindowFlags::NO_SCROLLBAR | dear_imgui_rs::WindowFlags::NO_SCROLL_WITH_MOUSE;
            }
            crate::theme::scroll_region(ui, "##card-body", [w, h], window, flags, "the card's body", body);
        },
        |_, max| {
            if unmeasured {
                return;
            }
            let p = theme::paint();
            if plain {
                p.add_line([x, y + band - 0.5], [x + w, y + band - 0.5], theme::RULE).build();
                return;
            }
            let bottom = max[1].max(y + band);
            let r = theme::CARD_R;
            p.add_line([x + r, bottom + 0.5], [x + w - r, bottom + 0.5], theme::faded(theme::SHADOW, 0.6)).build();
            p.add_rect([x, y], [x + w, bottom], theme::CARD).filled(true).rounding(r).build();
            if open {
                p.add_rect([x, y], [x + w, y + band], theme::CARD_HEAD).filled(true).rounding(r).build();
                p.add_rect([x, y + band - r], [x + w, y + band], theme::CARD_HEAD).filled(true).build();
                p.add_line([x + 1.0, y + band - 0.5], [x + w - 1.0, y + band - 0.5], theme::RULE).build();
            } else {
                p.add_rect([x, y], [x + w, bottom], theme::CARD_HEAD).filled(true).rounding(r).build();
            }
            p.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, bottom - 0.5], theme::LINE_STRONG).rounding(r).build();
        },
    );
    if toggled && let Some(o) = head.fold {
        *o = !*o;
    }
    pressed
}

/// The band's chevron, title, count and commands; the command pressed.
#[allow(clippy::too_many_arguments)]
fn band_parts(
    ui: &Ui,
    head: &CardHead<'_>,
    [x, y]: [f32; 2],
    w: f32,
    band: f32,
    pad: [f32; 2],
    open: bool,
    toggled: &mut bool,
) -> Option<usize> {
    const GAP: f32 = 8.0;
    const CHEVRON: f32 = 16.0;
    let acts_w = if head.section.is_some() { super::sheet::MENU } else { super::page_head::acts_width(ui, head.acts) };
    let acts_x = x + w - pad[0] - acts_w;
    let plain = head.section.is_some() && tag_look::active() != Look::Cards;
    let mut left = if plain { x } else { x + pad[0] };
    if head.fold.is_some() {
        // The band left of the commands is the fold's one hit area.
        ui.set_cursor_screen_pos([x, y]);
        let hit_w = (acts_x - GAP - x).max(1.0);
        if head.section.is_some() {
            // A tag type in the sidebar can have the same title as this
            // section. Name the fold for its role and keep the short title.
            let name = format!("{} section", head.title);
            let label = format!("{name}###card-fold");
            *toggled = theme::press_box(ui, &label, [hit_w, band]).0;
            super::record_shown(Kind::Toggle, &label, head.title);
            super::name_last_control(&name);
        } else {
            *toggled = ui.invisible_button("##card-fold", [hit_w, band]);
            record(Kind::Toggle, head.title);
        }
        if ui.is_item_hovered() && !plain {
            theme::paint()
                .add_rect([x + 1.0, y + 1.0], [x + hit_w, y + band - 1.0], theme::Surface::Card.hover())
                .rounding(theme::CARD_R)
                .filled(true)
                .build();
        }
        let dir = if open { theme::Chevron::Down } else { theme::Chevron::Right };
        let ink = if plain && ui.is_item_hovered() { theme::TEXT } else { theme::DIM };
        let size = if plain { 6.0 } else { 8.0 };
        theme::chevron_on(&theme::paint(), [left + CHEVRON * 0.5 - 2.0, y + band * 0.5], dir, size, ink);
        left += CHEVRON;
    }
    if let Some(section) = head.section {
        return section.draw(ui, head.title, left, acts_x, y, band).then_some(0);
    }
    let count = head.count.map(|n| n.to_string());
    let count_w = count.as_deref().map_or(0.0, |c| ui.calc_text_size(c)[0] + 6.0);
    let room = (acts_x - GAP - left - count_w).max(1.0);
    let line = ui.text_line_height();
    let top = y + ((band - line) * 0.5).round();
    let title_end = {
        let _bold = theme::push_bold(ui);
        let text = super::fit_text(ui, head.title, room);
        theme::paint().add_text([left, top], theme::TEXT, &text);
        left + ui.calc_text_size(&text)[0]
    };
    if let Some(c) = &count {
        theme::paint().add_text([title_end + 6.0, top], theme::FAINT, c);
    }
    let mut pressed = None;
    let mut at = acts_x.round();
    let control_y = y + ((band - theme::control_h()) * 0.5).round();
    for (i, act) in head.acts.iter().enumerate() {
        ui.set_cursor_screen_pos([at, control_y]);
        if act.draw(ui) {
            pressed = Some(i);
        }
        at += act.width(ui) + GAP;
    }
    pressed
}

thread_local! {
    /// The frame each card body was first drawn in, by its context and
    /// ImGui id: two windows (or two headless runs) never share one.
    static FIRST: RefCell<HashMap<(usize, u32), usize>> = RefCell::new(HashMap::new());
}

/// Whether this frame is the first the card whose id is on the stack is
/// drawn in: its body, sized to fit, has not been measured yet.
fn first_frame(ui: &Ui) -> bool {
    // SAFETY: reads the current context's address on the UI thread.
    let context = unsafe { dear_imgui_rs::sys::igGetCurrentContext() } as usize;
    let key = (context, ui.get_id("##card-body").raw());
    let frame = ui.frame_count();
    FIRST.with(|f| *f.borrow_mut().entry(key).or_insert(frame) == frame)
}

/// Clip what is drawn until the matching pop (the card's band) to nothing.
fn clip_out(at: [f32; 2]) {
    let p = dear_imgui_rs::sys::ImVec2_c { x: at[0], y: at[1] };
    // SAFETY: pushes a clip rectangle on the current window, on the UI
    // thread; `draw` pops it.
    unsafe { dear_imgui_rs::sys::igPushClipRect(p, p, true) };
}
