//! GO1's render acceptance (docs/apps/studio/view-gameplay-objects.md,
//! "Slices"): the batch counts, both depth paths and x-ray. Skipped
//! without a wgpu adapter.
use crate::BlockKind;
use crate::gameplay_view::{self as gv, Batches, Wire};
use crate::geometry::{self, Bounds, Camera, Marker, Tri, Vec3};
use crate::layers::Layers;
use crate::render::{Vertex, Viewport};

const SIZE: [u32; 2] = [64, 64];

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    // The process's one headless instance (`gfx::GfxContext::headless`).
    match gfx::GfxContext::headless() {
        Ok(ctx) => Some((ctx.device, ctx.queue)),
        Err(e) => {
            eprintln!("no wgpu device ({e}); skipping");
            None
        }
    }
}

/// Every pixel of the 64 by 64 target, row by row.
fn pixels(device: &wgpu::Device, queue: &wgpu::Queue, vp: &Viewport) -> Vec<[u8; 4]> {
    let tex = vp.color_texture().unwrap();
    let row = 256u32;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * SIZE[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(SIZE[1]),
            },
        },
        wgpu::Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    (0..SIZE[1] as usize)
        .flat_map(|y| (0..SIZE[0] as usize).map(move |x| (y, x)))
        .map(|(y, x)| {
            let at = y * row as usize + x * 4;
            [data[at], data[at + 1], data[at + 2], data[at + 3]]
        })
        .collect()
}

/// Whether rows `rows` of `a` and `b` are the same.
fn same_rows(a: &[[u8; 4]], b: &[[u8; 4]], rows: std::ops::Range<usize>) -> bool {
    let w = SIZE[0] as usize;
    a[rows.start * w..rows.end * w] == b[rows.start * w..rows.end * w]
}

fn camera() -> Camera {
    Camera {
        target: [0.0; 3],
        distance: 10.0,
        ..Camera::default()
    }
}

/// The point seen at `uv` (0 to 1, down the picture) at view depth `depth`.
fn at(cam: &Camera, uv: [f32; 2], depth: f32) -> Vec3 {
    let ray = cam.ray(uv[0], uv[1], 1.0);
    let t = depth / geometry::dot(ray.dir, cam.forward());
    geometry::add(ray.origin, geometry::scale(ray.dir, t))
}

/// A wall square to the view through the camera's target (depth 10),
/// filling the picture.
fn wall(cam: &Camera) -> Vec<Tri> {
    let [f, r, u] = cam.basis();
    let p = |x: f32, y: f32| geometry::add(cam.target, geometry::add(geometry::scale(r, x), geometry::scale(u, y)));
    let n = geometry::scale(f, -1.0);
    let (a, b, c, d) = (p(-30.0, -30.0), p(30.0, -30.0), p(30.0, 30.0), p(-30.0, 30.0));
    vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]
}

fn vertex(position: Vec3, color: [f32; 3], alpha: f32) -> Vertex {
    Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
        color,
        alpha,
        center: position,
    }
}

/// In front of the wall, in the top third of the picture: a fill, a glyph
/// and a wire.
fn in_front(cam: &Camera) -> Batches {
    let fill = [[0.4, 0.05], [0.6, 0.05], [0.5, 0.2]].map(|uv| vertex(at(cam, uv, 7.0), [1.0, 0.0, 0.0], 0.6));
    let glyph = [[0.15, 0.1], [0.3, 0.1], [0.22, 0.25]].map(|uv| vertex(at(cam, uv, 7.0), [0.0, 1.0, 0.0], 1.0));
    Batches {
        fills: fill.to_vec(),
        wires: vec![Wire::new(at(cam, [0.1, 0.3], 7.0), at(cam, [0.9, 0.3], 7.0), [0.0, 0.0, 1.0], 1.0, 3.0)],
        glyphs: glyph.to_vec(),
        hill: Vec::new(),
    }
}

/// A model box behind the wall, round the lower quarter's centre.
fn behind(cam: &Camera, state: gv::State) -> Batches {
    let m = Marker {
        block: BlockKind::Scenery,
        index: 0,
        position: at(cam, [0.5, 0.75], 13.0),
        axes: geometry::rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    };
    let local = Bounds {
        min: [-1.0; 3],
        max: [1.0; 3],
    };
    let index = gv::index(Vec::new(), &[(m, local)], &Layers::default());
    gv::pack(&index, &Default::default(), None, |_| state)
}

/// The same camera with the annotations off and on: on keeps the scene's
/// pixels outside the annotations, the box behind the wall shows only
/// with x-ray, and each nonempty class takes one draw (two with x-ray).
#[test]
fn annotations_keep_the_scene_and_show_hidden_strokes_only_with_xray() {
    let Some((device, queue)) = device() else { return };
    let cam = camera();
    let mut vp = Viewport::new(&device);
    vp.set_world(&device, &wall(&cam));
    vp.render(&device, &queue, &cam, SIZE);
    let off = pixels(&device, &queue, &vp);
    assert_eq!(vp.gameplay_stats().draws, 0);

    let mut all = in_front(&cam);
    all.extend(behind(&cam, gv::State::Hover));
    assert_eq!(all.classes(), 3);
    vp.set_gameplay(&device, &queue, &all);
    vp.render(&device, &queue, &cam, SIZE);
    let on = pixels(&device, &queue, &vp);
    let stats = vp.gameplay_stats();
    assert_eq!((stats.classes, stats.draws), (3, 3), "{stats:?}");
    assert!(!same_rows(&on, &off, 0..23), "the annotations in front draw");
    assert!(same_rows(&on, &off, 23..64), "the scene elsewhere is untouched, the box hidden");

    let mut xray = Layers::default();
    xray.xray = true;
    vp.set_layers(&xray);
    vp.render(&device, &queue, &cam, SIZE);
    let seen = pixels(&device, &queue, &vp);
    assert_eq!(vp.gameplay_stats().draws, 6);
    assert!(!same_rows(&seen, &off, 38..60), "x-ray shows the box behind the wall");
    assert!(same_rows(&seen, &off, 23..36), "between them the scene is untouched");
    vp.set_layers(&Layers::default());

    // A resting box needs only wires. A resting pennant alongside it adds
    // the glyph class, while a focused marker can use all three classes.
    let front = in_front(&cam);
    let allocations = vp.gameplay_stats().allocations;
    let box_only = behind(&cam, gv::State::Rest);
    assert_eq!(box_only.wires.len(), 12);
    let mut box_and_glyph = box_only.clone();
    box_and_glyph.glyphs = front.glyphs.clone();
    for (batches, draws) in [(box_only, 1), (box_and_glyph, 2), (front, 3), (Batches::default(), 0)] {
        vp.set_gameplay(&device, &queue, &batches);
        vp.render(&device, &queue, &cam, SIZE);
        let stats = vp.gameplay_stats();
        assert_eq!(stats.draws, draws, "{batches:?}");
        assert_eq!(stats.fill_vertices as usize, batches.fills.len());
        assert_eq!(stats.wires as usize, batches.wires.len());
        assert_eq!(stats.glyph_vertices as usize, batches.glyphs.len());
    }
    assert_eq!(pixels(&device, &queue, &vp), off, "no annotations, the scene alone");
    let stats = vp.gameplay_stats();
    assert_eq!(stats.allocations, allocations, "smaller uploads reuse the buffers");
    assert!(stats.uploads >= 3 && stats.uploaded_bytes > 0, "{stats:?}");
}

/// The wire shader, its zone numbers filled from `game_markers::look`,
/// is valid WGSL.
#[test]
fn the_wire_shader_with_zone_dashes_validates() {
    let text = super::wire_shader();
    assert!(!text.contains("ZONE_HIDDEN") && !text.contains("DASH_"), "every number filled");
    if let Err(e) = shaders::validate(&text) {
        panic!("{}", e.0);
    }
}

/// A zone's edge behind the wall shows without x-ray, dashed, in one more
/// draw; a plain wire there stays hidden.
#[test]
fn a_zone_edge_behind_the_scene_draws_dashed_without_xray() {
    let Some((device, queue)) = device() else { return };
    let cam = camera();
    let mut vp = Viewport::new(&device);
    vp.set_world(&device, &wall(&cam));
    vp.render(&device, &queue, &cam, SIZE);
    let off = pixels(&device, &queue, &vp);
    let one = |w: Wire| Batches {
        wires: vec![w],
        ..Batches::default()
    };
    let plain = Wire::new(at(&cam, [0.1, 0.75], 13.0), at(&cam, [0.9, 0.75], 13.0), [1.0, 1.0, 0.0], 1.0, 3.0);
    vp.set_gameplay(&device, &queue, &one(plain));
    vp.render(&device, &queue, &cam, SIZE);
    assert_eq!(pixels(&device, &queue, &vp), off, "a plain wire behind the wall stays hidden");
    assert_eq!(vp.gameplay_stats().draws, 1);

    let zone = one(plain.seen_through());
    assert_eq!((zone.draws(false), zone.draws(true)), (2, 2));
    vp.set_gameplay(&device, &queue, &zone);
    vp.render(&device, &queue, &cam, SIZE);
    let seen = pixels(&device, &queue, &vp);
    assert_eq!(vp.gameplay_stats().draws, 2);
    let w = SIZE[0] as usize;
    let lit = (8..56)
        .filter(|&x| (44..52).any(|y| seen[y * w + x] != off[y * w + x]))
        .count();
    assert!(lit > 8 && lit < 48, "dashes, not a solid line: {lit} of 48 columns");
    assert!(same_rows(&seen, &off, 0..40), "the scene above is untouched");
}

/// The native depth path: a fill over the native floor draws over it, one
/// under it only with x-ray.
#[test]
fn annotations_test_depth_against_the_native_floor() {
    let Some((device, queue)) = device() else { return };
    let bytes = crate::fixture::fixture_with_textured_bsp();
    let mut files = assets::ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let (loads, errors) = crate::native_view::read_all(&mut map, &mut files);
    assert!(errors.is_empty(), "{errors:?}");
    let f = crate::fixture::TEX_FLOOR;
    let cam = Camera {
        target: [f / 2.0, f / 2.0, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 6.0,
        ..Camera::default()
    };
    let sheet = |z: f32| {
        let p = |x: f32, y: f32| vertex([x, y, z], [1.0, 0.0, 1.0], 0.8);
        let (a, b, c, d) = (p(-f, -f), p(2.0 * f, -f), p(2.0 * f, 2.0 * f), p(-f, 2.0 * f));
        Batches {
            fills: vec![a, b, c, a, c, d],
            ..Batches::default()
        }
    };
    let mut vp = Viewport::new(&device);
    vp.set_native(&device, &queue, &loads);
    let centre = |vp: &mut Viewport| {
        vp.render(&device, &queue, &cam, SIZE);
        pixels(&device, &queue, vp)[32 * 64 + 32]
    };
    let floor = centre(&mut vp);
    vp.set_gameplay(&device, &queue, &sheet(0.5));
    assert_ne!(centre(&mut vp), floor, "over the floor: drawn");
    vp.set_gameplay(&device, &queue, &sheet(-2.0));
    assert_eq!(centre(&mut vp), floor, "under the floor: hidden");
    assert_eq!(vp.gameplay_stats().draws, 1);
    let mut xray = Layers::default();
    xray.xray = true;
    vp.set_layers(&xray);
    assert_ne!(centre(&mut vp), floor, "under the floor with x-ray: drawn faintly");
    assert_eq!(vp.gameplay_stats().draws, 2);
}


#[test]
fn gameplay_uploads_only_the_changed_words() {
    let Some((device, queue)) = device() else { return };
    let mut vp = Viewport::new(&device);
    let mut batches = in_front(&camera());
    vp.set_gameplay(&device, &queue, &batches);
    let first = vp.gameplay_stats();
    assert_eq!(first.uploads, 3);

    vp.set_gameplay(&device, &queue, &batches);
    assert_eq!(vp.gameplay_stats(), first);

    batches.wires[0].color[3] = 0.125;
    vp.set_gameplay(&device, &queue, &batches);
    let changed = vp.gameplay_stats();
    assert_eq!(changed.uploads, first.uploads + 1);
    assert_eq!(changed.uploaded_bytes, first.uploaded_bytes + 4);
    assert_eq!(changed.allocations, first.allocations);

    vp.set_gameplay(&device, &queue, &Batches::default());
    vp.set_gameplay(&device, &queue, &batches);
    assert_eq!(vp.gameplay_stats(), changed);
}
