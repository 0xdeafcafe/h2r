//! What is pressed: a button, a tool (an icon alone), a split button, a
//! checkbox, a radio and a switch. Each answers Enter and Space while the
//! keyboard is on it.

use dear_imgui_rs::Ui;

use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, label, line, text, touch};
use crate::theme;

/// What a [`Button`] is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone {
    #[default]
    Plain,
    /// The one thing a dialog or a pane is there to do.
    Primary,
    /// It destroys work.
    Danger,
    /// A word that is pressed: a link.
    Link,
}

/// A button with a word, an icon before it if it has one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Button<'a> {
    id: &'a str,
    words: &'a str,
    icon: Option<Icon>,
    tone: Tone,
    width: Option<f32>,
    tip: &'a str,
    key: &'a str,
    off: Option<&'a str>,
}

impl<'a> Button<'a> {
    pub(crate) fn new(id: &'a str, words: &'a str) -> Self {
        Self { id, words, ..Self::default() }
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Its tooltip, and the chord of its command (`shortcuts::text`).
    pub(crate) fn tip(mut self, tip: &'a str, key: &'a str) -> Self {
        (self.tip, self.key) = (tip, key);
        self
    }

    /// Why it cannot be pressed now.
    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    fn content(&self, ui: &Ui) -> f32 {
        ui.calc_text_size(self.words)[0] + self.icon.map_or(0.0, |_| size::ICON + space::ICON)
    }

    pub(crate) fn natural(&self, ui: &Ui) -> f32 {
        let pad = if self.tone == Tone::Link { 0.0 } else { 2.0 * space::WORD };
        (self.content(ui) + pad).ceil()
    }

    /// Draw it at the cursor. Whether it was pressed.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        let w = self.width.unwrap_or_else(|| self.natural(ui));
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &label(self.words, self.id), [w, size::BUTTON]);
        let dl = theme::paint();
        let ink = match self.tone {
            Tone::Plain => {
                fill(&dl, on.min, on.max, on.ease(t::BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS));
                line(&dl, on.min, on.max, t::BUTTON_LINE);
                t::TEXT
            }
            Tone::Primary => {
                fill(&dl, on.min, on.max, on.ease(t::ACCENT, t::ACCENT_HOVER, t::ACCENT_PRESS));
                t::ON_SELECTED
            }
            Tone::Danger => {
                fill(&dl, on.min, on.max, on.ease(theme::DANGER_FILL, theme::DANGER_FILL_HOVER, theme::DANGER_FILL_PRESS));
                t::ON_SELECTED
            }
            Tone::Link => on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS),
        };
        let mut x = on.min[0] + ((w - self.content(ui)) * 0.5).max(0.0).round();
        if let Some(icon) = self.icon {
            icon::draw(ui, icon, [x, on.min[1] + 2.0]);
            x += size::ICON + space::ICON;
        }
        text(ui, &dl, x, on.min[1], size::BUTTON, on.max[0] - x, ink, self.words);
        if self.tone == Tone::Link && on.hovered {
            let foot = on.max[1] - 3.0;
            dl.add_line([x, foot], [on.max[0], foot], theme::ink(ink)).build();
        }
        on.ring(&dl, matches!(self.tone, Tone::Primary | Tone::Danger));
        super::menu::tip(ui, self.tip, self.key);
        on.clicked
    }
}

/// An icon that is pressed: a toolbar's button, a tool of the strip.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tool<'a> {
    id: &'a str,
    icon: Icon,
    tip: &'a str,
    key: &'a str,
    on: bool,
    more: bool,
    side: f32,
    accent: bool,
    off: Option<&'a str>,
}

impl<'a> Tool<'a> {
    /// `tip` names it: an icon alone always says what it is.
    pub(crate) fn new(id: &'a str, icon: Icon, tip: &'a str) -> Self {
        Self { id, icon, tip, key: "", on: false, more: false, side: size::TOOL, accent: false, off: None }
    }

    /// The chord of its command.
    pub(crate) fn key(mut self, key: &'a str) -> Self {
        self.key = key;
        self
    }

    /// The tool in hand, or a switch that is on.
    pub(crate) fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// Holding or right-clicking it opens more of its kind: a corner mark.
    pub(crate) fn more(mut self) -> Self {
        self.more = true;
        self
    }

    /// Its square, when not [`size::TOOL`] (a tab's pin and cross).
    pub(crate) fn side(mut self, side: f32) -> Self {
        self.side = side;
        self
    }

    /// It sits on the accent (a focused title, the tab in front).
    pub(crate) fn over_accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    pub(crate) fn show(&self, ui: &Ui) -> bool {
        self.touched(ui).clicked
    }

    /// Draw it, and answer everything done to it.
    pub(crate) fn touched(&self, ui: &Ui) -> Touch {
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &format!("##{}", self.id), [self.side, self.side]);
        let dl = theme::paint();
        let face = if self.on {
            on.ease(t::ACCENT, t::ACCENT_HOVER, t::ACCENT_PRESS)
        } else {
            let hot = if self.accent { t::ON_ACCENT_HOVER } else { theme::Surface::Chrome.hover() };
            on.ease(theme::FLAT_BUTTON, hot, if self.accent { t::ACCENT_PRESS } else { t::ACCENT })
        };
        fill(&dl, on.min, on.max, face);
        let side = size::ICON.min(self.side - 2.0);
        let inset = ((self.side - side) * 0.5).round();
        icon::draw_at(ui, self.icon, [on.min[0] + inset, on.min[1] + inset], side, 1.0);
        if self.more {
            let [x, y] = [on.max[0] - 1.0, on.max[1] - 1.0];
            for n in 0..4 {
                let n = n as f32;
                fill(&dl, [x - 4.0 + n, y - n - 1.0], [x, y - n], t::DIM);
            }
        }
        on.ring(&dl, self.on || self.accent);
        super::menu::tip(ui, self.tip, self.key);
        on
    }
}

/// What was pressed of a [`split`] button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Split {
    Main,
    Menu,
}

/// A command with a menu of its kind at its right: Play here.
pub(crate) fn split(ui: &Ui, id: &str, icon: Icon, words: &str, tip: &str, key: &str, off: Option<&str>) -> Option<Split> {
    let w = size::ICON + space::ICON + ui.calc_text_size(words)[0] + 2.0 * space::FIELD;
    let _off = theme::off(ui, off);
    let main = touch(ui, &label(words, id), [w.ceil(), size::TOOL]);
    let dl = theme::paint();
    let hot = theme::Surface::Chrome.hover();
    fill(&dl, main.min, main.max, main.ease(theme::FLAT_BUTTON, hot, t::ACCENT));
    icon::draw(ui, icon, [main.min[0] + space::FIELD, main.min[1] + 3.0]);
    let x = main.min[0] + space::FIELD + size::ICON + space::ICON;
    text(ui, &dl, x, main.min[1], size::TOOL, main.max[0] - x, t::TEXT, words);
    main.ring(&dl, false);
    super::menu::tip(ui, tip, key);
    ui.same_line_with_spacing(0.0, 0.0);
    let more = touch(ui, &format!("##{id}-more"), [14.0, size::TOOL]);
    fill(&dl, more.min, more.max, more.ease(theme::FLAT_BUTTON, hot, t::ACCENT));
    icon::draw_at(ui, Icon::Down, [more.min[0], more.min[1] + 4.0], 14.0, 1.0);
    more.ring(&dl, false);
    match (main.clicked, more.clicked) {
        (true, _) => Some(Split::Main),
        (_, true) => Some(Split::Menu),
        _ => None,
    }
}

/// What a box is ticked with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Tick,
    Dot,
    Switch,
}

fn boxed(ui: &Ui, id: &str, words: &str, on: bool, changed: bool, off: Option<&str>, mark: Mark) -> bool {
    let side = size::CHECK;
    let box_w = if mark == Mark::Switch { 2.0 * side } else { side };
    let word_w = if words.is_empty() { 0.0 } else { space::FIELD + ui.calc_text_size(words)[0] };
    let _off = theme::off(ui, off);
    let at = touch(ui, &label(words, id), [(box_w + word_w).ceil(), size::FIELD]);
    let dl = theme::paint();
    let a = [at.min[0], at.min[1] + ((size::FIELD - side) * 0.5).floor()];
    let b = [a[0] + box_w, a[1] + side];
    let edge = if changed { t::LINK } else { at.ease(t::DIM, t::TEXT, t::ACCENT) };
    match mark {
        Mark::Dot => {
            let c = [a[0] + side * 0.5, a[1] + side * 0.5];
            dl.add_circle(c, side * 0.5, theme::ink(t::FIELD)).build();
            dl.add_circle(c, side * 0.5 - 0.5, theme::ink(edge)).filled(false).build();
            if on {
                dl.add_circle(c, 3.0, theme::ink(t::TEXT)).build();
            }
        }
        Mark::Tick => {
            fill(&dl, a, b, t::FIELD);
            line(&dl, a, b, edge);
            if on {
                let p = |x: f32, y: f32| [a[0] + 1.0 + x, a[1] + 1.0 + y];
                dl.add_polyline(vec![p(2.0, 5.5), p(4.5, 8.0), p(9.0, 3.0)], theme::ink(t::TEXT)).thickness(1.6).build();
            }
        }
        Mark::Switch => {
            fill(&dl, a, b, if on { t::ACCENT } else { t::FIELD });
            line(&dl, a, b, if on { t::ACCENT } else { edge });
            let x = if on { b[0] - side } else { a[0] };
            fill(&dl, [x + 3.0, a[1] + 3.0], [x + side - 3.0, b[1] - 3.0], t::TEXT);
        }
    }
    text(ui, &dl, b[0] + space::FIELD, at.min[1], size::FIELD, f32::MAX, t::TEXT, words);
    at.ring(&dl, false);
    at.clicked
}

/// A checkbox and its words. Whether it was flipped.
pub(crate) fn check(ui: &Ui, id: &str, words: &str, on: &mut bool, changed: bool, off: Option<&str>) -> bool {
    let hit = boxed(ui, id, words, *on, changed, off, Mark::Tick);
    *on ^= hit;
    hit
}

/// One choice of a few that are all in view. Whether it was picked.
pub(crate) fn radio(ui: &Ui, id: &str, words: &str, on: bool, changed: bool, off: Option<&str>) -> bool {
    boxed(ui, id, words, on, changed, off, Mark::Dot) && !on
}

/// A setting that acts at once. Whether it was flipped.
pub(crate) fn toggle(ui: &Ui, id: &str, words: &str, on: &mut bool, changed: bool, off: Option<&str>) -> bool {
    let hit = boxed(ui, id, words, *on, changed, off, Mark::Switch);
    *on ^= hit;
    hit
}
