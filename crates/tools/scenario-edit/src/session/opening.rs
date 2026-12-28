//! A fixed number of views from places the level actually uses. The same
//! candidates and tests serve Studio, the browser and level-view.
use super::{BlockKind, Camera, Marker, Scenario, Tri, geometry, opening_bounds};
use crate::collision_view::{Opening, RenderIndex};
use crate::geometry::add;
use crate::save::MapReader;

#[derive(Default)]
pub struct OpeningPoses {
    candidates: Vec<Camera>,
}

impl OpeningPoses {
    pub fn of(scenario: &Scenario, markers: &[Marker], multiplayer: bool) -> Self {
        let points = scenario.camera_poses().take(4)
            .filter_map(|(p, angles)| Camera::at(p, angles)).collect::<Vec<_>>();
        let mut candidates = Vec::new();
        if multiplayer {
            candidates.extend(points.first().copied());
        }
        let starts = markers.iter().filter(|m| m.block == BlockKind::StartingLocations);
        let standing = |m: &Marker, turn: f32| {
            let eye = add(m.position, [0., 0., 0.6]);
            let [x, y, _] = m.axes[0];
            let mut view = Camera {
                yaw: (-y).atan2(-x) + turn,
                pitch: 10f32.to_radians(),
                distance: 3.,
                ..Camera::default()
            };
            view.target = add(eye, geometry::scale(view.forward(), view.distance));
            view
        };
        candidates.extend(starts.clone().take(2).map(|m| standing(m, 0.)));
        candidates.extend(points.into_iter().skip(usize::from(multiplayer)));
        if let Some(first) = starts.clone().next() {
            for turn in [90_f32, -90., 180.] {
                candidates.push(standing(first, turn.to_radians()));
            }
        }
        candidates.extend(starts.skip(2).take(2).map(|m| standing(m, 0.)));
        // A map without starts or camera points can still have items.
        candidates.extend(markers.iter().filter(|m| matches!(m.block,
            BlockKind::NetgameFlags | BlockKind::NetgameEquipment | BlockKind::Weapons
        )).take(4).map(|m| standing(m, 0.)));
        Self { candidates }
    }

    /// Check containment on the map's own 3D trees, without decoding
    /// surface rings or instances. Render probes include instanced walls.
    pub fn choose(
        &self,
        map: &mut map::Map<MapReader>,
        index: &RenderIndex,
        world: &[Tri],
        markers: &[Marker],
        nav: Option<&crate::nav_view::LevelPathfinding>,
        aspect: f32,
    ) -> Camera {
        if world.is_empty() {
            return self.candidates.iter().find(|c| c.exact.is_some()).copied()
                .unwrap_or_else(|| Camera::frame_play(&opening_bounds(world, markers), aspect));
        }
        let mut candidates = self.candidates.clone();
        // Scripted vehicle starts may be high above a street. Use the
        // game's walkable floors if none of its authored poses work.
        if let Some(nav) = nav {
            let stride = (nav.sectors.len() / 8).max(1);
            for group in nav.sectors.chunks(stride).take(8) {
                if let Some(floor) = group.iter().filter(|s| s.floor() && s.ring.len() >= 3)
                    .max_by_key(|s| s.ring.len())
                {
                    let eye = add(floor.center(), [0., 0., 0.6]);
                    let mut view = Camera { distance: 3., pitch: 0.2, ..Camera::default() };
                    view.target = add(eye, geometry::scale(view.forward(), view.distance));
                    candidates.push(view);
                }
            }
        }
        let mut inside = vec![false; candidates.len()];
        let mut trees = false;
        for id in geometry::scenario_bsps(map).unwrap_or_default() {
            let Some(base) = map.tag(id).ok().and_then(|t| t.location).map(|l| l.address) else { continue };
            let Ok(bytes) = map.read_tag_bytes(id) else { continue };
            let Ok(tree) = tags::collision::StructureLeaves::read(&bytes, base) else { continue };
            if !tree.has_clusters() { continue; }
            trees = true;
            for (valid, camera) in inside.iter_mut().zip(&candidates) {
                *valid |= tree.contains(camera.eye());
            }
            if inside.iter().all(|v| *v) { break; }
        }
        let mut probes = Opening::new(index, world);
        candidates.iter().zip(inside)
            .find(|(camera, valid)| (!trees || *valid) && probes.sees_level(camera))
            .map_or_else(|| index.overview(aspect), |(camera, _)| *camera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSource, Session};
    use crate::geometry::Occluders;

    #[test]
    #[ignore = "needs the owner's disc image"]
    fn disc_campaign_opening_camera_sees_the_level() {
        let maps = MapSource::disc_maps(&crate::tests::disc_iso()).unwrap();
        let mut checked = 0;
        for (name, source) in maps {
            if source.open().unwrap().header().cache_type != map::CacheType::Campaign {
                continue;
            }
            let mut session = Session::new();
            session.build_scenes = false;
            session.open_named(source, &name).unwrap();
            let cam = *session.camera();
            let eye = cam.eye();
            let collision = session.collision().unwrap();
            assert!(collision.locate(eye, None).is_some_and(|l| l.cluster.is_some()),
                "{name}: eye outside a playable leaf: {cam:?}");
            // An independent tree over all opaque faces, including instances.
            let tree = Occluders::new(session.world().0);
            let hit = |u, v| {
                let ray = cam.ray(u, v, 16. / 9.);
                tree.first_hit(eye, add(eye, geometry::scale(ray.dir, 2000.)))
            };
            assert!(hit(0.5, 0.5).is_none_or(|d| d >= 1.49), "{name}: wall at {cam:?}");
            assert!([0.25, 0.5, 0.75].into_iter().any(|u|
                [0.2, 0.5, 0.8].into_iter().any(|v| hit(u, v).is_some_and(|d| d > 0.49))),
                "{name}: no level visible from {cam:?}");
            checked += 1;
        }
        assert!(checked > 0);
    }
}
