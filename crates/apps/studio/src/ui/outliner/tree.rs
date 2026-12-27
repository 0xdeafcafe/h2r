//! The Outliner's tree (docs/apps/studio/frame.md, "The Level pane"): one
//! flat run of [`Line`]s, every one a `drawer::Row` of the drawer panels'
//! kit, so groups, folds and placements share one height, one indent step,
//! one hover and one selection.
//!
//! ```text
//! ▾ ⛰  Scenery                                    312
//!      ⛰  fleet01               cov_fleet_…_delta_a
//!    ▸ ⛰  cooke_cutter_1x1                         ×11
//! ▸ ⚔  Weapons                                54   ◉ (eye)
//! ```
//!
//! A group's head stays pinned at the pane's top while its rows scroll
//! under it. Up and Down move along the rows, Left closes a group or goes
//! to its head, Right opens it or goes to its first row. The caller builds
//! the lines ([`Build`]) and turns a [`Hit`] into its action.
use std::collections::BTreeSet;

use dear_imgui_rs::{ListClipper, Ui};
use crate::ui::interact::navigation::{Step, tree_step};
#[cfg(test)]
use crate::ui::interact::navigation::{Arrow, step};
use scenario_edit::BlockKind;

use crate::theme::{self, icon};
use crate::ui::controls::drawer;
use crate::ui::kit::{selection::{self, Drag, Follow}, tips};

/// What a row stands for, and so what a click on it does.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    /// A group's head: a click opens or closes it.
    Group,
    /// One tag placed many times: a click selects them all, its chevron
    /// opens it.
    Fold(Vec<(BlockKind, usize)>),
    Placement(BlockKind, usize),
    Volume(usize),
    Brush(String),
    /// A block-out group: a click picks its first brush, as picking any
    /// member does.
    BrushGroup(String),
    /// A ground label placed: its flag's index.
    Label(usize),
    /// A ground label kind: its fold, which places a new one when asked.
    PlaceLabel(scenario_edit::LabelKind),
    BuildGround,
}

impl Hit {
    /// Whether the row is a group's head, which a click opens and closes
    /// rather than selects. A fold that selects opens on its chevron.
    pub fn is_head(&self) -> bool {
        matches!(self, Hit::Group)
    }
}

/// What a group's eye shows and hides in the World ([`scenario_edit::layers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eye {
    Block(BlockKind),
    Volumes,
    Blockout,
}

/// One row of the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The row's stable id (`block-Weapons`, `Weapons-3`, `fold-Scenery-41`):
    /// the open state's key, and the row's agent-API label after `###`.
    pub key: String,
    pub title: String,
    /// The faint words at the right: a group's count, a placement's tag.
    pub meta: String,
    /// The hover's words; empty for the title and meta when either is cut.
    pub tip: String,
    pub glyph: Option<(&'static str, [f32; 4])>,
    pub ink: [f32; 4],
    pub depth: u8,
    /// `Some` for a row that folds others: whether it is open.
    pub open: Option<bool>,
    pub selected: bool,
    /// The filter's words in the title, byte ranges.
    pub marks: Vec<(usize, usize)>,
    /// The group's World visibility and whether it is shown.
    pub eye: Option<(Eye, bool)>,
    pub hit: Hit,
    /// The index of the group head this row is under (its own for a head).
    pub group: usize,
}

impl Line {
    /// The row's whole Dear ImGui label: its title, then its stable id.
    pub fn label(&self) -> String {
        format!("{}###{}", self.title, self.key)
    }
}

/// The open groups and folds, the keyboard's row and the Properties split,
/// kept across frames. While a filter is typed every group and fold with a
/// hit is open, save those closed since it changed.
#[derive(Clone, Debug, Default)]
pub struct TreeState {
    open: BTreeSet<String>,
    closed_in_filter: BTreeSet<String>,
    filter: String,
    seeded: bool,
    /// The row the arrow keys move from: the selection's, or a head's.
    pub cursor: Option<String>,
    /// The tree's share of the room Properties share with it.
    pub split: Option<f32>,
    sweep: Option<Drag<Vec<(BlockKind, usize)>>>,
}

impl TreeState {
    fn filtering(&self) -> bool {
        !self.filter.is_empty()
    }

    pub fn is_open(&self, key: &str) -> bool {
        if self.filtering() { !self.closed_in_filter.contains(key) } else { self.open.contains(key) }
    }

    pub fn set_open(&mut self, key: &str, open: bool) {
        let filtering = self.filtering();
        let set = if filtering { &mut self.closed_in_filter } else { &mut self.open };
        // The filter's set holds the closed ones.
        if open != filtering {
            set.insert(key.to_owned());
        } else {
            set.remove(key);
        }
    }

    /// Whether `key` is the row last picked, by a click or the arrows, and
    /// is open: closing a group lets it go.
    pub fn is_picked(&self, key: &str) -> bool {
        self.cursor.as_deref() == Some(key) && self.is_open(key)
    }

    /// Open `key` for good (a selection made elsewhere coming into view).
    pub fn reveal(&mut self, key: &str) {
        self.open.insert(key.to_owned());
        self.closed_in_filter.remove(key);
    }

    /// Take the filter's words; a new filter reopens every hit.
    pub fn set_filter(&mut self, filter: &str) {
        if filter != self.filter {
            self.filter = filter.to_owned();
            self.closed_in_filter.clear();
            self.sweep = None;
        }
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Open `key` the first time the tree is drawn, and never again.
    pub fn seed(&mut self, key: &str) {
        if !self.seeded {
            self.seeded = true;
            self.open.insert(key.to_owned());
        }
    }
}

/// The lines under construction, in drawing order.
pub struct Build<'s> {
    pub lines: Vec<Line>,
    state: &'s TreeState,
    group: usize,
}

impl<'s> Build<'s> {
    pub fn new(state: &'s TreeState) -> Self {
        Self { lines: Vec::new(), state, group: 0 }
    }

    fn push(&mut self, mut line: Line) {
        line.marks = match_ranges(self.state.filter(), &line.title);
        line.group = self.group;
        self.lines.push(line);
    }

    /// A group's head: its glyph, name and count. Whether it is open.
    pub fn group(&mut self, key: String, glyph: (&'static str, [f32; 4]), title: &str, count: String, eye: Option<(Eye, bool)>) -> bool {
        let open = self.state.is_open(&key);
        self.group = self.lines.len();
        self.push(Line {
            key,
            title: title.to_owned(),
            meta: count,
            tip: String::new(),
            glyph: Some(glyph),
            ink: theme::TEXT,
            depth: 0,
            open: Some(open),
            selected: false,
            marks: Vec::new(),
            eye,
            hit: Hit::Group,
            group: 0,
        });
        open
    }

    /// A row that folds the rows after it, `depth` in: whether it is open.
    pub fn fold(&mut self, key: String, glyph: (&'static str, [f32; 4]), title: &str, meta: String, depth: u8, selected: bool, hit: Hit) -> bool {
        let open = self.state.is_open(&key);
        self.push(Line {
            key,
            title: title.to_owned(),
            meta,
            tip: String::new(),
            glyph: Some(glyph),
            ink: theme::TEXT,
            depth,
            open: Some(open),
            selected,
            marks: Vec::new(),
            eye: None,
            hit,
            group: 0,
        });
        open
    }

    /// A leaf row.
    #[allow(clippy::too_many_arguments)]
    pub fn row(&mut self, key: String, glyph: Option<(&'static str, [f32; 4])>, title: String, meta: String, tip: String, depth: u8, selected: bool, ink: [f32; 4], hit: Hit) {
        self.push(Line { key, title, meta, tip, glyph, ink, depth, open: None, selected, marks: Vec::new(), eye: None, hit, group: 0 });
    }
}

/// The byte ranges of `text` the filter's words match, case aside, merged
/// and in order. A `#12` word names an index and marks nothing.
pub fn match_ranges(query: &str, text: &str) -> Vec<(usize, usize)> {
    let hay = text.to_ascii_lowercase();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for word in query.split_whitespace().filter(|w| !w.starts_with('#')) {
        let word = word.to_ascii_lowercase();
        let mut from = 0;
        while let Some(at) = hay[from..].find(&word) {
            let a = from + at;
            out.push((a, a + word.len()));
            from = a + word.len().max(1);
            if from >= hay.len() {
                break;
            }
        }
    }
    out.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// The group head to pin at the pane's top when row `first` is the
/// topmost in view: the head it is under, when that head has scrolled out.
pub fn sticky(lines: &[Line], first: Option<usize>) -> Option<usize> {
    let first = first?;
    let g = lines.get(first)?.group;
    (g < first).then_some(g)
}

/// What the tree did this frame.
#[derive(Clone, Debug, Default)]
pub struct Out {
    /// The row clicked, and whether twice.
    pub clicked: Option<usize>,
    pub double: bool,
    /// The row an arrow moved to.
    pub moved: Option<usize>,
    /// A group's eye clicked.
    pub eye: Option<Eye>,
    /// The placements a box takes, primary first.
    pub swept: Option<Vec<(BlockKind, usize)>>,
}

/// The eye's width at a group's right.
const EYE_W: f32 = 18.0;

/// Draw `lines` at the cursor in the pane that scrolls them, rows touching.
/// `reveal` is a row to bring into view. `on_row` runs after each row,
/// while it is the last item (its context menu, its drag).
pub fn draw(ui: &Ui, state: &mut TreeState, lines: &[Line], reveal: Option<usize>, selected: Option<&[(BlockKind, usize)]>, mut on_row: impl FnMut(&Line, &drawer::RowHit)) -> Out {
    let mut out = Out::default();
    let row_h = theme::row_h();
    let [x, start_y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let top = ui.cursor_pos()[1];
    let scroll = ui.scroll_y();
    let view_h = ui.window_size()[1];
    let first = (scroll > top).then(|| ((scroll - top) / row_h).floor() as usize).filter(|&i| i < lines.len());
    // The pinned head occupies the topmost row's slot. The next group
    // pushes it up as it enters, keeping that group's eye fully exposed.
    let pinned = sticky(lines, first).zip(first).map(|(g, i)| {
        let y = if lines.get(i + 1).is_some_and(|next| next.group == g) {
            ui.window_pos()[1]
        } else {
            start_y + i as f32 * row_h
        };
        (g, i, y)
    });
    let focused = ui.is_window_focused();
    let at = state.cursor.as_deref().and_then(|c| lines.iter().position(|l| l.key == c)).or_else(|| lines.iter().position(|l| l.selected));
    let view = selection::window(ui);
    let mut paint = None;
    let mut moving = false;
    if let Some(selected) = selected {
        let point = ui.io().mouse_pos();
        let gutter = crate::ui::kit::tokens::space::EDGE;
        let start = selection::pressed(ui, view)
            && (selection::Mode::at_press(ui) != selection::Mode::Replace || point[0] < x + gutter || point[1] >= start_y + lines.len() as f32 * row_h);
        if start && !pinned.is_some_and(|(_, _, y)| (y..y + row_h).contains(&point[1])) {
            state.sweep = Some(Drag::new(ui, [point[0] - x, point[1] - start_y], selected.to_vec()));
        }
        if let Some(mut sweep) = state.sweep.take() {
            match sweep.follow(ui) {
                Follow::Waiting => state.sweep = Some(sweep),
                Follow::Click => {}
                Follow::Cancelled => {
                    moving = true;
                    out.swept = Some(sweep.before);
                }
                Follow::Box { point, done } => {
                    moving = true;
                    if !done {
                        selection::scroll(ui, point, view);
                    }
                    let end = selection::clamp(point, view);
                    let y = end[1] - start_y;
                    out.swept = Some(swept(lines, row_h, y, &sweep));
                    if !done {
                        paint = Some(selection::bounds([x + sweep.from[0], start_y + sweep.from[1]], end));
                        state.sweep = Some(sweep);
                    }
                }
            }
        }
    } else {
        state.sweep = None;
    }

    // Rows touch: each row's own item takes no spacing after it
    // (`drawer::Row::draw`), so a row's menu keeps the usual spacing.
    {
        let mut clipper = ListClipper::new(lines.len()).items_height(row_h).begin(ui);
        if let Some(r) = reveal.filter(|&r| r < lines.len()) {
            clipper.include_item_by_index(r);
        }
        for i in clipper.iter() {
            if pinned.is_some_and(|(_, slot, _)| i == slot) {
                let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
                ui.dummy([w, row_h]);
                continue;
            }
            let l = &lines[i];
            let label = l.label();
            let cursor_here = focused && at == Some(i) && l.hit.is_head();
            let mut row = drawer::Row::new(&label, &l.title)
                .ink(l.ink)
                .indent(l.depth)
                .selected(l.selected || cursor_here)
                .meta(&l.meta, theme::FAINT)
                .meta_fit(theme::fit_key)
                .marks(&l.marks);
            if let Some((glyph, tone)) = l.glyph {
                row = row.glyph(glyph, tone);
            }
            if let Some(open) = l.open {
                row = row.fold(open);
            }
            if !l.tip.is_empty() {
                row = row.tip(&l.tip);
            }
            if l.eye.is_some() {
                row = row.trailing(drawer::trailing_width(&[EYE_W]));
            }
            let hit = match pinned {
                Some((_, slot, y)) if i == slot + 1 => row.draw_below(ui, y + row_h),
                _ => row.draw(ui),
            };
            if !moving && state.sweep.is_none() {
                on_row(l, &hit);
            }
            if hit.clicked && !moving {
                let chevron_end = hit.min[0] + crate::ui::controls::row_inset() + f32::from(l.depth) * drawer::GLYPH_STEP + 18.0;
                let on_chevron = l.open.is_some() && ui.io().mouse_pos()[0] < chevron_end;
                if l.hit.is_head() || on_chevron {
                    state.set_open(&l.key, !l.open.unwrap_or(false));
                    state.cursor = Some(l.key.clone());
                } else {
                    out.clicked = Some(i);
                    out.double = hit.double;
                }
            }
            if let Some((eye, on)) = l.eye {
                hit.trailing(ui);
                if eye_button(ui, &l.key, on, hit.hovered) {
                    out.eye = Some(eye);
                }
                hit.end(ui);
            }
        }
    }

    // The arrows, while the tree has the keys and nothing is typed in.
    let mut scroll_to = reveal;
    if focused && !moving && !ui.is_any_item_active() {
        let shape = || lines.iter().map(|l| (usize::from(l.depth), l.open)).collect();
        match tree_step(ui, at, lines.len(), (view_h / row_h) as usize, shape) {
            Some(Step::Move(i)) => {
                state.cursor = Some(lines[i].key.clone());
                out.moved = Some(i);
                scroll_to = Some(i);
            }
            Some(Step::Open(i)) => state.set_open(&lines[i].key, true),
            Some(Step::Close(i)) => state.set_open(&lines[i].key, false),
            None => {}
        }
    }
    if let Some(i) = out.clicked {
        state.cursor = Some(lines[i].key.clone());
    }
    if let Some(i) = scroll_to.filter(|&i| i < lines.len()) {
        let y = top + i as f32 * row_h;
        // Below the pinned head, above the foot.
        if y < scroll + row_h || y + row_h > scroll + view_h {
            ui.set_scroll_y((y - view_h * 0.5).max(0.0));
        }
    }

    if let Some((g, _, band_y)) = pinned {
        let l = &lines[g];
        let back = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, band_y]);
        let mut row = drawer::Row::new("##outline-pinned", &l.title).meta(&l.meta, theme::FAINT).fold(true).tip("Close the group");
        if let Some((glyph, tone)) = l.glyph {
            row = row.glyph(glyph, tone);
        }
        let hit = row.draw(ui);
        if hit.clicked {
            state.set_open(&l.key, false);
            ui.set_scroll_y((top + g as f32 * row_h).max(0.0));
        }
        theme::paint().add_line([x, hit.max[1] - 0.5], [x + w, hit.max[1] - 0.5], theme::RULE).build();
        ui.set_cursor_screen_pos(back);
        let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
        ui.dummy([0.0, 0.0]);
    }
    if let Some(paint) = paint {
        selection::paint(view, paint);
    }
    out
}

fn swept(lines: &[Line], row_h: f32, end: f32, sweep: &Drag<Vec<(BlockKind, usize)>>) -> Vec<(BlockKind, usize)> {
    let range = selection::rows(sweep.from[1], end, row_h, lines.len());
    let mut hits = BTreeSet::new();
    for line in &lines[range] {
        match &line.hit {
            Hit::Placement(kind, index) => { hits.insert((*kind, *index)); }
            Hit::Label(index) => { hits.insert((BlockKind::NetgameFlags, *index)); }
            Hit::Fold(all) => hits.extend(all.iter().copied()),
            _ => {}
        }
    }
    let base = sweep.before.iter().copied().collect();
    selection::primary_first(sweep.mode.apply(&base, hits), sweep.before.first().copied())
}

/// A group's eye: shown while the row is under the pointer or the group
/// is hidden, struck through while hidden. Whether it was clicked.
fn eye_button(ui: &Ui, key: &str, on: bool, row_hovered: bool) -> bool {
    let h = theme::control_h();
    let [x, y] = ui.cursor_screen_pos();
    let (clicked, hovered, _) = theme::press_box(ui, &format!("##eye-{key}"), [EYE_W, h]);
    if !on || row_hovered || hovered {
        let ink = if hovered { theme::TEXT } else if on { theme::DIM } else { theme::FAINT };
        let dl = theme::paint();
        let gw = ui.calc_text_size(icon::EYE)[0];
        let ty = (y + (h - ui.text_line_height()) * 0.5).round();
        dl.add_text([(x + (EYE_W - gw) * 0.5).round(), ty], ink, icon::EYE);
        if !on {
            dl.add_line([x + 3.0, y + h - 5.0], [x + EYE_W - 3.0, y + 5.0], ink).thickness(1.5).build();
        }
    }
    if hovered {
        tips::says(ui, if on { "Hide in the World" } else { "Show in the World" });
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_marks_every_word_it_matched_case_aside() {
        assert_eq!(match_ranges("", "cov_floodlight"), vec![]);
        assert_eq!(match_ranges("flood", "cov_floodlight"), vec![(4, 9)]);
        assert_eq!(match_ranges("COV light", "cov_floodlight"), vec![(0, 3), (9, 14)]);
        // Overlapping words are one mark; an index word marks nothing.
        assert_eq!(match_ranges("flood oodli #3", "cov_floodlight"), vec![(4, 11)]);
        assert_eq!(match_ranges("o", "oo"), vec![(0, 2)]);
    }

    fn line(key: &str, depth: u8, open: Option<bool>, group: usize) -> Line {
        Line {
            key: key.into(),
            title: key.into(),
            meta: String::new(),
            tip: String::new(),
            glyph: None,
            ink: theme::TEXT,
            depth,
            open,
            selected: false,
            marks: Vec::new(),
            eye: None,
            hit: if depth == 0 { Hit::Group } else { Hit::Placement(BlockKind::Scenery, 0) },
            group,
        }
    }

    #[test]
    fn arrows_walk_the_rows_and_open_and_close_the_folds() {
        // ▾ Scenery / a / ▸ fold / ▸ Weapons
        let shape = [(0, Some(true)), (1, None), (1, Some(false)), (0, Some(false))];
        assert_eq!(step(&shape, None, Arrow::Down), Some(Step::Move(0)));
        assert_eq!(step(&shape, Some(0), Arrow::Down), Some(Step::Move(1)));
        assert_eq!(step(&shape, Some(3), Arrow::Down), None);
        assert_eq!(step(&shape, Some(0), Arrow::Up), None);
        // Right opens a closed fold, then steps into an open one.
        assert_eq!(step(&shape, Some(2), Arrow::Right), Some(Step::Open(2)));
        assert_eq!(step(&shape, Some(0), Arrow::Right), Some(Step::Move(1)));
        assert_eq!(step(&shape, Some(1), Arrow::Right), None);
        // Left closes an open group, and from a row goes to its head.
        assert_eq!(step(&shape, Some(0), Arrow::Left), Some(Step::Close(0)));
        assert_eq!(step(&shape, Some(2), Arrow::Left), Some(Step::Move(0)));
        assert_eq!(step(&shape, Some(3), Arrow::Left), None);
        assert_eq!(step(&[], None, Arrow::Down), None);
    }

    #[test]
    fn a_groups_head_is_pinned_once_it_scrolls_out() {
        let lines = vec![line("block-Scenery", 0, Some(true), 0), line("a", 1, None, 0), line("b", 1, None, 0), line("block-Weapons", 0, Some(false), 3)];
        assert_eq!(sticky(&lines, None), None);
        assert_eq!(sticky(&lines, Some(0)), None);
        assert_eq!(sticky(&lines, Some(2)), Some(0));
        assert_eq!(sticky(&lines, Some(3)), None);
    }

    #[test]
    fn a_partial_scroll_leaves_separate_targets_for_the_pin_the_next_row_and_its_eye() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([500.0, 360.0], 1.0) else {
            return;
        };
        let mut lines = [
            line("Scenery", 0, Some(true), 0),
            line("a", 1, None, 0),
            line("b", 1, None, 0),
            line("Weapons", 0, Some(false), 3),
        ];
        lines[3].eye = Some((Eye::Block(BlockKind::Weapons), true));
        let mut state = TreeState::default();
        for frame in 0..3 {
            h.draw(|ui| {
                let _compact = theme::density(ui, theme::Density::Compact);
                ui.window("Outline").size([380.0, 240.0], dear_imgui_rs::Condition::Always).build(|| {
                    theme::inset_pane(ui, "##tree", [0.0, 120.0], || {
                        let top = ui.cursor_pos()[1];
                        draw(ui, &mut state, &lines, None, None, |_, _| {});
                        ui.dummy([1.0, 160.0]);
                        // Scroll 12 pt into a, then b, the group's last row.
                        ui.set_scroll_y(top + (frame + 1) as f32 * theme::row_h() + 12.0);
                    });
                });
            }).unwrap();
            if frame == 0 {
                continue;
            }
            let rect = |id: &str| h.scene.items.iter().find(|i| i.label == id).unwrap().rect;
            let pin = rect("##outline-pinned");
            let next = rect("Weapons###Weapons");
            assert_eq!(rect("##eye-Weapons")[1], next[1]);
            if frame == 1 {
                let child = rect("b###b");
                assert_eq!(pin[3], child[1]);
                assert_eq!(child[3], next[1]);
                assert_eq!(child[3] - child[1], theme::ROW_H_COMPACT - 12.0);
            } else {
                assert_eq!(pin[3], next[1]);
            }
        }
    }

    #[test]
    fn a_filter_opens_every_hit_until_closed_and_a_new_one_reopens_them() {
        let mut s = TreeState::default();
        s.seed("block-Scenery");
        s.seed("block-Weapons");
        assert!(s.is_open("block-Scenery"));
        assert!(!s.is_open("block-Weapons"), "only the first draw seeds");
        s.set_filter("rifle");
        assert!(s.is_open("block-Weapons"));
        s.set_open("block-Weapons", false);
        assert!(!s.is_open("block-Weapons"));
        s.set_filter("rifle");
        assert!(!s.is_open("block-Weapons"), "the same words keep it closed");
        s.set_filter("rifl");
        assert!(s.is_open("block-Weapons"));
        // Clearing the filter brings back the folds as they were.
        s.set_filter("");
        assert!(s.is_open("block-Scenery"));
        assert!(!s.is_open("block-Weapons"));
        s.reveal("block-Weapons");
        assert!(s.is_open("block-Weapons"));
    }
}

/// Only group keys and the filter belong to the restart record. The row
/// cursor can name a placement slot that now belongs to another object.
#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(in crate::ui) struct Restart {
    open: BTreeSet<String>,
    closed_in_filter: BTreeSet<String>,
    filter: String,
    seeded: bool,
    split: Option<f32>,
}

impl TreeState {
    pub(in crate::ui) fn restart(&self) -> Restart {
        Restart {
            open: self.open.clone(),
            closed_in_filter: self.closed_in_filter.clone(),
            filter: self.filter.clone(),
            seeded: self.seeded,
            split: self.split,
        }
    }

    pub(in crate::ui) fn from_restart(kept: Restart) -> Self {
        Self {
            open: kept.open,
            closed_in_filter: kept.closed_in_filter,
            filter: kept.filter,
            seeded: kept.seeded,
            split: kept.split.filter(|s| s.is_finite() && (0.0..=1.0).contains(s)),
            cursor: None,
            sweep: None,
        }
    }
}
