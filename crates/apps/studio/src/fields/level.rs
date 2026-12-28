//! The form's side of a value kept for the open level alone
//! (docs/apps/studio/editor-tags.md, "Everywhere, or one level";
//! `app/level_values.rs`): which rows have one, what they are everywhere
//! else, and what a row asks to be done with it. The form draws from the
//! document alone, so the tag's page reads these before it
//! ([`PanelState::follow_level`]) and does what was asked the frame after.
use std::collections::HashMap;

use map::TagId;
use serde_json::Value;
use tags::registry::Field;

use super::{PanelState, row};
use crate::app::level_values::{FieldValues, Reach};
use crate::app::{App, field_says, tag_api};

/// A value of the level's own.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Own {
    /// What it is everywhere else, as the row says it; empty when that
    /// cannot be told.
    pub everywhere: String,
    /// Why it cannot be moved or taken away.
    pub why: Option<String>,
}

impl Own {
    fn of(v: &FieldValues, field: Option<&Field>) -> Self {
        let everywhere = v.everywhere.as_ref().map_or_else(String::new, |v| match field {
            Some(f) if row::is_angle(f) => field_says::plain(&row::degrees_json(v)),
            Some(f) => field_says::named(f, v).unwrap_or_else(|| field_says::plain(&short(v))),
            None => field_says::plain(&short(v)),
        });
        Self { everywhere, why: v.why.clone() }
    }
}

/// A value with the places it was written with: 0.035, where the tag's own
/// single number is 0.0350000015 as a double.
fn short(v: &Value) -> Value {
    match v {
        Value::Array(list) => list.iter().map(short).collect(),
        Value::Number(n) if n.is_f64() => n.as_f64().and_then(|n| (n as f32).to_string().parse::<f64>().ok()).map_or_else(|| v.clone(), Into::into),
        _ => v.clone(),
    }
}

/// What a row asks of its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// Take the level's own value away.
    Clear,
    Move(Reach),
}

/// The values of a tag the open level has of its own.
#[derive(Default)]
pub(crate) struct Values {
    /// What they were read for: read again when it changes.
    read: Option<(TagId, crate::app::level_values::Stamp)>,
    /// The level in words, when there is one.
    pub(super) name: Option<String>,
    of: HashMap<String, Own>,
    asked: Vec<(TagId, String, Ask)>,
}

impl Values {
    pub(super) fn own(&self, path: &str) -> Option<&Own> {
        self.of.get(path)
    }

    pub(super) fn ask(&mut self, tag: TagId, path: &str, ask: Ask) {
        self.asked.push((tag, path.to_owned(), ask));
    }
}

impl PanelState {
    /// The fields shown are of a map that is not the level's: none has a
    /// value of the level's own.
    pub(crate) fn leave_level(&mut self) {
        self.level = Values::default();
    }

    /// Do what the rows asked, and read which fields of `tag` have a value
    /// of the open level's own.
    pub(crate) fn follow_level(&mut self, app: &mut App, tag: TagId) {
        let asked = std::mem::take(&mut self.level.asked);
        if !asked.is_empty() {
            self.level.read = None;
        }
        for (tag, path, ask) in asked {
            let done = match ask {
                Ask::Clear => app.level_clear(tag, &path).map(drop),
                Ask::Move(to) => app.level_move(tag, &path, to).map(drop),
            };
            if let Err(why) = done {
                self.problem = Some(why);
            }
        }
        let read = (tag, app.level_stamp());
        if self.level.read.as_ref() == Some(&read) {
            return;
        }
        let values = app.level_values(Some(tag)).unwrap_or_default();
        self.level.of = values
            .iter()
            .map(|v| {
                let field = tag_api::resolve(app.shown_tags(), tag, &v.path).ok().map(|(_, _, f)| f);
                (v.path.clone(), Own::of(v, field.as_ref()))
            })
            .collect();
        self.level.name = app
            .map_of(app.shown_of())
            .map(|map| app.name_of_map(&map));
        self.level.read = Some(read);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::package_doc;
    use crate::app::tag_tests::{app as tags_app, weap_id};
    use serde_json::json;

    #[test]
    fn what_it_is_elsewhere_has_the_places_it_was_written_with() {
        assert_eq!(short(&json!(4.324_077_129_364_014)), json!(4.324077));
        assert_eq!(short(&json!([1.0, 0.035_000_000_149_011_61, 7])), json!([1.0, 0.035, 7]));
    }

    /// The mark follows the level's own value: there when an edit is for
    /// the level, gone when the row moves it to everywhere or takes it away.
    #[test]
    fn a_row_shows_the_levels_own_value_and_moves_it() {
        let t = crate::app::shell_tests::Temp::new("form-level-values");
        let (mut app, _, _) = tags_app(&t.0);
        app.edits_to_target();
        let data = app.data_root();
        package_doc::new(&data, "mine", "Mine").unwrap();
        package_doc::edit_target(&data, Some("mine"), false).unwrap();
        let mut st = PanelState::default();
        let set = |app: &mut App, v: f64| {
            let edit = tag_api::set_field(&app.tags, weap_id(), "speed", &json!(v)).unwrap();
            app.dispatch(crate::app::Action::Tag(edit));
        };

        st.follow_level(&mut app, weap_id());
        assert_eq!(st.level.own("speed"), None);
        app.set_reach(Reach::Level).unwrap();
        set(&mut app, 7.5);
        st.follow_level(&mut app, weap_id());
        assert_eq!(st.level.own("speed").map(|o| o.everywhere.as_str()), Some("2.5"));
        assert_eq!(st.level.own("mode"), None);

        st.level.ask(weap_id(), "speed", Ask::Move(Reach::Everywhere));
        st.follow_level(&mut app, weap_id());
        assert_eq!((st.level.own("speed"), &st.problem), (None, &None), "it is everywhere's");
        st.level.ask(weap_id(), "speed", Ask::Move(Reach::Level));
        st.follow_level(&mut app, weap_id());
        assert!(st.level.own("speed").is_some());

        st.level.ask(weap_id(), "speed", Ask::Clear);
        st.follow_level(&mut app, weap_id());
        assert_eq!((st.level.own("speed"), &st.problem), (None, &None));
        let (at, _, f) = tag_api::resolve(&app.tags, weap_id(), "speed").unwrap();
        assert_eq!(tag_api::value(&app.tags, weap_id(), at, &f), json!(2.5));
    }
}
