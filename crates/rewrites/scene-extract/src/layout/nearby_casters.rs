//! A game view's object shadow casters from the live object pool
//! (`GuestRead::with_sim_objects`): every eligible root whose sphere meets
//! the view's frustum, and every one outside it whose shadow can reach the
//! view. The root, sphere and lighting sample reads follow the mask draw
//! (0x32350) and 0x3dc90. The frame graph's object-shadow stage draws them
//! (`native_render::frame_graph`, docs/rewrites/native-render/native-renderer.md).
//!
//! At most [`LIMIT`] are kept, the ones with the largest projected radius
//! (retail's row priority, `0x00033400`'s `+0x10`), not the first in pool
//! order. Retail's per-object fades (`0x0003d7f0`'s eligibility fade, the
//! ranked history's fade, the dead biped's) are not applied: a caster's
//! strength is its lighting sample's own
//! (docs/rewrites/native-render/lighting/native-shadows.md, "Object chain").
use super::{object_nodes::TAG_INSTANCES, objects};
use crate::GuestRead;
use frame_scene::{Camera, NearbyCaster};

const REACH: f32 = 8.0;
const LIMIT: usize = 32;
/// Default sample base used by the root branch at 0x0003dcb7.
pub const DEFAULT_LIGHTING: u32 = 0x004d_e2f4;

fn planes(camera: &Camera) -> [[f32; 4]; 6] {
    let m = camera.view_projection();
    std::array::from_fn(|i| {
        let mut p: [f32; 4] = std::array::from_fn(|j| match i {
            0 => m[j][3] + m[j][0],
            1 => m[j][3] - m[j][0],
            2 => m[j][3] + m[j][1],
            3 => m[j][3] - m[j][1],
            // Clip w is view depth. Using it directly avoids subtracting
            // nearly equal projection rows when far / near is large.
            4 => m[j][3] - if j == 3 { camera.near } else { 0.0 },
            _ => -m[j][3] + if j == 3 { camera.far } else { 0.0 },
        });
        let len = p[0].hypot(p[1]).hypot(p[2]);
        for x in &mut p {
            *x /= len;
        }
        p
    })
}

fn distance(p: [f32; 4], c: [f32; 3]) -> f32 {
    p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3]
}

fn candidate(
    m: &dyn GuestRead,
    pool: &dyn guest_layout::Mem,
    view: sim_state::ObjectView<'_, dyn guest_layout::Mem + '_>,
    planes: &[[f32; 4]; 6],
) -> Option<NearbyCaster> {
    if view.kind_byte().ok()? == objects::CREATURE {
        return None;
    }
    let handle = view.id().0;
    let body = view.body();
    let b = body.addr;
    if b == 0 || b.checked_add(0x118).is_none() {
        return None;
    }
    let sphere = view.bounding_sphere().ok()?;
    let (c, r) = (sphere.center, sphere.radius);
    if !r.is_finite() || r <= 0.0 || !c.iter().all(|x| x.is_finite()) {
        return None;
    }
    let gaps = planes.map(|p| -distance(p, c) - r);
    // In the frustum: no half space has the whole sphere outside it.
    let inside = !gaps.iter().any(|&g| g > 0.0);
    if gaps.iter().any(|&g| g > REACH) {
        return None;
    }

    let flags = body.body_flags(pool).ok()?;
    if flags & (1 << 16) != 0 || body.parent(pool).ok()?.raw() != u32::MAX {
        return None;
    }
    let definition = view.definition().ok()?.raw();
    let tag = m
        .read_u32(TAG_INSTANCES)
        .filter(|&p| p != 0)?
        .checked_add((definition & 0xffff) * 16)?;
    let data = m.read_u32(tag.checked_add(8)?).filter(|&p| p != 0)?;
    let policy = m.read_u32(data.checked_add(0x18)?)? as u16;
    let level = view.body_kind().ok()?;
    if !(policy == 2 || (policy == 0 && level <= 1)) {
        return None;
    }
    let sample = if flags & (1 << 24) != 0 {
        m.read_u32(DEFAULT_LIGHTING)
            .filter(|&p| p != 0)?
            .checked_add(0x1c)?
    } else {
        let lighting = objects::object_lighting(m, handle, body.render_state(pool).ok()?)?;
        if m.read_u32(lighting.checked_sub(objects::CACHE_LIGHTING)?)? >> 24 == 0 {
            return None;
        }
        lighting.checked_add(0x10)?
    };
    let f = |offset| m.read_f32(sample.checked_add(offset)?);
    let dir = [f(0xc)?, f(0x10)?, f(0x14)?];
    let len = dir[0].hypot(dir[1]).hypot(dir[2]);
    let strength = f(0x1c)?;
    if !len.is_finite()
        || len == 0.0
        || !strength.is_finite()
        || strength <= frame_scene::ObjectShadow::DRAW_THRESHOLD
    {
        return None;
    }
    // 0x32493 copies sample +0xc into the shadow camera's forward axis.
    // The receiver takes its negative in c[41] (0x48f85..0x48fb4).
    let towards_light = dir.map(|x| -x / len);
    if inside {
        return Some(NearbyCaster {
            handle,
            definition,
            sphere: (c, r),
            nodes: objects::read_nodes(pool, body)?,
            towards_light,
            strength,
        });
    }
    // Outside it: clip the swept sphere to all six half spaces over one common interval.
    let (mut enter, mut exit) = (0f32, REACH);
    for (p, g) in planes.iter().zip(gaps) {
        let speed = -distance([p[0], p[1], p[2], 0.0], towards_light);
        if speed > 0.0 {
            enter = enter.max(g / speed);
        } else if speed < 0.0 {
            exit = exit.min(g / speed);
        } else if g > 0.0 {
            return None;
        }
    }
    if enter > exit {
        return None;
    }
    Some(NearbyCaster {
        handle,
        definition,
        sphere: (c, r),
        nodes: objects::read_nodes(pool, body)?,
        towards_light,
        strength,
    })
}

/// A caster's projected radius under `camera`: its sphere's radius over
/// its distance along the view, however far behind the eye (the nearest
/// the near plane), the order retail ranks its object shadows by.
fn projected_radius(camera: &Camera, caster: &NearbyCaster) -> f32 {
    let (centre, radius) = caster.sphere;
    radius / camera.depth_of(centre).abs().max(camera.near.max(1e-3))
}

pub fn extract(m: &dyn GuestRead, camera: &Camera) -> Vec<NearbyCaster> {
    extract_up_to(m, camera, LIMIT)
}

/// [`extract`], keeping `limit` casters.
fn extract_up_to(m: &dyn GuestRead, camera: &Camera, limit: usize) -> Vec<NearbyCaster> {
    let planes = planes(camera);
    crate::guest::with_objects(m, |pool| {
        let Ok(objects) = sim_state::objects(pool) else { return vec![] };
        let mut found: Vec<(f32, NearbyCaster)> = vec![];
        for view in objects {
            let Ok(view) = view else { continue };
            if u32::from(view.id().index()) >= objects::MAX_SLOTS {
                break;
            }
            if let Some(caster) = candidate(m, pool, view, &planes) {
                found.push((projected_radius(camera, &caster), caster));
            }
        }
        // Largest first; pool order among equals.
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(limit);
        found.into_iter().map(|(_, caster)| caster).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::camera;
    use crate::testing::{BODIES, CACHE_DATA, HEADERS, Mem, camera_record, object};

    #[test]
    fn seeded_pool_matches_the_axial_shadow_interval() {
        let mut m = Mem::default();
        camera_record(&mut m, 0x1000);
        let cam = camera::read(&m, 0x1000).unwrap();
        let h = object(&mut m, 0, 0, 1);
        m.w(TAG_INSTANCES, 0x2000);
        m.w(0x2008, 0x3000);
        m.w(0x3018, 2);
        m.w(BODIES + 4, 1 << 24);
        m.w(BODIES + 0x14, u32::MAX);
        m.w(BODIES + 0xa8, 0);
        m.w(DEFAULT_LIGHTING, 0x4000);
        let sample = 0x401c;
        m.f(sample + 0x10, 0.0);
        m.f(sample + 0x14, 0.0);
        m.f(sample + 0x1c, 0.75);
        // A biped around the eye under an overhead light: its ground
        // receiver's upward normal gets c[41].z = +1 (0x48faf).
        m.w(HEADERS, h >> 16);
        m.f(sample + 0xc, 0.0);
        m.f(sample + 0x14, -2.0);
        let eye = extract(&m, &cam);
        assert_eq!(eye[0].handle, h);
        assert_eq!(eye[0].towards_light, [0.0, 0.0, 1.0]);
        m.f(sample + 0x14, 0.0);
        let mut seed = 1301u32;
        for _ in 0..256 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let depth = (seed >> 8) as f32 / 16777216.0 * 24.0 - 16.0;
            let travel = if seed & 1 == 0 { 1.0 } else { -1.0 };
            m.f(sample + 0xc, travel);
            m.f(BODIES + 0x30, cam.position[0] + depth);
            // In front of the near plane the sphere is in view and casts;
            // behind it only a sweep towards the view within reach does.
            let in_view = depth + 0.5 >= cam.near;
            let expected = in_view || (travel > 0.0 && depth + 0.5 + REACH >= cam.near);
            let got = extract(&m, &cam);
            assert_eq!(
                got.first().map(|c| c.handle),
                expected.then_some(h),
                "depth {depth}"
            );
        }
        // Valid cache branch, then stale owner, creature and malformed pose.
        m.f(BODIES + 0x30, -1.0);
        m.w(BODIES + 4, 0);
        let record = CACHE_DATA + 7 * objects::CACHE_RECORD_SIZE;
        m.w(record, 1 << 24);
        for (off, val) in [(0xc, 1.0), (0x10, 0.0), (0x14, 0.0), (0x1c, 0.75)] {
            m.f(record + 0x54 + off, val);
        }
        assert_eq!(extract(&m, &cam).len(), 1);
        m.w(record + 4, h ^ 1);
        assert!(extract(&m, &cam).is_empty());
        m.w(record + 4, h);
        m.w(HEADERS, u32::from(objects::CREATURE) << 24 | h >> 16);
        assert!(extract(&m, &cam).is_empty());
        m.w(HEADERS, h >> 16);
        m.f(BODIES + 0x200, f32::NAN);
        assert!(extract(&m, &cam).is_empty());
    }

    /// More casters than the limit keep the ones that project largest, not
    /// the first in pool order.
    #[test]
    fn the_largest_projected_casters_are_kept_not_the_first_in_the_pool() {
        let mut m = Mem::default();
        camera_record(&mut m, 0x1000);
        let cam = camera::read(&m, 0x1000).unwrap();
        m.w(TAG_INSTANCES, 0x2000);
        m.w(0x2008, 0x3000);
        m.w(0x3018, 2);
        m.w(DEFAULT_LIGHTING, 0x4000);
        let sample = 0x401c;
        for (offset, value) in [(0xc, -1.0), (0x10, 0.0), (0x14, 0.0), (0x1c, 0.75)] {
            m.f(sample + offset, value);
        }
        // The pool lists the farthest first: slot k is (total - k) units
        // beyond two units ahead of the eye. Slots stay under 16, where the
        // test memory's render-state cache begins.
        let (total, limit) = (6u32, 3usize);
        let mut handles = vec![];
        for slot in 0..total {
            let h = object(&mut m, slot, 0, 1);
            let body = BODIES + 0x1000 * slot;
            m.w(body + 4, 1 << 24);
            m.w(body + 0x14, u32::MAX);
            m.w(body + 0xa8, 0);
            m.f(body + 0x30, cam.position[0] + 2.0 + (total - slot) as f32);
            m.f(body + 0x34, cam.position[1]);
            m.f(body + 0x38, cam.position[2]);
            handles.push(h);
        }
        let got: Vec<u32> = extract_up_to(&m, &cam, limit).iter().map(|c| c.handle).collect();
        assert_eq!(got, [handles[5], handles[4], handles[3]], "the three nearest, nearest first");
        assert_eq!(extract(&m, &cam).len(), total as usize, "under the limit all are kept");
    }

    /// A caster far to the side of the retail frustum, inside a wider
    /// camera's (the headset's cover holds both eyes): kept under the
    /// wide one, left out under the retail one.
    #[test]
    fn a_caster_outside_the_retail_frustum_but_inside_a_wider_one_is_kept() {
        let mut m = Mem::default();
        camera_record(&mut m, 0x1000);
        let retail = camera::read(&m, 0x1000).unwrap();
        let h = object(&mut m, 0, 0, 1);
        m.w(TAG_INSTANCES, 0x2000);
        m.w(0x2008, 0x3000);
        m.w(0x3018, 2);
        m.w(BODIES + 4, 1 << 24);
        m.w(BODIES + 0x14, u32::MAX);
        m.w(BODIES + 0xa8, 0);
        m.w(DEFAULT_LIGHTING, 0x4000);
        let sample = 0x401c;
        m.f(sample + 0xc, -1.0);
        m.f(sample + 0x10, 0.0);
        m.f(sample + 0x14, 0.0);
        m.f(sample + 0x1c, 0.75);
        m.w(HEADERS, h >> 16);
        // Ahead of the camera and well off to its left.
        m.f(BODIES + 0x30, retail.position[0] + 10.0);
        m.f(BODIES + 0x34, retail.position[1] + 25.0);
        let wide = Camera { fov: 2.6, projection_xy: None, ..retail };
        let narrow = Camera { fov: 1.0, projection_xy: None, ..retail };
        assert!(extract(&m, &narrow).is_empty(), "outside the retail frustum and out of reach");
        assert_eq!(extract(&m, &wide).first().map(|c| c.handle), Some(h), "inside the wide one");
    }
}
