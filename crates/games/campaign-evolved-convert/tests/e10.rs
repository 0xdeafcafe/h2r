//! Read-only checks on the owner's E10 install, skipped without both paths.
struct LocalRaw<'a>(&'a [u8]);
impl tags::geometry::RawSource for LocalRaw<'_> {
    fn read_raw(&mut self, p: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if p.file != map::ResourceFile::Local {
            return Err(tags::Error::MissingResource(p.file));
        }
        let start = p.offset as usize;
        Ok(self.0[start..start + size as usize].to_vec())
    }
}
#[test]
fn e10_mesh_resources_instances_and_inline_collision() {
    let (Some(paks), Some(defs)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let defs = campaign_evolved_tags::Definitions::load_dir(std::path::Path::new(&defs)).unwrap();
    let mut container =
        campaign_evolved_map::Container::open(&std::path::Path::new(&paks).join("pakchunk510-Windows.utoc"))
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
        let tag = campaign_evolved_tags::read_tag(&mut container, &name, &defs).unwrap();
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
            campaign_evolved_convert::source::instances(&tag.root).unwrap().len(),
            instance_count,
            "{name}"
        );
        assert!(
            !campaign_evolved_convert::source::collision_from_raw_items(&tag.root)
                .unwrap()
                .is_empty(),
            "{name}"
        );
        assert!(
            campaign_evolved_convert::source::from_tag(&name, &tag.root)
                .unwrap_err()
                .contains("render vertex and index data are absent"),
            "{name}"
        );
        let gray = campaign_evolved_convert::source::gray_box(&name, &tag.root)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(gray.instances.len(), instance_count, "{name}");
        drop(tag);
        let section = campaign_evolved_convert::wide_render(&gray).unwrap_or_else(|e| panic!("{name}: {e}"));
        let count = section.indices.len() as u32;
        let limits = level_geo::GeoLimits {
            section_vertices: section.vertex_count.max(1),
            section_indices: count.max(1),
            section_parts: 256,
            ..level_geo::GeoLimits::RETAIL
        };
        let block = level_geo::wgeo::encode_render(&[section]);
        assert_eq!(
            level_geo::wgeo::decode_render(&block, &limits)
                .unwrap()
                .len(),
            1,
            "{name}"
        );
        drop(block);
        {
            use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
            let mut set = TagSet::new(map::CacheType::Multiplayer, "e10", "invented\\e10");
            for group in [b"matg", b"scnr", b"sbsp", b"ltmp"] {
                set.add_group(map::FourCC(*group), None, None);
            }
            set.strings = vec![Some(String::new())];
            let matg = set
                .add_tag(
                    map::FourCC(*b"matg"),
                    "globals\\globals",
                    TagPayload::Built(Block::zeroed(0x40)),
                )
                .unwrap();
            let scnr = set
                .add_tag(map::FourCC(*b"scnr"), "invented\\e10", TagPayload::Empty)
                .unwrap();
            let sbsp = set
                .add_tag(map::FourCC(*b"sbsp"), "invented\\e10", TagPayload::Empty)
                .unwrap();
            let ltmp = set
                .add_tag(map::FourCC(*b"ltmp"), "invented\\e10", TagPayload::Empty)
                .unwrap();
            let material_count = gray
                .materials
                .iter()
                .map(|m| usize::from(m.material_index) + 1)
                .max()
                .unwrap();
            let shaders = vec![map::TagId::NULL; material_count];
            let globals = vec![0; material_count];
            let written =
                campaign_evolved_convert::write_structure(&gray, &mut set, sbsp, ltmp, &shaders, &globals)
                    .unwrap_or_else(|e| panic!("{name} structure writer: {e}"));
            let mut descriptor = Block::zeroed(0x44);
            for (at, field) in [
                (0, BspField::FileOffset),
                (4, BspField::Size),
                (8, BspField::Address),
            ] {
                descriptor.fixup(
                    at,
                    FixupKind::Bsp {
                        section: written.section,
                        field,
                    },
                );
            }
            descriptor.tag_id(0x14, sbsp).tag_id(0x1c, ltmp);
            let mut scenario = Block::zeroed(0x3e0);
            scenario.block(0x210, 1, descriptor);
            set.tag_mut(scnr).unwrap().payload = TagPayload::Built(scenario);
            set.scenario = scnr;
            set.globals = matg;
            let (bytes, _) = set
                .build()
                .unwrap_or_else(|e| panic!("{name} map build: {e}"));
            let mut source = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
            let twin = campaign_evolved_convert::widen_render_map_with_geometry(
                &mut source,
                std::slice::from_ref(&gray),
            )
            .unwrap_or_else(|e| panic!("{name} wide twin: {e}"));
            assert_eq!(twin.structures[0].indices, u64::from(count));
            let mut raw = LocalRaw(&twin.bytes);
            let mut read = map::Map::from_reader(std::io::Cursor::new(&twin.bytes)).unwrap();
            read.validate_checksum().unwrap();
            let geo = level_geo::store::structure_geo(&mut read, &mut raw, sbsp)
                .unwrap()
                .unwrap();
            assert_eq!(
                geo.sections[0].indices.len(),
                count as usize,
                "{name}: decoded wide section"
            );
            let payload = read.read_tag_bytes(sbsp).unwrap();
            assert_ne!(
                u32::from_le_bytes(payload[0x1e0..0x1e4].try_into().unwrap()),
                0,
                "{name}: collision MOPP"
            );
            let word = |at: usize| u32::from_le_bytes(payload[at..at + 4].try_into().unwrap());
            if word(0x138) != 0 {
                let address = read.tag(sbsp).unwrap().location.unwrap().address;
                let first_definition = (word(0x13c) - address) as usize;
                let collision =
                    tags::collision::Bsp::decode_blocks(&payload, address, first_definition + 0x70)
                        .unwrap_or_else(|e| panic!("{name}: instance collision reader: {e}"));
                assert!(
                    !collision.surfaces.is_empty(),
                    "{name}: instance collision surfaces"
                );
                assert_ne!(word(0x140), 0, "{name}: instance placements");
            }
        }
    }
}
