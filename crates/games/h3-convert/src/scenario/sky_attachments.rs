//! Sky object names, automatic children and camera-visible sky slots.
//! All source indices refer to the original scnr blocks, including holes.
use super::*;
use h3_map::campaign::Mission;

/// A scenery placement parented to a scenario sky. Only a successful
/// model binding authorizes removal from the ordinary scenery block.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyAttachment {
    pub sky_index: usize,
    pub scenery_index: usize,
    pub child: Object,
    pub bsp_mask: u32,
    pub parent_marker: String,
    pub connection_marker: String,
    pub variant: String,
    pub scale: f32,
    /// A static sky model cannot preserve this placement's semantics.
    pub unsupported: Option<String>,
}

fn rows<'a>(s: &'a Struct, field: &str) -> Result<&'a [Struct]> {
    s.block(field)
        .ok_or_else(|| invalid(format!("missing {}.{field}", s.def.name)))
}

pub(super) fn placement_mask(row: &Struct) -> Result<u32> {
    match int(row, "bsp_policy")? {
        0 => Ok(int(row, "can_attach_to_bsp_flags")? as u32),
        1 => Ok(u32::MAX),
        2 => Ok(int(row, "manual_bsp_flags")? as u32),
        other => Err(invalid(format!("unknown campaign BSP policy {other}"))),
    }
}

// A script may recreate or destroy an initially automatic placement.
// The opcode keeps the literal's source type even when passed as an
// object. See scnr.txt script_expressions and campaign/transition_doors.
fn scripted_name(expr: &Struct) -> Result<Option<i16>> {
    const PRIMITIVE: i64 = 1;
    const INDIRECT: i64 = 2 | 4 | 16; // script, variable or parameter
    const OBJECT_NAME: i64 = 72;
    const SCENERY_NAME: i64 = 77;
    if int(expr, "flags")? & (PRIMITIVE | INDIRECT) != PRIMITIVE
        || !matches!(int(expr, "opcode")?, OBJECT_NAME | SCENERY_NAME)
    {
        return Ok(None);
    }
    let name = i16::from_be_bytes([
        int(expr, "value_03_msb")? as u8,
        int(expr, "value_02_byte")? as u8,
    ]);
    Ok((name >= 0).then_some(name))
}

/// Read only automatic scenery. Named parents refer to object_names, not
/// the sky palette. Runtime-created objects have to remain script targets.
pub fn sky_attachments<R: Read + Seek>(
    map: &H3Map<R>,
    scnr: &Struct,
    src: &Source,
) -> Result<Vec<SkyAttachment>> {
    let mut out = Vec::new();
    let skies = scnr.block("skies").unwrap_or_default();
    if skies.is_empty() {
        return Ok(out);
    }
    let mut parents = BTreeMap::<i64, Vec<usize>>::new();
    for (k, sky) in skies.iter().enumerate() {
        let name = int(sky, "name_index")?;
        if name >= 0 {
            parents.entry(name).or_default().push(k);
        }
    }
    if parents.is_empty() {
        return Ok(out);
    }
    let mut scripted = BTreeSet::new();
    for expr in rows(scnr, "script_expressions")? {
        if let Some(name) = scripted_name(expr)? {
            scripted.insert(name);
        }
    }
    let n = rows(scnr, "structure_bsps")?.len();
    if n > 32 {
        return Err(invalid("sky placement mask exceeds 32 structures"));
    }
    let valid = u32::MAX.checked_shl(n as u32).map_or(u32::MAX, |x| !x);
    for p in src
        .placements
        .iter()
        .filter(|p| p.block == "scenery" && p.flags & 0x41 == 0)
    {
        let row = rows(scnr, "scenery")?
            .get(p.index)
            .ok_or_else(|| invalid("missing scenery row"))?;
        let name = int(row, "parent_object_name_index")?;
        let Some(indices) = parents.get(&name) else {
            continue;
        };
        let k = indices[0];
        // A null scenery palette entry stays with the ordinary placement
        // writer, which records its missing object by source row.
        let Some(child) = p.object.clone() else {
            continue;
        };
        let sky = src.skies.get(k).and_then(Option::as_ref);
        let resolve = |field: &str| -> Result<String> {
            let id = int(row, field)? as u32;
            if matches!(id, 0 | u32::MAX) {
                return Ok(String::new());
            }
            map.string_id(id)
                .map(str::to_owned)
                .ok_or_else(|| invalid(format!("scenery {} has unknown {field} {id:#x}", p.index)))
        };
        let parent_marker = resolve("parent_marker")?;
        let connection_marker = resolve("connection_marker")?;
        let variant = resolve("variant_name")?;
        let scale = if p.scale == 0.0 { 1.0 } else { p.scale };
        let bsp_mask = placement_mask(row)? & valid;
        let active = int(&skies[k], "active_on_bsps")? as u32 & valid;
        let unsupported = if indices.len() != 1 || name as usize >= src.object_names.len() {
            Some(format!("missing or ambiguous sky object name {name}"))
        } else if sky.is_none() {
            Some(format!("sky {k} has no object"))
        } else if src.skies.iter().filter(|o| o.as_ref() == sky).count() != 1 {
            Some(format!(
                "sky {k} shares its model key with another sky slot"
            ))
        } else if active == 0 || bsp_mask != active {
            Some(format!(
                "scenery BSP mask {bsp_mask:#x} differs from active sky mask {active:#x}"
            ))
        } else if scripted.contains(&(int(row, "name_index")? as i16)) {
            Some("sky child is referenced by a scenario script".into())
        } else if p.flags != 0
            || int(row, "transform_flags")? != 0
            || int(row, "active_change_colors")? != 0
            || !rows(row, "node_orientations")?.is_empty()
        {
            Some("sky child has placement flags, transform, colors or node overrides".into())
        } else if !scale.is_finite() || scale <= 0.0 {
            Some(format!("invalid sky child scale {scale}"))
        } else if !variant.is_empty() {
            Some(format!("sky child uses variant {variant}"))
        } else if parent_marker.is_empty() {
            Some("sky child has no parent marker".into())
        } else {
            None
        };
        out.push(SkyAttachment {
            sky_index: k,
            scenery_index: p.index,
            child,
            bsp_mask,
            parent_marker,
            connection_marker,
            variant,
            scale,
            unsupported,
        });
    }
    Ok(out)
}

pub(super) fn validate_bound(src: &Source) -> Result<()> {
    for &index in &src.bound_sky_scenery {
        let mut candidates = src
            .sky_attachments
            .iter()
            .filter(|a| a.scenery_index == index);
        let Some(a) = candidates.next() else {
            return Err(invalid(format!(
                "scenery {index} is not an automatic sky child"
            )));
        };
        let mut rows = src
            .placements
            .iter()
            .filter(|p| p.block == "scenery" && p.index == index);
        if candidates.next().is_some()
            || a.unsupported.is_some()
            || !rows
                .next()
                .is_some_and(|p| p.flags == 0 && p.object.as_ref() == Some(&a.child))
            || rows.next().is_some()
            || src
                .skies
                .get(a.sky_index)
                .and_then(Option::as_ref)
                .is_none()
        {
            return Err(invalid(format!("invalid sky binding for scenery {index}")));
        }
    }
    Ok(())
}

pub(super) fn bound(src: &Source, p: &Placement) -> bool {
    p.block == "scenery" && src.bound_sky_scenery.contains(&p.index)
}

/// Keep a source-to-H2 index map for the same route-wide selection that
/// the campaign scenario writes. A hole must never shift a camera's sky.
pub(super) fn palette(scnr: &Struct, mask: u32) -> Result<Vec<Option<i8>>> {
    let mut next = 0usize;
    rows(scnr, "skies")?
        .iter()
        .map(|sky| {
            if int(sky, "active_on_bsps")? as u32 & mask == 0 {
                return Ok(None);
            }
            let index = i8::try_from(next).map_err(|_| invalid("too many active sky slots"))?;
            next += 1;
            Ok(Some(index))
        })
        .collect()
}

fn visible_skies(mission: &Mission, zone: usize, route_mask: u32) -> Result<Vec<i8>> {
    let scnr = &mission.scenario.root;
    let slots = palette(scnr, route_mask)?;
    let z = rows(scnr, "zone_sets")?
        .get(zone)
        .ok_or_else(|| invalid("missing sky zone"))?;
    let pvs = rows(scnr, "zone_set_potentially_visible_sets")?
        .get(int(z, "pvs_index")? as usize)
        .ok_or_else(|| invalid(format!("zone {zone} has no sky PVS")))?;
    let mask = int(z, "runtime_bsp_zone_flags")? as u32;
    let members = mission.zone_members(zone)?;
    let sets = rows(pvs, "structure_potentially_visible_sets")?;
    if int(pvs, "bsps")? as u32 != mask || mask & !route_mask != 0 || sets.len() != members.len() {
        return Err(invalid(format!("zone {zone} sky PVS membership mismatch")));
    }
    let mut indices = Vec::new();
    for (member, set) in members.iter().zip(sets) {
        let bsp = member.bsp_index;
        let visible = rows(set, "visible_sky_indices")?;
        if visible.len() != mission.bsps[bsp].clusters as usize {
            return Err(invalid(format!(
                "zone {zone} BSP {bsp} sky PVS cluster count mismatch"
            )));
        }
        for row in visible {
            let id = int(row, "sky_index")?;
            let slot = if id == -1 {
                -1
            } else {
                slots.get(id as usize).copied().flatten().ok_or_else(|| {
                    invalid(format!(
                        "zone {zone} BSP {bsp} references inactive sky {id}"
                    ))
                })?
            };
            indices.push(slot);
        }
    }
    Ok(indices)
}

/// Apply after composing the zone. All its slots retain the original
/// cluster order followed by spill clusters, regardless of collision homes.
pub fn apply_zone_skies(
    mission: &Mission,
    zone: usize,
    route_mask: u32,
    c: &mut crate::structure::Converted,
) -> Result<()> {
    let mut skies = visible_skies(mission, zone, route_mask)?;
    if skies.len() != c.source_clusters
        || skies.len() + c.spill_parents.len() != c.visibility.clusters.len()
    {
        return Err(invalid(format!(
            "zone {zone} sky PVS does not match composed clusters"
        )));
    }
    for &parent in &c.spill_parents {
        let sky = *skies[..c.source_clusters]
            .get(parent as usize)
            .ok_or_else(|| invalid("sky spill parent is not a source cluster"))?;
        skies.push(sky);
    }
    c.visibility.skies = skies;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use h3_map::campaign as disc;

    #[test]
    fn sky_script_guard_reads_object_name_literals_before_casts() {
        use h3_map::def::Kind;
        let scnr = h3_map::def::group(h3_map::FourCc::new("scnr").unwrap()).unwrap();
        let Kind::Block(def) =
            &scnr.root.fields[scnr.root.index("script_expressions").unwrap()].kind
        else {
            panic!()
        };
        let mut expr = Struct {
            def,
            values: vec![Value::Int(0); def.fields.len()],
        };
        for (field, value) in [
            ("flags", 9),
            ("opcode", 72),
            ("value_type", 65),
            ("value_03_msb", 1),
            ("value_02_byte", -11),
        ] {
            expr.values[def.index(field).unwrap()] = Value::Int(value);
        }
        assert_eq!(scripted_name(&expr).unwrap(), Some(501));
        expr.values[def.index("opcode").unwrap()] = Value::Int(77);
        assert_eq!(scripted_name(&expr).unwrap(), Some(501));
        expr.values[def.index("flags").unwrap()] = Value::Int(13);
        assert_eq!(scripted_name(&expr).unwrap(), None);
        expr.values[def.index("flags").unwrap()] = Value::Int(9);
        expr.values[def.index("opcode").unwrap()] = Value::Int(7);
        assert_eq!(scripted_name(&expr).unwrap(), None);
    }

    #[test]
    #[ignore = "reads Floodgate's sky parents and per-zone camera skies from the Halo 3 disc"]
    fn disc_floodgate_sky_children_follow_named_parents_and_camera_pvs() {
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let entry = disc::inventory(image().unwrap())
            .unwrap()
            .into_iter()
            .find(|e| e.info.map_id == 3050)
            .unwrap();
        let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
        let mission = disc::read_mission(&mut set.main, &entry).unwrap();
        let s = &mission.scenario.root;
        let mut src = read(
            &set.main,
            s,
            set.main.tag_name(mission.scenario.id).unwrap(),
        )
        .unwrap();
        assert_eq!(src.skies.len(), 5);
        assert!(src.skies[1].is_none());
        assert_eq!(src.sky_attachments.len(), 7);
        let explosions = src
            .sky_attachments
            .iter()
            .find(|a| a.scenery_index == 186)
            .unwrap();
        assert!(explosions.unsupported.as_ref().unwrap().contains("script"));
        for (index, sky, name, mask) in [
            (126, 0, "sky", 0x7e),
            (181, 2, "sky_ship", 1),
            (187, 4, "sky_01_low_orbit", 0x100),
        ] {
            let a = src
                .sky_attachments
                .iter()
                .find(|a| a.scenery_index == index)
                .unwrap();
            assert_eq!(a.child.path, r"objects\skies\portal\portal");
            assert_eq!(a.sky_index, sky);
            assert_eq!(src.skies[sky].as_ref().unwrap().name(), name);
            assert_eq!(a.bsp_mask, mask);
            assert_eq!(a.parent_marker, "portal");
            assert!(a.connection_marker.is_empty() && a.variant.is_empty());
            assert_eq!(a.scale, 1.0);
            assert_eq!(a.unsupported, None);
        }
        let ark = src
            .sky_attachments
            .iter()
            .find(|a| a.scenery_index == 92)
            .unwrap();
        assert_eq!(ark.connection_marker, "ark_object");
        assert!(ark.unsupported.as_ref().unwrap().contains("0x28"));
        src.bound_sky_scenery.insert(181);
        validate_bound(&src).unwrap();
        src.bound_sky_scenery.insert(92);
        assert!(validate_bound(&src).is_err());
        assert_eq!(
            palette(s, 0xff).unwrap(),
            [Some(0), None, Some(1), None, None]
        );
        assert_eq!(visible_skies(&mission, 0, 1).unwrap(), vec![0; 31]);
        assert_eq!(visible_skies(&mission, 0, 0xff).unwrap(), vec![1; 31]);
        let warehouse = visible_skies(&mission, 1, 0xff).unwrap();
        assert_eq!(&warehouse[..31], &[1; 31]);
        assert_eq!(warehouse[31..48].iter().filter(|&&i| i == 1).count(), 2);
        assert_eq!(&warehouse[48..55], &[0; 7]);
        assert_eq!(&warehouse[55..], &[-1]);
        assert!(visible_skies(&mission, 1, 1).is_err());
    }
}
