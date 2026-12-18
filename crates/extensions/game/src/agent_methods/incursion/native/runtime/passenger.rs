//! A single optional passenger belongs to the opening, outside either
//! encounter bank. No orders, kill counters, replacement or squad erases.
use super::super::flyover::{self, FlightOwner};
use super::*;
use agent::hot::region::OPENING_SLOT;
use guest_layout::{DatumHandle, Unit, points, tags::GroupTag, view::Tags};

// Resolve the extra scenario row into an unused index in a private copy
// of the fixed-size guest kit. The two combat banks keep all their posts.
const LOCAL: usize = MAX_DEFENDERS + 1;

fn passenger_kit(m: &dyn GuestMemory) -> Result<(KitLayout, u16, u16), String> {
    let mut k = kit(m, 1)?;
    let marine = campaign_classes(m, &k)?[0];
    let records = agent::sim::ai::squads(m).map_err(|e| format!("{e:?}"))?;
    let name = format!("ff_slot_{OPENING_SLOT:02}");
    let mut rows = records.iter().filter(|(r, _)| r.name == name);
    let row = &rows.next().ok_or("missing opening squad")?.0;
    if row.starts == 0 || usize::from(row.index) != OPENING_SLOT || rows.next().is_some() {
        return Err("invalid opening squad".into());
    }
    owned_slot(m, row.index, &[])?;
    k.squads[LOCAL] = Some(row.index);
    Ok((k, row.index, marine))
}

pub(in super::super) fn driving(m: &dyn GuestMemory, car: u32) -> bool {
    body(m, None).is_some_and(|p| {
        p.body.parent(m).ok() == Some(Some(DatumHandle(car)))
            && Unit::at(p.body.addr).seat(m).ok() == Some(0)
    })
}

fn seat(m: &dyn GuestMemory, car: u32, tag: u32, pad: Point) -> Option<u32> {
    let (objects::VEHICLE, b) = objects::get(m, DatumHandle(car)).ok()?? else {
        return None;
    };
    // Boarding never grants motion or deletion rights. An early driver
    // can already be in seat zero when the passenger reaches the car.
    if b.definition(m).ok()? != Some(DatumHandle(tag))
        || b.parent(m).ok()?.is_some()
        || b.damage_flags(m).ok()? & guest_layout::object::DEPLETED != 0
        || !(distance2(b.position(m).ok()?, pad) <= 0.35 * 0.35)
    {
        return None;
    }
    if driving(m, car) {
        if crate::firefight::ship::free_seats(m, car, 2)? != 1 {
            return None;
        }
    } else if !flyover::owned(m, car, tag).ok()? {
        return None;
    }
    let base = Tags
        .get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi"))
        .ok()??;
    if base == 0 || m.u32(base.checked_add(0x1c8)?).ok()? < 2 {
        return None;
    }
    let seats = m.u32(base.checked_add(0x1cc)?).ok()?;
    let sid = sim_bridge::step_structure::string_id(m, "warthog_p").flatten()?;
    (seats != 0 && sid != 0 && m.u32(seats.checked_add(0xb0 + 4)?).ok()? == sid).then_some(sid)
}

fn rider(m: &dyn GuestMemory, unit: u32, team: u8, car: Option<u32>) -> Option<()> {
    let (objects::BIPED, b) = objects::get(m, DatumHandle(unit)).ok()?? else {
        return None;
    };
    let u = Unit::at(b.addr);
    (u.player(m).ok()?.is_none()
        && u.team(m).ok()? == i16::from(team)
        && b.damage_flags(m).ok()? & guest_layout::object::DEPLETED == 0
        && b.parent(m).ok()? == car.map(DatumHandle)
        && (car.is_none() || u.seat(m).ok()? == 1))
        .then_some(())
}

async fn enter(cx: &Cx, car: u32, label: u32, unit: u32, team: u8) -> Result<bool, String> {
    cx.call(
        GuestCall::new(points::UNIT_ENTER_VEHICLE.base)
            .ebx(car)
            .args([unit, label]),
    )
    .await
    .map_err(|e| format!("passenger boarding: {e:?}"))?;
    Ok(cx.read(|m| rider(m, unit, team, Some(car)).is_some()))
}

// Native AI can get out of an empty vehicle. On the first driver entry,
// offer the same Marine a lift if still standing right beside the car.
pub(in super::super) async fn rejoin(
    owner: impl FlightOwner,
    car: u32,
    tag: u32,
    pad: Point,
    [actor, unit]: [u32; 2],
    cx: Cx,
) -> Result<Value, String> {
    let (label, team) = cx.read(|m| {
        owner.authorize_flight(m, true)?;
        no_waves()?;
        let team = local_team(m)?;
        let rows = actors(m)?;
        if !driving(m, car)
            || !rows.iter().any(|a| {
                a.datum == actor
                    && a.unit == unit
                    && usize::from(a.squad) == OPENING_SLOT
                    && a.team == team
            })
            || rider(m, unit, team, None).is_none()
        {
            return Err("driver or waiting Marine changed".to_owned());
        }
        let label = seat(m, car, tag, pad).ok_or("passenger seat unavailable")?;
        let (_, b) = objects::get(m, DatumHandle(unit))
            .map_err(|e| format!("passenger: {e:?}"))?
            .ok_or("missing Marine")?;
        let at = b.position(m).map_err(|e| format!("passenger: {e:?}"))?;
        if !(distance2(at, pad) <= 1.5 * 1.5) {
            return Err("Marine left the pad".into());
        }
        Ok((label, team))
    })?;
    Ok(json!(if enter(&cx, car, label, unit, team).await? {
        "aboard"
    } else {
        "on_foot"
    }))
}

pub(in super::super) async fn board(
    owner: impl FlightOwner,
    car: u32,
    tag: u32,
    pad: Point,
    cx: Cx,
    scratch: u32,
) -> Result<Value, String> {
    let (k, squad, marine, team, label) = cx.read(|m| {
        owner.authorize_flight(m, true)?;
        no_waves()?;
        let (k, squad, marine) = passenger_kit(m)?;
        let label = seat(m, car, tag, pad).ok_or("passenger seat unavailable")?;
        Ok::<_, String>((k, squad, marine, local_team(m)?, label))
    })?;
    if opposed(&cx, team, team).await? {
        return Err("invalid passenger allegiance".into());
    }
    // On a low departure the Pelican's bounds can still cover one
    // shoulder. Check both shoulders before giving up on the passenger.
    let [x, y, z] = pad;
    let mut boarding = None;
    for side in [y - 2., y + 2.] {
        let Some(floor) = guest::ground(&cx, scratch, [x, side], z + 1., z - 1.)
            .await
            .map_err(|e| e.to_string())?
            .filter(|h| (h - z).abs() < 0.2)
        else {
            continue;
        };
        let candidate = [x, side, floor];
        if cx
            .read(|m| obstacle(m, candidate, false, 1.6, None))?
            .is_none()
        {
            boarding = Some(candidate);
            break;
        }
    }
    let point = boarding.ok_or("no clear boarding point beside the Warthog")?;
    let spot =
        ::firefight::Spot::from_world(point, Some(0.), Some(0.)).map_err(|e| e.to_string())?;
    let p = Placement {
        slot: LOCAL as u8,
        character: 1,
        count: 1,
        zone: ::firefight::NO_ZONE,
        team,
        weapon_tier: 0,
        at: Some(spot),
    };
    cx.write(|m| {
        owner.authorize_flight(m, true)?;
        no_waves()?;
        owned_slot(m, squad, &[])?;
        if seat(m, car, tag, pad) != Some(label) {
            return Err("ride left the pad".into());
        }
        clear_post(m, point)?;
        guest::switch_ai_on(m).map_err(|e| format!("{e:?}"))?;
        active(m)
    })?;
    guest::place_incursion_marine(&cx, &k, p, spot, scratch)
        .await
        .map_err(|e| e.to_string())?;
    let a = cx.read(|m| {
        owner.authorize_flight(m, true)?;
        let rows = actors(m)?;
        let mut added = rows.iter().filter(|a| a.squad == squad);
        let a = *added.next().ok_or("no passenger placed")?;
        if added.next().is_some()
            || a.character != marine
            || a.team != team
            || distance2(a.position, point) > 0.25
            || rider(m, a.unit, team, None).is_none()
            || seat(m, car, tag, pad) != Some(label)
        {
            return Err("passenger or vehicle changed before boarding".to_string());
        }
        Ok(a)
    })?;
    let seated = enter(&cx, car, label, a.unit, team).await?;
    Ok(
        json!({"actor":a.datum,"unit":a.unit,"team":team,"squad":squad,
        "phase":if seated {"aboard"} else {"on_foot"}}),
    )
}
