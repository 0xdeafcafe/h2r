//! Pogo riders and their sticks in the native frame (docs/live/superbounce/pogo-stick.md).
//!
//! The pose row runs on the private object copy before the views share it.
//! Only the map name and tag index come from the runtime. The simulation,
//! the guest arena and the next frame all keep their original matrices.
//! Until the map's skeleton is ready, the rider keeps the ordinary pose.

use std::sync::Arc;

use frame_scene::NodeMatrix;
use guest_layout::DatumHandle;
use guest_layout::memory::GuestMemory;
#[cfg(test)]
use guest_layout::points;
use guest_layout::view::objects;

use pogo::RIG;

use crate::pogo_pose::{Keys, STICK_NODES, Skeleton, pose};
use crate::pogo_ride::Ridden;

/// A row's size in a body.
pub const ROW: u32 = guest_layout::object::NODE_MATRIX_SIZE;
/// The most rows a body is read for: no model has more nodes.
pub const MAX_ROWS: u32 = 255;

/// Only a live object of the expected kind can supply its node block.
/// Keep the block within this body even if its offset or size is corrupt.
fn node_rows(m: &dyn GuestMemory, object: u32, kind: u8) -> Option<(u32, u32)> {
    let h = objects::array(m)
        .ok()??
        .get(m, DatumHandle(object))
        .ok()??;
    if h.kind(m).ok()? != kind {
        return None;
    }
    let header = guest_layout::ObjectHeader::at(h.addr);
    let body = header.object(m).ok()??;
    let size = u32::from(body.nodes_size(m).ok()?);
    let offset = u32::try_from(body.nodes_offset(m).ok()?).ok()?;
    if offset < guest_layout::Object::SIZE
        || size == 0
        || size % ROW != 0
        || size / ROW > MAX_ROWS
        || offset + size > u32::from(header.body_size(m).ok()?)
    {
        return None;
    }
    let addr = body.addr.checked_add(offset)?;
    addr.checked_add(size)?;
    Some((addr, size / ROW))
}

fn rows_of(bytes: &[u8]) -> Vec<NodeMatrix> {
    bytes
        .chunks_exact(ROW as usize)
        .map(|row| {
            let mut w = [0.0f32; 13];
            for (slot, b) in w.iter_mut().zip(row.chunks_exact(4)) {
                *slot = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            }
            NodeMatrix::from_words(&w)
        })
        .collect()
}

fn bytes_of(rows: &[NodeMatrix]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rows.len() * ROW as usize);
    for r in rows {
        out.extend_from_slice(&r.scale.to_le_bytes());
        for v in [r.forward, r.left, r.up, r.position].iter().flatten() {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn read(m: &dyn GuestMemory, object: u32, kind: u8) -> Option<(u32, Vec<NodeMatrix>)> {
    let (addr, count) = node_rows(m, object, kind)?;
    let bytes = m.bytes(addr, (count * ROW) as usize).ok()?;
    Some((addr, rows_of(&bytes)))
}

/// Validate and solve both objects before changing either of them.
fn pose_rider(m: &mut dyn GuestMemory, r: &Ridden, sk: &Skeleton, keys: &Keys) -> bool {
    if r.unit == r.weapon {
        return false;
    }
    let Some((biped, biped_rows)) = read(m, r.unit, objects::BIPED) else {
        return false;
    };
    let Some((stick, stick_rows)) = read(m, r.weapon, objects::WEAPON) else {
        return false;
    };
    if biped_rows.len() != sk.len() {
        return false;
    }
    let Ok(stick_rows) = <[NodeMatrix; STICK_NODES]>::try_from(stick_rows) else {
        return false;
    };
    let Some(posed) = pose(sk, keys, &RIG, &biped_rows, &stick_rows, &r.sample) else {
        return false;
    };
    if m.write(stick, &bytes_of(&posed.stick)).is_err() {
        return false;
    }
    if m.write(biped, &bytes_of(&posed.biped)).is_err() {
        // A write to the frame pool is all or nothing.
        let _ = m.write(stick, &bytes_of(&stick_rows));
        return false;
    }
    if r.local {
        let foot = posed.stick[1].point(std::array::from_fn(|i| RIG.foot[i] - RIG.piston[i]));
        crate::superbounce_mode::impact::posed(r, foot);
    }
    true
}

fn skeleton_for(
    pool: &dyn GuestMemory,
    guest: &dyn GuestMemory,
    map: &str,
    unit: u32,
) -> Option<Arc<Skeleton>> {
    let (kind, body) = objects::get(pool, DatumHandle(unit)).ok()??;
    if kind != objects::BIPED {
        return None;
    }
    let definition = body.definition(pool).ok()??;
    let mode = crate::pogo_skeleton::mode_of(guest, definition.raw())?;
    crate::pogo_skeleton::request(map, mode)
}

fn pose_all(pool: &mut dyn GuestMemory, guest: &dyn GuestMemory, ridden: &[Ridden], keys: &Keys) {
    let Ok(map) = crate::health::loaded_map_name(guest) else {
        return;
    };
    if map.is_empty() {
        return;
    }
    for r in ridden {
        if let Some(sk) = skeleton_for(pool, guest, &map, r.unit) {
            pose_rider(pool, r, &sk, keys);
        }
    }
}

/// Pose once for every view, including agent and Theater cameras.
pub fn install_hooks(b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
    b.render_poses("pogo: pose the riders", |guest, pool| {
        crate::superbounce_mode::impact::begin_frame();
        let ridden = crate::pogo_ride::ridden();
        if !ridden.is_empty()
            && let Ok(keys) = crate::pogo_pose::keys()
        {
            pose_all(pool, guest, &ridden, keys);
        }
    })
    .context_only();
    Ok(())
}

#[cfg(test)]
mod tests {
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;
    use guest_layout::{Object, ObjectHeader};

    use super::*;
    use crate::pogo_pose::tests::{carried_stick, keys, sample, spartan, standing};

    const POOL: u32 = 0x5000;
    const BIPED_BODY: u32 = 0x2_0000;
    const STICK_BODY: u32 = 0x3_0000;
    /// Where the rows start in each body.
    const ROWS_AT: u32 = 0x400;
    const BODY_LEN: u32 = 0x1000;
    const AT: [f32; 3] = [12.0, -7.0, 3.0];

    struct World {
        m: FakeGuest,
        biped: u32,
        stick: u32,
        stick_header: u32,
    }

    fn put_rows(m: &mut FakeGuest, body: u32, rows: &[NodeMatrix]) {
        m.put_u16(
            body + Object::NODES_SIZE.offset,
            (rows.len() as u32 * ROW) as u16,
        )
        .put_u16(body + Object::NODES_OFFSET.offset, ROWS_AT as u16)
        .put(body + ROWS_AT, &bytes_of(rows));
    }

    /// A biped standing with a stick in its hand, each a live object
    /// whose body is filled with a pattern around its rows.
    fn world(sk: &Skeleton) -> World {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, POOL, 2);
        let (biped, biped_header) = fake::push(&mut m, &pool);
        let (stick, stick_header) = fake::push(&mut m, &pool);
        m.put_u32(points::OBJECTS.base, POOL);
        for (header, kind, body) in [
            (biped_header.addr, objects::BIPED, BIPED_BODY),
            (stick_header.addr, objects::WEAPON, STICK_BODY),
        ] {
            let pattern: Vec<u8> = (0..BODY_LEN).map(|i| (i * 7 + body) as u8).collect();
            m.put(body, &pattern)
                .put_u8(header + ObjectHeader::KIND.offset, kind)
                .put_u16(header + ObjectHeader::BODY_SIZE.offset, BODY_LEN as u16)
                .put_u32(header + ObjectHeader::BODY.offset, body);
        }
        put_rows(&mut m, BIPED_BODY, &standing(sk, 1.0, AT));
        put_rows(&mut m, STICK_BODY, &carried_stick(AT));
        World {
            m,
            biped: biped.raw(),
            stick: stick.raw(),
            stick_header: stick_header.addr,
        }
    }

    fn bodies(m: &FakeGuest) -> Vec<u8> {
        let mut all = m.bytes(BIPED_BODY, BODY_LEN as usize).unwrap();
        all.extend(m.bytes(STICK_BODY, BODY_LEN as usize).unwrap());
        all
    }

    fn rider(w: &World, mounted: f32) -> Ridden {
        Ridden {
            slot: 0,
            local: true,
            unit: w.biped,
            weapon: w.stick,
            charge: 0,
            sample: sample(mounted, 0.5, 1.0, None),
        }
    }

    #[test]
    fn the_pose_uses_the_native_object_copy() {
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry
            .add(&hooks::from_fn("pogo-view", install_hooks))
            .unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        assert_eq!(plan.render_rows.len(), 1);
        assert_eq!(plan.render_rows[0].at, hooks::render_rows::At::Poses);
    }

    #[test]
    fn rows_go_to_bytes_and_back() {
        let sk = spartan();
        let rows = standing(&sk, 0.3, AT);
        let bytes = bytes_of(&rows);
        assert_eq!(bytes.len(), rows.len() * ROW as usize);
        assert_eq!(rows_of(&bytes), rows);
        // The guest's order: scale, forward, left, up, position.
        assert_eq!(bytes[..4], rows[0].scale.to_le_bytes());
        assert_eq!(bytes[4..8], rows[0].forward[0].to_le_bytes());
        assert_eq!(bytes[0x28..0x2c], rows[0].position[0].to_le_bytes());
    }

    #[test]
    fn both_objects_are_posed_only_in_the_frame_copy() {
        let sk = spartan();
        let w = world(&sk);
        let before = bodies(&w.m);
        let mut frame = w.m.clone();
        let r = rider(&w, 1.0);
        assert!(pose_rider(&mut frame, &r, &sk, keys()));
        let posed = pose(
            &sk,
            keys(),
            &RIG,
            &standing(&sk, 1.0, AT),
            &carried_stick(AT),
            &r.sample,
        )
        .unwrap();
        assert_eq!(
            read(&frame, w.biped, objects::BIPED).unwrap().1,
            posed.biped
        );
        assert_eq!(
            read(&frame, w.stick, objects::WEAPON).unwrap().1,
            posed.stick
        );
        let mut expected = before.clone();
        for (start, rows) in [(0, &posed.biped[..]), (BODY_LEN, &posed.stick[..])] {
            let at = (start + ROWS_AT) as usize;
            let bytes = bytes_of(rows);
            expected[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        assert_ne!(expected, before);
        assert_eq!(bodies(&frame), expected);
        assert_eq!(bodies(&w.m), before);
    }

    #[test]
    fn a_failed_rider_write_does_not_leave_the_stick_posed() {
        struct RefuseBiped(FakeGuest);
        impl GuestMemory for RefuseBiped {
            fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
                self.0.read(addr, buf)
            }

            fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::Fault> {
                if addr == BIPED_BODY + ROWS_AT {
                    return Err(guest_layout::Fault {
                        addr,
                        len: data.len() as u32,
                        write: true,
                    });
                }
                self.0.write(addr, data)
            }
        }
        let sk = spartan();
        let w = world(&sk);
        let mut frame = RefuseBiped(w.m.clone());
        assert!(!pose_rider(&mut frame, &rider(&w, 1.0), &sk, keys()));
        assert_eq!(bodies(&frame.0), bodies(&w.m));
    }

    #[test]
    fn a_carried_stick_poses_both_objects_with_the_piston_out() {
        use crate::pogo_pose::{RIGHT, attach, mirror};

        let sk = spartan();
        let mut w = world(&sk);
        let before = bodies(&w.m);
        let mut r = rider(&w, 0.0);
        r.sample.compress = 0.0;
        r.sample.phase = crate::pogo::Phase::Carried;
        assert!(pose_rider(&mut w.m, &r, &sk, keys()));
        let after = bodies(&w.m);
        let split = BODY_LEN as usize;
        assert_ne!(after[..split], before[..split]);
        assert_ne!(after[split..], before[split..]);
        let (_, rows) = read(&w.m, w.stick, objects::WEAPON).unwrap();
        // The shaft slopes back at 60 degrees from vertical. Check
        // contact on the two objects as read back from the frame copy.
        assert!((rows[0].up[2] - 0.5).abs() < 1e-5);
        let (_, biped) = read(&w.m, w.biped, objects::BIPED).unwrap();
        let hand = sk.roles().unwrap().arms[RIGHT].end;
        let palm = attach(
            &biped[hand],
            &sk.bones()[hand].rest,
            mirror(keys().mounted.palm, RIGHT),
        );
        let grip = rows[0].point(RIG.grip_r);
        for (a, b) in palm.into_iter().zip(grip) {
            assert!((a - b).abs() < 1e-5);
        }
        assert_eq!(rows[1], crate::pogo_pose::piston_row(&rows[0], &RIG, 0.0));
    }

    #[test]
    fn a_stale_handle_or_invalid_block_leaves_both_objects_alone() {
        let sk = spartan();
        let w = world(&sk);
        let r = rider(&w, 1.0);
        let unchanged = |mut frame: FakeGuest, r: &Ridden| {
            let before = bodies(&frame);
            assert!(!pose_rider(&mut frame, r, &sk, keys()));
            assert_eq!(bodies(&frame), before);
        };
        unchanged(
            w.m.clone(),
            &Ridden {
                unit: 0xdead_0005,
                ..r
            },
        );
        unchanged(
            w.m.clone(),
            &Ridden {
                weapon: r.unit,
                ..r
            },
        );
        let mut frame = w.m.clone();
        frame.put_u16(w.stick_header + ObjectHeader::SALT.offset, 0x7777);
        unchanged(frame, &r);
        let mut frame = w.m.clone();
        frame.put_u8(w.stick_header + ObjectHeader::KIND.offset, objects::BIPED);
        unchanged(frame, &r);
        for (body, field, value) in [
            (STICK_BODY, Object::NODES_SIZE.offset, ROW),
            (STICK_BODY, Object::NODES_SIZE.offset, ROW * 3),
            (STICK_BODY, Object::NODES_SIZE.offset, ROW * 2 + 1),
            (STICK_BODY, Object::NODES_OFFSET.offset, BODY_LEN - ROW),
            (
                BIPED_BODY,
                Object::NODES_SIZE.offset,
                (sk.len() as u32 - 1) * ROW,
            ),
            (BIPED_BODY, Object::NODES_OFFSET.offset, 0),
        ] {
            let mut frame = w.m.clone();
            frame.put_u16(body + field, value as u16);
            unchanged(frame, &r);
        }
    }

    #[test]
    fn no_map_and_no_tags_poses_no_one() {
        let sk = spartan();
        let w = world(&sk);
        let mut frame = w.m.clone();
        pose_all(&mut frame, &FakeGuest::new(), &[rider(&w, 1.0)], keys());
        assert_eq!(bodies(&frame), bodies(&w.m));
    }
}
