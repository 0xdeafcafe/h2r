//! The marker skin in the frame graph (docs/formats/game-markers/gametype-markers.md, "The
//! game"). The game publishes a [`Batch`] of the frame's markers
//! ([`crate::markers::publish`]); each game view of the frame gets one
//! stage after its last stage, which is after the transparents and the
//! post passes and before the overlay (the HUD). The stage draws the batch
//! on the scene's colour and depth with the view's view-projection,
//! against the W-buffer ([`WDepth`], nearer smaller, so no reversed
//! depth), inside the view's viewport.

use std::sync::{Arc, Mutex};

use frame_scene::D24_SCALE;
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, last_stages, nothing, texel_viewport};
use crate::markers::{self, Batch, Pass, Targets, WDepth};
use crate::markers_hill::{HillDepth, HillFrame, HillLook, HillPass};
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};

/// How far towards the eye a marker meets the scene's depth, in view
/// depth (world units): the scene's depth differs from the marker's by
/// rounding.
pub const RECEIVER_DEPTH_BIAS: f32 = 0.005;

/// Each device's pass for its attachment formats, kept across frames.
static PASSES: Mutex<
    Vec<(
        wgpu::Device,
        wgpu::TextureFormat,
        wgpu::TextureFormat,
        Arc<Pass>,
    )>,
> = Mutex::new(Vec::new());

/// Each device's hill pass for its attachment formats and the look it
/// was made with, kept across frames and made again for another look.
static HILL_PASSES: Mutex<
    Vec<(
        wgpu::Device,
        wgpu::TextureFormat,
        wgpu::TextureFormat,
        Arc<HillPass>,
    )>,
> = Mutex::new(Vec::new());

fn hill_pass_for(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    look: &Arc<HillLook>,
    colour: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
) -> Arc<HillPass> {
    let mut all = HILL_PASSES.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, _, _, pass)| Arc::ptr_eq(pass.look(), look));
    if let Some((_, _, _, pass)) = all
        .iter()
        .find(|(d, c, z, _)| d == device && *c == colour && *z == depth)
    {
        return Arc::clone(pass);
    }
    let made = Arc::new(HillPass::new(device, queue, Arc::clone(look), colour, depth, wgpu::CompareFunction::LessEqual));
    all.push((device.clone(), colour, depth, Arc::clone(&made)));
    made
}

fn pass_for(
    device: &wgpu::Device,
    colour: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
) -> Arc<Pass> {
    let mut all = PASSES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, _, pass)) = all
        .iter()
        .find(|(d, c, z, _)| d == device && *c == colour && *z == depth)
    {
        return Arc::clone(pass);
    }
    let made = Arc::new(Pass::new(device, colour, depth, false));
    all.push((device.clone(), colour, depth, Arc::clone(&made)));
    made
}

/// The marker stage of each game view, by the index of the op it follows,
/// from the batch the game last published. Empty when there is none.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let published = markers::published();
    // The editor's placement markers (`markers::Editor`), while their lease
    // holds. Not asked on wasm32, whose clock panics: it has no editor.
    let editor = if cfg!(target_arch = "wasm32") {
        None
    } else {
        markers::published_editor(timeline::host_clock::Instant::now())
    };
    if published.is_none() && editor.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, view) in last_stages(ops, Slot::in_game_view) {
        let Some(camera) = cameras.get(view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let (batch, bias) = view_batch(published.as_ref(), editor.as_deref(), camera.position);
        let stage = MarkerStage {
            batch,
            matrix: camera.view_projection(),
            depth: WDepth { far: camera.far, scale: D24_SCALE, bias },
            rect,
            editor: editor.is_some(),
        };
        out.push((i, SlotAt { slot: Slot::AfterPost, view }, Box::new(stage) as Box<dyn Stage>));
    }
    out
}

/// One view's batch and its depth bias: the game's markers, with the
/// editor's placement markers as the view's eye sees them added (their
/// glyphs grow with the eye's distance). With the editor's, the bias is the
/// larger of the two, so a glyph on the floor is not cut by rounding.
pub(crate) fn view_batch(
    published: Option<&Arc<Batch>>,
    editor: Option<&markers::Editor>,
    eye: [f32; 3],
) -> (Arc<Batch>, f32) {
    let Some(editor) = editor else {
        return (published.map_or_else(Default::default, Arc::clone), RECEIVER_DEPTH_BIAS);
    };
    let Some(published) = published else {
        return (Arc::new(editor.batch_for(eye)), markers::EDITOR_DEPTH_BIAS);
    };
    // The editor's faces under the game's, the lines after them.
    let mut batch = Batch::clone(published);
    let editor = editor.batch_for(eye);
    batch.tris.extend(editor.tris);
    batch.append_lines(&editor.lines, &editor.widths);
    (Arc::new(batch), markers::EDITOR_DEPTH_BIAS.max(RECEIVER_DEPTH_BIAS))
}

/// One view's markers.
struct MarkerStage {
    batch: Arc<Batch>,
    matrix: [[f32; 4]; 4],
    depth: WDepth,
    rect: (u32, u32, u32, u32),
    /// The batch has the editor's placement markers in it.
    editor: bool,
}

impl Stage for MarkerStage {
    fn name(&self) -> &'static str {
        "markers"
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encode_on(t).unwrap_or_else(|_| nothing()))
    }
}

impl MarkerStage {
    fn encode_on(&self, target: &ExternalAttachments) -> Result<ExternalEncoded, &'static str> {
        let viewport = texel_viewport(self.rect, target.size);
        let pass = pass_for(&target.device, target.color_format, target.depth_format);
        let prepared = pass
            .prepare(&target.device, self.matrix, &self.batch, Some(self.depth), [viewport[2], viewport[3]])
            .ok_or("marker stage has no markers")?;
        // The hills' retail strips, under the skin and the lines.
        let hill = markers::published_hill().and_then(|look| {
            let hill = hill_pass_for(&target.device, &target.queue, &look, target.color_format, target.depth_format);
            let frame = HillFrame {
                matrix: self.matrix,
                depth: HillDepth::W { far: self.depth.far, scale: self.depth.scale, bias: self.depth.bias },
                time: self.batch.hill_time,
                srgb: false,
            };
            hill.prepare(&target.device, &frame, &self.batch.hill)
        });
        markers::note_drawn();
        if self.editor {
            markers::note_editor_drawn();
        }
        let (colour, depth) = (target.color.clone(), target.depth.clone());
        let stencil = target.depth_format.has_stencil_aspect();
        Ok(ExternalEncoded {
            ranges: 1,
            draws: prepared.draws() + usize::from(hill.is_some()),
            passes: 1 + usize::from(hill.is_some()),
            commands: Box::new(move |encoder| {
                if let Some(hill) = &hill {
                    record_hill(encoder, hill, &colour, &depth, stencil, viewport);
                }
                prepared.record(
                    encoder,
                    &Targets {
                        color: &colour,
                        depth: &depth,
                    },
                    Some(viewport),
                );
            }),
        })
    }
}

/// The hills' strips in a pass of their own on the view's colour and
/// depth, both loaded and kept, inside `viewport`.
fn record_hill(
    encoder: &mut wgpu::CommandEncoder,
    hill: &crate::markers_hill::HillPrepared,
    colour: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    stencil: bool,
    [x, y, w, h]: [f32; 4],
) {
    fn kept<V>() -> wgpu::Operations<V> {
        wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
    }
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("hill strips"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: colour,
            depth_slice: None,
            resolve_target: None,
            ops: kept(),
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(kept()),
            stencil_ops: stencil.then(kept::<u32>),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(x, y, w, h, 0.0, 1.0);
    hill.draw(&mut pass);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markers::{Editor, EditorVertex, Vertex};

    fn editor() -> Editor {
        let v = EditorVertex { position: [1.0, 0.0, -80.0], center: [0.0, 0.0, -80.0], colour: [1.0; 4] };
        Editor { tris: vec![v; 3], lines: vec![Vertex { position: [0.0; 3], colour: [1.0; 4] }; 2], widths: vec![3.0] }
    }

    #[test]
    fn the_games_markers_alone_keep_their_bias() {
        let mut game = Batch::default();
        game.push_line([0.0; 3], [1.0; 3], [1.0; 4]);
        let game = Arc::new(game);
        let (batch, bias) = view_batch(Some(&game), None, [0.0; 3]);
        assert!(Arc::ptr_eq(&batch, &game));
        assert_eq!(bias, RECEIVER_DEPTH_BIAS);
    }

    #[test]
    fn the_editors_markers_join_the_view_grown_for_its_eye() {
        let (batch, bias) = view_batch(None, Some(&editor()), [0.0; 3]);
        assert_eq!((batch.tris.len(), batch.lines.len()), (3, 2));
        assert_eq!(batch.tris[0].position, [2.0, 0.0, -80.0]);
        assert_eq!(bias, markers::EDITOR_DEPTH_BIAS);

        let mut game = Batch::default();
        game.push_tri([[0.0; 3]; 3], [1.0; 4]);
        game.push_line([0.0; 3], [1.0; 3], [1.0; 4]);
        let (both, bias) = view_batch(Some(&Arc::new(game)), Some(&editor()), [0.0; 3]);
        assert_eq!((both.tris.len(), both.lines.len()), (6, 4), "the game's and the editor's");
        assert!(bias >= RECEIVER_DEPTH_BIAS);
        assert_eq!(both.line_width(0), markers::DEFAULT_LINE_WIDTH, "the game's line keeps no width of its own");
        assert_eq!(both.line_width(1), 3.0, "the editor's line keeps its width after the game's");
    }
}
