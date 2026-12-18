//! A single supply drop. The native crate falls under Havok. Only the
//! observed landing earns a pickup, and the player still has to collect it.
use super::*;
use guest_layout::{Object, object::ObjectType, tags::GroupTag, view::Tags};

const CAPSULE: &str = r"scenarios\objects\human\military\resupply_capsule\resupply_capsule_crate\resupply_capsule_crate";
const RIFLE: &str = r"objects\weapons\rifle\battle_rifle\battle_rifle";
const SETTLE_TICKS: u64 = 8;

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Waiting,
    Releasing(PendingCall),
    Falling,
    Dispensing(PendingCall),
    Delivered(Point),
    Gone,
    Failed,
}

type Submit =
    Box<dyn Fn(&Shared, u32, Point, ObjectType) -> Result<PendingCall, String> + Send + Sync>;

#[derive(Default)]
pub(in super::super) struct Pod {
    submit: Option<Submit>,
    stage: Stage,
    ground: Point,
    since: u64,
    capsule: u32,
    weapon_tag: u32,
    weapon_path: Option<&'static str>,
    starter_pad: bool,
    crate_id: Option<u32>,
    position: Option<Point>,
    still: Option<(Point, u64)>,
    pickup: Option<u32>,
}

fn resolve(m: &dyn GuestMemory, path: &str, group: [u8; 4]) -> Result<u32, String> {
    let tag = sim_bridge::tag_names::datum_of(path, group)
        .ok_or_else(|| format!("missing supply tag {path}"))?;
    match Tags.get(m, DatumHandle(tag), GroupTag::from_chars(group)) {
        Ok(Some(root)) if root != 0 => Ok(tag),
        _ => Err(format!("unloaded supply tag {path}")),
    }
}

fn spawn(calls: &Shared, tag: u32, pos: Point) -> Result<PendingCall, String> {
    calls::submit(
        calls,
        Call::Spawn {
            tag,
            pos,
            facing: None,
            mp_scenario: None,
        },
    )
}

fn receipt(call: &PendingCall) -> Result<Option<u32>, String> {
    let Some(answer) = call.outcome() else {
        return Ok(None);
    };
    let made = answer.map_err(|e| e.message)?;
    made["object"]
        .as_str()
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .map(Some)
        .ok_or_else(|| "missing supply object handle".into())
}

fn loose_supply(
    m: &dyn GuestMemory,
    id: u32,
    kind: ObjectType,
    tag: u32,
) -> Result<Option<objects::Body>, String> {
    let read = |e| format!("supply object: {e:?}");
    let (ty, b) = objects::get(m, DatumHandle(id))
        .map_err(read)?
        .ok_or("lost supply object")?;
    if ty != kind as u8 || b.definition(m).map_err(read)? != Some(DatumHandle(tag)) {
        return Err("supply object changed".into());
    }
    if b.parent(m).map_err(read)?.is_some()
        || (ty == objects::WEAPON && local_weapon_slots(m)?.contains(&id))
    {
        return Ok(None);
    }
    Ok(Some(b))
}

impl Pod {
    #[cfg(feature = "rules")]
    pub(in super::super) fn available(m: &dyn GuestMemory, weapon: &str) -> bool {
        resolve(m, CAPSULE, *b"bloc").is_ok() && resolve(m, weapon, *b"weap").is_ok()
    }

    #[cfg(feature = "rules")]
    pub(in super::super) fn starter(mut self, weapon: &'static str) -> Self {
        self.starter_pad = true;
        self.with_weapon(weapon)
    }

    #[cfg(feature = "rules")]
    pub(in super::super) fn with_weapon(mut self, weapon: &'static str) -> Self {
        self.weapon_path = Some(weapon);
        self
    }

    fn item(&self) -> &'static str {
        self.weapon_path.unwrap_or(RIFLE)
    }

    #[cfg(feature = "rules")]
    pub(in super::super) fn reward(&self) -> Option<(&'static str, Point)> {
        if let Some(at) = self.falling() {
            return Some(("Weapon pod", at));
        }
        let label = match self.item().rsplit('\\').next()? {
            "shotgun" => "Shotgun",
            "sniper_rifle" => "Sniper rifle",
            "covenant_carbine" => "Carbine",
            "battle_rifle" => "Battle rifle",
            _ => return None,
        };
        Some((label, self.weapon()?))
    }

    #[cfg(feature = "rules")]
    pub(in super::super) fn guarded(submit: Submit) -> Self {
        Self {
            submit: Some(submit),
            ..Default::default()
        }
    }

    #[cfg(feature = "rules")]
    pub(in super::super) fn drain(&mut self) -> bool {
        if let Stage::Releasing(t) | Stage::Dispensing(t) = &self.stage
            && t.outcome().is_none()
        {
            return false;
        }
        self.stage = Stage::Gone;
        true
    }

    fn place(
        &self,
        calls: &Shared,
        tag: u32,
        pos: Point,
        kind: ObjectType,
    ) -> Result<PendingCall, String> {
        match &self.submit {
            Some(f) => f(calls, tag, pos, kind),
            None => spawn(calls, tag, pos),
        }
    }

    pub(in super::super) fn busy(&self) -> bool {
        matches!(
            self.stage,
            Stage::Waiting | Stage::Releasing(_) | Stage::Falling | Stage::Dispensing(_)
        )
    }

    pub(in super::super) fn weapon(&self) -> Option<Point> {
        match self.stage {
            Stage::Delivered(at) => Some(at),
            _ => None,
        }
    }

    #[cfg(feature = "rules")]
    pub(in super::super) fn falling(&self) -> Option<Point> {
        self.position.filter(|_| matches!(self.stage, Stage::Falling | Stage::Dispensing(_)))
    }

    pub(in super::super) fn view(&self) -> Value {
        let phase = match self.stage {
            Stage::Idle => "idle",
            Stage::Waiting => "waiting",
            Stage::Releasing(_) => "releasing",
            Stage::Falling => "falling",
            Stage::Dispensing(_) => "dispensing",
            Stage::Delivered(_) => "delivered",
            Stage::Gone => "gone",
            Stage::Failed => "failed",
        };
        json!({"phase":phase, "capsule":self.crate_id, "position":self.position,
            "pickup":self.pickup, "weapon":self.weapon(),
            "item":self.item().rsplit('\\').next()})
    }

    pub(in super::super) fn start(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        ground: Point,
        tick: u64,
    ) -> Result<(), String> {
        if !matches!(self.stage, Stage::Idle) {
            return Err("supply drop already requested".into());
        }
        if !ground.iter().all(|v| v.is_finite()) {
            return Err("invalid supply drop site".into());
        }
        self.capsule = resolve(m, CAPSULE, *b"bloc")?;
        self.weapon_tag = resolve(m, self.item(), *b"weap")?;
        self.ground = ground;
        self.since = tick;
        self.stage = Stage::Waiting;
        self.advance(m, calls, tick)
    }

    pub(in super::super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        tick: u64,
    ) -> Result<(), String> {
        // A pickup can move, be collected or despawn before its HUD timeout.
        if let Stage::Delivered(_) = self.stage {
            self.stage = self
                .pickup
                .and_then(|id| loose_supply(m, id, ObjectType::Weapon, self.weapon_tag).ok()?)
                .and_then(|b| b.position(m).ok())
                .filter(|pos| pos.iter().all(|v| v.is_finite()))
                .map_or(Stage::Gone, Stage::Delivered);
        }
        if !self.busy() {
            return Ok(());
        }
        let result = self.step(m, calls, tick);
        if result.is_err() {
            // Dropping a pending ticket cancels it if still queued.
            self.stage = Stage::Failed;
        }
        result
    }

    fn step(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) -> Result<(), String> {
        if tick.saturating_sub(self.since) > 240
            && !(self.submit.is_some()
                && matches!(self.stage, Stage::Releasing(_) | Stage::Dispensing(_)))
        {
            return Err("supply drop timed out".into());
        }
        match &self.stage {
            Stage::Waiting => {
                let Some(player) = body(m, None) else {
                    return Ok(());
                };
                let [x, y, z] = self.ground;
                if (player.at[0] - x).hypot(player.at[1] - y) < 2.
                    || native::clear_drop(m, self.ground).is_err()
                {
                    return Ok(());
                }
                // Four units below the hovering Pelican, clear of its hull.
                self.stage = Stage::Releasing(self.place(
                    calls,
                    self.capsule,
                    [x, y, z + 9.],
                    ObjectType::Crate,
                )?);
            }
            Stage::Releasing(ticket) => {
                if let Some(id) = receipt(ticket)? {
                    self.crate_id = Some(id);
                    self.stage = Stage::Falling;
                }
            }
            Stage::Falling => {
                let id = self.crate_id.ok_or("missing capsule handle")?;
                let b = loose_supply(m, id, ObjectType::Crate, self.capsule)?
                    .ok_or("supply capsule attached")?;
                let at = b.position(m).map_err(|_| "missing capsule position")?;
                let v = Object::at(b.addr)
                    .velocity(m)
                    .map_err(|_| "missing capsule velocity")?;
                self.position = Some(at);
                if !self.settled(at, v, tick) {
                    return Ok(());
                }
                // The crate's bounding radius is 0.52 WU. Leave room both
                // for it and the clearance probe around the pickup.
                let mut offsets = [[1.2, 0.], [-1.2, 0.], [0., 1.2], [0., -1.2]];
                if self.starter_pad && self.ground[0] > 4. {
                    offsets.swap(0, 1);
                }
                for [dx, dy] in offsets {
                    let site = [at[0] + dx, at[1] + dy, self.ground[2] + 0.25];
                    if self.starter_pad && (!(2.0..=5.75).contains(&site[0]) || !(-5.75..=-2.75).contains(&site[1])) {
                        continue;
                    }
                    if native::clear_drop(m, site).is_ok() {
                        self.stage = Stage::Dispensing(self.place(
                            calls,
                            self.weapon_tag,
                            site,
                            ObjectType::Weapon,
                        )?);
                        break;
                    }
                }
            }
            Stage::Dispensing(ticket) => {
                if let Some(id) = receipt(ticket)? {
                    let Some(b) = loose_supply(m, id, ObjectType::Weapon, self.weapon_tag)? else {
                        // The player can pick up the weapon before the receipt arrives.
                        self.pickup = Some(id);
                        self.stage = Stage::Gone;
                        return Ok(());
                    };
                    let at = b.position(m).map_err(|_| "missing pickup position")?;
                    if !at.iter().all(|v| v.is_finite()) {
                        return Err("invalid pickup position".into());
                    }
                    self.pickup = Some(id);
                    self.stage = Stage::Delivered(at);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn settled(&mut self, at: Point, velocity: Point, tick: u64) -> bool {
        // The native capsule's collision base is at local Z +0.003 WU.
        // A stall aloft, a bounce or a slide is not a landing.
        if !((at[2] - self.ground[2]).abs() <= 0.45
            && distance2(at, self.ground) <= 1.5 * 1.5
            && distance2(velocity, [0.; 3]) <= 0.15 * 0.15)
        {
            self.still = None;
            return false;
        }
        if let Some((anchor, since)) = self.still
            && distance2(at, anchor) <= 0.04 * 0.04
        {
            return tick.saturating_sub(since) >= SETTLE_TICKS;
        }
        self.still = Some((at, tick));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{testing::FakeGuest, view::fake};

    fn waiting() -> (FakeGuest, Shared, Pod) {
        let (m, _, _) = super::super::super::tests::roster(None);
        let calls = calls::shared();
        calls::lock(&calls).arm();
        let pod = Pod {
            stage: Stage::Waiting,
            ground: [5., 0., 0.],
            capsule: 0xe4e5_0371,
            weapon_tag: 0xe3f1_027d,
            ..Pod::default()
        };
        (m, calls, pod)
    }

    fn finish_spawn(
        m: &mut FakeGuest,
        calls: &Shared,
        kind: ObjectType,
        expected: u32,
    ) -> (u32, objects::Body) {
        let batch = calls::lock(calls).drain();
        let [(ticket, Call::Spawn { tag, pos, .. })] = batch.as_slice() else {
            panic!("expected exactly one native spawn");
        };
        assert_eq!(*tag, expected);
        let pool = objects::array(m).unwrap().unwrap();
        let (id, header) = fake::push(m, &pool);
        let b = objects::Body::at(0x30000 + 0x1000 * u32::from(id.index()));
        m.map(b.addr, 0x400);
        header.set_body(m, b.addr).unwrap();
        header.set_kind(m, kind as u8).unwrap();
        b.set_definition(m, Some(DatumHandle(*tag))).unwrap();
        b.set_parent(m, None).unwrap();
        b.set_position(m, *pos).unwrap();
        let o = Object::at(b.addr);
        o.set(m, Object::BOUND_CENTER, *pos).unwrap();
        o.set(m, Object::BOUND_RADIUS, 0.52).unwrap();
        calls::lock(calls).finish(*ticket, Ok(json!({"object":format!("{:08x}",id.raw())})));
        (id.raw(), b)
    }

    #[cfg(feature = "rules")]
    #[test]
    fn earned_cargo_tracks_its_landing_outside_the_starter_pad() {
        let (_, _, pod) = waiting();
        assert_eq!(pod.item(), RIFLE);
        let mut pod = pod.with_weapon(r"objects\weapons\rifle\shotgun\shotgun");
        assert!(!pod.starter_pad);
        assert_eq!(pod.reward(), None);
        pod.position = Some([619., 51.5, 6.]);
        pod.stage = Stage::Falling;
        assert_eq!(pod.reward(), Some(("Weapon pod", [619., 51.5, 6.])));
        pod.stage = Stage::Delivered([619., 52., 4.]);
        assert_eq!(pod.reward(), Some(("Shotgun", [619., 52., 4.])));
        assert!(pod.drain());
        assert_eq!(pod.reward(), None);
    }

    #[test]
    fn slinging_the_delivery_retires_its_marker_even_before_receipt() {
        use guest_layout::{Datum, Unit};

        for immediate in [false, true] {
            let (mut m, calls, mut pod) = waiting();
            pod.stage = Stage::Dispensing(spawn(&calls, pod.weapon_tag, pod.ground).unwrap());
            let (id, _) = finish_spawn(&mut m, &calls, ObjectType::Weapon, pod.weapon_tag);
            if !immediate {
                pod.advance(&m, &calls, 1).unwrap();
                assert_eq!(pod.weapon(), Some(pod.ground));
            }
            let local = body(&m, None).unwrap();
            let mut slots = [Datum::NONE; 4];
            slots[1] = Datum(id);
            Unit::at(local.body.addr).set(&mut m, Unit::WEAPONS, slots).unwrap();
            pod.advance(&m, &calls, 2).unwrap();
            assert_eq!(pod.view()["phase"], "gone");
            assert_eq!(pod.pickup, Some(id));
            assert!(pod.weapon().is_none());
            assert!(!calls::lock(&calls).has_pending());
        }
    }

    #[test]
    fn only_a_stationary_landed_capsule_releases_a_single_pickup() {
        let (mut m, calls, mut pod) = waiting();
        pod.advance(&m, &calls, 0).unwrap();
        let (_, b) = finish_spawn(&mut m, &calls, ObjectType::Crate, pod.capsule);
        assert_eq!(b.position(&m).unwrap(), [5., 0., 9.]);
        pod.advance(&m, &calls, 1).unwrap();
        pod.advance(&m, &calls, 30).unwrap();
        #[cfg(feature = "rules")]
        assert_eq!(pod.falling(), Some([5., 0., 9.]));
        assert!(!calls::lock(&calls).has_pending());
        b.set_position(&mut m, pod.ground).unwrap();
        let o = Object::at(b.addr);
        o.set(&mut m, Object::BOUND_CENTER, pod.ground).unwrap();
        pod.advance(&m, &calls, 40).unwrap();
        o.set(&mut m, Object::VELOCITY, [0., 0., 1.]).unwrap();
        pod.advance(&m, &calls, 45).unwrap();
        o.set(&mut m, Object::VELOCITY, [0.; 3]).unwrap();
        for tick in 46..54 {
            pod.advance(&m, &calls, tick).unwrap();
            assert!(!calls::lock(&calls).has_pending());
        }
        pod.advance(&m, &calls, 54).unwrap();
        assert!(pod.weapon().is_none());
        let (_, pickup) = finish_spawn(&mut m, &calls, ObjectType::Weapon, pod.weapon_tag);
        pod.advance(&m, &calls, 55).unwrap();
        assert_eq!(pod.weapon(), Some(pickup.position(&m).unwrap()));
        #[cfg(feature = "rules")]
        assert_eq!(pod.falling(), None);
        assert!(!pod.busy());
        assert!(pod.start(&m, &calls, pod.ground, 56).is_err());
        pod.advance(&m, &calls, 57).unwrap();
        pickup.set_parent(&mut m, pod.crate_id.map(DatumHandle)).unwrap();
        pod.advance(&m, &calls, 58).unwrap();
        assert_eq!(pod.weapon(), None);
        assert!(!calls::lock(&calls).has_pending());
    }

    #[test]
    fn occupied_site_times_out_without_dropping_on_the_player() {
        let (m, calls, mut pod) = waiting();
        pod.ground = [0.; 3];
        pod.advance(&m, &calls, 0).unwrap();
        assert_eq!(pod.view()["phase"], "waiting");
        assert!(pod.advance(&m, &calls, 241).is_err());
        assert!(!pod.busy());
        assert!(!calls::lock(&calls).has_pending());
    }

    #[test]
    fn missing_capsule_or_wrong_definition_cannot_award_a_weapon() {
        let (mut m, calls, mut pod) = waiting();
        pod.advance(&m, &calls, 0).unwrap();
        let (_, b) = finish_spawn(&mut m, &calls, ObjectType::Crate, pod.capsule);
        pod.advance(&m, &calls, 1).unwrap();
        b.set_definition(&mut m, None).unwrap();
        assert!(pod.advance(&m, &calls, 2).is_err());
        assert_eq!(pod.view()["phase"], "failed");
        assert!(pod.weapon().is_none());
        assert!(!calls::lock(&calls).has_pending());
    }
}
