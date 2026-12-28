//! `rules.watch` (docs/extensions/agent/agent-api-modes.md, "Rules
//! scripts"): what each line of the running script last did, and how the
//! match stands. The VM keeps a trace only while somebody asks.

use ::rules::trace::{MAX_SPOTS, Spot};
use agent_proto::rules as wire;
use guest_layout::GuestMemory;
use guest_layout::view::players;

use super::{Runtime, Status};
use crate::rules::guest;

/// How long the VM keeps its trace after the last ask, in ticks.
pub(super) const KEEPS: u32 = 10 * ::rules::caps::TICKS_PER_SECOND as u32;

impl Runtime {
    /// `rules.watch`: reads the places asked for, and from here on keeps
    /// what they hold.
    pub fn watch(&mut self, m: &dyn GuestMemory, params: wire::WatchParams) -> wire::Watched {
        let (sides, seats) = standing(m);
        let Status::Running(r) = &mut self.status else {
            return wire::Watched { sides, players: seats, ..Default::default() };
        };
        let spots = params.marks.into_iter().take(MAX_SPOTS)
            .map(|k| Spot { handler: k.handler, from: k.from, at: k.at, reg: k.reg, counts: k.counts })
            .collect();
        r.vm.watch(Some(spots));
        let tick = r.vm.ext().tick;
        r.watched = tick;
        let trace = r.vm.trace().expect("just asked for");
        let ran = trace.ran(tick.saturating_sub(KEEPS)).into_iter()
            .map(|(handler, from, to, tick)| wire::Stretch { handler, from, to, tick }).collect();
        let values = trace.seen().iter().map(|s| s.map(|s| wire::Held { tick: s.tick, value: s.value })).collect();
        let acts = trace.acts()
            .map(|(handler, op, act)| wire::Did { handler, op, tick: act.tick, entry: act.entry, args: act.args.clone() }).collect();
        wire::Watched { tick, hash: Some(r.hash.to_string()), ran, values, acts, sides, players: seats }
    }
}

/// The teams with their scores, in a game with teams, and every player.
fn standing(m: &dyn GuestMemory) -> (Vec<wire::Side>, Vec<wire::Seat>) {
    let mut seats = Vec::new();
    if let Ok(Some(array)) = players::array(m) {
        for (handle, p) in array.live(m, ::rules::ty::MAX_PLAYERS as i32).unwrap_or_default() {
            if !p.listed(m).unwrap_or(false) {
                continue;
            }
            let slot = handle.index() as u8;
            let name = p.name(m).unwrap_or_default();
            let bot = name.starts_with(live_proto::bots::BOT_MARK);
            seats.push(wire::Seat {
                slot,
                name: name.trim_start_matches(live_proto::bots::BOT_MARK).trim().to_owned(),
                bot,
                team: p.team(m).ok().and_then(|t| u8::try_from(t).ok()).unwrap_or(0),
                score: guest::player_score(m, slot).unwrap_or(0),
            });
        }
    }
    let mut sides: Vec<wire::Side> = Vec::new();
    if guest::variant(m, "team_play").is_ok_and(|on| on != 0) {
        let mut teams: Vec<u8> = seats.iter().map(|s| s.team).collect();
        teams.sort_unstable();
        teams.dedup();
        sides = teams.into_iter().map(|team| wire::Side { team, score: guest::team_score(m, team).unwrap_or(0) }).collect();
    }
    (sides, seats)
}
