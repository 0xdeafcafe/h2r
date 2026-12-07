//! `render.sun_tiles`' source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.sun_tiles"): the object-shadow stage's last plan
//! (`native_render::sun_tap`) as the agent's answer, and for `png` the
//! atlas regions the next walking frame reads back.

use crate::render_agent::{SunTilePng, SunTilesSource};
use agent_proto_render::{RenderSunTile, RenderSunTiles, SunTileMesh};
use native_render::sun_tap::{self, MeshFacts, Snapshot, TileFacts};

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_sun_tiles_source(SunTilesSource { tiles, arm_png, take_png });
}

fn tiles() -> Result<RenderSunTiles, String> {
    // The stage measures the casters' meshes only for a while after a
    // request: this one's answer has them from the next plan on.
    sun_tap::ask();
    let last = sun_tap::last().ok_or("no object shadow has been planned yet: no caster has a tile in any frame so far")?;
    Ok(answer(&last))
}

fn arm_png() -> Result<u64, String> {
    Ok(sun_tap::arm_png())
}

fn take_png(seq: u64) -> Option<Result<Vec<SunTilePng>, String>> {
    sun_tap::take_png(seq).map(|r| {
        r.map(|tiles| tiles.into_iter().map(|t| SunTilePng { id: t.id, size: t.size, gray: t.gray }).collect())
    })
}

fn mesh(m: &MeshFacts) -> SunTileMesh {
    SunTileMesh {
        triangles: m.triangles,
        bounds: m.bounds,
        longest_edge: m.longest_edge,
        far_vertices: m.far_vertices,
        dropped_far_triangles: m.dropped_far_triangles,
    }
}

fn tile(t: &TileFacts) -> RenderSunTile {
    RenderSunTile {
        id: t.id,
        handle: format!("{:#010x}", t.handle),
        definition: format!("{:#010x}", t.definition),
        rect: t.rect,
        sphere: t.sphere,
        towards_light: t.towards_light,
        strength: t.strength,
        redrawn: t.redrawn,
        mesh: t.mesh.as_ref().map(mesh),
        path: None,
    }
}

fn answer(s: &Snapshot) -> RenderSunTiles {
    RenderSunTiles { frame: s.frame, atlas_edge: s.atlas_edge, tiles: s.tiles.iter().map(tile).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_becomes_the_answer_with_hex_names() {
        let s = Snapshot {
            frame: 12,
            atlas_edge: 4096,
            tiles: vec![
                TileFacts {
                    id: (1 << 32) | 0xe3d0_0161,
                    handle: 0xe3d0_0161,
                    definition: 0xe500_0001,
                    rect: [128, 0, 256, 256],
                    sphere: [1.0, 2.0, 3.0, 0.5],
                    towards_light: [0.0, 0.0, 1.0],
                    strength: 0.75,
                    redrawn: true,
                    mesh: Some(MeshFacts { triangles: 10, far_vertices: 2, dropped_far_triangles: 3, ..Default::default() }),
                },
                TileFacts { id: 7, handle: 7, ..Default::default() },
            ],
        };
        let a = answer(&s);
        assert_eq!((a.frame, a.atlas_edge, a.tiles.len()), (12, 4096, 2));
        let t = &a.tiles[0];
        assert_eq!((t.handle.as_str(), t.definition.as_str()), ("0xe3d00161", "0xe5000001"));
        assert_eq!((t.rect, t.sphere, t.strength, t.redrawn), ([128, 0, 256, 256], [1.0, 2.0, 3.0, 0.5], 0.75, true));
        let m = t.mesh.as_ref().expect("a mesh");
        assert_eq!((m.triangles, m.far_vertices, m.dropped_far_triangles), (10, 2, 3));
        assert!(a.tiles[1].mesh.is_none(), "a tile whose mesh was not made this frame");
        assert!(a.tiles.iter().all(|t| t.path.is_none()), "paths come with png");
    }
}
