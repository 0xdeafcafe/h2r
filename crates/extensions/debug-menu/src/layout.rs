//! The menu as lines for the host overlay (docs/extensions/debug-menu/debug-menu.md
//! "Layout"): a title bar with the breadcrumb, the pinned header (status)
//! right under it, the search being typed, a window of rows around the
//! cursor (label left, value right, a page's chevron in one column just
//! after the labels), what the selected row is or why it is greyed, the
//! call it makes, the last result and the window's own notices, and the
//! controls of the device last used. Parts are split by [`Tone::Rule`]
//! lines, which the overlay draws as thin lines, not characters. Fixed
//! width ([`Look::cols`]), so the overlay is one block.

use crate::model::{Device, Edit, Menu, PAGE};

/// Characters a line.
pub const COLS: usize = 64;
/// The most a value takes of a line.
pub const VALUE_COLS: usize = 40;
/// Characters a line of a [`Look::Classic`] page: the original's 400-wide
/// bars, at this font's 8 to its 10.
pub const CLASSIC_COLS: usize = 40;
/// The most a value takes of a [`Look::Classic`] line.
pub const CLASSIC_VALUE_COLS: usize = 16;
/// The page whose look, and its sub-pages' (`cheats/...`), is
/// [`Look::Classic`]: the original debug menu's Cheats menu.
pub const CLASSIC_PAGE: &str = "cheats";
/// Rows shown at once; the rest scroll.
pub const ROWS: usize = PAGE;
/// Between the parts of the status line and of the controls.
pub const SEP: &str = " \u{b7} ";
/// The header takes at most this many lines.
const HEADER_LINES: usize = 2;
/// The selected row's description takes at most this many lines.
const HELP_LINES: usize = 2;
/// The same on a [`Look::Classic`] page, whose lines are shorter.
const CLASSIC_HELP_LINES: usize = 3;
/// A result or a window notice takes at most this many lines.
const NOTICE_LINES: usize = 3;
/// Columns between a page row's label and its chevron.
const CHEVRON_GAP: usize = 2;

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The first line: drawn on the title bar.
    Title,
    Normal,
    /// The row under the cursor: drawn on a bar the panel's width.
    Selected,
    /// A row that can't change now (and the reason why).
    Greyed,
    /// Help, status and controls.
    Hint,
    /// An error from the last change, or a window notice about a failure.
    Error,
    /// What the last change did, or a window notice that something is ready.
    Done,
    /// A heading among the rows: its label, then a thin line to the edge.
    Heading,
    /// A thin line across the panel between its parts. Its text is empty.
    Rule,
}

/// How the page shown is laid out and drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Ours: [`COLS`] wide, the selected row's agent call under its help,
    /// the full controls.
    #[default]
    Standard,
    /// The original debug menu's Cheats page and the pages under it
    /// ([`CLASSIC_PAGE`]): [`CLASSIC_COLS`] wide like its bars, no agent
    /// call, the short controls ([`short_controls`]), and a long title cut
    /// to its last two pages or its last.
    Classic,
}

impl Look {
    /// The look of the page with section id `id` ([`crate::Section::id`]).
    pub fn of(id: &str) -> Look {
        let under = id.strip_prefix(CLASSIC_PAGE).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        if under { Look::Classic } else { Look::Standard }
    }

    /// The look of what `m` shows: its page's, or [`Look::Standard`] on
    /// the first page and while a search lists rows from every page.
    pub fn shown(m: &Menu) -> Look {
        if m.typing() || !m.filter().is_empty() {
            return Look::Standard;
        }
        m.current().map_or(Look::Standard, |s| Look::of(&s.id))
    }

    /// Characters a line.
    pub fn cols(self) -> usize {
        match self {
            Look::Standard => COLS,
            Look::Classic => CLASSIC_COLS,
        }
    }

    /// The most a value takes of a line.
    pub fn value_cols(self) -> usize {
        match self {
            Look::Standard => VALUE_COLS,
            Look::Classic => CLASSIC_VALUE_COLS,
        }
    }

    fn help_lines(self) -> usize {
        match self {
            Look::Standard => HELP_LINES,
            Look::Classic => CLASSIC_HELP_LINES,
        }
    }

    fn controls(self, d: Device) -> &'static str {
        match self {
            Look::Standard => controls(d),
            Look::Classic => short_controls(d),
        }
    }
}

/// One line of the overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
    /// The row this line shows, for a renderer that draws a row's parts
    /// apart (the app's overlay); `None` on every other line.
    pub row: Option<RowInfo>,
    /// The page's look, on the open menu's title line; `None` on every
    /// other line.
    pub look: Option<Look>,
}

/// What a row line shows, as the layout knew it, so a renderer never
/// reads it back out of [`Line::text`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowInfo {
    /// Its place from 0 in the list shown (the page's rows, or a search's
    /// results), a heading taking a place too, whether or not the window
    /// shows the rows above it.
    pub index: usize,
    /// Its number as drawn, from 1: the rows up to it in the list shown,
    /// headings not counted.
    pub number: usize,
    /// The whole label, uncut.
    pub label: String,
    pub kind: RowKind,
    /// What [`crate::model::Row::shown`] says, uncut and without the
    /// `< >`; empty for a page or a call.
    pub value: String,
    /// Under the cursor, and left and right change it (the text's `< >`).
    pub stepping: bool,
    /// Under the cursor.
    pub selected: bool,
    /// Can't change now (the help line says why).
    pub disabled: bool,
    pub starred: bool,
}

/// What a row does when selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Opens a page (the text's chevron).
    Page,
    /// Makes a call.
    Command,
    /// Shows a value, and changes it when it can.
    Value,
}

fn line(text: impl Into<String>, tone: Tone) -> Line {
    Line {
        text: text.into(),
        tone,
        row: None,
        look: None,
    }
}

/// The typed side of row `r`, at `index` in its list and numbered `number`.
fn row_info(index: usize, number: usize, r: &crate::model::Row, selected: bool, starred: bool) -> RowInfo {
    let kind = match r.edit {
        Edit::Open(_) => RowKind::Page,
        Edit::Action(_) => RowKind::Command,
        _ => RowKind::Value,
    };
    RowInfo {
        index,
        number,
        label: r.label.clone(),
        kind,
        value: if kind == RowKind::Value { r.shown() } else { String::new() },
        stepping: steps(r) && selected,
        selected,
        disabled: r.disabled.is_some(),
        starred,
    }
}

/// Left and right change `r` (the selected one shows `< >`).
fn steps(r: &crate::model::Row) -> bool {
    matches!(
        r.edit,
        Edit::Bool | Edit::Int { .. } | Edit::Float { .. } | Edit::Choice(_)
    ) && r.disabled.is_none()
        && r.set.is_some()
}

/// A rule after the last line, unless there is one already, or nothing
/// but the title bar (which is its own edge).
fn push_rule(out: &mut Vec<Line>) {
    if out
        .last()
        .is_some_and(|l| !matches!(l.tone, Tone::Rule | Tone::Title))
    {
        out.push(line("", Tone::Rule));
    }
}

/// What to say about the controls, for the device last used.
pub fn controls(d: Device) -> &'static str {
    match d {
        Device::Keyboard => CONTROLS,
        Device::Touchpad => {
            "swipe move/change \u{b7} click select \u{b7} 2 fingers back \u{b7} Y star"
        }
        Device::Pad => {
            "D-pad move/change \u{b7} A select \u{b7} B back \u{b7} LB/RB page \u{b7} Start close"
        }
    }
}

/// The controls before any input: the keyboard's.
pub const CONTROLS: &str =
    "arrows move/change \u{b7} Enter select \u{b7} Esc back \u{b7} F star \u{b7} / search";

/// [`controls`] in [`CLASSIC_COLS`], for a [`Look::Classic`] page.
pub fn short_controls(d: Device) -> &'static str {
    match d {
        Device::Keyboard => "arrows \u{b7} Enter \u{b7} Esc \u{b7} F star \u{b7} / search",
        Device::Touchpad => "swipe \u{b7} click \u{b7} 2 fingers back \u{b7} Y star",
        Device::Pad => "D-pad \u{b7} A select \u{b7} B back \u{b7} Start close",
    }
}

/// The title for the pages `path` in `cols`: `DEBUG MENU > ...` cut at
/// the end; on a [`Look::Classic`] page, when that is too long, the last
/// two pages (`Drop Objects > Human Weapons`), else the last, cut.
fn title(path: &[&str], look: Look, cols: usize) -> String {
    let full = std::iter::once("DEBUG MENU").chain(path.iter().copied()).collect::<Vec<_>>().join(" > ");
    if look == Look::Standard || full.chars().count() <= cols {
        return fit(&full, cols);
    }
    if let [.., parent, leaf] = path {
        let two = format!("{parent} > {leaf}");
        if two.chars().count() <= cols {
            return two;
        }
    }
    fit(path.last().copied().unwrap_or("DEBUG MENU"), cols)
}

/// The lines for `m` (whether it is open or not: callers check).
pub fn lines(m: &Menu) -> Vec<Line> {
    lines_with(m, &[])
}

/// The lines for `m` with the window's own notices (a build banner, the
/// paired editor's status) inside the panel, above the controls, so
/// nothing is drawn over the open menu. A notice's text may hold several
/// lines (`\n`); its tone is kept.
pub fn lines_with(m: &Menu, notices: &[Line]) -> Vec<Line> {
    let look = Look::shown(m);
    let cols = look.cols();
    let mut out = vec![Line {
        look: Some(look),
        ..line(title(&m.path(), look, cols), Tone::Title)
    }];
    let header = header_lines(m, cols);
    if !header.is_empty() {
        out.extend(header);
        push_rule(&mut out);
    }
    if m.typing() || !m.filter().is_empty() {
        out.push(line(
            fit(&format!("search: {}_", m.filter()), cols),
            Tone::Normal,
        ));
        push_rule(&mut out);
    }
    let rows = m.rows();
    let starred = m.starred();
    let cursor = m.cursor().min(rows.len().saturating_sub(1));
    let (from, to) = window(rows.len(), cursor, ROWS);
    // Each row's number: headings take none.
    let numbers: Vec<usize> = rows
        .iter()
        .scan(0, |n, r| {
            *n += usize::from(!r.heading);
            Some(*n)
        })
        .collect();
    // One chevron column for the pages shown, just after their longest
    // label, so a chevron sits by its label rather than at the far edge.
    let chevron_at = rows[from..to]
        .iter()
        .filter(|r| matches!(r.edit, Edit::Open(_)) && !r.heading)
        .map(|r| r.label.chars().count())
        .max()
        .unwrap_or(0)
        .min(cols - 2 - CHEVRON_GAP - 1);
    if from > 0 {
        out.push(line(format!("  ... {from} more"), Tone::Hint));
    }
    for (i, r) in rows.iter().enumerate().take(to).skip(from) {
        if r.heading {
            out.push(line(fit(&format!("  {}", r.label), cols), Tone::Heading));
            continue;
        }
        let star = starred.get(i).copied().unwrap_or(false);
        let row = Some(row_info(i, numbers[i], r, i == cursor, star));
        let mark = match (i == cursor, star) {
            (true, true) => ">*",
            (true, false) => "> ",
            (false, true) => " *",
            (false, false) => "  ",
        };
        let tone = match (i == cursor, r.disabled.is_some()) {
            (true, _) => Tone::Selected,
            (false, true) => Tone::Greyed,
            (false, false) => Tone::Normal,
        };
        if matches!(r.edit, Edit::Open(_)) {
            out.push(Line {
                row,
                ..line(page_text(mark, &r.label, chevron_at), tone)
            });
            continue;
        }
        let mut value = r.shown();
        if steps(r) && i == cursor {
            value = format!("< {value} >");
        }
        out.push(Line {
            row,
            ..line(row_text(mark, &r.label, &value, cols, look.value_cols()), tone)
        });
    }
    if to < rows.len() {
        out.push(line(format!("  ... {} more", rows.len() - to), Tone::Hint));
    }
    push_rule(&mut out);
    if let Some(r) = rows.get(cursor) {
        let (text, tone) = match &r.disabled {
            Some(why) => (why.clone(), Tone::Greyed),
            None => (r.about.clone(), Tone::Hint),
        };
        for l in clip(wrap_phrases(&text, cols), look.help_lines(), cols) {
            out.push(line(l, tone));
        }
    }
    if look == Look::Standard
        && let Some(c) = m.selected_call()
    {
        out.push(line(fit_mid(&format!("agent: {c}"), cols), Tone::Hint));
    }
    if let Some(t) = m.toast() {
        out.extend(toast_line(t, cols));
    }
    for n in notices {
        out.extend(notice_lines(&n.text, n.tone, cols));
    }
    push_rule(&mut out);
    out.push(line(fit(look.controls(m.device()), cols), Tone::Hint));
    out
}

/// The result toast alone, for the overlay while the menu is closed.
pub fn toast_lines(m: &Menu) -> Vec<Line> {
    m.toast().map(|t| toast_line(t, COLS)).unwrap_or_default()
}

fn toast_line(t: &crate::model::Toast, cols: usize) -> Vec<Line> {
    let tone = if t.error { Tone::Error } else { Tone::Done };
    notice_lines(&t.text, tone, cols)
}

/// `text` (split at `\n`, each line wrapped on phrases to `cols`) in at
/// most [`NOTICE_LINES`] lines of `tone`.
fn notice_lines(text: &str, tone: Tone, cols: usize) -> Vec<Line> {
    let wrapped: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .flat_map(|l| wrap_phrases(l, cols))
        .collect();
    clip(wrapped, NOTICE_LINES, cols)
        .into_iter()
        .map(|l| line(l, tone))
        .collect()
}

/// `lines` cut to `max`: the last one holds the rest, cut with `..` to
/// `cols`.
fn clip(mut lines: Vec<String>, max: usize, cols: usize) -> Vec<String> {
    if lines.len() > max && max > 0 {
        let rest = lines[max - 1..].join(" ");
        lines.truncate(max - 1);
        lines.push(fit(&rest, cols));
    }
    lines
}

/// The pinned header: its rows as `label value`, side by side and split
/// by [`SEP`], in at most [`HEADER_LINES`] lines of `cols`.
fn header_lines(m: &Menu, cols: usize) -> Vec<Line> {
    let parts: Vec<String> = m
        .header_rows()
        .iter()
        .map(|r| match (r.label.is_empty(), r.shown()) {
            (true, v) => v,
            (false, v) if v.is_empty() => r.label.clone(),
            (false, v) => format!("{} {v}", r.label),
        })
        // A row that is a whole status line (`sources::header`) breaks
        // between its parts, not mid-part, when it runs past a line.
        .flat_map(|s| s.split(SEP).map(str::to_owned).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect();
    let sep = SEP.chars().count();
    let mut lines: Vec<String> = Vec::new();
    for p in parts {
        let p = fit(&p, cols);
        match lines.last_mut() {
            Some(l) if l.chars().count() + sep + p.chars().count() <= cols => {
                l.push_str(SEP);
                l.push_str(&p);
            }
            _ => lines.push(p),
        }
    }
    lines
        .into_iter()
        .take(HEADER_LINES)
        .map(|l| line(l, Tone::Hint))
        .collect()
}


/// `[from, to)` of `n` rows showing `size` with `cursor` inside, kept
/// away from the edges when it can be.
pub fn window(n: usize, cursor: usize, size: usize) -> (usize, usize) {
    if n <= size {
        return (0, n);
    }
    let from = cursor.saturating_sub(size / 2).min(n - size);
    (from, from + size)
}

/// `mark label ..... value` in `cols`, the value cut to `value_cols`, the
/// label cut first.
fn row_text(mark: &str, label: &str, value: &str, cols: usize, value_cols: usize) -> String {
    let value = fit_value(value, value_cols);
    let room = cols - mark.chars().count() - value.chars().count() - 1;
    let label = fit(label, room);
    let pad = room - label.chars().count() + 1;
    format!("{mark}{label}{}{value}", " ".repeat(pad))
}

/// A page row: `mark label`, then its chevron [`CHEVRON_GAP`] columns
/// after column `at` (the longest page label shown), the label cut first.
fn page_text(mark: &str, label: &str, at: usize) -> String {
    let at = at.max(1);
    let label = fit(label, at);
    let pad = at - label.chars().count() + CHEVRON_GAP;
    format!("{mark}{label}{}>", " ".repeat(pad))
}

/// A value cut to `max`: a path keeps its start and its end.
pub fn fit_value(v: &str, max: usize) -> String {
    if v.contains('/') || v.contains('\\') {
        fit_mid(v, max)
    } else {
        fit(v, max)
    }
}

/// `s` cut to `max` characters, ending in `..` when cut.
pub fn fit(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    if max <= 2 {
        return ".".repeat(max);
    }
    s.chars().take(max - 2).chain("..".chars()).collect()
}

/// `s` cut to `max` characters with `..` in the middle, so a path keeps
/// its root and its file name.
pub fn fit_mid(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_owned();
    }
    if max <= 2 {
        return ".".repeat(max);
    }
    let keep = max - 2;
    let tail = keep / 2;
    let head = keep - tail;
    s.chars()
        .take(head)
        .chain("..".chars())
        .chain(s.chars().skip(n - tail))
        .collect()
}

/// `s` broken into lines of at most `width`, at spaces where it can be.
pub fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let word: String = word.chars().take(width).collect();
        let need = cur.chars().count() + usize::from(!cur.is_empty()) + word.chars().count();
        if need > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `s` broken into lines of at most `width`: at the end of a phrase
/// (after `,` `;` `:` `.`, or before ` - `) when one is at least half a
/// line in, else at a space, else mid-word. Text that fits stays one
/// line; a longer one breaks where a reader would pause, not mid-phrase.
pub fn wrap_phrases(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s.split_whitespace().collect::<Vec<_>>().join(" ");
    while width > 0 && rest.chars().count() > width {
        let mut phrase = None;
        let mut word = None;
        for (i, c) in rest.char_indices() {
            if c != ' ' {
                continue;
            }
            let n = rest[..i].chars().count();
            if n > width {
                break;
            }
            word = Some(i);
            let ends_phrase =
                rest[..i].ends_with([',', ';', ':', '.']) || rest[i..].starts_with(" - ");
            if ends_phrase && n * 2 >= width {
                phrase = Some(i);
            }
        }
        match phrase.or(word) {
            Some(i) => {
                out.push(rest[..i].to_owned());
                rest = rest[i + 1..].to_owned();
            }
            None => {
                let head: String = rest.chars().take(width).collect();
                rest = rest[head.len()..].trim_start().to_owned();
                out.push(head);
            }
        }
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::*;
    use crate::model::{Answer, Call, Nav, Row, Section, Setter};

    const NOW: Duration = Duration::ZERO;

    fn page(_: &[Answer]) -> Vec<Row> {
        let set = Setter::new("t.set", json!({}), "on");
        vec![
            Row::info("grenade", "Frag  Grenade"),
            Row::heading("Other"),
            Row::toggle("fog", true, set.clone()).disabled("needs a restart"),
            Row::toggle("god", false, set),
            Row::open("Drop Objects", "t/drop"),
            Row::action("teleport", Call::bare("t.go")),
        ]
    }

    const ABOUT: &str = "the local players take no damage, from anything at all, until it is off";
    const WHY: &str = "this game does not offer this cheat, so its row stays here, greyed";

    /// A classic page, as the Cheats page is laid out.
    fn cheats(_: &[Answer]) -> Vec<Row> {
        vec![
            Row::toggle("deathless player", false, Setter::new("t.set", json!({}), "on")).about(ABOUT),
            Row::action("teleport to camera", Call::bare("t.go")).disabled(WHY),
            Row::open("Drop Objects", "cheats/drop"),
            Row::heading("Other cheats"),
            Row::action("active camouflage off", Call::bare("t.off")),
        ]
    }

    fn drop_page(_: &[Answer]) -> Vec<Row> {
        vec![Row::open("Human Weapons", "cheats/drop/human_weapons")]
    }

    fn weapons(_: &[Answer]) -> Vec<Row> {
        vec![Row::action("Battle Rifle", Call::new("t.spawn", json!({"tag": "0xe1230045"})))]
    }

    fn sections() -> Vec<Section> {
        let s = |id: &str, title: &str, rows: crate::model::RowsFn| Section {
            id: id.into(),
            title: title.into(),
            about: String::new(),
            calls: vec![Call::bare("t.list")],
            rows,
        };
        vec![
            s("t", "T", page),
            s("cheats", "Cheats", cheats),
            s("cheats/drop", "Drop Objects", drop_page),
            s("cheats/drop/human_weapons", "Human Weapons", weapons),
        ]
    }

    /// Moves the cursor down (it wraps) to the row labelled `label`.
    fn to(m: &mut Menu, label: &str) {
        for _ in 0..32 {
            if m.selected().is_some_and(|r| r.label == label) {
                return;
            }
            m.nav(Nav::Down, NOW);
        }
        panic!("no row {label}: {:?}", m.rows());
    }

    /// The pages `path` entered from the first page, each listing answered,
    /// the cursor on `label`.
    fn open(path: &[&str], label: &str) -> Menu {
        let mut m = Menu::with_sections(sections());
        m.open(NOW);
        for p in path {
            to(&mut m, p);
            m.nav(Nav::Select, NOW);
            for (id, _) in m.take_outbox() {
                m.answer(id, Ok(Value::Null), NOW);
            }
        }
        to(&mut m, label);
        m
    }

    /// The test page entered, the cursor on `label`.
    fn menu_on(label: &str) -> Menu {
        open(&["T"], label)
    }

    /// The text of the lines of `tone` that show no row, joined by spaces.
    fn said(l: &[Line], tone: Tone) -> String {
        l.iter()
            .filter(|x| x.tone == tone && x.row.is_none())
            .map(|x| x.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn row<'a>(l: &'a [Line], label: &str) -> (&'a Line, &'a RowInfo) {
        l.iter()
            .find_map(|l| l.row.as_ref().filter(|r| r.label == label).map(|r| (l, r)))
            .unwrap_or_else(|| panic!("no row {label}: {l:?}"))
    }

    #[test]
    fn a_value_with_two_spaces_in_a_row_is_carried_whole() {
        let l = lines(&menu_on("god"));
        let (line, r) = row(&l, "grenade");
        assert_eq!(r.value, "Frag  Grenade");
        assert_eq!(r.kind, RowKind::Value);
        assert_eq!((r.index, r.selected, r.disabled, r.stepping), (0, false, false, false));
        assert!(line.text.ends_with(" Frag  Grenade"), "{line:?}");
        assert_eq!(line.tone, Tone::Normal);
    }

    #[test]
    fn a_selected_greyed_row_is_selected_and_disabled_and_does_not_step() {
        let l = lines(&menu_on("fog"));
        let (line, r) = row(&l, "fog");
        assert_eq!(line.tone, Tone::Selected);
        assert!(r.selected && r.disabled && !r.stepping, "{r:?}");
        assert_eq!(r.value, "on");
        // The text keeps its shape: the mark, no `< >`.
        assert!(line.text.starts_with("> fog") && line.text.ends_with(" on"), "{line:?}");
        // Its reason is the help line.
        assert!(l.iter().any(|x| x.text == "needs a restart" && x.tone == Tone::Greyed));
    }

    #[test]
    fn rows_carry_their_place_kind_and_star_and_other_lines_none() {
        let mut m = menu_on("god");
        let before = lines(&m);
        let (_, god) = row(&before, "god");
        assert_eq!((god.index, god.kind, god.selected, god.stepping), (3, RowKind::Value, true, true));
        assert_eq!(god.number, 3, "the heading above takes no number");
        assert_eq!(god.value, "off", "without the `< >`");
        m.nav(Nav::Favourite, NOW);
        let l = lines(&m);
        let (line, god) = row(&l, "god");
        assert!(god.starred && line.text.starts_with(">*"), "{line:?}");
        let (line, drop) = row(&l, "Drop Objects");
        assert_eq!((drop.index, drop.kind, drop.value.as_str()), (4, RowKind::Page, ""));
        assert!(line.text.ends_with('>'));
        let (_, go) = row(&l, "teleport");
        assert_eq!((go.index, go.kind, go.value.as_str()), (5, RowKind::Command, ""));
        // Only the five rows carry one: not the title, heading, rules or hints.
        assert_eq!(l.iter().filter(|x| x.row.is_some()).count(), 5, "{l:?}");
        assert!(
            l.iter()
                .filter(|x| matches!(x.tone, Tone::Title | Tone::Heading | Tone::Rule | Tone::Hint))
                .all(|x| x.row.is_none())
        );
        // Only the title carries the page's look.
        assert_eq!(l[0].look, Some(Look::Standard));
        assert!(l[1..].iter().all(|x| x.look.is_none()));
    }

    #[test]
    fn headings_take_no_number() {
        let l = lines(&open(&["Cheats"], "deathless player"));
        let n = |label| row(&l, label).1.clone();
        assert_eq!((n("deathless player").number, n("Drop Objects").number), (1, 3));
        let after = n("active camouflage off");
        assert_eq!((after.index, after.number), (4, 4), "its place counts the heading; its number does not");
    }

    #[test]
    fn a_classic_page_is_forty_wide_with_its_help_wrapped_short_controls_and_no_call() {
        let m = open(&["Cheats"], "deathless player");
        assert!(m.selected_call().is_some(), "the row has a call; the page does not show it");
        let l = lines(&m);
        assert_eq!((l[0].text.as_str(), l[0].look), ("DEBUG MENU > Cheats", Some(Look::Classic)));
        assert!(l.iter().all(|x| x.text.chars().count() <= CLASSIC_COLS), "{l:?}");
        assert!(!l.iter().any(|x| x.text.starts_with("agent:")), "{l:?}");
        // The help is wrapped whole, not cut, then the short controls.
        assert!(ABOUT.chars().count() > CLASSIC_COLS);
        assert!(said(&l, Tone::Hint).starts_with(ABOUT), "{l:?}");
        assert_eq!(l.last().unwrap().text, short_controls(Device::Keyboard));
        // A row's text is the classic width too, its value at the end.
        let (line, _) = row(&l, "deathless player");
        assert_eq!(line.text.chars().count(), CLASSIC_COLS);
        assert!(line.text.ends_with("< off >"), "{line:?}");
    }

    #[test]
    fn a_greyed_rows_reason_wraps_on_a_classic_page() {
        let l = lines(&open(&["Cheats"], "teleport to camera"));
        let (_, r) = row(&l, "teleport to camera");
        assert!(r.selected && r.disabled);
        assert!(WHY.chars().count() > CLASSIC_COLS);
        assert_eq!(said(&l, Tone::Greyed), WHY);
        assert!(l.iter().all(|x| x.text.chars().count() <= CLASSIC_COLS), "{l:?}");
    }

    #[test]
    fn a_long_classic_title_keeps_its_last_two_pages_or_its_last() {
        let m = open(&["Cheats", "Drop Objects", "Human Weapons"], "Battle Rifle");
        let l = lines(&m);
        assert_eq!((l[0].text.as_str(), l[0].look), ("Drop Objects > Human Weapons", Some(Look::Classic)));
        assert!(!l.iter().any(|x| x.text.starts_with("agent:")), "{l:?}");
        assert!(l.iter().all(|x| x.text.chars().count() <= CLASSIC_COLS), "{l:?}");
        let (long, longer) = ("x".repeat(30), "y".repeat(50));
        assert_eq!(title(&["Cheats", &long, "Human Weapons"], Look::Classic, CLASSIC_COLS), "Human Weapons");
        assert_eq!(title(&["Cheats", &longer], Look::Classic, CLASSIC_COLS), fit(&longer, CLASSIC_COLS));
        // Other pages keep the whole breadcrumb, cut at its end.
        let path = ["Cheats", "Drop Objects", "Human Weapons"];
        assert_eq!(title(&path, Look::Standard, COLS), "DEBUG MENU > Cheats > Drop Objects > Human Weapons");
    }

    #[test]
    fn other_pages_keep_their_width_call_and_controls() {
        let l = lines(&menu_on("teleport"));
        assert_eq!(l[0].look, Some(Look::Standard));
        assert!(l.iter().any(|x| x.text.starts_with("agent: t.go")), "{l:?}");
        assert_eq!(l.last().unwrap().text, CONTROLS);
        let (line, _) = row(&l, "grenade");
        assert_eq!(line.text.chars().count(), COLS);
    }

    #[test]
    fn classic_pages_are_the_cheats_page_and_those_under_it() {
        assert_eq!(Look::of("cheats"), Look::Classic);
        assert_eq!(Look::of("cheats/drop/human_weapons"), Look::Classic);
        assert_eq!(Look::of("cheatsheet"), Look::Standard);
        assert_eq!(Look::of("player"), Look::Standard);
        // The id is the sources' own.
        let ids: Vec<String> = crate::sources::all().into_iter().map(|s| s.id).collect();
        assert!(ids.iter().any(|i| i == CLASSIC_PAGE), "{ids:?}");
        assert!(ids.iter().any(|i| i.starts_with("cheats/")), "{ids:?}");
        // The first page is ours.
        let m = Menu::with_sections(sections());
        assert_eq!(Look::shown(&m), Look::Standard);
    }

    #[test]
    fn the_short_controls_fit_a_classic_line() {
        for d in [Device::Keyboard, Device::Touchpad, Device::Pad] {
            assert!(short_controls(d).chars().count() <= CLASSIC_COLS, "{d:?}");
        }
        assert!(short_controls(Device::Keyboard).contains("search"));
    }
}
