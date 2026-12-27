//! The HUD tool's windows: the map, its HUDs and the HUD's widgets in the
//! outliner; the HUD drawn at 640 by 480 with the HUD frame, the widgets'
//! rectangles and the state it is drawn at in the centre; the selected
//! widget's fields, the checks, the HUDs drawn with it, the placement rules
//! and the save in the inspector. State lives in [`crate::app::HudTool`]
//! and [`hud_edit::HudSession`]; everything goes back as [`Action`]s.
//!
//! The selected widget's fields ([`properties`]) are the studio's generic
//! field panel ([`crate::fields::panel`]) over the widget's element, named
//! by the `nhdt` definition (`tag-defs-data/defs/nhdt.txt`); its writes come
//! back as [`Action::HudWrite`], so the HUD tool keeps one history and one
//! save. Fields the panel cannot edit (bytes the schema types as a raw
//! pointer or size: the text justification) keep a row from
//! `hud_edit::layout`'s field tables.

use std::path::PathBuf;

use dear_imgui_rs::{MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use editor_core::map_groups::MapGroup;

use hud_edit::checks::Severity;
use hud_edit::layout::{Field, Kind, Mode};
use hud_edit::place::{self, Proof};
use hud_edit::state::{self, Grenade, Source};
use hud_edit::{HudState, Value, WidgetKey, WidgetKind};

use tags::registry::Kind as RegKind;

use crate::app::map_cards::MapEntry;
use crate::app::image_gen::ImageAction;
use crate::app::{Action, App, HudTool, TagAction};
use crate::fields::{self, PanelState};
use crate::app::panel_state::{Panel, State};
use crate::ui::kit::tips;
use crate::ui::states;
use crate::theme::{self, Fonts, ValueBar, icon};
use crate::ui::controls::{self, Mark, ToolItem};
use crate::viewport::Gpu;

use super::map_list;


struct Texture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    rev: u64,
}

/// A drag in progress: the widget, the mouse and its offset at the start.
#[derive(Clone, Copy)]
struct Drag {
    key: WidgetKey,
    from: [f32; 2],
    offset: (i16, i16),
    moved: bool,
}

/// The tool's UI-only state.
#[derive(Default)]
pub struct HudUi {
    texture: Option<Texture>,
    /// Where the last frame showed the picture: top left in points, and
    /// points per HUD pixel.
    pub shown: Option<([f32; 2], f32)>,
    drag: Option<Drag>,
    /// The generic field panel's state for the selected widget.
    panel: PanelState,
    /// The finding under the mouse: its widgets light up.
    hot: Option<usize>,
    filter: String,
    /// The filter over the HUD and widget lists.
    list_filter: String,
    /// The state panel's height under the picture last frame: Fit leaves
    /// it in view.
    state_h: f32,
}

/// The HUD's picture, in its pixels.
const PICTURE: [f32; 2] = [640.0, 480.0];

/// The outliner: the map open (a combo of the source's maps and the
/// packages, so the lists below keep the height), the open map's HUDs by
/// who uses them, and the HUD's widgets.
pub fn tree(ui: &Ui, app: &mut App, st: &mut HudUi, fonts: &Fonts, actions: &mut Vec<Action>) {
    let target = app.hud.session.as_mut().map(|session| session.map_mut().header().name.clone());
    let no_map = target.as_ref().is_none_or(String::is_empty);
    let clicked = {
        let _disabled = theme::off_if(ui, no_map, "Choose a map below for the HUD tag");
        tips::told(ui, super::controls::picker(ui, "New HUD tag", "new-hud-tag"), "Starts a HUD tag in a package of yours, for the map chosen below")
    };
    if clicked && let Some(map) = target {
        super::new_tag::open(app, crate::app::assets::NewTagScope::Hud(map));
    }
    let opened = app.hud.opened.clone();
    let shown = opened.clone().unwrap_or_else(|| "Choose a map".to_owned());
    if let Some(_combo) = tips::told(ui, crate::theme::combo(ui, "##hud-map-combo", &format!("{}  {shown}", icon::MAP), ui.content_region_avail()[0]), "Map: whose HUD is shown and changed here") {
        ui.set_next_item_width(-1.0);
        tips::told(ui, ui.input_text("##hud-filter", &mut st.filter).hint(format!("{} filter maps", icon::SEARCH)).build(), "Filter: shows only the maps with these letters in their name");
        let filter = st.filter.to_lowercase();
        let keep = |s: &str| filter.is_empty() || s.to_lowercase().contains(&filter);
        if app.maps().is_empty() && app.packages().is_empty() {
            ui.text_disabled("Open a disc, a map or a folder of maps (File > Open).");
        }
        let mut entries = app.halo2_map_entries();
        let shared = MapEntry::take_shared(&mut entries);
        let mut last = None;
        let draw_source = |entries: &[MapEntry<'_>],
                           last: &mut Option<MapGroup>,
                           actions: &mut Vec<Action>| {
            for entry in entries {
                let name = entry.stem;
                let label = &*entry.label;
                if !keep(name) && !keep(label) {
                    continue;
                }
                map_list::section(ui, last, entry.group);
                let glyph = map_list::map_icon(entry.group);
                if tips::told(ui, ui.selectable_config(format!("{glyph}  {label}##hud-map-{name}")).selected(opened.as_deref() == Some(name)).build(), format!("{label}: opens this map's HUD"))
                {
                    actions.push(Action::HudOpenMap(name.to_owned()));
                }
            }
        };
        draw_source(&entries, &mut last, actions);
        for entry in app.packages() {
            let label = entry.label();
            if !keep(&label) {
                continue;
            }
            let group = entry.map_group();
            map_list::section(ui, &mut last, group);
            let key = entry.key();
            let glyph = map_list::map_icon(group);
            if tips::told(ui, ui.selectable_config(format!("{glyph}  {label}##hud-pkg-{key}")).selected(opened.as_deref() == Some(label.as_str())).build(), format!("{label}: opens the HUD in this package"))
            {
                actions.push(Action::HudOpenPackage(key));
            }
        }
        draw_source(&shared, &mut last, actions);
    }
    if app.hud.session.is_some() {
        ui.separator();
        contents(ui, app, st, fonts, actions);
    }
}

/// The current map's HUD definitions and their widgets, shared by both layouts.
pub(super) fn contents(ui: &Ui, app: &App, st: &mut HudUi, fonts: &Fonts, actions: &mut Vec<Action>) {
    let Some(s) = app.hud.session.as_ref() else {
        return;
    };
    ui.set_next_item_width(-1.0);
    tips::told(ui, ui.input_text("##hud-list-filter", &mut st.list_filter).hint(format!("{} Filter HUDs and widgets", icon::SEARCH)).build(), "Filter: shows only the HUDs and widgets with these letters in their name");
    let needle = st.list_filter.to_lowercase();
    let keep = |name: &str| needle.is_empty() || name.to_lowercase().contains(&needle);
    let current = s.current;
    let edited = s.edited();
    let bold = ui.push_font(fonts.bold);
    let huds_open = theme::fold(ui, "HUDs##hud-huds-header", true);
    bold.pop();
    if huds_open {
        let mut last = "";
        for e in s.huds.iter().filter(|e| keep(&e.name)) {
            if e.category() != last {
                last = e.category();
                ui.text_disabled(last);
            }
            let short = crate::app::tag_tree::leaf(&e.name);
            let mark = if edited.contains(&e.id) { "  *" } else { "" };
            if ui
                .selectable_config(format!("{short}{mark}##hud-{}", e.id.0))
                .selected(current == Some(e.id))
                .build()
            {
                actions.push(Action::HudPick(e.id));
            }
            let owners: Vec<String> =
                e.owners.iter().map(|o| format!("{} ({})", o.name, o.at)).collect();
            tips::says(ui, format!(
                "{}: {}",
                e.name,
                if owners.is_empty() {
                    "named by no biped, vehicle, weapon or globals".to_owned()
                } else {
                    format!("named by: {}", owners.join(", "))
                }
            ));
        }
    }
    let Some(hud) = s.hud() else { return };
    let selected = app.hud.selected;
    let bold = ui.push_font(fonts.bold);
    let widgets_open = theme::fold(ui, "Widgets##hud-widgets-header", true);
    bold.pop();
    if widgets_open {
        for w in hud.widgets.iter().filter(|w| keep(&w.name)) {
            let kind = match w.key.kind {
                WidgetKind::Bitmap => icon::BOX,
                WidgetKind::Text => icon::FILE,
            };
            let mark = if w.is_dirty() { "  *" } else { "" };
            if tips::told(ui, ui.selectable_config(format!("{kind}  {}{mark}##hud-w-{:?}-{}", w.name, w.key.kind, w.key.index)).selected(selected == Some(w.key)).build(), format!("{}: picks this widget, to change its values and see its outline", w.name))
            {
                actions.push(Action::HudSelect(Some(w.key)));
            }
        }
    }
}

/// The picture with its overlays, the toolbar above it and the state below.
/// The toolbar wraps at the pane's edge; the picture is framed
/// (`controls::Framing`) in the room the toolbar and the state leave.
pub fn preview(ui: &Ui, app: &mut App, st: &mut HudUi, fonts: &Fonts, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
    let panel = app.panel_state(Panel::HudPreview);
    if panel != State::Ready {
        states::draw(ui, &panel, true);
        return;
    }
    if app.hud.session.as_ref().is_some_and(|s| s.huds.is_empty()) {
        crate::theme::empty_state(ui, icon::SLIDERS, "No HUDs in this map", "Choose another map or create a HUD tag.");
        return;
    }
    let mut state = app.hud.state.clone();
    let shown = st.shown.map_or(1.0, |(_, zoom)| zoom);
    let h = &mut app.hud;
    // Fullscreen, half and quarter screen (split screen), by their short names.
    let labels = ["Full", "Half", "Quarter"];
    let modes: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
    let at = Mode::ALL.iter().position(|m| *m == state.mode).unwrap_or(0);
    controls::action_group(ui, |row| {
        let modes_w = controls::segmented_width(row.ui(), &modes);
        if let Some(i) = row.item(modes_w, |ui| controls::segmented_tips(ui, &labels, &["The HUD of one player with the whole screen", "The HUD of two players, half a screen each", "The HUD of four players, a quarter each"], "hud-mode", at)) {
            state.mode = Mode::ALL[i];
        }
        controls::framing_items(row, "hud", &mut h.framing, shown);
        let tool = theme::control_h();
        row.item(tool, |ui| controls::icon_toggle(ui, Mark::Font(icon::BOX), "hud-rects", "Outline every widget", &mut h.show_rects));
        row.item(tool, |ui| controls::icon_toggle(ui, Mark::Font(icon::FOCUS), "hud-frame", "Draw the HUD frame", &mut h.show_frame));
    });
    if h.shot().is_none() {
        crate::theme::empty_state(ui, icon::SLIDERS, "Choose a HUD from the list", "");
        state_panel(ui, &mut state, fonts, None);
        if state != app.hud.state {
            actions.push(Action::HudState(Box::new(state)));
        }
        return;
    }
    // Fit keeps the state under the picture in view: the picture's room is
    // the pane's less the state's height last frame, at least half of it.
    let [w, hgt] = controls::picture_room(ui);
    let room = [w, (hgt - st.state_h).max(hgt * 0.5)];
    let framing = h.framing;
    let zoom = framing.scale(room, PICTURE);
    let size = [PICTURE[0] * zoom, PICTURE[1] * zoom];
    let bar = if size[0] > w { ui.clone_style().scrollbar_size() } else { 0.0 };
    crate::theme::scroll_region(ui, "##hud-canvas", [w, (size[1] + bar).min(room[1])], controls::framing_flags(framing), dear_imgui_rs::ChildFlags::NONE, "the HUD's canvas", || {
        canvas(ui, app, st, gpu, actions, zoom)
    });
    let top = ui.cursor_pos()[1];
    state_panel(ui, &mut state, fonts, app.hud.session.as_ref().and_then(|s| s.hud()));
    st.state_h = ui.cursor_pos()[1] - top;
    if state != app.hud.state {
        actions.push(Action::HudState(Box::new(state)));
    }
}

/// The picture at `zoom` with its overlays, centred in the canvas where it
/// is smaller: a click selects a widget, a drag moves it, the pointer says
/// where it is.
fn canvas(ui: &Ui, app: &mut App, st: &mut HudUi, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>, zoom: f32) {
    let h = &mut app.hud;
    let (rects, frame) = (h.show_rects, h.show_frame);
    let selected = h.selected;
    let hot: Vec<(usize, WidgetKey)> = st
        .hot
        .and_then(|i| h.shot().and_then(|s| s.findings.get(i)).map(|f| f.widgets.clone()))
        .unwrap_or_default();
    let Some(shot) = h.shot() else { return };
    let Some(texture) = upload(st, gpu, shot) else {
        states::failed(ui, "The HUD could not be drawn", "the GPU gave the preview no texture");
        return;
    };
    let size = [PICTURE[0] * zoom, PICTURE[1] * zoom];
    let [x, y] = ui.cursor_screen_pos();
    let [dx, dy] = controls::centred(controls::picture_room(ui), size);
    let origin = [x + dx, y + dy];
    ui.set_cursor_screen_pos(origin);
    ui.image(texture, size);
    let hovered = ui.is_item_hovered();
    st.shown = Some((origin, zoom));
    let at = |px: [f32; 2]| [origin[0] + px[0] * zoom, origin[1] + px[1] * zoom];
    let dl = ui.get_window_draw_list();
    let clip = dl.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let boxed = |r: place::Rect, c: [f32; 4], t: f32| {
        dl.add_rect(at([r.x0, r.y0]), at([r.x1, r.y1]), c).thickness(t).build();
    };
    if frame {
        boxed(shot.picture.frame.rect(), theme::SAFE_FRAME, 1.0);
    }
    let bad: Vec<(usize, WidgetKey)> = shot
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .flat_map(|f| f.widgets.iter().copied())
        .collect();
    for p in &shot.picture.placed {
        let Some(r) = p.rect else { continue };
        let id = (p.hud, p.key);
        if hot.contains(&id) {
            boxed(r, theme::WIDGET_ERROR, 3.0);
        } else if p.hud == 0 && selected == Some(p.key) {
            boxed(r, theme::WIDGET_FOCUS, 2.0);
        } else if bad.contains(&id) {
            boxed(r, theme::WIDGET_ERROR, 1.5);
        } else if rects && !p.shown {
            boxed(r, theme::HIDDEN_WIDGET, 1.0);
        } else if rects {
            boxed(r, if p.hud == 0 { theme::HUD_WIDGET } else { theme::OTHER_HUD }, 1.0);
        }
    }
    drop(clip);
    // Select with a click; a drag moves the widget (its offset in the
    // mode shown), one undo step per drag.
    let m = ui.io().mouse_pos();
    let px = [(m[0] - origin[0]) / zoom, (m[1] - origin[1]) / zoom];
    if hovered && ui.is_mouse_clicked(MouseButton::Left) {
        let hit = app.hud.widget_at(px);
        actions.push(Action::HudSelect(hit));
        st.drag = hit.and_then(|key| {
            Some(Drag {
                key,
                from: m,
                offset: app.hud.offset(key)?,
                moved: false,
            })
        });
    }
    if let Some(d) = &mut st.drag {
        if ui.is_mouse_down(MouseButton::Left) {
            let dx = ((m[0] - d.from[0]) / zoom).round() as i32;
            let dy = ((m[1] - d.from[1]) / zoom).round() as i32;
            let to = (
                (i32::from(d.offset.0) + dx).clamp(-32768, 32767) as i16,
                (i32::from(d.offset.1) + dy).clamp(-32768, 32767) as i16,
            );
            if app.hud.offset(d.key) != Some(to) {
                actions.push(Action::HudMove(d.key, to, d.moved));
                d.moved = true;
            }
        } else {
            // The drag's steps merged: its patch is written once, here.
            let moved = d.moved;
            st.drag = None;
            if moved {
                app.hud_sync_patches();
            }
        }
    }
    if hovered && st.drag.is_none() {
        let hit = app.hud.widget_at(px);
        let name = hit.and_then(|k| {
            app.hud.shot().and_then(|s| {
                s.picture.placed.iter().find(|p| p.hud == 0 && p.key == k).map(|p| p.name.clone())
            })
        });
        ui.tooltip_text(format!(
            "({:.0}, {:.0}){}",
            px[0],
            px[1],
            name.map(|n| format!("  {n}")).unwrap_or_default()
        ));
    }
}

/// A state bar's width.
const BAR_W: f32 = 132.0;
/// The space between two bars on one line.
const BAR_GAP: f32 = 8.0;

/// Whether a bar `w` wide fits on the line whose last item ends at
/// `prev_right`, before `right`.
fn fits(prev_right: f32, w: f32, right: f32) -> bool {
    prev_right + BAR_GAP + w <= right
}

/// Put the next item beside the last when it fits, else on its own line.
fn flow(ui: &Ui, first: &mut bool, right: f32, w: f32) {
    if *first {
        *first = false;
    } else if fits(ui.item_rect_max()[0], w, right) {
        ui.same_line_with_spacing(0.0, BAR_GAP);
    }
}

/// `v` with bit `bit` flipped.
fn flip(v: u16, bit: u32) -> u16 {
    v ^ (1u16 << (bit & 15))
}

/// A flag word as sixteen cells, bit 15 first, in nibbles; click one to
/// flip it. Whether the word changed.
fn bit_strip(ui: &Ui, id: &str, v: &mut u16) -> bool {
    let mut changed = false;
    for bit in (0..16u32).rev() {
        if bit != 15 {
            ui.same_line_with_spacing(0.0, if bit % 4 == 3 { 5.0 } else { 1.0 });
        }
        let (clicked, hovered, _) = theme::press_box(ui, &format!("##{id}-{bit}"), [11.0, 18.0]);
        let [x, y] = ui.item_rect_min();
        let on = (*v >> bit) & 1 == 1;
        let fill = match (on, hovered) {
            (true, true) => theme::ACCENT,
            (true, false) => theme::faded(theme::ACCENT, 0.7),
            (false, true) => theme::HOVER,
            (false, false) => theme::WELL,
        };
        let dl = theme::paint();
        dl.add_rect([x, y], [x + 11.0, y + 18.0], fill).rounding(theme::CONTROL_R).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [x + 10.5, y + 17.5], theme::CONTROL_BORDER).rounding(theme::CONTROL_R).build();
        tips::says(ui, format!("Bit {bit} ({:#06x})", 1u32 << bit));
        if clicked {
            *v = flip(*v, bit);
            changed = true;
        }
    }
    changed
}

/// The state the HUD is drawn at, and the inputs its widgets read: meters
/// as bars, counts as whole-number bars, the grenade and the scope as
/// small switches, the gate's words as bit strips.
fn state_panel(ui: &Ui, s: &mut HudState, fonts: &Fonts, hud: Option<&hud_edit::Hud>) {
    ui.spacing();
    theme::bold_text(ui, fonts, "State");
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut first = true;
    let pct = |ui: &Ui, first: &mut bool, id: &str, label: &str, does: &str, v: &mut f32| {
        flow(ui, first, right, BAR_W);
        let mut p = *v * 100.0;
        let bar = ValueBar { label, lo: 0.0, hi: 100.0, decimals: 0, unit: "%" };
        if tips::told(ui, controls::value_bar(ui, id, &mut p, BAR_W, bar), does) {
            *v = (p / 100.0).clamp(0.0, 1.0);
        }
    };
    pct(ui, &mut first, "hud-shield", "Shield", "How full the shield bar is drawn", &mut s.shield);
    pct(ui, &mut first, "hud-body", "Health", "How much health the body has under the shield", &mut s.body);
    pct(ui, &mut first, "hud-heat", "Heat", "How hot the weapon is. It overheats at 100", &mut s.heat);
    pct(ui, &mut first, "hud-battery", "Battery", "How much charge the weapon has left", &mut s.battery);
    let count = |ui: &Ui, first: &mut bool, id: &str, label: &str, does: &str, v: u32, hi: u32| -> Option<u32> {
        flow(ui, first, right, BAR_W);
        let mut x = v;
        tips::told(ui, controls::count_bar(ui, id, label, &mut x, 0, hi, BAR_W), does).then_some(x)
    };
    if let Some(n) = count(ui, &mut first, "hud-frags", "Frags", "How many frag grenades are carried", u32::from(s.frags), 9) {
        s.frags = n as u8;
    }
    if let Some(n) = count(ui, &mut first, "hud-plasmas", "Plasmas", "How many plasma grenades are carried", u32::from(s.plasmas), 9) {
        s.plasmas = n as u8;
    }
    if let Some(n) = count(ui, &mut first, "hud-rounds", "Loaded", "How many rounds are in the weapon", u32::from(s.rounds_loaded), 999) {
        s.rounds_loaded = n as u16;
    }
    if let Some(n) = count(ui, &mut first, "hud-magazine", "Magazine", "How many rounds are carried outside the weapon", u32::from(s.magazine), 999) {
        s.magazine = n as u16;
    }
    // The grenade in hand, the scope and the gate.
    let at = usize::from(s.grenade == Grenade::Plasma);
    if let Some(i) = controls::segmented_tips(ui, &["Frag", "Plasma"], &["Draws the HUD with a frag grenade ready to throw", "Draws the HUD with a plasma grenade ready to throw"], "hud-grenade", at) {
        s.grenade = if i == 0 { Grenade::Frag } else { Grenade::Plasma };
    }
    ui.same_line();
    controls::icon_toggle(ui, Mark::Font(icon::CROSSHAIR), "hud-zoomed", "Zoomed", &mut s.zoomed);
    ui.same_line();
    if controls::switch(ui, "Gate by state flags", "hud-gate-switch", s.gate) {
        s.gate = !s.gate;
    }
    tips::says(ui, "Show a widget only when its show flags meet the state and no hide flag does");
    states::help(
        ui,
        "hud-gate",
        "The game shows a widget when one of its four show words meets the state's word (A, B, \
         C or D) and none of its hide words does. Grenade type and zoom are set from the state \
         above. Which game state sets the other bits is mostly not known, so set those here.",
    );
    if s.gate {
        for (i, w) in s.words.iter_mut().enumerate() {
            ui.align_text_to_frame_padding();
            ui.text_disabled(["A", "B", "C", "D"][i]);
            ui.same_line_with_pos(24.0);
            bit_strip(ui, &format!("hud-word-{i}"), w);
        }
    }
    // The inputs the HUD's widgets read, with their values.
    let Some(hud) = hud else { return };
    let mut used: Vec<u8> = hud.widgets.iter().flat_map(|w| w.inputs()).filter(|i| *i != 0).collect();
    used.sort_unstable();
    used.dedup();
    if used.is_empty() || !theme::fold(ui, "Inputs##hud-inputs", false) {
        return;
    }
    for n in used {
        let (v, src) = s.input(n);
        let what = match src {
            Source::Known(name) => name.to_owned(),
            Source::Manual => "set by hand".to_owned(),
            Source::Unknown => "not known: 1 used".to_owned(),
        };
        // Inputs are fractions of a meter, or a grenade count up to 9.
        let mut x = v;
        let bar = ValueBar { label: &format!("input {n}"), lo: 0.0, hi: 10.0, decimals: 2, unit: "" };
        if tips::told(ui, controls::value_bar(ui, &format!("hud-in-{n}"), &mut x, BAR_W, bar), format!("What the game would give the widgets here: {what}")) && x.is_finite() {
            s.inputs.insert(n, x);
        }
        ui.same_line();
        ui.text_disabled(what);
        if state::input_name(n).is_none() && s.inputs.contains_key(&n) {
            ui.same_line();
            let clear = ToolItem::new(Mark::Font(icon::CLOSE), format!("hud-in-clear-{n}"), "Clear the value set by hand");
            if controls::icon_tool(ui, &clear) {
                s.inputs.remove(&n);
            }
        }
    }
}

fn upload(st: &mut HudUi, gpu: &mut Gpu<'_>, shot: &crate::app::hud::Shot) -> Option<TextureId> {
    let c = &shot.picture.canvas;
    if st.texture.is_none() {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud preview"),
            size: wgpu::Extent3d {
                width: c.width,
                height: c.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id = match gpu.renderer.register_external_texture(&view) {
            Ok(id) => id,
            Err(e) => {
                eprintln!("hud texture: {e}");
                return None;
            }
        };
        st.texture = Some(Texture {
            texture,
            id,
            rev: u64::MAX,
        });
    }
    let t = st.texture.as_mut()?;
    if t.rev != shot.rev {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &c.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * c.width),
                rows_per_image: Some(c.height),
            },
            wgpu::Extent3d {
                width: c.width,
                height: c.height,
                depth_or_array_layers: 1,
            },
        );
        t.rev = shot.rev;
    }
    Some(t.id.texture_id())
}

/// The inspector: the selected widget's fields, the checks, the HUDs drawn
/// with this one, the placement rules and their proof, and the save.
pub fn inspector(
    ui: &Ui,
    app: &mut App,
    st: &mut HudUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    if app.hud.session.as_ref().is_none_or(|s| s.current.is_none()) {
        rules(ui, fonts);
        return;
    };
    theme::bold_text(ui, fonts, "Widget");
    match app.hud.selected {
        Some(key) => properties(ui, &mut app.hud, &mut st.panel, key, actions),
        // A short line under the heading, not a block centred in the
        // room: the checks start right under it.
        None => controls::note(ui, "No widget selected: click one in the picture or the list to edit it.", None),
    }
    ui.spacing();
    ui.separator();
    theme::bold_text(ui, fonts, "Checks");
    st.hot = None;
    if let Some(shot) = app.hud.shot() {
        if shot.findings.is_empty() {
            ui.text_colored(theme::OK, format!("{} no overlaps, nothing off the screen", icon::CHECK));
        }
        for (i, f) in shot.findings.iter().enumerate() {
            let severity = match f.severity {
                Severity::Warning => crate::api::checks::Severity::Warning,
                Severity::Note => crate::api::checks::Severity::Note,
            };
            if super::problems::finding_line(ui, severity, &f.text) {
                st.hot = Some(i);
            }
        }
        let notes: Vec<String> = shot
            .picture
            .placed
            .iter()
            .filter(|p| p.hud == 0)
            .flat_map(|p| p.notes.iter().map(move |n| format!("{}: {n}", p.name)))
            .collect();
        if !notes.is_empty() {
            ui.text_disabled(notes.join("\n"));
        }
    }
    ui.spacing();
    ui.separator();
    // HUDs drawn with this one: the engine draws a unit's and its weapons'
    // together (0x1394b9).
    if theme::fold(ui, "Draw with (weapon held, vehicle seat)##hud-with", false) {
        let s = app.hud.session.as_ref().unwrap();
        let current = s.current;
        for e in s.huds.iter().filter(|e| Some(e.id) != current) {
            let on = s.with.contains(&e.id);
            let short = crate::app::tag_tree::leaf(&e.name);
            if controls::switch(ui, short, &format!("hud-with-{}", e.id.0), on) {
                actions.push(Action::HudWith(e.id, !on));
            }
            tips::says(ui, &e.name);
        }
    }
    rules(ui, fonts);
    ui.spacing();
    ui.separator();
    let edited = app.hud.session.as_ref().unwrap().edited().len();
    if edited > 0 {
        let count = crate::app::frame::plural(edited, "HUD", "HUDs");
        ui.text_disabled(format!("{} Unsaved changes in {count}", icon::ALERT));
    }
    let off = (edited == 0).then_some("No unsaved edits to write");
    if controls::action_off(ui, &format!("{} Save map as...", icon::SAVE), "hud-save-as", off)
        && let Some(p) = save_dialog(dialogs, app)
    {
        actions.push(Action::HudSaveAs(p));
    }
    if off.is_none() {
        tips::says(ui, "Save a copy of the map with the edited widget fields");
    }
}

/// The file the HUD tool's map saves to.
pub fn save_dialog(dialogs: bool, app: &App) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    let name = app
        .hud
        .session
        .as_ref()
        .map(|s| format!("{}_hud.map", s.name.split(' ').next().unwrap_or("map")))
        .unwrap_or_else(|| "hud.map".into());
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Save map with HUD edits as")
        .add_filter("Map", &["map"])
        .set_file_name(name)
        .save_file()
}

fn rules(ui: &Ui, _fonts: &Fonts) {
    if !theme::fold(ui, "Placement rules and their proof##hud-rules", false) {
        return;
    }
    for r in place::RULES {
        let c = match r.proof {
            Proof::Engine => theme::OK,
            Proof::Seen => theme::ACCENT,
            Proof::Assumed => theme::WARN,
        };
        ui.text_colored(c, r.proof.tag());
        ui.same_line();
        ui.text_wrapped(r.what);
        tips::says(ui, r.cite);
    }
    ui.text_disabled("E engine code, V seen on the disc or in a frame, D assumed (unproven).");
}

/// The selected widget's fields: the generic field panel over its element,
/// and a row of the HUD tool's own for each field the panel cannot edit.
fn properties(ui: &Ui, h: &mut HudTool, panel: &mut PanelState, key: WidgetKey, actions: &mut Vec<Action>) {
    let Some(s) = h.session.as_mut() else { return };
    let Some(hud_id) = s.current else { return };
    let Some(w) = s.hud().and_then(|hud| hud.widget(key)).cloned() else {
        ui.text_disabled("The widget is gone.");
        return;
    };
    let (mark, kind) = match key.kind {
        WidgetKind::Bitmap => (icon::BOX, "bitmap"),
        WidgetKind::Text => (icon::FILE, "text"),
    };
    controls::mark_badge(ui, Mark::Font(mark), kind, theme::ACCENT);
    ui.same_line();
    ui.text(format!("{} ({})", w.name, key.index));
    ui.text_disabled(format!("at {:#010x}{}", w.address, if w.is_dirty() { ", edited" } else { "" }));
    // The widget's element in the generic field panel (names from the
    // nhdt definition); its writes become HUD edits (undo, the dirty
    // marker and the save stay the HUD tool's).
    let block = match key.kind {
        WidgetKind::Bitmap => hud_edit::layout::ROOT_BITMAPS,
        WidgetKind::Text => hud_edit::layout::ROOT_TEXTS,
    };
    let path = [(block as u32, key.index as u32)];
    let layout = h.fields.resolve(hud_id, &path).map(|(_, l)| l);
    // The fields the panel cannot edit (the schema types their bytes as a
    // raw pointer or size, or nothing names them): the HUD tool's rows.
    let own: Vec<&Field> = key
        .kind
        .fields()
        .iter()
        .filter(|f| {
            layout.as_ref().is_none_or(|l| {
                l.fields.iter().find(|d| d.offset as usize <= f.offset && (f.offset as u32) < d.offset + d.kind.width()).is_none_or(|d| {
                    matches!(d.kind, RegKind::Raw | RegKind::RawSize { .. } | RegKind::Unknown { .. } | RegKind::Pad { .. })
                })
            })
        })
        .collect();
    if !own.is_empty() {
        theme::section(ui, "HUD fields");
        for f in own {
            let _id = ui.push_id(f.key);
            ui.align_text_to_frame_padding();
            ui.text_disabled(f.label);
            tips::says(ui, format!("{:#x}  {}", f.offset, f.proof));
            ui.same_line_with_pos(104.0);
            if let Some(v) = field(ui, s, &w, f) {
                actions.push(Action::HudSet(key, f.key.to_owned(), v, true));
            }
        }
    }
    // A bitmap widget's picture: Make on its bitmap's page (image 0
    // to start), in the map open in Studio.
    if key.kind == WidgetKind::Bitmap
        && let Some(f) = key.kind.fields().iter().find(|f| f.key == "bitmap")
        && let Value::Tag(id) = w.get_field(f)
        && id != map::TagId::NULL
    {
        let name = s.tag_name(id);
        if controls::action(ui, &format!("{} Generate image...", icon::ZAP), "hud-generate") {
            actions.push(Action::Image(ImageAction::Open { bitmap: name, image: 0 }));
        }
        tips::says(ui, "Make a new picture for this widget's bitmap from a prompt and references you pick");
    }
    theme::section(ui, "Fields");
    let mut out = Vec::new();
    fields::panel(ui, &h.fields, hud_id, &path, panel, &mut out);
    for a in out {
        match a {
            Action::Tag(TagAction::Write(w)) => actions.push(Action::HudWrite(w)),
            Action::Tag(TagAction::Block { .. }) => {
                actions.push(Action::HudRefused("a widget's blocks (effects) are edited in the Tags tool".into()))
            }
            Action::Tag(TagAction::Seal | TagAction::Select(_)) => {}
            other => actions.push(other),
        }
    }
}

/// One field's editor; the new value when it changed.
fn field(ui: &Ui, s: &mut hud_edit::HudSession, w: &hud_edit::Widget, f: &Field) -> Option<Value> {
    match (f.kind, w.get_field(f)) {
        (Kind::StringId, Value::String(v)) => {
            ui.text(s.string(v).unwrap_or_else(|| format!("{v:#x}")));
            None
        }
        (Kind::TagRef, Value::Tag(id)) => {
            let group = if f.key == "bitmap" { hud_edit::model::BITM } else { map::FourCC(*b"shad") };
            let shown = if id == map::TagId::NULL { "none".to_owned() } else { s.tag_name(id) };
            let _c = tips::told(ui, crate::theme::combo(ui, "##ref", &shown, ui.content_region_avail()[0]), format!("{}: which tag of this map the widget uses", f.key))?;
            let mut out = None;
            for (t, name) in s.tags_of(group) {
                if crate::ui::controls::option_row(ui, &name, t == id) {
                    out = Some(Value::Tag(t));
                }
            }
            out
        }
        (Kind::F32, Value::Float(v)) => {
            // Registration: a fraction of the sprite, 0 to 1.
            let mut x = v;
            let bar = ValueBar { label: "", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
            (tips::told(ui, controls::value_bar(ui, "##f", &mut x, 140.0, bar), format!("{}: a share of the picture, 0 to 1", f.key)) && x.is_finite() && x != v).then_some(Value::Float(x))
        }
        (Kind::Hex16, Value::Int(v)) => {
            let mut word = (v & 0xffff) as u16;
            (bit_strip(ui, "hud-flags", &mut word) && i64::from(word) != v).then_some(Value::Int(i64::from(word)))
        }
        (Kind::U16, Value::Int(v)) if f.key == "anchor" => anchor_pick(ui, "hud-anchor", v).filter(|n| *n != v).map(Value::Int),
        (_, Value::Int(v)) => {
            let (lo, hi) = int_range(f.kind, f.key);
            let mut x = v as f32;
            let bar = ValueBar { label: "", lo: lo as f32, hi: hi as f32, decimals: 0, unit: "" };
            if !tips::told(ui, controls::value_bar(ui, "##i", &mut x, 140.0, bar), format!("{}: a whole number, {lo} to {hi}", f.key)) || !x.is_finite() {
                return None;
            }
            let n = (x.round() as i64).clamp(lo, hi);
            (n != v).then_some(Value::Int(n))
        }
        _ => None,
    }
}

/// The whole numbers an integer field takes: its type's range, and for an
/// offset (`x0`, `y2`) the 640 by 480 screen's reach.
fn int_range(kind: Kind, key: &str) -> (i64, i64) {
    let offset = key.starts_with(['x', 'y']) && key[1..].chars().all(|c| c.is_ascii_digit());
    match kind {
        Kind::I8 => (-128, 127),
        Kind::U8 => (0, 255),
        Kind::U16 | Kind::Hex16 => (0, 65535),
        _ if offset => (-640, 640),
        _ => (-32768, 32767),
    }
}

/// The anchors, in the engine's order, and where each sits on the frame
/// (fractions of its width and height).
const ANCHORS: [(&str, [f32; 2]); 5] = [
    ("Top right", [1.0, 0.0]),
    ("Top left", [0.0, 0.0]),
    ("Bottom left", [0.0, 1.0]),
    ("Bottom right", [1.0, 1.0]),
    ("Centre", [0.5, 0.5]),
];

/// The widget's anchor as a dot on a small frame: the corner or the
/// centre its offset is measured from. The anchor clicked.
fn anchor_pick(ui: &Ui, id: &str, current: i64) -> Option<i64> {
    const W: f32 = 76.0;
    const H: f32 = 52.0;
    let [x0, y0] = ui.cursor_screen_pos();
    ui.dummy([W, H]);
    let dl = theme::paint();
    dl.add_rect([x0, y0], [x0 + W, y0 + H], theme::WELL).rounding(theme::CONTROL_R).filled(true).build();
    dl.add_rect([x0 + 0.5, y0 + 0.5], [x0 + W - 0.5, y0 + H - 0.5], theme::CONTROL_BORDER).rounding(theme::CONTROL_R).build();
    let mut picked = None;
    for (i, (name, f)) in ANCHORS.iter().enumerate() {
        let c = [x0 + 9.0 + f[0] * (W - 18.0), y0 + 9.0 + f[1] * (H - 18.0)];
        ui.set_cursor_screen_pos([c[0] - 8.0, c[1] - 8.0]);
        let (clicked, hovered, _) = theme::press_box(ui, &format!("##{id}-{i}"), [16.0, 16.0]);
        let on = current == i as i64;
        let colour = if on { theme::ACCENT } else if hovered { theme::TEXT } else { theme::FAINT };
        let r = if on { 5.0 } else { 3.0 };
        theme::paint().add_rect([c[0] - r, c[1] - r], [c[0] + r, c[1] + r], colour).rounding(r).filled(true).build();
        tips::says(ui, *name);
        if clicked {
            picked = Some(i as i64);
        }
    }
    ui.set_cursor_screen_pos([x0, y0 + H]);
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_joins_the_line_only_when_it_fits() {
        assert!(fits(100.0, 132.0, 300.0));
        assert!(!fits(200.0, 132.0, 300.0));
    }

    #[test]
    fn flipping_a_bit_twice_restores_the_word() {
        assert_eq!(flip(0, 15), 0x8000);
        assert_eq!(flip(flip(0x0044, 2), 2), 0x0044);
    }

    #[test]
    fn integer_fields_keep_their_type_range() {
        assert_eq!(int_range(Kind::I8, "seq0"), (-128, 127));
        assert_eq!(int_range(Kind::U8, "in0"), (0, 255));
        assert_eq!(int_range(Kind::I16, "x1"), (-640, 640));
        assert_eq!(int_range(Kind::I16, "xtra"), (-32768, 32767));
    }
}
