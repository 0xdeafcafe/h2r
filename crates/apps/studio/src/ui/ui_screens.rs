//! The UI Screens tool's windows: the screens and their states (ours, then
//! the disc's retail ones) in the outliner, the picture with its overlays
//! in the centre, and the page's pad, the checks' findings, the hovered
//! widget's JSON and the export in the inspector. State lives in
//! [`crate::app::UiScreens`]; everything goes back as [`Action`]s.

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;

use boot::ui_kit::input::Input;

use crate::app::ui_screens::browse::{self, Browse, Folder, Item, Root};
use crate::app::ui_screens::scene::{self, Step};
use crate::app::{Action, App, Pick};
use crate::app::panel_state::Panel;
use crate::ui::{controls, states};
use crate::theme::{self, Fonts, ValueBar, icon};
use crate::viewport::Gpu;

mod edit;
mod transport;

/// The game's UI picture, in its pixels.
const PICTURE: [f32; 2] = [640.0, 480.0];

/// The flythrough's bar with its label, in points.
const FLYTHROUGH_W: f32 = 320.0;

/// The pad as the inspector lays it out where four keys fit a row: rows
/// of (input, label), the directions on the left, as on the controller.
const PAD: [&[(Input, &str)]; 3] = [
    &[(Input::Up, "Up"), (Input::Y, "Y"), (Input::Back, "Back")],
    &[
        (Input::Left, "Left"),
        (Input::Right, "Right"),
        (Input::X, "X"),
        (Input::B, "B"),
    ],
    &[
        (Input::Down, "Down"),
        (Input::A, "A"),
        (Input::Start, "Start"),
    ],
];

/// The pad where four keys do not fit a row: five rows of two, so no key
/// is left alone on a row and each pair stays together.
const PAD_PAIRS: [&[(Input, &str)]; 5] = [
    &[(Input::Up, "Up"), (Input::Down, "Down")],
    &[(Input::Left, "Left"), (Input::Right, "Right")],
    &[(Input::A, "A"), (Input::B, "B")],
    &[(Input::X, "X"), (Input::Y, "Y")],
    &[(Input::Back, "Back"), (Input::Start, "Start")],
];

mod gallery;

/// The picture on the GPU.
struct Texture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    rev: u64,
}

/// The tool's UI-only state.
#[derive(Default)]
pub struct UiScreensUi {
    texture: Option<Texture>,
    /// The widget under the mouse in the picture.
    pub hovered: Option<String>,
    /// Where the last frame showed the picture: top left in points, and
    /// points per UI pixel.
    pub shown: Option<([f32; 2], f32)>,
    /// The finding under the mouse in the inspector: its widgets light up.
    hot: Option<usize>,
    filter: String,
    /// The grid of previews.
    gallery: gallery::GalleryUi,
    /// Selecting, dragging and typing on the picture.
    edit: edit::EditUi,
    /// The animation transport.
    transport: transport::Transport,
}

/// What the outliner's folders and rows need while they draw.
struct Cx<'a> {
    pick: Option<Pick>,
    at: Option<Browse>,
    /// A filter is typed: every folder with a match opens.
    open: bool,
    /// Our screens with unsaved edits: their rows are marked.
    dirty: Vec<String>,
    actions: &'a mut Vec<Action>,
}

/// The outliner: one filter over both trees, then our screens and the
/// retail screens, each a root that shows all of it when clicked and a tree
/// of folders that shows all of one when clicked (the arrow folds it).
/// Our screens fold out to their states, retail ones are rows. The trees
/// sit in the outliner itself, so a short window scrolls the outliner
/// rather than squeezing the retail tree into what is left below ours.
pub fn tree(
    ui: &Ui,
    app: &mut App,
    st: &mut UiScreensUi,
    fonts: &Fonts,
    actions: &mut Vec<Action>,
) {
    if super::controls::picker(ui, "New screen tag", "new-screen-tag") {
        super::new_tag::open(app, crate::app::assets::NewTagScope::Screens);
    }
    // The shared search box: its x clears the filter (the pick stays).
    // Cmd+F: the page's search (`interact::find_target`).
    let width = ui.content_region_avail()[0];
    let focus = super::interact::find_asked(super::interact::Panel::Page);
    theme::search_focus(ui, "##ui-filter", "Filter screens", &mut st.filter, width, focus);
    let filter = st.filter.to_ascii_lowercase();
    let shown = |name: &str| filter.is_empty() || name.to_ascii_lowercase().contains(&filter);
    let mut cx = Cx {
        pick: app.ui_screens.pick.clone(),
        at: app.ui_screens.gallery.at.clone(),
        open: !filter.is_empty(),
        dirty: app.ui_screens.edit.dirty_screens(),
        actions,
    };

    root_node(ui, fonts, &mut cx, Root::Ours, |cx| {
        let ours = browse::ours_tree();
        let view = ours.tree.filtered(&|i| {
            shown(&i.name)
                || ours
                    .states
                    .get(&i.name)
                    .is_some_and(|s| s.iter().any(|s| shown(s)))
        });
        if view.is_empty() {
            states::empty(ui, "No screen of ours matches the filter");
        } else {
            walk(ui, &view, Root::Ours, cx, ours_row);
        }
    });

    root_node(ui, fonts, &mut cx, Root::Retail, |cx| {
        let Some(retail) = app.ui_screens.retail_tree() else {
            match app.ui_screens.disc_error() {
                Some(e) => states::failed(ui, "The disc did not open", e),
                None => states::empty(ui, "Open a disc image to list the game's own screens"),
            }
            return;
        };
        let view = retail.tree.filtered(&|i| shown(&i.name));
        if view.is_empty() {
            states::empty(ui, "No retail screen matches the filter");
        } else {
            walk(ui, &view, Root::Retail, cx, retail_row);
        }
        if let Some(why) = app.ui_screens.ingame_error() {
            states::failed(ui, "The in-game screens did not read", why);
        }
    });
}

/// A root's row: the arrow folds it, a click on its name shows all of it
/// as a grid. `body` draws what is under it while it is open.
fn root_node(ui: &Ui, fonts: &Fonts, cx: &mut Cx<'_>, root: Root, body: impl FnOnce(&mut Cx<'_>)) {
    let this = Browse::root(root);
    let f = ui.push_font(fonts.bold);
    let mut flags = dear_imgui_rs::TreeNodeFlags::DEFAULT_OPEN | dear_imgui_rs::TreeNodeFlags::OPEN_ON_ARROW;
    if cx.at.as_ref() == Some(&this) {
        flags |= dear_imgui_rs::TreeNodeFlags::SELECTED;
    }
    let node = crate::theme::tree_node(ui, &format!("ui-root-{}", root.name()), root.title(), flags);
    f.pop();
    if ui.is_item_clicked() && !ui.is_item_toggled_open() {
        cx.actions.push(Action::UiBrowse(Some(this)));
    }
    if let Some(_node) = node {
        body(cx);
    }
}

/// `folder`'s folders (each a node that shows all of it when clicked), then
/// its own screens through `row`.
fn walk(ui: &Ui, folder: &Folder, root: Root, cx: &mut Cx<'_>, row: fn(&Ui, &Item, &mut Cx<'_>)) {
    for sub in &folder.folders {
        let this = Browse {
            root,
            folder: sub.id.clone(),
        };
        let holds_pick = match &cx.pick {
            Some(Pick::Native { screen, .. }) => root == Root::Ours && sub.contains(screen),
            Some(Pick::Retail { tag, .. }) => root == Root::Retail && sub.contains(tag),
            None => false,
        };
        let mut flags = dear_imgui_rs::TreeNodeFlags::OPEN_ON_ARROW;
        if cx.open || holds_pick {
            flags |= dear_imgui_rs::TreeNodeFlags::DEFAULT_OPEN;
        }
        if cx.at.as_ref() == Some(&this) {
            flags |= dear_imgui_rs::TreeNodeFlags::SELECTED;
        }
        let node = crate::theme::tree_node(ui, &format!("ui-folder-{}-{}", root.name(), sub.id), &format!("{}  {}", icon::FOLDER, sub.label), flags);
        if ui.is_item_clicked() && !ui.is_item_toggled_open() {
            cx.actions.push(Action::UiBrowse(Some(this)));
        }
        if let Some(_node) = node {
            walk(ui, sub, root, cx, row);
        }
    }
    for item in &folder.items {
        row(ui, item, cx);
    }
}

/// One of our screens: a node with its states under it.
fn ours_row(ui: &Ui, item: &Item, cx: &mut Cx<'_>) {
    let screen = item.name.as_str();
    let states = browse::ours_tree()
        .states
        .get(screen)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let picked = matches!(&cx.pick, Some(Pick::Native { screen: s, .. }) if s == screen);
    let flags = if cx.open || picked { dear_imgui_rs::TreeNodeFlags::DEFAULT_OPEN } else { dear_imgui_rs::TreeNodeFlags::empty() };
    // A screen with unsaved edits is marked, whichever is shown.
    let edited = cx.dirty.iter().any(|d| d == screen);
    let lead = format!("{}  ", icon::LAYERS);
    let label = format!("{lead}{}{}", if edited { "* " } else { "" }, item.label);
    let node = crate::theme::tree_node(ui, &format!("ui-{screen}"), &label, flags);
    if edited {
        ui.set_item_tooltip(format!("{screen}.yaml has unsaved edits"));
    }
    let Some(_node) = node else { return };
    // The states are leaves of the same tree row, their labels one indent
    // step past the screen's text (past its glyph), never left of it.
    let past_glyph = ui.calc_text_size(&lead)[0];
    ui.indent_by(past_glyph);
    for state in states {
        let this = Pick::Native {
            screen: screen.to_string(),
            state: state.clone(),
        };
        let on = cx.pick.as_ref() == Some(&this);
        let mut leaf = dear_imgui_rs::TreeNodeFlags::LEAF | dear_imgui_rs::TreeNodeFlags::NO_TREE_PUSH_ON_OPEN;
        if on {
            leaf |= dear_imgui_rs::TreeNodeFlags::SELECTED;
        }
        let _ = crate::theme::tree_node(ui, &format!("ui-{screen}-{state}"), state, leaf);
        if ui.is_item_clicked() {
            cx.actions.push(Action::UiPick(this));
        }
    }
    ui.unindent_by(past_glyph);
}

/// A retail screen: a row named by its tag's last part, the tag in the
/// tooltip.
fn retail_row(ui: &Ui, item: &Item, cx: &mut Cx<'_>) {
    let this = Pick::retail(item.name.clone());
    // On whichever sample state of the screen is shown.
    let on = matches!(&cx.pick, Some(Pick::Retail { tag, .. }) if *tag == item.name);
    if ui
        .selectable_config(format!("{}##ui-retail-{}", item.label, item.name))
        .selected(on)
        .build()
    {
        cx.actions.push(Action::UiPick(this));
    }
    ui.set_item_tooltip(&item.name);
}

/// The picture: zoom, the overlays' switches, then the screen at 640 by
/// 480 times the zoom, with its rectangles, findings and areas over it.
pub fn preview(
    ui: &Ui,
    app: &mut App,
    st: &mut UiScreensUi,
    gpu: &mut Gpu<'_>,
    actions: &mut Vec<Action>,
) {
    if !states::panel(ui, app, Panel::ScreenPreview) {
        return;
    }
    // A folder or root shows its grid of previews; a picked screen says
    // where it is and goes back to its folder's grid.
    if let Some(at) = app.ui_screens.gallery.at.clone() {
        gallery::show(ui, app, &mut st.gallery, gpu, at);
        return;
    }
    if gallery::pick_crumbs(ui, app) {
        return;
    }
    app.sync_ui_level();
    // One frame of the 3D scene a frame of ours, while parts are missing.
    let step = app.menu_scene_step();
    if step != Step::Done {
        crate::perf::keep_drawing("menu scene");
    }
    if !toolbar(ui, app, st, step) {
        return;
    }
    // The picture scrolls on its own under the toolbar and the transport,
    // which stay in view.
    let room = controls::picture_room(ui);
    let flags = controls::framing_flags(app.ui_screens.framing);
    crate::theme::scroll_region(ui, "##ui-canvas", room, flags, dear_imgui_rs::ChildFlags::NONE, "the picture's canvas, which scrolls", || {
            let picture = preview_picture(ui, app, st, gpu);
            // The editing draws on its own draw list: the picture's is let go.
            if let Some((origin, zoom, hovered)) = picture {
                let at = |px: [f32; 2]| [origin[0] + px[0] * zoom, origin[1] + px[1] * zoom];
                transport::onion(ui, &mut app.ui_screens, &st.transport, &at);
                edit::canvas(ui, app, &mut st.edit, origin, zoom, hovered, actions);
            }
        });
}

/// The preview's toolbar, wrapping at the pane's edge: the framing, the
/// overlays' switches and where the picture comes from, then a native
/// screen's transport. False, with the failure said, when there is no
/// picture to show.
fn toolbar(ui: &Ui, app: &mut App, st: &mut UiScreensUi, step: Step) -> bool {
    let s = &mut app.ui_screens;
    let shown = st.shown.map_or(1.0, |(_, zoom)| zoom);
    let map = match s.pick.clone() {
        Some(Pick::Retail { tag, .. }) => Some(s.map_of(&tag)),
        _ => None,
    };
    let menu_screen = s.menu_extras().is_some_and(|e| !e.in_game);
    let source = s.shot().map(|shot| {
        if let Some(map) = &map {
            format!("{} from {map}.map", icon::DISC)
        } else if shot.from_disc {
            format!("{} from the disc", icon::DISC)
        } else {
            format!("{} Synthetic", icon::INFO)
        }
    });
    controls::action_group(ui, |row| {
        controls::framing_items(row, "ui", &mut s.framing, shown);
        for (text, on) in [("Rects", &mut s.show_rects), ("Title safe", &mut s.show_safe), ("Reserved", &mut s.show_reserved)] {
            row.item(theme::checkbox_width(row.ui(), text), |ui| theme::checkbox(ui, text, on));
        }
        if menu_screen {
            let mut on = s.scene.on;
            row.item(theme::checkbox_width(row.ui(), "3D scene"), |ui| theme::checkbox(ui, "3D scene", &mut on));
            ui.set_item_tooltip("Draw the main menu's level behind the screen, and its characters");
            if on != s.scene.on {
                s.set_scene_on(on);
            }
        }
        if let Some(source) = &source {
            row.item(row.ui().calc_text_size(source)[0], |ui| controls::readout(ui, source, None));
            ui.set_item_tooltip("The preview uses disc art when available and placeholders otherwise");
        }
    });
    if matches!(s.pick.as_ref(), Some(Pick::Native { .. })) {
        transport::bar(ui, s, &mut st.transport);
    } else if s.has_scene() {
        scene_bar(ui, s, step);
    }
    if s.shot().is_none() {
        let why = s.last.as_deref().and_then(|line| line.strip_prefix("draw failed: "));
        states::failed(ui, "Screen preview failed", why.unwrap_or("No picture was returned"));
        return false;
    }
    true
}

/// The 3D scene's row: where the menu's camera is on its flythrough, and
/// what is still to draw or did not.
fn scene_bar(ui: &Ui, s: &mut crate::app::UiScreens, step: Step) {
    let said = match step {
        Step::Loading => Some(("Loading the menu's level", None)),
        Step::Drawing => Some(("Drawing", None)),
        Step::Done => s.scene.error().or(s.scene.backdrop_error()).map(|why| (why, Some(theme::WARN))),
    }
    .map(|(text, colour)| (text.to_owned(), colour));
    controls::action_group(ui, |row| {
        if let Some(end) = s.scene.ticks() {
            let mut tick = s.scene.tick() as f32;
            let shown = format!("{} of {}", scene::clock(s.scene.tick()), scene::clock(end));
            let bar = ValueBar { label: "Flythrough", lo: 0.0, hi: end as f32, decimals: 0, unit: "" };
            if row.labelled_bar("ui-flythrough", &mut tick, FLYTHROUGH_W, bar, Some(&shown)) {
                s.scene.set_tick(tick as u32);
            }
        }
        if let Some((text, colour)) = &said {
            let shown = controls::fit_text(row.ui(), text, FLYTHROUGH_W);
            row.item(row.ui().calc_text_size(&shown)[0], |ui| controls::readout(ui, &shown, *colour));
            ui.set_item_tooltip(text);
        }
    });
}

/// The picture and its overlays, framed in the room left under the
/// toolbar (centred, or at its pixel scale and scrolled): where it is (top
/// left, zoom) and whether the mouse is over it, when drawn.
fn preview_picture(
    ui: &Ui,
    app: &mut App,
    st: &mut UiScreensUi,
    gpu: &mut Gpu<'_>,
) -> Option<([f32; 2], f32, bool)> {
    let s = &mut app.ui_screens;
    let room = controls::picture_room(ui);
    let zoom = s.framing.scale(room, PICTURE);
    let (rects, safe, reserved) = (s.show_rects, s.show_safe, s.show_reserved);
    let hot: Vec<String> = st
        .hot
        .and_then(|i| {
            s.shot()
                .and_then(|sh| sh.findings.get(i))
                .map(|f| f.ids.clone())
        })
        .unwrap_or_default();
    // A retail screen's model scenes, whether or not the 3D scene draws
    // them (app::ui_screens::menu).
    let scenes = if rects { s.scene_viewports() } else { Vec::new() };
    let shot = s.shot()?;
    let Some(texture) = upload(st, gpu, shot) else {
        ui.text_disabled("The preview could not create its texture.");
        return None;
    };
    let size = [PICTURE[0] * zoom, PICTURE[1] * zoom];
    let [x, y] = ui.cursor_screen_pos();
    let [dx, dy] = controls::centred(room, size);
    let origin = [x + dx, y + dy];
    ui.set_cursor_screen_pos(origin);
    ui.image(texture, size);
    st.shown = Some((origin, zoom));
    let hovered = ui.is_item_hovered();
    let at = |px: [f32; 2]| [origin[0] + px[0] * zoom, origin[1] + px[1] * zoom];
    let dl = ui.get_window_draw_list();
    // Art past the screen's edge is drawn past it in the game too (or not
    // at all); its rectangle stops at the picture's.
    let _clip = dl.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let boxed = |r: [i32; 4], c: [f32; 4], t: f32| {
        let [x, y, w, h] = r.map(|v| v as f32);
        dl.add_rect(at([x, y]), at([x + w, y + h]), c)
            .thickness(t)
            .build();
    };
    // A rectangle in UI units (Y up, centre origin) as pixels.
    let ui_rect = |top: i16, left: i16, bottom: i16, right: i16| {
        let [t, l, b, r] = [top, left, bottom, right].map(i32::from);
        [320 + l, 240 - t, r - l, t - b]
    };
    if safe {
        let r = shot.rules.safe;
        boxed(
            ui_rect(r.top, r.left, r.bottom, r.right),
            theme::SAFE_FRAME,
            1.0,
        );
    }
    if reserved {
        for (_, r) in &shot.rules.reserved {
            boxed(
                ui_rect(r.top, r.left, r.bottom, r.right),
                theme::RESERVED_AREA,
                1.5,
            );
        }
    }
    for [top, left, bottom, right] in &scenes {
        let r = ui_rect(*top, *left, *bottom, *right);
        boxed(r, theme::WARN, 1.5);
        let [x, y, ..] = r.map(|v| v as f32);
        dl.add_text(at([x + 3.0, y + 2.0]), theme::WARN, "model scene");
    }
    let bad: Vec<&str> = shot
        .findings
        .iter()
        .flat_map(|f| f.ids.iter().map(String::as_str))
        .collect();
    if let Some(view) = shot.view.as_ref().or(shot.retail_view.as_ref()) {
        for w in view.widgets.iter().filter(|w| w.alpha != 0) {
            let r = w.pixels();
            if hot.contains(&w.id) {
                boxed(r, theme::WIDGET_ERROR, 3.0);
            } else if rects && bad.contains(&w.id.as_str()) {
                boxed(r, theme::WIDGET_ERROR, 1.5);
            } else if rects {
                boxed(r, theme::SCREEN_WIDGET, 1.0);
            }
            if st.hovered.as_deref() == Some(w.id.as_str()) {
                boxed(r, theme::WIDGET_FOCUS, 2.0);
            }
        }
    }
    st.hovered = None;
    if hovered {
        let m = ui.io().mouse_pos();
        let px = [(m[0] - origin[0]) / zoom, (m[1] - origin[1]) / zoom];
        if let Some(id) = s.widget_at(px) {
            ui.tooltip_text(&id);
            st.hovered = Some(id);
        }
    }
    Some((origin, zoom, hovered))
}

/// The picture uploaded when it changed.
fn upload(
    st: &mut UiScreensUi,
    gpu: &mut Gpu<'_>,
    shot: &crate::app::ui_screens::Shot,
) -> Option<TextureId> {
    let c = &shot.canvas;
    let fresh = st
        .texture
        .as_ref()
        .is_none_or(|t| t.texture.width() != c.width || t.texture.height() != c.height);
    if fresh {
        if let Some(old) = st.texture.take() {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui screens preview"),
            size: wgpu::Extent3d {
                width: c.width,
                height: c.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Not sRGB: Dear ImGui takes texels as sRGB-encoded already
            // (the viewport's note), and the canvas is.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id = match gpu.renderer.register_external_texture(&view) {
            Ok(id) => id,
            Err(e) => {
                eprintln!("ui screens texture: {e}");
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

/// The inspector: the page's state and pad, the findings, the hovered
/// widget, the export.
pub fn inspector(
    ui: &Ui,
    app: &mut App,
    st: &mut UiScreensUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let heading = |t: &str| {
        let f = ui.push_font(fonts.bold);
        ui.text(t);
        f.pop();
    };
    // The main menu's own screen, one click from anywhere in the tool
    // (docs/apps/studio/main-menu.md).
    if app.ui_screens.has_disc() {
        let tag = crate::app::ui_screens::menu::MAIN_MENU_TAG;
        let shown = matches!(app.ui_screens.pick.as_ref(), Some(Pick::Retail { tag: t, .. }) if t == tag);
        if !shown {
            if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Main menu##ui-main-menu", icon::FLAG)) {
                actions.push(Action::UiPick(Pick::retail(tag)));
            }
            ui.set_item_tooltip("Show the main menu screen of the disc's mainmenu.map");
        }
    }
    // The preview owns the selection prompt: this one's state is quiet, so
    // it is told and not drawn. A folder has no widget or checks.
    if app.ui_screens.pick.is_none() {
        st.hot = None;
        states::panel(ui, app, Panel::ScreenInspector);
        return;
    }
    let s = &mut app.ui_screens;
    let native = matches!(s.pick.as_ref(), Some(Pick::Native { .. }));
    if native {
        heading("Page");
        // The screen's title, then the focused row on a line of its own,
        // its index faint, so the screen, the focus and the row's label
        // never run together.
        if let Some(spec) = s.spec() {
            let _wrap = ui.push_text_wrap_pos(0.0);
            ui.text(if spec.title.is_empty() { &spec.name } else { &spec.title });
            ui.text_colored(theme::FAINT, format!("Focus · row {}", spec.focus));
            if let Some((label, value)) = spec.rows.get(spec.focus).map(|r| r.cells(spec.style)) {
                ui.same_line();
                ui.text(value.map_or_else(|| label.clone(), |v| format!("{label} = {v}")));
            }
        } else if let Some(sum) = s.summary() {
            ui.text_wrapped(sum);
        }
        // Equal columns across the inspector: the controller's rows while
        // four keys fit, else five rows of two.
        let kind = theme::ButtonKind::Secondary;
        let widest = PAD.iter().flat_map(|row| row.iter()).map(|(_, label)| theme::action_width(ui, label, kind)).fold(0.0, f32::max);
        let (four, key_w) = pad_layout(ui.content_region_avail()[0], widest, theme::space().item_spacing[0]);
        let rows: &[&[(Input, &str)]] = if four { &PAD } else { &PAD_PAIRS };
        for &row in rows {
            controls::action_group(ui, |keys| {
                for (input, label) in row {
                    if keys.item(key_w, |ui| kind.draw_sized(ui, format!("{label}##pad-{label}"), key_w)) {
                        actions.push(Action::UiPress(*input));
                    }
                }
            });
        }
        match &s.last {
            Some(l) if l.starts_with("draw failed: ") => {}
            Some(l) => ui.text_disabled(l),
            None => ui.text_disabled("Press a button to step the page."),
        }
        ui.spacing();
        ui.separator();
    }
    edit::selected(ui, app, fonts, actions);
    if theme::fold(ui, "Elements##ui-widgets", true) {
        edit::widget_list(ui, app, &mut st.edit, actions);
    }
    ui.spacing();
    ui.separator();
    let s = &mut app.ui_screens;
    st.hot = None;
    if let Some(shot) = s.shot() {
        heading("Checks");
        if shot.view.is_none() {
            ui.text_wrapped("Checks are unavailable for retail screens.");
        } else {
            if shot.findings.is_empty() {
                ui.text_colored(theme::OK, format!("{} every check passes", icon::CHECK));
            }
            for (i, f) in shot.findings.iter().enumerate() {
                if super::problems::finding_line(ui, crate::api::checks::Severity::Error, &f.text) {
                    st.hot = Some(i);
                }
            }
            if !shot.skipped.is_empty() {
                ui.text_disabled(format!(
                    "not checked without the disc's art: {}",
                    shot.skipped.join(", ")
                ));
            }
        }
        ui.spacing();
        ui.separator();
        if let Some(json) = st.hovered.clone().and_then(|id| s.widget_json(&id)) {
            heading("Hovered widget");
            ui.text(json);
            ui.spacing();
            ui.separator();
        }
    }
    heading("Export");
    ui.text_wrapped(
        "The picture, its widgets as JSON and the sheet of every screen, into a folder \
         outside any Git checkout.",
    );
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Export…", icon::SAVE))
        && dialogs
        && let Some(dir) = crate::ui::file_dialog::FileDialog::new()
            .set_title("Export the screen into a folder")
            .pick_folder()
    {
        actions.push(Action::UiExport(dir));
    }
}

/// The pad's layout in `avail`: whether the controller's rows of four
/// ([`PAD`]) fit with each key at least `widest`, and the keys' width in
/// equal columns of four, or of two ([`PAD_PAIRS`]); never narrower than
/// the widest key (or the whole row).
fn pad_layout(avail: f32, widest: f32, gap: f32) -> (bool, f32) {
    let four = 4.0 * widest + 3.0 * gap <= avail;
    let cols = if four { 4.0 } else { 2.0 };
    (four, ((avail - gap * (cols - 1.0)) / cols).floor().max(widest.min(avail)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pad_keys_share_the_inspector_in_equal_columns() {
        // A 1280-point window's inspector: the controller's rows of four.
        assert_eq!(pad_layout(276.0, 56.0, 6.0), (true, 64.0));
        // A 900-point window's: five rows of two, no key left alone.
        assert_eq!(pad_layout(190.0, 56.0, 6.0), (false, 92.0));
        // Narrower than one key: the key keeps its width, cut to the row.
        assert_eq!(pad_layout(40.0, 56.0, 6.0), (false, 40.0));
        // Both layouts hold every key once.
        let keys = |rows: &[&[(Input, &'static str)]]| {
            let mut k: Vec<&'static str> = rows.iter().flat_map(|r| r.iter().map(|(_, l)| *l)).collect();
            k.sort_unstable();
            k
        };
        assert_eq!(keys(&PAD), keys(&PAD_PAIRS));
    }

    /// The screen filter is the shared search box, with its clear x, as
    /// Game content's is (the blind review's finding 50): no bare
    /// input of its own.
    #[test]
    fn the_screen_filter_is_the_shared_search_box() {
        let src = include_str!("ui_screens.rs");
        let tree = &src[src.find("pub fn tree(").unwrap()..src.find("fn root_node(").unwrap()];
        // `theme::search`, or `search_focus` when Cmd+F may ask for it.
        assert!(
            tree.contains("theme::search(ui, \"##ui-filter\"") || tree.contains("theme::search_focus(ui, \"##ui-filter\""),
            "{tree}"
        );
        assert!(!tree.contains("input_text("), "{tree}");
    }
}
