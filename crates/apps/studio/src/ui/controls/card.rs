//! The card (docs/apps/studio/design-standards.md, "Cards") groups
//! controls under a section band with a title, optional fold, count and
//! commands. The body sits on the pane's own face.

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{ChildFlags, Key, StyleColor, StyleVar, Ui};

use super::drawer::Act;
use super::{Kind, record};
use crate::theme;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, mid, text, touch, wash};

/// A card's head: its title, and what else the band holds.
pub struct CardHead<'a> {
    pub title: &'a str,
    /// A faint count after the title (the rows the body lists).
    pub count: Option<usize>,
    /// Whether the body shows: with one, the band's chevron and a click on
    /// the band fold and unfold it.
    pub fold: Option<&'a mut bool>,
    /// Ghost commands at the band's right edge.
    pub acts: &'a [Act<'a>],
}

impl<'a> CardHead<'a> {
    pub fn new(title: &'a str) -> Self {
        CardHead {
            title,
            count: None,
            fold: None,
            acts: &[],
        }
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
    let height = match theme::current_density() {
        theme::Density::Comfortable | theme::Density::Form => theme::CARD_HEAD_H,
        theme::Density::Compact => theme::CARD_HEAD_H_COMPACT,
    };
    (height, theme::CARD_PAD)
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
pub fn card_filling_above(
    ui: &Ui,
    id: &str,
    head: CardHead<'_>,
    below: f32,
    body: impl FnOnce(),
) -> Option<usize> {
    draw(ui, id, head, Some(below.max(0.0)), body)
}

/// `fill`: the card takes the pane's height left but this much under it;
/// `None` sizes it to its body.
fn draw(
    ui: &Ui,
    id: &str,
    head: CardHead<'_>,
    fill: Option<f32>,
    body: impl FnOnce(),
) -> Option<usize> {
    theme::section_gap(ui);
    let (band, pad) = card_metrics();
    let [x, y] = ui.cursor_screen_pos();
    let [w, room] = ui.content_region_avail();
    let open = head.fold.as_deref().is_none_or(|o| *o);
    let _id = ui.push_id(id);
    // A body sized to what it holds is measured on its first frame (Dear
    // ImGui shows it from the second): on that frame the card draws no
    // band and no frame, so it is never an empty box. The body itself is
    // drawn as always, so it is measured.
    let unmeasured = fill.is_none() && open && first_frame(ui);
    let (pressed, next_open) = ui.group(|| {
        if unmeasured {
            clip_out([x, y]);
        }
        let result = band_parts(ui, &head, [x, y], w, band, open);
        if unmeasured {
            // SAFETY: pops the clip `clip_out` pushed, on the UI thread.
            unsafe { dear_imgui_rs::sys::igPopClipRect() };
        }
        ui.set_cursor_screen_pos([x, y + band]);
        if !open {
            ui.dummy([w, 0.0]);
            return result;
        }
        let _pad = ui.push_style_var(StyleVar::WindowPadding(pad));
        let _bg = ui.push_style_color(StyleColor::ChildBg, [0.0; 4]);
        let mut flags = ChildFlags::ALWAYS_USE_WINDOW_PADDING;
        if fill.is_none() {
            flags |= ChildFlags::AUTO_RESIZE_Y;
        }
        let h = fill.map_or(0.0, |below| (room - band - below).floor().max(1.0));
        let window = dear_imgui_rs::WindowFlags::empty();
        theme::scroll_region(
            ui,
            "##card-body",
            [w, h],
            window,
            flags,
            "the card's body",
            body,
        );
        result
    });
    if let Some(o) = head.fold {
        *o = next_open;
    }
    pressed
}

/// The section band, its next fold state and the command pressed.
fn band_parts(
    ui: &Ui,
    head: &CardHead<'_>,
    [x, y]: [f32; 2],
    w: f32,
    band: f32,
    open: bool,
) -> (Option<usize>, bool) {
    let dl = theme::paint();
    let right = x + w;
    let bottom = y + band;
    wash(&dl, [x, y], [right, bottom], t::BAND);
    let acts_w = super::page_head::acts_width(ui, head.acts);
    let acts_x = (right - space::ICON - acts_w).max(x);
    let mut left = x + space::ICON;
    let mut next_open = open;
    let on = head.fold.is_some().then(|| {
        let tip = Tip::new(head.title, "Folds and opens the section").key(Bound::Focused("Space"));
        let hit_end = if head.acts.is_empty() { right } else { acts_x };
        let on = touch(ui, "##card-fold", [(hit_end - x).max(1.0), band], &tip);
        record(Kind::Toggle, head.title);
        fill(
            &dl,
            on.min,
            on.max,
            on.ease(
                theme::FLAT_BUTTON,
                theme::faded(t::BUTTON_HOVER, 0.5),
                t::BUTTON_PRESS,
            ),
        );
        let arrow = if open { Icon::Opened } else { Icon::Closed };
        icon::draw(ui, arrow, [left, mid(y, band, size::ICON)]);
        left += size::ICON + space::ICON;
        if on.clicked {
            next_open = !open;
        } else if on.key(ui, Key::LeftArrow) {
            next_open = false;
        } else if on.key(ui, Key::RightArrow) {
            next_open = true;
        }
        on
    });
    fill(&dl, [x, y], [right, y + 1.0], t::BAND_EDGE);
    let count = head.count.map(|n| n.to_string());
    let count_w = count
        .as_deref()
        .map_or(0.0, |c| ui.calc_text_size(c)[0] + space::ICON);
    let text_end = acts_x
        - if head.acts.is_empty() {
            0.0
        } else {
            space::ICON
        };
    let title_w = {
        let _bold = theme::push_bold(ui);
        text(
            ui,
            &dl,
            left,
            y,
            band,
            text_end - left - count_w,
            t::TEXT,
            head.title,
        )
    };
    if let Some(c) = &count {
        let at = left + title_w + space::ICON;
        text(ui, &dl, at, y, band, text_end - at, t::DIM, c);
    }
    if let Some(on) = on {
        on.ring(ui, &dl, false);
    }
    let mut pressed = None;
    let mut at = acts_x.round();
    let control_y = mid(y, band, theme::control_h());
    for (i, act) in head.acts.iter().enumerate() {
        ui.set_cursor_screen_pos([at, control_y]);
        if act.draw(ui) {
            pressed = Some(i);
        }
        at += act.width(ui) + theme::GAP;
    }
    (pressed, next_open)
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
