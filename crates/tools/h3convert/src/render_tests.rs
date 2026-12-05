//! The disc tier's picture of Guardian through the native renderer's Halo
//! 3 family (docs/tools/h3/materials.md, "Evidence"): the converted
//! structure, its stored materials and its lightmap bundle, drawn offline
//! by `native_render::h3::world::H3World` with the game's view epilogue.
//! Writes PNGs under `$H3_RENDER_OUT` (default `$TMPDIR/h3-guardian-render`).

use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};

use h3map::FourCc;
use h3map::bitmap::{Bitmap, Pages, read_levels};
use h3map::resource::MapSet;
use map::TagId;
use native_render::gpu::Image;
use native_render::h3::world::{EXPOSURE, H3Look, H3World};
use native_render::look::Stage;
use native_render::world::{Batch, World, WorldVertex};
use tags::h3_shader::Halo3Shader;

use crate::shader::{self, Chart};
use crate::structure;
use crate::tests::iso_path;

fn unpack(w: u32) -> [f32; 3] {
    let s = |v: u32, bits: u32, scale: f32| ((((v << (32 - bits)) as i32) >> (32 - bits)) as f32 / scale).max(-1.0);
    [s(w & 0x7ff, 11, 1023.0), s((w >> 11) & 0x7ff, 11, 1023.0), s(w >> 22, 10, 511.0)]
}

/// Image 0 of the Halo 3 bitmap at `path`, as RGBA8.
fn bitmap<R: Read + Seek>(set: &mut MapSet<R>, pages: &mut Pages, path: &str) -> Option<Image> {
    let id = set.main.find_tag(path, FourCc::new("bitm").unwrap())?;
    let tag = set.main.read_typed(id).ok()?;
    let bm = Bitmap::read(&tag).ok()?;
    let (zone, play) = (set.main.zone().ok()?, set.main.play().ok()?);
    let levels = read_levels(set, &play, &zone, pages, &bm, id, 0).ok()?;
    let l = levels.first()?;
    Some(Image::from_rgba(l.width, l.height, l.to_rgba8().ok()?, Vec::new()))
}

/// What one picture draws with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Look {
    /// White maps in white light: the geometry alone.
    Untextured,
    /// The maps in white light: the albedo arm alone.
    Albedo,
    /// The family whole: the maps lit by the bundle.
    Lit,
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and needs a GPU"]
fn disc_guardian_renders_through_the_standard_family() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no wgpu adapter");
        return;
    };
    let mut set = h3map::disc::open_set(|| std::fs::File::open(&path).map(BufReader::new), "guardian").unwrap();
    let c = structure::convert(&mut set, 0, "halo3\\").unwrap();
    let lighting = crate::lighting::convert(&mut set, 0, "guardian").unwrap();

    // The level's materials: each slot's stored shader, its maps decoded
    // and named by stand-in datums; a placeholder slot is magenta.
    let mut images: HashMap<TagId, Image> = HashMap::new();
    let mut by_path: HashMap<String, TagId> = HashMap::new();
    let mut pages = Pages::default();
    let mut looks = HashMap::new();
    let (mut native, mut placeholder) = (Vec::new(), Vec::new());
    for (i, m) in c.materials.iter().enumerate() {
        let shader = match &m.native {
            Ok(family) => {
                let id = set.main.find_tag(&m.path, FourCc::new(shader::RMSH).unwrap()).unwrap();
                let rm = shader::read(&mut set.main, id).unwrap();
                let s = shader::stored(*family, &rm.picks, &rm.params, m.chart);
                let mut h3 = s.shader;
                for (slot, p) in h3.maps.iter_mut().zip(&s.bitmaps) {
                    *slot = p.as_ref().and_then(|p| {
                        if let Some(&id) = by_path.get(p) {
                            return Some(id);
                        }
                        let image = bitmap(&mut set, &mut pages, p)?;
                        let id = TagId(0xe000_0000 + by_path.len() as u32);
                        by_path.insert(p.clone(), id);
                        images.insert(id, image);
                        Some(id)
                    });
                }
                native.push(format!("{} {:?}", m.path, m.chart));
                h3
            }
            Err(why) => {
                placeholder.push(format!("{}: {why}", m.path));
                Halo3Shader { albedo_color: [1.0, 0.0, 1.0, 1.0], ..Default::default() }
            }
        };
        looks.insert(i as u16, H3Look { tag: TagId(i as u32), shader });
    }
    native.sort();
    native.dedup();
    placeholder.sort();
    placeholder.dedup();
    eprintln!("{} material slots drawn by the standard family:\n  {}", native.len(), native.join("\n  "));
    eprintln!("{} placeholders (magenta):\n  {}", placeholder.len(), placeholder.join("\n  "));
    let charts = c.materials.iter().filter(|m| m.native.is_ok()).fold([0usize; 2], |[p, v], m| match m.chart {
        Chart::Page(_) => [p + 1, v],
        Chart::None => [p, v + 1],
    });
    eprintln!("native slots by chart: {} on a page, {} with none (the mean light)", charts[0], charts[1]);
    assert!(!native.is_empty(), "a level material the standard family draws");

    // The geometry, one batch per material slot.
    let mut vertices = Vec::new();
    let mut by_material: HashMap<u16, Vec<u32>> = HashMap::new();
    let mut native_tris = vec![0usize; c.sections.len()];
    for (k, s) in c.sections.iter().enumerate() {
        let base = vertices.len() as u32;
        vertices.extend(s.vertices.iter().map(|v| WorldVertex {
            position: v.position,
            uv: v.texcoord,
            lightmap_uv: v.lightmap,
            normal: unpack(v.frame[0]),
            binormal: unpack(v.frame[1]),
            tangent: unpack(v.frame[2]),
            ..Default::default()
        }));
        for p in &s.parts {
            let range = usize::from(p.first)..usize::from(p.first) + usize::from(p.count);
            by_material.entry(p.material).or_default().extend(s.indices[range].iter().map(|&i| base + u32::from(i)));
            if c.materials[usize::from(p.material)].native.is_ok() {
                native_tris[k] += usize::from(p.count) / 3;
            }
        }
    }
    let mut order: Vec<u16> = by_material.keys().copied().collect();
    order.sort_unstable();
    let world = World {
        batches: order.iter().map(|&m| Batch { material: m, lightmap: None, first_draw: 0, draw_count: 1 }).collect(),
        ..Default::default()
    };

    // The camera: eye height in the cluster with the most native
    // triangles, looking along each horizontal axis.
    let (cluster, _) = native_tris.iter().enumerate().max_by_key(|(_, n)| **n).unwrap();
    let b = c.sections[cluster].bounds();
    let centre = [(b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0, (b[4] + (b[5] - b[4]).min(0.7)).min((b[4] + b[5]) / 2.0)];
    eprintln!("camera in cluster {cluster} (bounds {b:?}) at {centre:?}");

    let out = std::env::var_os("H3_RENDER_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("h3-guardian-render"));
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (960u32, 540u32);
    let (color_format, depth_format) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
    let vbuf = buffer(&ctx, bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX);
    let ibufs: Vec<(wgpu::Buffer, u32)> = order
        .iter()
        .map(|m| (buffer(&ctx, bytemuck::cast_slice(&by_material[m]), wgpu::BufferUsages::INDEX), by_material[m].len() as u32))
        .collect();
    for look in [Look::Untextured, Look::Albedo, Look::Lit] {
        let looks: HashMap<u16, H3Look> = looks
            .iter()
            .map(|(&m, l)| {
                let mut l = l.clone();
                if look == Look::Untextured && l.shader.albedo_color != [1.0, 0.0, 1.0, 1.0] {
                    l.shader = Halo3Shader::default();
                }
                (m, l)
            })
            .collect();
        let mut stage = |s: Stage| match s {
            Stage::Bitmap { bitmap, .. } => images.get(&bitmap).cloned(),
            _ => None,
        };
        let bundle = (look == Look::Lit).then_some(&lighting.bundle);
        let mut world_h3 = H3World::new(&ctx.device, &ctx.queue, &world, looks, &mut stage, bundle, EXPOSURE).unwrap();
        assert!(world_h3.pipelines(&ctx.device, color_format, depth_format, &wgpu::StencilState::default()));
        for (dir, forward) in [("x+", [1.0, 0.0, 0.0]), ("x-", [-1.0, 0.0, 0.0]), ("y+", [0.0, 1.0, 0.0]), ("y-", [0.0, -1.0, 0.0])] {
            let camera = frame_types::camera::RenderCamera {
                position: centre,
                forward,
                up: [0.0, 0.0, 1.0],
                fov: 70f32.to_radians(),
                projection_xy: None,
                viewport: [0, 0, h as i16, w as i16],
                near: 0.02,
                far: 300.0,
            };
            let view = native_render::program::ViewInputs::from_camera(&camera, (w, h));
            let (fb, offset, bytes) = world_h3.frame_write(&view);
            ctx.queue.write_buffer(&fb, offset, &bytes);
            let pixels = render(&ctx, &world_h3, &order, &vbuf, &ibufs, (w, h), color_format, depth_format);
            let lum: f64 = pixels.chunks_exact(4).map(|p| f64::from(p[0]) * 0.2126 + f64::from(p[1]) * 0.7152 + f64::from(p[2]) * 0.0722).sum::<f64>()
                / f64::from(w * h);
            let file = out.join(format!("guardian-{dir}-{look:?}.png").to_ascii_lowercase());
            write_png(&file, w, h, &pixels);
            eprintln!("{} (mean luminance {lum:.1} of 255)", file.display());
        }
    }
}

fn buffer(ctx: &gfx::GfxContext, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let b = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (bytes.len() as u64).max(4).next_multiple_of(4),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    ctx.queue.write_buffer(&b, 0, bytes);
    b
}

#[allow(clippy::too_many_arguments)]
fn render(
    ctx: &gfx::GfxContext,
    h3: &H3World,
    order: &[u16],
    vbuf: &wgpu::Buffer,
    ibufs: &[(wgpu::Buffer, u32)],
    (w, h): (u32, u32),
    color_format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
) -> Vec<u8> {
    let target = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let color = target(color_format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let depth = target(depth_format, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &cv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.05, g: 0.05, b: 0.08, a: 1.0 }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &dv,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_vertex_buffer(0, vbuf.slice(..));
        for (i, (&m, (ib, n))) in order.iter().zip(ibufs).enumerate() {
            let Some((pipeline, frame, group)) = h3.batch(i, m, color_format, depth_format, &wgpu::StencilState::default()) else {
                continue;
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, frame, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*n, 0, 0..1);
        }
    }
    ctx.queue.submit([encoder.finish()]);
    gfx::readback::read_texture(ctx, &color, wgpu::TextureAspect::All, 4, (w, h))
}

fn write_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) {
    let f = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(rgba).unwrap();
}
