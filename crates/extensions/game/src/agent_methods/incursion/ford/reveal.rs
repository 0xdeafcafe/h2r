//! One Director-selected batch at a time. An accepted destination stays
//! built for this visit, even when the player returns via the other fork.
use super::*;
use agent::hot::instances::{self, Instance, formation::Batch};
use guest_layout::{ObjectHeader, object::ObjectType};

const TIMEOUT: u64 = 450;
struct Site {
    name: &'static str,
    approach: [f32; 2],
    source: &'static str,
}

const SITES: [Site; 2] = [
    Site {
        name: "wall_complex",
        approach: [44.638, -16.085],
        source: include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/incursion/fold/wall_complex.json"
        )),
    },
    Site {
        name: "relic_temple",
        approach: [55.060, 17.601],
        source: include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/incursion/fold/relic_temple.json"
        )),
    },
];

// The generator names a surface role. Keep this map's stone and tower
// detail, including on the thinner edges, with no external map lookup.
fn shader(role: &str) -> Result<String, String> {
    let name = match role {
        "starter/forerunner_wall" => "stone_walls",
        "starter/forerunner_floor" => "tower_metal_plain",
        "starter/forerunner_trim" | "starter/forerunner_panel" => "tower_metal_trim",
        "starter/forerunner_metal" => "tower_metal_dirty",
        "starter/forerunner_tech" => "tower_metal_tech_strips",
        _ => return Err(format!("unknown Fold surface {role}")),
    };
    Ok(format!(r"shad:scenarios\shaders\solo\deltatemple\{name}"))
}

fn pieces(site: &Site) -> Result<Vec<Instance>, String> {
    let source: Vec<Value> = serde_json::from_str(site.source).map_err(|e| e.to_string())?;
    let prefix = format!("fold.{}.", site.name);
    let mut batch = Vec::new();
    for row in source {
        let mut p = instances::parse(&row, site.name)?;
        if !p.id.starts_with(&prefix) || p.light != "quick" {
            return Err("invalid fold piece identity".into());
        }
        for hull in &mut p.hulls {
            for f in &mut hull.faces {
                f.material = shader(&f.material)?;
            }
        }
        batch.push(p);
    }
    if !batch
        .iter()
        .flat_map(|p| &p.hulls)
        .any(|h| h.planes.len() >= 4)
    {
        return Err("missing fold collision hulls".into());
    }
    Ok(batch)
}

fn intersects(planes: &[[f32; 4]], centre: Point, radius: f32) -> bool {
    let [x, y, z] = centre;
    !planes.is_empty()
        && planes
            .iter()
            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + radius + 0.25)
}

fn occupied(m: &dyn GuestMemory, batch: &Batch) -> Result<bool, String> {
    let read = |e| format!("site occupancy: {e:?}");
    let pool = objects::array(m)
        .map_err(read)?
        .ok_or("missing object pool")?;
    for row in pool.live_iter_all(m).map_err(read)? {
        let (_, header) = row.map_err(read)?;
        let h = ObjectHeader::at(header.addr);
        if !matches!(
            h.object_type(m).map_err(read)?,
            Some(
                ObjectType::Biped | ObjectType::Vehicle | ObjectType::Crate | ObjectType::Creature
            )
        ) {
            continue;
        }
        let obj = h.object(m).map_err(read)?.ok_or("missing obstacle body")?;
        let centre = obj.bound_center(m).map_err(read)?;
        let radius = obj.bound_radius(m).map_err(read)?;
        if !centre.iter().all(|x| x.is_finite()) || !radius.is_finite() || radius < 0. {
            return Err("unreadable obstacle bounds".into());
        }
        if batch
            .preview()
            .pieces()
            .flat_map(|p| &p.hulls)
            .any(|h| intersects(&h.planes, centre, radius))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

struct Pending {
    site: usize,
    since: u64,
    batch: Batch,
    blocked: bool,
}

#[derive(Default)]
pub(super) struct Reveal {
    active: Option<Pending>,
    solid: [bool; 2],
    errors: [Option<String>; 2],
}

impl Reveal {
    pub(super) fn view(&self) -> Value {
        let sites: [_; 2] = std::array::from_fn(|i| {
            let active = self.active.as_ref().filter(|p| p.site == i);
            let phase = if self.solid[i] {
                "solid"
            } else if self.errors[i].is_some() {
                "skipped"
            } else if let Some(p) = active {
                if p.blocked {
                    "occupied"
                } else if p.batch.preview().ticks() == 0 {
                    "wire"
                } else {
                    "painting"
                }
            } else {
                "waiting"
            };
            json!({"site":SITES[i].name,"phase":phase,"error":self.errors[i],
                "ticks":active.map(|p| p.batch.preview().ticks())})
        });
        json!(sites)
    }

    pub(super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        tick: u64,
        chosen: Option<&str>,
    ) {
        let view = agent_glue::session_view(m).settle();
        if !view.writes || !solo(m, &view) || agent_glue::remote_live_game(m) {
            self.active = None;
            return;
        }
        if let Some(mut pending) = self.active.take() {
            let i = pending.site;
            match pending.step(m, calls, tick) {
                Ok(true) => self.solid[i] = true,
                Ok(false) => self.active = Some(pending),
                Err(e) => self.errors[i] = Some(e),
            }
            return;
        }
        let Some(i) = SITES.iter().position(|s| chosen == Some(s.name)) else {
            return;
        };
        if self.solid[i] || self.errors[i].is_some() {
            return;
        }
        let site = &SITES[i];
        match pieces(site).and_then(|b| Batch::begin(site.approach, b)) {
            Ok(batch) => {
                self.active = Some(Pending {
                    site: i,
                    since: tick,
                    batch,
                    blocked: false,
                })
            }
            Err(e) => self.errors[i] = Some(e),
        }
    }
}

impl Pending {
    fn step(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) -> Result<bool, String> {
        if tick.saturating_sub(self.since) > TIMEOUT {
            return Err("formation timed out before safe publication".into());
        }
        if !self.batch.advance()? {
            return Ok(false);
        }
        self.blocked = occupied(m, &self.batch)?;
        if self.blocked {
            return Ok(false);
        }
        self.batch.commit(calls)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_destinations_have_unique_drawable_solid_batches() {
        let mut ids = std::collections::BTreeSet::new();
        for site in &SITES {
            for p in pieces(site).unwrap() {
                assert!(ids.insert(p.id));
                for hull in p.hulls {
                    for face in hull.faces {
                        assert!(
                            face.material
                                .starts_with(r"shad:scenarios\shaders\solo\deltatemple\")
                        );
                        for point in face.ring {
                            assert!(
                                (point[0] - site.approach[0]).hypot(point[1] - site.approach[1])
                                    < 32.
                            );
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn body_intersections_block_publication_including_a_near_edge() {
        let planes = [
            [1., 0., 0., 1.],
            [-1., 0., 0., 1.],
            [0., 1., 0., 1.],
            [0., -1., 0., 1.],
            [0., 0., 1., 1.],
            [0., 0., -1., 1.],
        ];
        assert!(intersects(&planes, [0.; 3], 0.1));
        assert!(intersects(&planes, [1.5, 0., 0.], 0.3));
        assert!(!intersects(&planes, [0., -2., 0.], 0.3));
        assert!(!intersects(&[], [0.; 3], 1.));
    }
}
