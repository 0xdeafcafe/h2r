//! A cluster's cube index addresses one image in its own structure's
//! scenario bitmap group. A composed zone can contain several such groups.
use super::*;
use h3_tags::shader::{frame_key, map_key};
use level_packs::lightmap_bundle::ReflectionProbe;

pub(crate) fn group<R: Read + Seek>(set: &MapSet<R>, entry: &Struct) -> Result<Option<String>> {
    let Some(id) = crate::arsenal::reference(entry, "cubemap_bitmap_group_reference", "bitm")?
    else {
        return Ok(None);
    };
    Ok(set
        .main
        .tag_name(id)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase))
}

pub(super) fn read<R: Read + Seek>(
    set: &mut MapSet<R>,
    scnr: &Struct,
    bsp: usize,
) -> Result<Vec<ReflectionProbe>> {
    let entry = block(scnr, "structure_bsps")?
        .get(bsp)
        .ok_or_else(|| invalid(format!("no BSP {bsp}")))?;
    let Some(path) = group(set, entry)? else {
        return Ok(Vec::new());
    };
    let id = crate::arsenal::reference(entry, "structure_bsp", "sbsp")?
        .ok_or_else(|| invalid("absent structure BSP"))?;
    let structure = set.main.read_typed(id)?;
    let mut probes = Vec::new();
    for (cluster, source) in block(&structure.root, "clusters")?.iter().enumerate() {
        for point in block(source, "cluster_cubemaps")? {
            let Ok(index) = u32::try_from(int(point, "cubemap_bitmap_index")?) else {
                continue;
            };
            let Some(&[x, y, z]) = point.floats("cubemap_position") else {
                return Err(invalid("missing cubemap position"));
            };
            let position = [x, y, z];
            if !position.iter().all(|x| x.is_finite()) {
                return Err(invalid("non-finite cubemap position"));
            }
            probes.push(ReflectionProbe {
                position,
                cluster: cluster as u32,
                key: frame_key(map_key(&path), index),
            });
        }
    }
    Ok(probes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the Halo 3 disc ($H3_ISO)"]
    fn disc_valhalla_dam_reflections_keep_the_authored_lod_range() {
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let mut set = h3_map::disc::open_set(
            || std::fs::File::open(&path).map(std::io::BufReader::new),
            "riverworld",
        )
        .unwrap();
        let id = set.main.singleton(FourCc::new("scnr").unwrap()).unwrap();
        let scnr = set.main.read_typed(id).unwrap();
        let probes = read(&mut set, &scnr.root, 0).unwrap();
        let group = group(&set, &scnr.root.block("structure_bsps").unwrap()[0])
            .unwrap()
            .unwrap();
        let mut pages = Pages::default();
        // Six RGBA faces per mip, independently decoded from bitmap 6100
        // pair 14. Level 0 is optional. Levels 1 and 2 share the required
        // allocation at a different interleave shift from the base.
        for (index, hashes) in [
            (28, [
                "4abc6bb641805a36ac48d8da41e698e0ea442bed4ea439a6fafc50b0eac45816",
                "8e49fe0c747398b5527f0d99a849bc7d949831ec1b876415f7b06c9e3f736326",
                "98638a58135e3f591a4b60e6a842ef685a73a6ed48808742dc7027cdb1579e1d",
            ]),
            (29, [
                "dd4a149b56fafa07c89785803a27a1bfea660d45f1212fb443ee0631a52f5e44",
                "69c92d1a70e65196ef64cfb04aa2b1a09c9b8d103d1f65d5ec136805541ab686",
                "daf1a4fa4720d96e5d9ac49f60eafc85b3ef2f221f384a9f8ce449d92b9f14bc",
            ]),
        ] {
            let (t, format, layers) = crate::water::texture_at(
                &mut set,
                &mut pages,
                &group,
                level_packs::water_pack::Layout::Cube,
                index,
            )
            .unwrap();
            assert_eq!((format, layers), (Format::Dxt5, 6));
            assert_eq!(t.key, frame_key(map_key(&group), index as u32));
            assert!(probes.iter().any(|p| p.cluster == 24 && p.key == t.key));
            assert_eq!((t.width, t.height), (128, 6 * 128));
            // A request for LOD 3.84 clamps to the last uploaded level (2).
            assert_eq!(t.levels.len(), 3);
            for (mip, expected) in hashes.into_iter().enumerate() {
                assert_eq!(Sha256::of(&t.levels[mip]).to_string(), expected, "cube {index} mip {mip}");
            }
        }
    }

    #[test]
    #[ignore = "reads the Halo 3 disc ($H3_ISO)"]
    fn disc_reflection_probes_use_cluster_bitmap_indices() {
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let mut set = h3_map::disc::open_set(
            || std::fs::File::open(&path).map(std::io::BufReader::new),
            "050_floodvoi",
        )
        .unwrap();
        let id = set.main.singleton(FourCc::new("scnr").unwrap()).unwrap();
        let scnr = set.main.read_typed(id).unwrap();
        let probes = read(&mut set, &scnr.root, 0).unwrap();
        assert_eq!(probes.len(), 33);
        let group = group(&set, &scnr.root.block("structure_bsps").unwrap()[0])
            .unwrap()
            .unwrap();
        let key = map_key(&group);
        assert!(
            probes.iter().any(|p| p.cluster == 24
                && p.key == key
                && (p.position[0] + 117.311).abs() < 0.001)
        );
        assert!(
            probes
                .iter()
                .any(|p| p.cluster == 3 && p.key == frame_key(key, 3))
        );
        let mut pages = Pages::default();
        for index in [0, 3] {
            let (texture, _, layers) = crate::water::texture_at(
                &mut set,
                &mut pages,
                &group,
                level_packs::water_pack::Layout::Cube,
                index,
            )
            .unwrap();
            assert_eq!(layers, 6);
            assert_eq!(texture.height, texture.width * 6);
            assert_eq!(texture.key, frame_key(key, index as u32));
            assert!(texture.levels[0].chunks_exact(4).any(|p| p[3] != 0));
        }
    }
}
