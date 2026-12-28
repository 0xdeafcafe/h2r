//! What a page may do to a part: a name of one letter or of two hundred, no
//! rows or thousands, a pane as narrow as a dock goes. Every part is drawn
//! with each, and nothing it draws may leave its room, cover something else
//! of its own, or be cut while there is room for it.

use dear_imgui_rs::{Condition, StyleVar, Ui, WindowFlags};

use super::bar::{self, End};
use super::button::{self, Button, Tool};
use super::dialog::Dialog;
use super::feedback::{self, Level};
use super::field::{Boxed, Combo, Number, Search, Shown, TagField, TextField};
use super::form::{self, Property};
use super::icon::Icon;
use super::menu::{self, MenuRow};
use super::row::{self, Column, Row, Rows};
use super::tips::Tip;
use super::tokens::size;
use super::{field, layout, tabs};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::layout_check;
use crate::paint_probe::Capture;

/// What a specimen is given: the room across, a name, and how many.
#[derive(Clone, Copy)]
struct With<'a> {
    room: f32,
    name: &'a str,
    many: usize,
}

type Part = (&'static str, fn(&Ui, With<'_>));

/// The narrowest a dock goes, a usual pane, a page.
const ROOMS: [f32; 4] = [120.0, 220.0, 480.0, 1100.0];
const TALL: f32 = 640.0;
const AT: [f32; 2] = [20.0, 20.0];
/// Room round the part: what is drawn in it has left the part's own.
const ROUND: f32 = 24.0;
const SHORT: &str = "Lens";
const LONG: &str = "a_very_long_name_that_somebody_really_did_give_to_a_thing_in_a_level_and_then_made_longer_so_that_no_pane_could_ever_hold_it_whole_because_people_do_that_all_the_time_and_it_must_not_break_what_is_beside_it";

const PARTS: &[Part] = &[
    ("tree", |ui, w| {
        Rows::default().actions().scroll(ui, "##tree", [w.room, 300.0], || {
            let shape = |n: usize| (n.min(12), (n < 12 && n < w.many).then_some(true), w.many >= 12 && n == w.many);
            let last = (w.many >= 12).then_some(w.many);
            if let Some(last) = last {
                row::tree::scroll_to(ui, last);
            }
            row::tree::clipped(ui, 0..w.many + 1, last, shape, |n| {
                let (depth, open, picked) = shape(n);
                let id = format!("row-{n}");
                let icon = if n == 0 { Icon::Level } else { Icon::Crate };
                Row::new(&id, w.name).tree(depth, open).icon(icon).note("125").selected(picked, true)
                    .eye(n % 4 != 0, "Hide", "Hides it").show(ui);
            });
        });
    }),
    ("list", |ui, w| {
        Rows::default().scroll(ui, "##list", [w.room, 300.0], || {
            for n in 0..w.many {
                let id = format!("item-{n}");
                Row::new(&id, w.name).icon(Icon::Crate).note("12").trail(Icon::Close, "Remove", "Takes it out").show(ui);
            }
        });
    }),
    ("table", |ui, w| {
        let columns = [
            Column { title: w.name, width: 0.0, right: false },
            Column { title: "Kind", width: 80.0, right: false },
            Column { title: "Size", width: 80.0, right: true },
        ];
        row::table_head(ui, "table-head", &columns, Some((0, true)));
        for n in 0..w.many.min(20) {
            row::table_row(ui, &format!("table-{n}"), &columns, &[w.name, w.name, "1,234,567"], n == 1, true, None);
        }
    }),
    ("toolbar", |ui, w| {
        bar::pane_bar(ui, "stress-bar", w.room, 24.0, |end, _| match end {
            End::Left => {
                Tool::new("bar-add", Icon::Add, "Add", "Adds one").more().switch(true).show(ui);
                bar::gap(ui);
                bar::word(ui, "See");
                tabs::switch(ui, "bar-switch", &[("The shot", "One"), (w.name, "Two")], 0);
                bar::gap(ui);
                Combo::new("bar-combo", Tip::new("Which", "Lists them"), w.name, 120.0).choose(ui, &[w.name], 0);
                bar::next(ui);
                Number::new("bar-number", Tip::new("Lens", "How wide"), 60.0).unit("\u{b0}").show(ui, &mut 70.0);
            }
            End::Right => {
                Tool::new("bar-more", Icon::Down, "More", "Shows the rest").show(ui);
            }
        });
    }),
    ("pane search", |ui, w| {
        layout::pane_search(ui, w.room, |area| Search::new("pane-search", w.name, area.width()).show(ui, &mut String::new(), &mut false));
    }),
    ("choice", |ui, w| {
        tabs::choice(ui, "View", &[w.name, "Other", "Third"], &[], "choice", 0, w.room);
    }),
    ("tabs at the foot", |ui, w| {
        let names = vec![w.name; w.many.clamp(1, 12)];
        tabs::foot_tabs(ui, "foot", &names, 0, w.room);
    }),
    ("tabs down the side", |ui, w| {
        let all = vec![("side", tabs::PaneTab::new(w.name).note(Some("12"))); w.many.clamp(1, 4)];
        tabs::side_tabs(ui, "side", &all, None, [size::FOOT_TAB, w.room]);
    }),
    ("fields", |ui, w| {
        let tip = Tip::new("Field", "Holds a value");
        TextField::new("text", tip, w.name, w.room).show(ui, &mut String::new());
        Search::new("search", w.name, w.room).show(ui, &mut String::new(), &mut false);
        Combo::new("combo", tip, w.name, w.room).icon(Icon::Crate).choose(ui, &[w.name], 0);
        Shown::new("shown", tip, w.name, w.room).show(ui);
        Boxed { tip, width: w.room, icon: Some(Icon::Lock), ..Default::default() }.says(ui, "says", w.name);
        Number::new("number", tip, w.room).unit("units").show(ui, &mut 1_234_567.0);
        TagField { id: "tag", tip, icon: Icon::Crate, path: w.name, class: "vehi", missing: false, takes: &[], width: w.room, change: Default::default(), off: None }.show(ui);
        field::with_button(ui, w.room, Button::new("beside", "Browse", "Finds one"), |width| Shown::opens("opens", tip, w.name, width).show(ui));
    }),
    ("form", |ui, w| {
        let mut open = true;
        form::section(ui, "stress-section", w.name, w.name, &mut open, || {
            for n in 0..w.many.min(12) {
                let id = format!("property-{n}");
                Property { id: &id, tip: Tip::new(w.name, "Is a value"), note: w.name, ..Property::default() }.form(ui, |width, _| {
                    Combo::new(&format!("value-{n}"), Tip::new("Value", "Lists them"), w.name, width).choose(ui, &[w.name], 0);
                });
            }
        });
    }),
    ("page form", |ui, w| {
        form::page(ui, "stress-page", || {
            let mut open = true;
            form::section(ui, "stress-page-section", w.name, "3", &mut open, || {
                Property { id: "page-value", tip: Tip::new(w.name, "Is a value"), ..Property::default() }.form(ui, |width, _| {
                    Combo::new("page-combo", Tip::new("Value", "Lists them"), w.name, width).choose(ui, &[w.name], 0);
                });
            });
        });
    }),
    ("buttons", |ui, w| {
        let one = Button::new("one", w.name, "Does it");
        let two = Button::new("two", "Cancel", "Does not").icon(Icon::Close);
        let sizes = [&one, &two].map(|b| [b.natural(ui).min(w.room), super::tokens::size::button()]);
        layout::flow(ui, w.room, [8.0, 4.0], &sizes, |n, area| {
            (if n == 0 { one } else { two }).width(area.width()).show(ui);
        });
    }),
    ("message", |ui, w| feedback::message(ui, Level::Warning, w.name, w.room)),
    ("nothing here", |ui, w| {
        feedback::empty(ui, "empty", Icon::Search, w.name, w.name, Some(("Show all", "Clears the search")), [w.room, 300.0]);
    }),
    ("dropdown", |ui, w| {
        let names = vec![w.name; w.many.max(1)];
        Combo::new("drop", Tip::new("Which", "Lists them"), w.name, w.room).open(!ui.is_popup_open("##drop-list")).choose(ui, &names, 0);
    }),
    ("menu", |ui, w| {
        if button::action(ui, "Menu", "opens-menu") || !ui.is_popup_open("##stress-menu") {
            menu::open_below(ui, "##stress-menu", false);
        }
        if let Some(_menu) = menu::popup(ui, "##stress-menu") {
            for n in 0..w.many.min(60) {
                MenuRow::new(&format!("menu-{n}"), w.name).icon(Icon::Crate).note(w.name).show(ui);
            }
        }
    }),
    ("dialog", |ui, w| {
        let title = format!("{}###stress-dialog", w.name);
        Dialog::new(&title).title(w.name).show(ui, &mut true, |d| {
            d.body(|| d.ask(w.name, w.name));
            d.action("dialog", "Replace", false, None).is_some()
        });
    }),
];

/// What is wrong with `part` drawn in `room`.
fn faults(h: &mut Headless, part: &Part, with: With<'_>) -> Vec<String> {
    let screen = [1200.0, 760.0];
    let mut left = 0.0;
    // A popup takes a frame to open and one to be measured.
    for last in [false, false, false, true] {
        let capture = last.then(Capture::start);
        h.draw(|ui| {
            super::begin_frame(ui);
            let _pad = ui.push_style_var(StyleVar::WindowPadding([ROUND, ROUND]));
            ui.window("Host###stress")
                .position(AT, Condition::Always)
                .size([with.room + 2.0 * ROUND, TALL], Condition::Always)
                .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SCROLLBAR)
                .build(|| {
                    left = ui.cursor_screen_pos()[0];
                    layout::Area::here(ui, [with.room, TALL - 2.0 * ROUND]).draw(ui, |_| (part.1)(ui, with));
                });
            super::end_frame(ui);
        })
        .unwrap();
        let Some(capture) = capture else { continue };
        let texts = capture.finish().texts();
        let right = left + with.room;
        let mut out: Vec<String> = layout_check::check(&h.scene.items, &h.scene.windows, screen)
            .into_iter()
            .chain(layout_check::check_items(&h.scene.items, &h.scene.windows))
            .map(|f| f.line())
            .collect();
        let middle = |rect: &[f32; 4]| (rect[1] + rect[3]) * 0.5;
        for (n, (words, rect, window)) in texts.iter().enumerate() {
            if part.0 == "toolbar" && (middle(rect) - middle(&texts[0].1)).abs() > 0.6 {
                out.push(format!("{words:?} stands off the bar's middle line: {rect:?} beside {:?}", texts[0].1));
            }
            if window.starts_with("Host") && (rect[0] < left - 1.0 || rect[2] > right + 1.0) {
                out.push(format!("{words:?} leaves its room: {rect:?}, which is {left} to {right}"));
            }
            if with.name == SHORT && with.room >= 480.0 && with.many <= 3 && words.ends_with('\u{2026}') {
                out.push(format!("{words:?} is cut with {} points of room", with.room));
            }
            for (other, at, _) in texts[n + 1..].iter().filter(|(_, _, w)| w == window) {
                let [across, down] = [0, 1].map(|k| rect[k + 2].min(at[k + 2]) - rect[k].max(at[k]));
                if across > 2.0 && down > 4.0 {
                    out.push(format!("{words:?} is drawn over {other:?}"));
                }
            }
        }
        return out;
    }
    Vec::new()
}

/// Draws the part called `name` in every room, with every name and count.
/// Skipped without a wgpu adapter.
fn holds(name: &str) {
    let part = PARTS.iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("no part is called {name:?}"));
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut wrong = Vec::new();
    let Ok(mut h) = Headless::new([1200.0, 760.0], 1.0) else { return };
    for room in ROOMS {
        for (name, many) in [(SHORT, 3), ("i", 0), (LONG, 40), (SHORT, if part.0 == "tree" { 4999 } else { 3000 })] {
            let with = With { room, name, many };
            let which = format!("{} in {room} points, {} letters, {many} of them", part.0, name.len());
            let mut found = faults(&mut h, part, with);
            let more = found.len().saturating_sub(3);
            found.truncate(3);
            wrong.extend(found.into_iter().map(|f| format!("{which}: {f}")));
            if more > 0 {
                wrong.push(format!("{which}: and {more} more"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} faults:\n{}", wrong.len(), wrong.join("\n"));
}

/// A test for each part: all of them in one take longer than a test may where
/// there is no graphics card.
macro_rules! no_part_breaks {
    ($($test:ident: $part:literal,)*) => {
        mod no_part_breaks_with_a_long_name_a_narrow_pane_or_thousands_of_rows {
            $(#[test]
            fn $test() {
                super::holds($part);
            })*

            #[test]
            fn every_part_has_its_test() {
                let parts: Vec<&str> = super::PARTS.iter().map(|p| p.0).collect();
                assert_eq!(parts, [$($part),*]);
            }
        }
    };
}

no_part_breaks! {
    tree: "tree",
    list: "list",
    table: "table",
    toolbar: "toolbar",
    pane_search: "pane search",
    choice: "choice",
    tabs_at_the_foot: "tabs at the foot",
    tabs_down_the_side: "tabs down the side",
    fields: "fields",
    form: "form",
    page_form: "page form",
    buttons: "buttons",
    message: "message",
    nothing_here: "nothing here",
    dropdown: "dropdown",
    menu: "menu",
    dialog: "dialog",
}
