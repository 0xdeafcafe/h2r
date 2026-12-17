//! One optional unpiloted crossing using the ship flight runtime. The
//! Director chooses a role, variant and sign. Only the host picks a tag and path.
use super::*;
use crate::{
    firefight::ship::{self, ShipPut},
    rules::world::vehicles::Flights,
};
use guest_layout::{DatumHandle, entry::GuestCall, object::DEPLETED, tags::GroupTag, view::Tags};

const TICKS: u32 = 300;
const MARGIN: f32 = 12.;

use super::super::ford::air::{
    Craft as Aircraft,
    live::{HOVER, Route, Stage},
};

impl Aircraft {
    fn ticks(self) -> u32 {
        match self {
            Self::Banshee => TICKS,
            Self::Phantom | Self::Pelican => 420,
        }
    }
}

fn select(
    role: FlyoverRole,
    variant: u8,
    lookup: impl Fn(&str) -> Option<u32>,
) -> Option<(Aircraft, u32)> {
    use Aircraft::*;
    // Fit may have dropped one or both transports. Never put a hostile
    // aircraft in the sky in response to a request for friendly support.
    let candidates: &[Aircraft] = match role {
        FlyoverRole::None => &[],
        FlyoverRole::Support => &[Pelican],
        FlyoverRole::Pressure if variant >= 128 => &[Phantom, Banshee],
        FlyoverRole::Pressure => &[Banshee, Phantom],
    };
    candidates
        .iter()
        .find_map(|&kind| lookup(kind.path()).map(|tag| (kind, tag)))
}

fn route(x: f32, dir: i8, roof: f32) -> Option<[Point; 2]> {
    // Keep both ends inside content/new-map/incursion.yaml's play volume.
    let z = (roof + MARGIN).max(28.);
    let side = 172. * f32::from(dir);
    (matches!(dir, -1 | 1) && roof.is_finite() && z <= 145. && (0.0..=1280.0).contains(&x))
        .then_some([[x, -side, z], [x, side, z]])
}

fn path(m: &dyn GuestMemory, tag: u32, at: Point, dir: i8) -> Option<Route> {
    use guest_layout::{ObjectHeader, object::ObjectType};
    let [x, y, mut roof] = at;
    let def = Tags
        .get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi"))
        .ok()??;
    if def == 0 {
        return None;
    }
    let bound = m.f32(def + 4).ok()?;
    let offset = m.vec3(def + 8).ok()?;
    let radius = bound + distance2(offset, [0.; 3]).sqrt();
    if !(bound > 0. && radius < MARGIN) {
        return None;
    }
    let pool = objects::array(m).ok()??;
    for row in pool.live_iter_all(m).ok()? {
        let (_, header) = row.ok()?;
        let h = ObjectHeader::at(header.addr);
        if !matches!(
            h.object_type(m).ok()?,
            Some(
                ObjectType::Biped
                    | ObjectType::Vehicle
                    | ObjectType::Machine
                    | ObjectType::Scenery
                    | ObjectType::Crate
            )
        ) {
            continue;
        }
        let obj = h.object(m).ok()??;
        let [px, _, pz] = obj.bound_center(m).ok()?;
        let r = obj.bound_radius(m).ok()?;
        if ![px, pz, r].iter().all(|v| v.is_finite()) || r < 0. {
            return None;
        }
        if (x - px).abs() <= MARGIN + r {
            roof = roof.max(pz + r);
        }
    }
    for patch in agent::hot::patches::latest().2 {
        let (lo, hi) = patch.grid.bounds();
        if lo[0] <= x + MARGIN && hi[0] >= x - MARGIN {
            roof = roof.max(hi[2]);
        }
    }
    for instance in agent::hot::instances::latest().1 {
        for hull in instance.hulls {
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            let mut top = f32::NEG_INFINITY;
            for [px, _, pz] in hull.faces.into_iter().flat_map(|f| f.ring) {
                lo = lo.min(px);
                hi = hi.max(px);
                top = top.max(pz);
            }
            if lo <= x + MARGIN && hi >= x - MARGIN {
                roof = roof.max(top);
            }
        }
    }
    let [start, end] = route(x, dir, roof)?;
    Some(Route {
        start,
        hover: [x, y, start[2]],
        end,
    })
}

// OBJECT_SET_TRANSFORM retains velocity. Zero it before each put so an
// unpiloted vehicle cannot accumulate downwards speed through approach.
pub(in super::super) async fn put(cx: &Cx, p: ShipPut) -> Result<(), RpcError> {
    let zero = cx.entry().esp.wrapping_sub(12);
    cx.call(
        GuestCall::new(guest_layout::points::OBJECT_SET_VELOCITY.base)
            .eax(p.object)
            .ecx(zero)
            .edi(zero)
            .args([0, 0, 0, 0]),
    )
    .await
    .map_err(|e| unavailable(format!("aircraft velocity: {e:?}")))?;
    ship::put_ship(cx, p)
        .await
        .map_err(|e| unavailable(e.to_string()))
}

#[derive(Clone, Copy)]
pub(super) struct Station {
    pub id: u32,
    tag: u32,
    hover: Point,
}

impl Station {
    // Keep the entire clearance probe (1.6 tall with 0.55 radius)
    // below the hull, even on a high route over adjoining cliffs.
    pub(super) fn release_height(self, m: &dyn GuestMemory, floor: f32) -> Result<f32, String> {
        self.check(m)?;
        let (_, craft) = objects::get(m, DatumHandle(self.id))
            .map_err(|e| format!("supply aircraft: {e:?}"))?
            .ok_or("lost supply aircraft")?;
        let craft = guest_layout::Object::at(craft.addr);
        let center = craft
            .bound_center(m)
            .map_err(|e| format!("aircraft center: {e:?}"))?;
        let radius = craft
            .bound_radius(m)
            .map_err(|e| format!("aircraft radius: {e:?}"))?;
        let height = center[2] - radius - 2.5;
        if radius > 0. && (3.0..=160.).contains(&(height - floor)) {
            Ok(height)
        } else {
            Err("unsafe capsule release height".into())
        }
    }

    pub(super) fn check(self, m: &dyn GuestMemory) -> Result<(), String> {
        if owned(m, self.id, self.tag).map_err(|e| e.message)?
            && ship::ship_position(m, self.id).is_some_and(|p| distance2(p, self.hover) < 1.)
        {
            return Ok(());
        }
        Err("transport off station".into())
    }
}

// An occupied vehicle, attached object or wreck belongs to the world.
// A bad read never grants motion or erase authority.
pub(in super::super) fn owned(m: &dyn GuestMemory, id: u32, tag: u32) -> Result<bool, RpcError> {
    let read = |e| unavailable(format!("aircraft ownership: {e:?}"));
    let pool = objects::array(m)
        .map_err(read)?
        .ok_or_else(|| unavailable("missing object pool"))?;
    let Some(header) = pool.get(m, DatumHandle(id)).map_err(read)? else {
        return Ok(false);
    };
    let addr = header.body(m).map_err(read)?;
    if addr == 0 {
        return Err(unavailable("aircraft body unavailable"));
    }
    let body = objects::Body::at(addr);
    if guest_layout::ObjectHeader::at(header.addr)
        .flags(m)
        .map_err(read)?
        & guest_layout::object::header::DELETE
        != 0
        || header.kind(m).map_err(read)? != objects::VEHICLE
        || body.definition(m).map_err(read)? != Some(DatumHandle(tag))
        || body.parent(m).map_err(read)?.is_some()
        || body.damage_flags(m).map_err(read)? & DEPLETED != 0
    {
        return Ok(false);
    }
    ship::free_seats(m, id, 1)
        .map(|free| free == 1)
        .ok_or_else(|| unavailable("aircraft occupancy unavailable"))
}

#[derive(Clone, Copy)]
enum Action {
    Launch([Point; 2]),
    Fly(ShipPut),
    Remove(u32),
}

impl Action {
    async fn run(self, job: Job, tag: u32, cx: Cx, scratch: u32) -> Result<Value, RpcError> {
        cx.read(|m| job.authorize(m, !matches!(self, Self::Remove(_))))
            .map_err(unavailable)?;
        let id = match self {
            Self::Launch([start, end]) => {
                let root =
                    cx.read(|m| Tags.get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi")));
                if !matches!(root, Ok(Some(address)) if address != 0) {
                    return Err(unavailable("aircraft tag unavailable"));
                }
                let forward = [0., end[1].signum(), 0.];
                let id = calls::spawn(&cx, scratch, tag, start, Some((forward, [0., 0., 1.])))
                    .await
                    .map_err(|e| unavailable(format!("aircraft launch: {e:?}")))??;
                return Ok(json!(id));
            }
            Self::Fly(p) => p.object,
            Self::Remove(id) => id,
        };
        if !cx.read(|m| owned(m, id, tag))? {
            return Ok(Value::Null);
        }
        if let Self::Fly(p) = self {
            put(&cx, p).await?;
            return Ok(json!(id));
        }
        cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([id]))
            .await
            .map_err(|e| unavailable(format!("aircraft cleanup: {e:?}")))?;
        Ok(Value::Null)
    }
}

pub(super) struct Pass {
    dir: i8,
    role: FlyoverRole,
    variant: u8,
    aircraft: Option<Aircraft>,
    route: Option<Route>,
    stage: Stage,
    phase: &'static str,
    tag: u32,
    object: Option<u32>,
    pending: Option<(Action, PendingCall)>,
    flights: Flights,
    error: Option<String>,
}

impl Pass {
    pub(super) fn new(dir: i8, role: Option<FlyoverRole>, variant: u8) -> Self {
        Self {
            dir,
            role: role.unwrap_or(if dir == 0 {
                FlyoverRole::None
            } else {
                FlyoverRole::Pressure
            }),
            variant,
            aircraft: None,
            route: None,
            stage: Stage::Launch,
            phase: if dir == 0 { "off" } else { "ready" },
            tag: 0,
            object: None,
            pending: None,
            flights: Flights::default(),
            error: None,
        }
    }

    pub(super) fn view(&self) -> Value {
        json!({"direction":self.dir,"phase":self.phase,"object":self.object,"error":self.error,
            "role":self.role,"variant":self.variant,"aircraft":self.aircraft,
            "hover":self.route.map(|r| r.hover),"overhead":self.station().is_some()})
    }

    pub(super) fn select(&mut self) -> Option<Aircraft> {
        if self.phase == "ready" && self.aircraft.is_none() {
            if let Some((aircraft, tag)) = select(self.role, self.variant, |name| {
                sim_bridge::tag_names::datum_of(name, *b"vehi")
            }) {
                self.aircraft = Some(aircraft);
                self.tag = tag;
            } else {
                self.phase = "missing_tag";
            }
        }
        self.aircraft
    }

    pub(super) fn station(&self) -> Option<Station> {
        if self.phase != "hover" || self.error.is_some() {
            return None;
        }
        Some(Station {
            id: self.object?,
            tag: self.tag,
            hover: self.route?.hover,
        })
    }

    fn next(&mut self, object: u32, tick: u32) -> Result<(), String> {
        let craft = self.aircraft.ok_or("no selected craft")?;
        let route = self.route.ok_or("no flight path")?;
        let Some((stage, path, ticks)) = route.leg(
            self.stage,
            craft,
            (craft.ticks() - HOVER) / 2,
            craft.ticks(),
        ) else {
            self.stage = Stage::Removing;
            return Ok(());
        };
        self.stage = stage;
        self.phase = match stage {
            Stage::Hover => "hover",
            Stage::Inbound => "inbound",
            Stage::Outbound => "outbound",
            _ => "flying",
        };
        self.flights
            .begin(object, &path, tick, ticks)
            .map_err(|e| e.to_string())
    }

    // Drain every submitted call, including a launch racing Stop. An
    // optional launch/flight refusal must not block objective progress.
    // Once we own an aircraft, cleanup must complete before retirement.
    pub(super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        job: &Job,
        calls: &Shared,
        tick: u64,
        launch: Option<Point>,
    ) -> Result<bool, String> {
        let tick = tick as u32;
        let stop = job.cancelled.load(Ordering::Acquire) || !job.region.current();
        if let Some((action, ticket)) = &self.pending {
            let Some(answer) = ticket.outcome() else {
                return Ok(false);
            };
            let action = *action;
            self.pending = None;
            match answer {
                Err(e) if matches!(action, Action::Remove(_)) => return Err(e.message),
                Err(e) => {
                    self.error = Some(e.message);
                    self.phase = "failed";
                }
                Ok(id) => {
                    self.object = id.as_u64().map(|n| n as u32);
                    let Some(object) = self.object else {
                        self.phase = if matches!(action, Action::Remove(_)) {
                            "ended"
                        } else {
                            "released"
                        };
                        return Ok(true);
                    };
                    if self.flights.is_empty()
                        && !stop
                        && let Err(e) = self.next(object, tick)
                    {
                        self.error = Some(e);
                    }
                }
            }
        }
        let action = if let Some(id) = self.object {
            if !stop
                && self.error.is_none()
                && let Some(s) = self.flights.step(tick).steps.first()
            {
                Action::Fly(ShipPut {
                    object: id,
                    at: s.at,
                    forward: [0., f32::from(self.dir), 0.],
                })
            } else {
                self.phase = "removing";
                Action::Remove(id)
            }
        } else if self.phase == "ready"
            && !stop
            && let Some(at) = launch
            && self.select().is_some()
        {
            let Some(path) = path(m, self.tag, at, self.dir) else {
                self.phase = "no_clearance";
                return Ok(true);
            };
            self.route = Some(path);
            self.phase = "launching";
            Action::Launch([path.start, path.end])
        } else {
            return Ok(true);
        };
        let job = job.clone();
        let tag = self.tag;
        match calls::submit_incursion(calls, move |cx, scratch| {
            action.run(job.clone(), tag, cx, scratch)
        }) {
            Ok(ticket) => self.pending = Some((action, ticket)),
            Err(e) if matches!(action, Action::Remove(_)) => return Err(e),
            Err(e) => {
                self.error = Some(e);
                self.phase = "failed";
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{global, testing::FakeGuest, view::fake};

    #[test]
    fn optional_transports_preserve_the_requested_side() {
        use Aircraft::*;
        let all = |_: &str| Some(1);
        let base = |name: &str| (name == Banshee.path()).then_some(2);
        assert_eq!(select(FlyoverRole::None, 255, all), None);
        assert_eq!(select(FlyoverRole::Support, 0, all), Some((Pelican, 1)));
        assert_eq!(select(FlyoverRole::Support, 0, base), None);
        assert_eq!(select(FlyoverRole::Pressure, 127, all), Some((Banshee, 1)));
        assert_eq!(select(FlyoverRole::Pressure, 128, all), Some((Phantom, 1)));
        assert_eq!(select(FlyoverRole::Pressure, 128, base), Some((Banshee, 2)));
        assert!(Phantom.ticks() > Banshee.ticks());
    }

    #[test]
    fn move_and_remove_require_the_same_unoccupied_aircraft() {
        let mut m = FakeGuest::new();
        let units = fake::datums::<objects::Header>(&mut m, 0x2_0000, 8);
        m.put_u32(global::OBJECTS.base, units.array.addr);
        let (id, header) = fake::push(&mut m, &units);
        let tag = DatumHandle(0xe410_029c);
        let body = objects::Body::at(0x3_0000);
        m.map(body.addr, 0x1000);
        header.set_body(&mut m, body.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        body.set_definition(&mut m, Some(tag)).unwrap();
        body.set_parent(&mut m, None).unwrap();
        assert!(owned(&m, id.raw(), tag.raw()).unwrap());
        let station = Station {
            id: id.raw(),
            tag: tag.raw(),
            hover: [0., 0., 28.],
        };
        body.set_position(&mut m, station.hover).unwrap();
        m.put_f32(
            body.addr + guest_layout::Object::BOUND_CENTER.offset + 8,
            27.,
        );
        m.put_f32(body.addr + guest_layout::Object::BOUND_RADIUS.offset, 6.);
        assert_eq!(station.release_height(&m, 4.).unwrap(), 18.5);
        assert!(station.release_height(&m, 17.).is_err());
        let flags = header.addr + guest_layout::ObjectHeader::FLAGS.offset;
        m.put_u8(flags, guest_layout::object::header::DELETE);
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
        m.put_u8(flags, 0);
        assert!(!owned(&m, id.raw() ^ 0x1_0000, tag.raw()).unwrap());
        assert!(!owned(&m, id.raw(), tag.raw() ^ 1).unwrap());
        body.set_damage_flags(&mut m, DEPLETED).unwrap();
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
        body.set_damage_flags(&mut m, 0).unwrap();
        let (_, rider) = fake::push(&mut m, &units);
        let passenger = objects::Body::at(0x4_0000);
        m.map(passenger.addr, 0x1000);
        rider.set_body(&mut m, passenger.addr).unwrap();
        rider.set_kind(&mut m, objects::BIPED).unwrap();
        passenger.set_parent(&mut m, Some(id)).unwrap();
        assert!(!owned(&m, id.raw(), tag.raw()).unwrap());
    }

    #[test]
    fn both_transports_require_acknowledged_hover_before_deployment() {
        for (dir, role, craft) in [
            (1, FlyoverRole::Pressure, Aircraft::Phantom),
            (-1, FlyoverRole::Support, Aircraft::Pelican),
        ] {
            let mut pass = Pass::new(dir, Some(role), 200);
            let [start, end] = route(335., dir, 10.).unwrap();
            let hover = [335., -62., 28.];
            pass.aircraft = Some(craft);
            pass.route = Some(Route { start, hover, end });
            pass.object = Some(8);
            pass.next(8, 10).unwrap();
            assert_eq!(pass.flights.step(175).steps[0].at, hover);
            assert!(pass.station().is_none());
            pass.next(8, 183).unwrap();
            assert_eq!(pass.station().unwrap().id, 8);
            assert!(pass.flights.step(183 + HOVER - 1).arrived.is_empty());
            assert_eq!(pass.flights.step(183 + HOVER).arrived, [8]);
            pass.next(8, 184 + HOVER).unwrap();
            assert!(pass.station().is_none());
            assert_eq!(pass.flights.step(184 + HOVER + 165).steps[0].at, end);
        }
    }

    #[test]
    fn both_directions_cross_above_roofs_then_end() {
        for dir in [-1, 1] {
            let path = route(284., dir, 35.).unwrap();
            assert_eq!(path[0][1], -172. * f32::from(dir));
            let mut flights = Flights::default();
            flights.begin(8, &path, 10, TICKS).unwrap();
            let step = flights.step(10 + TICKS / 2).steps[0];
            assert_eq!(step.at, [284., 0., 47.]);
            assert_eq!(step.forward, [0., f32::from(dir), 0.]);
            assert_eq!(flights.step(10 + TICKS).arrived, [8]);
            assert!(flights.is_empty());
        }
        assert!(route(284., 1, 150.).is_none());
        assert!(route(284., 0, 0.).is_none());
    }
}
