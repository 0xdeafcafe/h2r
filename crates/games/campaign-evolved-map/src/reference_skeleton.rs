//! Cooked UE reference skeletons, preserving source bone order and transforms.
//! The caller supplies the native boundary or asks for a unique validated
//! record; no asset names or byte offsets select a skeleton.

use std::collections::BTreeSet;

/// A bone in source centimetres and UE axes; not a Halo node index.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    /// Source bone FName, including its serialized numbered suffix.
    pub name: String,
    /// Parent's source bone index; -1 denotes the root.
    pub parent: i32,
    /// Local quaternion in source UE axes, ordered x, y, z, w.
    pub rotation: [f32; 4],
    /// Parent-relative displacement in source centimetres.
    pub translation: [f32; 3],
    /// Parent-relative scale on the source x, y and z axes.
    pub scale: [f32; 3],
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    let b = bytes
        .get(at..at + 4)
        .ok_or("reference skeleton is truncated")?;
    Ok(u32::from_le_bytes(b.try_into().unwrap()))
}

/// Decode FMeshBoneInfo and FTransform3f arrays at a known native boundary.
pub fn read(bytes: &[u8], names: &[String], limit: usize) -> Result<(Vec<Bone>, usize), String> {
    read_with_precision(bytes, names, limit, false)
}

/// UE5 Large World Coordinates serializes transform scalars as f64.
pub fn read_with_precision(
    bytes: &[u8],
    names: &[String],
    limit: usize,
    doubles: bool,
) -> Result<(Vec<Bone>, usize), String> {
    let count = u32_at(bytes, 0)? as usize;
    if count == 0 || count > limit.min(4096) {
        return Err("reference skeleton bone count exceeds limit".into());
    }
    let transforms = 4 + count * 12;
    if u32_at(bytes, transforms)? as usize != count {
        return Err("reference skeleton pose count differs from bone count".into());
    }
    let scalar = if doubles { 8 } else { 4 };
    let consumed = transforms + 4 + count * 10 * scalar;
    if consumed > bytes.len() {
        return Err("reference skeleton pose is truncated".into());
    }
    let mut bones = Vec::with_capacity(count);
    let mut seen = BTreeSet::new();
    for i in 0..count {
        let at = 4 + i * 12;
        let index = u32_at(bytes, at)? as usize;
        let number = u32_at(bytes, at + 4)?;
        let base = names
            .get(index)
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains(['/', '\\', '\0']))
            .ok_or("invalid reference skeleton bone name")?;
        let name = if number == 0 {
            base.clone()
        } else {
            format!("{base}_{}", number - 1)
        };
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err("reference skeleton has duplicate bone names".into());
        }
        let parent = u32_at(bytes, at + 8)? as i32;
        if (i == 0 && parent != -1) || (i > 0 && (parent < 0 || parent as usize >= i)) {
            return Err("reference skeleton parents are not in source hierarchy order".into());
        }
        let at = transforms + 4 + i * 10 * scalar;
        let values: Vec<_> = (0..10)
            .map(|j| {
                if doubles {
                    let raw: [u8; 8] = bytes[at + j * 8..at + j * 8 + 8].try_into().unwrap();
                    let value = f64::from_le_bytes(raw);
                    if !value.is_finite() || value.abs() > f32::MAX as f64 {
                        return Err("reference skeleton f64 transform is out of range".into());
                    }
                    Ok(value as f32)
                } else {
                    u32_at(bytes, at + j * 4).map(f32::from_bits)
                }
            })
            .collect::<Result<_, _>>()?;
        if values.iter().any(|v| !v.is_finite()) {
            return Err("reference skeleton has non-finite transforms".into());
        }
        let norm: f32 = values[..4].iter().map(|v| v * v).sum();
        if !(0.98..=1.02).contains(&norm)
            || values[4..7].iter().any(|v| v.abs() > 1e7)
            || values[7..].iter().any(|v| *v <= 0.0 || *v > 1000.0)
        {
            return Err("reference skeleton has invalid rotations, translation or scale".into());
        }
        bones.push(Bone {
            name,
            parent,
            rotation: values[..4].try_into().unwrap(),
            translation: values[4..7].try_into().unwrap(),
            scale: values[7..10].try_into().unwrap(),
        });
    }
    Ok((bones, consumed))
}

/// Locate exactly one fully validated skeleton without a property schema.
/// Ambiguity is refused, rather than choosing an apparent skeleton by size.
pub fn discover(
    bytes: &[u8],
    names: &[String],
    limit: usize,
) -> Result<(usize, Vec<Bone>), String> {
    if bytes.len() > 8 << 20 {
        return Err("skeletal export exceeds discovery limit".into());
    }
    let mut found = None;
    for at in 0..bytes.len().saturating_sub(4) {
        let count = u32_at(bytes, at)? as usize;
        if count < 2 || count > limit.min(4096) {
            continue;
        }
        for doubles in [false, true] {
            if let Ok((bones, _)) = read_with_precision(&bytes[at..], names, limit, doubles) {
                if found.replace((at, bones)).is_some() {
                    return Err(
                        "ambiguous reference skeleton records; supply a native boundary".into(),
                    );
                }
            }
        }
    }
    found.ok_or_else(|| "no supported reference skeleton record; property schema or another native layout required".into())
}

/// Resolve node identities explicitly, allowing only ASCII case differences.
/// A missing or ambiguous bone fails; ordinal correspondence is never assumed.
pub fn node_map(bones: &[Bone], target_names: &[String]) -> Result<Vec<usize>, String> {
    bones
        .iter()
        .map(|bone| {
            let matches: Vec<_> = target_names
                .iter()
                .enumerate()
                .filter(|(_, name)| name.eq_ignore_ascii_case(&bone.name))
                .map(|(i, _)| i)
                .collect();
            match matches.as_slice() {
                [i] => Ok(*i),
                [] => Err(format!("source bone {:?} has no target node", bone.name)),
                _ => Err(format!(
                    "source bone {:?} has ambiguous target nodes",
                    bone.name
                )),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Vec<u8>, Vec<String>) {
        let mut b = 2u32.to_le_bytes().to_vec();
        for (index, parent) in [(0u32, -1i32), (1, 0)] {
            b.extend(index.to_le_bytes());
            b.extend(0u32.to_le_bytes());
            b.extend(parent.to_le_bytes());
        }
        b.extend(2u32.to_le_bytes());
        for _ in 0..2 {
            for v in [0f32, 0., 0., 1., 0., 0., 0., 1., 1., 1.] {
                b.extend(v.to_le_bytes());
            }
        }
        (b, vec!["Root_M".into(), "Hand_R".into()])
    }

    #[test]
    fn reads_source_order_and_maps_by_name_not_ordinal() {
        let (b, names) = fixture();
        let (bones, used) = read(&b, &names, 128).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(
            node_map(&bones, &["hand_r".into(), "root_m".into()]).unwrap(),
            [1, 0]
        );
        assert!(node_map(&bones, &["root_m".into(), "ROOT_M".into(), "hand_r".into()]).is_err());
    }

    #[test]
    fn refuses_bad_parents_truncation_and_ambiguous_discovery() {
        let (mut b, names) = fixture();
        for end in 0..b.len() {
            assert!(read(&b[..end], &names, 128).is_err());
        }
        b[24..28].copy_from_slice(&1u32.to_le_bytes());
        assert!(read(&b, &names, 128).is_err());
        let (b, _) = fixture();
        assert_eq!(discover(&b, &names, 128).unwrap().0, 0);
        let twice = [b.clone(), b].concat();
        assert!(discover(&twice, &names, 128).is_err());
    }

    #[test]
    fn installed_player_reference_skeleton_has_real_names_and_transforms() {
        let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
            return;
        };
        let mut container =
            crate::Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc"))
                .unwrap();
        let package = container
            .read_package(
                "Meteorite/Content/Characters/spartans/default/Mesh/SK_Spartans_Default.uasset",
            )
            .unwrap();
        let zen = crate::ZenPackage::read(&package).unwrap();
        let mut skeletons = Vec::new();
        for i in 0..zen.exports.len() {
            let payload = zen.export_payload(&package, i).unwrap();
            if let Ok((offset, bones)) = discover(payload, &zen.names, 512) {
                skeletons.push((offset, bones));
            }
        }
        assert_eq!(
            skeletons.len(),
            1,
            "one unambiguous reference skeleton per body"
        );
        let (_, bones) = &skeletons[0];
        assert!(bones.len() > 50);
        assert!(bones.iter().any(|b| b.name.eq_ignore_ascii_case("root_m")));
        assert!(bones.iter().any(|b| b.name.eq_ignore_ascii_case("head_m")));
    }
}
