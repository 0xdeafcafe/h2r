//! Only a single unambiguous structure is grounds for a repair. Retain
//! the disc's own exceptions, even in a level with unrelated edits.
use super::{Action, App, ToolKind, problems::Problem, shell::Dest};
use crate::api::checks::Severity;
use scenario_edit::{BlockKind, Command, SetField, Value, edit::Op};
use scenario_edit::encounters::{Target, audit::zone_bsp, position_at, start_position};

pub const AREA: &str = "structure";

#[derive(Clone, Copy, Debug)]
pub(crate) enum Repair {
    Object(BlockKind, usize, i16),
    Zone(usize, i16),
    Squad(usize, i16),
}

fn agree(mut points: impl Iterator<Item = Option<usize>>) -> Option<usize> {
    let first = points.next()??;
    points.all(|b| b == Some(first)).then_some(first)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn bsp_repairs(&self, include_source: bool) -> Vec<(Problem, Repair)> {
        let mut rows = Vec::new();
        let include_source = include_source || self.session.is_derived() && !self.session.is_store_import();
        let Some(level) = self.session.collision() else { return rows };
        let Some(s) = self.session.scenario() else { return rows };
        if level.bsps.len() < 2 { return rows; }
        let unique = |p| level.locate(p, None).filter(|l| l.unique).map(|l| l.bsp);
        let mut add = |code: &str, name: String, from: usize, to: usize, repair: Repair| {
            let plain = |n: usize| self.areas.rendered.name_of(n as u16);
            let message = match repair {
                Repair::Squad(_, -1) => format!("Starts in {}. Remove the zone in {}.", plain(to), plain(from)),
                Repair::Squad(..) => format!("Starts in {} but its zone is in {}.", plain(to), plain(from)),
                _ => format!("Stands in {} but is set to {}.", plain(to), plain(from)),
            };
            rows.push((Problem {
                source: "check", area: AREA.into(), code: code.into(), severity: Severity::Warning,
                target: name, message, path: None, asset: None, tool: Some(ToolKind::Scenario),
                field: Some(format!("{}:{to}:{repair:?}", self.session.world_rev())), at: None,
            }, repair));
        };
        for m in self.session.markers() {
            let block = s.block(m.block);
            if block.def.object_type.is_none() { continue; }
            let Some(row) = block.entry(m.index) else { continue };
            let old = i16::from_le_bytes([row[0x2c], row[0x2d]]);
            if old < 0 || row[0x30] != 0 { continue; }
            if !include_source && s.shipped(m.block, m.index, "position") == Some(Value::Vec3(m.position))
                && s.shipped(m.block, m.index, "origin bsp") == Some(Value::Int(i64::from(old))) { continue; }
            if let Some(to) = unique(m.position).filter(|&b| b != old as usize) {
                add("object.bsp", format!("{} {}", m.block.noun(), m.index + 1), old as usize,
                    to, Repair::Object(m.block, m.index, to as i16));
            }
        }
        let state = s.encounters();
        let e = &state.now;
        let mut owners = Vec::new();
        for (z, zone) in e.zones.iter().enumerate() {
            let recorded = zone_bsp(&zone.raw);
            let actual = agree(zone.positions.iter().map(|p| {
                (p[0xc..0xe] == [255, 255]).then(|| unique(position_at(p))).flatten()
            }));
            let unchanged = state.source.zones.get(z).is_some_and(|src| {
                zone_bsp(&src.raw) == recorded && src.positions.len() == zone.positions.len()
                    && src.positions.iter().zip(&zone.positions).all(|(a,b)| position_at(a) == position_at(b))
            });
            let repair = include_source || !unchanged;
            if repair && let (Some(from), Some(to)) = (recorded, actual) && from != to {
                add("zone.bsp", zone.name(), from, to, Repair::Zone(z, to as i16));
            }
            owners.push(if repair { actual.or(recorded) } else { recorded.or(actual) });
        }
        for (i, squad) in e.squads.iter().enumerate() {
            let Ok(z) = usize::try_from(squad.zone()) else { continue };
            let Some(from) = owners.get(z).copied().flatten() else { continue };
            let unchanged = state.source.squads.get(i).is_some_and(|src| {
                src.zone() == squad.zone() && src.starts.len() == squad.starts.len()
                    && src.starts.iter().zip(&squad.starts).all(|(a,b)| start_position(a) == start_position(b))
                    && state.source.zones.get(z).is_some_and(|zone| zone_bsp(&zone.raw) == zone_bsp(&e.zones[z].raw)
                        && zone.positions == e.zones[z].positions)
            });
            if !include_source && unchanged { continue; }
            let Some(to) = agree(squad.starts.iter().map(|r| {
                (r[0x10..0x12] == [255, 255]).then(|| unique(start_position(r))).flatten()
            })) else { continue };
            if from == to { continue; }
            let at = squad.centre().unwrap_or_default();
            let best = owners.iter().enumerate().filter(|(_, b)| **b == Some(to))
                .min_by_key(|(index, _)| e.zones[*index].positions.iter().map(|p| {
                    let p = position_at(p);
                    (0..3).map(|k| (at[k] - p[k]).powi(2)).sum::<f32>().to_bits()
                }).min().unwrap_or(u32::MAX)).map_or(-1, |(j, _)| j as i16);
            add("squad.zone_bsp", squad.name(), from, to, Repair::Squad(i, best));
        }
        rows
    }

    /// The destination is part of the repair key. A squad repair itself
    /// only records the zone, and may even remove the zone entirely.
    pub(crate) fn problem_bsp(&self, row: &Problem) -> Option<u16> {
        if row.area != AREA { return None; }
        let mut key = row.field.as_deref()?.split(':');
        if key.next()?.parse::<u64>().ok()? != self.session.world_rev() { return None; }
        key.next()?.parse().ok()
    }

    pub(super) fn bsp_rows(&self) -> Vec<Problem> {
        self.bsp_repairs(false).into_iter().map(|(row, _)| row).collect()
    }

    pub(super) fn fix_bsps(&mut self, one: Option<String>) {
        let mut ops = Vec::new();
        let mut next = None;
        for (row, repair) in self.bsp_repairs(false) {
            if one.is_some() && row.field != one { continue; }
            match repair {
                Repair::Object(block, index, to) => ops.push(Op::Set(SetField {
                    block, index, field: "origin bsp", value: Value::Int(i64::from(to)),
                })),
                Repair::Zone(..) | Repair::Squad(..) => {
                    let Some(state) = self.session.encounters() else { continue };
                    let e = next.get_or_insert_with(|| state.now.clone());
                    match repair {
                        Repair::Zone(z, to) => {
                            e.zones[z].raw[0x24..0x26].copy_from_slice(&to.to_le_bytes());
                            for i in 0..e.zones[z].positions.len() {
                                let raw = &mut e.zones[z].positions[i];
                                let at = position_at(raw);
                                let cluster = self.session.collision().and_then(|l| l.cluster_in(to as usize, at));
                                raw[0x12..0x14].copy_from_slice(&cluster.unwrap_or(-1).to_le_bytes());
                                let on = self.session.pathfinding().and_then(|n| n.locate(at, Some(to as usize)));
                                if e.put_sector(z, i, on.as_ref()).is_err() {
                                    self.error("A firing position could not be linked to the ground.");
                                    return;
                                }
                            }
                        }
                        Repair::Squad(i, to) => e.squads[i].raw[0x38..0x3a].copy_from_slice(&to.to_le_bytes()),
                        _ => unreachable!(),
                    }
                }
            }
        }
        if let Some(e) = next { ops.push(Op::Encounters(Box::new(e))); }
        if !ops.is_empty() && self.session.apply(Command { label: "Fix structure assignments".into(), ops, merge: None }).is_err() {
            self.error("The level could not take the structure changes.");
        }
        let rows = self.bsp_rows();
        self.problems.replace_rows(AREA, rows);
    }

    pub(super) fn open_bsp_problem(&mut self, row: &Problem) {
        let Some((_, repair)) = self.bsp_repairs(false).into_iter().find(|(p, _)| p.field == row.field) else {
            self.info("The level has changed. Check again.");
            return;
        };
        if let Err(why) = self.go(Dest::Level) { self.error(why); return; }
        let target = match repair {
            Repair::Object(k, i, _) => {
                self.dispatch(Action::Select(Some((k, i))));
                self.dispatch(Action::FocusSelected);
                return;
            }
            Repair::Zone(z, _) => Target::Zone(z),
            Repair::Squad(i, _) => Target::Squad(i),
        };
        self.dispatch(Action::TakeTool(super::world_tool::WorldTool::Squad));
        self.dispatch(Action::Encounter(super::EncounterAction::Select(Some(target))));
        self.dispatch(Action::Encounter(super::EncounterAction::Frame(target)));
    }
}
