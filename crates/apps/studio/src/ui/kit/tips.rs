//! Every part's tooltip: its name in semibold, what it does in one plain
//! sentence, then its shortcut, its limits, or why it is off
//! (docs/apps/studio/component-kit.md, "Tooltips"). A part offers its tip
//! as it draws, and the one under the pointer is drawn after the frame's
//! last window ([`draw`]), so an off part's tip is not greyed.

use std::cell::RefCell;

use dear_imgui_rs::{ItemHoveredFlags, MouseButton, TextureId, Ui, sys};

use super::tokens as t;
use crate::app::shortcuts::{self, Command};
use crate::theme;

/// The keys that do what a part does, from the shortcut table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Bound {
    #[default]
    None,
    /// A row the shell runs.
    Shell(Command),
    /// A row a panel runs itself, by its label in the table.
    Panel(&'static str),
    /// Keys the page answers itself, as they are written.
    Own(&'static str),
    /// Keys the part answers while it has the ring (`Return`, `Space`):
    /// Option shows them on that part alone.
    Focused(&'static str),
}

impl Bound {
    /// The keys as the Mac writes them; empty for none.
    pub(crate) fn chord(self) -> String {
        theme::key_glyphs(&match self {
            Bound::None => String::new(),
            Bound::Shell(command) => shortcuts::text(command),
            Bound::Panel(label) => shortcuts::panel_text(label),
            Bound::Own(keys) | Bound::Focused(keys) => keys.to_owned(),
        })
    }
}

/// What a part says of itself. A part with no name fails
/// `every_part_has_a_name`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tip<'a> {
    pub name: &'a str,
    /// What it does, in one plain sentence.
    pub does: &'a str,
    /// Its limits and unit, its bit, its full path.
    pub note: &'a str,
    pub key: Bound,
    /// A tag reference's picture.
    pub picture: Option<TextureId>,
    /// It shows beside the window the part is in, level with the part, so
    /// that what is round the part stays in view.
    pub beside: bool,
}

impl<'a> Tip<'a> {
    pub(crate) fn new(name: &'a str, does: &'a str) -> Self {
        Self { name, does, ..Self::default() }
    }

    pub(crate) fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    pub(crate) fn beside(mut self) -> Self {
        self.beside = true;
        self
    }

    pub(crate) fn picture(mut self, picture: Option<TextureId>) -> Self {
        self.picture = picture;
        self
    }
}

/// The tip under the pointer this frame.
struct Asked {
    id: u32,
    name: String,
    does: String,
    foot: String,
    picture: Option<TextureId>,
    /// The sides of the window the part is in, and the part's top.
    beside: Option<([f32; 2], f32)>,
}

#[derive(Default)]
struct Tips {
    asked: Option<Asked>,
    /// The part pointed at, and since when.
    over: Option<(u32, f64)>,
    /// When a tip was last on screen.
    shown: Option<f64>,
    /// Labels of the parts drawn with no name this frame.
    nameless: Vec<String>,
}

thread_local! {
    static TIPS: RefCell<Tips> = RefCell::default();
}

/// The last item's tip, and its shortcut label while Option is held.
pub(super) fn offer(ui: &Ui, tip: &Tip<'_>, min: [f32; 2], max: [f32; 2]) {
    if theme::off_now().is_some() {
        theme::off_told();
    }
    if tip.name.is_empty() {
        TIPS.with(|s| s.borrow_mut().nameless.push(format!("{min:?}")));
    }
    // SAFETY: reads the last item's state on the UI thread's context.
    let (id, visible) = unsafe { (sys::igGetItemID(), sys::igIsItemVisible()) };
    #[cfg(test)]
    super::touch::roll::call(id, tip.name);
    if visible {
        super::colour::dropper::passes(tip.name, min, max);
    }
    if visible && super::keys::labels() {
        // SAFETY: as above.
        let ring = || unsafe { sys::igIsItemFocused() };
        match tip.key {
            Bound::None => {}
            Bound::Focused(_) if !ring() => {}
            Bound::Focused(_) => super::keys::label(tip.key.chord(), min, max, false),
            _ => super::keys::label(tip.key.chord(), min, max, true),
        }
    }
    if theme::posed().is_some() || !ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        return;
    }
    let why = theme::off_now().unwrap_or_default();
    let foot = [tip.note, &tip.key.chord(), &why].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
    let beside = tip.beside.then(|| {
        // SAFETY: reads the window being drawn on the UI thread's context.
        let (x, w) = unsafe {
            let window = sys::igGetCurrentWindow();
            let root = if (*window).RootWindow.is_null() { window } else { (*window).RootWindow };
            ((*root).Pos.x, (*root).Size.x)
        };
        ([x, x + w], min[1])
    });
    let asked = Asked { id, name: tip.name.into(), does: tip.does.into(), foot, picture: tip.picture, beside };
    TIPS.with(|s| s.borrow_mut().asked = Some(asked));
}

/// The tip of the item just drawn by something that is not a part of the
/// kit: an edge that is dragged, a picture.
pub(crate) fn last(ui: &Ui, tip: &Tip<'_>) {
    offer(ui, tip, ui.item_rect_min(), ui.item_rect_max());
}

/// A page shows a card of its own for what is under the pointer: no tip
/// this frame.
pub(crate) fn withdraw() {
    TIPS.with(|s| s.borrow_mut().asked = None);
}

/// The names missing since the last call: what the kit's test reads.
#[cfg(test)]
pub(crate) fn nameless() -> Vec<String> {
    TIPS.with(|s| std::mem::take(&mut s.borrow_mut().nameless))
}

/// How long the pointer rests before the tip shows, at `now`: not at all
/// when one was up a moment ago.
fn due(since: f64, shown: Option<f64>, now: f64) -> bool {
    shown.is_some_and(|at| now - at < theme::TOOLTIP_SWAP) || now - since >= f64::from(theme::TOOLTIP_DELAY)
}

/// Show the tip under the pointer, once it has rested. Called after the
/// frame's last window.
pub(super) fn draw(ui: &Ui) {
    let now = ui.time();
    let asked = TIPS.with(|s| {
        let mut s = s.borrow_mut();
        s.nameless.truncate(64);
        let asked = s.asked.take();
        let Some(tip) = asked.filter(|_| !ui.is_mouse_down(MouseButton::Left)) else {
            s.over = None;
            return None;
        };
        let since = s.over.filter(|(id, _)| *id == tip.id).map_or(now, |(_, at)| at);
        s.over = Some((tip.id, since));
        // The frames the pointer's last move draws outlast the wait: a tip
        // that waits asks for none of its own.
        if !due(since, s.shown, now) {
            return None;
        }
        s.shown = Some(now);
        Some(tip)
    });
    let Some(tip) = asked else { return };
    let style = theme::popup_style(ui);
    let mut wide = WIDTH;
    if let Some(([left, right], y)) = tip.beside {
        const GAP: f32 = 4.0;
        const NARROW: f32 = 228.0;
        wide = NARROW - 2.0 * theme::POPUP_PADDING[0];
        let (x, pivot) = if left >= NARROW + GAP { (left - GAP, 1.0) } else { (right + GAP, 0.0) };
        // SAFETY: sets the next window's place on the UI thread's context.
        unsafe { sys::igSetNextWindowPos(sys::ImVec2_c { x, y }, sys::ImGuiCond_Always, sys::ImVec2_c { x: pivot, y: 0.0 }) };
    }
    ui.tooltip(|| face(ui, &tip.name, &tip.does, &tip.foot, tip.picture, wide));
    drop(style);
}

/// How wide a tip's lines run.
const WIDTH: f32 = 288.0;

/// A tip's lines, `width` across from the cursor.
fn face(ui: &Ui, name: &str, does: &str, foot: &str, picture: Option<TextureId>, width: f32) {
    const PICTURE: [f32; 2] = [288.0, 170.0];
    if let Some(picture) = picture {
        let [x, y] = ui.cursor_screen_pos();
        ui.get_window_draw_list().add_image(picture, [x, y], [x + PICTURE[0], y + PICTURE[1]], [0.0; 2], [1.0; 2], [1.0; 4]);
        ui.dummy(PICTURE);
    }
    let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 2.0]));
    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    {
        let _bold = theme::push_bold(ui);
        ui.text_colored(t::TEXT, name);
    }
    for (words, ink) in [(does, t::LABEL), (foot, t::DIM)] {
        if !words.is_empty() {
            ui.text_colored(ink, words);
        }
    }
}

/// A tip drawn in place, for the kit's page.
pub(crate) fn specimen(ui: &Ui, tip: &Tip<'_>, why: &str) {
    let foot = [tip.note, &tip.key.chord(), why].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
    super::menu::popup_face(ui, || face(ui, tip.name, tip.does, &foot, tip.picture, WIDTH));
}

#[cfg(test)]
mod tests {
    use super::due;

    #[test]
    fn a_tip_waits_and_the_next_does_not() {
        assert!(!due(10.0, None, 10.2));
        assert!(due(10.0, None, 10.5));
        assert!(due(10.0, Some(9.9), 10.0), "one was up a moment ago");
        assert!(!due(10.0, Some(9.0), 10.1));
    }
}
