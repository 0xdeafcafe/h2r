//! What the authority's running script publishes after each tick
//! (docs/formats/rules/rules-engine.md, "The host runtime"): its show state to the
//! actor channel, the objective HUDs, the walls and the pickers' cues.
//! Each is sent when it changes, or again on its repeat, and nothing is
//! copied or encoded on a tick that leaves it as it was.

use ::rules::sun::Sun;
use ::rules::vm::Objective;
use guest_layout::GuestMemory;

use super::{Runtime, Status};

/// The script's show state as last encoded for the actor channel's `Show`
/// record, with its bytes. The record is offered every tick the authority
/// runs the script (the capture takes it each tick, and a tick with none
/// retracts it), so the bytes are kept and the state is encoded again only
/// when it differs from the one they encode.
#[derive(Default)]
pub struct ShowCue {
    pub last: Option<(::rules::show::State, Vec<u8>)>,
    /// How many times a state was encoded.
    #[cfg(test)]
    pub encodes: usize,
}

impl ShowCue {
    /// The bytes of `state`, encoded only when it is not the last one.
    pub fn bytes(&mut self, state: &::rules::show::State) -> &[u8] {
        if !matches!(&self.last, Some((last, _)) if last == state) {
            #[cfg(test)]
            {
                self.encodes += 1;
            }
            self.last = Some((state.clone(), state.encode()));
        }
        &self.last.as_ref().expect("set above").1
    }

    /// Forgets the last state: nothing is offered, or another program or
    /// authority starts over.
    pub fn forget(&mut self) {
        self.last = None;
    }
}

/// Whether the authority sends the walls cue, or the markers cues, now: the
/// list changed since the last one, or the last one is `WALLS_REPEAT` ticks
/// old. An emptied list repeats too: the channel can drop a cue, and a client
/// that missed the only empty one would draw the last list for good. Nothing
/// shown and nothing sent is nothing to say.
pub fn walls_due(
    last: Option<&(Vec<(u32, Option<u8>)>, u32)>,
    shown: &[(u32, Option<u8>)],
    tick: u32,
) -> bool {
    match last {
        None => !shown.is_empty(),
        Some((sent, at)) => {
            sent != shown || tick.wrapping_sub(*at) >= ::rules::show::WALLS_REPEAT
        }
    }
}

/// Whether the authority sends the music cue now, as [`walls_due`] says of a
/// list: silence is the empty one.
pub fn music_due(last: Option<(Option<u16>, u32)>, music: Option<u16>, tick: u32) -> bool {
    match last {
        None => music.is_some(),
        Some((sent, at)) => {
            sent != music || tick.wrapping_sub(at) >= ::rules::show::MUSIC_REPEAT
        }
    }
}

/// Whether the authority sends the clock cue now, as [`walls_due`] says of a
/// list: no clock is the empty one.
pub fn sun_due(last: Option<(Option<Sun>, u32)>, sun: Option<Sun>, tick: u32) -> bool {
    match last {
        None => sun.is_some(),
        Some((sent, at)) => sent != sun || tick.wrapping_sub(at) >= ::rules::show::SUN_REPEAT,
    }
}

/// A team's objective as last sent, and the tick it was sent.
pub type SentObjective = Option<(Objective, u32)>;

/// Whether the authority sends a team's objective cue now, as [`walls_due`]
/// says of a list: nothing set is the empty one. A gauge or a clock that only
/// moved waits [`METER_STEP`](::rules::show::METER_STEP) ticks.
pub fn objective_due(last: SentObjective, now: &Objective, tick: u32) -> bool {
    use ::rules::show::{METER_STEP, OBJECTIVE_REPEAT};
    let still = |o: &Objective| Objective { meter: o.meter.map(|(_, of)| (0, of)), ends: o.ends.map(|_| 0), ..*o };
    match last {
        None => !now.is_empty(),
        Some((sent, at)) => {
            let age = tick.wrapping_sub(at);
            still(&sent) != still(now) || age >= OBJECTIVE_REPEAT || (sent != *now && age >= METER_STEP)
        }
    }
}

/// The cues that take a script's shows off the clients when it goes, for the
/// kinds it sent any of, each of the `teams` it sent an objective and each of
/// the pickers `picks` it last offered.
pub fn parting_cues(
    walls: bool,
    markers: bool,
    music: bool,
    sun: bool,
    cinematic: bool,
    teams: &[u8],
    picks: &[::rules::vm::PickOffer],
) -> Vec<::rules::show::Cue> {
    use ::rules::show::{Cue, ObjectiveCue, marker_cues};
    let mut out = Vec::new();
    if walls {
        out.push(Cue::Walls(Vec::new()));
    }
    if markers {
        out.extend(marker_cues(&[]));
    }
    if music {
        out.push(Cue::Music(None));
    }
    if sun {
        out.push(Cue::Sun(None));
    }
    if cinematic {
        out.push(Cue::Cinematic(None));
    }
    out.extend(teams.iter().map(|&team| Cue::Objective(ObjectiveCue::of(team, &Objective::default(), 0))));
    out.extend(picks.iter().map(|old| {
        Cue::Pick(::rules::vm::PickOffer {
            slot: old.slot,
            title: old.title,
            rows: Vec::new(),
        })
    }));
    out
}

impl Runtime {
    /// Offers the running script's show state to the actor channel's
    /// `Show` record (`crate::rules::world::show::offer_state`), from the
    /// authority that runs the script. A film's run offers none: it has
    /// no channel. Anything else forgets what was offered, so the channel
    /// retracts the last state from its peers.
    pub fn send_show(&mut self) {
        match &self.status {
            Status::Running(r) if r.authority == Some(true) && !self.film => {
                crate::rules::world::show::offer_state(self.show_cue.bytes(r.vm.show()).to_vec());
            }
            _ => {
                self.show_cue.forget();
                crate::rules::world::show::forget_state();
            }
        }
    }

    /// Feeds the objective HUDs from the running script's show state, for
    /// each local user (`crate::rules::world::hud`), and hides them once no
    /// script feeds them. `None` for a game with no guest to read.
    pub fn publish_hud(&mut self, m: Option<&dyn GuestMemory>) {
        let (on, objective) = match (&self.status, m) {
            (Status::Running(r), Some(m)) => (
                crate::rules::world::hud::publish(m, r.vm.ir(), r.vm.show(), &r.zones),
                crate::objective_hud::publish(m, r.vm.ir(), &r.vm.ext().objectives, r.vm.ext().tick, &r.zones),
            ),
            _ => (false, false),
        };
        if self.hud_on && !on {
            crate::rules::world::hud::clear();
        }
        if self.objective_on && !objective {
            crate::objective_hud::clear();
        }
        self.hud_on = on;
        self.objective_on = objective;
    }

    /// Sends the areas the script shows to the clients as a walls cue
    /// (`::rules::show::Cue::Walls`), from the authority that runs the
    /// script. A film's run sends none: it has no channel.
    pub fn send_walls(&mut self, tick: u32) {
        let shown = match &self.status {
            Status::Running(r) if r.authority == Some(true) && !self.film => r.vm.shown_areas(),
            _ => return,
        };
        if walls_due(self.wall_cue.as_ref(), shown, tick) {
            let shown = shown.to_vec();
            crate::rules::world::show::walls(tick, shown.clone());
            self.wall_cue = Some((shown, tick));
        }
    }

    /// Sends the markers the script shows to the clients
    /// (`::rules::show::Cue::Markers`), as [`Runtime::send_walls`] sends
    /// its areas.
    pub fn send_markers(&mut self, tick: u32) {
        let shown = match &self.status {
            Status::Running(r) if r.authority == Some(true) && !self.film => r.vm.shown_markers(),
            _ => return,
        };
        if walls_due(self.marker_cue.as_ref(), shown, tick) {
            crate::rules::world::show::markers(tick, shown);
            self.marker_cue = Some((shown.to_vec(), tick));
        }
    }

    /// Sends the music the script plays to the clients
    /// (`::rules::show::Cue::Music`), as [`Runtime::send_walls`] sends its
    /// areas.
    pub fn send_music(&mut self, tick: u32) {
        let music = match &self.status {
            Status::Running(r) if r.authority == Some(true) && !self.film => r.vm.music(),
            _ => return,
        };
        if music_due(self.music_cue, music, tick) {
            crate::rules::world::show::push(tick, ::rules::show::Cue::Music(music));
            self.music_cue = Some((music, tick));
        }
    }

    /// Sends the script's clock to the clients (`::rules::show::Cue::Sun`),
    /// as [`Runtime::send_walls`] sends its areas: the hour it reads now and
    /// its speed, which they count on from their own tick.
    pub fn send_sun(&mut self, tick: u32) {
        let sun = match &self.status {
            Status::Running(r) if r.authority == Some(true) && !self.film => r.vm.sun(),
            _ => return,
        };
        if sun_due(self.sun_cue, sun, tick) {
            let cue = ::rules::show::Cue::Sun(sun.map(|s| (s.at(tick), s.speed)));
            crate::rules::world::show::push(tick, cue);
            self.sun_cue = Some((sun, tick));
        }
    }

    /// Sends each team's objective HUD to the clients
    /// (`::rules::show::Cue::Objective`), as [`Runtime::send_walls`] sends
    /// its areas, with the ticks its clock has left.
    pub fn send_objectives(&mut self, tick: u32) {
        let objectives = match &self.status {
            Status::Running(r) if r.authority == Some(true) && !self.film => &r.vm.ext().objectives,
            _ => return,
        };
        for (team, (now, last)) in (0u8..).zip(objectives.iter().zip(&mut self.objective_cues)) {
            if objective_due(*last, now, tick) {
                let cue = ::rules::show::ObjectiveCue::of(team, now, tick);
                crate::rules::world::show::push(tick, ::rules::show::Cue::Objective(cue));
                *last = Some((*now, tick));
            }
        }
    }

    /// Hands the script's clock to this machine's sun
    /// (`crate::match_sun`), and once more with none when the script gave it
    /// back or went.
    pub fn publish_sun(&mut self) {
        let sun = self.running().and_then(|r| r.vm.sun());
        if sun.is_some() || self.sunned {
            self.sunned = sun.is_some();
            crate::match_sun::set_script(sun);
        }
    }

    /// Before the running script goes: the clients hear that its walls,
    /// markers, music, clock, objectives, pickers and cinematic went, which no
    /// later tick would send.
    pub fn clear_viewers(&mut self) {
        let walls = self.wall_cue.take().is_some();
        let markers = self.marker_cue.take().is_some();
        let music = self.music_cue.take().is_some();
        let sun = self.sun_cue.take().is_some();
        let sent = std::mem::take(&mut self.objective_cues);
        let teams: Vec<u8> = (0u8..).zip(sent).filter_map(|(team, last)| last.map(|_| team)).collect();
        let picks = self.pick_cue.take().map_or(Vec::new(), |(offers, _)| offers);
        let Status::Running(r) = &self.status else { return };
        // This machine's own cinematic is ended at the next boundary
        // (`pre_tick`), which forgets it.
        for cue in parting_cues(walls, markers, music, sun, self.cinematic, &teams, &picks) {
            crate::rules::world::show::push(r.vm.ext().tick, cue);
        }
    }

    /// Sends the pickers' offers to the clients as `Pick` cues
    /// (`::rules::show::Cue::Pick`), one per picker, from the authority
    /// that runs the script: again when the offers change and every
    /// `::rules::show::PICK_REPEAT` ticks while any stands, so a machine
    /// that joins late has them. A picker taken away goes as an empty
    /// one, which takes the asking on the clients off. A film's run
    /// sends none: it has no channel.
    pub fn send_picks(&mut self, tick: u32) {
        let offers = match &self.status {
            // The loadout pickers are asked through the player's window
            // (`crate::rules::world::choice`), not as cues.
            Status::Running(r) if r.authority == Some(true) && !self.film => r.vm.plain_picks(),
            _ => return,
        };
        let (sent, at) = match self.pick_cue.as_ref() {
            Some((sent, at)) => (Some(sent.as_slice()), *at),
            None => (None, tick),
        };
        let changed = sent != Some(offers.as_slice());
        let repeat = !offers.is_empty() && tick.wrapping_sub(at) >= ::rules::show::PICK_REPEAT;
        if !changed && !repeat {
            return;
        }
        for old in sent.into_iter().flatten() {
            if !offers.iter().any(|o| o.slot == old.slot) {
                crate::rules::world::show::pick_offer(
                    tick,
                    ::rules::vm::PickOffer {
                        slot: old.slot,
                        title: old.title,
                        rows: Vec::new(),
                    },
                );
            }
        }
        for offer in &offers {
            crate::rules::world::show::pick_offer(tick, offer.clone());
        }
        self.pick_cue = Some((offers, tick));
    }

    /// The walls the running script shows in play (`show_area`), in the
    /// order it showed them; none when no script runs
    /// (`crate::rules::world::walls`).
    pub fn walls(&self) -> Vec<crate::markers_world::Wall> {
        match self.running() {
            Some(r) => crate::rules::world::walls::of(r.vm.shown_areas(), &r.zones),
            None => Vec::new(),
        }
    }

    /// The markers the running script shows in play (`show_marker`), in the
    /// order it showed them.
    pub fn markers(&self) -> Vec<crate::markers_world::Entry> {
        match self.running() {
            Some(r) => crate::rules::world::walls::markers(r.vm.shown_markers(), &r.zones, &r.table),
            None => Vec::new(),
        }
    }

    /// Hands the shown markers to the window's world-line source, as
    /// [`Runtime::publish_walls`] hands it the walls.
    pub fn publish_markers(&mut self) {
        let shows = self
            .running()
            .is_some_and(|r| !r.vm.shown_markers().is_empty());
        if shows || self.marked {
            self.marked = shows;
            crate::markers_world::publish_script(self.markers());
        }
    }

    /// Hands the walls to the window's world-line source: after each
    /// tick, and once more with none when the script's end took them off.
    pub fn publish_walls(&mut self) {
        // Nothing shown makes no walls: with none published either, there
        // is nothing to build or say.
        let shows = self
            .running()
            .is_some_and(|r| !r.vm.shown_areas().is_empty());
        if !shows && !self.walled {
            return;
        }
        let walls = self.walls();
        if !walls.is_empty() || self.walled {
            self.walled = !walls.is_empty();
            crate::markers_world::publish_walls(walls);
        }
    }
}
