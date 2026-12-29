use super::*;
use map::build::FixupKind;
use map::{RawPointer, ResourceFile};

const BASE: u32 = 0x8010_0000;
const OWNER: TagId = TagId(0xe174_0003);

/// Raw blocks by where they start.
#[derive(Default)]
struct Files(Vec<Vec<u8>>);

impl Files {
    fn place(id: usize) -> u32 {
        (id as u32 + 1) * 0x10_0000
    }
}

impl RawSource for Files {
    fn read_raw(&mut self, pointer: RawPointer, size: u32) -> Result<Vec<u8>> {
        assert_eq!(pointer.file, ResourceFile::Local);
        let bytes = &self.0[pointer.offset as usize / 0x10_0000 - 1];
        assert_eq!(bytes.len(), size as usize);
        Ok(bytes.clone())
    }
}

/// A tree's bytes with its blocks after it, as the map build lays them.
fn lay(block: &Block, out: &mut Vec<u8>) -> u32 {
    let at = out.len();
    out.extend_from_slice(&block.bytes);
    for f in &block.fixups {
        let field = at + f.offset as usize;
        match &f.kind {
            FixupKind::Block { count, child } => {
                put_u32(out, field, *count);
                let child = lay(child, out);
                put_u32(out, field + 4, child);
            }
            FixupKind::Raw(RawRef::Local(id)) => put_u32(out, field, Files::place(id.0)),
            other => panic!("{other:?}"),
        }
    }
    BASE + at as u32
}

/// A BSP's bytes whose cache block is `grid`, its new raw blocks in
/// `files`.
fn bsp(grid: &PlantGrid, files: &mut Files) -> Vec<u8> {
    let block = grid
        .block(OWNER, &mut |bytes| {
            files.0.push(bytes);
            RawId(files.0.len() - 1)
        })
        .unwrap();
    let mut out = vec![0; CACHE_BLOCK + 8];
    let at = lay(&block, &mut out);
    put_u32(&mut out, CACHE_BLOCK, 1);
    put_u32(&mut out, CACHE_BLOCK + 4, at);
    out
}

fn read(bytes: &[u8]) -> PlantGrid {
    PlantGrid::read(&TagView::new(bytes, BASE))
        .unwrap()
        .expect("a cache block")
}

fn variant(weight: i8, sprites: usize) -> VariantLook {
    VariantLook {
        flags: 0,
        weight,
        size: [1.0, 2.0],
        tints: [0x00ff_ffff, 0x00ff_ffff],
        takes: [0.0, 0.0],
        sprites: (0..sprites)
            .map(|i| PlantSprite {
                rect: [0.25 * i as f32, 0.25 * i as f32 + 0.25, 0.0, 0.5],
                registration: [0.125, 0.5],
                pixels: [256.0, 128.0],
            })
            .collect(),
    }
}

/// A model, a decal and a grass, and a class nothing lays.
fn look() -> SetLook {
    let class = |kind, variants| ClassLook { kind, variants };
    SetLook {
        classes: vec![
            class(PlantKind::Model, vec![variant(1, 0)]),
            class(PlantKind::Decal, vec![variant(1, 1)]),
            class(PlantKind::Standing, vec![variant(0, 2), variant(3, 2)]),
            class(PlantKind::Other(2), vec![variant(1, 1)]),
        ],
    }
}

fn plant(x: f32, y: f32, z: f32, class: u8) -> Plant {
    Plant {
        position: [x, y, z],
        up: [0.0, 0.0, 1.0],
        turn: 0.0,
        size: 0.0,
        tint: 0.0,
        class: Some(class),
        variant: None,
        cluster: 2,
        lit: None,
    }
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 0.01)
}

#[test]
fn plants_laid_on_a_bare_level_read_back_where_they_stand() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([100.0, -40.0, 3.0]);
    let at = [
        [100.5, -40.5, 3.0],
        [101.0, -41.0, 3.1],
        [120.0, -40.0, 9.0],
    ];
    let plants: Vec<_> = at.iter().map(|p| plant(p[0], p[1], p[2], 2)).collect();
    grid.add(4, &look(), &plants, &mut files).unwrap();
    let mut back = read(&bsp(&grid, &mut files));
    assert_eq!(back.count(), 3);
    let stood = back.positions(&mut files).unwrap();
    for p in at {
        assert!(
            stood.iter().any(|(set, q)| *set == 4 && near(p, *q)),
            "{p:?} of {stood:?}"
        );
    }
    // Two of them share a cell, so a group.
    assert_eq!(
        back.leaves.values().map(|l| l.groups.len()).sum::<usize>(),
        2
    );
    for leaf in back.leaves.values() {
        for g in &leaf.groups {
            assert_eq!((g.class, g.variant, g.cluster), (2, 1, 2));
            assert_eq!(g.ranges[3], g.ranges[1] * 4);
            assert_eq!(g.ranges[5], g.ranges[1] * 6);
        }
    }
}

#[test]
fn a_cell_nobody_adds_to_keeps_its_record_and_its_raw_block() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let shipped = [plant(1.0, 1.0, 1.0, 1), plant(9.0, 1.0, 1.0, 2)];
    grid.add(0, &look(), &shipped, &mut files).unwrap();
    let first = bsp(&grid, &mut files);
    let raws = files.0.len();
    assert_eq!(raws, 2);

    let mut grid = read(&first);
    grid.add(1, &look(), &[plant(2.0, 2.0, 1.0, 2)], &mut files)
        .unwrap();
    let second = bsp(&grid, &mut files);
    assert_eq!(files.0.len(), raws + 1, "one cell was added to");
    let (was, now) = (read(&first), read(&second));
    assert_eq!(now.count(), 3);
    let far = cell_of(now.origin, now.cells, [9.0, 1.0, 1.0]).unwrap();
    assert_eq!(was.leaves[&far], now.leaves[&far]);
    let info = |g: &PlantGrid| {
        let r = g.leaves[&far].record.unwrap();
        g.records[r].info.as_ref().unwrap().1.block
    };
    assert_eq!(info(&was), info(&now));

    // What the changed cell had stays in front of what is added.
    let near = cell_of(now.origin, now.cells, [1.0; 3]).unwrap();
    assert_eq!(now.leaves[&near].groups[0], was.leaves[&near].groups[0]);
    let (mut was, mut now) = (was, now);
    let r = now.leaves[&near].record.unwrap();
    let old = was.instances(r, &mut files).unwrap();
    assert!(now.instances(r, &mut files).unwrap().starts_with(&old));
}

/// Raw blocks none of which are here yet: where each asked for starts.
struct Coming(Vec<u32>);

impl RawSource for Coming {
    fn read_raw(&mut self, pointer: RawPointer, _: u32) -> Result<Vec<u8>> {
        self.0.push(pointer.offset);
        bad("not here yet")
    }
}

#[test]
fn a_touch_asks_for_every_cell_where_a_read_stops_at_the_first() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let plants = [-30.0, -10.0, 10.0, 30.0].map(|x| plant(x, 5.0, 5.0, 0));
    grid.add(0, &look(), &plants, &mut files).unwrap();
    let bytes = bsp(&grid, &mut files);
    let (mut read_all, mut touched) = (Coming(Vec::new()), Coming(Vec::new()));
    assert!(read(&bytes).positions(&mut read_all).is_err());
    read(&bytes).touch(&mut touched);
    assert_eq!(read_all.0.len(), 1);
    assert_eq!(touched.0.len(), files.0.len());
    assert!(touched.0.len() > 1);
}

#[test]
fn a_grid_grows_about_its_middle_and_no_plant_moves() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let first = plant(-31.0, 5.0, 5.0, 0);
    grid.add(0, &look(), &[first], &mut files).unwrap();
    assert_eq!(grid.cells, 8);
    grid.add(0, &look(), &[plant(200.0, 0.0, 0.0, 0)], &mut files)
        .unwrap();
    assert_eq!(grid.cells, 64);
    let mut back = read(&bsp(&grid, &mut files));
    let stood = back.positions(&mut files).unwrap();
    assert!(
        stood.iter().any(|(_, p)| near(*p, first.position)),
        "{stood:?}"
    );
    // Past the widest grid nothing is laid, and what was there stays.
    let e = back.add(0, &look(), &[plant(2000.0, 0.0, 0.0, 0)], &mut files);
    assert!(e.is_err());
    assert_eq!((back.cells, back.count()), (64, 2));
}

#[test]
fn a_quad_is_its_sprite_about_the_registration_point() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let set = SetLook {
        classes: vec![
            ClassLook {
                kind: PlantKind::Decal,
                variants: vec![variant(1, 1)],
            },
            ClassLook {
                kind: PlantKind::Standing,
                variants: vec![variant(1, 1)],
            },
        ],
    };
    // At size 1 the sprite is a quarter of 256 pixels wide and half of 128
    // high: 0.25 units each way, its point half way along the foot.
    grid.add(
        0,
        &set,
        &[plant(4.0, 4.0, 4.0, 0), plant(4.0, 4.0, 4.0, 1)],
        &mut files,
    )
    .unwrap();
    let mut back = read(&bsp(&grid, &mut files));
    let r = back.leaves.values().next().unwrap().record.unwrap();
    let s = back.section(r, &mut files).unwrap().clone();
    let floats = |b: &[u8], n: usize| (0..n).map(|i| f32_at(b, i * 4)).collect::<Vec<_>>();
    let standing = s.resource(ResourceKind::Block, 72, 0).unwrap();
    let offsets: Vec<_> = standing
        .chunks_exact(48)
        .map(|v| floats(&v[12..], 5))
        .collect();
    let want = [[-0.125, 0.0], [-0.125, 0.25], [0.125, 0.25], [0.125, 0.0]];
    for (o, w) in offsets.iter().zip(want) {
        assert_eq!(o[0], 0.0);
        assert!(
            (o[1] - w[0]).abs() < 1e-5 && (o[2] - w[1]).abs() < 1e-5,
            "{o:?} {w:?}"
        );
        assert_eq!(o[4], 0.0);
    }
    let flat = s.resource(ResourceKind::Block, 8, 0).unwrap();
    let at: Vec<_> = flat.chunks_exact(32).map(|v| floats(v, 5)).collect();
    assert!(
        (at[0][0] - at[3][0] - 0.25).abs() < 1e-4,
        "right of left: {at:?}"
    );
    assert!(
        (at[0][1] - at[1][1] - 0.25).abs() < 1e-4,
        "top over bottom: {at:?}"
    );
    assert!(
        at.iter().all(|v| (v[2] - at[0][2]).abs() < 1e-5),
        "in the ground: {at:?}"
    );
    assert_eq!((at[0][3], at[0][4]), (0.25, 0.0));
    let indices = s.resource(ResourceKind::Block, 16, 0).unwrap();
    let indices: Vec<_> = indices.chunks_exact(2).map(|b| u16_at(b, 0)).collect();
    assert_eq!(indices, [0, 2, 1, 2, 0, 3]);
    assert_eq!(s.section[0x18..0x1a], [0x35, 0x14]);
    assert_eq!(s.section[0x58..0x5a], [0x37, 0x1c]);
}

#[test]
fn a_plant_takes_the_light_of_the_shipped_plant_nearest_it() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    grid.add(0, &look(), &[plant(1.0, 1.0, 1.0, 0)], &mut files)
        .unwrap();
    let r = grid.leaves.values().next().unwrap().record.unwrap();
    let s = grid.section(r, &mut files).unwrap();
    let b = s.resource_mut(ResourceKind::Block, 0, 0).unwrap();
    assert_eq!(u32_at(b, 8), UNLIT.ground, "nothing stood near");
    put_u32(b, 8, 0x0011_2233);
    put_u32(b, 0xc, 0x0044_5566);
    // In the next cell.
    grid.add(0, &look(), &[plant(9.0, 1.0, 1.0, 0)], &mut files)
        .unwrap();
    let at = cell_of(grid.origin, grid.cells, [9.0, 1.0, 1.0]).unwrap();
    let r = grid.leaves[&at].record.unwrap();
    let b = grid.instances(r, &mut files).unwrap();
    assert_eq!((u32_at(&b, 8), u32_at(&b, 0xc)), (0x0011_2233, 0x0044_5566));
}

#[test]
fn a_plant_with_its_own_light_takes_no_neighbours() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let own = |light| Plant {
        lit: Some(Lit { ground: 1, light, fade: 0.5 }),
        ..plant(1.0, 1.0, 1.0, 0)
    };
    grid.add(0, &look(), &[own(2), own(3), plant(1.0, 1.0, 1.0, 0)], &mut files)
        .unwrap();
    let r = grid.leaves.values().next().unwrap().record.unwrap();
    let b = grid.instances(r, &mut files).unwrap();
    let lights: Vec<_> = b.chunks_exact(INSTANCE).map(|b| u32_at(b, 0xc)).collect();
    assert_eq!(lights, [2, 3, UNLIT.light]);
    assert_eq!(f32_at(&b, 0x14), 0.5);
}

#[test]
fn a_corner_is_its_tint_by_as_much_of_the_ground_and_light_as_it_takes() {
    let lit = Lit {
        ground: 0x0080_0000,
        light: 0x00ff_ffff,
        fade: 1.0,
    };
    let mut v = variant(1, 1);
    // Taking nothing, a plant is half its tint.
    assert_eq!(colour(&v, 0.0, lit), 0x0080_8080);
    v.takes = [1.0, 1.0];
    assert_eq!(colour(&v, 0.0, lit), 0x0080_0000);
    v.tints = [0, 0x00ff_ffff];
    assert_eq!(colour(&v, 0.0, lit), 0);
}

#[test]
fn a_variant_is_chosen_by_its_weight_and_the_same_place_chooses_the_same() {
    let look = look();
    for i in 0..50 {
        let p = plant(i as f32, 0.0, 0.0, 2);
        assert_eq!(
            choose(&look, &p).unwrap(),
            (2, 1),
            "the other weighs nothing"
        );
        let any = Plant { class: None, ..p };
        let one = choose(&look, &any).unwrap();
        assert!(one.0 < 3, "class 3 is of a kind nothing lays");
        assert_eq!(one, choose(&look, &any).unwrap());
    }
}

#[test]
fn what_no_level_has_is_refused() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let mut refuse = |set, p| assert!(grid.add(set, &look(), &[p], &mut files).is_err());
    refuse(0, plant(0.0, 0.0, 0.0, 3));
    refuse(0, plant(0.0, 0.0, 0.0, 9));
    refuse(-1, plant(0.0, 0.0, 0.0, 0));
    refuse(
        0,
        Plant {
            cluster: -1,
            ..plant(0.0, 0.0, 0.0, 0)
        },
    );
    refuse(0, plant(f32::NAN, 0.0, 0.0, 0));
    assert_eq!((grid.count(), grid.records.len()), (0, 0));
}

#[test]
fn a_level_with_no_block_or_a_zeroed_one_has_no_plants() {
    let mut bytes = vec![0; CACHE_BLOCK + 8 + HEADER];
    let read = |b: &[u8]| PlantGrid::read(&TagView::new(b, BASE)).unwrap().is_none();
    assert!(read(&bytes));
    put_u32(&mut bytes, CACHE_BLOCK, 1);
    put_u32(&mut bytes, CACHE_BLOCK + 4, BASE + CACHE_BLOCK as u32 + 8);
    assert!(read(&bytes));
}

#[test]
fn a_block_with_a_cell_named_twice_is_refused() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    grid.add(
        0,
        &look(),
        &[plant(1.0, 1.0, 1.0, 0), plant(-1.0, 1.0, 1.0, 0)],
        &mut files,
    )
    .unwrap();
    let mut bytes = bsp(&grid, &mut files);
    let head = (u32_at(&bytes, CACHE_BLOCK + 4) - BASE) as usize;
    let nodes = (u32_at(&bytes, head + 0x24) - BASE) as usize;
    let children: Vec<_> = (0..8)
        .filter(|i| u16_at(&bytes, nodes + i * 2) != NO_CHILD)
        .collect();
    assert_eq!(children.len(), 2);
    let first = u16_at(&bytes, nodes + children[0] * 2);
    put_u16(&mut bytes, nodes + children[1] * 2, first);
    assert!(PlantGrid::read(&TagView::new(&bytes, BASE)).is_err());
}

/// A map's own raw blocks.
struct Local<'a>(&'a [u8]);

impl RawSource for Local<'_> {
    fn read_raw(&mut self, pointer: RawPointer, size: u32) -> Result<Vec<u8>> {
        assert_eq!(pointer.file, ResourceFile::Local);
        let at = pointer.offset as usize;
        Ok(self.0[at..at + size as usize].to_vec())
    }
}

/// A map of one bare BSP, and its datum.
fn bare_level() -> (Vec<u8>, TagId) {
    use map::build::{BspField, TagPayload, TagSet};
    use map::{CacheType, FourCC};
    let mut set = TagSet::new(CacheType::Multiplayer, "bare", "invented\\bare");
    let mut add = |class: &[u8; 4], name: &str, payload| {
        set.add_group(FourCC(*class), None, None);
        set.add_tag(FourCC(*class), name, payload).unwrap()
    };
    let globals = add(b"matg", "globals\\globals", TagPayload::Built(Block::zeroed(0x40)));
    let scenario = add(b"scnr", "invented\\bare", TagPayload::Empty);
    let bsp = add(b"sbsp", "invented\\bare", TagPayload::Built(Block::zeroed(0x300)));
    let section = set.add_bsp(bsp, None);
    let mut descriptor = Block::zeroed(0x44);
    for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        descriptor.fixup(at, FixupKind::Bsp { section, field });
    }
    descriptor.tag_id(0x14, bsp).tag_id(0x1c, TagId::NULL);
    let mut root = Block::zeroed(0x3e0);
    root.block(0x210, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    (set.scenario, set.globals) = (scenario, globals);
    (set.build().unwrap().0, bsp)
}

#[test]
fn a_bsp_is_read_with_its_plants_where_a_build_put_them() {
    use map::Map;
    use map::build::{BspArray, TagSet};
    use std::io::Cursor;
    let (source, bsp) = bare_level();
    let mut map = Map::from_reader(Cursor::new(source.clone())).unwrap();
    let own = map.read_tag_bytes(bsp).unwrap();
    assert_eq!(read_bsp(&mut map, bsp).unwrap(), own, "a level with no plants is read as it is");

    let mut grid = PlantGrid::empty([0.0; 3]);
    let plants = [plant(1.0, 2.0, 3.0, 2), plant(-20.0, 4.0, 0.5, 1)];
    grid.add(0, &look(), &plants, &mut Files::default()).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let array = grid.block(OWNER, &mut |bytes| set.add_raw(bytes, RAW_ALIGN)).unwrap();
    let root = map.tag(bsp).unwrap().location.unwrap().file_offset().unwrap() as u32;
    set.bsp_arrays.push(BspArray { pair: root + CACHE_BLOCK as u32, count: 1, array });
    let (built, layout) = set.build().unwrap();

    let mut map = Map::from_reader(Cursor::new(built.clone())).unwrap();
    let root = map.tag(bsp).unwrap().location.unwrap().address;
    let bytes = read_bsp(&mut map, bsp).unwrap();
    assert_eq!(&bytes[..CACHE_BLOCK], &own[..CACHE_BLOCK]);
    assert!(root + own.len() as u32 <= layout.metadata_base);
    let mut back = PlantGrid::read(&TagView::new(&bytes, root)).unwrap().expect("the plants");
    let stood = back.positions(&mut Local(&built)).unwrap();
    assert_eq!(stood.len(), 2);
    for p in plants {
        assert!(stood.iter().any(|(_, at)| near(*at, p.position)), "{:?}", p.position);
    }
}

fn kinds(_: i8, class: u8) -> Option<PlantKind> {
    look().classes.get(usize::from(class)).map(|c| c.kind)
}

#[test]
fn a_group_draws_its_own_plants_and_their_quads() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let of = |class| [plant(1.0, 1.0, 1.0, class), plant(2.0, 3.0, 1.0, class)];
    for class in [2, 0, 1] {
        grid.add(class as i8, &look(), &of(class), &mut files)
            .unwrap();
    }
    grid.add(3, &look(), &of(2), &mut files).unwrap();
    let mut back = read(&bsp(&grid, &mut files));
    let drawn = back.drawn(&kinds, &mut files).unwrap();
    let got: Vec<_> = drawn
        .iter()
        .map(|d| (d.set, d.class, d.count(), d.vertices.len()))
        .collect();
    let grass = 2 * 4 * 0x1c;
    assert_eq!(
        got,
        [
            (2, 2, 2, grass),
            (0, 0, 2, 0),
            (1, 1, 2, 2 * 4 * 0x14),
            (3, 2, 2, grass)
        ]
    );
    for d in &drawn {
        assert!(near(d.centre, [1.5, 2.0, 1.0]), "{:?}", d.centre);
        assert!(d.radius > 1.0);
        for (b, stands) in d
            .instances
            .chunks_exact(Drawn::INSTANCE)
            .zip([[1.0; 3], [2.0, 3.0, 1.0]])
        {
            assert!(near(unpack_position(u32_at(b, 4), d.corner), stands));
        }
    }
    // The foot of a grass is the head of its vertex.
    let foot = |v: &[u8]| [f32_at(v, 0), f32_at(v, 4), f32_at(v, 8)];
    assert!(near(foot(&drawn[3].vertices[4 * 0x1c..]), [2.0, 3.0, 1.0]));
    // A set nobody knows draws nothing.
    assert!(back.drawn(&|_, _| None, &mut files).unwrap().is_empty());
}

#[test]
fn plants_are_drawn_before_a_build_as_the_build_lays_them() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    grid.add(0, &look(), &[plant(1.0, 1.0, 1.0, 0)], &mut files)
        .unwrap();
    let r = grid.leaves.values().next().unwrap().record.unwrap();
    let s = grid.section(r, &mut files).unwrap();
    let b = s.resource_mut(ResourceKind::Block, 0, 0).unwrap();
    put_u32(b, 8, 0x0011_2233);

    let new = [
        plant(2.0, 1.0, 1.0, 2),
        plant(9.0, 1.0, 1.0, 2),
        plant(40.0, 1.0, 1.0, 1),
    ];
    let mut grids = [grid.clone()];
    let seen = baked(4, &look(), &new, &mut grids, &mut files).unwrap();
    assert_eq!(grids[0].count(), 1, "nothing is added");
    grid.add(4, &look(), &new, &mut files).unwrap();
    let mut built = grid.drawn(&kinds, &mut files).unwrap();
    built.retain(|d| d.set == 4);
    assert_eq!(seen, built);
    assert_eq!(u32_at(&seen[0].instances, 8), 0x0011_2233);
}

#[test]
fn plants_of_a_level_with_none_are_drawn_unlit() {
    let mut files = Files::default();
    let seen = baked(0, &look(), &[plant(5.0, 5.0, 0.0, 0)], &mut [], &mut files).unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(u32_at(&seen[0].instances, 8), UNLIT.ground);
    assert!(
        baked(0, &look(), &[], &mut [], &mut files)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_place_is_known_as_near_as_a_cache_keeps_it() {
    let stand = [[0.5, -3.0, 2.0], [100.253, 0.001, -7.996]];
    let places: Places = stand.into_iter().collect();
    for p in stand {
        let corner = p.map(|v: f32| (v / CELL).floor() * CELL);
        let read = unpack_position(pack_position(p, corner), corner);
        assert!(places.has(read), "{p:?} {read:?}");
    }
    // Either side of a bucket's edge is one place still.
    assert!(places.has([0.4995, -3.0005, 1.9995]));
    assert!(!places.has([0.52, -3.0, 2.0]));
    assert!(!places.has([0.5, -3.0, 2.1]));
    assert!(!Places::default().has([0.0; 3]));
}

#[test]
fn a_group_is_drawn_without_the_plants_somebody_else_draws() {
    let mut files = Files::default();
    let mut grid = PlantGrid::empty([0.0; 3]);
    let at = [[1.0, 1.0, 1.0], [2.0, 3.0, 1.0], [5.0, 3.0, 1.0]];
    let grass = at.map(|[x, y, z]| plant(x, y, z, 2));
    grid.add(0, &look(), &grass, &mut files).unwrap();
    let own = grid.drawn(&kinds, &mut files).unwrap();
    let count = |of: &[Drawn]| of.iter().map(Drawn::count).sum::<usize>();
    assert_eq!(count(&own), 3);
    let theirs: Places = [at[1]].into_iter().collect();
    let left: Vec<Drawn> = own.iter().map(|d| d.without(&theirs)).collect();
    assert_eq!(count(&left), 2);
    for d in &left {
        assert_eq!(d.vertices.len(), d.count() * 4 * 0x1c);
        for (b, quad) in d
            .instances
            .chunks_exact(Drawn::INSTANCE)
            .zip(d.vertices.chunks_exact(4 * 0x1c))
        {
            let stands = unpack_position(u32_at(b, 4), d.corner);
            assert!(!near(stands, at[1]));
            let foot = [f32_at(quad, 0), f32_at(quad, 4), f32_at(quad, 8)];
            assert!(near(foot, stands), "its own quad: {foot:?} {stands:?}");
        }
    }
    let all: Places = at.into_iter().collect();
    assert_eq!(count(&own.iter().map(|d| d.without(&all)).collect::<Vec<_>>()), 0);
}
