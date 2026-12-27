//! The state table from system.pl, at one CSS pixel per Studio point.

use dear_imgui_rs::{StyleVar, Ui};

use super::super::{
    button::{Button, Tone, Tool},
    field::{self, Boxed, Combo, Search, Tick},
    form,
    icon::{self, Icon},
    menu::MenuRow,
    row::Row,
    tabs::DocTab,
    tips::{Bound, Tip},
    tokens::{self as t, size},
    touch::{fill, line, mid, passed_by, still, text, touch},
};
use crate::theme::{self, Fonts, Pose};

const WIDTH: f32 = 1360.0;
const NAME_WIDTH: f32 = 120.0;
const SAMPLE: f32 = 176.0;
const HEADER: f32 = 20.0;
const LINE: [f32; 4] = rgba(0x2a2a2d);
pub(super) const HEIGHT: f32 = 773.0;

const fn rgba(rgb: u32) -> [f32; 4] {
    [(rgb >> 16) as f32 / 255.0, ((rgb >> 8) & 255) as f32 / 255.0, (rgb & 255) as f32 / 255.0, 1.0]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Rest,
    Hover,
    Edit,
    Focus,
    Off,
    Wrong,
}

use State::{Edit, Focus, Hover, Off, Rest, Wrong};

const COLUMNS: [(State, &str); 6] =
    [(Rest, "Rest"), (Hover, "Hover"), (Edit, "Pressed or editing"), (Focus, "Keyboard focus"), (Off, "Can’t be used"), (Wrong, "Wrong")];

impl State {
    fn pose(self) -> Pose {
        match self {
            Hover => Pose::Hovered,
            Edit => Pose::Pressed,
            Focus => Pose::Focused,
            _ => Pose::Rest,
        }
    }

    fn off(self, reason: &'static str) -> Option<&'static str> {
        (self == Off).then_some(reason)
    }
}

struct Table<'a> {
    ui: &'a Ui,
    fonts: &'a Fonts,
    at: [f32; 2],
    y: f32,
}

impl Table<'_> {
    fn column(&self, n: usize) -> f32 {
        let step = (WIDTH - NAME_WIDTH) / COLUMNS.len() as f32;
        self.at[0] + NAME_WIDTH + (n as f32 * step * 2.0).round() * 0.5
    }

    fn rule(&self) {
        let [x, top] = self.at;
        let y = top + self.y;
        fill(&theme::paint(), [x, y - 1.0], [x + WIDTH, y], LINE);
    }

    fn row(&mut self, name: &str, sample_h: f32, draw: impl Fn(State, [f32; 2])) {
        let ui = self.ui;
        let _row = ui.push_id(name);
        let sample_y = self.at[1] + self.y + 6.0;
        {
            let _weight = ui.push_font(self.fonts.bold);
            for (n, words) in name.split('\n').enumerate() {
                let label_h = if name.contains('\n') { 16.0 } else { sample_h };
                text(ui, &theme::paint(), self.at[0], sample_y + n as f32 * 16.0, label_h, NAME_WIDTH, t::TEXT, words);
            }
        }
        for (n, (state, _)) in COLUMNS.into_iter().enumerate() {
            let _column = ui.push_id(n);
            let _pose = theme::pose(Some(state.pose()));
            let at = [self.column(n), sample_y];
            ui.set_cursor_screen_pos(at);
            draw(state, at);
        }
        self.y += sample_h + 13.0;
        self.rule();
    }
}

pub(super) fn draw(ui: &Ui, fonts: &Fonts, at: [f32; 2]) {
    let _sheet = ui.push_id("design-sheet-states");
    let _font = ui.push_font(fonts.regular);
    let _keys = passed_by(ui);
    let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
    let mut table = Table { ui, fonts, at, y: HEADER };
    for (n, (_, title)) in COLUMNS.into_iter().enumerate() {
        text(ui, &theme::paint(), table.column(n), at[1], 16.0, SAMPLE, t::DIM, title);
    }
    table.rule();

    table.row("Button", 20.0, |state, _| {
        if state != Wrong {
            Button::new("bake", "Bake this area", "Bakes the lights in the picked area").off(state.off("Pick a light first.")).show(ui);
        }
    });
    table.row("Main button", 24.0, |state, [x, y]| {
        let (word, does, tone) = match state {
            Wrong => ("Delete", "Deletes the picked thing", Tone::Danger),
            Off => ("Place", "Places the picked thing here", Tone::Plain),
            _ => ("Place", "Places the picked thing here", Tone::Primary),
        };
        // The sheet's dialog-size samples keep the regular 12 point label.
        Button::new(word, "", does).tone(tone).dialog(ui).off(state.off("Pick a thing to place.")).show(ui);
        let width = size::DIALOG_BUTTON[0];
        let w = ui.calc_text_size(word)[0];
        let ink = if state == Off { t::DISABLED } else { t::ON_SELECTED };
        text(ui, &theme::paint(), x + ((width - w) * 0.5).round(), y, 24.0, w + 1.0, ink, word);
    });
    table.row("Tool", 24.0, |state, _| {
        if state != Wrong {
            let _pose = theme::pose(Some(if state == Edit { Pose::Rest } else { state.pose() }));
            Tool::new("ground", Icon::Ground, "Ground", "Shapes the ground")
                .more()
                .on(state == Edit)
                .off(state.off("This level has no ground sheet."))
                .show(ui);
        }
    });
    table.row("On or off", 24.0, |state, [x, y]| {
        if state == Wrong {
            return;
        }
        let snap = |id| Tool::new(id, Icon::Snap, "Snap", "Keeps moves to the grid");
        snap("snap").switch(state == Focus).off(state.off("Select a tool that can snap.")).show(ui);
        if state == Rest {
            ui.set_cursor_screen_pos([x + size::TOOL, y]);
            snap("snap-on").switch(true).show(ui);
            text(ui, &theme::paint(), x + 2.0 * size::TOOL + 3.0, y, size::TOOL, SAMPLE, t::DIM, "off, on");
        }
    });
    table.row("One of a few", 20.0, |state, at| {
        if state != Wrong {
            segments(ui, at, state);
        }
    });
    table.row("Pick from a list", 20.0, |state, [x, y]| {
        let options = ["Human jeep"];
        let tip = Tip::new("Type", "How the vehicle drives");
        let _pose = theme::pose(Some(if state == Edit { Pose::Focused } else { state.pose() }));
        Combo::new("type", tip, if state == Wrong { "Not a type" } else { options[0] }, SAMPLE)
            .off(state.off("The vehicle's type is fixed here."))
            .choose(ui, &options, 0);
        if state == Wrong {
            line(&theme::paint(), [x, y], [x + SAMPLE, y + size::FIELD], t::ERROR);
        }
    });
    table.row("Words", 20.0, |state, _| {
        let words = if state == Wrong { "blue base warthog" } else { "blue_base_warthog" };
        well(ui, state, Boxed::default(), "words", words, state == Edit, |_| {});
    });
    table.row("Number", 20.0, |state, _| {
        let (digits, units, along) = match state {
            Edit => ("12*3", "units a second", Some(0.56)),
            Off => ("7.50", "units a second", None),
            Wrong => ("700", "most is 40", Some(1.0)),
            _ => ("7.50", "units a second", Some(0.56)),
        };
        well(ui, state, Boxed { along, ..Boxed::default() }, "number", digits, state == Edit, |at| {
            trailing(ui, at, size::FIELD, 5.0, units, t::DIM);
        });
    });
    table.row("Three numbers", 20.0, |state, at| {
        if state != Wrong {
            vector(ui, at, state);
        }
    });
    table.row("Tag", 20.0, |state, _| {
        let (icon, path) = if state == Wrong { (Icon::Warning, "warthog_old") } else { (Icon::Crate, "warthog") };
        well(ui, state, Boxed { icon: Some(icon), ..Boxed::default() }, "tag", path, false, |[x, y]| {
            for (n, icon) in [Icon::Open, Icon::Search, Icon::Close].into_iter().enumerate() {
                let left = x + SAMPLE - 16.0 - (2 - n) as f32 * 18.0;
                icon::draw_at(ui, icon, [left, mid(y, size::FIELD, 14.0)], 14.0, 1.0);
            }
        });
    });
    table.row("Name in the game", 20.0, |state, _| {
        let words = match state {
            Edit => "wart",
            Wrong => "warthog d",
            _ => "warthog_d",
        };
        well(ui, state, Boxed::default(), "game-name", words, false, |[x, y]| match state {
            Edit => trailing(ui, [x, y], size::FIELD, 4.0, "New name", t::OK),
            Rest | Hover | Focus => {
                trailing(ui, [x, y], size::FIELD, 22.0, "9", t::DIM);
                icon::draw_at(ui, Icon::Search, [x + SAMPLE - 18.0, mid(y, size::FIELD, 14.0)], 14.0, 1.0);
            }
            _ => {}
        });
    });
    table.row("Colour", 20.0, |state, _| {
        if state != Wrong {
            let words = if state == Edit { "#FFD9A0" } else { "Warm" };
            let tip = Tip::new("Colour", "The display colour");
            well(ui, state, Boxed { tip, ..Boxed::default() }, "colour", "", false, |[x, y]| {
                let dl = theme::paint();
                let (a, b) = ([x + 5.0, y + 4.0], [x + 33.0, y + 16.0]);
                fill(&dl, a, b, theme::faded(rgba(0xffd9a0), if state == Off { 0.4 } else { 1.0 }));
                if state == Rest {
                    line(&dl, a, b, [0.0, 0.0, 0.0, 0.4]);
                }
                let ink = if state == Off { t::DISABLED } else { t::TEXT };
                text(ui, &dl, x + 37.0, y, size::FIELD, SAMPLE - 41.0, ink, words);
            });
        }
    });
    table.row("Tick", 16.0, |state, at| tick(ui, at, state));
    table.row("Search", 24.0, |state, _| search(ui, state));
    table.row("Row", 20.0, |state, at| tree_row(ui, at, state, false));
    table.row("Selected, other\npane", 32.0, |state, [x, y]| {
        if matches!(state, Rest | Hover) {
            tree_row(ui, [x, y + 6.0], state, true);
        }
    });
    table.row("Section", 24.0, |state, _| {
        if state != Wrong {
            let _pose = theme::pose(Some(if state == Edit { Pose::Rest } else { state.pose() }));
            still(ui, "section", [SAMPLE, size::BAND], || {
                let _off = theme::off(ui, state.off("There are no seats."));
                form::band_with(ui, "seats", "Seats", if state == Off { "none" } else { "3" }, &mut !matches!(state, Edit | Off), 0.0, || {});
            });
        }
    });
    table.row("Document tab", 22.0, |state, at| document(ui, at, state));
    table.row("Menu item", 26.0, |state, at| menu_item(ui, at, state));
    table.row("Link", 16.0, |state, [x, y]| {
        if state == Wrong {
            return;
        }
        let words = "Show all 123";
        let _pose = theme::pose(Some(if state == Focus { Pose::Rest } else { state.pose() }));
        ui.set_cursor_screen_pos([x, y - 2.0]);
        Button::new("all", words, "Shows all 123 matches").tone(Tone::Link).off(state.off("There are no matches to show.")).show(ui);
        if state == Focus {
            let w = ui.calc_text_size(words)[0];
            line(&theme::paint(), [x - 3.0, y - 1.0], [x + w + 3.0, y + 17.0], t::LINK);
        }
    });
    table.row("Scroll bar", 48.0, |state, at| scrollbar(state, at));

    debug_assert_eq!(table.y, HEIGHT);
    // Register the full table as content even when its last cells are empty.
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    ui.set_cursor_screen_pos(at);
    ui.dummy([WIDTH, HEIGHT]);
}

fn segments(ui: &Ui, [x, y]: [f32; 2], state: State) {
    let dl = theme::paint();
    let mut left = x + 1.0;
    let selected = usize::from(state == Edit);
    let _alpha = ui.push_style_var(StyleVar::DisabledAlpha(0.45));
    let _off = theme::off(ui, state.off("Pick a ground tool first."));
    for (n, name) in ["Sheet", "Fill", "Stream"].into_iter().enumerate() {
        let w = ui.calc_text_size(name)[0] + 17.0;
        let at = [left, y + 1.0];
        let far = [left + w, y + size::FIELD - 1.0];
        ui.set_cursor_screen_pos(at);
        let tip = Tip::new(name, "Takes this water shape");
        let _pose = theme::pose(Some(if state == Hover && n == 1 { Pose::Hovered } else { Pose::Rest }));
        let part = touch(ui, name, [w, size::FIELD - 2.0], &tip);
        fill(
            &dl,
            at,
            far,
            if n == selected {
                t::PANE
            } else if part.hovered {
                t::FIELD_HOVER
            } else {
                t::FIELD
            },
        );
        text(ui, &dl, left + 8.0, y, size::FIELD, w - 8.0, if n == selected || part.hovered { t::ON_SELECTED } else { t::LABEL }, name);
        if n == selected {
            line(&dl, at, far, t::LINK);
        } else if n < 2 {
            fill(&dl, [far[0] - 1.0, at[1]], far, t::FIELD_LINE);
        }
        left = far[0];
    }
    line(&dl, [x, y], [left + 1.0, y + size::FIELD], t::FIELD_LINE);
    if state == Focus {
        line(&dl, [x - 1.0, y - 1.0], [left + 2.0, y + size::FIELD + 1.0], t::LINK);
    }
}

/// A kit field with the literal contents of a posed specimen.
fn well<'a>(ui: &Ui, state: State, mut face: Boxed<'a>, id: &str, words: &'a str, selected: bool, extra: impl FnOnce([f32; 2])) {
    let [x, y] = ui.cursor_screen_pos();
    face.width = if face.width > 0.0 { face.width } else { SAMPLE };
    if face.tip.name.is_empty() {
        face.tip = Tip::new(words, "Shows the field's value");
    }
    let h = size::FIELD;
    let _pose = theme::pose(Some(if state == Edit { Pose::Focused } else { state.pose() }));
    let _off = field::field_off(ui, state.off("This field cannot be edited here."));
    face.show(ui, |w| {
        let [left, top] = ui.cursor_screen_pos();
        let _ = touch(ui, id, [w, h], &face.tip);
        let dl = theme::paint();
        let label_x = left + 5.0;
        if selected {
            let span = ui.calc_text_size(words)[0];
            fill(&dl, [label_x, top + 2.0], [label_x + span, top + h - 2.0], rgba(0x264f78));
        }
        let ink = if state == Off { t::DISABLED } else { t::TEXT };
        text(ui, &dl, label_x, top, h, w - 6.0, ink, words);
        extra([x, y]);
    });
    if let Some(ink) = face.axis.filter(|_| matches!(state, Edit | Focus)) {
        fill(&theme::paint(), [x + 1.0, y + 1.0], [x + 2.0, y + h - 1.0], ink);
    }
    if state == Wrong {
        line(&theme::paint(), [x, y], [x + face.width, y + h], t::ERROR);
    }
}

fn trailing(ui: &Ui, [x, y]: [f32; 2], h: f32, inset: f32, words: &str, ink: [f32; 4]) {
    let w = ui.calc_text_size(words)[0];
    text(ui, &theme::paint(), x + SAMPLE - w - inset, y, h, w + 1.0, ink, words);
}

fn vector(ui: &Ui, [x, y]: [f32; 2], state: State) {
    const GAP: f32 = 4.0;
    const W: f32 = (SAMPLE - 2.0 * GAP) / 3.0;
    let axes = [("x", "36.21", t::ERROR), ("y", if state == Edit { "-90.10" } else { "-91.84" }, t::OK), ("z", "-2.13", t::INFO)];
    for (n, (id, value, ink)) in axes.into_iter().enumerate() {
        let cell = match (state, n) {
            (Hover, 0) | (Focus, 0) | (Edit, 1) | (Off, _) => state,
            _ => Rest,
        };
        ui.set_cursor_screen_pos([x + n as f32 * (W + GAP), y]);
        well(ui, cell, Boxed { width: W, axis: (state != Off).then_some(ink), ..Boxed::default() }, id, value, false, |_| {});
    }
}

fn tick(ui: &Ui, [x, y]: [f32; 2], state: State) {
    let (mark, words) = match state {
        Wrong => (Tick::Mixed, "Some of the 3 picked"),
        Edit | Off => (Tick::Off, "Third person camera"),
        _ => (Tick::On, "Third person camera"),
    };
    let w = size::CHECK + 8.0 + ui.calc_text_size(words)[0];
    let dl = theme::paint();
    {
        let _off = theme::off(ui, state.off("The camera is fixed here."));
        touch(ui, "camera", [w, 16.0], &Tip::new(words, "Shows the player from behind"));
    }
    field::tick_face(&dl, [x, y + 1.0], mark, matches!(state, Hover | Edit), state == Off);
    text(ui, &dl, x + 22.0, y, 16.0, w - 21.0, if state == Off { t::DISABLED } else { t::TEXT }, words);
    if state == Focus {
        line(&dl, [x - 5.0, y - 3.0], [x + w + 5.0, y + 19.0], t::LINK);
    }
}

fn search(ui: &Ui, state: State) {
    if state == Off {
        return;
    }
    let (typed, count) = match state {
        Edit => ("wart", "12"),
        Wrong => ("wrthog", "none"),
        _ => ("", ""),
    };
    let [x, y] = ui.cursor_screen_pos();
    let _pose = theme::pose(Some(if matches!(state, Edit | Wrong) { Pose::Rest } else { state.pose() }));
    let search = Search { id: "search", tip: Tip::new("Search tags", "Narrows the tags by name"), hint: "Search tags", width: SAMPLE, count };
    search.show(ui, &mut typed.to_owned(), &mut false);
    if matches!(state, Edit | Wrong) {
        line(&theme::paint(), [x, y], [x + SAMPLE, y + size::SEARCH], t::LINK);
    }
}

fn tree_row(ui: &Ui, [x, y]: [f32; 2], state: State, idle: bool) {
    let _pose = theme::pose(Some(if matches!(state, Edit | Focus) { Pose::Rest } else { state.pose() }));
    ui.set_cursor_screen_pos([x, y]);
    let dl = theme::paint();
    fill(&dl, [x, y], [x + SAMPLE, y + size::ROW], t::PANE);
    still(ui, "tree", [SAMPLE, size::ROW], || {
        let (name, icon, arrow, note) =
            if state == Wrong { ("warthog_old", Icon::Warning, None, "missing") } else { ("warthog", Icon::Vehicle, Some(false), "2") };
        Row::new("warthog", name)
            .icon(icon)
            .tree(0, arrow)
            .note(note)
            .selected(idle || matches!(state, Edit | Focus), !idle)
            .off(state.off("The vehicle is unavailable here."))
            .show(ui);
    });
}

fn document(ui: &Ui, [x, y]: [f32; 2], state: State) {
    if state == Wrong {
        return;
    }
    let tab = DocTab {
        id: "document",
        words: "warthog.vehicle",
        icon: Some(Icon::Vehicle),
        on: matches!(state, Edit | Focus | Off),
        focused: state != Off,
        dirty: true,
        pinned: Some(false),
        closes: true,
        moves: false,
        tip: "The warthog vehicle tag",
    };
    let _pose = theme::pose(Some(if matches!(state, Edit | Focus) { Pose::Rest } else { state.pose() }));
    let width = DocTab { on: true, ..tab }.width(ui);
    tab.show(ui, width);
    if state == Rest {
        for (n, icon) in [Icon::Pin, Icon::Close].into_iter().rev().enumerate() {
            icon::draw_at(ui, icon, [x + width - 17.0 - n as f32 * 16.0, mid(y, size::TAB, 14.0)], 14.0, 1.0);
        }
    }
    if state == Focus {
        line(&theme::paint(), [x - 1.0, y - 1.0], [x + width + 1.0, y + size::TAB + 1.0], t::LINK);
    }
}

fn menu_item(ui: &Ui, [x, y]: [f32; 2], state: State) {
    if state == Wrong {
        return;
    }
    let dl = theme::paint();
    let b = [x + SAMPLE, y + size::MENU_ROW + 2.0];
    fill(&dl, [x, y], b, t::POPUP);
    line(&dl, [x, y], b, t::LINE);
    ui.set_cursor_screen_pos([x + 1.0, y + 1.0]);
    let _pose = theme::pose(Some(if state == Focus { Pose::Hovered } else { state.pose() }));
    still(ui, "popup", [SAMPLE - 2.0, size::MENU_ROW], || {
        MenuRow::new("drop", "Drop to ground").icon(Icon::Drop).key(Bound::Own("End")).off(state.off("Pick a thing to drop.")).show(ui);
    });
}

fn scrollbar(state: State, [x, y]: [f32; 2]) {
    let (offset, ink) = match state {
        Rest => (4.0, rgba(0x686868)),
        Hover => (4.0, rgba(0x9e9e9e)),
        Edit => (14.0, rgba(0xefebef)),
        _ => return,
    };
    let dl = theme::paint();
    fill(&dl, [x, y], [x + 12.0, y + 48.0], t::FIELD);
    fill(&dl, [x + 2.0, y + offset], [x + 10.0, y + offset + 20.0], ink);
}
