//! A fireteam owns one decision across the individual scenario slots.
//! Members keep their original native identities for scoring and cleanup.
use super::{
    column::{Area, Chase, Column, Mode},
    *,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Duty {
    Escort,
    Guard,
    Stores,
    Patrol,
    Transit,
    Strike,
    Retaliation,
    Intercept,
    Reinforcement,
}

pub(super) fn duty(count: u8, i: usize) -> Duty {
    // Surface four has no connection to the approach. Post four trades
    // places with the third ramp sentry during formation construction.
    match i {
        0 => Duty::Escort,
        2 | 3 if count >= 6 => Duty::Patrol,
        _ if in_transit(count, i) => Duty::Transit,
        11..=13 if count >= 12 => Duty::Strike,
        _ if agent::hot::region::defender_surface(i - 1) == 4 => Duty::Stores,
        _ => Duty::Guard,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Calm(Area),
    Guard,
    Stores,
    Attack(Area),
}

impl Chase {
    fn order(&self, slot: usize, current: Target) -> Target {
        let Some(area) = self.target else {
            return current;
        };
        // A lead actor reaching the player must not stop distant walkers
        // to shoot. Keep the team's single sighting, but only relay it to
        // members in contact. Resume travel if the player pulls away even
        // when they stay on the same side of the ramp.
        let Some(gap) = self.range[slot] else {
            return Target::Calm(area);
        };
        if (current == Target::Attack(area) && gap <= 20.) || (!self.radioed && gap <= 16.) {
            Target::Attack(area)
        } else {
            Target::Calm(area)
        }
    }
}

pub(super) fn initial(count: u8, i: usize) -> Target {
    match duty(count, i) {
        Duty::Patrol | Duty::Escort => Target::Calm(Area::Approach),
        Duty::Transit | Duty::Strike => Target::Calm(Area::Landing),
        Duty::Stores => Target::Stores,
        _ => Target::Guard,
    }
}

#[derive(Default)]
struct Contact {
    protect: bool,
    officer_lost: Option<u64>,
    last_seen: Option<u64>,
    strike: bool,
    avenge: bool,
}

impl Contact {
    fn observe(&mut self, tick: u64, count: u8, officer_alive: bool, near: bool, hurt: bool) {
        if !officer_alive {
            self.officer_lost.get_or_insert(tick);
        }
        if near {
            self.last_seen = Some(tick);
        }
        // Already deployed guards react to a real loss. Never attach a
        // second response to a single death, or pile on a new wave.
        if !self.protect && near && count >= 12 && !hurt && self.officer_lost.is_none() {
            self.strike = true;
        }
        if near
            && count >= 6
            && self.officer_lost.is_some_and(|lost| {
                tick.saturating_sub(lost) >= if hurt || count <= 6 { 180 } else { 60 }
            })
        {
            self.avenge = true;
        }
    }

    fn strike_target(&mut self, player: Option<Point>, marine: Option<Point>, hurt: bool) -> Option<Point> {
        if !self.protect {
            return player;
        }
        // Commit the resident strike only once the player reaches the
        // Marine. Losing health after contact doesn't recall the group.
        if marine.is_none() {
            self.strike = false;
        }
        let (player, marine) = player.zip(marine)?;
        if !hurt && distance2(player, marine) <= 16. * 16. {
            self.strike = true;
        }
        self.strike.then_some(marine)
    }
}

pub(super) struct Squads {
    patrol: Column,
    transit: Column,
    contact: Contact,
    strike: Chase,
    revenge: Chase,
    responders: [bool; MAX_DEFENDERS + 1],
    pursuit: bool,
    pending: Option<PendingCall>,
    applied: [Target; MAX_DEFENDERS + 1],
    pub error: Option<String>,
}

impl Squads {
    pub fn new(count: u8, protect: bool) -> Self {
        Self {
            patrol: Column::new(Mode::Patrol, Area::Approach),
            transit: Column::new(Mode::Transit, Area::Landing),
            contact: Contact { protect, ..Default::default() },
            strike: Chase::default(),
            revenge: Chase::default(),
            responders: [false; MAX_DEFENDERS + 1],
            pursuit: false,
            pending: None,
            applied: std::array::from_fn(|i| initial(count, i)),
            error: None,
        }
    }

    pub fn pursue(&mut self) {
        self.pursuit = true;
    }

    pub fn drain(&mut self) -> bool {
        if let Some(call) = &self.pending {
            let Some(result) = call.outcome() else {
                return false;
            };
            if let Err(e) = result {
                self.error = Some(e.message);
            }
            self.pending = None;
        }
        true
    }

    fn task(&self, count: u8, i: usize) -> Duty {
        let home = duty(count, i);
        match home {
            Duty::Escort | Duty::Stores | Duty::Transit => home,
            _ if self.pursuit => Duty::Intercept,
            _ if self.responders[i] => Duty::Retaliation,
            _ => home,
        }
    }

    fn mobilize(&mut self, count: u8, available: impl Fn(usize) -> bool) {
        // A single blast can wipe out the patrol and officer together.
        // Fill vacant places from the connected garrison once, without
        // pulling a column off its route or radioing an active hunter twice.
        let mut places = 2;
        for duty_needed in [Duty::Patrol, Duty::Guard, Duty::Strike] {
            for i in 2..=usize::from(count) {
                if duty(count, i) == duty_needed
                    && !(duty_needed == Duty::Strike && (self.contact.strike || self.contact.protect))
                    && !matches!(self.applied[i], Target::Attack(_))
                    && available(i)
                {
                    self.responders[i] = true;
                    places -= 1;
                    if places == 0 {
                        return;
                    }
                }
            }
        }
    }

    fn stand_down(&mut self, tick: u64) {
        if self
            .contact
            .last_seen
            .is_some_and(|last| tick.saturating_sub(last) >= column::SEARCH_TICKS)
        {
            self.contact.last_seen = None;
            self.contact.strike = false;
            self.responders.fill(false);
            self.strike = Chase::default();
            self.revenge = Chase::default();
            // Keep the officer-loss latch. One death still buys one response.
        }
    }

    fn strike_order(&self, i: usize) -> Target {
        if self.contact.protect {
            // Attack also calls see_players. This is a movement order
            // towards the escort; native perception decides whom to fire at.
            self.strike.target.map_or(self.applied[i], Target::Calm)
        } else {
            self.strike.order(i, self.applied[i])
        }
    }

    pub fn advance(&mut self, m: &dyn GuestMemory, job: &Job, calls: &Shared, tick: u64) {
        let free = self.drain();
        let count = job.defenders;
        let (patrol, transit, leader, marine) = {
            let r = job.roster();
            let positions = |role| {
                r.members
                    .iter()
                    .enumerate()
                    .filter(|(i, a)| {
                        a.alive
                            && a.driver_of.is_none()
                            && a.rider_squad.is_none()
                            && duty(count, *i) == role
                    })
                    .map(|(_, a)| a.position)
                    .collect::<Vec<_>>()
            };
            (
                positions(Duty::Patrol),
                positions(Duty::Transit),
                r.officer().is_some(),
                if self.contact.protect {
                    r.defense_marine(count).filter(|&p| column::contact(job.intent, p))
                } else {
                    None
                },
            )
        };
        self.transit.observe(tick, job.intent, &transit);
        if self.pursuit || self.error.is_some() || job.completed.load(Ordering::Acquire) {
            return;
        }
        let local = body(m, None);
        let player = local
            .map(|p| p.at)
            .filter(|&p| column::contact(job.intent, p));
        let hurt = local.is_none_or(|p| {
            p.body.shield(m).unwrap_or(0.) < 0.35 || p.body.health(m).unwrap_or(0.) < 0.6
        });
        let decided = self.contact.avenge;
        self.stand_down(tick);
        self.contact
            .observe(tick, count, leader, player.is_some(), hurt);
        let strike_target = self.contact.strike_target(player, marine, hurt);
        if self.contact.avenge && !decided {
            let r = job.roster();
            self.mobilize(count, |i| {
                r.members
                    .get(i)
                    .is_some_and(|a| a.alive && a.opposed_to_player && a.rider_squad.is_none())
            });
        }
        if !self.responders.contains(&true) {
            self.patrol.observe(tick, job.intent, &patrol);
        }
        {
            let r = job.roster();
            let walking = || {
                r.members
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| {
                        a.alive
                            && a.opposed_to_player
                            && a.driver_of.is_none()
                            && a.rider_squad.is_none()
                    })
                    .map(|(i, a)| (i, a.position))
            };
            let responding = &self.responders;
            if self.contact.strike {
                self.strike.observe(
                    job.intent,
                    strike_target,
                    walking().filter(|(i, _)| !responding[*i] && duty(count, *i) == Duty::Strike),
                );
            }
            if responding.contains(&true) {
                self.revenge.observe(
                    job.intent,
                    player,
                    walking().filter(|(i, _)| responding[*i]),
                );
            }
        }
        if !free {
            return;
        }
        let mut changes = [None; MAX_DEFENDERS + 1];
        for i in 1..=usize::from(count) {
            let desired = match self.task(count, i) {
                Duty::Patrol => Target::Calm(self.patrol.target()),
                Duty::Strike if self.contact.strike => self.strike_order(i),
                Duty::Retaliation => self.revenge.order(i, self.applied[i]),
                Duty::Guard | Duty::Strike => initial(count, i),
                _ => continue,
            };
            if self.applied[i] != desired {
                changes[i] = Some(desired);
            }
        }
        if changes.iter().all(Option::is_none) {
            return;
        }
        let job = job.clone();
        let ticket = calls::submit_incursion(calls, move |cx, _| {
            let job = job.clone();
            async move {
                job.issue(&cx, changes, true)
                    .await
                    .map(|n| json!(n))
                    .map_err(unavailable)
            }
        });
        match ticket {
            Ok(ticket) => {
                for (i, change) in changes.iter().enumerate() {
                    if matches!(change, Some(Target::Attack(_))) {
                        if self.responders[i] {
                            self.revenge.radioed = true;
                        } else {
                            self.strike.radioed = true;
                        }
                    }
                }
                for (active, new) in self.applied.iter_mut().zip(changes) {
                    if let Some(new) = new {
                        *active = new;
                    }
                }
                self.pending = Some(ticket)
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn view(&self, count: u8, r: &Roster) -> Value {
        let mut groups = Vec::new();
        for role in [
            Duty::Escort,
            Duty::Guard,
            Duty::Stores,
            Duty::Patrol,
            Duty::Transit,
            Duty::Strike,
            Duty::Retaliation,
            Duty::Intercept,
            Duty::Reinforcement,
        ] {
            let members: Vec<_> = if role == Duty::Reinforcement {
                r.reserve.members.iter().collect()
            } else {
                r.members
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.task(count, *i) == role)
                    .map(|(_, a)| a)
                    .collect()
            };
            if members.is_empty() {
                continue;
            }
            groups.push(
                json!({"role":role,"actors":members.iter().map(|a|a.actor).collect::<Vec<_>>(),
                "alive":members.iter().filter(|a|a.alive).count(),
                "route":match role {
                    Duty::Patrol => json!(self.patrol),
                    Duty::Transit => json!(self.transit),
                    Duty::Strike if self.contact.strike => json!(self.strike),
                    Duty::Retaliation => json!(self.revenge),
                    _ => Value::Null,
                }}),
            );
        }
        json!({"groups":groups,"pending":self.pending.is_some(),"error":self.error,
            "officer_lost_tick":self.contact.officer_lost,"last_contact_tick":self.contact.last_seen,
            "strike":self.contact.strike,"retaliation":self.responders.contains(&true)})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_moves_the_strike_to_the_marine_without_radioing_the_player() {
        for y in [-56., 56.] {
            let w = Intent {
                site: Some(1),
                commit: 1,
                generation: 1,
                start: [351., y, 4.],
                deck: [402., y, 11.],
                formation: 0,
            };
            let mut squads = Squads::new(13, true);
            // The player is uphill of the responders, the Marine downhill.
            let player = Some([366., y, 6.]);
            let marine = Some(w.start);
            let pair = [(11, [360., y, 5.]), (12, [362., y, 5.5])];
            squads.contact.observe(1, 13, true, true, false);
            assert_eq!(squads.contact.strike_target(Some(w.deck), marine, false), None);
            assert_eq!(squads.contact.strike_target(player, marine, true), None);
            squads.contact.observe(2, 13, false, true, false);
            squads.mobilize(13, |i| i >= 11);
            assert!(!squads.responders.contains(&true));
            let target = squads.contact.strike_target(player, marine, false);
            assert_eq!(target, marine);
            squads.strike.observe(w, target, pair.into_iter());
            assert_eq!(squads.strike_order(11), Target::Calm(Area::Approach));
            assert_eq!(squads.strike_order(12), Target::Calm(Area::Approach));
            assert_eq!(squads.contact.strike_target(player, marine, true), marine);
            assert_eq!(squads.contact.strike_target(None, marine, false), None);
            assert_eq!(squads.contact.strike_target(player, None, false), None);
            assert!(!squads.contact.strike);

            let mut normal = Squads::new(13, false);
            normal.contact.observe(1, 13, true, true, false);
            let target = normal.contact.strike_target(player, marine, false);
            assert_eq!(target, player);
            normal.strike.observe(w, target, pair.into_iter());
            assert_eq!(normal.strike_order(11), Target::Attack(Area::Landing));
        }
    }

    #[test]
    fn ridge_strike_closes_uphill_before_a_single_radio_sighting() {
        let w = Intent {
            site: Some(1),
            commit: 1,
            generation: 1,
            start: [319., -62., 6.],
            deck: [370., -62., 11.],
            formation: 0,
        };
        let player = [376., -62., 11.2];
        let mut team = Chase::default();
        let advance = Target::Calm(Area::Landing);
        let attack = Target::Attack(Area::Landing);
        let pair = [(11, [345.36, -61.95, 8.98]), (12, [336., -62., 7.67])];
        team.observe(w, Some(player), pair.into_iter());
        assert_eq!(team.order(11, initial(12, 11)), advance);
        let crest = [(11, [361., -62., 11.]), (12, [358., -62., 10.7])];
        team.observe(w, Some(player), crest.into_iter());
        assert_eq!(team.order(11, advance), attack);
        assert_eq!(team.order(12, advance), advance, "rear walker should keep climbing");
        team.radioed = true;
        team.observe(w, Some([380., -62., 11.]), crest.into_iter());
        assert_eq!(team.order(11, attack), attack, "allow a little combat movement");
        team.observe(w, Some([383., -62., 11.]), crest.into_iter());
        assert_eq!(team.order(11, attack), advance, "pursue a retreat on the same landing");
        team.observe(w, Some(player), crest.into_iter());
        assert_eq!(team.order(11, advance), advance, "no repeated radio sighting");
        team.observe(w, Some(w.start), crest.into_iter());
        let chase = Target::Calm(Area::Approach);
        assert_eq!(team.order(11, attack), chase);
        team.observe(w, Some(w.start), [(11, w.start)].into_iter());
        assert_eq!(team.order(11, chase), chase);
    }

    #[test]
    fn losing_contact_releases_both_teams_without_a_second_revenge_wave() {
        let mut squads = Squads::new(12, false);
        squads.contact.observe(1, 12, true, true, false);
        squads.contact.observe(2, 12, false, true, false);
        squads.contact.observe(62, 12, false, true, false);
        squads.mobilize(12, |_| true);
        squads.stand_down(62 + column::SEARCH_TICKS - 1);
        assert!(squads.contact.strike);
        assert_eq!(squads.task(12, 2), Duty::Retaliation);
        squads.stand_down(62 + column::SEARCH_TICKS);
        assert!(!squads.contact.strike);
        assert_eq!(squads.task(12, 2), Duty::Patrol);
        assert!(squads.contact.avenge);
        squads.contact.observe(600, 12, false, true, false);
        assert!(!squads.contact.strike);
        assert!(!squads.responders.contains(&true));
    }

    #[test]
    fn traveling_and_patrolling_teams_have_separate_calm_destinations() {
        for count in 1..=MAX_DEFENDERS as u8 {
            let group = |role| {
                (1..=usize::from(count))
                    .filter(|&i| duty(count, i) == role)
                    .collect::<Vec<_>>()
            };
            assert_eq!(group(Duty::Transit).len(), if count >= 9 { 3 } else { 0 });
            for i in group(Duty::Transit) {
                assert_eq!(agent::hot::region::defender_surface(i - 1), 2);
                assert_eq!(initial(count, i), Target::Calm(Area::Landing));
            }
            for i in group(Duty::Patrol) {
                assert_eq!(initial(count, i), Target::Calm(Area::Approach));
            }
            for i in group(Duty::Stores) {
                assert_eq!(agent::hot::region::defender_surface(i - 1), 4);
            }
        }
    }
    #[test]
    fn a_passing_column_cannot_supply_three_kills_or_a_free_clear() {
        for count in [6, 10, 11, 12, 13] {
            let losses = |dead: &[usize]| {
                let living = (1..=usize::from(count))
                    .filter(|&i| duty(count, i) != Duty::Transit && !dead.contains(&i))
                    .count();
                garrison(count) - living as u8
            };
            assert_eq!(losses(&[]), 0);
            assert_eq!(losses(&[1]), 1);
            if count >= 9 {
                assert_eq!(losses(&[4, 8, 9]), 0);
                assert_eq!(garrison(count), count - 3);
            }
        }
    }

    #[test]
    fn losing_the_patrol_with_the_officer_calls_only_surviving_local_guards() {
        let mut squads = Squads::new(10, false);
        squads.mobilize(10, |i| i > 3);
        assert_eq!(squads.task(10, 10), Duty::Retaliation);
        assert_eq!(squads.responders.iter().filter(|&&b| b).count(), 1);
        let mut empty = Squads::new(9, false);
        empty.mobilize(9, |i| i > 3);
        assert!(!empty.responders.contains(&true));
        let mut busy = Squads::new(12, false);
        busy.applied[11] = Target::Attack(Area::Approach);
        busy.mobilize(12, |i| i > 3);
        assert_eq!(busy.task(12, 11), Duty::Strike);
        assert_eq!(busy.task(12, 12), Duty::Retaliation);
        assert_eq!(busy.task(12, 10), Duty::Retaliation);
    }

    #[test]
    fn officer_loss_redirects_patrol_once_and_hurt_players_get_time() {
        let mut squads = Squads::new(12, false);
        squads.contact.observe(1, 12, true, false, false);
        assert!(!squads.contact.strike);
        squads.contact.observe(5, 12, true, true, false);
        assert!(squads.contact.strike);
        squads.contact.observe(10, 12, false, true, false);
        squads.contact.observe(70, 12, false, true, true);
        assert!(!squads.contact.avenge);
        squads.contact.observe(190, 12, false, true, true);
        assert!(squads.contact.avenge);
        squads.mobilize(12, |_| true);
        assert_eq!(squads.task(12, 2), Duty::Retaliation);
        squads.pursue();
        assert_eq!(squads.task(12, 2), Duty::Intercept);
        assert_eq!(squads.task(12, 4), Duty::Transit);
        assert_eq!(squads.task(12, 5), Duty::Stores);
    }
}
