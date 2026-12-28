//! A string ID field: the kit's ([`StringField`]) over the map's names
//! ([`crate::app::tag_doc::strings::find`]) and how many places use them
//! ([`TagDoc::string_uses_kept`]). See docs/apps/studio/string-ids.md.
//!
//! Text the map lacks is only added by **New string**: a
//! [`TagAction::SetString`], one undo step with the write, saved with the
//! map. The field's open icon asks for the window that lists every name
//! ([`crate::ui::string_ids`]).
use super::{Cx, Row, le, rows};
use crate::app::string_ids::{Ask, Field, Kept};
use crate::app::tag_doc::strings;
use crate::app::{Action, TagAction, TagDoc};
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::string_id::{Found, Known, StringField, StringHit};
use crate::ui::kit::tokens::size;

/// The names of `doc` that fit `text`, with how many places use each.
pub(crate) fn find(doc: &TagDoc, uses: &Kept, text: &str) -> Found {
    let found = doc.string_matches(text, strings::SHOWN);
    let known = |m: strings::Match| Known { used: uses.used(m.value), name: m.text, yours: m.added, near: m.close };
    let refused = (found.exact.is_none() && !text.is_empty()).then(|| doc.check_new_string(text).err()).flatten();
    Found { total: found.total, exact: found.exact.is_some(), refused, list: found.matches.into_iter().map(known).collect() }
}

impl Cx<'_, '_> {
    /// The row's string ID field (`b` its bytes).
    pub(super) fn string_id(&mut self, r: &Row, b: &[u8], width: f32) {
        let (a, f, doc) = (r.address, r.field, self.doc);
        let held = le(b, 0, 4) as u32;
        let value = match doc.string(held) {
            Some(text) => text.to_owned(),
            None if held == u32::MAX => String::new(),
            None => format!("#{held:#010x}"),
        };
        let uses = doc.string_uses_kept();
        if uses.counting {
            crate::perf::keep_drawing("string uses");
        }
        let facts = self.facts(r);
        let steer = self.steer_room(r, width, size::LEFT.1[0]);
        let width = steer.map_or(width, |s| s.width);
        let area = Area::here(self.ui, [width, size::field()]);
        let field = StringField {
            id: "v",
            tip: rows::tip(r, &facts),
            value: &value,
            used: doc.string_id(&value).and_then(|name| uses.used(name)),
            stamp: doc.rev() + uses.turn(),
            width,
            change: self.change(r),
            off: r.read_only,
        };
        let hit = field.show(self.ui, &mut self.st.typing, |text| find(doc, &uses, text));
        if !value.is_empty() {
            let mut trailing = Dock::new(self.ui, area);
            trailing.cut(Edge::Right, Len::Is(size::FIELD));
            let open = trailing.cut(Edge::Right, Len::Is(size::FIELD));
            if !open.is_empty() {
                self.part(r, 1, open.corners().0, open.width());
            }
        }
        let uses_shown = self.part_pressed(r) == Some(1) && !value.is_empty();
        let hit = hit.or(uses_shown.then_some(StringHit::Open));
        if let Some(room) = steer {
            self.steer_beside(r, area.corners().0, room);
        }
        let set = match hit {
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
