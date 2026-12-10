//! Halo 3's camera exposure, driven each frame by the frame's luminance
//! as retail drives it (docs/games/h3/materials.md, "Exposure"; evidence
//! in docs/games/h3/notes/2026-12-06-auto-exposure-evidence.md).
//!
//! - [`Law`]: default.xex 0x8216b4b8, the stops' step toward the target.
//! - [`measure`]: the `exposure_downsample` pixel shader over the grid of
//!   the frame's mean luminance, weighted by `auto_exposure_weight`.
//! - [`Reducer`]: the frame's grid on the GPU (`exposure.wgsl`), read back
//!   a few frames late as retail reads its half a frame late.
//! - [`Live`]: what the H3 world ([`crate::world::H3World`]) and the
//!   frame graph's measure stage (`frame_graph::h3_exposure`) share.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use level_packs::lightmap_bundle::{Bundle, Exposure, ExposureWeights, Feedback};

use crate::world::{Camera, alt_exposure_of_stops, clamp_stops, exposure_of_stops};

/// The targets 0x8216b4b8 keeps, one a frame (`state + 0x14`, the index
/// at `+0x104` wraps at 0x3c).
pub const RING: usize = 60;

/// Retail's frames a second: the window's frames are `window` seconds
/// times the game's ticks a second (0x8216ba68 reads the `u16` at `+4` of
/// the game time globals, 30 in Halo 3), and its frame, which this law
/// steps once each, is drawn at that rate.
pub const TICKS_PER_SECOND: f32 = 30.0;

/// The step's cap against the distance: the rate is at most `0.05 *
/// |stops - target|` (the `f32` at 0x82022838, 0x3d4ccccd).
pub const RAMP: f32 = f32::from_bits(0x3d4c_cccd);

/// `exposure_downsample`'s `c255.x`, added to each luminance before its
/// log and to the mean before the blend's.
pub const EPSILON: f32 = f32::from_bits(0x3727_c5ac);

/// The measure's grid when the bundle carries no weight map: the size of
/// `auto_exposure_weight` and of the surface `exposure_downsample` reads
/// (Halo 3's 1152 by 640 frame, a 4x4 block and two 4x4 Gaussian
/// downsamples: 18 by 10).
pub const GRID: (u32, u32) = (18, 10);

/// The law's settings when the bundle carries none (an import before
/// they were): `globals\default`'s `cfxs`, the last tag of retail's chain
/// (rate 0.01, window 1/30 s, blend 0).
pub const GLOBALS_FEEDBACK: Feedback = Feedback {
    rate: f32::from_bits(0x3c23_d70a),
    window: f32::from_bits(0x3d08_8889),
    blend: 0.0,
};

/// default.xex 0x8216b4b8 with its settings (`cfxs` through 0x8216ae48):
/// each frame the target, clamped, is kept in a ring of the last
/// [`RING`], and the stops move toward it by at most `rate` of the way.
#[derive(Clone, Debug, PartialEq)]
pub struct Law {
    pub exposure: Exposure,
    pub feedback: Feedback,
    /// `state + 0xc`: the stops drawn with (0x8216bce0).
    pub stops: f32,
    /// `state + 0x8`: the stops at the start of the last step, which the
    /// measure is taken against.
    pub previous: f32,
    ring: [f32; RING],
    at: usize,
}

impl Law {
    /// The law at its start: the stops at the settings' `exposure`,
    /// clamped (**S**: where retail's state starts is not traced), and an
    /// empty ring (**S**: zeroes).
    pub fn new(exposure: Exposure, feedback: Feedback) -> Self {
        let stops = clamp_stops(exposure.exposure, &exposure);
        Self { exposure, feedback, stops, previous: stops, ring: [0.0; RING], at: 0 }
    }

    /// The frames of the window, as 0x8216ba68 counts them: `window *
    /// ticks a second`, truncated, from 1 to [`RING`].
    pub fn window_frames(&self) -> usize {
        let n = (TICKS_PER_SECOND * self.feedback.window) as i32;
        n.clamp(1, RING as i32) as usize
    }

    /// The target of a frame whose measure is `measure` (the log2
    /// luminance [`measure`] gives; `None` before the first, which
    /// retail reads as 0): `previous + auto_exposure_target - measure`
    /// with the feedback on, else the settings' `exposure`.
    pub fn target(&self, measure: Option<f32>) -> f32 {
        if self.exposure.auto {
            self.previous + self.exposure.auto_target - measure.unwrap_or(0.0)
        } else {
            self.exposure.exposure
        }
    }

    /// One frame of 0x8216b4b8: the target clamped to the settings'
    /// bounds and kept; the stops move toward it only when they are below
    /// (above) every target of the window, by `(1 - r) * stops + r *
    /// target`, `r = min(rate, 0.05 * |stops - target|)`. Gives the stops.
    pub fn step(&mut self, measure: Option<f32>) -> f32 {
        let target = self.target(measure);
        self.previous = self.stops;
        let target = clamp_stops(target, &self.exposure);
        self.ring[self.at] = target;
        self.at = (self.at + 1) % RING;
        let c = self.stops;
        let moves = if c < target {
            c < self.recent().fold(f32::MAX, f32::min)
        } else if c > target {
            c > self.recent().fold(f32::MIN, f32::max)
        } else {
            false
        };
        if moves {
            let r = self.feedback.rate.min((c - target).abs() * RAMP);
            self.stops = (1.0 - r) * c + r * target;
        }
        self.stops
    }

    /// The last [`Law::window_frames`] targets, the newest last.
    fn recent(&self) -> impl Iterator<Item = f32> + '_ {
        let n = self.window_frames();
        (0..n).map(move |k| self.ring[(self.at + RING - n + k) % RING])
    }
}

/// `exposure_downsample` (rasterizer explicit shader 0x23) over a `w` by
/// `h` grid of the frame's mean luminance, row 0 the top, with the weight
/// map's texels (0 to 1) on the same grid: 32 bilinear taps of both at
/// `(w / 2 + x, h / 2 + y)` texels, `x` in -3, -1, 1, 3 and `y` the odd
/// numbers -7 to 7, each the mean of the four texels at that corner
/// (**S**: clamped at the edges). The weighted mean of `log2(Y + 1e-5)`
/// and the log of the weighted mean, blended by `blend`:
///
/// ```text
/// blend * log2(1e-5 + sum(w Y) / sum(w)) + (1 - blend) * sum(w log2(Y + 1e-5)) / sum(w)
/// ```
///
/// `None` where the taps weigh nothing.
pub fn measure(grid: &[f32], weights: &[f32], w: usize, h: usize, blend: f32) -> Option<f32> {
    if w == 0 || h == 0 || grid.len() < w * h || weights.len() < w * h {
        return None;
    }
    let tap = |map: &[f32], cx: i32, cy: i32| -> f32 {
        let at = |x: i32, y: i32| map[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize];
        0.25 * (at(cx - 1, cy - 1) + at(cx, cy - 1) + at(cx - 1, cy) + at(cx, cy))
    };
    let (ox, oy) = ((w / 2) as i32, (h / 2) as i32);
    let (mut sw, mut swy, mut swl) = (0.0f32, 0.0f32, 0.0f32);
    for x in [-3, -1, 1, 3] {
        for y in [-7, -5, -3, -1, 1, 3, 5, 7] {
            let (cx, cy) = (ox + x, oy + y);
            let (lum, weight) = (tap(grid, cx, cy), tap(weights, cx, cy));
            sw += weight;
            swy += weight * lum;
            swl += weight * (lum + EPSILON).abs().log2();
        }
    }
    if sw <= 0.0 || !sw.is_finite() {
        return None;
    }
    let m = blend * (EPSILON + swy / sw).abs().log2() + (1.0 - blend) * (swl / sw);
    m.is_finite().then_some(m)
}

/// The luminance retail measures, of a colour the H3 family wrote to
/// Halo 2's frame (`h3_to_screen`: the tone curve `1.5 x - 0.5 x^3` of the
/// exposed colour clamped to 0..1, then gamma 2): the exposed colour back
/// (`x = 2 sin(asin(v^2) / 3)`), then `downsample_4x4_block_bloom`'s
/// `intensity_vector` (0.299, 0.587, 0.114; default.xex 0x82000b2c,
/// 0x82000b18, 0x82000b1c). The CPU copy of `exposure.wgsl`'s.
pub fn luminance(frame: [f32; 3]) -> f32 {
    let x = frame.map(|v| 2.0 * ((v * v).clamp(0.0, 1.0).asin() / 3.0).sin());
    INTENSITY[0] * x[0] + INTENSITY[1] * x[1] + INTENSITY[2] * x[2]
}

/// `intensity_vector` ([`luminance`]).
pub const INTENSITY: [f32; 3] = [0.299, 0.587, 0.114];

/// The weight map as the measure reads it: the bundle's texels over 255,
/// or 1 at every texel of [`GRID`] (logged) without one.
pub fn weights_of(w: Option<&ExposureWeights>) -> (u32, u32, Vec<f32>) {
    match w.filter(|w| w.width > 0 && w.height > 0 && w.texels.len() == (w.width * w.height) as usize) {
        Some(w) => (w.width, w.height, w.texels.iter().map(|&t| f32::from(t) / 255.0).collect()),
        None => {
            logging::warn_once!(target: "native_render", "the halo 3 bundle carries no exposure weight map: the luminance measure weighs the frame evenly");
            (GRID.0, GRID.1, vec![1.0; (GRID.0 * GRID.1) as usize])
        }
    }
}

/// What the H3 world and the frame graph's measure stage share: the
/// weight map, the newest measure, and the GPU reducer.
pub struct Live {
    pub grid: (u32, u32),
    pub weights: Vec<f32>,
    pub blend: f32,
    latest: Mutex<Option<f32>>,
    reducer: Mutex<Option<Reducer>>,
}

impl Live {
    /// The newest measure read back, if any.
    pub fn latest(&self) -> Option<f32> {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes a grid read back: its [`measure`] becomes the newest.
    pub fn take_grid(&self, grid: &[f32]) {
        let (w, h) = (self.grid.0 as usize, self.grid.1 as usize);
        if let Some(m) = measure(grid, &self.weights, w, h, self.blend) {
            *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
        }
    }

    /// The reducer for `device`, made once.
    pub fn with_reducer<T>(&self, device: &wgpu::Device, f: impl FnOnce(&mut Reducer) -> T) -> T {
        let mut r = self.reducer.lock().unwrap_or_else(|e| e.into_inner());
        if r.as_ref().is_none_or(|r| r.device != *device) {
            *r = Some(Reducer::new(device, self.grid));
        }
        f(r.as_mut().expect("made above"))
    }
}

/// The H3 world's [`Live`], while one is installed.
static LIVE: Mutex<Weak<Live>> = Mutex::new(Weak::new());

/// The installed H3 world's [`Live`], which the frame graph measures for.
pub fn live() -> Option<Arc<Live>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
}

/// The law an H3 world draws with and its clock: stepped once each
/// 1/30 s of the frames drawn ([`TICKS_PER_SECOND`]), at most
/// [`Driver::MOST_STEPS`] a frame.
pub struct Driver {
    pub law: Law,
    pub live: Arc<Live>,
    alt: Option<level_packs::lightmap_bundle::AltExposure>,
    clock: Option<Instant>,
    carry: f32,
}

impl Driver {
    /// The steps a frame catches up at most, after a stall.
    pub const MOST_STEPS: u32 = 4;

    /// The driver of a bundle with a camera exposure, installed as the
    /// one [`live`] gives; `None` without one.
    pub fn of(bundle: Option<&Bundle>) -> Option<Self> {
        let b = bundle?;
        let e = b.manifest.exposure?;
        let feedback = e.feedback.unwrap_or_else(|| {
            logging::warn_once!(target: "native_render", "the halo 3 bundle carries no exposure feedback settings (an import before they were): globals\\default's drive it");
            GLOBALS_FEEDBACK
        });
        let (gw, gh, weights) = weights_of(b.manifest.exposure_weights.as_ref());
        let live = Arc::new(Live {
            grid: (gw, gh),
            weights,
            blend: feedback.blend,
            latest: Mutex::new(None),
            reducer: Mutex::new(None),
        });
        *LIVE.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&live);
        Some(Self { law: Law::new(e, feedback), live, alt: e.alt, clock: None, carry: 0.0 })
    }

    /// The camera at the law's stops.
    pub fn camera(&self) -> Camera {
        let alt = self.alt.as_ref().map_or(crate::reference::ALT_EXPOSURE, |a| alt_exposure_of_stops(self.law.stops, a));
        Camera { exposure: exposure_of_stops(self.law.stops), alt_exposure: alt, time: 0.0 }
    }

    /// Steps the law for the time since the last frame, with the newest
    /// measure, and gives the camera to draw with.
    pub fn frame(&mut self) -> Camera {
        let now = Instant::now();
        let dt = self.clock.map_or(0.0, |c| now.duration_since(c).as_secs_f32());
        self.clock = Some(now);
        self.carry += dt * TICKS_PER_SECOND;
        let steps = (self.carry.floor() as u32).min(Self::MOST_STEPS);
        self.carry = (self.carry - self.carry.floor()).min(1.0);
        let measure = self.live.latest();
        for _ in 0..steps {
            self.law.step(measure);
        }
        self.camera()
    }
}

/// The GPU half of the measure: a compute pass that takes the view's
/// part of the frame to the grid of mean luminance ([`luminance`] of each
/// texel, averaged over its cell), copied to a buffer the CPU maps when
/// the frame's work is done. Three such buffers in turn.
pub struct Reducer {
    device: wgpu::Device,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    cells: wgpu::Buffer,
    /// Each slot's buffer, state and the frame it was given to.
    slots: Vec<(wgpu::Buffer, Arc<AtomicU8>, u64)>,
    frames: u64,
    grid: (u32, u32),
}

/// A readback slot: free, written by a frame not yet done, mapped.
const FREE: u8 = 0;
const BUSY: u8 = 1;
const MAPPED: u8 = 2;

/// The WGSL of the reduction.
pub const REDUCE_WGSL: &str = include_str!("exposure.wgsl");

impl Reducer {
    /// The pipeline and buffers for a `grid` of cells.
    pub fn new(device: &wgpu::Device, grid: (u32, u32)) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("h3 exposure"),
            source: wgpu::ShaderSource::Wgsl(REDUCE_WGSL.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("h3 exposure"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None }),
                entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("h3 exposure"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("h3 exposure"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("reduce"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bytes = u64::from(grid.0 * grid.1) * 4;
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("h3 exposure params"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cells = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("h3 exposure cells"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = (0..3)
            .map(|_| {
                let b = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("h3 exposure readback"),
                    size: bytes,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                (b, Arc::new(AtomicU8::new(FREE)), 0)
            })
            .collect();
        Self { device: device.clone(), pipeline, layout, params, cells, slots, frames: 0, grid }
    }

    /// Frees every slot the GPU has finished and gives the newest grid of
    /// them, row 0 the top; `None` when none has finished.
    pub fn harvest(&mut self) -> Option<Vec<f32>> {
        let mut newest: Option<(u64, Vec<f32>)> = None;
        for (buffer, state, frame) in &self.slots {
            if state.load(Ordering::Acquire) != MAPPED {
                continue;
            }
            let grid: Option<Vec<f32>> = buffer.slice(..).get_mapped_range().ok().map(|v| bytemuck::cast_slice(&v).to_vec());
            buffer.unmap();
            state.store(FREE, Ordering::Release);
            if let Some(grid) = grid
                && newest.as_ref().is_none_or(|(f, _)| *frame > *f)
            {
                newest = Some((*frame, grid));
            }
        }
        newest.map(|(_, g)| g)
    }

    /// The commands that measure `frame` inside `rect` (texels: x, y,
    /// width, height) into a free slot, mapped when the submission is
    /// done; `None` when every slot is in use.
    pub fn record(
        &mut self,
        queue: &wgpu::Queue,
        frame: &wgpu::TextureView,
        rect: [u32; 4],
    ) -> Option<Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>> {
        let slot = self.slots.iter_mut().find(|(_, s, _)| s.load(Ordering::Acquire) == FREE)?;
        self.frames += 1;
        slot.2 = self.frames;
        let (buffer, state) = (slot.0.clone(), Arc::clone(&slot.1));
        let params: [u32; 8] = [rect[0], rect[1], rect[2], rect[3], self.grid.0, self.grid.1, 0, 0];
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("h3 exposure"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(frame) },
                wgpu::BindGroupEntry { binding: 1, resource: self.cells.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.params.as_entire_binding() },
            ],
        });
        let (pipeline, cells, grid) = (self.pipeline.clone(), self.cells.clone(), self.grid);
        Some(Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            // The commands may be asked for twice; the slot is written once.
            if state.compare_exchange(FREE, BUSY, Ordering::AcqRel, Ordering::Acquire).is_err() {
                return;
            }
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("h3 exposure"), timestamp_writes: None });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(grid.0, grid.1, 1);
            }
            encoder.copy_buffer_to_buffer(&cells, 0, &buffer, 0, cells.size());
            let mapped = Arc::clone(&state);
            encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |r| {
                mapped.store(if r.is_ok() { MAPPED } else { FREE }, Ordering::Release);
            });
        }))
    }
}
