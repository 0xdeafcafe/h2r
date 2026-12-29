//! Built-in freshwater, and Halo 3's water a person laid, on the H1/H2 adapter. The game thread publishes the
//! local unit's root. The draw tests motion and effect positions against
//! the mesh bound with that world, independently of mirrors or buoyancy.
use super::surfaces::BuiltIn;
use crate::native_water_h2::Built;
use guest_layout::{GuestMemory, handle::DatumHandle, view::objects};
use level_packs::{
    texture_pack::{Curve, Format, Texture},
    water_pack::{Layout, MapRef, Ripples},
};
use level_water::ripple::{RIPPLES, made};
use native_render::water::MIRROR_REACH;
use native_render::water::ripple::{self, Contact, Stamp};
use native_render::world::WaterPlane;
use std::sync::{Arc, Mutex};

pub(crate) mod generated;

pub(crate) struct Interactions {
    rows: Arc<[BuiltIn]>,
    /// Where Halo 3's water lies flat.
    halo3: Vec<WaterPlane>,
    motion: Mutex<Motion>,
}

#[derive(Clone, Copy)]
struct Mover {
    handle: u32,
    at: [f32; 3],
    vehicle: bool,
}

fn local_root(mem: &dyn GuestMemory) -> Option<Mover> {
    let player = crate::skulls_custom::local_units(mem)
        .ok()?
        .into_iter()
        .find(|p| p.user == 0)?;
    let unit = DatumHandle(player.unit);
    let (objects::BIPED, body) = objects::get(mem, unit).ok()?? else {
        return None;
    };
    if body.damage_flags(mem).ok()? & guest_layout::object::DEPLETED != 0 {
        return None;
    }
    let (root, body) = match body.parent(mem).ok()? {
        Some(parent) => {
            let (objects::VEHICLE, vehicle) = objects::get(mem, parent).ok()?? else {
                return None;
            };
            (parent, vehicle)
        }
        None => (unit, body),
    };
    let at = body.position(mem).ok()?;
    at.iter().all(|n| n.is_finite()).then_some(Mover {
        handle: root.raw(),
        at,
        vehicle: root != unit,
    })
}

#[derive(Default)]
struct Motion {
    current: Option<Mover>,
    last: Option<Mover>,
}

impl Motion {
    // Stamp by distance, not per draw. Paused frames, changing seats and
    // discontinuities must not leave a trail. Distances are world units.
    fn step(&mut self) -> Option<Mover> {
        let Some(now) = self.current else {
            self.last = None;
            return None;
        };
        let Some(old) = self.last.filter(|old| old.handle == now.handle) else {
            self.last = Some(now);
            return None;
        };
        let distance2: f32 = (0..3).map(|k| (now.at[k] - old.at[k]).powi(2)).sum();
        let stride = if now.vehicle { 0.30 } else { 0.16 };
        if distance2 < stride * stride {
            return None;
        }
        self.last = Some(now);
        (distance2 < 4.).then_some(now)
    }
}

/// One radial envelope. The stamp shader adds the moving ring cosine.
/// Return smoothly to the neutral red bias before the edge of the quad.
fn pattern(key: u64) -> Texture {
    const SIDE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    let axis = |n: u32| (2. * n as f32 + 1.) / SIDE as f32 - 1.;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let a = (1. - axis(x).powi(2) - axis(y).powi(2)).max(0.);
            let weight = a * a * (3. - 2. * a);
            rgba.extend([128 + (127. * weight) as u8, 0, 0, (255. * weight) as u8]);
        }
    }
    Texture {
        key,
        width: SIDE,
        height: SIDE,
        format: Format::Rgba8,
        curve: Curve::Linear,
        levels: vec![rgba],
    }
}

/// Built-in and generated surfaces share one buffer. Never replace a
/// pattern that the current world has already installed.
pub(super) fn bind_pattern(pack: &mut super::Pack, textures: &mut Vec<Texture>) {
    if pack.ripples.is_some() {
        return;
    }
    let mut key = u64::MAX;
    while textures.iter().any(|t| t.key == key) {
        key -= 1;
    }
    textures.push(pattern(key));
    pack.ripples = Some(Ripples {
        pattern: MapRef {
            key,
            layout: Layout::Array,
            layers: 0,
            clamp: true,
        },
        ..Default::default()
    });
}

impl Interactions {
    pub(super) fn bind(built: &mut Built, rows: Arc<[BuiltIn]>) -> Option<Self> {
        let halo3 = native_render::water::planes(&super::surfaces::of_halo3(&built.pack));
        if halo3.is_empty() && !rows.iter().any(|row| row.style == "freshwater") {
            return None;
        }
        bind_pattern(&mut built.pack, &mut built.textures.textures);
        Some(Self {
            rows,
            halo3,
            motion: Mutex::default(),
        })
    }

    pub(crate) fn note_player(&self, mem: &dyn GuestMemory) {
        let current = local_root(mem);
        self.motion
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current = current;
    }

    fn wake(&self, mover: Mover) -> Option<Stamp> {
        // A biped's position is at its feet. A mounted unit uses its
        // vehicle's root, above the bottom of the hull.
        let (below, radius, strength) = if mover.vehicle {
            (0.34, 0.77, 0.34)
        } else {
            (0.045, 0.37, 0.20)
        };
        let [x, y, _] = mover.at;
        self.rows
            .iter()
            .any(|r| r.touches(mover.at, 0.45, below))
            .then_some(Stamp {
                position: [x, y],
                radius,
                strength,
                rings: ripple::RING_CYCLES,
                pattern: 0,
                life: 0.95,
                spread: 2.3,
            })
    }

    fn impacts(&self, contacts: &[Contact]) -> Vec<Stamp> {
        let mut out: Vec<Stamp> = Vec::new();
        for &Contact { position, scale } in contacts {
            let [x, y, _] = position;
            // Decal and light parts of a single impact often coincide.
            if !scale.is_finite()
                || !position.iter().all(|n| n.is_finite())
                || out
                    .iter()
                    .any(|s| (s.position[0] - x).abs() < 0.04 && (s.position[1] - y).abs() < 0.04)
                || !self.rows.iter().any(|r| r.touches(position, 0.14, 0.14))
            {
                continue;
            }
            let size = scale.clamp(0.5, 2.);
            out.push(Stamp {
                position: [x, y],
                radius: 0.46 * size,
                strength: 0.39 * size,
                rings: ripple::RING_CYCLES,
                pattern: 0,
                life: 1.15,
                spread: 2.5,
            });
        }
        out
    }

    /// Halo 3's ripple for each contact with its water: the definition of its
    /// size, with the numbers the tag has. What the renderer has no input for
    /// stays out: the rise and fall curves, the scatter, and the change of
    /// shape over its life.
    fn halo3_impacts(&self, contacts: &[Contact]) -> Vec<Stamp> {
        use h3_render::water::{SAME_IMPACT, size_of};
        let wet = |[x, y, z]: [f32; 3]| {
            self.halo3.iter().any(|p| {
                (z - p.height).abs() <= MIRROR_REACH
                    && (p.bounds.min[0]..=p.bounds.max[0]).contains(&x)
                    && (p.bounds.min[1]..=p.bounds.max[1]).contains(&y)
            })
        };
        let mut out: Vec<Stamp> = Vec::new();
        for &Contact { position, scale } in contacts {
            let [x, y, _] = position;
            let same = |s: &Stamp| (s.position[0] - x).abs() < SAME_IMPACT && (s.position[1] - y).abs() < SAME_IMPACT;
            if !scale.is_finite() || !wet(position) || out.iter().any(same) {
                continue;
            }
            let ripple = &RIPPLES[size_of(scale)];
            let Some(made) = made(&ripple.entry()) else { continue };
            out.push(Stamp {
                position: [x, y],
                radius: made.radius,
                strength: made.strength,
                rings: 0.0,
                pattern: ripple.shape.from as u32,
                life: made.seconds,
                spread: made.widens,
            });
        }
        out
    }

    pub(crate) fn draw(&self, ripples: &ripple::Ripples, contacts: &[Contact]) {
        let moved = self.motion.lock().unwrap_or_else(|e| e.into_inner()).step();
        if let Some(wake) = moved.and_then(|m| self.wake(m)) {
            ripples.spawn(wake);
        }
        for impact in self.impacts(contacts).into_iter().chain(self.halo3_impacts(contacts)) {
            ripples.spawn(impact);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{native_water_authored::surfaces, native_water_h2::plain_look};
    use level_packs::water_authored::{Doc, Placed, surface_of};

    fn setup(fresh: bool) -> (Built, Option<Interactions>) {
        // Only the x >= y half of the box is wet. Water climbs with x.
        let mut mesh = surface_of(
            &Placed {
                id: "run".into(),
                look: "river".into(),
                height: 0.,
                rect: [0., 0., 4., 4.],
            },
            0,
        );
        mesh.triangles.truncate(1);
        for vertex in &mut mesh.vertices {
            vertex.position[2] = vertex.position[0] * 0.25;
        }
        let mut built = Built {
            pack: Default::default(),
            textures: Default::default(),
            parts: Default::default(),
            dropped: 0,
            lights: Vec::new(),
            sea: None,
        };
        built.pack.looks.push(plain_look());
        built.pack.surfaces.push(mesh);
        built.textures.textures.push(pattern(u64::MAX));
        let mut doc = Doc::default();
        if fresh {
            doc.styles
                .insert("bsp:00000000:0".into(), "freshwater".into());
        }
        let (_, rows, _) = surfaces::apply(&mut built.pack, &doc, &plain_look, None);
        let interactions = Interactions::bind(&mut built, rows.into());
        (built, interactions)
    }

    #[test]
    fn only_freshwater_binds_a_pattern_and_filters_impacts_against_its_mesh() {
        let (original, none) = setup(false);
        assert!(none.is_none() && original.pack.ripples.is_none());
        let (built, fresh) = setup(true);
        let key = built.pack.ripples.as_ref().unwrap().pattern.key;
        assert_ne!(key, u64::MAX);
        let tex = built.textures.get(key).unwrap();
        assert_eq!(tex.levels[0][0], 128);
        assert!(tex.levels[0][4 * (16 * 32 + 16)] > 240);
        let hit = |position| Contact {
            position,
            scale: 1.,
        };
        let stamps = fresh.unwrap().impacts(&[
            hit([2., 1., 0.5]),
            hit([2.01, 1., 0.5]), // same impact
            hit([1., 2., 0.25]),  // dry half of the box
            hit([2., 1.5, 0.9]),  // high above the slope
            hit([f32::NAN, 1., 0.5]),
        ]);
        assert_eq!(stamps.len(), 1);
        assert_eq!(stamps[0].position, [2., 1.]);
    }

    /// Water a person made Halo 3's ripples with Halo 3's numbers, and a splash
    /// beside it makes none.
    #[test]
    fn halo_3_s_water_ripples_by_the_definition_of_the_splash_s_size() {
        let (mut built, _) = setup(false);
        for vertex in &mut built.pack.surfaces[0].vertices {
            vertex.position[2] = 1.;
        }
        // Nothing of the pack names it, so its key is free for what is made.
        built.textures.textures.clear();
        let mut doc = Doc::default();
        doc.styles.insert("bsp:00000000:0".into(), "halo3".into());
        let (_, rows, extra) = surfaces::apply(&mut built.pack, &doc, &plain_look, None);
        built.textures.textures.extend(extra);
        let key = built.pack.ripples.as_ref().expect("Halo 3's ripples").pattern.key;
        let sea = Interactions::bind(&mut built, rows.into()).expect("water to touch");
        assert_eq!(built.pack.ripples.as_ref().unwrap().pattern.key, key);
        assert_eq!(built.textures.get(key).unwrap().height, built.textures.get(key).unwrap().width * 3);
        let at = |x, scale| Contact { position: [x, 1., 1.], scale };
        let stamps = sea.halo3_impacts(&[at(1., 0.1), at(3., 0.9), at(3.1, 0.9), at(9., 0.9)]);
        let sizes: Vec<_> = stamps.iter().map(|s| (s.radius, s.strength, s.pattern)).collect();
        let [small, large] = [0, 2].map(|at| made(&RIPPLES[at].entry()).expect("a ripple"));
        assert_eq!(sizes, [(0.05, small.strength, 1), (0.2, large.strength, 1)]);
        assert!((stamps[1].life - 1.0).abs() < 1e-6 && stamps[1].spread == large.widens);
        assert!(sea.impacts(&[at(1., 0.1)]).is_empty(), "it is no freshwater");
    }

    #[test]
    fn wakes_follow_motion_and_use_the_vehicle_hull_only_when_mounted() {
        let fresh = setup(true).1.unwrap();
        let mut motion = Motion::default();
        let mut tick = |handle, y, vehicle| {
            motion.current = Some(Mover {
                handle,
                at: [3., y, if vehicle { 1. } else { 0.75 }],
                vehicle,
            });
            motion.step().and_then(|m| fresh.wake(m))
        };
        assert!(tick(1, 0., false).is_none());
        assert!(tick(1, 0.1, false).is_none());
        let foot = tick(1, 0.2, false).unwrap();
        assert!(tick(1, 0.2, false).is_none());
        assert!(tick(1, 2.8, false).is_none()); // teleport
        assert!(tick(2, 1., true).is_none()); // seat change
        let vehicle = tick(2, 1.4, true).unwrap();
        assert!(vehicle.radius > foot.radius && vehicle.strength > foot.strength);
        assert!(
            fresh
                .wake(Mover {
                    handle: 1,
                    at: [3., 1.4, 1.],
                    vehicle: false
                })
                .is_none()
        );
        assert!(tick(2, 3.2, true).is_none()); // drove off the mesh
    }
}
