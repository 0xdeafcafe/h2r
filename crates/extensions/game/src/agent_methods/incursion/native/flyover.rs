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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Aircraft {
    Banshee,
    Phantom,
    Pelican,
}

impl Aircraft {
    fn ticks(self) -> u32 {
        match self {
            Self::Banshee => TICKS,
            Self::Phantom | Self::Pelican => 420,
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Banshee => r"objects\vehicles\banshee\banshee",
            Self::Phantom => r"objects\vehicles\phantom\phantom",
            Self::Pelican => r"objects\vehicles\pelican\pelican",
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
        .find_map(|&kind| lookup(kind.tag()).map(|tag| (kind, tag)))
}

fn route(x: f32, dir: i8, roof: f32) -> Option<[Point; 2]> {
    // Keep both ends inside content/new-map/incursion.yaml's play volume.
    let z = (roof + MARGIN).max(28.);
    let side = 172. * f32::from(dir);
    (matches!(dir, -1 | 1) && roof.is_finite() && z <= 145. && (0.0..=1280.0).contains(&x))
        .then_some([[x, -side, z], [x, side, z]])
}

fn path(job: &Job, dir: i8) -> Option<[Point; 2]> {
    // Cross beyond the objective so a player approaching along +X can
    // actually see the pass without looking straight up.
    let x = job.intent.deck[0] + 16.;
    let mut roof = job.intent.deck[2];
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
    route(x, dir, roof)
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
    if header.kind(m).map_err(read)? != objects::VEHICLE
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
            ship::put_ship(&cx, p)
                .await
                .map_err(|e| unavailable(e.to_string()))?;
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
            "role":self.role,"variant":self.variant,"aircraft":self.aircraft})
    }

    // Drain every submitted call, including a launch racing Stop. An
    // optional launch/flight refusal must not block objective progress.
    // Once we own an aircraft, cleanup must complete before retirement.
    pub(super) fn advance(&mut self, job: &Job, calls: &Shared, tick: u64) -> Result<bool, String> {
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
                    if let Action::Launch(path) = action {
                        self.phase = "flying";
                        let ticks = self.aircraft.expect("selected before launch").ticks();
                        if let Err(e) = self.flights.begin(object, &path, tick, ticks) {
                            self.error = Some(e.to_string());
                        }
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
                    forward: s.forward,
                })
            } else {
                self.phase = "removing";
                Action::Remove(id)
            }
        } else if self.phase == "ready" && !stop {
            let Some((aircraft, tag)) = select(self.role, self.variant, |name| {
                sim_bridge::tag_names::datum_of(name, *b"vehi")
            }) else {
                self.phase = "missing_tag";
                return Ok(true);
            };
            self.aircraft = Some(aircraft);
            let Some(path) = path(job, self.dir) else {
                self.phase = "no_clearance";
                return Ok(true);
            };
            self.tag = tag;
            self.phase = "launching";
            Action::Launch(path)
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
        let base = |name: &str| (name == Banshee.tag()).then_some(2);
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
