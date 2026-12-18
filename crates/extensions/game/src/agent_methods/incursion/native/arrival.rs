//! Optional private opening delivery. The aircraft owns no encounter slot.
//! Keep the receipt after departure so a repeated request cannot pay twice.
use super::super::ford::pod::Pod;
use super::*;
use flyover::{FlightOwner, Pass};
use guest_layout::{ObjectHeader, object::ObjectType};
use reinforcement::Delivery;

const METHOD: &str = "incursion.arrival";
const LOADOUT: [&str; 5] = [
    r"objects\weapons\rifle\smg\smg",
    r"objects\weapons\rifle\plasma_rifle\plasma_rifle",
    r"objects\weapons\rifle\covenant_carbine\covenant_carbine",
    r"objects\weapons\pistol\needler\needler",
    r"objects\weapons\pistol\plasma_pistol\plasma_pistol",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: u64,
    weapon: String,
    rear: bool,
    dir: i8,
}

impl Request {
    fn weapon(&self) -> Result<&'static str, RpcError> {
        if !matches!(self.dir, -1 | 1) {
            return Err(invalid("arrival direction must be 1 or -1"));
        }
        LOADOUT
            .into_iter()
            .find(|&w| w == self.weapon)
            .ok_or_else(|| invalid("expected an opening secondary weapon"))
    }
}

// Both surveyed pad shoulders are centres of half-unit cells, on the
// low-to-high diagonal. The live collision trace confirms this floor
// again before either the capsule or its weapon enters the world.
fn pad(rear: bool) -> Option<Point> {
    let patch = agent::hot::patches::latest()
        .2
        .into_iter()
        .find(|p| p.solid && p.id == "live.0.ground.0.-1" && p.grid.at == [0, -1])?;
    let (c, r) = (if rear { 4 } else { 10 }, 55);
    let a = patch.grid.corner(c, r);
    let b = patch.grid.corner(c + 1, r + 1);
    let at = std::array::from_fn(|i| (a[i] + b[i]) * 0.5);
    (!patch.grid.hole(c, r) && at[2].abs() < 0.2).then_some(at)
}

#[derive(Clone)]
struct Owner {
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    team: u8,
    rear: bool,
    ground: Point,
}

impl FlightOwner for Owner {
    fn cancelled(&self) -> bool {
        !(self.current)()
    }

    fn authorize_flight(&self, m: &dyn GuestMemory, _: bool) -> Result<(), String> {
        if self.cancelled() || local_team(m)? != self.team {
            return Err("starter flight lost its private map or team".into());
        }
        Ok(())
    }
}

impl Delivery for Owner {
    fn supplied(&self, _: u32, _: u32, _: ObjectType) {}

    fn check_site(&self, m: &dyn GuestMemory, at: Point) -> Result<(), String> {
        if pad(self.rear) != Some(self.ground) {
            return Err("starter pad changed".into());
        }
        // clear_drop checks units, vehicles and crates. Leave the existing
        // rifle and any dropped equipment clear as well.
        let read = |e| format!("starter pickup check: {e:?}");
        let pool = objects::array(m).map_err(read)?.ok_or("missing object pool")?;
        let slots = local_weapon_slots(m)?;
        for entry in pool.live_iter_all(m).map_err(read)? {
            let (id, header) = entry.map_err(read)?;
            let h = ObjectHeader::at(header.addr);
            match h.object_type(m).map_err(read)? {
                Some(ObjectType::Weapon) if !slots.contains(&id.raw()) => {}
                Some(ObjectType::Equipment) => {}
                _ => continue,
            }
            let item = h.object(m).map_err(read)?.ok_or("missing pickup body")?;
            if item.parent(m).map_err(read)?.is_none() {
                let [x, y, z] = item.position(m).map_err(read)?;
                if (z - self.ground[2]).abs() < 2. && (at[0] - x).hypot(at[1] - y) < 1. {
                    return Err("starter shoulder occupied".into());
                }
            }
        }
        Ok(())
    }
}

struct Arrival {
    epoch: u64,
    owner: Owner,
    flight: Pass,
    departed: bool,
    weapon: &'static str,
    pod: Option<Pod>,
    error: Option<String>,
}

impl Arrival {
    fn marker(&self, m: &dyn GuestMemory) -> Option<hud_kit::IncursionObjective> {
        if self.departed || self.error.is_some() || self.owner.cancelled() {
            return None;
        }
        let player = body(m, None)?;
        if player.body.parent(m).ok()?.is_some() || !within(player.at, self.owner.ground, 18.) {
            return None;
        }
        let (label, at) = if let Some(pod) = &self.pod {
            if let Some(at) = pod.weapon() {
                let names = ["SMG", "Plasma rifle", "Carbine", "Needler", "Plasma pistol"];
                (names[LOADOUT.iter().position(|&w| w == self.weapon)?], at)
            } else {
                ("Weapon pod", pod.falling()?)
            }
        } else {
            ("Pelican", self.flight.incoming_pelican(m)?)
        };
        // A single arrow. Leave the Action prompt clear once within reach.
        if !at.into_iter().all(f32::is_finite) || distance2(player.at, at) < 0.4 * 0.4 {
            return None;
        }
        Some(crate::objective_hud::incursion("", None, (label, at), None, None))
    }

    fn view(&self) -> Value {
        json!({"accepted":true, "epoch":self.epoch, "weapon":self.weapon, "ground":self.owner.ground,
            "flight":self.flight.view(), "departed":self.departed, "pod":self.pod.as_ref().map(Pod::view),
            "error":self.error})
    }

    fn active(&self) -> bool {
        !self.departed || self.pod.as_ref().is_some_and(Pod::busy)
    }

    fn advance(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) {
        let ground = self.owner.ground;
        if !self.departed {
            match self.flight.advance(m, &self.owner, calls, tick, Some(ground)) {
                Ok(done) => self.departed = done,
                Err(reason) => {
                    self.error = Some(reason);
                    self.departed = true;
                }
            }
        }
        if let Some(pod) = &mut self.pod {
            if let Err(e) = pod.advance(m, calls, tick) {
                self.error = Some(e);
            }
        } else if !self.departed
            && let Some(station) = self.flight.station()
        {
            let mut pod = self.owner.pod(station, ground).starter(self.weapon);
            if let Err(e) = pod.start(m, calls, ground, tick) {
                self.error = Some(e);
            }
            self.pod = Some(pod);
        }
    }
}

pub(in super::super) fn install(agent: &Agent, calls: Shared) {
    let state = Arc::new(Mutex::new(None::<Arrival>));
    let start = state.clone();
    agent.refuse_while_loading(METHOD);
    agent.add_game_method(METHOD, Access::Act, move |params, ctx| {
        let req: Request = serde_json::from_value(params).map_err(|e| invalid(format!("{METHOD}: {e}")))?;
        let weapon = req.weapon()?;
        if req.epoch != ctx.edit_epoch()
            || !is_incursion(ctx.at.map.as_deref())
            || ctx.at.boundary != Boundary::Tick
            || ctx.at.phase != Phase::Gameplay
            || ctx.at.paused
        {
            return Err(unavailable(
                "requires the current unpaused Incursion gameplay tick",
            ));
        }
        let team = ctx.read_guest(local_team)?.map_err(unavailable)?;
        let mut slot = start.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = slot.as_ref().filter(|a| a.epoch == req.epoch) {
            return Ok(active.view());
        }
        if ctx.at.map_ticks > 600 {
            return Err(unavailable("the opening delivery window has closed"));
        }
        let Some(ground) = pad(req.rear) else {
            return Err(unavailable("missing starter pad"));
        };
        let owner = Owner {
            current: Arc::new(ctx.edit_epoch_guard()),
            team,
            rear: req.rear,
            ground,
        };
        let flight = ctx
            .read_guest(|m| {
                let player = body(m, None).ok_or("missing local player")?;
                if !within(player.at, ground, 24.) {
                    return Err("player left the starter pad".to_owned());
                }
                clear_drop(m, ground)?;
                owner.check_site(m, ground)?;
                Ok::<_, String>(
                    Pod::available(m, weapon)
                        .then(|| Pass::arrival(m, ground, req.dir))
                        .flatten(),
                )
            })?
            .map_err(unavailable)?;
        let Some(flight) = flight else {
            return Ok(json!({"accepted":false,"reason":"no equipped flight or safe approach"}));
        };
        let delivery = Arrival {
            epoch: req.epoch,
            owner,
            flight,
            departed: false,
            weapon,
            pod: None,
            error: None,
        };
        let result = delivery.view();
        *slot = Some(delivery);
        Ok(result)
    });
    let status = state.clone();
    agent.add_game_method("incursion.arrival.status", Access::Read, move |params, ctx| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Query {
            epoch: u64,
        }
        let q: Query = serde_json::from_value(params).map_err(|e| invalid(e.to_string()))?;
        if q.epoch != ctx.edit_epoch() || !is_incursion(ctx.at.map.as_deref()) {
            return Err(unavailable("expected the current Incursion epoch"));
        }
        let slot = status.lock().unwrap_or_else(|e| e.into_inner());
        Ok(slot
            .as_ref()
            .filter(|a| a.epoch == q.epoch)
            .map_or_else(|| json!({"epoch":q.epoch,"accepted":false}), Arrival::view))
    });
    agent.add_ticker(METHOD, move |ctx| {
        let mut slot = state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(a) = slot.as_mut() else { return };
        if ctx.edit_epoch() != a.epoch || !is_incursion(ctx.at.map.as_deref()) {
            hud_kit::set_incursion_supply(None);
            #[cfg(feature = "gpu")]
            crate::native_objects_glue::set_opening_formation(None);
            *slot = None;
            return;
        }
        if ctx.at.phase == Phase::Gameplay
            && ctx.at.boundary == Boundary::Tick
            && !ctx.at.paused
            && a.active()
        {
            let tick = ctx.at.ticks;
            let marker = ctx.read_guest(|m| {
                a.advance(m, &calls, tick);
                a.marker(m)
            }).unwrap_or_else(|e| {
                a.error = Some(e.message);
                None
            });
            hud_kit::set_incursion_supply(marker);
            #[cfg(feature = "gpu")]
            crate::native_objects_glue::set_opening_formation(
                if a.departed || a.error.is_some() || a.owner.cancelled() {
                    None
                } else {
                    a.flight.formation(tick as u32)
                },
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrival_only_accepts_a_starter_choice_and_a_crossing_direction() {
        let mut r = Request {
            epoch: 3,
            weapon: String::new(),
            rear: false,
            dir: 1,
        };
        for w in LOADOUT {
            r.weapon = w.into();
            for dir in [1, -1] {
                r.dir = dir;
                assert_eq!(r.weapon().unwrap(), w);
            }
            r.dir = 0;
            assert!(r.weapon().is_err());
        }
        r.dir = 1;
        r.weapon = r"objects\weapons\rifle\battle_rifle\battle_rifle".into();
        assert!(r.weapon().is_err());
        assert!(
            serde_json::from_value::<Request>(json!({"epoch":3,"weapon":LOADOUT[0],"rear":true,
            "dir":1,"position":[0.,0.,0.]}))
            .is_err()
        );
    }
}
