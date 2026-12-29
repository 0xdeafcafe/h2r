//! Keep the structure references inside the same command as the move.
//! The editor's current structure breaks ties only, never overrides a leaf.
use super::*;
use crate::collision_view::LevelCollision;
use crate::edit::{Op, SetField};
use crate::encounters::{Encounters, audit::zone_bsp, position_at, start_position};
use crate::nav_view::LevelPathfinding;

impl Session {
    pub fn current_bsp(&self) -> Option<usize> {
        self.current_bsp
    }

    pub fn set_current_bsp(&mut self, bsp: Option<usize>) {
        if self.current_bsp != bsp {
            self.current_bsp = bsp;
            // The navigation overlay and its pick targets change together.
            self.markers_rev += 1;
        }
    }
}

fn field(block: BlockKind, row: &[u8]) -> Option<(&'static str, usize)> {
    if block == BlockKind::StartingLocations {
        Some(("bsp index", 0x12))
    } else if crate::layout::block(block).object_type.is_some() && row.get(0x30) == Some(&0) {
        Some(("origin bsp", 0x2c))
    } else {
        None
    }
}

pub(super) fn needs_location(s: &Scenario, command: &Command) -> bool {
    command.ops.iter().any(|op| match op {
        Op::Add { block, entry } => field(*block, entry).is_some(),
        Op::Set(set) if set.field == "position" => s.block(set.block).entry(set.index)
            .is_some_and(|row| field(set.block, row).is_some()),
        _ => false,
    })
}

pub(super) fn place(s: &Scenario, level: &LevelCollision, current: Option<usize>, command: &mut Command) {
    if level.bsps.is_empty() { return; }
    let resolve = |p| i16::try_from(level.locate(p, current)?.bsp).ok();
    let mut extra = Vec::new();
    for op in &mut command.ops {
        match op {
            Op::Add { block, entry } => {
                let def = crate::layout::block(*block);
                let Some((_, offset)) = field(*block, entry) else { continue };
                if entry.len() != def.stride as usize { continue; }
                let Some(pos) = def.role(Role::Position) else { continue };
                let at = pos.offset as usize;
                let p = std::array::from_fn(|k| {
                    let i = at + k * 4;
                    f32::from_le_bytes(entry[i..i+4].try_into().unwrap())
                });
                if let Some(bsp) = resolve(p) {
                    entry[offset..offset+2].copy_from_slice(&bsp.to_le_bytes());
                }
            }
            Op::Set(set) if set.field == "position" => {
                let Some(row) = s.block(set.block).entry(set.index) else { continue };
                let Some((name, offset)) = field(set.block, row) else { continue };
                let old = i16::from_le_bytes([row[offset], row[offset + 1]]);
                if old < 0 && set.block != BlockKind::StartingLocations { continue; }
                if let Some(index) = set.value.as_vec3().and_then(resolve)
                    && index != old
                {
                    extra.push(Op::Set(SetField { block: set.block, index: set.index,
                        field: name, value: Value::Int(i64::from(index)) }));
                }
            }
            _ => {}
        }
    }
    command.ops.extend(extra);
}

fn common(mut all: impl Iterator<Item = Option<usize>>) -> Option<usize> {
    let first = all.next()??;
    all.all(|b| b == Some(first)).then_some(first)
}

pub(super) fn encounters(
    before: &Encounters, next: &mut Encounters, level: &LevelCollision,
    nav: Option<&LevelPathfinding>, current: Option<usize>,
) -> Result<()> {
    if level.bsps.is_empty() { return Ok(()); }
    let locate = |p| level.locate(p, current).map(|hit| hit.bsp);
    for z in 0..next.zones.len() {
        let old = before.zones.get(z);
        let zone = &next.zones[z];
        if old.is_some_and(|o| o.positions == zone.positions) { continue; }
        let mut moved = Vec::new();
        for (i, row) in zone.positions.iter().enumerate() {
            if row[0xc..0xe] != [255, 255] { continue; }
            let at = position_at(row);
            if old.is_some_and(|o| o.positions.get(i).is_some_and(|p| position_at(p) == at)) { continue; }
            if let Some(hit) = level.locate(at, current) {
                moved.push((i, hit, nav.and_then(|n| n.locate(at, Some(hit.bsp)))));
            }
        }
        let owner = if zone.positions.is_empty() && old.is_none() {
            current
        } else if !moved.is_empty() {
            common(zone.positions.iter().map(|p| {
                (p[0xc..0xe] == [255, 255]).then(|| locate(position_at(p))).flatten()
            }))
        } else { None };
        if let Some(bsp) = owner.and_then(|b| i16::try_from(b).ok()) {
            next.zones[z].raw[0x24..0x26].copy_from_slice(&bsp.to_le_bytes());
        }
        for (i, hit, on) in moved {
            let raw = &mut next.zones[z].positions[i];
            raw[0x12..0x14].copy_from_slice(&hit.cluster.unwrap_or(-1).to_le_bytes());
            next.put_sector(z, i, on.as_ref())?;
        }
    }
    for (i, squad) in next.squads.iter_mut().enumerate() {
        let old = before.squads.get(i);
        if old.is_some_and(|s| s.starts.len() == squad.starts.len() && s.starts.iter().zip(&squad.starts)
            .all(|(a,b)| start_position(a) == start_position(b))) {
            continue;
        }
        // One the level keeps in no zone fights from none: a member of it that
        // moves is no reason to give it one.
        if squad.zone() < 0 && old.is_some_and(|s| s.zone() < 0 && !s.starts.is_empty()) {
            continue;
        }
        // A squad only has one zone. Do not silently move a shared zone
        // or rewrite scripts, orders or a split squad's other members.
        let bsp = if squad.starts.is_empty() && old.is_none() { current } else {
            common(squad.starts.iter().map(|p| {
                (p[0x10..0x12] == [255, 255]).then(|| locate(start_position(p))).flatten()
            }))
        };
        let Some(bsp) = bsp else { continue };
        let owner = |z: &crate::encounters::Zone| zone_bsp(&z.raw)
            .or_else(|| common(z.positions.iter().map(|p| locate(position_at(p)))));
        let zone = usize::try_from(squad.zone()).ok().and_then(|i| next.zones.get(i));
        if zone.is_some_and(|z| owner(z) == Some(bsp)) { continue; }
        let at = squad.centre().unwrap_or_default();
        let best = next.zones.iter().enumerate().filter(|(_, z)| owner(z) == Some(bsp))
            .map(|(i, z)| {
                let distance = z.positions.iter().map(|p| {
                    let q = position_at(p);
                    (0..3).map(|k| (at[k] - q[k]).powi(2)).sum::<f32>()
                }).min_by(f32::total_cmp).unwrap_or(f32::INFINITY);
                (i, distance)
            }).min_by(|a, b| a.1.total_cmp(&b.1));
        let index = best.and_then(|(i, _)| i16::try_from(i).ok()).unwrap_or(-1);
        squad.raw[0x38..0x3a].copy_from_slice(&index.to_le_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounters::{Target, Val};

    #[test]
    fn one_undo_restores_the_position_and_its_structure() {
        let path = std::env::temp_dir().join(format!("bsp-move-{}.map", std::process::id()));
        let mut bytes = crate::fixture::fixture_with_encounters();
        let at = crate::fixture::sfile(crate::fixture::WEAPONS_AT);
        bytes[at + 0x2c..at + 0x2e].copy_from_slice(&0i16.to_le_bytes());
        bytes[at + 0x30] = 0;
        std::fs::write(&path, bytes).unwrap();
        let mut s = Session::new();
        s.build_scenes = false;
        s.open(MapSource::file(&path)).unwrap();
        Arc::make_mut(s.doc.as_mut().unwrap().collision.as_mut().unwrap()).bsps = vec![TagId(1), TagId(2)];
        s.set_current_bsp(Some(1));
        let weapon = BlockKind::Weapons;
        let old = s.scenario().unwrap().block(weapon).entry(0).unwrap().to_vec();
        s.apply(Command::set(weapon, 0, "position", Value::Vec3([3., 1., 2.]))).unwrap();
        assert_eq!(s.scenario().unwrap().get(weapon, 0, "origin bsp").unwrap(), Value::Int(1));
        assert!(s.undo());
        assert_eq!(s.scenario().unwrap().block(weapon).entry(0).unwrap(), old.as_slice());

        let kind = BlockKind::StartingLocations;
        let row = |s: &Session| s.scenario().unwrap().block(kind).entry(0).unwrap().to_vec();
        let before = row(&s);
        s.apply(Command::set(kind, 0, "position", Value::Vec3([3., 1., 2.]))).unwrap();
        assert_eq!(&row(&s)[0x12..0x14], &[1,0]);
        assert!(s.undo());
        assert_eq!(row(&s), before);
        assert!(s.redo());
        assert_eq!(&row(&s)[0x12..0x14], &[1,0]);
        s.set_allow_growth(true);
        let before = s.encounters().unwrap().now.clone();
        let z = s.edit_encounters("zone and member", None, |e, _| {
            let z = e.add_zone("landing")?;
            e.add_position(z, 0, [1., 2., 3.])?;
            let q = e.add_squad("guards")?;
            e.add_start(q, [1., 2., 3.], 0.)?;
            Ok(z)
        }).unwrap();
        let after = &s.encounters().unwrap().now;
        assert_eq!(zone_bsp(&after.zones[z].raw), Some(1));
        assert_eq!(after.squads.last().unwrap().zone(), z as i16);
        assert!(s.undo());
        assert_eq!(s.encounters().unwrap().now, before);
        assert!(s.redo());

        let guards = Target::Squad(s.encounters().unwrap().now.squads.len() - 1);
        let Target::Squad(q) = guards else { unreachable!() };
        s.edit_encounters("no zone", None, |e, limits| e.set(guards, "initial_zone", Val::Int(-1), &limits)).unwrap();
        s.edit_encounters("move", None, |e, limits| {
            e.set(Target::Start(q, 0), "position", Val::Vec3([3., 1., 2.]), &limits)
        }).unwrap();
        let moved = &s.encounters().unwrap().now.squads[q];
        assert_eq!(start_position(&moved.starts[0]), [3., 1., 2.]);
        assert_eq!(moved.zone(), -1, "a squad with no zone moves and still has none");
        assert!(s.undo() && s.undo());
        assert!(s.undo());
        assert_eq!(s.encounters().unwrap().now, before);
        let _ = std::fs::remove_file(path);
    }
}
