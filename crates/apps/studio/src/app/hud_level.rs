//! A clean level still for HUD Design. The BSP and sky load on the Pose
//! worker; the frame uses Studio's renderer without starting a game.

use std::{path::PathBuf, sync::Arc, time::Instant};

use scenario_edit::{geometry::Camera, render::lock};

use super::{App, map_pack::Picture, pieces::BackdropPicture, pose_level};
use crate::viewport::{Gpu, level::Loading};

/// A wide render that can be cropped to any of the authored HUD windows.
const SIZE: (u32, u32) = (1120, 480);

#[derive(Debug, PartialEq)]
enum Source {
    Open(u64),
    Disc(PathBuf, String),
}

#[derive(Default)]
pub(super) struct LevelBackdrop {
    source: Option<(wgpu::Device, Source)>,
    pending: Option<Loading<pose_level::PoseLevel>>,
    started: Option<Instant>,
    renderer: Option<Box<native_render::Renderer>>,
    tick: u32,
    result: Option<Result<Arc<Picture>, String>>,
}

impl std::fmt::Debug for LevelBackdrop {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("LevelBackdrop").field("source", &self.source).finish_non_exhaustive()
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The open level wins even when the HUD was opened from another map.
    /// With no open level, use the level the disc's HUD gallery reads from.
    pub(super) fn level_backdrop_picture(&mut self, gpu: &Gpu<'_>) -> BackdropPicture {
        let Some(ctx) = gpu.ctx else {
            return BackdropPicture::Unavailable("Level backdrop needs a renderer".into());
        };
        let source = if self.session.source().is_some() && self.loaded_map().is_some() {
            Some(Source::Open(self.session.world_rev()))
        } else {
            self.source().zip(self.menus_hud_map())
                .map(|(disc, map)| Source::Disc(disc.path().to_owned(), map))
        };
        let Some(source) = source else {
            self.board.level_backdrop = LevelBackdrop::default();
            return BackdropPicture::Unavailable("Open a level or a disc to see a level backdrop".into());
        };
        let mut stage = std::mem::take(&mut self.board.level_backdrop);
        if stage.source.as_ref().is_none_or(|(device, was)| device != &ctx.device || *was != source) {
            let load = match &source {
                Source::Open(_) => pose_level::preview_level(self, ctx).map(Loading::start),
                Source::Disc(_, map) => pose_level::level_load(self, map, ctx).map(Loading::start),
            };
            stage = LevelBackdrop { source: Some((ctx.device.clone(), source)), ..Default::default() };
            match load {
                Ok(load) => {
                    stage.started = Some(Instant::now());
                    stage.pending = Some(load);
                }
                Err(why) => stage.result = Some(Err(why)),
            }
        }
        let camera = stage.source.as_ref().and_then(|(_, source)| {
            matches!(source, Source::Open(_)).then(|| *self.session.camera())
        });
        let result = stage.picture(ctx, camera);
        self.board.level_backdrop = stage;
        result
    }
}

impl LevelBackdrop {
    fn picture(&mut self, ctx: &gfx::GfxContext, camera: Option<Camera>) -> BackdropPicture {
        if let Some(load) = self.pending.as_mut().and_then(Loading::poll).cloned() {
            let finished = match load {
                Ok(level) => self.draw(ctx, &lock(&level), camera),
                Err(why) => {
                    self.result = Some(Err(why));
                    true
                }
            };
            if finished {
                self.pending = None;
                self.renderer = None;
            } else {
                // A usable level frame is on screen. Refresh just the sky
                // when ready, without holding up a capture of the HUD.
                crate::perf::keep_animating("HUD sky");
            }
        } else if self.pending.is_some() && self.started.is_some_and(|at| at.elapsed().as_secs() >= 30) {
            self.pending = None;
            self.result = Some(Err("loading the level geometry timed out".into()));
        }
        match &self.result {
            Some(Ok(picture)) => BackdropPicture::Ready(picture.clone()),
            Some(Err(why)) => BackdropPicture::Unavailable(format!("Level backdrop unavailable: {why}")),
            None => {
                crate::perf::keep_drawing("HUD level backdrop");
                BackdropPicture::Reading("Drawing the level backdrop")
            }
        }
    }

    /// Keep the first render, then replace it once when the sky is ready.
    /// No game capture or sky pipeline can gate a usable level picture.
    fn draw(&mut self, ctx: &gfx::GfxContext, level: &pose_level::PoseLevel, camera: Option<Camera>) -> bool {
        let renderer = self.renderer.get_or_insert_with(|| Box::new(native_render::Renderer::with_options(
            ctx.clone(), SIZE, native_render::RenderOptions::default(),
        )));
        self.tick += 1;
        let (hosted, warming) = match level.hud_frame(renderer, camera, SIZE, self.tick) {
            Ok(frame) => frame,
            Err(why) => {
                self.result.get_or_insert(Err(why));
                return true;
            }
        };
        if warming && self.result.is_some() {
            return self.started.is_some_and(|at| at.elapsed().as_secs() >= 30);
        }
        let (width, height) = hosted.size;
        let picture = crate::headless::read_texture(&ctx.device, &ctx.queue, &hosted.colour)
            .map(|mut rgba| {
                rgba.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
                Arc::new(Picture { width, height, rgba })
            })
            .map_err(|why| format!("the level picture could not be read: {why}"));
        let finished = !warming || picture.is_err();
        if picture.is_ok() || self.result.is_none() {
            self.result = Some(picture);
        }
        finished
    }
}
