//! Panes and floating parts on the design-system sheet.

use dear_imgui_rs::Ui;

use super::super::{
    bar::{self, End},
    button::{Button, Tone, Tool},
    card::Shot,
    field::{self, Boxed, Change, Combo, Number, TagField, TextField},
    form::{self, Property},
    icon::Icon,
    menu::{self, MenuRow},
    pane::{self, Pin, Title},
    row::{self, Row},
    tabs,
    tips::{Bound, Tip},
    tokens::{self as t, size, space},
    touch::{end_at, fill, line, passed_by, still, text, tight, wash},
};
use crate::{theme::{self, Fonts}, ui::kit::touch::Pose};

const GAP: f32 = 32.0;
const FRAME: f32 = 5.0;
const LINE: f32 = 16.0;
const PANE_WIDTH: f32 = 304.0;
const PANE_HEIGHT: f32 = 328.0;

pub(super) fn panes(ui: &Ui, fonts: &Fonts, at: [f32; 2]) {
    let _regular = ui.push_font(fonts.regular);
    let _still = passed_by(ui);
    let _pose = crate::ui::kit::touch::pose(Some(Pose::Rest));
    let frame_width = PANE_WIDTH + 2.0 * FRAME;
    let frame_height = PANE_HEIGHT + 2.0 * FRAME;
    surface(at, [frame_width, frame_height], t::WINDOW, t::LINE);
    properties(ui, [at[0] + FRAME, at[1] + FRAME]);

    let prose_x = at[0] + frame_width + GAP;
    let prose_width = 420.0;
    prose(
        ui,
        [prose_x, at[1]],
        prose_width,
        &[
            ("Title.", "Blue when it has the keyboard. Drag to dock, double click to fill the window. Menu, pin, close."),
            ("Tools.", "24 each. What acts on the whole pane is at the left, how it looks is at the right."),
            ("Search.", "Narrows what is below. In every pane that lists things."),
            ("Sections.", "Click anywhere on the bar to fold it. The grey word is the count or the state."),
            ("Fields.", "Labels right aligned to one edge, values from one edge to one edge."),
            (
                "The square.",
                "Hollow: as it came. White: changed. Gold: changed for this level only. Click it to put the value back, copy it, or make it everywhere.",
            ),
            ("Tabs.", "Panes that share the place. They drag out."),
        ],
    );
    let examples_x = prose_x + prose_width + GAP;
    tooltips(ui, [examples_x, at[1]]);
    ui.set_cursor_screen_pos([examples_x, at[1] + 240.0]);
    ui.text("Preview settings");
    super::preview_settings(ui, &mut 0, &mut 100.0);
    end_at(ui, [at[0], at[1] + frame_height]);
}

fn properties(ui: &Ui, [x, y]: [f32; 2]) {
    ui.set_cursor_screen_pos([x, y]);
    Title {
        id: "sheet-properties",
        words: "Properties",
        focused: true,
        pin: Pin::Keep,
        menu: true,
        closes: true,
        moves: true,
        fills: true,
        key: Bound::None,
    }
    .show(ui, PANE_WIDTH);
    bar::pane_tools(ui, PANE_WIDTH, size::TOOL, |end| match end {
        End::Left => {
            for (id, icon, name, does) in [
                ("sheet-copy", Icon::Copy, "Copy", "Copies the properties"),
                ("sheet-paste", Icon::Paste, "Paste", "Pastes the properties"),
                ("sheet-lock", Icon::Lock, "Lock", "Keeps these properties in view"),
            ] {
                Tool::new(id, icon, name, does).show(ui);
                ui.same_line_with_spacing(0.0, 0.0);
            }
        }
        End::Right => {
            Tool::new("sheet-text", Icon::Text, "Text", "Shows the properties as text").show(ui);
        }
    });
    let search_y = y + size::PANE_TITLE + size::PANE_TOOLS;
    ui.set_cursor_screen_pos([x, search_y]);
    let search = "Search properties";
    field::search(ui, "sheet-properties-search", Tip::new(search, "Narrows the properties below"), search, &mut String::new(), PANE_WIDTH);

    let body_y = search_y + size::SEARCH;
    let tabs_y = y + PANE_HEIGHT - size::FOOT_TAB;
    ui.set_cursor_screen_pos([x, body_y]);
    pane::ground(ui, [PANE_WIDTH, tabs_y - body_y], false);
    ui.set_cursor_screen_pos([x + 1.0, body_y + 1.0]);
    flush(ui, "sheet-properties-body", [PANE_WIDTH - 2.0, tabs_y - body_y - 2.0], || {
        property_fields(ui);
    });

    ui.set_cursor_screen_pos([x, tabs_y]);
    tabs::foot_tabs(ui, "sheet-properties-tabs", &["Properties", "Preview"], 0, PANE_WIDTH);
}

fn property_fields(ui: &Ui) {
    let property = |id, name, does, change| Property { id, tip: Tip::new(name, does), change, ..Property::default() };
    let name = property("sheet-lamp-name", "Name", "Names the light", Change::None);
    gap(ui, space::FIELD);
    Property { fixed: true, ..name }.show(ui, |w, _| {
        TextField::new(name.id, name.tip, "", w).show(ui, &mut "stair_lamp".into());
    });
    gap(ui, space::FIELD);

    form::band_with(ui, "sheet-light", "Light", "", &mut true, 0.0, || {});
    gap(ui, space::FIELD);
    let colour = property("sheet-colour", "Colour", "Tints the light", Change::None);
    colour.show(ui, |w, _| {
        Boxed { tip: colour.tip, width: w, ..Boxed::default() }.show(ui, |w| {
            let [x, y] = ui.cursor_screen_pos();
            let dl = theme::paint();
            let a = [x + 5.0, y + 4.0];
            let b = [a[0] + 28.0, a[1] + 12.0];
            fill(&dl, a, b, [1.0, 90.0 / 255.0, 77.0 / 255.0, 1.0]);
            line(&dl, a, b, t::SHADE);
            text(ui, &dl, b[0] + 4.0, y, size::field(), w - 37.0, t::TEXT, "Red");
            ui.dummy([w, size::field()]);
        });
    });
    let strength = property("sheet-strength", "Strength", "Sets how brightly the light shines", Change::Everywhere);
    strength.show(ui, |w, _| {
        Boxed { tip: strength.tip, width: w, along: Some(0.4), ..Boxed::default() }.show(ui, |w| {
            field::typed(ui, strength.id, &mut "2.00×".into(), "", w);
        });
    });
    let reach = property("sheet-reaches", "Reaches", "Sets how far the light reaches", Change::Level);
    reach.show(ui, |w, _| {
        Number::new(reach.id, reach.tip, w).step(0.1, 1).unit("units").ends([0.0, 20.0]).show(ui, &mut 6.0);
    });
    let pattern = property("sheet-pattern", "Pattern", "Picks the light’s picture", Change::None);
    pattern.show(ui, |w, _| {
        TagField {
            id: pattern.id,
            tip: pattern.tip,
            icon: Icon::Picture,
            path: "",
            class: "bitm",
            missing: false,
            takes: &["bitm"],
            width: w,
            change: Change::None,
            off: None,
        }
        .show(ui);
    });
    gap(ui, space::FIELD);

    form::band_with(ui, "sheet-when", "When it shines", "", &mut true, 0.0, || {});
    gap(ui, space::FIELD);
    for (id, name, words) in [("sheet-flicker", "Flicker", "Steady"), ("sheet-on", "On", "Always")] {
        let field = property(id, name, "Sets when the light shines", Change::None);
        field.show(ui, |w, _| {
            Combo::new(id, field.tip, words, w).list(ui, || {});
        });
    }
    gap(ui, space::FIELD);
    // The properties window clips this section at the bottom of the specimen.
    form::band_with(ui, "sheet-used-by", "Used by", "6 places", &mut false, 0.0, || {});
}

fn tooltips(ui: &Ui, [x, y]: [f32; 2]) {
    const WIDTH: f32 = 320.0;
    const INSET: f32 = 9.0;
    let drop = Tip::new("Drop to the ground", "Puts what is selected on the surface under it.").key(Bound::Own("End"));
    let bake = Tip::new("Bake this area", "Pick a light first.");
    let dl = theme::paint();
    for (top, tip, ink) in [(y, drop, t::LABEL), (y + 76.0, bake, t::GOLD)] {
        tooltip_face([x, top], WIDTH, 54.0);
        let title_width = {
            let _bold = crate::ui::kit::words::push_bold(ui);
            text(ui, &dl, x + INSET, top + INSET, LINE, WIDTH - 2.0 * INSET, t::TEXT, tip.name)
        };
        if !matches!(tip.key, Bound::None) {
            let key_y = top + INSET - (crate::ui::kit::tokens::density::control_h() - LINE) * 0.5;
            ui.set_cursor_screen_pos([x + INSET + title_width + space::word(), key_y]);
            crate::ui::kit::feedback::badge::key_hint(ui, &tip.key.chord(), "");
        }
        text(ui, &dl, x + INSET, top + 29.0, LINE, WIDTH - 2.0 * INSET, ink, tip.does);
    }

    let top = y + 144.0;
    tooltip_face([x, top], WIDTH, 84.0);
    let model = Tip::new("warthog", "Model, 6,212 triangles");
    ui.set_cursor_screen_pos([x + INSET, top + INSET]);
    Shot { id: "sheet-warthog", tip: model, note: "", icon: Icon::Vehicle, picture: None, off: None }.alone(ui, [104.0, 66.0]);
    let facts_x = x + INSET + 104.0 + space::word();
    let facts_width = WIDTH - (facts_x - x) - INSET;
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, facts_x, top + INSET, LINE, facts_width, t::TEXT, model.name);
    }
    for (n, fact) in [model.does, "3 variants, 4 damage states", "Used by 9"].into_iter().enumerate() {
        text(ui, &dl, facts_x, top + INSET + (n + 1) as f32 * LINE, LINE, facts_width, t::DIM, fact);
    }
    prose(
        ui,
        [x, y + 240.0],
        360.0,
        &[("", "A tooltip on everything: name and key, what it does, or why it can’t. A tag shows its picture and facts.")],
    );
}

fn tooltip_face(at: [f32; 2], width: f32, height: f32) {
    let dl = theme::paint();
    let end = [at[0] + width, at[1] + height];
    bar::drop_shadow(at, end, 4.0, 12.0, 0.53, |a, b, ink| fill(&dl, a, b, ink));
    let tint = |r, g, b| theme::ink(theme::faded(theme::rgb(r, g, b), 242.0 / 255.0));
    dl.add_rect_down(at, end, tint(0x42, 0x42, 0x48), tint(0x2c, 0x2c, 0x30));
    line(&dl, at, end, theme::rgb(0x5a, 0x5a, 0x60));
}

fn prose(ui: &Ui, [x, mut y]: [f32; 2], width: f32, paragraphs: &[(&str, &str)]) {
    let dl = theme::paint();
    for &(lead, words) in paragraphs {
        let indent = if lead.is_empty() {
            0.0
        } else {
            let _bold = crate::ui::kit::words::push_bold(ui);
            text(ui, &dl, x, y, LINE, width, t::LABEL, lead) + ui.calc_text_size(" ")[0]
        };
        let first = crate::ui::kit::words::wrap_lines(ui, words, width - indent).into_iter().next().unwrap_or_default();
        text(ui, &dl, x + indent, y, LINE, width - indent, t::LABEL, &first);
        y += LINE;
        if let Some(rest) = words.strip_prefix(&first).map(str::trim_start).filter(|rest| !rest.is_empty()) {
            for row in crate::ui::kit::words::wrap_lines(ui, rest, width) {
                text(ui, &dl, x, y, LINE, width, t::LABEL, &row);
                y += LINE;
            }
        }
        y += space::edge();
    }
}

fn gap(ui: &Ui, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + height]);
}

fn flush(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    let padding = theme::Around::default().pair(dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding, [0.0; 2]);
    still(ui, id, size, || {
        drop(padding);
        body();
    });
}

fn surface(at: [f32; 2], size: [f32; 2], ground: [f32; 4], edge: [f32; 4]) {
    let dl = theme::paint();
    let end = [at[0] + size[0], at[1] + size[1]];
    fill(&dl, at, end, ground);
    line(&dl, at, end, edge);
}

const MENU_WIDTH: f32 = 264.0;
const PICKER_WIDTH: f32 = 296.0;
const DIALOG_WIDTH: f32 = 360.0;
const MENU_HEIGHT: f32 = 2.0 * 3.0 + 6.0 * size::MENU_ROW + 2.0 * 7.0;
#[inline(always)]
fn picker_height() -> f32 {
    2.0 + size::SEARCH + 2.0 * 4.0 + 10.0 * size::row()
}
const DIALOG_INSET: f32 = 16.0;
const DIALOG_LIST_GAP: f32 = 12.0;
#[inline(always)]
fn dialog_height() -> f32 {
    2.0 + size::TITLE + 2.0 * DIALOG_INSET + LINE + 2.0 * (DIALOG_LIST_GAP + size::row()) + size::dialog_button_height()
}

pub(super) fn popups(ui: &Ui, fonts: &Fonts, at: [f32; 2]) {
    let _regular = ui.push_font(fonts.regular);
    let _still = passed_by(ui);
    let _pose = crate::ui::kit::touch::pose(Some(Pose::Rest));
    sample_menu(ui, at);
    let picker_x = at[0] + MENU_WIDTH + GAP;
    sample_picker(ui, [picker_x, at[1]]);
    let dialog_x = picker_x + PICKER_WIDTH + GAP;
    sample_dialog(ui, [dialog_x, at[1]]);
    prose(
        ui,
        [dialog_x + DIALOG_WIDTH + GAP, at[1]],
        280.0,
        &[
            (
                "",
                "A list of up to 12 opens as a menu with the choice in hand under the pointer. Longer than 12 opens the picker: a search box, then groups.",
            ),
            (
                "",
                "A dialog is only for a question that stops the work. It has a title, one sentence, what it is about and two or three buttons, each a verb. Return presses the blue one, Esc the last.",
            ),
        ],
    );
    end_at(ui, [at[0], at[1] + picker_height()]);
}

fn sample_menu(ui: &Ui, [x, y]: [f32; 2]) {
    popup_surface([x, y], [MENU_WIDTH, MENU_HEIGHT], t::LINE);
    ui.set_cursor_screen_pos([x + 1.0, y + 3.0]);
    flush(ui, "sheet-menu", [MENU_WIDTH - 2.0, MENU_HEIGHT - 6.0], || {
        MenuRow::new("sheet-open", "Open warthog.vehicle").icon(Icon::Open).note("Return").show(ui);
        {
            let _hover = crate::ui::kit::touch::pose(Some(Pose::Hovered));
            MenuRow::new("sheet-play", "Play from here").icon(Icon::Play).note("⌘F5").show(ui);
        }
        menu::rule(ui);
        MenuRow::new("sheet-copy", "Copy").icon(Icon::Copy).note("⌘C").show(ui);
        MenuRow::new("sheet-paste", "Paste").icon(Icon::Paste).note("⌘V").off(Some("Nothing is copied")).show(ui);
        MenuRow::new("sheet-delete", "Delete").icon(Icon::Delete).note("⌫").show(ui);
        menu::rule(ui);
        MenuRow::new("sheet-swap", "Swap for…").icon(Icon::Vehicle).show(ui);
    });
}

fn sample_picker(ui: &Ui, [x, y]: [f32; 2]) {
    popup_surface([x, y], [PICKER_WIDTH, picker_height()], t::LINE);
    let width = PICKER_WIDTH - 2.0;
    let hint = "Search 41 kinds";
    ui.set_cursor_screen_pos([x + 1.0, y + 1.0]);
    {
        let _focused = crate::ui::kit::touch::pose(Some(Pose::Focused));
        field::search(ui, "sheet-kinds-search", Tip::new(hint, "Narrows the kinds below"), "", &mut String::new(), width);
    }
    text(ui, &theme::paint(), x + 1.0 + space::edge(), y + 1.0, size::SEARCH, width - size::SEARCH, t::TEXT, hint);
    let top = 1.0 + size::SEARCH + 4.0;
    ui.set_cursor_screen_pos([x + 1.0, y + top]);
    flush(ui, "sheet-picker-groups", [width, 10.0 * size::row()], || {
        for (group, entries) in [
            ("Used last", &[(Icon::Vehicle, "Vehicle"), (Icon::Weapon, "Weapon")][..]),
            ("Things in the level", &[(Icon::Scenery, "Scenery"), (Icon::Crate, "Crate"), (Icon::Players, "Character")][..]),
            ("Looks", &[(Icon::Material, "Material"), (Icon::Picture, "Picture")][..]),
        ] {
            row::group(ui, group);
            for &(icon, name) in entries {
                Row::new(name, name).icon(icon).list().selected(icon == Icon::Vehicle, true).show(ui);
            }
        }
    });
}

fn sample_dialog(ui: &Ui, [x, y]: [f32; 2]) {
    let edge = theme::rgb(0x55, 0x55, 0x5a);
    popup_surface([x, y], [DIALOG_WIDTH, dialog_height()], edge);

    let left = x + 1.0 + DIALOG_INSET;
    let right = x + DIALOG_WIDTH - 1.0 - DIALOG_INSET;
    let title_y = y + 1.0;
    let dl = theme::paint();
    wash(&dl, [x + 1.0, title_y], [x + DIALOG_WIDTH - 1.0, title_y + size::TITLE], t::WINDOW);
    text(ui, &dl, left, title_y, size::TITLE, right - left, t::LABEL, "Close lake_temple");
    ui.set_cursor_screen_pos([x + DIALOG_WIDTH - 23.0, title_y + (size::TITLE - size::field()) * 0.5]);
    Tool::new("sheet-close", Icon::Close, "Close", "Dismisses the dialog").side(size::field()).show(ui);

    let body_y = title_y + size::TITLE + DIALOG_INSET;
    text(ui, &dl, left, body_y, LINE, right - left, t::TEXT, "3 changes are not in a package.");
    let rows_y = body_y + LINE + DIALOG_LIST_GAP;
    ui.set_cursor_screen_pos([left, rows_y]);
    flush(ui, "sheet-unsaved-rows", [right - left, 2.0 * size::row()], || {
        Row::new("sheet-unsaved-level", "lake_temple").icon(Icon::Level).note("2").show(ui);
        Row::new("sheet-unsaved-tag", "warthog.vehicle").icon(Icon::Vehicle).note("1").show(ui);
    });

    let buttons_y = rows_y + 2.0 * size::row() + DIALOG_LIST_GAP;
    let save = Button::new("sheet-save", "Save", "Saves the changes").tone(Tone::Primary).key(Bound::Own("Return")).dialog(ui);
    let discard = Button::new("sheet-discard", "Don’t save", "Closes and discards the changes").dialog(ui);
    let cancel = Button::new("sheet-cancel", "Cancel", "Keeps the level open").key(Bound::Own("Esc")).dialog(ui);
    let widths = [save, discard, cancel].map(|button| button.natural(ui));
    let mut button_x = right - widths.iter().sum::<f32>() - 2.0 * space::edge();
    tight(ui, || {
        for (button, width) in [save, discard, cancel].into_iter().zip(widths) {
            ui.set_cursor_screen_pos([button_x, buttons_y]);
            button.show(ui);
            button_x += width + space::edge();
        }
    });
}

fn popup_surface(at: [f32; 2], size: [f32; 2], edge: [f32; 4]) {
    let end = [at[0] + size[0], at[1] + size[1]];
    let dl = theme::paint();
    bar::drop_shadow(at, end, 4.0, 12.0, 0.6, |a, b, ink| fill(&dl, a, b, ink));
    surface(at, size, t::POPUP, edge);
}
