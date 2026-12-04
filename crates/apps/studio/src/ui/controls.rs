//! The control grammar of the frame (docs/apps/studio/frame.md,
//! "Controls"): one look and one meaning per kind of control. Every bar,
//! header, strip and drawer row draws its controls through these helpers,
//! and the UI gate ([`check`]) fails a frame whose controls break the
//! grammar.
//!
//! | Kind | Look | Meaning |
//! |---|---|---|
//! | [`tab`] | no frame; the selected one filled and underlined | navigate |
//! | [`action`] | a framed button with a verb | do it now |
//! | [`menu`] | a framed button ending in a ▾ | open a list |
//! | [`picker`] | a framed button ending in … | open a dialog |
//! | [`readout`] | text, no frame | say a state |
//! | [`toggle`], [`switch`] | a checkbox or a switch | turn on or off |
//! | [`tool`] | an icon; filled when on; a corner mark when it opens a list | a tool of the World's strip |
use std::cell::RefCell;

use dear_imgui_rs::{PopupToken, StyleColor, StyleVar, Ui};

use crate::theme;

/// The mark that ends a menu's label.
pub const CHEVRON: &str = "\u{25be}";
/// The mark that ends a picker's label.
pub const ELLIPSIS: &str = "\u{2026}";
/// The mark that ends a label cut to fit ([`fit_text`]): two dots, so a cut
/// name never reads as a picker's ellipsis.
pub const CUT: &str = "\u{2025}";

/// What a control is, which fixes how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Action,
    Menu,
    Picker,
    Readout,
    Toggle,
    Tool,
}

/// A control a frame drew, recorded while the probe runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub kind: Kind,
    /// The label as given to Dear ImGui, ids included.
    pub label: String,
    /// What it shows, the drawn ▾ included.
    pub shown: String,
    /// The window it was drawn in, by name.
    pub window: String,
}

/// A chip a row of a list drew, with the type its group stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub chip: String,
    /// The type every row of the group shares ("" when it mixes types).
    pub group: String,
    pub window: String,
}

thread_local! {
    static DRAWN: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
    static CHIPS: RefCell<Option<Vec<Chip>>> = const { RefCell::new(None) };
}

/// Start recording this frame's controls and chips (the headless frames,
/// beside `probe::begin`); the real window never records.
pub fn begin() {
    DRAWN.with(|d| *d.borrow_mut() = Some(Vec::new()));
    CHIPS.with(|d| *d.borrow_mut() = Some(Vec::new()));
}

/// The controls drawn since [`begin`].
pub fn drawn() -> Vec<Drawn> {
    DRAWN.with(|d| d.borrow().clone().unwrap_or_default())
}

/// The row chips drawn since [`begin`].
pub fn chips() -> Vec<Chip> {
    CHIPS.with(|d| d.borrow().clone().unwrap_or_default())
}

/// A row's chip (a tag type, a kind): a small badge before the row's text.
/// `group` is the type the row's group stands for ("" when the group
/// mixes types). A chip says only what the row's place does not: the
/// caller leaves out a chip equal to `group`, and the gate
/// ([`check_chips`]) fails one that is drawn.
pub fn row_chip(ui: &Ui, chip: &str, group: &str) {
    theme::link_badge(ui, crate::play::LinkTone::View, chip);
    record_chip(chip, group);
}

/// Record a chip a row draws by hand (the command bar's results).
pub fn record_chip(chip: &str, group: &str) {
    CHIPS.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(Chip { chip: chip.to_owned(), group: group.to_owned(), window: crate::probe::current_window() });
        }
    });
}

/// The chips that repeat their group's type.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_chips(chips: &[Chip]) -> Vec<String> {
    chips
        .iter()
        .filter(|c| !c.group.is_empty() && c.chip.trim().eq_ignore_ascii_case(c.group.trim()))
        .map(|c| format!("the chip {:?} in {} repeats its group's type", c.chip, c.window))
        .collect()
}

fn record(kind: Kind, label: &str) {
    record_shown(kind, label, visible(label));
}

fn record_shown(kind: Kind, label: &str, shown: &str) {
    DRAWN.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(Drawn {
                kind,
                label: label.to_owned(),
                shown: shown.to_owned(),
                window: crate::probe::current_window(),
            });
        }
    });
}

/// The room a drawn ▾ takes after a label's text.
const CHEVRON_ROOM: f32 = 14.0;

/// A ▾ at the right of the last item, `inset` points in from its edge.
/// Inter has no U+25BE, so it is drawn.
fn draw_chevron(ui: &Ui, inset: f32) {
    let [_, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let (x, y) = (x1 - inset - 4.0, (y0 + y1) * 0.5);
    let colour = ui.style_color(StyleColor::Text);
    ui.get_window_draw_list()
        .add_triangle([x - 4.0, y - 2.0], [x + 4.0, y - 2.0], [x, y + 3.0], colour)
        .filled(true)
        .build();
}

/// `text` cut to fit `max` points of button label (its text width), ending
/// in [`CUT`] when it had to be cut. Whole when it already fits.
pub fn fit_text(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = chars[..mid].iter().collect::<String>() + CUT;
        if ui.calc_text_size(&cut)[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_owned() + CUT
}

/// A navigation tab, or one part of a segmented control: no frame, the
/// selected one filled and underlined. `id` is its stable id.
pub fn tab(ui: &Ui, text: &str, id: &str, selected: bool) -> bool {
    tab_in(ui, text, id, selected, theme::ACCENT)
}

/// A [`tab`] whose selected state is drawn in `colour` (a chain link in
/// its type's colour).
pub fn tab_coloured(ui: &Ui, text: &str, id: &str, selected: bool, colour: [f32; 4]) -> bool {
    tab_in(ui, text, id, selected, colour)
}

fn tab_in(ui: &Ui, text: &str, id: &str, selected: bool, colour: [f32; 4]) -> bool {
    let label = format!("{text}###{id}");
    let fill = |a: f32| [colour[0], colour[1], colour[2], a];
    let _bg = ui.push_style_color(StyleColor::Button, if selected { fill(0.22) } else { [0.0; 4] });
    let _hover = ui.push_style_color(StyleColor::ButtonHovered, fill(if selected { 0.30 } else { 0.12 }));
    let _active = ui.push_style_color(StyleColor::ButtonActive, fill(0.36));
    let _text = ui.push_style_color(StyleColor::Text, if selected { theme::TEXT } else { theme::DIM });
    let _rounding = ui.push_style_var(StyleVar::FrameRounding(0.0));
    let clicked = ui.button(&label);
    if selected {
        let [x0, _] = ui.item_rect_min();
        let [x1, y1] = ui.item_rect_max();
        ui.get_window_draw_list().add_rect([x0, y1 - 2.0], [x1, y1], colour).filled(true).build();
    }
    record(Kind::Tab, &label);
    clicked
}

/// Tabs side by side as one segmented control; the index clicked.
pub fn segmented(ui: &Ui, options: &[&str], id: &str, selected: usize) -> Option<usize> {
    segmented_off(ui, options, &[], id, selected)
}

/// [`segmented`] with options that are off: `off[i]` is `Some(reason)` when
/// option `i` cannot be picked, the reason one line. An off option is
/// greyed, its reason is its tooltip, and a click on it picks nothing.
pub fn segmented_off(
    ui: &Ui,
    options: &[&str],
    off: &[Option<&str>],
    id: &str,
    selected: usize,
) -> Option<usize> {
    let mut picked = None;
    for (i, o) in options.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let why = reason(off, i);
        let clicked = {
            let _grey = ui.begin_disabled_with_cond(why.is_some());
            tab(ui, o, &format!("{id}-{i}"), i == selected)
        };
        if let Some(why) = why {
            if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
                ui.set_item_tooltip(why);
            }
        }
        if pickable(clicked, why) {
            picked = Some(i);
        }
    }
    picked
}

/// Why option `i` is off, if it is.
fn reason<'a>(off: &[Option<&'a str>], i: usize) -> Option<&'a str> {
    off.get(i).copied().flatten()
}

/// Whether a click on an option picks it: not when it is off.
fn pickable(clicked: bool, why: Option<&str>) -> bool {
    clicked && why.is_none()
}

/// An action: a verb on a framed button. Never a ▾ or a …
pub fn action(ui: &Ui, text: &str, id: &str) -> bool {
    let label = format!("{text}###{id}");
    let clicked = ui.button(&label);
    record(Kind::Action, &label);
    clicked
}

/// A menu or dropdown: a framed button ending in ▾ that opens a list. The
/// list's body is drawn while the returned token lives. `tip` is its
/// tooltip ("" for none).
pub fn menu<'ui>(ui: &'ui Ui, text: &str, id: &str, tip: &str) -> Option<PopupToken<'ui>> {
    let label = format!("{text}###{id}");
    let pad = ui.clone_style().frame_padding()[0];
    let gap = if text.is_empty() { 0.0 } else { 4.0 };
    let width = ui.calc_text_size(text)[0] + 2.0 * pad + gap + CHEVRON_ROOM - 6.0;
    let clicked = {
        let _align = ui.push_style_var(StyleVar::ButtonTextAlign([0.0, 0.5]));
        ui.button_with_size(&label, [width, ui.frame_height()])
    };
    draw_chevron(ui, pad);
    if clicked {
        ui.open_popup(format!("##{id}-list"));
    }
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    let shown = if text.is_empty() { CHEVRON.to_owned() } else { format!("{text} {CHEVRON}") };
    record_shown(Kind::Menu, &label, &shown);
    ui.begin_popup(format!("##{id}-list"))
}

/// The width of a [`menu`] labelled `text`, with the spacing after it.
pub fn menu_width(ui: &Ui, text: &str) -> f32 {
    let style = ui.clone_style();
    ui.calc_text_size(text)[0] + 2.0 * style.frame_padding()[0] + 4.0 + CHEVRON_ROOM - 6.0 + style.item_spacing()[0]
}

/// A menu drawn as a status pill (the game pill): a rounded button with
/// a coloured dot, the text and a ▾. Returns the click; the caller opens
/// its list.
pub fn menu_pill(ui: &Ui, colour: [f32; 4], text: &str, id: &str) -> bool {
    // Room for the drawn ▾ after the text (two spaces and a third).
    let label = format!("{text}   ###{id}");
    let clicked = theme::pill_labelled(ui, colour, &label);
    draw_chevron(ui, theme::PILL_PADDING[0] - 4.0);
    record_shown(Kind::Menu, &label, &format!("{text} {CHEVRON}"));
    clicked
}

/// The width of a [`menu_pill`].
pub fn menu_pill_width(ui: &Ui, text: &str) -> f32 {
    theme::pill_width(ui, " ", text)
}

/// A picker: a framed button ending in … that opens a dialog (never
/// `< x >` arrows).
pub fn picker(ui: &Ui, text: &str, id: &str) -> bool {
    let label = format!("{text}{ELLIPSIS}###{id}");
    let clicked = ui.button(&label);
    record(Kind::Picker, &label);
    clicked
}

/// A status read-out: text with no frame. `colour` None is the dim text.
pub fn readout(ui: &Ui, text: &str, colour: Option<[f32; 4]>) {
    match colour {
        Some(c) => ui.text_colored(c, text),
        None => ui.text_disabled(text),
    }
    record(Kind::Readout, text);
}

/// A toggle: a checkbox.
pub fn toggle(ui: &Ui, text: &str, id: &str, on: &mut bool) -> bool {
    let label = format!("{text}###{id}");
    let changed = ui.checkbox(&label, on);
    record(Kind::Toggle, &label);
    changed
}

/// The width of a [`switch`] labelled `text`.
pub fn switch_width(ui: &Ui, text: &str) -> f32 {
    40.0 + ui.calc_text_size(text)[0]
}

/// A toggle drawn as a switch: the track, the knob, the text after it.
/// Returns the click; the caller flips the state.
pub fn switch(ui: &Ui, text: &str, id: &str, on: bool) -> bool {
    let label = format!("{text}###{id}");
    let _align = ui.push_style_var(StyleVar::ButtonTextAlign([1.0, 0.5]));
    let clicked = ui.button_with_size(&label, [switch_width(ui, text), ui.frame_height()]);
    let [x, y0] = ui.item_rect_min();
    let y = (y0 + ui.item_rect_max()[1]) * 0.5;
    let dl = ui.get_window_draw_list();
    dl.add_rect([x + 8.0, y - 6.0], [x + 28.0, y + 6.0], if on { theme::OK } else { theme::DIM })
        .rounding(6.0)
        .filled(true)
        .build();
    dl.add_circle([x + if on { 22.0 } else { 14.0 }, y], 4.0, theme::BAR_BG).filled(true).build();
    record(Kind::Toggle, &label);
    clicked
}

/// A tool of the World's strip: an icon `glyph` (its name is the tooltip
/// the caller sets), filled when `on`, with a corner mark when it `opens`
/// a list.
pub fn tool(ui: &Ui, glyph: &str, id: &str, on: bool, opens: bool) -> bool {
    let label = format!("{glyph}##{id}");
    let tone = on.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
    let clicked = ui.button_with_size(&label, [theme::TOOL_BUTTON, ui.frame_height()]);
    drop(tone);
    if opens {
        let [x1, y1] = ui.item_rect_max();
        ui.get_window_draw_list()
            .add_triangle([x1 - 7.0, y1 - 3.0], [x1 - 3.0, y1 - 3.0], [x1 - 3.0, y1 - 7.0], theme::TEXT)
            .filled(true)
            .build();
    }
    record(Kind::Tool, &label);
    clicked
}

/// The windows whose every labelled widget must be one of the kinds: the
/// global bar, the chain row, the Bench's header and the drawer's row.
pub const CHROME: [&str; 4] = ["##studio-bar", "##studio-chain", "##bench-head", "##drawer-row"];

/// What a label shows: the part before its `##` id.
#[cfg_attr(not(test), allow(dead_code))]
pub fn visible(label: &str) -> &str {
    label.split("##").next().unwrap_or(label).trim()
}

/// The name two controls must not share: the visible text without its
/// mark, cut before a count, in lower case. Empty for an icon.
#[cfg_attr(not(test), allow(dead_code))]
fn name(label: &str) -> String {
    let v = visible(label).trim_end_matches(CHEVRON).trim_end_matches(ELLIPSIS);
    let cut = v.find(|c: char| c == '(' || c.is_ascii_digit()).unwrap_or(v.len());
    let n = v[..cut].trim().to_lowercase();
    if n.chars().any(|c| c.is_alphabetic()) { n } else { String::new() }
}

/// What breaks the grammar in a drawn frame: a control whose look is not
/// its kind's, a labelled widget of [`CHROME`] drawn without a kind, and
/// two controls with one name.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check(items: &[crate::probe::Item], drawn: &[Drawn]) -> Vec<String> {
    let mut out = Vec::new();
    for d in drawn {
        let v = d.shown.as_str();
        let menu = v.ends_with(CHEVRON);
        let picker = v.ends_with(ELLIPSIS);
        let wrong = match d.kind {
            Kind::Menu => (!menu).then_some("a menu ends in ▾"),
            Kind::Picker => (!picker).then_some("a picker ends in …"),
            Kind::Tool | Kind::Readout => None,
            _ if menu || v.contains(ELLIPSIS) => Some("only a menu has ▾ and only a picker …"),
            _ => None,
        };
        let wrong = wrong.or((v.contains("...") || v.contains('<') && v.contains('>') && d.kind != Kind::Readout)
            .then_some("no ASCII ... and no < x > arrows"));
        if let Some(why) = wrong {
            out.push(format!("{:?} {:?} in {}: {why}", d.kind, d.label, d.window));
        }
    }
    for i in items {
        if !CHROME.contains(&i.window.as_str()) || visible(&i.label).is_empty() {
            continue;
        }
        if !drawn.iter().any(|d| d.window == i.window && d.label == i.label) {
            out.push(format!("{:?} in {} is drawn without a kind (use ui::controls)", i.label, i.window));
        }
    }
    let mut seen: Vec<(String, &Drawn)> = Vec::new();
    for d in drawn.iter().filter(|d| !matches!(d.kind, Kind::Readout | Kind::Tool)) {
        let n = name(&d.shown);
        if n.is_empty() {
            continue;
        }
        match seen.iter().find(|(m, e)| *m == n && e.label != d.label) {
            Some((_, e)) => out.push(format!("{:?} and {:?} share the name {n:?}", e.shown, d.shown)),
            None => seen.push((n, d)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(kind: Kind, label: &str, window: &str) -> Drawn {
        Drawn { kind, label: label.into(), shown: visible(label).into(), window: window.into() }
    }

    fn item(label: &str, window: &str) -> crate::probe::Item {
        crate::probe::Item { label: label.into(), window: window.into(), rect: [0.0; 4] }
    }

    #[test]
    fn an_off_option_has_its_reason_and_picks_nothing() {
        let off = [None, Some("needs a paired game"), None];
        assert_eq!(reason(&off, 0), None);
        assert_eq!(reason(&off, 1), Some("needs a paired game"));
        // Past the list, and with no list at all, every option is on.
        assert_eq!(reason(&off, 5), None);
        assert_eq!(reason(&[], 1), None);
        assert!(pickable(true, reason(&off, 0)));
        assert!(!pickable(true, reason(&off, 1)));
        assert!(!pickable(false, reason(&off, 0)));
    }

    #[test]
    fn a_chip_equal_to_its_groups_type_is_found() {
        let c = |chip: &str, group: &str| Chip { chip: chip.into(), group: group.into(), window: "w".into() };
        assert_eq!(check_chips(&[c("eqip", ""), c("weap", "eqip")]), Vec::<String>::new());
        assert_eq!(check_chips(&[c("eqip", "eqip")]).len(), 1);
    }

    #[test]
    fn a_frame_in_the_grammar_has_no_findings() {
        let drawn = [
            d(Kind::Picker, "Go to\u{2026}###bar-studio", "##studio-bar"),
            d(Kind::Menu, "Writes to scratch \u{25be}###bar-writes", "##studio-bar"),
            d(Kind::Tab, "Fields###lens-primary", "##bench-head"),
            d(Kind::Tab, "All patches (0)###drawer-patches", "##drawer-row"),
            d(Kind::Tab, "Patches###lens-patches", "##bench-head"),
            d(Kind::Readout, "EDITS GO TO scratch", "##bench-head"),
        ];
        let items: Vec<_> = drawn.iter().filter(|x| x.kind != Kind::Readout).map(|x| item(&x.label, &x.window)).collect();
        assert_eq!(check(&items, &drawn), Vec::<String>::new());
    }

    #[test]
    fn the_check_finds_a_wrong_look_a_control_without_a_kind_and_a_shared_name() {
        let drawn = [
            d(Kind::Action, "Find...###find", "##studio-bar"),
            d(Kind::Tab, "Packages \u{25be}###tab", "##studio-bar"),
            d(Kind::Menu, "Writes to###writes", "##studio-bar"),
            d(Kind::Picker, "Level###level", "##studio-bar"),
            d(Kind::Tab, "Packages###lens", "##bench-head"),
            d(Kind::Menu, "Packages (10 on) \u{25be}###bar-packages", "##studio-bar"),
        ];
        let items = [item("New...###new", "##studio-bar"), item("##hidden", "##studio-bar")];
        let found = check(&items, &drawn);
        let has = |s: &str| found.iter().any(|f| f.contains(s));
        assert!(has("Find...###find"), "{found:?}");
        assert!(has("\"Packages \u{25be}###tab\" in ##studio-bar: only a menu"), "{found:?}");
        assert!(has("a menu ends in"), "{found:?}");
        assert!(has("a picker ends in"), "{found:?}");
        assert!(has("New...###new\" in ##studio-bar is drawn without a kind"), "{found:?}");
        assert!(has("share the name \"packages\""), "{found:?}");
        // A menu's ▾ is drawn, not in its Dear ImGui label: what shows counts.
        let drawn_mark = Drawn { shown: "Levels \u{25be}".into(), ..d(Kind::Menu, "Levels###levels", "##studio-chain") };
        assert_eq!(check(&[item("Levels###levels", "##studio-chain")], &[drawn_mark]), Vec::<String>::new());
        assert!(!has("##hidden"), "{found:?}");
    }
}
