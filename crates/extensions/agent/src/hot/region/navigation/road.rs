//! The shared level sill of two neighbouring Incursion sections. The two
//! collision records exist in the starter, but a cast cannot find either
//! until both measured halves are resident and the passage is open.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Join {
    pub index: u8,
    pub bsp_index: i16,
    pub seam: Point,
    pub west: Point,
    pub east: Point,
    pub surfaces: [u16; 2],
    pub sectors: [u16; 2],
}

const GATES: [&str; 5] = ["door.left", "door.right", "web.0", "web.1", "web.2"];

fn column(quad: Quad) -> i32 {
    (quad[0][0] / 32.).floor() as i32
}

pub(super) fn candidate(changes: &Changes) -> bool {
    (1..=incursion::JOINS).any(|index| {
        let west = index - 1;
        if GATES.iter().any(|part| {
            let gate = format!("live.{west}.{part}:0");
            changes.remove_instances.iter().any(|id| *id == gate)
        }) {
            return true;
        }
        let Ok(quads) = incursion::join_quads(index) else {
            return false;
        };
        quads.into_iter().enumerate().any(|(side, quad)| {
            let slot = west + side as u8;
            let x = column(quad);
            changes.patches.iter().any(|p| {
                let [col, row] = p.grid.at;
                col == x
                    && matches!(row, -1 | 0)
                    && p.solid
                    && p.id == format!("live.{slot}.ground.{col}.{row}")
            })
        })
    })
}

pub(super) fn resident(ground: &patches::Set, index: u8) -> bool {
    let prefix = format!("live.{index}.ground.");
    ground.iter().any(|p| p.id.starts_with(&prefix))
}

fn sealed(built: &instances::Set, west: u8) -> bool {
    GATES
        .iter()
        .any(|part| built.get(&format!("live.{west}.{part}:0")).is_some())
}

fn support(grid: &sim_collision::patches::Grid, quad: Quad, bridge: bool) -> Result<(), String> {
    let [x, y] = grid.at.map(|n| n * 64);
    let [[x0, y0, z], _, [x1, y1, _], _] = quad;
    let cols = (2. * x0) as i32 - x..(2. * x1) as i32 - x;
    let rows = ((2. * y0) as i32 - y).max(0)..((2. * y1) as i32 - y).min(64);
    for c in cols {
        for r in rows.clone() {
            let (c, r) = (c as usize, r as usize);
            if grid.hole(c, r) && bridge {
                continue;
            }
            // A bridge can span a cut, but terrain must never rise through
            // the walking face. A bare road needs every vertex at grade.
            if grid.hole(c, r)
                || grid
                    .triangles(c, r)
                    .iter()
                    .flatten()
                    .any(|p| p[2] > z || (!bridge && p[2] != z))
            {
                return Err(format!(
                    "unsupported road join at {:?} cell {c},{r}",
                    grid.at
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn bind(
    index: u8,
    was_open: bool,
    loaded: &Loaded,
    ground: &patches::Set,
    built: &instances::Set,
    grids: &Terrain,
    hulls: &[Hull],
    names: &[&str],
) -> Result<Option<(Join, [Floor; 2])>, String> {
    let west = index - 1;
    if !resident(ground, west) || !resident(ground, index) {
        return Ok(None);
    }
    if sealed(built, west) {
        return if was_open {
            Err(format!("road join {index} resealed"))
        } else {
            Ok(None)
        };
    }
    // Both halves can arrive a patch at a time. An unrelated obstacle
    // outside a partially published site cannot veto its first patches.
    let mut support_patches = Vec::with_capacity(4);
    for (side, quad) in incursion::join_quads(index)?.into_iter().enumerate() {
        let slot = west + side as u8;
        let x = column(quad);
        for row in [-1, 0] {
            let id = format!("live.{slot}.ground.{x}.{row}");
            let Some(patch) = ground.get(&id).filter(|p| p.solid && p.grid.at == [x, row]) else {
                return if was_open {
                    Err(format!("open road join requires {id}"))
                } else {
                    Ok(None)
                };
            };
            support_patches.push((side, &patch.grid));
        }
    }
    let link = incursion::join(&loaded.pf, index)?;
    let mut floors = [0, 1].map(|i| Floor {
        surface: link.surfaces[i],
        quad: link.quads[i],
        faces: Vec::new(),
    });
    let x = link.quads[1][0][0];
    let deck = format!("live.{west}.bridge.deck.7:0");
    let approach = format!("live.{west}.bridge.deck.6:0");
    let start = [x - 8., 0., 4.];
    let end = [x + 8., 0., 4.];
    for (i, hull) in hulls.iter().enumerate() {
        // Sweep the complete strip. Even a plate too low for the usual
        // toe clearance could steal a live hit between witness rays.
        if incursion::intersects(&hull.planes, start, end, EPS, 1.72, 1.) {
            return Err(format!("{} blocks road join {index}", names[i]));
        }
        if names[i] == deck
            && let Some(plane) = top(hull, &floors[0].quad)
        {
            floors[0].faces.push((Source::Hull(i), plane));
        }
    }
    let bridge = !floors[0].faces.is_empty();
    if bridge {
        // The middle and last spans meet exactly at x - 8. The earlier
        // hull wins ties there. It may supply that shared edge only after
        // the final span independently supports the entire west sector.
        let [a, _, _, b] = floors[0].quad;
        for (i, hull) in hulls.iter().enumerate() {
            if names[i] == approach
                && let Some(plane) = top(hull, &[a, a, b, b])
            {
                floors[0].faces.push((Source::Hull(i), plane));
            }
        }
    }
    for (side, grid) in support_patches {
        let floor = &mut floors[side];
        support(grid, floor.quad, side == 0 && bridge)?;
        floor.faces.push((Source::Patch(grid.at), [0., 0., 1., 4.]));
    }
    let witness = |x: f32, y: f32, floors: &[Floor]| -> Result<Point, String> {
        let hit = live_floor::nearest(Some(hulls), Some(grids), [x, y, 4.5], [0., 0., -1.], 1.)
            .ok_or("missing road join hit")?;
        let point = [x, y, 4.5 - hit.1.fraction];
        if !floors.iter().any(|floor| floor.matches(hit, point)) {
            return Err(format!("unbound road join hit at {point:?}"));
        }
        Ok(point)
    };
    for y in [-0.75, 0., 0.75] {
        witness(x - 8., y, &floors[..1])?;
        witness(x + 8., y, &floors[1..])?;
    }
    for y in [-0.75, 0.75] {
        witness(x - 4., y, &floors[..1])?;
        witness(x, y, &floors)?;
        witness(x + 4., y, &floors[1..])?;
    }
    let join = Join {
        index,
        bsp_index: loaded.bsp_index,
        west: witness(x - 4., 0., &floors[..1])?,
        east: witness(x + 4., 0., &floors[1..])?,
        seam: witness(x, 0., &floors)?,
        surfaces: link.surfaces,
        sectors: link.sectors,
    };
    Ok(Some((join, floors)))
}
