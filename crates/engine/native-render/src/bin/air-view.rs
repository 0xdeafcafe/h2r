//! Runs GPU passes written down in a JSON file on a headless device and
//! writes pictures and GPU times: the bench the clouds and the volumetric
//! fog are drawn on (docs/engine/native-render/post/air-view.md). The WGSL
//! is read from disk at every run, so a shader is worked on with no build.
//!
//! `air-view run.json`
//!
//! ```json
//! { "textures": { "out": { "size": [640, 360], "format": "rgba8unorm" } },
//!   "buffers":  { "params": { "bytes": 64 } },
//!   "modules":  { "m": ["a.wgsl", "b.wgsl"] },
//!   "passes":   [ { "label": "draw", "module": "m", "entry": "fs",
//!                   "groups": [[["params", 0], ["linear", 1], ["noise", 2]]],
//!                   "targets": ["out"] } ],
//!   "frames":   [ { "write": { "params": [0.0, 1.0] },
//!                   "save": { "out": "/tmp/out.png" } } ] }
//! ```
//!
//! A resource is a texture (`name`, `name:MIP`, `name:MIP:LAYER`; `name*`
//! for a storage texture), a buffer or a sampler (`linear`, `repeat`,
//! `nearest`, `compare`). `%` in a name is the frame's parity and `^` the
//! last frame's, for a pair of histories. A pass with `once` runs in the
//! first frame alone; one with `dispatch` is a compute pass.
use std::collections::BTreeMap;

use serde_json::Value;

type Fault = String;

struct Tex {
    texture: wgpu::Texture,
    cube: bool,
}

fn format_of(name: &str) -> Result<wgpu::TextureFormat, Fault> {
    use wgpu::TextureFormat as F;
    Ok(match name {
        "rgba8unorm" => F::Rgba8Unorm,
        "rgba16float" => F::Rgba16Float,
        "rgba32float" => F::Rgba32Float,
        "rg16float" => F::Rg16Float,
        "r16float" => F::R16Float,
        "r32float" => F::R32Float,
        "rg11b10ufloat" => F::Rg11b10Ufloat,
        "r8unorm" => F::R8Unorm,
        "rg8unorm" => F::Rg8Unorm,
        "depth32float" => F::Depth32Float,
        _ => return Err(format!("no format {name}")),
    })
}

fn numbers(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default()
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, Fault> {
    v[key].as_str().ok_or_else(|| format!("`{key}` is missing in {v}"))
}

struct Bench {
    device: wgpu::Device,
    queue: wgpu::Queue,
    textures: BTreeMap<String, Tex>,
    buffers: BTreeMap<String, (wgpu::Buffer, bool)>,
    samplers: BTreeMap<&'static str, wgpu::Sampler>,
}

/// A bound resource's name, level, layer and whether it is a storage
/// texture.
struct Name<'a> {
    base: &'a str,
    mip: Option<u32>,
    layer: Option<u32>,
    storage: bool,
}

fn name_of(full: &str) -> Name<'_> {
    let (full, storage) = full.strip_suffix('*').map_or((full, false), |f| (f, true));
    let mut parts = full.split(':');
    let base = parts.next().unwrap_or_default();
    let mut number = || parts.next().and_then(|p| p.parse().ok());
    let mip = number();
    Name { base, mip, layer: number(), storage }
}

impl Bench {
    fn tex(&self, name: &str) -> Result<&Tex, Fault> {
        self.textures.get(name).ok_or_else(|| format!("no texture {name}"))
    }

    fn view(&self, n: &Name<'_>, target: bool) -> Result<wgpu::TextureView, Fault> {
        let t = self.tex(n.base)?;
        let flat = target || n.layer.is_some();
        let dimension = match t.texture.dimension() {
            wgpu::TextureDimension::D3 => wgpu::TextureViewDimension::D3,
            _ if t.cube && !flat => wgpu::TextureViewDimension::Cube,
            _ => wgpu::TextureViewDimension::D2,
        };
        Ok(t.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(dimension),
            base_mip_level: n.mip.unwrap_or(0),
            mip_level_count: (target || n.storage || n.mip.is_some()).then_some(1),
            base_array_layer: n.layer.unwrap_or(0),
            array_layer_count: flat.then_some(1),
            ..Default::default()
        }))
    }

    /// What binds `name` at a slot: its layout and its view.
    fn slot(&self, name: &str, binding: u32) -> Result<(wgpu::BindGroupLayoutEntry, Option<wgpu::TextureView>), Fault> {
        let n = name_of(name);
        let mut visibility = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
        let mut view = None;
        let ty = if n.base == "compare" {
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)
        } else if self.samplers.contains_key(n.base) {
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
        } else if let Some((_, uniform)) = self.buffers.get(n.base) {
            let ty = if *uniform {
                wgpu::BufferBindingType::Uniform
            } else {
                if n.storage {
                    visibility = wgpu::ShaderStages::COMPUTE;
                }
                wgpu::BufferBindingType::Storage { read_only: !n.storage }
            };
            wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }
        } else {
            let t = self.tex(n.base)?;
            let v = self.view(&n, false)?;
            let view_dimension = match t.texture.dimension() {
                wgpu::TextureDimension::D3 => wgpu::TextureViewDimension::D3,
                _ if t.cube && n.layer.is_none() => wgpu::TextureViewDimension::Cube,
                _ => wgpu::TextureViewDimension::D2,
            };
            view = Some(v);
            let format = t.texture.format();
            if n.storage {
                visibility = wgpu::ShaderStages::COMPUTE;
                wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format, view_dimension }
            } else {
                let sample_type = match format {
                    wgpu::TextureFormat::Depth32Float => wgpu::TextureSampleType::Depth,
                    wgpu::TextureFormat::R32Float | wgpu::TextureFormat::Rgba32Float => wgpu::TextureSampleType::Float { filterable: false },
                    _ => wgpu::TextureSampleType::Float { filterable: true },
                };
                wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false }
            }
        };
        Ok((wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }, view))
    }

    fn groups(&self, pass: &Value, parity: usize) -> Result<Vec<(wgpu::BindGroupLayout, wgpu::BindGroup)>, Fault> {
        let mut out = Vec::new();
        for group in pass["groups"].as_array().into_iter().flatten() {
            let mut layout = Vec::new();
            let mut bound = Vec::new();
            for pair in group.as_array().into_iter().flatten() {
                let name = turned(pair[0].as_str().ok_or("a binding is [name, number]")?, parity);
                let binding = pair[1].as_u64().ok_or("a binding is [name, number]")? as u32;
                let (entry, view) = self.slot(&name, binding)?;
                layout.push(entry);
                bound.push((name, binding, view));
            }
            let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &layout });
            let entries: Vec<_> = bound
                .iter()
                .map(|(name, binding, view)| {
                    let base = name_of(name).base;
                    let resource = match view {
                        Some(v) => wgpu::BindingResource::TextureView(v),
                        None => match self.buffers.get(base) {
                            Some((b, _)) => b.as_entire_binding(),
                            None => wgpu::BindingResource::Sampler(&self.samplers[base]),
                        },
                    };
                    wgpu::BindGroupEntry { binding: *binding, resource }
                })
                .collect();
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries: &entries });
            out.push((layout, group));
        }
        Ok(out)
    }

    /// The first level (or `name:MIP:LAYER`) of an 8-bit texture as a PNG,
    /// or any texture's bytes for a path that does not end in `.png`.
    fn save(&self, name: &str, path: &str) -> Result<(), Fault> {
        let n = name_of(name);
        let t = &self.tex(n.base)?.texture;
        let mip = n.mip.unwrap_or(0);
        let mut size = t.size().mip_level_size(mip, t.dimension());
        if t.dimension() == wgpu::TextureDimension::D2 {
            size.depth_or_array_layers = 1;
        }
        let texel = t.format().block_copy_size(None).ok_or("no texel size")?;
        let row = size.width * texel;
        let padded = row.div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(padded) * u64::from(size.height) * u64::from(size.depth_or_array_layers),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        let mut from = t.as_image_copy();
        from.mip_level = mip;
        from.origin.z = n.layer.unwrap_or(0);
        enc.copy_texture_to_buffer(
            from,
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(size.height) },
            },
            size,
        );
        self.queue.submit([enc.finish()]);
        let bytes = self.mapped(&buffer)?;
        let pixels: Vec<u8> = bytes.chunks(padded as usize).flat_map(|r| r[..row as usize].iter().copied()).collect();
        let out = if path.ends_with(".png") {
            if t.format() != wgpu::TextureFormat::Rgba8Unorm {
                return Err(format!("{name} is not rgba8unorm: no PNG of it"));
            }
            png(size.width, size.height, &pixels)
        } else {
            pixels
        };
        std::fs::write(path, out).map_err(|e| format!("{path}: {e}"))
    }

    fn mapped(&self, buffer: &wgpu::Buffer) -> Result<Vec<u8>, Fault> {
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let bytes = buffer.slice(..).get_mapped_range().map_err(|e| format!("{e:?}"))?.to_vec();
        Ok(bytes)
    }
}

/// `name` in a frame of `parity`: `%` is this frame's half of a pair, `^`
/// the last frame's.
fn turned(name: &str, parity: usize) -> String {
    name.replace('%', &parity.to_string()).replace('^', &(1 - parity).to_string())
}

/// An RGB PNG of RGBA rows, its data stored without compression.
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        *t = (0..8).fold(i as u32, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 });
    }
    let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(data);
        let crc = kind.iter().chain(data).fold(!0u32, |c, b| table[((c ^ u32::from(*b)) & 255) as usize] ^ (c >> 8));
        out.extend((!crc).to_be_bytes());
    };
    let mut raw = Vec::with_capacity((w * h * 3 + h) as usize);
    for row in rgba.chunks((w * 4) as usize) {
        raw.push(0);
        raw.extend(row.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
    }
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65535).count();
    for (i, b) in raw.chunks(65535).enumerate() {
        z.push(u8::from(i + 1 == blocks));
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(b);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| {
        let a = (a + u32::from(*v)) % 65521;
        (a, (b + a) % 65521)
    });
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut head = Vec::new();
    head.extend(w.to_be_bytes());
    head.extend(h.to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn blend_of(name: Option<&str>) -> Option<wgpu::BlendState> {
    let one = |dst_factor| wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor, operation: wgpu::BlendOperation::Add };
    let kept = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
    match name {
        // The scene times the pass's alpha, plus its colour.
        Some("over") => Some(wgpu::BlendState { color: one(wgpu::BlendFactor::SrcAlpha), alpha: kept }),
        Some("add") => Some(wgpu::BlendState { color: one(wgpu::BlendFactor::One), alpha: kept }),
        _ => None,
    }
}

enum Pipe {
    Draw(wgpu::RenderPipeline),
    Compute(wgpu::ComputePipeline),
}

fn run(path: &str) -> Result<(), Fault> {
    let doc = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let doc: Value = serde_json::from_str(&doc).map_err(|e| format!("{path}: {e}"))?;
    let instance = gfx::context::instance();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|e| e.to_string())?;
    let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::RG11B10UFLOAT_RENDERABLE | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM | wgpu::Features::FLOAT32_FILTERABLE;
    let features = adapter.features() & wanted;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("air-view"),
        required_features: features,
        required_limits: wgpu::Limits { max_sampled_textures_per_shader_stage: 32, ..Default::default() },
        ..Default::default()
    }))
    .map_err(|e| e.to_string())?;

    let mut bench = Bench { device, queue, textures: BTreeMap::new(), buffers: BTreeMap::new(), samplers: BTreeMap::new() };
    let sampler = |mode, filter, compare| {
        bench.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: mode,
            address_mode_v: mode,
            address_mode_w: mode,
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            compare,
            ..Default::default()
        })
    };
    let (clamp, repeat) = (wgpu::AddressMode::ClampToEdge, wgpu::AddressMode::Repeat);
    let samplers = [
        ("linear", sampler(clamp, wgpu::FilterMode::Linear, None)),
        ("repeat", sampler(repeat, wgpu::FilterMode::Linear, None)),
        ("nearest", sampler(clamp, wgpu::FilterMode::Nearest, None)),
        ("compare", sampler(clamp, wgpu::FilterMode::Linear, Some(wgpu::CompareFunction::LessEqual))),
    ];
    bench.samplers.extend(samplers);

    for (name, t) in doc["textures"].as_object().into_iter().flatten() {
        let size = numbers(&t["size"]);
        let format = format_of(text(t, "format")?)?;
        let cube = t["cube"].as_bool().unwrap_or(false);
        let deep = size.len() == 3;
        let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        if !deep {
            usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
        }
        if t["storage"].as_bool().unwrap_or(false) {
            usage |= wgpu::TextureUsages::STORAGE_BINDING;
        }
        let extent = wgpu::Extent3d {
            width: size.first().copied().unwrap_or(1.0) as u32,
            height: size.get(1).copied().unwrap_or(1.0) as u32,
            depth_or_array_layers: if cube { 6 } else { size.get(2).copied().unwrap_or(1.0) as u32 },
        };
        let texture = bench.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(name),
            size: extent,
            mip_level_count: t["mips"].as_u64().unwrap_or(1) as u32,
            sample_count: 1,
            dimension: if deep { wgpu::TextureDimension::D3 } else { wgpu::TextureDimension::D2 },
            format,
            usage,
            view_formats: &[],
        });
        // `file`: the first level's bytes, rows unpadded.
        if let Some(file) = t["file"].as_str() {
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let row = extent.width * format.block_copy_size(None).unwrap_or(4);
            let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(extent.height) };
            bench.queue.write_texture(texture.as_image_copy(), &bytes, layout, extent);
        }
        bench.textures.insert(name.clone(), Tex { texture, cube });
    }
    for (name, b) in doc["buffers"].as_object().into_iter().flatten() {
        let uniform = !b["storage"].as_bool().unwrap_or(false);
        let kind = if uniform { wgpu::BufferUsages::UNIFORM } else { wgpu::BufferUsages::STORAGE };
        let buffer = bench.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(name),
            size: b["bytes"].as_u64().ok_or("a buffer has `bytes`")?,
            usage: kind | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        bench.buffers.insert(name.clone(), (buffer, uniform));
    }

    let mut modules = BTreeMap::new();
    for (name, files) in doc["modules"].as_object().into_iter().flatten() {
        let mut source = String::new();
        for f in files.as_array().into_iter().flatten().filter_map(Value::as_str) {
            source.push_str(&std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?);
            source.push('\n');
        }
        modules.insert(
            name.clone(),
            bench.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(source.into()) }),
        );
    }

    let passes = doc["passes"].as_array().cloned().unwrap_or_default();
    let mut pipes = Vec::new();
    for pass in &passes {
        let module = modules.get(text(pass, "module")?).ok_or_else(|| format!("no module for {pass}"))?;
        let entry = text(pass, "entry")?;
        let label = pass["label"].as_str().unwrap_or(entry);
        let groups = bench.groups(pass, 0).map_err(|e| format!("{label}: {e}"))?;
        let layouts: Vec<_> = groups.iter().map(|(l, _)| Some(l)).collect();
        let layout = bench.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &layouts, immediate_size: 0 });
        if pass["dispatch"].is_array() {
            pipes.push(Pipe::Compute(bench.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })));
            continue;
        }
        let blend = blend_of(pass["blend"].as_str());
        let mut targets = Vec::new();
        for t in pass["targets"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let format = bench.tex(name_of(&turned(t, 0)).base)?.texture.format();
            targets.push(Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL }));
        }
        let depth_stencil = match pass["depth"].as_str() {
            Some(d) => Some(wgpu::DepthStencilState {
                format: bench.tex(name_of(d).base)?.texture.format(),
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            None => None,
        };
        pipes.push(Pipe::Draw(bench.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), compilation_options: Default::default(), targets: &targets }),
            primitive: Default::default(),
            depth_stencil,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })));
    }

    let timed = features.contains(wgpu::Features::TIMESTAMP_QUERY);
    let count = (passes.len() * 2) as u32;
    let set = timed.then(|| bench.device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count }));
    let stamp_bytes = u64::from(count) * 8;
    let stamp_buffer = |usage| bench.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: stamp_bytes.max(8), usage, mapped_at_creation: false });
    let resolved = stamp_buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let period = f64::from(bench.queue.get_timestamp_period());
    let mut times: Vec<Vec<f64>> = vec![Vec::new(); passes.len()];
    let frames = doc["frames"].as_array().cloned().unwrap_or_default();
    for (at, frame) in frames.iter().enumerate() {
        let parity = at % 2;
        for (name, v) in frame["write"].as_object().into_iter().flatten() {
            let floats: Vec<f32> = numbers(v).iter().map(|n| *n as f32).collect();
            let (buffer, _) = bench.buffers.get(name).ok_or_else(|| format!("no buffer {name}"))?;
            bench.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&floats));
        }
        let mut enc = bench.device.create_command_encoder(&Default::default());
        let mut ran = Vec::new();
        for (i, (pass, pipe)) in passes.iter().zip(&pipes).enumerate() {
            if at > 0 && pass["once"].as_bool().unwrap_or(false) {
                continue;
            }
            ran.push(i);
            let groups = bench.groups(pass, parity)?;
            let label = pass["label"].as_str();
            let (begin, end) = (Some(i as u32 * 2), Some(i as u32 * 2 + 1));
            match pipe {
                Pipe::Compute(pipe) => {
                    let mut p = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label,
                        timestamp_writes: set.as_ref().map(|query_set| wgpu::ComputePassTimestampWrites {
                            query_set,
                            beginning_of_pass_write_index: begin,
                            end_of_pass_write_index: end,
                        }),
                    });
                    p.set_pipeline(pipe);
                    for (g, (_, group)) in groups.iter().enumerate() {
                        p.set_bind_group(g as u32, group, &[]);
                    }
                    let n = numbers(&pass["dispatch"]);
                    p.dispatch_workgroups(n[0] as u32, n[1] as u32, n[2] as u32);
                }
                Pipe::Draw(pipe) => {
                    let mut views = Vec::new();
                    for t in pass["targets"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        views.push(bench.view(&name_of(&turned(t, parity)), true)?);
                    }
                    let depth = match pass["depth"].as_str() {
                        Some(d) => Some(bench.view(&name_of(d), true)?),
                        None => None,
                    };
                    let load = if pass["blend"].is_string() || pass["keep"].is_boolean() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
                    let targets: Vec<_> = views
                        .iter()
                        .map(|view| {
                            Some(wgpu::RenderPassColorAttachment {
                                view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                            })
                        })
                        .collect();
                    let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label,
                        color_attachments: &targets,
                        depth_stencil_attachment: depth.as_ref().map(|view| wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: set.as_ref().map(|query_set| wgpu::RenderPassTimestampWrites {
                            query_set,
                            beginning_of_pass_write_index: begin,
                            end_of_pass_write_index: end,
                        }),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    p.set_pipeline(pipe);
                    for (g, (_, group)) in groups.iter().enumerate() {
                        p.set_bind_group(g as u32, group, &[]);
                    }
                    p.draw(0..3, 0..1);
                }
            }
        }
        let read = stamp_buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        if let Some(set) = &set {
            // Only the queries this frame wrote.
            for i in &ran {
                let i = *i as u32 * 2;
                enc.resolve_query_set(set, i..i + 2, &resolved, 0);
                enc.copy_buffer_to_buffer(&resolved, 0, &read, u64::from(i) * 8, 16);
            }
        }
        bench.queue.submit([enc.finish()]);
        bench.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        if set.is_some() {
            let bytes = bench.mapped(&read)?;
            let stamps: Vec<u64> = bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes"))).collect();
            for i in ran {
                times[i].push(stamps[2 * i + 1].saturating_sub(stamps[2 * i]) as f64 * period / 1e6);
            }
        }
        for (name, path) in frame["save"].as_object().into_iter().flatten() {
            bench.save(&turned(name, parity), path.as_str().ok_or("a save is a path")?)?;
        }
    }
    println!("{:<28} {:>9} {:>9}  frames", "pass, GPU ms", "least", "median");
    let mut total = [0.0; 2];
    for (pass, mut t) in passes.iter().zip(times) {
        if t.is_empty() {
            continue;
        }
        t.sort_by(f64::total_cmp);
        let (least, median) = (t[0], t[t.len() / 2]);
        if !pass["once"].as_bool().unwrap_or(false) && !pass["scene"].as_bool().unwrap_or(false) {
            total = [total[0] + least, total[1] + median];
        }
        println!("{:<28} {least:>9.3} {median:>9.3}  {}", pass["label"].as_str().unwrap_or_default(), t.len());
    }
    println!("{:<28} {:>9.3} {:>9.3}", "every frame", total[0], total[1]);
    Ok(())
}

fn main() -> std::process::ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: air-view run.json");
        return std::process::ExitCode::FAILURE;
    };
    match run(&path) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("air-view: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
