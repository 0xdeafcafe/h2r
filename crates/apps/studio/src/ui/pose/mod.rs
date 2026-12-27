//! What the Rig screen (`ui::screens::rig`) shows its character with
//! (docs/apps/studio/pose-studio.md): the picture of the posed character,
//! by the game's renderer or the native preview ([`PoseUi::shot`]), the
//! dialogs that pick a character, a sound, a sky and a level
//! ([`dialogs`]), the list to pick the first character from ([`choose`]),
//! and the cards of the light and of what he stands against ([`setting`]).
//!
//! Every control calls `app::pose` (the same functions `pose.*` calls).

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::{FourCC, TagId};
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview;

use super::controls;
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::anim::{AnimError, FacePose};
use crate::app::pose::{self, View};
use crate::app::pose_catalog;
use crate::theme::{self, ButtonKind, ValueBar, icon};
use crate::viewport::Gpu;

mod background;
mod lighting;
mod picker;
mod stage;

use background::*;
use lighting::*;
use picker::*;
pub(super) use stage::Shot;

const CHARACTERS: &str = "Characters###pose-characters";
const SOUNDS: &str = "Sounds###pose-sounds";
const SKIES: &str = "Skies###pose-skies";
const LEVELS: &str = "Levels###pose-levels";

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
    /// Which draft of his bones ([`App::bones_mark`]).
    bones: u64,
    bench: pose::RigBench,
    /// Which frame of which clip (`Matching::mark`).
    clip: (u64, u32),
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

#[derive(Default)]
pub struct PoseUi {
    stage: Option<Stage>,
    picture: Option<(PictureKey, Result<FacePose, AnimError>)>,
    drawn: Option<Drawn>,
    /// Where the camera is: easing toward `app.pose.view`.
    shown: Option<View>,
    /// The Lighting card's Save as field, while it is open.
    light_name: Option<String>,
    /// The Lighting card's preset tiles, painted (`lighting::SphereTile`).
    light_tiles: Vec<SphereTile>,
    /// The page has opened a character for the user once (the first open
    /// picks one), so closing it does not open another.
    chose: bool,
    /// The picker's pictures on the GPU.
    row_pictures: RowPictures,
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

/// Who is in front.
pub(super) enum Who {
    /// No source is open.
    NoSource,
    /// Nobody was picked yet.
    Nobody,
    /// He is on another map than the one shown, or cannot be read: why.
    Away(pose::Character, String),
    Here(pose::Character),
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

    /// Who is in front this frame: the first time, one is picked.
    pub(super) fn who(&mut self, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Who {
        self.row_pictures.trim(gpu, pictures);
        if app.pose.character.is_none() && !self.chose {
            self.chose = first_pick(app);
        }
        let Some(c) = app.pose.character.clone() else {
            self.clear(gpu);
            return if app.source().is_none() { Who::NoSource } else { Who::Nobody };
        };
        self.chose = true;
        let moved = match (&c.map, app.shown_map_name()) {
            (Some(was), Some(now)) => !was.eq_ignore_ascii_case(now),
            (Some(_), None) => true,
            _ => false,
        };
        let why = match app.anim_doc_tag(c.doc) {
            Err(e) => e.to_string(),
            Ok(_) if moved => "the map changed".to_owned(),
            Ok(_) => return Who::Here(c),
        };
        self.clear(gpu);
        Who::Away(c, why)
    }


    /// Asks the game's renderer for him again.
    pub(super) fn retry(&mut self) {
        self.game.retry();
        self.notice = Notice::None;
        self.drawn = None;
    }

    /// The level that is on its way in behind him.
    pub(super) fn waits(&self) -> Option<&str> {
        self.level_line.as_deref().filter(|l| l.starts_with("Loading"))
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

/// The dialogs that are open: the characters, the sounds, the skies and
/// the levels.
pub(super) fn dialogs(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut PoseUi) {
    characters_dialog(ui, app, gpu, pictures, &mut st.row_pictures);
    sounds_dialog(ui, app);
    skies_dialog(ui, app);
}

/// The cards of the light and of what he stands against, in a pane.
pub(super) fn setting(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi) {
    background_card(ui, app, st);
    lighting_card(ui, app, st, gpu);
}

/// Every map's characters, searchable, over what is left of the window:
/// nobody was picked yet.
pub(super) fn choose(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut PoseUi) {
    let mut query = std::mem::take(&mut app.pose.characters.query);
    let mut picked = None;
    controls::card_filling(ui, "##pose-choose-card", controls::CardHead::new("Choose a character"), || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-body-search", "Search every map's characters", &mut query, width);
        picked = catalog_list(ui, app, &query, 0.0, "pose-body", gpu, pictures, &mut st.row_pictures);
    });
    app.pose.characters.query = query;
    if let Some((map, object)) = picked {
        app.pose_show(&map, object);
    }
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

