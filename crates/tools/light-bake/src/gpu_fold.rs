//! The transport's fold on the device (docs/engine/native-render/lighting/live-gi.md,
//! "The fold on the device"): a run's hits are mapped to senders and each
//! point's [`MAX_LINKS`] links made by `gpu_fold.wgsl`, one workgroup a
//! point, and only the folded rows are read back. [`crate::transport`]'s
//! CPU fold (`Gathered`) is the reference and stays callable
//! ([`crate::transport::FoldOn::Cpu`]).
//!
//! The shader reads the static tables of the bake ([`Tables`]: the
//! triangles' clusters, cards and facings, the surfel hash table, the
//! surfels' positions and the sky's directions and grid) from one word
//! buffer, and per run a slot table (where each point's rays are in the
//! ray and hit buffers) and each point's sky. The hits come from the
//! tracer's buffers where they were traced ([`Folder::start`]), or from
//! buffers the CPU's records were put in after the cutout's send-on rounds
//! ([`Folder::start_uploaded`]).
use crate::flat::{Ray, Record};
use crate::transport::{Surfel, MAX_LINKS, RAYS};
use crate::{V3, gpu};
use std::sync::Mutex;
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("gpu_fold.wgsl");
/// Points a run folds: [`crate::transport`]'s run of points per batch.
pub(crate) const CAP: usize = gpu::BATCH / RAYS as usize;
/// Words of a point's meta: back, lost, link count, a pad and 16 distances.
pub(crate) const META: usize = 20;
/// A slot's words in the surfel hash table: the cluster, the facing, the
/// cell's three coordinates and the surfel.
const STRIDE: usize = 6;
/// `Tables::sky_cell`'s mark of a cell the scan answers.
pub(crate) const NONE: u32 = u32::MAX;

fn mix(h: u32, w: u32) -> u32 {
    let mut x = (h ^ w).wrapping_mul(0x9E37_79B1);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA77);
    x ^ (x >> 13)
}

/// The hash of a surfel cell, as `gpu_fold.wgsl`'s `cell_hash`.
pub(crate) fn hash(cluster: u32, facing: u32, at: [i32; 3]) -> u32 {
    let mut h = mix(0x0123_4567, cluster);
    h = mix(h, facing);
    for a in at {
        h = mix(h, a as u32);
    }
    h
}

/// What the shader looks up, in words: triangles (3 each), mixed corner
/// normals (12), the surfel hash table (6 a slot, a power of two of them),
/// the surfels' positions (4), the sky's directions (4) and its grid's bytes.
pub(crate) struct Tables {
    words: Vec<u32>,
    mask: u32,
    first_sky: u32,
    cell: f32,
    sky_bins: u32,
    use_sky_table: bool,
    tris_at: u32,
    mixed_at: u32,
    table_at: u32,
    pos_at: u32,
    sky_dirs_at: u32,
    sky_cells_at: u32,
}

impl Tables {
    /// `tris`: per world triangle, its cluster, its facing with the card bit
    /// at 8 and its index among `mixed`'s (12 floats a triangle). `sky_cells`
    /// is `SkyTable`'s grid (empty for none).
    pub(crate) fn new(
        surfels: &[Surfel],
        tris: &[u32],
        mixed: &[f32],
        sky_dirs: &[V3],
        sky_cells: &[u8],
        cell: f32,
    ) -> Self {
        let mut words = Vec::with_capacity(tris.len() + mixed.len() + surfels.len() * 14 + 4096);
        let tris_at = words.len() as u32;
        words.extend_from_slice(tris);
        let mixed_at = words.len() as u32;
        words.extend(mixed.iter().map(|f| f.to_bits()));
        let table_at = words.len() as u32;
        let slots = (surfels.len() * 2).next_power_of_two().max(16);
        words.resize(words.len() + slots * STRIDE, 0);
        let table = &mut words[table_at as usize..];
        for row in table.chunks_mut(STRIDE) {
            row[5] = NONE;
        }
        let mask = slots as u32 - 1;
        for (i, s) in surfels.iter().enumerate() {
            let c = &s.cell;
            let mut at = hash(c.cluster, u32::from(c.facing), c.at) & mask;
            while table[at as usize * STRIDE + 5] != NONE {
                at = (at + 1) & mask;
            }
            let row = &mut table[at as usize * STRIDE..][..STRIDE];
            row[0] = c.cluster;
            row[1] = u32::from(c.facing);
            row[2] = c.at[0] as u32;
            row[3] = c.at[1] as u32;
            row[4] = c.at[2] as u32;
            row[5] = i as u32;
        }
        let pos_at = words.len() as u32;
        for s in surfels {
            words.extend(s.position.iter().map(|f| f.to_bits()));
            words.push(0);
        }
        let sky_dirs_at = words.len() as u32;
        for d in sky_dirs {
            words.extend(d.iter().map(|f| f.to_bits()));
            words.push(0);
        }
        let sky_cells_at = words.len() as u32;
        words.extend(sky_cells.chunks(4).map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        }));
        words.push(0);
        Self {
            words,
            mask,
            first_sky: surfels.len() as u32,
            cell,
            sky_bins: sky_dirs.len() as u32,
            use_sky_table: !sky_cells.is_empty(),
            tris_at,
            mixed_at,
            table_at,
            pos_at,
            sky_dirs_at,
            sky_cells_at,
        }
    }
}

/// A run's folded rows as the device wrote them: each point's [`META`]
/// words, its [`MAX_LINKS`] link words and (when kept) its direction words,
/// two snorm16 to a word.
pub(crate) struct Raw {
    pub points: usize,
    pub meta: Vec<u32>,
    pub links: Vec<u32>,
    pub dirs: Vec<u32>,
}

/// A fold submitted: [`Folder::finish`] waits for it and reads its rows.
#[must_use = "a started fold is finished"]
pub(crate) struct Job {
    index: wgpu::SubmissionIndex,
    which: usize,
    points: usize,
    keep_dirs: bool,
}

/// The fold's pipeline and buffers, on the tracer's device.
pub(crate) struct Folder {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    stat: wgpu::Buffer,
    tables: Tables,
    /// A run's slots, then its points' skies.
    per: wgpu::Buffer,
    /// A run's folded rows: meta, links, then directions, a point's each.
    out: wgpu::Buffer,
    /// Two read-back buffers, so a fold is read while the next is made.
    reads: [wgpu::Buffer; 2],
    /// The rays and hits a run of CPU records is uploaded to.
    uploaded: Mutex<Option<(wgpu::Buffer, wgpu::Buffer)>>,
}

fn plain(device: &wgpu::Device, label: &str, size: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (size as u64).max(256).next_multiple_of(16),
        usage,
        mapped_at_creation: false,
    })
}

impl Folder {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, mut tables: Tables) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("light bake fold"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("light bake fold"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let stat = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("light bake fold tables"),
            contents: bytemuck::cast_slice(&tables.words),
            usage: wgpu::BufferUsages::STORAGE,
        });
        // The words are on the device now.
        tables.words = Vec::new();
        let row = META + 2 * MAX_LINKS;
        let read = || {
            plain(
                device,
                "light bake fold read back",
                CAP * row * 4,
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            )
        };
        Self {
            per: plain(
                device,
                "light bake fold slots",
                (CAP * RAYS as usize + CAP) * 4,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ),
            out: plain(
                device,
                "light bake fold rows",
                CAP * row * 4,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            reads: [read(), read()],
            device: device.clone(),
            queue: queue.clone(),
            pipeline,
            stat,
            tables,
            uploaded: Mutex::new(None),
        }
    }

    /// Folds a run of `sky.len()` points: point `i`'s ray `j` is at
    /// `slot[i * RAYS + j]` of `rays` and `hits` (buffers of
    /// [`Ray`]s and [`Record`]s); `sky[i]` is the point's sky or [`NONE`].
    /// Returns once the work is submitted; the next fold may be started
    /// before this one is finished when it uses the other `which` (0 or 1).
    pub(crate) fn start(
        &self,
        which: usize,
        rays: &wgpu::Buffer,
        hits: &wgpu::Buffer,
        slot: &[u32],
        sky: &[u32],
        keep_dirs: bool,
    ) -> Job {
        let points = sky.len();
        assert!(points <= CAP && slot.len() == points * RAYS as usize);
        let t = &self.tables;
        self.queue.write_buffer(&self.per, 0, bytemuck::cast_slice(slot));
        let sky_at = CAP * RAYS as usize;
        self.queue.write_buffer(&self.per, (sky_at * 4) as u64, bytemuck::cast_slice(sky));
        let params: [u32; 16] = [
            points as u32,
            t.first_sky,
            t.cell.to_bits(),
            t.mask,
            u32::from(keep_dirs),
            u32::from(t.use_sky_table),
            t.tris_at,
            t.mixed_at,
            t.table_at,
            t.pos_at,
            t.sky_dirs_at,
            t.sky_cells_at,
            sky_at as u32,
            CAP as u32,
            t.sky_bins,
            0,
        ];
        let params = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("light bake fold params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let layout = self.pipeline.get_bind_group_layout(0);
        let resources = [&params, rays, hits, &self.per, &self.stat, &self.out];
        let entries: Vec<wgpu::BindGroupEntry> = resources
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light bake fold"),
            layout: &layout,
            entries: &entries,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("light bake fold"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(points.max(1) as u32, 1, 1);
        }
        let read = &self.reads[which];
        let mut copy = |from: usize, words: usize| {
            encoder.copy_buffer_to_buffer(&self.out, (from * 4) as u64, read, (from * 4) as u64, (words * 4) as u64);
        };
        copy(0, points * META);
        copy(CAP * META, points * MAX_LINKS);
        if keep_dirs {
            copy(CAP * (META + MAX_LINKS), points * MAX_LINKS);
        }
        let index = self.queue.submit([encoder.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map the light bake fold"));
        Job {
            index,
            which,
            points,
            keep_dirs,
        }
    }

    /// [`Folder::start`] over CPU records: `rays` and `records` of a run
    /// (the cutout's send-on rounds done) are put in buffers of the fold's.
    pub(crate) fn start_uploaded(
        &self,
        which: usize,
        rays: &[Ray],
        records: &[Record],
        slot: &[u32],
        sky: &[u32],
        keep_dirs: bool,
    ) -> Job {
        assert_eq!(rays.len(), records.len());
        let mut up = self.uploaded.lock().expect("the fold's upload buffers");
        if up.is_none() {
            let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            *up = Some((
                plain(&self.device, "light bake fold rays", gpu::BATCH * std::mem::size_of::<Ray>(), usage),
                plain(&self.device, "light bake fold records", gpu::BATCH * std::mem::size_of::<Record>(), usage),
            ));
        }
        let (rb, hb) = up.as_ref().expect("made above");
        self.queue.write_buffer(rb, 0, bytemuck::cast_slice(rays));
        self.queue.write_buffer(hb, 0, bytemuck::cast_slice(records));
        self.start(which, rb, hb, slot, sky, keep_dirs)
    }

    /// Waits for `job` and copies its rows out of the read-back buffer.
    pub(crate) fn finish(&self, job: Job) -> Raw {
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(job.index),
                timeout: None,
            })
            .expect("wait for the light bake fold");
        let read = &self.reads[job.which];
        let (meta, links, dirs) = {
            let view = read.slice(..).get_mapped_range().expect("mapped");
            let words = bytemuck::cast_slice::<u8, u32>(&view);
            let part = |from: usize, n: usize| words[from..from + n].to_vec();
            (
                part(0, job.points * META),
                part(CAP * META, job.points * MAX_LINKS),
                if job.keep_dirs {
                    part(CAP * (META + MAX_LINKS), job.points * MAX_LINKS)
                } else {
                    Vec::new()
                },
            )
        };
        read.unmap();
        Raw {
            points: job.points,
            meta,
            links,
            dirs,
        }
    }
}
