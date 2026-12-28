//! Games lists use the shared row grid. On wide panes the value is split
//! into levels, state and size. The full details stay in the tooltip.

use dear_imgui_rs::Ui;

use super::button::Button;
use super::card::{Shown, picture};
use super::feedback::Level as Meant;
use super::icon::{self, Icon};
use super::row::RowGrid;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

/// How something stands, before the words that say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dot {
    Good,
    /// Something is under way with it.
    Busy,
    /// Nothing was done with it yet, or it waits: a ring.
    Waits,
    /// It works, and somebody may want to look at it.
    Care,
    Bad,
    /// It is left out of the count.
    Off,
}

/// How big one is, and the room it takes with the gap after it.
const DOT: f32 = 8.0;
const DOT_W: f32 = DOT + space::WORD;

impl Dot {
    pub(crate) const ALL: [Dot; 6] = [Dot::Good, Dot::Busy, Dot::Waits, Dot::Care, Dot::Bad, Dot::Off];

    fn colour(self) -> [f32; 4] {
        match self {
            Dot::Good => t::OK,
            Dot::Busy => t::LINK,
            Dot::Waits => t::LABEL,
            Dot::Care => t::WARN,
            Dot::Bad => t::ERROR,
            Dot::Off => t::DISABLED,
        }
    }

    /// Its middle is at `at`.
    fn draw(self, dl: &Paint, at: [f32; 2]) {
        let r = DOT * 0.5;
        if self == Dot::Waits {
            dl.add_circle(at, r - 0.75, theme::ink(self.colour())).filled(false).thickness(1.5).build();
        } else {
            dl.add_circle(at, r, theme::ink(self.colour())).filled(true).build();
        }
    }

    /// The dot and its words at `x`, in the middle of the `h` points under
    /// `y`, no further than `room`.
    fn say(self, ui: &Ui, dl: &Paint, [x, y]: [f32; 2], h: f32, room: f32, ink: [f32; 4], words: &str) {
        self.draw(dl, [x + DOT * 0.5, y + h * 0.5]);
        text(ui, dl, x + DOT_W, y, h, room - DOT_W, ink, words);
    }
}

/// Text height in the cards and banners.
const LINE: f32 = 16.0;
/// Between two columns.
const GAP: f32 = space::WORD;
/// The bar at the left of the one that is picked.
const BAR: f32 = 3.0;
/// The least a name has beside the columns.
const NAME: f32 = 2.0 * size::ICON;

/// Something with a name, a place and a state, and the one thing it needs
/// next.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Thing<'a> {
    pub id: &'a str,
    pub icon: Icon,
    /// Its name, and what a press does.
    pub tip: Tip<'a>,
    pub place: &'a str,
    /// What is in it: "15 campaign, 12 multiplayer".
    pub has: &'a str,
    pub dot: Dot,
    pub state: &'a str,
    pub size: &'a str,
    /// The word at its end, and what it does. Its id is `{id}-act`.
    pub act: Option<(&'a str, &'a str)>,
    /// Why that can't be pressed now.
    pub off: Option<&'a str>,
}

/// What was done to a [`Thing`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ThingHit {
    pub on: Touch,
    /// The word at its end was pressed.
    pub act: bool,
}

/// Widths shared by every row. Zero leaves the detail in the tooltip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Columns {
    has: f32,
    state: f32,
    size: f32,
    act: f32,
}

impl Columns {
    /// For `rows` side by side in `width`. The size goes first where there
    /// is little room, then the level count. The dot stays beside the state.
    pub(crate) fn of(ui: &Ui, rows: &[Thing<'_>], width: f32) -> Self {
        let name = widest(ui, rows.iter().map(|r| r.tip.name));
        let all = Self {
            has: widest(ui, rows.iter().map(|r| r.has).chain([HEADS[1]])),
            state: widest(ui, rows.iter().map(|r| r.state).chain([HEADS[2]])) + DOT_W,
            size: widest(ui, rows.iter().map(|r| r.size).chain([HEADS[3]])),
            act: widest(ui, rows.iter().filter_map(|r| r.act).map(|a| a.0)),
        };
        let [x, _] = ui.cursor_screen_pos();
        let grid = RowGrid::new(ui, x, width, 0, 0.0);
        all.fitted(name, grid.end - grid.name)
    }

    fn fitted(self, name: f32, width: f32) -> Self {
        let room = width - name.max(NAME);
        let need = |c: &Self| [c.has, c.state, c.size, c.act].into_iter().filter(|w| *w > 0.0).map(|w| w + GAP).sum::<f32>();
        let no_size = Self { size: 0.0, ..self };
        let short = Self { has: 0.0, ..no_size };
        [self, no_size, short].into_iter().find(|c| need(c) <= room).unwrap_or_else(|| {
            // Share the remaining line between the name and state. A long
            // error must never squeeze out either the name or the action.
            let left = width - GAP - if self.act > 0.0 { self.act + GAP } else { 0.0 };
            Self { state: self.state.min((left * 0.5).max(DOT_W)), ..short }
        })
    }

    pub(crate) fn shows_size(&self) -> bool {
        self.size > 0.0
    }

    pub(crate) fn shows_levels(&self) -> bool {
        self.has > 0.0
    }

    /// Split the grid's value column into levels, state and size.
    fn places(&self, grid: RowGrid) -> [f32; 3] {
        let mut x = if self.act > 0.0 { grid.action - GAP } else { grid.end };
        let mut out = [self.has, self.state, self.size];
        for w in out.iter_mut().rev() {
            if *w > 0.0 {
                x -= *w;
                *w = x;
                x -= GAP;
            } else {
                *w = x + GAP;
            }
        }
        out
    }
}

const HEADS: [&str; 4] = ["Game", "Levels in it", "State", "Size"];

fn widest<'a>(ui: &Ui, words: impl Iterator<Item = &'a str>) -> f32 {
    words.map(|w| ui.calc_text_size(w)[0].ceil()).fold(0.0, f32::max)
}

/// The names of the columns, over the rows.
pub(crate) fn heads(ui: &Ui, columns: &Columns, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + size::BAND], t::WINDOW);
    let grid = RowGrid::new(ui, x, width, 0, columns.act);
    let [has, state, size_at] = columns.places(grid);
    let end = if columns.shows_levels() { has } else { state } - GAP;
    text(ui, &dl, grid.name, y, size::BAND, end - grid.name, t::LABEL, HEADS[0]);
    for (words, at, w) in [(HEADS[1], has, columns.has), (HEADS[2], state, columns.state), (HEADS[3], size_at, columns.size)] {
        if w > 0.0 {
            let at = if words == HEADS[2] { at } else { at + w - ui.calc_text_size(words)[0] };
            text(ui, &dl, at, y, size::BAND, w + 1.0, t::LABEL, words);
        }
    }
    fill(&dl, [x, y + size::BAND - 1.0], [x + width, y + size::BAND], t::LINE);
    end_at(ui, [x, y + size::BAND]);
}

/// The name over a group of rows, and what is true of all of them.
pub(crate) fn group(ui: &Ui, words: &str, note: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + size::BAND], t::BAND);
    let grid = RowGrid::new(ui, x, width, 0, 0.0);
    let fit = grid.fit(ui, words, note);
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, grid.name, y, size::BAND, fit.room, t::TEXT, words);
    }
    text(ui, &dl, fit.x, y, size::BAND, fit.width, t::DIM, fit.value);
    end_at(ui, [x, y + size::BAND]);
}

impl Thing<'_> {
    /// Draw it across `width`. `selected`, and whether its list has the
    /// keyboard.
    pub(crate) fn show(&self, ui: &Ui, columns: &Columns, width: f32, selected: bool, focused: bool) -> ThingHit {
        let [x, y] = ui.cursor_screen_pos();
        let grid = RowGrid::new(ui, x, width, 0, columns.act);
        let height = size::row();
        super::audit::row(ui, self.id, grid, y, height);
        let [has, state, size_at] = columns.places(grid);
        let body = if self.act.is_some() { grid.action - x } else { width };
        let note = [self.place, self.has, self.state, self.size].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(". ");
        let tip = self.tip.note(&note).key(Bound::Focused("Return"));
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [body, height], &tip));
        crate::ui::interact::copy_cursor_row(ui, &[self.tip.name, self.place, self.has, self.state, self.size], focused.then_some(selected));
        let dl = theme::paint();
        let (ink, dim, soft) = (t::TEXT, t::DIM, t::LABEL);
        if selected {
            fill(&dl, [x, y], [x + width, y + height], t::SELECTED_CARD);
            fill(&dl, [x, y], [x + BAR, y + height], if focused { t::LINK } else { t::LINE });
        } else {
            fill(&dl, [x, y], [x + width, y + height], on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        }
        icon::draw(ui, self.icon, [grid.icon, mid(y, height, size::ICON)]);
        let end = if columns.shows_levels() { has } else { state } - GAP;
        let name = text(ui, &dl, grid.name, y, height, end - grid.name, ink, self.tip.name);
        let place = grid.name + name + space::WORD;
        if end - place >= size::ICON && !self.place.is_empty() {
            let _small = crate::ui::kit::words::push_caption(ui);
            text(ui, &dl, place, y, height, end - place, dim, self.place);
        }
        let right = |at: f32, w: f32, words: &str, colour: [f32; 4]| {
            text(ui, &dl, at + w - ui.calc_text_size(words)[0], y, height, w + 1.0, colour, words);
        };
        if columns.shows_levels() {
            right(has, columns.has, self.has, soft);
        }
        self.dot.say(ui, &dl, [state, y], height, columns.state + 1.0, ink, self.state);
        if columns.shows_size() {
            right(size_at, columns.size, self.size, dim);
        }
        fill(&dl, [x, y + height - 1.0], [x + width, y + height], t::ROW_LINE);
        on.ring(ui, &dl, false);
        let mut hit = ThingHit { on, act: false };
        if let Some((words, does)) = self.act {
            let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
            let w = ui.calc_text_size(words)[0].ceil();
            ui.set_cursor_screen_pos([grid.end - w, y]);
            let go = tight(ui, || touch(ui, &label(words, &format!("{}-act", self.id)), [w, height], &Tip::new(words, does).note(self.tip.name)));
            let ink = go.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS);
            text(ui, &dl, go.min[0], y, height, w + 1.0, ink, words);
            if go.hovered {
                let foot = y + height * 0.5 + LINE * 0.5;
                fill(&dl, [go.min[0], foot], [go.max[0], foot + 1.0], ink);
            }
            go.ring(ui, &dl, false);
            hit.act = go.clicked;
        }
        end_at(ui, [x, y + height]);
        hit
    }
}

/// What is true of the thing a pane is about, over the rest of it: on a
/// ground of its colour, with what can be done.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Banner<'a> {
    pub level: Meant,
    pub words: &'a str,
    /// How far it is, in words, and as a share where that is known.
    pub amount: &'a str,
    pub bar: Option<Option<f32>>,
    pub about: &'a str,
    /// Something smaller under it all.
    pub note: &'a str,
    pub acts: &'a [Button<'a>],
}

/// Inside a banner's edges, and its bar.
const PAD: f32 = 12.0;
const BAR_H: f32 = 4.0;

impl Banner<'_> {
    /// Draw it across `width`. The act that was pressed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let room = (width - 2.0 * PAD).max(40.0);
        let lead = if self.bar.is_some() { 0.0 } else { size::ICON + space::WORD };
        let amount_w = ui.calc_text_size(self.amount)[0].ceil();
        let title = {
            let _bold = crate::ui::kit::words::push_bold(ui);
            crate::ui::kit::words::wrap_lines(ui, self.words, (room - lead - amount_w - space::WORD).max(40.0))
        };
        let about = lines(ui, self.about, room);
        let note = {
            let _small = crate::ui::kit::words::push_caption(ui);
            lines(ui, self.note, room)
        };
        let least = size::DIALOG_BUTTON[0];
        let act_h = size::dialog_button_height();
        let mut acts = Vec::new();
        let (mut at, mut rows) = ([0.0, 0.0], 0);
        for act in self.acts {
            let w = act.natural(ui).max(least);
            if rows == 0 {
                rows = 1;
            } else if at[0] + w > room {
                at = [0.0, at[1] + act_h + space::ICON];
                rows += 1;
            }
            acts.push(at);
            at[0] += w + space::WORD;
        }
        let acts_h = if rows == 0 { 0.0 } else { at[1] + act_h + space::EDGE };
        let bar_h = if self.bar.is_some() { BAR_H + space::EDGE } else { 0.0 };
        let gap = |lines: &[String]| if lines.is_empty() { 0.0 } else { lines.len() as f32 * LINE + space::ICON };
        let tall = 2.0 * space::EDGE + title.len() as f32 * LINE + space::ICON + bar_h + gap(&about) + acts_h + gap(&note);

        let dl = theme::paint();
        let colour = self.level.colour();
        fill(&dl, [x, y], [x + width, y + tall], theme::faded(colour, 0.16));
        fill(&dl, [x, y], [x + BAR, y + tall], colour);
        let left = x + PAD;
        let mut at = y + space::EDGE;
        if lead > 0.0 {
            icon::draw(ui, self.level.icon(), [left, at]);
        }
        text(ui, &dl, left + room - amount_w, at, LINE, amount_w + 1.0, t::LABEL, self.amount);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            for words in &title {
                text(ui, &dl, left + lead, at, LINE, room - lead + 1.0, t::TEXT, words);
                at += LINE;
            }
        }
        at += space::ICON;
        if let Some(done) = self.bar {
            ui.set_cursor_screen_pos([left, at]);
            super::feedback::progress_of(ui, room, BAR_H, done);
            at += bar_h;
        }
        for words in &about {
            text(ui, &dl, left, at, LINE, room + 1.0, t::LABEL, words);
            at += LINE;
        }
        if !about.is_empty() {
            at += space::ICON;
        }
        let mut hit = None;
        for (n, (act, from)) in self.acts.iter().zip(acts).enumerate() {
            ui.set_cursor_screen_pos([left + from[0], at + from[1] + space::ICON]);
            if tight(ui, || act.wide(ui).show(ui)) {
                hit = Some(n);
            }
        }
        at += acts_h;
        let _small = crate::ui::kit::words::push_caption(ui);
        for words in &note {
            text(ui, &dl, left, at, LINE, room + 1.0, t::DIM, words);
            at += LINE;
        }
        end_at(ui, [x, y + tall]);
        hit
    }
}

fn lines(ui: &Ui, words: &str, room: f32) -> Vec<String> {
    if words.is_empty() { Vec::new() } else { crate::ui::kit::words::wrap_lines(ui, words, room) }
}

/// A level of a game, by its picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Level<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub picture: Option<Shown>,
    pub icon: Icon,
    pub dot: Dot,
    pub state: &'a str,
}

/// Its picture, how narrow one gets, and the room between two.
const PICTURE: f32 = 50.0;
const LEAST: f32 = 112.0;
const CARD_GAP: f32 = 8.0;

/// How the cards of a grid are laid: how many side by side, how wide one is
/// and how many lines the longest name of them takes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Grid {
    pub across: usize,
    width: f32,
    lines: usize,
}

impl Grid {
    pub(crate) fn of<'a>(ui: &Ui, names: impl Iterator<Item = &'a str>, width: f32) -> Self {
        let mut grid = Self::across(width);
        let room = grid.width - 2.0 * space::ICON;
        grid.lines = names.map(|n| crate::ui::kit::words::wrap_lines(ui, n, room).len()).max().unwrap_or(1).clamp(1, 2);
        grid
    }

    fn across(width: f32) -> Self {
        let room = width - 2.0 * CARD_GAP;
        let across = (((room + CARD_GAP) / (LEAST + CARD_GAP)) as usize).max(1);
        let one = ((room - CARD_GAP * (across - 1) as f32) / across as f32).floor().max(1.0);
        Self { across, width: one, lines: 1 }
    }

    /// Space for two complete rows, including names that wrap. Reserve it
    /// before the list is read so the split stays put when the game changes.
    pub(crate) const fn two_rows() -> f32 {
        let grid = Self { across: 1, width: LEAST, lines: 2 };
        2.0 * grid.tall() + 3.0 * CARD_GAP
    }

    /// How tall a card of it is.
    const fn tall(&self) -> f32 {
        PICTURE + space::ICON + (self.lines + 1) as f32 * LINE + space::ICON
    }

    /// How tall it is with `count` cards.
    pub(crate) fn height(&self, count: usize) -> f32 {
        CARD_GAP + count.div_ceil(self.across.max(1)) as f32 * (self.tall() + CARD_GAP)
    }

    /// Where card `n` is, from the top left of them all, and how tall.
    pub(crate) fn place(&self, n: usize) -> ([f32; 2], f32) {
        let across = self.across.max(1);
        let x = CARD_GAP + (n % across) as f32 * (self.width + CARD_GAP);
        ([x, CARD_GAP + (n / across) as f32 * (self.tall() + CARD_GAP)], self.tall())
    }

    /// Bounds of card `n` relative to the grid's top left.
    pub(crate) fn bounds(&self, n: usize) -> [[f32; 2]; 2] {
        let ([x, y], h) = self.place(n);
        [[x, y], [x + self.width, y + h]]
    }
}

impl Level<'_> {
    /// A card of `grid`, at the cursor.
    pub(crate) fn show(&self, ui: &Ui, grid: &Grid, selected: bool) -> Touch {
        let w = grid.width;
        let on = touch(ui, &label(self.tip.name, self.id), [w, grid.tall()], &self.tip.note(self.state).key(Bound::Focused("Return")));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if selected { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) });
        let [x, y] = on.min;
        let foot = [on.max[0], y + PICTURE];
        picture::preview(ui, &dl, on.min, foot, self.picture, self.icon);
        let room = w - 2.0 * space::ICON;
        let mut at = y + PICTURE + space::ICON;
        let lines = crate::ui::kit::words::wrap_lines(ui, self.tip.name, room);
        let (first, rest) = lines.split_first().map_or((String::new(), String::new()), |(a, b)| (a.clone(), b.join(" ")));
        for words in [first, rest].iter().filter(|w| !w.is_empty()) {
            text(ui, &dl, x + space::ICON, at, LINE, room, t::TEXT, words);
            at += LINE;
        }
        {
            let _small = crate::ui::kit::words::push_caption(ui);
            self.dot.say(ui, &dl, [x + space::ICON, at], LINE, room, t::DIM, self.state);
        }
        line(&dl, on.min, on.max, if selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
        on.ring(ui, &dl, false);
        on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Columns = Columns { has: 170.0, state: 150.0, size: 50.0, act: 60.0 };

    /// Hide optional columns before shortening the state or the name.
    #[test]
    fn the_size_then_the_details_move_to_the_tip_before_the_action() {
        assert_eq!(ALL.fitted(NAME, 520.0), ALL);
        let no_size = ALL.fitted(NAME, 470.0);
        assert!(no_size.size == 0.0 && no_size.state == ALL.state, "{no_size:?}");
        let thin = ALL.fitted(200.0, 420.0);
        assert!(!thin.shows_levels() && !thin.shows_size() && thin.act == ALL.act, "{thin:?}");
        let grid = RowGrid::at(0.0, 420.0, 0, thin.act);
        assert!(thin.state >= DOT_W && thin.places(grid)[1] > grid.name + NAME);
        let small = ALL.fitted(200.0, 320.0);
        let grid = RowGrid::at(0.0, 320.0, 0, small.act);
        assert!(small.state >= DOT_W && small.places(grid)[1] > grid.name + NAME);
        assert_eq!(small.act, ALL.act);
    }

    #[test]
    fn the_columns_end_with_the_row_and_never_meet() {
        for (columns, width) in [(ALL, 900.0), (ALL.fitted(NAME, 470.0), 720.0), (ALL.fitted(200.0, 400.0), 420.0)] {
            let grid = RowGrid::at(120.0, 120.0 + width, 0, columns.act);
            let [has, state, size] = columns.places(grid);
            let at = [has, state, size, grid.action];
            let ends: Vec<(f32, f32)> =
                at.into_iter().zip([columns.has, columns.state, columns.size, columns.act]).filter(|(_, w)| *w > 0.0).map(|(x, w)| (x, x + w)).collect();
            assert!((ends.last().unwrap().1 - grid.end).abs() < 0.01, "{width}: {ends:?}");
            assert!(ends.windows(2).all(|two| two[1].0 - two[0].1 >= GAP - 0.01), "{width}: {ends:?}");
        }
    }

    #[test]
    fn the_cards_fill_the_row_and_the_rows_stand_under_each_other() {
        let grid = Grid::across(1000.0);
        assert_eq!(grid.across, 8);
        let wrapped = Grid { lines: 2, ..grid };
        assert_eq!(wrapped.height(2 * grid.across), Grid::two_rows());
        let (last, _) = grid.place(grid.across - 1);
        assert!(last[0] + grid.width <= 1000.0 - CARD_GAP + 0.01);
        let (under, tall) = grid.place(grid.across);
        assert_eq!(under[0], CARD_GAP);
        assert!(under[1] >= CARD_GAP + tall);
        assert_eq!(grid.height(grid.across + 1), under[1] + tall + CARD_GAP);
        assert_eq!(Grid::across(60.0).across, 1);
    }
}
