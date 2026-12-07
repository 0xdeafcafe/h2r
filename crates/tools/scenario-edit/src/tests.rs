//! Tests on an invented cache: every byte below is made up here. No layout
//! value, name or data comes from a game file.
use crate::Error;
use crate::edit::{Command, History, Op};
use crate::geometry::{self, Camera, Ray};
use crate::layout::{self, BlockKind};
use crate::save::{self, MapSource};
use crate::scenario::{Scenario, TagRef, Value};
use map::{FourCC, Map};
use std::io::Cursor;

use crate::fixture::*;

fn open(bytes: Vec<u8>) -> Map<Cursor<Vec<u8>>> {
    Map::from_reader(Cursor::new(bytes)).unwrap()
}
fn read(bytes: Vec<u8>) -> Scenario {
    Scenario::read(&mut open(bytes)).unwrap()
}
fn write(src: &[u8], s: &Scenario) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    save::write_patched(&mut open(src.to_vec()), s, &mut out).unwrap();
    out.into_inner()
}
/// Byte ranges where two equal-length buffers differ.
fn diff(a: &[u8], b: &[u8]) -> Vec<(usize, usize)> {
    assert_eq!(a.len(), b.len());
    let mut out = Vec::new();
    let mut k = 0;
    while k < a.len() {
        if a[k] == b[k] {
            k += 1;
            continue;
        }
        let s = k;
        while k < a.len() && a[k] != b[k] {
            k += 1;
        }
        out.push((s, k));
    }
    out
}
fn covers(d: &[(usize, usize)], lo: usize, hi: usize) -> bool {
    d.iter()
        .all(|&(s, e)| (s >= lo && e <= hi) || (s >= 0x2d0 && e <= 0x2d4))
}

#[test]
fn reads_typed_fields_and_palette() {
    let s = read(fixture());
    assert_eq!(s.tag, id(1));
    assert_eq!(s.block(BlockKind::Weapons).len(), 2);
    assert_eq!(s.block(BlockKind::Vehicles).len(), 0);
    assert_eq!(
        s.block(BlockKind::Weapons).palette,
        vec![TagRef {
            group: FourCC(*b"weap"),
            id: id(2)
        }]
    );
    assert_eq!(
        s.get(BlockKind::Weapons, 1, "position").unwrap(),
        Value::Vec3([10.0, 11.0, 12.0])
    );
    assert_eq!(
        s.get(BlockKind::Weapons, 0, "palette index").unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        s.get(BlockKind::StartingLocations, 1, "facing").unwrap(),
        Value::Float(0.5)
    );
    assert_eq!(
        s.get(BlockKind::StartingLocations, 1, "team").unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        s.get(BlockKind::NetgameFlags, 0, "type").unwrap(),
        Value::Int(2)
    );
    assert_eq!(
        s.get(BlockKind::NetgameFlags, 0, "team").unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        s.get(BlockKind::NetgameEquipment, 0, "respawn time")
            .unwrap(),
        Value::Int(30)
    );
    assert_eq!(
        s.get(BlockKind::NetgameEquipment, 0, "item").unwrap(),
        Value::Tag(TagRef {
            group: FourCC(*b"itmc"),
            id: id(3)
        })
    );
    assert!(matches!(
        s.get(BlockKind::Weapons, 2, "position"),
        Err(Error::NoEntry(..))
    ));
    assert!(matches!(
        s.get(BlockKind::Weapons, 0, "nope"),
        Err(Error::NoField(_))
    ));
    // Labels come from the map's own tag names.
    assert_eq!(s.label(BlockKind::Weapons, 0), "0: blaster");
    assert_eq!(s.label(BlockKind::NetgameEquipment, 0), "0: kit");
    assert_eq!(s.label(BlockKind::Scenery, 0), "0");
    assert!(!s.is_modified());
}

#[test]
fn every_block_definition_is_consistent() {
    for b in layout::BLOCKS {
        for f in b.fields {
            assert!(f.offset + f.ty.size() <= b.stride, "{} {}", b.label, f.name);
        }
        // Fields never overlap.
        let mut spans: Vec<_> = b
            .fields
            .iter()
            .map(|f| (f.offset, f.offset + f.ty.size()))
            .collect();
        spans.sort();
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "{}", b.label);
    }
    // Object placement strides match the engine type table already in tags.
    for t in tags::object::OBJECT_TYPES.iter() {
        let Some((placement, palette, stride)) = t.placement else {
            continue;
        };
        if let Some(b) = layout::BLOCKS
            .iter()
            .find(|b| b.offset == u32::from(placement))
        {
            assert_eq!(b.stride, u32::from(stride), "{}", b.label);
            assert_eq!(b.palette.as_ref().unwrap().offset, u32::from(palette));
        }
    }
}

#[test]
fn unedited_save_is_byte_identical() {
    let src = fixture();
    let s = read(src.clone());
    assert!(s.changes().is_empty());
    assert_eq!(write(&src, &s), src);
}

#[test]
fn moving_a_weapon_patches_only_its_position_and_the_checksum() {
    let src = fixture();
    let mut s = read(src.clone());
    let old = s
        .set(
            BlockKind::Weapons,
            1,
            "position",
            Value::Vec3([10.0, 11.5, 12.0]),
        )
        .unwrap();
    assert_eq!(old, Value::Vec3([10.0, 11.0, 12.0]));
    // Only the y float changed, so one 4-byte patch (or less) is queued.
    let p = s.changes().patches;
    assert_eq!(p.len(), 1);
    let pos = META + (SCNR + WEAPONS_AT) as u32 + 0x54 + 8;
    assert!(p[0].0 >= pos + 4 && p[0].0 + p[0].1.len() as u32 <= pos + 8);
    let out = write(&src, &s);
    let d = diff(&src, &out);
    let y = sfile(WEAPONS_AT + 0x54 + 0xc);
    assert!(covers(&d, y, y + 4), "{d:x?}");
    // The checksum is repaired, and the output reads back with the edit.
    let mut m = open(out.clone());
    m.validate_checksum().unwrap();
    let again = Scenario::read(&mut m).unwrap();
    assert_eq!(
        again.get(BlockKind::Weapons, 1, "position").unwrap(),
        Value::Vec3([10.0, 11.5, 12.0])
    );
    assert_eq!(
        again.get(BlockKind::Weapons, 0, "position").unwrap(),
        Value::Vec3([0.0, 1.0, 2.0])
    );
    // Unknown bytes of the edited element are untouched.
    let e = sfile(WEAPONS_AT + 0x54);
    assert_eq!(out[e + 0x24..e + 0x54], src[e + 0x24..e + 0x54]);
}

/// Another tag's bytes (the tag editor's edits) save with the scenario's
/// edits and change nothing else but the checksum; the scenario's own
/// payload is refused.
#[test]
fn other_tags_patches_save_with_the_scenario_s() {
    let src = fixture();
    let mut s = read(src.clone());
    // The weapon tag's payload (slot 2, at metadata +0x1100).
    let weap = META + 0x1100;
    s.set_tag_patches(vec![(weap + 4, vec![1, 2, 3])]).unwrap();
    s.set(
        BlockKind::Weapons,
        0,
        "position",
        Value::Vec3([7.0, 1.0, 2.0]),
    )
    .unwrap();
    let out = write(&src, &s);
    let d = diff(&src, &out);
    let at = META_FILE + 0x1100 + 4;
    assert_eq!(out[at..at + 3], [1, 2, 3]);
    let x = sfile(WEAPONS_AT + 8);
    for (lo, hi) in &d {
        let ok = (*lo >= at && *hi <= at + 3)
            || (*lo >= x && *hi <= x + 4)
            || *lo >= 0x2d0 && *hi <= 0x2d4;
        assert!(ok, "{lo:#x}..{hi:#x} changed");
    }
    open(out).validate_checksum().unwrap();
    assert!(matches!(
        s.set_tag_patches(vec![(META + SCNR as u32 + 0x10, vec![0])]),
        Err(Error::Refused(_))
    ));
    // Cleared: nothing is left of them.
    s.set_tag_patches(Vec::new()).unwrap();
    s.set(
        BlockKind::Weapons,
        0,
        "position",
        Value::Vec3([0.0, 1.0, 2.0]),
    )
    .unwrap();
    assert_eq!(write(&src, &s), src);
}

#[test]
fn every_editable_field_writes_only_its_own_bytes() {
    let src = fixture();
    let base = read(src.clone());
    for b in &base.blocks {
        for f in b.def.fields.iter().filter(|f| f.editable) {
            for index in 0..b.len() {
                let mut s = base.clone();
                let new = match s.get(b.def.kind, index, f.name).unwrap() {
                    Value::Int(_) if f.role == crate::Role::PaletteIndex => Value::Int(-1),
                    Value::Int(v) => Value::Int(if v == 1 { 0 } else { 1 }),
                    Value::Float(v) => Value::Float(v + 0.25),
                    Value::Vec3(v) => Value::Vec3(v.map(|x| x + 0.25)),
                    Value::Tag(_) => Value::Tag(TagRef {
                        group: FourCC(*b"weap"),
                        id: id(2),
                    }),
                };
                s.set(b.def.kind, index, f.name, new).unwrap();
                let out = write(&src, &s);
                let at = META_FILE
                    + (b.address - META) as usize
                    + index * b.def.stride as usize
                    + f.offset as usize;
                let d = diff(&src, &out);
                assert!(
                    !d.is_empty() || s.changes().is_empty(),
                    "{} {}",
                    b.def.label,
                    f.name
                );
                assert!(
                    covers(&d, at, at + f.ty.size() as usize),
                    "{} {} {d:x?}",
                    b.def.label,
                    f.name
                );
                assert_eq!(read(out).get(b.def.kind, index, f.name).unwrap(), new);
            }
        }
    }
}

#[test]
fn validation_refuses_bad_values() {
    let mut s = read(fixture());
    use BlockKind::*;
    let bad = [
        (Weapons, "palette index", Value::Int(1)),
        (Weapons, "palette index", Value::Int(-2)),
        (Weapons, "position", Value::Vec3([f32::NAN, 0.0, 0.0])),
        (Weapons, "position", Value::Float(1.0)),
        (Weapons, "scale", Value::Float(-1.0)),
        (Weapons, "name index", Value::Int(0)),
        (NetgameFlags, "team", Value::Int(0x10000)),
        (NetgameEquipment, "type", Value::Int(256)),
        (
            NetgameEquipment,
            "item",
            Value::Tag(TagRef {
                group: FourCC(*b"weap"),
                id: id(9),
            }),
        ),
        (
            NetgameEquipment,
            "item",
            Value::Tag(TagRef {
                group: FourCC(*b"itmc"),
                id: id(2),
            }),
        ),
        (
            NetgameEquipment,
            "item",
            Value::Tag(TagRef {
                group: FourCC(*b"scnr"),
                id: id(1),
            }),
        ),
        (StartingEquipment, "collection 1", Value::Tag(TagRef::NONE)),
    ];
    for (k, f, v) in bad {
        assert!(s.set(k, 0, f, v).is_err(), "{k:?} {f} {v:?}");
    }
    assert!(s.changes().is_empty());
    s.set(Weapons, 0, "palette index", Value::Int(-1)).unwrap();
    s.set(NetgameEquipment, 0, "item", Value::Tag(TagRef::NONE))
        .unwrap();
}

#[test]
fn undo_redo_and_drag_merging() {
    let src = fixture();
    let mut s = read(src.clone());
    let mut h = History::default();
    let pos = |s: &Scenario| s.get(BlockKind::Weapons, 0, "position").unwrap();
    // A drag: many sets with one merge key are one undo step.
    for k in 1..=5 {
        h.apply(
            &mut s,
            Command::set(
                BlockKind::Weapons,
                0,
                "position",
                Value::Vec3([k as f32, 1.0, 2.0]),
            )
            .merging(7),
        )
        .unwrap();
    }
    h.seal();
    h.apply(
        &mut s,
        Command::set(BlockKind::NetgameFlags, 0, "team", Value::Int(0)),
    )
    .unwrap();
    assert_eq!(pos(&s), Value::Vec3([5.0, 1.0, 2.0]));
    h.undo(&mut s).unwrap();
    assert_eq!(
        s.get(BlockKind::NetgameFlags, 0, "team").unwrap(),
        Value::Int(1)
    );
    h.undo(&mut s).unwrap();
    assert_eq!(pos(&s), Value::Vec3([0.0, 1.0, 2.0]));
    assert!(!h.can_undo());
    assert!(s.changes().is_empty());
    assert_eq!(write(&src, &s), src);
    h.redo(&mut s).unwrap();
    assert_eq!(pos(&s), Value::Vec3([5.0, 1.0, 2.0]));
    // A new command clears the redo stack.
    h.apply(
        &mut s,
        Command::set(BlockKind::Weapons, 1, "scale", Value::Float(2.0)),
    )
    .unwrap();
    assert!(!h.can_redo());
    // A failing command leaves the scenario as it was.
    let before = s.clone().changes();
    let cmd = Command {
        label: "two".into(),
        ops: vec![
            Op::Set(crate::SetField {
                block: BlockKind::Weapons,
                index: 0,
                field: "scale",
                value: Value::Float(3.0),
            }),
            Op::Set(crate::SetField {
                block: BlockKind::Weapons,
                index: 0,
                field: "scale",
                value: Value::Float(-3.0),
            }),
        ],
        merge: None,
    };
    assert!(h.apply(&mut s, cmd).is_err());
    assert_eq!(s.changes(), before);
}

#[test]
fn undo_restores_source_values_the_validator_would_refuse() {
    let mut src = fixture();
    // A source palette index past the palette (as a damaged map might have).
    let e = sfile(WEAPONS_AT);
    src[e..e + 2].copy_from_slice(&9i16.to_le_bytes());
    let mut s = read(src.clone());
    let mut h = History::default();
    h.apply(
        &mut s,
        Command::set(BlockKind::Weapons, 0, "palette index", Value::Int(0)),
    )
    .unwrap();
    h.undo(&mut s).unwrap();
    assert_eq!(
        s.get(BlockKind::Weapons, 0, "palette index").unwrap(),
        Value::Int(9)
    );
    assert!(s.changes().is_empty());
}

#[test]
fn malformed_blocks_are_refused() {
    // A block running past the scenario payload.
    let mut b = fixture();
    put(&mut b, sfile(0x90), 100);
    assert!(Scenario::read(&mut open(b)).is_err());
    // A block pointer before the payload.
    let mut b = fixture();
    put(&mut b, sfile(0x94), META);
    assert!(Scenario::read(&mut open(b)).is_err());
    // Two placement blocks sharing bytes.
    let mut b = fixture();
    block(&mut b, 0x118, 1, STARTS_AT);
    assert!(matches!(
        Scenario::read(&mut open(b)),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn saving_against_another_map_is_refused() {
    let s = read(fixture());
    let mut other = fixture();
    // Same layout, different scenario size.
    put(
        &mut other,
        INDEX + 32 + 4 * 12 + 16 + 12,
        SCNR_SIZE as u32 - 0x10,
    );
    let mut out = Cursor::new(Vec::new());
    assert!(save::write_patched(&mut open(other), &s, &mut out).is_err());
}

#[test]
fn save_as_writes_a_new_file_and_never_the_source() {
    let dir = std::env::temp_dir().join(format!("scenario-edit-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("source.map");
    let src = fixture();
    std::fs::write(&src_path, &src).unwrap();
    let source = MapSource::file(&src_path);
    let mut s = Scenario::read(&mut source.open().unwrap()).unwrap();
    s.set(
        BlockKind::StartingLocations,
        0,
        "facing",
        Value::Float(1.25),
    )
    .unwrap();
    assert!(save::save_as(&source, &s, &src_path).is_err());
    assert_eq!(std::fs::read(&src_path).unwrap(), src);
    let out = dir.join("edited.map");
    let n = save::save_as(&source, &s, &out).unwrap();
    assert_eq!(n as usize, src.len());
    let mut m = Map::open(&out).unwrap();
    m.validate_checksum().unwrap();
    assert_eq!(
        Scenario::read(&mut m)
            .unwrap()
            .get(BlockKind::StartingLocations, 0, "facing")
            .unwrap(),
        Value::Float(1.25)
    );
    assert!(!dir.join("edited.map.partial").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn panel_state_without_a_window() {
    let dir = std::env::temp_dir().join(format!("scenario-edit-panel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("source.map");
    std::fs::write(&src_path, fixture()).unwrap();
    let mut ed = crate::Session::new();
    assert!(!ed.is_dirty());
    ed.open(MapSource::file(&src_path)).unwrap();
    assert!(!ed.is_dirty() && !ed.can_undo());
    ed.apply(Command::set(
        BlockKind::NetgameFlags,
        0,
        "position",
        Value::Vec3([4.0, 3.0, 3.0]),
    ))
    .unwrap();
    assert!(ed.is_dirty());
    assert!(ed.undo());
    assert!(!ed.is_dirty());
    assert!(ed.redo());
    ed.save_as(dir.join("out.map")).unwrap();
    assert!(!ed.is_dirty());
    assert!(ed.undo());
    assert!(ed.is_dirty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rotation_matches_the_placement_convention() {
    let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
    let [f, l, u] = geometry::rotation([0.0; 3]);
    assert!(close(f, [1.0, 0.0, 0.0]) && close(l, [0.0, 1.0, 0.0]) && close(u, [0.0, 0.0, 1.0]));
    // Yaw turns forward toward +y; pitch tips it up; roll lifts left.
    let h = std::f32::consts::FRAC_PI_2;
    assert!(close(geometry::rotation([h, 0.0, 0.0])[0], [0.0, 1.0, 0.0]));
    assert!(close(geometry::rotation([0.0, h, 0.0])[0], [0.0, 0.0, 1.0]));
    assert!(close(geometry::rotation([0.0, 0.0, h])[1], [0.0, 0.0, 1.0]));
    // Always orthonormal and right-handed.
    let [f, l, u] = geometry::rotation([0.3, -0.7, 1.1]);
    for (a, b) in [(f, l), (l, u), (f, u)] {
        assert!(geometry::dot(a, b).abs() < 1e-5);
    }
    assert!(close(geometry::cross(f, l), u));
}

#[test]
fn decompose_inverts_rotation_and_the_transform_matrix() {
    for ypr in [
        [0.0, 0.0, 0.0],
        [0.3, -0.7, 1.1],
        [-2.5, 0.4, -0.2],
        [3.0, 1.2, 2.9],
    ] {
        let t = crate::Transform {
            position: [1.0, -2.0, 3.5],
            rotation: Some(crate::RotationField::Ypr(ypr)),
        };
        let mut m = t.matrix();
        let (p, back) = geometry::decompose(&m);
        assert_eq!(p, [1.0, -2.0, 3.5]);
        for k in 0..3 {
            assert!((back[k] - ypr[k]).abs() < 1e-4, "{ypr:?} -> {back:?}");
        }
        // A gizmo may leave scale in the axes; it is ignored.
        for v in &mut m[..12] {
            *v *= 2.0;
        }
        let (_, scaled) = geometry::decompose(&m);
        for k in 0..3 {
            assert!((scaled[k] - ypr[k]).abs() < 1e-4);
        }
    }
    // Facing-only placements turn about z.
    let f = crate::Transform {
        position: [0.0; 3],
        rotation: Some(crate::RotationField::Facing(0.5)),
    };
    assert_eq!(f.ypr(), [0.5, 0.0, 0.0]);
    // The camera's view and projection make up its view-projection.
    let cam = Camera::default();
    let vp = geometry::mul(&cam.proj(1.5), &cam.view());
    assert_eq!(vp, cam.view_proj(1.5));
    assert_eq!(geometry::flat(&vp)[4..8], vp[1]);
}

#[test]
fn camera_rays_projection_picking_and_planes() {
    let cam = Camera {
        target: [10.0, 0.0, 0.0],
        ..Camera::default()
    };
    let ray = cam.ray(0.5, 0.5, 1.5);
    assert!(geometry::dot(ray.dir, cam.forward()) > 0.9999);
    let p = cam.project([10.0, 0.0, 0.0], 1.5).unwrap();
    assert!((p[0] - 0.5).abs() < 1e-4 && (p[1] - 0.5).abs() < 1e-4);
    // A point up and to the right projects up and right, and its ray finds it.
    let q = geometry::add([10.0, 0.0, 0.0], [0.0, 0.0, 2.0]);
    let pq = cam.project(q, 1.5).unwrap();
    assert!(pq[1] < 0.5);
    let r = cam.ray(pq[0], pq[1], 1.5);
    assert!(r.sphere(q, 0.01).is_some());

    let s = read(fixture());
    let markers = geometry::markers(&s);
    // Weapons 2, starts 2, flag 1, netgame 1, scenery 1.
    assert_eq!(markers.len(), 7);
    let w1 = markers
        .iter()
        .find(|m| m.block == BlockKind::Weapons && m.index == 1)
        .unwrap();
    let down = Ray {
        origin: geometry::add(w1.position, [0.0, 0.0, 50.0]),
        dir: [0.0, 0.0, -1.0],
    };
    assert_eq!(
        geometry::pick(&markers, &down),
        Some((BlockKind::Weapons, 1))
    );
    let miss = Ray {
        origin: [100.0, 100.0, 100.0],
        dir: [0.0, 0.0, 1.0],
    };
    assert_eq!(geometry::pick(&markers, &miss), None);
    let hit = down.plane([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]).unwrap();
    assert!((hit[2] - 1.0).abs() < 1e-5 && (hit[0] - 10.0).abs() < 1e-5);
    let tri = geometry::Tri {
        p: [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [0.0, 40.0, 0.0]],
        n: [0.0, 0.0, 1.0],
    };
    let floor = geometry::surface(&[tri], &down).unwrap();
    assert!(floor[2].abs() < 1e-5);
    assert_eq!(geometry::marker_triangles(&markers[0]).len(), 8);
}

#[cfg(feature = "native-preview")]
fn viewport_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    // The process's one headless instance: `cargo test` runs these on
    // threads of one process, and devices of separate instances can compare
    // equal, so the renderer's per-device caches would mix them
    // (`gfx::GfxContext::headless`).
    match gfx::GfxContext::headless() {
        Ok(ctx) => Some((ctx.device, ctx.queue)),
        Err(e) => {
            eprintln!("no wgpu device ({e}); skipping");
            None
        }
    }
}

/// Read the centre pixel of a 64 by 64 test viewport (one aligned row).
#[cfg(feature = "native-preview")]
fn viewport_pixel(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vp: &crate::render::Viewport,
) -> [u8; 4] {
    let tex = vp.color_texture().unwrap();
    let row = 256u32;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * 64),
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
                rows_per_image: Some(64),
            },
        },
        wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    let at = (32 * row + 32 * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

/// Renders a marker offscreen and reads the centre pixel back. Skipped when
/// the machine has no wgpu adapter.
#[test]
#[cfg(feature = "native-preview")]
fn viewport_renders_markers_offscreen() {
    let Some((device, queue)) = viewport_device() else {
        return;
    };
    let mut vp = crate::render::Viewport::new(&device);
    let cam = Camera {
        target: [0.0; 3],
        distance: 3.0,
        ..Camera::default()
    };
    let size = [64u32, 64];
    vp.render(&device, &queue, &cam, size);
    let empty = viewport_pixel(&device, &queue, &vp);
    let marker = geometry::Marker {
        block: BlockKind::Weapons,
        index: 0,
        position: [0.0; 3],
        axes: geometry::rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    };
    vp.set_markers(&device, &crate::render::marker_vertices(&[marker], &[]));
    vp.render(&device, &queue, &cam, size);
    let drawn = viewport_pixel(&device, &queue, &vp);
    assert_ne!(empty, drawn);
    // Orange weapons: red dominates blue.
    assert!(drawn[0] > drawn[2], "{drawn:?}");
}

/// The two faces of an invented box along the view ray each blend at
/// quarter opacity when occluded, and at normal opacity in front.
#[test]
#[cfg(feature = "native-preview")]
fn xray_draws_a_box_behind_a_wall_at_quarter_strength() {
    use crate::layers::{LayerId, Layers};
    use crate::render::{OVERLAY_ALPHA, Vertex, Viewport};

    let Some((device, queue)) = viewport_device() else {
        return;
    };
    let mut vp = Viewport::new(&device);
    let camera = Camera {
        yaw: 0.0,
        pitch: 0.0,
        distance: 8.0,
        ..Default::default()
    };
    // Eye at +X. A single opaque wall cuts across the entire box.
    vp.set_world(
        &device,
        &[geometry::Tri {
            p: [[1.0, -5.0, -4.0], [1.0, 5.0, -4.0], [1.0, 0.0, 5.0]],
            n: [1.0, 0.0, 0.0],
        }],
    );
    let read = |vp: &mut Viewport| {
        vp.render(&device, &queue, &camera, [64, 64]);
        viewport_pixel(&device, &queue, vp)
    };
    let wall = read(&mut vp);
    let corners = [
        [-0.5, -1.0, -1.0],
        [-0.5, 1.0, -1.0],
        [-0.5, 1.0, 1.0],
        [-0.5, -1.0, 1.0],
        [0.5, -1.0, -1.0],
        [0.5, 1.0, -1.0],
        [0.5, 1.0, 1.0],
        [0.5, -1.0, 1.0],
    ];
    let faces = [
        [0, 1, 2, 3],
        [4, 5, 6, 7],
        [0, 4, 5, 1],
        [1, 5, 6, 2],
        [2, 6, 7, 3],
        [3, 7, 4, 0],
    ];
    let box_at = |x| -> Vec<Vertex> {
        faces
            .iter()
            .flat_map(|&[a, b, c, d]| [a, b, c, a, c, d])
            .map(|i: usize| {
                let [dx, y, z] = corners[i];
                let position = [x + dx, y, z];
                Vertex {
                    position,
                    center: position,
                    normal: [1.0, 0.0, 0.0],
                    color: [0.0, 0.0, 1.0],
                    alpha: OVERLAY_ALPHA as f32,
                }
            })
            .collect()
    };
    let mut layers = Layers::default();
    let id = LayerId::Halo1;
    layers.set(id, true);
    vp.set_layers(&layers);
    vp.set_layer_overlay(&device, id, &box_at(0.0), &[]);
    assert_eq!(read(&mut vp), wall);

    layers.xray = true;
    vp.set_layers(&layers);
    let hidden = read(&mut vp);
    vp.set_layer_overlay(&device, id, &box_at(2.0), &[]);
    let visible = read(&mut vp);
    assert!(wall[2] < hidden[2] && hidden[2] < visible[2]);
    // Blending happens in linear space. The centre ray hits two blue
    // faces. Allow for quantisation of the sRGB target between blends.
    let linear = crate::scene::srgb_to_linear;
    for (pixel, alpha) in [(hidden, OVERLAY_ALPHA / 4.0), (visible, OVERLAY_ALPHA)] {
        let want = 1.0 - (1.0 - linear(wall[2])) * (1.0 - alpha as f32).powi(2);
        assert!(
            (linear(pixel[2]) - want).abs() < 0.015,
            "{pixel:?} expected blue {want}"
        );
    }
    layers.xray = false;
    vp.set_layers(&layers);
    assert_eq!(read(&mut vp), visible);
    layers.set(id, false);
    vp.set_layers(&layers);
    assert_eq!(read(&mut vp), wall);
    layers.set(id, true);
    vp.set_layers(&layers);
    assert_eq!(read(&mut vp), visible);
    vp.set_layer_overlay(&device, id, &[], &[]);
    assert_eq!(read(&mut vp), wall);
}

/// Transparent parts (glass, water, cloud decks) are neither framed nor
/// picked: only opaque parts become triangles.
#[test]
fn transparent_parts_are_left_out_of_the_opaque_world() {
    let part = |transparent, z: f32| geometry::WorldPart {
        transparent,
        positions: vec![[0.0, 0.0, z], [500.0, 0.0, z], [0.0, 500.0, z]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.0; 2]; 3],
        tris: vec![[0, 1, 2]],
        ..Default::default()
    };
    let tris = geometry::opaque_triangles(&[part(true, -14.0), part(false, 2.0)]);
    assert_eq!(tris.len(), 1);
    assert_eq!(tris[0].p[0][2], 2.0);
    assert_eq!(tris[0].n, [0.0, 0.0, 1.0]);
}

/// Glyphs keep a minimum size on screen: far away they grow, and so does
/// what picks them.
#[test]
fn far_glyphs_grow_and_stay_pickable() {
    let near = [0.0, 0.0, 10.0];
    let far = [0.0, 0.0, 400.0];
    assert_eq!(geometry::glyph_scale(near, [0.0; 3]), 1.0);
    assert_eq!(geometry::glyph_scale(far, [0.0; 3]), 10.0);
    let spawn = geometry::Marker {
        block: BlockKind::StartingLocations,
        index: 2,
        position: [0.0; 3],
        axes: geometry::rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    };
    // 3 units to the side: a miss from close up, a hit from 400 up.
    let down = |z: f32| Ray {
        origin: [3.0, 0.0, z],
        dir: [0.0, 0.0, -1.0],
    };
    assert_eq!(geometry::pick(&[spawn], &down(10.0)), None);
    assert_eq!(
        geometry::pick(&[spawn], &down(400.0)),
        Some((BlockKind::StartingLocations, 2))
    );
    // Spawns and flags have their own glyphs, bigger than a diamond.
    for kind in [BlockKind::StartingLocations, BlockKind::NetgameFlags] {
        let m = geometry::Marker {
            block: kind,
            ..spawn
        };
        let top = geometry::marker_triangles(&m)
            .iter()
            .flatten()
            .map(|p| p[2])
            .fold(f32::MIN, f32::max);
        assert!(top > 1.0, "{kind:?} glyph is {top} tall");
    }
}

fn disc_iso() -> std::path::PathBuf {
    std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/halo2.iso"))
        })
}

/// Ascension regression: its BSP has a 700-unit transparent cloud deck
/// (part kind 4, `transparent\sky_two_alpha_clouds`) at z = -14.5, below
/// the playable structure. Drawn opaque and framed, it hid the structure's
/// lower half and shrank the rest to a speck: only "the ground plane and
/// rocks" showed. The structure (six clusters) must be opaque world, the
/// deck must not, and the camera must frame the level, not the deck.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_ascension_frames_its_structure_not_its_cloud_deck() {
    let maps = MapSource::disc_maps(&disc_iso()).unwrap();
    let (_, source) = maps.iter().find(|(n, _)| n == "ascension").unwrap();
    let mut map = source.open().unwrap();
    let mut raw = geometry::RawFiles::new(vec![(map::ResourceFile::Local, source.open().unwrap())]);
    let (parts, failed) = geometry::world_parts(&mut map, &mut raw).unwrap();
    assert_eq!(failed, 0);
    let deck: Vec<_> = parts.iter().filter(|p| p.transparent).collect();
    assert!(!deck.is_empty());
    let span = |ps: &[&geometry::WorldPart]| {
        let mut b = geometry::Bounds::EMPTY;
        ps.iter().flat_map(|p| &p.positions).for_each(|&q| b.add(q));
        b.max[0] - b.min[0]
    };
    assert!(span(&deck) > 600.0, "the cloud deck spans {}", span(&deck));
    let opaque = geometry::opaque_triangles(&parts);
    // The structure: the opaque triangles inside its 50-unit footprint.
    let structure = opaque
        .iter()
        .filter(|t| t.p.iter().all(|p| p[0].abs() < 30.0 && p[1].abs() < 30.0))
        .count();
    assert!(structure > 8000, "{structure} structure triangles");
    assert!(
        !opaque
            .iter()
            .any(|t| t.p.iter().all(|p| (p[2] + 14.485).abs() < 0.01) && t.p[0][0].abs() > 300.0),
        "the cloud deck is in the opaque world"
    );

    let mut s = crate::Session::new();
    s.open_named(source.clone(), "ascension").unwrap();
    let cam = *s.camera();
    assert!(cam.distance < 150.0, "framed from {}", cam.distance);
    assert!(cam.target[0].abs() < 30.0 && cam.target[1].abs() < 30.0);
    let scene = s.scene().expect("a scene");
    assert!(
        scene.stats.textured * 2 > scene.stats.shaders,
        "{:?}",
        scene.stats
    );
    assert!(
        scene.stats.modelled * 2 > scene.stats.objects,
        "{:?}",
        scene.stats
    );
    assert!(
        scene
            .world
            .batches
            .iter()
            .any(|b| b.blend.see_through())
    );
}

/// Ascension's sky: every layer see-through (`sky_one_alpha_env`,
/// `two_alpha_clouds`, `one_add_illum_detail`). The viewport drew a flat
/// grey backdrop for it; the sky must build, and if it cannot,
/// `Scene::sky_gap` names the step.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_ascension_sky_builds() {
    let maps = MapSource::disc_maps(&disc_iso()).unwrap();
    let (_, source) = maps.iter().find(|(n, _)| n == "ascension").unwrap();
    let mut s = crate::Session::new();
    s.open_named(source.clone(), "ascension").unwrap();
    let scene = s.scene().expect("a scene");
    assert!(scene.sky.is_some(), "no sky: {:?}", scene.sky_gap);
    assert_eq!(scene.sky_gap, None);
}

/// Coagulation's sky (`scenarios\skies\multi\halo\coagulation`): six
/// regions, every layer see-through. Its blue is the `coag_stars` dome
/// (`sky_one_alpha_env`, DXT1, opaque); its clouds (`two_alpha_clouds`)
/// are a `Y8` tile with no alpha times `coag_cloudcover_mask`, and its
/// sun volume (`one_add_illum_detail`) a grey beams tile times
/// `ascension_sun_volume_mask`. Without their masks the clouds were an
/// opaque white dome over the blue and the volume added grey over it.
/// The sky builds, and both layers draw with their masks.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_coagulation_sky_layers_take_their_masks() {
    let maps = MapSource::disc_maps(&disc_iso()).unwrap();
    let (_, source) = maps.iter().find(|(n, _)| n == "coagulation").unwrap();
    let mut s = crate::Session::new();
    s.open_named(source.clone(), "coagulation").unwrap();
    let scene = s.scene().expect("a scene");
    let sky = scene.sky.as_ref().expect("coagulation's sky builds");
    assert_eq!(sky.name, "coagulation");
    let material = |stem: &str| {
        scene
            .materials
            .iter()
            .find(|m| m.shader.ends_with(stem))
            .unwrap_or_else(|| panic!("{stem}: {:?}", scene.materials))
    };
    let clouds = material("coag_cloudcover");
    assert_eq!(clouds.blend, crate::scene::Blend::Alpha, "{clouds:?}");
    assert!(
        clouds
            .base
            .as_deref()
            .is_some_and(|b| b.ends_with("coag_cloudtile")),
        "{clouds:?}"
    );
    assert!(
        clouds
            .mask
            .as_deref()
            .is_some_and(|m| m.ends_with("coag_cloudcover_mask")),
        "{clouds:?}"
    );
    let volume = material("coag_sun_volume");
    assert_eq!(volume.blend, crate::scene::Blend::Additive, "{volume:?}");
    assert!(
        volume
            .mask
            .as_deref()
            .is_some_and(|m| m.ends_with("ascension_sun_volume_mask")),
        "{volume:?}"
    );
    let stars = material("coag_stars");
    assert!(stars.mask.is_none(), "{stars:?}");
    let masked = sky.mesh.batches.iter().filter(|b| b.mask.is_some()).count();
    assert_eq!(masked, 2, "the clouds and the sun volume");
}

/// Framing drops the few placements far outside a level.
#[test]
fn trimmed_bounds_drop_outliers() {
    let mut points: Vec<geometry::Vec3> = (0..40)
        .map(|i| [i as f32 % 10.0, (i / 10) as f32, 0.0])
        .collect();
    points.push([500.0, -300.0, 80.0]);
    let b = crate::session::trimmed_bounds(&points, 0.04);
    assert_eq!(b.max, [9.0, 3.0, 0.0]);
    assert_eq!(b.min, [0.0, 0.0, 0.0]);
    // Few points: at least the middle one is kept.
    let one = crate::session::trimmed_bounds(&[[1.0, 2.0, 3.0]], 0.5);
    assert_eq!((one.min, one.max), ([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]));
}

/// Framing the map frames the whole structure when the level has one, and
/// the trimmed placements only when it has none.
#[test]
fn frame_bounds_take_the_structure_else_the_trimmed_placements() {
    let world = [geometry::Tri {
        p: [[0.0; 3], [100.0, 0.0, 0.0], [0.0, 50.0, 20.0]],
        n: [0.0, 0.0, 1.0],
    }];
    let markers: Vec<geometry::Marker> = (0..5)
        .map(|i| geometry::Marker {
            block: BlockKind::Weapons,
            index: i,
            position: [i as f32, 0.0, 0.0],
            axes: geometry::rotation([0.0; 3]),
            scale: 1.0,
            object: None,
        })
        .collect();
    let b = crate::session::frame_bounds(&world, &markers);
    assert_eq!((b.min, b.max), ([0.0; 3], [100.0, 50.0, 20.0]));
    let b = crate::session::frame_bounds(&[], &markers);
    assert!(b.max[0] < 10.0, "no structure: the placements, {:?}", b.max);
}

/// Opening a level frames the play space when backdrop geometry is far wider.
#[test]
fn play_bounds_trim_a_far_backdrop() {
    let tri = |x: f32, y: f32, z: f32| geometry::Tri {
        p: [[x, y, z], [x + 5.0, y, z], [x, y + 5.0, z + 3.0]],
        n: [0.0, 0.0, 1.0],
    };
    let world = [tri(0.0, 0.0, 0.0), tri(20.0, 20.0, 1.0), tri(-300.0, 250.0, 90.0)];
    let markers: Vec<geometry::Marker> = (0..5)
        .map(|i| geometry::Marker {
            block: BlockKind::Weapons,
            index: i,
            position: [i as f32 * 5.0, i as f32 * 5.0, 0.0],
            axes: geometry::rotation([0.0; 3]),
            scale: 1.0,
            object: None,
        })
        .collect();
    let b = crate::session::play_bounds(&world, &markers);
    assert!(b.min[0] >= -4.0 && b.max[0] <= 24.0, "{:?}", (b.min, b.max));
    assert!(b.max[2] < 10.0, "the backdrop's height is left out");
    // A backdrop within 2x: the whole structure.
    let near = [tri(0.0, 0.0, 0.0), tri(30.0, 30.0, 1.0)];
    let b = crate::session::play_bounds(&near, &markers);
    assert_eq!((b.min, b.max), ([0.0; 3], [35.0, 35.0, 4.0]));
}

/// Opening a level frames a tighter play space than **Frame all**: the
/// structure's vertices trimmed of a far sky triangle, which `play_bounds`
/// keeps.
#[test]
fn opening_bounds_trim_far_sky_geometry() {
    let tri = |x: f32, y: f32, z: f32| geometry::Tri {
        p: [[x, y, z], [x + 5.0, y, z], [x, y + 5.0, z + 3.0]],
        n: [0.0, 0.0, 1.0],
    };
    // 120 triangles over 0..100 by 0..50, up to 20 high: 360 vertices, so
    // the 1 % trim drops the sky triangle's 3 at each end of each axis.
    let mut world: Vec<geometry::Tri> = (0..120)
        .map(|i| tri((i % 12) as f32 * 8.6, (i / 12) as f32 * 4.5, (i % 7) as f32 * 2.4))
        .collect();
    world.push(tri(-2000.0, 3000.0, 800.0));
    let open = crate::session::opening_bounds(&world, &[]);
    assert!(open.min[0] >= 0.0 && open.max[0] <= 105.0, "{:?}", (open.min, open.max));
    assert!(open.min[1] >= 0.0 && open.max[1] <= 55.0, "{:?}", (open.min, open.max));
    assert!(open.max[2] <= 20.0, "{:?}", (open.min, open.max));
    let all = crate::session::play_bounds(&world, &[]);
    assert_eq!((all.min[0], all.max[2]), (-2000.0, 803.0), "Frame all keeps it");
}

/// The view a level opens on: low (25 degrees down) and three-quarter
/// (looking along the shorter side, turned 15 degrees), the longer side
/// across the picture, filling it: the side corners reach 1.5 of the
/// half-width or the height the half-height, and the camera stands
/// nearer than **Frame all**'s yaw 45, 35 degrees down at 0.92.
#[test]
fn the_opening_view_fills_the_picture_low_and_three_quarter() {
    let mut b = geometry::Bounds::EMPTY;
    b.add([0.0, 0.0, 0.0]);
    b.add([200.0, 100.0, 20.0]);
    let aspect = 16.0 / 9.0;
    let c = Camera::frame_play(&b, aspect);
    let deg = |r: f32| r.to_degrees();
    assert!((deg(c.yaw) - 105.0).abs() < 1e-3, "x is longer: across the picture, {}", deg(c.yaw));
    assert!((deg(c.pitch) - 25.0).abs() < 1e-3, "{}", deg(c.pitch));
    assert_eq!(c.target, b.center());
    let (mut u_max, mut v_max) = (0.0f32, 0.0f32);
    for k in 0..8 {
        let p: geometry::Vec3 =
            std::array::from_fn(|a| if k >> a & 1 == 1 { b.max[a] } else { b.min[a] });
        let [u, v] = c.project(p, aspect).expect("every corner in front");
        u_max = u_max.max((2.0 * u - 1.0).abs());
        v_max = v_max.max((2.0 * v - 1.0).abs());
    }
    let fill = geometry::PLAY_FILL;
    assert!(u_max <= fill[0] + 1e-3 && v_max <= fill[1] + 1e-3, "{u_max} {v_max}");
    assert!(
        (u_max - fill[0]).abs() < 1e-2 || (v_max - fill[1]).abs() < 1e-2,
        "one side fills: {u_max} {v_max}"
    );
    let all = Camera::fit_view(&b, aspect, std::f32::consts::FRAC_PI_4, 35f32.to_radians(), [0.92; 2]);
    assert!(c.distance < all.distance * 0.85, "{} vs Frame all's {}", c.distance, all.distance);
    // A level longer along y turns the other way.
    let mut tall = geometry::Bounds::EMPTY;
    tall.add([0.0, 0.0, 0.0]);
    tall.add([100.0, 200.0, 20.0]);
    assert!((deg(Camera::frame_play(&tall, aspect).yaw) - 15.0).abs() < 1e-3);
}

/// Lockout and Ascension regressions: Lockout's camera opened under its
/// cliff with a rock face over half the picture, and a few of its
/// placements sit far outside the level; Ascension's rock pillars far
/// round the tower shrank the level to the middle. The opening view
/// shows at least half the placements in the picture from open air.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_levels_open_on_their_placements_from_open_air() {
    let maps = MapSource::disc_maps(&disc_iso()).unwrap();
    for name in ["lockout", "ascension"] {
        let (_, source) = maps.iter().find(|(n, _)| n == name).unwrap();
        let mut s = crate::Session::new();
        s.build_scenes = false;
        s.open_named(source.clone(), name).unwrap();
        assert!(!s.world().0.is_empty(), "{name} has structure");
        let aspect = 16.0 / 9.0;
        s.frame_play(aspect);
        let cam = *s.camera();
        let open = s.opening_bounds();
        assert!(
            open.contains(cam.target),
            "{name}: framed on the placements"
        );
        let looks = crate::session::opening_points(s.markers());
        // Padding can make the opening radius larger even after trimming.
        assert!(
            looks.iter().any(|&p| !open.contains(p)),
            "{name}: the opening bounds exclude outlying placements"
        );
        let occluders = geometry::Occluders::new(s.world().0);
        let seen = cam
            .opening_coverage(&occluders, &open, &looks, aspect)
            .unwrap_or_else(|| panic!("{name}: the eye is cut off from the play space: {cam:?}"));
        assert!(
            seen >= 0.5,
            "{name}: sees {seen} of its placements: {cam:?}"
        );
        assert!(cam.eye()[2] > open.min[2] + 1.0, "{name}: over head height");
        if name == "lockout" {
            assert!(
                open.contains(cam.eye()),
                "{name}: eye outside the play space: {cam:?}"
            );
        }
    }
}

/// Two triangles: the square of side `2 * half` at `centre` facing `normal`
/// (a unit vector), for a test's wall.
fn square(centre: geometry::Vec3, normal: geometry::Vec3, half: f32) -> [geometry::Tri; 2] {
    let side = if normal[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let a = geometry::scale(geometry::normalize(geometry::cross(normal, side)), half);
    let b = geometry::scale(geometry::normalize(geometry::cross(normal, a)), half);
    let at = |s: f32, t: f32| geometry::add(centre, geometry::add(geometry::scale(a, s), geometry::scale(b, t)));
    let (p, q, r, w) = (at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0));
    [
        geometry::Tri { p: [p, q, r], n: normal },
        geometry::Tri { p: [p, r, w], n: normal },
    ]
}

/// A flat level 20 units square with a spawn at each corner and the middle.
fn open_level() -> (geometry::Bounds, Vec<geometry::Vec3>, Vec<geometry::Tri>) {
    let looks = vec![
        [-7.5, -7.5, 0.0],
        [7.5, -7.5, 0.0],
        [7.5, 7.5, 0.0],
        [-7.5, 7.5, 0.0],
        [0.0, 0.0, 0.0],
    ];
    let mut bounds = geometry::Bounds::EMPTY;
    bounds.add([-10.0, -10.0, -1.0]);
    bounds.add([10.0, 10.0, 1.0]);
    let floor = square([0.0, 0.0, -0.01], [0.0, 0.0, 1.0], 10.0).to_vec();
    (bounds, looks, floor)
}

/// With nothing in the way, the opening view is [`Camera::frame_play`]'s,
/// and with no structure at all too.
#[test]
fn the_opening_view_keeps_the_low_view_when_nothing_blocks_it() {
    let (bounds, looks, floor) = open_level();
    let low = Camera::frame_play(&bounds, 16.0 / 9.0);
    assert_eq!(Camera::frame_play_clear(&bounds, 16.0 / 9.0, &floor, &looks), low);
    assert_eq!(Camera::frame_play_clear(&bounds, 16.0 / 9.0, &[], &looks), low);
    let occluders = geometry::Occluders::new(&floor);
    assert!(low.eye_clear(&occluders));
    assert!(
        low.opening_coverage(&occluders, &bounds, &looks, 16.0 / 9.0)
            .unwrap()
            >= geometry::PLAY_SEEN
    );
}

#[test]
fn the_opening_view_lowers_the_eye_to_the_play_bounds_ceiling() {
    let (bounds, looks, floor) = open_level();
    let aspect = 0.4;
    let low = Camera::frame_play(&bounds, aspect);
    let ceiling = bounds.max[2] + geometry::PLAY_EYE_HEADROOM;
    assert!(low.eye()[2] > ceiling);
    let camera = Camera::frame_play_clear(&bounds, aspect, &floor, &looks);
    assert!(camera.eye()[2] <= ceiling + 1e-4, "{camera:?}");
    assert_eq!(camera.target, low.target);
    assert_eq!(camera.yaw, low.yaw);
}

#[test]
fn the_opening_view_enters_a_closed_shell_before_accepting_a_view() {
    let (bounds, _, mut world) = open_level();
    let looks = [[-1.0, -1.0, 0.0], [1.0, 1.0, 0.0]];
    for (axis, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0)] {
        let mut normal = [0.0; 3];
        normal[axis] = sign;
        let centre = geometry::scale(normal, 5.0);
        // Inward normals make the shell a back face from outside.
        world.extend(square(centre, geometry::scale(normal, -1.0), 5.0));
    }
    let occluders = geometry::Occluders::new(&world);
    let aspect = 16.0 / 9.0;
    let low = Camera::frame_play(&bounds, aspect);
    assert!(low.eye_clear(&occluders), "the shell crosses late in the ray");
    assert_eq!(
        low.opening_coverage(&occluders, &bounds, &looks, aspect),
        None
    );

    let camera = Camera::frame_play_clear(&bounds, aspect, &world, &looks);
    assert!(camera.eye().iter().all(|z| z.abs() < 5.0), "eye outside the shell: {camera:?}");
    assert!(camera.eye_clear(&occluders), "{camera:?}");
    assert_eq!(
        camera.opening_coverage(&occluders, &bounds, &looks, aspect),
        Some(1.0)
    );
    assert_eq!(camera.target, bounds.center());
}

/// Walkways in an enclosed courtyard share a centre inside a solid tower.
/// A camera can see across the courtyard even when the centre ray hits the tower.
#[test]
fn the_opening_view_looks_across_an_enclosed_courtyard() {
    let aspect = 16.0 / 9.0;
    let bounds = geometry::Bounds {
        min: [-14.0, -14.0, -1.0],
        max: [14.0, 14.0, 8.0],
    };
    let mut world = square([0.0, 0.0, -0.1], [0.0, 0.0, 1.0], 12.0).to_vec();
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let mut normal = [0.0; 3];
            normal[axis] = sign;
            // The shell faces in and the tower faces out.
            world.extend(square(
                geometry::scale(normal, 12.0),
                geometry::scale(normal, -1.0),
                12.0,
            ));
            world.extend(
                square(geometry::scale(normal, 2.0), normal, 2.0).map(|mut tri| {
                    for p in &mut tri.p {
                        p[2] = p[2] * 2.0 + 2.0;
                    }
                    tri
                }),
            );
        }
    }
    let looks = [
        [-5.0, -3.0, 0.0],
        [-4.0, -3.0, 2.0],
        [-5.0, 3.0, 0.0],
        [-4.0, 3.0, 2.0],
        [5.0, -3.0, 0.0],
        [4.0, -3.0, 2.0],
        [5.0, 3.0, 0.0],
        [4.0, 3.0, 2.0],
    ];
    let occluders = geometry::Occluders::new(&world);
    let camera = Camera::frame_play_clear(&bounds, aspect, &world, &looks);
    assert_eq!(camera.target, [0.0, 0.0, 1.0]);
    assert!(bounds.contains(camera.eye()), "{camera:?}");
    assert!(camera.eye().iter().all(|v| v.abs() < 12.0), "{camera:?}");
    assert!(
        (15.0..=40.0).contains(&camera.pitch.to_degrees()),
        "{camera:?}"
    );
    assert!(occluders.first_hit(camera.eye(), camera.target).is_some());
    let seen = camera.opening_coverage(&occluders, &bounds, &looks, aspect);
    assert!(
        seen.is_some_and(|share| share >= 0.5),
        "sees {seen:?}: {camera:?}"
    );

    let inside_tower = Camera {
        target: [-5.0, 0.0, 1.0],
        yaw: 0.0,
        pitch: 0.0,
        distance: 5.0,
        ..camera
    };
    assert_eq!(inside_tower.eye(), camera.target);
    assert_eq!(
        inside_tower.opening_coverage(&occluders, &bounds, &looks, aspect),
        None
    );
}

/// A cliff between the low view's eye and the level (Lockout's rock face
/// over the picture): the opening view turns or steps up until its eye is
/// in open air and sees the placements.
#[test]
fn the_opening_view_steps_round_a_cliff_in_front_of_it() {
    let (bounds, looks, mut world) = open_level();
    let low = Camera::frame_play(&bounds, 16.0 / 9.0);
    let eye = low.eye();
    // A wall 60 units square a third of the way in, facing the eye.
    let toward = geometry::normalize(geometry::sub(eye, low.target));
    let at = geometry::add(eye, geometry::scale(toward, -low.distance / 3.0));
    world.extend(square(at, toward, 30.0));
    let occluders = geometry::Occluders::new(&world);
    assert!(!low.eye_clear(&occluders), "the wall blocks the low view");
    let c = Camera::frame_play_clear(&bounds, 16.0 / 9.0, &world, &looks);
    assert_ne!(c, low);
    assert!(c.eye_clear(&occluders), "{c:?}");
    assert!(
        c.opening_coverage(&occluders, &bounds, &looks, 16.0 / 9.0)
            .is_some_and(|seen| seen >= geometry::PLAY_SEEN),
        "{c:?}"
    );
    assert_eq!(c.target, bounds.center(), "still framed on the level");
    assert!(c.pitch >= low.pitch, "never under the low view");
}

/// An eye inside a rock (a closed box round it) is not in open air; when
/// no view clears, the eye is brought in past the rock's far face.
#[test]
fn an_eye_inside_a_rock_is_brought_out_in_front_of_it() {
    let (bounds, _, mut world) = open_level();
    let low = Camera::frame_play(&bounds, 16.0 / 9.0);
    let eye = low.eye();
    for (axis, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0)] {
        let mut n = [0.0; 3];
        n[axis] = sign;
        world.extend(square(geometry::add(eye, geometry::scale(n, 3.0)), n, 3.0));
    }
    let occluders = geometry::Occluders::new(&world);
    assert!(!low.eye_clear(&occluders), "inside the rock");
    let out = low.clear_eye(&occluders);
    assert!(out.eye_clear(&occluders), "{out:?}");
    assert!(out.distance < low.distance - 3.0, "{} from {}", out.distance, low.distance);
    assert!(out.distance > low.distance - 5.0, "just past the rock: {}", out.distance);
}

/// Opening a level frames the play space its spawns, flags and netgame
/// equipment mark, not the structure round it, even when the structure
/// is under twice as wide; with fewer than four such placements, every
/// placement counts.
#[test]
fn opening_bounds_frame_the_play_placements() {
    let tri = |x: f32, y: f32, z: f32| geometry::Tri {
        p: [[x, y, z], [x + 5.0, y, z], [x, y + 5.0, z + 3.0]],
        n: [0.0, 0.0, 1.0],
    };
    // Rock pillars round a 20-unit play space, 60 units out and 30 high.
    let world: Vec<_> = (0..200)
        .map(|i| tri((i % 20) as f32 * 6.0 - 60.0, (i / 20) as f32 * 12.0 - 60.0, (i % 11) as f32 * 3.0))
        .collect();
    let marker = |block, i: usize, position| geometry::Marker {
        block,
        index: i,
        position,
        axes: geometry::rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    };
    let mut markers: Vec<_> = (0..6)
        .map(|i| marker(BlockKind::StartingLocations, i, [(i % 3) as f32 * 10.0, (i / 3) as f32 * 20.0, 2.0]))
        .collect();
    // Scenery far out is no play space.
    markers.push(marker(BlockKind::Scenery, 0, [-55.0, 55.0, 0.0]));
    let open = crate::session::opening_bounds(&world, &markers);
    assert_eq!(open.min, [-4.0, -4.0, 1.0]);
    assert_eq!(open.max, [24.0, 24.0, 3.0]);
    assert_eq!(crate::session::opening_points(&markers).len(), 6);
    // Three spawns and two scenery: every placement.
    let few: Vec<_> = markers[..3].iter().copied().chain([markers[6], markers[6]]).collect();
    assert_eq!(crate::session::opening_points(&few).len(), 5);
}

/// The BSP is lit by its lightmap pages: most of Zanzibar's solid world
/// draws through one.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_zanzibar_world_is_lightmapped() {
    let maps = MapSource::disc_maps(&disc_iso()).unwrap();
    let (_, source) = maps.iter().find(|(n, _)| n == "zanzibar").unwrap();
    let mut s = crate::Session::new();
    s.open_named(source.clone(), "zanzibar").unwrap();
    let scene = s.scene().unwrap();
    assert!(scene.stats.lightmap_pages > 50, "{:?}", scene.stats);
    let (lit, all) = scene
        .world
        .batches
        .iter()
        .filter(|b| !b.blend.see_through())
        .fold((0, 0), |(l, a), b| {
            let n = b.indices.len() / 3;
            (l + if b.lightmap.is_some() { n } else { 0 }, a + n)
        });
    assert!(lit * 10 > all * 9, "{lit} of {all} solid triangles lit");
    // Pages are palette colours, opaque, and not all one value.
    let page = &scene.textures[scene.world.batches.iter().find_map(|b| b.lightmap).unwrap()];
    assert!(page.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    assert!(
        page.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] != page.rgba[..3])
    );
}

/// Reads every map on the owner's disc (`H2_DISC`, else `disc/halo2.iso`),
/// read-only, and checks the field claims marked V in `layout`.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_scenarios_read_and_fields_are_plausible() {
    let iso = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/halo2.iso"))
        });
    let maps = MapSource::disc_maps(&iso).unwrap();
    let mut checked = 0;
    let (mut positions, mut outside) = (0usize, 0usize);
    for (name, source) in maps {
        let mut m = source.open().unwrap();
        if !matches!(
            m.header().cache_type,
            map::CacheType::Campaign | map::CacheType::Multiplayer
        ) {
            continue;
        }
        let s = Scenario::read(&mut m).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut bounds = geometry::Bounds::EMPTY;
        let mut files = vec![(map::ResourceFile::Local, source.open().unwrap())];
        for (f, shared) in geometry::shared_sources(&source) {
            files.push((f, shared.open().unwrap()));
        }
        let mut raw = geometry::RawFiles::new(files);
        let (tris, _) = geometry::world_triangles(&mut m, &mut raw).unwrap();
        tris.iter()
            .for_each(|t| t.p.iter().for_each(|&p| bounds.add(p)));
        for b in &s.blocks {
            for i in 0..b.len() {
                for f in b.def.fields {
                    let v = s.get(b.def.kind, i, f.name).unwrap();
                    let ctx = format!("{name} {} {i} {}", b.def.label, f.name);
                    match (f.role, v) {
                        (crate::Role::PaletteIndex, Value::Int(p)) => {
                            assert!(
                                p == -1 || (0..b.palette.len() as i64).contains(&p),
                                "{ctx}: {p}"
                            );
                        }
                        (crate::Role::Position, Value::Vec3(p)) => {
                            assert!(p.iter().all(|x| x.is_finite()), "{ctx}");
                            if !bounds.is_empty() {
                                let g = 10.0;
                                let inside = (0..3)
                                    .all(|k| p[k] > bounds.min[k] - g && p[k] < bounds.max[k] + g);
                                positions += 1;
                                if !inside {
                                    outside += 1;
                                    eprintln!("outside the BSP bounds: {ctx}");
                                }
                            }
                        }
                        (crate::Role::Rotation, Value::Vec3(r)) => {
                            assert!(
                                r.iter().all(|x| x.is_finite() && x.abs() <= 7.0),
                                "{ctx}: {r:?}"
                            );
                        }
                        (crate::Role::Facing, Value::Float(r)) => {
                            assert!(r.is_finite() && r.abs() <= 7.0, "{ctx}: {r}");
                        }
                        (crate::Role::Scale, Value::Float(x)) => {
                            assert!(x.is_finite() && x >= 0.0, "{ctx}: {x}")
                        }
                        (_, Value::Int(x)) if f.name == "team" => {
                            assert!((-1..16).contains(&x), "{ctx}: {x}")
                        }
                        (_, Value::Int(x))
                            if b.def.kind == BlockKind::NetgameFlags && f.name == "type" =>
                        {
                            assert!((0..32).contains(&x), "{ctx}: {x}")
                        }
                        (_, Value::Tag(r)) if !r.is_none() => {
                            let t = s.tags.get(&r.id);
                            assert!(t.is_some_and(|t| t.group == r.group), "{ctx}: dangling");
                            if b.def.kind == BlockKind::NetgameEquipment {
                                assert!(
                                    layout::ITEM_GROUPS.contains(&r.group.0),
                                    "{ctx}: {}",
                                    r.group
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            for r in &b.palette {
                if !r.is_none() {
                    let groups = &b.def.palette.as_ref().unwrap().groups;
                    assert!(
                        groups.contains(&r.group.0),
                        "{name} {} palette {}",
                        b.def.label,
                        r.group
                    );
                }
            }
        }
        // No edits: the patch set is empty, so a save would be a pass-through.
        assert!(s.changes().is_empty());
        checked += 1;
    }
    assert!(checked > 0);
    eprintln!(
        "{checked} scenarios checked; {outside} of {positions} positions outside the BSP bounds (+10)"
    );
    // Some placements legitimately sit outside the drawn BSP (sky scenery,
    // objects beyond the playable area); nearly all must be inside.
    assert!(
        outside * 100 <= positions,
        "{outside} of {positions} outside"
    );
}

/// The matcher `0x0015a090` as read (docs/formats/rules/notes/2026-11-23-item-game-types.md).
#[test]
fn game_type_matcher_follows_the_engine_routine() {
    use layout::game_types::{ENGINE_CODES, first_match, slot_matches};
    // A slot names an engine's code, the two flag codes stand for each
    // other, 12 is every engine and 13 and 14 every engine but 1 and 9.
    for code in ENGINE_CODES {
        let flag = code == 1 || code == 9;
        for slot in -1..=15i16 {
            let want = i32::from(slot) == code
                || (flag && (slot == 1 || slot == 9))
                || slot == 12
                || (!flag && (slot == 13 || slot == 14));
            assert_eq!(slot_matches(slot, Some(code)), want, "{slot} {code}");
        }
    }
    assert!(slot_matches(9, Some(1)) && slot_matches(1, Some(9)));
    assert!(!slot_matches(13, Some(9)) && slot_matches(14, Some(2)));
    // King of the Hill's code is 0, so a slot of 4 matches nothing.
    assert!(slot_matches(0, Some(0)));
    assert!(ENGINE_CODES.iter().all(|&c| !slot_matches(4, Some(c))));
    // With no engine object only a slot of 0 matches, 12 included.
    assert!(slot_matches(0, None));
    assert!(!slot_matches(12, None) && !slot_matches(2, None));
    // The first matching slot wins; none leaves the entry out.
    assert_eq!(first_match(&[3, 12, 2, 0], Some(2)), Some(1));
    assert_eq!(first_match(&[0, 0, 0, 0], Some(2)), None);
    assert_eq!(first_match(&[2, 0, 0, 0], None), Some(1));
    assert_eq!(first_match(&[], Some(2)), None);
}

#[test]
fn item_game_type_slots_are_the_typed_fields() {
    use layout::game_types::{ITEM_SLOTS, SLOT_COUNT, item_slots};
    let kind = BlockKind::NetgameEquipment;
    let mut s = read(fixture());
    for (k, v) in [12i64, 2, 13, 0].into_iter().enumerate() {
        s.set(kind, 0, &format!("game type {}", k + 1), Value::Int(v))
            .unwrap();
    }
    let entry = s.block(kind).entry(0).unwrap();
    assert_eq!(item_slots(entry), Some([12, 2, 13, 0]));
    assert_eq!(item_slots(&entry[..ITEM_SLOTS as usize + 7]), None);
    let def = layout::block(kind);
    for k in 0..SLOT_COUNT {
        let f = def.field(&format!("game type {}", k + 1)).unwrap();
        assert_eq!(f.offset, ITEM_SLOTS + 2 * k as u32);
        assert_eq!(f.ty, layout::FieldType::I16);
    }
}

/// The D1 census (docs/extensions/forge/forge-map-variants.md, "Slices"): every
/// multiplayer scenario on the owner's disc (`H2_DISC`, else
/// `disc/halo2.iso`), read-only. Each netgame equipment slot must lie in
/// the matcher's range and each respawn mode in the tick's; the counts
/// say how the retail maps use them. Starting locations' bytes from
/// `+0x12` to `+0x2a` have no engine reader; their values are printed,
/// not checked.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_item_game_types_and_respawn_modes_census() {
    use layout::game_types::{ENGINE_CODES, MAX, SLOT_COUNT, first_match, item_slots};
    use std::collections::BTreeMap;
    let maps = MapSource::disc_maps(&disc_iso()).unwrap();
    let (mut checked, mut items) = (0, 0usize);
    let mut slot_values: BTreeMap<i16, usize> = BTreeMap::new();
    let mut slot_sets: BTreeMap<[i16; SLOT_COUNT], usize> = BTreeMap::new();
    let mut modes: BTreeMap<i64, usize> = BTreeMap::new();
    let mut per_engine: BTreeMap<i32, usize> = BTreeMap::new();
    let mut in_no_engine = 0usize;
    let mut never = 0usize;
    let mut start_words: BTreeMap<(usize, i16), usize> = BTreeMap::new();
    let mut starts = 0usize;
    for (name, source) in maps {
        let mut m = source.open().unwrap();
        if m.header().cache_type != map::CacheType::Multiplayer {
            continue;
        }
        let s = Scenario::read(&mut m).unwrap_or_else(|e| panic!("{name}: {e}"));
        let kind = BlockKind::NetgameEquipment;
        let block = s.block(kind);
        let mut line = BTreeMap::new();
        for i in 0..block.len() {
            let slots = item_slots(block.entry(i).unwrap()).unwrap();
            for (k, &v) in slots.iter().enumerate() {
                assert!(
                    (0..=MAX).contains(&v),
                    "{name} netgame equipment {i} game type {}: {v}",
                    k + 1
                );
                *slot_values.entry(v).or_default() += 1;
            }
            *slot_sets.entry(slots).or_default() += 1;
            let mode = s.get(kind, i, "respawn mode").unwrap().as_int().unwrap();
            assert!(
                i16::try_from(mode).is_ok_and(|m| layout::RESPAWN_MODES.contains(&m)),
                "{name} netgame equipment {i} respawn mode: {mode}"
            );
            *modes.entry(mode).or_default() += 1;
            let mut any = false;
            for code in ENGINE_CODES {
                if first_match(&slots, Some(code)).is_some() {
                    *per_engine.entry(code).or_default() += 1;
                    *line.entry(code).or_insert(0usize) += 1;
                    any = true;
                }
            }
            if first_match(&slots, None).is_some() {
                in_no_engine += 1;
            }
            if !any {
                never += 1;
            }
            items += 1;
        }
        eprintln!(
            "{name}: {} items; in a game per engine code {line:?}",
            block.len()
        );
        let starting = s.block(BlockKind::StartingLocations);
        for i in 0..starting.len() {
            let e = starting.entry(i).unwrap();
            for at in (0x12..=0x2a).step_by(2) {
                let v = i16::from_le_bytes([e[at], e[at + 1]]);
                *start_words.entry((at, v)).or_default() += 1;
            }
            starts += 1;
        }
        checked += 1;
    }
    assert!(checked > 0);
    eprintln!("{checked} multiplayer scenarios, {items} netgame equipment entries");
    eprintln!("slot values (value: slots): {slot_values:?}");
    eprintln!("respawn modes (mode: entries): {modes:?}");
    eprintln!("entries in a game per engine code: {per_engine:?}");
    eprintln!("entries with no engine object: {in_no_engine}; in no engine's game: {never}");
    let mut sets: Vec<_> = slot_sets.into_iter().collect();
    sets.sort_by_key(|s| std::cmp::Reverse(s.1));
    eprintln!("slot sets, most used first: {sets:?}");
    eprintln!("{starts} starting locations; (offset, value): count");
    for ((at, v), n) in start_words {
        eprintln!("  +{at:#04x} {v}: {n}");
    }
}

fn names(s: &Scenario) -> Vec<(i16, i16)> {
    (0..s.names.len())
        .map(|n| s.names.target(n).unwrap())
        .collect()
}

#[test]
fn object_names_read_their_text() {
    let mut b = fixture();
    b[sfile(NAMES_AT + 0x24)..sfile(NAMES_AT + 0x24) + 6].copy_from_slice(b"crate\0");
    let s = read(b);
    assert_eq!(
        (0..4).map(|n| s.names.name(n)).collect::<Vec<_>>(),
        [Some("nm"), Some("crate"), Some("nm"), None]
    );
}

#[test]
fn remove_swaps_the_last_entry_in_and_repoints_names() {
    let src = fixture();
    let mut s = read(src.clone());
    let w = |s: &Scenario, i| s.block(BlockKind::Weapons).entry(i).unwrap().to_vec();
    let (w0, w1) = (w(&s, 0), w(&s, 1));
    let removed = s.remove(BlockKind::Weapons, 0).unwrap();
    assert_eq!(removed.entry, w0);
    assert_eq!(s.block(BlockKind::Weapons).len(), 1);
    assert_eq!(w(&s, 0), w1);
    // The name of weapon 1 follows it to slot 0; weapon 0's names nothing;
    // the scenery name (another type) is untouched.
    assert_eq!(names(&s), vec![(2, 0), (6, 0), (2, -1)]);

    let out = write(&src, &s);
    let d = diff(&src, &out);
    let slot0 = sfile(WEAPONS_AT);
    let count = sfile(0x90);
    let n0 = sfile(NAMES_AT);
    for &(lo, hi) in &d {
        let inside = |a: usize, b: usize| lo >= a && hi <= b;
        assert!(
            inside(slot0, slot0 + 0x54)
                || inside(count, count + 4)
                || inside(n0, n0 + 3 * 0x24)
                || inside(0x2d0, 0x2d4),
            "{lo:#x}..{hi:#x}"
        );
    }
    // The old tail slot is left as dead data.
    let tail = sfile(WEAPONS_AT + 0x54);
    assert_eq!(out[tail..tail + 0x54], src[tail..tail + 0x54]);
    let mut m = open(out.clone());
    m.validate_checksum().unwrap();
    let again = Scenario::read(&mut m).unwrap();
    assert_eq!(again.block(BlockKind::Weapons).len(), 1);
    assert_eq!(again.block(BlockKind::Weapons).entry(0).unwrap(), &w1[..]);
    assert_eq!(names(&again), vec![(2, 0), (6, 0), (2, -1)]);

    // Undo restores the count, both slots and the names exactly.
    s.unremove(&removed).unwrap();
    assert_eq!((w(&s, 0), w(&s, 1)), (w0, w1));
    assert_eq!(names(&s), vec![(2, 1), (6, 0), (2, 0)]);
    assert!(s.changes().is_empty());
}

#[test]
fn removing_the_last_entry_and_every_block_kind() {
    let src = fixture();
    let mut s = read(src.clone());
    let r = s.remove(BlockKind::Weapons, 1).unwrap();
    assert_eq!(s.block(BlockKind::Weapons).len(), 1);
    // Weapon 1's name now names nothing; weapon 0's is unchanged.
    assert_eq!(names(&s), vec![(2, -1), (6, 0), (2, 0)]);
    // Only the count and the name change: slot 0 is untouched.
    let c = s.changes();
    assert_eq!(c.patches.len(), 2, "{c:x?}");
    s.unremove(&r).unwrap();
    assert!(s.changes().is_empty());
    for b in &read(src.clone()).blocks {
        let kind = b.def.kind;
        assert!(s.remove_refusal(kind).is_none(), "{kind:?}");
        if b.is_empty() {
            assert!(matches!(s.remove(kind, 0), Err(Error::NoEntry(..))));
            continue;
        }
        let before = s.clone();
        let r = s.remove(kind, 0).unwrap();
        assert_eq!(s.block(kind).len(), b.len() - 1);
        let out = write(&src, &s);
        assert_eq!(read(out).block(kind).len(), b.len() - 1, "{kind:?}");
        s.unremove(&r).unwrap();
        assert_eq!(s.changes(), before.changes());
    }
}

#[test]
fn remove_and_add_through_history_undo_exactly() {
    let src = fixture();
    let mut s = read(src.clone());
    let mut h = History::default();
    let w1 = s.block(BlockKind::Weapons).entry(1).unwrap().to_vec();
    h.apply(&mut s, Command::remove(BlockKind::Weapons, 0))
        .unwrap();
    // Adding back in place needs no growth: same count, slot 1 rewritten.
    let e = s
        .new_entry(BlockKind::Weapons, Some(0), Some([7.0, 8.0, 9.0]))
        .unwrap();
    h.apply(&mut s, Command::add(BlockKind::Weapons, e.clone()))
        .unwrap();
    assert_eq!(s.block(BlockKind::Weapons).len(), 2);
    let c = s.changes();
    assert!(c.grown.is_empty());
    assert!(
        !c.patches
            .iter()
            .any(|(a, _)| *a == META + (SCNR + 0x90) as u32)
    );
    assert_eq!(
        s.get(BlockKind::Weapons, 1, "position").unwrap(),
        Value::Vec3([7.0, 8.0, 9.0])
    );
    // A copy keeps every other byte of its source entry.
    assert_eq!(e[..8], w1[..8]);
    assert_eq!(e[0x14..], w1[0x14..]);
    let out = write(&src, &s);
    assert_eq!(read(out).block(BlockKind::Weapons).len(), 2);
    assert_eq!(h.undo(&mut s).unwrap().as_deref(), Some("add Weapons"));
    assert_eq!(s.block(BlockKind::Weapons).len(), 1);
    h.undo(&mut s).unwrap();
    assert!(s.changes().is_empty());
    assert_eq!(names(&s), vec![(2, 1), (6, 0), (2, 0)]);
    h.redo(&mut s).unwrap();
    h.redo(&mut s).unwrap();
    assert_eq!(s.changes(), c);
    // A command that fails part-way is rolled back.
    let before = s.clone().changes();
    let bad = Command {
        label: "bad".into(),
        ops: vec![
            Op::Remove {
                block: BlockKind::Weapons,
                index: 0,
            },
            Op::Remove {
                block: BlockKind::Weapons,
                index: 5,
            },
        ],
        merge: None,
    };
    assert!(h.apply(&mut s, bad).is_err());
    assert_eq!(s.changes(), before);
    assert_eq!(s.block(BlockKind::Weapons).len(), 2);
}

#[test]
fn new_entries_and_add_limits() {
    let mut s = read(fixture());
    // Zeroed, with the palette's first item and no name.
    let e = s
        .new_entry(BlockKind::Weapons, None, Some([1.0, 2.0, 3.0]))
        .unwrap();
    assert_eq!(e.len(), 0x54);
    assert_eq!(&e[..4], &[0, 0, 0xff, 0xff]);
    assert_eq!(f32::from_le_bytes(e[0xc..0x10].try_into().unwrap()), 2.0);
    assert!(e[0x14..].iter().all(|&b| b == 0));
    // No palette: -1.
    let e = s.new_entry(BlockKind::Vehicles, None, None).unwrap();
    assert_eq!(&e[..2], &[0xff, 0xff]);
    // Blocks without a palette or name start zeroed.
    let e = s.new_entry(BlockKind::NetgameFlags, None, None).unwrap();
    assert!(e.iter().all(|&b| b == 0));
    assert!(s.new_entry(BlockKind::Weapons, Some(9), None).is_err());
    assert!(
        s.new_entry(BlockKind::Weapons, None, Some([f32::NAN, 0.0, 0.0]))
            .is_err()
    );
    // Wrong length.
    assert!(s.add(BlockKind::Weapons, vec![0; 4]).is_err());
    // The engine's entry limit: `Limits::ENGINE`'s netgame equipment
    // entries, past retail's 100 (Ice Fields needs 130).
    let limit = map::limits::Limits::ENGINE.netgame_equipment;
    let e = s
        .new_entry(BlockKind::NetgameEquipment, Some(0), None)
        .unwrap();
    for _ in 1..130 {
        s.add(BlockKind::NetgameEquipment, e.clone()).unwrap();
    }
    assert!(s.add_refusal(BlockKind::NetgameEquipment).is_none(), "130 entries fit");
    for _ in 130..limit {
        s.add(BlockKind::NetgameEquipment, e.clone()).unwrap();
    }
    assert_eq!(s.block(BlockKind::NetgameEquipment).len(), limit);
    assert!(s.add_refusal(BlockKind::NetgameEquipment).is_some());
    // The refusal names the full block and its limit.
    match s.add(BlockKind::NetgameEquipment, e) {
        Err(e @ Error::Declined(_)) => assert_eq!(
            e.to_string(),
            "refused: the Netgame equipment block is at the engine's entry limit (255 entries)"
        ),
        x => panic!("{x:?}"),
    }
    // unadd only takes back the entry that is last.
    assert!(s.unadd(BlockKind::Weapons, &[0; 0x54]).is_err());
}

/// New string IDs save after the map's own, with the patches that use them.
#[test]
fn new_string_ids_save_with_the_patches_that_use_them() {
    let src = fixture();
    let n = open(src.clone()).strings().len();
    let mut s = read(src.clone());
    let id = (5u32 << 24) | n as u32;
    let weap = META + 0x1100;
    s.set_tag_strings(vec!["fresh".into()]);
    s.set_tag_patches(vec![(weap + 4, id.to_le_bytes().to_vec())])
        .unwrap();
    assert_eq!(s.changes().strings, ["fresh"]);
    let out = write(&src, &s);
    let mut m = open(out.clone());
    m.validate_checksum().unwrap();
    assert_eq!(m.strings().len(), n + 1);
    assert_eq!(m.strings()[n].as_deref(), Some("fresh"));
    let at = META_FILE + 0x1100 + 4;
    assert_eq!(out[at..at + 4], id.to_le_bytes());
    // A string the map has, or a wrong index, is refused at save.
    let have = open(src.clone()).strings().iter().flatten().next().cloned();
    if let Some(have) = have {
        s.set_tag_strings(vec![have]);
        let mut o = Cursor::new(Vec::new());
        assert!(save::write_patched(&mut open(src.clone()), &s, &mut o).is_err());
    }
}

/// Another tag's grown block (the tag editor's) is appended like the
/// scenario's, and only its pair changes in the source bytes.
#[test]
fn another_tags_grown_block_is_appended_and_repointed() {
    let src = fixture_at_end();
    let mut s = read(src.clone());
    // A pair in the weapon tag's payload (slot 2, at metadata +0x1100).
    let pair = META + 0x1100 + 0x10;
    let bytes: Vec<u8> = (0..0x30).collect();
    let g = crate::TagGrown {
        root: pair,
        count: 3,
        bytes: bytes.clone(),
    };
    // Its pair may not also be patched, and the scenario's bytes are its own.
    s.set_tag_patches(vec![(pair + 4, vec![1])]).unwrap();
    assert!(s.set_tag_grown(vec![g.clone()]).is_err());
    s.set_tag_patches(vec![(pair + 0x20, vec![9])]).unwrap();
    let scnr = crate::TagGrown {
        root: META + SCNR as u32 + 0x10,
        ..g.clone()
    };
    assert!(matches!(
        s.set_tag_grown(vec![scnr]),
        Err(Error::Refused(_))
    ));
    s.set_tag_grown(vec![g]).unwrap();
    assert_eq!(s.changes().tag_grown.len(), 1);
    let out = write(&src, &s);
    assert_eq!(out.len(), src.len() + 0x1000);
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let root = META_FILE + 0x1100 + 0x10;
    let patched = META_FILE + 0x1100 + 0x30;
    for (lo, hi) in diff(&src, &out[..src.len()]) {
        let ok = [
            (8, 12),
            (0x18, 0x20),
            (0x2d0, 0x2d4),
            (root, root + 8),
            (patched, patched + 1),
        ]
        .iter()
        .any(|&(a, b)| lo >= a && hi <= b);
        assert!(ok, "{lo:#x}..{hi:#x}");
    }
    assert_eq!(word(&out, root), 3);
    assert_eq!(word(&out, root + 4), META + 0x2000);
    assert_eq!(&out[src.len()..src.len() + 0x30], &bytes[..]);
    open(out).validate_checksum().unwrap();
}

#[test]
fn the_recordings_blocks_writes_save_with_the_scenario() {
    let src = fixture_at_end();
    let mut s = read(src.clone());
    let base = META + SCNR as u32;
    let root = base + 0xf00;
    let g = crate::TagGrown {
        root,
        count: 3,
        bytes: vec![1, 2, 3],
    };
    // A pair outside the scenario's payload, one that is also patched, and
    // a grown stream with nothing in it are refused.
    let elsewhere = crate::TagGrown {
        root: META + 0x1100,
        ..g.clone()
    };
    assert!(s.set_recording_changes(vec![], vec![elsewhere]).is_err());
    assert!(
        s.set_recording_changes(vec![(root + 4, vec![0])], vec![g.clone()])
            .is_err()
    );
    let empty = crate::TagGrown {
        bytes: vec![],
        ..g.clone()
    };
    assert!(s.set_recording_changes(vec![], vec![empty]).is_err());
    assert!(!s.is_modified() && s.changes().is_empty());

    s.set_recording_changes(vec![(base + 0xf40, vec![7, 8])], vec![g])
        .unwrap();
    let c = s.changes();
    assert!(c.patches.contains(&(base + 0xf40, vec![7, 8])));
    assert_eq!(c.tag_grown.len(), 1);
    let out = write(&src, &s);
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(&out[sfile(0xf40)..sfile(0xf40) + 2], [7, 8]);
    assert_eq!(word(&out, sfile(0xf00)), 3);
    let at = word(&out, sfile(0xf04));
    assert!(at > META);
    assert_eq!(&out[src.len()..src.len() + 3], [1, 2, 3]);
    open(out).validate_checksum().unwrap();
}

#[test]
fn the_cutscene_blocks_writes_save_with_the_scenario() {
    let src = fixture_at_end();
    let mut s = read(src.clone());
    let base = META + SCNR as u32;
    assert!(s.set_cinematic_changes(vec![(base + 0xf40, vec![])]).is_err());
    assert!(!s.is_modified() && s.changes().is_empty() && s.cinematic_changes().is_empty());
    s.set_cinematic_changes(vec![(base + 0xf40, vec![7, 8]), (base + 0xf80, vec![9])])
        .unwrap();
    let c = s.changes();
    assert!(c.patches.contains(&(base + 0xf40, vec![7, 8])));
    assert!(c.patches.contains(&(base + 0xf80, vec![9])));
    let out = write(&src, &s);
    assert_eq!(&out[sfile(0xf40)..sfile(0xf40) + 2], [7, 8]);
    assert_eq!(out[sfile(0xf80)], 9);
    open(out).validate_checksum().unwrap();
    // The writes are all of them, not a delta: none takes them back.
    s.set_cinematic_changes(Vec::new()).unwrap();
    assert!(s.changes().is_empty());
}

#[test]
fn the_script_tables_writes_save_with_the_scenario() {
    let src = fixture_at_end();
    let mut s = read(src.clone());
    let base = META + SCNR as u32;
    let root = base + 0xf20;
    let g = crate::TagGrown {
        root,
        count: 2,
        bytes: vec![9; 8],
    };
    // A pair outside the payload, one that is also patched and an empty
    // table are refused, and nothing is written.
    let elsewhere = crate::TagGrown {
        root: META + 0x1100,
        ..g.clone()
    };
    assert!(s.set_script_changes(vec![], vec![elsewhere]).is_err());
    assert!(
        s.set_script_changes(vec![(root + 4, vec![0])], vec![g.clone()])
            .is_err()
    );
    let empty = crate::TagGrown {
        bytes: vec![],
        ..g.clone()
    };
    assert!(s.set_script_changes(vec![], vec![empty]).is_err());
    assert!(!s.is_modified() && s.changes().is_empty());

    s.set_script_changes(vec![(base + 0xf40, vec![7, 8])], vec![g])
        .unwrap();
    let c = s.changes();
    assert!(c.patches.contains(&(base + 0xf40, vec![7, 8])));
    assert_eq!(c.tag_grown.len(), 1);
    assert_eq!(s.script_changes().1.len(), 1);
    let out = write(&src, &s);
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(&out[sfile(0xf40)..sfile(0xf40) + 2], [7, 8]);
    assert_eq!(word(&out, sfile(0xf20)), 2);
    assert!(word(&out, sfile(0xf24)) > META);
    assert_eq!(&out[src.len()..src.len() + 8], [9; 8]);
    open(out).validate_checksum().unwrap();
}

#[test]
fn a_grown_block_is_appended_and_nothing_else_moves() {
    let src = fixture_at_end();
    let mut s = read(src.clone());
    let e = s
        .new_entry(BlockKind::NetgameEquipment, Some(0), Some([4.0, 5.0, 6.0]))
        .unwrap();
    s.add(BlockKind::NetgameEquipment, e.clone()).unwrap();
    let c = s.changes();
    assert_eq!(c.grown.len(), 1);
    assert_eq!(c.grown[0].count, 2);
    let out = write(&src, &s);
    // The region, the total and the file grow by one page.
    assert_eq!(out.len(), src.len() + 0x1000);
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(word(&out, 8), word(&src, 8) + 0x1000);
    assert_eq!(word(&out, 0x18), word(&src, 0x18) + 0x1000);
    assert_eq!(word(&out, 0x1c), word(&src, 0x1c) + 0x1000);
    // Every source byte is unchanged except those header fields, the
    // checksum and the block's (count, address) pair.
    let root = sfile(0x120);
    for (lo, hi) in diff(&src, &out[..src.len()]) {
        let ok = [(8, 12), (0x18, 0x20), (0x2d0, 0x2d4), (root, root + 8)]
            .iter()
            .any(|&(a, b)| lo >= a && hi <= b);
        assert!(ok, "{lo:#x}..{hi:#x}");
    }
    // The new copy starts right after the old region's end.
    let end = META + 0x2000;
    assert_eq!(word(&out, root), 2);
    assert_eq!(word(&out, root + 4), end);
    let old = &src[sfile(NETGAME_AT)..sfile(NETGAME_AT) + 0x90];
    assert_eq!(&out[src.len()..src.len() + 0x90], old);
    assert_eq!(&out[src.len() + 0x90..src.len() + 0x120], &e[..]);
    assert!(out[src.len() + 0x120..].iter().all(|&b| b == 0));
    let mut m = open(out.clone());
    m.validate_checksum().unwrap();
    let mut again = Scenario::read(&mut m).unwrap();
    let b = again.block(BlockKind::NetgameEquipment);
    assert_eq!((b.len(), b.address), (2, end));
    assert_eq!(
        again
            .get(BlockKind::NetgameEquipment, 1, "position")
            .unwrap(),
        Value::Vec3([4.0, 5.0, 6.0])
    );
    // The re-read map edits its grown block in place.
    again
        .set(
            BlockKind::NetgameEquipment,
            1,
            "respawn time",
            Value::Int(5),
        )
        .unwrap();
    let out2 = write(&out, &again);
    assert_eq!(out2.len(), out.len());
    let d = diff(&out, &out2);
    let field = src.len() + 0x90 + 0xe;
    assert!(covers(&d, field, field + 2), "{d:x?}");
    // Undoing the add needs no growth again.
    s.unadd(BlockKind::NetgameEquipment, &e).unwrap();
    assert_eq!(write(&src, &s), src);
}

#[test]
fn growth_is_refused_when_the_metadata_does_not_end_the_file() {
    let src = fixture();
    let mut s = read(src.clone());
    let e = s.new_entry(BlockKind::NetgameFlags, Some(0), None).unwrap();
    s.add(BlockKind::NetgameFlags, e).unwrap();
    let mut out = Cursor::new(Vec::new());
    assert!(save::write_patched(&mut open(src), &s, &mut out).is_err());
    // A block inside another tag is refused on read.
    let mut b = fixture_at_end();
    put(&mut b, sfile(0x11c), META + 0x1100);
    assert!(Scenario::read(&mut open(b)).is_err());
    // A block between tags, in bytes none owns, reads: a grown block that
    // tags added by a later rebuild follow.
    let mut b = fixture_at_end();
    let flags = Scenario::read(&mut open(b.clone()))
        .unwrap()
        .block(BlockKind::NetgameFlags)
        .clone();
    let len = flags.len() * flags.entry(0).unwrap().len();
    assert!(0x1110 + len <= 0x1200, "{len:#x}");
    b.copy_within(sfile(FLAGS_AT)..sfile(FLAGS_AT) + len, META_FILE + 0x1110);
    put(&mut b, sfile(0x11c), META + 0x1110);
    let s = Scenario::read(&mut open(b)).unwrap();
    assert_eq!(s.block(BlockKind::NetgameFlags).entry(0), flags.entry(0));
}

/// A session over the fixture whose header `+0x1c` is `meta` (so the map
/// starts with that much of its type's tag memory used).
fn session_with_tag_memory_used(name: &str, meta: Option<u32>) -> (crate::Session, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("scenario-edit-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fixture.map");
    let mut b = fixture_at_end();
    if let Some(m) = meta {
        put(&mut b, 0x1c, m);
    }
    std::fs::write(&path, b).unwrap();
    let mut ed = crate::Session::new();
    ed.open(MapSource::file(&path)).unwrap();
    (ed, dir)
}

#[test]
fn a_full_block_grows_within_the_tag_memory_by_default() {
    let (mut ed, dir) = session_with_tag_memory_used("grow-room", None);
    assert!(ed.allow_growth());
    let room = ed.growth_room().expect("the fixture's cache type has a limit");
    assert!(room > 0x100000, "{room}");
    let capacity = ed.scenario().unwrap().block(BlockKind::Weapons).capacity();
    // Fill the block, then go one past its source: it grows.
    while ed.scenario().unwrap().block(BlockKind::Weapons).len() < capacity {
        ed.add_entry(BlockKind::Weapons, Some(0)).unwrap();
    }
    assert_eq!(ed.add_refusal(BlockKind::Weapons), None);
    ed.add_entry(BlockKind::Weapons, Some(0)).unwrap();
    assert_eq!(ed.scenario().unwrap().block(BlockKind::Weapons).len(), capacity + 1);
    let used = ed.tag_memory().unwrap();
    assert_eq!(used.appended, 0x1000, "one page appended for the copy");
    assert_eq!(used.room(), room - 0x1000);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn growing_is_refused_only_past_the_tag_memory() {
    let limit = map::writer::max_metadata_size(map::CacheType::Multiplayer).unwrap();
    // Room for less than the copy of the block, and not a page more.
    let (mut ed, dir) = session_with_tag_memory_used("grow-out", Some(limit - 0x10));
    let room = ed.growth_room().unwrap();
    assert_eq!(room, 0x10);
    let capacity = ed.scenario().unwrap().block(BlockKind::Weapons).capacity();
    while ed.scenario().unwrap().block(BlockKind::Weapons).len() < capacity {
        ed.add_entry(BlockKind::Weapons, Some(0)).unwrap();
    }
    // Within the source size nothing is needed; past it, the copy does not fit.
    assert_eq!(ed.add_refusal(BlockKind::Weapons), Some(crate::session::GROWTH_REFUSAL));
    let err = ed.add_entry(BlockKind::Weapons, Some(0)).unwrap_err();
    assert_eq!(err.to_string(), format!("refused: {}", crate::session::GROWTH_REFUSAL));
    assert_eq!(ed.scenario().unwrap().block(BlockKind::Weapons).len(), capacity);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn panel_delete_and_duplicate() {
    let dir = std::env::temp_dir().join(format!("scenario-edit-panel-ar-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fixture.map");
    std::fs::write(&path, fixture_at_end()).unwrap();
    let mut ed = crate::Session::new();
    ed.open(MapSource::file(&path)).unwrap();
    // With growing turned off, full blocks refuse to grow.
    ed.set_allow_growth(false);
    assert_eq!(
        ed.add_refusal(BlockKind::Weapons),
        Some(crate::session::GROWTH_OFF)
    );
    assert!(ed.add_entry(BlockKind::Weapons, Some(0)).is_err());
    ed.remove_entry(BlockKind::Weapons, 0).unwrap();
    assert_eq!(ed.selected(), Some((BlockKind::Weapons, 0)));
    assert!(ed.is_dirty());
    // Room in place again: a duplicate fits without growth.
    assert_eq!(ed.add_refusal(BlockKind::Weapons), None);
    assert_eq!(ed.add_entry(BlockKind::Weapons, Some(0)).unwrap(), 1);
    assert_eq!(ed.selected(), Some((BlockKind::Weapons, 1)));
    ed.set_allow_growth(true);
    assert_eq!(ed.add_entry(BlockKind::Weapons, None).unwrap(), 2);
    assert!(ed.undo());
    assert!(ed.undo());
    assert!(ed.undo());
    assert!(!ed.is_dirty());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// On the owner's disc: add a netgame equipment entry to a multiplayer map
/// (the block grows: appended to the metadata) and remove a weapon (in
/// place), save to `$TMPDIR`, and re-read the result with the `map`, `tags`
/// and scenario readers. Only the documented bytes may differ.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_add_and_remove_round_trip() {
    let iso = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/halo2.iso"))
        });
    let maps = MapSource::disc_maps(&iso).unwrap();
    let (mut checked, mut refused) = (0, 0);
    for (name, source) in maps {
        let mut m = source.open().unwrap();
        if m.header().cache_type != map::CacheType::Multiplayer {
            continue;
        }
        let src_len = m.storage_length() as usize;
        let mut s = Scenario::read(&mut m).unwrap();
        let kind = BlockKind::NetgameEquipment;
        let n = s.block(kind).len();
        let at = [1.0, 2.0, 3.0];
        let e = s.new_entry(kind, Some(0), Some(at)).unwrap();
        s.add(kind, e.clone()).unwrap();
        let weapons = s.block(BlockKind::Weapons).len();
        if weapons > 0 {
            s.remove(BlockKind::Weapons, 0).unwrap();
        }
        let changes = s.changes();
        assert_eq!(changes.grown.len(), 1, "{name}");
        let mut out = Cursor::new(Vec::new());
        let growth = changes.grown[0].bytes.len().div_ceil(0x1000) as u32 * 0x1000;
        let limit = map::writer::max_metadata_size(m.header().cache_type).unwrap();
        if m.header().meta_size + growth > limit {
            // The largest retail map of its type: growth is refused.
            assert!(save::write_patched(&mut m, &s, &mut out).is_err(), "{name}");
            eprintln!("{name}: growth refused at the bound, as expected");
            refused += 1;
            continue;
        }
        save::write_patched(&mut m, &s, &mut out).unwrap();
        let out = out.into_inner();
        assert_eq!(out.len() % 0x1000, src_len % 0x1000, "{name}");
        assert!(out.len() > src_len);
        // Every source byte is identical except the header sizes, the
        // checksum and the scenario patches.
        let src = m.read_file_range(0, src_len as u64).unwrap();
        let mut patched: Vec<(usize, usize)> = changes
            .patches
            .iter()
            .map(|(a, b)| {
                let f = m.file_offset(*a, b.len() as u32).unwrap() as usize;
                (f, f + b.len())
            })
            .collect();
        let root = m.file_offset(changes.grown[0].root, 8).unwrap() as usize;
        patched.extend([(8, 12), (0x18, 0x20), (0x2d0, 0x2d4), (root, root + 8)]);
        for (lo, hi) in diff(&src, &out[..src_len]) {
            assert!(
                patched.iter().any(|&(a, b)| lo >= a && hi <= b),
                "{name}: {lo:#x}..{hi:#x}"
            );
        }
        let mut again = Map::from_reader(Cursor::new(out)).unwrap();
        again.validate_checksum().unwrap();
        assert_eq!(
            again.header().meta_size - m.header().meta_size,
            again.header().tag_data_size - m.header().tag_data_size
        );
        let scnr = again.scenario().unwrap().id;
        tags::DecodedTag::read(&mut again, scnr).unwrap_or_else(|e| panic!("{name}: {e}"));
        let r = Scenario::read(&mut again).unwrap();
        assert_eq!(r.block(kind).len(), n + 1, "{name}");
        assert_eq!(r.block(kind).entry(n).unwrap(), &e[..]);
        assert_eq!(r.get(kind, n, "position").unwrap(), Value::Vec3(at));
        assert_eq!(r.block(BlockKind::Weapons).len(), weapons.saturating_sub(1));
        assert!(r.changes().is_empty());
        eprintln!(
            "{name}: +1 netgame equipment ({n} -> {}), -1 weapon, {} -> {} bytes",
            n + 1,
            src_len,
            again.storage_length()
        );
        checked += 1;
    }
    eprintln!("{checked} maps grown, {refused} refused at the bound");
    assert!(checked > 0);
}

// ---- Map packages -------------------------------------------------------

mod packages {
    use super::*;
    use crate::Session as ScenarioEditor;
    use crate::package::{self, PackageForm};
    use content::patch::Format;
    use content::{Library, Manifest, MapId};
    use content_hash::Sha256;
    use std::path::{Path, PathBuf};

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir()
                .join(format!("scenario-edit-pkg-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An editor over `bytes` saved as `<tmp>/lockout.map`, packages in
    /// `<tmp>/data/maps`.
    fn editor(t: &Temp, bytes: &[u8]) -> (ScenarioEditor, PathBuf) {
        let path = t.0.join("lockout.map");
        std::fs::write(&path, bytes).unwrap();
        let mut ed = ScenarioEditor::new();
        ed.set_data_root(t.0.join("data"));
        ed.open(MapSource::file(&path)).unwrap();
        assert_eq!(ed.map_name(), Some("lockout"));
        (ed, path)
    }

    fn form(dir: &str) -> PackageForm {
        PackageForm {
            name: "Lockout Moved".into(),
            author: "tester".into(),
            description: "a flag moved".into(),
            image: None,
            dir: dir.into(),
            activate: false,
            tool: None,
        }
    }

    fn move_flag(ed: &mut ScenarioEditor, x: f32) {
        ed.apply(Command::set(
            BlockKind::NetgameFlags,
            0,
            "position",
            Value::Vec3([x, 3.0, 3.0]),
        ))
        .unwrap();
    }

    /// The bytes the runtime would serve for `lockout`.
    fn served(maps: &Path, base: &[u8]) -> Vec<u8> {
        let mut lib = Library::open(maps);
        assert!(lib.take_notices().iter().all(|n| !n.contains("warning")));
        let r = lib.resolve("lockout", &mut &base[..]).unwrap().unwrap();
        r.read_all(&mut &base[..]).unwrap()
    }

    fn current(ed: &ScenarioEditor, base: &MapSource) -> Vec<u8> {
        write(&base.read_base().unwrap(), ed.scenario().unwrap())
    }

    #[test]
    fn saved_package_resolves_to_the_edited_map() {
        let t = Temp::new("save");
        let src = fixture();
        let (mut ed, path) = editor(&t, &src);
        move_flag(&mut ed, 9.0);
        let edited = current(&ed, &MapSource::file(&path));
        // The writer leaves the checksum the resolver would write.
        let mut repaired = edited.clone();
        content::repair_checksum(&mut repaired);
        assert_eq!(repaired, edited);
        let saved = ed.save_package(&form("lockout-moved")).unwrap();
        assert!(!ed.is_dirty());
        assert_eq!(saved.format, Format::Ppf3);
        assert_eq!(ed.last_package().unwrap().1, saved.id);
        assert_eq!(ed.package_dir(), Some("lockout-moved"));
        let maps = ed.maps_dir();
        assert_eq!(served(&maps, &src), edited);
        // The manifest on disk.
        let text = std::fs::read_to_string(maps.join("lockout-moved/manifest.toml")).unwrap();
        let m = Manifest::from_toml(&text).unwrap();
        assert_eq!(m, saved.manifest);
        assert_eq!(m.package.name, "Lockout Moved");
        assert_eq!(m.package.author.as_deref(), Some("tester"));
        assert_eq!(m.package.description.as_deref(), Some("a flag moved"));
        assert_eq!(m.package.image, None);
        assert_eq!(m.base.map, "lockout");
        assert_eq!(m.base.sha256, Some(Sha256::of(&src)));
        assert!(!m.base.derived);
        assert_eq!(m.patches.len(), 1);
        assert!(m.packs.is_empty());
        let layer = &m.patches[0];
        let patch = std::fs::read(maps.join("lockout-moved").join(&layer.file)).unwrap();
        assert_eq!(Sha256::of(&patch), layer.sha256);
        assert_eq!(
            layer.file,
            format!("lockout-{}.ppf", &layer.sha256.to_string()[..8])
        );
        // No structure BSPs in the fixture: the hash of no bytes.
        assert_eq!(m.result.as_ref().unwrap().geometry, Some(Sha256::of(b"")));
        assert_eq!(saved.id, MapId::of(&m));
        // Only the edit and the checksum are in the patch: small.
        assert!(saved.patch_len < 60 + 2 * (9 + 12), "{}", saved.patch_len);
        // The same edit saved elsewhere has the same MapId; the source map
        // is untouched.
        let again = ed.save_package(&form("lockout-copy")).unwrap();
        assert_eq!(again.id, saved.id);
        assert_eq!(std::fs::read(&path).unwrap(), src);
        // Another directory that exists is not replaced.
        assert!(ed.save_package(&form("lockout-moved")).is_err());
    }

    #[test]
    fn reopen_edit_and_save_again_keeps_one_layer() {
        let t = Temp::new("reopen");
        let src = fixture();
        let (mut ed, path) = editor(&t, &src);
        move_flag(&mut ed, 9.0);
        let first = ed.save_package(&form("lockout-moved")).unwrap();
        // Open the plain map again, then the package over it.
        ed.open(MapSource::file(&path)).unwrap();
        assert_eq!(ed.packages().len(), 1);
        let id = ed.open_package("lockout-moved").unwrap();
        assert_eq!(id, first.id);
        assert!(!ed.is_dirty() && !ed.can_undo());
        let s = ed.scenario().unwrap();
        assert_eq!(
            s.get(BlockKind::NetgameFlags, 0, "position").unwrap(),
            Value::Vec3([9.0, 3.0, 3.0])
        );
        // The form starts from the package.
        let f = ed.form_defaults();
        assert_eq!(
            (f.name.as_str(), f.dir.as_str()),
            ("Lockout Moved", "lockout-moved")
        );
        // A second edit; opening another package over it is refused.
        ed.apply(Command::set(
            BlockKind::StartingLocations,
            1,
            "facing",
            Value::Float(2.5),
        ))
        .unwrap();
        assert!(matches!(
            ed.open_package("lockout-moved"),
            Err(Error::Refused(_))
        ));
        let mut base_ed = ScenarioEditor::new();
        base_ed.open(MapSource::file(&path)).unwrap();
        let second = ed.save_package(&f).unwrap();
        assert_ne!(second.id, first.id);
        let dir = ed.maps_dir().join("lockout-moved");
        let files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n != "manifest.toml")
            .collect();
        assert_eq!(files, [second.manifest.patches[0].file.clone()]);
        // base -> current, both edits.
        let got = served(&ed.maps_dir(), &src);
        let mut want = read(src.clone());
        want.set(
            BlockKind::NetgameFlags,
            0,
            "position",
            Value::Vec3([9.0, 3.0, 3.0]),
        )
        .unwrap();
        want.set(BlockKind::StartingLocations, 1, "facing", Value::Float(2.5))
            .unwrap();
        assert_eq!(got, write(&src, &want));
    }

    #[test]
    fn a_grown_block_saves_as_bps_and_reopens() {
        let t = Temp::new("grow");
        let src = fixture_at_end();
        let (mut ed, _) = editor(&t, &src);
        ed.set_allow_growth(true);
        let n = ed
            .scenario()
            .unwrap()
            .block(BlockKind::NetgameEquipment)
            .len();
        ed.add_entry(BlockKind::NetgameEquipment, Some(0)).unwrap();
        let mut f = form("lockout-more");
        f.activate = true;
        let saved = ed.save_package(&f).unwrap();
        assert_eq!(saved.format, Format::Bps);
        assert!(saved.manifest.patches[0].file.ends_with(".bps"));
        let maps = ed.maps_dir();
        let got = served(&maps, &src);
        assert_eq!(got.len(), src.len() + 0x1000);
        let mut m = Map::from_reader(Cursor::new(got.clone())).unwrap();
        m.validate_checksum().unwrap();
        assert_eq!(
            Scenario::read(&mut m)
                .unwrap()
                .block(BlockKind::NetgameEquipment)
                .len(),
            n + 1
        );
        // Reopen, edit the grown entry, save: still one BPS layer from the
        // base, and the result has both.
        ed.open_package("lockout-more").unwrap();
        ed.apply(Command::set(
            BlockKind::NetgameEquipment,
            n,
            "respawn time",
            Value::Int(7),
        ))
        .unwrap();
        let again = ed.save_package(&f).unwrap();
        assert_eq!(again.format, Format::Bps);
        let got2 = served(&maps, &src);
        assert_eq!(got2.len(), got.len());
        let r = Scenario::read(&mut Map::from_reader(Cursor::new(got2)).unwrap()).unwrap();
        assert_eq!(
            r.get(BlockKind::NetgameEquipment, n, "respawn time")
                .unwrap(),
            Value::Int(7)
        );
    }

    #[test]
    fn images_are_validated() {
        let t = Temp::new("image");
        let (mut ed, _) = editor(&t, &fixture());
        move_flag(&mut ed, 1.0);
        let img = t.0.join("shot.png");
        let mut f = form("lockout-img");
        f.image = Some(img.clone());
        std::fs::write(&img, b"GIF89a....").unwrap();
        assert!(
            ed.save_package(&f)
                .unwrap_err()
                .to_string()
                .contains("PNG or JPEG")
        );
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(512 * 1024 + 1, 0);
        std::fs::write(&img, &big).unwrap();
        assert!(
            ed.save_package(&f)
                .unwrap_err()
                .to_string()
                .contains("over")
        );
        f.image = Some(t.0.join("missing.png"));
        assert!(ed.save_package(&f).is_err());
        assert!(!ed.maps_dir().join("lockout-img").exists());
        assert!(ed.is_dirty(), "a refused save leaves the edits unsaved");
        let jpeg = t.0.join("shot.jpeg");
        std::fs::write(&jpeg, [0xff, 0xd8, 0xff, 0xe0, 1, 2]).unwrap();
        f.image = Some(jpeg);
        let saved = ed.save_package(&f).unwrap();
        assert_eq!(saved.manifest.package.image.as_deref(), Some("preview.jpg"));
        assert_eq!(
            std::fs::read(saved.dir.join("preview.jpg")).unwrap(),
            [0xff, 0xd8, 0xff, 0xe0, 1, 2]
        );
        // The image does not change the MapId.
        f.image = None;
        f.dir = "lockout-noimg".into();
        assert_eq!(ed.save_package(&f).unwrap().id, saved.id);
    }

    #[test]
    fn activation_picks_the_package() {
        let t = Temp::new("active");
        let src = fixture();
        let (mut ed, _) = editor(&t, &src);
        move_flag(&mut ed, 1.0);
        let mut a = form("lockout-a");
        a.activate = true;
        let first = ed.save_package(&a).unwrap();
        move_flag(&mut ed, 2.0);
        // Sorts last, so it would win by name, but is not active.
        let second = ed.save_package(&form("lockout-z")).unwrap();
        let maps = ed.maps_dir();
        let text = std::fs::read_to_string(maps.join(content::ACTIVE_FILE)).unwrap();
        assert_eq!(text.trim(), "lockout = \"lockout-a\"");
        let mut lib = Library::open(&maps);
        let r = lib.resolve("lockout", &mut &src[..]).unwrap().unwrap();
        assert_eq!(r.id, first.id);
        content::store::set_active(&maps, "lockout", None).unwrap();
        let mut lib = Library::open(&maps);
        assert_eq!(
            lib.resolve("lockout", &mut &src[..]).unwrap().unwrap().id,
            second.id
        );
    }

    #[test]
    fn form_checks_and_default_dirs() {
        assert_eq!(
            PackageForm::default_dir("lockout", "Snipers Only!"),
            "lockout-snipers-only"
        );
        assert_eq!(PackageForm::default_dir("lockout", "  "), "lockout-edit");
        assert!(PackageForm::default_dir("lockout", &"x".repeat(100)).len() <= 64);
        let t = Temp::new("form");
        // The fixture's checksum is not filled in; a real map's is.
        let mut src = fixture();
        content::repair_checksum(&mut src);
        let (mut ed, _) = editor(&t, &src);
        let mut f = form("lockout-x");
        f.name = " ".into();
        assert!(ed.save_package(&f).is_err());
        for dir in ["", "cache", "a b", "../x", ".x"] {
            let mut f = form(dir);
            f.name = "n".into();
            assert!(ed.save_package(&f).is_err(), "{dir:?}");
        }
        // An unedited map saves as an empty patch, identical when resolved.
        let saved = ed.save_package(&form("lockout-same")).unwrap();
        assert_eq!(saved.patch_len, 60);
        assert_eq!(served(&ed.maps_dir(), &src), src);
        assert!(package::packages_for(&ed.maps_dir(), "LOCKOUT").len() == 1);
        assert!(package::packages_for(&ed.maps_dir(), "midship").is_empty());
    }

    /// On the owner's disc: move a flag on a multiplayer map, save it as a
    /// package under `$TMPDIR`, resolve it as the runtime would over the
    /// disc's map, re-read the scenario, then reopen the package and save
    /// a second edit. Only the disc is read.
    #[test]
    #[ignore = "needs the owner's disc image"]
    fn disc_package_round_trip() {
        let iso = std::env::var_os("H2_DISC")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/halo2.iso"))
            });
        let t = Temp::new("disc");
        let maps = MapSource::disc_maps(&iso).unwrap();
        let (name, source) = maps
            .iter()
            .find(|(_, s)| {
                s.open()
                    .is_ok_and(|m| m.header().cache_type == map::CacheType::Multiplayer)
            })
            .cloned()
            .unwrap();
        let mut ed = ScenarioEditor::new();
        ed.set_data_root(t.0.join("data"));
        ed.open_named(source.clone(), &name).unwrap();
        let s = ed.scenario().unwrap();
        assert!(!s.block(BlockKind::NetgameFlags).is_empty(), "{name}");
        ed.apply(Command::set(
            BlockKind::NetgameFlags,
            0,
            "position",
            Value::Vec3([1.0, 2.0, 3.0]),
        ))
        .unwrap();
        let edited = package::edited_bytes(&source, ed.scenario().unwrap()).unwrap();
        let mut f = form(&PackageForm::default_dir(
            &name.to_ascii_lowercase(),
            "disc test",
        ));
        f.activate = true;
        let saved = ed.save_package(&f).unwrap();
        assert_eq!(saved.format, Format::Ppf3);
        let base = source.read_base().unwrap();
        let mut lib = Library::open(ed.maps_dir());
        let r = lib.resolve(&name, &mut &base[..]).unwrap().unwrap();
        assert_eq!(r.id, saved.id);
        let got = r.read_all(&mut &base[..]).unwrap();
        assert!(
            got == edited,
            "{name}: resolved bytes differ from the edited map"
        );
        let mut m = Map::from_reader(Cursor::new(got)).unwrap();
        m.validate_checksum().unwrap();
        let geometry = package::geometry_hash(&mut source.open().unwrap()).unwrap();
        assert_eq!(
            saved.manifest.result.as_ref().unwrap().geometry,
            Some(geometry)
        );
        let r = Scenario::read(&mut m).unwrap();
        assert_eq!(
            r.get(BlockKind::NetgameFlags, 0, "position").unwrap(),
            Value::Vec3([1.0, 2.0, 3.0])
        );
        ed.open_package(&f.dir).unwrap();
        ed.apply(Command::set(
            BlockKind::NetgameFlags,
            0,
            "facing",
            Value::Float(0.5),
        ))
        .unwrap();
        let second = ed.save_package(&f).unwrap();
        let mut lib = Library::open(ed.maps_dir());
        let r = lib.resolve(&name, &mut &base[..]).unwrap().unwrap();
        assert_eq!(r.id, second.id);
        let mut m = Map::from_reader(Cursor::new(r.read_all(&mut &base[..]).unwrap())).unwrap();
        let r = Scenario::read(&mut m).unwrap();
        assert_eq!(
            r.get(BlockKind::NetgameFlags, 0, "facing").unwrap(),
            Value::Float(0.5)
        );
        eprintln!(
            "{name}: package {} ({} bytes of PPF3), geometry unchanged",
            second.dir.display(),
            second.patch_len
        );
    }
}

// ---------- The sky ----------

#[test]
fn skies_are_read_from_the_scenario_root() {
    let address = 0x9000_0000u32;
    let mut b = vec![0u8; 0x40];
    put(&mut b, 0x8, 2);
    put(&mut b, 0xc, address + 0x20);
    for (k, id) in [0xe001_0002u32, 0xffff_ffff].into_iter().enumerate() {
        put(&mut b, 0x20 + 8 * k, FourCC(*b"sky ").as_u32());
        put(&mut b, 0x24 + 8 * k, id);
    }
    assert_eq!(
        crate::scene::skies_in(&b, address),
        [map::TagId(0xe001_0002), map::TagId::NULL]
    );
    // A block running off the payload, or a root too short, names none.
    put(&mut b, 0x8, 9);
    assert!(crate::scene::skies_in(&b, address).is_empty());
    assert!(crate::scene::skies_in(&b[..0xc], address).is_empty());
    // The invented map has no sky.
    let mut m = open(fixture());
    assert!(crate::scene::scenario_skies(&mut m).is_empty());
}

#[test]
fn the_sky_turns_with_the_camera_and_never_comes_nearer() {
    let a = Camera {
        target: [10.0, -4.0, 3.0],
        distance: 25.0,
        yaw: 0.7,
        pitch: 0.2,
        ..Camera::default()
    };
    let b = Camera {
        target: [-300.0, 80.0, 40.0],
        distance: 2.0,
        ..a
    };
    // Moving the eye leaves the sky where it was.
    assert_eq!(a.sky_view_proj(1.5), b.sky_view_proj(1.5));
    // What is straight ahead is in the middle of the view, however far.
    let f = a.forward();
    let m = a.sky_view_proj(1.5);
    let mut last = 0.0;
    for d in [1.0f32, 100.0, 1e5] {
        let c = geometry::transform(&m, [f[0] * d, f[1] * d, f[2] * d, 1.0]);
        let (x, y, z) = (c[0] / c[3], c[1] / c[3], c[2] / c[3]);
        assert!(x.abs() < 1e-4 && y.abs() < 1e-4, "{x} {y}");
        assert!(z > last && z < 1.0, "depth {z} after {last}");
        last = z;
    }
    // Turning moves it.
    let turned = Camera { yaw: 1.2, ..a };
    assert_ne!(turned.sky_view_proj(1.5), m);
}

/// A box of `half` round the origin, in one batch with texture 0.
#[cfg(feature = "native-preview")]
fn sky_box(half: f32) -> crate::scene::Mesh {
    sky_box_at(half, [0.5, 0.5])
}

/// [`sky_box`] with every vertex at texture coordinates `uv`.
#[cfg(feature = "native-preview")]
fn sky_box_at(half: f32, uv: [f32; 2]) -> crate::scene::Mesh {
    sky_box_look(half, uv, &crate::scene::Look::plain(Some(0)))
}

/// [`sky_box_at`] drawn with `look`.
#[cfg(feature = "native-preview")]
fn sky_box_look(half: f32, uv: [f32; 2], look: &crate::scene::Look) -> crate::scene::Mesh {
    let mut mesh = crate::scene::Mesh::default();
    push_sky_box(&mut mesh, half, uv, look, crate::scene::Blend::Opaque);
    mesh
}

/// Adds a box around the eye to `mesh`, drawn with `look` and `blend`.
#[cfg(feature = "native-preview")]
fn push_sky_box(
    mesh: &mut crate::scene::Mesh,
    half: f32,
    uv: [f32; 2],
    look: &crate::scene::Look,
    blend: crate::scene::Blend,
) {
    let mut part = geometry::WorldPart::default();
    for z in [-half, half] {
        for y in [-half, half] {
            for x in [-half, half] {
                part.positions.push([x, y, z]);
                part.normals.push([0.0, 0.0, 1.0]);
                part.uvs.push(uv);
            }
        }
    }
    // Two triangles per face, any winding: the sky is not culled.
    for [a, b, c, d] in [
        [0, 1, 3, 2],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 3, 7, 5],
    ] {
        part.tris.push([a, b, c]);
        part.tris.push([a, c, d]);
    }
    mesh.push_look(look, None, blend, &part);
}

/// A 64x64 viewport's centre pixel after [`crate::render::Viewport::render`].
#[cfg(feature = "native-preview")]
fn center_pixel(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vp: &crate::render::Viewport,
    size: [u32; 2],
) -> [u8; 4] {
    let tex = vp.color_texture().unwrap();
    let row = 256u32;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * size[1]),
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
                rows_per_image: Some(size[1]),
            },
        },
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    let at = (32 * row + 32 * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

/// A texture its shader clamps is drawn clamped: a sky box whose
/// coordinates all lie past the picture's bottom edge (`v` 1.25) takes
/// the bottom row (blue), where repeating would take the top (red).
#[test]
#[cfg(feature = "native-preview")]
fn a_clamped_sky_texture_is_not_repeated() {
    use crate::scene::{Image, Scene, SceneSky};
    let Some((device, queue)) = viewport_device() else { return };
    let size = [64u32, 64];
    let (red, blue) = ([230u8, 10, 10, 255], [10u8, 10, 230, 255]);
    let picture = Image {
        width: 2,
        height: 2,
        rgba: [red, red, blue, blue].concat(),
    };
    let mut scene = Scene {
        textures: vec![picture],
        lifts: vec![1.0],
        sky: Some(SceneSky {
            name: "test_sky".into(),
            mesh: sky_box_at(5.0, [0.5, 1.25]),
            clear: [0.0; 3],
            parts: Vec::new(),
        }),
        ..Scene::default()
    };
    let cam = Camera {
        distance: 40.0,
        ..Camera::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    vp.set_scene(&device, &queue, &scene);
    vp.render(&device, &queue, &cam, size);
    let px = center_pixel(&device, &queue, &vp, size);
    assert!(px[0] > 180 && px[2] < 60, "repeated: {px:?}");
    scene.clamped.insert(0);
    vp.set_scene(&device, &queue, &scene);
    vp.render(&device, &queue, &cam, size);
    let px = center_pixel(&device, &queue, &vp, size);
    assert!(px[2] > 180 && px[0] < 60, "clamped: {px:?}");
}

/// A batch's detail map is multiplied into its base map doubled, at its
/// own scale: on a mid-grey base, a white detail texel brightens to near
/// white and a black one darkens to black. The sky box's coordinates
/// (`u` 0.25) sit on the centre of the detail map's left (white) texel;
/// at scale 3 (`u` 0.75) on its right (black) one.
#[test]
#[cfg(feature = "native-preview")]
fn a_detail_map_multiplies_the_base_map_at_its_scale() {
    use crate::scene::{Image, Layer, Look, MAX_DETAILS, Scene, SceneSky};
    let Some((device, queue)) = viewport_device() else { return };
    let size = [64u32, 64];
    let grey = Image {
        width: 1,
        height: 1,
        rgba: vec![128, 128, 128, 255],
    };
    let white_black = Image {
        width: 2,
        height: 1,
        rgba: [[255u8, 255, 255, 255], [0, 0, 0, 255]].concat(),
    };
    let cam = Camera {
        distance: 40.0,
        ..Camera::default()
    };
    let draw = |details: [Option<Layer>; MAX_DETAILS]| {
        let look = Look {
            details,
            ..Look::plain(Some(0))
        };
        let scene = Scene {
            textures: vec![grey.clone(), white_black.clone()],
            lifts: vec![1.0; 2],
            sky: Some(SceneSky {
                name: "test_sky".into(),
                mesh: sky_box_look(5.0, [0.25, 0.5], &look),
                clear: [0.0; 3],
                parts: Vec::new(),
            }),
            ..Scene::default()
        };
        let mut vp = crate::render::Viewport::new(&device);
        vp.set_scene(&device, &queue, &scene);
        vp.render(&device, &queue, &cam, size);
        center_pixel(&device, &queue, &vp, size)
    };
    let layer = |s: f32| {
        Some(Layer {
            texture: 1,
            scale: [s, s],
        })
    };
    let plain = draw([None; MAX_DETAILS]);
    assert!((100..=156).contains(&plain[0]), "base alone: {plain:?}");
    let white = draw([layer(1.0), None]);
    assert!(white[0] > 230, "times white x2: {white:?}");
    let black = draw([layer(3.0), None]);
    assert!(black[0] < 20, "times black at scale 3: {black:?}");
}

#[test]
#[cfg(feature = "native-preview")]
fn the_sky_model_is_drawn_behind_the_level_wherever_the_eye_is() {
    use crate::scene::{Image, Scene, SceneSky};
    let Some((device, queue)) = viewport_device() else { return };
    let size = [64u32, 64];
    let center = |vp: &crate::render::Viewport| center_pixel(&device, &queue, vp, size);
    let red = Image {
        width: 1,
        height: 1,
        rgba: vec![230, 10, 10, 255],
    };
    // A small sky box (5 units): drawn at infinity, so a level 20 units
    // away still covers it, and the eye can be anywhere.
    let mut scene = Scene {
        textures: vec![red],
        lifts: vec![1.0],
        sky: Some(SceneSky {
            name: "test_sky".into(),
            mesh: sky_box(5.0),
            clear: [0.0; 3],
            parts: Vec::new(),
        }),
        ..Scene::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    for target in [[0.0, 0.0, 0.0], [5000.0, -300.0, 900.0]] {
        let cam = Camera {
            target,
            distance: 40.0,
            ..Camera::default()
        };
        vp.set_scene(&device, &queue, &scene);
        assert!(vp.has_sky());
        vp.render(&device, &queue, &cam, size);
        let px = center(&vp);
        assert!(px[0] > 180 && px[1] < 60 && px[2] < 60, "the sky: {px:?}");
    }
    // A wall of the level in front of the camera hides the sky.
    let cam = Camera {
        target: [0.0; 3],
        distance: 40.0,
        ..Camera::default()
    };
    let mut wall = geometry::WorldPart::default();
    let (c, f) = (cam.target, cam.forward());
    let r = geometry::normalize(geometry::cross(f, [0.0, 0.0, 1.0]));
    let u = geometry::cross(r, f);
    for (dx, dy) in [(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)] {
        wall.positions.push(geometry::add(
            c,
            geometry::add(geometry::scale(r, dx), geometry::scale(u, dy)),
        ));
        wall.normals.push(geometry::scale(f, -1.0));
        wall.uvs.push([0.0; 2]);
    }
    wall.tris = vec![[0, 1, 2], [0, 2, 3], [0, 2, 1], [0, 3, 2]];
    scene
        .world
        .push(None, None, crate::scene::Blend::Opaque, &wall);
    vp.set_scene(&device, &queue, &scene);
    vp.render(&device, &queue, &cam, size);
    let px = center(&vp);
    assert!(
        !(px[0] > 180 && px[1] < 60),
        "the level is in front: {px:?}"
    );
    // Without a sky model, the gradient.
    scene.sky = None;
    vp.set_scene(&device, &queue, &scene);
    assert!(!vp.has_sky());
}

/// A sky's added layers add onto what is drawn before them, and black
/// adds nothing (Halo 1's Derelict: an additive space dome, then an
/// additive galaxy whose picture is black around it, then alpha-blended
/// planets). Drawn alpha-blended, the galaxy's black covered the dome.
/// Behind the model is its clear colour (black), not the gradient.
#[test]
#[cfg(feature = "native-preview")]
fn added_sky_layers_add_over_the_dome_and_black_adds_nothing() {
    use crate::scene::{Blend, Image, Look, Scene, SceneSky};
    let Some((device, queue)) = viewport_device() else { return };
    let size = [64u32, 64];
    let one = |rgba: [u8; 4]| Image {
        width: 1,
        height: 1,
        rgba: rgba.to_vec(),
    };
    let (blue, black, red) = (0, 1, 2);
    let cam = Camera {
        distance: 40.0,
        ..Camera::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    let mut draw = |layers: &[(usize, Blend)]| {
        let mut mesh = crate::scene::Mesh::default();
        for (k, &(texture, blend)) in layers.iter().enumerate() {
            // Nearer boxes for later layers, as the planets are nearer
            // than the dome: depth must not decide the order.
            let half = 50.0 - 10.0 * k as f32;
            push_sky_box(&mut mesh, half, [0.5, 0.5], &Look::plain(Some(texture)), blend);
        }
        let scene = Scene {
            textures: vec![
                one([10, 10, 200, 255]),
                one([0, 0, 0, 255]),
                one([200, 10, 10, 255]),
            ],
            lifts: vec![1.0; 3],
            sky: Some(SceneSky {
                name: "test_sky".into(),
                mesh,
                clear: [0.0; 3],
                parts: Vec::new(),
            }),
            ..Scene::default()
        };
        vp.set_scene(&device, &queue, &scene);
        vp.render(&device, &queue, &cam, size);
        center_pixel(&device, &queue, &vp, size)
    };
    // The dome alone, added onto black: its own colour, no gradient.
    let dome = draw(&[(blue, Blend::Additive)]);
    assert!(dome[2] > 180 && dome[0] < 60 && dome[1] < 60, "the dome: {dome:?}");
    // The galaxy's black, added over it, leaves it.
    let px = draw(&[(blue, Blend::Additive), (black, Blend::Additive)]);
    assert!(px[2] > 180 && px[0] < 60, "black added: {px:?}");
    // A red layer added over it: both.
    let px = draw(&[(blue, Blend::Additive), (red, Blend::Additive)]);
    assert!(px[2] > 180 && px[0] > 180, "red added: {px:?}");
    // An alpha-blended (opaque) planet after the added layers covers them.
    let px = draw(&[
        (blue, Blend::Additive),
        (red, Blend::Translucent),
        (black, Blend::Additive),
    ]);
    assert!(px[0] > 180 && px[2] < 60, "the planet: {px:?}");
}

/// Both the scene world and the sky have solid, cut-out and blended batches.
#[test]
#[cfg(feature = "native-preview")]
fn hiding_scene_transparency_keeps_cutouts() {
    use crate::scene::{Blend, Image, Look, Mesh, Scene, SceneSky};
    let Some((device, queue)) = viewport_device() else { return };
    let mut vp = crate::render::Viewport::new(&device);
    let camera = Camera { distance: 8.0, ..Camera::default() };
    for sky in [false, true] {
        for mask_alpha in [0, 255] {
            let mut mesh = Mesh::default();
            for (texture, (half, blend)) in [
                (50.0, Blend::Opaque), (40.0, Blend::Mask), (30.0, Blend::Alpha),
            ].into_iter().enumerate() {
                push_sky_box(&mut mesh, half, [0.5; 2], &Look::plain(Some(texture)), blend);
            }
            let mut scene = Scene {
                textures: [[0, 0, 255, 255], [0, 255, 0, mask_alpha], [255, 0, 0, 255]]
                    .map(|rgba| Image { width: 1, height: 1, rgba: rgba.to_vec() }).into(),
                lifts: vec![1.0; 3],
                ..Scene::default()
            };
            if sky {
                scene.sky = Some(SceneSky { name: "test".into(), mesh, clear: [0.0; 3], parts: Vec::new() });
            } else {
                scene.world = mesh;
            }
            vp.set_scene(&device, &queue, &scene);
            let [on, off, again] = [true, false, true].map(|show| {
                let mut layers = crate::layers::Layers::default();
                layers.transparent_geometry = show;
                vp.set_layers(&layers);
                vp.render(&device, &queue, &camera, [64, 64]);
                center_pixel(&device, &queue, &vp, [64, 64])
            });
            assert_eq!(on, again);
            assert!(on[0] > on[1] && on[0] > on[2], "the red blended batch: {on:?}");
            let channel = if mask_alpha == 0 { 2 } else { 1 };
            assert!(off[channel] > off[0] && off[channel] > off[3 - channel],
                "sky {sky}, mask alpha {mask_alpha}: {off:?}");
        }
    }
}

/// Coagulation's cloud layer (`two_alpha_clouds`) is a cloud tile with no
/// alpha of its own (`Y8`) times a cover mask: drawn by the tile alone it
/// was an opaque white dome over the blue sky. A see-through layer with
/// a coverage mask ([`crate::scene::Look::mask`]) takes the mask in colour
/// and alpha, at the mask's own scale: where the mask is clear the blue
/// dome behind shows, where it is solid the cloud covers it. The sky box's
/// coordinates (`u` 0.25) sit on the mask's left (clear) texel; at scale 3
/// (`u` 0.75) on its right (solid white) one.
#[test]
#[cfg(feature = "native-preview")]
fn a_cloud_layer_is_covered_by_its_mask() {
    use crate::scene::{Blend, Image, Layer, Look, Scene, SceneSky};
    let Some((device, queue)) = viewport_device() else { return };
    let size = [64u32, 64];
    let cam = Camera {
        distance: 40.0,
        ..Camera::default()
    };
    let blue = Image {
        width: 1,
        height: 1,
        rgba: vec![10, 10, 200, 255],
    };
    // The cloud tile: white, opaque everywhere (as `Y8` decodes).
    let tile = Image {
        width: 1,
        height: 1,
        rgba: vec![255, 255, 255, 255],
    };
    // The mask: clear on the left, solid white on the right.
    let mask = Image {
        width: 2,
        height: 1,
        rgba: [[255u8, 255, 255, 0], [255, 255, 255, 255]].concat(),
    };
    let mut vp = crate::render::Viewport::new(&device);
    let mut draw = |cover: Option<Layer>| {
        let mut mesh = crate::scene::Mesh::default();
        push_sky_box(
            &mut mesh,
            50.0,
            [0.25, 0.5],
            &Look::plain(Some(0)),
            Blend::Opaque,
        );
        let clouds = Look {
            mask: cover,
            ..Look::plain(Some(1))
        };
        push_sky_box(&mut mesh, 40.0, [0.25, 0.5], &clouds, Blend::Alpha);
        let scene = Scene {
            textures: vec![blue.clone(), tile.clone(), mask.clone()],
            lifts: vec![1.0; 3],
            sky: Some(SceneSky {
                name: "test_sky".into(),
                mesh,
                clear: [0.0; 3],
                parts: Vec::new(),
            }),
            ..Scene::default()
        };
        vp.set_scene(&device, &queue, &scene);
        vp.render(&device, &queue, &cam, size);
        center_pixel(&device, &queue, &vp, size)
    };
    let layer = |s: f32| {
        Some(Layer {
            texture: 2,
            scale: [s, s],
        })
    };
    let bare = draw(None);
    assert!(
        bare[0] > 230 && bare[2] > 230,
        "the tile alone covers the sky: {bare:?}"
    );
    let clear = draw(layer(1.0));
    assert!(
        clear[2] > 180 && clear[0] < 60,
        "the mask's clear texel shows the dome: {clear:?}"
    );
    let solid = draw(layer(3.0));
    assert!(
        solid[0] > 230 && solid[2] > 230,
        "the mask's solid texel: {solid:?}"
    );
}

/// The viewport's two shading spaces write one colour texture through
/// two views that differ only in the sRGB encode: the editor's own
/// shaders sample sRGB pictures and write linear light through the sRGB
/// view; the native renderer's passes (the game's gamma-space combiners
/// on `Rgba8Unorm` and `BC*Unorm` pictures) write the plain view, as the
/// game writes its plain surface. `encode_srgb` (the native clear
/// colour) inverts `scene::srgb_to_linear`.
#[test]
#[cfg(feature = "native-preview")]
fn each_shading_space_writes_its_own_view_of_the_target() {
    use crate::render::{COLOR_FORMAT, Shading, UI_FORMAT, encode_srgb};
    use wgpu::TextureFormat as F;
    assert_eq!(Shading::Linear.target_format(), F::Rgba8UnormSrgb);
    assert_eq!(Shading::Linear.texture_format(), F::Rgba8UnormSrgb);
    assert_eq!(Shading::Gamma.target_format(), F::Rgba8Unorm);
    assert!(!Shading::Gamma.texture_format().is_srgb());
    assert_eq!(COLOR_FORMAT, Shading::Linear.target_format());
    assert_eq!(UI_FORMAT, Shading::Gamma.target_format());
    assert_eq!(COLOR_FORMAT.remove_srgb_suffix(), UI_FORMAT);
    for b in [0u8, 5, 10, 63, 128, 188, 255] {
        let back = encode_srgb(f64::from(crate::scene::srgb_to_linear(b))) * 255.0;
        assert!((back - f64::from(b)).abs() < 0.5, "{b} came back as {back}");
    }
    assert_eq!(encode_srgb(-1.0), 0.0);
    assert_eq!(encode_srgb(2.0), 1.0);
}

/// A map's shared caches come from beside it, or from `shared` when the
/// source names one (a Map Pack map leans on the Halo 2 disc's).
#[test]
fn shared_caches_come_from_the_named_place() {
    let root = std::env::temp_dir().join(format!("h2-shared-src-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let pack = root.join("pack");
    let base = root.join("base");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::create_dir_all(&base).unwrap();
    let map = pack.join("backwash.map");
    std::fs::write(&map, b"x").unwrap();
    std::fs::write(base.join("shared.map"), b"x").unwrap();
    std::fs::write(base.join("mainmenu.map"), b"x").unwrap();
    // Beside the map there is nothing; the base folder has two.
    assert!(geometry::shared_sources(&MapSource::file(&map)).is_empty());
    let with = MapSource::file(&map).with_shared(Some(base.clone()));
    let found = geometry::shared_sources(&with);
    let mut paths: Vec<_> = found.iter().map(|(_, s)| s.path.clone()).collect();
    paths.sort();
    assert_eq!(paths, [base.join("mainmenu.map"), base.join("shared.map")]);
    // Dropping the in-memory bytes keeps where the caches are.
    assert_eq!(with.base().shared, Some(base));
    let _ = std::fs::remove_dir_all(&root);
}

/// A package resolved over its base keeps the base's path and region, so
/// its bytes key the scene cache: opening it must not reuse the base's art
/// (a modded map's own scenery, shaders and sky), while the same bytes
/// again may.
#[test]
fn a_package_in_memory_does_not_reuse_its_bases_scene() {
    use crate::session::scene_key;
    let base = MapSource::region("disc.iso", Some((0x1000, 0x2000)));
    let with = |b: &[u8]| MapSource {
        bytes: Some(std::sync::Arc::from(b.to_vec())),
        ..base.clone()
    };
    let disc = scene_key(&base, "invented", "");
    let edit = scene_key(&with(b"one map"), "invented", "");
    assert_ne!(disc, edit);
    assert_ne!(edit, scene_key(&with(b"another"), "invented", ""));
    assert_eq!(edit, scene_key(&with(b"one map"), "invented", ""));
    assert_eq!(disc, scene_key(&base.clone(), "invented", ""));
}

/// The lightmap group lighting a BSP is the lightmap's first, as the
/// engine and the native renderer pick it, and only with the BSP's
/// checksum and a bitmap; why not otherwise is said (mainmenu's one group
/// is empty: checksum 0, no bitmap).
#[test]
fn the_first_lightmap_group_lights_a_bsp_with_its_checksum() {
    use geometry::{BspLighting, select_group};
    use tags::structure::{Lightmap, LightmapGroup};
    let group = |checksum: u32, bitmap: Option<map::TagId>| LightmapGroup {
        structure_checksum: checksum,
        palettes: Vec::new(),
        bitmap,
        cluster_geometry: Vec::new(),
        cluster_render_info: Vec::new(),
        instance_geometry: Vec::new(),
        buckets: Vec::new(),
        instance_render_info: Vec::new(),
        instance_bucket_refs: Vec::new(),
        cluster_bucket_refs: Vec::new(),
        unsupported_counts: [0; 3],
        raw: vec![0; LightmapGroup::SIZE],
    };
    let lightmap = |groups: Vec<LightmapGroup>| {
        Some(Ok(Lightmap {
            tag: map::TagId(7),
            groups,
        }))
    };
    let bitmap = Some(map::TagId(9));
    let (g, why) = select_group(lightmap(vec![group(0x1234, bitmap)]), 0x1234);
    assert_eq!((g.map(|g| g.bitmap), why), (Some(bitmap), BspLighting::Lightmapped));
    // mainmenu: one group, empty.
    let (g, why) = select_group(lightmap(vec![group(0, None)]), 0x1c1e_050d);
    assert!(g.is_none());
    assert_eq!(why, BspLighting::EmptyGroup);
    assert_eq!(select_group(lightmap(Vec::new()), 1).1, BspLighting::EmptyGroup);
    // Only the first group counts, even when a later one matches.
    let (g, why) = select_group(lightmap(vec![group(5, bitmap), group(6, bitmap)]), 6);
    assert!(g.is_none());
    assert_eq!(why, BspLighting::ChecksumMismatch { group: 5, bsp: 6 });
    assert_eq!(select_group(None, 1).1, BspLighting::NoLightmap);
    assert_eq!(
        select_group(Some(Err("bad".into())), 1).1,
        BspLighting::Unreadable("bad".into())
    );
    assert_eq!(BspLighting::EmptyGroup.name(), "empty lightmap group");
}

/// The sky's `fog_a` and `fog_b` reach the native world as the view's fog
/// block, checked as the engine checks them: `fog_a` the near ramp and
/// its density, `fog_b` the far; no sky fog is a fogless block.
#[test]
#[cfg(feature = "native-preview")]
fn the_skys_two_fogs_make_the_views_fog_block() {
    use crate::render::AtmosphereUniforms;
    use crate::scene::{Atmosphere, Fog};
    use native_render::program::{SkyFog, ViewFog};
    assert_eq!(AtmosphereUniforms::of(&Atmosphere::default()).view_fog, ViewFog::NONE);
    let a = Fog { color: [0.2, 0.4, 0.6], density: 0.3, start: 15.0, opaque: 600.0 };
    let b = Fog { color: [0.1; 3], density: 0.9, start: 100.0, opaque: 2000.0 };
    let atmosphere = Atmosphere { sky_fog: [Some(a), Some(b)], ..Default::default() };
    let block = AtmosphereUniforms::of(&atmosphere).view_fog;
    let sky = |f: Fog| Some(SkyFog { colour: f.color, density: f.density, start: f.start, opaque: f.opaque });
    assert_eq!(block, ViewFog::of_sky(sky(a), sky(b)));
    assert_eq!((block.near, block.far), ([15.0, 600.0], [100.0, 2000.0]));
    assert_eq!(block.copied, [0.3, 0.0, 0.9]);
}

/// The map's sun and fog as the scene shader's words: the sun's
/// direction flagged and its hue, the fog's colour in linear light with
/// its density and range; none of either leaves the editor's sun and no
/// fog. An object on a lightmapped floor takes the floor's light, kept in
/// range.
#[test]
#[cfg(feature = "native-preview")]
fn the_maps_sun_and_fog_reach_the_shader_and_objects_take_the_floors_light() {
    use crate::render::{AtmosphereUniforms, object_light};
    use crate::scene::{Atmosphere, Fog, Sun};
    assert_eq!(AtmosphereUniforms::of(&Atmosphere::default()), AtmosphereUniforms::NONE);
    let a = Atmosphere {
        sky: Some("sky".into()),
        sun: Some(Sun {
            direction: [0.0, 0.6, 0.8],
            color: [2.0, 1.0, 0.0],
            power: 1.0,
        }),
        fog: Some(Fog {
            color: [0.5, 1.0, 0.0],
            density: 0.25,
            start: 10.0,
            opaque: 110.0,
        }),
        sky_fog: [None; 2],
        sky_tint: None,
        fallback_rgb: None,
    };
    let u = AtmosphereUniforms::of(&a);
    assert_eq!(u.sun, [0.0, 0.6, 0.8, 1.0]);
    assert_eq!(u.sun_color, [1.0, 0.5, 0.0, 0.0]);
    assert!((u.fog_color[0] - 0.5f32.powf(2.2)).abs() < 1e-6);
    assert_eq!((u.fog_color[1], u.fog_color[3]), (1.0, 0.25));
    assert_eq!(u.fog_range, [10.0, 110.0, 1.0, 0.0]);
    assert_eq!(object_light([0.0, 1.0, 9.0]), [0.05, 1.0, 3.0]);
    assert_eq!(object_light([f32::NAN, 0.5, 0.5]), [1.0, 0.5, 0.5]);
}

#[test]
fn an_exact_pose_sets_the_eye_basis_roll_and_clip_planes() {
    use crate::geometry::{Exact, cross, dot, normalize, transform};
    // Looking along +y with the camera rolled: up leans toward +x.
    let up = normalize([0.3, 0.0, 1.0]);
    let exact = Exact {
        eye: [4.0, -2.0, 1.5],
        forward: [0.0, 2.0, 0.0],
        up,
        near: 0.0625,
        far: 900.0,
    };
    let cam = Camera {
        exact: Some(exact),
        ..Camera::default()
    };
    assert_eq!(cam.eye(), exact.eye);
    assert_eq!(cam.forward(), [0.0, 1.0, 0.0]);
    let [f, r, u] = cam.basis();
    assert!(dot(u, up) > 0.999, "{u:?}");
    assert_eq!(r, normalize(cross(f, up)));
    let v = cam.view();
    // The eye maps to the origin and a point ahead to -z.
    let at = |p: [f32; 3]| transform(&v, [p[0], p[1], p[2], 1.0]);
    for (got, want) in at(exact.eye).iter().zip([0.0, 0.0, 0.0, 1.0]) {
        assert!((got - want).abs() < 1e-5);
    }
    assert!((at([4.0, 8.0, 1.5])[2] + 10.0).abs() < 1e-4);
    // Depth 0 at the pose's near plane and 1 at its far one.
    let p = cam.proj(1.5);
    for (depth, want) in [(exact.near, 0.0), (exact.far, 1.0)] {
        let clip = transform(&p, [0.0, 0.0, -depth, 1.0]);
        assert!((clip[2] / clip[3] - want).abs() < 1e-4, "{depth}");
    }
    let ray = cam.ray(0.5, 0.5, 1.5);
    assert_eq!(ray.origin, exact.eye);
    assert!(dot(ray.dir, f) > 0.9999);
}

#[test]
fn a_geometry_raw_append_saves_before_the_index_and_repoints_the_cluster() {
    use crate::package::geometry_hash;
    use crate::scenario::{GeometryChanges, RawAppend};
    let src = fixture_with_textured_bsp_last();
    let mut s = read(src.clone());
    // The floor's block again, one byte of its last stream changed.
    let len = {
        let info = (src.len() - 0x2000) + TEX_SBSP + 0x180 + 0x28;
        u32::from_le_bytes(src[info + 4..info + 8].try_into().unwrap()) as usize
    };
    let mut block = src[TEX_BLOCK_FILE..TEX_BLOCK_FILE + len].to_vec();
    block[len - 5] ^= 0x10;
    let pointer_address = META + (TEX_SBSP + 0x180 + 0x28) as u32;
    s.set_geometry_changes(GeometryChanges {
        raw_appends: vec![RawAppend {
            bytes: block.clone(),
            align: 0x200,
            pointer_space: None,
            pointer_address,
        }],
        ..GeometryChanges::default()
    })
    .unwrap();
    assert!(!s.changes().is_empty());
    let out = write(&src, &s);
    // The index and metadata moved down a page; the block sits where the
    // index was, and the cluster names it.
    assert_eq!(out.len(), src.len() + 0x1000);
    let index = src.len() - 0x2200;
    assert_eq!(&out[index..index + len], block.as_slice());
    let mut m = open(out.clone());
    m.validate_checksum().unwrap();
    let render = tags::structure::StructureRender::read(&mut m, id(4)).unwrap();
    let p = render.clusters[0].geometry.block.block.unwrap();
    assert_eq!(p.offset as usize, index);
    // The geometry hash (docs/formats/content/maps.md §1) covers a BSP's cluster
    // blocks only through a scenario entry with a file offset; this
    // fixture's BSP is ordinary metadata (offset 0), so its hash is the
    // same before and after. Retail BSPs have regions, and there the new
    // block's bytes are hashed.
    let before = geometry_hash(&mut open(src.clone())).unwrap();
    assert_eq!(geometry_hash(&mut m).unwrap(), before);
    // A refusal still stops the save; the map that cannot take raw data
    // refuses the append by name.
    let mut t = read(fixture_with_textured_bsp());
    t.set_geometry_changes(GeometryChanges {
        raw_appends: vec![RawAppend {
            bytes: block,
            align: 0x200,
            pointer_space: None,
            pointer_address,
        }],
        ..GeometryChanges::default()
    })
    .unwrap();
    let mut sink = Cursor::new(Vec::new());
    let e = save::write_patched(&mut open(fixture_with_textured_bsp()), &t, &mut sink).unwrap_err();
    assert!(e.to_string().contains("metadata"), "{e}");
}

#[test]
fn geometry_raw_patches_save_with_the_map_and_a_refusal_refuses_the_save() {
    use crate::scenario::{GeometryChanges, RawPatch};
    let src = fixture_with_textured_bsp();
    let mut s = read(src.clone());
    let block = map::RawPointer {
        file: map::ResourceFile::Local,
        offset: TEX_BLOCK_FILE as u32,
    };
    let edit = GeometryChanges {
        raw_patches: vec![RawPatch {
            block,
            block_size: 0x40,
            offset: 0x30,
            bytes: vec![0xab, 0xcd],
        }],
        ..GeometryChanges::default()
    };
    let before = s.changes();
    s.set_geometry_changes(edit).unwrap();
    assert_ne!(s.changes(), before);
    assert!(!s.changes().is_empty());
    let out = write(&src, &s);
    let at = TEX_BLOCK_FILE + 0x30;
    assert_eq!(
        diff(&src, &out)
            .into_iter()
            .filter(|&(a, _)| !(0x2d0..0x2d4).contains(&a))
            .collect::<Vec<_>>(),
        [(at, at + 2)]
    );
    // A patch over the scenario's payload is the Scenario tool's.
    let over = GeometryChanges {
        patches: vec![(META + SCNR as u32, vec![1])],
        ..GeometryChanges::default()
    };
    assert!(s.set_geometry_changes(over).is_err());
    // A named refusal stops the save before anything is written.
    s.set_geometry_changes(GeometryChanges {
        refusal: Some("cluster:e1000004:0: a grown write".into()),
        ..GeometryChanges::default()
    })
    .unwrap();
    let mut out = Cursor::new(Vec::new());
    let e = save::write_patched(&mut open(src.clone()), &s, &mut out).unwrap_err();
    assert!(e.to_string().contains("a grown write"), "{e}");
    assert!(out.into_inner().is_empty());
}

#[test]
fn a_geometry_grown_block_goes_to_the_metadata_end_and_its_pair_names_it() {
    use crate::scenario::{GeometryChanges, GeometryGrown};
    let src = metadata_last(fixture_with_collision());
    let mut s = read(src.clone());
    // The structure's per-leaf pair (`sbsp+0x2c`), pointed at two new
    // elements.
    let pair = META + (SBSP + 0x2c) as u32;
    let bytes: Vec<u8> = (0u8..16).collect();
    let grown = GeometryGrown {
        pair_space: None,
        pair,
        count: 2,
        bytes: bytes.clone(),
        align: 16,
    };
    s.set_geometry_changes(GeometryChanges {
        grown: vec![grown.clone()],
        ..GeometryChanges::default()
    })
    .unwrap();
    assert!(!s.changes().is_empty());
    let out = write(&src, &s);
    let mut m = open(out.clone());
    m.validate_checksum().unwrap();
    let root = m.read_tag_bytes(id(4)).unwrap();
    let word = |at: usize| u32::from_le_bytes(root[at..at + 4].try_into().unwrap());
    // The copy starts where the source's metadata ended.
    assert_eq!((word(0x2c), word(0x30)), (2, META + 0x2000));
    let at = m.file_offset(META + 0x2000, 16).unwrap();
    assert_eq!(m.read_file_range(at, 16).unwrap(), bytes);
    // A pair in the scenario's payload is the Scenario tool's; an empty
    // block is refused.
    let over = GeometryGrown {
        pair: META + SCNR as u32,
        ..grown.clone()
    };
    let refuse = |g: GeometryGrown| {
        s.clone()
            .set_geometry_changes(GeometryChanges {
                grown: vec![g],
                ..GeometryChanges::default()
            })
            .is_err()
    };
    assert!(refuse(over));
    assert!(refuse(GeometryGrown {
        count: 0,
        bytes: Vec::new(),
        ..grown
    }));
}

#[test]
fn bitmap_changes_save_beside_the_modeling_tools_and_a_refusal_refuses_the_save() {
    use crate::scenario::{GeometryChanges, RawAppend, RawPatch};
    let src = fixture_with_textured_bsp();
    let mut s = read(src.clone());
    let block = map::RawPointer {
        file: map::ResourceFile::Local,
        offset: TEX_BLOCK_FILE as u32,
    };
    let before = s.changes();
    // Pixels patched in place: the same bytes as a geometry raw patch.
    s.set_bitmap_changes(GeometryChanges {
        raw_patches: vec![RawPatch {
            block,
            block_size: 0x40,
            offset: 0x10,
            bytes: vec![0x11, 0x22, 0x33],
        }],
        ..GeometryChanges::default()
    })
    .unwrap();
    assert_ne!(s.changes(), before);
    // A modeling write elsewhere in the same block does not clash.
    s.set_geometry_changes(GeometryChanges {
        raw_patches: vec![RawPatch {
            block,
            block_size: 0x40,
            offset: 0x30,
            bytes: vec![0xab],
        }],
        ..GeometryChanges::default()
    })
    .unwrap();
    let out = write(&src, &s);
    let ranges: Vec<_> = diff(&src, &out)
        .into_iter()
        .filter(|&(a, _)| !(0x2d0..0x2d4).contains(&a))
        .collect();
    let at = TEX_BLOCK_FILE;
    assert_eq!(ranges, [(at + 0x10, at + 0x13), (at + 0x30, at + 0x31)]);
    // A patch over the scenario's payload is the Scenario tool's.
    assert!(
        s.set_bitmap_changes(GeometryChanges {
            patches: vec![(META + SCNR as u32, vec![1])],
            ..GeometryChanges::default()
        })
        .is_err()
    );
    // Undoing the edit (an empty set) is the source again, byte for byte.
    s.set_geometry_changes(GeometryChanges::default()).unwrap();
    s.set_bitmap_changes(GeometryChanges::default()).unwrap();
    assert_eq!(s.changes(), before);
    assert_eq!(write(&src, &s), src);
    // A refusal names the Textures tool and stops the save before it writes.
    s.set_bitmap_changes(GeometryChanges {
        raw_appends: vec![RawAppend {
            bytes: vec![0; 16],
            align: 0x200,
            pointer_space: None,
            pointer_address: 0,
        }],
        refusal: Some("image 0: not written".into()),
        ..GeometryChanges::default()
    })
    .unwrap();
    let mut sink = Cursor::new(Vec::new());
    let e = save::write_patched(&mut open(src.clone()), &s, &mut sink).unwrap_err();
    assert!(e.to_string().contains("bitmap: image 0: not written"), "{e}");
    assert!(sink.into_inner().is_empty());
}

#[test]
fn sound_changes_save_beside_the_other_tools_and_a_refusal_refuses_the_save() {
    use crate::scenario::{GeometryChanges, RawPatch};
    let src = fixture_with_textured_bsp();
    let mut s = read(src.clone());
    let block = map::RawPointer {
        file: map::ResourceFile::Local,
        offset: TEX_BLOCK_FILE as u32,
    };
    let before = s.changes();
    s.set_sound_changes(GeometryChanges {
        raw_patches: vec![RawPatch {
            block,
            block_size: 0x40,
            offset: 0x20,
            bytes: vec![9, 8, 7],
        }],
        ..GeometryChanges::default()
    })
    .unwrap();
    assert_ne!(s.changes(), before);
    let out = write(&src, &s);
    let ranges: Vec<_> = diff(&src, &out)
        .into_iter()
        .filter(|&(a, _)| !(0x2d0..0x2d4).contains(&a))
        .collect();
    assert_eq!(ranges, [(TEX_BLOCK_FILE + 0x20, TEX_BLOCK_FILE + 0x23)]);
    // A mouth curve edit writes raw bytes in place and nothing else.
    assert!(
        s.set_sound_changes(GeometryChanges {
            patches: vec![(META + SCNR as u32, vec![1])],
            ..GeometryChanges::default()
        })
        .is_err()
    );
    // An empty set is the source again.
    s.set_sound_changes(GeometryChanges::default()).unwrap();
    assert_eq!(s.changes(), before);
    assert_eq!(write(&src, &s), src);
    // A refusal names the sound and stops the save before it writes.
    s.set_sound_changes(GeometryChanges {
        refusal: Some("its data is in a shared cache".into()),
        ..GeometryChanges::default()
    })
    .unwrap();
    let mut sink = Cursor::new(Vec::new());
    let e = save::write_patched(&mut open(src.clone()), &s, &mut sink).unwrap_err();
    assert!(e.to_string().contains("sound: its data is in a shared cache"), "{e}");
    assert!(sink.into_inner().is_empty());
}
