//! Bind insertion zero to the source scripts that select geometry and place
//! players. Other insertions and later teleports stay in the source program.
use super::scripts::{Expr, Kind, Program, ZoneAction};
use super::{
    Error, FourCc, H3Map, Mission, Opening, PlayerStart, Result, Struct, components, fields,
};
use std::io::{Read, Seek};

// Some insertions wake a separate cinematic script for the teleports. The
// Covenant switches zones in intro_start, not in ins_beach. Keep the script
// names here and resolve indices, masks, positions and angles from the map.
fn binding(stem: &str) -> Option<(i64, &'static str, Option<&'static str>)> {
    Some(match stem {
        "010_jungle" => (3010, "ins_chief_crater", Some("ins_chief_crater")),
        "020_base" => (3020, "ins_command_center_start", Some("cin_base_insertion")),
        "030_outskirts" => (3030, "ins_elevator", None),
        "040_voi" => (3040, "ins_intro", None),
        "050_floodvoi" => (3050, "ins_workertown", Some("ins_workertown")),
        "070_waste" => (3070, "ins_landing_zone", None),
        "100_citadel" => (3100, "intro_start", Some("beach_pelican_setup")),
        "110_hc" => (3110, "ins_intro_halls", Some("ins_intro_halls")),
        "120_halo" => (3120, "ins_crash_site", Some("cin_halo_intro")),
        _ => return None,
    })
}

/// Whether a canonical map stem has a player insertion. The campaign
/// manifest also includes two levels that hold only a film
/// ([`super::cutscene_level`]).
pub fn playable_mission(stem: &str) -> bool {
    binding(stem).is_some()
}

fn one<T>(mut values: impl Iterator<Item = T>, what: &str) -> Result<T> {
    match (values.next(), values.next()) {
        (Some(v), None) => Ok(v),
        _ => Err(Error::Invalid(format!("expected exactly one {what}"))),
    }
}

fn script(program: &Program, name: &str) -> Result<usize> {
    one(
        program
            .scripts
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s.name == name).then_some(i)),
        name,
    )
}

fn player_call<'a>(root: &'a Expr, name: &str, player: &str) -> impl Iterator<Item = &'a Expr> {
    root.walk().filter(move |e| {
        e.kind == Kind::Builtin
            && e.name.as_deref() == Some(name)
            && e.args.first().is_some_and(|arg| {
                matches!(arg.kind, Kind::Call(_))
                    && arg.args.is_empty()
                    && arg.name.as_deref() == Some(player)
            })
    })
}

fn index<'a>(call: &'a Expr, ty: &str) -> Result<(usize, &'a str)> {
    match call.args.get(1) {
        Some(Expr {
            ty: kind,
            name: Some(name),
            kind: Kind::Literal(word),
            ..
        }) if *kind == ty => Ok(((word >> 16) as usize, name)),
        _ => Err(Error::Invalid(format!(
            "expected {ty} literal at {:?}",
            call.id
        ))),
    }
}

fn pitch(root: &Expr) -> Result<i16> {
    let mut shared = None;
    for i in 0..4 {
        let name = format!("player{i}_set_pitch");
        let mut calls = root.walk().filter(|e| e.name.as_deref() == Some(&name));
        let angle = match (calls.next(), calls.next()) {
            (None, None) => None,
            (Some(call), None) => {
                let Some(Expr {
                    ty: "real",
                    kind: Kind::Literal(word),
                    ..
                }) = call.args.first()
                else {
                    return Err(Error::Invalid(format!("expected literal pitch for {name}")));
                };
                let value = f32::from_bits(*word);
                if value != f32::from(value as i16) {
                    return Err(Error::Invalid(format!("invalid pitch {value} for {name}")));
                }
                Some(value as i16)
            }
            _ => return Err(Error::Invalid(format!("multiple {name} calls"))),
        };
        if shared.replace(angle).is_some_and(|old| old != angle) {
            return Err(Error::Invalid("inconsistent player pitch setters".into()));
        }
    }
    Ok(shared.flatten().unwrap_or_default())
}

fn profiles(scenario: &Struct, root: &Expr) -> Result<(usize, usize)> {
    let rows = fields(scenario).block("player_starting_profile")?;
    if rows.is_empty() {
        return Err(Error::Invalid("missing initial player profile".into()));
    }
    // Without a script override the initial profile is the first scenario
    // row. Storm and Covenant also distinguish the Chief's co-op profile.
    let coop = rows
        .iter()
        .position(|r| r.text("name").as_deref() == Some("chief_coop_initial"));
    let mut overrides = player_call(root, "unit_add_equipment", "player0").peekable();
    if overrides.peek().is_none() {
        return Ok((0, coop.unwrap_or(0)));
    }
    let mut solo = None;
    let mut paired = None;
    for call in overrides {
        let (i, name) = index(call, "starting_profile")?;
        let target = match name {
            "chief_initial" => &mut solo,
            "chief_coop_initial" => &mut paired,
            _ => return Err(Error::Invalid(format!("unexpected initial profile {name}"))),
        };
        if rows.get(i).and_then(|r| r.text("name")).as_deref() != Some(name)
            || target.replace(i).is_some()
        {
            return Err(Error::Invalid(format!("invalid profile {i} for {name}")));
        }
    }
    solo.zip(paired)
        .ok_or_else(|| Error::Invalid("incomplete initial profile pair".into()))
}

/// Resolve the first player insertion using source zone switches and
/// teleport operands. Vehicle introductions retain pre-boarding positions.
/// A start does not imply boarding, a ground contact or cinematic playback.
pub fn mission_opening<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Opening> {
    let stem = map.header().name.as_str();
    let (id, entry, teleport) = binding(stem)
        .ok_or_else(|| Error::Unsupported(format!("{stem} has no playable campaign insertion")))?;
    if stem == "010_jungle" {
        return super::sierra_117_opening(map, mission);
    }
    let s = fields(&mission.scenario.root);
    if map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id || s.int("map_id")? != id
    {
        return Err(Error::Invalid(format!(
            "{stem} does not match its source scenario"
        )));
    }
    let program = Program::read(s.s)?;
    let owner = script(&program, entry)?;
    let root = &program.scripts[owner].root;
    let route = program.mission_route(map, mission)?;
    let mut switches = route
        .zones
        .iter()
        .filter_map(|(site, action)| match action {
            ZoneAction::Switch(i) if site.script == owner => Some(*i),
            _ => None,
        });
    let zone_index = if stem == "070_waste" {
        // The Ark has no initial switch. Only one zone includes cinematic 0.
        if switches.next().is_some() {
            return Err(Error::Invalid("unexpected landing zone switch".into()));
        }
        let mut zones = Vec::new();
        for (i, row) in s.block("zone_sets")?.iter().enumerate() {
            if fields(row).u32("cinematic_zones")? & 1 != 0 {
                zones.push(i);
            }
        }
        one(zones.into_iter(), "zone containing the opening cinematic")?
    } else {
        one(switches, &format!("zone switch in {entry}"))?
    };
    let members = mission.zone_members(zone_index)?;
    let teleports = teleport.map(|name| script(&program, name)).transpose()?;
    let mut starts = Vec::new();
    for (slot, row) in s.block("player_starting_locations")?.iter().enumerate() {
        let bsp_index = fields(row).int("bsp_index")? as usize;
        if !members.iter().any(|m| m.bsp_index == bsp_index) {
            return Err(Error::Invalid(format!(
                "player{slot} starts in inactive BSP {bsp_index}"
            )));
        }
        let (flag_index, pose) = if let Some(i) = teleports {
            let player = format!("player{slot}");
            let call = one(
                player_call(&program.scripts[i].root, "object_teleport", &player),
                &format!("{player} teleport"),
            )?;
            let (flag_index, name) = index(call, "cutscene_flag")?;
            let flag = s
                .block("cutscene_flags")?
                .get(flag_index)
                .ok_or_else(|| Error::Invalid(format!("no flag {flag_index} for {player}")))?;
            if map.string_id(fields(flag).u32("name")?) != Some(name) {
                return Err(Error::Invalid(format!(
                    "flag {flag_index} does not name {name}"
                )));
            }
            (flag_index, flag)
        } else {
            (PlayerStart::NO_FLAG, row)
        };
        starts.push(PlayerStart {
            player_type: fields(row).int("campaign_player_type")? as u16,
            bsp_index,
            flag_index,
            position: components(pose, "position")?,
            facing: components(pose, "facing")?,
        });
    }
    let (solo_profile, coop_profile) = profiles(s.s, root)?;
    Ok(Opening {
        zone_index,
        members,
        starts: starts
            .try_into()
            .map_err(|_| Error::Invalid(format!("expected four {stem} starts")))?,
        solo_profile,
        coop_profile,
        script_pitch: pitch(root)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{campaign, disc};

    #[test]
    fn cinematic_maps_and_multiplayer_have_no_player_insertion() {
        for stem in ["005_intro", "130_epilogue", "guardian", "unknown"] {
            assert!(!playable_mission(stem));
        }
    }

    #[test]
    #[ignore = "reads the Halo 3 campaign disc ($H3_ISO)"]
    fn disc_mission_openings() {
        let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 disc");
        let entries = campaign::inventory(image()).unwrap();
        let raw = [PlayerStart::NO_FLAG; 4];
        let expected = [
            ("010_jungle", 1, 0x3, [9, 10, 11, 12], 11, -16),
            ("020_base", 0, 0x121, [49, 6, 7, 8], 0, 0),
            ("030_outskirts", 0, 0x3, raw, 0, -5),
            ("040_voi", 0, 0x1, raw, 4, 0),
            ("050_floodvoi", 0, 0x1, [0, 1, 2, 3], 6, 3),
            ("070_waste", 0, 0x1001, raw, 0, 0),
            ("100_citadel", 1, 0x7, [95, 96, 97, 98], 4, 0),
            ("110_hc", 0, 0xa1, [0, 1, 2, 3], 0, -16),
            ("120_halo", 0, 0x7, [46, 47, 48, 49], 0, 0),
        ];
        let playable: Vec<_> = entries
            .iter()
            .filter(|e| playable_mission(&e.info.scenario))
            .collect();
        assert_eq!(playable.len(), expected.len());
        for (entry, (stem, zone, mask, flags, coop, pitch)) in playable.into_iter().zip(expected) {
            assert_eq!(entry.info.scenario, stem);
            let mut set = disc::open_set(|| Ok(image()), stem).unwrap();
            let mission = campaign::read_mission(&mut set.main, entry).unwrap();
            let opening =
                mission_opening(&set.main, &mission).unwrap_or_else(|e| panic!("{stem}: {e}"));
            assert_eq!(opening.zone_index, zone, "{stem}");
            assert_eq!(mission.zones[zone].mask, mask, "{stem}");
            assert_eq!(
                opening.members,
                mission.zone_members(zone).unwrap(),
                "{stem}"
            );
            assert_eq!(
                (
                    opening.solo_profile,
                    opening.coop_profile,
                    opening.script_pitch
                ),
                (0, coop, pitch),
                "{stem}"
            );
            let s = &mission.scenario.root;
            for (slot, start) in opening.starts.iter().enumerate() {
                assert_eq!(start.flag_index, flags[slot], "{stem} player {slot}");
                let row = &s.block("player_starting_locations").unwrap()[slot];
                assert_eq!(
                    start.player_type,
                    row.int("campaign_player_type").unwrap() as u16
                );
                assert_eq!(start.bsp_index, 0);
                // Sierra's flag and start share a position, but its start
                // preserves a distinct authored pitch.
                let pose = if flags == raw || stem == "010_jungle" {
                    row
                } else {
                    &s.block("cutscene_flags").unwrap()[flags[slot]]
                };
                assert_eq!(start.position, components::<3>(pose, "position").unwrap());
                assert_eq!(start.facing, components::<2>(pose, "facing").unwrap());
            }
        }
    }
}
