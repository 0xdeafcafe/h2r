//! The Pose page (docs/apps/studio/pose-studio.md): a full-width page of
//! the strip. The page head names the character and holds **Change
//! character...**, **Reset pose** and **Mirror pose**; the last result is
//! the stat line under it. Under it three docked regions
//! (`controls::dock`): the left column (the Character card, then the
//! **Bones** and **Poses** tabs), the stage (the posed character, its
//! bones, the tool's handle, and toolbars pinned in its corners), and the
//! right column (the **Bone** and **Look** tabs), which folds to a rail
//! (Cmd+Alt+0, and by itself under 1000 wide). Under 760 the left column
//! is a rail too, each tab opening as a drawer over the stage.
//!
//! Every control calls `app::pose` (the same functions `pose.*` calls);
//! an edit is one step of its graph's document (`EditOwner::Doc`), a drag
//! one step however long. The stage's mouse and keys are in `stage.rs`,
//! listed once in `keys::POSE`.

use std::sync::Arc;

use anim_edit::{Gesture, angles_to_rotation, rotation_to_angles};
use dear_imgui_rs::{Key, MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use dear_imguizmo::{GuizmoExt, Mode, Operation};
use map::{FourCC, TagId};
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview;
use tags::anim_keys::Kind;

use super::anim::skeleton::Skeleton;
use super::controls::dock::{self, Side};
use super::controls::{self, Anchor, Dial, Mark, ToolItem, ViewState};
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::anim::{AnimError, Drive, FacePose, node_label, parent_of};
use crate::app::pose::{self, Angle, LeftTab, RightTab, Space, Tool, View};
use crate::app::pose_catalog;
use crate::theme::{self, ButtonKind, ValueBar, icon};
use crate::viewport::Gpu;

mod background;
mod bone;
mod clip;
mod head;
pub(crate) mod keys;
mod left;
mod lighting;
mod picker;
mod stage;

use bone::*;
use clip::*;
use head::*;
use left::*;
use background::*;
use lighting::*;
use picker::*;
use stage::*;

const CHARACTERS: &str = "Characters###pose-characters";
const SOUNDS: &str = "Sounds###pose-sounds";
const SKIES: &str = "Skies###pose-skies";
const LEVELS: &str = "Levels###pose-levels";
/// How far the pointer moves before a press on the stage is a drag.
const SLACK: f32 = 3.0;
/// How far an Alt-drag on the stage turns the key light, degrees a point.
const KEY_TURN: f32 = 0.5;
/// How fast the camera closes on where it is sent, per second.
const EASE: f32 = 14.0;
/// The stage never goes narrower.
const STAGE_MIN: f32 = 420.0;

/// The regions' widths for a body `w` wide (docs/apps/studio/
/// pose-studio.md, "Layout"): the left column (a rail under 760), the
/// right column (a rail when folded or under 1000) and the stage between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Regions {
    pub left: f32,
    pub left_rail: bool,
    pub right: f32,
    pub right_rail: bool,
    pub stage: f32,
}

impl Regions {
    pub fn of(w: f32, right_folded: bool) -> Self {
        let wide = w >= 1300.0;
        let left_rail = w < 760.0;
        let right_rail = right_folded || w < 1000.0;
        let left = if left_rail {
            dock::RAIL
        } else if wide {
            300.0
        } else {
            240.0
        };
        let right = if right_rail {
            dock::RAIL
        } else if wide {
            320.0
        } else {
            260.0
        };
        let stage = (w - left - right).max(STAGE_MIN.min(w));
        Regions { left, left_rail, right, right_rail, stage }
    }
}

/// The stage's renderer: the native preview's resident portrait (no mesh
/// upload per frame) and its texture, registered with the UI renderer.
struct Stage {
    portrait: preview::Portrait,
    id: ExternalTextureId,
    piece: Arc<preview::Piece>,
    size: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PictureKey {
    doc: u64,
    object: TagId,
    revision: u64,
    weight: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    key: PictureKey,
    view: View,
    size: [u32; 2],
    background: crate::app::pose_background::Background,
    /// The sky drawn around the character (`GameStage::sky_id`), 0 for none.
    sky: usize,
    /// The level and spot the character stands in (`GameStage::level_id`),
    /// 0 for none.
    level: usize,
    light: crate::app::stage_light::Rig,
    /// Whether the 3D views show light (`App::lit`).
    lit: bool,
    /// Drawn by the game's renderer, not the preview.
    game: bool,
}

/// A drag of one of the stage's own handles: one undo step.
#[derive(Clone, Copy, Debug)]
enum Drag {
    /// The elbow's or knee's pole of the limb `end` ends.
    Pole { end: usize, at: [f32; 3], gesture: Gesture },
    /// The Look tool's point.
    Look { at: [f32; 3], gesture: Gesture },
}

pub struct PoseUi {
    stage: Option<Stage>,
    picture: Option<(PictureKey, Result<FacePose, AnimError>)>,
    drawn: Option<Drawn>,
    /// Where the camera is: easing toward `app.pose.view`.
    shown: Option<View>,
    skeleton: Skeleton,
    preset_name: String,
    /// The Lighting card's Save as field, while it is open.
    light_name: Option<String>,
    /// The Lighting card's preset tiles, painted (`lighting::SphereTile`).
    light_tiles: Vec<SphereTile>,
    /// A dial or bar being dragged: one undo step for the whole drag.
    dial: Option<(Gesture, usize)>,
    gizmo: Option<Gesture>,
    drag: Option<Drag>,
    /// Whether the Face card is open.
    face_open: bool,
    /// Each brow slider moves both sides.
    brows_paired: bool,
    /// A left press on the stage: where, and whether it became a drag.
    press: Option<([f32; 2], bool)>,
    /// The bone under the pointer.
    hover: Option<usize>,
    /// The key map's popup is open.
    keymap: bool,
    /// The key map's rectangle as last drawn, `[x, y, w, h]`: the gizmo
    /// under it is not drawn.
    keymap_at: Option<[f32; 4]>,
    /// The page has opened a character for the user once (the first open
    /// picks one), so closing it does not open another.
    chose: bool,
    /// The picker's pictures on the GPU.
    row_pictures: RowPictures,
    /// The bone the list last scrolled to.
    revealed: Option<usize>,
    /// The Face card's height and the gap above it, as last drawn: the
    /// Skeleton card takes the rest of the column.
    face_h: f32,
    /// The Save as animation card: its fields, whether it is open, and its
    /// height as last drawn (the Saved poses card takes the rest).
    clip: ClipForm,
    clip_open: bool,
    clip_h: f32,
    /// How much of the stage's left the drawer covers this frame: the
    /// stage's left corner bars stand right of it.
    covered: f32,
    /// The game's renderer for the stage (`app::pose_stage`) and the
    /// texture of its own the frame is copied into.
    game: crate::app::pose_stage::GameStage,
    game_target: Option<GameTarget>,
    /// Which renderer drew the picture and what of it is not as in the
    /// game: the renderer's chip.
    notice: Notice,
    /// The finished frames drawn in a row for the picture shown
    /// (`stage::SETTLE`): it is kept once there are enough.
    settled: u8,
    /// The Sky background's line on its card: its sky loading, or why it
    /// did not load.
    sky_line: Option<String>,
    /// The Level card's line: the level loading, or why it did not load.
    level_line: Option<String>,
}

/// The stage's own texture the backdrop pass draws the game's frame into
/// (`app::pose_backdrop_gpu`), opaque, registered with the UI renderer.
struct GameTarget {
    /// Read back by the tests (`PoseUi::game_picture`).
    #[cfg_attr(not(test), allow(dead_code))]
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    id: ExternalTextureId,
    size: [u32; 2],
}

// The renderer's chip: what drew the picture.
use crate::app::pose_stage::Shown as Notice;

impl Default for PoseUi {
    fn default() -> Self {
        Self {
            stage: None,
            picture: None,
            drawn: None,
            shown: None,
            settled: 0,
            sky_line: None,
            level_line: None,
            skeleton: Skeleton::default(),
            preset_name: String::new(),
            light_name: None,
            light_tiles: Vec::new(),
            dial: None,
            gizmo: None,
            drag: None,
            face_open: true,
            brows_paired: true,
            press: None,
            hover: None,
            keymap: false,
            keymap_at: None,
            chose: false,
            revealed: None,
            row_pictures: RowPictures::default(),
            face_h: 190.0,
            clip: ClipForm::default(),
            clip_open: true,
            clip_h: 220.0,
            covered: 0.0,
            game: Default::default(),
            game_target: None,
            notice: Notice::None,
        }
    }
}

impl PoseUi {
    fn clear(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(stage) = self.stage.take() {
            let _ = gpu.renderer.unregister_external_texture(stage.id);
        }
        if let Some(target) = self.game_target.take() {
            let _ = gpu.renderer.unregister_external_texture(target.id);
        }
        drop_spheres(gpu, &mut self.light_tiles);
        self.drawn = None;
        self.picture = None;
    }

    /// The Sky line on the Background card, if any.
    #[cfg(test)]
    pub(crate) fn sky_line(&self) -> Option<&str> {
        self.sky_line.as_deref()
    }

    /// The Level card's line, when there is one.
    #[cfg(test)]
    pub(crate) fn level_line(&self) -> Option<&str> {
        self.level_line.as_deref()
    }

    /// The stage's own copy of the game's picture, what the page shows,
    /// read back as RGBA (its alpha as the page draws it), and its size.
    #[cfg(test)]
    pub(crate) fn game_picture(&self, ctx: &gfx::GfxContext) -> Result<(Vec<u8>, u32, u32), String> {
        let target = self.game_target.as_ref().ok_or("the page has no game picture")?;
        let rgba = crate::headless::read_texture(&ctx.device, &ctx.queue, &target.texture).map_err(|e| format!("{e:#}"))?;
        Ok((rgba, target.size[0], target.size[1]))
    }
}

fn said(app: &mut App, r: Result<String, String>) {
    app.pose.said = Some(r);
}

/// The page.
pub(super) fn draw(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut PoseUi) {
    st.row_pictures.trim(gpu, pictures);
    if app.pose.character.is_none() && !st.chose {
        st.chose = first_pick(app);
    }
    characters_dialog(ui, app, gpu, pictures, &mut st.row_pictures);
    sounds_dialog(ui, app);
    skies_dialog(ui, app);
    // The head after the first pick and the dialogs, so it names the
    // character the rest of the page shows this frame.
    head(ui, app);
    let Some(c) = app.pose.character.clone() else {
        st.clear(gpu);
        no_character(ui, app, gpu, pictures, &mut st.row_pictures);
        return;
    };
    st.chose = true;
    let moved = match (&c.map, app.shown_map_name()) {
        (Some(was), Some(now)) => !was.eq_ignore_ascii_case(now),
        (Some(_), None) => true,
        _ => false,
    };
    if let Err(e) = app.anim_doc_tag(c.doc).map(|_| ()).and_then(|()| if moved { Err(AnimError::Refused("the map changed".into())) } else { Ok(()) }) {
        st.clear(gpu);
        other_map(ui, app, &c, &e.to_string());
        return;
    }
    let [w, h] = ui.content_region_avail();
    let h = h.max(160.0);
    let r = Regions::of(w, app.pose.panels.right_folded);
    if r.left_rail {
        if let Some(i) = dock::rail(ui, "##pose-left-rail", h, Side::Left, &left_rail_items(app)) {
            let tab = LeftTab::ALL[i];
            app.pose.panels.drawer = if app.pose.panels.drawer == Some(tab) { None } else { Some(tab) };
            app.pose.panels.left = tab;
        }
    } else {
        app.pose.panels.drawer = None;
        dock::column(ui, "##pose-left", [r.left, h], Side::Left, || left_column(ui, app, st, &c));
    }
    ui.same_line_with_spacing(0.0, 0.0);
    let stage_at = ui.cursor_screen_pos();
    let drawer_w = 300.0f32.min(r.stage);
    st.covered = if r.left_rail && app.pose.panels.drawer.is_some() { drawer_w } else { 0.0 };
    stage_region(ui, app, gpu, st, &c, [r.stage, h]);
    ui.same_line_with_spacing(0.0, 0.0);
    if r.right_rail {
        let items = right_rail_items(app);
        if let Some(i) = dock::rail(ui, "##pose-right-rail", h, Side::Right, &items) {
            match i {
                0 => app.pose.panels.right_folded = false,
                i => {
                    app.pose.panels.right = RightTab::ALL[i - 1];
                    app.pose.panels.right_folded = false;
                }
            }
        }
    } else {
        dock::column(ui, "##pose-right", [r.right, h], Side::Right, || right_column(ui, app, st, gpu, &c));
    }
    // A drawer over the stage's left edge on a narrow page.
    if r.left_rail
        && let Some(tab) = app.pose.panels.drawer
    {
        let back = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos(stage_at);
        dock::column(ui, "##pose-drawer", [drawer_w, h], Side::Left, || {
            character_card(ui, app, &c);
            left_tab(ui, app, st, &c, tab);
        });
        ui.set_cursor_screen_pos(back);
        ui.dummy([0.0, 0.0]);
    }
    if !ui.is_mouse_down(MouseButton::Left) {
        st.dial = None;
    }
}

/// The left rail's icons, under 760: the Bones and Poses tabs, the one
/// open as a drawer selected.
fn left_rail_items(app: &App) -> Vec<ToolItem> {
    let open = app.pose.panels.drawer;
    LeftTab::ALL
        .iter()
        .map(|t| {
            let glyph = match t {
                LeftTab::Bones => icon::TREE,
                LeftTab::Poses => icon::BOOKMARK,
            };
            ToolItem::new(Mark::Font(glyph), format!("pose-rail-{}", t.label().to_lowercase()), format!("{} (opens over the stage)", t.label()))
                .on(open == Some(*t))
        })
        .collect()
}

/// The right rail's icons: unfold, then the tabs.
fn right_rail_items(app: &App) -> Vec<ToolItem> {
    let mut items = vec![ToolItem::new(Mark::Font(icon::SLIDERS), "pose-rail-unfold", keys::tip("Show the right column", "fold"))];
    for t in RightTab::ALL {
        let glyph = match t {
            RightTab::Bone => icon::ROTATE,
            RightTab::Look => icon::IMAGE,
        };
        items.push(
            ToolItem::new(Mark::Font(glyph), format!("pose-rail-{}", t.label().to_lowercase()), t.label())
                .on(!app.pose.panels.right_folded && app.pose.panels.right == t),
        );
    }
    items
}

/// The last part of a tag path: `masterchief` of
/// `objects\characters\masterchief\masterchief`.
pub(crate) fn short_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The first open: the character last posed is the app's; else the first
/// of Master Chief, an Elite and the shown map's first biped, once the
/// shown map's characters are read. Whether one was opened.
fn first_pick(app: &mut App) -> bool {
    if app.source().is_none() {
        return false;
    }
    let first = app.shown_map_name().map(str::to_owned);
    let pick = {
        let cat = app.pose_catalog();
        let groups = pose_catalog::by_map(&cat.maps, "", first.as_deref());
        let Some(g) = groups.first() else {
            return false;
        };
        if first.as_deref().is_some_and(|f| !g.map.eq_ignore_ascii_case(f)) && cat.reading() {
            return false;
        }
        let find = |word: &str| g.rows.iter().find(|r| r.group == "bipd" && r.name.to_ascii_lowercase().contains(word));
        find("masterchief")
            .or_else(|| find("elite"))
            .or_else(|| g.rows.iter().find(|r| r.group == "bipd"))
            .map(|r| (g.map.to_owned(), r.object))
    };
    match pick {
        Some((map, object)) => {
            pick_character(app, &map, object);
            true
        }
        None => false,
    }
}

/// The character is on a map the Tags tool no longer shows: the stale
/// band names both and shows its map again.
fn other_map(ui: &Ui, app: &mut App, c: &pose::Character, why: &str) {
    let name = short_name(&c.name);
    let shown = app.shown_map_name().map(str::to_owned);
    let (title, detail, action) = match (&c.map, &shown) {
        (Some(map), Some(now)) => (
            format!("{name} is in {map}; the Tags tool shows {now}"),
            format!("Show {map} to pose {name} again, or change the character."),
            Some(format!("Show {map}")),
        ),
        (Some(map), None) => (format!("{name} is in {map}"), format!("Show {map} to pose {name} again."), Some(format!("Show {map}"))),
        _ => (format!("{name} cannot be shown"), why.to_owned(), None),
    };
    let pressed = controls::view_state_marked(
        ui,
        ViewState::Stale,
        icon::RUN,
        &title,
        &detail,
        action.as_deref().map(|a| (a, "pose-show-map")),
    );
    if pressed && let Some(map) = &c.map {
        pick_character(app, map, c.object);
    }
}

/// No character on the page: no source, or every map's characters in
/// the body, searchable.
fn no_character(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, shown: &mut RowPictures) {
    if app.source().is_none() {
        if controls::view_state_marked(
            ui,
            ViewState::NoSource,
            icon::RUN,
            "No disc or maps folder",
            "Pose lists the characters of every map of a disc or maps folder.",
            Some(("Open Home", "pose-open-home")),
        ) {
            app.dispatch(crate::app::Action::ShowHome);
        }
        return;
    }
    let mut query = std::mem::take(&mut app.pose.characters.query);
    let mut picked = None;
    controls::card_filling(ui, "##pose-choose-card", controls::CardHead::new("Choose a character"), || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-body-search", "Search every map's characters", &mut query, width);
        picked = catalog_list(ui, app, &query, 0.0, "pose-body", gpu, pictures, shown);
    });
    app.pose.characters.query = query;
    if let Some((map, object)) = picked {
        pick_character(app, &map, object);
    }
}
