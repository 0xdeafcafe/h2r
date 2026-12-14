//! Local reflections belong to the installed BSP. Their positions and
//! texture keys come from the same import, even on a relit level.
use level_packs::lightmap_bundle::Bundle;
use level_packs::texture_pack::{Curve, Format, Pack};

#[derive(Clone, Copy)]
pub(crate) struct Probe {
    position: [f32; 3],
    key: u64,
    curve: Curve,
}

/// Repeated cluster links can point to the same bitmap. Discard missing
/// images at install so a previous level's exports never supply a cube.
pub(crate) fn install(bundle: Option<&Bundle>, pack: Option<&Pack>) -> Vec<Probe> {
    let (Some(bundle), Some(pack)) = (bundle, pack) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    bundle
        .manifest
        .reflection_probes
        .iter()
        .filter_map(|p| {
            if !p.position.iter().all(|v| v.is_finite()) || !seen.insert(p.key) {
                return None;
            }
            let image = pack.get(p.key)?;
            if image.format != Format::Rgba8
                || image.height != image.width * 6
                || image.levels.is_empty()
            {
                return None;
            }
            Some(Probe {
                position: p.position,
                key: p.key,
                curve: image.curve,
            })
        })
        .collect()
}

/// The blend travels with the draw. Only the texture identities enter
/// the material cache. Stable key order avoids a new group at a bisector.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pair {
    pub keys: [u64; 2],
    pub curves: [Curve; 2],
    pub weight: f32,
    pub origins: [[f32; 3]; 2],
}

/// Approximate retail's environment selector with the nearest two
/// distinct local cubes and inverse-distance weights at the model root.
pub(crate) fn select(probes: &[Probe], rows: &[[f32; 4]]) -> Option<Pair> {
    let [x, y, z, ..] = rows else { return None };
    at(probes, [x[3], y[3], z[3]])
}

/// Pick distinct probes at a world-space point for either a model or a BSP part.
pub(crate) fn at(probes: &[Probe], at: [f32; 3]) -> Option<Pair> {
    let mut nearest = [(f32::INFINITY, None); 2];
    for probe in probes {
        let d = (0..3)
            .map(|i| (probe.position[i] - at[i]).powi(2))
            .sum::<f32>();
        if d < nearest[0].0 {
            nearest[1] = nearest[0];
            nearest[0] = (d, Some(probe));
        } else if d < nearest[1].0 {
            nearest[1] = (d, Some(probe));
        }
    }
    let mut a = nearest[0].1?;
    let mut b = nearest[1].1.unwrap_or(a);
    let da = nearest[0].0.sqrt();
    let db = nearest[1].0.sqrt();
    let mut weight = if da == 0.0 || a.key == b.key {
        1.0
    } else {
        db / (da + db)
    };
    if a.key > b.key {
        std::mem::swap(&mut a, &mut b);
        weight = 1.0 - weight;
    }
    Some(Pair {
        keys: [a.key, b.key],
        curves: [a.curve, b.curve],
        weight,
        origins: [a.position, b.position],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflection_probes_only_use_available_cube_images_from_the_active_pack() {
        use level_packs::lightmap_bundle::{Manifest, ReflectionProbe};
        use level_packs::texture_pack::Texture;
        let mut manifest = Manifest::new(
            "test",
            0,
            0,
            0,
            content_hash::Sha256::of(b"probe"),
            "import",
            1,
            Vec::new(),
        );
        for (cluster, key) in [100, 101, 102, 102].into_iter().enumerate() {
            manifest.reflection_probes.push(ReflectionProbe {
                cluster: cluster as u32,
                position: [0.0; 3],
                key,
            });
        }
        let bundle = Bundle {
            manifest,
            pages: Vec::new(),
            sh_pages: Vec::new(),
            streams: Vec::new(),
        };
        let image = |key, height| Texture {
            key,
            width: 1,
            height,
            format: Format::Rgba8,
            curve: Curve::Gamma2,
            levels: vec![vec![0; height as usize * 4]],
        };
        let pack = Pack {
            structure_checksum: 0,
            textures: vec![image(101, 1), image(102, 6)],
        };
        assert!(install(None, Some(&pack)).is_empty());
        assert!(install(Some(&bundle), None).is_empty());
        let probes = install(Some(&bundle), Some(&pack));
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].key, 102);
    }

    #[test]
    fn reflection_probe_blend_is_continuous_across_the_bisector() {
        let p = |key, x| Probe {
            key,
            position: [x, 0.0, 0.0],
            curve: Curve::Gamma2,
        };
        let probes = [p(7, 4.0), p(2, 0.0), p(3, 12.0)];
        let sample = |x| select(&probes, &[[0.0, 0.0, 0.0, x], [0.0; 4], [0.0; 4]]).unwrap();
        for (x, weight) in [(0.0, 1.0), (1.0, 0.75), (2.0, 0.5), (3.0, 0.25), (4.0, 0.0)] {
            let pair = sample(x);
            assert_eq!(pair.keys, [2, 7]);
            assert_eq!(pair.weight, weight);
        }
        assert_eq!(sample(10.0).keys, [3, 7]);
        assert!(select(&[], &[[0.0; 4]; 3]).is_none());
        assert!(select(&probes, &[]).is_none());
        assert!(select(&probes, &[[f32::NAN; 4]; 3]).is_none());
        let one = select(&probes[..1], &[[0.0; 4]; 3]).unwrap();
        assert_eq!((one.keys, one.weight), ([7, 7], 1.0));
    }
}
