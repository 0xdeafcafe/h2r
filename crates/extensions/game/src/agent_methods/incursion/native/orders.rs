//! A fireteam owns one decision across the individual scenario slots.
//! Members keep their original native identities for scoring and cleanup.
use super::{
    column::{Area, Column, Mode},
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
    officer_lost: Option<u64>,
    strike: bool,
    avenge: bool,
}

impl Contact {
    fn observe(&mut self, tick: u64, count: u8, officer_alive: bool, near: bool, hurt: bool) {
        if !officer_alive {
            self.officer_lost.get_or_insert(tick);
        }
        // Already deployed guards react to a real loss. Never attach a
        // second response to a single death, or pile on a new wave.
        if near && count >= 12 && !hurt && self.officer_lost.is_none() {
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
}

pub(super) struct Squads {
    patrol: Column,
    transit: Column,
    contact: Contact,
    responders: [bool; MAX_DEFENDERS + 1],
    pursuit: bool,
    pending: Option<PendingCall>,
    applied: [Target; MAX_DEFENDERS + 1],
    pub error: Option<String>,
}

impl Squads {
    pub fn new(count: u8) -> Self {
        Self {
            patrol: Column::new(Mode::Patrol, Area::Approach),
            transit: Column::new(Mode::Transit, Area::Landing),
            contact: Contact::default(),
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

    pub fn advance(&mut self, m: &dyn GuestMemory, job: &Job, calls: &Shared, tick: u64) {
        let free = self.drain();
        let count = job.defenders;
        let (patrol, transit, leader) = {
            let r = job.roster();
            let positions = |role| {
                r.members
                    .iter()
                    .enumerate()
                    .filter(|(i, a)| a.alive && a.rider_squad.is_none() && duty(count, *i) == role)
                    .map(|(_, a)| a.position)
                    .collect::<Vec<_>>()
            };
            (
                positions(Duty::Patrol),
                positions(Duty::Transit),
                r.officer().is_some(),
            )
        };
        self.transit.observe(tick, job.intent, &transit);
        if self.pursuit || self.error.is_some() || job.completed.load(Ordering::Acquire) {
            return;
        }
        let local = body(m, None);
        let near = local.is_some_and(|p| {
            [job.intent.start, job.intent.deck]
                .iter()
                .any(|&anchor| distance2(anchor, p.at) < 32. * 32.)
        });
        let hurt = local.is_none_or(|p| {
            p.body.shield(m).unwrap_or(0.) < 0.35 || p.body.health(m).unwrap_or(0.) < 0.6
        });
        let decided = self.contact.avenge;
        self.contact.observe(tick, count, leader, near, hurt);
        if self.contact.avenge && !decided {
            let r = job.roster();
            self.mobilize(count, |i| {
                r.members
                    .get(i)
                    .is_some_and(|a| a.alive && a.opposed_to_player && a.rider_squad.is_none())
            });
        }
        if !self.contact.avenge {
            self.patrol.observe(tick, job.intent, &patrol);
        }
        if !free {
            return;
        }
        let mut changes = [None; MAX_DEFENDERS + 1];
        for i in 1..=usize::from(count) {
            let desired = match self.task(count, i) {
                Duty::Patrol => Target::Calm(self.patrol.target()),
                Duty::Strike if self.contact.strike => Target::Attack(Area::Approach),
                Duty::Retaliation => Target::Attack(
                    if local.is_some_and(|p| {
                        distance2(p.at, job.intent.deck) < distance2(p.at, job.intent.start)
                    }) {
                        Area::Landing
                    } else {
                        Area::Approach
                    },
                ),
                _ => continue,
            };
            // One sighting on dispatch. Subsequent detection and pursuit
            // belong to native AI, even if the player breaks line of sight.
            if self.applied[i] != desired && !matches!(self.applied[i], Target::Attack(_)) {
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
            groups.push(json!({"role":role,"actors":members.iter().map(|a|a.actor).collect::<Vec<_>>(),
                "alive":members.iter().filter(|a|a.alive).count(),
                "route":match role{Duty::Patrol=>Some(&self.patrol),Duty::Transit=>Some(&self.transit),_=>None}}));
        }
        json!({"groups":groups,"pending":self.pending.is_some(),"error":self.error,
            "officer_lost_tick":self.contact.officer_lost,"strike":self.contact.strike,"retaliation":self.responders.contains(&true)})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut squads = Squads::new(10);
        squads.mobilize(10, |i| i > 3);
        assert_eq!(squads.task(10, 10), Duty::Retaliation);
        assert_eq!(squads.responders.iter().filter(|&&b| b).count(), 1);
        let mut empty = Squads::new(9);
        empty.mobilize(9, |i| i > 3);
        assert!(!empty.responders.contains(&true));
        let mut busy = Squads::new(12);
        busy.applied[11] = Target::Attack(Area::Approach);
        busy.mobilize(12, |i| i > 3);
        assert_eq!(busy.task(12, 11), Duty::Strike);
        assert_eq!(busy.task(12, 12), Duty::Retaliation);
        assert_eq!(busy.task(12, 10), Duty::Retaliation);
    }

    #[test]
    fn officer_loss_redirects_patrol_once_and_hurt_players_get_time() {
        let mut squads = Squads::new(12);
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
