//! Panes: the title with its grip and buttons, the frame of its content,
//! the splitter between two, and where a pane that is carried would go.

pub(crate) mod section_card;
pub(crate) mod value_row;
pub(crate) mod window;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use super::button::Tool;
use super::drag::{self, Cargo, Carried};
use super::icon::Icon;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, exact, fill, label, mid, text, tight, touch};
use crate::theme;

/// What was done to a pane's title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneHit {
    /// Pressed: it takes the keyboard.
    Focus,
    /// Double-clicked: it fills the window, or goes back.
    Fill,
    /// Its arrow: the pane's own menu.
    Menu,
    Pin,
    Close,
}

/// What a title's pin does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pin {
    /// There is none.
    None,
    /// Slides the pane away to the window's edge.
    Hide,
    /// Keeps open a pane that slid out.
    Keep,
    /// Docks a window at the page's side.
    Dock,
    /// Lifts a docked one off the page.
    Float,
    /// There is none: the title is of half a split view, and its cross leaves
    /// the other half alone.
    Half,
}

impl Pin {
    const fn tool(self) -> (Icon, &'static str, &'static str, &'static str) {
        match self {
            Pin::Hide => (Icon::Pin, "Hide", "Put it away", "Slides the pane to the window's edge"),
            Pin::Keep => (Icon::PinSideways, "Pin", "Keep it open", "Docks the pane at this edge"),
            Pin::Dock => (Icon::Pin, "Pin", "Pin", "Docks it at the side. It follows the field you pick"),
            Pin::Float => (Icon::Pin, "Unpin", "Unpin", "Lifts it off the side, to stand beside its field"),
            Pin::None | Pin::Half => (Icon::Pin, "Pin", "Pin", ""),
        }
    }
}

/// A pane's title bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Title<'a> {
    pub id: &'a str,
    pub words: &'a str,
    /// It has the keyboard: the bar is blue.
    pub focused: bool,
    pub pin: Pin,
    /// It has a menu of its own.
    pub menu: bool,
    pub closes: bool,
    /// It can be dragged to another place.
    pub moves: bool,
    /// A double click fills the window with it, and puts it back.
    pub fills: bool,
    /// The keys that go to it (Option and its number).
    pub key: Bound,
}

const TITLE_TOOL: f32 = 20.0;
const TITLE_RIGHT: f32 = 2.0;
const GRIP_GAP: f32 = 6.0;
const GRIP_HEIGHT: f32 = 5.0;

impl Title<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<PaneHit> {
        let closes = match self.pin {
            Pin::Hide | Pin::Keep => "Closes the pane. Window brings it back",
            Pin::Dock | Pin::Float => "Closes it. What is picked stays",
            Pin::None => "Closes it",
            Pin::Half => "Shows the other document alone. Both stay open",
        };
        let [x, y] = ui.cursor_screen_pos();
        let b = [x + width, y + size::PANE_TITLE];
        let dl = theme::paint();
        crate::paint_probe::structure("band", self.words, [x, y, b[0], b[1]], &[]);
        {
            let _paint = crate::paint_probe::role("band");
            fill(&dl, [x, y], b, if self.focused { t::ACCENT } else { t::WINDOW });
        }
        let (icon, id, name, does) = self.pin.tool();
        let all = [
            (self.menu, Icon::Down, "Pane menu", "Pane menu", "What the pane can do, and where it can go", PaneHit::Menu),
            (!matches!(self.pin, Pin::None | Pin::Half), icon, id, name, does, PaneHit::Pin),
            (self.closes, Icon::Close, "Close", "Close", closes, PaneHit::Close),
        ];
        let tools = all.iter().filter(|(has, ..)| *has).count() as f32 * TITLE_TOOL + TITLE_RIGHT;
        let does = match (self.fills, self.moves) {
            (true, true) => "Goes to the pane. Double click fills the window, dragging docks it elsewhere",
            (true, false) => "Goes to the pane. Double click fills the window",
            (false, true) => "Goes to the pane. Dragging docks it elsewhere",
            (false, false) => "Goes to the pane",
        };
        let tip = Tip::new(self.words, does).key(self.key);
        // One that stays where it is only names its pane.
        let tip = if self.moves || self.fills { tip } else { tip.only_says() };
        let on = tight(ui, || touch(ui, &label(self.words, self.id), [(width - tools).max(1.0), size::PANE_TITLE], &tip));
        let ink = if self.focused { t::ON_SELECTED } else { t::LABEL };
        let text_x = x + space::edge();
        let end = {
            let _paint = crate::paint_probe::role("band");
            text_x + text(ui, &dl, text_x, y, size::PANE_TITLE, width - tools - space::edge(), ink, self.words)
        };
        let dots = if self.focused { t::GRIP_FOCUSED } else { t::GRIP };
        let top = y + (size::PANE_TITLE - GRIP_HEIGHT) * 0.5;
        grip(&dl, [end + GRIP_GAP, top], [b[0] - tools - GRIP_GAP, top + GRIP_HEIGHT], dots);
        on.ring(ui, &dl, self.focused);
        let mut hit = on.clicked.then_some(PaneHit::Focus);
        if self.fills && on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            hit = Some(PaneHit::Fill);
        }
        if self.moves {
            drag::carry(ui, &on, || Carried {
                what: Cargo::Entry { of: "dock".into(), key: self.id.to_owned() },
                name: self.words.to_owned(),
                icon: Icon::Device,
                picture: None,
                count: 1,
            });
        }
        let mut left = b[0] - tools;
        for (_, icon, id, name, does, answer) in all.into_iter().filter(|(has, ..)| *has) {
            ui.set_cursor_screen_pos([left, mid(y, size::PANE_TITLE, TITLE_TOOL)]);
            if Tool::new(&format!("{}-{id}", self.id), icon, name, does).side(TITLE_TOOL).over_accent(self.focused).show(ui) {
                hit = Some(answer);
            }
            left += TITLE_TOOL;
        }
        end_at(ui, [x, b[1]]);
        hit
    }
}

/// The 4-point tile of a dotted grip, clipped at the edge of the rail.
pub(super) fn grip(dl: &theme::Paint, a: [f32; 2], b: [f32; 2], ink: [f32; 4]) {
    if b[0] <= a[0] || b[1] <= a[1] {
        return;
    }
    const PITCH: f32 = 4.0;
    const RADIUS: f32 = 1.0;
    let _clip = dl.clip(a, b);
    let mut y = a[1] + PITCH * 0.5;
    while y - RADIUS < b[1] {
        let mut x = a[0] + PITCH * 0.5;
        while x - RADIUS < b[0] {
            dl.add_circle([x, y], RADIUS, theme::ink(ink)).filled(true).build();
            x += PITCH;
        }
        y += PITCH;
    }
}

/// The ground of a pane's content, `size` big from the cursor, which stays
/// where it is: the content draws over it.
pub(crate) fn ground(ui: &Ui, size: [f32; 2], document: bool) {
    let [x, y] = ui.cursor_screen_pos();
    let b = [x + size[0], y + size[1]];
    let dl = theme::paint();
    fill(&dl, [x, y], b, if document { t::DOCUMENT } else { t::PANE });
}

/// `body` with the pane's inset round it, in the `width` it is given.
pub(crate) fn inset(ui: &Ui, width: f32, body: impl FnOnce(f32)) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::edge(), y + space::edge()]);
    ui.group(|| body((width - 2.0 * space::edge()).max(1.0)));
    end_at(ui, [x, ui.item_rect_max()[1] + space::edge()]);
}

/// How near a usual size a splitter catches, and what an arrow moves it.
const CATCH: f32 = 6.0;
const STEP: f32 = 8.0;

fn caught(v: f32, usual: &[f32]) -> f32 {
    usual.iter().copied().find(|u| (u - v).abs() <= CATCH).unwrap_or(v)
}

/// The gap between two panes, `length` long: dragging it sizes the pane
/// before it (or after it, with `after`), catching at its `usual` sizes; a
/// double click goes back to the first, and the arrows move it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Splitter<'a> {
    pub id: &'a str,
    /// It stands up, between panes side by side.
    pub upright: bool,
    pub length: f32,
    pub after: bool,
    pub usual: &'a [f32],
    pub ends: [f32; 2],
}

thread_local! {
    /// The splitter being dragged, and its size as the drag began.
    static DRAGGED: std::cell::Cell<Option<(u32, f32)>> = const { std::cell::Cell::new(None) };
}

impl Splitter<'_> {
    pub(crate) fn show(&self, ui: &Ui, value: &mut f32) -> bool {
        self.show_with_lock(ui, value, false)
    }

    pub(crate) fn show_with_lock(&self, ui: &Ui, value: &mut f32, locked: bool) -> bool {
        let axis = usize::from(!self.upright);
        if self.length <= 0.0 {
            return false;
        }
        let mut area = [self.length; 2];
        area[axis] = size::PANE_GAP;
        let tip = Tip::new("Resize", "Drag or use the arrow keys to size the pane. Double click or Return gives it its usual size");
        let _off = super::touch::disabled::off_if(ui, locked, "The layout is locked: unlock it in View, Layout first");
        let on = tight(ui, || exact(touch(ui, &format!("##{}", self.id), area, &tip)));
        let was = *value;
        let sign = if self.after { -1.0 } else { 1.0 };
        let mut reset = false;
        if !locked && (on.hovered || on.held) {
            ui.set_mouse_cursor(Some(if self.upright { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS }));
        }
        if !locked && super::touch::posed().is_none() {
            if on.pressed {
                DRAGGED.set(Some((on.id, was)));
            }
            let released = ui.is_mouse_released(MouseButton::Left);
            if (on.held || released) && let Some((_, from)) = DRAGGED.get().filter(|(id, _)| *id == on.id) {
                let by = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[axis];
                if released {
                    DRAGGED.set(None);
                }
                *value = if ui.is_key_pressed(Key::Escape) {
                    DRAGGED.set(None);
                    from
                } else {
                    caught(from + by * sign, self.usual)
                };
            }
            if ((on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.return_pressed(ui))
                && let Some(usual) = self.usual.first()
            {
                DRAGGED.set(None);
                *value = *usual;
                reset = true;
            }
            let (more, less) = if self.upright { (Key::RightArrow, Key::LeftArrow) } else { (Key::DownArrow, Key::UpArrow) };
            let step = f32::from(i8::from(on.key(ui, more)) - i8::from(on.key(ui, less)));
            if step != 0.0 {
                super::focus::stay(ui);
                *value += step * STEP * sign;
            }
            if reset || *value != was {
                *value = value.clamp(self.ends[0], self.ends[1].max(self.ends[0]));
            }
        }
        let dl = theme::paint();
        let mut rail = on.min;
        rail[axis] += (size::PANE_GAP - 1.0) * 0.5;
        let mut end = on.max;
        end[axis] = rail[axis] + 1.0;
        fill(&dl, rail, end, on.ease(t::LINE, t::ACCENT, t::ACCENT_PRESS));
        on.ring(ui, &dl, false);
        reset || *value != was
    }
}

/// The dock divider, in the gap between two panes. It only paints a rule
/// while it is under the pointer or held.
pub(crate) fn dock_divider(ui: &Ui, area: [f32; 2], locked: bool) -> super::touch::Touch {
    let _off = crate::ui::kit::touch::disabled::off_if(ui, locked, "The panel is locked: unlock it to move this divider");
    let tip = Tip::new("Divider", "Drag to resize, double-click to follow the window");
    let on = super::touch::aside(ui, || exact(touch(ui, "##divider", area, &tip)));
    if on.hovered || on.held {
        if !locked {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        let x = mid(on.min[0], area[0], 2.0);
        fill(&theme::paint(), [x, on.min[1]], [x + 2.0, on.min[1] + area[1]], t::DIM);
    }
    on
}

/// A side of a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Foot,
    /// As a tab with what is there.
    Middle,
}

/// The side of `size` that `at` (from its top left) is nearest, or its
/// middle.
fn side_of(at: [f32; 2], size: [f32; 2]) -> Side {
    let [x, y] = [at[0] / size[0].max(1.0), at[1] / size[1].max(1.0)];
    let near = [(x, Side::Left), (1.0 - x, Side::Right), (y, Side::Top), (1.0 - y, Side::Foot)];
    let (d, side) = near.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((1.0, Side::Middle));
    if d > 0.25 { Side::Middle } else { side }
}

/// While a pane or a tab is carried over `a`..`b`, show where it would go,
/// of the sides that are `takes`n: the nearest one, else the middle. Where
/// it was let go, and its id.
pub(crate) fn dock_guide(ui: &Ui, a: [f32; 2], b: [f32; 2], of: &str, takes: impl Fn(Side) -> bool) -> Option<(Side, String)> {
    guide(ui, a, b, of, |side, _| {
        takes(side).then(|| {
            Ok(match side {
                Side::Left => "Dock at the left",
                Side::Right => "Dock at the right",
                Side::Top => "Dock at the top",
                Side::Foot => "Dock at the bottom",
                Side::Middle => "Add as a tab here",
            }
            .to_owned())
        })
    })
}

/// The same for anything carried by its key: `takes` says what a drop at a
/// side does or why it can't, and `None` leaves the side out.
pub(crate) fn guide(ui: &Ui, a: [f32; 2], b: [f32; 2], of: &str, takes: impl Fn(Side, &str) -> Option<Result<String, String>>) -> Option<(Side, String)> {
    let mouse = ui.io().mouse_pos();
    let area = [b[0] - a[0], b[1] - a[1]];
    let near = side_of([mouse[0] - a[0], mouse[1] - a[1]], area);
    let mut lands = None;
    let dropped = drag::land(ui, a, b, |c| match &c.what {
        Cargo::Entry { of: from, key } if from == of => {
            let (side, said) = [near, Side::Middle].into_iter().find_map(|side| Some((side, takes(side, key)?)))?;
            lands = said.is_ok().then_some(side);
            Some(said)
        }
        _ => None,
    });
    let side = lands?;
    if ui.is_mouse_hovering_rect(a, b) {
        let (mut p, mut q) = (a, b);
        match side {
            Side::Left => q[0] = a[0] + area[0] * 0.5,
            Side::Right => p[0] = a[0] + area[0] * 0.5,
            Side::Top => q[1] = a[1] + area[1] * 0.5,
            Side::Foot => p[1] = a[1] + area[1] * 0.5,
            Side::Middle => {}
        }
        fill(&theme::paint(), p, q, theme::faded(t::ACCENT, 0.35));
    }
    match dropped?.what {
        Cargo::Entry { key, .. } => Some((side, key)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_splitter_catches_at_a_usual_size() {
        assert_eq!(caught(281.0, &[284.0, 400.0]), 284.0);
        assert_eq!(caught(300.0, &[284.0, 400.0]), 300.0);
    }

    #[test]
    fn a_pane_goes_to_the_side_it_is_near() {
        let size = [400.0, 200.0];
        assert_eq!(side_of([10.0, 100.0], size), Side::Left);
        assert_eq!(side_of([395.0, 100.0], size), Side::Right);
        assert_eq!(side_of([200.0, 5.0], size), Side::Top);
        assert_eq!(side_of([200.0, 195.0], size), Side::Foot);
        assert_eq!(side_of([200.0, 100.0], size), Side::Middle);
    }
}
