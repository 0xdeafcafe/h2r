//! A small rolling route, including changes of mind between pushes.
use crate::director::expedition::driver::Sample;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

// Map ticks, independent of wall time and the cadence of model turns.
const DWELL: u64 = 120;
const SETTLE: u64 = 30;
pub(super) const MAX_GAP: u64 = 30;

struct Stay {
    id: u64,
    zone: &'static str,
    anchor: [f32; 3],
    since: u64,
    revisits: u32,
    returning: bool,
    qualified: bool,
    response: Option<&'static str>,
}

struct Seen {
    anchor: [f32; 3],
    away_since: Option<u64>,
    departed: bool,
    revisits: u32,
    response: Option<&'static str>,
}

fn moved([x, y, z]: [f32; 3], pos: [f32; 3]) -> bool {
    (x - pos[0]).hypot(y - pos[1]).hypot(z - pos[2]) > 3.
}

#[derive(Default)]
pub(super) struct Watch {
    pub sequence: u64,
    pub route: VecDeque<Value>,
    pub events: VecDeque<Value>,
    last_push: Option<u64>,
    next_point: u64,
    seat: Option<bool>,
    down: bool,
    direction: i8,
    extremum: Option<f32>,
    zone: Option<&'static str>,
    changed: bool,
    last_tick: Option<u64>,
    stay: Option<Stay>,
    seen: BTreeMap<&'static str, Seen>,
}

pub(super) fn remember(list: &mut VecDeque<Value>, max: usize, row: Value) {
    if list.len() >= max {
        list.pop_front();
    }
    list.push_back(row);
}

impl Watch {
    pub fn interrupt(&mut self) {
        self.stay = None;
        self.seen.clear();
        self.last_tick = None;
    }

    pub fn visit(&self) -> Value {
        let Some(s) = self.stay.as_ref().filter(|s| s.qualified) else {
            return Value::Null;
        };
        json!({"id":s.id,"zone":s.zone,"dwell_ticks":self.last_tick.unwrap()-s.since,
            "revisits":s.revisits,"response":s.response})
    }

    pub fn opportunity(&self) -> Option<u64> {
        let s = self.stay.as_ref()?;
        (s.qualified && s.response.is_none()).then_some(s.id)
    }

    pub fn interest(&self) -> Option<(&'static str, bool)> {
        let stay = self.stay.as_ref().filter(|s| s.qualified)?;
        Some((stay.zone, stay.returning))
    }

    pub fn respond(&mut self, action: &'static str) {
        if let Some(s) = &mut self.stay {
            s.response = Some(action);
            if let Some(area) = self.seen.get_mut(s.zone) {
                area.response = s.response;
            }
        }
    }

    pub fn answered(&self) -> bool {
        self.stay.as_ref().is_some_and(|s| s.response.is_some())
    }

    // A brief crossing or jitter at an area boundary isn't a return.
    // Count time within a small radius, never time spent traversing a lane.
    fn track(&mut self, sample: &Sample, zone: &'static str, forced: bool) {
        let tick = sample.tick;
        if self
            .last_tick
            .is_some_and(|last| tick <= last || tick - last > MAX_GAP)
        {
            self.interrupt();
        }
        let Some(pos) = sample.pos.filter(|_| !sample.dead && !forced) else {
            self.interrupt();
            return;
        };
        self.last_tick = Some(tick);
        // Occupying a seat stops dwell. It only counts as leaving if the
        // vehicle actually takes the player out of the area for a second.
        for (&name, area) in &mut self.seen {
            if zone != name && moved(area.anchor, pos) {
                let since = *area.away_since.get_or_insert(tick);
                area.departed |= tick - since >= SETTLE;
            } else {
                area.away_since = None;
            }
        }
        // A stopped vehicle may be wrecked. Never infer a preference from
        // an approach, a road, a locked exit or the observation pad.
        if sample.in_vehicle || !matches!(zone, "rim" | "yard" | "deck" | "north" | "south") {
            self.stay = None;
            return;
        }
        if self.stay.as_ref().is_none_or(|s| s.zone != zone) {
            let previous = self.seen.get(zone);
            let returning = previous.is_some_and(|area| area.departed);
            let revisits = previous.map_or(0, |area| area.revisits + u32::from(returning));
            self.stay = Some(Stay {
                id: self.sequence,
                zone,
                anchor: pos,
                since: tick,
                revisits,
                returning,
                qualified: false,
                response: previous
                    .filter(|area| !area.departed)
                    .and_then(|area| area.response),
            });
        }
        let s = self.stay.as_mut().unwrap();
        if moved(s.anchor, pos) {
            s.id = self.sequence;
            s.anchor = pos;
            s.since = tick;
            s.qualified = false;
        }
        let dwell = tick - s.since;
        if dwell >= SETTLE {
            self.seen.insert(
                zone,
                Seen {
                    anchor: s.anchor,
                    away_since: None,
                    departed: false,
                    revisits: s.revisits,
                    response: s.response,
                },
            );
            if !s.qualified && (dwell >= DWELL || s.returning) {
                s.qualified = true;
                self.changed = true;
            }
        }
    }

    pub fn event(&mut self, tick: u64, event: &str) {
        self.changed = true;
        remember(&mut self.events, 8, json!({"tick":tick,"event":event}));
    }

    pub fn sample(&mut self, sample: &Sample, zone: &'static str, forced: bool) {
        self.sequence += 1;
        self.track(sample, zone, forced);
        let tick = sample.tick;
        if sample.dead != self.down {
            self.event(tick, if sample.dead { "died" } else { "respawned" });
            self.down = sample.dead;
            self.seat = None;
            self.extremum = None;
            self.direction = 0;
        }
        let Some([x, y, z]) = sample.pos.filter(|_| !sample.dead) else {
            return;
        };
        let transition = self.seat != Some(sample.in_vehicle) || self.zone != Some(zone);
        if let Some(previous) = self.seat.replace(sample.in_vehicle)
            && previous != sample.in_vehicle
        {
            self.event(
                tick,
                if sample.in_vehicle {
                    "boarded"
                } else {
                    "dismounted"
                },
            );
        }
        if self.zone.replace(zone) != Some(zone) {
            self.event(tick, zone);
        }
        // Wait for a real reversal, not chassis jitter on a slope.
        let edge = *self.extremum.get_or_insert(x);
        let delta = x - edge;
        if delta.abs() >= 5.0 {
            let heading = if delta > 0. { 1 } else { -1 };
            if heading != self.direction {
                self.event(
                    tick,
                    if heading > 0 {
                        "advancing"
                    } else {
                        "doubling_back"
                    },
                );
                self.direction = heading;
            }
            self.extremum = Some(x);
        } else if delta * f32::from(self.direction) > 0. {
            self.extremum = Some(x);
        }
        if tick >= self.next_point || transition {
            self.next_point = tick + 60;
            remember(
                &mut self.route,
                10,
                json!({"tick":tick,
                "position":[x.round(),y.round(),z.round()],"in_vehicle":sample.in_vehicle,"zone":zone}),
            );
        }
    }

    pub fn due(&mut self, tick: u64, scripted: bool) -> bool {
        let interval = if scripted { 30 } else { 90 };
        if let Some(last) = self.last_push {
            let elapsed = tick.saturating_sub(last);
            if elapsed < interval || (!self.changed && elapsed < 450) {
                return false;
            }
        }
        self.last_push = Some(tick);
        self.changed = false;
        true
    }
}
