//! A still of the open browser level for HUD Design. The model preview
//! already reads the level and shares its renderer layers with this page.

use std::sync::{Arc, mpsc};

use level_frame::{LevelFrame, Look};
use native_render::Renderer;
use scenario_edit::render::lock;

use super::{App, map_pack::Picture, pieces::BackdropPicture};
use crate::viewport::Gpu;

const SIZE: (u32, u32) = (1120, 480);

#[derive(Debug, Default)]
pub(super) struct LevelBackdrop {
    source: Option<(u64, wgpu::Device)>,
    pending: Option<Readback>,
    result: Option<Result<Arc<Picture>, String>>,
}

impl App {
    pub(super) fn level_backdrop_picture(&mut self, gpu: &Gpu<'_>) -> BackdropPicture {
        let Some(ctx) = gpu.ctx else {
            return BackdropPicture::Unavailable("Level backdrop needs a renderer".into());
        };
        if self.loaded_map().is_none() {
            self.board.level_backdrop = LevelBackdrop::default();
            return BackdropPicture::Unavailable("Open a level to see its backdrop".into());
        }
        let rev = self.session.world_rev();
        let mut stage = std::mem::take(&mut self.board.level_backdrop);
        if stage.source.as_ref().is_none_or(|(was, device)| *was != rev || device != &ctx.device) {
            stage = LevelBackdrop { source: Some((rev, ctx.device.clone())), ..Default::default() };
        }
        if stage.pending.is_none() && stage.result.is_none() {
            match self.preview_world(ctx) {
                Some(Ok(level)) => {
                    let level = lock(&level);
                    let open = self.session.camera();
                    let [forward, _, up] = open.basis();
                    let camera = level_frame::camera(open.eye(), forward, up, open.fov_y);
                    let camera = frame_types::RenderCamera { far: 4000.0, ..camera };
                    let camera = level_frame::fit_aspect(camera, SIZE.0 as f32 / SIZE.1 as f32);
                    let frame = LevelFrame {
                        camera, opaque: vec![level.opaque.clone()], after_lights: vec![level.after.clone()],
                        scene: Vec::new(), look: Look::noon(),
                    };
                    let mut renderer = Renderer::with_options(ctx.clone(), SIZE, native_render::RenderOptions::default());
                    stage.pending = Some(Readback::start(ctx, &frame.draw(&mut renderer, SIZE, 0).colour));
                }
                Some(Err(why)) => stage.result = Some(Err(why)),
                None => {}
            }
        }
        if let Some(result) = stage.pending.as_ref().and_then(Readback::finish) {
            stage.result = Some(result);
            stage.pending = None;
        }
        let result = match &stage.result {
            Some(Ok(picture)) => BackdropPicture::Ready(picture.clone()),
            Some(Err(why)) => BackdropPicture::Unavailable(format!("Level backdrop unavailable: {why}")),
            None => {
                crate::perf::keep_drawing("HUD level backdrop");
                BackdropPicture::Reading("Drawing the level backdrop")
            }
        };
        self.board.level_backdrop = stage;
        result
    }
}

#[derive(Debug)]
struct Readback {
    buffer: wgpu::Buffer,
    done: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    width: u32,
    height: u32,
    row: u32,
}

impl Readback {
    fn start(ctx: &gfx::GfxContext, texture: &wgpu::Texture) -> Self {
        let (width, height) = (texture.width(), texture.height());
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let row = (width * 4).div_ceil(align) * align;
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("HUD level backdrop readback"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut commands = ctx.device.create_command_encoder(&Default::default());
        commands.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(height) },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        ctx.queue.submit([commands.finish()]);
        let (send, done) = mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |mapped| { let _ = send.send(mapped); });
        Self { buffer, done, width, height, row }
    }

    fn finish(&self) -> Option<Result<Arc<Picture>, String>> {
        match self.done.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Some(Err(why.to_string())),
            Err(mpsc::TryRecvError::Disconnected) => return Some(Err("the level picture read stopped".into())),
            Err(mpsc::TryRecvError::Empty) => return None,
        }
        let bytes = match self.buffer.slice(..).get_mapped_range() {
            Ok(bytes) => bytes,
            Err(why) => return Some(Err(why.to_string())),
        };
        let mut rgba = Vec::with_capacity((self.width * self.height * 4) as usize);
        for row in bytes.chunks_exact(self.row as usize) {
            rgba.extend_from_slice(&row[..self.width as usize * 4]);
        }
        rgba.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
        Some(Ok(Arc::new(Picture { width: self.width, height: self.height, rgba })))
    }
}
