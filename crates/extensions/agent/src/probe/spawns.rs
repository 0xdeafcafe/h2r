//! Read the level's authored starts and sample the live collision world.
//! Uses the same read-only collision planner as `collision.trace`; no
//! players are placed and no objects are moved to take the samples.

use std::sync::Arc;

use agent_proto::{Boundary, Phase, RpcError, code, probe::method::SPAWNS};
use guest_layout::{GuestMemory, MemFault, object::ObjectType, points};
use map::scenario_layout::{self, BlockKind};
use runtime::Runtime;
use serde::Serialize;
use serde_json::{Value, json};
use sim_collision::{CollisionWorld, EPOCH, layout};
use sim_collision_bridge::queries::query;

use crate::{Access, Agent};

const MAX_STARTS: u32 = u16::MAX as u32;
const MAX_PAGE: u32 = 128;
// Same standing envelope as Studio's Map Review, in world units.
const HEIGHT: f32 = 0.7;
const RADIUS: f32 = 0.175;
const FLOOR_ABOVE: f32 = 0.2;
const FLOOR_BELOW: f32 = 10.0;
const SKIN: f32 = 0.02;
const DIAG: f32 = std::f32::consts::FRAC_1_SQRT_2;
const DIRECTIONS: [[f32; 2]; 8] = [
    [1.0, 0.0],
    [DIAG, DIAG],
    [0.0, 1.0],
    [-DIAG, DIAG],
    [-1.0, 0.0],
    [-DIAG, -DIAG],
    [0.0, -1.0],
    [DIAG, -DIAG],
];

// Structure, instances and solid level objects. Loose gear and players
// themselves should not block an authored start.
const fn object_flag(kind: ObjectType) -> u32 {
    1 << (4 + kind as u32)
}
const FLAGS: u32 = 1
    | 4
    | 8
    | object_flag(ObjectType::Vehicle)
    | object_flag(ObjectType::Scenery)
    | object_flag(ObjectType::Machine)
    | object_flag(ObjectType::Control)
    | object_flag(ObjectType::Crate);

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// Index in the underlying starting-locations block, including spares.
    #[serde(default)]
    offset: u32,
}

#[derive(Clone, Copy, Serialize)]
struct Start {
    index: u32,
    position: Option<[f32; 3]>,
    yaw: Option<f32>,
    bsp: Option<u16>,
}

#[derive(Clone, Copy, Serialize)]
struct Hit {
    position: [f32; 3],
    normal: [f32; 3],
}

#[derive(Serialize)]
struct Sample {
    #[serde(flatten)]
    start: Start,
    floor: Option<Hit>,
    overlap: Option<bool>,
    overlap_at: Option<[f32; 3]>,
    why: Option<String>,
}

fn unreadable(why: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, why)
}

fn fault(e: MemFault) -> RpcError {
    unreadable(format!(
        "cannot read player starting locations at {:#x}",
        e.addr
    ))
}

fn read_starts(m: &dyn GuestMemory, offset: u32) -> Result<(Vec<Start>, Option<u32>), RpcError> {
    let level = m.u32(points::SCENARIO.base).map_err(fault)?;
    if level == 0 {
        return Err(unreadable("no level is loaded"));
    }
    let block = scenario_layout::block(BlockKind::StartingLocations);
    let extent = level
        .checked_add(block.offset)
        .and_then(|at| at.checked_add(4))
        .ok_or_else(|| unreadable("invalid player starting locations address"))?;
    let count = m.u32(extent - 4).map_err(fault)?;
    let base = m.u32(extent).map_err(fault)?;
    if count > MAX_STARTS
        || (count != 0 && (base == 0 || base.checked_add(count * block.stride).is_none()))
    {
        return Err(unreadable("invalid player starting locations block extent"));
    }
    let end = offset.saturating_add(MAX_PAGE).min(count);
    let mut starts = Vec::new();
    for index in offset..end {
        let row = base + index * block.stride;
        // The game skips player type -1, including unused Forge kit rows.
        if m.u16(row + 0x2c).map_err(fault)? == u16::MAX {
            continue;
        }
        let position = m.vec3(row).map_err(fault)?;
        let yaw = m.f32(row + 0x0c).map_err(fault)?;
        let bsp = m.u16(row + 0x12).map_err(fault)? as i16;
        starts.push(Start {
            index,
            position: position.iter().all(|v| v.is_finite()).then_some(position),
            yaw: yaw.is_finite().then_some(yaw),
            bsp: u16::try_from(bsp).ok(),
        });
    }
    Ok((starts, (end < count).then_some(end)))
}

fn sample(
    start: Start,
    active_bsp: u16,
    mut cast: impl FnMut([f32; 3], [f32; 3]) -> Result<Option<Hit>, String>,
) -> Sample {
    let mut out = Sample {
        start,
        floor: None,
        overlap: None,
        overlap_at: None,
        why: None,
    };
    let Some([x, y, z]) = start.position else {
        out.why = Some("The starting location is not finite.".into());
        return out;
    };
    if let Some(bsp) = start.bsp
        && bsp != active_bsp
    {
        out.why = Some(format!(
            "The start is in BSP {bsp}. Active BSP is {active_bsp}."
        ));
        return out;
    }
    let floor = cast(
        [x, y, z + FLOOR_ABOVE],
        [0.0, 0.0, -(FLOOR_BELOW + FLOOR_ABOVE)],
    );
    out.floor = match floor {
        Ok(floor) => floor,
        Err(why) => {
            out.why = Some(why);
            return out;
        }
    };
    if let Some(floor) = out.floor
        && floor.position[2] > z + SKIN
    {
        out.overlap = Some(true);
        out.overlap_at = Some(floor.position);
        return out;
    }

    // Sample the capsule's axis up to full height, then the radial extent
    // of its straight-sided portion. Start clear of floor contact.
    let mut rays = Vec::with_capacity(1 + 3 * DIRECTIONS.len());
    rays.push(([x, y, z + SKIN], [0.0, 0.0, HEIGHT - SKIN]));
    for h in [RADIUS, HEIGHT / 2.0, HEIGHT - RADIUS] {
        for [dx, dy] in DIRECTIONS {
            rays.push((
                [x - dx * 0.001, y - dy * 0.001, z + h],
                [dx * RADIUS, dy * RADIUS, 0.0],
            ));
        }
    }
    for (from, delta) in rays {
        match cast(from, delta) {
            Ok(Some(hit)) => {
                out.overlap = Some(true);
                out.overlap_at = Some(hit.position);
                return out;
            }
            Ok(None) => {}
            Err(why) => {
                out.why.get_or_insert(why);
            }
        }
    }
    if out.why.is_none() {
        out.overlap = Some(false);
    }
    out
}

pub(crate) fn install(agent: &Agent, runtime: &Arc<Runtime>) {
    let runtime = Arc::downgrade(runtime);
    let world = CollisionWorld::new(&EPOCH);
    agent.refuse_while_loading(SPAWNS);
    agent.add_game_method(SPAWNS, Access::Read, move |value, ctx| {
        let p: Params = if value.is_null() {
            Params::default()
        } else {
            serde_json::from_value(value)
                .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{SPAWNS}: {e}")))?
        };
        if ctx.at.boundary != Boundary::Tick
            || !matches!(ctx.at.phase, Phase::Gameplay | Phase::Cinematic)
        {
            return Err(unreadable(
                "Player starting locations need a loaded level on a game tick.",
            ));
        }
        let rt = runtime
            .upgrade()
            .ok_or_else(|| unreadable("The game has shut down."))?;
        let mut mem = rt.memory();
        if mem.has_trap() {
            return Err(unreadable(
                "A guest memory trap prevents the collision samples.",
            ));
        }
        let bsp = GuestMemory::u16(&*mem, layout::BSP_INDEX).map_err(fault)? as i16;
        let bsp = u16::try_from(bsp).map_err(|_| unreadable("No collision BSP is loaded."))?;
        let (starts, next) = read_starts(&*mem, p.offset)?;
        let spawns: Vec<_> = starts
            .into_iter()
            .map(|start| {
                sample(start, bsp, |from, delta| {
                    let hit = query::trace(
                        &mut *mem,
                        &world,
                        from.map(f32::to_bits),
                        delta.map(f32::to_bits),
                        FLAGS,
                        [u32::MAX; 2],
                    )
                    .map_err(|why| {
                        format!("The collision query could not run ({}).", why.name())
                    })?;
                    let Some(plane) = hit.plane else {
                        return Ok(None);
                    };
                    let [nx, ny, nz, _] = plane.map(f32::from_bits);
                    Ok(Some(Hit {
                        position: hit.position.map(f32::from_bits),
                        normal: [nx, ny, nz],
                    }))
                })
            })
            .collect();
        Ok(json!({
            "at": ctx.at, "bsp": bsp, "spawns": spawns, "next": next,
            "floor_limit": FLOOR_BELOW, "height": HEIGHT, "radius": RADIUS,
        }))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn start(bsp: u16) -> Start {
        Start {
            index: 3,
            position: Some([1.0, 2.0, 0.0]),
            yaw: Some(0.0),
            bsp: Some(bsp),
        }
    }

    #[test]
    fn reads_authored_rows_and_skips_disabled_rows_without_renumbering() {
        let mut g = FakeGuest::new();
        let level = 0x2000;
        let base = 0x3000;
        g.put_u32(points::SCENARIO.base, level)
            .put_u32(level + 0x100, 2)
            .put_u32(level + 0x104, base)
            .put_u16(base + 0x2c, u16::MAX);
        g.map(base + 0x34, 0x34);
        g.put_f32(base + 0x34, 5.0)
            .put_f32(base + 0x34 + 0x0c, -1.25)
            .put_u16(base + 0x34 + 0x12, 4);
        let (rows, next) = read_starts(&g, 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(next.is_none());
        assert_eq!(rows[0].index, 1);
        assert_eq!(rows[0].position, Some([5.0, 0.0, 0.0]));
        assert_eq!(rows[0].yaw, Some(-1.25));
        assert_eq!(rows[0].bsp, Some(4));
    }

    #[test]
    fn floor_and_clearance_are_independent_observations() {
        let floor = Hit {
            position: [1.0, 2.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        };
        let observed = sample(
            start(0),
            0,
            |_, delta| Ok((delta[2] < 0.0).then_some(floor)),
        );
        assert_eq!(observed.floor.unwrap().position, floor.position);
        assert_eq!(observed.overlap, Some(false));

        let wall = Hit {
            position: [1.03, 2.0, 0.175],
            normal: [-1.0, 0.0, 0.0],
        };
        let blocked = sample(start(0), 0, |_, delta| Ok((delta[0] > 0.0).then_some(wall)));
        assert!(blocked.floor.is_none());
        assert_eq!(blocked.overlap, Some(true));
        assert_eq!(blocked.overlap_at, Some(wall.position));
    }

    #[test]
    fn reports_an_unmeasured_start_and_preserves_partial_evidence() {
        let remote = sample(start(1), 0, |_, _| {
            panic!("inactive BSP must not be sampled")
        });
        assert!(remote.floor.is_none() && remote.overlap.is_none());
        assert!(remote.why.unwrap().contains("Active BSP is 0."));
        let floor = Hit {
            position: [1.0, 2.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        };
        let partial = sample(start(0), 0, |_, delta| {
            if delta[2] < 0.0 {
                Ok(Some(floor))
            } else {
                Err("refused".into())
            }
        });
        assert!(partial.floor.is_some() && partial.overlap.is_none());
        assert_eq!(partial.why.as_deref(), Some("refused"));
    }
}
