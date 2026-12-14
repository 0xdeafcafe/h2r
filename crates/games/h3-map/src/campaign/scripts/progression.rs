//! Index the mission startup threads and the independent zone switching
//! mechanisms. A script site is a source reference, not an execution trace.
use super::{Expr, Kind, Mission, Program, Result, fields, invalid};
use crate::{H3Map, campaign::Zone};
use std::io::{Read, Seek};

/// A call in a script. Use the script's root to inspect enclosing branches.
#[derive(Debug)]
pub struct ScriptSite<'a> {
    /// Scenario script index.
    pub script: usize,
    /// Source call including every argument.
    pub call: &'a Expr,
}

/// Consecutive top-level waits and the actions before the next wait.
/// Stages within one startup are ordered. Woken scripts run independently.
#[derive(Debug)]
pub struct EncounterStage<'a> {
    /// Index of the startup script in the program.
    pub startup: usize,
    /// Complete sleep_until calls, including compound tests, intervals and
    /// optional timeouts. Multiple waits must be passed in sequence.
    pub waits: &'a [Expr],
    /// Trigger-volume operands in the waits, in source order. These are
    /// references, not a list of sufficient conditions for advancing.
    pub volumes: Vec<usize>,
    /// Complete statements, preserving insertion checks and side effects.
    pub actions: &'a [Expr],
    /// Potential wake targets in source order, including conditional or
    /// background wakes. Each index addresses the original program.
    pub wakes: Vec<usize>,
}

/// One scenario switch row. Several rows may share a volume name.
#[derive(Debug)]
pub struct ZoneTrigger {
    /// Trigger-volume index.
    pub volume: usize,
    /// String ID addressed by zone_set_trigger_volume_enable.
    pub name_id: u32,
    /// Zone to prepare on entry, if any.
    pub begin: Option<usize>,
    /// Zone to activate on entry, if any.
    pub commit: Option<usize>,
    /// Whether vehicles follow the switch.
    pub teleport_vehicles: bool,
}

/// Zone actions in script code, independent of automatic trigger entry.
#[derive(Debug, PartialEq, Eq)]
pub enum ZoneAction {
    /// Prepare the given scenario zone.
    Prepare(usize),
    /// Switch to the given scenario zone.
    Switch(usize),
    /// Enable or disable every switch row with this volume string ID.
    Enable {
        /// Source string ID, not a volume index.
        name_id: u32,
        /// Authored boolean.
        enabled: bool,
    },
}

/// Encounter scheduling and zone-change sources for a campaign scenario.
#[derive(Debug)]
pub struct MissionRoute<'a> {
    /// Startup scripts in table order, including cinematic-only scenarios.
    pub startup: Vec<usize>,
    /// Direct encounter stages grouped by startup. Does not include setup
    /// preceding the first gate, or waits inside called scripts.
    pub stages: Vec<EncounterStage<'a>>,
    /// Automatic switch rows in scenario order.
    pub triggers: Vec<ZoneTrigger>,
    /// All scripted changes in script table and expression order, including
    /// alternate insertions and branches which might never execute.
    pub zones: Vec<(ScriptSite<'a>, ZoneAction)>,
    /// All game_won calls, without inferring that they are reachable.
    pub completion: Vec<ScriptSite<'a>>,
}

fn builtin(e: &Expr, name: &str) -> bool {
    e.kind == Kind::Builtin && e.name.as_deref() == Some(name)
}

fn stages<'a, 'm>(
    startup: usize,
    body: &'a [Expr],
    volume_name: impl Fn(usize) -> Option<&'m str>,
) -> Result<Vec<EncounterStage<'a>>> {
    let mut stages = Vec::new();
    let is_wait = |e: &Expr| builtin(e, "sleep_until");
    let mut rest = &body[body.iter().take_while(|e| !is_wait(e)).count()..];
    while !rest.is_empty() {
        let (waits, after) = rest.split_at(rest.iter().take_while(|e| is_wait(e)).count());
        let (actions, next) = after.split_at(after.iter().take_while(|e| !is_wait(e)).count());
        let mut volumes = Vec::new();
        for wait in waits {
            if !(1..=3).contains(&wait.args.len()) || wait.args[0].ty != "boolean" {
                return Err(invalid(format!("bad startup wait at {:?}", wait.id)));
            }
            for arg in wait.walk().filter(|e| e.ty == "trigger_volume") {
                if let Kind::Literal(raw) = arg.kind {
                    let i = (raw >> 16) as usize;
                    if arg.name.is_none() || arg.name.as_deref() != volume_name(i) {
                        return Err(invalid(format!("trigger_volume[{i}] at {:?}", arg.id)));
                    }
                    volumes.push(i);
                }
            }
        }
        let mut wakes = Vec::new();
        for call in actions
            .iter()
            .flat_map(Expr::walk)
            .filter(|e| builtin(e, "wake"))
        {
            let [
                Expr {
                    kind: Kind::Script(target),
                    ..
                },
            ] = call.args.as_slice()
            else {
                return Err(invalid(format!("invalid wake at {:?}", call.id)));
            };
            wakes.push(*target);
        }
        stages.push(EncounterStage {
            startup,
            waits,
            volumes,
            actions,
            wakes,
        });
        rest = next;
    }
    Ok(stages)
}

fn zone_action(
    call: &Expr,
    zones: &[Zone],
    triggers: &[ZoneTrigger],
) -> Result<Option<ZoneAction>> {
    let bad = || invalid(format!("bad zone operand at {:?}", call.id));
    if builtin(call, "switch_zone_set") || builtin(call, "prepare_to_switch_to_zone_set") {
        let [
            Expr {
                ty: "zone_set",
                kind: Kind::Literal(raw),
                name: Some(name),
                ..
            },
        ] = call.args.as_slice()
        else {
            return Err(bad());
        };
        let index = (raw >> 16) as usize;
        if zones.get(index).map(|z| &z.name) != Some(name) {
            return Err(bad());
        }
        return Ok(Some(if builtin(call, "switch_zone_set") {
            ZoneAction::Switch(index)
        } else {
            ZoneAction::Prepare(index)
        }));
    }
    if builtin(call, "zone_set_trigger_volume_enable") {
        let [
            Expr {
                ty: "string_id",
                kind: Kind::Literal(name_id),
                ..
            },
            Expr {
                ty: "boolean",
                kind: Kind::Literal(flag),
                ..
            },
        ] = call.args.as_slice()
        else {
            return Err(bad());
        };
        if !triggers.iter().any(|row| row.name_id == *name_id) || flag >> 24 > 1 {
            return Err(bad());
        }
        return Ok(Some(ZoneAction::Enable {
            name_id: *name_id,
            enabled: flag >> 24 != 0,
        }));
    }
    Ok(None)
}

impl Program {
    /// Bind the program to the same source map and mission used to read it.
    /// No script evaluation or mission-specific name conventions are needed.
    pub fn mission_route<'a, R: Read + Seek>(
        &'a self,
        map: &H3Map<R>,
        mission: &Mission,
    ) -> Result<MissionRoute<'a>> {
        let scenario = fields(&mission.scenario.root);
        let volumes = scenario.block("trigger_volumes")?;
        let mut triggers = Vec::new();
        for row in scenario.block("zone_set_switch_trigger_volumes")? {
            super::super::validate_switch(row, mission.zones.len(), volumes.len())?;
            let f = fields(row);
            let volume = f.int("trigger_volume_index")? as usize;
            triggers.push(ZoneTrigger {
                volume,
                name_id: fields(&volumes[volume]).u32("name")?,
                begin: usize::try_from(f.int("begin_zone_set_index")?).ok(),
                commit: usize::try_from(f.int("commit_zone_set_index")?).ok(),
                teleport_vehicles: f.u32("flags")? & 1 != 0,
            });
        }
        let mut startup = Vec::new();
        let mut route = Vec::new();
        let mut zones = Vec::new();
        let mut completion = Vec::new();
        for (script, def) in self.scripts.iter().enumerate() {
            if def.schedule == Some("startup") {
                startup.push(script);
                if builtin(&def.root, "begin") {
                    route.extend(stages(script, &def.root.args, |i| {
                        map.string_id(volumes.get(i)?.int("name")? as u32)
                    })?);
                }
            }
            for call in def.root.walk().filter(|e| e.kind == Kind::Builtin) {
                if builtin(call, "game_won") {
                    completion.push(ScriptSite { script, call });
                } else if let Some(action) = zone_action(call, &mission.zones, &triggers)? {
                    zones.push((ScriptSite { script, call }, action));
                }
            }
        }
        Ok(MissionRoute {
            startup,
            stages: route,
            triggers,
            zones,
            completion,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagId;

    fn call(name: &str, args: Vec<Expr>) -> Expr {
        Expr {
            id: TagId(0),
            line: 0,
            opcode: 0,
            ty: "boolean",
            name: Some(name.to_owned()),
            kind: Kind::Builtin,
            args,
        }
    }

    fn literal(ty: &'static str, name: &str, word: u32) -> Expr {
        Expr {
            ty,
            kind: Kind::Literal(word),
            ..call(name, vec![])
        }
    }

    #[test]
    fn startup_gates_keep_parallel_wakes_timeouts_and_branches() {
        let wake = |target| {
            call(
                "wake",
                vec![Expr {
                    kind: Kind::Script(target),
                    ..call("worker", vec![])
                }],
            )
        };
        let wait = || {
            call(
                "sleep_until",
                vec![call(
                    "or",
                    vec![
                        call(
                            "volume_test_players",
                            vec![literal("trigger_volume", "gate", 0x1ffff)],
                        ),
                        call("ready", vec![]),
                    ],
                )],
            )
        };
        let body = [
            wake(1),
            wait(),
            call(
                "sleep_until",
                vec![
                    call("done", vec![]),
                    literal("short", "", 0x1ffff),
                    literal("long", "", 90),
                ],
            ),
            call(
                "if",
                vec![
                    call("enabled", vec![]),
                    call("begin", vec![wake(2), wake(3)]),
                ],
            ),
            wait(),
            wake(4),
        ];
        let route = stages(0, &body, |i| (i == 1).then_some("gate")).unwrap();
        assert_eq!(route.len(), 2);
        assert_eq!(route[0].waits.len(), 2);
        assert_eq!(route[0].waits[1].args[2].kind, Kind::Literal(90));
        assert_eq!(route[0].volumes, [1]);
        assert_eq!(route[0].wakes, [2, 3]);
        assert!(builtin(&route[0].actions[0], "if"));
        assert_eq!(route[1].wakes, [4]);
        assert!(stages(0, &body, |_| Some("other")).is_err());
        assert!(stages(0, &body, |_| None).is_err());
    }

    #[test]
    fn zone_commands_bind_by_typed_zone_or_volume_name_id() {
        let zones = [Zone {
            name: "landing".to_owned(),
            mask: 3,
        }];
        let switch = |word| {
            call(
                "switch_zone_set",
                vec![literal("zone_set", "landing", word)],
            )
        };
        assert_eq!(
            zone_action(&switch(0xffff), &zones, &[]).unwrap(),
            Some(ZoneAction::Switch(0))
        );
        assert!(zone_action(&switch(0x1ffff), &zones, &[]).is_err());
        let row = ZoneTrigger {
            volume: 3,
            name_id: 42,
            begin: Some(0),
            commit: None,
            teleport_vehicles: false,
        };
        let enable = |id| {
            call(
                "zone_set_trigger_volume_enable",
                vec![
                    literal("string_id", "entry", id),
                    literal("boolean", "", 0xffffff),
                ],
            )
        };
        assert!(zone_action(&enable(3), &zones, std::slice::from_ref(&row)).is_err());
        assert_eq!(
            zone_action(&enable(42), &zones, &[row]).unwrap(),
            Some(ZoneAction::Enable {
                name_id: 42,
                enabled: false
            })
        );
    }

    #[test]
    #[ignore = "reads all eleven campaign maps on the Halo 3 disc ($H3_ISO)"]
    fn disc_campaign_routes() {
        // Map id, stages, waits, potential wakes, zone triggers, switches,
        // preparations and enable/disable commands. Cinematic maps have no
        // direct startup gates but still have a zone switch and game_won.
        let expected = [
            (3005, [0, 0, 0, 0, 1, 0, 0]),
            (3010, [8, 8, 8, 25, 10, 2, 12]),
            (3020, [14, 14, 14, 27, 13, 0, 59]),
            (3030, [10, 10, 10, 14, 16, 0, 4]),
            (3040, [10, 10, 10, 13, 17, 1, 16]),
            (3050, [6, 6, 6, 28, 10, 0, 14]),
            (3070, [18, 19, 25, 25, 7, 3, 24]),
            (3100, [12, 12, 12, 29, 30, 2, 33]),
            (3110, [14, 14, 14, 17, 17, 0, 40]),
            (3120, [9, 9, 10, 17, 5, 0, 9]),
            (3130, [0, 0, 0, 0, 2, 0, 0]),
        ];
        let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 Xbox 360 disc");
        let entries = crate::campaign::inventory(image()).unwrap();
        assert_eq!(entries.len(), expected.len());
        for (entry, (id, counts)) in entries.iter().zip(expected) {
            assert_eq!(entry.info.map_id, id);
            let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
            let mission = crate::campaign::read_mission(&mut set.main, entry).unwrap();
            let program = Program::read(&mission.scenario.root).unwrap();
            let route = program.mission_route(&set.main, &mission).unwrap();
            let mut found = [route.stages.len(), 0, 0, route.triggers.len(), 0, 0, 0];
            for stage in &route.stages {
                found[1] += stage.waits.len();
                found[2] += stage.wakes.len();
            }
            for (_, command) in &route.zones {
                found[match command {
                    ZoneAction::Switch(_) => 4,
                    ZoneAction::Prepare(_) => 5,
                    ZoneAction::Enable { .. } => 6,
                }] += 1;
            }
            assert_eq!(found, counts, "{}", entry.info.scenario);
            assert_eq!(route.startup.len(), 2);
            assert_eq!(route.completion.len(), 1);
            if id == 3010 {
                let target = |i: usize| &program.scripts[route.stages[i].wakes[0]].name;
                assert_eq!(target(0), "enc_chief_crater");
                assert_eq!(target(7), "enc_dam");
                assert_eq!(route.triggers[0].begin, Some(2));
                assert_eq!(route.triggers[1].commit, Some(2));
            }
        }
    }
}
