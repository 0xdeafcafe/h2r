//! A small rolling route, including changes of mind between pushes.
use crate::director::expedition::driver::Sample;
use serde_json::{Value, json};
use std::collections::VecDeque;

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
}

pub(super) fn remember(list: &mut VecDeque<Value>, max: usize, row: Value) {
    if list.len() >= max {
        list.pop_front();
    }
    list.push_back(row);
}

impl Watch {
    pub fn event(&mut self, tick: u64, event: &str) {
        self.changed = true;
        remember(&mut self.events, 8, json!({"tick":tick,"event":event}));
    }

    pub fn sample(&mut self, sample: &Sample, zone: &'static str) {
        self.sequence += 1;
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
