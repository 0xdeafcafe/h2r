//! A primitive's `samples:` as [`Values`]: what `ui.render {primitive,
//! state}` and `hud.render` draw a state with (docs/rewrites/ui-prim/ui-primitives.md,
//! "States"). A state's samples sit over the `rest` samples.

use std::collections::BTreeMap;

use crate::doc::{Primitive, SampleValue};
use crate::layout::{PointRead, Values};

/// One state's sample values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleValues {
    values: BTreeMap<String, SampleValue>,
}

impl SampleValues {
    /// The samples of `state` over those of `rest`. A state with none is
    /// `rest`'s alone; a doc with none draws every point unbound.
    pub fn of(doc: &Primitive, state: &str) -> SampleValues {
        let mut values = doc.samples.get("rest").cloned().unwrap_or_default();
        if state != "rest" {
            if let Some(over) = doc.samples.get(state) {
                values.extend(over.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        SampleValues { values }
    }

    fn row(&self, list: &str, row: usize) -> Option<&BTreeMap<String, SampleValue>> {
        match self.values.get(list)? {
            SampleValue::Rows(rows) => rows.get(row),
            _ => None,
        }
    }
}

impl Values for SampleValues {
    fn number(&self, name: &str) -> Option<f32> {
        match self.values.get(name)? {
            SampleValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    fn text(&self, name: &str) -> Option<String> {
        match self.values.get(name)? {
            SampleValue::Text(t) => Some(t.clone()),
            _ => None,
        }
    }

    fn rows(&self, list: &str) -> Option<usize> {
        match self.values.get(list)? {
            SampleValue::Rows(rows) => Some(rows.len()),
            _ => None,
        }
    }

    fn item_number(&self, list: &str, row: usize, field: &str) -> Option<f32> {
        match self.row(list, row)?.get(field)? {
            SampleValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    fn item_text(&self, list: &str, row: usize, field: &str) -> Option<String> {
        match self.row(list, row)?.get(field)? {
            SampleValue::Text(t) => Some(t.clone()),
            _ => None,
        }
    }

    /// A sample gives a `point` as `name: { x, y }`; one that gives none is
    /// unbound.
    fn point(&self, name: &str) -> PointRead {
        match (self.number(&format!("{name}.x")), self.number(&format!("{name}.y"))) {
            (Some(x), Some(y)) => PointRead::At([x, y]),
            _ => PointRead::Unbound,
        }
    }
}
