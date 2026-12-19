//! A single optional response per visit. Reinforcements fight in a spare
//! squad bank. They never alter the objective roster, its losses or Merit.
use super::super::ford::{
    air::Craft,
    pace::{Pace, Tier},
    pod::Pod,
    waves::{FULL_LOAD, Troop, Wave},
};
use super::*;
use crate::firefight::guest;
use flyover::{Pass, Station};
use guest_layout::{DatumHandle, object::ObjectType, tags::GroupTag, view::Tags};

#[derive(Clone, Default)]
pub(super) struct Reserve {
    pub carrier: Vec<carrier::Piece>,
    pub lifts: Vec<lift::Lift>,
    pub attempted: Vec<(u8, u16)>,
    pub members: Vec<Member>,
    pub supplies: Vec<(u32, u32, u8)>,
}

#[derive(Clone, Copy)]
pub(super) struct Seat {
    pub ordinal: usize,
    pub post: usize,
    pub at: Point,
    troop: Troop,
    station: Source,
}

#[derive(Clone, Copy)]
enum Source {
    Transport(Station),
    Carrier(carrier::Piece),
}

impl Source {
    fn check(self, m: &dyn GuestMemory) -> Result<(), String> {
        match self {
            Self::Transport(s) => s.check(m),
            Self::Carrier(s) => s.check(m),
        }
    }

    fn release_height(self, m: &dyn GuestMemory, floor: f32) -> Result<f32, String> {
        match self {
            Self::Transport(s) => s.release_height(m, floor),
            Self::Carrier(s) => s.release_height(m, floor),
        }
    }
}

impl Seat {
    pub(super) fn phantom_seat(self) -> Option<usize> {
        matches!(self.station, Source::Transport(_)).then_some(self.ordinal)
    }

    pub(super) fn height(self, m: &dyn GuestMemory) -> Result<f32, String> {
        self.station.release_height(m, self.at[2])
    }

    pub(super) fn row(self) -> u16 {
        match self.troop {
            Troop::Elite => 2,
            Troop::Grunt => 3,
        }
    }
}

// The gallery has a roof. Drop on the exposed approach and use its
// connected hunt order. The middle of every ramp is 18 below the crest
// in plan, which is ten units before the bound landing.
fn drop_axis(intent: Intent) -> f32 {
    intent.deck[0] - 28.
}

// The first six units of the approach can be under the ridge portal.
// The shoulder inside the bend is flat, beyond the roof and two units
// clear of the five-unit ramp. Keep the starter pickups on the axis.
fn supply_pad([x, y, z]: Point) -> Point {
    [x + 12., y - 4.5 * y.signum(), z]
}

fn landing(intent: Intent) -> impl Iterator<Item = (usize, Point)> {
    // The walk binding validates all layouts. A full garrison can occupy
    // every post in its own layout even when another landing is clear.
    let mut posts: Vec<_> = agent::hot::region::checked_posts(intent.deck)
        .filter(|(i, at)| {
            agent::hot::region::defender_surface(*i) == 2
                && (at[0] - drop_axis(intent)).hypot(at[1] - intent.deck[1]) <= 9.
        })
        .map(|(i, at)| (i + 1, at))
        .collect();
    // A full bay needs more than the posts: the ramp line between them
    // (the same line, so the same checked floor), each point under the
    // nearest post's ordinal, 1.5 units apart as the troops spread.
    if let Some(&(first, _)) = posts.first() {
        let crest = intent.deck[0] - 10.;
        for step in 0..=16 {
            let down = crest - drop_axis(intent) - 12. + 1.5 * step as f32;
            let Some(at) = agent::hot::region::ramp_point(intent.deck, down) else { continue };
            if (at[0] - drop_axis(intent)).abs() > 12. || posts.iter().any(|(_, p)| (p[0] - at[0]).abs() < 0.75) {
                continue;
            }
            let post = posts.iter().min_by(|a, b| (a.1[0] - at[0]).abs().total_cmp(&(b.1[0] - at[0]).abs())).map_or(first, |p| p.0);
            posts.push((post, at));
        }
    }
    posts.sort_by(|(_, a), (_, b)| {
        let distance = |p: &Point| (p[0] - drop_axis(intent)).abs();
        distance(a).total_cmp(&distance(b))
    });
    posts.into_iter()
}

fn spare(site: u8) -> u8 {
    1 + site % 2
}

impl Job {
    pub(super) fn spare(&self) -> u8 {
        spare(self.site)
    }

    pub(super) fn check_arrival(&self, m: &dyn GuestMemory, seat: Seat) -> Result<(), String> {
        seat.station.check(m)?;
        self.sample(m)?;
        let roster = self.roster();
        if self.completed.load(Ordering::Acquire)
            || !roster
                .members
                .iter()
                .any(|a| a.opposed_to_player && a.alive)
            || roster.reserve.attempted.len() != seat.ordinal
            || seat.ordinal >= usize::from(FULL_LOAD)
            || !landing(self.intent).any(|p| p == (seat.post, seat.at))
        {
            return Err("reinforcement no longer authorized".into());
        }
        Ok(())
    }
}

impl Delivery for Job {
    fn supplied(&self, id: u32, tag: u32, kind: ObjectType) {
        self.roster().reserve.supplies.push((id, tag, kind as u8));
    }
}

/// Both deliveries verify the aircraft and floor at the point of use.
/// Encounter equipment retires with its roster. Starter items belong to
/// the same world as the other loose weapons on the pad.
pub(super) trait Delivery: flyover::FlightOwner {
    fn supplied(&self, id: u32, tag: u32, kind: ObjectType);

    fn check_site(&self, _m: &dyn GuestMemory, _at: Point) -> Result<(), String> {
        Ok(())
    }

    fn pod(&self, station: Station, ground: Point) -> Pod {
        let job = self.clone();
        Pod::guarded(Box::new(move |calls, tag, at, kind| {
            let job = job.clone();
            calls::submit_incursion(calls, move |cx, scratch| {
                let job = job.clone();
                async move {
                    supply(&job, &cx, scratch, station, ground, at, tag, kind)
                        .await
                        .map(|id| json!({"object":format!("{id:08x}")}))
                        .map_err(unavailable)
                }
            })
        }))
    }
}

async fn supply(
    owner: &impl Delivery,
    cx: &Cx,
    scratch: u32,
    station: Station,
    ground: Point,
    at: Point,
    tag: u32,
    kind: ObjectType,
) -> Result<u32, String> {
    cx.read(|m| owner.authorize_flight(m, true))?;
    let crate_drop = kind == ObjectType::Crate;
    let z = ground[2];
    let mut at = at;
    if crate_drop {
        at[2] = cx.read(|m| station.release_height(m, z))?;
    }
    // Reject a roof over the strip and a moved or missing floor.
    guest::ground(cx, scratch, [at[0], at[1]], at[2] + 0.25, z - 0.25)
        .await
        .map_err(|e| e.to_string())?
        .filter(|floor| (floor - z).abs() <= 0.125)
        .ok_or("unsafe supply floor")?;
    cx.read(|m| -> Result<(), String> {
        owner.authorize_flight(m, true)?;
        owner.check_site(m, at)?;
        let group = if crate_drop { *b"bloc" } else { *b"weap" };
        if !matches!(Tags.get(m, DatumHandle(tag), GroupTag::from_chars(group)), Ok(Some(addr)) if addr != 0) {
            return Err("supply asset unavailable".into());
        }
        if crate_drop {
            station.check(m)?;
            if !body(m,None).is_some_and(|p| (p.at[0]-at[0]).hypot(p.at[1]-at[1]) >= 2.) {
                return Err("unsafe pod release".into());
            }
            for dz in 0..=(at[2] - z).floor() as u32 {
                clear_drop(m, [at[0],at[1],z+dz as f32])?;
            }
            clear_drop(m, at)?;
        } else {
            clear_drop(m, at)?;
        }
        Ok(())
    })?;
    let id = calls::spawn(cx, scratch, tag, at, None)
        .await
        .map_err(|e| format!("supply spawn: {e:?}"))?
        .map_err(|e| e.message)?;
    owner.supplied(id, tag, kind);
    Ok(id)
}

/// A casualty can be the last defender in range. Remember that specific
/// engagement through the longest launch delay while the player stays there.
#[derive(Default)]
struct Contact {
    close: [bool; MAX_DEFENDERS + 1],
    last_fight: Option<(u64, Point)>,
}

impl Contact {
    fn sample(
        &mut self,
        members: &[Member],
        count: u8,
        player: Option<Point>,
        tick: u64,
    ) -> (usize, bool) {
        let nearby = |at| player.is_some_and(|p| distance2(at, p) < 15. * 15.);
        self.last_fight = self.last_fight.filter(|&(start, at)| {
            tick.saturating_sub(start) <= 8 * 30 && nearby(at)
        });
        let mut losses = 0;
        let mut close = [false; MAX_DEFENDERS + 1];
        for (i, a) in members.iter().enumerate() {
            if !a.opposed_to_player || in_transit(count, i) {
                continue;
            }
            if a.alive {
                close[i] = nearby(a.position);
            } else {
                losses += 1;
                if self.close[i] && nearby(a.position) {
                    self.last_fight = Some((tick, a.position));
                }
            }
        }
        self.close = close;
        (losses, close.contains(&true))
    }
}

#[derive(Default)]
struct Schedule {
    pace: Pace,
    wave: Option<Wave>,
    pursuit: bool,
    carrier: bool,
}

impl Schedule {
    fn observe(
        &mut self,
        tick: u64,
        defenders: u8,
        losses: usize,
        near: bool,
        shield: f32,
        health: f32,
    ) {
        self.pace.observe(tick, shield, health, near, losses);
        let tier = if defenders <= 6 {
            Tier::Easy
        } else {
            self.pace.tier()
        };
        if let Some(w) = &mut self.wave {
            w.adapt(tier);
        } else if (losses > 0 && near || self.pursuit || self.carrier) && losses < usize::from(defenders) {
            // A Phantom brings a full bay; the carrier's beam keeps its pair.
            let load = if self.carrier { 2 } else { FULL_LOAD };
            self.wave = Some(Wave::new(1, tick, tier).loaded(load));
        }
    }
}

pub(super) struct Response {
    pub flight: Pass,
    contact: Contact,
    carrier: Option<carrier::Pass>,
    lift: lift::Controller,
    schedule: Schedule,
    pending: Option<(PendingCall, Option<Seat>)>,
    interceptors: Option<u64>,
    pursuit_error: Option<String>,
    pod: Option<Pod>,
    error: Option<String>,
    /// When the Phantom's held hover began ([`Pass::hold`]).
    held_at: Option<u64>,
}

impl Response {
    pub(super) fn reward(
        &self,
        m: &dyn GuestMemory,
        start: Point,
        player: Point,
    ) -> Option<(&'static str, Point)> {
        // Range belongs to the landing site. The aircraft may still be
        // crossing the far ridge when the player first hears it.
        if self.error.is_some() || !(0. ..=24. * 24.).contains(&distance2(player, supply_pad(start))) {
            return None;
        }
        if let Some(pod) = &self.pod {
            let target = pod.reward();
            if target.is_some() || !pod.busy() {
                return target;
            }
        }
        Some(("Pelican", self.flight.incoming_pelican(m)?))
    }

    pub(super) fn new(p: &Plan) -> Self {
        // A package without both scenery tags keeps its ordinary pressure pass.
        let carrier = carrier::Pass::new(p.carrier);
        let flight = if carrier.is_some() {
            Pass::new(0, Some(FlyoverRole::None), 0)
        } else {
            Pass::new(p.flyover, p.flyover_role, p.flyover_variant)
        };
        Self {
            flight,
            contact: Contact::default(),
            lift: lift::Controller::default(),
            schedule: Schedule { carrier: carrier.is_some(), ..Schedule::default() },
            carrier,
            pending: None,
            interceptors: None,
            pursuit_error: None,
            pod: None,
            error: None,
            held_at: None,
        }
    }

    pub(super) fn pursue(&mut self) {
        self.schedule.pursuit = true;
    }

    pub(super) fn view(&self, reserve: &Reserve) -> Value {
        json!({"pace":self.schedule.pace,"wave":self.schedule.wave,"pursuit":self.schedule.pursuit,
            "carrier":self.carrier.as_ref().map(|pass| pass.view(&reserve.carrier)),
            "ordered":self.interceptors.is_some_and(|n| n > 0),
            "interceptors":self.interceptors,"pursuit_error":self.pursuit_error,
            "pending":self.pending.is_some(),"actors":reserve.members,
            "lifts":reserve.lifts,"lift_error":self.lift.error,
            "alive":reserve.members.iter().filter(|a| a.alive).count(),
            "pod":self.pod.as_ref().map(Pod::view),"error":self.error})
    }

    fn receipt(&mut self, tick: u64) {
        let Some((ticket, seat)) = &self.pending else {
            return;
        };
        let Some(result) = ticket.outcome() else {
            return;
        };
        let seat = *seat;
        self.pending = None;
        match result {
            Err(e) if seat.is_none() => self.pursuit_error = Some(e.message),
            Err(e) => self.error = Some(e.message),
            Ok(value) => match seat {
                Some(seat) => {
                    if let Some(w) = &mut self.schedule.wave {
                        w.deployed(tick, seat.at);
                    }
                }
                None => self.interceptors = value.as_u64(),
            },
        }
    }

    pub(super) fn drain(
        &mut self,
        m: &dyn GuestMemory,
        job: &Job,
        calls: &Shared,
        tick: u64,
    ) -> Result<bool, String> {
        self.receipt(tick);
        let air = self.flight.advance(m, job, calls, tick, None)?;
        let carrier = self.carrier.as_mut().is_none_or(|pass| pass.drain(tick));
        let pod = self.pod.as_mut().is_none_or(Pod::drain);
        let lift = self.lift.drain();
        Ok(air && carrier && pod && lift && self.pending.is_none())
    }

    fn submit(&mut self, job: &Job, calls: &Shared, seat: Option<Seat>) {
        let job = job.clone();
        let ticket = calls::submit_incursion(calls, move |cx, scratch| {
            let job = job.clone();
            async move {
                match seat {
                    Some(seat) => job
                        .drop_troop(&cx, scratch, seat)
                        .await
                        .map(|_| Value::Null),
                    None => job.assign(&cx, true).await.map(|count| json!(count)),
                }
                .map_err(unavailable)
            }
        });
        match ticket {
            Ok(ticket) => self.pending = Some((ticket, seat)),
            Err(e) if seat.is_none() => self.pursuit_error = Some(e),
            Err(e) => self.error = Some(e),
        }
    }

    pub(super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        job: &Job,
        calls: &Shared,
        tick: u64,
    ) -> Result<(), String> {
        self.receipt(tick);
        self.lift.advance(job, calls);
        let complete = job.completed.load(Ordering::Acquire);
        let player = body(m, None);
        let (losses, near) = {
            let mut r = job.roster();
            if !r.reserve.members.is_empty()
                && self.pending.is_none()
                && let Err(e) = sample_members(m, &mut r.reserve.members, job.intent, false)
            {
                self.error = Some(e);
            }
            self.contact.sample(&r.members, job.defenders, player.map(|p| p.at), tick)
        };
        let defenders = garrison(job.defenders);
        let active = !complete && losses < usize::from(defenders) && player.is_some();
        let craft = self.flight.select();
        let pressure = craft == Some(Craft::Phantom) || self.carrier.is_some();
        let fighting = near || self.contact.last_fight.is_some();
        if let Some(p) = player
            && pressure
        {
            let shield = p.body.shield(m).unwrap_or(f32::NAN);
            let health = p.body.health(m).unwrap_or(f32::NAN);
            if active {
                self.schedule
                    .observe(tick, defenders, losses, fighting, shield, health);
            }
        }
        if active
            && self.schedule.pursuit
            && self.interceptors.is_none()
            && self.pending.is_none()
            && self.pursuit_error.is_none()
        {
            self.submit(job, calls, None);
        }
        let [_, y, z] = job.intent.deck;
        let supply = supply_pad(job.intent.start);
        let launch = match craft {
            Some(Craft::Banshee) if active => {
                // Cross just ahead of the ramp entrance. Aim once at the
                // arrival lane the player took, before surveying the pass.
                let [foot, lane, ground] = job.intent.start;
                let cross = player
                    .filter(|p| distance2(p.at, job.intent.start) < 40. * 40.)
                    .map_or(lane, |p| p.at[1]);
                Some([foot + 10., cross, ground])
            }
            // Studio requests support only for a reward earned on the last visit.
            Some(Craft::Pelican) if active && near => Some(supply),
            _ if active && pressure && (fighting || self.schedule.pursuit || self.schedule.carrier) => self
                .schedule
                .wave
                .as_mut()
                .filter(|w| !w.launched && tick >= w.launch_at)
                .map(|w| {
                    w.launched = true;
                    // Set the beam's foot on the actual ramp, below the deck.
                    if self.schedule.carrier {
                        landing(job.intent).next().map_or([drop_axis(job.intent), y, z], |p| p.1)
                    } else {
                        [drop_axis(job.intent), y, z]
                    }
                }),
            _ => None,
        };
        // A full bay holds the hover until it is empty, the fight ends or
        // twenty seconds pass with seats left (no clear drop column).
        if launch.is_some() && craft == Some(Craft::Phantom) && self.carrier.is_none() {
            self.flight.hold();
            self.held_at = Some(tick);
        }
        if let Some(since) = self.held_at {
            let emptied = self.schedule.wave.as_ref().is_some_and(|w| w.sent >= w.manifest && tick >= w.next_at + 20);
            if emptied || !active || tick.saturating_sub(since) > 600 {
                self.flight.release();
                self.held_at = None;
            }
        }
        let station = if let Some(pass) = &mut self.carrier {
            let delivered = self.schedule.wave.as_ref().is_some_and(|w| w.sent >= w.manifest)
                && !job.roster().reserve.lifts.iter().any(lift::Lift::active);
            pass.advance(job, calls, tick, launch, active, delivered).map(Source::Carrier)
        } else {
            self.flight.advance(m, job, calls, tick, launch)?;
            self.flight.station().map(Source::Transport)
        };
        if let Some(pod) = &mut self.pod
            && let Err(e) = pod.advance(m, calls, tick)
        {
            self.error = Some(e);
        }
        let Some(station) = station else {
            return Ok(());
        };
        if self.pending.is_some() || self.error.is_some() {
            return Ok(());
        }
        // A transient correction must not discard the remaining seats.
        // The guest verifies the actual hover again at deployment.
        if station.check(m).is_err() {
            return Ok(());
        }
        if let Source::Transport(hover) = station
            && craft == Some(Craft::Pelican) && active && self.pod.is_none()
        {
            let Some(path) = player.and_then(|p| job.reward_weapon(m, p)) else {
                self.error = Some("no loaded supply weapon".into());
                return Ok(());
            };
            let mut pod = job.pod(hover, supply).with_weapon(path);
            if let Err(e) = pod.start(m, calls, supply, tick) {
                self.error = Some(e);
            }
            self.pod = Some(pod);
        } else if pressure
            && active
            && let Some(w) = &mut self.schedule.wave
        {
            w.landed = true;
            if tick < w.next_at {
                return Ok(());
            }
            let Some(troop) = w.next(true) else {
                return Ok(());
            };
            let Ok(live) = actors(m) else {
                return Ok(());
            };
            let hulls = agent::hot::instances::latest().1;
            let Some((post, at)) = landing(job.intent).find(|&(_, at)| {
                w.last_post != Some(at)
                    && live
                        .iter()
                        .all(|actor| distance2(at, actor.position) >= 2.25)
                    && player.is_some_and(|p| distance2(at, p.at) > 9.)
                    && station.release_height(m, at[2])
                        .is_ok_and(|top| lift::column(m, &hulls, at, top))
            }) else {
                return Ok(());
            };
            let seat = Seat {
                ordinal: usize::from(w.sent),
                post,
                at,
                troop,
                station,
            };
            self.submit(job, calls, Some(seat));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_close_guard_can_call_a_wave_but_a_convoy_or_old_body_cannot() {
        let player = Some([613., 56., 4.]);
        let mut group = vec![super::super::tests::member(); 13];
        for i in [4, 12] {
            group[i].position = [622., 56., 6.];
            group[i].opposed_to_player = true;
        }
        let mut contact = Contact::default();
        assert_eq!(contact.sample(&group, 12, player, 0), (0, true));
        group[4].alive = false;
        assert_eq!(contact.sample(&group, 12, player, 1), (0, true));
        assert!(contact.last_fight.is_none());
        group[12].alive = false;
        assert_eq!(contact.sample(&group, 12, player, 2), (1, false));
        assert!(contact.last_fight.is_some());
        contact.sample(&group, 12, player, 212);
        assert!(contact.last_fight.is_some());
        contact.sample(&group, 12, player, 243);
        assert!(contact.last_fight.is_none());
        group[12].alive = true;
        contact.sample(&group, 12, player, 250);
        group[12].alive = false;
        contact.sample(&group, 12, player, 251);
        contact.sample(&group, 12, Some([584., 56., 4.]), 252);
        contact.sample(&group, 12, player, 253);
        assert!(contact.last_fight.is_none());
    }

    #[test]
    fn carrier_arrival_uses_the_same_staggered_pair_before_first_contact() {
        let mut schedule = Schedule { carrier: true, ..Schedule::default() };
        schedule.observe(10, 6, 0, false, 1., 1.);
        let wave = schedule.wave.as_mut().unwrap();
        assert_eq!(wave.launch_at, 220);
        assert_eq!(wave.next(true), Some(Troop::Grunt));
        wave.deployed(260, [374., 56., 7.5]);
        assert_eq!(wave.next_at, 300);
        assert_eq!(wave.next(true), Some(Troop::Grunt));
        wave.deployed(300, [377., 56., 8.08]);
        schedule.pursuit = true;
        schedule.observe(340, 6, 1, true, 1., 1.);
        assert_eq!(schedule.wave.unwrap().next(true), None);
    }

    #[test]
    fn supply_lands_beyond_the_ridge_portal_on_either_bank() {
        for s in [-1., 1.] {
            let [x, y, z] = supply_pad([575., s * 62., 6.]);
            // The western roof reaches x=580. The 1.2-unit rifle offsets
            // must also stay off the ramp (|y| >= 59.5 on its inner side).
            assert!(x - 1.2 > 580. && y.abs() + 1.2 < 59.5);
            assert_eq!(z, 6.);
        }
    }

    #[test]
    fn relief_keeps_a_grunt_bay_even_after_recovery() {
        let mut relief = Schedule::default();
        for t in 0..=45 {
            relief.observe(t, 6, usize::from(t >= 30), true, 1., 1.);
        }
        let mut w = relief.wave.unwrap();
        assert_eq!(w.launch_at, 240);
        assert_eq!(w.next(true), Some(Troop::Grunt));
        w.deployed(500, [0.; 3]);
        assert_eq!(w.next_at, 510, "a full bay drops in a quick stream");
        for i in 1..4 {
            assert_eq!(w.next(true), Some(Troop::Grunt), "relief seat {i}");
            w.deployed(510 + 10 * i, [i as f32; 3]);
        }
        assert_eq!(w.next(true), None, "relief carries four");
    }

    #[test]
    fn pressure_requires_contact_or_relic_and_softens_on_injury() {
        let mut s = Schedule::default();
        for t in 0..=30 {
            s.observe(t, 11, 0, true, 1., 1.);
        }
        assert!(s.wave.is_none());
        s.observe(31, 11, 1, true, 1., 1.);
        let w = s.wave.as_ref().unwrap();
        assert_eq!(w.launch_at, 61);
        assert_eq!(w.next(true), Some(Troop::Elite));
        s.observe(32, 11, 1, true, 0.2, 0.4);
        let w = s.wave.as_ref().unwrap();
        assert_eq!(w.launch_at, 241);
        assert_eq!(w.next(true), Some(Troop::Grunt));
        let mut carry = Schedule::default();
        carry.observe(0, 10, 1, false, 1., 1.);
        assert!(carry.wave.is_none());
        carry.pursuit = true;
        carry.observe(1, 10, 1, false, 1., 1.);
        assert!(carry.wave.is_some());
        let mut cleared = Schedule {
            pursuit: true,
            ..Schedule::default()
        };
        cleared.observe(1, 10, 10, true, 1., 1.);
        assert!(cleared.wave.is_none());
    }

    #[test]
    fn all_returns_use_disjoint_banks_and_checked_landing_posts() {
        for site in 1..=4 {
            assert!(
                slots(spare(site))
                    .iter()
                    .all(|slot| !slots(site).contains(slot))
            );
            for formation in 0..FORMATIONS {
                let intent = Intent {
                    site: Some(site),
                    commit: 1,
                    generation: 1,
                    start: [0.; 3],
                    deck: [338., 23., 7.5],
                    formation,
                };
                let posts: Vec<_> = landing(intent).collect();
                let occupied: Vec<_> = (1..=12).map(|i| intent.post(i)).collect();
                assert!(posts.iter().filter(|(_, p)| !occupied.contains(p)).count() >= 2);
                assert!(
                    posts
                        .iter()
                        .all(|(_, [x, y, z])| (292.0..328.).contains(x) && *y == 23. && *z < 7.5)
                );
                assert!((posts[0].1[0] - drop_axis(intent)).abs() <= 3.);
            }
        }
    }
}
