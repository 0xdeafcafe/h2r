//! The form owns the cursor. The order is rebuilt by the same walk that
//! draws the form, including section heads and the shown element of a list.
use super::{Cx, Row, keys, picker};
use crate::theme;
use dear_imgui_rs::Ui;
use map::TagId;
use tags::registry::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Section(u32, String),
    Field(u32),
    Element(u32),
}

#[derive(Clone, Default, Debug)]
pub(super) struct Cursor {
    tag: Option<TagId>,
    order: Vec<Place>,
    pub here: Option<Place>,
    pub editing: bool,
    pub key: Option<&'static str>,
    pub moved: bool,
    pub bit: Option<u32>,
    /// Column offset to focus after moving vertically in a table.
    pub column: Option<u32>,
    first: bool,
    /// Before and after a live keyboard step, so Escape can put the
    /// value back without overwriting an edit made elsewhere.
    stepped: Option<(u32, Vec<u8>, Vec<u8>)>,
    release: Option<u32>,
}

impl Cursor {
    pub fn begin(&mut self, tag: TagId, key: Option<&'static str>) {
        if self.tag != Some(tag) {
            *self = Self { tag: Some(tag), first: true, ..Self::default() };
        }
        self.moved = false;
        if !self.editing {
            self.stepped = None;
            self.column = None;
        }
        self.key = key;
        match key {
            Some("escape" | "edit") if self.editing => {
                self.key = (key == Some("escape")).then_some("cancel");
                self.editing = false;
            }
            Some("escape") => {
                self.here = None;
                self.first = false;
                crate::ui::interact::clear_rows();
            }
            Some(k @ ("next" | "previous" | "up" | "down" | "section_up" | "section_down"))
                if !self.editing || matches!(k, "next" | "previous") =>
            {
                let back = matches!(k, "previous" | "up" | "section_up");
                let sections = k.starts_with("section");
                let tab = matches!(k, "previous" | "next");
                self.editing = false;
                let from = self.order.iter().position(|p| Some(p) == self.here.as_ref());
                let mut candidates = self.order.iter().enumerate().filter(|(i, p)| {
                    let head = matches!(p, Place::Section(..));
                    (!sections || head) && (!tab || !head)
                        && from.is_none_or(|n| if back { *i < n } else { *i > n })
                });
                let next = if back { candidates.next_back() } else { candidates.next() };
                self.key = None;
                if let Some((_, place)) = next {
                    self.column = None;
                    self.here = Some(place.clone());
                    self.moved = true;
                    self.bit = None;
                    if tab {
                        self.key = Some("tab_edit");
                    }
                }
            }
            _ => {}
        }
        self.order.clear();
    }

    pub fn visit(&mut self, place: Place) -> bool {
        if self.first && matches!(place, Place::Field(_)) {
            self.first = false;
            self.here = Some(place.clone());
        }
        let here = self.here.as_ref() == Some(&place);
        self.order.push(place);
        here
    }

    pub fn choose(&mut self, place: Place) {
        self.first = false;
        if self.here.as_ref() != Some(&place) {
            self.bit = None;
        }
        self.here = Some(place);
        self.column = None;
        self.stepped = None;
        self.editing = false;
    }

    pub fn step(&mut self, doc: &super::TagDoc, tag: TagId, address: u32, bytes: &[u8]) {
        if self.editing && self.field(address) && matches!(self.key, Some("left" | "right" | "up" | "down" | "play")) {
            if let Some((_, _, latest)) = &mut self.stepped {
                *latest = bytes.to_vec();
            } else if let Some(before) = doc.read(tag, address, bytes.len() as u32) {
                self.stepped = Some((address, before, bytes.to_vec()));
            }
        }
    }

    pub fn finish(&mut self) {
        if let Some(old) = self.release.take() {
            // SAFETY: on the UI thread after the old input processed Tab.
            // Leave any newly activated input alone.
            unsafe {
                if dear_imgui_rs::sys::igGetActiveID() == old {
                    dear_imgui_rs::sys::igClearActiveID();
                }
            }
        }
        if self.here.as_ref().is_none_or(|p| !self.order.contains(p)) && (self.first || self.here.is_some()) {
            self.here = self.order.first().cloned();
            self.first = false;
            self.editing = false;
        }
        self.key = None;
    }

    pub fn field(&self, address: u32) -> bool {
        self.here == Some(Place::Field(address))
    }

    pub fn element(&self, address: u32) -> bool {
        self.here == Some(Place::Element(address))
    }

    pub fn entering(&self, address: u32) -> bool {
        self.field(address) && matches!(self.key, Some("edit" | "tab_edit"))
    }
}

pub(super) fn ring(ui: &Ui, [x, y]: [f32; 2], right: f32, bottom: f32) {
    ui.get_window_draw_list().add_rect([x + 0.5, y + 0.5], [right - 0.5, bottom - 0.5], theme::ACCENT)
        .thickness(1.0).build();
}

impl super::PanelState {
    #[cfg(test)]
    pub(crate) fn cursor_on(&self, address: u32) -> bool {
        self.cursor.field(address)
    }

    #[cfg(test)]
    pub(crate) fn editing_row(&self) -> bool {
        self.cursor.editing
    }

    pub(super) fn begin_rows(&mut self, ui: &Ui, tag: TagId) {
        let blocked = self.block_keys || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            || (ui.io().want_text_input() && !self.cursor.editing);
        let key = if blocked { None } else { keys::pressed(ui) }.filter(|k| {
            !ui.io().want_text_input() || matches!(*k, "next" | "previous" | "edit" | "escape" | "up" | "down")
        });
        self.cursor.begin(tag, key);
        if matches!(key, Some("next" | "previous")) {
            // SAFETY: the focused control belongs to this UI thread.
            let active = unsafe { dear_imgui_rs::sys::igGetActiveID() };
            self.cursor.release = (active != 0).then_some(active);
        }
        if key == Some("escape") && self.cursor.here.is_none() {
            if let Some(field) = crate::ui::interact::picked_field().filter(|f| f.tag == tag) {
                crate::ui::interact::moved_field(tag, &field.path, None);
            }
            self.selected = None;
            self.bytes = None;
        }
        self.help_line.clear();
    }
}

impl Cx<'_, '_> {
    pub(super) fn row_key(&self, r: &Row, id: &str) -> bool {
        self.form && self.st.cursor.field(r.address) && self.st.cursor.key == Some(id)
    }

    pub(super) fn field_key(&mut self, r: &Row) {
        if !self.form || !self.st.cursor.field(r.address) {
            return;
        }
        match self.st.cursor.key {
            Some("cancel") => {
                if let Some((address, before, after)) = self.st.cursor.stepped.take()
                    && r.address == address && r.read_only.is_none()
                    && self.doc.read(self.tag, address, after.len() as u32).as_deref() == Some(after.as_slice())
                {
                    self.write(address, before, &r.field.name);
                    self.actions.push(super::Action::Tag(super::TagAction::Seal));
                }
            }
            Some("revert" | "revert_disc") => self.reset_row(r, self.row_key(r, "revert_disc")),
            Some("play") if matches!(r.field.kind, Kind::TagRef { .. } | Kind::Datum { .. }) => {
                if let Some(bytes) = self.doc.read(self.tag, r.address, r.field.kind.width())
                    && let Some(id) = super::reference::datum(&r.field.kind, &bytes)
                    && let Some(t) = self.doc.tag(TagId(id))
                    && matches!(&t.group.0, b"snd!" | b"lsnd")
                {
                    self.st.play_reference = Some(t.id);
                }
            }
            Some("edit" | "tab_edit") if r.read_only.is_none() => {
                match &r.field.kind {
                    Kind::Block(_) | Kind::Data => {}
                    Kind::TagRef { .. } | Kind::Datum { .. } => {
                        if let Some(bytes) = self.doc.read(self.tag, r.address, r.field.kind.width())
                            && let Some(id) = super::reference::datum(&r.field.kind, &bytes)
                            && super::reference::buttons(self.doc, r.read_only, id).pick.is_none()
                        {
                            self.open_picker(r, picker::What::Reference);
                        }
                    }
                    Kind::Flags { .. } => {
                        self.st.flag_open.insert((self.tag, r.address), true);
                        self.st.cursor.editing = true;
                    }
                    Kind::Enum { values, .. } => {
                        let count = values.iter().filter(|v| super::row::is_name(v)).count();
                        if count == 0 {
                            self.open_picker(r, picker::What::Number);
                        } else if count > 4 {
                            // Activate the very combo the pointer opens, in this row's ID scope.
                            let id = self.ui.get_id("##enum-dropdown").raw();
                            // SAFETY: this is the current UI thread and a live ImGui context.
                            unsafe { dear_imgui_rs::sys::igActivateItemByID(id) };
                        } else {
                            self.st.cursor.editing = true;
                        }
                    }
                    _ if super::colour::form(r.field).is_some() => {}
                    Kind::Text { .. } | Kind::StringId => {
                        self.st.cursor.editing = true;
                        self.ui.set_keyboard_focus_here();
                    }
                    Kind::Float { count, .. } if self.chosen_view(r.field, *count as usize).is_some() => {
                        self.math_asked = Some(r.address);
                    }
                    Kind::Int { .. } | Kind::Float { .. } | Kind::Word | Kind::Unknown { .. } => {
                        self.st.cursor.editing = true;
                        let id = match r.field.kind {
                            Kind::Int { .. } => "##v0",
                            Kind::Float { .. } => "##v-0",
                            _ => "##v",
                        };
                        theme::focus_number(self.ui, id);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
