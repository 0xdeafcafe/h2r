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
