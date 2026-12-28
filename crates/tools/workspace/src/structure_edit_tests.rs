//! A structure's references through `edits` lines, on an invented level of
//! one structure with two materials, over the file of a built map.
use std::io::Cursor;

use map::Map;
use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
use tags::decorators::read_bsp;
use tags::defs::{default_record, to_built};
use tags::geometry::TagView;

use super::*;
use crate::structures::{DESCRIPTOR, DESCRIPTORS, STRUCTURE};
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build_map};

const SCENARIO: &str = "invented\\scenarios\\tiny";
const WALL: &str = "invented\\shaders\\wall";
const FLOOR: &str = "invented\\shaders\\floor";
const OWN: &str = "invented\\shaders\\wall__tiny";
/// `sbsp`: its materials, and an entry's shader.
const MATERIALS: (usize, usize, usize) = (0xa4, 0x20, 0x8);

/// A level whose first two materials are the wall and whose third is the
/// floor.
fn level() -> (Vec<u8>, TagId) {
    let mut set: TagSet = base();
    for g in [b"scnr", b"sbsp", b"shad"] {
        set.add_group(cc(g), None, None);
    }
    let shader = || {
        let def = def_of(cc(b"shad")).unwrap();
        TagPayload::Built(to_built(def, &default_record(def), &mut |_| None).unwrap())
    };
    let mut add = |group, name, payload| set.add_tag(cc(group), name, payload).unwrap();
    let scenario = add(b"scnr", SCENARIO, TagPayload::Empty);
    let [wall, floor] = [WALL, FLOOR].map(|name| add(b"shad", name, shader()));
    let (field, stride, shader) = MATERIALS;
    let mut materials = Block::zeroed(3 * stride);
    for (i, id) in [wall, wall, floor].into_iter().enumerate() {
        materials.tag_ref((i * stride) as u32, TagId::NULL).tag_ref((i * stride + shader) as u32, id);
    }
    let mut root = Block::zeroed(0x23c);
    root.block(field as u32, 3, materials);
    let bsp = add(b"sbsp", SCENARIO, TagPayload::Built(root));
    let section = set.add_bsp(bsp, None);
    let mut descriptor = Block::zeroed(DESCRIPTOR);
    for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        descriptor.fixup(at, FixupKind::Bsp { section, field });
    }
    descriptor.tag_ref(STRUCTURE as u32, bsp).tag_ref(0x18, TagId::NULL);
    let mut root = Block::zeroed(0x3e0);
    root.block(DESCRIPTORS, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    set.scenario = scenario;
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    (set.build().unwrap().0, bsp)
}

/// A copy of the wall's shader, and `lines` for the structure.
fn package(lines: &str) -> Loaded {
    let edits = format!("- tag: 'sbsp:{SCENARIO}'\n{lines}");
    pkg(
        "tiny-own",
        &[],
        &[("tag", "wall.shad.yaml", Some(OWN), "[\"tiny\"]"), ("edits", "tiny.yaml", None, "[\"tiny\"]")],
        &[("wall.shad.yaml", format!("like: 'shad:{WALL}'\n").as_bytes()), ("tiny.yaml", edits.as_bytes())],
    )
}

/// The shader each material of the built map names.
fn shaders(file: &[u8], bsp: TagId) -> Vec<String> {
    let mut map = Map::from_reader(Cursor::new(file.to_vec())).unwrap();
    let root = map.tag(bsp).unwrap().location.unwrap().address;
    let bytes = read_bsp(&mut map, bsp).unwrap();
    let view = TagView::new(&bytes, root);
    let (field, stride, shader) = MATERIALS;
    let rows = view.block(view.at(0, 0x23c).unwrap(), field, stride).unwrap();
    rows.iter()
        .map(|row| {
            assert_eq!(row[shader..shader + 4], cc(b"shad").as_u32().to_le_bytes());
            let id = u32::from_le_bytes(row[shader + 4..shader + 8].try_into().unwrap());
            map.tag(TagId(id)).unwrap().name.clone().unwrap()
        })
        .collect()
}

#[test]
fn one_wall_takes_a_shader_of_its_own_and_the_others_keep_theirs() {
    let (file, bsp) = level();
    assert_eq!(shaders(&file, bsp), [WALL, WALL, FLOOR]);
    let own = package(&format!(
        "  set:\n    - {{path: 'materials[1].shader', from: 'shad:{WALL}', value: 'shad:{OWN}'}}\n"
    ));
    let built = build_map(&file, &[own], &target()).unwrap().0;
    assert_eq!(shaders(&built, bsp), [WALL, OWN, FLOOR]);
    // The built map takes a line as the disc's does.
    let back = pkg(
        "tiny-back",
        &[],
        &[("edits", "tiny.yaml", None, "[\"tiny\"]")],
        &[(
            "tiny.yaml",
            format!(
                "- tag: 'sbsp:{SCENARIO}'\n  set:\n    - {{path: 'materials[1].shader', from: 'shad:{OWN}', value: 'shad:{WALL}'}}\n"
            )
            .as_bytes(),
        )],
    );
    let back = build_map(&built, &[back], &target()).unwrap().0;
    assert_eq!(shaders(&back, bsp), [WALL, WALL, FLOOR]);
}

#[test]
fn what_a_structure_cannot_take_is_refused_by_name() {
    let (file, _) = level();
    let refused = |lines: &str, why: &str| {
        let e = build_map(&file, &[package(lines)], &target()).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    };
    let set = |path: &str, value: &str| format!("  set:\n    - {{path: '{path}', value: {value}}}\n");
    let own = format!("'shad:{OWN}'");
    refused(&set("materials[7].shader", &own), "materials has 3 entries");
    refused(&set("structure_checksum", "4"), ONLY);
    refused(&set("materials[0].shader", &format!("'jpt!:{WALL}'")), "it does not take a jpt! tag");
    refused(&set("materials[0].shader", "'shad:not\\there'"), "the map has no tag");
    refused("  block:\n    - {path: materials, op: add}\n", ONLY);
    // The wall is not the floor: a line for other content is left out.
    refused(
        &format!("  set:\n    - {{path: 'materials[0].shader', from: 'shad:{FLOOR}', value: {own}}}\n"),
        "`from` is not what it names",
    );
}
