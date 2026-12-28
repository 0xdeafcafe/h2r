//! Games lists have two-line rows and a responsive level shelf. The full
//! source, contents and state are available in the row tooltip.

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

/// The diameter of a state marker.
const DOT: f32 = 8.0;
const CAPTION_DOT_GAP: f32 = 5.0;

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
    fn say(self, ui: &Ui, dl: &Paint, [x, y]: [f32; 2], h: f32, room: f32, gap: f32, ink: [f32; 4], words: &str) {
        if room < DOT {
            return;
        }
        self.draw(dl, [x + DOT * 0.5, y + h * 0.5]);
        text(ui, dl, x + DOT + gap, y, h, room - DOT - gap, ink, words);
    }
}

/// Text height in the cards and banners.
const LINE: f32 = 16.0;
const CAPTION_LINE: f32 = 14.0;
const TABLE_INSET: f32 = 12.0;
const COLUMN_GAP: f32 = 12.0;
const ICON_CELL: f32 = 22.0;
const WIDE_ROW: f32 = 36.0;
const COMPACT_ROW: f32 = 40.0;
const TABLE_HEAD: f32 = 22.0;
const SELECTED_EDGE: f32 = 2.0;
/// A split can require compact rows even when the window is wide.
const WIDE_TABLE_MIN: f32 = 576.0;
const SIZE_CELL: f32 = 64.0;
const WIDE_ACTION: f32 = 84.0;
const COMPACT_ACTION: f32 = 52.0;
const MIN_NAME: f32 = 2.0 * size::ICON;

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

/// Widths shared by every row. A compact row has one column for name and
/// state, followed by its action.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Columns {
    name: f32,
    has: f32,
    state: f32,
    size: f32,
    act: f32,
}

impl Columns {
    /// The pitch for a clipper or a page of keyboard navigation.
    pub(crate) fn row_height(&self) -> f32 {
        if self.shows_levels() { WIDE_ROW } else { COMPACT_ROW }
    }

    /// For all the rows in a list of the given width. Measure action
    /// labels that exceed the space normally reserved for them.
    pub(crate) fn of(ui: &Ui, rows: &[Thing<'_>], width: f32) -> Self {
        let action = rows.iter().filter_map(|r| r.act).map(|a| ui.calc_text_size(a.0)[0].ceil()).fold(0.0, f32::max);
        Self::fitted(width, action, ui.io().display_size()[0] < size::GAMES_COMPACT)
    }

    fn fitted(width: f32, action: f32, compact_window: bool) -> Self {
        let room = (width - 2.0 * TABLE_INSET - ICON_CELL - COLUMN_GAP).max(0.0);
        if !compact_window && width >= WIDE_TABLE_MIN {
            let act = action.max(WIDE_ACTION).min(room / 3.0);
            let flexible = room - SIZE_CELL - act - 4.0 * COLUMN_GAP;
            let unit = flexible / (1.25 + 1.15 + 1.3);
            return Self { name: 1.25 * unit, has: 1.15 * unit, state: 1.3 * unit, size: SIZE_CELL, act };
        }
        let act = action.max(COMPACT_ACTION).min((room - MIN_NAME - COLUMN_GAP).max(0.0));
        let name = if act > 0.0 { room - act - COLUMN_GAP } else { room };
        Self { name, act, ..Self::default() }
    }

    pub(crate) fn shows_levels(&self) -> bool {
        self.has > 0.0
    }

    pub(crate) fn shows_size(&self) -> bool {
        self.size > 0.0
    }

    fn grid(&self, x: f32, width: f32) -> RowGrid {
        let end = (x + width - TABLE_INSET).max(x);
        let icon = x + TABLE_INSET;
        let name = (icon + ICON_CELL + COLUMN_GAP).min(end);
        RowGrid {
            level: 0,
            left: x,
            branch: false,
            arrow: icon,
            icon,
            name,
            value: name + self.name,
            action: end - self.act,
            end,
        }
    }

    /// Left edges of the desktop levels, state and size cells.
    fn places(&self, grid: RowGrid) -> [f32; 3] {
        let has = grid.value + COLUMN_GAP;
        let state = has + self.has + COLUMN_GAP;
        [has, state, state + self.state + COLUMN_GAP]
    }
}

const HEADS: [&str; 4] = ["Game", "Levels in it", "State", "Size"];

fn right(ui: &Ui, dl: &Paint, at: [f32; 2], height: f32, width: f32, ink: [f32; 4], words: &str) {
    let spare = (width - ui.calc_text_size(words)[0]).max(0.0);
    text(ui, dl, at[0] + spare, at[1], height, width - spare, ink, words);
}

/// The names of the columns, over the rows.
pub(crate) fn heads(ui: &Ui, columns: &Columns, width: f32) {
    if !columns.shows_levels() {
        return;
    }
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + TABLE_HEAD], t::PANE);
    let grid = columns.grid(x, width);
    let [has, state, size_at] = columns.places(grid);
    {
        let _small = super::words::push_caption(ui);
        for (words, at, w) in [(HEADS[0], grid.name, columns.name), (HEADS[1], has, columns.has), (HEADS[2], state, columns.state)] {
            text(ui, &dl, at, y, TABLE_HEAD, w, t::DIM, words);
        }
        right(ui, &dl, [size_at, y], TABLE_HEAD, columns.size, t::DIM, HEADS[3]);
    }
    fill(&dl, [x, y + TABLE_HEAD - 1.0], [x + width, y + TABLE_HEAD], t::LINE);
    end_at(ui, [x, y + TABLE_HEAD]);
}

/// The name over a group of rows, and what is true of all of them.
pub(crate) fn group(ui: &Ui, words: &str, note: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    super::touch::band(&dl, [x, y], [x + width, y + size::BAND], t::BAND);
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
        let grid = columns.grid(x, width);
        let wide = columns.shows_levels();
        let height = columns.row_height();
        super::audit::row(ui, self.id, grid, y, height);
        let action = self.act.map(|(words, does)| (words, does, ui.calc_text_size(words)[0].ceil().min(columns.act)));
        let body = action.filter(|a| a.2 > 0.0).map_or(width, |a| grid.end - a.2 - x);
        let note = [self.place, self.has, self.state, self.size, self.tip.note].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(". ");
        let tip = self.tip.note(&note).key(Bound::Focused("Return"));
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [body, height], &tip));
        crate::ui::interact::copy_cursor_row(ui, &[self.tip.name, self.place, self.has, self.state, self.size], focused.then_some(selected));
        let dl = theme::paint();
        if selected {
            fill(&dl, [x, y], [x + width, y + height], t::SELECTED_CARD);
            fill(&dl, [x, y], [x + SELECTED_EDGE, y + height], if focused { t::ACCENT } else { t::LINE });
        } else {
            fill(&dl, [x, y], [x + width, y + height], on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        }
        if grid.icon + ICON_CELL <= grid.name {
            icon::draw(ui, self.icon, [grid.icon, mid(y, height, size::ICON)]);
        }
        let top = mid(y, height, LINE + CAPTION_LINE);
        text(ui, &dl, grid.name, top, LINE, columns.name, t::TEXT, self.tip.name);
        if wide {
            let [has, state, size_at] = columns.places(grid);
            {
                let _small = super::words::push_caption(ui);
                text(ui, &dl, grid.name, top + LINE, CAPTION_LINE, columns.name, t::DIM, self.place);
            }
            text(ui, &dl, has, y, height, columns.has, t::LABEL, self.has);
            self.dot.say(ui, &dl, [state, y], height, columns.state, space::WORD, t::TEXT, self.state);
            if columns.shows_size() {
                right(ui, &dl, [size_at, y], height, columns.size, t::DIM, self.size);
            }
        } else {
            let _small = super::words::push_caption(ui);
            self.dot.say(ui, &dl, [grid.name, top + LINE], CAPTION_LINE, columns.name, CAPTION_DOT_GAP, t::DIM, self.state);
        }
        fill(&dl, [x, y + height - 1.0], [x + width, y + height], t::ROW_LINE);
        on.ring(ui, &dl, false);
        let mut hit = ThingHit { on, act: false };
        if let Some((words, does, w)) = action.filter(|a| a.2 > 0.0) {
            let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
            ui.set_cursor_screen_pos([grid.end - w, y]);
            let go = tight(ui, || touch(ui, &label(words, &format!("{}-act", self.id)), [w, height], &Tip::new(words, does).note(self.tip.name)));
            let ink = if self.off.is_some() { t::DISABLED } else { go.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS) };
            let shown = text(ui, &dl, go.min[0], y, height, w, ink, words);
            if go.hovered && self.off.is_none() {
                let foot = y + height * 0.5 + LINE * 0.5;
                fill(&dl, [go.min[0], foot], [go.min[0] + shown, foot + 1.0], ink);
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

const BANNER_INSET: f32 = 12.0;
const BANNER_PAD: f32 = 10.0;
const BAR_H: f32 = 4.0;

impl Banner<'_> {
    /// Draw it across `width`. The act that was pressed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let room = (width - 2.0 * BANNER_INSET).max(1.0);
        let lead = if self.bar.is_some() { 0.0 } else { size::ICON + space::WORD };
        let amount_w = ui.calc_text_size(self.amount)[0].ceil().min(room * 0.5);
        let amount_gap = if self.amount.is_empty() { 0.0 } else { space::WORD };
        let title_room = (room - lead - amount_w - amount_gap).max(1.0);
        let title = {
            let _bold = crate::ui::kit::words::push_bold(ui);
            lines(ui, self.words, title_room)
        };
        let about = lines(ui, self.about, room);
        let note = {
            let _small = crate::ui::kit::words::push_caption(ui);
            lines(ui, self.note, room)
        };
        let act_h = size::field();
        let mut acts = Vec::new();
        let mut at = [0.0, 0.0];
        for act in self.acts {
            let w = act.measured_width(ui).min(room);
            if at[0] > 0.0 && at[0] + w > room {
                at = [0.0, at[1] + act_h + space::WORD];
            }
            acts.push((at, w));
            at[0] += w + space::WORD;
        }
        let acts_h = if acts.is_empty() { 0.0 } else { space::WORD + at[1] + act_h };
        let bar_h = if self.bar.is_some() { BAR_H + space::WORD } else { 0.0 };
        let paragraph_h = |lines: &[String], line_h| {
            if lines.is_empty() { 0.0 } else { space::WORD + lines.len() as f32 * line_h }
        };
        let title_h = title.len().max(1) as f32 * LINE;
        let tall = 2.0 * BANNER_PAD + title_h + bar_h + paragraph_h(&about, LINE) + acts_h + paragraph_h(&note, CAPTION_LINE);

        let dl = theme::paint();
        let colour = self.level.colour();
        // Deep at night, and a wash of it by day.
        let ground = [[x, y], [x + width, y + tall]];
        if theme::is_light() {
            fill(&dl, ground[0], ground[1], theme::faded(colour, 0.16));
        } else {
            fill(&dl, ground[0], ground[1], t::BLACK);
            fill(&dl, ground[0], ground[1], theme::faded(colour, 0.3));
        }
        fill(&dl, [x, y + tall - 1.0], ground[1], t::LINE);
        let left = x + BANNER_INSET;
        let mut at = y + BANNER_PAD;
        if lead > 0.0 {
            icon::draw(ui, self.level.icon(), [left, at]);
        }
        text(ui, &dl, left + room - amount_w, at, LINE, amount_w, t::LABEL, self.amount);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            for (n, words) in title.iter().enumerate() {
                text(ui, &dl, left + lead, at + n as f32 * LINE, LINE, title_room, t::TEXT, words);
            }
        }
        at += title_h;
        if let Some(done) = self.bar {
            ui.set_cursor_screen_pos([left, at + space::WORD]);
            super::feedback::progress_of(ui, room, BAR_H, done);
            at += bar_h;
        }
        if !about.is_empty() {
            at += space::WORD;
        }
        for words in &about {
            text(ui, &dl, left, at, LINE, room, t::LABEL, words);
            at += LINE;
        }
        let mut hit = None;
        for (n, (act, (from, w))) in self.acts.iter().zip(acts).enumerate() {
            ui.set_cursor_screen_pos([left + from[0], at + from[1] + space::WORD]);
            if tight(ui, || act.beside_field().width(w).show(ui)) {
                hit = Some(n);
            }
        }
        at += acts_h;
        if !note.is_empty() {
            at += space::WORD;
        }
        let _small = crate::ui::kit::words::push_caption(ui);
        for words in &note {
            text(ui, &dl, left, at, CAPTION_LINE, room, t::DIM, words);
            at += CAPTION_LINE;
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

const WIDE_PICTURE: f32 = 50.0;
const COMPACT_PICTURE: f32 = 56.0;
const WIDE_CARD_MIN: f32 = 100.0;
const COMPACT_CARD_MIN: f32 = 128.0;
// The shelf's flow and its sweep selection use the same inset and gap.
const CARD_GAP: f32 = space::EDGE;
const CARD_PAD: f32 = 2.0;

/// How the cards of a grid are laid: how many side by side, how wide one is
/// and how many lines the longest name of them takes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Grid {
    pub across: usize,
    width: f32,
    picture: f32,
    lines: usize,
}

impl Grid {
    pub(crate) fn of<'a>(ui: &Ui, names: impl Iterator<Item = &'a str>, width: f32) -> Self {
        let mut grid = Self::across(width, ui.io().display_size()[0] < size::GAMES_COMPACT);
        let room = (grid.width - 2.0 * CARD_PAD).max(1.0);
        grid.lines = names.map(|n| crate::ui::kit::words::wrap_lines(ui, n, room).len()).max().unwrap_or(1).clamp(1, 2);
        grid
    }

    fn across(width: f32, compact_window: bool) -> Self {
        let room = width - 2.0 * CARD_GAP;
        let picture = if compact_window { COMPACT_PICTURE } else { WIDE_PICTURE };
        let (least, limit) = if compact_window || width < WIDE_TABLE_MIN { (COMPACT_CARD_MIN, 4) } else { (WIDE_CARD_MIN, 10) };
        let across = (((room + CARD_GAP) / (least + CARD_GAP)) as usize).clamp(1, limit);
        let one = ((room - CARD_GAP * (across - 1) as f32) / across as f32).floor().max(1.0);
        Self { across, width: one, picture, lines: 1 }
    }

    /// Space for two complete rows, including names that wrap. Reserve it
    /// before the list is read so the split stays put when the game changes.
    pub(crate) const fn two_rows() -> f32 {
        size::GAMES_LEVELS
    }

    /// How tall a card of it is.
    const fn tall(&self) -> f32 {
        self.picture + 2.0 * CARD_PAD + self.lines as f32 * LINE + CAPTION_LINE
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
        let note = [self.state, self.tip.note].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(". ");
        let on = touch(ui, &label(self.tip.name, self.id), [w, grid.tall()], &self.tip.note(&note).key(Bound::Focused("Return")));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if selected { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) });
        let [x, y] = on.min;
        let foot = [on.max[0], y + grid.picture];
        picture::preview(ui, &dl, on.min, foot, self.picture, self.icon);
        let room = (w - 2.0 * CARD_PAD).max(1.0);
        let mut at = y + grid.picture + CARD_PAD;
        let lines = crate::ui::kit::words::wrap_lines(ui, self.tip.name, room);
        let (first, rest) = lines.split_first().map_or((String::new(), String::new()), |(a, b)| (a.clone(), b.join(" ")));
        for words in [first, rest].iter().filter(|w| !w.is_empty()) {
            text(ui, &dl, x + CARD_PAD, at, LINE, room, t::TEXT, words);
            at += LINE;
        }
        {
            let _small = crate::ui::kit::words::push_caption(ui);
            self.dot.say(ui, &dl, [x + CARD_PAD, at], CAPTION_LINE, room, CAPTION_DOT_GAP, t::DIM, self.state);
        }
        line(&dl, on.min, on.max, if selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
        on.ring(ui, &dl, false);
        on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_rows_keep_the_action_and_share_a_column_for_name_and_state() {
        let columns = Columns::fitted(560.0, 45.0, false);
        assert!(!columns.shows_levels() && !columns.shows_size());
        assert_eq!(columns.row_height(), 40.0);
        assert_eq!(columns.act, COMPACT_ACTION);
        assert!(columns.name > MIN_NAME);
        assert!(!Columns::fitted(800.0, 45.0, true).shows_levels());
        let narrow = Columns::fitted(132.0, 140.0, false);
        assert_eq!(narrow.name, MIN_NAME);
        assert!(narrow.act > 0.0);
        let grid = narrow.grid(120.0, 132.0);
        assert_eq!(grid.value + COLUMN_GAP, grid.action);
    }

    #[test]
    fn wide_columns_keep_their_proportions_and_end_at_the_action() {
        for width in [WIDE_TABLE_MIN, 720.0, 1124.0] {
            let columns = Columns::fitted(width, 60.0, false);
            assert!(columns.shows_levels() && columns.shows_size());
            assert_eq!(columns.row_height(), 36.0);
            assert_eq!(columns.act, WIDE_ACTION);
            assert_eq!(columns.size, SIZE_CELL);
            let grid = columns.grid(120.0, width);
            let [has, state, size] = columns.places(grid);
            let gaps = [has - grid.value, state - has - columns.has, size - state - columns.state, grid.action - size - columns.size];
            assert!(gaps.into_iter().all(|gap| (gap - COLUMN_GAP).abs() < 0.01), "{width}: {gaps:?}");
            assert!((columns.has / columns.name - 1.15 / 1.25).abs() < 0.01);
            assert!((columns.state / columns.name - 1.3 / 1.25).abs() < 0.01);
            assert_eq!(grid.end, 120.0 + width - TABLE_INSET);
        }
    }

    #[test]
    fn the_cards_fill_the_row_and_the_rows_stand_under_each_other() {
        for (width, compact, across, picture) in [
            (1124.0, false, 10, WIDE_PICTURE),
            (448.0, false, 3, WIDE_PICTURE),
            (560.0, true, 4, COMPACT_PICTURE),
        ] {
            let grid = Grid::across(width, compact);
            assert_eq!(grid.across, across);
            assert_eq!(grid.picture, picture);
            let [[_, top], [right, lower]] = grid.bounds(across - 1);
            assert!(right <= width - CARD_GAP);
            let [[left, upper], [_, bottom]] = grid.bounds(across);
            assert_eq!(left, CARD_GAP);
            assert_eq!(upper, lower + CARD_GAP);
            assert_eq!(bottom - upper, lower - top);
            assert_eq!(grid.height(across + 1), bottom + CARD_GAP);
            let wrapped = Grid { lines: 2, ..grid };
            assert!(wrapped.height(2 * across) <= Grid::two_rows());
        }
        assert_eq!(Grid::across(60.0, true).across, 1);
    }
}
