//! The GPU paths' sums and denoiser at a fixed sample count
//! (docs/engine/native-render/lighting/gpu-paths.md, "Sums and denoise on
//! the device"): each pass's samples go into per-texel sums on the device
//! (`gpu_sums.wgsl`, `accumulate`), and after the last pass the sums
//! become layers, are filtered by [`crate::denoise`]'s à-trous passes and
//! are read back once. Nothing a pass makes crosses to the CPU, so the
//! passes are submitted back to back.
//!
//! [`crate::denoise::filter`] on the CPU's sums is the oracle; the layers
//! agree within float rounding (the variance's running mean is f32 here,
//! f64 on the CPU).
use crate::accumulate::BakedPage;
use crate::denoise;
use crate::gpu::Tracer;
use crate::receivers::Page;
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};

const SHADER: &str = include_str!("gpu_sums.wgsl");
const GROUP: u32 = 64;
const GROUPS_X: u32 = 32_768;
const NONE: u32 = u32::MAX;
/// Floats of a row's sums, its records and its read back.
const ROW: usize = 16;
/// Floats of a row's sums: `accumulate::SUMS_ROW`, as `gpu_sums.wgsl`'s.
const SUMS_ROW: usize = crate::accumulate::SUMS_ROW;
/// The records the last filter step writes: the prefilter and
/// [`denoise::PASSES`] passes ping-pong from `records[0]`.
const LAST_RECORDS: usize = ((denoise::PASSES + 1) % 2) as usize;
/// Rows of the read back copied a submission under a paced share: 16 MiB.
const COPY_ROWS: u32 = 1 << 18;


/// The shader's `SumParams`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct SumParams {
    first: u32,
    count: u32,
    groups_x: u32,
    spread: i32,
}

/// The shader with the least squares projector (`accumulate::projector`)
/// as its `PROJ` table, so the device and the CPU fit with one matrix.
fn shader_source() -> String {
    let p = crate::accumulate::projector();
    let list: Vec<String> = p.iter().flatten().map(|v| format!("{v:e}")).collect();
    format!("var<private> PROJ: array<f32, 36> = array<f32, 36>({});\n{SHADER}", list.join(", "))
}

fn groups(count: u32) -> [u32; 2] {
    let g = count.div_ceil(GROUP).max(1);
    let x = g.min(GROUPS_X);
    [x, g.div_ceil(x)]
}

/// The four entry points.
pub(crate) struct Pipelines {
    accumulate: wgpu::ComputePipeline,
    prepare: wgpu::ComputePipeline,
    atrous: wgpu::ComputePipeline,
    output: wgpu::ComputePipeline,
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("light bake sums"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            accumulate: pipeline("accumulate"),
            prepare: pipeline("prepare"),
            atrous: pipeline("atrous"),
            output: pipeline("output"),
        }
    }
}

fn plain(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(256).next_multiple_of(16),
        usage,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &wgpu::Device,
    pipeline: &wgpu::ComputePipeline,
    label: &str,
    buffers: &[(u32, &wgpu::Buffer)],
) -> wgpu::BindGroup {
    let layout = pipeline.get_bind_group_layout(0);
    let entries: Vec<wgpu::BindGroupEntry> = buffers
        .iter()
        .map(|&(binding, b)| wgpu::BindGroupEntry {
            binding,
            resource: b.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &entries,
    })
}

fn dispatch(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, group: &wgpu::BindGroup, g: [u32; 2]) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("light bake sums"),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(g[0], g[1], 1);
}

/// One group's sums on the device, its guide for the filter and the
/// buffers its passes go through.
pub(crate) struct DeviceSums<'t> {
    tracer: &'t Tracer,
    pipes: &'t Pipelines,
    rows: u32,
    records: [wgpu::Buffer; 2],
    read: wgpu::Buffer,
    /// `accumulate`'s parameters, written before each pass's submission.
    add_params: wgpu::Buffer,
    add: wgpu::BindGroup,
    /// `prepare`, the à-trous passes (ping-pong) and `output`, in order,
    /// each with its parameters' buffer and what they hold for all rows.
    finish: Vec<(&'t wgpu::ComputePipeline, wgpu::BindGroup, wgpu::Buffer, SumParams)>,
    /// Kept alive for the bindings.
    _held: Vec<wgpu::Buffer>,
}

impl<'t> DeviceSums<'t> {
    /// Sums for the covered texels `at` (page, texel) of `pages`, in that
    /// order, reading each pass's samples from `samples` (the paths'
    /// `Sample` buffer).
    pub(crate) fn new(
        tracer: &'t Tracer,
        pipes: &'t Pipelines,
        pages: &[&Page],
        at: &[(usize, usize)],
        samples: &wgpu::Buffer,
    ) -> Result<Self> {
        let device = tracer.device();
        let queue = tracer.queue();
        let rows = u32::try_from(at.len()).expect("under 4 G texels");
        let limit = {
            let l = device.limits();
            l.max_storage_buffer_binding_size.min(l.max_buffer_size)
        };
        let row_bytes = (ROW * 4) as u64 * u64::from(rows);
        ensure!(
            (SUMS_ROW * 4) as u64 * u64::from(rows) <= limit,
            "the group's sums take {row_bytes} bytes, over the device's largest storage binding"
        );
        // The guide, the coordinates, the map and the page table.
        let mut guide: Vec<u32> = Vec::with_capacity(at.len() * 8);
        let mut coord: Vec<u32> = Vec::with_capacity(at.len());
        for &(k, i) in at {
            let page = pages[k];
            let t = &page.texels[i];
            let w = page.size[0] as usize;
            guide.extend(t.position.map(f32::to_bits));
            guide.push(t.chart);
            guide.extend(t.normal.map(f32::to_bits));
            guide.push(k as u32);
            coord.push((i % w) as u32 | (((i / w) as u32) << 16));
        }
        let mut map: Vec<u32> = Vec::new();
        let mut table: Vec<[u32; 4]> = Vec::with_capacity(pages.len());
        let mut row = 0u32;
        for page in pages {
            table.push([
                map.len() as u32,
                page.size[0],
                page.size[1],
                denoise::spacing(page).to_bits(),
            ]);
            for t in &page.texels {
                if t.covered() {
                    map.push(row);
                    row += 1;
                } else {
                    map.push(NONE);
                }
            }
        }
        ensure!(row == rows, "the rows are the pages' covered texels, in order");
        ensure!(
            (map.len() * 4) as u64 <= limit,
            "the group's texel map is over the device's largest storage binding"
        );
        let storage = wgpu::BufferUsages::STORAGE;
        let dst = storage | wgpu::BufferUsages::COPY_DST;
        let upload = |label: &str, words: &[u32]| {
            let b = plain(device, label, (words.len() * 4) as u64, dst);
            queue.write_buffer(&b, 0, bytemuck::cast_slice(words));
            b
        };
        let guide = upload("light bake sums guide", &guide);
        let coord = upload("light bake sums coordinates", &coord);
        let map = upload("light bake sums map", &map);
        let table = upload("light bake sums pages", table.as_flattened());
        let sums = plain(device, "light bake sums", (SUMS_ROW * 4) as u64 * u64::from(rows), dst);
        let records = [
            plain(device, "light bake records a", row_bytes, storage | wgpu::BufferUsages::COPY_SRC),
            plain(device, "light bake records b", row_bytes, storage | wgpu::BufferUsages::COPY_SRC),
        ];
        let read = plain(
            device,
            "light bake sums read back",
            row_bytes,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let params = |label: &str, p: SumParams| {
            let b = plain(device, label, std::mem::size_of::<SumParams>() as u64, uniform);
            queue.write_buffer(&b, 0, bytemuck::bytes_of(&p));
            b
        };
        let g = groups(rows);
        let whole = SumParams {
            first: 0,
            count: rows,
            groups_x: g[0],
            spread: 0,
        };
        let add_params = params("light bake sums add", whole);
        let add = bind(
            device,
            &pipes.accumulate,
            "light bake sums add",
            &[(0, &add_params), (1, samples), (2, &sums)],
        );
        let whole_params = params("light bake sums whole", whole);
        let mut held = Vec::new();
        let mut finish = vec![(
            &pipes.prepare,
            bind(
                device,
                &pipes.prepare,
                "light bake sums prepare",
                &[(0, &whole_params), (2, &sums), (8, &records[0])],
            ),
            whole_params.clone(),
            whole,
        )];
        // The variance's prefilter (spread 0), then the passes: step `s`
        // reads records[s % 2] and writes the other.
        for s in 0..=denoise::PASSES {
            let step = SumParams {
                spread: if s == 0 { 0 } else { 1 << (s - 1) },
                ..whole
            };
            let step_params = params("light bake sums atrous", step);
            let (from, to) = (&records[(s % 2) as usize], &records[((s + 1) % 2) as usize]);
            finish.push((
                &pipes.atrous,
                bind(
                    device,
                    &pipes.atrous,
                    "light bake sums atrous",
                    &[
                        (0, &step_params),
                        (3, &guide),
                        (4, &coord),
                        (5, &map),
                        (6, &table),
                        (7, from),
                        (8, to),
                    ],
                ),
                step_params.clone(),
                step,
            ));
            held.push(step_params);
        }
        let last = LAST_RECORDS;
        finish.push((
            &pipes.output,
            bind(
                device,
                &pipes.output,
                "light bake sums output",
                &[(0, &whole_params), (2, &sums), (7, &records[last]), (8, &records[1 - last])],
            ),
            whole_params.clone(),
            whole,
        ));
        // The sums start at zero.
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&sums, 0, None);
        crate::pace::submit(device, crate::pace::Kind::Whole, 1, || queue.submit([encoder.finish()]));
        held.extend([whole_params, guide, coord, map, table, sums]);
        Ok(Self {
            tracer,
            pipes,
            rows,
            records,
            read,
            add_params,
            add,
            finish,
            _held: held,
        })
    }

    /// Records, into `encoder`, the sums taking the `count` samples of a
    /// pass's chunk whose first row is `first`. The parameters are written
    /// now, so the encoder is submitted before the next chunk's call.
    pub(crate) fn record_add(&self, encoder: &mut wgpu::CommandEncoder, first: u32, count: u32) {
        let g = groups(count);
        let p = SumParams {
            first,
            count,
            groups_x: g[0],
            spread: 0,
        };
        self.tracer
            .queue()
            .write_buffer(&self.add_params, 0, bytemuck::bytes_of(&p));
        dispatch(encoder, &self.pipes.accumulate, &self.add, g);
    }

    /// [`DeviceSums::finish`]'s passes under a paced share (`pace`): each
    /// pass over the rows a piece at a time ([`crate::pace::piece`] rows,
    /// waited for and rested after), the next pass after the last piece of
    /// the one before, then the read back's copy in pieces of [`COPY_ROWS`].
    /// The last copy's submission is returned.
    fn finish_paced(&self, out: &wgpu::Buffer) -> wgpu::SubmissionIndex {
        use crate::pace::{self, Kind};
        let (device, queue) = (self.tracer.device(), self.tracer.queue());
        for (pipeline, group, buffer, whole) in &self.finish {
            let mut at = 0u32;
            while at < self.rows {
                let k = pace::piece(Kind::Rows, (self.rows - at) as usize) as u32;
                let g = groups(k);
                let p = SumParams {
                    first: at,
                    count: k,
                    groups_x: g[0],
                    ..*whole
                };
                queue.write_buffer(buffer, 0, bytemuck::bytes_of(&p));
                let mut encoder = device.create_command_encoder(&Default::default());
                dispatch(&mut encoder, pipeline, group, g);
                pace::submit(device, Kind::Rows, k as usize, || queue.submit([encoder.finish()]));
                at += k;
            }
        }
        let row = (ROW * 4) as u64;
        let mut at = 0u32;
        let mut last = None;
        while at < self.rows || last.is_none() {
            let k = COPY_ROWS.min(self.rows - at);
            let mut encoder = device.create_command_encoder(&Default::default());
            if k > 0 {
                encoder.copy_buffer_to_buffer(out, u64::from(at) * row, &self.read, u64::from(at) * row, u64::from(k) * row);
            }
            last = Some(pace::submit(device, Kind::Whole, 1, || queue.submit([encoder.finish()])));
            at += k;
        }
        last.expect("one copy at least")
    }

    /// The sums made into layers, filtered and read back: each page's
    /// layers, with no sun layer, marked [`BakedPage::denoised`].
    pub(crate) fn finish(self, pages: &[&Page], at: &[(usize, usize)]) -> Vec<BakedPage> {
        let (device, queue) = (self.tracer.device(), self.tracer.queue());
        let out = &self.records[1 - LAST_RECORDS];
        let size = (ROW * 4) as u64 * u64::from(self.rows);
        let index = if crate::pace::paced() {
            self.finish_paced(out)
        } else {
            let g = groups(self.rows);
            let mut encoder = device.create_command_encoder(&Default::default());
            for (pipeline, group, _, _) in &self.finish {
                dispatch(&mut encoder, pipeline, group, g);
            }
            encoder.copy_buffer_to_buffer(out, 0, &self.read, 0, size);
            queue.submit([encoder.finish()])
        };
        self.read
            .slice(..size)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map the light bake layers"));
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .expect("wait for the light bake layers");
        let mut baked: Vec<BakedPage> = pages
            .iter()
            .map(|p| {
                let n = p.texels.len();
                BakedPage {
                    ambient: vec![[0.0; 3]; n],
                    sh: std::array::from_fn(|_| vec![[0.0; 4]; n]),
                    sun: vec![[0.0; 4]; n],
                    buried: vec![0.0; n],
                    variance: vec![-1.0; n],
                    samples: 0,
                    denoised: true,
                }
            })
            .collect();
        {
            let view = self.read.slice(..size).get_mapped_range().expect("mapped");
            let floats = bytemuck::cast_slice::<u8, f32>(&view);
            for (r, &(k, i)) in floats.chunks_exact(ROW).zip(at) {
                let b = &mut baked[k];
                b.ambient[i] = [r[0], r[1], r[2]];
                b.buried[i] = r[3];
                for c in 0..3 {
                    b.sh[c][i] = [r[4 + 4 * c], r[5 + 4 * c], r[6 + 4 * c], 0.0];
                }
                b.samples += r[7] as u64;
                b.variance[i] = r[11];
            }
        }
        self.read.unmap();
        baked
    }
}
