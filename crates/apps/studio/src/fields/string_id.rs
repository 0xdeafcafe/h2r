//! A string ID field: the kit's ([`StringField`]) over the map's names
//! ([`crate::app::tag_doc::strings::find`]) and how many places use them
//! ([`TagDoc::string_uses_soon`]). See docs/apps/studio/string-ids.md.
//!
//! Text the map lacks is only added by **New string**: a
//! [`TagAction::SetString`], one undo step with the write, saved with the
//! map. The field's open icon asks for the window that lists every name
//! ([`crate::ui::string_ids`]).
use std::sync::Arc;
use std::time::Duration;

use super::{Cx, Row, le, rows};
use crate::app::string_ids::{Ask, Field, Index};
use crate::app::tag_doc::strings;
use crate::app::{Action, TagAction, TagDoc};
use crate::ui::kit::string_id::{Found, Known, StringField, StringHit};

/// How long a frame counts uses for, when they are not counted yet.
const SLICE: Duration = Duration::from_millis(3);

/// The names of `doc` that fit `text`, with how many places use each.
fn find(doc: &TagDoc, uses: Option<&Index>, text: &str) -> Found {
    let found = doc.string_matches(text, strings::SHOWN);
    let known = |m: strings::Match| Known { used: uses.map(|i| i.uses(m.value).len()), name: m.text, yours: m.added, near: m.close };
    let refused = (found.exact.is_none() && !text.is_empty()).then(|| doc.check_new_string(text).err()).flatten();
    Found { total: found.total, exact: found.exact.is_some(), refused, list: found.matches.into_iter().map(known).collect() }
}

impl Cx<'_, '_> {
    /// What uses each name, as last counted: read once a frame, by the
    /// first field that asks.
    fn name_uses(&mut self) -> Option<Arc<Index>> {
        let frame = self.ui.frame_count();
        if self.st.uses.0 != frame {
            let (index, whole) = self.doc.string_uses_soon(SLICE);
            if !whole {
                crate::perf::keep_drawing("string uses");
            }
            self.st.uses = (frame, index);
        }
        self.st.uses.1.clone()
    }

    /// The row's string ID field (`b` its bytes).
    pub(super) fn string_id(&mut self, r: &Row, b: &[u8], width: f32) {
        let (a, f, doc) = (r.address, r.field, self.doc);
        let held = le(b, 0, 4) as u32;
        let value = match doc.string(held) {
            Some(text) => text.to_owned(),
            None if held == u32::MAX => String::new(),
            None => format!("#{held:#010x}"),
        };
        let uses = self.name_uses();
        let uses = uses.as_deref();
        let facts = self.facts(r);
        let field = StringField {
            id: "v",
            tip: rows::tip(r, &facts),
            value: &value,
            used: uses.zip(doc.string_id(&value)).map(|(i, name)| i.uses(name).len()),
            stamp: doc.rev() + uses.map_or(0, |i| i.turn),
            width,
            change: self.change(r),
            off: r.read_only,
        };
        let set = match field.show(self.ui, &mut self.st.typing, |text| find(doc, uses, text)) {
            None => return,
            Some(StringHit::Open) => {
                let off = r.read_only.map(str::to_owned);
                let field = Field { tag: self.tag, address: a, label: f.name.clone(), off };
                self.actions.push(Action::StringIds(Ask::Show { name: value, field }));
                return;
            }
            Some(StringHit::New(text)) => {
                self.actions.push(Action::Tag(TagAction::SetString { tag: self.tag, address: a, text, label: f.name.clone() }));
                return;
            }
            Some(StringHit::Set(text)) if text.is_empty() => Some(u32::MAX),
            Some(StringHit::Set(text)) => doc.string_id(&text),
        };
        if let Some(id) = set.filter(|id| *id != held) {
            // One undo step of its own, not merged into a drag.
            self.write(a, id.to_le_bytes().to_vec(), &f.name);
            self.actions.push(Action::Tag(TagAction::Seal));
        }
    }
}
