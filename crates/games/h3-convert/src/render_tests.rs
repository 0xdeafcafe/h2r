//! The disc tier's picture of Guardian through the native renderer's Halo
//! 3 family (docs/games/h3/materials.md, "Evidence"): the converted
//! structure, its stored materials, its texture pack and its lightmap
//! bundle, drawn offline by `h3_render::world::H3World` with the
//! game's view epilogue. Writes PNGs under `$H3_RENDER_OUT` (default
//! `$TMPDIR/h3-guardian-render`), and prints what decides the level's
//! brightness and the coverage by triangle area.

use std::collections::{BTreeMap, HashMap};
use std::io::BufReader;

use level_packs::texture_pack::{Curve, Pack};
use map::TagId;
use native_render::gpu::Image;
use h3_render::world::{Camera, EXPOSURE, H3Look, H3World, mean_texel};
use native_render::family::ShaderFamily;
use native_render::world::{Batch, World, WorldVertex};
use h3_tags::shader::Halo3Shader;

use crate::shader::{self, Chart};
use crate::structure;
use crate::tests::iso_path;

fn unpack(w: u32) -> [f32; 3] {
    let s = |v: u32, bits: u32, scale: f32| ((((v << (32 - bits)) as i32) >> (32 - bits)) as f32 / scale).max(-1.0);
    [s(w & 0x7ff, 11, 1023.0), s((w >> 11) & 0x7ff, 11, 1023.0), s(w >> 22, 10, 511.0)]
}

/// A pack texture as the game builds its image (`native_world_glue`'s
/// `halo3_map`): RGBA levels, no BC blocks.
fn image(pack: &Pack, key: u64) -> Option<(Image, Curve)> {
    let t = pack.get(key)?;
    let mut levels = t.rgba_levels();
    let rgba = levels.remove(0);
    Some((Image::from_rgba(t.width, t.height, rgba, levels), t.curve))
}

/// The mean of a pack texture's level 0, as stored (0..1), and after its
/// curve.
fn mean(pack: &Pack, key: u64) -> Option<([f32; 3], [f32; 3])> {
    let t = pack.get(key)?;
    let rgba = &t.rgba_levels()[0];
    let n = (rgba.len() / 4) as f64;
    let mut stored = [0f64; 3];
    let mut linear = [0f64; 3];
    for px in rgba.chunks_exact(4) {
        for c in 0..3 {
            let v = f32::from(px[c]) / 255.0;
            stored[c] += f64::from(v);
            linear[c] += f64::from(h3_render::reference::degamma([v; 3], t.curve)[0]);
        }
    }
    Some((stored.map(|v| (v / n) as f32), linear.map(|v| (v / n) as f32)))
}

fn area(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f64 {
    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let x = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    0.5 * f64::from((x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt())
}

/// What one picture draws with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Look {
    /// White maps in white light: the geometry alone.
    Untextured,
    /// The albedo arm alone: exposure pi in white light (E = 1), so the
    /// pixel is `sqrt(albedo)`.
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
    // Everything printed also goes to `diagnostics.txt` beside the
    // pictures: the test runner hides a passing test's output.
    let out = std::env::var_os("H3_RENDER_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("h3-guardian-render"));
    std::fs::create_dir_all(&out).unwrap();
    let diagnostics = out.join("diagnostics.txt");
    let diag = std::cell::RefCell::new(String::new());
    macro_rules! say {
        ($($t:tt)*) => {{
            let line = format!($($t)*);
            eprintln!("{line}");
            let mut d = diag.borrow_mut();
            d.push_str(&line);
            d.push('\n');
            std::fs::write(&diagnostics, d.as_bytes()).unwrap();
        }};
    }
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(BufReader::new), "guardian").unwrap();
    let c = structure::convert(&mut set, 0, "halo3\\").unwrap();
    let lighting = crate::lighting::convert(&mut set, 0, "guardian").unwrap();
    // The pack the import writes, built the same way.
    let packed = crate::textures::pack(&mut set, 0, c.checksum, &[]).unwrap();
    let pack = &packed.pack;
    say!("texture pack: {} maps, {:.1} MiB", packed.maps.len(), pack.bytes() as f64 / f64::from(1 << 20));
    let mut by_format = BTreeMap::<String, (usize, usize)>::new();
    for (_, f, bytes) in &packed.maps {
        let e = by_format.entry(format!("{f:?}")).or_default();
        e.0 += 1;
        e.1 += bytes;
    }
    for (f, (n, bytes)) in by_format {
        say!("  {f}: {n} maps, {:.1} MiB", bytes as f64 / f64::from(1 << 20));
    }
    for why in &packed.losses {
        say!("  left out: {why}");
    }
    assert!(!pack.textures.is_empty(), "the pack holds the native materials' maps");

    // The level's materials: each slot's stored shader; a placeholder slot
    // is magenta. Print what decides each native one's brightness.
    let mut looks = HashMap::new();
    let mut picks_of: Vec<String> = Vec::new();
    let (mut native, mut placeholder) = (Vec::new(), Vec::new());
    let mut printed = std::collections::HashSet::new();
    for (i, m) in c.materials.iter().enumerate() {
        let rm = shader::find(&set.main, &m.path).and_then(|id| shader::read(&mut set.main, id).ok());
        picks_of.push(match &rm {
            Some(rm) => format!(
                "{:?} {}",
                rm.group,
                rm.picks.iter().filter(|(c, _)| c != "misc").map(|(c, o)| format!("{c}={o}")).collect::<Vec<_>>().join(" ")
            ),
            None => format!("{:?} (not rmsh or rmtr)", m.group),
        });
        let shader = match (&m.native, &rm) {
            (Ok(family), Some(rm)) => {
                let s = shader::stored(*family, &rm.picks, &rm.params, m.chart);
                native.push(format!("{} {:?}", m.path, m.chart));
                if printed.insert(m.path.clone()) {
                    let by_key: HashMap<u64, &String> = s.shader.map_keys().zip(&s.bitmaps).collect();
                    let describe = |k: Option<u64>| match k {
                        None => "-".to_owned(),
                        Some(k) => {
                            let p = by_key.get(&k).map_or("?", |p| p.as_str());
                            match mean(pack, k) {
                                Some((st, lin)) => format!("{p} {:?} mean stored {st:.3?} linear {lin:.3?}", pack.get(k).map(|t| t.curve)),
                                None => format!("{p}: not in the pack"),
                            }
                        }
                    };
                    say!("material {} ({}): albedo_color {:?}", m.path, s.shader.family.name(), s.shader.albedo_color);
                    if s.shader.blend.is_some() {
                        say!("    blend {} transform {:?}", describe(s.shader.blend), s.shader.blend_transform);
                    }
                    for (l, layer) in s.shader.layers.iter().enumerate() {
                        say!("    layer {l}: diffuse_coefficient {} bump {} transforms {:?}", layer.diffuse_coefficient, layer.bump, layer.transforms);
                        for (name, k) in ["base", "detail", "bump"].iter().zip(layer.maps) {
                            say!("      {name} {}", describe(k));
                        }
                    }
                }
                s.shader
            }
            (Err(why), _) => {
                placeholder.push(format!("{}: {why}", m.path));
                Halo3Shader { albedo_color: [1.0, 0.0, 1.0, 1.0], ..Default::default() }
            }
            // A decal system's material names its `decs` (decals.rs): the
            // render method is inline there, no tag of its own to read here.
            (Ok(_), None) if m.group == h3_map::FourCc::new(crate::decals::GROUP).unwrap() => Halo3Shader::default(),
            (Ok(_), None) => panic!("{}: a native material whose render method does not read", m.path),
        };
        looks.insert(i as u16, H3Look { tag: TagId(i as u32), shader });
    }
    native.sort();
    native.dedup();
    placeholder.sort();
    placeholder.dedup();
    say!("{} material slots drawn by the standard family:\n  {}", native.len(), native.join("\n  "));
    say!("{} placeholders (magenta):\n  {}", placeholder.len(), placeholder.join("\n  "));
    let charts = c.materials.iter().filter(|m| m.native.is_ok()).fold([0usize; 3], |[p, v, n], m| match m.chart {
        Chart::Page(_) => [p + 1, v, n],
        Chart::Vertex => [p, v + 1, n],
        Chart::None => [p, v, n + 1],
    });
    say!(
        "native slots by chart: {} on a page, {} lit per vertex, {} with none (the mean light)",
        charts[0],
        charts[1],
        charts[2]
    );
    let levels: Vec<_> = lighting.bundle.sh_pages.iter().filter_map(|p| p.mips.first()).collect();
    let m = mean_texel(&levels);
    say!("bundle mean lit texel: L00 {:?}, irradiance up {:?}", &m[0][..3], level_packs::lightmap_bundle::Sample::Halo3 {
        sh: m.map(|v| [v[0], v[1], v[2]]),
        dominant: [m[0][3], m[1][3], m[2][3]],
    }
    .irradiance([0.0, 0.0, 1.0], &[]));
    let exposure_lit = h3_render::world::exposure(Some(&lighting.bundle));
    say!(
        "exposure (lit): {exposure_lit}, the camera's {:?} (h3::world::exposure, the luminance feedback's start)",
        lighting.bundle.manifest.exposure,
    );
    assert!(!native.is_empty(), "a level material the standard family draws");

    // The geometry, one batch per material slot; the area of each.
    let mut vertices = Vec::new();
    let mut by_material: HashMap<u16, Vec<u32>> = HashMap::new();
    let mut native_tris = vec![0usize; c.sections.len()];
    let mut slot_area = vec![0f64; c.materials.len()];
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
            let idx = &s.indices[range];
            by_material.entry(p.material).or_default().extend(idx.iter().map(|&i| base + u32::from(i)));
            for t in idx.chunks_exact(3) {
                let at = |i: u16| s.vertices[usize::from(i)].position;
                slot_area[usize::from(p.material)] += area(at(t[0]), at(t[1]), at(t[2]));
            }
            if c.materials[usize::from(p.material)].native.is_ok() {
                native_tris[k] += usize::from(p.count) / 3;
            }
        }
    }
    // Coverage by area, per option set (the next sets to port lead).
    let total: f64 = slot_area.iter().sum();
    let mut by_set = BTreeMap::<String, (f64, bool, usize)>::new();
    for (i, m) in c.materials.iter().enumerate() {
        let e = by_set.entry(picks_of[i].clone()).or_default();
        e.0 += slot_area[i];
        e.1 |= m.native.is_ok();
        e.2 += 1;
    }
    let covered: f64 = c.materials.iter().zip(&slot_area).filter(|(m, _)| m.native.is_ok()).map(|(_, a)| a).sum();
    say!("coverage by triangle area: {:.1}% of {total:.0} square units drawn by the standard family", 100.0 * covered / total.max(1e-9));
    let mut sets: Vec<_> = by_set.into_iter().collect();
    sets.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    for (picks, (a, drawn, slots)) in &sets {
        say!("  {:5.1}% {} ({slots} slots) {picks}", 100.0 * a / total.max(1e-9), if *drawn { "drawn" } else { "PLACEHOLDER" });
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
    say!("camera in cluster {cluster} (bounds {b:?}) at {centre:?}");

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
        let mut maps = |k: u64| image(pack, k);
        let bundle = (look == Look::Lit).then_some(&lighting.bundle);
        let camera = match look {
            Look::Albedo => Camera::at(std::f32::consts::PI),
            Look::Untextured => Camera::at(EXPOSURE),
            Look::Lit => Camera::of(bundle),
        };
        let mut world_h3 = H3World::new(&ctx.device, &ctx.queue, &world, looks, &mut maps, bundle, None, camera, h3_render::world::LevelFog::Halo2).unwrap();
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
            for (fb, offset, bytes) in world_h3.frame_write(&view) {
                ctx.queue.write_buffer(&fb, offset, &bytes);
            }
            let pixels = render(&ctx, &world_h3, &order, &vbuf, &ibufs, (w, h), color_format, depth_format);
            let lum: f64 = pixels.chunks_exact(4).map(|p| f64::from(p[0]) * 0.2126 + f64::from(p[1]) * 0.7152 + f64::from(p[2]) * 0.0722).sum::<f64>()
                / f64::from(w * h);
            let file = out.join(format!("guardian-{dir}-{look:?}.png").to_ascii_lowercase());
            write_png(&file, w, h, &pixels);
            say!("{} (mean luminance {lum:.1} of 255)", file.display());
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
