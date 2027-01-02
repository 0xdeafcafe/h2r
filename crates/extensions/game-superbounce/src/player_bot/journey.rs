//! `player.bot {"goal": "campaign"}`: the seat plays the level by itself
//! (docs/live/bots/journey.md). [`bot_journey::Journey`] decides; this
//! reads what the level offers the player from the guest and the script
//! runtime, and turns the answer into the brain's order and the action
//! button.

use std::collections::HashMap;
use std::sync::Arc;

use agent::campaign_route::{self, VolumeBox, waits::Rest};
use bot_journey::{Do, Door, Ground, Hint, Journey, Report, Sight, Thing, Vec3};
use bots::brain::Order;
use bots::cache::MapData;
use bots::vehicle::SeatRole;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::object::ObjectType;
use guest_layout::view::objects;

use super::View;
use super::asks::{self, Hands};

/// Ticks between looks at the things round it; its own place is read each
/// tick.
const LOOK: u32 = 10;
/// A device whose position changed by this much since the last look moves.
const MOVES: f32 = 0.001;
/// It rose or sank this much in a look without walking off: a lift.
const RISES: f32 = 0.05;
/// This many looks in a row (a second).
const RIDES: i32 = 3;
/// Ticks it stands in a script's place doing what is asked there, at most.
const STANDS: u32 = 1200;
/// It sank this much in one tick: it falls.
const FALLS: f32 = 0.12;
/// A nav point's builtins put it at a flag or an object, by argument.
const MARKERS: [&str; 6] = [
    "activate_nav_point_flag",
    "activate_nav_point_object",
    "activate_team_nav_point_flag",
    "activate_team_nav_point_object",
    "hud_activate_team_nav_point_flag",
    "hud_activate_team_nav_point_object",
];
/// The loaded structure's index (`engine::visibility_setup::points`).
pub(crate) const BSP_INDEX: u32 = 0x0046_86c4;

/// The map's nav mesh as the ground the journey walks.
struct Mesh<'a>(Option<&'a MapData>);

impl Ground for Mesh<'_> {
    fn ready(&self) -> bool {
        self.0.is_some()
    }

    fn on(&self, p: Vec3) -> Option<u32> {
        self.0?.nav.poly_near(p)
    }

    fn beside(&self, p: Vec3) -> Vec<(u32, Vec3)> {
        use bots::nav::{SNAP, SNAP_DOWN, SNAP_UP};
        self.0.map(|map| map.nav.around(p, SNAP, SNAP_UP, SNAP_DOWN)).unwrap_or_default()
    }

    fn near(&self, p: Vec3) -> Option<u32> {
        self.0?.nav.nearest(p, 6.0, 4.0, 8.0).map(|(i, _)| i)
    }

    fn next(&self, cell: u32, out: &mut Vec<u32>) {
        if let Some(map) = self.0 {
            // Ground the level's starts do not reach counts too: a script
            // or a vehicle can have taken the player there.
            out.extend(map.nav.out(cell).map(|e| e.to));
        }
    }

    fn middle(&self, cell: u32) -> Vec3 {
        self.0.and_then(|d| d.nav.polys.get(cell as usize)).map_or([0.0; 3], |p| p.center)
    }

    fn count(&self) -> u32 {
        self.0.map_or(0, |d| d.nav.polys.len() as u32)
    }
}

impl Mesh<'_> {
    /// The ground inside a script's place: each piece whose middle is in
    /// it, and what lies under its own middle.
    fn spots(&self, place: &VolumeBox) -> Vec<Vec3> {
        let Some(map) = self.0 else { return Vec::new() };
        let middle = place.floor();
        let holds = |p: Vec3| place.contains([p[0], p[1], p[2] + 0.1]);
        let spot = |poly: &bots::nav::Poly| {
            if holds(poly.center) {
                return Some(poly.center);
            }
            let under = poly.contains_xy(middle).then(|| [middle[0], middle[1], poly.z_at(middle)])?;
            holds(under).then_some(under)
        };
        map.nav.polys.iter().filter_map(spot).collect()
    }
}

/// Whether a body that went from `from` to `to` was lifted there: it went up
/// or down further than along. Stairs and ramps take it along as well.
fn is_carried(from: Vec3, to: Vec3) -> bool {
    let up = (to[2] - from[2]).abs();
    up > RISES && up > (to[0] - from[0]).hypot(to[1] - from[1])
}

/// How many looks in a row a floor has carried it the same way.
#[derive(Default)]
pub(super) struct Ride {
    from: Vec3,
    /// Above zero going up, below it going down.
    looks: i32,
}

impl Ride {
    /// Whether it rides at `at`: a jump, a fall and a step are over before
    /// [`RIDES`] looks agree.
    pub(super) fn step(&mut self, at: Vec3) -> bool {
        let way = if at[2] > self.from[2] { 1 } else { -1 };
        let carried = is_carried(self.from, at);
        self.from = at;
        self.looks = match carried {
            false => 0,
            true if self.looks * way < 0 => way,
            true => self.looks + way,
        };
        self.looks.abs() >= RIDES
    }
}

/// The parts of the level that don't move.
#[derive(Default)]
struct Places {
    boxes: Vec<Option<VolumeBox>>,
    names: Vec<(u16, String)>,
    /// Where each volume comes in the order the scripts tell the level.
    order: HashMap<u16, u32>,
    flags: Vec<(String, Vec3)>,
}

/// One seat's play through a level.
pub(super) struct Play {
    hints: bool,
    journey: Journey,
    map: Option<String>,
    mesh: Option<Arc<MapData>>,
    places: Option<Places>,
    sight: Sight,
    looked: Option<u32>,
    /// Each device's position at the last look.
    devices: HashMap<u32, f32>,
    ride: Ride,
    /// The ground inside each trigger volume a script has waited at.
    spots: HashMap<u16, Vec<Vec3>>,
    /// The markers the scripts turned on, and the call read up to.
    markers: Vec<Thing>,
    calls: u64,
    /// What the scripts ask of the controls.
    hands: Hands,
    /// Ticks it has stood in a script's place doing what is asked there.
    stood: u32,
    /// What couldn't be read, for the status.
    fault: Option<String>,
}

impl Play {
    pub(super) fn new(hints: bool) -> Self {
        Self {
            hints,
            journey: Journey::new(hints),
            map: None,
            mesh: None,
            places: None,
            sight: Sight::default(),
            looked: None,
            devices: HashMap::new(),
            ride: Ride::default(),
            spots: HashMap::new(),
            markers: Vec::new(),
            calls: 0,
            hands: Hands::default(),
            stood: 0,
            fault: None,
        }
    }

    /// Where it stands, for the status.
    pub(super) fn status(&self) -> serde_json::Value {
        let report: Report = self.journey.report();
        let mut v = serde_json::to_value(report).expect("a journey's report serialises");
        v["map"] = serde_json::json!(self.map);
        v["fault"] = serde_json::json!(self.fault);
        v
    }

    /// The tick's order and whether to hold the action button.
    pub(super) fn step(
        &mut self,
        v: &View,
        m: &dyn GuestMemory,
        mesh: impl FnOnce() -> Option<Arc<MapData>>,
        firing: bool,
        cinematic: bool,
    ) -> (Option<Order>, Do) {
        if self.map != v.map {
            // The next level starts from nothing, with the same instruction.
            *self = Self::new(self.hints);
            self.map.clone_from(&v.map);
        }
        let was = self.sight.at;
        self.sight.tick = v.tick;
        self.sight.firing = firing;
        self.sight.cinematic = cinematic;
        self.sight.alive = v.position.is_some();
        if let Some(p) = &v.position {
            self.sight.at = p.origin;
            self.sight.falling = p.origin[2] - was[2] < -FALLS;
        }
        // A save loaded runs the clock back.
        if self.looked.is_none_or(|t| v.tick < t || v.tick - t >= LOOK) {
            self.looked = Some(v.tick);
            self.fault = self.look(v, m).err();
        }
        // Another structure of the level has a walking map of its own.
        let held = self.mesh.as_ref();
        let now = bots::cache::current();
        if held.is_none() || now.is_some_and(|n| held.is_some_and(|h| !Arc::ptr_eq(h, &n))) {
            self.mesh = mesh();
            if self.mesh.is_some() {
                self.spots.clear();
                self.journey.new_ground(self.sight.bsp);
            }
        }
        // A script that asks for something in a place wants both at once:
        // to step out of it starts the test over.
        let asked_here = self.hands.busy() && self.sight.hints.iter().any(|h| h.inside);
        if !asked_here || cinematic || !self.sight.alive {
            self.stood = 0;
        } else if self.stood < STANDS {
            self.stood += 1;
            return (Some(Order::Hold(self.sight.at, 0.5)), Do::default());
        }
        let act = self.journey.step(&self.sight, &Mesh(self.mesh.as_deref()));
        let order = match act.goal {
            Some(at) => Some(Order::Go(at)),
            None if cinematic || !self.sight.alive => None,
            // Stand still: on a lift, or getting out.
            None => Some(Order::Hold(self.sight.at, 0.5)),
        };
        (order, act)
    }

    /// Looks at the switch it presses: the game gives the press to the
    /// thing in view.
    pub(super) fn face(&mut self, v: &View, to: Vec3, pad: &mut input::gamepad::Gamepad) {
        if let (Some(p), Some(aim)) = (&v.position, v.aim) {
            self.hands.look(p.origin, aim, to, pad);
        }
    }

    /// Does what a script asks of the controls, over what the brain holds.
    pub(super) fn hands(&mut self, v: &View, m: &dyn GuestMemory, pad: &mut input::gamepad::Gamepad) {
        let (Some(p), Some(aim)) = (&v.position, v.aim) else { return };
        if self.sight.cinematic || !self.hands.busy() {
            return;
        }
        let flags = self.places.as_ref().map_or(&[][..], |p| &p.flags);
        let flag = |name: &str| flags.iter().find(|(n, _)| n == name).map(|(_, at)| *at);
        self.hands.put(v.tick, p.origin, aim, pad, |name| asks::object(m, name).or_else(|| flag(name)));
    }

    fn look(&mut self, v: &View, m: &dyn GuestMemory) -> Result<(), String> {
        let fault = |e: MemFault| format!("the level is unreadable at {:#010x}", e.addr);
        if self.places.is_none() {
            self.places = Some(Places {
                boxes: campaign_route::trigger_volumes(m)?,
                names: engine::hs_runtime::inspect(|vm| campaign_route::volume_names(vm.scenario()))
                    .unwrap_or_default(),
                order: engine::hs_runtime::inspect(|vm| campaign_route::derive(vm.scenario(), false))
                    .unwrap_or_default()
                    .iter()
                    .zip(0..)
                    .map(|(found, at)| (found.volume, at))
                    .collect(),
                flags: campaign_route::cutscene_flags(m)?,
            });
        }
        self.sight.bsp = i32::from(m.u16(BSP_INDEX).map_err(fault)? as i16);
        let policy = engine::game_seam::save::read(m, &Default::default()).map_err(fault)?;
        self.sight.last_save = (policy.last_save != u32::MAX).then_some(policy.last_save);
        let rides = self.ride.step(self.sight.at);
        self.devices(m).map_err(fault)?;
        self.sight.climbing = rides && self.sight.doors.iter().any(|d| d.moving);

        let mut enemies = Vec::new();
        bots::coop::read_enemies(m, &mut enemies).map_err(fault)?;
        self.sight.enemies =
            enemies.iter().map(|e| Thing { id: format!("enemy {:x}", e.id), at: e.position }).collect();

        let seen = bots::vehicle::read::sight_in_game(m, v.machine);
        self.sight.riding = seen.riding.map(|r| format!("vehicle {:x}", r.vehicle));
        self.sight.vehicles = seen
            .vehicles
            .iter()
            .filter(|v| v.upright() && v.enterable(SeatRole::Driver))
            .map(|v| Thing { id: format!("vehicle {:x}", v.id), at: v.position })
            .collect();
        self.markers(m);
        self.waits();
        Ok(())
    }

    /// The doors, lifts and switches, and which of them move.
    fn devices(&mut self, m: &dyn GuestMemory) -> Result<(), MemFault> {
        self.sight.doors.clear();
        self.sight.switches.clear();
        let Some(all) = objects::array(m)? else { return Ok(()) };
        for entry in all.live_iter_all(m)? {
            let (handle, header) = entry?;
            let kind = ObjectType::from_u8(header.kind(m)?);
            if !matches!(kind, Some(ObjectType::Machine | ObjectType::Control)) {
                continue;
            }
            let addr = header.body(m)?;
            if addr == 0 {
                continue;
            }
            let at = guest_layout::Object::at(addr).bound_center(m)?;
            let id = handle.raw();
            if kind == Some(ObjectType::Control) {
                self.sight.switches.push(Thing { id: format!("switch {id:x}"), at });
                continue;
            }
            let open = m.f32(addr + live_telemetry::layout::DEVICE_POSITION)?;
            let moving = self.devices.insert(id, open).is_some_and(|was| (was - open).abs() > MOVES);
            let locked = m.f32(addr + live_telemetry::layout::DEVICE_POWER)? <= 0.0;
            self.sight.doors.push(Door { id: format!("door {id:x}"), at, open, moving, locked });
        }
        Ok(())
    }

    /// The markers on the screen, from the scripts' own calls.
    fn markers(&mut self, m: &dyn GuestMemory) {
        let Some((calls, next)) = engine::hs_runtime::recent_calls(self.calls) else { return };
        self.calls = next;
        for call in calls {
            let Some(name) = call.builtin.as_deref() else { continue };
            // The flag's index or the object's handle, in hex.
            let cell = |i: usize| {
                let word = call.arguments.get(i)?;
                u32::from_str_radix(word.trim_start_matches("0x"), 16).ok()
            };
            let on = MARKERS.contains(&name);
            if !on && !name.contains("deactivate") {
                continue;
            }
            let flag = name.ends_with("_flag");
            if !flag && !name.ends_with("_object") || !name.contains("nav_point") {
                continue;
            }
            let Some(cell) = cell(if on { 2 } else { 1 }) else { continue };
            let place = if flag {
                let index = (cell & 0xffff) as usize;
                self.places.as_ref().and_then(|p| p.flags.get(index).cloned())
            } else {
                guest_layout::DatumHandle::from_raw(cell)
                    .and_then(|h| objects::get(m, h).ok()?)
                    .and_then(|(_, body)| Some((format!("object {cell:x}"), body.position(m).ok()?)))
            };
            let Some((id, at)) = place else { continue };
            self.markers.retain(|t| t.id != id);
            if on {
                self.markers.push(Thing { id, at });
            }
        }
        self.sight.nav_points.clone_from(&self.markers);
    }

    /// What the running scripts wait for, and where they wait for the
    /// player.
    fn waits(&mut self) {
        let rests: Vec<Rest> = campaign_route::waits::now().unwrap_or_default();
        self.sight.waits.clear();
        self.sight.hints.clear();
        let mut wanted = Vec::new();
        for rest in rests {
            for &t in &rest.triggers {
                let Some(places) = &self.places else { break };
                let Some(Some(volume)) = places.boxes.get(usize::from(t)) else { continue };
                let name = places
                    .names
                    .iter()
                    .find(|(i, _)| *i == t)
                    .map_or_else(|| format!("trigger {t}"), |(_, n)| n.clone());
                if self.sight.hints.iter().all(|h| h.name != name) {
                    let inside = volume.contains(self.sight.at);
                    let mesh = Mesh(self.mesh.as_deref());
                    let spots = if mesh.ready() {
                        self.spots.entry(t).or_insert_with(|| mesh.spots(volume)).clone()
                    } else {
                        Vec::new()
                    };
                    let order = places.order.get(&t).copied();
                    self.sight.hints.push(Hint { name, at: volume.floor(), spots, inside, order });
                }
            }
            if rest.rest == "sleep_until" {
                if self.hints {
                    wanted.extend(asks::of_wait(&rest.expression).into_iter().filter(|a| !wanted.contains(a)).collect::<Vec<_>>());
                }
                self.sight.waits.push(format!("{}: {}", rest.script, rest.expression));
            }
        }
        self.hands.asked(wanted);
        // Waits on the player come first: they say most when it is stuck.
        self.sight.waits.sort_by_key(|w| !w.contains("volume_test"));
    }
}
