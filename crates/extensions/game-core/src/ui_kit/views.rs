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

use crate::list_class::{ListLayout, MAX_PANEL_TEXTS, TextBlock};
use crate::ui_kit::dialog::{BODY_TOP, DialogBase};
use crate::ui_kit::components::{self, Screen};
use crate::ui_kit::data::{self, ArtDoc, DataError, DesignDoc, RowDoc, ScreenDoc, WidgetDoc};
use crate::ui_kit::input::{Glyph, Input, Prompt};
use crate::ui_kit::parts;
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
const BLANK: Slot = Slot { id: "blank", words: "What it says in place of its rows: loading, empty, failed", needed: false };
const HELP: Slot = Slot { id: "description", words: "A line in place of the focused row's help", needed: false };

/// The most lines a description under a list has.
const UNDER_LINES: i32 = 4;
/// The most tabs over a list, answers under a message, and the most lines
/// and figures of a scoreboard.
const TABS: i32 = 5;
const ANSWERS: i32 = 5;
const LINES: i32 = 13;
const FIGURES: i32 = 5;
/// The states a list has in place of its rows (`blank:` in a doc).
pub const BLANKS: [&str; 3] = ["loading", "empty", "failed"];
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
            OptionDef {
                name: "columns",
                words: "Columns",
                does: "the rows in one column or two side by side; left and right cross between them",
                values: Values::Number { least: 1, most: 2, step: 1 },
                standard: "1",
            },
            OptionDef {
                name: "tabs",
                words: "Tabs",
                does: "names over the rows, one of them on; left and right turn them",
                values: Values::Number { least: 0, most: TABS, step: 1 },
                standard: "0",
            },
        ],
        slots: &[TITLE, ROWS, HELP, LEGEND, BLANK],
        least: [200, 26],
        most: [517, 356],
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
        name: "form",
        words: "Form",
        meaning: "fields to fill in and one row that sends them, with a line for what is wrong",
        options: &[OptionDef {
            name: "rows",
            words: "Rows shown",
            does: "how many rows show; left out, as many as the doc has",
            values: Values::Number { least: 2, most: 8, step: 1 },
            standard: "",
        }],
        slots: &[
            TITLE,
            Slot { id: "rows", words: "The fields, then the row that sends them", needed: false },
            Slot { id: "error", words: "What is wrong, once it was sent", needed: false },
            HELP,
            LEGEND,
        ],
        least: [510, 150],
        most: [510, 318],
        grows: "down, a row at a time",
        padding: 8,
        page: "layout.form",
    },
    ViewDef {
        name: "scoreboard",
        words: "Scoreboard",
        meaning: "names down the left, each with its figures in columns",
        options: &[
            OptionDef {
                name: "lines",
                words: "Names",
                does: "how many names there is room for",
                values: Values::Number { least: 1, most: LINES, step: 1 },
                standard: "8",
            },
            OptionDef {
                name: "columns",
                words: "Figures",
                does: "how many figures each name has",
                values: Values::Number { least: 1, most: FIGURES, step: 1 },
                standard: "3",
            },
        ],
        slots: &[
            TITLE,
            Slot { id: "head.name", words: "The heading over the names", needed: false },
            Slot { id: "rows", words: "The names, their figures in values", needed: false },
            LEGEND,
            BLANK,
        ],
        least: [517, 60],
        most: [517, 356],
        grows: "down, a name at a time",
        padding: 8,
        page: "layout.scoreboard",
    },
    ViewDef {
        name: "message",
        words: "Message or question",
        meaning: "words over the screen beneath, answered with a button or with rows",
        options: &[
            OptionDef {
                name: "size",
                words: "Size",
                does: "the game's large dialog, or its small one",
                values: Values::Choice(&[("large", "Large"), ("small", "Small")]),
                standard: "large",
            },
            OptionDef {
                name: "answers",
                words: "Answers",
                does: "rows under the words; left out, as many as the doc has",
                values: Values::Number { least: 0, most: ANSWERS, step: 1 },
                standard: "",
            },
        ],
        slots: &[
            TITLE,
            Slot { id: "body", words: "What it says", needed: false },
            Slot { id: "status", words: "A line that changes while it is up", needed: false },
            Slot { id: "rows", words: "The answers, when there are more than a button's", needed: false },
            LEGEND,
        ],
        least: [283, 212],
        most: [544, 212],
        grows: "not at all: five lines of words, fewer over answers",
        padding: 8,
        page: "layout.dialog.message",
    },
    ViewDef {
        name: "notice",
        words: "Notice",
        meaning: "one thing the player has to have read, on the small dialog; A closes it",
        options: &[],
        slots: &[TITLE, Slot { id: "body", words: "What it says", needed: true }],
        least: [283, 212],
        most: [283, 212],
        grows: "not at all: five lines of words",
        padding: 8,
        page: "layout.dialog.notice",
    },
    ViewDef {
        name: "progress",
        words: "Progress",
        meaning: "something under way: what it is, how far it has come and what is left",
        options: &[],
        slots: &[
            TITLE,
            Slot { id: "body", words: "What is under way", needed: true },
            Slot { id: "progress.figure", words: "How far: 37%", needed: false },
            Slot { id: "progress.detail", words: "What is left, or what it is doing", needed: false },
            Slot { id: "rows", words: "The one row: stop it, or leave it running", needed: false },
            LEGEND,
        ],
        least: [283, 212],
        most: [283, 212],
        grows: "not at all",
        padding: 8,
        page: "layout.dialog.progress",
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
        meaning: "things to choose by their picture, or a grid of names",
        options: &[OptionDef {
            name: "show",
            words: "Shown as",
            does: "two pictures side by side, one in the middle, or a grid of names",
            values: Values::Choice(&[("row", "A row"), ("carousel", "One at a time"), ("grid", "A grid of names")]),
            standard: "row",
        }],
        slots: &[TITLE, Slot { id: "cards", words: "The cards", needed: true }, LEGEND],
        least: [476, 200],
        most: [608, 328],
        grows: "sideways, a card at a time, and the row slides; a grid down, a row of three at a time",
        padding: 6,
        page: "kit.cards",
    },
    ViewDef {
        name: "floating",
        words: "Floating menu",
        meaning: "what can be done to the thing under it, over the live picture with nothing behind it",
        options: &[],
        slots: &[TITLE, Slot { id: "floating", words: "Its point and its actions", needed: true }, LEGEND],
        least: [210, 40],
        most: [210, 144],
        grows: "down, an action at a time, to six; then moves to stay on the page",
        padding: 0,
        page: "layout.floating",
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
    /// Where its list goes, for a view that is a list on the page, and a
    /// message's answers.
    pub list: Option<ListLayout>,
    /// Where its second column of rows goes: the first's rows run on there.
    pub second: Option<[i16; 2]>,
    /// The layout of its cards ([`data::CARD_LAYOUTS`]).
    pub cards: Option<String>,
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

    /// Its pictures, in their order.
    pub fn pictures(&self) -> Vec<PaneArt> {
        self.widgets
            .values()
            .filter_map(|w| {
                let (a, at, size) = (w.art?, w.at?, w.size?);
                let art = Art::Screen { screen_id: a.screen, pane: a.pane, index: a.index, image: a.image };
                Some(PaneArt { art, at, size, depth: 0 })
            })
            .collect()
    }

    /// The widget a drawn view names `id`: its pictures are `art.0`, `art.1`
    /// in their order here, whatever they are called.
    pub fn piece_named(&self, id: &str) -> Option<&str> {
        let mut pictures = self.widgets.iter().filter(|(_, w)| w.art.is_some());
        match id.strip_prefix("art.").and_then(|k| k.parse::<usize>().ok()) {
            Some(k) => pictures.nth(k).map(|(id, _)| id.as_str()),
            None => self.widgets.get_key_value(id).map(|(id, _)| id.as_str()),
        }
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

    /// The rows it shows at once.
    pub fn shown(&self) -> Option<usize> {
        let columns = if self.second.is_some() { 2 } else { 1 };
        self.list.map(|l| l.visible as usize * columns)
    }

    /// The row left (`right` false) or right goes to from row `row` of
    /// `rows` in two columns.
    pub fn across(&self, row: usize, rows: usize, right: bool) -> Option<usize> {
        let column = self.second.and(self.list)?.visible as usize;
        if right { (row < column && rows > column).then(|| (row + column).min(rows - 1)) } else { row.checked_sub(column) }
    }

    /// The lines widget `id` has room for.
    pub fn lines(&self, id: &str) -> usize {
        let line = data::active_design().spacing("line").unwrap_or(20).max(1);
        self.rect(id).map_or(0, |[t, _, b, _]| (i32::from(t - b) / line).max(0) as usize)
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
    let (mut list, mut second, mut cards) = (None, None, None);
    let (kind, layout) = match name {
        "list" => {
            let (l, other) = place_list(&g, &word, &number, &mut widgets)?;
            (list, second) = (Some(l), other);
            ("list", if l.anchor == crate::skulls_menu::LIST_LAYOUT.anchor && other.is_none() { "level_select" } else { "moved" })
        }
        "form" => {
            list = Some(place_form(&g, number("rows"), &mut widgets));
            ("list", "moved")
        }
        "scoreboard" => {
            let (lines, columns) = (number("lines").unwrap_or(8), number("columns").unwrap_or(3));
            let room = (MAX_PANEL_TEXTS as i16 - 1) / columns - 1;
            if lines > room {
                return Err((
                    "options.lines".into(),
                    format!("{lines} names of {columns} figures are more than the {MAX_PANEL_TEXTS} texts a screen draws: write lines: {room} or fewer, or fewer columns"),
                ));
            }
            list = Some(place_scoreboard(&g, lines, columns, &mut widgets));
            ("list", "moved")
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
            let small = word("size") == "small";
            let base = if small { DialogBase::Small } else { DialogBase::Large };
            list = place_words(&g, base, number("answers").unwrap_or(0), &mut widgets);
            ("dialog", if small { "small" } else { "large" })
        }
        "notice" => {
            place_words(&g, DialogBase::Small, 0, &mut widgets);
            widgets.shift_remove("status");
            ("dialog", "small")
        }
        "progress" => {
            // One row, to stop it or to leave it running: the game draws
            // the lines again as it draws its rows.
            list = Some(DialogBase::Small.answers(1));
            let [left, right] = DialogBase::Small.words();
            let figure = BODY_TOP - g.line - g.small;
            let detail = figure - g.heading - g.small;
            widgets.insert("body".into(), text("body", [BODY_TOP, left, BODY_TOP - g.line, right], None));
            for (id, component, top, tall) in
                [("progress.figure", "text.heading", figure, g.heading), ("progress.detail", "status", detail, g.line)]
            {
                widgets.insert(id.into(), text(component, [top, left, top - tall, right], Some(id)));
            }
            ("dialog", "small")
        }
        "code" => {
            use crate::ui_kit::dialog::{CELL_TALL, CODE_TOP};
            let [left, right] = DialogBase::Large.words();
            let status = CODE_TOP - CELL_TALL - g.medium;
            widgets.insert("body".into(), text("body", [BODY_TOP, left, CODE_TOP + g.small, right], None));
            widgets.insert("cells".into(), of_component("cells"));
            widgets.insert("status".into(), text("status", [status, left, status - g.line, right], None));
            ("code_entry", "large")
        }
        "cards" => {
            cards = Some(word("show"));
            ("list", "moved")
        }
        _ => ("list", "moved"),
    };
    // The settings dialog writes its own legend.
    if name != "settings" {
        widgets.insert("legend".into(), of_component("legend"));
    }

    Ok(Placed { view: view.name, kind, layout, list, second, cards, widgets })
}

/// A dialog's words from under its title, and its answers under them: as
/// many lines as the answers leave.
fn place_words(g: &Grid, base: DialogBase, answers: i16, widgets: &mut IndexMap<String, WidgetDoc>) -> Option<ListLayout> {
    let [left, right] = base.words();
    let list = (answers > 0).then(|| base.answers(answers));
    let status = base.status();
    let foot = list.map_or(status.top, |l| first_label(l)[0]) + g.tight;
    let lines = (BODY_TOP - foot) / g.line;
    if lines > 0 {
        widgets.insert("body".into(), text("body", [BODY_TOP, left, BODY_TOP - lines * g.line, right], None));
    }
    if list.is_none() {
        widgets.insert("status".into(), text("status", [status.top, left, status.top - g.line, right], None));
    }
    list
}

/// A form: a list as wide as the page, what the focused field takes under
/// it, and the last line for what is wrong.
fn place_form(g: &Grid, rows: Option<i16>, widgets: &mut IndexMap<String, WidgetDoc>) -> ListLayout {
    let l = ListLayout { skin: 2, anchor: WIDE_ANCHOR, bitmaps_left_of: i16::MAX, visible: rows.unwrap_or(6) };
    let r = rows_of(l);
    let top = r.cap - g.small;
    let error = top - 3 * g.line - g.tight;
    widgets.insert("description".into(), text("description", [top, r.label, top - 3 * g.line, g.list_right], None));
    widgets.insert("error".into(), text("text.alert", [error, r.label, error - g.line, g.list_right], Some("error")));
    l
}

/// A scoreboard: the names are the list, in the left column, and their
/// figures are in even columns over the rest of the page.
fn place_scoreboard(g: &Grid, lines: i16, columns: i16, widgets: &mut IndexMap<String, WidgetDoc>) -> ListLayout {
    let column = crate::skulls_menu::LIST_LAYOUT;
    let from_label = first_label(column)[0] - column.anchor[1];
    let first = g.top - g.heading;
    let l = ListLayout { anchor: [column.anchor[0], first - from_label], bitmaps_left_of: i16::MIN, visible: lines, ..column };
    let r = rows_of(l);
    widgets.insert("head.name".into(), text("text.label", [g.top, r.label, g.top - g.line, r.right], Some("head.name")));
    let from = r.right + g.small;
    let wide = (g.right - from) / columns;
    let mut figure = |id: String, component: &str, top: i16, c: i16| {
        let right = g.right - wide * (columns - 1 - c);
        let w = text(component, [top, right - wide + g.small, top - g.line, right], Some(&id));
        widgets.insert(id, w);
    };
    for c in 0..columns {
        figure(format!("head.{c}"), "text.fact", g.top, c);
        for n in 0..lines {
            figure(format!("line.{n}.{c}"), "text.value", first - g.pitch * n, c);
        }
    }
    l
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
) -> Result<(ListLayout, Option<[i16; 2]>), Refusal> {
    let (place, description, picture) = (word("place"), word("description"), word("picture"));
    let table = number("table").unwrap_or(0);
    let heading = word("heading") == "true";
    let wide = matches!(place.as_str(), "full" | "top");
    let (tabs, two) = (number("tabs").unwrap_or(0), number("columns") == Some(2));
    for (option, on) in [("columns", two), ("tabs", tabs > 0)] {
        if on && !wide {
            return Err((
                format!("options.{option}"),
                format!("{option} go across the page, and a list on place: {place} has half of it: write place: full, or take {option} out"),
            ));
        }
    }
    if tabs == 1 {
        return Err(("options.tabs".into(), "one tab has nothing to turn to: write tabs: 2 or more, or take tabs out".into()));
    }
    if two && tabs > 0 {
        return Err(("options.columns".into(), "left and right turn the tabs, so they can't cross two columns: write columns: 1, or take tabs out".into()));
    }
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
        "full" if two => 13,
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
    // The strip of tabs over the first row.
    let strip = if tabs > 0 { g.line + g.medium } else { 0 };
    let at = |visible: i16| match place.as_str() {
        "full" | "top" if two => ListLayout { visible, bitmaps_left_of: i16::MIN, ..column },
        // The Controls screen's frame art frames its list where that screen
        // has it: one that tabs move down has none.
        "full" | "top" => ListLayout {
            skin: 2,
            anchor: [WIDE_ANCHOR[0], WIDE_ANCHOR[1] - strip],
            bitmaps_left_of: if strip > 0 { i16::MIN } else { i16::MAX },
            visible,
        },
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
    let right = if two {
        g.right
    } else if wide {
        g.list_right
    } else {
        r.right
    };
    if tabs > 0 {
        let top = first_label(l)[0] + strip;
        let wide = (g.right - r.label) / tabs;
        for k in 0..tabs {
            let id = format!("tab.{k}");
            let left = r.label + wide * k;
            let w = text("text.tab", [top, left, top - g.line, left + wide - g.small], Some(&id));
            widgets.insert(id, w);
        }
    }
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
            // The level select's picture belongs with its list, on the left.
            art([side_left, g.top], if place == "left" { MAP } else { LOBBY_MAP })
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
    Ok((l, two.then_some([column.anchor[0] + to_right, column.anchor[1]])))
}

/// A detail page: its action where the lobby's buttons are, its words on
/// the lobby's panel, the picture under them, and the facts beside the
/// panel. Everything starts at the action's label. The ticks are under the
/// facts and clear of the panel, so they have the whole right column: two of
/// the longest side by side.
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
        let top = (g.top - g.pitch * facts).min(ink_bottom) - g.small;
        let id = "page.check.heading";
        widgets.insert(id.into(), text("text.emphasis", [top, g.column, top - g.line, facts_right], Some(id)));
        let half = (facts_right - g.column - g.tight) / 2;
        for row in 0..checks {
            let top = top - g.pitch * (row + 1);
            for (column, l) in [(0, g.column), (1, facts_right - half)] {
                let id = format!("page.check.{row}.{column}");
                widgets.insert(id.clone(), text("text.label", [top, l, top - g.line, l + half], Some(&id)));
            }
        }
    }
    l
}

// ---- a doc on a view ----

/// Slots a doc may leave out, and then has no widget for.
const OPTIONAL: [&str; 5] = ["body", "status", "error", "progress.figure", "progress.detail"];

impl ScreenDoc {
    /// Puts the view's kind, layout and widgets into a doc that names one,
    /// over the words the doc gives. A doc with no view stays as it is.
    pub(crate) fn expand(&mut self, design: &DesignDoc) -> Result<(), DataError> {
        let file = format!("screens/{}.yaml", self.screen);
        let err = |at: &str, what: String| Err(DataError::new(&file, at, what));
        let Some(view) = self.view.clone() else {
            if !self.parts.is_empty() {
                return err("parts", "a part goes where a view leaves room, and this screen names no view: choose a view first".into());
            }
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
        if self.cards.as_ref().is_some_and(|c| view == "cards" && !c.layout.is_empty()) {
            return err("cards.layout", "the cards view gives the layout: take this line out, and write options: show: row, carousel or grid".into());
        }
        let options = self.counted(&view).map_err(|what| DataError::new(&file, "rows", what))?;
        let mut placed = place(&view, &options, design).map_err(|(at, what)| DataError::new(&file, &at, what))?;
        if !self.parts.is_empty() {
            if !parts::ON.contains(&view.as_str()) {
                return err("parts", format!("the {view} view draws all of its screen: take the parts out, or write view: list"));
            }
            if let Some((id, of)) = self.widgets.keys().find_map(|id| Some((id, parts::owner(&self.parts, id)?))) {
                return err(
                    &format!("widgets.{id}"),
                    format!("{id} is a part's piece: word it in parts.{of}.texts, move it with parts.{of}.at, and take this out"),
                );
            }
            let known = parts::active();
            for (id, u) in &self.parts {
                let pieces = parts::pieces(id, u, &known).map_err(|(at, what)| DataError::new(&file, &format!("parts.{id}{at}"), what))?;
                placed.widgets.extend(pieces);
            }
        }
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
        if let (Some(c), Some(layout)) = (&mut self.cards, &placed.cards) {
            c.layout = layout.clone();
        }
        self.placed = Some(placed);
        Ok(())
    }

    /// The doc's options, with its number of rows for a view that shows
    /// every one of them (a message's answers, a form's fields).
    fn counted(&self, view: &str) -> Result<Options, String> {
        let mut options = self.options.clone();
        let name = match view {
            "message" => "answers",
            "form" => "rows",
            _ => return Ok(options),
        };
        let n = self.rows.len() as i32;
        if n > 0 && !options.contains_key(name) {
            let takes = named(view).and_then(|v| v.option(name)).map(|o| o.values);
            if let Some(Values::Number { least, most, .. }) = takes {
                if n > most {
                    return Err(format!("{n} rows where a {view} has room for {most}: write fewer, or view: list, which scrolls"));
                }
                options.insert(name.into(), OptionValue::Number(n.max(least)));
            }
        }
        Ok(options)
    }

    /// The doc as it is written: without what its view gives.
    pub fn bare(&self) -> ScreenDoc {
        let mut d = self.clone();
        let Some(p) = d.placed.take() else { return d };
        d.kind.clear();
        d.layout = None;
        if let (Some(c), Some(_)) = (&mut d.cards, &p.cards) {
            c.layout.clear();
        }
        d.widgets.retain(|id, w| {
            let Some(v) = p.widgets.get(id) else { return true };
            for (own, given) in [(&mut w.component, &v.component), (&mut w.text, &v.text)] {
                // An optional text is there because the doc names it.
                if own == given && !(OPTIONAL.contains(&id.as_str()) && own.as_deref().is_some_and(data::lone_slot)) {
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
        self.validate_headings()?;
        self.validate_blank()?;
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
        if view == "floating" && self.floating.is_none() {
            return Err(("view".into(), "the floating view needs a floating: block, with its anchor and actions".into()));
        }
        for (id, w) in &self.widgets {
            let room = p.lines(id);
            if let Some(t) = w.text.as_deref().filter(|t| !data::lone_slot(t))
                && room > 0
                && p.kind != "list"
            {
                let n = text_fit::paragraph(t, p.width(id), usize::MAX).lines().count();
                if n > room {
                    return Err((
                        format!("widgets.{id}.text"),
                        format!("{n} lines where {room} fit: write fewer words, fewer answers, or options: size: large"),
                    ));
                }
            }
        }
        self.validate_rows(view, p)?;
        if let Some(prompts) = self.widgets.get("legend").and_then(|l| l.prompts.as_ref()) {
            let has = |g: &str| prompts.iter().any(|p| p.0.names().contains(&g));
            let answered = matches!(view.as_str(), "message" | "notice") && self.rows.is_empty() && has("A");
            if !has("B") && !answered {
                return Err((
                    "widgets.legend.prompts".into(),
                    "the legend has no way back: add [B, \"BACK\"], or take prompts out and the legend follows the focused row".into(),
                ));
            }
        }
        if let Some(shown) = p.shown()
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

    /// What a view asks of its rows, and of a state's tab.
    fn validate_rows(&self, view: &str, p: &Placed) -> Result<(), Refusal> {
        let refuse = |at: String, what: &str| Err((at, what.to_string()));
        let tabs = p.widgets.keys().filter(|id| id.starts_with("tab.")).count();
        for (name, s) in &self.states {
            if s.tab.is_some_and(|t| t >= tabs) {
                return Err((
                    format!("states.{name}.tab"),
                    format!("the screen has {tabs} tabs, counted from 0: write options: tabs with more, or take tab out"),
                ));
            }
        }
        let across = match (p.second.is_some(), tabs > 0) {
            (true, _) => Some("cross between the columns"),
            (_, true) => Some("turn the tabs"),
            _ => None,
        };
        if let Some(does) = across
            && let Some((id, _)) = self.rows.iter().find(|(_, r)| r.kind == "value")
        {
            return Err((
                format!("rows.{id}.kind"),
                format!("left and right {does}, so they can't step a value: write kind: pick, whose A opens the values"),
            ));
        }
        match view {
            "progress" if self.rows.len() > 1 => refuse(
                "rows".into(),
                "progress has one row, to stop it or to leave it running: take the others out, or write view: message",
            ),
            "notice" | "cards" | "floating" if !self.rows.is_empty() => {
                Err(("rows".into(), format!("the {view} view has no rows: take them out, or write view: message")))
            }
            "form" if !self.rows.is_empty() => {
                let field = |r: &RowDoc| matches!(r.kind.as_str(), "text" | "value" | "pick");
                if !self.rows.values().any(field) {
                    return refuse("rows".into(), "a form has a field to fill in: write a row of kind: text, value or pick, or view: list");
                }
                match self.rows.last() {
                    Some((id, r)) if !matches!(r.kind.as_str(), "action" | "open") => {
                        refuse(format!("rows.{id}"), "a form ends with the row that sends it: write a last row of kind: action")
                    }
                    _ => Ok(()),
                }
            }
            "scoreboard" => {
                if self.scrolls {
                    return refuse("scrolls".into(), "a scoreboard shows every name at once: take scrolls out, and write options: lines with more");
                }
                let columns = p.widgets.keys().filter(|id| id.starts_with("head.") && *id != "head.name").count();
                for (id, r) in &self.rows {
                    let n = r.values.as_ref().map_or(0, Vec::len);
                    if n != 0 && n != columns {
                        return Err((
                            format!("rows.{id}.values"),
                            format!("{n} figures where the scoreboard has {columns} columns: give every column one, or write options: columns: {n}"),
                        ));
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A heading names the rows under it: it is not first, where a list
    /// opens, it has a row under it, and no state's focus is on it.
    fn validate_headings(&self) -> Result<(), Refusal> {
        let heading = |i: usize| self.rows.get_index(i).is_some_and(|(_, r)| r.kind == "heading");
        for (i, id) in self.rows.keys().enumerate().filter(|(i, _)| heading(*i)) {
            let at = format!("rows.{id}");
            if i == 0 {
                return Err((at, "a list opens on its first row, and the focus passes over a heading: name the first section in the title, and put a row here".into()));
            }
            if i + 1 == self.rows.len() || heading(i + 1) {
                return Err((at, "a heading has nothing under it: add a row after it, or take it out".into()));
            }
        }
        match self.states.iter().find(|(_, s)| heading(s.focus)) {
            Some((name, s)) => Err((
                format!("states.{name}.focus"),
                format!("row {} is a heading, which the focus passes over: write focus: {}", s.focus, s.focus + 1),
            )),
            None => Ok(()),
        }
    }

    /// What stands in for the rows is a list's, is one of [`BLANKS`], says
    /// something, and has a state that shows it.
    fn validate_blank(&self) -> Result<(), Refusal> {
        for (name, b) in &self.blank {
            let at = format!("blank.{name}");
            if !matches!(self.view.as_deref(), Some("list" | "scoreboard")) {
                return Err((at, "only the list and scoreboard views have something in place of their rows: take blank out".into()));
            }
            if !BLANKS.contains(&name.as_str()) {
                return Err((at, format!("{name} is not one of {}", BLANKS.join(", "))));
            }
            if b.text.trim().is_empty() {
                return Err((format!("{at}.text"), "it says something in place of the rows".into()));
            }
            if !self.states.contains_key(name) {
                return Err((at, format!("no state shows it: add {name}: with focus: 0 to states")));
            }
        }
        Ok(())
    }

    /// What the list shows in place of its rows while they are `which`
    /// ([`BLANKS`]): one row that does nothing, and its legend. A list that
    /// failed is asked for again with A.
    pub fn blank_row(&self, which: &str) -> Option<RowSpec> {
        let b = self.blank.get(which)?;
        let mut r = components::row::info(&b.text, "");
        r.description = b.help.clone();
        r.prompts = Some(if which == "failed" {
            vec![Prompt::new(&[Glyph::A], "Try again"), components::legend::back()]
        } else {
            vec![components::legend::back()]
        });
        if which == "failed" {
            r = r.press(Press::Act);
        }
        Some(r)
    }

    /// The doc on view `view` with `options`, its words kept and what it
    /// placed by hand dropped.
    pub fn with_view(&self, view: &str, options: Options) -> Result<ScreenDoc, String> {
        let design = data::active_design();
        let mut d = self.bare();
        d.view = Some(view.into());
        d.options = options;
        let placed = place(view, &d.counted(view)?, &design).map_err(|(_, what)| what)?;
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

    /// A bare doc laid out and checked: an error is what to say of it.
    pub(crate) fn finished(mut self, design: &DesignDoc) -> Result<ScreenDoc, String> {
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
        "heading" => row::heading(&r.text),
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
    drawn(doc, focus, 0, full, None)
}

/// [`spec_of`], tab `tab` on, and `blank` in place of its rows.
fn drawn(doc: &ScreenDoc, focus: usize, tab: usize, full: bool, blank: Option<&str>) -> Result<ScreenSpec, DataError> {
    let file = format!("screens/{}.yaml", doc.screen);
    let bad = |at: &str, what: String| DataError::new(&file, at, what);
    let Some(p) = &doc.placed else { return Err(bad("view", "the screen is on no view".into())) };
    let design = data::active_design();
    let title = doc.text("title", &[])?;
    let literal = |id: &str| doc.widget(id).and_then(|w| w.text.as_deref()).filter(|t| !data::lone_slot(t));
    let blank = blank.and_then(|b| doc.blank_row(b));
    let mut rows: Vec<RowSpec> = match &blank {
        Some(r) => vec![r.clone()],
        None => doc.rows.values().map(row_of).collect(),
    };
    let name = doc.screen.as_str();
    let opener = doc
        .opener
        .as_deref()
        .and_then(data::opener_named)
        .unwrap_or(Opener::MAIN_MENU);
    let mut s = match p.view {
        "list" | "detail" | "form" | "scoreboard" => {
            let l = p.list();
            if full && p.view != "form" {
                for n in rows.len()..p.shown().unwrap_or(0) {
                    rows.push(components::row::action(&format!("Row {}, a long label", n + 1)).describe(""));
                }
            }
            let style = if l.skin == 2 { ValueStyle::Column } else { ValueStyle::Inline };
            let mut s = Screen::moved(name, &title, l, style);
            if let Some(at) = p.second {
                s = s.second_column(at);
            }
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
        "message" | "notice" | "progress" | "code" => {
            let body = match doc.widget("body") {
                Some(_) if full => filler(p.width("body"), p.lines("body")),
                Some(_) => literal("body").unwrap_or("Body text.").to_string(),
                None => String::new(),
            };
            let status = match doc.widget("status") {
                Some(_) if full => Some(text_fit::line(LONG, p.width("status"))),
                _ => literal("status").map(str::to_string),
            };
            let mut s = if p.view == "code" {
                let w = doc.widget("cells");
                let digits = w.and_then(|w| w.digits.as_deref()).unwrap_or("000000");
                let mut cells = components::dialog_cells(digits, Some(0), w.and_then(|w| w.gap_after));
                cells.top = crate::ui_kit::dialog::CODE_TOP;
                Screen::code_entry(name, &title, &body, cells, opener)
            } else {
                let base = if p.layout == "small" { DialogBase::Small } else { DialogBase::Large };
                Screen::dialog(name, &title, base, opener).body(&body)
            };
            if let Some(l) = p.list {
                s = s.at(l);
                if full {
                    for n in rows.len()..l.visible as usize {
                        rows.push(components::row::action(&format!("Answer {}, a long label", n + 1)));
                    }
                }
            }
            if let Some(t) = status {
                s = s.status(&t);
            }
            s
        }
        // A part alone, for its preview ([`parts::sample`]).
        "part" => Screen::moved(name, &title, crate::skulls_menu::LIST_LAYOUT, ValueStyle::Inline),
        v => return Err(bad("view", format!("a {v} is drawn by its own screen"))),
    };
    if doc.backing.as_deref() == Some("screen")
        && let Some(under) = doc.opener.as_deref().and_then(crate::ui_kit::screens::sample)
    {
        s = s.over(under);
    }
    if full && p.widgets.contains_key("description") && p.view != "picker" {
        let help = filler(p.width("description"), description_lines(p, &design));
        for r in rows.iter_mut().filter(|r| !r.heading) {
            r.description = Some(help.clone());
        }
    }
    let mut given = doc.prompts("legend")?;
    if p.view == "notice" && given.is_empty() {
        given = vec![Prompt::new(&[Glyph::A], "OK")];
    }
    let own = !given.is_empty() && blank.is_none();
    let tabs = p.widgets.keys().any(|id| id.starts_with("tab."));
    let turn = if tabs { vec![Prompt::new(&[Glyph::DpadLeft, Glyph::DpadRight], "Tab")] } else { Vec::new() };
    let first = rows.first().cloned();
    for mut r in rows {
        if !own && r.prompts.is_none() {
            r.prompts = Some(legend(Some(&r), &turn));
        }
        s = s.row(r);
    }
    for (id, w) in &p.widgets {
        // A dialog draws its own words.
        if matches!(id.as_str(), "description" | "body" | "status") {
            continue;
        }
        if let (Some(a), Some(at), Some(size)) = (w.art, w.at, w.size) {
            s = s.art(PaneArt {
                art: Art::Screen { screen_id: a.screen, pane: a.pane, index: a.index, image: a.image },
                at,
                size,
                depth: 0,
            });
        } else if let (Some(rect), Some(c)) = (p.rect(id), &w.component) {
            let (room, lines) = (p.width(id), p.lines(id));
            let optional = OPTIONAL.contains(&id.as_str());
            let figure = id.strip_prefix("line.").and_then(|cell| {
                let (row, column) = cell.split_once('.')?;
                Some((row.parse::<usize>().ok()?, column.parse::<usize>().ok()?))
            });
            let words = match literal(id) {
                // What stands in for the rows stands in for their figures.
                _ if blank.is_some() && figure.is_some() => continue,
                _ if optional && doc.widget(id).is_none() => continue,
                Some(t) => t.to_string(),
                None => match figure.and_then(|(row, column)| doc.rows.get_index(row)?.1.values.as_ref()?.get(column).cloned()) {
                    Some(v) => v,
                    None if full && figure.is_some() => "9999".into(),
                    None if full && lines > 1 => filler(room, lines),
                    None if full => text_fit::line("A long line of words", room),
                    None if lines > 1 => "A few words about it.".into(),
                    None => continue,
                },
            };
            let style = if id.strip_prefix("tab.").and_then(|t| t.parse().ok()) == Some(tab) { "text.tab.on" } else { c.as_str() };
            let (font, colour) = design.text_style(style)?;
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
    if (tabs || p.second.is_some()) && !spec.inputs.contains(&Input::Left) {
        spec.inputs.extend([Input::Left, Input::Right]);
    }
    spec.scrolls |= doc.scrolls;
    if p.widgets.contains_key("description") {
        spec.description = Some(p.description().into());
    }
    spec.focus = focus;
    if !own && p.view != "picker" {
        spec.prompts = match first {
            Some(r) => r.prompts.clone().unwrap_or_else(|| legend(Some(&r), &turn)),
            None => legend(None, &turn),
        };
    }
    if p.view == "detail" {
        spec.panel = crate::mods_screen::page_layout::backing();
    }
    Ok(spec)
}

/// The most lines the description under a list, or beside it, has.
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
            let blank = BLANKS.contains(&name.as_str()).then_some(name.as_str());
            let mut s = drawn(doc, st.focus, st.tab.unwrap_or(0), name == FULL, blank)?;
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
    if d.settings.is_some() || d.floating.is_some() {
        return crate::ui_kit::screens::sample(&d.screen).ok_or_else(|| format!("{} has no sample", d.screen));
    }
    d.view = Some(name.into());
    d.options = options.clone();
    let placed = place(name, &d.counted(name)?, &design).map_err(|(_, what)| what)?;
    // As many rows as the options ask for, and only the words they place.
    if matches!(name, "message" | "progress" | "form" | "scoreboard") || options.contains_key("rows") {
        let shown = placed.shown().unwrap_or(0);
        // A form's last row sends it, so what goes is before it.
        while d.rows.len() > shown {
            d.rows.shift_remove_index(d.rows.len().saturating_sub(2));
        }
        for n in d.rows.len()..shown {
            let row = RowDoc { kind: "action".into(), text: format!("Row {}", n + 1), ..RowDoc::default() };
            d.rows.insert(format!("row.{n}"), row);
        }
        let rows: Vec<RowDoc> = d.rows.drain(..).map(|(_, r)| r).collect();
        d.rows = rows.into_iter().enumerate().map(|(n, r)| (format!("row.{n}"), r)).collect();
        for r in d.rows.values_mut().filter(|_| name == "scoreboard") {
            r.values = None;
        }
    }
    let steps = placed.second.is_some() || placed.widgets.contains_key("tab.0");
    for r in d.rows.values_mut() {
        r.help.get_or_insert_with(|| "What the row does.".into());
        if steps && r.kind == "value" {
            r.kind = "pick".into();
        }
    }
    d.widgets.retain(|id, _| placed.widgets.contains_key(id));
    d.scrolls = name != "scoreboard" && placed.shown().is_some_and(|n| d.rows.len() > n);
    d.states.clear();
    d.blank.clear();
    let d = d.finished(&design)?;
    if let Some(c) = &d.cards {
        use crate::ui_kit::card;
        let row = card::Row::of(c);
        return Ok(card::spec_of(&d, &row, card::State::at(0, row.cards.len(), row.layout)));
    }
    spec_of(&d, 0, false).map_err(|e| e.what)
}

// ---- the screens still placed by hand ----

/// Our screens whose docs still place what a view has. The list only gets
/// shorter: a new screen names a view.
pub const BY_HAND: &[&str] = &[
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
