//! How one value of a tag stands, for a screen that draws its own rows
//! (a material's, an effect's) in place of the form: whether it was changed
//! and what it was, putting it back, and its curve in the pane beside.
//! The path is `tag.set`'s.

use map::TagId;
use tags::registry::Kind;

use super::level::Ask;
use super::{PanelState, curve, row, write_action};
use crate::app::{Action, TagDoc, tag_api};
use crate::ui::kit::field::Change;

/// How a value stands, and what it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Stands {
    pub change: Change,
    pub was: String,
}

impl PanelState {
    /// How the value at `path` of `tag` stands. The level's own values are
    /// read by [`PanelState::follow_level`].
    pub(crate) fn stands(&self, doc: &TagDoc, tag: TagId, path: &str) -> Stands {
        if let Some(own) = self.level.own(path) {
            return Stands { change: Change::Level, was: own.everywhere.clone() };
        }
        let Some((address, _, bytes)) = before(doc, tag, path) else { return Stands::default() };
        if doc.read(tag, address, bytes.len() as u32).is_none_or(|now| now == bytes) {
            return Stands::default();
        }
        let was = tag_api::resolve(doc, tag, path).ok().and_then(|(at, _, f)| {
            let saved = row::saved_bytes(doc, tag, at, &f).is_some_and(|saved| saved == bytes);
            row::baseline(doc, tag, at, &f, !saved)
        });
        Stands { change: Change::Everywhere, was: was.unwrap_or_else(|| "none".to_owned()) }
    }

    /// Puts the value at `path` back: the level's own is taken away, one
    /// changed everywhere is written as it was.
    pub(crate) fn put_back(&mut self, doc: &TagDoc, tag: TagId, path: &str) -> Option<Action> {
        if self.level.own(path).is_some() {
            self.level.ask(tag, path, Ask::Clear);
            return None;
        }
        let (address, name, bytes) = before(doc, tag, path)?;
        Some(write_action(tag, address, bytes, &format!("put {name} back")))
    }

    /// Opens the curve at `path` of `tag` in the pane beside.
    pub(crate) fn open_curve(&mut self, doc: &TagDoc, tag: TagId, path: &str, title: &str) -> Result<(), String> {
        let (at, layout, field) = tag_api::resolve(doc, tag, path)?;
        let address = at + field.offset;
        curve::function(doc, tag, address)?;
        self.curve = Some(curve::Open::new(tag, address, &field, &layout, title));
        self.curve_docked = true;
        Ok(())
    }

    /// Closes the curve that is open.
    pub(crate) fn close_curve(&mut self) {
        self.curve = None;
    }
}

/// Where the value at `path` is, its name and the bytes it goes back to:
/// the saved tag's while it is not saved, else the disc's.
fn before(doc: &TagDoc, tag: TagId, path: &str) -> Option<(u32, String, Vec<u8>)> {
    let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
    if matches!(f.kind, Kind::Block(_) | Kind::Data | Kind::Pad { .. }) {
        return None;
    }
    let address = at + f.offset;
    let now = doc.read(tag, address, f.kind.width())?;
    let saved = row::saved_bytes(doc, tag, at, &f);
    let bytes = saved.filter(|saved| *saved != now).or_else(|| row::disc_bytes(doc, tag, at, &f))?;
    Some((address, row::label(&f).to_lowercase(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests::{app as tags_app, weap_id};
    use serde_json::json;

    #[test]
    fn a_changed_value_says_what_it_was_and_goes_back() {
        let t = crate::app::shell_tests::Temp::new("field-marks");
        let (mut app, _, _) = tags_app(&t.0);
        app.edits_to_target();
        let mut st = PanelState::default();
        assert_eq!(st.stands(&app.tags, weap_id(), "speed"), Stands::default());
        let edit = tag_api::set_field(&app.tags, weap_id(), "speed", &json!(7.5)).unwrap();
        app.dispatch(Action::Tag(edit));
        let stands = st.stands(&app.tags, weap_id(), "speed");
        assert_eq!((stands.change, stands.was.as_str()), (Change::Everywhere, "2.5"));
        let back = st.put_back(&app.tags, weap_id(), "speed").expect("it was changed");
        app.dispatch(back);
        assert_eq!(st.stands(&app.tags, weap_id(), "speed"), Stands::default());
        assert_eq!(st.stands(&app.tags, weap_id(), "no.such"), Stands::default());
    }
}
