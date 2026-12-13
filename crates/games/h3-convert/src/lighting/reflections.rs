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
