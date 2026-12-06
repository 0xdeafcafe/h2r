//! Which light lit a pixel (docs/extensions/agent/agent-api-render-checks.md,
//! "render.pick", `lights`, and "render.lights.mask"). Light passes draw
//! additively into the view's colour with no record of which light wrote a
//! pixel. On request, the next frame that walks draws each light's packets
//! a second time into a scratch target of the colour's format, cleared to
//! black, over the view's depth read-only, so what lands there is that
//! light's own contribution: the same pipelines, groups and scissors, so
//! the same discards and edges. The scratch is read back by a pick (one
//! texel per light and layer) or by a mask (the whole target, one light).
//! Disarmed it costs nothing: no stage asks for a pass, nothing is made.
//!
//! A draw that writes depth or stencil is not probed (a read-only depth
//! attachment cannot take it, and a second run would move the stencil the
//! real draw leaves); the answer counts them in `skipped`.
//!
//! The flow: [`arm`] a [`Request`]; the light stages of the next frame that
//! starts call [`begin`] and [`pass`] and run [`ProbePass::commands`] after
//! their own pass; [`frame_done`] (the frame graph's end of walk) seals the
//! frame's entries; [`take`] maps them a few frames on and answers.

use std::sync::{Arc, Mutex};

use gfx::RecordedDraw;

/// What to find out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    /// The lights at one point, as fractions of the view's target.
    Point { u: f32, v: f32 },
    /// Every pixel one light (its `light.skip<N>` number) touched.
    Mask { light: u32 },
}

/// One light's contribution at the point, on one layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lit {
    pub light: u32,
    pub layer: u8,
    /// The colour the light's draws left over black, as the target stores
    /// it (linear unless the target is sRGB).
    pub rgb: [f32; 3],
}

impl Lit {
    /// Rec. 709 luminance of [`Self::rgb`].
    pub fn luma(&self) -> f32 {
        0.2126 * self.rgb[0] + 0.7152 * self.rgb[1] + 0.0722 * self.rgb[2]
    }
}

/// A request's answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Point {
        /// The texel read and the target's size.
        texel: (u32, u32),
        size: (u32, u32),
        /// Every light and layer that left colour there, in light order.
        lit: Vec<Lit>,
        /// Draws not probed (they write depth or stencil).
        skipped: u32,
    },
    Mask {
        light: u32,
        size: (u32, u32),
        /// `size.0 * size.1` bytes, 255 where the light left colour.
        lit: Vec<u8>,
        skipped: u32,
    },
}

#[derive(Clone, Copy)]
enum Read {
    Texel(u32, u32),
    Full { w: u32, h: u32, padded: u32 },
}

struct Entry {
    light: u32,
    layer: u8,
    buffer: wgpu::Buffer,
    copy: Read,
}

struct Armed {
    seq: u64,
    request: Request,
    arm_walks: u64,
}

struct Recording {
    seq: u64,
    request: Request,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    scratch: wgpu::TextureView,
    device: wgpu::Device,
    entries: Vec<Entry>,
    skipped: u32,
}

struct Finished {
    seq: u64,
    done_walks: u64,
    request: Request,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    device: Option<wgpu::Device>,
    entries: Vec<Entry>,
    skipped: u32,
    /// Mapping callbacks' results, once started.
    mapped: Option<Vec<Arc<Mutex<Option<bool>>>>>,
}

struct Scratch {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Frames after a probed frame's end before its buffers are mapped: the
/// frame's submission is on its way by then.
const MAP_AFTER_WALKS: u64 = 2;

/// Answers kept for [`take`] after they are ready.
const KEEP: usize = 8;

/// The probe's state: one per process ([`arm`] and the rest), or a private
/// one in a test.
#[derive(Default)]
pub struct Hub {
    next: u64,
    walks: u64,
    armed: Option<Armed>,
    recording: Option<Recording>,
    finished: Vec<Finished>,
    scratch: Option<Scratch>,
}

/// What a light stage gets when a probe frame is on: the request and the
/// scratch target its probe passes draw into.
pub struct Begun {
    pub request: Request,
    pub scratch: wgpu::TextureView,
}

/// One light's probe commands for a frame ([`Hub::pass`]).
pub struct ProbePass {
    scratch: wgpu::Texture,
    scratch_view: wgpu::TextureView,
    depth: wgpu::TextureView,
    groups: Vec<Group>,
}

struct Group {
    packets: Vec<RecordedDraw>,
    buffer: wgpu::Buffer,
    copy: Read,
}

impl ProbePass {
    /// Issues the passes and copies into `encoder`, after the light's own
    /// pass. Idempotent: it may run on a scratch encoder as well.
    pub fn commands(&self, encoder: &mut wgpu::CommandEncoder) {
        for group in &self.groups {
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("light probe"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.scratch_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    // Read-only: no ops. The depth the real pass drew over.
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth,
                        depth_ops: None,
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Err(e) = gfx::renderer::encode_in_pass(&mut pass, &group.packets) {
                    logging::error_once!(target: "native_render", "light probe: {e}; the pass is dropped");
                }
            }
            let (origin, extent, bytes_per_row, rows) = match group.copy {
                Read::Texel(x, y) => (
                    wgpu::Origin3d { x, y, z: 0 },
                    wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    wgpu::COPY_BYTES_PER_ROW_ALIGNMENT,
                    1,
                ),
                Read::Full { w, h, padded } => (
                    wgpu::Origin3d::ZERO,
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    padded,
                    h,
                ),
            };
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.scratch,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &group.buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(rows),
                    },
                },
                extent,
            );
        }
    }

    /// How many probe passes the commands begin.
    pub fn passes(&self) -> usize {
        self.groups.len()
    }

    /// How many draws they issue.
    pub fn draws(&self) -> usize {
        self.groups.iter().map(|g| g.packets.len()).sum()
    }
}

impl Hub {
    /// Arms `request` for the next frame that starts; replaces one still
    /// waiting. The number is [`Self::take`]'s.
    pub fn arm(&mut self, request: Request) -> u64 {
        self.next += 1;
        let seq = self.next;
        self.recording = None;
        self.armed = Some(Armed { seq, request, arm_walks: self.walks });
        seq
    }

    /// Whether a request is waiting for its frame.
    pub fn armed(&self) -> bool {
        self.armed.is_some()
    }

    /// A light stage's ask, in a frame that started after the arming:
    /// the request and the scratch target of `size` and `format`. `None`
    /// when nothing is armed, the frame began before the arming, or the
    /// stage draws into a target of another size than the first one the
    /// frame probed (another view).
    pub fn begin(&mut self, device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) -> Option<Begun> {
        let armed = self.armed.as_ref()?;
        if self.walks <= armed.arm_walks || size.0 == 0 || size.1 == 0 {
            return None;
        }
        if let Some(rec) = &self.recording {
            return (rec.size == size && rec.format == format)
                .then(|| Begun { request: rec.request, scratch: rec.scratch.clone() });
        }
        if !matches!(&self.scratch, Some(s) if s.size == size && s.format == format) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("light probe scratch"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.scratch = Some(Scratch { size, format, texture, view });
        }
        let scratch = self.scratch.as_ref()?.view.clone();
        let (seq, request) = (armed.seq, armed.request);
        self.recording = Some(Recording {
            seq,
            request,
            size,
            format,
            scratch: scratch.clone(),
            device: device.clone(),
            entries: Vec::new(),
            skipped: 0,
        });
        Some(Begun { request, scratch })
    }

    /// Counts draws the probe could not take ([`Begun`]'s frame).
    pub fn skipped(&mut self, draws: u32) {
        if let Some(rec) = &mut self.recording {
            rec.skipped += draws;
        }
    }

    /// The probe commands for one light's `groups` (layer, packets drawn
    /// into the scratch target `begin` gave). A pick takes one group per
    /// layer and reads a texel of each; a mask takes only the light it
    /// names, all its packets as one group. `None` when the frame is not
    /// being probed, or for another light than a mask's.
    pub fn pass(
        &mut self,
        light: u32,
        depth: &wgpu::TextureView,
        groups: Vec<(u8, Vec<RecordedDraw>)>,
    ) -> Option<ProbePass> {
        let scratch = self.scratch.as_ref()?;
        let rec = self.recording.as_mut()?;
        if matches!(rec.request, Request::Mask { light: n } if n != light) {
            return None;
        }
        let groups: Vec<_> = match rec.request {
            Request::Mask { .. } => {
                let all: Vec<RecordedDraw> = groups.into_iter().flat_map(|(_, p)| p).collect();
                if all.is_empty() { Vec::new() } else { vec![(0, all)] }
            }
            Request::Point { .. } => groups.into_iter().filter(|(_, p)| !p.is_empty()).collect(),
        };
        if groups.is_empty() {
            return None;
        }
        let (w, h) = rec.size;
        let bytes = rec.format.block_copy_size(None)?;
        let copy = match rec.request {
            Request::Point { u, v } => {
                let x = ((u.clamp(0.0, 1.0) * w as f32) as u32).min(w - 1);
                let y = ((v.clamp(0.0, 1.0) * h as f32) as u32).min(h - 1);
                Read::Texel(x, y)
            }
            Request::Mask { .. } => Read::Full { w, h, padded: (w * bytes).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) },
        };
        let size = match copy {
            Read::Texel(..) => u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
            Read::Full { h, padded, .. } => u64::from(padded) * u64::from(h),
        };
        let mut made = Vec::new();
        for (layer, packets) in groups {
            let buffer = rec.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("light probe readback"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            rec.entries.push(Entry { light, layer, buffer: buffer.clone(), copy });
            made.push(Group { packets, buffer, copy });
        }
        Some(ProbePass {
            scratch: scratch.texture.clone(),
            scratch_view: scratch.view.clone(),
            depth: depth.clone(),
            groups: made,
        })
    }

    /// A frame's walk has ended: its probed entries are sealed for
    /// [`Self::take`]. A request whose frame walked with no light stage
    /// answers empty.
    pub fn frame_done(&mut self) {
        self.walks += 1;
        let Some((seq, request, arm_walks)) = self.armed.as_ref().map(|a| (a.seq, a.request, a.arm_walks)) else {
            return;
        };
        if let Some(rec) = self.recording.take().filter(|r| r.seq == seq) {
            self.armed = None;
            self.finished.push(Finished {
                seq,
                done_walks: self.walks,
                request: rec.request,
                size: rec.size,
                format: rec.format,
                device: Some(rec.device),
                entries: rec.entries,
                skipped: rec.skipped,
                mapped: None,
            });
        } else if self.walks >= arm_walks + 2 {
            self.armed = None;
            self.finished.push(Finished {
                seq,
                done_walks: self.walks,
                request,
                size: (0, 0),
                format: wgpu::TextureFormat::Rgba8Unorm,
                device: None,
                entries: Vec::new(),
                skipped: 0,
                mapped: None,
            });
        }
        if self.finished.len() > KEEP {
            self.finished.remove(0);
        }
    }

    /// The request `seq`'s answer: `None` until its frame has walked and
    /// its readbacks have mapped, `Err` when it was replaced or cannot be
    /// read.
    pub fn take(&mut self, seq: u64) -> Option<Result<Answer, String>> {
        let Some(at) = self.finished.iter().position(|f| f.seq == seq) else {
            return match &self.armed {
                Some(a) if a.seq == seq => None,
                _ => Some(Err("the request was replaced by a newer one, or already answered".into())),
            };
        };
        let walks = self.walks;
        let f = &mut self.finished[at];
        if walks < f.done_walks + MAP_AFTER_WALKS {
            return None;
        }
        if f.mapped.is_none() {
            f.mapped = Some(
                f.entries
                    .iter()
                    .map(|e| {
                        let flag = Arc::new(Mutex::new(None));
                        let set = Arc::clone(&flag);
                        e.buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                            *set.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.is_ok());
                        });
                        flag
                    })
                    .collect(),
            );
        }
        if let Some(device) = &f.device {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        let flags = f.mapped.as_ref()?;
        let states: Vec<Option<bool>> = flags.iter().map(|s| *s.lock().unwrap_or_else(|e| e.into_inner())).collect();
        if states.iter().any(Option::is_none) {
            return None;
        }
        let f = self.finished.remove(at);
        Some(if states.iter().all(|s| *s == Some(true)) { f.decode() } else { Err("a probe readback failed to map".into()) })
    }
}

impl Finished {
    fn decode(self) -> Result<Answer, String> {
        let (w, h) = self.size;
        let format = self.format;
        let bytes = format.block_copy_size(None).unwrap_or(4) as usize;
        match self.request {
            Request::Point { u, v } => {
                let texel = (((u.clamp(0.0, 1.0) * w as f32) as u32).min(w.max(1) - 1), ((v.clamp(0.0, 1.0) * h as f32) as u32).min(h.max(1) - 1));
                let mut lit = Vec::new();
                for e in &self.entries {
                    let data = e.buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
                    let rgb = decode_texel(format, &data[..bytes])
                        .ok_or_else(|| format!("the colour format {format:?} is not read by the light probe"))?;
                    if rgb.iter().any(|c| *c > 0.0) {
                        lit.push(Lit { light: e.light, layer: e.layer, rgb });
                    }
                }
                // A light's several runs in a frame (receivers of a shadow
                // sequence, say) add up on their layer.
                lit.sort_by_key(|l: &Lit| (l.light, l.layer));
                lit.dedup_by(|b, a| {
                    let same = (a.light, a.layer) == (b.light, b.layer);
                    if same {
                        a.rgb = [a.rgb[0] + b.rgb[0], a.rgb[1] + b.rgb[1], a.rgb[2] + b.rgb[2]];
                    }
                    same
                });
                Ok(Answer::Point { texel, size: self.size, lit, skipped: self.skipped })
            }
            Request::Mask { light } => {
                let mut mask = vec![0u8; (w * h) as usize];
                for e in &self.entries {
                    let Read::Full { padded, .. } = e.copy else { continue };
                    let data = e.buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
                    for y in 0..h as usize {
                        for x in 0..w as usize {
                            let at = y * padded as usize + x * bytes;
                            let rgb = decode_texel(format, &data[at..at + bytes])
                                .ok_or_else(|| format!("the colour format {format:?} is not read by the light probe"))?;
                            if rgb.iter().any(|c| *c > 0.0) {
                                mask[y * w as usize + x] = 255;
                            }
                        }
                    }
                }
                Ok(Answer::Mask { light, size: self.size, lit: mask, skipped: self.skipped })
            }
        }
    }
}

/// A texel's colour as floats, for the formats a view's colour is.
pub fn decode_texel(format: wgpu::TextureFormat, b: &[u8]) -> Option<[f32; 3]> {
    use wgpu::TextureFormat as F;
    let unorm = |n: u8| f32::from(n) / 255.0;
    match format {
        F::Rgba8Unorm | F::Rgba8UnormSrgb => Some([unorm(b[0]), unorm(b[1]), unorm(b[2])]),
        F::Bgra8Unorm | F::Bgra8UnormSrgb => Some([unorm(b[2]), unorm(b[1]), unorm(b[0])]),
        F::Rgba16Float => {
            let h = |i: usize| half_to_f32(u16::from_le_bytes([b[i], b[i + 1]]));
            Some([h(0), h(2), h(4)])
        }
        _ => None,
    }
}

fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let frac = f32::from(h & 0x3ff);
    match exp {
        0 => sign * frac * 2f32.powi(-24),
        31 if frac == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
    }
}

static HUB: Mutex<Option<Hub>> = Mutex::new(None);

fn hub<T>(f: impl FnOnce(&mut Hub) -> T) -> T {
    f(HUB.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Hub::default))
}

/// [`Hub::arm`] on the process's hub.
pub fn arm(request: Request) -> u64 {
    hub(|h| h.arm(request))
}

/// Whether a request waits for its frame: one atomic-cheap check a light
/// stage makes before anything else.
pub fn armed() -> bool {
    hub(|h| h.armed())
}

/// [`Hub::begin`] on the process's hub.
pub fn begin(device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) -> Option<Begun> {
    hub(|h| h.begin(device, size, format))
}

/// [`Hub::skipped`] on the process's hub.
pub fn skipped(draws: u32) {
    hub(|h| h.skipped(draws));
}

/// [`Hub::pass`] on the process's hub.
pub fn pass(
    light: u32,
    depth: &wgpu::TextureView,
    groups: Vec<(u8, Vec<RecordedDraw>)>,
) -> Option<ProbePass> {
    hub(|h| h.pass(light, depth, groups))
}

/// [`Hub::frame_done`] on the process's hub: the frame graph's end of walk.
pub(crate) fn frame_done() {
    hub(Hub::frame_done);
}

/// [`Hub::take`] on the process's hub.
pub fn take(seq: u64) -> Option<Result<Answer, String>> {
    hub(|h| h.take(seq))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_decode() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0), 0.0);
    }

    #[test]
    fn texels_decode_by_format() {
        use wgpu::TextureFormat as F;
        assert_eq!(decode_texel(F::Rgba8Unorm, &[255, 0, 51, 9]), Some([1.0, 0.0, 0.2]));
        assert_eq!(decode_texel(F::Bgra8Unorm, &[51, 0, 255, 9]), Some([1.0, 0.0, 0.2]));
        assert_eq!(decode_texel(F::R32Uint, &[0; 4]), None);
    }
}
