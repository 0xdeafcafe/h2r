//! The compute tracer (gpu-lightmaps.md, slice 1): a [`Scene`]'s buffers
//! on the device and `trace.wgsl` run over batches of rays, one ray an
//! invocation. [`Tracer::trace`] reads the hits back ([`Tracer::submit`]
//! and [`Tracer::collect`] split it, so the CPU works while the device
//! traces); [`Tracer::time`]
//! times the dispatches alone, which is the rate `h2 lighting rays`
//! writes to the notes.
//!
//! The nodes go to the device as the 4-wide tree of [`crate::wide`], so the
//! walk reads one node a visit and tests four children; `trace.wgsl` says
//! why it finds the hit `flat::Scene::closest` finds. A batch is traced
//! with its rays grouped by direction and origin ([`crate::group`]), its
//! hits put back in order.
//! [`Tracer::record_any`] traces shadow rays to their first hit, and
//! [`Tracer::record_indirect`] a count the device wrote (the paths'
//! compacted rays, `gpu_paths`).
use crate::flat::{Ray, Record, Scene};
use bytemuck::{Pod, Zeroable};
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("trace.wgsl");
/// The line of `trace.wgsl` that sets the walk's stack.
const STACK_LINE: &str = "const STACK: u32 = 24u;";
/// `trace.wgsl`'s lanes, as it sets them.
const LANES_LINE: &str = "const LANES: u32 = 64u;";
/// Workgroup memory a device lets a group use, at least (WebGPU's default).
const WORKGROUP_BYTES: u32 = 16_384;

/// `trace.wgsl` with its stack set to `stack` entries: one for each of the
/// group's lanes in workgroup memory (an entry is 8 bytes) or, when that
/// does not fit, one lane's in private memory.
fn shader_source(stack: u32) -> String {
    assert!(SHADER.contains(STACK_LINE) && SHADER.contains(LANES_LINE));
    let stack = stack.max(1);
    let src = SHADER.replace(STACK_LINE, &format!("const STACK: u32 = {stack}u;"));
    if GROUP * stack * 8 <= WORKGROUP_BYTES {
        return src;
    }
    src.replace(LANES_LINE, "const LANES: u32 = 1u;")
        .replace("var<workgroup>", "var<private>")
}
/// `trace.wgsl`'s workgroup size.
const GROUP: u32 = 64;
/// Workgroups along x; more go on along y.
const GROUPS_X: u32 = 32_768;
/// Rays a dispatch traces: 32 MB of rays in and 16 MB of hits out.
pub const BATCH: usize = 1 << 20;

/// The scene's buffers and the pipeline, on one device.
pub struct Tracer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    /// `first_hit`: the walk stopped at the first covered hit.
    any: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    nodes: wgpu::Buffer,
    tris: wgpu::Buffer,
    uvs: wgpu::Buffer,
    materials: wgpu::Buffer,
    words: wgpu::Buffer,
    node_count: u32,
    material_count: u32,
    /// The scene's box, the grouping's grid.
    bounds: ([f32; 3], [f32; 3]),
    /// Per input triangle: its material is a card (a mask that varies,
    /// `World::is_card`), a sheet with no inside ([`Tracer::trace_two_sided`]).
    cards: Vec<bool>,
    /// [`Tracer::trace`]'s rays, hits and read-back buffers, made once at
    /// the size of the largest batch traced and reused by every batch after.
    scratch: std::sync::Mutex<Option<Scratch>>,
    /// Held through a [`Tracer::trace`], so callers on several threads
    /// take turns with the one batch in flight.
    turn: std::sync::Mutex<()>,
}

/// The buffers one [`Tracer::trace`] batch goes through, `rays` of them.
struct Scratch {
    rays: usize,
    /// A batch is submitted and its hits not yet collected.
    busy: bool,
    input: wgpu::Buffer,
    hits: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Scratch {
    fn new(device: &wgpu::Device, rays: usize) -> Self {
        let make = |label, size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let hits = rays * std::mem::size_of::<Record>();
        Self {
            rays,
            busy: false,
            input: make(
                "light bake rays",
                rays * std::mem::size_of::<Ray>(),
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ),
            hits: make(
                "light bake hits",
                hits,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            read: make(
                "light bake hits read back",
                hits,
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ),
        }
    }

    /// The bytes the buffers hold on the device.
    fn bytes(&self) -> u64 {
        self.input.size() + self.hits.size() + self.read.size()
    }
}

/// A batch [`Tracer::submit`] sent: its ray count and its submission.
#[must_use = "a submitted batch is collected before the next"]
pub struct Pending {
    count: usize,
    index: Option<wgpu::SubmissionIndex>,
    /// The batch went in grouped ([`crate::group`]): the input index of the
    /// ray each hit is for.
    order: Option<Vec<u32>>,
    /// The time the batch's rays took to upload to the device.
    upload: Duration,
    /// The time to bind, record and submit its dispatch (a paced batch's
    /// pieces, their waits and rests too).
    dispatch: Duration,
}

impl Pending {
    /// The time [`Tracer::submit_grouped`] spent putting the rays on the device.
    pub fn upload(&self) -> Duration {
        self.upload
    }

    /// The time it spent binding, recording and submitting the dispatch.
    pub fn dispatch(&self) -> Duration {
        self.dispatch
    }
}

/// A batch's rays put in the walk's order ([`Tracer::group`]), made ahead of
/// the submit so the CPU groups the next batch while the device traces the
/// current one.
#[derive(Default)]
pub struct Grouped {
    /// The rays in the grouped order; `None` for a batch too small to group
    /// (submitted as it came).
    rays: Option<Vec<Ray>>,
    /// The input index of the ray each hit is for.
    order: Option<Vec<u32>>,
}

impl Grouped {
    /// The input index of the ray each grouped position holds (`None` for a
    /// batch submitted as it came).
    pub(crate) fn order(&self) -> Option<&[u32]> {
        self.order.as_deref()
    }
}

/// What [`Tracer::collect`] spent: waiting for the device, and copying the
/// hits out of the read-back buffer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Collected {
    pub wait: Duration,
    pub readback: Duration,
}

/// One dispatch's bindings: the scene's buffers, a ray buffer and a hit
/// buffer, and the count it traces.
pub(crate) struct Bound {
    count: u32,
    groups: [u32; 2],
    group: wgpu::BindGroup,
}

impl Tracer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("light bake trace"),
            source: wgpu::ShaderSource::Wgsl(shader_source(scene.stack).into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let storage = |read_only| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("light bake trace"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, storage(true)),
                entry(2, storage(true)),
                entry(3, storage(true)),
                entry(4, storage(true)),
                entry(5, storage(true)),
                entry(6, storage(true)),
                entry(7, storage(false)),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("light bake trace"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let entry_point = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("light bake trace"),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(name),
                // Every stack entry is written before it is read.
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let pipeline = entry_point("main");
        let any = entry_point("first_hit");
        Self {
            nodes: buffer(
                device,
                "light bake nodes",
                bytemuck::cast_slice(&scene.wide),
                wgpu::BufferUsages::STORAGE,
            ),
            tris: buffer(
                device,
                "light bake triangles",
                bytemuck::cast_slice(&scene.tris),
                wgpu::BufferUsages::STORAGE,
            ),
            uvs: buffer(
                device,
                "light bake uvs",
                bytemuck::cast_slice(&scene.uvs),
                wgpu::BufferUsages::STORAGE,
            ),
            materials: buffer(
                device,
                "light bake materials",
                bytemuck::cast_slice(&scene.materials),
                wgpu::BufferUsages::STORAGE,
            ),
            words: buffer(
                device,
                "light bake masks",
                bytemuck::cast_slice(&scene.words),
                wgpu::BufferUsages::STORAGE,
            ),
            cards: {
                let mut cards = vec![false; scene.tris.len()];
                for t in &scene.tris {
                    let kind = scene.materials.get(t.material as usize).map(|m| m[0]);
                    if let Some(c) = cards.get_mut(t.index as usize) {
                        *c = kind == Some(crate::mask::MASK);
                    }
                }
                cards
            },
            node_count: u32::try_from(scene.wide.len()).expect("under 4 G nodes"),
            bounds: scene
                .nodes
                .first()
                .map_or(([0.0; 3], [0.0; 3]), |n| (n.lo, n.hi)),
            material_count: u32::try_from(scene.materials.len()).expect("under 4 G materials"),
            device: device.clone(),
            queue: queue.clone(),
            pipeline,
            any,
            layout,
            scratch: std::sync::Mutex::new(None),
            turn: std::sync::Mutex::new(()),
        }
    }

    /// The device the tracer's buffers are on, and its queue.
    pub(crate) fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub(crate) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// A dispatch over the first `count` rays of `rays` (32 B each, as
    /// [`Ray`]) into `hits` (16 B each, as [`Record`]), buffers that stay
    /// on the device: the path tracer's wavefront (`gpu_paths`) writes the
    /// rays and reads the hits with no round trip.
    pub(crate) fn bind(&self, rays: &wgpu::Buffer, hits: &wgpu::Buffer, count: u32) -> Bound {
        let groups = count.div_ceil(GROUP).max(1);
        let x = groups.min(GROUPS_X);
        let params = [count, x, self.node_count, self.material_count];
        let params = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("light bake trace params"),
                contents: bytemuck::cast_slice(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let resources = [
            &params,
            &self.nodes,
            &self.tris,
            &self.uvs,
            &self.materials,
            &self.words,
            rays,
            hits,
        ];
        let entries: Vec<wgpu::BindGroupEntry> = resources
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light bake trace"),
            layout: &self.layout,
            entries: &entries,
        });
        Bound {
            count,
            groups: [x, groups.div_ceil(x)],
            group,
        }
    }

    /// A dispatch over `rays` in buffers of its own, which its bindings
    /// hold: [`Tracer::time`]'s, which keeps every batch on the device.
    fn batch(&self, rays: &[Ray]) -> Bound {
        let count = u32::try_from(rays.len()).expect("a batch is under 4 G rays");
        let input = buffer(
            &self.device,
            "light bake rays",
            bytemuck::cast_slice(rays),
            wgpu::BufferUsages::STORAGE,
        );
        let hits = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light bake hits"),
            size: (rays.len().max(1) * std::mem::size_of::<Record>()) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        self.bind(&input, &hits, count)
    }

    /// Records a dispatch in a compute pass of its own.
    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder, batch: &Bound) {
        self.record_with(encoder, batch, &self.pipeline);
    }

    /// [`Tracer::record`] stopping at each ray's first covered hit: a hit
    /// where `record` has one (not always the same), a miss where it
    /// misses. For rays whose only answer read is whether they met
    /// anything (the paths' shadow rays).
    pub(crate) fn record_any(&self, encoder: &mut wgpu::CommandEncoder, batch: &Bound) {
        self.record_with(encoder, batch, &self.any);
    }

    fn record_with(&self, encoder: &mut wgpu::CommandEncoder, batch: &Bound, pipeline: &wgpu::ComputePipeline) {
        if batch.count == 0 {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("light bake trace"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &batch.group, &[]);
        pass.dispatch_workgroups(batch.groups[0], batch.groups[1], 1);
    }

    /// A dispatch of `batch`'s bindings over the workgroups the device
    /// wrote to `args` (x, then y and z of 1): the rays a compaction left
    /// at the front of `batch`'s rays, its count their bound. `any` as
    /// [`Tracer::record_any`].
    pub(crate) fn record_indirect(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        batch: &Bound,
        args: &wgpu::Buffer,
        any: bool,
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("light bake trace, compacted"),
            timestamp_writes: None,
        });
        pass.set_pipeline(if any { &self.any } else { &self.pipeline });
        pass.set_bind_group(0, &batch.group, &[]);
        pass.dispatch_workgroups_indirect(args, 0);
    }

    pub(crate) fn wait(&self) {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("wait for the light bake trace");
    }

    /// [`Tracer::trace`] with a card's back face given as a front face. A
    /// card is a sheet with no inside: a ray that meets its back has not
    /// started inside a solid. The sun's rays, the hard rays and the
    /// receivers' push-out read their hits so. Read as a solid's, a back
    /// face near a texel was void (the texel's neighbours answered for it)
    /// or the texel was inside a solid, and a ground texel beside the back
    /// of a leaf card, a grass card or a fence took its neighbours' sun
    /// rather than the card's shade: a lit rim along every cutout that met
    /// the ground or another card (the owner's "weird around transparent
    /// objects' edges").
    pub fn trace_two_sided(&self, rays: &[Ray]) -> Vec<Record> {
        let mut out = self.trace(rays);
        self.two_sided(&mut out);
        out
    }

    /// The flip [`Tracer::trace_two_sided`] reads its hits by, in place, for
    /// a caller that submits and collects its batches itself
    /// ([`Tracer::submit_grouped`], [`Tracer::collect`], under
    /// [`Tracer::turn`]): the sun's visibility does.
    pub fn two_sided(&self, records: &mut [Record]) {
        for r in records {
            let tri = r.tri & !crate::flat::FRONT;
            if r.tri != crate::flat::MISS && self.cards.get(tri as usize).copied().unwrap_or(false) {
                r.tri |= crate::flat::FRONT;
            }
        }
    }

    /// The tracer's turn ([`Tracer::trace`] holds it for a whole trace): a
    /// caller that makes its rays between batches holds it from its first
    /// submit to its last collect, however long that takes, so a trace
    /// beside it (a group's shade, through the coalescer) cannot meet its
    /// batch in flight.
    pub fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.turn.lock().expect("the tracer's turn")
    }

    /// Each ray's nearest covered hit, in order. The batches share one set
    /// of buffers ([`Scratch`]), sized to the first batch and grown only
    /// for a larger one, so a long trace (the transport's millions of
    /// rays) holds one batch's buffers however many batches it runs.
    pub fn trace(&self, rays: &[Ray]) -> Vec<Record> {
        let mut out = Vec::with_capacity(rays.len());
        let _turn = self.turn.lock().expect("the tracer's turn");
        for chunk in rays.chunks(BATCH) {
            let pending = self.submit(chunk);
            self.collect(pending, &mut out);
        }
        out
    }

    /// [`Tracer::trace_or_walk`] with a card's back face read as its front
    /// ([`Tracer::trace_two_sided`]).
    pub fn trace_two_sided_or_walk(&self, rays: &[Ray], walk: &Scene) -> Vec<Record> {
        let mut out = self.trace_or_walk(rays, walk);
        self.two_sided(&mut out);
        out
    }

    /// [`Tracer::trace`], or `walk`'s walk on every core where the GPU
    /// share prefers the CPU for so few rays ([`crate::pace::prefer_cpu`]):
    /// a paced bake leaves the device to the game for small traces.
    pub fn trace_or_walk(&self, rays: &[Ray], walk: &Scene) -> Vec<Record> {
        if crate::pace::prefer_cpu(rays.len()) {
            return crate::transport::par_map(rays.len(), |i| walk.closest(&rays[i]));
        }
        self.trace(rays)
    }

    /// Uploads at most [`BATCH`] rays, records their dispatch and the copy
    /// of their hits to the read-back buffer, submits them and asks for
    /// the buffer mapped, and returns without waiting: the caller works on
    /// the CPU while the device traces, then takes the hits with
    /// [`Tracer::collect`]. One batch is in flight at a time.
    pub fn submit(&self, rays: &[Ray]) -> Pending {
        self.submit_with(rays, false)
    }

    /// [`Tracer::trace`] with each ray stopped at its first covered hit
    /// ([`Tracer::record_any`]): whether each ray meets anything.
    pub fn trace_any(&self, rays: &[Ray]) -> Vec<Record> {
        let mut out = Vec::with_capacity(rays.len());
        let _turn = self.turn.lock().expect("the tracer's turn");
        for chunk in rays.chunks(BATCH) {
            let pending = self.submit_with(chunk, true);
            self.collect(pending, &mut out);
        }
        out
    }

    /// `rays` in the order the walk likes ([`crate::group`]), for
    /// [`Tracer::submit_grouped`]. Needs no device and no turn: it runs on
    /// every core while a batch traces.
    pub fn group(&self, rays: &[Ray]) -> Grouped {
        if rays.len() < crate::group::MIN {
            return Grouped::default();
        }
        let order = crate::group::order(rays, self.bounds.0, self.bounds.1);
        let moved = crate::group::gather(rays, &order);
        Grouped {
            rays: Some(moved),
            order: Some(order),
        }
    }

    /// [`Tracer::submit`] with the rays already grouped by [`Tracer::group`]
    /// (`grouped` made from these `rays`).
    pub fn submit_grouped(&self, rays: &[Ray], grouped: Grouped) -> Pending {
        self.submit_grouped_with(rays, grouped, false)
    }

    /// [`Tracer::submit_grouped`] with the hits left on the device: no copy
    /// to the read-back buffer and no map, so no [`Tracer::collect`]. The
    /// batch's rays and hits stay in [`Tracer::with_resident`]'s buffers, in
    /// the grouped order, until the next batch is submitted; work the caller
    /// submits after this (the transport's fold, `gpu_fold`) runs after the
    /// trace on the queue. Not for a paced share, whose pieces share the
    /// front of the buffers.
    pub(crate) fn submit_resident(&self, rays: &[Ray], grouped: Grouped) -> Pending {
        assert!(!crate::pace::paced(), "a resident batch is not paced");
        assert!(rays.len() <= BATCH, "a batch is at most {BATCH} rays");
        let Grouped { rays: moved, order } = grouped;
        let rays = moved.as_deref().unwrap_or(rays);
        let count = u32::try_from(rays.len()).expect("a batch is under 4 G rays");
        let mut scratch = self.scratch.lock().expect("the trace's buffers");
        if rays.is_empty() {
            return Pending {
                count: 0,
                index: None,
                order: None,
                upload: Duration::ZERO,
                dispatch: Duration::ZERO,
            };
        }
        if scratch.as_ref().is_none_or(|s| s.rays < rays.len()) {
            *scratch = None;
            *scratch = Some(Scratch::new(&self.device, rays.len()));
        }
        let s = scratch.as_ref().expect("made above");
        let started = Instant::now();
        self.queue.write_buffer(&s.input, 0, bytemuck::cast_slice(rays));
        let upload = started.elapsed();
        let bound = self.bind(&s.input, &s.hits, count);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.record(&mut encoder, &bound);
        let index = self.queue.submit([encoder.finish()]);
        Pending {
            count: rays.len(),
            index: Some(index),
            order,
            upload,
            dispatch: started.elapsed().saturating_sub(upload),
        }
    }

    /// `f` given the ray and hit buffers of the batch last
    /// [`Tracer::submit_resident`]ed (both in its grouped order).
    pub(crate) fn with_resident<R>(&self, f: impl FnOnce(&wgpu::Buffer, &wgpu::Buffer) -> R) -> R {
        let scratch = self.scratch.lock().expect("the trace's buffers");
        let s = scratch.as_ref().expect("a resident batch has its buffers");
        f(&s.input, &s.hits)
    }

    fn submit_with(&self, rays: &[Ray], any: bool) -> Pending {
        assert!(rays.len() <= BATCH, "a batch is at most {BATCH} rays");
        let grouped = self.group(rays);
        self.submit_grouped_with(rays, grouped, any)
    }

    fn submit_grouped_with(&self, rays: &[Ray], grouped: Grouped, any: bool) -> Pending {
        assert!(rays.len() <= BATCH, "a batch is at most {BATCH} rays");
        let mut scratch = self.scratch.lock().expect("the trace's buffers");
        assert!(
            scratch.as_ref().is_none_or(|s| !s.busy),
            "one batch in flight: collect it before the next"
        );
        if rays.is_empty() {
            return Pending {
                count: 0,
                index: None,
                order: None,
                upload: Duration::ZERO,
                dispatch: Duration::ZERO,
            };
        }
        let Grouped { rays: moved, order } = grouped;
        let rays = moved.as_deref().unwrap_or(rays);
        let count = u32::try_from(rays.len()).expect("a batch is under 4 G rays");
        if scratch.as_ref().is_none_or(|s| s.rays < rays.len()) {
            // The old buffers go before the new ones are made.
            *scratch = None;
            *scratch = Some(Scratch::new(&self.device, rays.len()));
        }
        let s = scratch.as_mut().expect("made above");
        let size = (rays.len() * std::mem::size_of::<Record>()) as u64;
        let started = Instant::now();
        let mut upload = Duration::ZERO;
        let index = if crate::pace::paced() {
            self.submit_paced(s, rays, any)
        } else {
            self.queue.write_buffer(&s.input, 0, bytemuck::cast_slice(rays));
            upload = started.elapsed();
            let bound = self.bind(&s.input, &s.hits, count);
            let mut encoder = self.device.create_command_encoder(&Default::default());
            if any {
                self.record_any(&mut encoder, &bound);
            } else {
                self.record(&mut encoder, &bound);
            }
            encoder.copy_buffer_to_buffer(&s.hits, 0, &s.read, 0, size);
            self.queue.submit([encoder.finish()])
        };
        s.read
            .slice(..size)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map the light bake hits"));
        s.busy = true;
        Pending {
            count: rays.len(),
            index: Some(index),
            order,
            upload,
            dispatch: started.elapsed().saturating_sub(upload),
        }
    }

    /// A batch under a paced share (`pace`): in pieces of
    /// [`pace::piece`](crate::pace::piece) rays, each traced at the front of
    /// the buffers, its hits copied to their place in the read-back buffer,
    /// and waited for and rested after before the next. The hits are the
    /// whole batch's; the last piece's submission is returned.
    fn submit_paced(&self, s: &Scratch, rays: &[Ray], any: bool) -> wgpu::SubmissionIndex {
        let record = std::mem::size_of::<Record>() as u64;
        let mut at = 0usize;
        let mut last = None;
        while at < rays.len() {
            let n = crate::pace::piece(crate::pace::Kind::Rays, rays.len() - at);
            self.queue.write_buffer(&s.input, 0, bytemuck::cast_slice(&rays[at..at + n]));
            let bound = self.bind(&s.input, &s.hits, n as u32);
            let mut encoder = self.device.create_command_encoder(&Default::default());
            if any {
                self.record_any(&mut encoder, &bound);
            } else {
                self.record(&mut encoder, &bound);
            }
            encoder.copy_buffer_to_buffer(&s.hits, 0, &s.read, at as u64 * record, n as u64 * record);
            last = Some(crate::pace::submit(&self.device, crate::pace::Kind::Rays, n, || {
                self.queue.submit([encoder.finish()])
            }));
            at += n;
        }
        last.expect("a batch of at least one ray")
    }

    /// Waits for `pending`'s submission (not later work) and appends its
    /// hits to `out`, returning the time spent waiting for the device and
    /// copying the hits out of the mapped buffer.
    pub fn collect(&self, pending: Pending, out: &mut Vec<Record>) -> Collected {
        let Some(index) = pending.index else {
            return Collected::default();
        };
        let started = Instant::now();
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .expect("wait for the light bake trace");
        let wait = started.elapsed();
        let started = Instant::now();
        let mut scratch = self.scratch.lock().expect("the trace's buffers");
        let s = scratch.as_mut().expect("a batch in flight has its buffers");
        let size = (pending.count * std::mem::size_of::<Record>()) as u64;
        {
            let view = s.read.slice(..size).get_mapped_range().expect("mapped");
            let hits = bytemuck::cast_slice::<u8, Record>(&view);
            match &pending.order {
                None => out.extend_from_slice(hits),
                Some(order) => {
                    // Hit `j` is for the ray that went in `j`th.
                    let base = out.len();
                    out.resize(base + hits.len(), Record::MISS);
                    for (h, &i) in hits.iter().zip(order) {
                        out[base + i as usize] = *h;
                    }
                }
            }
        }
        s.read.unmap();
        s.busy = false;
        Collected {
            wait,
            readback: started.elapsed(),
        }
    }

    /// The bytes [`Tracer::trace`]'s buffers hold on the device now.
    pub fn scratch_bytes(&self) -> u64 {
        self.scratch
            .lock()
            .expect("the trace's buffers")
            .as_ref()
            .map_or(0, Scratch::bytes)
    }

    /// The time the device takes to trace `rays` `repeats` times over:
    /// the rays are uploaded and traced once to warm up first, then every
    /// round's dispatches go in one submission, waited for.
    pub fn time(&self, rays: &[Ray], repeats: u32) -> Duration {
        // Grouped as `submit` groups them, which the timing leaves out.
        let batches: Vec<Bound> = rays
            .chunks(BATCH)
            .map(|c| {
                if c.len() < crate::group::MIN {
                    return self.batch(c);
                }
                let order = crate::group::order(c, self.bounds.0, self.bounds.1);
                self.batch(&crate::group::gather(c, &order))
            })
            .collect();
        let run = |rounds: u32| {
            let mut encoder = self.device.create_command_encoder(&Default::default());
            for _ in 0..rounds {
                for b in &batches {
                    self.record(&mut encoder, b);
                }
            }
            self.queue.submit([encoder.finish()]);
            self.wait();
        };
        run(1);
        let started = Instant::now();
        run(repeats.max(1));
        started.elapsed()
    }
}

/// A buffer holding `bytes`; an empty one holds 64 zero bytes, since a
/// binding may not be empty and must hold one of its largest entries
/// (a triangle is 48 bytes, a node 32).
pub(crate) fn buffer(
    device: &wgpu::Device,
    label: &str,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let zeros = [0u8; 64];
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: if bytes.is_empty() { &zeros[..] } else { bytes },
        usage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh::{Bvh, Hit};
    use crate::mask::Masks;
    use crate::transport::par_map;
    use crate::{rays, rooms};

    /// The GPU's hit and the CPU's agree: both miss, or both hit at the
    /// same distance (to 1e-4 of it). A different triangle at the same
    /// distance is a shared edge or corner, which either may take. The
    /// front flag must agree where the triangle does.
    fn agree(cpu: Option<Hit>, gpu: Option<Hit>) -> bool {
        match (cpu, gpu) {
            (None, None) => true,
            (Some(c), Some(g)) => {
                (c.t - g.t).abs() <= 1e-4 * c.t.max(1.0) && (c.tri != g.tri || c.front == g.front)
            }
            _ => false,
        }
    }

    /// The slice's proof (gpu-lightmaps.md, "Slices", 1): a million rays
    /// through invented rooms with grates, leaves and ghost panels hit on
    /// the GPU what `Bvh::closest` hits. Metal compiles WGSL with fast
    /// math (an approximate divide, fused multiplies), so a ray that
    /// grazes a triangle's edge or a hit on a mask's texel border may go
    /// the other way: at most one ray in 10,000 may disagree. Skips with
    /// no GPU device.
    #[test]
    fn a_million_rays_hit_on_the_gpu_what_the_bvh_hits() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let level = rooms::level([8, 6], 4, 21);
        let masks = Masks::new(&level.coverage);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &masks);
        let rays = rays::proof(&level.tris, 1_000_000, 17);
        assert_eq!(rays.len(), 1_000_000);
        // Over one batch, so the batches' seam is crossed.
        let gpu = Tracer::new(&ctx.device, &ctx.queue, &scene).trace(&rays);
        assert_eq!(gpu.len(), rays.len());
        let cpu = par_map(rays.len(), |i| {
            let r = &rays[i];
            bvh.closest(&level.tris, &masks, r.origin, r.dir, r.limit)
        });
        let (mut same, mut through, mut back) = (0, 0, 0);
        let mut wrong = Vec::new();
        for (i, (c, g)) in cpu.iter().zip(&gpu).enumerate() {
            let g = g.hit();
            if !agree(*c, g) {
                wrong.push((i, *c, g));
                continue;
            }
            same += (c.map(|h| h.tri) == g.map(|h| h.tri)) as usize;
            through +=
                c.is_some_and(|h| level.tris[h.tri as usize].material != rooms::WALL) as usize;
            back += c.is_some_and(|h| !h.front) as usize;
        }
        eprintln!(
            "{} rays: {same} on the same triangle, {} disagree; {through} hits on masks, {back} on back faces",
            rays.len(),
            wrong.len()
        );
        assert!(
            wrong.len() <= rays.len() / 10_000,
            "{} disagree, first {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(8)]
        );
        assert!(same >= rays.len() * 999 / 1000);
        // The alpha tests and both faces were exercised.
        assert!(through > rays.len() / 20 && back > rays.len() / 50);
    }

    /// Rays sent on past their first hit (`Ray::after`, as the transport
    /// sends a ray past a hit the cutout lets through) hit on the GPU what
    /// the flat walk hits from the same origin past that distance, and a
    /// batch submitted, then collected while nothing else is in flight,
    /// gives what `trace` gives. Skips with no GPU device.
    #[test]
    fn rays_sent_on_past_a_hit_agree_with_the_flat_walk() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let level = rooms::level([4, 3], 3, 13);
        let masks = Masks::new(&level.coverage);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &masks);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let rays = rays::proof(&level.tris, 200_000, 23);
        let first = tracer.trace(&rays);
        let mut again = Vec::new();
        for (r, h) in rays.iter().zip(&first) {
            if let Some(h) = h.hit() {
                again.push(r.after(h.t));
            }
        }
        assert!(again.len() > rays.len() / 2);
        let mut on = Vec::new();
        let pending = tracer.submit(&again);
        tracer.collect(pending, &mut on);
        assert_eq!(on.len(), again.len());
        let cpu = par_map(again.len(), |i| scene.closest(&again[i]).hit());
        let wrong = cpu
            .iter()
            .zip(&on)
            .filter(|(c, g)| !agree(**c, g.hit()))
            .count();
        assert!(wrong <= again.len() / 10_000 + 1, "{wrong} of {} disagree", again.len());
        // Nothing comes back at or before the hit it went on past.
        for (r, g) in again.iter().zip(&on) {
            assert!(g.hit().is_none_or(|h| h.t > r.start()));
        }
    }

    /// The first-hit walk meets something exactly where the nearest-hit
    /// walk does, on rays through grates and ghost panels, so the paths'
    /// shadow rays read the same misses. Skips with no GPU device.
    #[test]
    fn the_first_hit_walk_meets_what_the_nearest_hit_walk_meets() {
        let level = rooms::level([4, 3], 3, 29);
        let masks = Masks::new(&level.coverage);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &masks);
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let rays = rays::proof(&level.tris, 300_000, 31);
        let nearest = tracer.trace(&rays);
        let first = tracer.trace_any(&rays);
        assert_eq!(first.len(), rays.len());
        let met = nearest.iter().filter(|h| h.hit().is_some()).count();
        assert!(met > rays.len() / 2 && met < rays.len());
        for (i, (n, f)) in nearest.iter().zip(&first).enumerate() {
            assert_eq!(n.hit().is_some(), f.hit().is_some(), "ray {i}");
        }
    }

    #[test]
    fn an_empty_scene_misses_on_the_gpu() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let scene = Scene::new(&[], &Bvh::new(&[]), &Masks::default());
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let hits = tracer.trace(&[Ray::new([0.0; 3], [0.0, 0.0, 1.0], 10.0)]);
        assert_eq!(hits, [Record::MISS]);
        assert!(tracer.trace(&[]).is_empty());
    }

    /// Batches share one set of buffers: a trace over two batches, and a
    /// smaller one after it, hold one full batch's rays, hits and read-back
    /// on the device (the transport's hundreds of batches did not pile up).
    #[test]
    fn the_batches_share_one_set_of_buffers() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let scene = Scene::new(&[], &Bvh::new(&[]), &Masks::default());
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let per_ray = (std::mem::size_of::<Ray>() + 2 * std::mem::size_of::<Record>()) as u64;
        let small = vec![Ray::new([0.0; 3], [0.0, 0.0, 1.0], 10.0); 1000];
        assert_eq!(tracer.trace(&small).len(), 1000);
        assert_eq!(tracer.scratch_bytes(), 1000 * per_ray);
        let rays = vec![Ray::new([0.0; 3], [0.0, 0.0, 1.0], 10.0); BATCH + 10];
        let hits = tracer.trace(&rays);
        assert!(hits.len() == rays.len() && hits.iter().all(|h| *h == Record::MISS));
        assert_eq!(tracer.scratch_bytes(), BATCH as u64 * per_ray);
        assert_eq!(tracer.trace(&small).len(), 1000);
        assert_eq!(tracer.scratch_bytes(), BATCH as u64 * per_ray);
    }
}
