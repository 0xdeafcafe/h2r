//! A screen of ours as data: what it shows and what each row does, in a
//! form the static checks ([`check`]), the offline preview
//! (`ui_kit::preview`), the open-screen log line and the agent API's UI
//! stack can all read (docs/extensions/game/ui-screens.md "Describe").

use serde::Serialize;

use crate::list_class::{ListLayout, TextBlock};
use crate::ui_kit::ids;
use crate::ui_kit::input::{Input, Prompt, footer_legend, legend, legend_named};

/// What a row is.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RowKind {
    /// A runs it.
    Action,
    /// A choice from `values`; the row displays the current value as text.
    Value { values: Vec<String>, current: usize },
    /// Shown, not pressed: `value` beside the label.
    Info { value: String },
    /// A opens the game's keyboard; `value` is the text so far.
    Text { value: String, max_chars: u16 },
}

/// Where a row's value goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueStyle {
    /// In the label as `Mythic: On` on a one-text skin.
    Inline,
    /// In the Controls skin's second text column.
    Column,
    /// In the skin's value text, the value alone (`On`), as the game's own
    /// settings dialog shows it: Quick Options' rows on its
    /// `setting_lists` skin (docs/extensions/game/ui-builder.md "The Dialog kind").
    Setting,
}

impl ValueStyle {
    /// Whether the value goes in the skin's second text.
    pub fn has_column(self) -> bool {
        matches!(self, ValueStyle::Column | ValueStyle::Setting)
    }
}

/// What a press on the row does, as far as a static reader can tell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Press {
    /// Logs or steps (`Chosen::Stepped`).
    Step,
    /// Opens the named screen of ours.
    Open(String),
    /// The screen's action.
    Act,
    /// Opens the keyboard.
    Keyboard,
    /// Nothing (an Info row).
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RowSpec {
    pub label: String,
    #[serde(flatten)]
    pub kind: RowKind,
    pub press: Press,
    /// Footer commands specific to this row, when the screen has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Vec<Prompt>>,
    /// The focused row's description, when the screen has one.
    pub description: Option<String>,
    /// The string ids the row shows (empty for texts served by slot).
    pub ids: Vec<u32>,
    /// Art drawn while the row has the focus, beside the screen's own
    /// ([`ScreenSpec::shown_art`]): a film's level picture in the Theater
    /// library. A settings dialog's art is the screen's own, never a
    /// row's: its top is the same in every state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<crate::ui_kit::view::PaneArt>,
    /// A section's name ([`RowSpec::heading`]): the focus passes over it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub heading: bool,
}

/// The row up or down from row `at` puts the focus on, headings passed over;
/// `at` itself with no row that way, and none when the next row is no
/// heading, which the list steps to itself.
pub fn step_over(rows: &[RowSpec], at: usize, down: bool) -> Option<usize> {
    let next = |i: usize| if down { i.checked_add(1).filter(|n| *n < rows.len()) } else { i.checked_sub(1) };
    let heading = |i: usize| rows.get(i).is_some_and(|r| r.heading);
    let mut to = next(at).filter(|n| heading(*n))?;
    while heading(to) {
        let Some(n) = next(to) else { return Some(at) };
        to = n;
    }
    Some(to)
}

impl RowSpec {
    /// The name of the section under it, in capitals: no value, no press,
    /// never the focus.
    pub fn heading(label: &str) -> Self {
        RowSpec { heading: true, ..RowSpec::info(&label.to_uppercase(), "") }
    }
    pub fn action(label: &str) -> Self {
        RowSpec {
            label: label.into(),
            kind: RowKind::Action,
            press: Press::Act,
            prompts: None,
            description: None,
            ids: Vec::new(),
            art: None,
            heading: false,
        }
    }
    pub fn value(label: &str, values: &[&str], current: usize) -> Self {
        RowSpec {
            label: label.into(),
            kind: RowKind::Value {
                values: values.iter().map(|v| v.to_string()).collect(),
                current,
            },
            press: Press::Step,
            prompts: None,
            description: None,
            ids: Vec::new(),
            art: None,
            heading: false,
        }
    }
    pub fn info(label: &str, value: &str) -> Self {
        RowSpec {
            label: label.into(),
            kind: RowKind::Info {
                value: value.into(),
            },
            press: Press::Nothing,
            prompts: None,
            description: None,
            ids: Vec::new(),
            art: None,
            heading: false,
        }
    }
    pub fn text(label: &str, value: &str, max_chars: u16) -> Self {
        RowSpec {
            label: label.into(),
            kind: RowKind::Text {
                value: value.into(),
                max_chars,
            },
            press: Press::Keyboard,
            prompts: None,
            description: None,
            ids: Vec::new(),
            art: None,
            heading: false,
        }
    }
    pub fn press(mut self, press: Press) -> Self {
        self.press = press;
        self
    }
    pub fn describe(mut self, text: &str) -> Self {
        self.description = Some(text.into());
        self
    }
    pub fn ids(mut self, ids: &[u32]) -> Self {
        self.ids = ids.to_vec();
        self
    }
    /// Art shown while the row has the focus.
    pub fn art(mut self, art: crate::ui_kit::view::PaneArt) -> Self {
        self.art = Some(art);
        self
    }
    /// The value as shown, if this row has one.
    pub fn shown_value(&self) -> Option<String> {
        match &self.kind {
            RowKind::Action => None,
            RowKind::Value { values, current } => values.get(*current).cloned(),
            RowKind::Info { value } | RowKind::Text { value, .. } => {
                (!value.is_empty()).then(|| value.clone())
            }
        }
    }
    /// The value alone, as a settings dialog shows it: `On` for a value
    /// row, the text for the others, `None` for an action.
    pub fn plain_value(&self) -> Option<String> {
        self.shown_value()
    }
    /// The texts the row's item draws: the label text, and the value text
    /// for a skin with a value column ([`ValueStyle::has_column`]).
    pub fn cells(&self, style: ValueStyle) -> (String, Option<String>) {
        match (style, self.shown_value()) {
            (ValueStyle::Inline, Some(v)) => (format!("{}: {v}", self.label), None),
            (ValueStyle::Inline, None) => (self.label.clone(), None),
            (ValueStyle::Column | ValueStyle::Setting, v) => (self.label.clone(), v),
        }
    }
    /// Every value the row can show, laid out as `cells` would (for the
    /// width check: the longest must fit, not just the current).
    pub fn every_cells(&self, style: ValueStyle) -> Vec<(String, Option<String>)> {
        match &self.kind {
            RowKind::Value { values, .. } => (0..values.len())
                .map(|current| {
                    RowSpec {
                        kind: RowKind::Value {
                            values: values.clone(),
                            current,
                        },
                        ..self.clone()
                    }
                    .cells(style)
                })
                .collect(),
            _ => vec![self.cells(style)],
        }
    }
}

/// Which list the screen's rows sit in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListPlace {
    /// The Controls tag's own list (two columns, full width).
    Controls,
    /// Moved and reskinned ([`ListLayout`]).
    Moved {
        skin: i16,
        anchor: [i16; 2],
        /// The Controls tag's frame art kept: bitmaps left of this x.
        bitmaps_left_of: i16,
        /// Rows laid out before it scrolls; 0 keeps the Controls six
        /// ([`ListLayout::visible`]).
        visible: i16,
    },
}

impl ListPlace {
    /// The rows shown: a layout's own count, else [`crate::ui_kit::preview::SHOWN`]
    /// (the Controls tag's six, of which the game shows five).
    pub fn shown(self) -> usize {
        match self {
            ListPlace::Moved { visible, .. } if visible > 0 => visible as usize,
            _ => crate::ui_kit::preview::SHOWN,
        }
    }
}

impl From<Option<ListLayout>> for ListPlace {
    fn from(l: Option<ListLayout>) -> Self {
        l.map_or(ListPlace::Controls, |l| ListPlace::Moved {
            skin: l.skin,
            anchor: l.anchor,
            bitmaps_left_of: l.bitmaps_left_of,
            visible: l.visible,
        })
    }
}

/// The description's text block.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct DescriptionBlock {
    /// `top, left, bottom, right`, Y up, screen centre origin.
    pub rect: [i16; 4],
    pub font: i16,
    pub colour: [f32; 3],
}

impl From<TextBlock> for DescriptionBlock {
    fn from(b: TextBlock) -> Self {
        DescriptionBlock {
            rect: b.rect,
            font: b.font,
            colour: b.colour,
        }
    }
}

/// A text of the screen that belongs to no row: a block of its pane set
/// once when the screen opens (a page's body, a table's cells, a
/// checklist), never focused or pressed ([`crate::list_class::PanelText`]
/// in game).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaneText {
    /// The widget id the view, the checks and the JSON use (`panel.body`).
    pub id: String,
    /// `top, left, bottom, right`, Y up, screen centre origin.
    pub rect: [i16; 4],
    pub font: i16,
    pub colour: [f32; 3],
    /// Right-justified (a table's value column), else left.
    pub right: bool,
    pub text: String,
}

/// A screen of ours, described.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScreenSpec {
    /// The id `Open` rows and `list_class::loader_of` know it by.
    pub name: String,
    pub title: String,
    /// The default transition or this page's override.
    #[serde(skip_serializing_if = "crate::ui_kit::animation::TransitionStyle::is_default")]
    pub animation: crate::ui_kit::animation::TransitionStyle,
    pub list: ListPlace,
    /// Where a second column of the list's rows goes: they run on there
    /// from the foot of the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second: Option<[i16; 2]>,
    pub style: ValueStyle,
    pub rows: Vec<RowSpec>,
    pub focus: usize,
    pub description: Option<DescriptionBlock>,
    /// The screen's own line in the description block, in place of the
    /// focused row's description: a page-wide line that can change while
    /// the same row stays focused
    /// ([`crate::ui_kit::screen::KitScreen::live_help`]).
    pub help: Option<String>,
    /// The legend under the description (or alone when there is none).
    pub prompts: Vec<Prompt>,
    /// The inputs the screen takes itself; B and Back close unless taken.
    pub inputs: Vec<Input>,
    /// More rows than the list shows is meant (the list scrolls).
    pub scrolls: bool,
    /// State-dependent content slots that must be populated.
    #[serde(skip_serializing_if = "crate::ui_kit::content::Requirements::is_empty")]
    pub content: crate::ui_kit::content::Requirements,
    /// The legend goes in the footer band (the screen's button legend,
    /// `list_class::FOOTER`), as on the game's own screens, rather than
    /// under the description.
    pub footer: bool,
    /// The host composites the page over a live picture.
    pub transparent: bool,
    /// The screen's own ids (title and the like).
    pub ids: Vec<u32>,
    /// Retail art the screen adds of its own (a frame, a picture), drawn
    /// over the frame art the layout keeps.
    pub art: Vec<crate::ui_kit::view::PaneArt>,
    /// Retail backing art the screen's own texts sit on by design (the
    /// pregame lobby's panels under a mod's page): drawn first, held
    /// neither to a list nor to its pixels ([`crate::ui_kit::view::Layer::Panel`]).
    pub panel: Vec<crate::ui_kit::view::PaneArt>,
    /// Texts that belong to no row ([`PaneText`]), drawn over the art.
    pub texts: Vec<PaneText>,
    /// A modal dialog over the screen beneath, drawn by
    /// [`crate::ui_kit::dialog::dialog_view`] rather than as a list
    /// (docs/extensions/game/ui-builder.md "Screen kinds").
    pub dialog: Option<crate::ui_kit::dialog::DialogSpec>,
    /// The live parent of a preview dialog opened from another kit screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underlay: Option<Box<ScreenSpec>>,
}

impl ScreenSpec {
    pub fn new(name: &str, title: &str) -> Self {
        ScreenSpec {
            name: name.into(),
            title: title.into(),
            animation: crate::ui_kit::animation::TransitionStyle::default(),
            list: ListPlace::Controls,
            second: None,
            style: ValueStyle::Column,
            rows: Vec::new(),
            focus: 0,
            description: None,
            help: None,
            prompts: Vec::new(),
            inputs: Vec::new(),
            scrolls: false,
            content: Default::default(),
            footer: false,
            transparent: false,
            ids: Vec::new(),
            art: Vec::new(),
            panel: Vec::new(),
            texts: Vec::new(),
            dialog: None,
            underlay: None,
        }
    }

    /// How many columns its rows are in.
    pub fn columns(&self) -> usize {
        1 + usize::from(self.second.is_some())
    }

    fn focused_prompts(&self) -> &[Prompt] {
        self.rows
            .get(self.focus)
            .and_then(|r| r.prompts.as_deref())
            .unwrap_or(&self.prompts)
    }

    /// The art drawn: the screen's own, then the focused row's
    /// ([`RowSpec::art`]), so a row's icon follows the focus.
    pub fn shown_art(&self) -> Vec<crate::ui_kit::view::PaneArt> {
        let mut v = self.art.clone();
        v.extend(self.rows.get(self.focus).and_then(|r| r.art.clone()));
        v
    }

    /// The footer legend as drawn, when the prompts go there.
    pub fn footer_text(&self) -> Option<String> {
        let prompts = self.focused_prompts();
        (self.footer && !prompts.is_empty()).then(|| footer_legend(prompts))
    }
    /// The focused row's description (the screen's help line when it has
    /// one) with the legend under it, as drawn.
    pub fn description_text(&self) -> Option<String> {
        let focused = self.rows.get(self.focus)?;
        let row = self.help.clone().or_else(|| focused.description.clone());
        let legend = if self.footer {
            String::new()
        } else {
            legend(&self.prompts)
        };
        match (row, legend.is_empty()) {
            (Some(d), true) => Some(d),
            (Some(d), false) => Some(format!("{d}\n\n{legend}")),
            (None, false) => Some(legend),
            (None, true) => None,
        }
    }
    /// One line for the log when the screen opens: `name: "Title"; rows:
    /// [0] Label = value ...; focus n; prompts [A] ...`.
    pub fn log_line(&self) -> String {
        let mut s = format!("{}: {:?}; rows:", self.name, self.title);
        for (i, r) in self.rows.iter().enumerate() {
            let (label, value) = r.cells(ValueStyle::Column);
            match value {
                Some(v) => s.push_str(&format!(" [{i}] {label:?} = {v:?}")),
                None => s.push_str(&format!(" [{i}] {label:?}")),
            }
        }
        s.push_str(&format!("; focus {}", self.focus));
        if !self.focused_prompts().is_empty() {
            s.push_str(&format!(
                "; prompts {}",
                legend_named(self.focused_prompts())
            ));
        }
        s
    }
}

/// A screen that can say what it shows now.
pub trait Describe {
    fn spec(&self) -> ScreenSpec;
}

// ---- static checks ----

/// What a list and its texts have room for, from the disc's tags and fonts
/// (`ui_kit::preview::Geometry`) or [`Room::FALLBACK`].
pub struct Room<'a> {
    /// Rows the list shows before it scrolls.
    pub visible: usize,
    /// Units the label and value texts are wide.
    pub label: i32,
    pub value: Option<i32>,
    /// A text's width in units, in the font the row uses.
    pub row_width: &'a dyn Fn(&str) -> i32,
    /// A text's width in the description's font, and its line height.
    pub description_width: &'a dyn Fn(&str) -> i32,
    pub description_line: i32,
    /// Whether the fonts draw a code point (the icon range included).
    pub has_glyph: &'a dyn Fn(char) -> bool,
    /// The footer legend's width, and the text's width in its font.
    pub footer: i32,
    pub footer_width: &'a dyn Fn(&str) -> i32,
}

/// Without the disc: the Controls list's five rows, the skin's 190-unit
/// text, and conduit-12's average of 7.5 units a character ("Custom Game
/// Browser", 19 characters, renders 136 wide; docs/live/live-custom-games.md).
pub mod fallback {
    pub const VISIBLE: usize = 5;
    pub const LABEL: i32 = 190;
    pub fn width(s: &str) -> i32 {
        (s.chars().count() as i32 * 15 + 1) / 2
    }
    pub const LINE: i32 = 15;
    /// The footer legend's room: header layout 0's second rectangle.
    pub const FOOTER: i32 = 300;
}

/// One thing wrong with a screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// More rows than the list shows, and the screen did not say it scrolls.
    Rows { rows: usize, visible: usize },
    /// A label or value wider than its text.
    Wide {
        row: usize,
        text: String,
        width: i32,
        room: i32,
    },
    /// The description (with the legend) runs past its rectangle.
    Description {
        row: usize,
        lines: usize,
        room: usize,
    },
    /// A string id no registered family owns.
    Id { row: Option<usize>, id: u32 },
    /// A row the screen cannot act on.
    Press { row: usize, why: String },
    /// A character the fonts do not draw.
    Glyph { row: Option<usize>, ch: char },
    /// The focus is past the rows.
    Focus { focus: usize, rows: usize },
    /// The footer legend is wider than the footer's text.
    Footer { text: String, width: i32, room: i32 },
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Finding::Rows { rows, visible } => write!(
                f,
                "{rows} rows but the list shows {visible}: say it scrolls (ScreenSpec::scrolls) or cut rows"
            ),
            Finding::Wide {
                row,
                text,
                width,
                room,
            } => write!(f, "row {row}: {text:?} is {width} wide in {room}"),
            Finding::Description { row, lines, room } => write!(
                f,
                "row {row}: the description takes {lines} lines in room for {room}"
            ),
            Finding::Id { row, id } => write!(f, "row {row:?}: id {id:#x} is in no family"),
            Finding::Press { row, why } => write!(f, "row {row}: {why}"),
            Finding::Glyph { row, ch } => {
                write!(f, "row {row:?}: U+{:04X} is not in the font", *ch as u32)
            }
            Finding::Focus { focus, rows } => write!(f, "focus {focus} past {rows} rows"),
            Finding::Footer { text, width, room } => {
                write!(f, "footer {text:?} is {width} wide in {room}")
            }
        }
    }
}

/// Greedy word wrap of `text` to `width` units by `measure`, keeping its
/// own line breaks (`\n`, `\r\n`).
pub fn wrap(text: &str, width: i32, measure: &dyn Fn(&str) -> i32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n').map(|l| l.trim_end_matches('\r')) {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if measure(&candidate) <= width || line.is_empty() {
                line = candidate;
            } else {
                out.push(std::mem::replace(&mut line, word.to_string()));
            }
        }
        out.push(line);
    }
    out
}

/// Every finding for `spec` in `room`.
pub fn check(spec: &ScreenSpec, room: &Room<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    if spec.rows.len() > room.visible * spec.columns() && !spec.scrolls {
        out.push(Finding::Rows {
            rows: spec.rows.len(),
            visible: room.visible,
        });
    }
    if spec.focus >= spec.rows.len().max(1) {
        out.push(Finding::Focus {
            focus: spec.focus,
            rows: spec.rows.len(),
        });
    }
    let owned = |id: u32| ids::FAMILIES.iter().any(|f| f.owns(id));
    for id in &spec.ids {
        if !owned(*id) {
            out.push(Finding::Id { row: None, id: *id });
        }
    }
    let glyphs = |row: Option<usize>, s: &str, out: &mut Vec<Finding>| {
        for ch in s.chars().filter(|c| !c.is_control()) {
            if !(room.has_glyph)(ch) && !out.contains(&Finding::Glyph { row, ch }) {
                out.push(Finding::Glyph { row, ch });
            }
        }
    };
    glyphs(None, &spec.title, &mut out);
    let sideways = spec.inputs.contains(&Input::Left) && spec.inputs.contains(&Input::Right);
    for (i, r) in spec.rows.iter().enumerate() {
        for id in &r.ids {
            if !owned(*id) {
                out.push(Finding::Id {
                    row: Some(i),
                    id: *id,
                });
            }
        }
        for (label, value) in r.every_cells(spec.style) {
            glyphs(Some(i), &label, &mut out);
            let w = (room.row_width)(&label);
            if w > room.label {
                out.push(Finding::Wide {
                    row: i,
                    text: label,
                    width: w,
                    room: room.label,
                });
            }
            if let Some(v) = value {
                glyphs(Some(i), &v, &mut out);
                let (w, r) = ((room.row_width)(&v), room.value.unwrap_or(0));
                if w > r {
                    out.push(Finding::Wide {
                        row: i,
                        text: v,
                        width: w,
                        room: r,
                    });
                }
            }
        }
        match (&r.kind, &r.press) {
            (RowKind::Action, Press::Nothing) => out.push(Finding::Press {
                row: i,
                why: "an action row whose press does nothing".into(),
            }),
            (RowKind::Value { values, .. }, _) if values.is_empty() => out.push(Finding::Press {
                row: i,
                why: "a value row with no options".into(),
            }),
            (RowKind::Value { values, .. }, Press::Step) if !sideways || values.len() < 2 => {
                out.push(Finding::Press {
                    row: i,
                    why: "a stepping row needs multiple options and left and right input".into(),
                });
            }
            (RowKind::Text { .. }, p) if *p != Press::Keyboard => out.push(Finding::Press {
                row: i,
                why: "a text row whose press does not open the keyboard".into(),
            }),
            _ => {}
        }
    }
    if let Some(text) = spec.footer_text() {
        glyphs(None, &text, &mut out);
        let w = (room.footer_width)(&text);
        if w > room.footer {
            out.push(Finding::Footer {
                text,
                width: w,
                room: room.footer,
            });
        }
    }
    if let Some(d) = spec.description {
        let height = i32::from(d.rect[0]) - i32::from(d.rect[2]);
        let width = i32::from(d.rect[3]) - i32::from(d.rect[1]);
        let fits = usize::try_from(height / room.description_line.max(1)).unwrap_or(0);
        for i in 0..spec.rows.len() {
            let s = ScreenSpec {
                focus: i,
                ..spec.clone()
            };
            let Some(text) = s.description_text() else {
                continue;
            };
            glyphs(Some(i), &text, &mut out);
            let lines = wrap(&text, width, room.description_width).len();
            if lines > fits {
                out.push(Finding::Description {
                    row: i,
                    lines,
                    room: fits,
                });
            }
        }
    }
    out
}

/// [`check`] without the disc: [`fallback`]'s room, every character drawn.
pub fn check_fallback(spec: &ScreenSpec) -> Vec<Finding> {
    let w = fallback::width;
    let room = Room {
        // A moved list shows what it says it does (a dialog's list shows
        // every row), as the disc check's geometry does; else the
        // Controls list's five.
        visible: match spec.list {
            ListPlace::Moved { visible, .. } if visible > 0 => spec.list.shown(),
            _ => fallback::VISIBLE,
        },
        label: fallback::LABEL,
        value: Some(fallback::LABEL),
        row_width: &w,
        description_width: &w,
        description_line: fallback::LINE,
        has_glyph: &|_| true,
        footer: fallback::FOOTER,
        footer_width: &w,
    };
    check(spec, &room)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::input::Glyph;

    fn room<'a>(w: &'a dyn Fn(&str) -> i32) -> Room<'a> {
        Room {
            visible: 5,
            label: 190,
            value: Some(100),
            row_width: w,
            description_width: w,
            description_line: 15,
            has_glyph: &|c| c != '\u{e1ff}',
            footer: 300,
            footer_width: w,
        }
    }

    #[test]
    fn a_sixth_row_needs_scroll_intent() {
        let mut s = ScreenSpec::new("t", "T");
        s.rows = (0..6)
            .map(|i| RowSpec::action(&format!("Row {i}")))
            .collect();
        let w = |t: &str| t.len() as i32 * 7;
        assert_eq!(
            check(&s, &room(&w)),
            vec![Finding::Rows {
                rows: 6,
                visible: 5
            }]
        );
        s.scrolls = true;
        assert_eq!(check(&s, &room(&w)), vec![]);
    }

    /// Without the disc, a moved list that shows every row (a dialog's)
    /// needs no scroll; the Controls list still shows five.
    #[test]
    fn the_fallback_check_takes_a_moved_lists_own_rows() {
        let mut s = ScreenSpec::new("t", "T");
        s.rows = (0..7)
            .map(|i| RowSpec::action(&format!("Row {i}")).press(Press::Act))
            .collect();
        let rows = |f: &[Finding]| f.iter().any(|f| matches!(f, Finding::Rows { .. }));
        assert!(rows(&check_fallback(&s)), "the Controls list's five");
        s.list = ListPlace::Moved {
            skin: 2,
            anchor: [-254, 87],
            bitmaps_left_of: i16::MIN,
            visible: 7,
        };
        assert!(!rows(&check_fallback(&s)), "a list of seven");
    }

    /// A settings dialog's row: the name, and the value alone in the
    /// value column; the inline skin puts the value in the label.
    #[test]
    fn a_setting_row_shows_its_value_alone() {
        let r = RowSpec::value("Difficulty", &["Easy", "Normal"], 1);
        let cells = |s| r.cells(s);
        assert_eq!(
            cells(ValueStyle::Setting),
            ("Difficulty".into(), Some("Normal".into()))
        );
        assert_eq!(
            cells(ValueStyle::Column),
            ("Difficulty".into(), Some("Normal".into()))
        );
        assert_eq!(
            cells(ValueStyle::Inline),
            ("Difficulty: Normal".into(), None)
        );
        assert!(ValueStyle::Setting.has_column() && !ValueStyle::Inline.has_column());
        assert_eq!(
            RowSpec::info("Status", "Ready").cells(ValueStyle::Setting),
            ("Status".into(), Some("Ready".into()))
        );
        assert_eq!(
            RowSpec::action("Start").cells(ValueStyle::Setting),
            ("Start".into(), None)
        );
        let every: Vec<_> = r
            .every_cells(ValueStyle::Setting)
            .into_iter()
            .filter_map(|(_, v)| v)
            .collect();
        assert_eq!(every, ["Easy", "Normal"]);
    }

    /// The longest of every value is measured, not only the current one:
    /// "Grunt Birthday Party: Off" against an inline skin.
    #[test]
    fn every_value_of_a_row_must_fit() {
        let mut s = ScreenSpec::new("t", "T");
        s.style = ValueStyle::Inline;
        s.inputs = vec![Input::Left, Input::Right];
        s.rows = vec![RowSpec::value("Grunt Birthday Party", &["On", "Off"], 0)];
        // On is 168 wide, Off 175: only Off overflows a 170-unit text.
        let w = |t: &str| t.len() as i32 * 7;
        let f = check(
            &s,
            &Room {
                label: 170,
                ..room(&w)
            },
        );
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(
            matches!(&f[0], Finding::Wide { text, width: 175, room: 170, .. } if text == "Grunt Birthday Party: Off"),
            "{f:?}"
        );
    }

    #[test]
    fn presses_inputs_ids_and_glyphs_are_checked() {
        let mut s = ScreenSpec::new("t", "T");
        s.ids = vec![0x1234_5678];
        s.rows = vec![
            RowSpec::action("Go").press(Press::Nothing),
            RowSpec::value("Pick", &["A", "B"], 0),
            RowSpec::text("Name", "", 15).press(Press::Act),
            RowSpec::info("Odd \u{e1ff}", "x").ids(&[ids::family("signin").id(0x10)]),
        ];
        let w = |t: &str| t.len() as i32;
        let f = check(&s, &room(&w));
        let why: Vec<String> = f.iter().map(|f| f.to_string()).collect();
        assert_eq!(f.len(), 5, "{why:#?}");
        assert!(f.contains(&Finding::Id {
            row: None,
            id: 0x1234_5678
        }));
        assert!(f.contains(&Finding::Glyph {
            row: Some(3),
            ch: '\u{e1ff}'
        }));
        assert!(why[1].contains("does nothing") && why[2].contains("left and right"));
        assert!(why[3].contains("keyboard"));
    }

    #[test]
    fn the_description_with_its_legend_must_fit_its_rectangle() {
        let mut s = ScreenSpec::new("t", "T");
        s.description = Some(DescriptionBlock {
            rect: [0, 0, -45, 100],
            font: 1,
            colour: [1.0; 3],
        });
        s.prompts = vec![Prompt::new(&[Glyph::A], "Go")];
        s.rows = vec![
            RowSpec::action("a").describe("short"),
            RowSpec::action("b").describe("one two three four five six seven eight nine"),
        ];
        let w = |t: &str| t.chars().count() as i32 * 10;
        let f = check(&s, &room(&w));
        // Row 0: "short", blank, legend = 3 lines in room for 3.
        assert_eq!(
            f,
            vec![Finding::Description {
                row: 1,
                lines: 7,
                room: 3
            }]
        );
        assert_eq!(
            s.description_text().unwrap(),
            "short\n\n\u{e100} GO",
            "focus 0"
        );
    }

    #[test]
    fn the_log_line_names_rows_values_and_prompts() {
        let mut s = ScreenSpec::new("kit.example", "Example");
        s.rows = vec![
            RowSpec::value("Grunts", &["On", "Off"], 1),
            RowSpec::action("Start"),
        ];
        s.prompts = vec![Prompt::new(&[Glyph::A], "Start")];
        assert_eq!(
            s.log_line(),
            "kit.example: \"Example\"; rows: [0] \"Grunts\" = \"Off\" [1] \"Start\"; focus 0; prompts [A] Start"
        );
    }
}
