//! Demand-driven observations of the linked game's sun maps.
use std::time::Duration;

use agent_proto_render::{RenderSunCoverage, SunShadowCoverage};
use serde_json::{Value, json};
use timeline::host_clock::Instant;

#[derive(Debug, Default)]
pub struct Shadows {
    pub coverage: Option<SunShadowCoverage>,
    pub note: Option<String>,
    pub wanted: bool,
    pub pending: bool,
    scope: Option<(u64, String)>,
    last: Option<Instant>,
}

impl Shadows {
    pub fn observe(&mut self, now: Instant) -> Value {
        self.wanted = true;
        let age = self
            .last
            .map(|t| now.saturating_duration_since(t).as_millis() as u64);
        json!({"coverage": self.coverage, "pending": self.pending, "age_ms": age, "note": self.note})
    }

    pub fn off(&mut self, why: &str) {
        if self.note.as_deref() != Some(why) || self.scope.is_some() {
            *self = Self {
                note: Some(why.into()),
                ..Self::default()
            };
        }
        self.wanted = false;
    }

    pub fn request(&mut self, now: Instant, pair: u64, map: &str) -> bool {
        if !std::mem::take(&mut self.wanted) {
            return false;
        }
        if !self
            .scope
            .as_ref()
            .is_some_and(|(id, m)| *id == pair && m == map)
        {
            *self = Self {
                scope: Some((pair, map.to_owned())),
                ..Self::default()
            };
        }
        if self.pending
            || self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(250))
        {
            return false;
        }
        self.pending = true;
        true
    }

    pub fn answer(&mut self, pair: u64, map: &str, result: Result<Value, String>, now: Instant) {
        if !self.pending
            || !self
                .scope
                .as_ref()
                .is_some_and(|(id, m)| *id == pair && m == map)
        {
            return;
        }
        self.pending = false;
        self.last = Some(now);
        match result
            .and_then(|v| serde_json::from_value::<RenderSunCoverage>(v).map_err(|e| e.to_string()))
        {
            Ok(reply) => {
                self.coverage = reply.coverage;
                self.note = self
                    .coverage
                    .is_none()
                    .then(|| "No sun shadow in the last reported frame".into());
            }
            Err(why) => {
                self.coverage = None;
                self.note = Some(why);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coverage_is_requested_only_on_demand_and_belongs_to_the_level() {
        let now = Instant::now();
        let mut s = Shadows::default();
        assert!(!s.request(now, 1, "a"));
        s.observe(now);
        assert!(s.request(now, 1, "a"));
        s.observe(now);
        assert!(!s.request(now, 1, "a"));
        s.answer(
            1,
            "a",
            Ok(json!({"coverage": SunShadowCoverage::default()})),
            now,
        );
        assert!(s.observe(now)["coverage"].is_object());
        assert!(!s.request(now, 1, "a"));
        s.observe(now);
        assert!(s.request(now, 2, "b"));
        s.answer(
            1,
            "a",
            Ok(json!({"coverage": SunShadowCoverage::default()})),
            now,
        );
        assert!(s.pending && s.coverage.is_none());
        s.answer(2, "b", Ok(json!({"coverage": null})), now);
        assert!(!s.pending && s.note.is_some());
        s.off("Retail");
        assert_eq!(s.observe(now)["note"], "Retail");
    }
}
