//! A line of one's own in the open font: under the page at one, two or three
//! points a pixel, and in the document on the whole of a 640 by 480 screen,
//! which is what the game draws on.

use std::sync::Arc;

use dear_imgui_rs::{Key, Ui};

use super::{bare, once};
use crate::app::font_edit::OpenFont;
use crate::app::map_pack::Picture;
use crate::theme;
use crate::ui::kit::button::Tool;
use crate::ui::kit::easel::{Easel, View, square};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{across as scroll_across, fill, line, text};
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::Cx;

const KEY: &str = "fonts/line";
const SCREEN_KEY: &str = "fonts/screen";
/// The screen the game draws its fonts on.
const SCREEN: [u32; 2] = [640, 480];
/// What the screen shows behind the line.
const BEHIND: [u8; 3] = [14, 17, 22];
const SCALES: [(&str, &str); 3] = [
    ("1×", "A pixel of the font is one point"),
    ("2×", "A pixel of the font is two points"),
    ("3×", "A pixel of the font is three points"),
];
/// The largest the preview's text field gets.
const FIELD_W: f32 = 480.0;

type Drawn = Result<Arc<Picture>, String>;

pub(super) struct Line {
    pub(super) text: String,
    pub(super) scale: usize,
    view: View,
    /// The line, and the edit and the words it is of.
    drawn: Option<((u64, String), Drawn)>,
    /// The screen with that line on it.
    screen: Option<((u64, String), Drawn)>,
}

impl Default for Line {
    fn default() -> Self {
        Self { text: "Halo 2 0123456789".to_owned(), scale: 1, view: View::default(), drawn: None, screen: None }
    }
}

/// `line` in the middle of the screen, cut at its edges. One that is wider
/// starts at the left.
fn on_screen(line: &Picture) -> Picture {
    let [wide, high] = SCREEN;
    let [r, g, b] = BEHIND;
    let mut rgba = [r, g, b, 255].repeat((wide * high) as usize);
    let left = wide.saturating_sub(line.width) / 2;
    let top = high.saturating_sub(line.height) / 2;
    for y in 0..line.height.min(high) {
        for x in 0..line.width.min(wide) {
            let from = ((y * line.width + x) * 4) as usize;
            let to = (((top + y) * wide + left + x) * 4) as usize;
            let a = u32::from(line.rgba[from + 3]);
            for i in 0..3 {
                let over = u32::from(line.rgba[from + i]) * a + u32::from(rgba[to + i]) * (255 - a);
                rgba[to + i] = (over / 255) as u8;
            }
        }
    }
    Picture { width: wide, height: high, rgba }
}

/// What the width of a line comes to, and whether it goes off the screen.
fn width_in_words(wide: u32) -> (String, bool) {
    let most = SCREEN[0];
    if wide > most { (format!("{} px past the screen's edge", wide - most), true) } else { (format!("{wide} of {most} px across"), false) }
}

impl Line {
    /// Another font is open.
    pub(super) fn another(&mut self) {
        (self.drawn, self.screen) = (None, None);
    }

    fn drawn(&mut self, open: &OpenFont) -> Drawn {
        let key = (open.rev, self.text.clone());
        match &self.drawn {
            Some((was, drawn)) if *was == key => drawn.clone(),
            _ => {
                let drawn = open.sample(&self.text).map(Arc::new);
                self.drawn = Some((key, drawn.clone()));
                drawn
            }
        }
    }

    /// The pane under the page.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(open) = &cx.app.font_edit.open else { return };
        let switch = tabs::switch_width(ui, &SCALES);
        let drawn = self.drawn(open);
        let width = drawn.as_ref().ok().map(|p| width_in_words(if self.text.is_empty() { 0 } else { p.width }));
        let says = width.as_ref().map_or(0.0, |(words, past)| {
            ui.calc_text_size(words)[0].ceil() + if *past { size::ICON + space::icon() } else { 0.0 }
        });
        let says = if room[0] - says >= FIELD_W * 0.5 + switch { says } else { 0.0 };
        let field = (room[0] - switch - says - 2.0 * space::edge()).clamp(1.0, FIELD_W);
        bar::pane_tools(ui, room[0], says + space::icon(), |end| match end {
            bar::End::Left => {
                bar::centred(ui, size::FIELD, || {
                    TextField::new("fonts-text", Tip::new("Your line", "Type anything. It is drawn as the game spaces it"), "Type a line", field).show(ui, &mut self.text);
                });
                bar::next(ui);
                if let Some(n) = tabs::switch(ui, "fonts-scale", &SCALES, self.scale) {
                    self.scale = n;
                }
            }
            bar::End::Right => {
                if let Some((words, past)) = width.as_ref().filter(|_| says > 0.0) {
                    if *past {
                        bar::centred(ui, size::row(), || feedback::message(ui, Level::Warning, words, says));
                    } else {
                        bar::said(ui, words);
                    }
                }
            }
        });
        let below = [room[0], (room[1] - size::PANE_TOOLS).max(1.0)];
        let drawn = self.drawn(open);
        match drawn {
            Ok(picture) => {
                let id = cx.studio.map_list.picture(cx.gpu, KEY, &picture);
                let scale = self.scale as f32 + 1.0;
                scroll_across(ui, "##fonts-your-line", below, || strip(ui, id, [picture.width, picture.height], scale, below));
            }
            Err(why) => {
                crate::ui::kit::pane::inset(ui, room[0], |w| feedback::explain(ui, Level::Error, &why, w));
            }
        }
    }

    /// The document as the game's screen, with the line in its middle.
    pub(super) fn screen(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(open) = &cx.app.font_edit.open else { return };
        let key = (open.rev, self.text.clone());
        if self.screen.as_ref().is_none_or(|(was, _)| *was != key) {
            let drawn = self.drawn(open).map(|line| Arc::new(on_screen(&line)));
            self.screen = Some((key, drawn));
        }
        let picture = match &self.screen {
            Some((_, Ok(picture))) => picture,
            Some((_, Err(why))) => {
                let hint = why.clone();
                feedback::empty(ui, "fonts-screen-bad", Icon::Warning, "This line can't be drawn", &hint, None, room);
                return;
            }
            None => return,
        };
        let id = cx.studio.map_list.picture(cx.gpu, SCREEN_KEY, picture);
        let tip = Tip::new("The game's screen", "Your line on 640 by 480, as the game lays it out");
        let easel = Easel { id: "font-screen", tip, picture: id, size: SCREEN, around: false, grid: None };
        easel.show(ui, room, &mut self.view, |_| Vec::new());
        if !bare(ui, cx.focused) {
            return;
        }
        if once(ui, Key::F) {
            self.view.fit();
        }
        if once(ui, Key::Key0) {
            self.view.full();
        }
        for (key, nearer) in [(Key::Equal, true), (Key::Minus, false)] {
            if ui.is_key_pressed(key) {
                self.view.step(nearer);
            }
        }
    }

    /// The document's tools while it shows the screen.
    pub(super) fn tools(&mut self, ui: &Ui) {
        if Tool::new("fonts-screen-fit", Icon::Fit, "Fit", "All of the screen in sight").key(Bound::Panel("All of it in sight")).show(ui) {
            self.view.fit();
        }
        bar::next(ui);
        if Tool::new("fonts-screen-own", Icon::Scale, "Its own size", "A pixel of the screen is a point of the window").key(Bound::Panel("The screen at its own size")).show(ui) {
            self.view.full();
        }
    }
}

/// The line at `scale` points a pixel, with a mark where the screen ends.
fn strip(ui: &Ui, picture: Option<dear_imgui_rs::TextureId>, [wide, high]: [u32; 2], scale: f32, room: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let inset = space::edge() + space::icon();
    let shown = [wide as f32 * scale, high as f32 * scale];
    let dl = theme::paint();
    let tall = (shown[1] + 2.0 * space::icon()).max(room[1]);
    let across = shown[0] + 2.0 * inset;
    let at = [x + inset, y + ((tall - shown[1]) * 0.5).floor()];
    let far = [x + across.max(room[0]), y + tall];
    fill(&dl, [x, y], far, t::WELL);
    line(&dl, [x, y], far, t::LINE);
    if let Some(picture) = picture {
        square(ui, true, || icon::part(ui, picture, at, [at[0] + shown[0], at[1] + shown[1]], [0.0; 2], [1.0; 2]));
    }
    let end = at[0] + SCREEN[0] as f32 * scale;
    if across > end - x {
        fill(&dl, [end, y], [end + 1.0, y + tall], t::GOLD);
        text(ui, &dl, end + space::ICON, y, size::ROW, 160.0, t::GOLD, "The screen ends here");
    }
    ui.dummy([across, (shown[1] + 2.0 * space::icon()).max(1.0)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(width: u32, height: u32, rgba: [u8; 4]) -> Picture {
        Picture { width, height, rgba: rgba.repeat((width * height) as usize) }
    }

    fn at(p: &Picture, x: u32, y: u32) -> [u8; 4] {
        let from = ((y * p.width + x) * 4) as usize;
        p.rgba[from..from + 4].try_into().unwrap()
    }

    #[test]
    fn a_line_stands_in_the_middle_of_the_screen() {
        let screen = on_screen(&block(10, 4, [255, 255, 255, 255]));
        assert_eq!([screen.width, screen.height], SCREEN);
        assert_eq!(at(&screen, 315, 238), [255; 4]);
        assert_eq!(at(&screen, 324, 241), [255; 4]);
        for (x, y) in [(314, 238), (325, 238), (315, 237), (315, 242)] {
            assert_eq!(at(&screen, x, y), [BEHIND[0], BEHIND[1], BEHIND[2], 255]);
        }
        // A clear pixel leaves what is behind it.
        assert_eq!(at(&on_screen(&block(2, 2, [255, 255, 255, 0])), 320, 240)[..3], BEHIND);
    }

    #[test]
    fn a_line_wider_than_the_screen_is_cut_and_says_so() {
        let screen = on_screen(&block(700, 500, [9, 9, 9, 255]));
        assert_eq!(at(&screen, 0, 0), [9, 9, 9, 255]);
        assert_eq!(at(&screen, 639, 479), [9, 9, 9, 255]);
        assert_eq!(width_in_words(700), ("60 px past the screen's edge".to_owned(), true));
        assert_eq!(width_in_words(640), ("640 of 640 px across".to_owned(), false));
    }
}
