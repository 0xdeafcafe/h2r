use super::*;

fn part(shader: u32, offset: f32) -> WorldPart {
    WorldPart {
        shader: TagId(shader),
        positions: vec![[offset, 0.0, 0.0], [offset + 1.0, 0.0, 0.0], [offset, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        tris: vec![[0, 1, 2]],
        ..WorldPart::default()
    }
}

fn material(id: TagId) -> Material {
    Material {
        name: format!("shader_{}", id.0),
        colour: [1.0; 4],
        picture: None,
        two_sided: false,
    }
}

#[test]
fn parts_join_and_materials_dedup() {
    let groups = vec![
        ("cluster_0".to_string(), vec![part(7, 0.0), part(9, 5.0), part(7, 9.0)]),
        ("instance_0".to_string(), vec![part(9, 0.0)]),
    ];
    let mut asked = Vec::new();
    let (materials, meshes) = assemble(&groups, &mut |id| {
        asked.push(id);
        material(id)
    });
    assert_eq!(asked, [TagId(7), TagId(9)]);
    assert_eq!(materials.len(), 2);
    assert_eq!(meshes.len(), 2);
    assert_eq!(meshes[0].name, "cluster_0");
    assert_eq!(meshes[0].positions.len(), 9);
    assert_eq!(meshes[0].triangles[1].vertices, [3, 4, 5]);
    let used: Vec<_> = meshes[0].triangles.iter().map(|t| t.material).collect();
    assert_eq!(used, [Some(0), Some(1), Some(0)]);
    assert_eq!(meshes[1].triangles[0].material, Some(1));
}

#[test]
fn null_shader_has_no_material() {
    let groups = vec![("cluster_0".to_string(), vec![part(0, 0.0)])];
    let mut p = groups;
    p[0].1[0].shader = TagId::NULL;
    let (materials, meshes) = assemble(&p, &mut material);
    assert!(materials.is_empty());
    assert_eq!(meshes[0].triangles[0].material, None);
}

#[test]
fn missing_attributes_and_empty_groups() {
    let mut bare = part(3, 0.0);
    bare.normals.clear();
    let groups = vec![
        ("cluster_0".to_string(), vec![part(3, 0.0), bare]),
        ("cluster_1".to_string(), vec![WorldPart::default()]),
    ];
    let (materials, meshes) = assemble(&groups, &mut material);
    assert_eq!(materials.len(), 1);
    assert_eq!(meshes.len(), 1);
    assert!(meshes[0].normals.is_empty());
    assert_eq!(meshes[0].uvs.len(), 6);
    let scene = Scene {
        up: Up::Z,
        metres: Some(METRES_PER_UNIT),
        materials,
        meshes,
        notes: Vec::new(),
    };
    scene.check().unwrap();
}

#[test]
fn export_options_default_to_everything() {
    assert_eq!(ExportOptions::default(), ExportOptions { collision: true, portals: true });
}

#[test]
fn collision_flags_name_and_read_back() {
    let shader = "levels\\shared\\shaders\\metal";
    for flags in 0..=0x3fu8 {
        let (name, left) = collision_name(Some(shader), flags);
        let n = crate::names::parse(&name);
        assert_eq!(n.full(), shader, "{name}");
        assert_eq!(n.special, None, "{name}");
        assert!(n.collides(), "{name}");
        // The import's flags are the low three.
        assert_eq!(crate::build::surface_flags(&n, n.two_sided()), flags & 0x07, "{name}");
        assert_eq!(n.symbols.contains(&'>'), flags & 0x20 != 0, "{name}");
        let breakable = flags & 0x09 == 0x09;
        assert_eq!(n.breakable(), breakable, "{name}");
        let carried = 0x27 | if breakable { 0x08 } else { 0 };
        assert_eq!(left, flags & !carried, "{name}");
    }
    assert_eq!(collision_name(Some(shader), 0x08), (shader.to_string(), 0x08));
}

#[test]
fn a_surface_with_no_material_is_a_seam_sealer() {
    use crate::names::Special;
    let (name, left) = collision_name(None, 0x01);
    assert_eq!((name.as_str(), left), ("+seamsealer%", 0));
    let n = crate::names::parse(&name);
    assert_eq!(n.special, Some(Special::SeamSealer));
    assert!(n.collides() && !n.drawn() && n.two_sided());
    assert_eq!(collision_name(None, 0x06), ("+seamsealer".to_string(), 0x06));
}

#[test]
fn portal_flags_name_and_read_back() {
    use crate::build::{InPortal, portal_flags};
    use crate::names::Special;
    // A square on x = 1, wound to face +x, and its plane facing +x.
    let square = vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]];
    assert!(fan_normal(&square)[0] > 0.0);
    let plane = [1.0, 0.0, 0.0, 1.0];
    for flags in 0..0x40u32 {
        let p = portal_name(flags);
        let n = crate::names::parse(&p.name);
        assert_eq!(n.special, Some(Special::Portal), "{}", p.name);
        assert_eq!(p.unnamed, 0);
        let (behind, front) = (flags & 0x02 != 0, flags & 0x10 != 0);
        assert_eq!(p.both_one_way, behind && front);
        assert_eq!(p.facing, (behind != front).then_some(behind));
        let mut points = square.clone();
        if p.facing == Some(false) {
            points.reverse();
        }
        let got = portal_flags(&InPortal { res: 0, points }, &n, plane);
        let mut want = flags & 0x29;
        if behind && front {
            want |= 0x08;
        } else if behind {
            want |= 0x02;
        } else if front {
            want |= 0x10;
        }
        assert_eq!(got, want, "{} from {flags:#x}", p.name);
        assert_eq!(n.door(), flags & 0x04 != 0, "{}", p.name);
    }
    assert_eq!(portal_name(0x40).unnamed, 0x40);
}

#[test]
fn a_ring_becomes_a_fan() {
    let mut mesh = empty_mesh(COLLISION_MESH);
    let ring = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [-0.5, 0.5, 0.0]];
    fan(&mut mesh, &ring, 2);
    fan(&mut mesh, &ring[..3], 0);
    let tris: Vec<[u32; 3]> = mesh.triangles.iter().map(|t| t.vertices).collect();
    assert_eq!(tris, [[0, 1, 2], [0, 2, 3], [0, 3, 4], [5, 6, 7]]);
    assert_eq!(mesh.triangles[0].material, Some(2));
    assert_eq!(mesh.positions.len(), 8);
}

#[test]
fn equal_names_share_a_material() {
    let mut materials = vec![material(TagId(1))];
    let mut names = ByName::new(&materials);
    assert_eq!(names.get(&mut materials, "shader_1".into()), 0);
    assert_eq!(names.get(&mut materials, "shader_1%".into()), 1);
    assert_eq!(names.get(&mut materials, "shader_1%".into()), 1);
    assert_eq!(materials.len(), 2);
    assert!(materials[1].picture.is_none());
}
