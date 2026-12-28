//! Registration points are the section rules on the design sheet, in
//! logical points. The controls inside each section own their own layout.

use super::super::touch::still;
use super::*;

const X: f32 = 40.0;
const W: f32 = 1360.0;
const RULE: [f32; 4] = t::SHEET_RULE;

fn label(ui: &Ui, at: [f32; 2], w: f32, h: f32, ink: [f32; 4], words: &str) -> f32 {
    text(ui, &theme::paint(), at[0], at[1], h, w, ink, words)
}

fn rule(x: f32, y: f32, w: f32, ink: [f32; 4]) {
    fill(&theme::paint(), [x, y], [x + w, y + 1.0], ink);
}

fn section(ui: &Ui, x: f32, y: f32, w: f32, title: &str) {
    rule(x, y, w, t::LINE);
    let _title = crate::ui::kit::words::push_title(ui);
    label(ui, [x, y + 13.0], w, 20.0, t::TEXT, title);
}

fn words(ui: &Ui, x: f32, y: f32, w: f32, body: &str) {
    ui.set_cursor_screen_pos([x, y]);
    paragraph(ui, body, t::LABEL, w);
}

pub(crate) fn draw(ui: &Ui, fonts: &Fonts, top: i32) {
    assert!(icon::shown().is_some(), "the kit icon atlas is missing");
    let _space = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
    let _still = passed_by(ui);
    match top {
        0 => {
            palette(ui, fonts);
            sizes(ui);
        }
        1416 => {
            section(ui, X, 0.0, W, "Every part, every state");
            words(
                ui,
                X,
                45.0,
                760.0,
                "A part that can’t be used says why in its tooltip, and a row in the status bar. A wrong value keeps its red edge and says what is wrong under the pointer and in the status bar. It is never put back without asking.",
            );
            super::sheet_states::draw(ui, fonts, [X, 85.0]);
        }
        2307 => {
            section(ui, X, 0.0, W, "Panes");
            super::sheet_panes::panes(ui, fonts, [X, 45.0]);
            section(ui, X, 415.0, W, "Menus, pickers, dialogs");
            super::sheet_panes::popups(ui, fonts, [X, 460.0]);
            section(ui, X, 726.0, W, "Empty, busy, broken");
            empty(ui, 771.0);
            section(ui, X, 975.0, W, "Dragging, and what floats over a picture");
            floating(ui, 1020.0);
        }
        3445 => {
            section(ui, X, 0.0, W, "Timelines and graphs");
            super::sheet_boards::draw(ui, [X, 45.0]);
            motion(ui, 205.0);
            flag_boxes(ui, 488.0);
            section(ui, X, 633.0, W, "Icons");
            icons(ui, 678.0);
        }
        _ => unreachable!(),
    }
}

fn palette(ui: &Ui, fonts: &Fonts) {
    {
        let _font = ui.push_font(fonts.hero);
        label(ui, [X, 32.0], W, 36.0, t::TEXT, "ick, the design system");
    }
    words(
        ui,
        X,
        68.0,
        760.0,
        "Every screen is made from these parts and nothing else. Sizes stand on a 4 point grid. One blue means one thing: the tool in hand, the tab in front, the pane with the keyboard, or the button Return presses.",
    );
    section(ui, X, 132.0, W, "Colours");
    for (y, title) in [(193.0, "Grounds"), (321.0, "Words"), (401.0, "One blue, four strengths"), (481.0, "What colours say")] {
        let _bold = crate::ui::kit::words::push_bold(ui);
        label(ui, [X, y], W, 16.0, t::TEXT, title);
    }
    let samples = [
        ("Window", t::WINDOW, "Bars, between panes, the tool strip"),
        ("Pane", t::PANE, "Trees, properties, lists"),
        ("Document", t::DOCUMENT, "Forms, code, timelines, graphs"),
        ("Popup", t::POPUP, "Menus, pickers, the command pane"),
        ("Field", t::FIELD, "Anything you can type in or pick from"),
        ("Field line", t::FIELD_LINE, "Its edge"),
        ("Line", t::LINE, "Pane edges and table heads"),
        ("Button", t::BUTTON, "Buttons at rest"),
        ("Text", t::TEXT, "Names and values"),
        ("Label", t::LABEL, "Field names, pane titles"),
        ("Dim", t::DIM, "Units, counts and secondary facts"),
        ("Off", t::DISABLED, "Unavailable commands and fields"),
        ("Accent", t::ACCENT, "Tool in hand, front tab, focused title, main button"),
        ("Link", t::LINK, "Links, focus ring, an “on” edge"),
        ("Selected", t::SELECTED, "White text on the selected row"),
        ("Value", t::VALUE, "How far along its range a number is"),
        ("Gold", t::GOLD, "Only this level, a warning, keyframes"),
        ("Changed", t::INFO, "Changed for every level"),
        ("Good", t::OK, "Fits, passed, add"),
        ("Bad", t::ERROR, "Error, remove, X axis"),
        ("Playing", t::STATUS_PLAY[1], "The status bar while the game has the controls"),
        ("Nothing open", t::SHEET_NONE, "The status bar with no document"),
        ("People", t::wire::DIRECTION, "Squads, characters, AI"),
        ("Orange", t::wire::COLOUR, "Picked faces, paint, effects"),
    ];
    for (n, (name, colour, why)) in samples.into_iter().enumerate() {
        let x = X + (n % 4) as f32 * 346.0;
        let y = [221.0, 269.0, 349.0, 429.0, 509.0, 557.0][n / 4];
        let b = [x + 56.0, y + 32.0];
        fill(&theme::paint(), [x, y], b, colour);
        line(&theme::paint(), [x, y], b, t::MODAL_EDGE);
        let width = {
            let _bold = crate::ui::kit::words::push_bold(ui);
            label(ui, [x + 68.0, y], 250.0, 16.0, t::TEXT, name)
        };
        let colour = theme::look_colour(colour);
        let [r, g, b, _] = colour.map(|v| (v * 255.0).round() as u8);
        let mut code = format!("#{r:02x}{g:02x}{b:02x}");
        if (8..12).contains(&n) || matches!(n, 14 | 20 | 21) {
            let ground = if n < 12 { t::PANE } else { t::ON_SELECTED };
            let luminance = |c: [f32; 4]| {
                let [r, g, b, _] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
                0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
            };
            let ratio = luminance(colour) / luminance(theme::look_colour(ground));
            code.push_str(&format!("   {:.1} to 1", ratio.max(1.0 / ratio)));
        }
        label(ui, [x + 72.0 + width, y], 246.0 - width, 16.0, t::DIM, &code);
        label(ui, [x + 68.0, y + 16.0], 254.0, 16.0, t::DIM, why);
    }
    section(ui, X, 613.0, W, "Type");
    words(ui, X, 658.0, 760.0, "Selawik for labels, headings and titles, with Inter for missing glyphs. JetBrains Mono for code.");
    let mut y = 682.0;
    for (font, height, example, size, purpose) in [
        (fonts.hero, 36.0, "Coagulation", "Light 28 / 36", "The start page and the splash, once each"),
        (fonts.title, 20.0, "warthog", "Semibold 16 / 20", "A page’s own title: packages, settings, devices"),
        (fonts.bold, size::BODY_LINE, "Vehicle", "Semibold 12 / 16", "Section bars, table totals, a tooltip’s name"),
        (fonts.regular, size::BODY_LINE, "Maximum forward speed", "Regular 12 / 16", "Everything else"),
        (fonts.caption, size::CAPTION_LINE, "Coagulation", "Regular 11 / 14", "Second line under a picture or a layer, axis numbers, key labels"),
        (fonts.code, 18.0, "on enter(great_hall_floor, player)", "JetBrains Mono 12 / 18", "Script, bytes, output"),
    ] {
        {
            let _font = ui.push_font(font);
            label(ui, [X, y + 6.0], 552.0, height, t::TEXT, example);
        }
        label(ui, [X + 560.0, y + 6.0], 138.0, height, t::TEXT, size);
        label(ui, [X + 700.0, y + 6.0], 650.0, height, t::DIM, purpose);
        rule(X, y + height + 12.0, W, RULE);
        y += height + 13.0;
    }
}

fn sizes(ui: &Ui) {
    section(ui, X, 914.0, W, "Sizes");
    words(
        ui,
        X,
        959.0,
        760.0,
        "4 is the unit. 2 is allowed in one place, between two rows of one form. Where the kit’s number was off the grid, this is what it becomes.",
    );
    for (x, title, rows) in [
        (
            X,
            "Bars and panes",
            [
                ("Title row", "30", size::TITLE, "With the search box at its right"),
                ("Menu row, menu item", "24", size::MENU_ROW, "A drop-down's row is 26"),
                ("Toolbar, pane tools, tool options", "26", size::toolbar(), "A 24 tool with 2 above and below"),
                ("Document tab", "20 + 2", size::TAB, "The line is part of the 24"),
                ("Pane title", "21", size::PANE_TITLE, ""),
                ("Pane tabs", "21", size::FOOT_TAB, ""),
                ("Pane search", "22", size::SEARCH, ""),
                ("Status bar", "23", size::STATUS, ""),
                ("Tool strip, across", "30", size::STRIP, "A 24 tool with 4 each side"),
                ("Gap between panes", "6", size::PANE_GAP, "Takes the pointer 8 wide"),
                ("Section bar", "20", size::BAND, "Semibold, so forms have landmarks"),
                ("Dialog button", "20", size::dialog_button_height(), "80 wide or more"),
            ],
        ),
        (
            X + 700.0,
            "Parts and space",
            [
                ("Tree, list, table, flag row", "18", size::row(), "Dense rows. Binding and sharing tables use 24"),
                ("Form row", "23 and 20", size::form_row(), "A 20 box and 2 between, the same in properties and tags"),
                ("Field, button, combo", "18, 20, 22", size::field(), "One height everywhere"),
                ("Tool button", "22", size::TOOL, "16 icon, 4 each side"),
                ("Tag form value", "400", size::FORM_W, "Every field, whatever its depth"),
                ("Tag form label", "180", size::form_label_w(), "Less the depth rails, so values never move"),
                ("Property label", "92", size::LABEL_W, "Right aligned, 8 to the value"),
                ("Tree indent", "16", size::INDENT, ""),
                ("Tick box", "13", size::CHECK, ""),
                ("Room beside a word", "9 and 7", space::word(), "Buttons, tabs, menus"),
                ("Room in a field", "5", space::FIELD, ""),
                ("Room at an edge", "6", space::edge(), "Notes, cards, dialogs 16"),
            ],
        ),
    ] {
        for (dx, name) in [(0.0, title), (260.0, "Kit now"), (350.0, "Becomes")] {
            label(ui, [x + dx, 999.0], 252.0, 16.0, t::DIM, name);
        }
        let mut y: f32 = 1019.0;
        rule(x, y, 660.0, RULE);
        for (name, old, points, note) in rows {
            let tall = if x == X {
                364.0 / 12.0
            } else if ui.calc_text_size(note)[0] > 212.0 {
                45.0
            } else {
                29.0
            };
            let mid = y.round();
            label(ui, [x, mid], 252.0, tall, t::TEXT, name);
            label(ui, [x + 260.0, mid], 82.0, tall, t::DIM, old);
            let value = if name == "Document tab" { format!("{points} + {}", size::TAB_LINE) } else { points.to_string() };
            {
                let _bold = crate::ui::kit::words::push_bold(ui);
                label(ui, [x + 350.0, mid], 82.0, tall, t::TEXT, &value);
            }
            words(ui, x + 440.0, mid + (tall - if tall > 40.0 { 28.0 } else { 12.0 }) * 0.5, 212.0, note);
            y += tall;
            rule(x, y.round(), 660.0, RULE);
        }
    }
}

fn empty(ui: &Ui, y: f32) {
    for (n, description) in [
        "Empty: what goes here, and the way to put it there",
        "Loading: after 300 ms, with what and how much",
        "Failed: what happened, what still works, what to do",
        "Can’t here: the reason, and where it can",
    ]
    .into_iter()
    .enumerate()
    {
        let x = X + 346.0 * n as f32;
        let a = [x, y];
        let b = [x + 322.0, y + 148.0];
        let dl = theme::paint();
        fill(&dl, a, b, t::PANE);
        line(&dl, a, b, t::LINE);
        let centre = |dy, s: &str, ink| {
            let width = ui.calc_text_size(s)[0];
            label(ui, [x + ((322.0 - width) * 0.5).round(), y + dy], 318.0, 16.0, ink, s);
        };
        let button = |b: Button<'_>| {
            ui.set_cursor_screen_pos([x + ((322.0 - b.natural(ui)) * 0.5).round(), y + 76.0]);
            b.show(ui);
        };
        match n {
            0 => {
                centre(52.0, "No squads in this level.", t::DIM);
                button(Button::new("add-squad", "Add a squad", "Makes a squad").icon(Icon::Add));
            }
            1 => {
                centre(48.0, "Loading battle_rifle", t::DIM);
                ui.set_cursor_screen_pos([x + 81.0, y + 72.0]);
                feedback::progress(ui, 160.0, Some(0.6));
                let _small = crate::ui::kit::words::push_caption(ui);
                centre(84.0, "2 of 3", t::DIM);
            }
            2 => {
                icon::draw(ui, Icon::Error, [x + 153.0, y + 20.0]);
                centre(44.0, "The game stopped while loading", t::TEXT);
                centre(60.0, "zanzibar.", t::TEXT);
                centre(84.0, "Your changes are safe.", t::DIM);
                let restart = Button::new("restart", "Start it again", "Starts the game").tone(Tone::Primary);
                let log = Button::new("log", "Show the log", "Opens the log");
                let dx = ((322.0 - restart.natural(ui) - log.natural(ui) - 8.0) * 0.5).round();
                ui.set_cursor_screen_pos([x + dx, y + 108.0]);
                restart.show(ui);
                ui.same_line_with_spacing(0.0, 8.0);
                log.show(ui);
            }
            _ => {
                centre(36.0, "Coagulation has no ground sheet.", t::DIM);
                centre(52.0, "Its ground is structure.", t::DIM);
                button(Button::new("edit-geometry", "Edit as geometry", "Opens Geometry").icon(Icon::Mesh));
            }
        }
        words(ui, x, y + 156.0, 322.0, description);
    }
}

fn carried(ui: &Ui, at: [f32; 2], takes: bool) {
    let thing =
        Carried { what: Cargo::Entry { of: "Scenery".into(), key: "stone".into() }, name: "standing_stone".into(), icon: Icon::Rock, picture: None, count: 1 };
    let said = if takes { Ok("Place here".into()) } else { Err("Can’t go in water".into()) };
    ui.set_cursor_screen_pos(at);
    drag::specimen(ui, &thing, &said, false);
}

fn facts(ui: &Ui, [x, y]: [f32; 2], name: &str, value: &str) {
    let w = ui.calc_text_size(name)[0];
    let full = w + ui.calc_text_size(value)[0] + 30.0;
    ui.set_cursor_screen_pos([x, y]);
    bar::glass(ui, [full, size::CHIP]);
    label(ui, [x + 9.0, y], w, size::CHIP, t::TEXT, name);
    label(ui, [x + 21.0 + w, y], full, size::CHIP, t::DIM, value);
}

fn floating(ui: &Ui, y: f32) {
    carried(ui, [X, y], true);
    carried(ui, [X + 346.0, y], false);
    ui.set_cursor_screen_pos([X + 692.0, y]);
    still(ui, "stones", [240.0, 62.0], || {
        for name in ["boulder_large", "boulder_round", "standing_stone"] {
            if name == "standing_stone" {
                let [x, top] = ui.cursor_screen_pos();
                fill(&theme::paint(), [x + 24.0, top], [x + 240.0, top + 2.0], t::LINK);
                ui.dummy([240.0, 2.0]);
            }
            Row::new(name, name).tree(0, None).icon(Icon::Rock).show(ui);
        }
    });
    facts(ui, [X + 1038.0, y], "stair_lamp", "Reaches 6.0 units");
    for (i, (dy, desc)) in [
        (58.0, "Over a place that takes it"),
        (58.0, "Over one that can’t, with the reason"),
        (70.0, "Between rows: a 2 point line where it lands"),
        (32.0, "The facts line, bottom left of every 3D view"),
    ]
    .into_iter()
    .enumerate()
    {
        words(ui, X + 346.0 * i as f32, y + dy, 322.0, desc);
    }
}

fn motion(ui: &Ui, top: f32) {
    let right = X + 700.0;
    section(ui, X, top, 660.0, "Motion");
    section(ui, right, top, 660.0, "Gradient and glass");
    let mut y = top + 45.0;
    for (name, time, note) in [
        ("Hover, press, select", "0 ms", "At once, always"),
        ("Hover leaving", "80 ms", "Fades. In a menu or a list, at once"),
        ("Tooltip", "400 ms", "Then whole. The next one in the group, at once"),
        ("Shortcut labels, ⌥ held", "300 ms", "Then at once. Gone on any key"),
        ("Menu, picker, command pane", "0 ms", "Open and close at once"),
        ("Section folding", "100 ms", "Slides"),
        ("Pane docking", "120 ms", "Eases out"),
        ("Camera to a thing", "250 ms", "Eases in and out. Any input stops it"),
        ("Drag begins", "3 points", "Less is a click"),
        ("Progress shows", "300 ms", "Never for shorter waits"),
        ("Notice", "4 s", "Stays while pointed at"),
    ] {
        let h = if name == "Tooltip" { 45.0 } else { 29.0 };
        label(ui, [X, y], 272.0, h, t::TEXT, name);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            label(ui, [X + 280.0, y], 102.0, h, t::TEXT, time);
        }
        words(ui, X + 390.0, y + 8.0, 262.0, note);
        y += h;
        rule(X, y, 660.0, RULE);
    }
    words(ui, X, y + 8.0, 660.0, "With Reduce motion on, every time but the waits is 0.");
    words(
        ui,
        right,
        top + 45.0,
        660.0,
        "Gradient, never more than 4 in 100 from top to foot: title, menu and tool bars, pane titles, section bars, the front tab, the main button, the status bar.",
    );
    words(
        ui,
        right,
        top + 85.0,
        660.0,
        "Glass, a blur of 12 with a one point light edge: what floats over a 3D picture, the card that follows a drag, tooltips, and the command pane. Nowhere else.",
    );
    let y = top + 125.0;
    let [a, b] = t::SAMPLE_VIEW;
    theme::paint().add_rect_down([right, y], [right + 660.0, y + 120.0], a, b);
    facts(ui, [right + 16.0, y + 16.0], "16:20", "Sun 28° up, west");
    carried(ui, [right + 220.0, y + 16.0], true);
    words(ui, right, y + 132.0, 660.0, "No rounded corners, no shadows inside the window, no glow, no colour behind a word unless it is selected.");
}

fn flag_boxes(ui: &Ui, y: f32) {
    use super::super::flags::{Flag, Flags, State};

    let x = X + 700.0;
    section(ui, x, y, 660.0, "Flags");
    let names = [
        "Burst fire", "Automatic fire", "Casing ejects", "Can zoom", "Can dual wield",
        "Tracks targets", "Shows ammo", "Holds charge", "Fires underwater", "Locks on",
        "Lowers in sprint", "Keeps reserve", "Drops casings", "Starts loaded", "Can overheat",
        "Slows movement", "Fast reload", "Empty reload", "Quiet reload", "Lights when ready",
        "Hides when empty", "Allows melee", "Draws a reticle", "Shows heat", "Chamber reload",
        "Plays idle sound", "", "",
    ];
    let list: Vec<_> = names.iter().enumerate()
        .map(|(bit, name)| Flag { bit: bit as u32, name, does: "Toggles this bit" })
        .collect();
    for (left, id, query) in [(x, "sheet-flags-closed", ""), (x + 338.0, "sheet-flags-open", "reload")] {
        let mut state = State::default();
        state.page_search(query);
        let mut value = (1 << 1) | (1 << 24);
        ui.set_cursor_screen_pos([left, y + 38.0]);
        Flags { id, list: &list, width: 322.0, was: Some(value | 1 << 20), off: None }
            .show(ui, &mut value, &mut state, None);
    }
}

fn icons(ui: &Ui, top: f32) {
    let count = DRAWINGS.iter().filter(|(_, new)| *new).count();
    words(
        ui,
        X,
        top,
        1360.0,
        &format!(
            "16 square, filled shapes, light grey with one accent. {count} are new, marked with a dot. In bars they are 16, in fields and tabs 14, in tool grids 20."
        ),
    );
    let _small = crate::ui::kit::words::push_caption(ui);
    for (n, &(icon, new)) in DRAWINGS.iter().enumerate() {
        let x = X + (n % 12) as f32 * 114.0;
        let y = top + 24.0 + (n / 12) as f32 * 28.0;
        icon::draw(ui, icon, [x, y + 4.0]);
        let w = label(ui, [x + 24.0, y], 75.0, 24.0, t::TEXT, &format!("{icon:?}"));
        if new {
            label(ui, [x + 28.0 + w, y], 8.0, 24.0, t::GOLD, "•");
        }
    }
}

// Order and dot markers from the two sets of drawings. The live kit page
// also lists icons added for tools outside this sheet.
const DRAWINGS: &[(Icon, bool)] = &[
    (Icon::Add, false),
    (Icon::Axes, true),
    (Icon::Back, false),
    (Icon::Bevel, true),
    (Icon::Bone, true),
    (Icon::Bot, true),
    (Icon::Bridge, true),
    (Icon::Building, false),
    (Icon::Bytes, true),
    (Icon::Camera, false),
    (Icon::Chat, true),
    (Icon::Clip, true),
    (Icon::Clock, false),
    (Icon::Clone, true),
    (Icon::Close, false),
    (Icon::Closed, false),
    (Icon::Collide, true),
    (Icon::Colour, false),
    (Icon::Console, false),
    (Icon::Controller, true),
    (Icon::Copy, false),
    (Icon::Crate, false),
    (Icon::Curve, false),
    (Icon::Decal, false),
    (Icon::Delete, false),
    (Icon::Device, false),
    (Icon::Dig, true),
    (Icon::Disc, false),
    (Icon::Done, false),
    (Icon::Door, true),
    (Icon::Down, false),
    (Icon::Download, true),
    (Icon::Drop, true),
    (Icon::Duplicate, false),
    (Icon::Edge, true),
    (Icon::Effect, true),
    (Icon::Encounter, false),
    (Icon::Eraser, true),
    (Icon::Erode, true),
    (Icon::Error, false),
    (Icon::Event, true),
    (Icon::Extrude, true),
    (Icon::Eyedrop, true),
    (Icon::Face, true),
    (Icon::Fill, true),
    (Icon::Film, false),
    (Icon::Filter, false),
    (Icon::Fit, true),
    (Icon::Flag, false),
    (Icon::Flatten, true),
    (Icon::Fog, false),
    (Icon::Folder, false),
    (Icon::FolderOpen, false),
    (Icon::Forward, false),
    (Icon::Graph, true),
    (Icon::Grid, true),
    (Icon::Ground, false),
    (Icon::Group, true),
    (Icon::Headset, true),
    (Icon::Help, false),
    (Icon::Home, false),
    (Icon::Info, false),
    (Icon::Insert, false),
    (Icon::Inset, true),
    (Icon::Key, false),
    (Icon::Knife, true),
    (Icon::Label, false),
    (Icon::Lasso, true),
    (Icon::Layers, true),
    (Icon::Level, false),
    (Icon::Light, false),
    (Icon::Link, false),
    (Icon::List, true),
    (Icon::Lock, false),
    (Icon::Loop, true),
    (Icon::Marquee, true),
    (Icon::Material, true),
    (Icon::Measure, true),
    (Icon::Mesh, true),
    (Icon::Mic, true),
    (Icon::Mirror, true),
    (Icon::Moon, true),
    (Icon::More, false),
    (Icon::Mouth, true),
    (Icon::Move, false),
    (Icon::New, false),
    (Icon::Noise, true),
    (Icon::Open, false),
    (Icon::Opened, false),
    (Icon::Package, false),
    (Icon::Paint, false),
    (Icon::Paste, false),
    (Icon::Path, false),
    (Icon::Pause, false),
    (Icon::Picture, false),
    (Icon::Pin, false),
    (Icon::Play, false),
    (Icon::Players, false),
    (Icon::Playlist, true),
    (Icon::Point, true),
    (Icon::Profile, true),
    (Icon::Rag, true),
    (Icon::Raise, true),
    (Icon::Ramp, true),
    (Icon::Record, true),
    (Icon::Redo, false),
    (Icon::Reference, true),
    (Icon::Refresh, false),
    (Icon::Remove, false),
    (Icon::Repeat, true),
    (Icon::Rock, true),
    (Icon::Room, true),
    (Icon::Rotate, false),
    (Icon::Rules, true),
    (Icon::Save, false),
    (Icon::SaveAll, false),
    (Icon::Scale, false),
    (Icon::Scenery, false),
    (Icon::Script, false),
    (Icon::Search, false),
    (Icon::Select, false),
    (Icon::Settings, false),
    (Icon::Show, false),
    (Icon::Skull, true),
    (Icon::Sky, false),
    (Icon::Slice, true),
    (Icon::Smooth, true),
    (Icon::Snap, true),
    (Icon::Sort, true),
    (Icon::Sound, false),
    (Icon::Split, true),
    (Icon::Spot, true),
    (Icon::Squad, true),
    (Icon::Star, true),
    (Icon::Steer, false),
    (Icon::Stop, false),
    (Icon::SubSelect, false),
    (Icon::Sun, true),
    (Icon::Target, true),
    (Icon::Terminal, true),
    (Icon::Text, false),
    (Icon::Tiles, true),
    (Icon::ToEnd, true),
    (Icon::ToStart, true),
    (Icon::Undo, false),
    (Icon::Upload, true),
    (Icon::Vehicle, false),
    (Icon::Volume, false),
    (Icon::Warning, false),
    (Icon::Water, false),
    (Icon::Wave, true),
    (Icon::Weapon, false),
    (Icon::Weight, true),
    (Icon::Weld, true),
    (Icon::Wheel, true),
];
