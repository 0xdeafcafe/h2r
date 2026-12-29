//! The kit's own page (Tools > Component kit): every part in every state,
//! beside one that can be tried. A part is added to the kit with its row
//! here.

use std::cell::RefCell;

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, TableFlags, TableOptions, TableSizingPolicy, Ui};

use super::art::Art;
use super::bar::{self, Status};
use super::button::{self, Button, Tone, Tool, ToolHit};
use super::card::{Card, SMALL};
use super::drag::{self, Cargo, Carried};
use super::feedback::{self, Level};
use super::field::{self, Change, Combo, Limit, Number, Shown, Slider, TagField, TextField, Vector};
use super::device::Model;
use super::find::{self, CommandPane, Found, Kind};
use super::findings::{self, Finding};
use super::flags::{self, Flag};
use super::form::{self, Property};
use super::icon::{self, Icon};
use super::lines;
use super::list::{BlockList, Entry, Picked};
use super::menu::{self, MenuRow};
use super::pane::{self, Splitter, Title};

use super::row::{self, Column, Row};
use super::string_id::{self, Known, StringField, StringHit};
use super::tabs::{self, DocTab};
use super::tile::{Layer, Plate, Small, Strip, Tile};
use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{busy, end_at, fill, line, passed_by, scroll, text};
use super::words::{Words, paragraph};
use crate::app::shortcuts::Command;
use crate::{theme::{self, Fonts}, ui::kit::touch::Pose};
use crate::ui::kit::popup_anchor;

mod boards;
#[cfg(feature = "native")]
pub(crate) mod catalogue;
mod bytes;
pub(super) mod cells;
mod choices;
mod colours;
mod dialog;
mod form_layout;
mod live;
#[cfg(all(feature = "native", debug_assertions))]
mod live_values;
mod past;
mod pane_cards;
mod speech;
mod start;
mod thumbnail;
mod visual;
mod rich_menu;
mod steer;

#[cfg(test)]
pub(crate) mod sheet;
#[cfg(test)]
mod sheet_boards;
#[cfg(test)]
mod sheet_panes;
#[cfg(test)]
mod sheet_states;

/// The page's parts, in the order of its tabs.
pub(crate) const PARTS: [&str; 14] = [
    "Look", "Buttons", "Fields", "Tag form", "Rows and tabs", "Panes and bars", "Menus and messages", "Graph and timeline", "Command pane",
    "Home and splash", "Colour", "Steer in 3D", "Conversation", "History",
];

/// A state a specimen is held in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Not held: it can be tried.
    Live,
    Hovered,
    Pressed,
    Focused,
    Selected,
    Changed,
    Off,
    Busy,
}

impl State {
    const ALL: [State; 8] =
        [State::Live, State::Hovered, State::Pressed, State::Focused, State::Selected, State::Changed, State::Off, State::Busy];

    fn title(self) -> &'static str {
        match self {
            State::Live => "Rest (try it)",
            State::Hovered => "Hovered",
            State::Pressed => "Pressed",
            State::Focused => "Focused",
            State::Selected => "Selected",
            State::Changed => "Changed",
            State::Off => "Disabled",
            State::Busy => "Busy",
        }
    }

    fn pose(self) -> Option<Pose> {
        match self {
            State::Live => None,
            State::Hovered => Some(Pose::Hovered),
            State::Pressed => Some(Pose::Pressed),
            State::Focused => Some(Pose::Focused),
            _ => Some(Pose::Rest),
        }
    }

    fn on(self) -> bool {
        self == State::Selected
    }

    fn change(self) -> Change {
        if self == State::Changed { Change::Everywhere } else { Change::None }
    }

    fn off(self) -> Option<&'static str> {
        (self == State::Off).then_some("There is nothing to do it to")
    }
}

/// What the parts that can be tried hold.
struct Sample {
    part: usize,
    #[cfg(all(feature = "native", debug_assertions))]
    look_part: usize,
    #[cfg(all(feature = "native", debug_assertions))]
    live_values: live_values::Editor,
    ticked: bool,
    switched: bool,
    choice: usize,
    text: String,
    area: String,
    dialogs: dialog::Samples,
    form_entry: String,
    form_whole: i64,
    thumb_picked: bool,
    section_card_open: bool,
    section_card_exposure: f32,
    visual: visual::Visual,
    search: String,
    number: f32,
    angle: f32,
    preview_light: usize,
    brightness: f32,
    vector: [f32; 3],
    colour: [f32; 3],
    colours: colours::Colours,
    slider: f32,
    flags: u32,
    string: String,
    typing: string_id::Typing,
    folds: [bool; 7],
    seats: Picked,
    sounds: Picked,
    turret: usize,
    seat: usize,
    wheels: bool,
    lit: usize,
    tab: usize,
    split: f32,
    boards: boards::Boards,
    steer: steer::Steer,
    speech: speech::Speech,
    past: past::Past,
    cells: cells::Table,
    lines: lines::Pick,
    bytes: bytes::Bytes,
    game: live::Game,
    command: CommandPane,
    said: String,
}

impl Default for Sample {
    fn default() -> Self {
        Self {
            part: 0,
            #[cfg(all(feature = "native", debug_assertions))]
            look_part: 0,
            #[cfg(all(feature = "native", debug_assertions))]
            live_values: Default::default(),
            ticked: true,
            switched: true,
            choice: 0,
            text: "warthog_d".into(),
            area: "A line of text.\nA second line.".into(),
            dialogs: Default::default(),
            form_entry: "pelican".into(),
            form_whole: 4,
            thumb_picked: false,
            section_card_open: true,
            section_card_exposure: 0.5,
            visual: visual::Visual::default(),
            search: String::new(),
            number: 2.4,
            angle: 90.0,
            preview_light: 0,
            brightness: 100.0,
            vector: [0.0, -1.8, 0.9],
            colour: [0.0, 0.48, 0.8],
            colours: colours::Colours::default(),
            slider: 0.6,
            flags: 0b10_0101,
            string: "driver".into(),
            typing: Default::default(),
            folds: [true; 7],
            seats: Picked::one(0),
            sounds: Picked::one(0),
            turret: 0,
            seat: 0,
            wheels: true,
            lit: 0,
            tab: 1,
            split: 200.0,
            boards: boards::Boards::default(),
            steer: steer::Steer::default(),
            speech: speech::Speech::default(),
            past: past::Past::default(),
            cells: cells::Table::default(),
            lines: lines::Pick::default(),
            bytes: bytes::Bytes::default(),
            game: live::Game::default(),
            command: CommandPane { typed: "wart".into(), shown_only: true, ..CommandPane::default() },
            said: String::new(),
        }
    }
}

thread_local! {
    static SAMPLE: RefCell<Sample> = RefCell::default();
}

/// A window that holds the whole of the page's longest part: what is past a
/// window's foot is not drawn, and a test finds nothing there.
#[cfg(test)]
pub(crate) const WHOLE: [f32; 2] = [1500.0, 3600.0];

/// Bring part `n` of the page to the front.
#[cfg(test)]
pub(crate) fn show_part(n: usize) {
    SAMPLE.with(|s| s.borrow_mut().part = n);
}

/// What the page's grid holds, read or set.
#[cfg(test)]
pub(super) fn sample_cells<T>(on: impl FnOnce(&mut cells::Table) -> T) -> T {
    SAMPLE.with(|s| on(&mut s.borrow_mut().cells))
}

/// What the page's bytes hold.
#[cfg(test)]
pub(super) fn sample_bytes<T>(on: impl FnOnce(&bytes::Bytes) -> T) -> T {
    SAMPLE.with(|s| on(&s.borrow().bytes))
}

/// The page's body.
pub(crate) fn draw(ui: &Ui, fonts: &Fonts) {
    #[cfg(test)]
    crate::ui::kit::touch::roll::page();
    SAMPLE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(n) = tabs::word_tabs(ui, "kit-parts", &PARTS, s.part) {
            s.part = n;
        }
        ui.dummy([1.0, space::edge()]);
        match s.part {
            0 => {
                #[cfg(all(feature = "native", debug_assertions))]
                {
                    if let Some(n) = tabs::word_tabs(ui, "kit-look", &["Swatches", "Live values"], s.look_part) {
                        s.look_part = n;
                    }
                    if s.look_part == 1 {
                        s.live_values.draw(ui);
                        return;
                    }
                }
                look(ui, fonts);
            }
            1 => buttons(ui, &mut s),
            2 => {
                fields(ui, &mut s);
                visual::draw(ui, &mut s.visual);
            }
            3 => {
                tag_form(ui, &mut s);
                let Sample { form_entry, form_whole, .. } = &mut *s;
                form_layout::draw(ui, form_entry, form_whole);
            }
            4 => rows(ui, fonts, &mut s),
            5 => panes(ui, &mut s),
            6 => {
                floats(ui);
                rich_menu::draw(ui);
                dialog::draw(ui, &mut s.dialogs);
            }
            7 => boards::draw(ui, &mut s.boards),
            8 => command(ui, &mut s),
            9 => start::draw(ui, fonts),
            10 => colours::draw(ui, &mut s.colours),
            11 => steer::draw(ui, &mut s.steer),
            12 => speech::draw(ui, &mut s.speech),
            _ => past::draw(ui, &mut s.past),
        }
    });
}

/// How wide a state's column is, and the names' column.
const COLUMN: f32 = 148.0;
const NAMES: f32 = 116.0;

/// A table of parts, one a row, in each of the states.
fn states(ui: &Ui, id: &str, rows: impl FnOnce(&dyn Fn(&str, &mut dyn FnMut(State)))) {
    let flags = TableOptions::from(TableFlags::NO_SAVED_SETTINGS).sizing_policy(TableSizingPolicy::FixedFit);
    let Some(_table) = ui.begin_table_with_flags(id, State::ALL.len() + 1, flags) else { return };
    ui.table_setup_column("part", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(NAMES)));
    for state in State::ALL {
        ui.table_setup_column(state.title(), TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(COLUMN)));
    }
    ui.table_next_column();
    for state in State::ALL {
        ui.table_next_column();
        crate::ui::kit::words::coloured(ui, t::DIM, state.title());
    }
    rows(&|name, draw| {
        ui.table_next_column();
        crate::ui::kit::words::coloured(ui, t::LABEL, name);
        for (n, state) in State::ALL.into_iter().enumerate() {
            ui.table_next_column();
            let _id = ui.push_id(&format!("{name}-{n}"));
            // Only the first can be tried: the rest are not on Tab's way.
            let held = state != State::Live;
            let _still = held.then(|| passed_by(ui));
            let _pose = crate::ui::kit::touch::pose(state.pose());
            let _busy = busy(ui, (state == State::Busy).then_some("Reading the tag"));
            draw(state);
        }
    });
}

fn heading(ui: &Ui, words: &str) {
    ui.dummy([1.0, space::edge()]);
    let _bold = crate::ui::kit::words::push_bold(ui);
    crate::ui::kit::words::coloured(ui, t::TEXT, words);
}

/// Colours, text and icons.
fn look(ui: &Ui, fonts: &Fonts) {
    const SWATCHES: [(&str, [f32; 4]); 24] = [
        ("Window", t::WINDOW),
        ("Pane", t::PANE),
        ("Document", t::DOCUMENT),
        ("List", t::LIST),
        ("Popup", t::POPUP),
        ("Well", t::WELL),
        ("Field", t::FIELD),
        ("Field hover", t::FIELD_HOVER),
        ("Field line", t::FIELD_LINE),
        ("Button", t::BUTTON),
        ("Button hover", t::BUTTON_HOVER),
        ("Button line", t::BUTTON_LINE),
        ("Line", t::LINE),
        ("Band", t::BAND),
        ("Accent", t::ACCENT),
        ("Accent hover", t::ACCENT_HOVER),
        ("Accent press", t::ACCENT_PRESS),
        ("Link", t::LINK),
        ("Selected", t::SELECTED),
        ("Gold", t::GOLD),
        ("Good", t::OK),
        ("Warning", t::WARN),
        ("Error", t::ERROR),
        ("Info", t::INFO),
    ];
    heading(ui, "Colours");
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    for (n, (name, colour)) in SWATCHES.iter().enumerate() {
        let at = [x + (n % 8) as f32 * 150.0, y + (n / 8) as f32 * 44.0];
        fill(&dl, at, [at[0] + 142.0, at[1] + 22.0], *colour);
        line(&dl, at, [at[0] + 142.0, at[1] + 22.0], t::BUTTON_LINE);
        text(ui, &dl, at[0], at[1] + 22.0, size::row(), 142.0, t::DIM, name);
    }
    end_at(ui, [x, y + 3.0 * 44.0 + space::edge()]);
    heading(ui, "Text");
    for style in Words::ALL {
        style.show(ui, fonts, &format!("{style:?}: The warthog seats three"));
    }
    paragraph(ui, "A paragraph wraps to the width it is given, in the body style.", t::LABEL, 260.0);
    heading(ui, "Icons");
    let [x, y] = ui.cursor_screen_pos();
    for (n, icon) in Icon::ALL.iter().enumerate() {
        let at = [x + (n % 12) as f32 * 104.0, y + (n / 12) as f32 * 24.0];
        icon::draw(ui, *icon, [at[0], at[1] + 1.0]);
        text(ui, &dl, at[0] + 20.0, at[1], size::row(), 80.0, t::DIM, &format!("{icon:?}"));
        ui.set_cursor_screen_pos(at);
        ui.dummy([100.0, size::row()]);
        if ui.is_item_hovered() {
            tips::now(ui, icon.says());
        }
    }
    end_at(ui, [x, y + Icon::ALL.len().div_ceil(12) as f32 * 24.0]);
}

fn buttons(ui: &Ui, s: &mut Sample) {
    states(ui, "##kit-buttons", |row| {
        for (name, tone) in [("Button", Tone::Plain), ("Primary", Tone::Primary), ("Danger", Tone::Danger), ("Ghost", Tone::Ghost), ("Link", Tone::Link)] {
            row(name, &mut |state| {
                Button::new("press", "Build level", "Builds the level and says what is wrong with it").tone(tone).off(state.off()).show(ui);
            });
        }
        row("A page's own", &mut |state| {
            Button::new("big", "Play", "Starts the game there").icon(Icon::Play).tone(Tone::Primary).big().off(state.off()).show(ui);
        });
        row("With an icon", &mut |state| {
            Button::new("icon", "Open", "Opens a level or a tag").icon(Icon::FolderOpen).key(Bound::Shell(Command::OpenSource)).off(state.off()).show(ui);
        });
        row("Tool", &mut |state| {
            Tool::new("tool", Icon::Move, "Move", "Moves what is selected").on(state.on()).off(state.off()).show(ui);
        });
        row("Switch on a bar", &mut |state| {
            Tool::new("switch", Icon::Light, "Show lights", "Shows where the lights are").switch(true).off(state.off()).show(ui);
        });
        row("Tool with more", &mut |state| {
            let tool = Tool::new("more", Icon::Paint, "Paint", "Paints the ground. Hold for the other brushes").more().on(state.on()).off(state.off());
            let hit = tool.answer(ui);
            if state == State::Live {
                button::fly_out(ui, "paint", hit == Some(ToolHit::More), || {
                    for (n, words) in ["Paint", "Raise the ground", "Water"].iter().enumerate() {
                        MenuRow::new(&n.to_string(), words).does("Takes this brush").show(ui);
                    }
                });
            }
        });
        row("Tile of a grid", &mut |state| {
            let tip = Tip::new("Raise", "Raises the ground under the pointer");
            Tile { id: "tile", icon: Icon::Raise, tip, on: state.on(), off: state.off() }.show(ui, 64.0);
        });
        row("Split button", &mut |state| {
            let stands = match state {
                State::Busy => button::Stands::Coming,
                _ if state.on() => button::Stands::Runs,
                _ => button::Stands::Rests,
            };
            button::split(ui, "split", Icon::Play, &Tip::new("Play here", "Starts the game from where you are looking"), stands, state.off());
        });
        row("Checkbox", &mut |state| {
            let mut on = if state == State::Live { s.ticked } else { state.on() };
            button::check(ui, "check", &Tip::new("Show grid", "Draws the grid on the ground"), &mut on, state == State::Changed, state.off());
            if state == State::Live {
                s.ticked = on;
            }
        });
        row("What it has", &mut |state| {
            button::has(ui, "has", &Tip::new("Slayer", "The level has player starts"), state != State::Off, COLUMN - 8.0);
        });
        row("Radio", &mut |state| {
            let live = state == State::Live;
            if button::radio(ui, "radio", &Tip::new("Retail", "Lights the level as it shipped"), if live { s.choice == 0 } else { state.on() }, state == State::Changed, state.off()) && live {
                s.choice = 0;
            }
        });
        row("Switch", &mut |state| {
            let mut on = if state == State::Live { s.switched } else { state.on() };
            button::toggle(ui, "switch", &Tip::new("Snap", "Keeps moves to the grid"), &mut on, state == State::Changed, state.off());
            if state == State::Live {
                s.switched = on;
            }
        });
    });
}

fn strings(find: &str) -> string_id::Found {
    let all = [("driver", 41), ("driver_boost", 3), ("gunner", 38), ("passenger", 36), ("warthog_d", 12)];
    let mut found: Vec<(usize, Known)> =
        all.iter().filter_map(|(name, used)| Some((find::fits(name, find)?, Known { name: (*name).into(), used: Some(*used), ..Known::default() }))).collect();
    found.sort_by_key(|(score, _)| *score);
    let list: Vec<Known> = found.into_iter().map(|(_, k)| k).collect();
    string_id::Found { total: list.len(), exact: list.iter().any(|k| k.name == find), list, refused: None }
}

fn fields(ui: &Ui, s: &mut Sample) {
    const W: f32 = COLUMN - 8.0;
    states(ui, "##kit-fields", |row| {
        row("Text", &mut |state| {
            let mut other = "warthog_d".to_owned();
            let value = if state == State::Live { &mut s.text } else { &mut other };
            TextField::new("text", Tip::new("Label", "The seat's name"), "Unnamed", W).change(state.change()).off(state.off()).show(ui, value);
        });
        row("Multiline text", &mut |state| {
            let mut other = "A line of text.\nA second line.".to_owned();
            let value = if state == State::Live { &mut s.area } else { &mut other };
            let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
            field::area(ui, "multiline", Tip::new("Notes", "Type or copy several lines of text"), value, [W, size::field() * 3.0]);
        });
        row("Search", &mut |state| {
            let mut other = if state.on() { "hog".to_owned() } else { String::new() };
            let value = if state == State::Live { &mut s.search } else { &mut other };
            field::search(ui, "search", Tip::new("Search", "Narrows the list").key(Bound::Own("Cmd+F")), "Search", value, W);
        });
        row("Combo", &mut |state| {
            let options = ["Human jeep", "Human tank", "Ghost", "Banshee"];
            let on = if state == State::Live { s.choice } else { 0 };
            let hit = Combo::new("combo", Tip::new("Type", "How the vehicle drives"), options[on], W).change(state.change()).off(state.off()).choose(ui, &options, on);
            if let Some(n) = hit.filter(|_| state == State::Live) {
                s.choice = n;
            }
        });
        row("Number", &mut |state| {
            let mut other = 2.4;
            let value = if state == State::Live { &mut s.number } else { &mut other };
            let tip = Tip::new("Bounding radius", "How far the vehicle reaches from its middle").note("In world units");
            Number::new("number", tip, W).unit("world units").change(state.change()).off(state.off()).show(ui, value);
        });
        row("Number with ends", &mut |state| {
            let mut other = 90.0;
            let value = if state == State::Live { &mut s.angle } else { &mut other };
            let tip = Tip::new("Turn rate", "How fast it turns").note("0 to 360 degrees a second");
            Number::new("angle", tip, W).unit("\u{b0} a second").ends([0.0, 360.0]).step(1.0, 0).change(state.change()).off(state.off()).show(ui, value);
        });
        row("Slider", &mut |state| {
            let mut other = 0.6;
            let value = if state == State::Live { &mut s.slider } else { &mut other };
            let tip = Tip::new("Brush strength", "How much one stroke does");
            Slider { id: "slider", tip, width: W, ends: [0.0, 1.0], decimals: 2, unit: "", usual: 0.5, off: state.off() }.show(ui, value);
        });
        row("Colour", &mut |state| {
            let mut other = [0.0, 0.48, 0.8];
            let value = if state == State::Live { &mut s.colour } else { &mut other };
            field::colour(ui, "colour", Tip::new("Armour colour", "The first colour of the armour"), value, W, state.change(), state.off());
        });
        row("String id", &mut |state| {
            let value = if state == State::Live { s.string.clone() } else { "driver".into() };
            let tip = Tip::new("Entry marker", "Where on the model a player gets in");
            let field = StringField { id: "string", tip, value: &value, used: Some(41), stamp: 0, width: W, change: state.change(), off: state.off() };
            match field.show(ui, &mut s.typing, strings) {
                Some(StringHit::Set(new) | StringHit::New(new)) if state == State::Live => s.string = new,
                _ => {}
            }
        });
        row("Shown value", &mut |state| {
            let tip = Tip::new("Size", "A value that nothing changes: words, with no box");
            Shown { off: state.off(), ..Shown::new("shown", tip, "20 bytes", W) }.show(ui);
        });
        row("Limit", &mut |state| {
            let now = if state == State::Changed { 94 } else if state == State::Off { 100 } else { 61 };
            Limit { id: "limit", tip: Tip::new("Weapons, vehicles", "As many as the original game holds"), now, most: 100, width: W }.show(ui);
        });
        row("Value that opens", &mut |state| {
            let tip = Tip::new("Function", "A value that opens what holds it");
            Shown { change: state.change(), off: state.off(), ..Shown::opens("shown-opens", tip, "20 bytes", W) }.show(ui);
        });
        row("Tag reference", &mut |state| {
            TagField {
                id: "tag",
                tip: Tip::new("Model", "warthog, a model. Used by 3 tags").note("objects\\vehicles\\warthog\\warthog"),
                icon: Icon::Crate,
                path: if state.on() { "" } else { "objects\\vehicles\\warthog\\warthog" },
                class: "hlmt",
                missing: false,
                takes: &["hlmt"],
                width: W,
                change: state.change(),
                off: state.off(),
            }
            .show(ui);
        });
    });
    heading(ui, "Vector");
    let vector = Vector {
        id: "kit-camera",
        tip: Tip::new("Camera", "Where the camera looks from").note("World units"),
        width: size::FORM_W,
        speed: 0.01,
        decimals: 2,
        unit: "",
        steers: true,
        change: Change::None,
        off: None,
    };
    if vector.show(ui, &mut s.vector).steer {
        s.said = "The 3D view would take over".into();
    }
    if !s.said.is_empty() {
        ui.same_line();
        field::note(ui, &s.said);
    }
    heading(ui, "Path");
    const SEATS: [&str; 3] = ["0 warthog_d", "1 warthog_p", "2 warthog_g"];
    let path = [("Vehicle", t::TEXT), ("warthog", t::TEXT), ("Seats", form::top_rail(1)), (SEATS[s.seat], form::top_rail(2))];
    let hit = form::crumb_row(ui, "kit-path", &path, Some("the ones beside it"), size::FORM_W);
    if let Some(hit) = hit {
        s.said = format!("{} was {}", path[hit.step].0, if hit.menu { "asked for its menu" } else { "pressed" });
        if hit.menu && hit.step == 3 {
            popup_anchor::open_popup_from(ui, "##kit-path-list", hit.at);
        }
    }
    if let Some(_list) = menu::popup(ui, "##kit-path-list") {
        for (n, words) in SEATS.iter().enumerate() {
            if MenuRow::new(&n.to_string(), words).does("Goes to this seat").radio(n == s.seat).show(ui) {
                s.seat = n;
            }
        }
    }
}

/// A tag's form with everything a level edit can leave in it, and an
/// inspector beside it.
fn tag_form(ui: &Ui, s: &mut Sample) {
    const H: f32 = 620.0;
    const W: f32 = 760.0;
    let [x, y] = ui.cursor_screen_pos();
    form::crumbs(ui, "kit-form", "warthog", W);
    scroll(ui, "##kit-form-box", [W, H], || form::form(ui, "kit-form", || sections(ui, s)));
    ui.set_cursor_screen_pos([x + W + 20.0, y]);
    scroll(ui, "##kit-inspector", [300.0, H], || inspector(ui, s));
}

fn sections(ui: &Ui, s: &mut Sample) {
    let mut folds = s.folds;
    let [object, vehicle_open, rest @ ..] = &mut folds;
    form::section(ui, "kit-object", "Object", "", object, || {
        let tip = Tip::new("Bounding radius", "How far the vehicle reaches from its middle");
        Property { id: "radius", tip, value: "2.40", ..Property::default() }.form(ui, |w, _| {
            Number::new("radius", tip, w).unit("world units").show(ui, &mut s.number);
        });
        let tip = Tip::new("Acceleration scale", "How hard it pulls away");
        Property { id: "acceleration", tip, change: Change::Everywhere, was: "1.0", value: "1.2", ..Property::default() }.form(ui, |w, _| {
            Number::new("acceleration", tip, w).change(Change::Everywhere).show(ui, &mut 1.2);
        });
        for (id, name, icon, path, takes) in [
            ("model", "Model", Icon::Crate, "objects\\vehicles\\warthog\\warthog", "hlmt"),
            ("creation", "Creation effect", Icon::Light, "effects\\generic\\vehicle_spawn", "effe"),
        ] {
            let tip = Tip::new(name, "A tag this one uses").note(path);
            Property { id, tip, value: path, ..Property::default() }.form(ui, |w, _| {
                TagField { id, tip, icon, path, class: takes, missing: false, takes: &[takes], width: w, change: Change::None, off: None }.show(ui);
            });
        }
    });
    form::section(ui, "kit-vehicle", "Vehicle", "", vehicle_open, || vehicle(ui, s, rest));
    // The inspector beside the form folds its own.
    s.folds[..5].copy_from_slice(&folds[..5]);
}

fn vehicle(ui: &Ui, s: &mut Sample, folds: &mut [bool]) {
    let options = ["Human jeep", "Human tank", "Ghost", "Banshee"];
    let tip = Tip::new("Type", "How the vehicle drives");
    Property { id: "type", tip, value: options[s.choice], ..Property::default() }.form(ui, |w, _| {
        if let Some(n) = Combo::new("type", tip, options[s.choice], w).choose(ui, &options, s.choice) {
            s.choice = n;
        }
    });
    let flags = [
        Flag { bit: 0, name: "Speed wakes physics", does: "Driving starts the vehicle moving again after it has come to rest" },
        Flag { bit: 1, name: "Turn wakes physics", does: "Steering starts the vehicle moving again after it has come to rest" },
        Flag { bit: 2, name: "Driver power wakes physics", does: "The driver starts it moving again" },
        Flag { bit: 3, name: "Gunner power wakes physics", does: "The gunner starts it moving again" },
        Flag { bit: 4, name: "Control opposite speed sets brake", does: "Pushing back while going forward brakes" },
        Flag { bit: 5, name: "Slide wakes physics", does: "Sliding starts it moving again" },
        Flag { bit: 6, name: "", does: "" },
        Flag { bit: 7, name: "", does: "" },
    ];
    let tip = Tip::new("Flags", "What the vehicle does of its own accord");
    Property { id: "flags", tip, ..Property::default() }.form(ui, |w, _| {
        flags::flags(ui, "kit-flags", &mut s.flags, Some(0b10_0101), &flags, w, None, None);
    });
    let tip = Tip::new("Maximum forward speed", "How fast it goes");
    Property { id: "speed", tip, change: Change::Level, was: "7.0", value: "7.5", ..Property::default() }.form(ui, |w, _| {
        Number::new("speed", tip, w).unit("units a second").change(Change::Level).show(ui, &mut 7.5);
    });
    let tip = Tip::new("Turn rate", "How fast it turns, slow and fast");
    Property { id: "turn", tip, note: "low, high", value: "90, 140", ..Property::default() }.form(ui, |w, _| {
        let each = (w - 4.0) * 0.5;
        Number::new("turn-low", tip, each).unit("\u{b0} a second").ends([0.0, 360.0]).step(1.0, 0).show(ui, &mut s.angle);
        ui.same_line_with_spacing(0.0, 4.0);
        Number::new("turn-high", tip, each).unit("\u{b0} a second").ends([0.0, 360.0]).step(1.0, 0).show(ui, &mut 140.0);
    });
    let [seats_open, _, sounds_open, ..] = folds else { return };
    let on = s.seats.on;
    let mut picked = std::mem::take(&mut s.seats);
    let seats = |n: usize| Entry { name: SEATS[n].0.into(), facts: SEATS[n].1.into() };
    let off = Some("The example has a fixed set of entries");
    let list = BlockList { off, ..BlockList::new("kit-seats", "Seats", SEATS.len(), &seats) };
    list.show(ui, &mut picked, seats_open, || {
        let tip = Tip::new("Label", "The name of this seat");
        let name = SEATS[on].0;
        Property { id: "label", tip, value: name, ..Property::default() }.form(ui, |_, _| field::note(ui, name));
        let tip = Tip::new("Camera", "Where the camera looks from");
        let camera = Vector { id: "seat-camera", tip, width: 0.0, speed: 0.01, decimals: 2, unit: "", steers: true, change: Change::None, off: None };
        Property { id: "camera", tip, note: "x, y, z", value: "0.0, -1.8, 0.9", ..Property::default() }.form(ui, |w, name| {
            let camera = Vector { width: w, ..camera };
            camera.show(ui, &mut s.vector);
            camera.drag_all(ui, name, &mut s.vector);
        });
        let tip = Tip::new("Entry marker", "Where on the model a player gets in");
        let mut hit = None;
        Property { id: "marker", tip, value: "driver", ..Property::default() }.form(ui, |w, _| {
            let field = StringField { id: "marker", tip, value: &s.string, used: Some(41), stamp: 0, width: w, change: Change::None, off: None };
            hit = field.show(ui, &mut s.typing, strings);
        });
        if let Some(StringHit::Set(new) | StringHit::New(new)) = hit {
            s.string = new;
        }
    });
    s.seats = picked;
    let sounds = |n: usize| Entry {
        name: format!("{}_{n}", ["engine_idle", "engine_low", "engine_high", "tyre_dirt", "tyre_grass", "horn"][n % 6]),
        facts: ["Looping", "Once"][usize::from(n % 6 == 5)].into(),
    };
    let list = BlockList { off, ..BlockList::new("kit-sounds", "Sounds", 5000, &sounds) };
    let sound = sounds(s.sounds.on);
    list.show(ui, &mut s.sounds, sounds_open, || {
        let tip = Tip::new("Name", "The sound that plays");
        Property { id: "sound-name", tip, value: &sound.name, ..Property::default() }.form(ui, |_, _| field::note(ui, &sound.name));
    });
}

/// A seat and the role of its occupant.
const SEATS: [(&str, &str); 3] = [("warthog_d", "Driver"), ("warthog_g", "Gunner"), ("warthog_p", "Passenger")];

fn inspector(ui: &Ui, s: &mut Sample) {
    form::band(ui, "kit-transform", "Transform", "", &mut s.folds[5]);
    if s.folds[5] {
        let tip = Tip::new("Position", "Where it stands").note("World units");
        let at = Vector { id: "position", tip, width: 0.0, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
        Property { id: "position", tip, value: "0, -1.8, 0.9", ..Property::default() }.show(ui, |w, name| {
            let at = Vector { width: w, ..at };
            at.show(ui, &mut s.vector);
            at.drag_all(ui, name, &mut s.vector);
        });
        let tip = Tip::new("Yaw", "Which way it faces");
        Property { id: "yaw", tip, change: Change::Everywhere, was: "0", value: "90", ..Property::default() }.show(ui, |w, _| {
            Number::new("yaw", tip, w).unit("\u{b0}").ends([0.0, 360.0]).step(1.0, 0).change(Change::Everywhere).show(ui, &mut s.angle);
        });
        let tip = Tip::new("Scale", "How big it is");
        Property { id: "scale", tip, selected: true, value: "1", ..Property::default() }.show(ui, |w, _| {
            Number::new("scale", tip, w).show(ui, &mut 1.0);
        });
    }
    form::band(ui, "kit-spawn", "Spawning", "2", &mut s.folds[6]);
    if s.folds[6] {
        let tip = Tip::new("Respawn time", "How long until it comes back");
        Property { id: "respawn", tip, value: "30", off: Some("The object never respawns"), ..Property::default() }.show(ui, |w, _| {
            Number::new("respawn", tip, w).unit("seconds").step(1.0, 0).off(Some("The object never respawns")).show(ui, &mut 30.0);
        });
    }
}

const DOCS: [(&str, Icon, bool); 3] = [("coagulation", Icon::Level, true), ("warthog.vehicle", Icon::Vehicle, true), ("battle_rifle.weapon", Icon::Weapon, false)];

fn rows(ui: &Ui, fonts: &Fonts, s: &mut Sample) {
    states(ui, "##kit-rows", |row| {
        row("Thumbnail row", &mut |state| thumbnail::draw(ui, state, &mut s.thumb_picked));
        row("Tree row", &mut |state| {
            let live = state == State::Live;
            let hit = Row::new("tree", "vehicles")
                .icon(Icon::Folder)
                .note("488")
                .does("A folder of tags")
                .tree(0, Some(if live { s.folds[3] } else { false }))
                .selected(state.on(), true)
                .changed(state == State::Changed)
                .off(state.off())
                .show(ui);
            if let Some(open) = hit.fold.filter(|_| live) {
                s.folds[3] = open;
            }
        });
        row("Pane without keys", &mut |state| {
            Row::new("idle", "warthog.model").icon(Icon::Crate).tree(1, None).does("A model").selected(state.on(), false).off(state.off()).show(ui);
        });
        row("With an eye", &mut |state| {
            Row::new("eye", "Spawns").icon(Icon::Players).list().does("A layer of the level").trail(Icon::Show, "Hide", "Hides the layer in the 3D view").dim(state == State::Changed).selected(state.on(), true).off(state.off()).show(ui);
        });
        row("With a tick", &mut |state| {
            let live = state == State::Live;
            let hit = Row::new("tick", "Mountains").picture(Art::Splash.picture().map(|p| p.0)).icon(Icon::Sky).list().does("A part that comes along").tick(!live || s.ticked).selected(state.on(), true).off(state.off()).show(ui);
            s.ticked ^= live && hit.clicked;
        });
        row("Whose it is", &mut |state| {
            Row::new("of", "Error angle").of("primary").note("0.1\u{b0} to 0.65\u{b0}").list().does("Goes to the field").changed(state == State::Changed).selected(state.on(), true).off(state.off()).show(ui);
        });
        row("A change of one level", &mut |state| {
            Row::new("one-level", "Maximum forward speed").note("7.0 \u{2192} 7.5").tree(1, None).does("Goes to the field").trail_on_hover(Icon::Undo, "Put it back", "The value it is everywhere").change(Change::Level).selected(state.on(), true).off(state.off()).show(ui);
        });
        row("An eye on hover", &mut |state| {
            Row::new("eye-waits", "Crates").icon(Icon::Crate).note("61").list().does("A group of the level").trail_on_hover(Icon::Show, "Hide", "Hides them in the 3D view").selected(state.on(), true).off(state.off()).show(ui);
        });
        row("Layer", &mut |state| {
            let tip = Tip::new("Dirt", "The layer a stroke paints");
            let shown = Some(state != State::Changed);
            Layer { id: "layer", tip, note: "Painted by hand", share: "18%", picture: None, icon: Icon::Material, selected: state.on(), focused: true, shown }.show(ui);
        });
        row("Small picture", &mut |state| {
            let tip = Tip::new("Picture 3", "Works on this one").note("64 \u{d7} 64");
            Small { id: "small", tip, picture: None, size: [64, 64], on: state.on() }.show(ui, 44.0);
        });
        row("Picture strip", &mut |state| {
            let tip = Tip::new("conduit-13", "Opens the font");
            Strip { id: "strip", tip, note: "font 1", picture: None, nothing: "Being drawn", selected: [state.on(), true] }.show(ui);
        });
        row("Picture tile", &mut |state| {
            let tip = Tip::new("skulls", "Shows it at the right. A double press opens it");
            Plate { id: "plate", tip, picture: None, nothing: "Being drawn", mark: Some((Icon::Warning, "2")), selected: state.on() }.show(ui, 120.0);
        });
        row("Card row", &mut |state| {
            let tip = Tip::new("Coagulation", "Opens the level");
            Card { id: "level", tip, note: "multiplayer", picture: None, icon: Icon::Level, selected: state.on(), off: state.off() }.row(ui, COLUMN - 8.0);
        });
        row("Card", &mut |state| {
            let tip = Tip::new("warthog_gauss", "A model of 4 variants");
            Card { id: "card", tip, note: "vehicles\\warthog", picture: None, icon: Icon::Crate, selected: state.on(), off: state.off() }.show(ui);
        });
        row("Card of hardware", &mut |state| {
            let tip = Tip::new("Quest", "The game in the headset, with no Mac");
            let card = Card { id: "hardware", tip, note: "Built 2 h ago", picture: None, icon: Icon::Headset, selected: state.on(), off: state.off() };
            let model = Model::new(crate::devices::Kind::Quest, "Quest 3");
            card.drawn(ui, COLUMN - 8.0, 48.0, |at, [w, h]| model.plate(ui, fonts, [at[0] - w * 0.5, at[1] - h * 0.5], [w, h], if state.off().is_some() { 0.5 } else { 1.0 }));
        });
        row("A model with no picture", &mut |_| {
            let at = ui.cursor_screen_pos();
            Model::new(crate::devices::Kind::Xbox, "Xbox Series S").plate(ui, fonts, at, [48.0, 42.0], 1.0);
            end_at(ui, [at[0], at[1] + 42.0]);
        });
        row("Card in a set", &mut |state| {
            let tip = Tip::new("Low gravity", "Everything falls slowly");
            let card = Card { id: "member", tip, note: "Everything falls slowly", picture: None, icon: Icon::Skull, selected: state.on(), off: state.off() };
            card.member(ui, COLUMN - 8.0, state != State::Off, &Tip::new("In the set", "Puts it in the set or takes it out"));
        });
        row("Small card", &mut |state| {
            let tip = Tip::new("minor", "Puts it on the look");
            Card { id: "small", tip, note: "minor damage", picture: None, icon: Icon::Crate, selected: state.on(), off: state.off() }.small(ui, SMALL[0], "");
        });
    });
    heading(ui, "Document tabs");
    let [x, y] = ui.cursor_screen_pos();
    let mut at = x;
    for (n, (words, icon, dirty)) in DOCS.iter().enumerate() {
        let id = format!("kit-doc-{n}");
        let tab = DocTab { id: &id, words, icon: Some(*icon), ring: None, on: s.tab == n, focused: true, dirty: *dirty, pinned: Some(false), closes: true, moves: false, tip: "An open document" };
        let w = tab.width(ui);
        ui.set_cursor_screen_pos([at, y]);
        if tab.show(ui, w).is_some() {
            s.tab = n;
        }
        at += w;
    }
    end_at(ui, [x, y + size::TAB]);
    tabs::doc_line(ui, 700.0, true);
    ui.dummy([1.0, space::edge()]);
    heading(ui, "Tabs");
    tabs::switch(ui, "kit-switch", &[("Level", "The open level"), ("Tags", "Every tag"), ("Script", "Scripts"), ("Animate", "Films")], 1);
    ui.same_line_with_spacing(0.0, 40.0);
    tabs::strip_tabs(ui, "kit-strip", &[("Drive", "Drives it"), ("Look", "Turns it round"), ("Damage", "Breaks it"), ("Materials", "Its shaders")], 0);
    ui.dummy([1.0, space::edge()]);
    tabs::scope_tabs(ui, "kit-scope", &[("All tags", None), ("coagulation", None), ("Changed 2", None)], 1, Some(1), 284.0);
    ui.dummy([1.0, space::edge()]);
    tabs::foot_tabs(ui, "kit-foot", &["Library", "Level", "Package"], 0, 284.0);
    ui.dummy([1.0, space::edge()]);
    let tab = tabs::PaneTab::new;
    tabs::edge_tabs(ui, "kit-edge", &[("problems", tab("Problems").note(Some("12"))), ("output", tab("Output")), ("changes", tab("Changes")), ("review", tab("Review").note(Some("2"))), ("console", tab("Console"))], Some(2));
    ui.dummy([1.0, space::edge()]);
    tabs::side_tabs(ui, "kit-side", &[("level", tab("Level")), ("library", tab("Library")), ("package", tab("Package").note(Some("3")))], Some(1), [size::FOOT_TAB, 220.0]);
    heading(ui, "What a search found");
    scroll(ui, "##kit-found", [284.0, size::PANE_TOOLS + 5.0 * size::row()], || {
        row::found(ui, "kit-found-close", "2 fields with", "spread");
        row::group(ui, "Barrels");
        Row::new("kit-found-0", "Minimum error").of("primary").note("0\u{b0}").list().does("Goes to the field").show(ui);
        Row::new("kit-found-1", "Error angle").of("primary").note("0.1\u{b0} to 0.65\u{b0}").list().does("Goes to the field").selected(true, true).show(ui);
        row::legend(ui, Change::Everywhere, "Changed for every level");
        row::legend(ui, Change::Level, "Changed for coagulation only");
    });
    heading(ui, "Table");
    let columns = [
        Column { title: "Where", width: 260.0, right: false },
        Column { title: "What is wrong", width: 0.0, right: false },
        Column { title: "Line", width: 60.0, right: true },
    ];
    scroll(ui, "##kit-table", [700.0, size::BAND + 3.0 * row::TableRow::Standard.height() + 2.0], || {
        row::table_head(ui, "kit-table-head", &columns, Some((0, true)));
        for (n, cells) in [["spawns", "Two spawns are inside a wall", "4"], ["warthog", "It hangs over the ground", "12"], ["flag", "It has no base", "31"]].iter().enumerate() {
            row::TableRow::Standard.show(ui, &format!("kit-table-{n}"), &columns, cells, n == 1, true, None);
        }
    });
    heading(ui, "Shortcut");
    let binding = [
        Column { title: "Command", width: 180.0, right: false },
        Column { title: "Keys", width: 128.0, right: false },
        Column { title: "What it does", width: 0.0, right: false },
    ];
    let chord = Bound::Own("Cmd+K").chord();
    scroll(ui, "##kit-binding", [700.0, size::BAND + size::TABLE_ROW], || {
        row::table_head(ui, "kit-binding-head", &binding, None);
        row::TableRow::Binding.show(ui, "kit-binding-find", &binding, &["Search", &chord, "Finds a command"], false, false, None);
    });
    heading(ui, "What is wrong");
    findings::levels(ui, "kit-levels", &[(Level::Error, 1, true), (Level::Warning, 2, true), (Level::Info, 14, false)]);
    scroll(ui, "##kit-findings", [700.0, size::BAND + 3.0 * size::row() + 2.0], || {
        findings::head(ui, "kit-findings-head", None);
        Finding::new("kit-finding-0", Level::Error, "Player start 14 is inside a wall", "coagulation, red_base").fix("Move it out", "Moves it to the nearest clear ground").selected(true, true).show(ui);
        Finding::new("kit-finding-1", Level::Warning, "warthog is changed and not in a package", "2 places").fold(true).show(ui);
        Finding::new("kit-finding-2", Level::Warning, "warthog is changed and not in a package", "warthog.vehicle").fix("Add to Canyon night", "Puts the change in the package").inside(true).show(ui);
    });
    heading(ui, "A log");
    let log = [("0:00", "opened /Volumes/Games/mappack.iso (9 maps)", t::TEXT), ("0:04", "no shader for objects/decal_4", t::WARN), ("0:09", "the build failed: 1 error", t::ERROR)];
    lines::list(ui, "##kit-log", [700.0, 3.0 * lines::LINE], log.len(), false, None, |n| {
        let (time, words, ink) = log[n];
        lines::line(ui, "kit-line", n, &mut s.lines, time, words, ink, false);
    });
    heading(ui, "What the running game has");
    s.game.draw(ui);
    ui.dummy([1.0, space::edge()]);
    choices::draw(ui);
    ui.dummy([1.0, space::edge()]);
    cells::draw(ui, &mut s.cells);
    ui.dummy([1.0, space::edge()]);
    bytes::draw(ui, &mut s.bytes);
}

fn panes(ui: &Ui, s: &mut Sample) {
    let [x, y] = ui.cursor_screen_pos();
    heading(ui, "Toolbar");
    let from = ui.cursor_screen_pos();
    bar::ground(ui, 900.0, size::toolbar());
    bar::grip(ui);
    for (icon, name, does, key) in [
        (Icon::Undo, "Undo", "Takes back the last change", Bound::Shell(Command::Undo)),
        (Icon::Redo, "Redo", "Makes the change again", Bound::Shell(Command::Redo)),
        (Icon::Save, "Save", "Saves the document in front", Bound::Shell(Command::Save)),
    ] {
        Tool::new(name, icon, name, does).key(key).show(ui);
        bar::next(ui);
    }
    bar::gap(ui);
    button::split(ui, "kit-play", Icon::Play, &Tip::new("Play here", "Starts the game from where you are looking"), button::Stands::Rests, None);
    bar::next(ui);
    // Retail and Evolve are the two ways Studio lights a level.
    let lights = ["Retail", "Evolve"];
    let on = s.choice.min(1);
    if let Some(n) = Combo::new("kit-light", Tip::new("Lighting", "Lights the level as it shipped, or with Evolve"), lights[on], 110.0).bar().icon(Icon::Light).choose(ui, &lights, on) {
        s.choice = n;
    }
    end_at(ui, [from[0], from[1] + size::toolbar() + space::edge()]);
    heading(ui, "Options of the tool in hand");
    let from = ui.cursor_screen_pos();
    // Too narrow for the last of them: the arrow has it.
    bar::ground(ui, 200.0, size::toolbar());
    bar::tools(ui, "kit-more", 200.0, size::TOOL, |end, _| match end {
        bar::End::Left => {
            bar::word(ui, "Axes");
            Combo::new("kit-axes", Tip::new("Axes", "The arrows follow the world, or the thing"), "World", 68.0).bar().choose(ui, &["World", "Its own"], 0);
            bar::gap(ui);
            Combo::new("kit-grid", Tip::new("Grid", "How far one step of a move is"), "0.1", 64.0).bar().choose(ui, &["0.1", "0.5"], 0);
        }
        bar::End::Right => {
            Tool::new("kit-lights", Icon::Light, "Lighting", "The game's light, or none").switch(true).show(ui);
        }
    });
    end_at(ui, [from[0], from[1] + size::toolbar() + space::edge()]);
    heading(ui, "What a bar says and nothing changes");
    let from = ui.cursor_screen_pos();
    bar::ground(ui, 200.0, size::toolbar());
    bar::word(ui, "Holding");
    bar::stated(ui, "kit-holding", &Tip::new("Holding", "The weapon in his hand"), "Nothing");
    end_at(ui, [from[0], from[1] + size::toolbar() + space::edge()]);
    heading(ui, "Panes and the splitter between them");
    let [px, py] = ui.cursor_screen_pos();
    for (n, focused) in [true, false].into_iter().enumerate() {
        let left = if n == 0 { px } else { px + s.split + size::PANE_GAP };
        let w = if n == 0 { s.split } else { 520.0 - s.split };
        ui.set_cursor_screen_pos([left, py]);
        let (id, words) = if focused { ("kit-pane-a", "Level Explorer") } else { ("kit-pane-b", "Properties") };
        Title { id, words, focused, pin: pane::Pin::Hide, menu: true, closes: true, moves: true, fills: true, key: Bound::Own(if focused { "Alt+1" } else { "Alt+2" }) }.show(ui, w);
        pane::ground(ui, [w, 100.0], false);
        pane::dock_guide(ui, [left, py + size::PANE_TITLE], [left + w, py + size::PANE_TITLE + 100.0], "dock", |_| true);
    }
    ui.set_cursor_screen_pos([px + s.split, py]);
    Splitter { id: "kit-splitter", upright: true, length: 100.0 + size::PANE_TITLE, after: false, usual: &[200.0, 260.0], ends: [120.0, 400.0] }.show(ui, &mut s.split);
    end_at(ui, [px, py + 100.0 + size::PANE_TITLE + space::edge()]);
    pane_cards::draw(ui, &mut s.section_card_open, &mut s.section_card_exposure);
    heading(ui, "Preview settings");
    preview_settings(ui, &mut s.preview_light, &mut s.brightness);
    heading(ui, "Over the 3D view");
    let [gx, gy] = ui.cursor_screen_pos();
    fill(&theme::paint(), [gx, gy], [gx + 700.0, gy + 120.0], t::SAMPLE_VIEW);
    // Parts that take each other's place are one choice; one that comes and
    // goes has a tick.
    ui.set_cursor_screen_pos([gx + 10.0, gy + 10.0]);
    bar::plate(ui, [270.0, 34.0]);
    let turrets = ["Chaingun", "Gauss", "Rockets", "None"];
    text(ui, &theme::paint(), gx + 20.0, gy + 10.0, 34.0, 50.0, t::LABEL, "Turret");
    ui.set_cursor_screen_pos([gx + 66.0, gy + 18.0]);
    if let Some(n) = Combo::new("kit-turret", Tip::new("Turret", "Which turret the vehicle carries"), turrets[s.turret], 100.0).choose(ui, &turrets, s.turret) {
        s.turret = n;
    }
    ui.set_cursor_screen_pos([gx + 186.0, gy + 18.0]);
    button::check(ui, "kit-wheels", &Tip::new("Wheels", "Puts the wheels on"), &mut s.wheels, false, None);
    ui.set_cursor_screen_pos([gx + 572.0, gy + 10.0]);
    bar::plate(ui, [118.0, size::TOOL]);
    if let Some(n) = tabs::strip_tabs(ui, "kit-lit", &[("Lit", "Lights it as the game does"), ("No light", "Shows its textures as they are")], s.lit) {
        s.lit = n;
    }
    bar::facts(ui, [gx + 400.0, gy + 108.0], 280.0, "warthog", "4.6 × 2.9 × 2.4 units");
    end_at(ui, [gx, gy + 120.0 + space::edge()]);
    heading(ui, "Status bar");
    for (mode, hint) in [(bar::Mode::Playing, "Playing coagulation. Slayer, 4 bots"), (bar::Mode::Nothing, "Nothing open")] {
        let [left, top] = ui.cursor_screen_pos();
        bar::status_with_seat(ui, mode, 900.0, hint, &[Status { id: "kit-game", words: "60 fps", ..Status::default() }]);
        let (id, icon) = if mode == bar::Mode::Playing { ("kit-seat-out", Icon::SparkOut) } else { ("kit-seat-in", Icon::SparkIn) };
        ui.set_cursor_screen_pos([left + 900.0 - bar::SEAT, top]);
        bar::seat(ui, mode, id, icon, &Tip::new("Guilty Spark", "His place in the bar, which he comes out of and goes back to"));
        end_at(ui, [left, top + size::STATUS]);
        ui.dummy([1.0, space::icon()]);
    }
    bar::status(
        ui,
        bar::Mode::Ready,
        900.0,
        "Click to select, drag to move",
        &[
            Status { id: "kit-at", words: "12.4, -3.1, 0.8", ..Status::default() },
            Status { id: "kit-fps", words: "60 fps", ..Status::default() },
            Status { id: "kit-work", words: "Baking light, 42%", does: "Shows the job", acts: true, work: Some(Some(0.42)), ..Status::default() },
            Status { id: "kit-wrong", words: "warthog did not save", does: "Shows it in the Console", acts: true, icon: Some(Icon::Error), ..Status::default() },
            Status { id: "kit-live", words: "LIVE", does: "The game follows your edits", acts: true, ..Status::default() },
        ],
    );
    ui.set_cursor_screen_pos([x + 940.0, y]);
    ui.group(|| {
        heading(ui, "Tool strip");
        for (n, (icon, name)) in [(Icon::Select, "Select"), (Icon::Move, "Move"), (Icon::Rotate, "Rotate"), (Icon::Scale, "Scale"), (Icon::Add, "Add"), (Icon::Path, "Path"), (Icon::Ground, "Ground")].into_iter().enumerate() {
            Tool::new(&format!("kit-strip-{n}"), icon, name, "Takes the tool in hand").on(n == 1).more().show(ui);
        }
    });
}

/// One narrow preview pane's settings, also shown on the component sheet.
fn preview_settings(ui: &Ui, light: &mut usize, brightness: &mut f32) {
    let names = ["Lit from", "Brightness"];
    let size = [240.0, form::Settings::height(names.len())];
    pane::ground(ui, size, false);
    let pad = theme::Around::default().pair(dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding, [0.0; 2]);
    super::touch::still(ui, "kit-preview-settings", size, || {
        drop(pad);
        let rows = form::Settings::new(ui, &names);
        rows.show(ui, "Lit from", |width| {
            let lights = ["Studio", "Daylight"];
            let tip = Tip::new("Lit from", "Chooses the light for the picture");
            if let Some(n) = Combo::new("kit-preview-light", tip, lights[*light], width).choose(ui, &lights, *light) {
                *light = n;
            }
        });
        rows.show(ui, "Brightness", |width| {
            let tip = Tip::new("Brightness", "Sets how much light reaches the object");
            Number::new("kit-preview-brightness", tip, width).step(1.0, 0).unit("%").ends([25.0, 400.0]).show(ui, brightness);
        });
    });
}

fn found() -> Vec<Found> {
    let f = |kind, icon, words: &str, note: &str| Found::new(kind, icon, words, note);
    let tag = |icon, words, note| Found {
        beside: true,
        tree: "the Library",
        inside: true,
        copies: true,
        ..f(Kind::Tag, icon, words, note)
    };
    vec![
        tag(Icon::Vehicle, "warthog", "vehicle, Coagulation"),
        tag(Icon::Crate, "warthog", "model, Coagulation"),
        tag(Icon::Sound, "warthog_engine", "looping sound, Coagulation"),
        tag(Icon::Crate, "warthog", "render model, Coagulation"),
        f(Kind::Placed, Icon::Vehicle, "Warthog, Blue base", "object, Coagulation"),
        f(Kind::Placed, Icon::Vehicle, "Warthog, Red base", "object, Coagulation"),
        f(Kind::Field, Icon::Label, "Label", "field, Seats · warthog_d"),
        f(Kind::Field, Icon::Settings, "Maximum forward speed", "field · 7.5"),
        Found { keys: "Shift+Cmd+D".into(), ..f(Kind::Command, Icon::Play, "Drive the Warthog", "command") },
        Found { off: Some("No level is open".into()), ..f(Kind::Command, Icon::Add, "Place a Warthog", "command") },
        f(Kind::Setting, Icon::Settings, "Interface size", "setting, View"),
        f(Kind::Recent, Icon::Level, "Coagulation", "recent tab"),
        f(Kind::Recent, Icon::Script, "Oddball", "recent tab"),
    ]
}

/// A menu and a drop-down with its list open, as `theme` has them.
fn menu_and_list(ui: &Ui, theme: theme::Theme) {
    let _theme = theme::photograph(theme);
    let _still = passed_by(ui);
    let name = theme.key();
    let row = |pose, row: MenuRow<'_>| {
        let _pose = crate::ui::kit::touch::pose(Some(pose));
        row.show(ui);
    };
    menu::popup_face(ui, || {
        row(Pose::Rest, MenuRow::new(&format!("{name}-undo"), "Undo").icon(Icon::Undo).key(Bound::Own("Cmd+Z")));
        row(Pose::Hovered, MenuRow::new(&format!("{name}-copy"), "Copy").icon(Icon::Copy).key(Bound::Own("Cmd+C")));
        row(Pose::Rest, MenuRow::new(&format!("{name}-paste"), "Paste").icon(Icon::Paste).off(Some("Nothing is copied")));
        menu::rule(ui);
        row(Pose::Rest, MenuRow::new(&format!("{name}-more"), "Add").more());
    });
    ui.dummy([1.0, space::edge()]);
    {
        let _pose = crate::ui::kit::touch::pose(Some(Pose::Rest));
        Combo::new(&format!("{name}-game"), Tip::new("Game type", "Chooses what is played"), "Oddball", 152.0).choose(ui, &["Oddball"], 0);
    }
    menu::list_face(ui, || {
        for (at, words) in ["Slayer", "Oddball", "Territories"].into_iter().enumerate() {
            let pose = if at == 2 { Pose::Hovered } else { Pose::Rest };
            row(pose, MenuRow::new(&format!("{name}-{at}"), words).radio(at == 1));
        }
    });
}

fn floats(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    heading(ui, "Menu");
    menu::bar(ui, "kit-menu", &["&File", "&Edit", "&View"], None, |ui, n| {
        for (id, words, does) in [("a", "&New", "Makes a new one"), ("b", "&Open", "Opens one"), ("c", "&Save", "Saves it")] {
            MenuRow::new(&format!("{n}-{id}"), words).does(does).show(ui);
        }
        menu::rule(ui);
        menu::sub(ui, &format!("{n}-recent"), "Recent", "What was open last", None, || {
            for name in ["coagulation", "warthog.vehicle"] {
                MenuRow::new(name, name).does("Opens it again").show(ui);
            }
        });
    });
    ui.dummy([1.0, space::edge()]);
    bar::find(ui, "kit-find-box", "Search or run anything", &Tip::new("Search or run anything", "Opens the command pane").key(Bound::Own("Cmd+K")), 292.0, false);
    ui.dummy([1.0, space::edge()]);
    let [left, top] = ui.cursor_screen_pos();
    let mut below = top;
    for (n, theme) in [theme::Theme::Dark, theme::Theme::Light].into_iter().enumerate() {
        ui.set_cursor_screen_pos([left + n as f32 * 160.0, top]);
        ui.group(|| menu_and_list(ui, theme));
        below = below.max(ui.item_rect_max()[1]);
    }
    ui.set_cursor_screen_pos([left, below + space::edge()]);
    {
        let _still = passed_by(ui);
        menu::popup_face(ui, || {
            let row = |pose, row: MenuRow<'_>| {
                let _pose = crate::ui::kit::touch::pose(Some(pose));
                row.show(ui);
            };
            menu::group(ui, "Vehicle");
            row(Pose::Rest, MenuRow::new("open", "&Open").icon(Icon::FolderOpen).key(Bound::Own("Return")));
            row(Pose::Hovered, MenuRow::new("copy", "&Copy").icon(Icon::Copy).key(Bound::Own("Cmd+C")));
            row(Pose::Pressed, MenuRow::new("press", "Pressed").icon(Icon::Copy));
            row(Pose::Focused, MenuRow::new("focus", "Focused"));
            row(Pose::Rest, MenuRow::new("check", "Snap to the ground").check(true));
            row(Pose::Rest, MenuRow::new("more", "Add").more());
            menu::rule(ui);
            row(Pose::Rest, MenuRow::new("off", "Paste").key(Bound::Own("Cmd+V")).off(Some("Nothing is copied")));
            row(Pose::Rest, MenuRow::new("delete", "Delete").icon(Icon::Delete).danger());
        });
    }
    heading(ui, "Tooltip");
    let tip = Tip::new("Turn wakes physics", "Steering starts the vehicle moving again after it has come to rest.").note("Bit 1").key(Bound::Own("Space"));
    tips::specimen(ui, &tip, "");
    heading(ui, "Dragging");
    let card = Carried { what: Cargo::Tag { path: String::new(), class: String::new() }, name: "warthog".into(), icon: Icon::Vehicle, picture: None, count: 3 };
    drag::specimen(ui, &card, &Ok("Place here".into()), true);
    ui.dummy([1.0, space::edge()]);
    drag::specimen(ui, &Carried { count: 1, ..card }, &Err("A light takes no tag".into()), false);

    ui.set_cursor_screen_pos([x + 330.0, y]);
    ui.group(|| {
        heading(ui, "Messages");
        for (level, words) in Level::ALL.into_iter().zip(["The level was read in 0.9 s", "Saved to My package", "Two spawns are inside a wall", "The tag could not be read"]) {
            feedback::message(ui, level, words, 260.0);
        }
        heading(ui, "How a change stands");
        feedback::state(ui, "kit-state", None, &Tip::new("Sent \u{b7} Next spawn", "The next one the game makes uses the new value."));
        ui.same_line();
        feedback::state(ui, "kit-state-bad", Some(Level::Warning), &Tip::new("Not sent", "The game holds another value."));
        heading(ui, "Progress");
        feedback::progress(ui, 260.0, Some(0.62));
        ui.dummy([1.0, space::edge()]);
        feedback::progress(ui, 260.0, None);
        heading(ui, "Toast");
        feedback::toast(ui, "kit-toast", Level::Done, "Saved to My package", "Show", "Shows the file", 400.0);
        heading(ui, "Nothing here");
        let from = ui.cursor_screen_pos();
        pane::ground(ui, [280.0, 130.0], false);
        ui.set_cursor_screen_pos(from);
        feedback::empty(ui, "kit-empty", Icon::Package, "No changes yet", "What you change shows here", Some(("Open a level", "Opens a level to change")), [280.0, 130.0]);
    });
}

/// The command pane, with what it finds for "wart".
fn command(ui: &Ui, s: &mut Sample) {
    let (kind, words) = find::asked(&s.command.typed);
    let rows = found();
    let mut index = command_search::Index::default();
    for row in &rows {
        index.push(&row.words, "", Default::default());
    }
    let include = |n: usize| kind.is_none_or(|k| k == rows[n].kind);
    let mut shown: Vec<_> = index.search(words, rows.len(), Some(&include)).into_iter().map(|hit| rows[hit.row].clone()).collect();
    s.command.none = shown.is_empty().then_some("Nothing found");
    if !s.command.typed.trim().is_empty() {
        shown.push(Found::new(Kind::Agent, Icon::Chat, "Ask the assistant", ""));
    }
    if let Some((n, go)) = s.command.show(ui, find::SIZE, &shown, &mut |_, _, _| false) {
        s.said = format!("{go:?}: {}", shown[n].words);
    }
    if !s.said.is_empty() {
        field::note(ui, &s.said);
    }
}

#[cfg(test)]
mod tests {
    use dear_imgui_rs::Key;

    use super::*;
    use crate::app::App;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use crate::ui::kit::touch::roll;

    /// Every part of the page draws, each names itself, and Tab reaches
    /// each one that can be tried: a test for each part, which run at once.
    mod the_page_names_its_parts_and_tab_reaches_them {
        use super::super::PARTS;
        use super::tab_reaches_all_of;

        macro_rules! parts {
            ($($test:ident: $part:literal,)*) => {
                const TESTED: &[&str] = &[$($part),*];
                $(
                    #[test]
                    fn $test() {
                        tab_reaches_all_of($part);
                    }
                )*
            };
        }
        parts! {
            look: "Look",
            buttons: "Buttons",
            fields: "Fields",
            tag_form: "Tag form",
            rows_and_tabs: "Rows and tabs",
            panes_and_bars: "Panes and bars",
            menus_and_messages: "Menus and messages",
            graph_and_timeline: "Graph and timeline",
            command_pane: "Command pane",
            home_and_splash: "Home and splash",
            colour: "Colour",
            steer_in_3d: "Steer in 3D",
            conversation: "Conversation",
            history: "History",
        }

        #[test]
        fn every_part_has_a_test() {
            assert_eq!(TESTED, PARTS);
        }
    }

    fn tab_reaches_all_of(part: &str) {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1500.0, 1000.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("kit").unwrap();
        let part_index = PARTS.iter().position(|p| *p == part).expect("a part of the page");
        show_part(part_index);
        h.step(&mut app, &Step::Wait(3)).unwrap();
        h.step(&mut app, &Step::Click(format!("###kit-parts-{part_index}"), Button::Left)).unwrap();
        tips::nameless();
        roll::start();
        h.step(&mut app, &Step::Wait(1)).unwrap();
        let nameless = tips::nameless();
        assert!(nameless.is_empty(), "{part}: parts with no name at {nameless:?}");
        let mut left = roll::take();
        assert!(!left.is_empty(), "{part}");
        // Twice round and a few more, or until each has had the ring.
        let (picked, mut had) = (h.account(&app, &format!("###kit-parts-{part_index}")), Vec::new());
        for _ in 0..left.len() * 2 + 8 {
            if left.is_empty() {
                break;
            }
            h.step(&mut app, &Step::Key(Key::Tab, 1)).unwrap();
            let on = roll::focused();
            if had.last() != Some(&on) {
                had.push(on);
            }
            left.retain(|(id, _)| *id != on);
        }
        let left: Vec<&String> = left.iter().map(|(_, name)| name).collect();
        assert!(left.is_empty(), "{part}: Tab never reaches {left:?}. It went to {had:x?}\nafter the pick {picked}\nat the end {}", h.account(&app, &format!("###kit-parts-{part_index}")));
    }

    /// A right click on a step of a path lists what is beside it, and a
    /// pick there goes to it.
    #[test]
    fn a_step_of_a_path_lists_what_is_beside_it() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1500.0, 1400.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("kit").unwrap();
        show_part(PARTS.iter().position(|p| *p == "Fields").expect("the fields"));
        h.step(&mut app, &Step::Wait(3)).unwrap();
        h.step(&mut app, &Step::Click("0 warthog_d###kit-path-crumb-3".into(), Button::Right)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        h.step(&mut app, &Step::Click("###menu-2".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        h.scene.find("2 warthog_g###kit-path-crumb-3").expect("the seat picked in the list");
    }
}
