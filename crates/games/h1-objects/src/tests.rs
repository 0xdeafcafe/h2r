//! Synthetic tests: invented data only.

use std::io::Cursor;

use h1_map::bsp::{Child, CollisionBsp, Edge, Leaf, Node3d, Surface, Vertex};
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, TagId};

use crate::Converted;
use crate::coll::{convert_collision, sid_name};
use crate::convert::{Tree, local, template_for};
use crate::h1::{CollNode, CollRegion, Collision, Sphere};

fn one_bsp() -> CollisionBsp {
    CollisionBsp {
        nodes: vec![Node3d {
            plane: 0,
            back: Child::Solid,
            front: Child::Leaf(0),
        }],
        planes: vec![[0.0, 0.0, 1.0, 0.5]],
        leaves: vec![Leaf {
            flags: 0,
            ref_count: 0,
            first_ref: u32::MAX,
        }],
        ..Default::default()
    }
}

fn node(name: &str, region: i16, parent: i16, bsps: usize) -> CollNode {
    CollNode {
        name: name.into(),
        region,
        parent,
        next_sibling: -1,
        first_child: -1,
        bsps: vec![one_bsp(); bsps],
    }
}

#[test]
fn templates_pick_the_role_and_the_more_specific_name_first() {
    let t = |g, p| template_for(g, p).unwrap_or("-");
    assert!(t(b"weap", "weapons\\assault rifle\\assault rifle").ends_with("\\smg"));
    assert!(t(b"weap", "weapons\\pistol\\pistol").ends_with("\\magnum"));
    assert!(t(b"weap", "weapons\\plasma pistol\\plasma pistol").ends_with("\\plasma_pistol"));
    assert!(t(b"weap", "weapons\\plasma rifle\\plasma rifle").ends_with("\\plasma_rifle"));
    assert!(t(b"eqip", "powerups\\health pack").ends_with("\\over_shield"));
    assert!(t(b"eqip", "weapons\\frag grenade\\frag grenade").contains("grenade\\frag_grenade"));
    assert!(t(b"proj", "weapons\\plasma grenade\\plasma grenade").contains("plasma_grenade"));
    // Vehicles have no template: every one is built from its definition.
    assert_eq!(t(b"vehi", "vehicles\\ghost\\ghost_mp"), "-");
    // Nor does scenery (converter version 50).
    assert_eq!(t(b"scen", "scenery\\rocks\\boulder\\boulder"), "-");
    assert!(t(b"bipd", "characters\\anything").contains("masterchief"));
    assert_eq!(t(b"proj", "weapons\\assault rifle\\bullet"), "-");
    assert_eq!(sid_name(" Front Left-Tire "), "front_left_tire");
}

#[test]
fn weapon_zoom_rebuilds_from_the_halo1_tag() {
    use crate::{arsenal, h1};
    use h1_map::testing::{self, BASE, Opts, put};

    for (levels, range) in [(0i16, [1.5f32, 3.0]), (1, [2.5, 2.5]), (2, [2.25, 7.5])] {
        let mut fixture = testing::build(&Opts::default());
        // Use the last tag slot for a synthetic weapon root.
        let slot = fixture.data_at.len() - 1;
        let index = h1_map::HEADER_LEN;
        let entry = index + 0x24 + slot * h1_map::TAG_ENTRY_LEN;
        let root = fixture.file.len();
        put(&mut fixture.file, entry, testing::group(b"weap"));
        put(
            &mut fixture.file,
            entry + 0x14,
            BASE + (root - index) as u32,
        );
        fixture.file.resize(root + h1::WEAP_SIZE, 0);
        put(&mut fixture.file, root + 0x48c, h1_map::TagId::NONE.0);
        let length = fixture.file.len();
        put(&mut fixture.file, 8, length as u32);
        put(&mut fixture.file, 0x14, (length - index) as u32);
        fixture.file[root + 0x3da..root + 0x3dc].copy_from_slice(&levels.to_le_bytes());
        put(&mut fixture.file, root + 0x3dc, range[0].to_bits());
        put(&mut fixture.file, root + 0x3e0, range[1].to_bits());

        let map = h1_map::H1Map::from_decompressed(fixture.file).unwrap();
        let tag = &map.tags()[slot];
        let weapon = h1::Weapon::read(&map, tag).unwrap();
        let built = arsenal::weapon(
            &weapon,
            &arsenal::weapon_bytes(&map, tag).unwrap(),
            &arsenal::WeaponParts::default(),
        )
        .unwrap();
        let bytes = &built.bytes;
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(
            i16::from_le_bytes(bytes[0x1fe..0x200].try_into().unwrap()),
            levels,
        );
        let expected_range = if levels == 0 { [0.0, 0.0] } else { range };
        assert_eq!(
            [f32::from_bits(word(0x200)), f32::from_bits(word(0x204))],
            expected_range,
        );
        assert_eq!(word(0x12c) & (1 << 16) != 0, levels == 0);
    }
}

#[test]
fn weapon_hud_references_distinguish_absent_stale_and_wrong_group() {
    use crate::h1::{WEAP_SIZE, Weapon};
    use h1_map::testing::{SCNR_ID, Spec, build_with_extra_tags, group, put};

    let fixture = build_with_extra_tags(
        &Default::default(),
        vec![
            Spec {
                group: b"weap",
                parent: None,
                name: "fixture rifle",
                data: Some(vec![0; WEAP_SIZE]),
            },
            Spec {
                group: b"wphi",
                parent: None,
                name: "fixture hud",
                data: Some(vec![0; crate::h1hud::wphi::SIZE]),
            },
        ],
    );
    let hud_index = fixture.data_at.len() - 1;
    let root = fixture.data_at[hud_index - 1].unwrap();
    let hud = h1_map::TagId(SCNR_ID + hud_index as u32);
    let read = |id: h1_map::TagId| {
        let mut file = fixture.file.clone();
        put(&mut file, root + 0x480, group(b"wphi"));
        put(&mut file, root + 0x48c, id.0);
        let map = h1_map::H1Map::from_decompressed(file).unwrap();
        Weapon::read(&map, &map.tags()[hud_index - 1]).map(|w| w.hud)
    };
    assert_eq!(read(h1_map::TagId::NONE).unwrap(), None);
    assert_eq!(read(hud).unwrap(), Some(hud));
    for id in [h1_map::TagId(hud.0 ^ (1 << 16)), h1_map::TagId(SCNR_ID)] {
        let msg = read(id).unwrap_err().to_string();
        assert!(
            msg.contains("fixture rifle") && msg.to_ascii_lowercase().contains("hud"),
            "{msg}"
        );
    }
}

#[test]
fn scaled_weapon_bitmap_keeps_its_anchor_and_each_authored_axis() {
    use crate::h1hud::{self, Anchor, WeaponEntry, WeaponEntryKind, WeaponState};
    use tags::defs::{self, Defs, Val};
    use tags::effects::function::{Function, FunctionType};

    let e = WeaponEntry {
        wphi: h1_map::TagId(1),
        kind: WeaponEntryKind::Static(WeaponState::TotalAmmo),
        thresholds: [0; 4],
        flash: [0; 24],
        split_flags: 0,
        frame_period: 0,
        screen: 0,
        hidden: false,
        anchor: Anchor::TopRight,
        offset: (30, 12),
        scale: [2.0, 0.25],
        bitmap: Some(h1_map::TagId(9)),
        sequence: 0,
        colour: 0xffff_ffff,
    };
    let mut hud = h1hud::weapon::Interface::new();
    let widget = h1hud::weapon_widget(&e, Some(TagId(9)), TagId(10), TagId(11)).unwrap();
    hud.bitmap(&e, widget).unwrap();
    let def = Defs::builtin().group(FourCC(*b"nhdt")).unwrap();
    let r = defs::from_built(def, &hud.build().unwrap()).unwrap();
    for mode in ["full", "half", "quarter"] {
        assert_eq!(
            r.at(&format!("bitmap_widgets[0].offset_{mode}")),
            Some(&Val::List(vec![Val::Int(-30), Val::Int(12)]))
        );
    }
    let effect = "bitmap_widgets[0].effects[0]";
    assert_eq!(r.at(&format!("{effect}.scale_flags")), Some(&Val::Flags(1)));
    for (field, scale) in [("horizontal_scale_function", 2.0), ("vertical_scale_function", 0.25)] {
        let Some(Val::Data(bytes)) = r.at(&format!("{effect}.{field}")) else {
            panic!("missing scale function {field}");
        };
        let function = Function::parse(bytes).unwrap();
        assert_eq!(function.kind, FunctionType::Constant);
        assert_eq!(function.range, [scale, scale]);
    }
}

#[test]
fn weapon_picture_is_added_to_an_empty_interface_for_both_hands() {
    use crate::h1hud::{Anchor, WEAPON_PICTURE_WIDGET, weapon::Interface};
    use tags::defs::{self, Defs, Target, Val};

    let mut hud = Interface::new();
    hud.picture(TagId(7), TagId(8)).unwrap();
    let def = Defs::builtin().group(FourCC(*b"nhdt")).unwrap();
    let record = defs::from_built(def, &hud.build().unwrap()).unwrap();
    let Some(Val::Block(widgets)) = record.get("bitmap_widgets") else {
        panic!("missing bitmap widgets");
    };
    let [primary, off_hand] = widgets.as_slice() else {
        panic!("expected one picture per hand");
    };
    // A built reference holds no group until the map is written.
    let to = |id| Val::Ref { group: 0, target: Target::Id(TagId(id)) };
    for (row, y) in [(primary, 30), (off_hand, 78)] {
        assert_eq!(row.get("name"), Some(&Val::text(WEAPON_PICTURE_WIDGET)));
        assert_eq!(row.get("bitmap"), Some(&to(7)));
        assert_eq!(row.get("shader"), Some(&to(8)));
        assert_eq!(row.get("anchor"), Some(&Val::Enum(Anchor::TopRight as u32)));
        for mode in ["full", "half", "quarter"] {
            assert_eq!(row.get(&format!("sequence_{mode}")), Some(&Val::Int(0)));
            assert_eq!(row.get(&format!("offset_{mode}")), Some(&Val::List(vec![Val::Int(-4), Val::Int(y)])));
        }
    }
    assert_eq!(primary.get("show_when_c"), Some(&Val::Int(1)));
    assert_eq!(primary.get("hide_when_c"), Some(&Val::Int(0x06)));
    assert_eq!(off_hand.get("show_when_a"), Some(&Val::Flags(0x20)));
    assert_eq!(off_hand.get("hide_when_c"), Some(&Val::Int(0x05)));
}

#[test]
fn the_weapon_picture_has_its_own_transparent_image() {
    use map::build::FixupKind;

    let bitmap = crate::h1hud::weapon::picture_bitmap().unwrap();
    let blocks: Vec<_> = bitmap.root.fixups.iter().filter_map(|f| match &f.kind {
        FixupKind::Block { count, child } => Some((*count, child.bytes.as_slice())),
        _ => None,
    }).collect();
    let [(1, sequence), (1, image)] = blocks.as_slice() else {
        panic!("expected one picture sequence and image");
    };
    assert_eq!(&sequence[0x20..0x24], &[0, 0, 1, 0]);
    assert_eq!(&image[4..8], &[34, 0, 12, 0]);
    assert_eq!(&image[0xc..0xe], &h1_map::bitmap::PixelFormat::A8R8G8B8.raw().to_le_bytes());
    assert_eq!(bitmap.raw.len(), 1);
    assert!(bitmap.raw[0].0.len() >= 34 * 12 * 4);
    assert!(bitmap.raw[0].0.iter().all(|&b| b == 0));
}

#[test]
fn collision_moves_node_bsps_under_region_permutations() {
    // Region "body" has two permutations; node 0 holds a BSP for each,
    // node 1 (no region) none, node 2 one for the first only.
    let c = Collision {
        body_vitality: 75.0,
        shield_vitality: 75.0,
        references: Vec::new(),
        materials: vec!["Skin".into(), "".into()],
        material_types: vec![24, 0],
        regions: vec![CollRegion {
            name: "Body".into(),
            destroyed_effect: None,
            permutations: vec!["base".into(), "damaged".into()],
        }],
        modifiers: 0,
        spheres: vec![Sphere {
            node: -1,
            center: [0.0, 0.0, 0.2],
            radius: 0.2,
        }],
        nodes: vec![
            node("frame", 0, -1, 2),
            node("spare", -1, 0, 0),
            node("arm", 0, 0, 1),
        ],
    };
    let (conv, report) = convert_collision(&c, false).unwrap();
    assert_eq!(
        (
            report.regions,
            report.permutations,
            report.bsps,
            report.bsp_physics
        ),
        (1, 2, 3, 0)
    );
    assert_eq!(report.body_vitality, 75.0);

    let mut set = TagSet::new(CacheType::Multiplayer, "h1test", "invented\\h1test");
    let id = conv.install(&mut set, "invented\\coll").unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let out = tags::collision::Collision::read(&mut map, id).unwrap();
    assert!(out.validate().is_empty(), "{:?}", out.validate());
    let name = |s: tags::StringId| {
        map.strings()
            .get(s.decode().index as usize)
            .cloned()
            .flatten()
            .unwrap_or_default()
    };
    assert_eq!(out.materials.len(), 2);
    assert_eq!(name(out.materials[0]), "skin");
    assert_eq!(out.regions.len(), 1);
    assert_eq!(name(out.regions[0].name), "body");
    let perms = &out.regions[0].permutations;
    assert_eq!(perms.len(), 2);
    assert_eq!(name(perms[1].name), "damaged");
    assert_eq!(perms[0].bsps.len(), 2, "nodes 0 and 2");
    assert_eq!(perms[1].bsps.len(), 1, "node 0 only");
    assert_eq!(perms[0].bsps[1].unknown_00, 2, "the node index");
    assert_eq!(perms[0].bsp_physics_count, 0, "a phmo object has no slots");
    let b = &perms[0].bsps[0];
    assert_eq!((b.nodes.len(), b.planes.len(), b.leaves.len()), (1, 1, 1));
    assert_eq!(b.planes[0].0, [0.0, 0.0, 1.0, 0.5]);
    assert_eq!(out.nodes.len(), 3);
    assert_eq!(name(out.nodes[2].name), "arm");
    assert_eq!((out.nodes[1].region, out.nodes[1].parent), (-1, 0));
    assert_eq!(out.pathfinding_spheres[0].node, -1);
    assert_eq!(out.pathfinding_spheres[0].radius, 0.2);
}

fn tag(group: &[u8; 4], refs: &[(u32, TagId)]) -> Converted {
    let mut root = Block::zeroed(0x10);
    for (at, id) in refs {
        root.tag_ref(*at, *id);
    }
    Converted {
        group: FourCC(*group),
        root,
        raw: Vec::new(),
    }
}

/// Large campaign scenarios allocate the old audio and object salts.
#[test]
fn tree_placeholders_are_distinct_from_every_installed_slot() {
    use crate::convert::{local_index, looping, sound};
    let set = TagSet::new(CacheType::Campaign, "test", "test");
    for i in 0..u16::MAX {
        let slot = usize::from(i);
        let id = TagId(u32::from(set.salt_base.wrapping_add(i)) << 16 | u32::from(i));
        assert_eq!(local_index(id), None);
        assert_ne!(id, sound(slot));
        assert_ne!(id, looping(slot));
        assert_eq!(local_index(local(slot)), Some(slot));
        assert_eq!(local_index(sound(slot)), None);
        assert_eq!(local_index(looping(slot)), None);
    }
}

#[test]
fn tree_audio_pass_leaves_installed_campaign_tags_intact() {
    let mut tree = Tree {
        tags: vec![("test".into(), tag(b"effe", &[(0, TagId(0xfffc_1e88)), (8, TagId(0xfffb_1e87))]))],
        ..Tree::default()
    };
    let mut set = TagSet::new(CacheType::Campaign, "test", "test");
    tree.try_install_audio(&mut set).unwrap();
    let mut ids = Vec::new();
    for fixup in &tree.tags[0].1.root.fixups {
        if let map::build::FixupKind::TagRef(id) = &fixup.kind {
            ids.push(id.0);
        }
    }
    assert_eq!(ids, [0xfffc_1e88, 0xfffb_1e87]);
}

/// A tree's tags reference each other by placeholder; installing gives
/// each its datum, either in new slots or over donor slots.
#[test]
fn tree_placeholders_become_datums() {
    let tree = || Tree {
        tags: vec![
            ("invented\\a".into(), tag(b"mode", &[])),
            ("invented\\b".into(), tag(b"hlmt", &[(0, local(0))])),
            ("invented\\c".into(), tag(b"weap", &[(8, local(1))])),
        ],
        reports: Vec::new(),
        ..Tree::default()
    };
    let check = |set: TagSet, ids: &[TagId]| {
        let (bytes, _) = set.build().unwrap();
        let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
        let w = |map: &mut Map<Cursor<Vec<u8>>>, id: TagId, at: usize| {
            let b = map.read_tag_bytes(id).unwrap();
            u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
        };
        assert_eq!(w(&mut map, ids[1], 4), ids[0].0);
        assert_eq!(w(&mut map, ids[2], 12), ids[1].0);
        assert_eq!(map.tag(ids[2]).unwrap().group, FourCC(*b"weap"));
    };

    let mut set = TagSet::new(CacheType::Multiplayer, "h1test", "invented\\h1test");
    let ids = tree().install(&mut set).unwrap();
    check(set, &ids);

    // Over donors: three placeholder bitmaps give up their slots.
    let mut set = TagSet::new(CacheType::Multiplayer, "h1test", "invented\\h1test");
    set.add_group(FourCC(*b"bitm"), None, None);
    let donors: Vec<TagId> = (0..3)
        .map(|i| {
            set.add_tag(
                FourCC(*b"bitm"),
                &format!("invented\\donor{i}"),
                TagPayload::Built(Block::zeroed(4)),
            )
            .unwrap()
        })
        .collect();
    let ids = tree().install_over(&mut set, &donors).unwrap();
    assert_eq!(ids, donors);
    check(set, &ids);
}

/// A box from `lo` to `hi` as a Halo 1 collision BSP, solid inside: six
/// planes (outward), a node chain whose fronts are open, and the six
/// faces as surfaces with a closed edge structure (each edge has the face
/// on its left, where it runs start to end, and on its right).
fn box_bsp(lo: [f32; 3], hi: [f32; 3]) -> CollisionBsp {
    let corner = |i: usize| -> [f32; 3] {
        std::array::from_fn(|a| if i >> a & 1 == 1 { hi[a] } else { lo[a] })
    };
    let mut planes = Vec::new();
    let mut faces: Vec<Vec<usize>> = Vec::new();
    for a in 0..3 {
        for positive in [true, false] {
            let mut n = [0.0f32; 3];
            n[a] = if positive { 1.0 } else { -1.0 };
            let d = if positive { hi[a] } else { -lo[a] };
            planes.push([n[0], n[1], n[2], d]);
            // The face's corners, counter-clockwise seen from outside.
            let (u, w) = ((a + 1) % 3, (a + 2) % 3);
            let bit = |c: usize, ax: usize, on: bool| if on { c | 1 << ax } else { c & !(1 << ax) };
            let base = if positive { 1 << a } else { 0 };
            let mut ring: Vec<usize> = [(false, false), (true, false), (true, true), (false, true)]
                .iter()
                .map(|&(x, y)| bit(bit(base, u, x), w, y))
                .collect();
            if !positive {
                ring.reverse();
            }
            faces.push(ring);
        }
    }
    // Directed half-edges per face, merged into edges.
    let mut edges: Vec<Edge> = Vec::new();
    let mut slot = std::collections::HashMap::new();
    for (f, ring) in faces.iter().enumerate() {
        for k in 0..4 {
            let (u, v) = (ring[k], ring[(k + 1) % 4]);
            if let Some(&e) = slot.get(&(v, u)) {
                let e: &mut Edge = &mut edges[e];
                e.right_surface = f as u32;
            } else {
                slot.insert((u, v), edges.len());
                edges.push(Edge {
                    start_vertex: u as u32,
                    end_vertex: v as u32,
                    forward_edge: 0,
                    reverse_edge: 0,
                    left_surface: f as u32,
                    right_surface: u32::MAX,
                });
            }
        }
    }
    for (f, ring) in faces.iter().enumerate() {
        let id = |k: usize| {
            let (u, v) = (ring[k % 4], ring[(k + 1) % 4]);
            slot.get(&(u, v)).or(slot.get(&(v, u))).copied().unwrap()
        };
        for k in 0..4 {
            let (e, next) = (id(k), id(k + 1) as u32);
            if edges[e].left_surface == f as u32 {
                edges[e].forward_edge = next;
            } else {
                edges[e].reverse_edge = next;
            }
        }
    }
    let first_edge = |f: usize| {
        slot.get(&(faces[f][0], faces[f][1]))
            .or(slot.get(&(faces[f][1], faces[f][0])))
            .copied()
            .unwrap() as u32
    };
    let surfaces = (0..6)
        .map(|f| Surface {
            plane: f as u32,
            first_edge: first_edge(f),
            flags: 0,
            breakable_surface: -1,
            material: 0,
        })
        .collect();
    let vertices = (0..8)
        .map(|i| Vertex {
            point: corner(i),
            first_edge: edges
                .iter()
                .position(|e| e.start_vertex as usize == i || e.end_vertex as usize == i)
                .unwrap() as u32,
        })
        .collect();
    CollisionBsp {
        nodes: (0..6)
            .map(|i| Node3d {
                plane: i,
                front: Child::Leaf(0),
                back: if i == 5 {
                    Child::Solid
                } else {
                    Child::Node(i + 1)
                },
            })
            .collect(),
        planes,
        leaves: vec![Leaf {
            flags: 0,
            ref_count: 0,
            first_ref: u32::MAX,
        }],
        surfaces,
        edges,
        vertices,
        ..Default::default()
    }
}

/// A crate: one region, one permutation, one node holding a box. Without
/// a physics model the permutation gets one BSP physics slot: the box, the
/// `coll`'s own datum, and MOPP code keying the six faces by index.
#[test]
fn collision_without_a_phmo_gets_bsp_physics_slots() {
    let lo = [-0.5, -0.4, 0.0];
    let hi = [0.5, 0.4, 0.9];
    let src = box_bsp(lo, hi);
    assert!(src.validate().is_empty(), "{:?}", src.validate());
    let c = Collision {
        body_vitality: 0.0,
        shield_vitality: 0.0,
        references: Vec::new(),
        materials: vec!["wood".into()],
        material_types: vec![4],
        regions: vec![CollRegion {
            name: "default".into(),
            destroyed_effect: None,
            permutations: vec!["base".into()],
        }],
        modifiers: 0,
        spheres: Vec::new(),
        nodes: vec![CollNode {
            name: "frame".into(),
            region: 0,
            parent: -1,
            next_sibling: -1,
            first_child: -1,
            bsps: vec![src.clone()],
        }],
    };
    let (conv, report) = convert_collision(&c, true).unwrap();
    assert_eq!((report.bsps, report.bsp_physics), (1, 1));
    assert!(report.mopp_bytes > 0 && report.mopp_bytes % 16 == 0);

    let mut set = TagSet::new(CacheType::Multiplayer, "h1test", "invented\\h1test");
    let id = conv.install(&mut set, "invented\\crate").unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let raw = map.read_tag_bytes(id).unwrap();
    let out = tags::collision::Collision::read(&mut map, id).unwrap();
    assert!(out.validate().is_empty(), "{:?}", out.validate());
    let perm = &out.regions[0].permutations[0];
    assert_eq!(perm.bsp_physics_count, 1);
    let slot = &perm.bsp_physics[0];
    assert_eq!(slot.center, [0.0, 0.0, 0.45]);
    assert_eq!(slot.half_extents, [0.5, 0.4, 0.45]);
    assert_eq!(slot.owner, id.0, "the coll's own datum");
    // The slot array and the code are 16-aligned, as Havok's vectors need.
    let base = map
        .tags()
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .location
        .unwrap()
        .address;
    let word = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
    let perms = word(word(0x20) as usize - base as usize + 8) as usize - base as usize;
    let slots = word(perms + 0x10);
    assert_eq!(slots % 16, 0);
    assert_eq!(word(slots as usize - base as usize + 0x68) % 16, 0);

    // The code keys every face once, and finds each face near its centre.
    let code = mopp::Code::parse(&slot.mopp).unwrap();
    let mut keys = mopp::check::validate(&code.bytecode).unwrap().keys;
    keys.sort();
    keys.dedup();
    assert_eq!(keys, (0..6).collect::<Vec<u32>>());
    let bsp = &perm.bsps[0];
    for f in 0..6 {
        let ring = bsp.surface_ring(f);
        let mid: [f32; 3] = std::array::from_fn(|a| {
            ring.iter().map(|&v| bsp.vertices[v].point[a]).sum::<f32>() / ring.len() as f32
        });
        let got = mopp::query_sphere(&code, mid, 0.01).unwrap();
        assert!(got.contains(&(f as u32)), "face {f}: {got:?}");
    }
    // Far from the box the code emits nothing.
    assert!(
        mopp::query_sphere(&code, [5.0, 5.0, 5.0], 0.1)
            .unwrap()
            .is_empty()
    );

    // The read-back BSP answers points and rays as Halo 1's does.
    use crate::query::{Child as Q, locate, ray};
    for (p, want) in [
        ([0.0, 0.0, 0.5], Q::Solid),
        ([0.0, 0.0, 1.0], Q::Leaf(0)),
        ([0.6, 0.0, 0.5], Q::Leaf(0)),
    ] {
        assert_eq!(locate(bsp, p), Some(want));
        assert_eq!(locate(&src, p), Some(want));
    }
    for (a, b) in [
        ([-2.0, 0.1, 0.3], [2.0, 0.1, 0.3]),
        ([0.1, -2.0, 0.6], [0.1, 2.0, 0.2]),
        ([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]),
        ([2.0, 2.0, 2.0], [3.0, 3.0, 3.0]),
    ] {
        assert_eq!(ray(bsp, a, b).unwrap(), ray(&src, a, b).unwrap());
    }
    // The player's walk into the crate stops at its face (x = -0.5).
    let hit = ray(bsp, [-2.0, 0.0, 0.5], [2.0, 0.0, 0.5])
        .unwrap()
        .unwrap();
    assert!((hit * 4.0 - 2.0 - -0.5).abs() < 1e-5, "{hit}");
}

#[test]
fn hlmt_regions_select_collision_regions_by_name_then_index() {
    use crate::convert::region_map;
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let render = vec![
        ("Hull".to_string(), s(&["base", "damaged"])),
        ("lid".to_string(), s(&["closed"])),
        ("glass".to_string(), s(&["base"])),
    ];
    let coll = vec![
        ("lid".to_string(), s(&["open", "closed"])),
        ("hull".to_string(), s(&["damaged", "base"])),
    ];
    let m = region_map(&render, &coll);
    assert_eq!(m[0], (1, vec![1, 0]), "by name, case and spaces folded");
    assert_eq!(m[1], (0, vec![1]));
    // No `glass` in the coll and no third coll region: none.
    assert_eq!(m[2], (-1, vec![-1]));
    // A renamed region falls back to its index, then the first permutation.
    let m = region_map(
        &[("__base".into(), s(&["a", "b"]))],
        &[("default".into(), s(&["x"]))],
    );
    assert_eq!(m[0], (0, vec![0, 0]));
    assert!(region_map(&render, &[]).iter().all(|r| r.0 == -1));
}

/// The Blood Gulch ghost: one region, `__base` and `~damaged`. With no
/// variant Halo 2 draws among the permutations whose flags bit 0 is clear
/// (`0x0016d280`), so `~damaged` must carry it or half the ghosts spawn
/// wrecked.
#[test]
fn damaged_permutations_stay_out_of_the_random_pick() {
    use crate::rebuild::{self, Permutation, Region};
    let h1 = |name: &str, flags| h1_assets::models::h1::Permutation { name: name.into(), flags, lods: [0; 5] };
    assert!(!crate::convert::not_random(&h1("__base", 0)));
    assert!(crate::convert::not_random(&h1("~damaged", 0)));
    assert!(crate::convert::not_random(&h1("blur", 1)));
    let perm = |name: &str| Permutation {
        name: name.into(),
        collision: 0,
        physics: 0,
        not_random: crate::convert::not_random(&h1(name, 0)),
    };
    let root = rebuild::model(&rebuild::Model {
        render: TagId::NULL,
        collision: None,
        animation: None,
        physics: None,
        nodes: (0, map::build::Block::new(Vec::new())),
        regions: vec![Region {
            name: "__unnamed".into(),
            collision: 0,
            physics: 0,
            permutations: vec![perm("__base"), perm("~damaged")],
        }],
        materials: Vec::new(),
    })
    .unwrap();
    let child = |b: &map::build::Block, at: u32| {
        b.fixups
            .iter()
            .find_map(|f| match &f.kind {
                map::build::FixupKind::Block { count, child } if f.offset == at => Some((*count, child.clone())),
                _ => None,
            })
            .unwrap()
    };
    let (n, regions) = child(&root, 0x70);
    assert_eq!(n, 1);
    let (n, perms) = child(&regions, 8);
    assert_eq!(n, 2);
    // Flags (+4), collision (+5) and physics (+6) permutation of each.
    assert_eq!(perms.bytes[4..7], [0, 0, 0], "__base: picked");
    assert_eq!(perms.bytes[12..15], [1, 0, 0], "~damaged: never picked at random");
}

/// Rebuilt scenery: written from the definitions alone, every field the
/// conversion does not set at its default, nothing pinned.
#[test]
fn rebuilt_scenery_has_only_definition_bytes() {
    use tags::defs::{self, Defs, Target, Val};
    let obj = crate::h1::Object {
        texture_override: 0,
        object_type: 6,
        acceleration_scale: 1.75,
        flags: 4,
        bounding_radius: 2.5,
        bounding_offset: [1.0, 2.0, 3.0],
        model: None,
        animation: None,
        collision: None,
        physics: None,
        modifier_shader: None,
        creation_effect: None,
        attachments: Vec::new(),
        widgets: Vec::new(),
        change_colours: Vec::new(),
    };
    let hlmt = map::TagId(0xe001_0002);
    let (mode_id, bitm) = (map::TagId(0xe001_0003), map::TagId(0xe001_0004));
    let predicted = [
        crate::rebuild::Predicted::RenderModel(mode_id),
        crate::rebuild::Predicted::Bitmap(bitm),
    ];
    let root = crate::rebuild::scenery(&obj, Some(hlmt), &predicted).unwrap();
    let def = Defs::builtin().group(map::FourCC(*b"scen")).unwrap();
    let got = defs::from_built(def, &root).unwrap();
    let mut want = defs::default_record(def);
    want.set("object.object_type", Val::Enum(6)).unwrap();
    want.set("object.flags", Val::Flags(4)).unwrap();
    want.set("object.acceleration_scale", Val::Bytes(1.75f32.to_le_bytes().to_vec())).unwrap();
    want.set("object.bounding_radius", Val::Float(2.5)).unwrap();
    want.set("object.bounding_offset", Val::floats(&[1.0, 2.0, 3.0]))
        .unwrap();
    want.set(
        "object.model",
        Val::Ref {
            group: 0,
            target: Target::Id(hlmt),
        },
    )
    .unwrap();
    // Everything but the predicted resources is the definition default
    // with the fields above set.
    let left: Vec<_> = defs::diff(def, &want, &got)
        .into_iter()
        .filter(|c| !c.path.starts_with("object.predicted_resources"))
        .collect();
    assert_eq!(left, Vec::new());
    // The model first (kind 2, index -1), then its bitmaps (kind 0).
    assert_eq!(
        got.bytes("object.predicted_resources[0].type", 4),
        Some(0xffff_0002u32.to_le_bytes().to_vec())
    );
    assert_eq!(
        got.at("object.predicted_resources[0].tag"),
        Some(&Val::Datum(Target::Id(mode_id)))
    );
    assert_eq!(
        got.bytes("object.predicted_resources[1].type", 4),
        Some(vec![0; 4])
    );
    assert_eq!(
        got.at("object.predicted_resources[1].tag"),
        Some(&Val::Datum(Target::Id(bitm)))
    );
    assert!(got.at("object.predicted_resources[2].tag").is_none());

    // The material list: one per shader, the shader set, null elsewhere.
    let mut mode = map::build::Block::zeroed(0x84);
    crate::rebuild::mode_materials(&mut mode, &[map::TagId(0xe001_0005), map::TagId::NULL])
        .unwrap();
    let m = Defs::builtin().group(map::FourCC(*b"mode")).unwrap();
    let r = defs::from_built(m, &mode).unwrap();
    assert_eq!(
        r.at("materials[0].shader"),
        Some(&Val::Ref {
            group: 0,
            target: Target::Id(map::TagId(0xe001_0005)),
        })
    );
    assert_eq!(
        r.at("materials[1].shader"),
        Some(&Val::Ref {
            group: u32::MAX,
            target: Target::Null,
        })
    );
}

/// Halo 1's change colours in Halo 2's slots: A and C share slot 0, the
/// one the model reads starting there (C on the cyborg, whose Halo 1
/// player colour is C; A elsewhere); B goes to 1, D to 2; always four, so
/// a player's unit takes the player's four colours.
#[test]
fn change_colours_go_to_halo2_slots_with_c_first_when_read() {
    use crate::h1::{ChangeColour, ColourPermutation};
    let one = |v: f32| ChangeColour {
        function: None,
        permutations: vec![ColourPermutation {
            weight: 1.0,
            lower: [v; 3],
            upper: [v; 3],
        }],
    };
    let h1 = [one(0.1), one(0.2), one(0.3), one(0.4)];
    let first = |c: &ChangeColour| c.permutations.first().map(|p| p.lower[0]);
    let a = ChangeColour::halo2_slots(&h1, false);
    assert_eq!(
        a.iter().map(first).collect::<Vec<_>>(),
        [Some(0.1), Some(0.2), Some(0.4), None]
    );
    let c = ChangeColour::halo2_slots(&h1, true);
    assert_eq!(
        c.iter().map(first).collect::<Vec<_>>(),
        [Some(0.3), Some(0.2), Some(0.4), None]
    );
    // The multiplayer cyborg: A and B (functions, no permutation), its
    // armour reading C: four empty slots, the player's colours go in.
    let mp = [ChangeColour::default(), ChangeColour::default()];
    assert_eq!(
        ChangeColour::halo2_slots(&mp, true),
        vec![ChangeColour::default(); 4]
    );
    assert_eq!(ChangeColour::halo2_slots(&[], false).len(), 4);
}

#[test]
fn change_colour_thresholds_keep_zero_weight_and_reject_invalid_ranges() {
    use crate::h1::ChangeColour;
    let row = |threshold: f32| {
        let mut bytes = [0; ChangeColour::PERMUTATION_SIZE];
        bytes[..4].copy_from_slice(&threshold.to_le_bytes());
        bytes
    };
    let colours = ChangeColour::read_permutations(&[&row(0.25), &row(0.25), &row(1.0)]).unwrap();
    assert_eq!(colours.iter().map(|p| p.weight).collect::<Vec<_>>(), [0.25, 0., 0.75]);
    for bad in [0.1, -1., 1.5, f32::NAN, f32::INFINITY] {
        let error = ChangeColour::read_permutations(&[&row(0.25), &row(bad)]).unwrap_err();
        assert!(error.to_string().contains("change colour permutation 1"), "{error}");
    }
}

/// Rebuilt scenery with change colours: `obje +0xac` holds one element
/// per slot, each with Halo 1's permutations (weight, lower, upper bound)
/// as its initial permutations, any variant, and no functions.
#[test]
fn rebuilt_scenery_carries_its_change_colours() {
    use crate::h1::{ChangeColour, ColourPermutation};
    use tags::defs::{self, Defs, Val};
    let tree = ChangeColour {
        function: None,
        permutations: vec![
            ColourPermutation {
                weight: 0.333,
                lower: [1.0, 1.0, 1.0],
                upper: [1.0, 1.0, 1.0],
            },
            ColourPermutation {
                weight: 0.667,
                lower: [0.769, 0.659, 0.4],
                upper: [0.737, 0.675, 0.427],
            },
        ],
    };
    let obj = crate::h1::Object {
        texture_override: 0,
        object_type: 6,
        acceleration_scale: 0.0,
        flags: 0,
        bounding_radius: 2.5,
        bounding_offset: [0.0; 3],
        model: None,
        animation: None,
        collision: None,
        physics: None,
        modifier_shader: None,
        creation_effect: None,
        attachments: Vec::new(),
        widgets: Vec::new(),
        change_colours: ChangeColour::halo2_slots(&[tree], false),
    };
    let root = crate::rebuild::scenery(&obj, None, &[]).unwrap();
    let def = Defs::builtin().group(map::FourCC(*b"scen")).unwrap();
    let got = defs::from_built(def, &root).unwrap();
    let n = |p: &str| match got.at(p) {
        Some(Val::Block(b)) => b.len(),
        other => panic!("{p}: {other:?}"),
    };
    assert_eq!(n("object.change_colors"), 4);
    assert_eq!(n("object.change_colors[0].initial_permutations"), 2);
    for k in 1..4 {
        assert_eq!(n(&format!("object.change_colors[{k}].initial_permutations")), 0);
    }
    assert_eq!(n("object.change_colors[0].functions"), 0);
    let f = |p: &str| match got.bytes(p, 4) {
        Some(b) => f32::from_le_bytes(b[..4].try_into().unwrap()),
        None => panic!("{p}"),
    };
    let p = "object.change_colors[0].initial_permutations[1]";
    assert_eq!(f(&format!("{p}.weight")), 0.667);
    assert_eq!(f(&format!("{p}.color_lower_bound")), 0.769);
    assert_eq!(f(&format!("{p}.color_lower_bound+0x8")), 0.4);
    assert_eq!(f(&format!("{p}.color_upper_bound")), 0.737);
    assert_eq!(f(&format!("{p}.color_upper_bound+0x8")), 0.427);
    // Without change colours the block stays empty, as before.
    let plain = crate::h1::Object {
        change_colours: Vec::new(),
        ..obj
    };
    let root = crate::rebuild::scenery(&plain, None, &[]).unwrap();
    let got = defs::from_built(def, &root).unwrap();
    assert!(matches!(got.at("object.change_colors"), Some(Val::Block(b)) if b.is_empty()));
}

/// A rebuilt vehicle (a10's cryotube and the other Halo 1 vehicles with no
/// template): the `vehi` definition's defaults, the turret role, the
/// header and one seat per Halo 1 seat; it reads back through the
/// definition and writes the same builder tree again.
#[test]
fn rebuilt_vehicle_is_the_definition_with_seats_and_the_turret_role() {
    use crate::rebuild::{
        ROLE_VEHICLE_TYPE, TURRET_PHYSICS_ROLE, TURRET_SEAT_ROLE, VEHI_PHYSICS,
        VEHI_SEATS,
    };
    use tags::defs::{self, Defs, Str, Target, Val};
    let obj = crate::h1::Object {
        texture_override: 0,
        object_type: 1,
        acceleration_scale: 0.0,
        flags: 0,
        bounding_radius: 0.9,
        bounding_offset: [0.0, 0.0, 0.45],
        model: None,
        animation: None,
        collision: None,
        physics: None,
        modifier_shader: None,
        creation_effect: None,
        attachments: Vec::new(),
        widgets: Vec::new(),
        change_colours: Vec::new(),
    };
    let seat = crate::h1::Seat {
        camera_angles: [0; 5],
        rates: [0; 2],
        flags: 0x1d,
        label: "CT-driver".into(),
        marker: "driver".into(),
        camera_marker: "camera".into(),
        camera_tracks: Vec::new(),
    };
    let hlmt = map::TagId(0xe001_0002);
    let mode = map::TagId(0xe001_0003);
    let bitmap = map::TagId(0xe001_0004);
    let predicted = [
        crate::rebuild::Predicted::RenderModel(mode),
        crate::rebuild::Predicted::Bitmap(bitmap),
    ];
    let weapon = map::TagId(0xe001_0005);
    let markers = vec!["driver".to_string(), "driver enter".to_string(), "camera".to_string()];
    let seats = [crate::rebuild::seat_names(&seat, &markers)];
    let root = crate::rebuild::vehicle(&crate::rebuild::VehicleSpec {
        source: &[],
        references: &[],
        object: &obj,
        bounds: None,
        hlmt: Some(hlmt),
        seats: &seats,
        predicted: &predicted,
        camera_field_of_view: 1.2,
        vehicle_type: ROLE_VEHICLE_TYPE as u16,
        flags: 0xdead_00c0,
        weapons: &[weapon],
        attachments: &[],
        functions: &[],
        creation_effect: None,
    })
    .unwrap();
    let def = Defs::builtin().group(map::FourCC(*b"vehi")).unwrap();
    let got = defs::from_built(def, &root).unwrap();
    // Written again from what was read, it reads back the same and has
    // the same fixups (a reference's group word under a fixup is the
    // builder's to fill, so `from_built` reads it as 0).
    let again = defs::to_built(def, &got, &mut |_| None).unwrap();
    assert_eq!(again.fixups, root.fixups);
    assert_eq!(defs::from_built(def, &again).unwrap(), got);

    let word = |w: u32| Val::Bytes(w.to_le_bytes().to_vec());
    let mut want = defs::default_record(def);
    want.set("unit.obje.object_type", Val::Enum(1)).unwrap();
    want.set("unit.obje.bounding_radius", Val::Float(0.9))
        .unwrap();
    want.set("unit.obje.bounding_offset", Val::floats(&[0.0, 0.0, 0.45]))
        .unwrap();
    want.set(
        "unit.obje.model",
        Val::Ref {
            group: 0,
            target: Target::Id(hlmt),
        },
    )
    .unwrap();
    want.set("vehicle_type", Val::Enum(ROLE_VEHICLE_TYPE))
        .unwrap();
    let mut s = defs::default_record(def.child(VEHI_SEATS).unwrap());
    for (p, w) in TURRET_SEAT_ROLE {
        s.set(p, word(*w)).unwrap();
    }
    // Halo 1's reach (the retail turret's too) and no look test.
    s.set("entry_radius", word(crate::rebuild::H1_ENTRY_RADIUS.to_bits())).unwrap();
    s.set("entry_marker_facing_angle", word(std::f32::consts::PI.to_bits())).unwrap();
    // The label is the rider's mode as the converted graphs name it.
    s.set("label", Val::text("c_turret_ap_d")).unwrap();
    s.set("seat_marker_name", Val::text("driver")).unwrap();
    // Marker names as the converted model keeps them (Halo 1's).
    s.set("entry_marker_name", Val::text("driver enter")).unwrap();
    s.set("camera_marker_name", Val::text("camera")).unwrap();
    // Halo 1's seat flags: the driver's, so the rider drives.
    s.set("flags", word(0x1d)).unwrap();
    want.set(VEHI_SEATS, Val::Block(vec![s])).unwrap();
    let pr = def.child("unit.obje.predicted_resources").unwrap();
    let res = [(0xffff_0002u32, mode), (0, bitmap)]
        .iter()
        .map(|(w, id)| {
            let mut x = defs::default_record(pr);
            x.set("type", word(*w)).unwrap();
            x.set("tag", Val::Datum(Target::Id(*id))).unwrap();
            x
        })
        .collect();
    want.set("unit.obje.predicted_resources", Val::Block(res))
        .unwrap();
    let mut p = defs::default_record(def.child(VEHI_PHYSICS).unwrap());
    for (q, w) in TURRET_PHYSICS_ROLE {
        p.set(q, word(*w)).unwrap();
    }
    want.set(VEHI_PHYSICS, Val::Block(vec![p])).unwrap();
    want.set("unit.camera_field_of_view", Val::Float(1.2))
        .unwrap();
    // Halo 1's flags: the low half only (the turret tables have no high
    // half).
    want.set("vehicle_flags", Val::Flags(0xc0)).unwrap();
    let mut w = defs::default_record(def.child("unit.weapons").unwrap());
    w.set(
        "weapon",
        Val::Ref {
            group: 0,
            target: Target::Id(weapon),
        },
    )
    .unwrap();
    want.set("unit.weapons", Val::Block(vec![w])).unwrap();
    assert_eq!(defs::diff(def, &want, &got), Vec::new());
    assert_eq!(
        got.at("seats[0].label"),
        Some(&Val::String(Str::Text("c_turret_ap_d".into())))
    );
    // References a fresh vehicle must not point at tag 0: the two the
    // schema could not see are null references, not zero words.
    for r in ["suspension_sound", "vehicle_material_effects"] {
        assert_eq!(
            got.at(r),
            Some(&Val::Ref {
                group: u32::MAX,
                target: Target::Null
            }),
            "{r}"
        );
    }
}

/// A Halo 1 camera track becomes a Halo 2 `trak` with the same points, in
/// order, each orientation the conjugate, and reads back through the
/// definition. Halo 1's orientations (here its warthog's top, middle and
/// bottom points) look up at the top of the track; converted, the
/// elevation the engine searches by rises along it, as on retail tracks.
#[test]
fn camera_track_keeps_halo_1s_control_points() {
    use std::f32::consts::FRAC_1_SQRT_2;
    use tags::defs::{self, Defs, Val};
    let h1 = crate::h1::CameraTrack {
        flags: 0,
        points: vec![
            ([0.5, 0.0, 3.5], [0.0, -FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2]),
            ([-2.75, 0.0, 0.68], [0.0, 0.0, 0.0, 1.0]),
            ([-1.0, 0.0, -0.18], [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2]),
        ],
    };
    let root = crate::rebuild::camera_track(&h1).unwrap();
    let def = Defs::builtin().group(map::FourCC(*b"trak")).unwrap();
    // Root 0xc, then 0x1c per point (V: every retail track's size).
    assert_eq!(def.size, 0xc);
    assert_eq!(def.child("control_points").unwrap().size, 0x1c);
    let got = defs::from_built(def, &root).unwrap();
    assert_eq!(got.at("flags"), Some(&Val::Int(0)));
    for (i, (p, q)) in h1.points.iter().enumerate() {
        assert_eq!(
            got.at(&format!("control_points[{i}].position")),
            Some(&Val::floats(p))
        );
        assert_eq!(
            got.at(&format!("control_points[{i}].orientation")),
            Some(&Val::floats(&[-q[0], -q[1], -q[2], q[3]]))
        );
    }
    assert!(got.at("control_points[3].position").is_none());
    let elevation = |q: [f32; 4]| crate::rebuild::camera_elevation(q).to_degrees();
    // As stored, Halo 1's first point looks straight up.
    assert!((elevation(h1.points[0].1) - 90.0).abs() < 0.1);
    let conv: Vec<f32> = (0..3)
        .map(|i| match got.at(&format!("control_points[{i}].orientation")) {
            Some(Val::List(q)) => {
                let q: Vec<f32> = q
                    .iter()
                    .map(|v| match v {
                        Val::Float(f) => *f,
                        other => panic!("component {other:?}"),
                    })
                    .collect();
                elevation([q[0], q[1], q[2], q[3]])
            }
            other => panic!("orientation {other:?}"),
        })
        .collect();
    assert!((conv[0] + 90.0).abs() < 0.1, "{conv:?}");
    assert!(conv[1].abs() < 0.1, "{conv:?}");
    assert!((conv[2] - 90.0).abs() < 0.1, "{conv:?}");
    let again = defs::to_built(def, &got, &mut |_| None).unwrap();
    assert_eq!(defs::from_built(def, &again).unwrap(), got);
}

#[test]
fn device_times_become_rates_per_second() {
    use crate::rebuild::{INSTANT_RATE, device_rates};
    // a10's small door: power 2 s, accel 2 s; position 0.8 s, accel 0.2 s;
    // nothing depowered.
    let r = device_rates(&[2.0, 2.0, 0.8, 0.2, 0.0, 0.0]);
    assert_eq!(r, [0.5, 0.5, 1.25, 5.0, 0.0, INSTANT_RATE]);
}

fn h1_device(group: &[u8; 4]) -> crate::h1::Device {
    crate::h1::Device {
        group: h1_map::Group::new(group),
        object: crate::h1::Object {
            texture_override: 0,
            object_type: 7,
            acceleration_scale: 0.0,
            flags: 0,
            bounding_radius: 1.5,
            bounding_offset: [0.0, 0.0, 1.0],
            model: None,
            animation: None,
            collision: None,
            physics: None,
            modifier_shader: None,
            creation_effect: None,
            attachments: Vec::new(),
            widgets: Vec::new(),
            change_colours: Vec::new(),
        },
        flags: 1,
        times: [0.0, 0.0, 4.0, 0.0, 0.0, 0.0],
        delay_time: 0.5,
        activation_radius: 2.6,
        machine: (group == b"mach").then_some(crate::h1::Machine {
            machine_type: 2,
            flags: 3,
            door_open_time: 1.5,
            collision_response: 1,
            elevator_node: 1,
        }),
        control: (group == b"ctrl").then_some(crate::h1::Control {
            control_type: 1,
            trigger: 0,
            value: 0.0,
        }),
    }
}

#[test]
fn rebuilt_devices_are_their_definitions() {
    use crate::rebuild::{CONTROL_TYPE, FIXTURE_MACHINE_TYPE, MACHINE_TYPE, device};
    use tags::defs::{self, Defs, Val};
    let hlmt = map::TagId(0xe001_0002);
    for (h1, h2, ty, machine_type) in [
        (b"mach", b"mach", MACHINE_TYPE, Some(2)),
        (b"lifi", b"mach", MACHINE_TYPE, Some(FIXTURE_MACHINE_TYPE)),
        (b"ctrl", b"ctrl", CONTROL_TYPE, None),
    ] {
        let root = device(&h1_device(h1), Some(hlmt), &[]).unwrap();
        let def = Defs::builtin().group(map::FourCC(*h2)).unwrap();
        let got = defs::from_built(def, &root).unwrap();
        let again = defs::to_built(def, &got, &mut |_| None).unwrap();
        assert_eq!(again.fixups, root.fixups, "{}", map::FourCC(*h1));
        assert_eq!(got.at("devi.obje.object_type"), Some(&Val::Enum(ty)));
        assert_eq!(got.at("devi.position_rate"), Some(&Val::Float(0.25)));
        assert_eq!(
            got.at("devi.position_acceleration_rate"),
            Some(&Val::Float(crate::rebuild::INSTANT_RATE))
        );
        assert_eq!(got.at("devi.activation_radius"), Some(&Val::Float(2.6)));
        assert_eq!(got.at("devi.device_flags"), Some(&Val::Int(1)));
        match machine_type {
            Some(t) => assert_eq!(got.at("machine_type"), Some(&Val::Enum(t))),
            None => assert_eq!(got.at("control_type"), Some(&Val::Int(1))),
        }
        if h1 == b"mach" {
            assert_eq!(got.at("door_open_time"), Some(&Val::Float(1.5)));
            assert_eq!(got.at("elevator_node"), Some(&Val::Int(1)));
        }
        assert!(
            root.fixups
                .iter()
                .any(|f| f.offset == 0x34 && f.kind == map::build::FixupKind::TagRef(hlmt)),
            "the model"
        );
    }
}

#[test]
fn stand_in_physics_model_is_one_sphere_on_one_body() {
    use tags::defs::{self, Defs, Val};
    let root =
        crate::rebuild::sphere_physics(0.05, [0.0, 0.0, 0.05], 1000.0, "hard_metal_thin_hum")
            .unwrap();
    let def = Defs::builtin().group(map::FourCC(*b"phmo")).unwrap();
    let got = defs::from_built(def, &root).unwrap();
    let again = defs::to_built(def, &got, &mut |_| None).unwrap();
    assert_eq!(again.fixups.len(), root.fixups.len());
    let Some(Val::Block(bodies)) = got.at("rigid_bodies") else {
        panic!()
    };
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0].get("shape_type"), Some(&Val::Int(0)), "a sphere");
    assert_eq!(bodies[0].get("shape_index"), Some(&Val::Int(0)));
    assert_eq!(bodies[0].get("node"), Some(&Val::Int(-1)));
    let Some(Val::List(i)) = bodies[0].get("inertia_tensor_x") else {
        panic!()
    };
    assert_eq!(i[0], Val::Float(0.4 * 1000.0 * 0.05 * 0.05));
    let Some(Val::Block(spheres)) = got.at("spheres") else {
        panic!()
    };
    assert_eq!(spheres.len(), 1);
    assert_eq!(spheres[0].get("radius"), Some(&Val::Float(0.05)));
    let Some(Val::Block(regions)) = got.at("regions") else {
        panic!()
    };
    assert_eq!(regions.len(), 1, "the hlmt's physics region 0");
    let Some(Val::Block(materials)) = got.at("materials") else {
        panic!()
    };
    assert_eq!(materials.len(), 1, "the sphere's material 0");
}

/// An L of two boxes, `[0,2]x[0,1]x[0,1]` and `[0,1]x[1,2]x[0,1]`, as a
/// Halo 2 form collision BSP: leaves outside, missing children inside.
fn l_shape() -> tags::collision::Bsp {
    use tags::collision::{Bsp, Child as C, Node3d as N, Plane, Vertex as V};
    let planes = vec![
        Plane([0.0, 0.0, 1.0, 0.0]),
        Plane([0.0, 0.0, 1.0, 1.0]),
        Plane([1.0, 0.0, 0.0, 0.0]),
        Plane([0.0, 1.0, 0.0, 0.0]),
        Plane([0.0, 1.0, 0.0, 1.0]),
        Plane([1.0, 0.0, 0.0, 2.0]),
        Plane([1.0, 0.0, 0.0, 1.0]),
        Plane([0.0, 1.0, 0.0, 2.0]),
    ];
    let n = |plane, back, front| N { plane, back, front };
    let nodes = vec![
        n(0, C::Leaf(0), C::Node(1)),
        n(1, C::Node(2), C::Leaf(0)),
        n(2, C::Leaf(0), C::Node(3)),
        n(3, C::Leaf(0), C::Node(4)),
        n(4, C::Node(5), C::Node(6)),
        n(5, C::None, C::Leaf(0)),
        n(6, C::Node(7), C::Leaf(0)),
        n(7, C::None, C::Leaf(0)),
    ];
    let vertices = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 1.0]]
        .into_iter()
        .map(|point| V { point, edge: 0 })
        .collect();
    Bsp {
        nodes,
        planes,
        vertices,
        ..Default::default()
    }
}

fn inside(h: &crate::physics::Hull, p: [f32; 3]) -> bool {
    h.planes
        .iter()
        .all(|pl| pl[0] * p[0] + pl[1] * p[1] + pl[2] * p[2] + pl[3] <= 1e-4)
}

#[test]
fn solid_cells_are_the_bsp_s_solid_space() {
    let cells = crate::physics::solid_cells(&l_shape());
    assert_eq!(cells.len(), 2);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    assert!(near(cells[0].volume, 2.0) && near(cells[1].volume, 1.0));
    assert_eq!((cells[0].vertices.len(), cells[0].planes.len()), (8, 6));
    assert!(near(cells[0].centroid[0], 1.0) && near(cells[1].centroid[1], 1.5));
    // A 2x1x1 box of unit density: Ixx = m (1 + 1) / 12.
    assert!(near(cells[0].inertia[0][0], 2.0 * 2.0 / 12.0));
    assert!(near(cells[0].inertia[1][1], 2.0 * 5.0 / 12.0));
    for h in &cells {
        for v in &h.vertices {
            assert!(inside(h, *v), "every corner inside its own planes");
        }
    }
    let solid = |p: [f32; 3]| cells.iter().any(|h| inside(h, p));
    assert!(solid([1.5, 0.5, 0.5]) && solid([0.5, 1.5, 0.5]));
    assert!(!solid([1.5, 1.5, 0.5]), "the L's notch is open");
    // The model of the two: mass, centre and parallel-axis inertia.
    let (m, c, i) = crate::physics::mass_properties(&cells, 10.0);
    assert!(near(m, 30.0));
    assert!(near(c[0], (2.0 * 1.0 + 0.5) / 3.0) && near(c[2], 0.5));
    assert!((i[0][1] - i[1][0]).abs() < 1e-4, "symmetric");
    // One enclosing piece holds every corner and cuts the notch's corner.
    let e = crate::physics::enclosing(&cells).unwrap();
    for h in &cells {
        for v in &h.vertices {
            assert!(inside(&e, *v));
        }
    }
    assert!(!inside(&e, [1.9, 1.9, 0.5]));
}

/// A vehicle's collision node becomes one piece (`Converter::built_physics`
/// through `physics::enclosed`): the L's two cells as one convex piece
/// that holds every corner and keeps the cells' floor, so the body touches
/// the ground as one convex agent where the cells were two. No cell gives
/// nothing to enclose and stays empty.
#[test]
fn a_vehicle_node_s_cells_become_one_enclosing_piece() {
    let cells = crate::physics::solid_cells(&l_shape());
    assert_eq!(cells.len(), 2);
    let floor = |hs: &[crate::physics::Hull]| {
        hs.iter().flat_map(|h| h.vertices.iter()).map(|v| v[2]).fold(f32::INFINITY, f32::min)
    };
    let one = crate::physics::enclosed(cells.clone());
    assert_eq!(one.len(), 1);
    for h in &cells {
        for v in &h.vertices {
            assert!(inside(&one[0], *v));
        }
    }
    assert!((floor(&one) - floor(&cells)).abs() < 1e-4);
    assert!(crate::physics::enclosed(Vec::new()).is_empty());
}

#[test]
fn built_physics_model_round_trips_with_every_piece() {
    use crate::physics::{Hull, Transform};
    use crate::rebuild::{Body, PhysNode, physics_model};
    use tags::defs::{self, Defs, Val};
    let cells = crate::physics::solid_cells(&l_shape());
    // A 26-sided piece: more corners than the inline twelve.
    let mut planes = Vec::new();
    for x in -1i32..=1 {
        for y in -1i32..=1 {
            for z in -1i32..=1 {
                if (x, y, z) != (0, 0, 0) {
                    let n = [f64::from(x), f64::from(y), f64::from(z)];
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    planes.push(([n[0] / l, n[1] / l, n[2] / l], -1.0));
                }
            }
        }
    }
    let round = crate::physics::hull(&planes).unwrap();
    assert!(round.vertices.len() > 12);
    let moved = |h: &Hull, x: f32| {
        h.transformed(&Transform {
            t: [x, 0.0, 0.0],
            ..Transform::IDENTITY
        })
    };
    let five: Vec<Hull> = (0..5).map(|k| moved(&cells[1], 3.0 * k as f32)).collect();
    let bodies = [
        Body {
            node: 1,
            pieces: vec![cells[0].clone()],
            mass: 100.0,
        },
        Body {
            node: 2,
            pieces: vec![round.clone(), cells[1].clone()],
            mass: 50.0,
        },
        Body {
            node: 0,
            pieces: five,
            mass: 10.0,
        },
    ];
    let node = |name: &str, parent, next_sibling, first_child| PhysNode {
        name: name.into(),
        parent,
        next_sibling,
        first_child,
    };
    let nodes = [
        node("root", -1, -1, 1),
        node("a", 0, 2, -1),
        node("b", 0, -1, -1),
    ];
    let root = physics_model(&bodies, &nodes, crate::rebuild::DEVICE_BODY, &[]).unwrap();
    let def = Defs::builtin().group(map::FourCC(*b"phmo")).unwrap();
    let got = defs::from_built(def, &root).unwrap();
    let again = defs::to_built(def, &got, &mut |_| None).unwrap();
    assert_eq!(again.bytes, root.bytes);
    assert_eq!(again.fixups.len(), root.fixups.len());
    let block = |path: &str| match got.at(path) {
        Some(Val::Block(b)) => b.clone(),
        other => panic!("{path}: {other:?}"),
    };
    let int = |r: &tags::defs::Record, f: &str| match r.get(f) {
        Some(Val::Int(i)) => *i,
        other => panic!("{f}: {other:?}"),
    };
    let rbs = block("rigid_bodies");
    assert_eq!(rbs.len(), 3);
    assert_eq!(
        (int(&rbs[0], "shape_type"), int(&rbs[0], "shape_index")),
        (4, 0)
    );
    assert_eq!(
        (int(&rbs[1], "shape_type"), int(&rbs[1], "shape_index")),
        (0xe, 0)
    );
    assert_eq!(
        (int(&rbs[2], "shape_type"), int(&rbs[2], "shape_index")),
        (0xe, 1)
    );
    assert_eq!(
        rbs.iter().map(|b| int(b, "node")).collect::<Vec<_>>(),
        [1, 2, 0]
    );
    // The body words: flags in `+0x18`'s low half, the motion in its high
    // half, `+0x1e` in `+0x1c`'s high half.
    let words = |r: &tags::defs::Record| {
        (r.bytes("flags", 4).unwrap(), r.bytes("no_phantom_body_index", 4).unwrap())
    };
    assert!(rbs.iter().all(|b| words(b) == (vec![0, 0, 2, 0], vec![0, 0, 5, 0])));
    let biped = physics_model(&bodies, &nodes, crate::rebuild::BIPED_BODY, &[]).unwrap();
    let biped = defs::from_built(def, &biped).unwrap();
    let Some(Val::Block(brbs)) = biped.at("rigid_bodies") else {
        panic!()
    };
    assert!(brbs.iter().all(|b| words(b) == (vec![3, 0, 2, 0], vec![0, 0, 1, 0])));
    assert_eq!(got.at("mass"), Some(&Val::Float(160.0)));
    let polys = block("polyhedra");
    assert_eq!(polys.len(), 1 + 2 + 5);
    let lists = block("lists");
    assert_eq!(
        int(&lists[0], "child_capacity"),
        0x8000_0004,
        "two children inline"
    );
    assert_eq!(int(&lists[0], "inline_child_index_1"), 2);
    assert_eq!(
        int(&lists[1], "child_capacity"),
        0x8000_0005,
        "five from the block"
    );
    let children = block("list_children");
    assert_eq!(
        children
            .iter()
            .map(|c| int(c, "shape_index"))
            .collect::<Vec<_>>(),
        [3, 4, 5, 6, 7]
    );
    // The big piece takes its corners from the root block, the rest inline;
    // every piece's planes come from the root block in order.
    let groups = round.vertices.len().div_ceil(4);
    assert_eq!(
        int(&polys[1], "four_vector_capacity"),
        0x8000_0000 | groups as i64
    );
    assert_eq!(block("four_vectors").len(), groups);
    assert_eq!(int(&polys[0], "four_vector_capacity"), 0x8000_0003);
    let all = [&cells[0], &round, &cells[1]];
    let plane_total: usize =
        all.iter().map(|h| h.planes.len()).sum::<usize>() + 5 * cells[1].planes.len();
    assert_eq!(block("plane_equations").len(), plane_total);
    // Corners read back lie inside the planes read back.
    let floats = |r: &tags::defs::Record, f: &str| -> Vec<f32> {
        match r.get(f) {
            Some(Val::List(v)) => v
                .iter()
                .map(|x| match x {
                    Val::Float(f) => *f,
                    _ => panic!(),
                })
                .collect(),
            other => panic!("{f}: {other:?}"),
        }
    };
    let pe = block("plane_equations");
    let x = floats(&polys[0], "inline_x_0");
    let y = floats(&polys[0], "inline_y_0");
    let z = floats(&polys[0], "inline_z_0");
    for k in 0..4 {
        for p in &pe[..6] {
            let n = floats(p, "normal");
            let Some(Val::Float(w)) = p.get("w") else {
                panic!()
            };
            assert!(n[0] * x[k] + n[1] * y[k] + n[2] * z[k] + w <= 1e-4);
        }
    }
    let regions = block("regions");
    let Some(Val::Block(perms)) = regions[0].get("permutations") else {
        panic!()
    };
    let Some(Val::Block(members)) = perms[0].get("rigid_bodies") else {
        panic!()
    };
    assert_eq!(members.len(), 3, "every body in the one permutation");
    let ns = block("nodes");
    assert_eq!(ns.len(), 3);
    assert_eq!(
        ["flags", "parent", "next_sibling", "first_child"].map(|f| ns[1].get(f).cloned()),
        [0, 0, 2, -1].map(|v| Some(Val::Int(v)))
    );
    // No joints asked for: no edges or constraints.
    assert!(block("node_edges").is_empty() && block("ragdoll_constraints").is_empty());
}

#[test]
fn biped_carries_each_source_word_and_leaves_unmapped_fields_at_default() {
    use crate::rebuild::{BIPED_TYPE, BIPED_WORDS};
    use tags::defs::{self, Defs, Target, Val};
    let obj = crate::h1::Object {
        texture_override: 0,
        object_type: 0,
        acceleration_scale: 0.0,
        flags: 0,
        bounding_radius: 0.7,
        bounding_offset: [0.0, 0.0, 0.3],
        model: None,
        animation: None,
        collision: None,
        physics: None,
        modifier_shader: None,
        creation_effect: None,
        attachments: Vec::new(),
        widgets: Vec::new(),
        change_colours: Vec::new(),
    };
    let unit = crate::h1::Unit {
        hud_interfaces: Vec::new(),
        group: h1_map::Group::new(b"bipd"),
        object: obj,
        camera_field_of_view: 1.25,
        biped_words: BIPED_WORDS
            .iter()
            .map(|w| (w.1, (w.1 as f32).to_bits()))
            .collect(),
        seats: Vec::new(),
        camera_tracks: Vec::new(),
        size: None,
        references: Vec::new(),
    };
    let hlmt = map::TagId(0xe001_0002);
    let mode = map::TagId(0xe001_0003);
    let predicted = [crate::rebuild::Predicted::RenderModel(mode)];
    let root = crate::rebuild::biped(
        &unit,
        Some(hlmt),
        &predicted,
        &crate::rebuild::BipedParts::default(),
    )
    .unwrap();
    let d = Defs::builtin().group(map::FourCC(*b"bipd")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    let again = defs::to_built(d, &r, &mut |_| None).unwrap();
    assert_eq!(defs::from_built(d, &again).unwrap(), r);
    let word = |p: &str| match r.bytes(p, 4) {
        Some(b) => u32::from_le_bytes(b[..4].try_into().unwrap()),
        None => panic!("{p}"),
    };
    assert_eq!(r.at("unit.obje.object_type"), Some(&Val::Enum(BIPED_TYPE)));
    assert_eq!(r.at("unit.obje.bounding_radius"), Some(&Val::Float(0.7)));
    assert_eq!(r.at("unit.camera_field_of_view"), Some(&Val::Float(1.25)));
    assert!(matches!(
        r.at("unit.obje.model"),
        Some(Val::Ref { target: Target::Id(id), .. }) if *id == hlmt
    ));
    assert_eq!(word("boost_peak_power"), 0);
    for (path, at) in BIPED_WORDS {
        assert_eq!(word(path), (*at as f32).to_bits(), "{path}");
    }
    assert!(
        BIPED_WORDS
            .iter()
            .all(|w| !crate::rebuild::BIPED_LANDING.iter().any(|l| l.0 == w.0)),
        "the landing thresholds are their own table, each word copied once"
    );
    assert!(matches!(r.at("unit.powered_seats"), Some(Val::Block(entries)) if entries.is_empty()));
    let Some(Val::Block(pr)) = r.at("unit.obje.predicted_resources") else {
        panic!()
    };
    assert_eq!(pr.len(), 1);
}

/// A Halo 1 biped unit holding `words` (Halo 1 offset, word) and no
/// collision size.
fn biped_unit(words: Vec<(usize, u32)>) -> crate::h1::Unit {
    crate::h1::Unit {
        hud_interfaces: Vec::new(),
        group: h1_map::Group::new(b"bipd"),
        object: crate::h1::Object {
            texture_override: 0,
            object_type: 0,
            acceleration_scale: 0.0,
            flags: 0,
            bounding_radius: 0.7,
            bounding_offset: [0.0; 3],
            model: None,
            animation: None,
            collision: None,
            physics: None,
            modifier_shader: None,
            creation_effect: None,
            attachments: Vec::new(),
            widgets: Vec::new(),
            change_colours: Vec::new(),
        },
        camera_field_of_view: 1.2,
        biped_words: words,
        seats: Vec::new(),
        camera_tracks: Vec::new(),
        size: None,
        references: Vec::new(),
    }
}

/// A biped with `jump_velocity` and the landing thresholds set from the
/// given Halo 1 values (per tick for the jump).
fn biped_with_fall_words(jump_per_tick: f32, landing: [f32; 3]) -> tags::defs::Record {
    use crate::rebuild::{BIPED_LANDING, BIPED_RATES};
    use tags::defs::{self, Defs};
    let unit = crate::h1::Unit {
        hud_interfaces: Vec::new(),
        group: h1_map::Group::new(b"bipd"),
        object: crate::h1::Object {
            texture_override: 0,
            object_type: 0,
            acceleration_scale: 0.0,
            flags: 0,
            bounding_radius: 0.7,
            bounding_offset: [0.0; 3],
            model: None,
            animation: None,
            collision: None,
            physics: None,
            modifier_shader: None,
            creation_effect: None,
            attachments: Vec::new(),
            widgets: Vec::new(),
            change_colours: Vec::new(),
        },
        camera_field_of_view: 1.25,
        biped_words: BIPED_RATES
            .iter()
            .filter(|w| w.0 == "jump_velocity")
            .map(|w| (w.1, jump_per_tick.to_bits()))
            .chain(BIPED_LANDING.iter().zip(landing).map(|(w, v)| (w.1, v.to_bits())))
            .collect(),
        seats: Vec::new(),
        camera_tracks: Vec::new(),
        size: None,
        references: Vec::new(),
    };
    let root = crate::rebuild::biped(
        &unit,
        None,
        &[],
        &crate::rebuild::BipedParts::default(),
    )
    .unwrap();
    defs::from_built(Defs::builtin().group(map::FourCC(*b"bipd")).unwrap(), &root).unwrap()
}

fn float_word(r: &tags::defs::Record, path: &str) -> f32 {
    f32::from_le_bytes(r.bytes(path, 4).unwrap()[..4].try_into().unwrap())
}

/// The jump and the landing thresholds are Halo 1's, unscaled by any
/// gravity: the cyborg's 0.07 a tick is 2.1 world units a second, and the
/// landing words are copied as they are. Halo 1's gravity is applied at
/// run time (`h1_sim::gravity`), so the jump rises to Halo 1's apex.
#[test]
fn jump_and_landing_words_are_halo1s() {
    let from = [0.1f32, 0.18, 0.4];
    let r = biped_with_fall_words(0.07, from);
    assert_eq!(float_word(&r, "jump_velocity"), 30.0 * 0.07f32);
    for ((path, _), v) in crate::rebuild::BIPED_LANDING.iter().zip(from) {
        assert_eq!(float_word(&r, path).to_bits(), v.to_bits(), "{path}");
    }
}

/// A rebuilt biped's character shapes follow Halo 1's collision size: the
/// standing and crouching pills run from one radius up to the height less
/// a radius, the three spheres rest on the ground at 1, 1.35 and 1.7
/// radii; the HUD interfaces given replace the counterpart's; and the
/// counterpart's references come with it, the model staying Halo 1's.
#[test]
fn rebuilt_biped_uses_source_shapes_tracks_weapons_and_hud() {
    use crate::h1::BipedSize;
    use crate::rebuild::{BIPD_HUD, BIPD_PILLS, BIPD_SPHERES, BipedParts};
    use tags::defs::{self, Defs, Target, Val};
    let d = Defs::builtin().group(map::FourCC(*b"bipd")).unwrap();
    let size = BipedSize {
        standing_height: 0.7,
        crouching_height: 0.5,
        radius: 0.2,
    };
    let unit = crate::h1::Unit {
        hud_interfaces: Vec::new(),
        group: h1_map::Group::new(b"bipd"),
        object: crate::h1::Object {
            texture_override: 0,
            object_type: 0,
            acceleration_scale: 0.0,
            flags: 0,
            bounding_radius: 0.7,
            bounding_offset: [0.0; 3],
            model: None,
            animation: None,
            collision: None,
            physics: None,
            modifier_shader: None,
            creation_effect: None,
            attachments: Vec::new(),
            widgets: Vec::new(),
            change_colours: Vec::new(),
        },
        camera_field_of_view: 1.2,
        biped_words: Vec::new(),
        seats: Vec::new(),
        camera_tracks: Vec::new(),
        size: Some(size),
        references: Vec::new(),
    };
    let weapon = map::TagId(0xfffd_0010);
    let track = map::TagId(0xfffd_0011);
    let hud = map::TagId(0xfffd_0007);
    let hlmt = map::TagId(0xfffd_0001);
    // The model has Halo 1's head and right hand markers, but no left.
    let parts = BipedParts {
        tracks: vec![track],
        weapons: vec![weapon],
        hud: Some(vec![hud, hud]),
        markers: vec!["head".into(), "right hand".into(), "body".into()],
        ..Default::default()
    };
    let root =
        crate::rebuild::biped(&unit, Some(hlmt), &[], &parts).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    let id = |p: &str| match r.at(p) {
        Some(Val::Ref {
            target: Target::Id(id),
            ..
        }) => *id,
        x => panic!("{p}: {x:?}"),
    };
    assert_eq!(id("unit.obje.model"), hlmt, "Halo 1's model");
    assert_eq!(id("unit.weapons[0].weapon"), weapon);
    assert_eq!(id("unit.camera_tracks[0].track"), track);
    assert_eq!(id(&format!("{BIPD_HUD}[1].hud_interface")), hud);
    // The camera at the head, a weapon in the right hand; no left hand
    // marker, so none named.
    let text = |p: &str| match r.at(p) {
        Some(Val::String(defs::Str::Text(t))) => Some(t.clone()),
        Some(Val::String(defs::Str::Null)) | None => None,
        x => panic!("{p}: {x:?}"),
    };
    assert_eq!(text("unit.camera_marker_name").as_deref(), Some("head"));
    assert_eq!(text("unit.right_hand_node").as_deref(), Some("right hand"));
    assert_eq!(text("unit.left_hand_node"), None);
    let f = |p: &str| match r.bytes(p, 4) {
        Some(b) => f32::from_le_bytes(b[..4].try_into().unwrap()),
        None => panic!("{p}"),
    };
    assert_eq!(
        [f("height_standing"), f("height_crouching"), f("radius")],
        [0.7, 0.5, 0.2]
    );
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    for (i, top) in [0.5, 0.3].into_iter().enumerate() {
        let p = format!("{BIPD_PILLS}[{i}]");
        assert!(close(f(&format!("{p}.radius")), 0.2));
        assert!(close(f(&format!("{p}.bottom+0x8")), top), "{p}");
        assert!(close(f(&format!("{p}.top+0x8")), 0.2));
        // The Havok header the engine writes stays zero.
        assert_eq!(f(&format!("{p}.runtime_code_pointer")), 0.0);
    }
    for (i, k) in [1.0, 1.35, 1.7].into_iter().enumerate() {
        let p = format!("{BIPD_SPHERES}[{i}]");
        assert!(close(f(&format!("{p}.radius")), 0.2 * k));
        assert!(close(f(&format!("{p}.translation+0x8")), 0.2 * k));
        assert_eq!(f(&format!("{p}.transform_child_pointer")), 0.0, "the child pointer");
    }
    // Halo 1's Elite model names its hands `... hand elite`: the unit holds
    // its weapon there, and a model with the plain name keeps that one.
    for (markers, right, left) in [
        (&["head", "left hand elite", "right hand elite"][..], Some("right hand elite"), Some("left hand elite")),
        (&["head", "right hand", "left hand elite"][..], Some("right hand"), Some("left hand elite")),
        (&["head", "body"][..], None, None),
    ] {
        let parts = BipedParts {
            markers: markers.iter().map(|m| (*m).into()).collect(),
            ..Default::default()
        };
        let root = crate::rebuild::biped(&unit, Some(hlmt), &[], &parts).unwrap();
        let r = defs::from_built(d, &root).unwrap();
        let text = |p: &str| match r.at(p) {
            Some(Val::String(defs::Str::Text(t))) => Some(t.clone()),
            _ => None,
        };
        assert_eq!(text("unit.right_hand_node").as_deref(), right, "{markers:?}");
        assert_eq!(text("unit.left_hand_node").as_deref(), left, "{markers:?}");
    }
}

#[test]
fn rebuilt_effect_keeps_halo_1s_events_and_the_parts_that_convert() {
    use crate::h1::{Effect, EffectEvent, EffectPart};
    use crate::rebuild::{PartTarget, effect, part_type_group};
    use tags::defs::{self, Defs, Str, Target, Val};
    let part = |group: &[u8; 4], location| EffectPart {
        create_in: 1,
        violence_mode: 0,
        location,
        flags: 1,
        group: h1_map::Group::new(group),
        reference: Some(h1_map::TagId(0xe000_0001)),
        velocity_bounds: [1.0, 2.0],
        velocity_cone_angle: 0.5,
        angular_velocity_bounds: [-1.0, 1.0],
        radius_modifier_bounds: [0.5, 1.5],
        a_scales: 0x20,
        b_scales: 0,
    };
    let e = Effect {
        flags: 0,
        loop_start_event: -1,
        loop_stop_event: -1,
        locations: vec!["invented marker".into(), String::new()],
        events: vec![EffectEvent {
            skip_fraction: 0.25,
            delay_bounds: [0.0, 0.5],
            duration_bounds: [1.0 / 30.0, 1.0 / 30.0],
            parts: vec![part(b"snd!", 0), part(b"deca", 1), part(b"proj", 1)],
            particles: 3,
        }],
    };
    let root = effect(&e, &mut |p| {
        let g = p.group.0.to_be_bytes();
        (&g != b"deca").then(|| PartTarget {
            type_group: part_type_group(g),
            group: g,
            tag: crate::convert::local(7),
        })
    })
    .unwrap();
    let d = Defs::builtin().group(FourCC(*b"effe")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    let Some(Val::Block(locs)) = r.at("locations") else { panic!() };
    assert_eq!(locs.len(), 2);
    assert_eq!(
        locs[0].at("marker"),
        Some(&Val::String(Str::Text("invented marker".into())))
    );
    // A marker makes it an object's effect: the empty name is the origin.
    assert_eq!(locs[1].at("marker"), Some(&Val::String(Str::Text("root".into()))));
    let Some(Val::Block(events)) = r.at("events") else { panic!() };
    assert_eq!(events[0].at("skip_fraction"), Some(&Val::Float(0.25)));
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!() };
    // The decal has no converter: two parts, the sound and the projectile.
    assert_eq!(parts.len(), 2);
    let word = |g: &[u8; 4]| Val::Int(u32::from_be_bytes(*g).into());
    assert_eq!(parts[0].at("type_group"), Some(&word(b"snd!")));
    assert_eq!(parts[1].at("type_group"), Some(&word(b"obje")));
    assert_eq!(parts[1].at("location"), Some(&Val::Int(1)));
    assert_eq!(parts[0].at("create_in"), Some(&Val::Int(1)));
    assert_eq!(parts[0].at("a_scales"), Some(&Val::Int(0x20)));
    assert_eq!(parts[0].at("velocity_bounds"), Some(&Val::floats(&[1.0, 2.0])));
    assert!(matches!(
        parts[0].at("reference"),
        Some(Val::Ref { target: Target::Id(id), .. }) if *id == crate::convert::local(7)
    ));
    let Some(Val::Block(systems)) = events[0].at("particle_systems") else { panic!() };
    assert!(systems.is_empty());
}

/// Halo 2 plays no part at an empty location or at a name its creator's
/// list lacks, so Halo 1's names become Halo 2's: the bullet hole at
/// `negative incident` goes to `forward`, the sound at the empty name to
/// `normal` at a point, `root` on an object, `up` where nothing else is named.
#[test]
fn halo1_effect_locations_take_the_halo2_names_that_place_them() {
    use crate::h1::Effect;
    use crate::rebuild::{EffectPlace, effect, effect_location, effect_place};
    use tags::defs::{self, Defs, Str, Val};
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // The assault rifle's dirt impact, the frag grenade's explosion, a
    // weapon's misfire, a reload sound.
    let dirt = names(&["", "negative incident"]);
    let frag = names(&["", "normal", "gravity"]);
    let misfire = names(&["vent_rear", "vent_mid", ""]);
    let reload = names(&[""]);
    assert_eq!(effect_place(&dirt), EffectPlace::Point);
    assert_eq!(effect_place(&frag), EffectPlace::Point);
    assert_eq!(effect_place(&misfire), EffectPlace::Object);
    assert_eq!(effect_place(&reload), EffectPlace::Either);
    assert_eq!(effect_place(&[]), EffectPlace::Either);
    for place in [EffectPlace::Point, EffectPlace::Object, EffectPlace::Either] {
        assert_eq!(effect_location("negative incident", place), "forward");
        assert_eq!(effect_location("incident", place), "backward");
        for kept in ["normal", "reflection", "gravity", "vent_rear"] {
            assert_eq!(effect_location(kept, place), kept);
        }
    }
    assert_eq!(effect_location("", EffectPlace::Point), "normal");
    assert_eq!(effect_location("", EffectPlace::Object), "root");
    assert_eq!(effect_location("", EffectPlace::Either), "up");

    let e = Effect { flags: 0, loop_start_event: -1, loop_stop_event: -1, locations: dirt, events: Vec::new() };
    let d = Defs::builtin().group(FourCC(*b"effe")).unwrap();
    let r = defs::from_built(d, &effect(&e, &mut |_| None).unwrap()).unwrap();
    let Some(Val::Block(locs)) = r.at("locations") else { panic!() };
    let marker = |i: usize| locs[i].at("marker").cloned();
    assert_eq!(marker(0), Some(Val::String(Str::Text("normal".into()))));
    assert_eq!(marker(1), Some(Val::String(Str::Text("forward".into()))));
}

/// A projectile's detonation (`0x000fcbc0`) gives an effect four names,
/// `forward`, `gravity`, `up` and `backward`, and no `normal`: the frag
/// grenade's explosion (`""`, `normal`, `gravity`), converted for its
/// detonation, names only those, so its parts and particle systems play.
#[test]
fn a_detonation_effect_names_only_the_locations_a_detonation_gives() {
    use crate::h1::Effect;
    use crate::rebuild::{EffectPlace, detonation_place, effect_at};
    use tags::defs::{self, Defs, Str, Val};
    const DETONATION: [&str; 4] = ["forward", "gravity", "up", "backward"];
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let frag = names(&["", "normal", "gravity"]);
    let rocket = names(&["", "normal", "reflection", "incident", "negative incident"]);
    let misfire = names(&["vent_rear", ""]);
    assert_eq!(detonation_place(&frag), EffectPlace::Detonation);
    assert_eq!(detonation_place(&misfire), EffectPlace::Object);
    assert_eq!(detonation_place(&names(&[""])), EffectPlace::Either);

    let d = Defs::builtin().group(FourCC(*b"effe")).unwrap();
    let markers = |locations: &[String]| {
        let e = Effect { flags: 0, loop_start_event: -1, loop_stop_event: -1, locations: locations.to_vec(), events: Vec::new() };
        let built = effect_at(&e, detonation_place(locations), &mut |_| None).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        let Some(Val::Block(locs)) = r.at("locations") else { panic!() };
        locs.iter()
            .map(|l| match l.at("marker") {
                Some(Val::String(Str::Text(t))) => t.clone(),
                other => panic!("location marker {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    for locations in [&frag, &rocket] {
        for m in markers(locations) {
            assert!(DETONATION.contains(&m.as_str()), "{m} is not a detonation location ({locations:?})");
        }
    }
    assert_eq!(markers(&frag), ["up", "up", "gravity"]);
    // The impact keeps its own names.
    assert_eq!(crate::rebuild::effect_location("normal", EffectPlace::Point), "normal");
}

#[test]
fn audio_placeholders_without_their_sounds_are_a_named_error_over_donor_slots() {
    // A tree whose tag names a sound and a looping sound it holds none of:
    // installing over donor slots adds no sound, so neither placeholder has
    // a datum. The install refuses, naming the map and the tag, and leaves
    // the donor as it was (no null reference, no stray placeholder datum).
    let t = tag(b"effe", &[(0, crate::convert::sound(0)), (8, crate::convert::looping(0))]);
    let mut set = TagSet::new(CacheType::Multiplayer, "h1test", "invented\\h1test");
    set.add_group(FourCC(*b"effe"), None, None);
    let donor = set
        .add_tag(FourCC(*b"effe"), "invented\\donor", TagPayload::Built(Block::zeroed(4)))
        .unwrap();
    let tree = Tree {
        tags: vec![("invented\\effect".into(), t)],
        ..Tree::default()
    };
    let Err(crate::Error::Bsp(h1_convert::Error::NoRebuild { map, tag, reason })) =
        tree.install_over(&mut set, &[donor])
    else {
        panic!("a tag naming sounds the tree lacks installed over a donor");
    };
    assert_eq!((map.as_str(), tag.as_str()), ("h1test", "invented\\effect"));
    assert!(reason.contains("unresolved tree datum"), "{reason}");
    let Some(entry) = set.slots[donor.index()].tag.as_ref() else { panic!() };
    assert_eq!(entry.group, FourCC(*b"effe"));
    let TagPayload::Built(root) = &entry.payload else { panic!() };
    assert_eq!(root.bytes, vec![0; 4]);
    assert!(root.fixups.is_empty());
}

#[test]
fn rebuilt_light_is_halo_1s_sphere_or_cone_with_its_colours() {
    use crate::h1::Light;
    use tags::defs::{self, Defs, Val};
    let mut l = Light {
        flags: Light::DYNAMIC,
        radius: 2.5,
        radius_modifier: [1.0, 1.0],
        lens_flare_radius: 0.0,
        falloff_angle: std::f32::consts::PI,
        cutoff_angle: std::f32::consts::PI,
        colour_lower: [1.0, 0.1, 0.2, 0.3],
        colour_upper: [1.0, 0.4, 0.5, 0.6],
        duration_ticks: 15.0,
        lens_flare: None,
    };
    let d = Defs::builtin().group(FourCC(*b"ligh")).unwrap();
    let r = defs::from_built(d, &crate::rebuild::light(&l).unwrap()).unwrap();
    assert_eq!(r.at("kind"), Some(&Val::Enum(0)));
    assert_eq!(r.at("radius"), Some(&Val::Float(2.5)));
    assert_eq!(r.at("flags"), Some(&Val::Int(8)));
    assert_eq!(r.at("duration"), Some(&Val::Float(0.5)));
    assert_eq!(r.at("diffuse_colour_lower"), Some(&Val::floats(&[0.1, 0.2, 0.3])));
    assert_eq!(r.at("specular_colour_upper"), Some(&Val::floats(&[0.4, 0.5, 0.6])));
    // The record's intensity blends these by its weight, the attachment's
    // primary scale: a light scaled to 0 is never lit, as Halo 1's is dark
    // (`sim_objects::lights::record::update`).
    assert_eq!(r.at("intensity_bounds"), Some(&Val::floats(&[0.0, 1.0])));
    l.cutoff_angle = 1.0;
    let r = defs::from_built(d, &crate::rebuild::light(&l).unwrap()).unwrap();
    assert_eq!(r.at("kind"), Some(&Val::Enum(2)));
    assert_eq!(r.at("field_of_view"), Some(&Val::Float(1.0)));
    assert_eq!(r.at("cutoff_distance"), Some(&Val::Float(2.5)));
    assert_eq!(r.at("radius"), Some(&Val::Float(0.0)));
}

#[test]
fn a_dynamic_lights_radius_is_halo_1s_unscaled_one_and_the_loss_is_named() {
    use crate::h1::Light;
    use tags::defs::{self, Defs, Val};
    // The plasma grenade's light: modifier 1..2, so 2x at scale 1 (V:
    // H1 `0x00092b2e` sets the scale to 1 with no attachment function).
    let mut l = Light {
        flags: Light::DYNAMIC,
        radius: 1.5,
        radius_modifier: [1.0, 2.0],
        lens_flare_radius: 0.0,
        falloff_angle: std::f32::consts::PI,
        cutoff_angle: std::f32::consts::PI,
        colour_lower: [1.0; 4],
        colour_upper: [1.0; 4],
        duration_ticks: 0.0,
        lens_flare: None,
    };
    let d = Defs::builtin().group(FourCC(*b"ligh")).unwrap();
    let read = |l: &Light| defs::from_built(d, &crate::rebuild::light(l).unwrap()).unwrap();
    let r = read(&l);
    assert_eq!(r.at("radius"), Some(&Val::Float(3.0)));
    assert_eq!(r.at("specular_radius"), Some(&Val::Float(3.0)));
    let notes = l.left_out();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("radius modifier 1..2"), "{notes:?}");
    // A cone's range takes it too.
    l.cutoff_angle = 1.0;
    let r = read(&l);
    assert_eq!(r.at("cutoff_distance"), Some(&Val::Float(3.0)));
    assert_eq!(r.at("falloff_distance"), Some(&Val::Float(3.0)));
    // Equal bounds scale by that value and name no loss.
    l.radius_modifier = [0.5, 0.5];
    assert_eq!(read(&l).at("cutoff_distance"), Some(&Val::Float(0.75)));
    assert!(l.left_out().is_empty());
    // A static light is not modified (its radius only bounds the flare).
    l.flags = 0;
    l.radius_modifier = [0.0, 1.0];
    assert_eq!(l.shading_radius(), 1.5);
    assert!(l.left_out().is_empty());
}

#[test]
fn a_static_light_links_its_flare_without_lighting_the_wall() {
    use crate::h1::Light;
    use tags::defs::{self, Defs, Val};
    let mut source = Light {
        flags: 0,
        radius: 1.0,
        radius_modifier: [1.0, 1.0],
        lens_flare_radius: 0.0,
        falloff_angle: std::f32::consts::PI,
        cutoff_angle: std::f32::consts::PI,
        colour_lower: [0.0, 0.0, 1.0, 0.58],
        colour_upper: [0.0, 0.0, 1.0, 0.53],
        duration_ticks: 0.0,
        lens_flare: Some(h1_map::TagId(42)),
    };
    let d = Defs::builtin().group(FourCC(*b"ligh")).unwrap();
    let read = |l: &Light| defs::from_built(d, &crate::rebuild::light(l).unwrap()).unwrap();
    for (cutoff, flare, bound) in [(std::f32::consts::PI, 0.0, 1.0), (0.5, 3.0, 3.0)] {
        source.cutoff_angle = cutoff;
        source.lens_flare_radius = flare;
        let r = read(&source);
        assert_eq!(r.at("flags"), Some(&Val::Int(8)));
        assert_eq!(r.at("kind"), Some(&Val::Enum(0)));
        assert_eq!(r.at("bounding_radius"), Some(&Val::Float(bound)));
        assert_eq!(r.at("radius"), Some(&Val::Float(0.0)));
        assert_eq!(r.at("specular_radius"), Some(&Val::Float(0.0)));
        assert_eq!(r.at("diffuse_colour_lower"), Some(&Val::floats(&source.colour_lower[1..])));
        assert_eq!(r.at("intensity_bounds"), Some(&Val::floats(&[0.0, 1.0])));
    }
    source.lens_flare = None;
    let inert = read(&source);
    assert_eq!(inert.at("flags"), Some(&Val::Int(9)));
    assert_eq!(inert.at("bounding_radius"), Some(&Val::Float(0.0)));
}

#[test]
fn rebuilt_decal_keeps_halo_1s_fields_and_maps_its_layer() {
    use crate::h1::Decal;
    use crate::rebuild::decal;
    use tags::defs::{self, Defs, Target, Val};
    let x = Decal {
        flags: 8,
        kind: 2,
        layer: 0,
        blend: crate::h1::decal_blend::DOUBLE_MULTIPLY,
        next: None,
        radius: [0.1, 0.2],
        colour_lower: [0.1, 0.2, 0.3],
        colour_upper: [0.4, 0.5, 0.6],
        lifetime: [10.0, 12.0],
        decay_time: [1.0, 2.0],
        bitmap: None,
        maximum_sprite_extent: 16.0,
    };
    let d = Defs::builtin().group(FourCC(*b"deca")).unwrap();
    let root = decal(&x, Some(local(1)), Some(local(2))).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    assert_eq!(r.at("flags"), Some(&Val::Int(8)));
    assert_eq!(r.at("kind"), Some(&Val::Int(2)));
    assert_eq!(r.at("layer"), Some(&Val::Int(2)));
    assert_eq!(r.at("max_overlapping"), Some(&Val::Int(0)));
    assert_eq!(r.at("radius"), Some(&Val::floats(&[0.1, 0.2])));
    assert_eq!(r.at("decay_time_bounds"), Some(&Val::floats(&[1.0, 2.0])));
    assert_eq!(r.at("maximum_sprite_extent"), Some(&Val::Float(16.0)));
    assert!(matches!(r.at("bitmap"), Some(Val::Ref { target: Target::Id(id), .. }) if *id == local(2)));
    assert!(matches!(r.at("next_decal"), Some(Val::Ref { target: Target::Id(id), .. }) if *id == local(1)));
}

/// Halo 1's primary decals take the Halo 2 layer of their blend function,
/// as retail Halo 2's ports of the same decals do: a multiply blood
/// splat is not drawn as double multiply, a component-max splat is drawn
/// as maximum. The plasma glows keep the layers of retail's glow chain.
#[test]
fn halo1_decal_layer_follows_its_blend_function() {
    use crate::h1::decal_blend::*;
    use crate::rebuild::decal_layer;
    // (Halo 1 layer, blend, Halo 2 layer): every pairing in the Halo PC
    // data, then alpha blend and alpha tested.
    for (layer, blend, want) in [
        (0, DOUBLE_MULTIPLY, 2), // plasma burn, grenade char, dirt pistol
        (0, MULTIPLY, 3),        // blood splat, blood elite splat
        (0, COMPONENT_MAX, 4),   // blood grunt splat, hunter glow
        (0, ADD, 5),
        (0, ALPHA_BLEND, 1),
        (1, ADD, 4), // plasma burn inner glow
        (2, ADD, 5), // plasma burn outer glow
        (3, ALPHA_BLEND, 1),
    ] {
        assert_eq!(decal_layer(layer, blend).unwrap(), want, "layer {layer} blend {blend}");
    }
    // No Halo 2 mode for these: named errors, not a stand-in layer.
    for (layer, blend) in [(0, SUBTRACT), (0, COMPONENT_MIN), (0, ALPHA_MULTIPLY_ADD), (0, 8), (4, ADD)] {
        assert!(decal_layer(layer, blend).is_err(), "layer {layer} blend {blend}");
    }
}

/// A decal whose Halo 1 blend reads only colour gets its picture with
/// opaque alpha, so Halo 2's combiners (which read alpha as coverage)
/// draw the colour. Alpha blend keeps the picture's alpha, and so does an
/// alpha-tested decal, whatever its blend: Halo 2 draws it alpha-blended.
#[test]
fn colour_only_halo1_decals_take_opaque_pictures() {
    use crate::h1::decal_blend::*;
    use crate::rebuild::decal_bitmap_opaque;
    for (layer, blend) in [(0, MULTIPLY), (0, DOUBLE_MULTIPLY), (0, ADD), (0, COMPONENT_MAX), (1, ADD), (2, ADD)] {
        assert!(decal_bitmap_opaque(layer, blend), "layer {layer} blend {blend}");
    }
    for (layer, blend) in [(0, ALPHA_BLEND), (0, ALPHA_MULTIPLY_ADD), (3, DOUBLE_MULTIPLY), (3, ALPHA_BLEND), (0, SUBTRACT)] {
        assert!(!decal_bitmap_opaque(layer, blend), "layer {layer} blend {blend}");
    }
}

#[test]
fn dialogue_takes_the_first_slot_holding_a_sound_per_vocalization() {
    use crate::convert::sound;
    use crate::h1::Dialogue;
    use crate::rebuild::{dialogue, dialogue_lines};
    use tags::defs::{self, Defs, Str, Target, Val};
    let s = |k: u32| h1_map::TagId(0xe000_0000 | k);
    // deathviolent (0x100) and deathinstant (0x130), no deathquiet.
    let d = Dialogue {
        lines: vec![(0x100, s(1)), (0x130, s(2)), (0x020, s(3)), (0x0b0, s(4))],
    };
    let got: Vec<_> = dialogue_lines(&d).iter().map(|l| (l.0, l.1)).collect();
    // dth_hdsht from deathinstant before deathviolent; 0x0b0 has no line.
    assert_eq!(
        got,
        vec![
            ("look_cmbt", 0x020),
            ("dth_mjr", 0x100),
            ("dth", 0x100),
            ("dth_hdsht", 0x130),
        ]
    );
    let vocabulary = ["dth".into(), "pain".into(), "look".into()];
    let root = dialogue(
        &vocabulary,
        &[("pain", 0x70, sound(1)), ("dth", 0x100, sound(0))],
        &[(0x70, sound(1)), (0xb0, sound(2))],
    )
    .unwrap();
    let def = Defs::builtin().group(FourCC(*b"udlg")).unwrap();
    let r = defs::from_built(def, &root).unwrap();
    assert_eq!(r.at("global_dialogue_group"), Some(&Val::Int(i64::from(u32::from_le_bytes(*b"glda")))));
    assert_eq!(r.at("global_dialogue_datum"), Some(&Val::Int(-1)));
    let Some(Val::Block(els)) = r.at("vocalizations") else { panic!() };
    assert_eq!(els.len(), 5);
    assert_eq!(els[1].at("vocalization"), Some(&Val::String(Str::Text("pain".into()))));
    assert_eq!(
        els[1].at("vocalization_flags"),
        Some(&Val::Int(i64::from(map::H1_NATIVE_DIALOGUE_SLOT | 6))),
    );
    assert_eq!(els[1].at("sound_group"), Some(&Val::Int(i64::from(u32::from_le_bytes(*b"!dns")))));
    assert_eq!(els[1].at("sound"), Some(&Val::Datum(Target::Id(sound(1)))));
    assert_eq!(els[2].at("sound"), Some(&Val::Datum(Target::Null)));
    assert_eq!(els[4].at("sound"), Some(&Val::Datum(Target::Id(sound(2)))));
    assert_eq!(
        els[4].at("vocalization_flags"),
        Some(&Val::Int(i64::from(map::H1_DIALOGUE_SLOT | 0x0a))),
    );
}

#[test]
fn a_single_voice_model_uses_the_default_dialogue_slot() {
    use tags::defs::{self, Defs, Val};

    let hlmt = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut model = defs::default_record(hlmt);
    let voice = local(1);
    crate::rebuild::model_dialogue(&mut model, &[(0, voice)]).unwrap();
    let block = defs::to_built(hlmt, &model, &mut |_| None).unwrap();
    let decoded = defs::from_built(hlmt, &block).unwrap();
    assert!(matches!(
        decoded.at("default_dialogue"),
        Some(Val::Ref { target: defs::Target::Id(id), .. }) if *id == voice
    ));
}

#[test]
fn a_multi_voice_model_keeps_selectors_and_duplicate_generic_alternatives() {
    use crate::rebuild::model_dialogue;
    use tags::defs::{self, Defs, Val};

    let hlmt = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut model = defs::default_record(hlmt);
    let voices = [(0, local(1)), (100, local(2)), (0, local(3))];
    model_dialogue(&mut model, &voices).unwrap();
    let block = defs::to_built(hlmt, &model, &mut |_| None).unwrap();
    let model = defs::from_built(hlmt, &block).unwrap();
    let Some(Val::Block(rows)) = model.at("variants") else { panic!("missing variants") };
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].at("h1_voice_selector"), Some(&Val::Int(0)));
    for (row, (selector, voice)) in rows[1..].iter().zip(voices) {
        let marker = i64::from(map::H1_VOICE_VARIANT | u32::from(selector as u16));
        assert_eq!(row.at("h1_voice_selector"), Some(&Val::Int(marker)));
        assert!(matches!(
            row.at("dialogue"),
            Some(Val::Ref { target: defs::Target::Id(id), .. }) if *id == voice
        ));
    }
}

#[test]
fn foot_kinds_keep_their_materials() {
    use crate::rebuild::{FootKind, FootLine, foot};
    use tags::defs::{self, Defs, Str, Val};
    let k = FootKind {
        sounds: vec![FootLine { material: "tough_terrain_dirt", index: 7, tag: local(1) }],
        effects: vec![FootLine { material: "liquid_thin_water", index: 9, tag: local(2) }],
    };
    let root = foot(&[FootKind::default(), k]).unwrap();
    let d = Defs::builtin().group(FourCC(*b"foot")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    let Some(Val::Block(kinds)) = r.at("effects") else { panic!() };
    assert_eq!(kinds.len(), 2);
    let Some(Val::Block(s)) = kinds[1].at("sounds") else { panic!() };
    assert_eq!(s[0].at("material"), Some(&Val::String(Str::Text("tough_terrain_dirt".into()))));
    assert_eq!(s[0].at("material_index"), Some(&Val::Int(7)));
    assert_eq!(s[0].at("sweetener_mode"), Some(&Val::Enum(2)));
    let Some(Val::Block(e)) = kinds[1].at("effects") else { panic!() };
    assert_eq!(e[0].at("material_index"), Some(&Val::Int(9)));
    assert_eq!(e[0].at("sweetener_mode"), Some(&Val::Enum(1)));
}

/// Halo 1's object impact (kind 8) and vehicle kinds (9, 10) land where
/// Halo 2's weapons, casings and vehicles keep theirs (10, 11, 12); the
/// walk to landing kinds keep their index, and the kinds with no known
/// Halo 2 home have none. Before, only kinds 0 to 5 were written, so a
/// dropped weapon, a shell casing and a skidding vehicle played nothing.
#[test]
fn halo1_foot_kinds_land_at_their_halo2_kinds() {
    use crate::rebuild::{FootKind, FootLine, foot, foot_kind};
    use tags::defs::{self, Defs, Val};
    let got: Vec<Option<usize>> = (0..14).map(foot_kind).collect();
    assert_eq!(
        got,
        [
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            None,
            None,
            Some(10),
            Some(11),
            Some(12),
            None,
            None,
            None
        ]
    );
    // A weapon's impact sounds written at kind 10, the kinds before empty.
    let mut kinds = vec![FootKind::default(); 11];
    kinds[foot_kind(8).unwrap()].sounds =
        vec![FootLine { material: "tough_terrain_dirt", index: 7, tag: local(1) }];
    let root = foot(&kinds).unwrap();
    let d = Defs::builtin().group(FourCC(*b"foot")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    let Some(Val::Block(out)) = r.at("effects") else { panic!() };
    assert_eq!(out.len(), 11);
    let filled: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, k)| matches!(k.at("sounds"), Some(Val::Block(s)) if !s.is_empty()))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(filled, [10]);
}

/// An `hlmt`'s materials follow its `coll`'s: one per collision material
/// in order, named as it, mapped through its Halo 1 type to the global
/// material and that material's index in the globals; a type with no
/// global material is an error, not a guess.
#[test]
fn hlmt_materials_follow_the_collision_materials() {
    use crate::rebuild::{
        HLMT_MATERIALS, HLMT_MATERIAL_SIZE, model_material_count, model_materials,
        model_materials_of, set_model_materials,
    };
    let c = Collision {
        body_vitality: 0.0,
        shield_vitality: 0.0,
        references: Vec::new(),
        materials: vec!["Rubber".into(), "metal".into(), "glass".into()],
        material_types: vec![8, 7, 9],
        regions: Vec::new(),
        modifiers: 0,
        spheres: Vec::new(),
        nodes: Vec::new(),
    };
    let globals: Vec<String> = [
        "default_material",
        "brittle_glass",
        "hard_metal_thick",
        "tough_inorganic_rubber",
    ]
    .map(String::from)
    .to_vec();
    let m = model_materials(&c, &globals).unwrap();
    let got: Vec<_> = m
        .iter()
        .map(|m| (m.name.as_str(), m.global.as_str(), m.global_index))
        .collect();
    assert_eq!(
        got,
        [
            ("rubber", "tough_inorganic_rubber", 3),
            ("metal", "hard_metal_thick", 2),
            ("glass", "brittle_glass", 1),
        ]
    );
    let mut hlmt = Block::zeroed(0x100);
    set_model_materials(&mut hlmt, &m);
    assert_eq!(model_material_count(&hlmt), 3);
    assert_eq!(model_materials_of(&hlmt), m);
    let child = hlmt
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            map::build::FixupKind::Block { child, .. } if f.offset == HLMT_MATERIALS => Some(child),
            _ => None,
        })
        .unwrap();
    let e = &child.bytes[HLMT_MATERIAL_SIZE..2 * HLMT_MATERIAL_SIZE];
    assert_eq!(&e[4..8], &0xffff_0000u32.to_le_bytes());
    assert_eq!(&e[8..12], &0xffff_0001u32.to_le_bytes(), "+8: k, high -1");
    assert_eq!(&e[0x10..0x14], &2u32.to_le_bytes());

    // Writing again replaces, never appends.
    set_model_materials(&mut hlmt, &m[..1]);
    assert_eq!(model_material_count(&hlmt), 1);
    assert_eq!(
        hlmt.fixups.iter().filter(|f| f.offset == HLMT_MATERIALS).count(),
        1
    );

    let no_glass = &globals[..1];
    assert!(model_materials(&c, no_glass).is_err());
}

/// A weapon type's class is the one most of the map's animations name it
/// under; a tie goes to the first class by name.
#[test]
fn weapon_class_is_the_one_most_animations_name() {
    use std::collections::HashMap;
    let votes: HashMap<(String, String), usize> = [
        (("ar", "rifle"), 40),
        (("ar", "pistol"), 2),
        (("hp", "pistol"), 30),
        (("x", "rifle"), 3),
        (("x", "missile"), 3),
    ]
    .into_iter()
    .map(|((k, c), n)| ((k.to_owned(), c.to_owned()), n))
    .collect();
    let m = crate::convert::weapon_classes(votes);
    assert_eq!(m["ar"], "rifle");
    assert_eq!(m["hp"], "pistol");
    assert_eq!(m["x"], "missile");
    assert_eq!(m.len(), 3);
}

/// The rebuilt vehicle's sphere is the middle of its model's box and
/// reaches its farthest vertex, wherever Halo 1's origin is.
#[test]
fn model_sphere_centres_the_model_box() {
    use h1_assets::models::h1::{Geometry, Model, Part, Vertex};
    let vertex = |position: [f32; 3]| Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
        binormal: [0.0, 1.0, 0.0],
        tangent: [1.0, 0.0, 0.0],
        texcoord: [0.0; 2],
        nodes: [0, -1],
        weights: [1.0, 0.0],
    };
    let part = |vs: Vec<Vertex>| Part {
        flags: 0,
        shader: 0,
        centroid_nodes: [0, -1],
        centroid_weights: [1.0, 0.0],
        centroid: [0.0; 3],
        vertices: vs,
        strip: Vec::new(),
    };
    // A warthog-like body on wheels its origin touches: z 0 to 1.
    let model = Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0; 2],
        markers: Vec::new(),
        nodes: Vec::new(),
        regions: Vec::new(),
        geometries: vec![
            Geometry {
                flags: 0,
                parts: vec![part(vec![vertex([-1.0, -0.5, 0.0]), vertex([1.0, 0.5, 0.6])])],
            },
            Geometry {
                flags: 0,
                parts: vec![part(vec![vertex([-0.6, 0.0, 1.0])])],
            },
        ],
        shaders: Vec::new(),
    };
    let (r, c) = crate::rebuild::model_sphere(&model).unwrap();
    assert_eq!(c, [0.0, 0.0, 0.5]);
    let far = (1.0f32 + 0.25 + 0.25).sqrt();
    assert!((r - far).abs() < 1e-6, "{r}");
    let empty = Model { geometries: Vec::new(), ..model };
    assert_eq!(crate::rebuild::model_sphere(&empty), None);
}

/// A Halo 1 function of the shape every Halo 1 vehicle's has: one,
/// scaled by input `k`, bounded.
fn h1_function(k: u16, bounds_mode: u16, bounds: [f32; 2]) -> crate::h1::Function {
    crate::h1::Function {
        period: 1.0,
        wobble: false,
        flags: 0,
        function: 0,
        scale_function_by: k,
        square_threshold: 0.0,
        result_scale: 0.0,
        scale_period_by: 0,
        map_to: 0,
        add: 0,
        scale_result_by: 0,
        step_count: 0,
        sawtooth_count: 0,
        step_scale: 0.0,
        bounds_mode,
        bounds,
        turn_off_with: -1,
        record: Default::default(),
    }
}

/// `f` converts as a carried function (`functions::carry`), and its note
/// names why Halo 2's shapes could not hold it.
fn assert_carried(f: crate::h1::Function, inputs: &crate::h1::FunctionInputs, why: &str) {
    let mut notes = Vec::new();
    let got = crate::functions::convert(&[f], inputs, &mut notes);
    let spec = got[0].as_ref().unwrap_or_else(|e| panic!("{why}: not carried: {e}"));
    assert_eq!(spec.flags, h1_contract::functions::EXPORT_FLAG, "{why}");
    assert!(spec.carried.is_some(), "{why}");
    assert!(
        notes.iter().any(|n| n.contains("carried for Halo 1's evaluator") && n.contains(why)),
        "{why}: {notes:?}"
    );
}

/// The warthog's functions: its inputs from the unit (A, driver's seat
/// power) and the vehicle (B jump, C engine hack). A unit input converts
/// to Halo 2's import through Halo 1's bounds; a vehicle input is Halo 1's
/// own number (H1 0x35a70), so B and C are carried and read it through
/// the vehicle input exports `b_in` and `c_in` (`functions::vehicle_input`).
#[test]
fn halo1_functions_become_halo2_functions_by_their_inputs() {
    use crate::functions::*;
    use h1_contract::functions::EXPORT_FLAG;
    use tags::effects::function::Function;
    let inputs = crate::h1::FunctionInputs {
        object: [0; 4],
        unit: [1, 0, 0, 0],
        vehicle: [0, 12, 35, 0],
        ..Default::default()
    };
    let mut engine = h1_function(3, 0, [0.0, 1.0]);
    engine.flags = 4;
    engine.turn_off_with = 0;
    let fs = [
        h1_function(1, 0, [0.0, 1.0]),
        h1_function(2, 2, [0.2, 0.6]),
        engine,
        h1_function(4, 1, [0.25, 0.75]),
        h1_function(4, 0, [0.25, 0.75]),
    ];
    let mut notes = Vec::new();
    let got = convert(&fs, &inputs, &mut notes);
    assert_eq!(got.len(), 4, "A to D only");
    // D's input is object source 0, which Halo 1 never sets: it reads 0,
    // Halo 2's `zero`.
    assert_eq!(got[3].as_ref().unwrap().import, "zero");
    let s: Vec<_> = got.iter().flatten().collect();
    assert_eq!(
        s.iter().map(|s| (s.import.as_str(), s.export.as_str(), s.turn_off_with.as_str(), s.flags)).collect::<Vec<_>>(),
        [
            ("driver_seat_power", "a_out", "", 0),
            ("zero", "b_out", "", EXPORT_FLAG),
            ("zero", "c_out", "", EXPORT_FLAG),
            ("zero", "d_out", "", 0),
        ]
    );
    // The carried ones read B and C through the vehicle input exports,
    // and C turns off with A's export, which Halo 1's evaluator reads.
    let c = s[2].carried.as_ref().unwrap();
    assert_eq!(c.inputs, [None, Some("b_in".to_string()), Some("c_in".to_string()), None]);
    assert_eq!(c.native_inputs, 0b110);
    assert_eq!(c.functions[0], CarriedSource::Export("a_out".into()));
    assert_eq!(s[2].links, [vehicle_input(1), vehicle_input(2)]);
    // Each blob, mapped onto its range, is Halo 1's bounding.
    let eval = |data: &[u8], x: f32| {
        let f = Function::parse(data).unwrap();
        let y = f.evaluate(x, 0.0);
        f.range[0] + (f.range[1] - f.range[0]) * y
    };
    // Scale to fit [0.2, 0.6].
    let fit = bounded_for_test(2, [0.2, 0.6]);
    for x in [0.0, 0.3, 1.0] {
        assert_eq!(eval(&s[0].data, x), x);
        assert!((eval(&fit, x) - (0.2 + 0.4 * x)).abs() < 1e-6);
    }
    // Clip to [0.25, 0.75], and clip and normalise.
    let clip = bounded_for_test(0, [0.25, 0.75]);
    let norm = bounded_for_test(1, [0.25, 0.75]);
    for (x, c, n) in [(0.0, 0.25, 0.0), (0.5, 0.5, 0.5), (0.6, 0.6, 0.7), (1.0, 0.75, 1.0)] {
        assert!((eval(&clip, x) - c).abs() < 1e-6, "clip {x}");
        assert!((eval(&norm, x) - n).abs() < 1e-6, "normalise {x}");
    }
    // Attachments name the outputs that converted; one naming an output
    // whose function did not convert, or that has none, is an error.
    assert_eq!(primary_scale(3, &got).unwrap(), "c_out");
    assert_eq!(primary_scale(4, &got).unwrap(), "d_out");
    assert_eq!(primary_scale(0, &got).unwrap(), "");
    assert!(primary_scale(4, &got[..3]).is_err());
}

#[test]
fn device_power_gain_follows_threshold_and_precedes_bounds() {
    let inputs = crate::h1::FunctionInputs { device: [1, 0, 0, 0], ..Default::default() };
    let mut ramp = h1_function(1, 0, [0.0, 1.0]);
    ramp.result_scale = 10.0;
    let mut switch = ramp.clone();
    switch.square_threshold = 0.5;
    let mut notes = Vec::new();
    let specs = crate::functions::convert(&[ramp, switch], &inputs, &mut notes);
    assert!(notes.is_empty(), "{notes:?}");
    for (i, spec) in specs.iter().enumerate() {
        let spec = spec.as_ref().unwrap();
        assert_eq!(spec.import, "power");
        let f = tags::effects::function::Function::parse(&spec.data).unwrap();
        for (power, expected) in [(0.05, [0.5, 0.0]), (0.5, [1.0, 0.0]), (0.5f32.next_up(), [1.0, 1.0])] {
            let actual = f.range[0] + (f.range[1] - f.range[0]) * f.evaluate(power, 0.0);
            assert_eq!(actual, expected[i]);
        }
    }
}

/// Halo 1's additive accumulator has no Halo 2 blob, and a function that
/// turns off with it cannot name a Halo 2 export: both are carried for
/// Halo 1's evaluator, and a consumer of either names their exports. One
/// that turns off with a function neither form can run keeps its reason.
#[test]
fn additive_and_switched_functions_are_carried() {
    let inputs = crate::h1::FunctionInputs { unit: [1, 1, 0, 0], ..Default::default() };
    let mut additive = h1_function(1, 0, [0.0, 1.0]);
    additive.flags = 2;
    let mut switched = h1_function(2, 0, [0.0, 1.0]);
    switched.turn_off_with = 0;
    let mut notes = Vec::new();
    let got = crate::functions::convert(&[additive, switched.clone()], &inputs, &mut notes);
    assert!(got.iter().all(|s| s.as_ref().unwrap().carried.is_some()), "{got:?}");
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("additive accumulation, H1 0x8c06d"), "{notes:?}");
    assert_eq!(crate::functions::primary_scale(1, &got).unwrap(), "a_out");
    assert_eq!(crate::functions::primary_scale(2, &got).unwrap(), "b_out");
    // Function 0 reads unit source 7, which has no Halo 2 import: neither
    // form runs it, so the one switched by it keeps its reason.
    let orphan = crate::h1::FunctionInputs { unit: [7, 1, 0, 0], ..Default::default() };
    let got = crate::functions::convert(&[h1_function(1, 0, [0.0, 1.0]), switched], &orphan, &mut Vec::new());
    assert_eq!(
        crate::functions::primary_scale(2, &got).unwrap_err(),
        "output 2's function did not convert: turns off with function 0: unit source 7 has no Halo 2 handler name"
    );
}

/// The Ghost's engine loop: Halo 1's engine output (B, the vehicle's
/// engine hack) turns off with A (the driver's seat power). The engine
/// hack is Halo 1's own number, so B is carried, reading it through
/// `b_in`, and Halo 1's evaluator reads A's active bit through `a_out`.
/// A function that converts and turns off with A: Halo 2 looks a turn-off
/// name up in the type handlers only (0x000baac7 calls 0x00108d90), so
/// the converted name is A's import, never an export: with `a_out` the
/// function was always 0 and the loop silent.
#[test]
fn engine_turns_off_with_the_driver_seat_power_not_an_export() {
    use crate::functions::{CarriedSource, OUTPUT_NAMES, convert, primary_scale, turn_off_import};
    let ghost = crate::h1::FunctionInputs { unit: [1, 0, 0, 0], vehicle: [0, 35, 0, 0], ..Default::default() };
    let seat = h1_function(1, 0, [0.0, 1.0]);
    let mut engine = h1_function(2, 0, [0.0, 1.0]);
    engine.flags = 4;
    engine.turn_off_with = 0;
    let mut notes = Vec::new();
    let got = convert(&[seat.clone(), engine.clone()], &ghost, &mut notes);
    let b = got[1].as_ref().unwrap();
    let c = b.carried.as_ref().unwrap();
    assert_eq!((c.native_inputs, &c.functions[0]), (0b10, &CarriedSource::Export("a_out".into())));
    assert!(notes[0].contains("vehicle source 35"), "{notes:?}");
    assert_eq!(primary_scale(2, &got).unwrap(), "b_out");

    // The same switch on a unit input converts, naming A's import.
    let inputs = crate::h1::FunctionInputs { unit: [1, 3, 0, 0], ..Default::default() };
    let mut notes = Vec::new();
    let got = convert(&[seat.clone(), engine.clone()], &inputs, &mut notes);
    assert!(notes.is_empty(), "{notes:?}");
    let b = got[1].as_ref().unwrap();
    assert_eq!((b.import.as_str(), b.turn_off_with.as_str()), ("aiming_change", "driver_seat_power"));
    assert!(!OUTPUT_NAMES.contains(&b.turn_off_with.as_str()));

    // Normalised bounds from 0 keep the input's active flag.
    let mut normalised = seat.clone();
    normalised.bounds_mode = 1;
    assert_eq!(turn_off_import(&[normalised], 0, &inputs).unwrap(), "driver_seat_power");
    // An always-active function never turns anything off: no switch.
    let mut always = seat.clone();
    always.flags = 4;
    assert_eq!(turn_off_import(&[always], 0, &inputs).unwrap(), "");

    // What Halo 2 can't carry is refused with the reason.
    let refused = |f: crate::h1::Function, inputs: &crate::h1::FunctionInputs| {
        turn_off_import(&[f], 0, inputs).unwrap_err()
    };
    let mut raised = seat.clone();
    raised.bounds = [0.25, 1.0];
    assert!(refused(raised, &inputs).contains("not its input's"));
    let mut inverted = seat.clone();
    inverted.flags = 1;
    assert!(refused(inverted, &inputs).contains("not its input's"));
    let mut chained = seat.clone();
    chained.turn_off_with = 1;
    assert_eq!(refused(chained, &inputs), "which itself turns off with function 1");
    let vehicle = crate::h1::FunctionInputs { vehicle: [35, 0, 0, 0], ..Default::default() };
    assert!(refused(seat.clone(), &vehicle).starts_with("its input is vehicle source 35"));
    // A weapon input's handler name carries; Halo 1's "ready" (`one`) is
    // no handler's name.
    let weapon = |source| crate::h1::FunctionInputs { weapon: [source, 0, 0, 0], ..Default::default() };
    assert_eq!(turn_off_import(std::slice::from_ref(&seat), 0, &weapon(4)).unwrap(), "primary_rate_of_fire");
    assert_eq!(refused(seat.clone(), &weapon(6)), "weapon source 6 has no Halo 2 handler name");
    assert_eq!(turn_off_import(&[seat], 4, &inputs).unwrap_err(), "Halo 1 holds no such output");
    // A switch Halo 2's handlers can't answer (a function that turns off
    // with itself) is carried for Halo 1's evaluator, which reads the
    // active bits itself (`functions::carry`).
    let mut notes = Vec::new();
    let got = convert(&[engine.clone(), engine], &inputs, &mut notes);
    assert!(got.iter().all(|s| s.as_ref().unwrap().carried.is_some()), "{got:?}");
    assert!(notes[0].contains("which itself turns off with function 0"), "{notes:?}");
}

#[test]
fn sentinel_shield_glow_exports_the_fourth_root_of_recent_damage() {
    let inputs = crate::h1::FunctionInputs { object: [4, 0, 0, 0], ..Default::default() };
    let mut glow = h1_function(1, 0, [0.0, 1.0]);
    glow.map_to = 2;
    let specs = crate::functions::convert(&[glow], &inputs, &mut Vec::new());
    let spec = specs[0].as_ref().unwrap();
    assert_eq!((spec.import.as_str(), spec.export.as_str()), ("current_shield_damage", "a_out"));
    let function = tags::effects::function::Function::parse(&spec.data).unwrap();
    assert!((function.evaluate(0.0625, 0.0) - 0.5).abs() < 0.01);
}

/// A wave slab for both sides of the periodic tests: pseudo-random bytes
/// in every slot, the shape the engine's own tables have (this repository
/// never holds them), so each kind reads a table of its own.
fn wave_slab() -> tags::effects::function::Tables {
    use tags::effects::function::{TABLE_LEN, Tables};
    let mut x = 0x1234_5678u32;
    let slab: Vec<u8> = (0..18 * TABLE_LEN)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    Tables::procedural_owned().with_engine_slab(&slab).unwrap()
}

/// Halo 1's value of periodic `f` at `t` seconds with input `input`: the
/// wave at phase `t / period`, 25.6 table entries a unit (`0x00173f20`),
/// read from `table` (slide waves 6 and 7 wrap across the seam), times the
/// scale and the input, then bounded.
fn h1_periodic_value(f: &crate::h1::Function, t: f32, input: f32, table: &[u8; 1024]) -> f32 {
    let v = t / f.period * 25.6;
    let frac = v - v.floor();
    let i = (v.floor() as i64 & 0x3ff) as usize;
    let a = f32::from(table[i]) / 255.0;
    let mut b = f32::from(table[(i + 1) & 0x3ff]) / 255.0;
    let slide = matches!(f.function, 6 | 7);
    if slide && a > 0.75 && b < 0.25 {
        b += 1.0;
    }
    let mut w = (1.0 - frac) * a + b * frac;
    if slide && w > 1.0 {
        w -= 1.0;
    }
    let gain = if f.result_scale > 0.0 { f.result_scale } else { 1.0 };
    let x = w * gain * input;
    let [lo, hi] = f.bounds;
    let y = match f.bounds_mode {
        0 => x.clamp(lo, hi),
        1 => ((x - lo) / (hi - lo)).clamp(0.0, 1.0),
        _ => lo + (hi - lo) * x,
    };
    y.clamp(0.0, 1.0)
}

/// Halo 2's value of a converted function at `t` seconds with its import
/// at `import`: `0x000ba8c0` evaluates the blob on time with range input
/// 1, maps it onto the header's range, multiplies by the import
/// (`0x000baa27`) and clamps.
fn h2_periodic_value(spec: &crate::functions::FunctionSpec, t: f32, import: f32, tables: &tags::effects::function::Tables) -> f32 {
    let f = tags::effects::function::Function::parse(&spec.data).unwrap();
    let y = f.evaluate_with(t, 1.0, tables);
    ((f.range[0] + (f.range[1] - f.range[0]) * y) * import).clamp(0.0, 1.0)
}

fn h1_periodic(kind: u16, scaled_by: u16, mode: u16, bounds: [f32; 2], scale: f32) -> crate::h1::Function {
    crate::h1::Function {
        function: kind,
        period: 2.5,
        result_scale: scale,
        ..h1_function(scaled_by, mode, bounds)
    }
}

/// Every periodic kind (2 to 11) converts to a Halo 2 periodic blob of
/// the same wave slot whose value, through Halo 2's export evaluator, is
/// Halo 1's over a run of times: unscaled with clip, normalise and
/// scale-to-fit bounds and a result scale, and scaled by an input where
/// the bounds start at 0.
#[test]
fn halo1_periodic_functions_match_halo1_through_halo2s_evaluator() {
    use tags::effects::function::FunctionType;
    let tables = wave_slab();
    let inputs = crate::h1::FunctionInputs { unit: [1, 0, 0, 0], ..Default::default() };
    for kind in crate::functions::HALO2_WAVES {
        let table = tables.wave_table(kind as u8).unwrap();
        let cases = [
            (h1_periodic(kind, 0, 0, [0.0, 1.0], 0.0), [1.0]),
            (h1_periodic(kind, 0, 0, [0.2, 0.9], 0.8), [1.0]),
            (h1_periodic(kind, 0, 1, [0.1, 0.6], 0.0), [1.0]),
            (h1_periodic(kind, 0, 2, [0.3, 0.8], 0.5), [1.0]),
            (h1_periodic(kind, 1, 0, [0.0, 1.0], 0.0), [0.35]),
            (h1_periodic(kind, 1, 1, [0.0, 0.9], 0.7), [0.6]),
            (h1_periodic(kind, 1, 2, [0.0, 0.7], 1.2), [0.8]),
        ];
        for (f, [input]) in cases {
            let mut notes = Vec::new();
            let got = crate::functions::convert(std::slice::from_ref(&f), &inputs, &mut notes);
            let spec = got[0].as_ref().unwrap_or_else(|e| panic!("kind {kind}: {e}"));
            assert!(notes.is_empty(), "{notes:?}");
            let blob = tags::effects::function::Function::parse(&spec.data).unwrap();
            assert_eq!((blob.kind, blob.sub_types, blob.is_ranged()), (FunctionType::Periodic, [kind as u8; 2], false));
            let scaled = f.scale_function_by != 0;
            assert_eq!(spec.import, if scaled { "driver_seat_power" } else { "one" });
            let import = if scaled { input } else { 1.0 };
            for step in 0..400 {
                let t = step as f32 * 0.037;
                let (h1, h2) = (h1_periodic_value(&f, t, input, table), h2_periodic_value(spec, t, import, &tables));
                assert!((h1 - h2).abs() < 2e-3, "kind {kind} {f:?} at {t}: Halo 1 {h1}, Halo 2 {h2}");
            }
        }
    }
}

/// A wave of two steps (a30's holo control indicator: a cosine, period
/// 0.75, two steps, step scale 1, bounds 0 to 1) is 0 below a wave value
/// of one half and 1 from one half up, as Halo 1's `floor(2 * wave)` is
/// (`0x8bed2..0x8beff`, clipped to 1 at the peak). Its blob reads the
/// same wave as the unstepped function, so the two agree on which side of
/// one half every sampled time falls, exactly.
#[test]
fn a_wave_of_two_steps_is_a_square_wave_on_the_same_wave() {
    let tables = wave_slab();
    let inputs = crate::h1::FunctionInputs::default();
    for kind in crate::functions::HALO2_WAVES {
        let plain = h1_periodic(kind, 0, 0, [0.0, 1.0], 0.0);
        let stepped = crate::h1::Function { step_count: 2, step_scale: 1.0, ..plain.clone() };
        let convert = |f: &crate::h1::Function| {
            crate::functions::convert(std::slice::from_ref(f), &inputs, &mut Vec::new()).remove(0).unwrap()
        };
        let (plain, stepped) = (convert(&plain), convert(&stepped));
        assert_eq!(stepped.import, "one");
        let mut seen = [false; 2];
        for step in 0..4000 {
            let t = step as f32 * 0.0123;
            let w = h2_periodic_value(&plain, t, 1.0, &tables);
            let got = h2_periodic_value(&stepped, t, 1.0, &tables);
            let want = if w >= 0.5 { 1.0 } else { 0.0 };
            assert_eq!(got, want, "kind {kind} at {t}: wave {w}");
            seen[want as usize] = true;
        }
        assert_eq!(seen, [true, true], "kind {kind} never swings");
    }
}

/// Halo 2's value of export `name` among `records` at `t` seconds, as
/// `0x000ba8c0` takes a periodic export with import `one`: the blob on
/// time mapped onto its range (`(hi - lo) * y + lo`, `0x0013bb90`), times
/// the value of the export `scale_by` names (`0x000baa4a`), clamped.
fn h2_chain_value(
    records: &[crate::functions::FunctionSpec],
    name: &str,
    t: f32,
    tables: &tags::effects::function::Tables,
) -> f32 {
    let s = records.iter().find(|s| s.export == name).unwrap_or_else(|| panic!("no export {name}"));
    assert_eq!(s.import, "one", "{name}");
    let f = tags::effects::function::Function::parse(&s.data).unwrap();
    let y = f.evaluate_with(t, 1.0, tables);
    let mut v = (f.range[1] - f.range[0]) * y + f.range[0];
    if !s.scale_by.is_empty() {
        v *= h2_chain_value(records, &s.scale_by, t, tables);
    }
    v.clamp(0.0, 1.0)
}

/// A wave of time in three or more steps (a10's command display: a slide
/// of period 2 s in eleven steps of 0.1, bounds 0 to 1) is Halo 1's
/// `floor(steps * w) * step_scale` (`0x8bed2..0x8beff`), clipped, through
/// Halo 2's export evaluator: a chain of one-step exports, each scaling by
/// the next, whose product is every level exactly, on the same wave as the
/// unstepped function.
#[test]
fn a_wave_of_many_steps_is_a_chain_of_one_step_exports() {
    use crate::functions::{FunctionSpec, records, step_link_name};
    let tables = wave_slab();
    let inputs = crate::h1::FunctionInputs::default();
    for (steps, step_scale) in [(11i16, 0.1f32), (6, 0.2), (3, 0.5), (4, 1.0 / 3.0)] {
        for kind in crate::functions::HALO2_WAVES {
            let plain = crate::h1::Function { period: 2.0, ..h1_periodic(kind, 0, 0, [0.0, 1.0], 0.0) };
            let stepped = crate::h1::Function { step_count: steps, step_scale, ..plain.clone() };
            let convert = |f: &crate::h1::Function| crate::functions::convert(std::slice::from_ref(f), &inputs, &mut Vec::new());
            let plain = convert(&plain).remove(0).unwrap();
            let got = convert(&stepped);
            let spec: &FunctionSpec = got[0].as_ref().unwrap_or_else(|e| panic!("{steps} steps, kind {kind}: {e}"));
            assert_eq!(spec.export, "a_out");
            assert_eq!(spec.scale_by, step_link_name("a_out", 1));
            let all = records(got.clone());
            assert_eq!(all.len(), 1 + spec.links.len());
            assert_eq!(all.last().unwrap().scale_by, "", "the innermost link scales by nothing");
            let level = |j: f64| {
                let x = j as f32 * step_scale;
                if x > 1.0 { 1.0 } else { x }
            };
            let mut seen = std::collections::BTreeSet::new();
            for i in 0..6000 {
                let t = i as f32 * 0.0071;
                let w = h2_periodic_value(&plain, t, 1.0, &tables);
                let want = level((f64::from(steps) * f64::from(w)).floor());
                let got = h2_chain_value(&all, "a_out", t, &tables);
                assert_eq!(got, want, "{steps} steps, kind {kind} at {t}: wave {w}");
                seen.insert(got.to_bits());
            }
            assert!(seen.len() >= 2, "{steps} steps, kind {kind} never steps");
        }
    }
}

/// Every level of eleven steps of 0.1 is the f32 product Halo 1's floor
/// times its step scale is, at both sides of every edge.
#[test]
fn a_step_chain_is_exact_at_its_edges() {
    use crate::functions::{chain_factors, step_edge, step_set};
    for steps in 3..=16i16 {
        for j in 1..=steps {
            let edge = step_edge(steps, j);
            assert!(f64::from(steps) * f64::from(edge) >= f64::from(j));
            assert!(f64::from(steps) * f64::from(edge.next_down()) < f64::from(j));
            let (min, max) = step_set(edge).unwrap();
            let value = |w: f32| ((max - min) * w + min).clamp(0.0, 1.0);
            for w in [0.0, edge.next_down().next_down(), edge.next_down()] {
                assert_eq!(value(w), 0.0, "{steps} steps, edge {j} at {w}");
            }
            for w in [edge, edge.next_up(), 1.0] {
                assert_eq!(value(w), 1.0, "{steps} steps, edge {j} at {w}");
            }
        }
    }
    let levels: Vec<f32> = (0..=10).map(|j| j as f32 * 0.1f32).map(|x| x.min(1.0)).collect();
    let a = chain_factors(&levels).unwrap();
    assert_eq!(a[0], 0.0);
    for q in 0..10 {
        // Below edge q + 1: links 1..=q read 1, the rest their low ends.
        let mut v = 1.0f32;
        for r in (q..10).rev() {
            v = (a[r] * v).clamp(0.0, 1.0);
        }
        assert_eq!(v, levels[q], "level {q}");
    }
}

/// Two steps convert as Halo 2 blobs only as the retail function has them:
/// other counts, a step scale, a scaled wave and other bounds are carried
/// for Halo 1's evaluator; a non-wave nothing moves folds to its constant.
#[test]
fn other_steps_are_carried() {
    let inputs = crate::h1::FunctionInputs { unit: [1, 0, 0, 0], ..Default::default() };
    let base = crate::h1::Function { step_count: 2, step_scale: 1.0, ..h1_periodic(2, 0, 0, [0.0, 1.0], 0.0) };
    let got = crate::functions::convert(std::slice::from_ref(&base), &inputs, &mut Vec::new());
    assert!(got[0].as_ref().unwrap().carried.is_none());
    // Three steps of a wave scaled by an input: the edges move with it.
    assert_carried(crate::h1::Function { step_count: 3, scale_function_by: 1, ..base.clone() }, &inputs, "a shape past a wave");
    assert_carried(crate::h1::Function { step_scale: 0.5, ..base.clone() }, &inputs, "step scale 0.5");
    assert_carried(crate::h1::Function { scale_function_by: 1, ..base.clone() }, &inputs, "threshold moves");
    assert_carried(crate::h1::Function { bounds_mode: 1, ..base.clone() }, &inputs, "only clip to 0 to 1");
    // A non-wave whose inputs never move is no refusal: it holds one value
    // every tick and converts as that constant (`functions::folded`).
    let constant = crate::h1::Function { function: 0, ..base.clone() };
    let got = crate::functions::convert(&[constant], &inputs, &mut Vec::new());
    assert_eq!(got[0].as_ref().unwrap().import, "zero");
}

/// a50's mustering door has the small door's functions and no device inputs
/// (every source 0, which reads 0). Its change colour 1 is output C, which
/// adds output B (a sawtooth of input C, mapped by table 1) to input A and
/// scales to fit 0.35 to 1; with both inputs 0, B is 0 (a wrap of 0, and a
/// table maps 0 to 0) and C is 0.35 every tick (H1 `0x8bf29`, `0x8bfcc`).
/// The same functions on the small door, whose input C is the delay, vary:
/// they are carried for Halo 1's evaluator, the note naming the
/// evaluator's address.
#[test]
fn a_function_nothing_moves_converts_as_its_constant() {
    let wave = crate::h1::Function { period: 0.5, function: 2, ..h1_function(1, 0, [0.0, 1.0]) };
    let flash = crate::h1::Function { map_to: 1, sawtooth_count: 4, ..h1_function(3, 0, [0.0, 1.0]) };
    let tint = crate::h1::Function { add: 6, ..h1_function(1, 2, [0.35, 1.0]) };
    let fs = [wave, flash, tint, h1_function(2, 0, [0.0, 1.0])];
    let value = |spec: &crate::functions::FunctionSpec| {
        let f = tags::effects::function::Function::parse(&spec.data).unwrap();
        f.range[0] + (f.range[1] - f.range[0]) * f.evaluate(0.0, 0.0)
    };

    let got = crate::functions::convert(&fs, &crate::h1::FunctionInputs::default(), &mut Vec::new());
    let b = got[1].as_ref().unwrap();
    let c = got[2].as_ref().unwrap();
    assert_eq!((b.import.as_str(), b.export.as_str(), value(b)), ("zero", "b_out", 0.0));
    assert_eq!((c.import.as_str(), c.export.as_str(), value(c)), ("zero", "c_out", 0.35));
    assert_eq!(crate::functions::primary_scale(3, &got).unwrap(), "c_out");

    let inputs = crate::h1::FunctionInputs { device: [3, 5, 6, 0], ..Default::default() };
    let mut notes = Vec::new();
    let got = crate::functions::convert(&fs, &inputs, &mut notes);
    assert!(got[1].as_ref().unwrap().carried.is_some());
    assert!(got[2].as_ref().unwrap().carried.is_some());
    assert!(notes.iter().any(|n| n.contains("a sawtooth of 4 wraps the value by 1 / 3 (H1 0x8bf03")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("adds input or output 6 (H1 0x8bf29)")), "{notes:?}");
    // Six steps of an input, and the holo sphere's: six steps of 0.2 of a
    // wave scaled by input B (on the sphere, device source 1, power), whose
    // edges move with the input, are carried. Its eleven steps of time
    // alone, the command display converts
    // (`a_wave_of_many_steps_is_a_chain_of_one_step_exports`).
    let steps = crate::h1::Function { step_count: 6, step_scale: 0.2, ..h1_function(2, 0, [0.0, 1.0]) };
    let holo = crate::h1::Function { period: 0.4, ..h1_periodic(5, 2, 0, [0.0, 1.0], 0.0) };
    let holo = crate::h1::Function { step_count: 6, step_scale: 0.2, ..holo };
    let mut notes = Vec::new();
    let got = crate::functions::convert(&[steps, holo], &inputs, &mut notes);
    assert!(got.iter().all(|f| f.as_ref().unwrap().carried.is_some()));
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes.iter().all(|n| n.contains("6 steps floor the value to multiples of 0.2 (H1 0x8bed2)")), "{notes:?}");
}

/// The small door (a50, d20) and the holo control sphere (a50), with their
/// records as the tags hold them (`obje +0x15c`): the outputs Halo 2's
/// shapes cannot express are carried exports whose data is Halo 1's
/// records, reading the inputs through `a_in`.. exports and the other
/// outputs through their Halo 2 exports.
#[test]
fn small_door_and_holo_sphere_carry_halo_1s_records() {
    use h1_contract::functions::{EXPORT_FLAG, Program, Record, Source};
    let one = |input: u16| Record {
        period: 1.0,
        scale_function_by: input,
        bounds: [0.0, 1.0],
        turn_off_with: -1,
        inverse_bounds: 1.0,
        inverse_period: 1.0,
        ..Record::default()
    };
    let door = [
        Record { period: 0.5, function: 2, inverse_period: 2.0, ..one(1) },
        Record { map_to: 1, sawtooth_count: 4, inverse_sawtooth: 1.0 / 3.0, ..one(3) },
        Record { add: 6, bounds_mode: 2, bounds: [0.35, 1.0], inverse_bounds: 1.0 / 0.65, ..one(1) },
        one(2),
    ];
    let fs: Vec<crate::h1::Function> = door.iter().copied().map(crate::h1::Function::from_record).collect();
    let inputs = crate::h1::FunctionInputs { device: [3, 5, 6, 0], ..Default::default() };
    let got = crate::functions::convert(&fs, &inputs, &mut Vec::new());
    let carried: Vec<bool> = got.iter().map(|s| s.as_ref().unwrap().carried.is_some()).collect();
    assert_eq!(carried, [false, true, true, false]);
    let records = crate::functions::records(got);
    let names: Vec<&str> = records.iter().map(|r| r.export.as_str()).collect();
    assert_eq!(names, ["a_out", "b_out", "a_in", "c_in", "c_out", "d_out"]);
    assert_eq!((records[2].import.as_str(), records[3].import.as_str()), ("position", "delay"));
    for (at, index) in [(1, 1u8), (4, 2)] {
        let r = &records[at];
        assert_eq!(r.flags, EXPORT_FLAG);
        assert_eq!(
            Program::decode(&r.data),
            Some(Program {
                index,
                inputs: [Some(2), None, Some(3), None],
                native_inputs: 0,
                functions: vec![Source::Export(0), Source::Carried(door[1]), Source::Carried(door[2]), Source::Export(5)],
            })
        );
        // Halo 2's reading of the data: a header of no Halo 2 type.
        let f = tags::effects::function::Function::parse(&r.data).unwrap();
        assert_eq!(f.range, [0.0, 0.0]);
    }

    let holo_c = Record { period: 0.4, function: 5, step_count: 6, inverse_step: 0.2, inverse_period: 2.5, ..one(2) };
    let holo = [one(0), one(0), holo_c, one(2)];
    let fs: Vec<crate::h1::Function> = holo.iter().copied().map(crate::h1::Function::from_record).collect();
    let inputs = crate::h1::FunctionInputs { device: [0, 1, 0, 0], ..Default::default() };
    let got = crate::functions::convert(&fs, &inputs, &mut Vec::new());
    let carried: Vec<bool> = got.iter().map(|s| s.as_ref().unwrap().carried.is_some()).collect();
    assert_eq!(carried, [false, false, true, false]);
    let records = crate::functions::records(got);
    let c = records.iter().find(|r| r.export == "c_out").unwrap();
    let b_in = records.iter().position(|r| r.export == "b_in").unwrap();
    assert_eq!(records[b_in].import, "power");
    let p = Program::decode(&c.data).unwrap();
    assert_eq!(p.inputs, [None, Some(b_in as u16), None, None]);
    assert_eq!(p.functions[2], Source::Carried(holo_c));
}

/// Halo 1 never writes a source-0 input (`0x0008b680`) and an object's
/// datum is zero-filled at creation (`0x0008b8df`), so a function scaled
/// by one imports Halo 2's `zero` and reads 0, as hunters' lights and the
/// Monitor's and Sentinel's looping sounds do.
#[test]
fn a_source_0_input_imports_zero() {
    let inputs = crate::h1::FunctionInputs::default();
    assert_eq!(crate::functions::input_import(&inputs, 0), Some("zero"));
    let got = crate::functions::convert(&[h1_function(1, 0, [0.0, 1.0])], &inputs, &mut Vec::new());
    assert_eq!(got[0].as_ref().unwrap().import, "zero");
    let tables = wave_slab();
    let f = h1_periodic(6, 4, 0, [0.0, 1.0], 0.0);
    let got = crate::functions::convert(&[f.clone(), f.clone(), f.clone(), f], &inputs, &mut Vec::new());
    let spec = got[3].as_ref().unwrap();
    assert_eq!(spec.import, "zero");
    assert_eq!(h2_periodic_value(spec, 0.7, 0.0, &tables), 0.0);
}

/// What a periodic blob can't hold is carried for Halo 1's evaluator,
/// never stood in for: a scaled wave whose bounds don't start at 0 or that
/// clips, a period scale, a wobble, an invert, a map-to, a period of 0. A
/// function kind Halo 1 has no table for stays a named refusal.
#[test]
fn halo1_periodic_shapes_past_a_blob_are_carried() {
    let inputs = crate::h1::FunctionInputs { unit: [1, 0, 0, 0], ..Default::default() };
    assert_carried(h1_periodic(10, 1, 0, [0.2, 1.0], 0.0), &inputs, "0xbaa27");
    assert_carried(h1_periodic(10, 1, 0, [0.0, 0.5], 0.0), &inputs, "0xbaa27");
    assert_carried(h1_periodic(10, 1, 1, [0.0, 0.5], 0.8), &inputs, "0xbaa27");
    assert_carried(crate::h1::Function { scale_period_by: 2, ..h1_periodic(4, 0, 0, [0.0, 1.0], 0.0) }, &inputs, "period scaled");
    assert_carried(crate::h1::Function { wobble: true, ..h1_periodic(8, 0, 0, [0.0, 1.0], 0.0) }, &inputs, "wobble");
    assert_carried(crate::h1::Function { flags: 1, ..h1_periodic(2, 0, 0, [0.0, 1.0], 0.0) }, &inputs, "invert");
    assert_carried(crate::h1::Function { map_to: 2, ..h1_periodic(2, 0, 0, [0.0, 1.0], 0.0) }, &inputs, "map-to 2");
    assert_carried(crate::h1::Function { period: 0.0, ..h1_periodic(2, 0, 0, [0.0, 1.0], 0.0) }, &inputs, "period 0");
    let twelve = crate::h1::Function { function: 12, ..h1_function(0, 0, [0.0, 1.0]) };
    let got = crate::functions::convert(&[twelve], &inputs, &mut Vec::new());
    assert!(got[0].as_ref().unwrap_err().contains("function 12"), "{got:?}");
}

/// Halo 1's waves 3, 5, 7, 9 and 11 are not Halo 2's tables: each is
/// carried for Halo 1's evaluator, scaled or not; the others convert to a
/// Halo 2 periodic blob at Halo 1's phase rate, `0.7 / period`.
#[test]
fn waves_halo_2_has_not_are_carried_and_the_rest_run_at_halo_1s_rate() {
    let inputs = crate::h1::FunctionInputs { unit: [1, 0, 0, 0], ..Default::default() };
    for kind in [3u16, 5, 7, 9, 11] {
        assert_carried(h1_periodic(kind, 0, 0, [0.0, 1.0], 0.0), &inputs, "is not Halo 2's");
        assert_carried(h1_periodic(kind, 1, 0, [0.0, 1.0], 0.0), &inputs, "is not Halo 2's");
    }
    for kind in crate::functions::HALO2_WAVES {
        let got = crate::functions::convert(&[h1_periodic(kind, 0, 0, [0.0, 1.0], 0.0)], &inputs, &mut Vec::new());
        let f = tags::effects::function::Function::parse(&got[0].as_ref().unwrap().data).unwrap();
        let frequency = f32::from_le_bytes(f.payload[0..4].try_into().unwrap());
        // h1_periodic's period is 2.5.
        assert!((frequency - 0.28).abs() < 1e-7, "kind {kind}: {frequency}");
    }
}

/// An input with no Halo 2 import names its object type and Halo 1
/// source; a vehicle's source comes before its unit's, an unset type's
/// before the object's base. A vehicle input is Halo 1's own number, so
/// its function is carried. An output that didn't convert carries its
/// reason to the attachment that names it.
#[test]
fn unconverted_inputs_name_their_type_and_source() {
    use crate::functions::{input_source, primary_scale};
    let inputs = crate::h1::FunctionInputs {
        object: [0, 3, 9, 0],
        unit: [7, 2, 0, 0],
        vehicle: [0, 12, 0, 0],
        weapon: [0; 4],
        device: [0; 4],
    };
    assert_eq!(input_source(&inputs, 0), ("unit", 7));
    assert_eq!(input_source(&inputs, 1), ("vehicle", 12));
    assert_eq!(input_source(&inputs, 2), ("object", 9));
    let fs = [h1_function(1, 0, [0.0, 1.0]), h1_function(2, 0, [0.0, 1.0]), h1_function(3, 0, [0.0, 1.0])];
    let got = crate::functions::convert(&fs, &inputs, &mut Vec::new());
    assert_eq!(got[0].as_ref().unwrap_err(), "input 1 (unit source 7) has no Halo 2 import");
    assert!(got[1].as_ref().unwrap().carried.is_some());
    assert_eq!(got[2].as_ref().unwrap_err(), "input 3 (object source 9) has no Halo 2 import");
    let weapon = crate::h1::FunctionInputs { weapon: [9, 0, 0, 0], ..Default::default() };
    let got = crate::functions::convert(&fs[..1], &weapon, &mut Vec::new());
    assert_eq!(
        primary_scale(1, &got).unwrap_err(),
        "output 1's function did not convert: input 1 (weapon source 9) has no Halo 2 import"
    );
}

/// A function that reads a vehicle input, even one whose Halo 2 name is
/// not proven (source 13, walk), is carried and reads Halo 1's own value
/// (H1 0x35a70, published by the vehicle step) through a vehicle input
/// export: marked [`EXPORT_FLAG`], importing `zero`, its data
/// `h1_contract::functions::Input`, and the carried function's data marks
/// that input native (`Program::native_input`).
#[test]
fn a_vehicle_input_function_is_carried_with_a_vehicle_input_export() {
    use h1_contract::functions::{EXPORT_FLAG, Input, Program};
    let inputs = crate::h1::FunctionInputs { vehicle: [0, 13, 0, 0], ..Default::default() };
    let mut notes = Vec::new();
    let got = crate::functions::convert(&[h1_function(2, 0, [0.0, 1.0])], &inputs, &mut notes);
    assert!(notes[0].contains("input 2 is vehicle source 13"), "{notes:?}");
    let records = crate::functions::records(got);
    assert_eq!(
        records.iter().map(|r| (r.import.as_str(), r.export.as_str(), r.flags)).collect::<Vec<_>>(),
        [("zero", "a_out", EXPORT_FLAG), ("zero", "b_in", EXPORT_FLAG)]
    );
    assert_eq!(Input::decode(&records[1].data), Some(Input { slot: 1 }));
    assert_eq!(Program::decode(&records[1].data), None);
    let program = Program::decode(&records[0].data).unwrap();
    assert_eq!(program.inputs, [None, Some(1), None, None]);
    assert!(program.native_input(1) && !program.native_input(0));
}

/// Halo 1's weapon sources 6, 15 and 16 (the energy sword's dynamic
/// light, the flamethrower's defoliant): source 6 is the constant 1.0 in
/// Halo 1's weapon input table (`0x000becae` loads `0x001f0a78`), so it
/// imports `one`; 15 and 16 are the barrel's rate-of-fire value gated on
/// the last-fired tick (`0x000bee8a`, tick stored at `0x000c0747`), which
/// Halo 2's `primary_firing` and `secondary_firing` compute from the same
/// fields (`0x000ff9c8`, tick stored at `0x00103537`). Source 9
/// (overheated) is not proven and stays unconverted.
#[test]
fn weapon_sources_6_15_and_16_import_the_names_that_compute_the_same_number() {
    let import = |n: u16| {
        let inputs = crate::h1::FunctionInputs { weapon: [n, 0, 0, 0], ..Default::default() };
        crate::functions::input_import(&inputs, 0)
    };
    assert_eq!(import(6), Some("one"));
    assert_eq!(import(15), Some("primary_firing"));
    assert_eq!(import(16), Some("secondary_firing"));
    assert_eq!(import(9), None);
    assert_eq!(import(19), None);
    // A function scaled by source 6 converts, with the import `one`.
    let inputs = crate::h1::FunctionInputs { weapon: [6, 0, 0, 0], ..Default::default() };
    let got = crate::functions::convert(&[h1_function(1, 0, [0.0, 1.0])], &inputs, &mut Vec::new());
    assert_eq!(got[0].as_ref().unwrap().import, "one");
}

/// Halo PC's weapon sources 17 and 18 ("primary firing on", "secondary
/// firing on": the flamethrower's stream and `fire_ft` loop) import Halo 2's
/// rate of fire, which holds while the weapon fires; `primary_firing`
/// would drop the loop on each tick without a shot. A function scaled by
/// 17 converts, so an attachment scaled by its output does.
#[test]
fn halo_pc_weapon_sources_17_and_18_import_the_rate_of_fire() {
    let import = |n: u16| {
        let inputs = crate::h1::FunctionInputs { weapon: [n, 0, 0, 0], ..Default::default() };
        crate::functions::input_import(&inputs, 0)
    };
    assert_eq!(import(17), Some("primary_rate_of_fire"));
    assert_eq!(import(18), Some("secondary_rate_of_fire"));
    let inputs = crate::h1::FunctionInputs { weapon: [0, 17, 0, 0], ..Default::default() };
    let got = crate::functions::convert(&[h1_function(2, 0, [0.0, 1.0])], &inputs, &mut Vec::new());
    assert_eq!(got[0].as_ref().unwrap().import, "primary_rate_of_fire");
    assert!(crate::functions::primary_scale(1, &got).is_ok());
}

fn bounded_for_test(mode: u16, bounds: [f32; 2]) -> Vec<u8> {
    let inputs = crate::h1::FunctionInputs { unit: [1, 0, 0, 0], ..Default::default() };
    let got = crate::functions::convert(&[h1_function(1, mode, bounds)], &inputs, &mut Vec::new());
    got[0].as_ref().unwrap().data.clone()
}

/// A rebuilt vehicle holds the functions given and each attachment's
/// primary scale.
#[test]
fn rebuilt_vehicle_holds_its_functions_and_primary_scales() {
    use crate::functions::FunctionSpec;
    use tags::defs::{self, Val};
    let def = |g: &[u8; 4]| tags::defs::Defs::builtin().group(FourCC(*g));
    let f = [FunctionSpec {
        flags: 4,
        import: "engine_hack".into(),
        export: "c_out".into(),
        turn_off_with: "driver_seat_power".into(),
        data: vec![0; 0x14],
        scale_by: "d_out".into(),
        ..Default::default()
    }];
    let a = [crate::rebuild::AttachmentSpec {
        group: *b"lsnd",
        tag: TagId(0xe100_0007),
        marker: String::new(),
        primary_scale: "c_out".into(),
        secondary_scale: "b_out".into(),
        change_colour: 0,
    }];
    let d = def(b"vehi").unwrap();
    let mut r = defs::default_record(d);
    crate::rebuild::object_effects(b"vehi", &mut r, "unit.obje", &a, None).unwrap();
    crate::rebuild::object_functions(b"vehi", &mut r, "unit.obje", &f).unwrap();
    let r = defs::from_built(d, &defs::to_built(d, &r, &mut |_| None).unwrap()).unwrap();
    assert_eq!(r.at("unit.obje.functions[0].import_name"), Some(&Val::text("engine_hack")));
    assert_eq!(r.at("unit.obje.functions[0].output"), Some(&Val::text("c_out")));
    assert_eq!(r.at("unit.obje.functions[0].turn_off_with"), Some(&Val::text("driver_seat_power")));
    assert_eq!(r.at("unit.obje.functions[0].default_function"), Some(&Val::Data(vec![0; 0x14])));
    assert_eq!(r.at("unit.obje.functions[0].scale_by"), Some(&Val::text("d_out")));
    assert_eq!(r.at("unit.obje.attachments[0].primary_scale"), Some(&Val::text("c_out")));
    assert_eq!(r.at("unit.obje.attachments[0].secondary_scale"), Some(&Val::text("b_out")));
    assert_eq!(r.at("unit.obje.attachments[0].change_colour"), Some(&Val::Int(0)));
}

#[test]
fn a_converted_particles_frame_always_has_a_function() {
    // The sprite draw path evaluates `frame` (prt3 +0x5c) and reads its
    // function's header byte with no null check (0x00246cfc): an empty
    // frame faults reading address 1. The base's static particles leave
    // it empty because they draw the static quad instead.
    use crate::particles::{first_sprite_frame, sprite_frame};
    use tags::defs::{self, Defs, Val};
    use tags::effects::function::{Function, FunctionType};
    let d = Defs::builtin().group(FourCC(*b"prt3")).unwrap();
    let mut r = defs::default_record(d);
    r.set("frame.function", Val::Data(Vec::new())).unwrap();
    sprite_frame(&mut r).unwrap();
    let Some(Val::Data(b)) = r.at("frame.function") else { panic!("frame function") };
    assert_eq!(b, &first_sprite_frame());
    assert_eq!(b.len(), 0x1c);
    let f = Function::parse(b).unwrap();
    assert_eq!(f.kind, FunctionType::Constant);
    assert!(!f.is_ranged() && !f.is_raw_output());
    assert_eq!(f.range, [0.0, 0.0]);
    // The first sprite whatever the inputs.
    for x in [0.0, 0.5, 1.0] {
        assert_eq!(f.evaluate(x, x), 0.0);
    }
    // It survives the write: the built tag holds the 0x1c bytes.
    let built = defs::to_built(d, &r, &mut |_| None).unwrap();
    let back = defs::from_built(d, &built).unwrap();
    assert_eq!(back.at("frame.function"), Some(&Val::Data(first_sprite_frame())));

    // Bytes that aren't a function are replaced too.
    r.set("frame.function", Val::Data(vec![1, 0, 0])).unwrap();
    sprite_frame(&mut r).unwrap();
    assert_eq!(r.at("frame.function"), Some(&Val::Data(first_sprite_frame())));

    // A function the base gave is kept.
    let mut kept = Function::parse(&first_sprite_frame()).unwrap();
    kept.range = [0.25, 0.75];
    r.set("frame.function", Val::Data(kept.to_bytes())).unwrap();
    sprite_frame(&mut r).unwrap();
    assert_eq!(r.at("frame.function"), Some(&Val::Data(kept.to_bytes())));
}

/// An invented Halo 1 trigger: flags at `+0`, charging time at `+0x48`.
fn h1_trigger(flags: u32, charging: f32) -> Vec<u8> {
    let mut t = vec![0u8; crate::h1::TRIGGER_SIZE];
    t[0..4].copy_from_slice(&flags.to_le_bytes());
    let at = crate::arsenal::H1_TRIGGER_CHARGING_TIME;
    t[at..at + 4].copy_from_slice(&charging.to_le_bytes());
    t
}

/// Custom Edition sets trigger flag 13 (`projectile is client side only`,
/// a netcode hint with no Halo 2 barrel flag) on almost every weapon: it is
/// dropped from the barrel flags, not refused, and bit 14 still is.
#[test]
fn a_custom_edition_trigger_client_side_flag_is_dropped_not_refused() {
    use crate::arsenal::{H1_TRIGGER_CLIENT_SIDE_ONLY, check_trigger_flags};
    // The vehicle gun triggers of dangercanyon: 0x3020, 0x2020, 0x2000.
    for flags in [0, 0x2000, 0x2008, 0x3020, 0x2408, 0x1020, 0x2028] {
        check_trigger_flags(0, flags).unwrap();
    }
    for flags in [0x4000, 0x4020, 0x10, 0x8000] {
        let e = check_trigger_flags(1, flags).unwrap_err().to_string();
        assert!(e.contains(&format!("unsupported flags {flags:#x} on trigger 1")), "{e}");
    }
    // The Halo 2 trigger does not change with it.
    let plain = crate::arsenal::h2_triggers(&[h1_trigger(0x1020, 0.0)]);
    let ce = crate::arsenal::h2_triggers(&[h1_trigger(0x1020 | H1_TRIGGER_CLIENT_SIDE_ONLY, 0.0)]);
    assert_eq!(plain, ce);
}

/// Every weapon trigger of the Custom Edition maps in `$H1_CE_DIR` passes
/// the flag check.
#[test]
#[ignore = "reads Custom Edition maps ($H1_CE_DIR)"]
fn every_custom_edition_weapon_trigger_has_supported_flags() {
    let dir = std::path::PathBuf::from(std::env::var("H1_CE_DIR").expect("set H1_CE_DIR"));
    let mut seen = 0;
    for name in ["dangercanyon", "deathisland", "gephyrophobia", "icefields", "infinity", "timberland"] {
        let map = h1_map::H1Map::open_ce(dir.join(format!("{name}.map")), &dir).unwrap();
        for t in map.tags().iter().filter(|t| t.group == h1_map::Group::new(b"weap")) {
            let b = crate::h1::tag_bytes(&map, t, b"weap", crate::h1::WEAP_SIZE).unwrap();
            for (i, trigger) in crate::h1::elements(&map, b, 0x4fc, crate::h1::TRIGGER_SIZE).unwrap().iter().enumerate() {
                let flags = u32::from_le_bytes(trigger[..4].try_into().unwrap());
                crate::arsenal::check_trigger_flags(i, flags).unwrap_or_else(|e| panic!("{name}: {}: {e}", t.name));
                seen += 1;
            }
        }
    }
    assert!(seen > 100, "{seen} triggers");
}

#[test]
fn every_halo1_trigger_gets_a_halo2_trigger_naming_its_barrel() {
    use crate::arsenal::{TriggerWords, h2_triggers};
    assert!(h2_triggers(&[]).is_empty());
    // An automatic rifle: one trigger, input 0, behaviour 0, barrel 0.
    let auto = h2_triggers(&[h1_trigger(0, 0.0)]);
    assert_eq!(auto, [TriggerWords::new(0, 0, 0, -1)]);
    assert_eq!(auto[0].0[1..4], [0, 0xffff_0000, 1]);
    // Once per press (flag 0x8): behaviour 1, `+0xc` 0.
    let semi = h2_triggers(&[h1_trigger(0x408, 0.0)]);
    assert_eq!(
        (semi[0].behaviour(), semi[0].primary(), semi[0].secondary(), semi[0].0[3]),
        (1, 0, -1, 0)
    );
    // Two triggers, neither charging: two Halo 2 triggers on inputs 0 and
    // 1, each firing its own barrel (a cannon and its machine gun).
    let two = h2_triggers(&[h1_trigger(0x28, 0.0), h1_trigger(0x20, 0.0)]);
    assert_eq!(
        two,
        [TriggerWords::new(0, 1, 0, -1), TriggerWords::new(1, 0, 1, -1)]
    );
    assert_eq!(two[1].input(), 1);
    // A charging first trigger with a second: one trigger, barrel 1 the
    // charged shot, behaviour and `+0xc` 2, the charge time carried.
    let charge = h2_triggers(&[h1_trigger(0, 0.6), h1_trigger(4, 0.0)]);
    assert_eq!(charge.len(), 1);
    let c = charge[0];
    assert_eq!(
        (c.input(), c.behaviour(), c.primary(), c.secondary(), c.0[3]),
        (0, 2, 0, 1, 2)
    );
    assert_eq!(c.charging_time(), 0.6);
    // A single-barrel fuel rod discharges the same barrel it charged.
    let fuel = h2_triggers(&[h1_trigger(8, 1.25)])[0];
    assert_eq!((fuel.behaviour(), fuel.primary(), fuel.secondary()), (2, 0, 0));
    assert_eq!((fuel.0[6], fuel.charging_time()), (1, 1.25));
}

/// Identical unflagged barrels must obey their own weapon's trigger
/// semantics. Pellet count and ammunition cost are independent of both.
#[test]
fn shotgun_and_automatic_have_distinct_inputs_on_the_same_barrel() {
    use crate::arsenal::{WeaponParts, weapon};
    use crate::h1::{TRIGGER_SIZE, Trigger, WEAP_SIZE, Weapon};
    use tags::defs::{self, Defs, Val};

    let mut source = vec![0; WEAP_SIZE + TRIGGER_SIZE];
    let t = &mut source[WEAP_SIZE..];
    t[4..8].copy_from_slice(&2.0_f32.to_le_bytes());
    t[0x22..0x24].copy_from_slice(&1_i16.to_le_bytes());
    t[0x6e..0x70].copy_from_slice(&15_i16.to_le_bytes());
    t[0x38..0x3c].copy_from_slice(&0.5_f32.to_le_bytes());
    let d = Defs::builtin().group(FourCC(*b"weap")).unwrap();
    for (kind, single, prediction) in [(1, 1_i16, 2), (0, 0, 1)] {
        let w = Weapon {
            weapon_type: kind,
            triggers: vec![Trigger::default()],
            ..Default::default()
        };
        let built = weapon(&w, &source, &WeaponParts::default()).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        let Some(Val::Block(triggers)) = r.at("triggers") else {
            panic!("triggers")
        };
        let Some(Val::Block(barrels)) = r.at("barrels") else {
            panic!("barrels")
        };
        let bytes = |path, record| {
            defs::to_built(d.child(path).unwrap(), record, &mut |_| None)
                .unwrap()
                .bytes
        };
        let tr = bytes("triggers", &triggers[0]);
        let b = bytes("barrels", &barrels[0]);
        let short = |buf: &[u8], offset: usize| i16::from_le_bytes([buf[offset], buf[offset + 1]]);
        assert_eq!(short(&tr, 6), single);
        assert_eq!((short(&b, 0x1c), short(&b, 0x1e)), (single, single));
        assert_eq!(short(&b, 0x34), prediction);
        assert_eq!((short(&b, 0x2a), short(&b, 0x6a)), (1, 15));
        assert_eq!(&b[0x50..0x54], &2.0_f32.to_le_bytes());
        assert_eq!(&b[0x98..0x9c], &u32::MAX.to_le_bytes());
    }
}

/// A vehicle's weapon spends no rounds, as every retail vehicle weapon:
/// each barrel names no magazine and keeps the rounds a shot takes. The
/// scorpion cannon's shape (Blood Gulch: trigger 0 once per press, 1 of 1
/// loaded round, reload 0, chamber 4; trigger 1 the machine gun, no
/// magazine) waits its magazine's cycle between shells; a magazine of many
/// shots (the ghost gun's 50) adds no wait. Off a vehicle the barrels keep
/// Halo 1's magazine.
#[test]
fn a_vehicle_weapon_spends_no_rounds_and_waits_its_magazine_cycle() {
    use crate::arsenal::{WeaponParts, vehicle_shot_cycle, weapon};
    use crate::h1::{Magazine, TRIGGER_SIZE, Trigger, WEAP_SIZE, Weapon};
    use tags::defs::{self, Defs, Val};

    let mut source = vec![0; WEAP_SIZE + 2 * TRIGGER_SIZE];
    let cannon = WEAP_SIZE;
    source[cannon..cannon + 4].copy_from_slice(&0x28u32.to_le_bytes());
    source[cannon + 0x20..cannon + 0x22].copy_from_slice(&0i16.to_le_bytes());
    source[cannon + 0x22..cannon + 0x24].copy_from_slice(&1i16.to_le_bytes());
    let gun = WEAP_SIZE + TRIGGER_SIZE;
    source[gun..gun + 4].copy_from_slice(&0x20u32.to_le_bytes());
    source[gun + 4..gun + 8].copy_from_slice(&15.0f32.to_le_bytes());
    source[gun + 8..gun + 12].copy_from_slice(&15.0f32.to_le_bytes());
    source[gun + 0x20..gun + 0x22].copy_from_slice(&(-1i16).to_le_bytes());
    source[gun + 0x22..gun + 0x24].copy_from_slice(&1i16.to_le_bytes());
    let mut w = Weapon {
        magazines: vec![Magazine {
            flags: 2,
            rounds_total_initial: 9999,
            rounds_total_maximum: 9999,
            rounds_loaded_maximum: 1,
            reload_time: 0.0,
            rounds_reloaded: 1,
            chamber_time: 4.0,
            ..Default::default()
        }],
        triggers: vec![
            Trigger { flags: 0x28, magazine: 0, rounds_per_shot: 1, ..Default::default() },
            Trigger { flags: 0x20, magazine: -1, rounds_per_shot: 1, ..Default::default() },
        ],
        ..Default::default()
    };
    assert_eq!(vehicle_shot_cycle(&w, 0), Some(4.0));
    assert_eq!(vehicle_shot_cycle(&w, 1), None);
    assert_eq!(vehicle_shot_cycle(&w, 2), None);

    let d = Defs::builtin().group(FourCC(*b"weap")).unwrap();
    let barrels = |w: &Weapon, vehicle: bool| -> Vec<Vec<u8>> {
        let parts = WeaponParts { vehicle, ..Default::default() };
        let r = defs::from_built(d, &weapon(w, &source, &parts).unwrap()).unwrap();
        let Some(Val::Block(barrels)) = r.at("barrels") else {
            panic!("barrels")
        };
        barrels
            .iter()
            .map(|b| defs::to_built(d.child("barrels").unwrap(), b, &mut |_| None).unwrap().bytes)
            .collect()
    };
    let short = |b: &[u8], at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
    let float = |b: &[u8], at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let on = barrels(&w, true);
    // Magazine -1, one round a shot, a shell every 4 s; the gun no wait.
    assert_eq!((short(&on[0], 0x28), short(&on[0], 0x2a), float(&on[0], 0x20)), (-1, 1, 4.0));
    assert_eq!((short(&on[1], 0x28), short(&on[1], 0x2a), float(&on[1], 0x20)), (-1, 1, 0.0));
    let off = barrels(&w, false);
    assert_eq!((short(&off[0], 0x28), float(&off[0], 0x20)), (0, 0.0));
    assert_eq!(short(&off[1], 0x28), -1);
    // The ghost gun's shape: 50 loaded, a reload of 2 s; no wait added.
    w.magazines[0].rounds_loaded_maximum = 50;
    w.magazines[0].reload_time = 2.0;
    assert_eq!(vehicle_shot_cycle(&w, 0), None);
    assert_eq!((short(&barrels(&w, true)[0], 0x28), float(&barrels(&w, true)[0], 0x20)), (-1, 0.0));
}

/// A charging trigger carries Halo 1's charge after its charging time:
/// charged time, overcharged action, charged illumination and spew time
/// (Halo 1 `+0x4c..+0x5c`, Halo 2 `+0x20..+0x30`), as Blood Gulch's
/// plasma pistol holds them (45.0, 0, 1.0, 0); the overcharged action's
/// pad stays 0.
#[test]
fn a_charging_trigger_carries_its_charge() {
    use crate::arsenal::{H1_TRIGGER_CHARGED, h2_triggers};
    let mut first = h1_trigger(0, 0.6);
    let at = H1_TRIGGER_CHARGED;
    first[at..at + 4].copy_from_slice(&45.0f32.to_le_bytes());
    first[at + 4..at + 8].copy_from_slice(&0xabcd_0002u32.to_le_bytes());
    first[at + 8..at + 12].copy_from_slice(&1.0f32.to_le_bytes());
    first[at + 12..at + 16].copy_from_slice(&0.25f32.to_le_bytes());
    let c = h2_triggers(&[first, h1_trigger(4, 0.0)])[0];
    assert_eq!(c.charging_time(), 0.6);
    assert_eq!(c.charged_time(), 45.0);
    assert_eq!(c.overcharged_action(), 2);
    assert_eq!(c.0[9], 2, "the pad after the action stays 0");
    assert_eq!(c.charged_illumination(), 1.0);
    assert_eq!(c.spew_time(), 0.25);
    // A trigger that does not charge carries none of it.
    let mut plain = h1_trigger(0, 0.0);
    plain[at..at + 4].copy_from_slice(&45.0f32.to_le_bytes());
    assert_eq!(h2_triggers(&[plain])[0].charged_time(), 0.0);
}

/// Halo 1's plasma pistol (Blood Gulch): two triggers naming one magazine
/// that holds nothing, 0 rounds a shot, the first charging for 0.6 s. Halo
/// 2's barrel start reads a named magazine with no rounds as out of
/// ammunition and clears the triggers on every idle tick, so the pistol
/// never fired in play. The converted weapon has the trigger a charging
/// weapon needs (behaviour 2 on input 0, barrel 0 for the tap, barrel 1 for
/// the charged shot, the release action 1 that charges, the charging time
/// and illumination) and barrels that name no magazine, as Halo 2's own
/// plasma pistol does. A weapon with real rounds keeps its magazine.
#[test]
fn a_charging_energy_weapon_has_the_trigger_and_barrels_that_let_it_fire() {
    use crate::arsenal::{WeaponParts, energy_barrel, weapon};
    use crate::h1::{Magazine, TRIGGER_SIZE, Trigger, WEAP_SIZE, Weapon};
    use tags::defs::{self, Defs, Val};

    let mut source = vec![0; WEAP_SIZE + 2 * TRIGGER_SIZE];
    let first = WEAP_SIZE;
    let second = WEAP_SIZE + TRIGGER_SIZE;
    source[first + 0x48..first + 0x4c].copy_from_slice(&0.6f32.to_le_bytes());
    source[first + 0x54..first + 0x58].copy_from_slice(&1.0f32.to_le_bytes());
    source[first + 0xb8..first + 0xbc].copy_from_slice(&0.16f32.to_le_bytes());
    source[second..second + 4].copy_from_slice(&4u32.to_le_bytes());
    source[second + 0xb8..second + 0xbc].copy_from_slice(&1.0f32.to_le_bytes());
    let plasma_pistol = |magazine: Magazine, rounds_per_shot: i16| Weapon {
        magazines: vec![magazine],
        triggers: vec![
            Trigger { magazine: 0, rounds_per_shot, ..Default::default() },
            Trigger { flags: 4, magazine: 0, rounds_per_shot, ..Default::default() },
        ],
        ..Default::default()
    };
    let w = plasma_pistol(Magazine::default(), 0);
    assert!(energy_barrel(&w, 0) && energy_barrel(&w, 1));
    assert!(!energy_barrel(&w, 2), "no such trigger");

    let d = Defs::builtin().group(FourCC(*b"weap")).unwrap();
    let blocks = |w: &Weapon| {
        let built = weapon(w, &source, &WeaponParts::default()).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        let rows = |path: &str| {
            let Some(Val::Block(rows)) = r.at(path) else { panic!("{path}") };
            rows.iter()
                .map(|e| defs::to_built(d.child(path).unwrap(), e, &mut |_| None).unwrap().bytes)
                .collect::<Vec<_>>()
        };
        (rows("triggers"), rows("barrels"))
    };
    let short = |b: &[u8], at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
    let float = |b: &[u8], at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());

    let (triggers, barrels) = blocks(&w);
    // One trigger, behaviour and `+0xc` 2, barrel 0 then barrel 1, the
    // release action 1 (charge), 0.6 s to charge, illumination 1.
    assert_eq!(triggers.len(), 1);
    let t = &triggers[0];
    assert_eq!((short(t, 4), short(t, 6), short(t, 8), short(t, 10), short(t, 12)), (0, 2, 0, 1, 2));
    assert_eq!((short(t, 0x18), short(t, 0x1a)), (1, 0));
    assert_eq!((float(t, 0x1c), float(t, 0x28)), (0.6, 1.0));
    // Two barrels, neither with a magazine, no rounds a shot, one shot a
    // fire; Halo 1's heat per round stays.
    assert_eq!(barrels.len(), 2);
    for b in &barrels {
        assert_eq!((short(b, 0x28), short(b, 0x2a)), (-1, 0));
        assert_eq!((short(b, 0x1c), short(b, 0x1e)), (1, 1));
    }
    assert_eq!((float(&barrels[0], 0xa4), float(&barrels[1], 0xa4)), (0.16, 1.0));

    // A magazine with rounds, or a shot that takes one, is Halo 1's.
    let loaded = Magazine { rounds_total_maximum: 100, rounds_loaded_maximum: 100, ..Default::default() };
    assert!(!energy_barrel(&plasma_pistol(loaded.clone(), 0), 0));
    assert!(!energy_barrel(&plasma_pistol(Magazine::default(), 1), 0));
    let (_, barrels) = blocks(&plasma_pistol(loaded, 0));
    assert_eq!(short(&barrels[0], 0x28), 0);
}

#[test]
fn the_reserve_maximum_is_the_total_less_the_loaded() {
    use crate::arsenal::reserve_maximum;
    assert_eq!(reserve_maximum(600, 60), 540);
    assert_eq!(reserve_maximum(24, 4), 20);
    assert_eq!(reserve_maximum(0, 0), 0);
    assert_eq!(reserve_maximum(4, 8), 0);
}

/// A weapon fires Halo 1's effects: each barrel takes its own trigger's
/// firing effects (firing, misfire, empty) in order, with the damage the
/// parts give, and a barrel whose trigger has none gets none (before
/// converter version 97 every barrel took the Halo 2 counterpart's, the
/// last one's when it had fewer barrels). A magazine takes Halo 1's
/// reloading and chambering effects, and the root's Halo 1 references
/// win over the counterpart's.
#[test]
fn a_weapon_fires_and_reloads_with_halo1_s_effects() {
    use crate::arsenal::{
        FIRING_DAMAGE_REFS, FIRING_EFFECT_REFS, FiringParts, MAGAZINE_CHAMBERING_EFFECT,
        MAGAZINE_RELOADING_EFFECT, WeaponParts, weapon,
    };
    use crate::h1::{Magazine, TRIGGER_SIZE, Trigger, WEAP_SIZE, Weapon};
    use tags::defs::{self, Defs, Record, Target, Val};

    let w = Weapon {
        magazines: vec![Magazine { flags: 5, chamber_time: 1.25, ..Default::default() }],
        triggers: vec![Trigger::default(), Trigger::default()],
        ..Default::default()
    };
    let mut b = vec![0u8; WEAP_SIZE + 2 * TRIGGER_SIZE];
    b[WEAP_SIZE+0xc..WEAP_SIZE+0x10].copy_from_slice(&0.25f32.to_le_bytes());
    let shake = TagId(0xe123_0045);
    let (effe, snd) = (FourCC(*b"effe"), FourCC(*b"snd!"));
    let parts = WeaponParts {
        firing_effects: vec![vec![
            FiringParts {
                // Halo 1's empty effect may be a sound (the plasma rifle's).
                effects: [Some((effe, local(3))), None, Some((snd, local(4)))],
                damage: [Some(shake), None, None],
                shot_count: [2, 7],
            },
            FiringParts {
                effects: [Some((effe, local(5))), None, None],
                damage: [None; 3],
                shot_count: [8, 12],
            },
        ]],
        magazine_objects: vec![vec![(9, local(12))]],
        magazine_effects: vec![[
            Some((FourCC(*b"effe"), local(6))),
            Some((FourCC(*b"effe"), local(7))),
        ]],
        halo1: vec![("ready_effect".into(), FourCC(*b"snd!"), local(8))],
        ..Default::default()
    };
    let root = weapon(&w, &b, &parts).unwrap();
    let d = Defs::builtin().group(FourCC(*b"weap")).unwrap();
    let r = defs::from_built(d, &root).unwrap();
    let block = |r: &Record, p: &str| match r.at(p) {
        Some(Val::Block(b)) => b.clone(),
        x => panic!("{p}: {x:?}"),
    };
    let target = |r: &Record, p: &str| match r.at(p) {
        Some(Val::Ref {
            target: Target::Id(id),
            ..
        }) if *id != TagId::NULL => Some(*id),
        Some(Val::Ref { .. }) => None,
        x => panic!("{p}: {x:?}"),
    };
    let barrels = block(&r, "barrels");
    assert_eq!(barrels.len(), 2);
    assert_eq!(barrels[0].bytes("rate_of_fire_acceleration_rate", 4), Some(4.0f32.to_le_bytes().to_vec()));
    assert_eq!(barrels[1].bytes("rate_of_fire_acceleration_rate", 4), Some(1000.0f32.to_le_bytes().to_vec()));
    let fx = block(&barrels[0], "firing_effects");
    assert_eq!(fx.len(), 2);
    assert_eq!(fx[0].bytes("shot_count_lower_bound", 4), Some(vec![2, 0, 7, 0]));
    assert_eq!(fx[1].bytes("shot_count_lower_bound", 4), Some(vec![8, 0, 12, 0]));
    let effects = |e: &Record| FIRING_EFFECT_REFS.map(|p| target(e, p));
    let damage = |e: &Record| FIRING_DAMAGE_REFS.map(|p| target(e, p));
    assert_eq!(effects(&fx[0]), [Some(local(3)), None, Some(local(4))]);
    // The group word is the target's, written by the builder (a `snd!`
    // placeholder's is `snd!`): `from_built` reads it back as 0, so the
    // groups are checked on the built map (`weapon_sounds_disc`).
    assert_eq!(damage(&fx[0]), [Some(shake), None, None]);
    assert_eq!(effects(&fx[1]), [Some(local(5)), None, None]);
    assert!(
        block(&barrels[1], "firing_effects").is_empty(),
        "the second trigger has no firing effects of its own"
    );
    let mags = block(&r, "magazines");
    assert_eq!(mags[0].bytes("flags", 4), Some(5u32.to_le_bytes().to_vec()));
    assert_eq!(mags[0].bytes("chamber_time", 4), Some(1.25f32.to_le_bytes().to_vec()));
    let objects = block(&mags[0], "magazine_equipment");
    assert_eq!(objects[0].bytes("rounds", 4), Some(9u32.to_le_bytes().to_vec()));
    assert_eq!(target(&objects[0], "equipment"), Some(local(12)));
    assert_eq!(target(&mags[0], MAGAZINE_RELOADING_EFFECT), Some(local(6)));
    assert_eq!(target(&mags[0], MAGAZINE_CHAMBERING_EFFECT), Some(local(7)));
    assert_eq!(target(&r, "ready_effect"), Some(local(8)));
    // Slots no part names are empty.
    assert_eq!(target(&r, "pickup_sound"), None);
}

/// A rebuilt seat's gunner role is Halo 1's alone: the role word's player
/// gunner bit (`0x000cc810` makes a seat with it, ridden by a player, the
/// vehicle's gunner) is dropped, so a driver seat whose role word carries
/// it (the retail warthog driver's `0x48014`) does not fire the gun.
#[test]
fn a_rebuilt_seat_s_gunner_is_halo_1_s_alone() {
    use crate::rebuild::{SEAT_DRIVER, SEAT_GUNNER, SEAT_PLAYER_GUNNER, seat_flags};
    let driver = seat_flags(0x14, 0x48014);
    assert_eq!(driver & SEAT_PLAYER_GUNNER, 0, "{driver:#x}");
    assert_eq!(driver & SEAT_GUNNER, 0, "{driver:#x}");
    assert_ne!(driver & SEAT_DRIVER, 0, "{driver:#x}");
    // Halo 1's gunner keeps its bit whatever the role word.
    assert_ne!(seat_flags(0x198, 0) & SEAT_GUNNER, 0);
    assert_ne!(seat_flags(0x198, SEAT_PLAYER_GUNNER) & SEAT_GUNNER, 0);
    // Other role bits above Halo 1's pass through.
    assert_eq!(seat_flags(0, 1 << 20), 1 << 20);
}

/// A slot Halo 1 fills (`arsenal::Halo1Refs`) holds Halo 1's converted
/// tag, or none where Halo 1 names none, over the counterpart's; the
/// counterpart's other slots stay.
#[test]
fn only_the_source_projectile_slots_get_references() {
    use crate::arsenal::{self, PROJECTILE_DETONATION, PROJECTILE_FLYBY_SOUND};
    use tags::defs::{self, Defs, Target, Val};
    let d = Defs::builtin().group(FourCC(*b"proj")).unwrap();
    let mut r = defs::default_record(d);
    let halo1 = vec![
        arsenal::halo1_ref(PROJECTILE_FLYBY_SOUND, b"snd!", None),
        arsenal::halo1_ref(PROJECTILE_DETONATION, b"effe", Some(local(3))),
    ];
    arsenal::refs(&mut r, &halo1).unwrap();
    let target = |p: &str| match r.at(p) {
        Some(Val::Ref { target, .. }) => target.clone(),
        v => panic!("{p}: {v:?}"),
    };
    assert_eq!(target(PROJECTILE_FLYBY_SOUND), Target::Null);
    assert_eq!(target(PROJECTILE_DETONATION), Target::Id(local(3)));
    assert_eq!(target("impact_effect"), Target::Null);
}

#[test]
fn a_fixture_changes_the_light_emission_and_keeps_the_shape() {
    let source = crate::h1::Light {
        flags: crate::h1::Light::DYNAMIC,
        radius: 3.5,
        radius_modifier: [1.0, 1.0],
        lens_flare_radius: 0.0,
        falloff_angle: 0.0,
        cutoff_angle: std::f32::consts::PI,
        colour_lower: [1.0; 4],
        colour_upper: [1.0; 4],
        duration_ticks: 0.0,
        lens_flare: None,
    };
    let original = crate::rebuild::light(&source).unwrap();
    let rebuilt = crate::rebuild::fixture_light(
        &original,
        h1_convert::fixture::Lighting {
            rgb: [0.1, 0.3, 0.8],
            intensity: 0.25,
        },
    )
    .unwrap();
    let channel = |root: &map::build::Block, at: usize| {
        f32::from_le_bytes(root.bytes[at..at + 4].try_into().unwrap())
    };
    assert_eq!(channel(&rebuilt, 0x18), 3.5);
    assert_eq!(channel(&original, 0x70), 1.0);
    for field in [0x40, 0x4c, 0x58, 0x64] {
        assert_eq!(
            [
                channel(&rebuilt, field),
                channel(&rebuilt, field + 4),
                channel(&rebuilt, field + 8)
            ],
            [0.1, 0.3, 0.8],
        );
    }
    assert_eq!(
        [channel(&rebuilt, 0x70), channel(&rebuilt, 0x74)],
        [0.25; 2]
    );
}

/// Every projectile's gravity scales are Halo 1's word for word: the
/// world's gravity is scaled to Halo 1's at run time (`h1_sim::gravity`),
/// so a bullet (scale 1) keeps Halo 1's drop and a grenade (scale 1.5,
/// water 0.5) its arc.
#[test]
fn projectile_gravity_scales_are_halo1s() {
    use tags::defs::{self, Defs};
    let d = Defs::builtin().group(map::FourCC(*b"proj")).unwrap();
    for (air, water) in [(1.0f32, 1.0f32), (1.5, 0.5), (0.0, 0.0)] {
        let mut b = [0u8; crate::h1::PROJ_SIZE];
        b[0x1cc..0x1d0].copy_from_slice(&air.to_le_bytes());
        b[0x1d8..0x1dc].copy_from_slice(&water.to_le_bytes());
        let p = crate::h1::Projectile {
            object: crate::h1::Object {
                texture_override: 0,
                object_type: 0,
                acceleration_scale: 0.0,
                flags: 0,
                bounding_radius: 0.1,
                bounding_offset: [0.0; 3],
                model: None,
                animation: None,
                collision: None,
                physics: None,
                modifier_shader: None,
                creation_effect: None,
                attachments: Vec::new(),
                widgets: Vec::new(),
                change_colours: Vec::new(),
            },
            flags: 0,
            detonation_timer_starts: 0,
            impact_noise: 0,
            super_detonation: None,
            effect: None,
            ai_perception_radius: 0.0,
            collision_radius: 0.0,
            arming_time: 0.0,
            danger_radius: 0.0,
            timer: [0.0; 2],
            minimum_velocity: 0.0,
            maximum_range: 0.0,
            air_gravity_scale: air,
            air_damage_range: [0.0; 2],
            water_gravity_scale: water,
            water_damage_range: [0.0; 2],
            initial_velocity: 0.0,
            final_velocity: 0.0,
            guided_angular_velocity: 0.0,
            detonation_noise: 0,
            detonation_started: None,
            flyby_sound: None,
            attached_detonation_damage: None,
            impact_damage: None,
            material_responses: Vec::new(),
        };
        let root = crate::arsenal::projectile(&p, &b, &Default::default()).unwrap();
        let r = defs::from_built(d, &root).unwrap();
        for (path, h1_scale) in [("air_gravity_scale", air), ("water_gravity_scale", water)] {
            let got = f32::from_le_bytes(r.bytes(path, 4).unwrap()[..4].try_into().unwrap());
            assert_eq!(got.to_bits(), h1_scale.to_bits(), "{path}");
        }
    }
}

/// `object_new` (`0xb81e1` to `0xb8227`) gives an object a health fraction
/// of 1.0 only when its model's damage info holds a maximum body vitality
/// above zero, and Halo 2's AI behaviour `0x1bc2a0` (`0x1bc3c9`) takes the
/// riders out of a driverless, actorless vehicle whose fraction is under
/// 0.1. A rebuilt vehicle's model (b30's Pelicans, loaded with marines by
/// `vehicle_load_magic`) carries one damage info with such a vitality that
/// damage cannot kill, and it survives the tag's build.
#[test]
fn a_rebuilt_vehicle_model_reads_whole_to_halo_2() {
    use tags::defs::{self, Defs, Val};
    let hd = Defs::builtin().group(map::FourCC(*b"hlmt")).unwrap();
    let mut r = defs::default_record(hd);
    assert!(
        !matches!(r.at("new_damage_info"), Some(Val::Block(rows)) if !rows.is_empty()),
        "a default model holds no damage info, which Halo 2 reads as a body of 0.0"
    );
    crate::rebuild::model_undamaged(&mut r).unwrap();
    let block = defs::to_built(hd, &r, &mut |_| None).unwrap();
    let back = defs::from_built(hd, &block).unwrap();
    assert!(matches!(
        back.at("new_damage_info[0].maximum_vitality"),
        Some(Val::Float(v)) if *v == crate::rebuild::UNDAMAGED_VITALITY && *v > 0.1
    ));
    assert!(matches!(
        back.at("new_damage_info[0].flags"),
        Some(Val::Flags(f)) if f & crate::rebuild::CANNOT_DIE_FROM_DAMAGE != 0
    ));
    assert!(matches!(
        back.at("new_damage_info[0].maximum_shield_vitality"),
        Some(Val::Float(v)) if *v == 0.0
    ));
}

/// A Halo 1 vehicle moves by Halo 1's physics (its `h1mv` entry), so a
/// counterpart gives its seats and nothing of its drive: every drive field
/// stays the definition's default, it holds no friction or hover points
/// and no powered seats, its one physics element is the turret's, and a
/// wheeled or tracked vehicle holds two coasting gears (Halo 2's update
/// reads gear 0 or 1 when the type control is a named gap). The model,
/// bounds and seats stay Halo 1's.
#[test]
fn a_converted_vehicle_takes_no_drive_from_its_counterpart() {
    use crate::rebuild::{TURRET_PHYSICS_ROLE, VEHI_GEARS, VEHI_PHYSICS, VEHI_SEATS, VehicleSpec};
    use tags::defs::{self, Defs, Val};
    let def = Defs::builtin().group(map::FourCC(*b"vehi")).unwrap();
    for (kind, gears) in [(0u16, 2usize), (1, 2), (4, 0), (5, 0)] {
        // The counterpart: drive fields, gears, points and a powered seat
        // of its own, and one driver seat.
        let mut counterpart = defs::default_record(def);
        counterpart.set("vehicle_type", Val::Enum(kind.into())).unwrap();
        for (i, name) in ["maximum_forward_speed", "steering_scale", "engine_moment", "ground_depth"]
            .into_iter()
            .enumerate()
        {
            counterpart.set(name, Val::Float(1.5 + i as f32)).unwrap();
        }
        let gear = def.child(VEHI_GEARS).unwrap();
        let theirs = (0..3).map(|_| defs::default_record(gear)).collect();
        counterpart.set(VEHI_GEARS, Val::Block(theirs)).unwrap();
        for block in ["friction_points", "anti_gravity_points", "unit.powered_seats"] {
            let e = defs::default_record(def.child(block).unwrap());
            counterpart.set(block, Val::Block(vec![e])).unwrap();
        }
        let mut their_seat = defs::default_record(def.child(VEHI_SEATS).unwrap());
        their_seat.set("flags", Val::Flags(crate::rebuild::SEAT_DRIVER)).unwrap();
        their_seat.set("enter_seat_string", Val::text("driver prompt")).unwrap();
        counterpart.set(VEHI_SEATS, Val::Block(vec![their_seat])).unwrap();

        let obj = crate::h1::Object {
            texture_override: 0,
            object_type: 1,
            acceleration_scale: 0.0,
            flags: 0,
            bounding_radius: 0.9,
            bounding_offset: [0.0, 0.0, 0.45],
            model: None,
            animation: None,
            collision: None,
            physics: None,
            modifier_shader: None,
            creation_effect: None,
            attachments: Vec::new(),
            widgets: Vec::new(),
            change_colours: Vec::new(),
        };
        let seat = crate::h1::Seat {
            camera_angles: [0; 5],
            rates: [0; 2],
            flags: 0x1d,
            label: "driver".into(),
            marker: "driver".into(),
            camera_marker: "camera".into(),
            camera_tracks: Vec::new(),
        };
        let markers = vec!["driver".to_string(), "camera".to_string()];
        let seats = [crate::rebuild::seat_names(&seat, &markers)];
        let hlmt = map::TagId(0xe001_0002);
        let root = crate::rebuild::vehicle_with_counterpart(
            &VehicleSpec {
                source: &[],
                references: &[],
                object: &obj,
                bounds: None,
                hlmt: Some(hlmt),
                seats: &seats,
                predicted: &[],
                camera_field_of_view: 1.0,
                vehicle_type: kind,
                flags: 0,
                weapons: &[],
                attachments: &[],
                functions: &[],
                creation_effect: None,
            },
            None,
            Some(&counterpart),
        )
        .unwrap();
        let got = defs::from_built(def, &root).unwrap();
        let fresh = defs::default_record(def);

        // No drive: the definition's defaults.
        for name in ["maximum_forward_speed", "steering_scale", "engine_moment", "ground_depth", "control"] {
            assert_eq!(got.at(name), fresh.at(name), "type {kind}: {name}");
        }
        let empty = |block: &str| {
            matches!(got.at(block), Some(Val::Block(b)) if b.is_empty())
                || matches!(got.at(block), Some(Val::Unresolved { count: 0, .. }))
        };
        for block in ["friction_points", "anti_gravity_points", "unit.powered_seats"] {
            assert!(empty(block), "type {kind}: {block}");
        }
        match got.at(VEHI_GEARS) {
            Some(Val::Block(b)) => assert_eq!(b.len(), gears, "type {kind}: gears"),
            _ => assert_eq!(gears, 0, "type {kind}: gears"),
        }
        assert!(matches!(got.at(VEHI_PHYSICS), Some(Val::Block(b)) if b.len() == 1), "type {kind}: physics");
        for (q, w) in TURRET_PHYSICS_ROLE {
            let at = format!("{VEHI_PHYSICS}[0].{q}");
            assert_eq!(got.bytes(&at, 4), Some(w.to_le_bytes().to_vec()), "type {kind}: {q}");
        }
        for at in [0x3cu32, 0x6c] {
            let at = format!("{VEHI_PHYSICS}[0].@{at:#x}");
            assert_eq!(got.bytes(&at, 4), Some(vec![0; 4]), "type {kind}: no phantom box or spheres");
        }

        // The seats take the counterpart's prompt; the rest is Halo 1's.
        assert_eq!(got.at("vehicle_type"), Some(&Val::Enum(kind.into())));
        assert_eq!(got.at("seats[0].enter_seat_string"), Some(&Val::text("driver prompt")));
        assert_eq!(got.at("unit.obje.bounding_radius"), Some(&Val::Float(0.9)));
        assert_eq!(
            got.at("unit.obje.model"),
            Some(&Val::Ref { group: 0, target: tags::defs::Target::Id(hlmt) }),
        );
        assert_eq!(got.at(&format!("{VEHI_SEATS}[0].seat_marker_name")), Some(&Val::text("driver")));
        assert_eq!(got.at(&format!("{VEHI_SEATS}[0].camera_marker_name")), Some(&Val::text("camera")));
    }
}

/// Halo 1's biped flags (`bipd +0x2f4`) set the Halo 2 flags and physics
/// word they name: bits 0, 5, 7 the `flags` of those names, bits 3, 4, 6
/// the physics word's bits 0, 1, 3, with the player and flying bits as
/// before; a bit with no Halo 2 counterpart sets nothing.
#[test]
fn biped_flags_carry_halo1s_named_bits() {
    use tags::defs::{self, Defs, Val};
    let d = Defs::builtin().group(map::FourCC(*b"bipd")).unwrap();
    let convert = |h1_flags: u32| {
        let unit = biped_unit(vec![(0x2f4, h1_flags)]);
        let root = crate::rebuild::biped(&unit, None, &[], &crate::rebuild::BipedParts::default())
            .unwrap();
        let r = defs::from_built(d, &root).unwrap();
        let physics = match r.at("physics_flags") {
            Some(tags::defs::Val::Flags(v)) => *v,
            other => panic!("physics_flags: {other:?}"),
        };
        (r.at("flags").cloned(), physics)
    };
    let named = |bits: &[&str]| {
        let Some(defs::Kind::Flags { bits: names, .. }) = d.field("flags").map(|f| &f.kind) else {
            panic!("bipd flags");
        };
        Val::Flags(bits.iter().map(|b| 1u32 << names.iter().position(|n| n == b).unwrap()).sum())
    };
    assert_eq!(
        convert(1 << 0),
        (Some(named(&["turns_without_animating"])), 0)
    );
    assert_eq!(
        convert(1 << 5),
        (Some(named(&["passes_through_other_bipeds"])), 0)
    );
    assert_eq!(
        convert(1 << 7),
        (Some(named(&["immune_to_falling_damage"])), 0)
    );
    assert_eq!(convert(1 << 3), (Some(Val::Flags(0)), 0x1));
    assert_eq!(convert(1 << 4), (Some(Val::Flags(0)), 0x2));
    assert_eq!(convert(1 << 6), (Some(Val::Flags(0)), 0x8));
    // The player bit and the flying bit keep their physics words.
    assert_eq!(convert(1 << 1), (Some(Val::Flags(0)), 0x4));
    assert_eq!(convert(1 << 2), (Some(Val::Flags(0)), 0x13));
    // Halo 1's rotate-while-airborne (8) and limp body (9) are not mapped.
    assert_eq!(convert(1 << 8 | 1 << 9), (Some(Val::Flags(0)), 0));
    assert_eq!(
        convert(0xb1),
        (
            Some(named(&[
                "turns_without_animating",
                "passes_through_other_bipeds",
                "immune_to_falling_damage"
            ])),
            0x2
        )
    );
}

/// Every biped field Halo 1 has no mapped word for is given a Halo 1 word
/// (the death landing velocity), a declared value with its reason, or its
/// node in the converted model; none stays at the definition's zero.
#[test]
fn no_converted_biped_field_is_left_at_definition_zero() {
    use crate::rebuild::{BIPED_DECLARED, BIPED_NODES, BIPED_WORDS, BipedParts, Declared};
    use tags::defs::{self, Defs, Val};
    let d = Defs::builtin().group(map::FourCC(*b"bipd")).unwrap();
    // Every field the audit named is in one of the three tables.
    for path in [
        "death_hard_landing_velocity",
        "living_global_material_name",
        "dead_global_material_name",
        "living_global_material_index",
        "dead_global_material_index",
        "headshot_acceleration_scale",
        "physics_control_node_index",
        "pelvis_node_index",
        "head_node_index",
        "contact_points",
        "stun_duration",
        "unit.acceleration_range",
        "unit.look_speed_limit",
        "unit.look_acceleration_limit",
    ] {
        let held = BIPED_WORDS.iter().any(|w| w.0 == path)
            || BIPED_DECLARED.iter().any(|w| w.0 == path)
            || BIPED_NODES.iter().any(|w| w.0 == path);
        assert!(held, "{path} has no Halo 1 word, declared value or node");
    }
    assert!(BIPED_DECLARED.iter().all(|w| w.2.len() > 20), "each declared value says why");
    assert!(BIPED_DECLARED.iter().all(|w| d_has(d, w.0)));
    // The death landing velocity is Halo 1's (+0x3e8), as its neighbours are.
    let unit = biped_unit(BIPED_WORDS.iter().map(|w| (w.1, 0.25f32.to_bits())).collect());
    let build = |nodes: &[&str]| {
        let parts = BipedParts {
            nodes: nodes.iter().map(|n| n.to_string()).collect(),
            ..Default::default()
        };
        let root = crate::rebuild::biped(&unit, None, &[], &parts).unwrap();
        defs::from_built(d, &root).unwrap()
    };
    let r = build(&["bip01", "bip01 pelvis", "bip01 spine", "Bip01 Head"]);
    assert_eq!(r.at("death_hard_landing_velocity"), Some(&Val::Float(0.25)));
    for (path, declared, _) in BIPED_DECLARED {
        assert_eq!(r.at(path), Some(&declared.value()), "{path}");
    }
    assert_eq!(r.at("living_global_material_index"), Some(&Val::Int(-1)));
    assert_eq!(r.at("dead_global_material_index"), Some(&Val::Int(-1)));
    assert_eq!(BIPED_DECLARED.iter().find(|w| w.0 == "contact_points").unwrap().1, Declared::NoElements);
    assert_eq!(
        ["physics_control_node_index", "pelvis_node_index", "head_node_index"].map(|p| r.at(p).cloned()),
        [1, 1, 3].map(|v| Some(Val::Int(v)))
    );
    // A model without a pelvis or head (the monitor) has no such node: -1,
    // not node 0.
    let r = build(&["monitor body"]);
    assert_eq!(
        ["physics_control_node_index", "pelvis_node_index", "head_node_index"].map(|p| r.at(p).cloned()),
        [-1, -1, -1].map(|v| Some(Val::Int(v)))
    );
}

/// Whether the definition has a field at `path`, through embedded structs.
fn d_has(d: &tags::defs::StructDef, path: &str) -> bool {
    match path.split_once('.') {
        None => d.field(path).is_some(),
        Some((head, rest)) => match d.field(head).map(|f| &f.kind) {
            Some(tags::defs::Kind::Struct(s)) => d_has(s, rest),
            _ => false,
        },
    }
}

/// Each Halo 1 vehicle's path picks its counterpart.
#[test]
fn seat_counterparts_are_named_per_vehicle() {
    use crate::rebuild::seat_counterpart;
    let warthog: &[&str] = &["objects\\vehicles\\warthog\\warthog"];
    for path in [
        "vehicles\\warthog\\warthog",
        "vehicles\\rwarthog\\rwarthog",
        "vehicles\\rocket_warthog\\rocket_warthog",
    ] {
        assert_eq!(seat_counterpart(path), Some(warthog), "{path}");
    }
    for path in ["vehicles\\ghost\\ghost_mp", "vehicles\\ghost\\ghost"] {
        assert_eq!(
            seat_counterpart(path),
            Some(&["objects\\vehicles\\ghost\\ghost_mp", "objects\\vehicles\\ghost\\ghost"][..]),
            "{path}"
        );
    }
    assert_eq!(
        seat_counterpart("vehicles\\scorpion\\scorpion_mp"),
        Some(&["objects\\vehicles\\scorpion\\scorpion_mp", "objects\\vehicles\\scorpion\\scorpion"][..])
    );
    assert_eq!(
        seat_counterpart("vehicles\\banshee\\banshee"),
        Some(&["objects\\vehicles\\banshee\\banshee"][..])
    );
    assert_eq!(
        seat_counterpart("vehicles\\wraith\\wraith"),
        Some(&["objects\\vehicles\\wraith\\wraith"][..])
    );
    // Props a recorded or cutscene animation moves take none.
    for path in ["vehicles\\banshee\\banshee_oldplayback", "vehicles\\scorpion\\scorpion_cinematic"] {
        assert_eq!(seat_counterpart(path), None, "{path}");
    }
    assert_eq!(seat_counterpart("vehicles\\pelican\\pelican"), None);
}

/// The rocket warthog's path matches its own row before the warthog's.
#[test]
fn the_rocket_warthogs_seats_pair_by_its_own_row() {
    use crate::rebuild::SEAT_COUNTERPARTS;
    let row = |path: &str| {
        let path = path.to_ascii_lowercase().replace('_', " ");
        SEAT_COUNTERPARTS
            .iter()
            .position(|(words, _)| words.iter().all(|w| path.contains(w)))
            .unwrap()
    };
    assert_eq!(SEAT_COUNTERPARTS[row("vehicles\\rwarthog\\rwarthog")].0, ["rwarthog"]);
    assert_eq!(SEAT_COUNTERPARTS[row("vehicles\\rocket_warthog")].0, ["rocket warthog"]);
}

/// A protected map's vehicle has a made-up path, so its counterpart comes
/// from its type and flags against Halo 1's retail vehicles (Yoyorast
/// Island V2's nine: four warthogs `0xcd1`, a ghost, a banshee, a
/// scorpion, and two jeeps whose flags no retail vehicle has).
#[test]
fn a_protected_vehicle_takes_its_counterpart_by_type_and_flags() {
    use crate::rebuild::{CounterpartMatch, seat_counterpart, seat_counterpart_by_data};
    let path = "protected\\yoyorast island v2\\vehi\\1187";
    assert_eq!(seat_counterpart(path), None);
    let by = |t, f| seat_counterpart_by_data(t, f).unwrap();
    let warthog = seat_counterpart("vehicles\\warthog\\warthog").unwrap();
    assert_eq!(by(1, 0xcd1), (warthog, CounterpartMatch::Retail("vehicles\\warthog\\warthog")));
    assert_eq!(by(4, 0x29c5).0, seat_counterpart("ghost").unwrap());
    assert_eq!(by(4, 0x28c5).0, seat_counterpart("wraith").unwrap());
    assert_eq!(by(5, 0x1984).0, seat_counterpart("banshee").unwrap());
    assert_eq!(by(0, 0x8d1).0, seat_counterpart("scorpion").unwrap());
    // Halo 1's only jeep, tank and fighter fit by type.
    assert_eq!(by(1, 0x18d1), (warthog, CounterpartMatch::OnlyOfType("vehicles\\warthog\\warthog")));
    assert_eq!(by(1, 0x81).1.retail(), "vehicles\\warthog\\warthog");
    assert_eq!(by(5, 0x1804).0, seat_counterpart("banshee").unwrap());
    // Two scouts: other flags name both. No retail boat.
    let err = seat_counterpart_by_data(4, 0x1).unwrap_err();
    assert!(err.contains("ghost") && err.contains("wraith"), "{err}");
    let err = seat_counterpart_by_data(2, 0).unwrap_err();
    assert!(err.contains("no retail Halo 1 vehicle has type 2"), "{err}");
    // Each retail row's path takes its own counterpart.
    for &(_, _, p) in crate::rebuild::RETAIL_VEHICLES {
        assert!(seat_counterpart(p).is_some(), "{p}");
    }
}

/// Halo 1's vehicle drive code is gone: the feature file, its
/// registration and the tag formats only it read.
#[test]
fn no_halo1_drive_code_remains() {
    let game = include_str!("../../../extensions/game/src/lib.rs");
    let boot = include_str!("../../../extensions/game/src/registration.rs");
    let tags = include_str!("../../../formats/tags/src/object/mod.rs");
    assert!(!game.contains("h1_drive"));
    assert!(!boot.contains("h1_drive") && !boot.contains("DirectDrive"));
    assert!(!tags.contains("direct_drive") && !tags.contains("h1_flight"));
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../extensions/game/src/h1_drive.rs");
    assert!(!std::path::Path::new(file).exists());
}

/// Builds a vehicle with Halo 1 seats `(flags, [yaw, pitch rate])` on a
/// counterpart whose seats are `(flags, entry radius, prompt)`, or on none
/// (a turret).
#[cfg(test)]
fn seat_vehicle(
    h1_seats: &[(u32, [f32; 2])],
    counterpart: Option<&[(u32, f32, &str)]>,
) -> tags::defs::Record {
    use crate::rebuild::{VEHI_SEATS, VehicleSpec};
    use tags::defs::{self, Defs, Val};
    let def = Defs::builtin().group(map::FourCC(*b"vehi")).unwrap();
    let record = counterpart.map(|seats| {
        let mut d = defs::default_record(def);
        d.set("vehicle_type", Val::Enum(1)).unwrap();
        let seat_def = def.child(VEHI_SEATS).unwrap();
        let block = seats
            .iter()
            .map(|(flags, radius, prompt)| {
                let mut e = defs::default_record(seat_def);
                e.set("flags", Val::Flags(*flags)).unwrap();
                e.set("entry_radius", Val::Float(*radius)).unwrap();
                e.set("entry_marker_facing_angle", Val::Float(radius * 2.0)).unwrap();
                e.set("maximum_relative_velocity", Val::Float(radius * 3.0)).unwrap();
                e.set("enter_seat_string", Val::text(prompt)).unwrap();
                e.set("ai_seat_role", Val::Enum(*radius as u32)).unwrap();
                e
            })
            .collect();
        d.set(VEHI_SEATS, Val::Block(block)).unwrap();
        d
    });
    let obj = crate::h1::Object {
        texture_override: 0,
        object_type: 1,
        acceleration_scale: 0.0,
        flags: 0,
        bounding_radius: 0.9,
        bounding_offset: [0.0, 0.0, 0.45],
        model: None,
        animation: None,
        collision: None,
        physics: None,
        modifier_shader: None,
        creation_effect: None,
        attachments: Vec::new(),
        widgets: Vec::new(),
        change_colours: Vec::new(),
    };
    let seats: Vec<_> = h1_seats
        .iter()
        .map(|(flags, rates)| {
            let seat = crate::h1::Seat {
                camera_angles: [0; 5],
                rates: rates.map(f32::to_bits),
                flags: *flags,
                label: "seat".into(),
                marker: "seat".into(),
                camera_marker: String::new(),
                camera_tracks: Vec::new(),
            };
            crate::rebuild::seat_names(&seat, &[])
        })
        .collect();
    let root = crate::rebuild::vehicle_with_counterpart(
        &VehicleSpec {
            source: &[],
            references: &[],
            object: &obj,
            bounds: None,
            hlmt: None,
            seats: &seats,
            predicted: &[],
            camera_field_of_view: 1.0,
            vehicle_type: 1,
            flags: 0,
            weapons: &[],
            attachments: &[],
            functions: &[],
            creation_effect: None,
        },
        None,
        record.as_ref(),
    )
    .unwrap();
    defs::from_built(def, &root).unwrap()
}

/// A seat takes its entry prompt and AI role from the paired counterpart
/// seat, and its turn rates from Halo 1, as both ends of each pair.
#[test]
fn seats_have_prompts_and_turn_rates() {
    use crate::rebuild::{SEAT_DRIVER, SEAT_GUNNER};
    use tags::defs::Val;
    let got = seat_vehicle(
        &[(SEAT_DRIVER, [0.0, 0.0]), (SEAT_GUNNER, [1.5, 0.75])],
        Some(&[(SEAT_GUNNER, 4.0, "gunner prompt"), (SEAT_DRIVER, 2.0, "driver prompt")]),
    );
    assert_eq!(got.at("seats[0].enter_seat_string"), Some(&Val::text("driver prompt")));
    assert_eq!(got.at("seats[1].enter_seat_string"), Some(&Val::text("gunner prompt")));
    assert_eq!(got.at("seats[1].ai_seat_role"), Some(&Val::Enum(4)));
    assert_eq!(got.at("seats[0].yaw_rate_bounds"), Some(&Val::floats(&[0.0, 0.0])));
    assert_eq!(got.at("seats[1].yaw_rate_bounds"), Some(&Val::floats(&[1.5, 1.5])));
    assert_eq!(got.at("seats[1].pitch_rate_bounds"), Some(&Val::floats(&[0.75, 0.75])));
}

/// The rate Halo 2's bound controller read (`0x00185d77`..`0x00185e75`)
/// turns a seated player's look at, degrees a second, for one rate pair
/// `(a, b)` of a seat with speed range `lo..hi` and exponent `e` at vehicle
/// speed `speed`; `player` when neither end is above zero.
fn engine_seat_rate(pair: [f32; 2], lo: f32, hi: f32, e: f32, speed: f32, player: f32) -> f32 {
    let span = hi - lo;
    let mut t = if span > 0.0 { ((speed - lo) / span).clamp(0.0, 1.0) } else { 0.0 };
    if e != 0.0 {
        t = t.powf(e);
    }
    let [a, b] = pair;
    if a > 0.0 || b > 0.0 { a + (b - a) * t } else { player }
}

/// A rebuilt seat turns a seated player's look at Halo 1's seat rate at
/// any speed, and at the player's own rate where Halo 1's is zero (Halo 1,
/// `0x000f99bc`: a seat rate above zero replaces the player's). The rebuilt
/// seat holds no speed range (0 to 0, exponent 0). Through
/// `to_store::CONVERTER` 9 the pair was `(0, rate)`, which the engine reads as 0 at
/// every speed: the Blood Gulch warthog's (60, 30), scorpion's (50, 0) and
/// ghost's (80, 0) drivers could not turn their look, so the look-to-steer
/// vehicles drove straight.
#[test]
fn a_seated_player_turns_at_halo_1s_seat_rate() {
    use crate::rebuild::{SEAT_DRIVER, seat_rate_bounds};
    use tags::defs::Val;
    let player = 90.0;
    for (yaw, pitch) in [(60.0f32, 30.0f32), (50.0, 0.0), (80.0, 0.0)] {
        let got = seat_vehicle(&[(SEAT_DRIVER, [yaw, pitch])], None);
        let float = |v: &Val| match v {
            Val::Float(x) => *x,
            other => panic!("not a float: {other:?}"),
        };
        let pair = |name: &str| match got.at(&format!("seats[0].{name}")) {
            Some(Val::List(v)) if v.len() == 2 => [float(&v[0]), float(&v[1])],
            other => panic!("{name}: {other:?}"),
        };
        let f = |name: &str| float(got.at(&format!("seats[0].{name}")).expect(name));
        let (lo, hi, e) = (
            f("low_speed_reference"),
            f("high_speed_reference"),
            f("speed_response_exponent"),
        );
        assert_eq!((lo, hi, e), (0.0, 0.0, 0.0));
        assert_eq!(pair("yaw_rate_bounds"), seat_rate_bounds(yaw));
        for speed in [0.0, 2.0, 20.0] {
            let turn = |name: &str| engine_seat_rate(pair(name), lo, hi, e, speed, player);
            assert_eq!(turn("yaw_rate_bounds"), yaw, "yaw at speed {speed}");
            let want_pitch = if pitch > 0.0 { pitch } else { player };
            assert_eq!(turn("pitch_rate_bounds"), want_pitch, "pitch at speed {speed}");
        }
        // The old pair turns at nothing.
        assert_eq!(engine_seat_rate([0.0, yaw], lo, hi, e, 10.0, player), 0.0);
    }
}

/// Seats of one kind pair in order, the extra ones with the last; a
/// counterpart-driven seat keeps the no-region word and its paired seat's
/// relative speed, and a turret holds the turret role's. Every seat holds
/// Halo 1's reach and no look or facing test (`rebuild::H1_ENTRY_RADIUS`).
#[test]
fn each_seat_gets_its_own_entry_role() {
    use crate::rebuild::{
        H1_ENTRY_RADIUS, SEAT_DRIVER, SEAT_GUNNER, SeatKind, TURRET_SEAT_ROLE, seat_kind,
    };
    use std::f32::consts::PI;
    assert_eq!(seat_kind(SEAT_DRIVER | SEAT_GUNNER), SeatKind::Driver);
    assert_eq!(seat_kind(0), SeatKind::Passenger);
    let halo_1s = |got: &tags::defs::Record, i: usize| {
        let word = |name: &str| got.bytes(&format!("seats[{i}].{name}"), 4).unwrap();
        assert_eq!(word("entry_radius"), H1_ENTRY_RADIUS.to_le_bytes().to_vec(), "seat {i}");
        assert_eq!(word("entry_marker_facing_angle"), PI.to_le_bytes().to_vec(), "seat {i}");
        assert_eq!(word("entry_marker_cone_angle"), PI.to_le_bytes().to_vec(), "seat {i}");
    };
    let ours = [(SEAT_DRIVER, [0.0; 2]), (0, [0.0; 2]), (0, [0.0; 2]), (0, [0.0; 2])];
    let got = seat_vehicle(
        &ours,
        Some(&[(SEAT_DRIVER, 2.0, "d"), (0, 5.0, "p0"), (0, 6.0, "p1")]),
    );
    for (i, paired) in [2.0f32, 5.0, 6.0, 6.0].into_iter().enumerate() {
        let word = |name: &str| got.bytes(&format!("seats[{i}].{name}"), 4).unwrap();
        assert_eq!(word("maximum_relative_velocity"), (paired * 3.0).to_le_bytes().to_vec(), "seat {i}");
        assert_eq!(word("invisible_seat_region_index"), u32::MAX.to_le_bytes().to_vec());
        halo_1s(&got, i);
    }
    // A gunner with no counterpart gunner takes the counterpart's first seat.
    let got = seat_vehicle(&[(SEAT_GUNNER, [0.0; 2])], Some(&[(SEAT_DRIVER, 2.0, "d")]));
    assert_eq!(
        got.bytes("seats[0].maximum_relative_velocity", 4).unwrap(),
        6.0f32.to_le_bytes().to_vec()
    );
    halo_1s(&got, 0);
    // A turret has no counterpart and holds the turret role's speed and
    // region, with Halo 1's reach and no look test.
    let got = seat_vehicle(&[(SEAT_GUNNER, [0.0; 2])], None);
    for (path, word) in TURRET_SEAT_ROLE.iter().filter(|(p, _)| *p != "entry_marker_facing_angle") {
        assert_eq!(got.bytes(&format!("seats[0].{path}"), 4).unwrap(), word.to_le_bytes().to_vec(), "{path}");
    }
    halo_1s(&got, 0);
}

/// Halo 1's entry point for a seat whose marker has no `<marker> enter`:
/// the player's root at the first frame of its `<label>` mode's `enter`
/// (unit slot 7), turned by the seat marker's rotation and put on the
/// marker, one instance for every region where the marker's differ only by
/// region and permutation (`rebuild::entry_markers`).
/// The ghost's numbers: its `driver` on node 4 at (-0.259, 0, 0.014), the
/// cyborg's `G-driver enter` root at (-0.008, -0.317, -0.003). A marker
/// with its own `enter` marker, and a mode with no `enter`, get none.
#[test]
fn a_seat_with_no_enter_marker_gets_halo_1s_entry_point() {
    use h1_assets::models::h1::{AnimType, Animation, Graph, Marker, MarkerInstance, Model, UnitSlots};
    use tags::anim_write::Transform;
    let instance = |node: i8, permutation: i8, translation: [f32; 3], rotation: [f32; 4]| MarkerInstance {
        region: 0,
        permutation,
        node,
        translation,
        rotation,
    };
    let identity = [0.0, 0.0, 0.0, 1.0];
    // Half a turn about y, as the warthog's `driver` holds.
    let half_y = [0.0, 1.0, 0.0, 0.0];
    let model = Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0; 2],
        markers: vec![
            Marker {
                name: "driver".into(),
                instances: vec![
                    instance(4, 0, [-0.259, 0.0, 0.014], identity),
                    instance(4, 1, [-0.259, 0.0, 0.014], identity),
                ],
            },
            Marker { name: "gunner".into(), instances: vec![instance(1, 0, [0.5, 0.0, 0.25], half_y)] },
            Marker { name: "passenger".into(), instances: vec![instance(0, 0, [0.0, -0.2, 0.1], identity)] },
            Marker { name: "passenger enter".into(), instances: vec![instance(0, 0, [0.0, -0.6, -0.4], identity)] },
            // Instances on two nodes stay two.
            Marker {
                name: "rider".into(),
                instances: vec![instance(2, 0, [0.0; 3], identity), instance(3, 1, [0.0; 3], identity)],
            },
        ],
        nodes: Vec::new(),
        regions: Vec::new(),
        geometries: Vec::new(),
        shaders: Vec::new(),
    };
    let anim = |root: [f32; 3]| Animation {
        name: String::new(),
        kind: AnimType::Base,
        frame_count: 2,
        frame_info_type: 0,
        frame_info: Vec::new(),
        node_list_checksum: 0,
        node_count: 1,
        loop_frame: 0,
        key_frames: [-1; 2],
        foot_frames: [0; 2],
        next_permutation: -1,
        first_permutation: -1,
        cumulative_weight: 0.0,
        flags: 0,
        animated: [1, 1, 0],
        // Only the first frame counts.
        frames: vec![
            vec![Transform { translation: root, ..Transform::default() }],
            vec![Transform { translation: [9.0; 3], ..Transform::default() }],
        ],
        zero_rotations: 0,
        compressed: None,
    };
    let mode = |label: &str, enter: i16| UnitSlots {
        label: label.into(),
        slots: (0..8).map(|i| if i == 7 { enter } else { -1 }).collect(),
        ..UnitSlots::default()
    };
    let graph = Graph {
        nodes: Vec::new(),
        animations: vec![anim([-0.008, -0.317, -0.003]), anim([0.1, 0.4, 0.2]), anim([0.0, -0.4, 0.0])],
        unit_count: 4,
        weapon_count: 0,
        vehicle_count: 0,
        units: vec![
            mode("G-driver", 0),
            mode("W-gunner", 1),
            mode("W-passenger", 2),
            mode("no-enter", -1),
        ],
        damage_slots: Vec::new(),
        first_person_slots: Vec::new(),
        vehicle: None,
        objects: Vec::new(),
    };
    let seat = |label: &str, marker: &str| crate::h1::Seat {
        flags: 0,
        camera_angles: [0; 5],
        rates: [0; 2],
        label: label.into(),
        marker: marker.into(),
        camera_marker: String::new(),
        camera_tracks: Vec::new(),
    };
    let seats = [
        seat("no-enter", "driver"),
        seat("G-driver", "DRIVER"),
        seat("W-gunner", "gunner"),
        seat("W-passenger", "passenger"),
        seat("G-driver", "missing"),
        seat("W-passenger", "rider"),
    ];
    let got = crate::rebuild::entry_markers(&model, &seats, &graph);
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
    assert_eq!(
        got.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["driver enter", "gunner enter", "rider enter"]
    );
    let rider: Vec<_> = got[2].instances.iter().map(|i| (i.node, i.region, i.permutation)).collect();
    assert_eq!(rider, [(2, 0, 0), (3, 0, 1)]);
    // The ghost's driver: 0.32 to its right, on node 4; its two
    // permutations' instances are one for every region and permutation.
    assert_eq!(got[0].instances.len(), 1);
    let i = got[0].instances[0];
    assert_eq!((i.node, i.region, i.permutation, i.rotation), (4, -1, -1, identity));
    assert!(near(i.translation, [-0.267, -0.317, 0.011]), "{:?}", i.translation);
    // A turned marker turns the root with it: half a turn about y sends
    // (0.1, 0.4, 0.2) to (-0.1, 0.4, -0.2).
    assert!(near(got[1].instances[0].translation, [0.4, 0.4, 0.05]), "{:?}", got[1].instances[0]);
    // seat_names then names the new marker as the seat's entry marker.
    let mut names: Vec<String> = model.markers.iter().map(|m| m.name.clone()).collect();
    names.extend(got.iter().map(|m| m.name.clone()));
    assert_eq!(crate::rebuild::seat_names(&seats[1], &names).enter_marker, "driver enter");
}

/// A unit Halo 1's movement step cannot run fails its own conversion: its
/// movement error leaves the tree's list (so the store records the unit's
/// error, not an entry key), and only that unit's.
#[test]
fn a_unit_the_movement_step_cannot_run_is_its_own_error() {
    use crate::convert::refused_movement;
    let mut errors = vec![
        ("vehicles\\ghost\\ghost".to_string(), "other".to_string()),
        ("vehicles\\odd\\odd".to_string(), "unknown type word 9".to_string()),
    ];
    assert_eq!(refused_movement(&mut errors, "vehicles\\warthog\\warthog"), None);
    assert_eq!(errors.len(), 2);
    assert_eq!(refused_movement(&mut errors, "vehicles\\odd\\odd").as_deref(), Some("unknown type word 9"));
    assert_eq!(errors, vec![("vehicles\\ghost\\ghost".to_string(), "other".to_string())]);
    assert_eq!(refused_movement(&mut errors, "vehicles\\odd\\odd"), None);
}

/// The pose's words come from Halo 1's `vehi`: the speeds a tick's times
/// 30, the wheel circumference as it is; a source too short for them
/// leaves the defaults.
#[test]
fn a_vehicles_pose_words_are_halo_1s() {
    use crate::rebuild::{VEHI_POSE_WORDS, pose_words};
    use tags::defs::{self, Defs};
    let def = Defs::builtin().group(map::FourCC(*b"vehi")).unwrap();
    let mut source = vec![0u8; 0x314];
    for (at, value) in [(0x2f8, 0.5f32), (0x2fc, 0.25), (0x310, 2.0)] {
        source[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut r = defs::default_record(def);
    pose_words(&mut r, &source).unwrap();
    let want = [15.0f32, 7.5, 2.0];
    for (&(field, _, _), want) in VEHI_POSE_WORDS.iter().zip(want) {
        assert_eq!(r.bytes(field, 4), Some(want.to_le_bytes().to_vec()), "{field}");
    }
    let mut short = defs::default_record(def);
    pose_words(&mut short, &source[..0x2f8]).unwrap();
    let fresh = defs::default_record(def);
    for &(field, _, _) in VEHI_POSE_WORDS {
        assert_eq!(short.bytes(field, 4), fresh.bytes(field, 4), "{field}");
    }
}

/// Halo 1's warthog seats as the PC map holds them (V: `vehicles\warthog\mp_warthog`,
/// `+0x2e4`): driver `0x14` (driver, third person camera; two tracks, no
/// camera marker), passenger `0x60` (allows weapons, bit 6; `camera
/// rider`), gunner `0x198` (gunner, third person camera, first person
/// camera slaved to the gun, vehicle communication animations; `camera
/// gunner`).
fn warthog_seats() -> Vec<crate::h1::Seat> {
    let seat = |flags, label: &str, marker: &str, camera: &str, tracks: usize| crate::h1::Seat {
        flags,
        camera_angles: [0; 5],
        rates: [0; 2],
        label: label.into(),
        marker: marker.into(),
        camera_marker: camera.into(),
        camera_tracks: (0..tracks).map(|i| h1_map::TagId(0xe000_0000 + i as u32)).collect(),
    };
    vec![
        seat(0x14, "W-driver", "driver", "", 2),
        seat(0x60, "W-passenger", "passenger", "camera rider", 1),
        seat(0x198, "W-gunner", "gunner", "camera gunner", 1),
    ]
}

/// Only Halo 1's gunner seat fires the warthog's gun: the converted
/// seats keep Halo 1's bits whatever role word a counterpart held, and
/// neither the driver nor the passenger comes out a gunner (bit 3 or the
/// player gunner bit 18). The driver keeps the third-person camera bit,
/// which is what makes Halo 2 install its chase camera.
#[test]
fn the_warthog_s_seats_keep_halo_1_s_gunner_and_camera_bits() {
    use crate::rebuild::{SEAT_DRIVER, SEAT_GUNNER, SEAT_PLAYER_GUNNER, SEAT_THIRD_PERSON, seat_flags};
    // The retail Halo 2 warthog driver's role word carried bit 18.
    for role in [0, 0x48014] {
        let f: Vec<u32> = warthog_seats().iter().map(|s| seat_flags(s.flags, role)).collect();
        let (d, p, g) = (f[0], f[1], f[2]);
        assert_eq!(d & (SEAT_GUNNER | SEAT_PLAYER_GUNNER), 0, "driver {d:#x}");
        assert_eq!(p & (SEAT_GUNNER | SEAT_PLAYER_GUNNER | SEAT_DRIVER), 0, "passenger {p:#x}");
        assert_ne!(d & SEAT_DRIVER, 0);
        assert_ne!(d & SEAT_THIRD_PERSON, 0, "the driver's chase camera");
        assert_eq!(p & SEAT_THIRD_PERSON, 0, "the passenger rides in first person");
        assert_ne!(g & SEAT_GUNNER, 0);
        assert_eq!(g & SEAT_DRIVER, 0);
        assert_ne!(g & SEAT_THIRD_PERSON, 0);
    }
}

/// The warthog with every marker on its model and a track per seat leaves
/// nothing to log; the same seats on a model without the markers, or with
/// no track on the driver, each log a line, and a gun no seat fires logs
/// once.
#[test]
fn seat_gaps_name_what_the_seats_leave_to_defaults() {
    use crate::rebuild::{seat_gaps, seat_names};
    let seats = warthog_seats();
    let all: Vec<String> = ["driver", "passenger", "gunner", "camera rider", "camera gunner"]
        .map(String::from)
        .to_vec();
    let names: Vec<_> = seats.iter().map(|s| seat_names(s, &all)).collect();
    assert!(seat_gaps("warthog", &seats, &names, 1).is_empty());

    // A model with no gunner markers.
    let bare: Vec<String> = ["driver", "passenger"].map(String::from).to_vec();
    let names: Vec<_> = seats.iter().map(|s| seat_names(s, &bare)).collect();
    let gaps = seat_gaps("warthog", &seats, &names, 1);
    assert_eq!(gaps.len(), 3, "{gaps:?}");
    assert!(gaps.iter().any(|g| g.contains("seat 1") && g.contains("camera rider")));
    assert!(gaps.iter().any(|g| g.contains("seat 2") && g.contains("camera gunner")));
    assert!(gaps.iter().any(|g| g.contains("seat 2") && g.contains("\"gunner\"")));

    // A third-person driver with no track of its own.
    let mut trackless = warthog_seats();
    trackless[0].camera_tracks.clear();
    let names: Vec<_> = trackless.iter().map(|s| seat_names(s, &all)).collect();
    let gaps = seat_gaps("warthog", &trackless, &names, 1);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert!(gaps[0].contains("seat 0") && gaps[0].contains("third-person"), "{gaps:?}");

    // Weapons and no gunner seat: said once, whatever the seat count.
    let mut passive = warthog_seats();
    passive[2].flags &= !crate::rebuild::SEAT_GUNNER;
    let names: Vec<_> = passive.iter().map(|s| seat_names(s, &all)).collect();
    let gaps = seat_gaps("warthog", &passive, &names, 1);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert!(gaps[0].contains("nobody fires"));
    assert!(seat_gaps("warthog", &passive, &names, 0).is_empty());
}

#[test]
fn scenery_variants_select_one_corresponding_render_and_collision_shape() {
    use crate::rebuild::{self, Permutation, Region};
    use h1_assets::models::h1 as source;
    use map::build::FixupKind;
    let names = ["base00", "base01", "~off", "hidden"].map(String::from);
    let render = source::Region {
        name: "body".into(),
        permutations: names.iter().map(|name| source::Permutation {
            name: name.clone(), flags: u32::from(name == "hidden"), lods: [0; 5],
        }).collect(),
    };
    let variants = crate::coll::scenery_variants(&[render], &names);
    assert_eq!(variants, [0, 1]);
    let model = rebuild::Model {
        render: TagId::NULL,
        collision: None,
        animation: None,
        physics: None,
        nodes: (0, Block::zeroed(0)),
        regions: vec![Region {
            name: "body".into(), collision: 0, physics: 0,
            permutations: names.into_iter().enumerate().map(|(i, name)| Permutation {
                name, collision: i as i8, physics: 0, not_random: i >= 2,
            }).collect(),
        }],
        materials: vec![],
    };
    let root = rebuild::model_with_variants(&model, &variants).unwrap();
    fn block(b: &Block, offset: u32) -> &Block {
        b.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset == offset => Some(child),
            _ => None,
        }).unwrap()
    }
    let variants = block(&root, 0x50);
    assert_eq!(variants.bytes.len(), 2 * 0x38);
    for i in 0..2 {
        let at = i * 0x38;
        assert!(variants.fixups.iter().any(|f| f.offset == at as u32
            && matches!(&f.kind, FixupKind::StringId(s) if s == &crate::coll::scenery_variant_name(i))));
        let region = block(variants, at as u32 + 0x14);
        let permutation = block(region, 8);
        assert_eq!(permutation.bytes[4], i as u8);
        assert_eq!(tags::bytes::f32_at(&permutation.bytes, 8), 1.);
    }
}

/// A held trigger slower than a press cycle takes its period as the fire
/// recovery, so presses fire no faster than Halo 1's rate; a fast one and
/// one with no rate take none.
#[test]
fn a_slow_held_trigger_recovers_for_its_period() {
    let trigger = |from: f32, to: f32| {
        let mut t = vec![0u8; 0x114];
        t[4..8].copy_from_slice(&from.to_le_bytes());
        t[8..12].copy_from_slice(&to.to_le_bytes());
        t
    };
    assert_eq!(crate::arsenal::held_recovery(&trigger(3.5, 3.5)), Some(1.0 / 3.5));
    assert_eq!(crate::arsenal::held_recovery(&trigger(6.0, 10.0)), Some(0.1));
    assert_eq!(crate::arsenal::held_recovery(&trigger(15.0, 15.0)), None);
    assert_eq!(crate::arsenal::held_recovery(&trigger(0.0, 0.0)), None);
}
