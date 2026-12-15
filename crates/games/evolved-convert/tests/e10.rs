//! Read-only checks on the owner's E10 install, skipped without both paths.
#[test]
fn e10_mesh_resources_instances_and_inline_collision() {
    let (Some(paks), Some(defs)) = (
        std::env::var_os("EVOLVED_PAKS"),
        std::env::var_os("EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let defs = evolved_tags::Definitions::load_dir(std::path::Path::new(&defs)).unwrap();
    let mut container =
        evolved_map::Container::open(&std::path::Path::new(&paks).join("pakchunk510-Windows.utoc"))
            .unwrap();
    let names: Vec<_> = container
        .packages()
        .iter()
        .filter(|p| {
            p.name.contains("/E10/_Generated_/BSP_")
                && p.name.ends_with("-scenario_structure_bsp.uasset")
        })
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(names.len(), 11);
    for name in names {
        let tag = evolved_tags::read_tag(&mut container, &name, &defs).unwrap();
        let render = tag.root.structure("render geometry").unwrap();
        assert!(!render.block("meshes").unwrap().is_empty(), "{name}");
        assert!(
            render.block("per mesh temporary").unwrap().is_empty(),
            "{name}"
        );
        let instance_count = tag
            .root
            .block("instanced geometry instances")
            .unwrap()
            .len();
        assert_eq!(
            evolved_convert::source::instances(&tag.root).unwrap().len(),
            instance_count,
            "{name}"
        );
        assert!(
            !evolved_convert::source::collision_from_raw_items(&tag.root)
                .unwrap()
                .is_empty(),
            "{name}"
        );
        assert!(
            evolved_convert::source::from_tag(&name, &tag.root)
                .unwrap_err()
                .contains("render vertex and index data are absent"),
            "{name}"
        );
    }
}
