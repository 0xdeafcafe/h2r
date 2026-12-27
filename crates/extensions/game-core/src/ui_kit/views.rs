//! The views: a screen's whole arrangement by name (`view: list`), with
//! options that are checked and places worked out from the design file's
//! grid (docs/extensions/game/ui-views.md).
//!
//! A screen doc names a view and its options and gives the words; the view
//! gives the kind, the list's place and every other widget's component,
//! place, size and picture ([`place`]). What a view places is never placed
//! by hand: a doc that tries is refused when it is read, with the line and
//! what to write instead ([`ScreenDoc::parse`]).
//!
//! - [`all`]: every view, its options, its slots and its sizes.
//! - [`place`]: a view with options, placed on the grid.
//! - [`of`]: the placed view of a screen of ours, for the Rust that builds
//!   its class.
//! - [`spec_of`], [`states_of`]: a doc drawn from its view alone, as the
//!   specimen pages are.
//! - [`legend`]: the prompts of what the focused row can do.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::list_class::{ListLayout, TextBlock};
use crate::ui_kit::components::{self, Screen};
use crate::ui_kit::data::{self, ArtDoc, DataError, DesignDoc, RowDoc, ScreenDoc, WidgetDoc};
use crate::ui_kit::input::{Glyph, Prompt};
use crate::ui_kit::spec::{ListPlace, PaneText, Press, RowKind, RowSpec, ScreenSpec, ValueStyle};
use crate::ui_kit::text_fit;
use crate::ui_kit::view::{Art, Geometry, Justify, Opener, PaneArt};

/// What an option may be.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Values {
    Bool,
    /// Each value and its plain name.
    Choice(&'static [(&'static str, &'static str)]),
    Number { least: i32, most: i32, step: i32 },
}

/// One option of a view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct OptionDef {
    /// Its key in a doc's `options:`.
    pub name: &'static str,
    /// Its plain name on a control.
    pub words: &'static str,
    pub does: &'static str,
    pub values: Values,
    /// What it is when a doc leaves it out, as a doc writes it; empty when
    /// it follows from the other options (the rows a place holds).
    pub standard: &'static str,
}

/// What a doc gives a view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Slot {
    /// The widget's id, `rows` for the rows, or a block of the doc.
    pub id: &'static str,
    pub words: &'static str,
    /// A new screen must give it (a screen whose code fills it may not).
    pub needed: bool,
}

/// One view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ViewDef {
    pub name: &'static str,
    pub words: &'static str,
    /// What it is for.
    pub meaning: &'static str,
    pub options: &'static [OptionDef],
    pub slots: &'static [Slot],
    /// Its smallest and largest size on the page, UI units.
    pub least: [u16; 2],
    pub most: [u16; 2],
    /// How it grows between them.
    pub grows: &'static str,
    /// The room it keeps round its texts, UI units.
    pub padding: i32,
    /// The page that shows it (a screen of ours).
    pub page: &'static str,
}

const TITLE: Slot = Slot { id: "title", words: "The screen's name", needed: true };
const LEGEND: Slot = Slot {
    id: "legend",
    words: "The prompts; left out, they follow what the focused row can do",
    needed: false,
};
const ROWS: Slot = Slot { id: "rows", words: "The rows, or none when the screen's code makes them", needed: false };
const HELP: Slot = Slot { id: "description", words: "A line in place of the focused row's help", needed: false };

/// The most lines a description under a list has.
const UNDER_LINES: i32 = 4;
/// The most rows of a list's table, and of a detail's facts and ticks.
const TABLE_MOST: i32 = 10;
const FACTS: i32 = 10;
const CHECKS: i32 = 4;

/// Every view, in the order a picker lists them.
pub const VIEWS: &[ViewDef] = &[
    ViewDef {
        name: "list",
        words: "List",
        meaning: "rows to choose from, over the full page or on one side, with the focused row's description, a picture and a table where they help",
        options: &[
            OptionDef {
                name: "place",
                words: "Place",
                does: "where the list sits",
                values: Values::Choice(&[
                    ("full", "Full page"),
                    ("left", "Left column"),
                    ("right", "Right column"),
                    ("top", "Top of the page"),
                ]),
                standard: "full",
            },
            OptionDef {
                name: "description",
                words: "Description",
                does: "where the focused row's help is shown",
                values: Values::Choice(&[
                    ("none", "None"),
                    ("under", "Under the rows"),
                    ("side", "In the other column"),
                ]),
                standard: "none",
            },
            OptionDef {
                name: "picture",
                words: "Picture",
                does: "the picture at the top of the other column",
                values: Values::Choice(&[
                    ("none", "None"),
                    ("map", "A map's picture"),
                    ("skull", "The skull"),
                ]),
                standard: "none",
            },
            OptionDef {
                name: "rows",
                words: "Rows shown",
                does: "how many rows show before the list scrolls; left out, as many as fit",
                values: Values::Number { least: 1, most: 13, step: 1 },
                standard: "",
            },
            OptionDef {
                name: "table",
                words: "Table lines",
                does: "lines of label and value under the rows",
                values: Values::Number { least: 0, most: TABLE_MOST, step: 1 },
                standard: "0",
            },
            OptionDef {
                name: "heading",
                words: "Table heading",
                does: "a heading over the table",
                values: Values::Bool,
                standard: "false",
            },
        ],
        slots: &[TITLE, ROWS, HELP, LEGEND],
        least: [200, 26],
        most: [508, 356],
        grows: "down, a row at a time, to the rows shown; then it scrolls",
        padding: 8,
        page: "layout.list",
    },
    ViewDef {
        name: "detail",
        words: "Detail page",
        meaning: "one thing in full: its one action, its words, its picture, a table of facts and a list of ticks",
        options: &[
            OptionDef {
                name: "facts",
                words: "Facts",
                does: "lines of label and value in the right column",
                values: Values::Number { least: 1, most: FACTS, step: 1 },
                standard: "10",
            },
            OptionDef {
                name: "checks",
                words: "Tick rows",
                does: "rows of two ticks under the facts",
                values: Values::Number { least: 0, most: CHECKS, step: 1 },
                standard: "4",
            },
        ],
        slots: &[TITLE, ROWS, HELP, LEGEND],
        least: [510, 207],
        most: [510, 356],
        grows: "down the right column, a line at a time",
        padding: 12,
        page: "layout.detail",
    },
    ViewDef {
        name: "settings",
        words: "Settings dialog",
        meaning: "rows of settings with their values over the screen beneath, each with its help under the rows",
        options: &[],
        slots: &[
            TITLE,
            Slot { id: "settings", words: "Its host, icon, name and what it is for", needed: true },
            Slot { id: "rows", words: "Its settings", needed: true },
        ],
        least: [533, 393],
        most: [533, 393],
        grows: "not at all: up to eight rows",
        padding: 8,
        page: "layout.dialog.settings",
    },
    ViewDef {
        name: "picker",
        words: "Value picker",
        meaning: "one setting's values over the screen beneath, with what the setting does beside them",
        options: &[],
        slots: &[TITLE, Slot { id: "rows", words: "The values", needed: false }, HELP, LEGEND],
        least: [512, 206],
        most: [512, 206],
        grows: "not at all: six values show, the rest scroll",
        padding: 8,
        page: "layout.picker",
    },
    ViewDef {
        name: "message",
        words: "Message or question",
        meaning: "words over the screen beneath, answered with a button or with rows",
        options: &[],
        slots: &[
            TITLE,
            Slot { id: "body", words: "What it says", needed: false },
            Slot { id: "status", words: "A line that changes while it is up", needed: false },
            Slot { id: "rows", words: "The answers, when there are more than a button's", needed: false },
            LEGEND,
        ],
        least: [512, 206],
        most: [512, 206],
        grows: "not at all: six lines, or a line and the rows",
        padding: 8,
        page: "layout.dialog.message",
    },
    ViewDef {
        name: "code",
        words: "Code entry",
        meaning: "a code entered a digit at a time",
        options: &[],
        slots: &[
            TITLE,
            Slot { id: "body", words: "What the code is for", needed: false },
            Slot { id: "cells", words: "The digits", needed: true },
            Slot { id: "status", words: "A line that changes while it is up", needed: false },
            LEGEND,
        ],
        least: [512, 206],
        most: [512, 206],
        grows: "not at all",
        padding: 8,
        page: "layout.code-entry",
    },
    ViewDef {
        name: "cards",
        words: "Cards",
        meaning: "a row of cards, each a picture, a name and a line",
        options: &[],
        slots: &[TITLE, Slot { id: "cards", words: "The cards", needed: true }, LEGEND],
        least: [544, 200],
        most: [544, 260],
        grows: "sideways, a card at a time; the row slides",
        padding: 8,
        page: "kit.cards",
    },
];

/// Every view.
pub fn all() -> &'static [ViewDef] {
    VIEWS
}

/// View `name`.
pub fn named(name: &str) -> Option<&'static ViewDef> {
    VIEWS.iter().find(|v| v.name == name)
}

impl ViewDef {
    pub fn option(&self, name: &str) -> Option<&'static OptionDef> {
        self.options.iter().find(|o| o.name == name)
    }
}

/// An option's value as a doc writes it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum OptionValue {
    Bool(bool),
    Number(i32),
    Choice(String),
}

impl std::fmt::Display for OptionValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptionValue::Bool(b) => write!(f, "{b}"),
            OptionValue::Number(n) => write!(f, "{n}"),
            OptionValue::Choice(c) => write!(f, "{c}"),
        }
    }
}

/// A doc's options, in its order.
pub type Options = IndexMap<String, OptionValue>;

impl OptionDef {
    /// Whether the option takes `v`; an error says what it takes.
    pub fn takes(&self, v: &OptionValue) -> Result<(), String> {
        match (self.values, v) {
            (Values::Bool, OptionValue::Bool(_)) => Ok(()),
            (Values::Choice(c), OptionValue::Choice(v)) if c.iter().any(|(n, _)| n == v) => Ok(()),
            (Values::Number { least, most, step }, OptionValue::Number(n))
                if (least..=most).contains(n) && (n - least) % step == 0 =>
            {
                Ok(())
            }
            _ => Err(format!("{v} is not one it takes: write {}", self.offers())),
        }
    }

    /// The values as a sentence has them.
    pub fn offers(&self) -> String {
        match self.values {
            Values::Bool => "true or false".into(),
            Values::Choice(c) => {
                let names: Vec<&str> = c.iter().map(|(n, _)| *n).collect();
                match names.split_last() {
                    Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
                    _ => names.join(""),
                }
            }
            Values::Number { least, most, .. } => format!("a number from {least} to {most}"),
        }
    }
}

/// A view with its options, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub view: &'static str,
    /// The doc's `kind` and `layout` it stands for.
    pub kind: &'static str,
    pub layout: &'static str,
    /// Where its list goes, for a view that is a list on the page.
    pub list: Option<ListLayout>,
    /// Every widget it places: component, place, size and picture, and a
    /// slot for a text the screen fills.
    pub widgets: IndexMap<String, WidgetDoc>,
}

/// What is wrong with a view's options: where in the doc, and what to do.
pub type Refusal = (String, String);

impl Placed {
    /// The list's place. Panics on a view with none: the tests place every
    /// screen's.
    pub fn list(&self) -> ListLayout {
        self.list.unwrap_or_else(|| panic!("the {} view has no list on the page", self.view))
    }

    /// Widget `id`'s rectangle, `top, left, bottom, right`.
    pub fn rect(&self, id: &str) -> Option<[i16; 4]> {
        rect_of(self.widgets.get(id)?)
    }

    /// Widget `id` as a text block of the pane.
    pub fn block(&self, id: &str, animation: u16) -> Option<TextBlock> {
        let w = self.widgets.get(id)?;
        let (font, colour) = data::active_design().text_style(w.component.as_deref()?).ok()?;
        Some(TextBlock { rect: rect_of(w)?, font, colour, animation })
    }

    /// The description's block, which comes and goes with the page.
    pub fn description(&self) -> TextBlock {
        self.block("description", crate::skulls_menu::DESCRIPTION_ANIMATION)
            .unwrap_or_else(|| panic!("the {} view has no description", self.view))
    }

    /// How wide widget `id` is.
    pub fn width(&self, id: &str) -> i32 {
        self.rect(id).map_or(0, |[_, l, _, r]| i32::from(r) - i32::from(l))
    }
}

fn rect_of(w: &WidgetDoc) -> Option<[i16; 4]> {
    let ([x, y], [width, height]) = (w.at?, w.size?);
    Some([y, x, y - height as i16, x + width as i16])
}

/// The placed view of screen `name`. Panics with the doc's named error, or
/// when the screen is on no view: the tests ask for each.
pub fn of(name: &str) -> Placed {
    let doc = data::require(name).unwrap_or_else(|e| panic!("{e}"));
    doc.placed.clone().unwrap_or_else(|| panic!("{name} is on no view"))
}

/// The design file's grid.
struct Grid {
    small: i16,
    tight: i16,
    medium: i16,
    large: i16,
    wide: i16,
    line: i16,
    pitch: i16,
    heading: i16,
    left: i16,
    right: i16,
    top: i16,
    foot: i16,
    column: i16,
    list_right: i16,
    fact_label: i16,
}

impl Grid {
    fn new(d: &DesignDoc) -> Result<Grid, Refusal> {
        let n = |name: &str| {
            d.spacing(name)
                .map(|v| v as i16)
                .map_err(|e| ("view".to_string(), e.to_string()))
        };
        Ok(Grid {
            tight: n("gap_tight")?,
            small: n("gap_small")?,
            medium: n("gap_medium")?,
            large: n("gap_large")?,
            wide: n("gap_wide")?,
            line: n("line")?,
            pitch: n("row_default")?,
            heading: n("heading")?,
            left: n("page_left")?,
            right: n("page_right")?,
            top: n("page_top")?,
            foot: n("page_foot")?,
            column: n("column_right")?,
            list_right: n("list_right")?,
            fact_label: n("fact_label")?,
        })
    }
}

/// The lines of a list laid out: the label's left, the bar's right, and the
/// last row's bar bottom and cap bottom.
struct Rows {
    label: i16,
    right: i16,
    bar: i16,
    cap: i16,
}

fn rows_of(l: ListLayout) -> Rows {
    let g = Geometry::fallback(ListPlace::from(Some(l)));
    let y = l.anchor[1] - g.item_height as i16 * (l.visible - 1);
    let (bar, cap) = (&g.item_art[0], &g.item_art[1]);
    Rows {
        label: l.anchor[0] + g.label.0.left,
        right: l.anchor[0] + bar.at[0] + bar.size[0] as i16,
        bar: y + bar.at[1],
        cap: y + cap.at[1],
    }
}

/// Where the Controls screen has its list, which a list as wide as the page
/// keeps.
const WIDE_ANCHOR: [i16; 2] = [-254, 130];
/// Where a detail page has its one row: the lobby's first button.
const DETAIL_ANCHOR: [i16; 2] = [-262, 147];

/// A picture of the disc's: its block and its size.
const BRACKET: (ArtDoc, [u16; 2]) = (ArtDoc { screen: 11, pane: 0, index: 1, image: 0 }, [128, 256]);
const MAP: (ArtDoc, [u16; 2]) = (ArtDoc { screen: 11, pane: 0, index: 0, image: 0 }, [220, 207]);
const SKULL: (ArtDoc, [u16; 2]) = (ArtDoc { screen: 12, pane: 3, index: 0, image: 3 }, [256, 256]);
/// The skull's picture is wider than the box it is seen in: from the box's
/// corner to its own.
const SKULL_FROM_BOX: [i16; 2] = [-3, 3];
const LOBBY_MAP: (ArtDoc, [u16; 2]) = (ArtDoc { screen: 14, pane: 0, index: 2, image: 0 }, [220, 207]);
/// The lobby's panel behind a detail page's words, as far as it is drawn:
/// its bottom and its right.
const PANEL_INK: [i16; 2] = [38, 74];

fn art(at: [i16; 2], (art, size): (ArtDoc, [u16; 2])) -> WidgetDoc {
    WidgetDoc {
        component: Some("art".into()),
        at: Some(at),
        size: Some(size),
        art: Some(art),
        ..WidgetDoc::default()
    }
}

/// A text of component `component` at `[top, left, bottom, right]`.
fn text(component: &str, [top, left, bottom, right]: [i16; 4], slot: Option<&str>) -> WidgetDoc {
    WidgetDoc {
        component: Some(component.into()),
        text: slot.map(|s| format!("{{{}}}", s.replace(['.', '-'], "_"))),
        at: Some([left, top]),
        size: Some([(right - left) as u16, (top - bottom) as u16]),
        ..WidgetDoc::default()
    }
}

fn of_component(component: &str) -> WidgetDoc {
    WidgetDoc { component: Some(component.into()), ..WidgetDoc::default() }
}

/// View `name` with `options`, placed on `design`'s grid.
pub fn place(name: &str, options: &Options, design: &DesignDoc) -> Result<Placed, Refusal> {
    let Some(view) = named(name) else {
        let names: Vec<&str> = VIEWS.iter().map(|v| v.name).collect();
        return Err(("view".into(), format!("there is no view {name:?}: write one of {}", names.join(", "))));
    };
    for (k, v) in options {
        let at = format!("options.{k}");
        let Some(o) = view.option(k) else {
            let names: Vec<&str> = view.options.iter().map(|o| o.name).collect();
            let has = if names.is_empty() { "it has none".into() } else { format!("it has {}", names.join(", ")) };
            return Err((at, format!("the {name} view has no option {k:?}: {has}")));
        };
        o.takes(v).map_err(|e| (at, e))?;
    }
    let word = |k: &str| -> String {
        options.get(k).map(OptionValue::to_string).or_else(|| view.option(k).map(|o| o.standard.into())).unwrap_or_default()
    };
    let number = |k: &str| word(k).parse::<i16>().ok();
    let mut widgets = IndexMap::new();
    widgets.insert("title".to_string(), of_component("title"));
    let g = Grid::new(design)?;
    let mut list = None;
    let (kind, layout) = match name {
        "list" => {
            let l = place_list(&g, &word, &number, &mut widgets)?;
            list = Some(l);
            ("list", if l.anchor == crate::skulls_menu::LIST_LAYOUT.anchor { "level_select" } else { "moved" })
        }
        "detail" => {
            list = Some(place_detail(&g, number("facts").unwrap_or(1), number("checks").unwrap_or(0), &mut widgets));
            ("list", "moved")
        }
        "settings" => ("dialog", "settings"),
        "picker" => {
            let l = crate::ui_kit::picker::Picker::layout();
            let r = rows_of(ListLayout { visible: 1, ..l });
            let [top, ..] = first_label(l);
            let help = crate::ui_kit::dialog::PICKER_HELP_TEXT.rect;
            // Level with the first value, clear of the bars, to the panel's
            // own right and bottom.
            let left = r.right + g.wide;
            widgets.insert(
                "description".into(),
                text("description.picker", [top, left, help[2], help[3]], None),
            );
            ("picker", "picker")
        }
        "message" => {
            widgets.insert("body".into(), of_component("body"));
            widgets.insert("status".into(), of_component("status"));
            ("dialog", "large")
        }
        "code" => {
            widgets.insert("body".into(), of_component("body"));
            widgets.insert("cells".into(), of_component("cells"));
            widgets.insert("status".into(), of_component("status"));
            ("code_entry", "large")
        }
        _ => ("list", "moved"),
    };
    // The settings dialog writes its own legend.
    if name != "settings" {
        widgets.insert("legend".into(), of_component("legend"));
    }

    Ok(Placed { view: view.name, kind, layout, list, widgets })
}

/// The first row's label on a list, `top, left, bottom, right`.
fn first_label(l: ListLayout) -> [i16; 4] {
    let g = Geometry::fallback(ListPlace::from(Some(l)));
    let r = g.label.0;
    [l.anchor[1] + r.top, l.anchor[0] + r.left, l.anchor[1] + r.bottom, l.anchor[0] + r.right]
}

fn place_list(
    g: &Grid,
    word: &dyn Fn(&str) -> String,
    number: &dyn Fn(&str) -> Option<i16>,
    widgets: &mut IndexMap<String, WidgetDoc>,
) -> Result<ListLayout, Refusal> {
    let (place, description, picture) = (word("place"), word("description"), word("picture"));
    let table = number("table").unwrap_or(0);
    let heading = word("heading") == "true";
    let wide = matches!(place.as_str(), "full" | "top");
    if wide && description == "side" {
        return Err((
            "options.description".into(),
            format!("a list on place: {place} is as wide as the page, so it has no side: write description: under, or place: left"),
        ));
    }
    if wide && picture != "none" {
        return Err((
            "options.picture".into(),
            format!("a list on place: {place} is as wide as the page, so a picture would lie on its rows: write place: left"),
        ));
    }
    if heading && table == 0 {
        return Err(("options.heading".into(), "a heading is a table's: write table: 1 or more, or take heading out".into()));
    }
    let most = match place.as_str() {
        "full" => 8,
        "top" => 5,
        _ => 13,
    };
    // What goes under the rows, and so the rows that fit over it.
    let under_lines: i16 = match (description.as_str(), table) {
        ("under", 0) => UNDER_LINES as i16,
        ("under", _) => 2,
        _ => 0,
    };
    let table_tall = if table == 0 {
        0
    } else {
        g.large + if heading { g.heading } else { 0 } + g.pitch * table - (g.pitch - g.line)
    };
    // The left column is the level select's; the right one ends its bars at
    // the page's right.
    let column = crate::skulls_menu::LIST_LAYOUT;
    let to_right = g.right - rows_of(column).right;
    let at = |visible: i16| match place.as_str() {
        "full" | "top" => ListLayout { skin: 2, anchor: WIDE_ANCHOR, bitmaps_left_of: i16::MAX, visible },
        "right" => ListLayout { anchor: [column.anchor[0] + to_right, column.anchor[1]], visible, ..column },
        _ => ListLayout { visible, ..column },
    };
    let foot_of = |visible: i16| {
        let r = rows_of(at(visible));
        let mut y = r.cap;
        if under_lines > 0 {
            y -= g.small + g.line * under_lines;
        }
        if table > 0 {
            y = if under_lines > 0 { y } else { r.bar } - table_tall;
        }
        y
    };
    let fits = (1..=most).rev().find(|n| foot_of(*n) >= g.foot);
    let visible = match (number("rows"), fits) {
        (_, None) => {
            return Err((
                "options.table".into(),
                format!("{table} table lines leave no room for a row: write fewer, or put the description at the side"),
            ));
        }
        (None, Some(n)) if place == "top" => n.min(3),
        (None, Some(n)) => n,
        (Some(n), Some(fits)) if n > fits => {
            return Err((
                "options.rows".into(),
                format!("{n} rows run past the bottom of the page with place: {place} and what is under them: write rows: {fits} or fewer; more rows scroll"),
            ));
        }
        (Some(n), _) => n,
    };
    let l = at(visible);
    let r = rows_of(l);
    let right = if wide { g.list_right } else { r.right };
    if place == "left" {
        widgets.insert("art.0".into(), art(crate::skulls_menu::FRAME.at, BRACKET));
    }
    // The other column.
    let (side_left, side_right) = if place == "right" {
        (g.left, g.left + (g.right - g.column))
    } else {
        (g.column, g.right)
    };
    let mut side_top = first_label(l)[0];
    if picture != "none" {
        let id = if place == "left" { "art.1" } else { "art.0" };
        let w = if picture == "map" {
            art([side_left, g.top], MAP)
        } else {
            art([side_left + SKULL_FROM_BOX[0], g.top + SKULL_FROM_BOX[1]], SKULL)
        };
        widgets.insert(id.into(), w);
        side_top = g.top - MAP.1[1] as i16 - g.small;
    }
    let mut y = r.bar;
    match description.as_str() {
        "side" => {
            let lines = (side_top - g.foot) / g.line;
            let rect = [side_top, side_left, side_top - lines * g.line, side_right];
            widgets.insert("description".into(), text("description", rect, None));
        }
        "under" => {
            let top = r.cap - g.small;
            let lines = ((top - g.foot) / g.line).min(under_lines);
            y = top - lines * g.line;
            widgets.insert("description".into(), text("description", [top, r.label, y, right], None));
        }
        _ => {}
    }
    if table > 0 {
        y -= g.large;
        if heading {
            widgets.insert("text.heading".into(), text("text.heading", [y, r.label, y - g.heading, right], None));
            y -= g.heading;
        }
        // A value has two fifths of the line, at its right.
        let split = right - (right - r.label) * 2 / 5;
        for k in 0..table {
            let top = y - g.pitch * k;
            for (cell, component, l, r) in [(2 * k, "text.label", r.label, split), (2 * k + 1, "text.value", split, right)] {
                let id = format!("panel.{cell}");
                let w = text(component, [top, l, top - g.line, r], Some(&id));
                widgets.insert(id, w);
            }
        }
    }
    Ok(l)
}

/// A detail page: its action where the lobby's buttons are, its words on
/// the lobby's panel, the picture under them, and the facts and ticks down
/// the right column. Everything starts at the action's label.
fn place_detail(g: &Grid, facts: i16, checks: i16, widgets: &mut IndexMap<String, WidgetDoc>) -> ListLayout {
    let l = ListLayout { skin: 0, anchor: DETAIL_ANCHOR, bitmaps_left_of: i16::MIN, visible: 1 };
    let left = rows_of(l).label;
    let [ink_bottom, ink_right] = PANEL_INK;
    let words_right = ink_right - g.medium;
    let hint = ink_bottom + g.medium + g.line;
    let body = hint + g.tight + 3 * g.line;
    widgets.insert("page.body".into(), text("text.label", [body, left, hint + g.tight, words_right], Some("page.body")));
    widgets.insert("description".into(), text("description.action", [hint, left, hint - g.line, words_right], None));
    widgets.insert("art.0".into(), art([left, ink_bottom - g.small], LOBBY_MAP));
    let (facts_left, facts_right) = (ink_right + g.medium, crate::ui_kit::layout::SAFE.right - g.tight);
    let split = facts_left + g.fact_label;
    for k in 0..facts {
        let top = g.top - g.pitch * k;
        for (name, component, l, r) in
            [("label", "text.emphasis", facts_left, split), ("value", "text.fact", split + g.tight, facts_right)]
        {
            let id = format!("page.fact.{k}.{name}");
            widgets.insert(id.clone(), text(component, [top, l, top - g.line, r], Some(&id)));
        }
    }
    if checks > 0 {
        let top = g.top - g.pitch * facts - g.small;
        let id = "page.check.heading";
        widgets.insert(id.into(), text("text.emphasis", [top, facts_left, top - g.line, facts_right], Some(id)));
        let half = (facts_right - facts_left - g.tight) / 2;
        for row in 0..checks {
            let top = top - g.pitch * (row + 1);
            for (column, l) in [(0, facts_left), (1, facts_right - half)] {
                let id = format!("page.check.{row}.{column}");
                widgets.insert(id.clone(), text("text.label", [top, l, top - g.line, l + half], Some(&id)));
            }
        }
    }
    l
}

// ---- a doc on a view ----

/// Slots a doc may leave out, and then has no widget for.
const OPTIONAL: [&str; 2] = ["body", "status"];

impl ScreenDoc {
    /// Puts the view's kind, layout and widgets into a doc that names one,
    /// over the words the doc gives. A doc with no view stays as it is.
    pub(crate) fn expand(&mut self, design: &DesignDoc) -> Result<(), DataError> {
        let file = format!("screens/{}.yaml", self.screen);
        let err = |at: &str, what: String| Err(DataError::new(&file, at, what));
        let Some(view) = self.view.clone() else {
            if !self.options.is_empty() {
                return err("options", "options are a view's: name it (view: list), or take them out".into());
            }
            return Ok(());
        };
        if !self.kind.is_empty() {
            return err("kind", format!("the {view} view gives the kind: take this line out"));
        }
        if self.layout.is_some() {
            return err("layout", format!("the {view} view gives the layout: take this line out, and choose with options"));
        }
        let placed = place(&view, &self.options, design).map_err(|(at, what)| DataError::new(&file, &at, what))?;
        for (id, w) in &self.widgets {
            by_hand(&placed, id, w, None).map_err(|(at, what)| DataError::new(&file, &at, what))?;
        }
        for (id, w) in &placed.widgets {
            if OPTIONAL.contains(&id.as_str()) && !self.widgets.contains_key(id) {
                continue;
            }
            let own = self.widgets.entry(id.clone()).or_default();
            own.component = w.component.clone();
            own.at = w.at;
            own.size = w.size;
            own.art = w.art;
            if own.text.is_none() {
                own.text = w.text.clone();
            }
        }
        self.kind = placed.kind.into();
        self.layout = Some(placed.layout.into());
        self.placed = Some(placed);
        Ok(())
    }

    /// The doc as it is written: without what its view gives.
    pub fn bare(&self) -> ScreenDoc {
        let mut d = self.clone();
        let Some(p) = d.placed.take() else { return d };
        d.kind.clear();
        d.layout = None;
        d.widgets.retain(|id, w| {
            let Some(v) = p.widgets.get(id) else { return true };
            for (own, given) in [(&mut w.component, &v.component), (&mut w.text, &v.text)] {
                if own == given {
                    *own = None;
                }
            }
            if w.at == v.at {
                w.at = None;
            }
            if w.size == v.size {
                w.size = None;
            }
            if w.art == v.art {
                w.art = None;
            }
            *w != WidgetDoc::default()
        });
        d
    }

    /// The rules of the doc's view ([`ScreenDoc::validate`]): nothing is
    /// placed by hand, the way back is in the legend, and the focus reaches
    /// every row.
    pub(crate) fn validate_view(&self) -> Result<(), Refusal> {
        let Some(view) = &self.view else { return Ok(()) };
        let Some(p) = &self.placed else {
            return Err(("view".into(), "the view is not laid out: read the doc with ScreenDoc::parse".into()));
        };
        for (id, w) in &self.widgets {
            by_hand(p, id, w, p.widgets.get(id))?;
        }
        if view == "settings" && self.settings.is_none() {
            return Err(("view".into(), "the settings view needs a settings: block, with its host, icon and name".into()));
        }
        if view == "cards" && self.cards.is_none() {
            return Err(("view".into(), "the cards view needs a cards: block, with its items".into()));
        }
        if let Some(prompts) = self.widgets.get("legend").and_then(|l| l.prompts.as_ref()) {
            let has = |g: &str| prompts.iter().any(|p| p.0.names().contains(&g));
            let answered = view == "message" && self.rows.is_empty() && has("A");
            if !has("B") && !answered {
                return Err((
                    "widgets.legend.prompts".into(),
                    "the legend has no way back: add [B, \"BACK\"], or take prompts out and the legend follows the focused row".into(),
                ));
            }
        }
        let shown = p.list.map(|l| l.visible as usize);
        if let Some(shown) = shown
            && self.rows.len() > shown
            && !self.scrolls
        {
            return Err((
                "rows".into(),
                format!("{} rows where {shown} show, so the focus would run off the end: write scrolls: true, or options: rows with more", self.rows.len()),
            ));
        }
        Ok(())
    }

    /// The doc on view `view` with `options`, its words kept and what it
    /// placed by hand dropped.
    pub fn with_view(&self, view: &str, options: Options) -> Result<ScreenDoc, String> {
        let design = data::active_design();
        let placed = place(view, &options, &design).map_err(|(_, what)| what)?;
        let mut d = self.bare();
        d.view = Some(view.into());
        d.options = options;
        d.kind.clear();
        d.layout = None;
        d.widgets.retain(|id, _| placed.widgets.contains_key(id) || !(id.starts_with("art.") || id.starts_with("panel.")));
        for (id, w) in &mut d.widgets {
            if placed.widgets.contains_key(id) {
                w.component = None;
                w.at = None;
                w.size = None;
                w.art = None;
            }
        }
        d.finished(&design)
    }

    /// The doc with option `name` of its view set to `value`, or back to the
    /// standard with none.
    pub fn with_option(&self, name: &str, value: Option<OptionValue>) -> Result<ScreenDoc, String> {
        if self.view.is_none() {
            return Err("the screen is on no view: choose one first".into());
        }
        let mut d = self.bare();
        match value {
            Some(v) => {
                d.options.insert(name.into(), v);
            }
            None => {
                d.options.shift_remove(name);
            }
        }
        d.finished(&data::active_design())
    }

    fn finished(mut self, design: &DesignDoc) -> Result<ScreenDoc, String> {
        self.expand(design).and_then(|()| self.validate(design)).map_err(|e| e.what)?;
        Ok(self)
    }
}

/// Refuses what a doc places by hand on a view: `given` is what the view
/// gave a doc already laid out, none for one just read.
fn by_hand(p: &Placed, id: &str, w: &WidgetDoc, given: Option<&WidgetDoc>) -> Result<(), Refusal> {
    let at = |f: &str| format!("widgets.{id}.{f}");
    if !p.widgets.contains_key(id) {
        if w.component.as_deref().is_some_and(|c| c.starts_with("legend")) {
            return Err((format!("widgets.{id}"), "a screen has one legend: put these prompts in widgets.legend".into()));
        }
        let ids: Vec<&str> = p.widgets.keys().map(String::as_str).filter(|k| !k.starts_with("panel.") && !k.starts_with("page.")).collect();
        return Err((
            format!("widgets.{id}"),
            format!("the {} view has no {id}: with these options it has {}", p.view, ids.join(", ")),
        ));
    }
    let none = WidgetDoc::default();
    let g = given.unwrap_or(&none);
    let options = named(p.view).map(|v| v.options).unwrap_or_default();
    let instead = if options.is_empty() {
        "take this out".to_string()
    } else {
        let names: Vec<&str> = options.iter().map(|o| o.name).collect();
        format!("take this out, and move it with options ({})", names.join(", "))
    };
    for (field, own) in [
        ("at", w.at != g.at && w.at.is_some()),
        ("size", w.size != g.size && w.size.is_some()),
        ("art", w.art != g.art && w.art.is_some()),
        ("component", w.component != g.component && w.component.is_some()),
    ] {
        if own {
            let what = match field {
                "at" => "places",
                "size" => "sizes",
                "art" => "gives the picture of",
                _ => "gives the style of",
            };
            return Err((at(field), format!("the {} view {what} {id}: {instead}", p.view)));
        }
    }
    Ok(())
}

// ---- the legend ----

/// The prompts of what `row` can do, then `extra` (a screen's own buttons),
/// then the way back.
pub fn legend(row: Option<&RowSpec>, extra: &[Prompt]) -> Vec<Prompt> {
    use components::legend as l;
    let mut v = Vec::new();
    if let Some(r) = row {
        match (&r.kind, &r.press) {
            (RowKind::Value { .. }, Press::Step) => v.push(l::change()),
            (RowKind::Value { .. }, Press::Open(_)) => v.push(l::pick()),
            (RowKind::Text { .. }, _) => v.push(Prompt::new(&[Glyph::A], "Edit")),
            (RowKind::Info { .. }, _) | (_, Press::Nothing) => {}
            _ => v.push(l::select()),
        }
    }
    let taken = |p: &Prompt| p.glyphs.iter().any(|g| matches!(g, Glyph::A | Glyph::B));
    v.extend(extra.iter().filter(|p| !taken(p)).cloned());
    v.push(l::back());
    v
}

// ---- a doc drawn from its view alone ----

/// A doc's row as a spec has it.
pub fn row_of(r: &RowDoc) -> RowSpec {
    use components::row;
    let values: Vec<&str> = r.values.iter().flatten().map(String::as_str).collect();
    let value = r.value.as_deref().unwrap_or_default();
    let mut s = match r.kind.as_str() {
        "value" => row::value(&r.text, &values, r.current.unwrap_or(0)),
        "pick" => row::pick(&r.text, &values, r.current.unwrap_or(0)),
        "open" => row::open(&r.text, r.open.as_deref().unwrap_or_default()),
        "info" => row::info(&r.text, value),
        "text" => row::text(&r.text, value, r.max_chars.unwrap_or(15)),
        "disabled" => row::disabled(&r.text),
        _ => row::action(&r.text),
    };
    s.description = r.help.clone();
    s
}

/// The state that shows a view with as much as it holds: every row, the
/// longest words.
pub const FULL: &str = "full";

const LONG: &str = "A long description fills its block, line after line, and stops before the legend. ";

/// Words that fill `lines` lines of `width`.
fn filler(width: i32, lines: usize) -> String {
    let words = LONG.repeat(lines + 1);
    text_fit::paragraph(&words, width, lines).replace('\n', " ")
}

/// Doc `doc` as its view draws it, focus on row `focus`: a page whose words
/// are all its doc's. `full` fills it ([`FULL`]).
pub fn spec_of(doc: &ScreenDoc, focus: usize, full: bool) -> Result<ScreenSpec, DataError> {
    let file = format!("screens/{}.yaml", doc.screen);
    let bad = |at: &str, what: String| DataError::new(&file, at, what);
    let Some(p) = &doc.placed else { return Err(bad("view", "the screen is on no view".into())) };
    let design = data::active_design();
    let title = doc.text("title", &[])?;
    let literal = |id: &str| doc.widget(id).and_then(|w| w.text.as_deref()).filter(|t| !data::lone_slot(t));
    let mut rows: Vec<RowSpec> = doc.rows.values().map(row_of).collect();
    let name = doc.screen.as_str();
    let opener = doc
        .opener
        .as_deref()
        .and_then(data::opener_named)
        .unwrap_or(Opener::MAIN_MENU);
    let mut s = match p.view {
        "list" | "detail" => {
            let l = p.list();
            if full {
                for n in rows.len()..l.visible as usize {
                    rows.push(components::row::action(&format!("Row {}, a long label", n + 1)).describe(""));
                }
            }
            let style = if l.skin == 2 { ValueStyle::Column } else { ValueStyle::Inline };
            let mut s = Screen::moved(name, &title, l, style);
            if p.widgets.contains_key("description") {
                s = s.description(p.description());
            }
            s
        }
        "picker" => {
            let mut values: Vec<String> = rows.iter().map(|r| r.label.clone()).collect();
            if full {
                values.extend((values.len()..9).map(|n| format!("Value {}, a long name", n + 1)));
            }
            let values: Vec<&str> = values.iter().map(String::as_str).collect();
            let help = if full {
                filler(p.width("description"), description_lines(p, &design))
            } else {
                rows.first().and_then(|r| r.description.clone()).unwrap_or_default()
            };
            rows.clear();
            Screen::picker(name, &title, &values, focus, &help, opener)
        }
        "message" => {
            use crate::ui_kit::dialog::{BODY_TOP, DialogBase, DialogGeometry, STATUS};
            let mut body = match doc.widget("body") {
                Some(_) => literal("body").unwrap_or("Body text.").to_string(),
                None => String::new(),
            };
            if full && rows.is_empty() {
                let lines = i32::from(BODY_TOP - STATUS.top) / design.spacing("line")?.max(1);
                body = filler(i32::from(STATUS.right - STATUS.left), lines as usize);
            } else if full {
                for n in rows.len()..DialogGeometry::fallback_for(DialogBase::Large).list_items {
                    rows.push(components::row::action(&format!("Row {}, a long label", n + 1)));
                }
            }
            let mut s = Screen::message(name, &title, &body, opener);
            if let Some(t) = literal("status") {
                s = s.status(t);
            }
            s
        }
        "code" => {
            let w = doc.widget("cells");
            let digits = w.and_then(|w| w.digits.as_deref()).unwrap_or("000000");
            let cells = components::dialog_cells(digits, Some(0), w.and_then(|w| w.gap_after));
            Screen::code_entry(name, &title, literal("body").unwrap_or_default(), cells, opener)
        }
        v => return Err(bad("view", format!("a {v} is drawn by its own screen"))),
    };
    if doc.backing.as_deref() == Some("screen")
        && let Some(under) = doc.opener.as_deref().and_then(crate::ui_kit::screens::sample)
    {
        s = s.over(under);
    }
    if full && p.widgets.contains_key("description") && p.view != "picker" {
        let help = filler(p.width("description"), description_lines(p, &design));
        for r in &mut rows {
            r.description = Some(help.clone());
        }
    }
    let given = doc.prompts("legend")?;
    let own = !given.is_empty();
    for mut r in rows {
        if !own {
            r.prompts = Some(legend(Some(&r), &[]));
        }
        s = s.row(r);
    }
    for (id, w) in &p.widgets {
        if let (Some(a), Some(at), Some(size)) = (w.art, w.at, w.size) {
            s = s.art(PaneArt {
                art: Art::Screen { screen_id: a.screen, pane: a.pane, index: a.index, image: a.image },
                at,
                size,
                depth: 0,
            });
        } else if id != "description"
            && let (Some(rect), Some(c)) = (p.rect(id), &w.component)
        {
            let [top, left, bottom, right] = rect;
            let lines = i32::from(top - bottom) / design.spacing("line")?.max(1);
            let words = match literal(id) {
                Some(t) => t.to_string(),
                None if full && lines > 1 => filler(i32::from(right - left), lines as usize),
                None if full => text_fit::line("A long line of words", i32::from(right - left)),
                None if lines > 1 => "A few words about it.".into(),
                None => continue,
            };
            let (font, colour) = design.text_style(c)?;
            s = s.text(PaneText {
                id: id.clone(),
                rect,
                font,
                colour,
                right: design.component(c)?.justify() == Justify::Right,
                text: words,
            });
        }
    }
    if own {
        s = s.legend(given);
    }
    let mut spec = s.build();
    spec.scrolls |= doc.scrolls;
    if p.widgets.contains_key("description") {
        spec.description = Some(p.description().into());
    }
    spec.focus = focus;
    if !own && p.view != "picker" {
        spec.prompts = legend(spec.rows.first(), &[]);
    }
    if p.view == "detail" {
        spec.panel = crate::mods_screen::page_layout::backing();
    }
    Ok(spec)
}

fn description_lines(p: &Placed, design: &DesignDoc) -> usize {
    let line = design.spacing("line").unwrap_or(20).max(1);
    p.rect("description").map_or(1, |[t, _, b, _]| (i32::from(t - b) / line).max(1) as usize)
}

/// Every state of doc `doc`, drawn from its view alone ([`spec_of`]); a
/// state named [`FULL`] is filled.
pub fn states_of(doc: &ScreenDoc) -> Result<Vec<(String, ScreenSpec)>, DataError> {
    doc.states
        .iter()
        .map(|(name, st)| {
            let mut s = spec_of(doc, st.focus, name == FULL)?;
            if let (Some(c), Some(cells)) = (st.cursor, s.dialog.as_mut().and_then(|d| d.cells.as_mut())) {
                cells.cursor = Some(c);
            }
            Ok((name.clone(), s))
        })
        .collect()
}

/// View `name` with `options` and a few plain words in it, for a picker's
/// preview.
pub fn sample(name: &str, options: &Options) -> Result<ScreenSpec, String> {
    let design = data::active_design();
    let mut d = data::require(named(name).ok_or_else(|| format!("there is no view {name:?}"))?.page)
        .map_err(|e| e.to_string())?
        .bare();
    if d.settings.is_some() || d.cards.is_some() {
        return crate::ui_kit::screens::sample(&d.screen).ok_or_else(|| format!("{} has no sample", d.screen));
    }
    d.view = Some(name.into());
    d.options = options.clone();
    for r in d.rows.values_mut() {
        r.help.get_or_insert_with(|| "What the row does.".into());
    }
    d.widgets.retain(|id, _| !id.starts_with("panel.") && !id.starts_with("text."));
    let d = d.finished(&design)?;
    spec_of(&d, 0, false).map_err(|e| e.what)
}

// ---- the screens still placed by hand ----

/// Our screens whose docs still place what a view has. The list only gets
/// shorter: a new screen names a view.
pub const BY_HAND: &[&str] = &[
    "account",
    "browser.filters",
    "campaign-rally",
    "campaigns",
    "clanker_player_options",
    "coop.friends",
    "coop.join",
    "firefight.wavesets",
    "firefight",
    "forge.controls",
    "forge.enemy-types",
    "forge.games",
    "forge.link",
    "forge.map-limits",
    "forge.menu",
    "forge.object-actions",
    "forge.objects",
    "forge.properties",
    "forge.question",
    "forge.round",
    "forge.rounds",
    "forge.settings",
    "forge.squad",
    "forge.squads",
    "forge.tools",
    "forge.variant",
    "forge.variants",
    "forge.wave-problems",
    "forge.wave",
    "forge.waves",
    "h1-options",
    "kit.choices",
    "kit.dialog.large",
    "kit.dialog",
    "kit.example",
    "kit.picker.game",
    "kit.picker.map-variant",
    "kit.picker.mode",
    "kit.picker",
    "lab.running",
    "lab.takeover.alongside",
    "lab.takeover",
    "map.picker.firefight",
    "map.picker.groups",
    "map.picker.siege",
    "map.picker.slayer",
    "map.picker.variants",
    "mods.pack",
    "mods",
    "siege.variants",
    "signin-code",
    "skulls.mp",
    "skulls.sandbox",
    "skulls.start",
    "theater.film",
    "theater.films",
    "theater.pause-menu",
    "theater.playback",
    "variant-more-options",
    "variant-quick",
    "vr.headset",
    "layout.list.panel-edge",
];

#[cfg(test)]
mod tests;
