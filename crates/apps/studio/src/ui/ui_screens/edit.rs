//! Editing on the UI Screens picture (docs/extensions/game/ui-builder.md "Editing in
//! the editor"): click to select, drag to move, the handles to resize,
//! a double-click on a text to retype it in place, arrow keys to nudge;
//! and the inspector's **Selected** section and widget list. Every edit
//! goes back as [`Action::UiEdit`], so it is the agent API's edit too.

use dear_imgui_rs::{Key, MouseButton, Ui};

use boot::ui_kit::view::{Kind, View, Widget};

use crate::app::ui_screens::edit::{EditAction, Sink};
use crate::app::image_gen::ImageAction;
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, Fonts, icon};
use crate::ui::controls;

/// Snapping reaches this far, in UI units.
const SNAP: i32 = 4;
/// A handle's half size, in points.
const HANDLE: f32 = 4.0;

/// Which part of the selection a drag holds: the body moves it, an edge
/// or corner handle moves those edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grip {
    top: bool,
    left: bool,
    bottom: bool,
    right: bool,
}

impl Grip {
    const BODY: Grip = Grip {
        top: true,
        left: true,
        bottom: true,
        right: true,
    };
    fn is_body(self) -> bool {
        self == Grip::BODY
    }
}

/// The eight handles, in UI units relative to the rect, as grips.
const HANDLES: [Grip; 8] = [
    Grip { top: true, left: true, bottom: false, right: false },
    Grip { top: true, left: false, bottom: false, right: false },
    Grip { top: true, left: false, bottom: false, right: true },
    Grip { top: false, left: false, bottom: false, right: true },
    Grip { top: false, left: false, bottom: true, right: true },
    Grip { top: false, left: false, bottom: true, right: false },
    Grip { top: false, left: true, bottom: true, right: false },
    Grip { top: false, left: true, bottom: false, right: false },
];

struct Drag {
    id: String,
    grip: Grip,
    /// The mouse at the start, in points.
    from: [f32; 2],
    /// The rect at the start.
    start: [i16; 4],
    moved: bool,
}

struct Typing {
    id: String,
    /// Focus the input on its first frame.
    fresh: bool,
}

/// The editing's UI-only state. The text fields' buffer is the app's
/// (`app::ui_screens::edit::TextDraft`), so Save, Undo and a close see
/// what is typed.
#[derive(Default)]
pub struct EditUi {
    drag: Option<Drag>,
    typing: Option<Typing>,
    /// The widget whose row of the widget list is under the mouse: lit in
    /// the picture.
    pub list_hot: Option<String>,
}

/// Whether the sink takes a rect for `w` with a new size (the handles).
fn resizable(sink: Sink, w: &Widget) -> bool {
    match sink {
        Sink::Ours => !w.id.starts_with("row."),
        Sink::Retail => w.id.starts_with("text.") || w.id.starts_with("button."),
    }
}

/// A handle's centre in UI pixels (top left origin).
fn handle_at(g: Grip, px: [i32; 4]) -> [f32; 2] {
    let [x, y, w, h] = px.map(|v| v as f32);
    let hx = if g.left {
        x
    } else if g.right {
        x + w
    } else {
        x + w / 2.0
    };
    let hy = if g.top {
        y
    } else if g.bottom {
        y + h
    } else {
        y + h / 2.0
    };
    [hx, hy]
}

/// `start` with the grip's edges moved by `dx`, `dy` units (Y up).
fn moved(start: [i16; 4], g: Grip, dx: i32, dy: i32) -> [i32; 4] {
    let [t, l, b, r] = start.map(i32::from);
    let mut out = [t, l, b, r];
    if g.is_body() {
        return [t + dy, l + dx, b + dy, r + dx];
    }
    if g.top {
        out[0] = (t + dy).max(b);
    }
    if g.bottom {
        out[2] = (b + dy).min(t);
    }
    if g.left {
        out[1] = (l + dx).min(r);
    }
    if g.right {
        out[3] = (r + dx).max(l);
    }
    out
}

/// The nearest of `targets` to any of `ours` within [`SNAP`]: the shift
/// that lands on it.
fn snap_axis(ours: &[i32], targets: &[i32]) -> i32 {
    let mut best: Option<i32> = None;
    for &o in ours {
        for &t in targets {
            let d = t - o;
            if d.abs() <= SNAP && best.is_none_or(|b| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    best.unwrap_or(0)
}

/// `r` snapped to the other widgets' edges and centres (and the screen's
/// centre lines): a body moves whole, a handle moves its own edges.
fn snapped(r: [i32; 4], g: Grip, id: &str, view: &View) -> [i32; 4] {
    let mut xs = vec![0];
    let mut ys = vec![0];
    for w in view.widgets.iter().filter(|w| w.id != id && w.alpha != 0) {
        let [t, l, b, rr] = w.rect.map(i32::from);
        xs.extend([l, rr, (l + rr) / 2]);
        ys.extend([t, b, (t + b) / 2]);
    }
    let [t, l, b, rr] = r;
    if g.is_body() {
        let dx = snap_axis(&[l, rr, (l + rr) / 2], &xs);
        let dy = snap_axis(&[t, b, (t + b) / 2], &ys);
        return [t + dy, l + dx, b + dy, rr + dx];
    }
    let mut out = r;
    if g.left {
        out[1] += snap_axis(&[l], &xs);
    }
    if g.right {
        out[3] += snap_axis(&[rr], &xs);
    }
    if g.top {
        out[0] += snap_axis(&[t], &ys);
    }
    if g.bottom {
        out[2] += snap_axis(&[b], &ys);
    }
    out
}

/// How the Selected rectangle's four edge fields lay out in `avail`: two
/// a row while each field, beside its `name_w` label, is at least
/// `needed` wide, else one a row; and each field's width.
fn rect_fields(avail: f32, name_w: f32, needed: f32, gap: f32) -> (bool, f32) {
    let half = ((avail - gap) * 0.5 - name_w).floor();
    if half >= needed { (true, half) } else { (false, (avail - name_w).floor().max(1.0)) }
}

fn clamp16(r: [i32; 4]) -> [i16; 4] {
    r.map(|v| v.clamp(i16::MIN.into(), i16::MAX.into()) as i16)
}

/// The topmost visible widget at UI pixel `px`.
fn hit(view: &View, px: [f32; 2]) -> Option<String> {
    view.widgets
        .iter()
        .rev()
        .filter(|w| w.alpha != 0)
        .find(|w| {
            let [x, y, wd, h] = w.pixels().map(|v| v as f32);
            px[0] >= x && px[0] < x + wd && px[1] >= y && px[1] < y + h
        })
        .map(|w| w.id.clone())
}

/// The picture's editing, after it is drawn: `origin` and `zoom` place it,
/// `hovered` says the mouse is over it.
pub fn canvas(
    ui: &Ui,
    app: &mut App,
    st: &mut EditUi,
    origin: [f32; 2],
    zoom: f32,
    hovered: bool,
    actions: &mut Vec<Action>,
) {
    let Some(sink) = app.ui_screens.pick.as_ref().map(Sink::of) else {
        return;
    };
    let Some(view) = app.ui_screens.edit_view().cloned() else {
        return;
    };
    let selected = app.ui_screens.edit.selected.clone();
    let at = |px: [f32; 2]| [origin[0] + px[0] * zoom, origin[1] + px[1] * zoom];
    let dl = ui.get_window_draw_list();
    let m = ui.io().mouse_pos();
    let px = [(m[0] - origin[0]) / zoom, (m[1] - origin[1]) / zoom];
    let sel = selected.as_deref().and_then(|id| view.widget(id));

    // The list's hovered row, and the selection with its handles.
    if let Some(w) = st.list_hot.as_deref().and_then(|id| view.widget(id)) {
        let [x, y, wd, h] = w.pixels().map(|v| v as f32);
        dl.add_rect(at([x, y]), at([x + wd, y + h]), theme::WIDGET_FOCUS)
            .thickness(3.0)
            .build();
    }
    let handles: Vec<(Grip, [f32; 2])> = match sel {
        Some(w) if resizable(sink, w) => HANDLES
            .iter()
            .map(|g| (*g, at(handle_at(*g, w.pixels()))))
            .collect(),
        _ => Vec::new(),
    };
    if let Some(w) = sel {
        let [x, y, wd, h] = w.pixels().map(|v| v as f32);
        dl.add_rect(at([x, y]), at([x + wd, y + h]), theme::ACCENT)
            .thickness(2.0)
            .build();
        for (_, c) in &handles {
            dl.add_rect(
                [c[0] - HANDLE, c[1] - HANDLE],
                [c[0] + HANDLE, c[1] + HANDLE],
                theme::ACCENT,
            )
            .filled(true)
            .build();
        }
    }

    // Press: a handle of the selection, else the widget under the mouse.
    if hovered && st.typing.is_none() && ui.is_mouse_clicked(MouseButton::Left) {
        actions.push(Action::UiEdit(EditAction::Seal));
        let grip = handles
            .iter()
            .find(|(_, c)| (m[0] - c[0]).abs() <= HANDLE + 1.0 && (m[1] - c[1]).abs() <= HANDLE + 1.0)
            .map(|(g, _)| *g);
        match (grip, sel) {
            (Some(grip), Some(w)) => {
                st.drag = Some(Drag {
                    id: w.id.clone(),
                    grip,
                    from: m,
                    start: w.rect,
                    moved: false,
                });
            }
            _ => {
                let id = hit(&view, px);
                if id != selected {
                    actions.push(Action::UiEdit(EditAction::Select(id.clone())));
                }
                st.drag = id.and_then(|id| {
                    let w = view.widget(&id)?;
                    Some(Drag {
                        id,
                        grip: Grip::BODY,
                        from: m,
                        start: w.rect,
                        moved: false,
                    })
                });
            }
        }
    }
    // Double-click a text: type over it (its field is the inspector's
    // too, so it selects the widget).
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
        if let Some(w) = hit(&view, px).and_then(|id| view.widget(&id).cloned())
            && matches!(w.kind, Kind::Text { .. })
        {
            st.drag = None;
            if selected.as_deref() != Some(w.id.as_str()) {
                actions.push(Action::UiEdit(EditAction::Select(Some(w.id.clone()))));
            }
            st.typing = Some(Typing {
                id: w.id.clone(),
                fresh: true,
            });
        }
    }
    // Drag: the rect from its start, snapped unless Shift is held.
    if let Some(d) = &mut st.drag {
        if ui.is_mouse_down(MouseButton::Left) {
            let dx = ((m[0] - d.from[0]) / zoom).round() as i32;
            let dy = (-(m[1] - d.from[1]) / zoom).round() as i32;
            if dx != 0 || dy != 0 || d.moved {
                let mut r = moved(d.start, d.grip, dx, dy);
                if !ui.io().key_shift() {
                    r = snapped(r, d.grip, &d.id, &view);
                }
                let r = clamp16(r);
                let now = view.widget(&d.id).map(|w| w.rect);
                if now != Some(r) {
                    actions.push(Action::UiEdit(EditAction::SetRect {
                        id: d.id.clone(),
                        rect: r,
                        merge: d.moved,
                    }));
                    d.moved = true;
                }
            }
        } else {
            if d.moved {
                actions.push(Action::UiEdit(EditAction::Seal));
            }
            st.drag = None;
        }
    }
    // Arrow keys nudge the selection: 1 unit, 10 with Shift.
    if st.typing.is_none()
        && let Some(id) = selected.clone()
        && ui.is_window_focused()
        && !ui.io().want_text_input()
    {
        let step = if ui.io().key_shift() { 10 } else { 1 };
        let nudge = [
            (Key::LeftArrow, -step, 0),
            (Key::RightArrow, step, 0),
            (Key::UpArrow, 0, step),
            (Key::DownArrow, 0, -step),
        ];
        for (key, dx, dy) in nudge {
            if ui.is_key_pressed_with_repeat(key, true) {
                actions.push(Action::UiEdit(EditAction::Move {
                    id: id.clone(),
                    dx,
                    dy,
                    merge: true,
                }));
            }
        }
        if ui.is_key_pressed(Key::Escape) {
            actions.push(Action::UiEdit(EditAction::Select(None)));
        }
    }
    // The text being typed, in an input over its rect: Enter or letting
    // go makes it an edit, Escape puts the widget's text back.
    if let Some(t) = &mut st.typing {
        let Some(w) = view.widget(&t.id) else {
            st.typing = None;
            return;
        };
        let Kind::Text { text, .. } = &w.kind else {
            st.typing = None;
            return;
        };
        let Some(pick) = app.ui_screens.pick.clone() else {
            return;
        };
        let [x, y, wd, _] = w.pixels().map(|v| v as f32);
        ui.set_cursor_screen_pos(at([x, y]));
        ui.set_next_item_width((wd * zoom).max(80.0));
        if t.fresh {
            ui.set_keyboard_focus_here();
        }
        let field = app.ui_screens.edit.text_field(&pick, &t.id, text);
        let done = ui
            .input_text(format!("##ui-inline-text-{}", field.generation), &mut field.text)
            .enter_returns_true(true)
            .auto_select_all(true)
            .build();
        let fresh = std::mem::replace(&mut t.fresh, false);
        if let Some(a) = text_field_done(ui, done, !fresh) {
            actions.push(Action::UiEdit(a));
            st.typing = None;
        }
    }
}

/// What a text field's frame ends with: Escape drops the typed text
/// (`EditAction::DropText`), Enter or letting go of the field makes it an
/// edit (`EditAction::CommitText`). `entered` is the input's Enter;
/// `settled` is false on the field's first frame, before it takes focus.
fn text_field_done(ui: &Ui, entered: bool, settled: bool) -> Option<EditAction> {
    if ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape) {
        Some(EditAction::DropText)
    } else if entered || (settled && ui.is_item_deactivated()) {
        Some(EditAction::CommitText)
    } else {
        None
    }
}

/// The inspector's **Selected** section: the widget's id and kind, its
/// rect as numbers, its text, what can't be edited read-only, and the
/// copy, revert and save buttons.
pub fn selected(
    ui: &Ui,
    app: &mut App,
    fonts: &Fonts,
    actions: &mut Vec<Action>,
) {
    let heading = |t: &str| {
        let f = ui.push_font(fonts.bold);
        ui.text(t);
        f.pop();
    };
    heading("Selected");
    let Some(sink) = app.ui_screens.pick.as_ref().map(Sink::of) else {
        ui.text_disabled("Pick a screen.");
        return;
    };
    let id = app.ui_screens.edit.selected.clone();
    let w = id.as_deref().and_then(|id| app.ui_screens.edit_widget(id).ok());
    match &w {
        None => ui.text_disabled("Click a widget in the picture to select it."),
        Some(w) => {
            ui.text(format!("{}  ({:?}, alpha {})", w.id, w.layer, w.alpha));
            let mut r = w.rect.map(i32::from);
            let before = r;
            // Two edges a row while each field's text keeps room for a
            // signed five-digit value beside its steppers, else one a row:
            // a clipped coordinate would read as another valid number.
            let names = ["Top", "Left", "Bottom", "Right"];
            let space = theme::space();
            let name_w = names.iter().map(|n| ui.calc_text_size(n)[0]).fold(0.0, f32::max) + space.item_inner_spacing[0];
            let steppers = 2.0 * (ui.frame_height() + space.item_inner_spacing[0]);
            let needed = ui.calc_text_size("-00000")[0] + 2.0 * space.frame_padding[0] + steppers;
            let (pairs, field_w) = rect_fields(ui.content_region_avail()[0], name_w, needed, space.item_spacing[0]);
            for (i, name) in names.iter().enumerate() {
                ui.set_next_item_width(field_w);
                ui.input_int(format!("{name}##ui-sel-{name}"), &mut r[i]);
                if pairs && i % 2 == 0 {
                    ui.same_line();
                }
            }
            if r != before {
                actions.push(Action::UiEdit(EditAction::SetRect {
                    id: w.id.clone(),
                    rect: clamp16(r),
                    merge: true,
                }));
            }
            if let Kind::Text {
                text,
                font,
                justify,
                colour,
            } = &w.kind
            {
                // Bound to this screen's widget: another screen's widget
                // of the same id is another field.
                if let Some(pick) = app.ui_screens.pick.clone() {
                    let field = app.ui_screens.edit.text_field(&pick, &w.id, text);
                    ui.set_next_item_width(-1.0);
                    let entered = ui
                        .input_text(format!("##ui-sel-text-{}", field.generation), &mut field.text)
                        .enter_returns_true(true)
                        .build();
                    if let Some(a) = text_field_done(ui, entered, true) {
                        actions.push(Action::UiEdit(a));
                    }
                }
                ui.text_disabled(format!(
                    "font {font}, {justify:?}, colour {colour:?} (from the component)"
                ));
            }
            // Each pair of commands wraps rather than cut at the edge.
            let (copy, revert) = controls::action_group(ui, |row| {
                let copy = row.button(&format!("{} Copy JSON", icon::COPY), ButtonKind::Secondary);
                (copy, row.button(&format!("{} Revert widget", icon::UNDO), ButtonKind::Danger))
            });
            if copy && let Some(json) = app.ui_screens.edit_widget_json(&w.id) {
                let text = serde_json::to_string_pretty(&json).unwrap_or_default();
                crate::ui::console::copy_text(ui, &text);
            }
            if revert {
                actions.push(Action::UiEdit(EditAction::Revert(Some(w.id.clone()))));
            }
            // A picture: the Generate window on the bitmap image it draws.
            if matches!(w.kind, Kind::Art { .. })
                && let Some((bitmap, image)) = app.ui_screens.widget_bitmap(&w.id)
            {
                let (generate, new_image) = controls::action_group(ui, |row| {
                    let generate = row.button(&format!("{} Generate image…##ui-sel-generate", icon::ZAP), ButtonKind::Secondary);
                    row.ui().set_item_tooltip(format!("Make a new picture for {bitmap} image {image}"));
                    let new_image = row.button(&format!("{} New image…##ui-sel-new-image", icon::PLUS), ButtonKind::Secondary);
                    row.ui().set_item_tooltip(format!(
                        "Add an image to {bitmap}, the size and format of image {image}, and generate into it"
                    ));
                    (generate, new_image)
                });
                if generate {
                    actions.push(Action::Image(ImageAction::Open { bitmap: bitmap.clone(), image }));
                }
                if new_image {
                    actions.push(Action::Image(ImageAction::NewSlot {
                        bitmap: bitmap.clone(),
                        like: image,
                    }));
                }
                bitmap_images(ui, app, &bitmap, image);
            }
            if sink == Sink::Retail {
                // Tag edits past a rect (app::ui_screens::edit::retail_tag);
                // a refusal names the owner in the log.
                let (hide, duplicate) = controls::action_group(ui, |row| {
                    let hide = row.button("Hide##ui-sel-hide", ButtonKind::Secondary);
                    (hide, row.button("Duplicate##ui-sel-duplicate", ButtonKind::Secondary))
                });
                if hide {
                    actions.push(Action::UiEdit(EditAction::Hide { id: w.id.clone() }));
                }
                if duplicate {
                    actions.push(Action::UiEdit(EditAction::Duplicate { id: w.id.clone() }));
                }
            }
        }
    }
    let save = match sink {
        Sink::Ours => match app.ui_screens.edit.dirty_screens().len() {
            n if n > 1 => format!("Save {n} screen files"),
            _ => "Save screen files".to_owned(),
        },
        Sink::Retail => "Save map".to_owned(),
    };
    // Off, with why, when there is no checkout to write into: the edits
    // stay in memory.
    let save_off = app.ui_save_off();
    // Revert and Save wrap rather than cut at the inspector's edge.
    let (revert, saved) = controls::action_group(ui, |row| {
        let revert = row.button(&format!("{} Revert screen", icon::UNDO), ButtonKind::Danger);
        (revert, row.action_off(&format!("{} {save}", icon::SAVE), "ui-sel-save", save_off))
    });
    if revert {
        actions.push(Action::UiEdit(EditAction::Revert(None)));
    }
    if saved {
        actions.push(Action::UiEdit(EditAction::Save));
    }
    match sink {
        Sink::Ours => {
            let ours = &app.ui_screens.edit.ours;
            match ours.checkout_path() {
                // The checkout-relative folder; the whole path on hover.
                Some(c) => {
                    let dir = crate::app::ui_screens::edit::ours::SCREENS_DIR;
                    controls::note(ui, &format!("Saves into {dir}"), None);
                    if ui.is_item_hovered() {
                        ui.set_item_tooltip(c.join(dir).display().to_string());
                    }
                }
                None => controls::note(ui, "no checkout found: edits stay in memory; Save needs ick started from an h2recomp checkout", None),
            }
            let changed = ours.changed_on_disk();
            if !changed.is_empty() {
                controls::note(
                    ui,
                    &format!(
                        "changed on disk since: {} (Save overwrites, Revert screen takes the disk's)",
                        changed.join(", ")
                    ),
                    Some(theme::WARN),
                );
            }
        }
        Sink::Retail => {
            use crate::app::{Pick, ui_screens::ingame::SHARED_MAP};
            let map = match app.ui_screens.pick.clone() {
                Some(Pick::Retail { tag, .. }) => app.ui_screens.map_of(&tag),
                _ => String::new(),
            };
            let text = if map == SHARED_MAP {
                "An in-game screen, as shared.map has it. Every level has its own copy: open the level to edit that one.".to_owned()
            } else {
                format!("Retail edits are tag edits of {map}.map: they save with the map.")
            };
            controls::note(ui, &text, None);
        }
    }
    // A save's refusal leaves its edits in memory; an edit's left nothing.
    if let Some(e) = &app.ui_screens.edit.last_error {
        let title = if app.ui_screens.edit.last_error_saving {
            "Not saved: the edits stay in memory"
        } else {
            "The edit was not made"
        };
        crate::ui::states::failed(ui, title, e);
    }
}

/// The element list: each widget of the screen shown with its text, its
/// top left in UI units and the bitmap it draws
/// (`app::ui_screens::menu::Element`); hover lights it in the picture,
/// click selects it. A retail screen's model scenes follow, each with a
/// switch that shows it in the 3D scene (docs/apps/studio/main-menu.md).
pub fn widget_list(ui: &Ui, app: &mut App, st: &mut EditUi, actions: &mut Vec<Action>) {
    use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, TableFlags, TableRowFlags};
    st.list_hot = None;
    let elements = app.ui_screens.menu_elements();
    if elements.is_empty() {
        ui.text_disabled("Nothing drawn.");
        return;
    }
    let selected = app.ui_screens.edit.selected.clone();
    let flags = theme::table_flags().flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X);
    // Two-line rows in two columns, so a narrow inspector keeps every
    // ID: the element (cut in the middle, whole on hover) over its top
    // left, and its text over the bitmap it draws.
    if let Some(_table) = ui.begin_table_with_flags("##ui-elements", 2, flags) {
        ui.table_setup_column("Element", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Shows", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.2)));
        let head = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
        theme::table_head(ui, &[]);
        drop(head);
        let row_h = 2.0 * ui.text_line_height_with_spacing();
        for e in &elements {
            ui.table_next_row_with_flags(TableRowFlags::NONE, row_h);
            ui.table_next_column();
            let label = if e.alpha == 0 { format!("{} (hidden)", e.id) } else { e.id.clone() };
            let shown = theme::fit_middle(ui, &label, ui.content_region_avail()[0]);
            if ui
                .selectable_config(format!("{shown}##ui-w-{}", e.id))
                .selected(selected.as_deref() == Some(e.id.as_str()))
                .build()
            {
                actions.push(Action::UiEdit(EditAction::Select(Some(e.id.clone()))));
            }
            if ui.is_item_hovered() {
                st.list_hot = Some(e.id.clone());
            }
            if shown != label {
                ui.set_item_tooltip(&label);
            }
            let [x, y] = e.position();
            ui.text_disabled(format!("{x}, {y}"));
            ui.set_item_tooltip(format!("top left {x}, {y}; size {} by {} UI units", e.size()[0], e.size()[1]));
            ui.table_next_column();
            let text = e.text.as_deref().unwrap_or("");
            let room = ui.content_region_avail()[0];
            ui.text(controls::fit_text(ui, text, room));
            if !text.is_empty() {
                ui.set_item_tooltip(text);
            }
            if let Some((tag, image)) = &e.bitmap {
                let name = tag.rsplit('\\').next().unwrap_or(tag);
                ui.text_disabled(controls::fit_text(ui, &format!("{name} #{image}"), room));
                ui.set_item_tooltip(format!("{tag}, image {image}"));
            }
        }
    }
    let Some(extras) = app.ui_screens.menu_extras().cloned() else {
        return;
    };
    ui.spacing();
    if extras.scenes.is_empty() {
        ui.text_disabled("No model scenes on this screen.");
    }
    let pane: Vec<_> = extras.shown_scenes().cloned().collect();
    let on = app.ui_screens.has_scene();
    for s in &extras.scenes {
        let [top, left, bottom, right] = s.viewport;
        let label = format!("{} scene.{} (pane {})", icon::MOUNTAIN, s.index, s.pane);
        match pane.iter().position(|p| p == s).filter(|_| on) {
            Some(i) => {
                let mut shown = app.ui_screens.scene.shown(&extras.tag, &pane, i);
                if theme::checkbox(ui, &label, &mut shown) {
                    app.ui_screens.show_scene(s.index, shown);
                }
                if let Some(why) = app.ui_screens.scene.model_error(s).filter(|_| shown) {
                    ui.text_colored(theme::WARN, controls::fit_text(ui, why, ui.content_region_avail()[0]));
                    ui.set_item_tooltip(why);
                }
            }
            None => ui.text(&label),
        }
        ui.text_disabled(format!(
            "objects {}; camera {:.2}, {:.2}, {:.2}; fov {:.1}; viewport {top}, {left}, {bottom}, {right}",
            if s.objects.is_empty() { "none".to_owned() } else { s.objects.join(", ") },
            s.camera[0],
            s.camera[1],
            s.camera[2],
            s.fov,
        ));
    }
    if !extras.scenes.is_empty() {
        ui.text_disabled(if on {
            "Characters stand at rest in Studio's portrait light. The game poses and lights them by script."
        } else {
            "Rects outlines a scene's viewport. 3D scene draws its characters."
        });
    }
    if !extras.background.is_empty() {
        ui.text_disabled(format!(
            "Under it: the game shell background ({} bitmaps) and the menu's level{}.",
            extras.background.len(),
            if on { "" } else { " (turn on 3D scene)" }
        ));
    }
}

/// The images and sequences of a picture's bitmap in the map open in
/// Studio, added ones marked: what a widget or a doc's icon can show by
/// index once the map is saved.
fn bitmap_images(ui: &Ui, app: &mut App, bitmap: &str, shown: usize) {
    let Ok(tag) = app.resolve_bitmap(bitmap) else {
        return;
    };
    let Some(open) = app.textures.open.get(&tag) else {
        return;
    };
    let added: Vec<usize> = open
        .images
        .iter()
        .filter(|i| i.added.is_some())
        .map(|i| i.index)
        .collect();
    ui.text_disabled(format!(
        "Shows image {shown} of {}{}",
        open.images.len(),
        if added.is_empty() {
            String::new()
        } else {
            format!("; added in ick: {added:?}")
        }
    ));
    for s in open.sequences() {
        let label = if s.label.is_empty() { "(no label)" } else { s.label.as_str() };
        ui.text_disabled(format!(
            "Sequence {} {label}: images {} to {}{}",
            s.index,
            s.first,
            i32::from(s.first) + i32::from(s.count) - 1,
            if s.added { " (added)" } else { "" }
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_fields_go_one_a_row_before_a_digit_is_hidden() {
        // Wide: two a row, each the half its label leaves.
        assert_eq!(rect_fields(400.0, 50.0, 110.0, 6.0), (true, 147.0));
        // Too narrow for two whole values: one a row, the whole width.
        assert_eq!(rect_fields(300.0, 50.0, 110.0, 6.0), (false, 250.0));
    }

    #[test]
    fn a_body_moves_whole_and_a_handle_its_edges() {
        // A rect as [top, left, bottom, right]: built from its edges so
        // the theme test doesn't take it for a colour.
        let (top, left, bottom, side): (i32, i32, i32, i32) = (100, -50, 80, 50);
        let r = [top, left, bottom, side].map(|v| v as i16);
        assert_eq!(moved(r, Grip::BODY, 3, -2), [top - 2, left + 3, bottom - 2, side + 3]);
        assert_eq!(moved(r, HANDLES[3], 10, 5), [top, left, bottom, side + 10]);
        // An edge stops at its opposite.
        assert_eq!(moved(r, HANDLES[1], 0, -40), [bottom, left, bottom, side]);
        assert_eq!(moved(r, HANDLES[6], -5, -5), [top, left - 5, bottom - 5, side]);
    }

    #[test]
    fn snapping_lands_on_near_edges_and_centres_only() {
        assert_eq!(snap_axis(&[10, 50], &[0, 13, 200]), 3);
        assert_eq!(snap_axis(&[10], &[20]), 0);
        assert_eq!(snap_axis(&[10, 52], &[13, 51]), -1);
        // Pixels as [left, top, width, height], built from parts so the
        // theme test doesn't take them for a colour.
        let (x, y, w, h) = (10, 20, 100, 40);
        let px = [x, y, w, h];
        assert_eq!(handle_at(HANDLES[3], px), [110.0, 40.0]);
        assert_eq!(handle_at(HANDLES[0], px), [10.0, 20.0]);
    }
}
