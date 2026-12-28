//! The posed character by the game's renderer, in a page: the picture of one
//! object every screen there has (`app::object_picture`), in the lamps and
//! before the background of the Rig screen.

use super::*;
use crate::app::object_picture::{Floor, Set, Shot, Stands, Stood};
use crate::app::pose_stage::backdrop_scene;

/// `model` as he stands, or `None` while the preview stands in for him: the
/// renderer's chip ([`Notice`]) says why.
pub(super) fn game_picture(
    app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn,
) -> Option<TextureId> {
    st.save_picture = None;
    match st.whole.follow(app, &[c.object], gpu.ctx) {
        Stands::Ready { .. } => {}
        Stands::Reading => {
            st.notice = Notice::Loading;
            return None;
        }
        Stands::Refused(why) => {
            st.notice = Notice::Preview(why.to_owned());
            return None;
        }
    }
    let Drawn { size, background, light, lit, .. } = drawn;
    let set = Set { light: light.object_light(camera), background, scene: backdrop_scene(camera, size, model, &light) };
    let shot = Shot { camera: *camera, size, seconds: None, flat: !lit, background: background.clear_f64(), floor: Floor::Under, backdrop: None };
    let stood = Stood { nodes: Some(model.nodes.clone()), ..Stood::alone(c.object) };
    let picture = st.whole.draw_in(app, gpu, shot, &[stood], set);
    if picture.is_some() && st.whole.stage_texture().is_some() {
        st.drawn = Some(drawn);
        st.save_picture = Some(download);
    }
    st.notice = if picture.is_some() { Notice::Game(st.whole.lacked().to_vec()) } else { Notice::Loading };
    picture
}

/// WebGPU maps a buffer after returning to the browser. The callback
/// signals completion and the next UI frame hands the file to the host.
struct Pixels {
    bytes: wgpu::Buffer,
    status: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    stride: usize,
    width: usize,
    ready: bool,
}

impl Pixels {
    fn copy(gpu: &Gpu<'_>, texture: &wgpu::Texture, size: [u32; 2]) -> Result<Self, String> {
        let [w, h] = size;
        if [texture.width(), texture.height()] != size || texture.format() != wgpu::TextureFormat::Rgba8Unorm {
            return Err("The picture is changing size".into());
        }
        let row = (w * 4).div_ceil(256) * 256;
        let bytes = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Pose PNG"),
            size: u64::from(row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo {
            buffer: &bytes,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
        }, texture.size());
        gpu.queue.submit([enc.finish()]);
        let (send, status) = std::sync::mpsc::channel();
        bytes.slice(..).map_async(wgpu::MapMode::Read, move |done| { let _ = send.send(done); });
        Ok(Self { bytes, status, stride: row as usize, width: w as usize, ready: false })
    }

    fn mapped(&mut self) -> Result<bool, String> {
        use std::sync::mpsc::TryRecvError;
        if !self.ready {
            match self.status.try_recv() {
                Ok(Ok(())) => self.ready = true,
                Err(TryRecvError::Empty) => return Ok(false),
                _ => return Err("The browser could not read the picture".into()),
            }
        }
        Ok(true)
    }

    fn read_rgba(&self) -> Result<Vec<u8>, String> {
        let data = self.bytes.slice(..).get_mapped_range().map_err(|why| why.to_string())?;
        let out = data.chunks_exact(self.stride).flat_map(|row| row[..self.width * 4].iter().copied()).collect();
        drop(data);
        self.bytes.unmap();
        Ok(out)
    }
}

fn download(st: &mut PoseUi, app: &mut App, gpu: &mut Gpu<'_>, drawn: Drawn) -> Result<bool, String> {
    use crate::app::pose_background::{self, Background, Kind};
    use image::ImageEncoder;
    let size = drawn.size;
    let mut copies = Vec::new();
    if drawn.background.kind == Kind::Transparent {
        let model = st.picture.as_ref().and_then(|(_, face)| face.as_ref().ok())
            .and_then(|face| face.pose.model.as_ref()).ok_or("No posed model")?;
        let camera = drawn.view.camera(model, size);
        let object = drawn.key.object;
        let stood = Stood { nodes: Some(model.nodes.clone()), ..Stood::alone(object) };
        let time = app.object_clock.now();
        // Hold the pose and material clock for both clears. Each copy is
        // submitted before the next clear can overwrite the colour target.
        for background in [Background::colour([0.0; 3]), Background::colour([1.0; 3]), drawn.background] {
            let scene = backdrop_scene(&camera, size, model, &drawn.light);
            let set = Set { light: drawn.light.object_light(&camera), background, scene };
            let shot = Shot { camera, size, seconds: Some(time), flat: !drawn.lit, background: background.clear_f64(), floor: Floor::Under, backdrop: None };
            st.whole.draw_in(app, gpu, shot, std::slice::from_ref(&stood), set).ok_or("The picture is still loading")?;
            // Restore the stage after capturing the two matte frames.
            if background.kind == Kind::Transparent {
                break;
            }
            copies.push(Pixels::copy(gpu, st.whole.stage_texture().ok_or("No colour target")?, size)?);
        }
    } else {
        copies.push(Pixels::copy(gpu, st.whole.stage_texture().ok_or("No colour target")?, size)?);
    }
    let finish = move || -> Result<Option<Vec<u8>>, String> {
        for copy in &mut copies {
            if !copy.mapped()? {
                return Ok(None);
            }
        }
        let mut rgba = copies[0].read_rgba()?;
        if let Some(white) = copies.get(1) {
            rgba = pose_background::matte(&rgba, &white.read_rgba()?);
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&rgba, size[0], size[1], image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(Some(png))
    };
    let mut finish = finish;
    st.finish_picture = Some(Box::new(move |app| {
        match finish() {
            Ok(None) => return false,
            Ok(Some(png)) => app.download_picture("pose", png),
            Err(why) => {
                app.log_only(format!("Pose picture: {why}"));
                app.pose.said = Some(Err("The picture could not be saved".into()));
            }
        }
        true
    }));
    crate::perf::keep_drawing("pose-picture-save");
    Ok(false)
}
