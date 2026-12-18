//! The saddle has its own pair of native sectors. Its two terrain hits
//! are published together, independent of the mainland flight and road.
//! A 96 or 128 wu island adds a second pair at its camp, bound the same
//! way once the saddle is; a smaller island has no ground there.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Beach {
    pub surfaces: [u16; 2],
    pub sectors: [u16; 2],
    pub posts: [Point; 4],
    /// A peninsula: the island joins the mainland by a causeway, so a
    /// guard holds its island end from `incursion::CROSSING_POST`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub causeway: bool,
}

pub(super) fn bind(
    req: Request,
    lookout_cache: Option<Point>,
    pf: &PathfindingData,
    ground: &patches::Set,
    grids: &Terrain,
    hulls: &[Hull],
    names: &[&str],
) -> Result<Option<(Beach, [Floor; 2])>, String> {
    if lookout_cache.is_none() {
        return Ok(None);
    }
    let strip = incursion::beach(pf, req.index, req.y)?;
    let causeway = names.contains(&format!("live.{}.causeway:0", req.index).as_str());
    Ok(pair(req, strip, ground, grids, hulls).map(|(mut beach, floors)| {
        beach.causeway = causeway;
        (beach, floors)
    }))
}

/// The camp binds only beside a bound saddle, on the same checks.
pub(super) fn camp(
    req: Request,
    pf: &PathfindingData,
    ground: &patches::Set,
    grids: &Terrain,
    hulls: &[Hull],
) -> Result<Option<(Beach, [Floor; 2])>, String> {
    let strip = incursion::camp(pf, req.index, req.y)?;
    Ok(pair(req, strip, ground, grids, hulls))
}

fn pair(
    req: Request,
    strip: incursion::Beach,
    ground: &patches::Set,
    grids: &Terrain,
    hulls: &[Hull],
) -> Option<(Beach, [Floor; 2])> {
    let mut floors = [0, 1].map(|i| Floor {
        surface: strip.surfaces[i],
        quad: strip.quads[i],
        faces: Vec::new(),
    });
    for floor in &mut floors {
        let [start, _, end, _] = floor.quad;
        let [x, y, z] = start;
        let [col, row] = [x, y].map(|v| (v / 32.).floor() as i32);
        let id = format!("live.{}.ground.{col}.{row}", req.index);
        if !ground
            .get(&id)
            .is_some_and(|p| p.solid && p.grid.at == [col, row])
            || foundation(grids, start, end).is_err()
        {
            return None;
        }
        floor
            .faces
            .push((Source::Patch([col, row]), [0., 0., 1., z]));
    }

    // Cover the full width between the outer edges, including the portal.
    // Start at the floor itself: even a flush hull steals a terrain tie.
    let [x0, y0, z] = floors[0].quad[0];
    let [x1, y1, _] = floors[1].quad[2];
    let mid = (y0 + y1) * 0.5;
    if hulls
        .iter()
        .any(|h| incursion::intersects(&h.planes, [x0, mid, z], [x1, mid, z], 0., 1.72, mid - y0))
    {
        return None;
    }
    for (i, p) in strip.posts.into_iter().enumerate() {
        let [x, y, z] = p;
        let hit = live_floor::nearest(Some(hulls), Some(grids), [x, y, z + 0.5], [0., 0., -1.], 1.);
        if !hit.is_some_and(|hit| floors[i % 2].matches(hit, p)) {
            return None;
        }
    }
    let beach = Beach {
        surfaces: strip.surfaces,
        sectors: strip.sectors,
        posts: strip.posts,
        causeway: false,
    };
    Some((beach, floors))
}
