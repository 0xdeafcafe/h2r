//! The Shadow carries a vehicle in a real unit seat. No transform updates
//! for the child, no global seat edits, and no search for a loose Ghost.
use super::*;
use crate::firefight::pods;
use guest_layout::{tags::GroupTag, view::Tags};

#[derive(Clone, Copy)]
pub(super) struct Kit {
    pub(super) tag: u32,
    label: u32,
}

// Supplied 03a_oldmombasa Creep. The same row's name and attachment
// marker must match. Passenger and turret seats are not cargo hardpoints.
const CARGO_SEAT: u32 = 12;
const STRIDE: u32 = 0xb0;

fn seating(m: &dyn GuestMemory, base: u32, driver: u32, load: u32, variant: u32) -> Option<()> {
    let count = m.u32(base.checked_add(0x1c8)?).ok()?;
    let rows = m.u32(base.checked_add(0x1cc)?).ok()?;
    if count != CARGO_SEAT + 1
        || rows == 0
        || driver == load
        || [driver, load, variant].contains(&0)
    {
        return None;
    }
    let seat = rows.checked_add(CARGO_SEAT * STRIDE)?;
    (m.u32(base.checked_add(0x30)?).ok()? == variant
        && m.u32(rows.checked_add(4)?).ok()? == driver
        && m.u32(seat.checked_add(4)?).ok()? == load
        && m.u32(seat.checked_add(8)?).ok()? == load)
        .then_some(())
}

pub(super) fn kit(m: &dyn GuestMemory, tag: u32, rider: u32) -> Result<Kit, String> {
    let sid = |name| {
        sim_bridge::step_structure::string_id(m, name)
            .flatten()
            .ok_or_else(|| format!("missing Shadow string {name}"))
    };
    let driver = sid("creep_d")?;
    let label = sid("creep_sc01")?;
    let base = Tags
        .get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi"))
        .ok()
        .flatten()
        .filter(|a| *a != 0)
        .ok_or("missing Shadow definition")?;
    seating(m, base, driver, label, sid("cargo")?).ok_or("Shadow has no compatible cargo bay")?;
    let (objects::BIPED, body) = objects::get(m, DatumHandle(rider))
        .ok()
        .flatten()
        .ok_or("missing transit driver")?
    else {
        return Err("invalid Shadow driver".into());
    };
    if pods::takes_seat(m, body.addr, driver) != Some(true) {
        return Err("transit actor cannot drive a Shadow".into());
    }
    Ok(Kit { tag, label })
}

// The Shadow's 2.35 WU bound is longer and wider than an escort.
// Probe along and across the actual road heading, including the corners.
pub(super) fn clear(m: &dyn GuestMemory, [x, y, z]: Point, next: Point) -> Result<(), String> {
    let [u, v, _] = along([x, y, z], next, 1.);
    for a in [-2., -1., 0., 1., 2.] {
        for b in [-0.88, 0., 0.88] {
            clearance(
                m,
                [x + a * u - b * v, y + a * v + b * u, z],
                false,
                3.,
                None,
            )?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Payload {
    vehicle: u32,
    tag: u32,
    seat: u32,
    phase: &'static str,
}

impl Payload {
    fn aboard(self, m: &dyn GuestMemory, parent: u32) -> Option<bool> {
        let Some((kind, child)) = objects::get(m, DatumHandle(self.vehicle)).ok()? else {
            return Some(false);
        };
        if child.parent(m).ok()? != Some(DatumHandle(parent)) {
            return Some(false);
        }
        // A child in an unexpected seat is still attached. Do not move
        // or retire that carrier until the relationship is clear.
        (kind == objects::VEHICLE
            && child.definition(m).ok()? == Some(DatumHandle(self.tag))
            && i32::from(Unit::at(child.addr).seat(m).ok()?) == self.seat as i32)
            .then_some(true)
    }

    pub(super) fn safe(self, m: &dyn GuestMemory, parent: u32) -> bool {
        match self.aboard(m, parent) {
            Some(false) => true, // A detached Ghost belongs to the world.
            Some(true) => ship::free_seats(m, self.vehicle, 1) == Some(1),
            None => false,
        }
    }

    pub(super) fn observe(&mut self, m: &dyn GuestMemory, parent: u32) {
        if self.phase != "released" {
            self.phase = match self.aboard(m, parent) {
                Some(true) => "aboard",
                Some(false) => "released",
                None => "unknown",
            };
        }
    }
}

impl Job {
    pub(super) async fn load_ghost(
        &self,
        cx: &Cx,
        scratch: u32,
        carrier: Rider,
        kit: Kit,
        tag: u32,
        road: &[Point],
    ) -> Result<(), String> {
        // Stage a fresh, empty Ghost between the lead vehicle and the first
        // escort, on a separate checked point. Seat it within this guest job.
        let [x, y, z] = road[3];
        let floor = guest::ground(cx, scratch, [x, y], z + 2., z - 2.)
            .await
            .map_err(|e| e.to_string())?
            .filter(|f| (*f - z).abs() < 1.25)
            .ok_or("Ghost cargo has no staging surface")?;
        let at = [x, y, floor + 0.45];
        cx.read(|m| {
            self.authorize(m, true)?;
            if carrier.body(m).is_none()
                || !body(m, None).is_some_and(|p| distance2(at, p.at) > 18. * 18.)
            {
                return Err("Shadow unavailable for loading".into());
            }
            clearance(m, [x, y, floor], false, 2., None)
        })?;
        let axes = (along(at, road[4], 1.), [0., 0., 1.]);
        let id = calls::spawn(cx, scratch, tag, at, Some(axes))
            .await
            .map_err(|e| format!("Ghost cargo creation: {e:?}"))?
            .map_err(|e| e.message)?;
        let mut cargo = Payload {
            vehicle: id,
            tag,
            seat: CARGO_SEAT,
            phase: "unseated",
        };
        let ready = cx.read(|m| {
            self.authorize(m, true)?;
            let empty = flyover::owned(m, id, tag).map_err(|e| e.message)?;
            Ok::<_, String>(empty && carrier.body(m).is_some())
        })?;
        if ready {
            let result = cx
                .call(
                    GuestCall::new(points::UNIT_ENTER_VEHICLE.base)
                        .ebx(carrier.vehicle)
                        .args([id, kit.label]),
                )
                .await;
            let aboard = cx.read(|m| cargo.aboard(m, carrier.vehicle));
            if aboard != Some(false) {
                cargo.phase = if aboard.is_some() {
                    "aboard"
                } else {
                    "unknown"
                };
                let mut r = self.roster();
                let lead = r
                    .convoy
                    .vehicles
                    .iter_mut()
                    .find(|r| r.vehicle == carrier.vehicle)
                    .ok_or("missing Shadow in convoy")?;
                lead.cargo = Some(cargo);
                return aboard
                    .map(|_| ())
                    .ok_or_else(|| "Shadow cargo seat unverified".into());
            }
            if let Err(e) = result {
                self.discard_cargo(cx, cargo).await?;
                return Err(format!("Shadow cargo seat: {e:?}"));
            }
        }
        self.discard_cargo(cx, cargo).await?;
        Err("Shadow cargo seat declined".into())
    }

    // Only the just-spawned, unparented, unclaimed staging object can be
    // rolled back. Never reclaim a delivered Ghost on a later update.
    async fn discard_cargo(&self, cx: &Cx, cargo: Payload) -> Result<(), String> {
        let remove = cx.read(|m| {
            self.authorize(m, false)?;
            flyover::owned(m, cargo.vehicle, cargo.tag).map_err(|e| e.message)
        })?;
        if remove {
            cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([cargo.vehicle]))
                .await
                .map_err(|e| format!("Ghost cargo rollback: {e:?}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn only_a_cargo_shadow_with_the_matching_seat_and_marker_accepts_a_ghost() {
        let mut m = FakeGuest::new();
        let base = 0x3000;
        let seats = 0x5000;
        let last = seats + 12 * 0xb0;
        m.put_u32(base + 0x30, 103)
            .put_u32(base + 0x1c8, 13)
            .put_u32(base + 0x1cc, seats)
            .put_u32(seats + 4, 101)
            .put_u32(last + 4, 102)
            .put_u32(last + 8, 102);
        assert!(seating(&m, base, 101, 102, 103).is_some());
        for at in [base + 0x30, base + 0x1c8, seats + 4, last + 4, last + 8] {
            let mut bad = m.clone();
            bad.put_u32(at, 0);
            assert!(seating(&bad, base, 101, 102, 103).is_none());
        }
        assert!(seating(&m, base, 102, 101, 103).is_none());
    }
}
