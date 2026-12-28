//! The speaker's head, drawn close up with the mouth as far open as the
//! curve has it. One picture is kept on the GPU while the page shows it.

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;

use crate::app::App;
use crate::app::anim::GraphKey;
use crate::app::lips::FaceTrack;
use crate::app::art_reads::is_reading;
use crate::app::lipsync_face::{FaceRenderer, FaceView, MAX_DRAWN};
use crate::viewport::Gpu;

/// Pixels drawn for each one shown, a side.
const FINE: f32 = 2.0;
/// The least a side is drawn at.
const LEAST: u32 = 64;

/// The size of a picture `room` points large, `scale` pixels a point.
fn pixels(room: [f32; 2], scale: f32) -> [u32; 2] {
    let fine = scale.max(1.0) * FINE;
    // Both sides are held by the one much, so nothing is stretched.
    let much = fine.min(MAX_DRAWN as f32 / room[0].max(room[1]).max(1.0));
    room.map(|side| ((side * much).round() as u32).clamp(LEAST, MAX_DRAWN))
}

/// What a picture was made from.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    actor: GraphKey,
    byte: u8,
    facial: Option<[f32; 2]>,
    view: FaceView,
    size: [u32; 2],
    lit: bool,
}

/// A picture, and what is to be said of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shot {
    pub picture: TextureId,
    /// Why its mouth does not move as the game's does.
    pub note: Option<&'static str>,
}

struct Upload {
    id: ExternalTextureId,
    renderer: FaceRenderer,
}

#[derive(Default)]
pub(in crate::ui) struct Portrait {
    shown: Option<(Of, Result<Shot, String>)>,
    upload: Option<Upload>,
    seen: bool,
}

impl Portrait {
    /// Lets the picture go once a frame did not show it. At the end of
    /// every frame.
    pub(in crate::ui) fn end_frame(&mut self, gpu: &mut Gpu<'_>) {
        if !std::mem::take(&mut self.seen) {
            self.clear(gpu);
        }
    }

    fn clear(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(old) = self.upload.take() {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        self.shown = None;
    }

    /// The face of `actor`, its mouth open by `byte` of 255, in `room`
    /// points of `scale` pixels. While `held` it keeps the size it has.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn face(&mut self, app: &mut App, gpu: &mut Gpu<'_>, actor: TagId, s: &crate::app::lips::Showing, room: [f32; 2], scale: f32, held: bool) -> Result<Shot, String> {
        let was = self.shown.as_ref().map(|s| s.0.size).filter(|_| held);
        let at = app.lips.head;
        let byte = (s.open(at) * 255.0).round() as u8;
        let values = FaceTrack::ALL.map(|track| s.sheet.face_at(track, at));
        let facial = (values != FaceTrack::ALL.map(FaceTrack::neutral)).then_some(values);
        let of = Of { actor: app.anim_graph_key(actor), byte, facial, view: app.lips.view, size: was.unwrap_or_else(|| pixels(room, scale)), lit: app.lit() };
        self.shot(app, gpu, actor, of)
    }

    /// `actor`'s head from the front with its mouth shut, `side` points
    /// large on a display of `scale`: the picture and its size in pixels, or
    /// why it does not draw.
    pub(in crate::ui) fn front(&mut self, app: &mut App, gpu: &mut Gpu<'_>, actor: TagId, side: f32, scale: f32) -> Result<(TextureId, [u32; 2]), String> {
        let size = pixels([side; 2], scale);
        let of = Of { actor: app.anim_graph_key(actor), byte: 0, facial: None, view: FaceView::default(), size, lit: app.lit() };
        self.shot(app, gpu, actor, of).map(|shot| (shot.picture, size))
    }

    fn shot(&mut self, app: &mut App, gpu: &mut Gpu<'_>, actor: TagId, of: Of) -> Result<Shot, String> {
        self.seen = true;
        if let Some((made, shot)) = &self.shown
            && *made == of
        {
            return shot.clone();
        }
        let shot = self.draw(app, gpu, actor, &of);
        // Asked again while the disc sends it.
        if shot.as_ref().is_err_and(|why| is_reading(why)) {
            return shot;
        }
        self.shown = Some((of, shot.clone()));
        shot
    }

    fn draw(&mut self, app: &mut App, gpu: &mut Gpu<'_>, actor: TagId, of: &Of) -> Result<Shot, String> {
        let rig = of.facial.map(|_| app.lips_face_rig()).transpose()?;
        let facial = rig.as_deref().zip(of.facial);
        let face = app.face_pose_at(actor, f32::from(of.byte) / 255.0, None, true, facial).map_err(|e| e.to_string())?;
        let Some(model) = face.pose.model.as_ref() else { return Err(face.pose.notes.join(". ")) };
        if !self.upload.as_ref().is_some_and(|u| u.renderer.matches(model, of.size)) {
            self.clear(gpu);
            let renderer = FaceRenderer::new(gpu.device, gpu.queue, model, of.size);
            let view = renderer.texture().create_view(&Default::default());
            let id = gpu.renderer.register_external_texture(&view).map_err(|_| "The picture of the face could not be shown".to_owned())?;
            self.upload = Some(Upload { id, renderer });
        }
        let Some(upload) = &mut self.upload else { return Err("The face was not drawn".to_owned()) };
        upload.renderer.set_lit(of.lit);
        upload.renderer.render(gpu.device, gpu.queue, model, &of.view);
        let note = match face.drive.kind() {
            "none" => Some("This face has no mouth that moves. The line still gets its curve"),
            _ if face.drive.schematic() => Some("Only the jaw moves on this face"),
            _ => None,
        };
        Ok(Shot { picture: upload.id.texture_id(), note })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_finer_than_the_screen_and_never_stretched() {
        assert_eq!(pixels([600.0, 400.0], 1.0), [1200, 800]);
        assert_eq!(pixels([600.0, 400.0], 2.0), [2400, 1600]);
        let [w, h] = pixels([3000.0, 1500.0], 2.0);
        assert_eq!((w, h), (MAX_DRAWN, MAX_DRAWN / 2), "a large one is held to what can be drawn");
        assert_eq!(pixels([4.0, 4.0], 1.0), [LEAST; 2]);
    }
}
