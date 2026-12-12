//! Adaptive exposure, game-neutral (docs/engine/native-render/lighting/
//! adaptive-exposure.md): the feedback law that steers the exposure's stops
//! to a target brightness, the luminance measure over a frame's grid, the
//! GPU reduction of the frame to that grid read back a few frames late, and
//! the adaptive exposure of Dynamic lighting.
//!
//! No game is named here. A game's constants come in through [`Constants`]
//! (the law's ring, clock and ramp), its texel decode through
//! [`reduce_source`], and its measure's blend and epsilon through [`Live`]
//! and [`measure`]; Halo 3's are in `h3_render::exposure`. The engine's own
//! user, [`apply`], steers Dynamic's light for the games that have no
//! exposure of their own.
//!
//! - [`Law`]: the step of the stops toward the target.
//! - [`measure`]: a weighted mean of a grid of luminance, in log2.
//! - [`Reducer`] (`gpu`): the frame's grid on the GPU, read back late.
//! - [`Live`] (`gpu`): what a world and the frame graph's measure stage
//!   ([`crate::frame_graph`]) share.
//! - [`apply`] (`gpu`): Dynamic's adaptive exposure.

use std::time::Instant;

/// The numbers a game's law runs on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    /// The targets the law keeps, one a frame (the ring's length).
    pub ring: usize,
    /// The frames a second the law is stepped at; the window's frames are
    /// `window * ticks_per_second`.
    pub ticks_per_second: f32,
    /// The step's cap against the distance: the rate is at most `ramp *
    /// |stops - target|`.
    pub ramp: f32,
}

/// The law's settings: `auto` steers the stops to `auto_target` (the log2
/// luminance the frame is to measure); else they stay at `exposure`. The
/// stops are clamped to `minimum` and `maximum`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub auto: bool,
    pub exposure: f32,
    pub minimum: f32,
    pub maximum: f32,
    pub auto_target: f32,
}

/// How the stops move toward the target each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feedback {
    /// The largest fraction of the way the stops move in a frame.
    pub rate: f32,
    /// In seconds: the stops move only past every target of this window.
    pub window: f32,
    /// The measure's blend of the log of the mean luminance into the mean
    /// log luminance.
    pub blend: f32,
}

/// The stops `target` settles on, clamped to the bounds (a target at or
/// past the maximum, or a minimum past it, takes the maximum).
pub fn clamp_stops(target: f32, minimum: f32, maximum: f32) -> f32 {
    if target.max(minimum) >= maximum {
        maximum
    } else if target > minimum {
        target
    } else {
        minimum
    }
}

/// The feedback law: each frame the target, clamped, is kept in a ring, and
/// the stops move toward it by at most `rate` of the way.
#[derive(Clone, Debug, PartialEq)]
pub struct Law {
    pub settings: Settings,
    pub feedback: Feedback,
    pub constants: Constants,
    /// The stops drawn with.
    pub stops: f32,
    /// The stops at the start of the last step, which the measure is taken
    /// against.
    pub previous: f32,
    ring: Vec<f32>,
    at: usize,
}

impl Law {
    /// The law at its start: the stops at the settings' `exposure`,
    /// clamped, and an empty ring (zeroes).
    pub fn new(settings: Settings, feedback: Feedback, constants: Constants) -> Self {
        let stops = clamp_stops(settings.exposure, settings.minimum, settings.maximum);
        Self { settings, feedback, constants, stops, previous: stops, ring: vec![0.0; constants.ring.max(1)], at: 0 }
    }

    /// The frames of the window: `window * ticks a second`, truncated, from
    /// 1 to the ring's length.
    pub fn window_frames(&self) -> usize {
        let n = (self.constants.ticks_per_second * self.feedback.window) as i32;
        n.clamp(1, self.ring.len() as i32) as usize
    }

    /// The target of a frame whose measure is `measure` (the log2
    /// luminance [`measure`] gives; `None` before the first, read as 0):
    /// `previous + auto_target - measure` with the feedback on, else the
    /// settings' `exposure`.
    pub fn target(&self, measure: Option<f32>) -> f32 {
        if self.settings.auto {
            self.previous + self.settings.auto_target - measure.unwrap_or(0.0)
        } else {
            self.settings.exposure
        }
    }

    /// One frame: the target clamped to the settings' bounds and kept; the
    /// stops move toward it only when they are below (above) every target
    /// of the window, by `(1 - r) * stops + r * target`, `r = min(rate,
    /// ramp * |stops - target|)`. Gives the stops.
    pub fn step(&mut self, measure: Option<f32>) -> f32 {
        let target = self.target(measure);
        self.previous = self.stops;
        let target = clamp_stops(target, self.settings.minimum, self.settings.maximum);
        self.ring[self.at] = target;
        self.at = (self.at + 1) % self.ring.len();
        let c = self.stops;
        let moves = if c < target {
            c < self.recent().fold(f32::MAX, f32::min)
        } else if c > target {
            c > self.recent().fold(f32::MIN, f32::max)
        } else {
            false
        };
        if moves {
            let r = self.feedback.rate.min((c - target).abs() * self.constants.ramp);
            self.stops = (1.0 - r) * c + r * target;
        }
        self.stops
    }

    /// The last [`Law::window_frames`] targets, the newest last.
    fn recent(&self) -> impl Iterator<Item = f32> + '_ {
        let n = self.window_frames();
        let len = self.ring.len();
        (0..n).map(move |k| self.ring[(self.at + len - n + k) % len])
    }
}

/// A game's clock for its law: whole ticks out of the time since the last
/// call, at most `most` a call (after a stall).
#[derive(Debug, Default)]
pub struct Clock {
    last: Option<Instant>,
    carry: f32,
}

impl Clock {
    /// The ticks to step now.
    pub fn ticks(&mut self, ticks_per_second: f32, most: u32) -> u32 {
        let now = Instant::now();
        let dt = self.last.map_or(0.0, |c| now.duration_since(c).as_secs_f32());
        self.last = Some(now);
        self.carry += dt * ticks_per_second;
        let steps = (self.carry.floor() as u32).min(most);
        self.carry = (self.carry - self.carry.floor()).min(1.0);
        steps
    }
}

/// A grid of the frame's mean luminance, row 0 the top, `w` by `h`, with
/// the weight map's texels (0 to 1) on the same grid: 32 bilinear taps of
/// both at `(w / 2 + x, h / 2 + y)` texels, `x` in -3, -1, 1, 3 and `y` the
/// odd numbers -7 to 7, each the mean of the four texels at that corner
/// (clamped at the edges). The weighted mean of `log2(Y + epsilon)` and the
/// log of the weighted mean, blended by `blend`:
///
/// ```text
/// blend * log2(e + sum(w Y) / sum(w)) + (1 - blend) * sum(w log2(Y + e)) / sum(w)
/// ```
///
/// `None` where the taps weigh nothing.
pub fn measure(grid: &[f32], weights: &[f32], w: usize, h: usize, blend: f32, epsilon: f32) -> Option<f32> {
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
            swl += weight * (lum + epsilon).abs().log2();
        }
    }
    if sw <= 0.0 || !sw.is_finite() {
        return None;
    }
    let m = blend * (epsilon + swy / sw).abs().log2() + (1.0 - blend) * (swl / sw);
    m.is_finite().then_some(m)
}

/// `intensity_vector`: the luminance of a colour is its dot with these.
pub const INTENSITY: [f32; 3] = [0.299, 0.587, 0.114];

/// The measure's grid when a game gives no weight map.
pub const GRID: (u32, u32) = (18, 10);

/// The stops a frame wants, past the day's band, before a deep interior
/// begins to widen the band, and the stops over which it widens fully.
pub const INTERIOR_ONSET: f32 = 1.0;
pub const INTERIOR_SPAN: f32 = 2.0;

/// The adaptive exposure's own law: stepped 30 a second, a one-frame
/// window, retail's ramp.
pub const ADAPTIVE: Constants = Constants { ring: 60, ticks_per_second: 30.0, ramp: 0.05 };

/// The measure's epsilon and blend for the adaptive exposure (a mean of
/// log luminance, as a camera's meter reads).
pub const ADAPTIVE_EPSILON: f32 = 1.0e-5;
pub const ADAPTIVE_BLEND: f32 = 0.0;

/// The most ticks a frame catches up after a stall.
pub const MOST_TICKS: u32 = 4;

/// The night factor of a sun at `elevation_sin` (the sine of its elevation,
/// `to_sun[2]`): 0 with the sun above 0.1 (about 6 degrees), 1 below -0.1,
/// smooth between.
pub fn night_of_sun(elevation_sin: f32) -> f32 {
    1.0 - smoothstep(-0.1, 0.1, elevation_sin)
}

/// 0 below `a`, 1 above `b`, a smooth step between.
pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The exposure's bounds, in stops, for a `night` factor (0 day to 1
/// night) and the stops the frame `wanted` (the law's target before its
/// clamp): the night's band at night; by day the day's, widening upward
/// smoothly as a frame wants more than [`INTERIOR_ONSET`] stops past it (a
/// deep interior).
pub fn band(doc: &sky_light::exposure::ExposureDoc, night: f32, wanted: f32) -> (f32, f32) {
    let night = night.clamp(0.0, 1.0);
    let interior = smoothstep(INTERIOR_ONSET, INTERIOR_ONSET + INTERIOR_SPAN, wanted - doc.day_max);
    let (down, up) = (night, night.max(interior));
    (doc.day_min + (doc.night_min - doc.day_min) * down, doc.day_max + (doc.night_max - doc.day_max) * up)
}

/// The adaptive exposure's law for `doc`.
pub fn adaptive_law(doc: &sky_light::exposure::ExposureDoc) -> Law {
    Law::new(
        Settings { auto: true, exposure: 0.0, minimum: doc.day_min, maximum: doc.day_max, auto_target: doc.target },
        Feedback { rate: doc.rate, window: 1.0 / ADAPTIVE.ticks_per_second, blend: ADAPTIVE_BLEND },
        ADAPTIVE,
    )
}

/// One tick of the adaptive law with the newest `measure`: the settings'
/// target, rate and band (by `night`) put in, a step taken (none before
/// the first measure), the stops held to the band. Gives the stops.
pub fn adaptive_step(law: &mut Law, doc: &sky_light::exposure::ExposureDoc, night: f32, measure: Option<f32>) -> f32 {
    law.settings.auto_target = doc.target;
    law.feedback.rate = doc.rate;
    let wanted = law.target(measure);
    let (min, max) = band(doc, night, wanted);
    law.settings.minimum = min;
    law.settings.maximum = max;
    if measure.is_some() {
        law.step(measure);
    }
    law.stops = law.stops.clamp(min, max);
    law.stops
}

#[cfg(feature = "gpu")]
pub use gpu::*;

#[cfg(feature = "gpu")]
mod gpu {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Mutex, RwLock, Weak};

    use sky_light::exposure::ExposureDoc;

    use super::{ADAPTIVE_BLEND, ADAPTIVE_EPSILON, ADAPTIVE, Clock, GRID, Law, MOST_TICKS, adaptive_law, adaptive_step, measure};

    /// The WGSL of the reduction, without a texel decode (which it calls as
    /// `decode(v: vec3<f32>) -> vec3<f32>`).
    pub const REDUCE_WGSL: &str = include_str!("exposure_reduce.wgsl");

    /// The decode of the adaptive exposure's frame: the display colour of a
    /// frame back to light, gamma 2.
    pub const ADAPTIVE_DECODE: &str = "fn decode(v: vec3<f32>) -> vec3<f32> { return v * v; }\n";

    /// The reduction's whole source for a game's `decode` WGSL.
    pub fn reduce_source(decode: &str) -> String {
        format!("{REDUCE_WGSL}\n{decode}")
    }

    /// What a world and the frame graph's measure stage share: the weight
    /// map, the newest measure, and the GPU reducer.
    pub struct Live {
        pub grid: (u32, u32),
        pub weights: Vec<f32>,
        pub blend: f32,
        /// Added to each luminance before its log in the measure.
        pub epsilon: f32,
        /// The WGSL of the game's texel `decode`.
        pub decode: &'static str,
        latest: Mutex<Option<f32>>,
        reducer: Mutex<Option<Reducer>>,
    }

    impl Live {
        pub fn new(grid: (u32, u32), weights: Vec<f32>, blend: f32, epsilon: f32, decode: &'static str) -> Self {
            Self { grid, weights, blend, epsilon, decode, latest: Mutex::new(None), reducer: Mutex::new(None) }
        }

        /// The newest measure read back, if any.
        pub fn latest(&self) -> Option<f32> {
            *self.latest.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// Takes a grid read back: its [`measure`] becomes the newest.
        pub fn take_grid(&self, grid: &[f32]) {
            let (w, h) = (self.grid.0 as usize, self.grid.1 as usize);
            if let Some(m) = measure(grid, &self.weights, w, h, self.blend, self.epsilon) {
                *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
            }
        }

        /// The reducer for `device`, made once.
        pub fn with_reducer<T>(&self, device: &wgpu::Device, f: impl FnOnce(&mut Reducer) -> T) -> T {
            let mut r = self.reducer.lock().unwrap_or_else(|e| e.into_inner());
            if r.as_ref().is_none_or(|r| r.device != *device) {
                *r = Some(Reducer::new(device, self.grid, self.decode));
            }
            f(r.as_mut().expect("made above"))
        }
    }

    /// The world's [`Live`], while one is installed.
    static LIVE: Mutex<Weak<Live>> = Mutex::new(Weak::new());

    /// Makes `live` the one the frame graph measures for.
    pub fn install(live: &Arc<Live>) {
        *LIVE.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(live);
    }

    /// The installed [`Live`], which the frame graph measures for.
    pub fn live() -> Option<Arc<Live>> {
        LIVE.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
    }

    /// The GPU half of the measure: a compute pass that takes the view's
    /// part of the frame to the grid of mean luminance (the game's
    /// `decode`, then the intensity, averaged over its cell), copied to a
    /// buffer the CPU maps when the frame's work is done. Three such
    /// buffers in turn.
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

    impl Reducer {
        /// The pipeline and buffers for a `grid` of cells, over a frame the
        /// game's `decode` WGSL reads.
        pub fn new(device: &wgpu::Device, grid: (u32, u32), decode: &str) -> Self {
            let source = reduce_source(decode);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("exposure"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("exposure"),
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
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("exposure"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("exposure"),
                layout: Some(&pl),
                module: &module,
                entry_point: Some("reduce"),
                compilation_options: Default::default(),
                cache: None,
            });
            let bytes = u64::from(grid.0 * grid.1) * 4;
            let params = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("exposure params"),
                size: 32,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let cells = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("exposure cells"),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let slots = (0..3)
                .map(|_| {
                    let b = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("exposure readback"),
                        size: bytes,
                        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    (b, Arc::new(AtomicU8::new(FREE)), 0)
                })
                .collect();
            Self { device: device.clone(), pipeline, layout, params, cells, slots, frames: 0, grid }
        }

        /// Frees every slot the GPU has finished and gives the newest grid
        /// of them, row 0 the top; `None` when none has finished.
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
                label: Some("exposure"),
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
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("exposure"), timestamp_writes: None });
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

    // -- Dynamic's adaptive exposure ---------------------------------------

    /// The map's settings in force: its saved environment's at the map's
    /// load (`level_light::sky_light_package`), Studio's while it previews.
    static SETTINGS: RwLock<Option<ExposureDoc>> = RwLock::new(None);

    /// The settings in force (the defaults before any is set).
    pub fn settings() -> ExposureDoc {
        SETTINGS.read().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
    }

    /// Puts `doc` in force at once (the next frame steps toward its
    /// target, inside its band), after its check; a refusal changes
    /// nothing.
    pub fn set_settings(doc: ExposureDoc) -> Result<(), String> {
        doc.check()?;
        *SETTINGS.write().unwrap_or_else(|e| e.into_inner()) = Some(doc);
        Ok(())
    }

    /// The adaptive exposure's state while Dynamic draws.
    struct Adaptive {
        law: Law,
        live: Arc<Live>,
        clock: Clock,
    }

    static ADAPTIVE_STATE: Mutex<Option<Adaptive>> = Mutex::new(None);

    /// Dynamic's adaptive exposure for a frame: the gain (2 to the stops)
    /// the live light is multiplied by, 1 when nothing steers it.
    ///
    /// `dynamic` is whether the lighting is Dynamic; under any other
    /// (Retail) nothing is measured or changed: the state is dropped, which
    /// ends the frame graph's measure stage, and the gain is 1. `night`
    /// (0 day to 1 night, [`super::night_of_sun`]) widens the band. A game
    /// that drives its own exposure has installed its own [`Live`]; it is
    /// left alone (gain 1).
    pub fn apply(dynamic: bool, night: f32) -> f32 {
        let mut state = ADAPTIVE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !dynamic {
            *state = None;
            return 1.0;
        }
        let current = live();
        if let Some(a) = state.as_ref()
            && !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &a.live))
        {
            *state = None;
        }
        if state.is_none() {
            if current.is_some() {
                return 1.0;
            }
            let doc = settings();
            let weights = vec![1.0; (GRID.0 * GRID.1) as usize];
            let live = Arc::new(Live::new(GRID, weights, ADAPTIVE_BLEND, ADAPTIVE_EPSILON, ADAPTIVE_DECODE));
            install(&live);
            *state = Some(Adaptive { law: adaptive_law(&doc), live, clock: Clock::default() });
        }
        let a = state.as_mut().expect("made above");
        let doc = settings();
        let measure = a.live.latest();
        for _ in 0..a.clock.ticks(ADAPTIVE.ticks_per_second, MOST_TICKS) {
            adaptive_step(&mut a.law, &doc, night, measure);
        }
        a.law.stops.exp2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::exposure::ExposureDoc;

    /// A scene that wants `wants` stops over those drawn with: its measure
    /// is the target less what it wants, plus the stops drawn with (a
    /// brighter exposure measures brighter). Settles `frames`.
    fn settle(doc: &ExposureDoc, night: f32, wants: f32, frames: usize) -> f32 {
        let mut law = adaptive_law(doc);
        for _ in 0..frames {
            let measure = doc.target - wants + law.stops;
            adaptive_step(&mut law, doc, night, Some(measure));
        }
        law.stops
    }

    #[test]
    fn the_day_clamp_holds_half_a_stop() {
        let doc = ExposureDoc::default();
        let up = settle(&doc, 0.0, 0.8, 2000);
        assert!((up - doc.day_max).abs() < 1e-3, "{up}");
        let down = settle(&doc, 0.0, -4.0, 2000);
        assert!((down - doc.day_min).abs() < 1e-3, "{down}");
        let within = settle(&doc, 0.0, 0.3, 2000);
        assert!((within - 0.3).abs() < 1e-2, "{within}");
    }

    #[test]
    fn night_and_a_deep_interior_widen_the_band() {
        let doc = ExposureDoc::default();
        let night = settle(&doc, 1.0, 5.0, 4000);
        assert!((night - doc.night_max).abs() < 1e-3, "{night}");
        let dusk = settle(&doc, 0.5, 5.0, 4000);
        assert!(dusk > doc.day_max + 0.5 && dusk < night, "{dusk}");
        // A frame that wants 5 stops by day: a deep interior.
        let interior = settle(&doc, 0.0, 5.0, 4000);
        assert!(interior > doc.day_max + 1.0, "{interior}");
        // A frame a stop and a bit past the band stays clamped.
        let shade = settle(&doc, 0.0, 1.2, 2000);
        assert!((shade - doc.day_max).abs() < 1e-3, "{shade}");
        assert_eq!(band(&doc, 0.0, 0.0), (doc.day_min, doc.day_max));
        assert_eq!(band(&doc, 1.0, 0.0), (doc.night_min, doc.night_max));
    }

    #[test]
    fn night_of_the_sun_is_smooth() {
        assert_eq!(night_of_sun(0.5), 0.0);
        assert_eq!(night_of_sun(-0.5), 1.0);
        assert!((night_of_sun(0.0) - 0.5).abs() < 1e-6);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn retail_skips_the_stage_and_dynamic_installs_it() {
        // Retail: no measure installed, no gain.
        assert_eq!(apply(false, 0.0), 1.0);
        assert!(live().is_none(), "no stage under Retail");
        // Dynamic: the measure is installed, the gain is 1 before a measure.
        assert_eq!(apply(true, 0.0), 1.0);
        assert!(live().is_some());
        // Back to Retail: gone again.
        assert_eq!(apply(false, 0.0), 1.0);
        assert!(live().is_none());
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_settings_are_set_live_and_refused_when_bad() {
        let doc = ExposureDoc { day_max: 0.75, ..ExposureDoc::default() };
        set_settings(doc).unwrap();
        assert_eq!(settings(), doc);
        assert!(set_settings(ExposureDoc { rate: 5.0, ..doc }).is_err());
        assert_eq!(settings(), doc, "a refusal changes nothing");
    }
}
